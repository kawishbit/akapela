//! Uploading and listing Takes, ported from tests/api/takes.test.ts. The
//! Review, delete and audio routes come with the Review screen.

mod harness;

use akapela_core::{Adjustments, Backend, BackingSource, NewTake, RemoteBackend, StemLevels, TrackId};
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
