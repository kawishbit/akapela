//! Asking for, listing, streaming, deleting and retrying Mixes, ported from
//! tests/api/mixes.test.ts. Where the Nuxt tests wrote stand-in files and
//! marked the render done by hand, these run the real render Job.

mod harness;

use akapela_core::{Adjustments, Backend, BackingSource, MixRequest, RemoteBackend, StemLevels, TakeId, TrackId};
use harness::{TestApi, tone};
use serde_json::{Value, json};

const TEMPO: i64 = 90;

fn take_meta() -> Value {
    json!({
        "startPositionMs": 100,
        "durationMs": 300,
        "adjustments": { "pitchSemitones": 2, "tempoPercent": TEMPO, "linked": false },
        "backingSource": "original",
    })
}

fn mix_request() -> Value {
    json!({
        "adjustments": { "pitchSemitones": 3, "tempoPercent": TEMPO, "linked": false },
        "backingSource": "original",
        "latencyNudgeMs": 40,
        "vocalGain": 1.2,
        "backingGain": 0.9,
        "wav": false,
    })
}

fn with(mut value: Value, field: &str, to: Value) -> Value {
    value[field] = to;
    value
}

fn run_jobs(api: &TestApi) {
    while api.backend.runner().run_once(None).unwrap() {}
}

/// An imported Track with a Take on it, both real audio.
async fn track_with_take(api: &TestApi) -> (String, String) {
    let wav = akapela_dsp::wav::pcm16_bytes(&tone(0.6, 44_100, 2)).unwrap();
    let track = api.multipart(axum::http::Method::POST, "/api/tracks", &[("file", Some("Yesterday.wav"), &wav)]).await;
    let track = track.json()["id"].as_str().unwrap().to_owned();
    run_jobs(api);
    let vocal = akapela_dsp::wav::to_bytes(&tone(0.3, 44_100, 2)).unwrap();
    let take = api.upload_take(&track, &vocal, &take_meta()).await;
    assert_eq!(take.status, 201);
    (track, take.json()["id"].as_str().unwrap().to_owned())
}

/// Stems on disk beside the Track's own audio.
fn give_stems(api: &TestApi, track: &str) {
    let dir = api.dir.path().join("tracks").join(track);
    for stem in ["instrumental", "vocals"] {
        akapela_dsp::wav::write_pcm16(dir.join(format!("{stem}.wav")), &tone(0.6, 44_100, 2)).unwrap();
    }
}

fn mixes_path(track: &str, take: &str) -> String {
    format!("/api/tracks/{track}/takes/{take}/mixes")
}

async fn mixes(api: &TestApi, track: &str, take: &str) -> Vec<Value> {
    api.get(&mixes_path(track, take)).await.json().as_array().unwrap().clone()
}

async fn request(api: &TestApi, track: &str, take: &str, body: Value) -> Value {
    let response = api.post(&mixes_path(track, take), body).await;
    assert_eq!(response.status, 201, "{}", String::from_utf8_lossy(&response.body));
    response.json()
}

#[tokio::test]
async fn a_mix_is_created_with_a_queued_render_and_the_takes_tempo() {
    let api = TestApi::new();
    let (track, take) = track_with_take(&api).await;
    let mix = request(&api, &track, &take, mix_request()).await;
    assert_eq!(mix["takeId"], take.as_str());
    assert_eq!(
        (mix["mp3Path"].clone(), mix["wavPath"].clone(), mix["wavRequested"].clone()),
        (json!(null), json!(null), json!(false))
    );
    assert_eq!((mix["pitchSemitones"].clone(), mix["tempoPercent"].clone()), (json!(3), json!(TEMPO)));
    assert_eq!(
        (mix["latencyNudgeMs"].clone(), mix["vocalGain"].clone(), mix["backingGain"].clone()),
        (json!(40), json!(1.2), json!(0.9))
    );
    assert_eq!(mix["backingSource"], "original");
    assert_eq!(mix["job"]["id"], mix["jobId"]);
    assert_eq!((mix["job"]["type"].clone(), mix["job"]["state"].clone()), (json!("render"), json!("queued")));
    assert_eq!(mix["job"]["targetId"], mix["id"]);

    let wav = request(&api, &track, &take, with(mix_request(), "wav", json!(true))).await;
    assert_eq!(wav["wavRequested"], true);
}

