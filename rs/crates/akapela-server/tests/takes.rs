//! Uploading, listing, reviewing, deleting and streaming Takes, ported from
//! tests/api/takes.test.ts. Deleting a Take's Mixes with it is in the core's
//! Library tests until the Mix routes exist.

mod harness;

use akapela_core::{
    Adjustments, Backend, BackingSource, ErrorCode, LATENCY_NUDGE_MS_MAX, LATENCY_NUDGE_MS_MIN, NewTake, RemoteBackend,
    StemLevels, TakeReviewUpdate, TrackId,
};
use harness::{TestApi, tone};
use serde_json::{Value, json};

const WAV_BYTES: &[u8] = b"RIFF....WAVEfmt data0123456789";

fn valid_meta() -> Value {
    json!({
        "startPositionMs": 12_000,
        "durationMs": 8_000,
        "adjustments": { "pitchSemitones": 2, "tempoPercent": 90, "linked": false },
        "backingSource": "original",
    })
}

async fn create_track(api: &TestApi) -> String {
    let wav = akapela_dsp::wav::pcm16_bytes(&tone(0.5, 44_100, 2)).unwrap();
    let response =
        api.multipart(axum::http::Method::POST, "/api/tracks", &[("file", Some("Yesterday.wav"), &wav)]).await;
    assert_eq!(response.status, 201);
    response.json()["id"].as_str().unwrap().to_owned()
}

fn with(mut meta: Value, field: &str, value: Value) -> Value {
    meta[field] = value;
    meta
}

#[tokio::test]
async fn an_uploaded_take_keeps_its_metadata_with_no_correction_yet() {
    let api = TestApi::new();
    let track = create_track(&api).await;

    let response = api.upload_take(&track, WAV_BYTES, &valid_meta()).await;
    assert_eq!(response.status, 201);
    let take = response.json();
    assert_eq!(take["trackId"], track.as_str());
    assert_eq!((take["startPositionMs"].clone(), take["durationMs"].clone()), (json!(12_000), json!(8_000)));
    assert_eq!(take["adjustments"]["pitchSemitones"], 2);
    assert_eq!(take["adjustments"]["tempoPercent"], 90);
    assert_eq!(take["backingSource"], "original");
    assert_eq!((take["latencyNudgeMs"].clone(), take["vocalGain"].clone()), (json!(0), json!(1.0)));
    assert_eq!(take["backingGain"], 1.0);
    let id = take["id"].as_str().unwrap();
    assert_eq!(take["filePath"], format!("takes/{id}.wav"));

    let stored = std::fs::read(api.dir.path().join("tracks").join(&track).join("takes").join(format!("{id}.wav")));
    assert_eq!(stored.unwrap(), WAV_BYTES, "stored as delivered");
}

#[tokio::test]
async fn a_request_with_no_file_is_refused() {
    let api = TestApi::new();
    let track = create_track(&api).await;
    let meta = valid_meta().to_string();
    let response = api
        .multipart(axum::http::Method::POST, &format!("/api/tracks/{track}/takes"), &[("meta", None, meta.as_bytes())])
        .await;
    assert_eq!(response.status, 400);
    assert_eq!(response.json()["data"]["code"], "noFileUploaded");
}

#[tokio::test]
async fn invalid_metadata_is_refused_and_creates_no_take() {
    let api = TestApi::new();
    let track = create_track(&api).await;
    let adjustments = valid_meta()["adjustments"].clone();
    for meta in [
        json!({}),
        json!({ "startPositionMs": -1, "durationMs": 8_000, "adjustments": adjustments }),
        json!({ "startPositionMs": 12_000, "durationMs": 0, "adjustments": adjustments }),
        json!({ "startPositionMs": 12.5, "durationMs": 8_000, "adjustments": adjustments }),
        json!({ "startPositionMs": 12_000, "durationMs": 8_000,
                "adjustments": { "pitchSemitones": 99, "tempoPercent": 100, "linked": false } }),
        with(valid_meta(), "backingSource", json!("nope")),
        with(valid_meta(), "stemLevels", json!({ "guideVocal": 1.2, "instrumental": 1 })),
        with(valid_meta(), "stemLevels", json!({ "guideVocal": 0.5 })),
    ] {
        let response = api.upload_take(&track, WAV_BYTES, &meta).await;
        assert_eq!(response.status, 400, "{meta}");
    }
    assert_eq!(api.get(&format!("/api/tracks/{track}/takes")).await.json(), json!([]));
}

#[tokio::test]
async fn uploading_to_an_unknown_track_is_a_404() {
    let api = TestApi::new();
    assert_eq!(api.upload_take("nope", WAV_BYTES, &valid_meta()).await.status, 404);
    assert_eq!(api.get("/api/tracks/nope/takes").await.status, 404);
}

#[tokio::test]
async fn a_take_keeps_the_backing_source_and_stem_levels_it_was_sung_over() {
    let api = TestApi::new();
    let track = create_track(&api).await;
    let meta = with(
        with(valid_meta(), "backingSource", json!("stems")),
        "stemLevels",
        json!({ "guideVocal": 0.3, "instrumental": 1 }),
    );
    let take = api.upload_take(&track, WAV_BYTES, &meta).await.json();
    assert_eq!(take["backingSource"], "stems");
    assert_eq!(take["stemLevels"], json!({ "guideVocal": 0.3, "instrumental": 1.0 }));
    let listed = api.get(&format!("/api/tracks/{track}/takes")).await.json();
    assert_eq!(listed[0]["stemLevels"], json!({ "guideVocal": 0.3, "instrumental": 1.0 }));

    // Sent as from before there were Stem Levels: the old name, the default levels.
    let old = api.upload_take(&track, WAV_BYTES, &with(valid_meta(), "backingSource", json!("instrumental"))).await;
    assert_eq!(old.json()["backingSource"], "stems");
    assert_eq!(old.json()["stemLevels"], json!({ "guideVocal": 0.0, "instrumental": 1.0 }));
}

#[tokio::test]
async fn takes_are_listed_newest_first() {
    let api = TestApi::new();
    let track = create_track(&api).await;
    let first = api.upload_take(&track, WAV_BYTES, &valid_meta()).await.json();
    let second = api.upload_take(&track, WAV_BYTES, &with(valid_meta(), "startPositionMs", json!(0))).await.json();
    let listed = api.get(&format!("/api/tracks/{track}/takes")).await.json();
    let ids: Vec<&Value> = listed.as_array().unwrap().iter().map(|take| &take["id"]).collect();
    assert_eq!(ids, vec![&second["id"], &first["id"]]);
}

#[tokio::test]
async fn a_connected_app_saves_a_take_sung_at_the_microphones_rate() {
    let api = TestApi::new();
    let remote = RemoteBackend::new(api.serve().await);
    let track = TrackId(create_track(&api).await);
    let adjustments = Adjustments { pitch_semitones: -2, ..Adjustments::default() };

    let take = remote
        .save_take(
            track.clone(),
            NewTake {
                audio: tone(1.0, 48_000, 1),
                start_position_seconds: 3.5,
                adjustments,
                backing_source: BackingSource::Original,
                stem_levels: StemLevels::default(),
            },
        )
        .await
        .unwrap();

    assert_eq!((take.start_position_ms, take.duration_ms, take.adjustments), (3_500, 1_000, adjustments));
    assert_eq!(remote.takes(track).await.unwrap(), vec![take.clone()]);
    let stored = akapela_dsp::wav::read(api.library().take_path(&take)).unwrap();
    assert_eq!((stored.sample_rate, stored.channels), (44_100, 2));
}

async fn uploaded(api: &TestApi, track: &str) -> String {
    api.upload_take(track, WAV_BYTES, &valid_meta()).await.json()["id"].as_str().unwrap().to_owned()
}

fn review_update() -> Value {
    json!({
        "latencyNudgeMs": 80,
        "vocalGain": 1.2,
        "backingGain": 0.9,
        "adjustments": { "pitchSemitones": 3, "tempoPercent": 90, "linked": false },
    })
}

/// Whether every field of `expected` is in `actual` as given, like vitest's `toMatchObject`.
fn matches(actual: &Value, expected: &Value) -> bool {
    match (actual, expected) {
        (Value::Object(actual), Value::Object(expected)) => {
            expected.iter().all(|(key, value)| actual.get(key).is_some_and(|found| matches(found, value)))
        }
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        _ => actual == expected,
    }
}