#[tokio::test]
async fn the_effects_and_their_target_are_carried_onto_the_mix() {
    let api = TestApi::new();
    let (track, take) = track_with_take(&api).await;
    let mut adjustments = mix_request()["adjustments"].clone();
    adjustments["reverbAmount"] = json!(65);
    adjustments["lowpassHz"] = json!(8000);
    let mix = request(&api, &track, &take, with(mix_request(), "adjustments", adjustments.clone())).await;
    assert_eq!((mix["reverbAmount"].clone(), mix["lowpassHz"].clone()), (json!(65), json!(8000)));
    let plain = request(&api, &track, &take, mix_request()).await;
    assert_eq!((plain["reverbAmount"].clone(), plain["lowpassHz"].clone()), (json!(0), json!(20000)));
    assert_eq!(plain["effectsTarget"], "backing");
    for target in ["vocal", "backing", "both", "none"] {
        adjustments["effectsTarget"] = json!(target);
        let mix = request(&api, &track, &take, with(mix_request(), "adjustments", adjustments.clone())).await;
        assert_eq!(mix["effectsTarget"], target);
    }
}

#[tokio::test]
async fn stems_override_the_takes_own_backing_source_at_the_levels_asked_for() {
    let api = TestApi::new();
    let (track, take) = track_with_take(&api).await;
    give_stems(&api, &track);
    let levels = json!({ "guideVocal": 0.25, "instrumental": 0.5 });
    let mix = request(
        &api,
        &track,
        &take,
        with(with(mix_request(), "backingSource", json!("stems")), "stemLevels", levels.clone()),
    )
    .await;
    assert_eq!((mix["backingSource"].clone(), mix["stemLevels"].clone()), (json!("stems"), levels));
    // A request from before Stem Levels gets the default ones.
    let old = request(&api, &track, &take, with(mix_request(), "backingSource", json!("instrumental"))).await;
    assert_eq!(
        (old["backingSource"].clone(), old["stemLevels"].clone()),
        (json!("stems"), json!({ "guideVocal": 0.0, "instrumental": 1.0 }))
    );
}

#[tokio::test]
async fn refused_requests_create_no_mix() {
    let api = TestApi::new();
    let (track, take) = track_with_take(&api).await;
    let adjustments = mix_request()["adjustments"].clone();
    let refusals = [
        (json!({}), 400, "invalidRequest"),
        (with(mix_request(), "latencyNudgeMs", json!(6000)), 400, "invalidRequest"),
        (with(mix_request(), "vocalGain", json!(-1)), 400, "invalidRequest"),
        (with(mix_request(), "backingGain", json!(3)), 400, "invalidRequest"),
        (with(mix_request(), "wav", json!("yes")), 400, "invalidRequest"),
        (
            with(mix_request(), "adjustments", with(adjustments.clone(), "pitchSemitones", json!(99))),
            400,
            "invalidRequest",
        ),
        (with(mix_request(), "backingSource", json!("nope")), 400, "invalidRequest"),
        (
            with(mix_request(), "adjustments", with(adjustments.clone(), "effectsTarget", json!("everything"))),
            400,
            "invalidRequest",
        ),
        (
            with(mix_request(), "adjustments", with(adjustments.clone(), "tempoPercent", json!(TEMPO + 10))),
            400,
            "tempoLocked",
        ),
        (with(mix_request(), "backingSource", json!("stems")), 409, "noStems"),
    ];
    for (body, status, code) in refusals {
        let response = api.post(&mixes_path(&track, &take), body.clone()).await;
        assert_eq!(response.status, status, "{body}");
        assert_eq!(response.json()["data"]["code"], code, "{body}");
    }
    give_stems(&api, &track);
    let levels = json!({ "guideVocal": 2, "instrumental": 1 });
    let response = api
        .post(
            &mixes_path(&track, &take),
            with(with(mix_request(), "backingSource", json!("stems")), "stemLevels", levels),
        )
        .await;
    assert_eq!(response.status, 400);
    assert!(response.json()["statusMessage"].as_str().unwrap().contains("Stem Levels from 0 to 1"));
    assert!(mixes(&api, &track, &take).await.is_empty());
    assert_eq!(api.post(&mixes_path(&track, "nope"), mix_request()).await.status, 404);
}

#[tokio::test]
async fn mixes_are_listed_newest_first_and_only_on_their_take() {
    let api = TestApi::new();
    let (track, take) = track_with_take(&api).await;
    let first = request(&api, &track, &take, mix_request()).await;
    let second = request(&api, &track, &take, with(mix_request(), "vocalGain", json!(1.5))).await;
    let ids: Vec<Value> = mixes(&api, &track, &take).await.iter().map(|m| m["id"].clone()).collect();
    assert_eq!(ids, [second["id"].clone(), first["id"].clone()]);
    assert_eq!(api.get(&mixes_path(&track, "nope")).await.status, 404);
}

#[tokio::test]
async fn a_rendered_mix_is_served_as_mp3_and_as_the_wav_it_was_asked_for() {
    let api = TestApi::new();
    let (track, take) = track_with_take(&api).await;
    let mix = request(&api, &track, &take, with(mix_request(), "wav", json!(true))).await;
    let id = mix["id"].as_str().unwrap();
    let audio = format!("{}/{id}/audio", mixes_path(&track, &take));
    let not_yet = api.get(&audio).await;
    assert_eq!((not_yet.status.as_u16(), not_yet.json()["data"]["code"].clone()), (404, json!("mixNotReady")));

    run_jobs(&api);
    let done = &mixes(&api, &track, &take).await[0];
    assert_eq!(
        (done["mp3Path"].clone(), done["wavPath"].clone()),
        (json!(format!("mixes/{id}.mp3")), json!(format!("mixes/{id}.wav")))
    );
    assert_eq!(done["job"]["state"], "succeeded");

    let mp3 = api.get(&audio).await;
    assert_eq!((mp3.status.as_u16(), mp3.header("content-type")), (200, Some("audio/mpeg")));
    let wav = api.get(&format!("{audio}?format=wav")).await;
    assert_eq!((wav.status.as_u16(), wav.header("content-type")), (200, Some("audio/wav")));
    let decoded = akapela_dsp::wav::read_bytes(&wav.body).unwrap();
    // The Backing Track's 0.6 s at the Take's 90%.
    assert_eq!(decoded.frames(), (0.6 * 44_100.0 / 0.9_f64).round() as usize);

    let plain = request(&api, &track, &take, mix_request()).await;
    run_jobs(&api);
    let plain_audio = format!("{}/{}/audio?format=wav", mixes_path(&track, &take), plain["id"].as_str().unwrap());
    assert_eq!(api.get(&plain_audio).await.status, 404);
    assert_eq!(api.get(&format!("{}/nope/audio", mixes_path(&track, &take))).await.status, 404);
}

#[tokio::test]
async fn a_mix_is_reached_only_through_its_own_take() {
    let api = TestApi::new();
    let (track, take) = track_with_take(&api).await;
    let other =
        api.upload_take(&track, &akapela_dsp::wav::to_bytes(&tone(0.3, 44_100, 2)).unwrap(), &take_meta()).await;
    let other = other.json()["id"].as_str().unwrap().to_owned();
    let mix = request(&api, &track, &take, mix_request()).await;
    run_jobs(&api);
    let elsewhere = format!("{}/{}", mixes_path(&track, &other), mix["id"].as_str().unwrap());
    assert_eq!(api.get(&format!("{elsewhere}/audio")).await.status, 404);
    assert_eq!(api.del(&elsewhere).await.status, 404);
    assert_eq!(mixes(&api, &track, &take).await.len(), 1);
}

#[tokio::test]
async fn deleting_a_mix_removes_it_and_its_files() {
    let api = TestApi::new();
    let (track, take) = track_with_take(&api).await;
    let mix = request(&api, &track, &take, with(mix_request(), "wav", json!(true))).await;
    let id = mix["id"].as_str().unwrap();
    run_jobs(&api);
    let dir = api.dir.path().join("tracks").join(&track).join("mixes");
    let files = [dir.join(format!("{id}.mp3")), dir.join(format!("{id}.wav"))];
    assert!(files.iter().all(|f| f.exists()));

    let path = format!("{}/{id}", mixes_path(&track, &take));
    assert_eq!(api.del(&path).await.status, 204);
    assert!(files.iter().all(|f| !f.exists()));
    assert!(mixes(&api, &track, &take).await.is_empty());
    assert_eq!(api.del(&path).await.status, 404);

    // Before its render finishes there are no files to clean up.
    let queued = request(&api, &track, &take, mix_request()).await;
    assert_eq!(api.del(&format!("{}/{}", mixes_path(&track, &take), queued["id"].as_str().unwrap())).await.status, 204);
}

#[tokio::test]
async fn cancelling_a_render_deletes_its_mix() {
    let api = TestApi::new();
    let (track, take) = track_with_take(&api).await;
    let mix = request(&api, &track, &take, mix_request()).await;
    let cancelled = api.post(&format!("/api/jobs/{}/cancel", mix["jobId"].as_str().unwrap()), json!({})).await;
    assert_eq!(cancelled.status, 200);
    assert!(mixes(&api, &track, &take).await.is_empty());
}