#[tokio::test]
async fn deleting_a_take_removes_it_and_its_file() {
    let api = TestApi::new();
    let track = create_track(&api).await;
    let take = uploaded(&api, &track).await;
    let file = api.dir.path().join("tracks").join(&track).join("takes").join(format!("{take}.wav"));
    assert!(file.exists());

    assert_eq!(api.del(&format!("/api/tracks/{track}/takes/{take}")).await.status, 204);
    assert!(!file.exists());
    assert_eq!(api.get(&format!("/api/tracks/{track}/takes")).await.json(), json!([]));
}

#[tokio::test]
async fn deleting_an_unknown_take_or_one_of_another_track_is_a_404() {
    let api = TestApi::new();
    let (a, b) = (create_track(&api).await, create_track(&api).await);
    let take = uploaded(&api, &a).await;

    assert_eq!(api.del(&format!("/api/tracks/{a}/takes/nope")).await.status, 404);
    let other = api.del(&format!("/api/tracks/{b}/takes/{take}")).await;
    assert_eq!((other.status, other.json()["data"]["code"].clone()), (404.try_into().unwrap(), json!("takeNotFound")));
    assert_eq!(api.get(&format!("/api/tracks/{a}/takes")).await.json().as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_takes_audio_is_the_stored_wav() {
    let api = TestApi::new();
    let (a, b) = (create_track(&api).await, create_track(&api).await);
    let take = uploaded(&api, &a).await;

    let response = api.get(&format!("/api/tracks/{a}/takes/{take}/audio")).await;
    assert_eq!(response.status, 200);
    assert_eq!(response.header("content-type"), Some("audio/wav"));
    assert_eq!(response.body, WAV_BYTES);
    assert_eq!(api.get(&format!("/api/tracks/{a}/takes/nope/audio")).await.status, 404);
    assert_eq!(api.get(&format!("/api/tracks/{b}/takes/{take}/audio")).await.status, 404);
}

#[tokio::test]
async fn a_review_saves_nudge_gains_and_pitch_on_the_take() {
    let api = TestApi::new();
    let track = create_track(&api).await;
    let take = uploaded(&api, &track).await;

    let response = api.put(&format!("/api/tracks/{track}/takes/{take}"), review_update()).await;
    assert_eq!(response.status, 200);
    assert!(matches(&response.json(), &review_update()), "{}", response.json());
    let listed = api.get(&format!("/api/tracks/{track}/takes")).await.json();
    assert!(matches(&listed[0], &review_update()));
}

#[tokio::test]
async fn a_review_saves_the_stem_levels_it_names_and_keeps_them_otherwise() {
    let api = TestApi::new();
    let track = create_track(&api).await;
    let take = uploaded(&api, &track).await;
    let mut named = review_update();
    named["stemLevels"] = json!({ "guideVocal": 0, "instrumental": 0.7 });

    let saved = api.put(&format!("/api/tracks/{track}/takes/{take}"), named).await.json();
    assert_eq!(saved["stemLevels"], json!({ "guideVocal": 0.0, "instrumental": 0.7 }));
    let left_out = api.put(&format!("/api/tracks/{track}/takes/{take}"), review_update()).await.json();
    assert_eq!(left_out["stemLevels"], json!({ "guideVocal": 0.0, "instrumental": 0.7 }));
    let listed = api.get(&format!("/api/tracks/{track}/takes")).await.json();
    assert_eq!(listed[0]["stemLevels"], json!({ "guideVocal": 0.0, "instrumental": 0.7 }));
}

#[tokio::test]
async fn a_review_accepts_a_nudge_at_either_end_of_the_range() {
    let api = TestApi::new();
    let track = create_track(&api).await;
    let take = uploaded(&api, &track).await;
    for nudge in [LATENCY_NUDGE_MS_MIN, LATENCY_NUDGE_MS_MAX] {
        let response = api
            .put(&format!("/api/tracks/{track}/takes/{take}"), with(review_update(), "latencyNudgeMs", json!(nudge)))
            .await;
        assert_eq!(response.status, 200);
        assert_eq!(response.json()["latencyNudgeMs"], nudge);
    }
}

#[tokio::test]
async fn a_review_that_changes_the_tempo_is_refused_and_changes_nothing() {
    let api = TestApi::new();
    let track = create_track(&api).await;
    let take = uploaded(&api, &track).await;
    let mut faster = review_update();
    faster["adjustments"]["tempoPercent"] = json!(100);

    let response = api.put(&format!("/api/tracks/{track}/takes/{take}"), faster).await;
    assert_eq!((response.status.as_u16(), response.json()["data"]["code"].clone()), (400, json!("tempoLocked")));
    let listed = api.get(&format!("/api/tracks/{track}/takes")).await.json();
    let unchanged =
        json!({ "latencyNudgeMs": 0, "vocalGain": 1, "backingGain": 1, "adjustments": valid_meta()["adjustments"] });
    assert!(matches(&listed[0], &unchanged), "{}", listed[0]);
}

#[tokio::test]
async fn invalid_review_settings_are_refused() {
    let api = TestApi::new();
    let track = create_track(&api).await;
    let take = uploaded(&api, &track).await;
    let adjustments = valid_meta()["adjustments"].clone();
    let review = |nudge: Value, vocal: Value, backing: Value| json!({ "latencyNudgeMs": nudge, "vocalGain": vocal, "backingGain": backing, "adjustments": adjustments });
    let mut bad_levels = review(json!(0), json!(1), json!(1));
    bad_levels["stemLevels"] = json!({ "guideVocal": 0, "instrumental": 1.5 });
    let mut bad_pitch = review(json!(0), json!(1), json!(1));
    bad_pitch["adjustments"] = json!({ "pitchSemitones": 99, "tempoPercent": 100, "linked": false });
    for body in [
        json!({}),
        review(json!(6000), json!(1), json!(1)),
        review(json!(0), json!(-1), json!(1)),
        review(json!(0), json!(1), json!(3)),
        review(json!(0.5), json!(1), json!(1)),
        bad_pitch,
        bad_levels,
    ] {
        let response = api.put(&format!("/api/tracks/{track}/takes/{take}"), body.clone()).await;
        assert_eq!(response.status, 400, "{body}");
    }
}

#[tokio::test]
async fn reviewing_an_unknown_take_or_one_of_another_track_is_a_404() {
    let api = TestApi::new();
    let (a, b) = (create_track(&api).await, create_track(&api).await);
    let take = uploaded(&api, &a).await;
    assert_eq!(api.put(&format!("/api/tracks/{a}/takes/nope"), review_update()).await.status, 404);
    assert_eq!(api.put(&format!("/api/tracks/{b}/takes/{take}"), review_update()).await.status, 404);
}

#[tokio::test]
async fn a_connected_app_reviews_hears_and_deletes_a_take() {
    let api = TestApi::new();
    let remote = RemoteBackend::new(api.serve().await);
    let track = TrackId(create_track(&api).await);
    let take = remote
        .save_take(
            track.clone(),
            NewTake {
                audio: tone(0.5, 44_100, 1),
                start_position_seconds: 0.0,
                adjustments: Adjustments { tempo_percent: 90, ..Adjustments::default() },
                backing_source: BackingSource::Original,
                stem_levels: StemLevels::default(),
            },
        )
        .await
        .unwrap();
    let update = TakeReviewUpdate {
        latency_nudge_ms: -120,
        vocal_gain: 1.5,
        backing_gain: 0.5,
        adjustments: Adjustments { pitch_semitones: 2, ..take.adjustments },
        stem_levels: None,
    };

    let saved = remote.update_take_review(track.clone(), take.id.clone(), update.clone()).await.unwrap();
    assert_eq!((saved.latency_nudge_ms, saved.adjustments), (-120, update.adjustments));
    let faster = TakeReviewUpdate { adjustments: Adjustments { tempo_percent: 100, ..take.adjustments }, ..update };
    let refused = remote.update_take_review(track.clone(), take.id.clone(), faster).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::tempoLocked);

    let vocal = remote.take_vocal(track.clone(), take.id.clone()).await.unwrap();
    assert_eq!((vocal.sample_rate, vocal.channels, vocal.frames()), (44_100, 2, 22_050));
    remote.delete_take(track.clone(), take.id.clone()).await.unwrap();
    assert!(remote.takes(track.clone()).await.unwrap().is_empty());
    assert_eq!(remote.delete_take(track, take.id).await.unwrap_err().code(), ErrorCode::takeNotFound);
}