#[tokio::test]
async fn only_a_failed_render_is_retried_and_on_the_same_mix() {
    let api = TestApi::new();
    let (track, take) = track_with_take(&api).await;
    give_stems(&api, &track);
    let mix = request(&api, &track, &take, with(mix_request(), "backingSource", json!("stems"))).await;
    let retry = format!("{}/{}/retry", mixes_path(&track, &take), mix["id"].as_str().unwrap());
    let early = api.post(&retry, json!({})).await;
    assert_eq!((early.status.as_u16(), early.json()["data"]["code"].clone()), (409, json!("notRetryable")));

    // The Stems go before it renders, so it fails.
    let dir = api.dir.path().join("tracks").join(&track);
    std::fs::remove_file(dir.join("instrumental.wav")).unwrap();
    run_jobs(&api);
    assert_eq!(mixes(&api, &track, &take).await[0]["job"]["errorCode"], "noStems");

    give_stems(&api, &track);
    let retried = api.post(&retry, json!({})).await;
    assert_eq!(retried.status, 200);
    let retried = retried.json();
    assert_eq!(retried["id"], mix["id"]);
    assert_ne!(retried["jobId"], mix["jobId"]);
    assert_eq!((retried["job"]["type"].clone(), retried["job"]["state"].clone()), (json!("render"), json!("queued")));
    assert_eq!(mixes(&api, &track, &take).await.len(), 1);

    run_jobs(&api);
    assert_eq!(api.post(&retry, json!({})).await.status, 409);
    assert_eq!(api.post(&format!("{}/nope/retry", mixes_path(&track, &take)), json!({})).await.status, 404);
}

#[tokio::test]
async fn a_second_mix_leaves_the_first_as_it_was() {
    let api = TestApi::new();
    let (track, take) = track_with_take(&api).await;
    let first = request(&api, &track, &take, mix_request()).await;
    run_jobs(&api);
    let mut lower = mix_request()["adjustments"].clone();
    lower["pitchSemitones"] = json!(-2);
    let second =
        request(&api, &track, &take, with(with(mix_request(), "adjustments", lower), "vocalGain", json!(0.5))).await;
    assert_ne!(second["id"], first["id"]);
    let list = mixes(&api, &track, &take).await;
    let kept = list.iter().find(|m| m["id"] == first["id"]).unwrap();
    assert_eq!(kept["mp3Path"], format!("mixes/{}.mp3", first["id"].as_str().unwrap()));
    assert_eq!(kept["pitchSemitones"], 3);
}

#[tokio::test]
async fn a_connected_app_asks_for_renders_and_downloads_mixes() {
    let api = TestApi::new();
    let remote = RemoteBackend::new(api.serve().await);
    let (track, take) = track_with_take(&api).await;
    let (track, take) = (TrackId(track), TakeId(take));
    let request = MixRequest {
        adjustments: Adjustments { pitch_semitones: 2, tempo_percent: TEMPO as i32, ..Adjustments::default() },
        backing_source: BackingSource::Original,
        stem_levels: StemLevels::default(),
        latency_nudge_ms: 0,
        vocal_gain: 1.0,
        backing_gain: 1.0,
        wav: true,
    };
    let mix = remote.request_mix(track.clone(), take.clone(), request.clone()).await.unwrap();
    assert!(mix.in_progress());
    let faster = MixRequest { adjustments: Adjustments { tempo_percent: 100, ..request.adjustments }, ..request };
    let refused = remote.request_mix(track.clone(), take.clone(), faster).await.unwrap_err();
    assert_eq!(refused.code(), akapela_core::ErrorCode::tempoLocked);

    let backend = api.backend.clone();
    tokio::task::spawn_blocking(move || while backend.runner().run_once(None).unwrap() {}).await.unwrap();
    let listed = remote.mixes(track.clone(), take.clone()).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert!(!listed[0].in_progress());
    let wav = remote.mix_audio(track.clone(), take.clone(), mix.mix.id.clone(), true).await.unwrap();
    assert!(akapela_dsp::wav::read_bytes(&wav).unwrap().frames() > 0);
    remote.delete_mix(track.clone(), take.clone(), mix.mix.id).await.unwrap();
    assert!(remote.mixes(track, take).await.unwrap().is_empty());
}

#[tokio::test]
async fn deleting_a_take_deletes_its_mixes_and_their_files() {
    let api = TestApi::new();
    let (track, take) = track_with_take(&api).await;
    let mix = request(&api, &track, &take, with(mix_request(), "wav", json!(true))).await;
    run_jobs(&api);
    let dir = api.dir.path().join("tracks").join(&track).join("mixes");
    let id = mix["id"].as_str().unwrap();
    assert!(dir.join(format!("{id}.mp3")).exists());
    assert_eq!(api.del(&format!("/api/tracks/{track}/takes/{take}")).await.status, 204);
    assert!(!dir.join(format!("{id}.mp3")).exists() && !dir.join(format!("{id}.wav")).exists());
}
