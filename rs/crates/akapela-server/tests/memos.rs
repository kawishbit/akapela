//! The Memo routes (#101). New in the Rust app, so there is no Nuxt test to
//! port; the last tests go through a Remote backend, as a phone Connected to
//! the Server would, and through a backup.

mod harness;

use akapela_core::{Backend, MemoMeta, MemoSound, MemoUpdate, RemoteBackend};
use axum::http::Method;
use harness::{TestApi, tone};
use serde_json::{Value, json};

fn run_jobs(api: &TestApi) {
    while api.backend.runner().run_once(None).unwrap() {}
}

fn recording(seconds: f32) -> Vec<u8> {
    let mut audio = tone(seconds, 48_000, 1);
    audio.channels = 1;
    akapela_dsp::wav::to_bytes(&audio).unwrap()
}

async fn create(api: &TestApi, meta: Value, seconds: f32) -> harness::TestResponse {
    let meta = meta.to_string();
    let wav = recording(seconds);
    api.multipart(Method::POST, "/api/memos", &[("file", Some("memo.wav"), &wav), ("meta", None, meta.as_bytes())])
        .await
}

async fn memo_id(api: &TestApi, name: &str) -> String {
    let res = create(api, json!({ "name": name }), 1.0).await;
    assert_eq!(res.status, 201, "{:?}", String::from_utf8_lossy(&res.body));
    res.json()["id"].as_str().unwrap().to_owned()
}

fn code(response: &harness::TestResponse) -> Value {
    response.json()["data"]["code"].clone()
}

fn names(list: &Value) -> Vec<&str> {
    list.as_array().unwrap().iter().map(|memo| memo["name"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn a_recording_becomes_a_memo_kept_dry_with_its_sound() {
    let api = TestApi::new();
    let sound = MemoSound { reverb_amount: 25, ..MemoSound::default() };
    let res = create(&api, json!({ "name": "Tue 29 Dec, 21:04", "note": "verse idea", "sound": sound }), 1.5).await;
    assert_eq!(res.status, 201);
    let memo = res.json();
    assert_eq!(memo["name"], "Tue 29 Dec, 21:04");
    assert_eq!(memo["note"], "verse idea");
    assert_eq!(memo["durationMs"], 1_500);
    assert_eq!(memo["trimStartMs"], 0);
    assert_eq!(memo["trimEndMs"], Value::Null);
    assert_eq!(memo["sound"]["reverbAmount"], 25);
    assert_eq!(memo["job"], Value::Null);

    let id = memo["id"].as_str().unwrap();
    let audio = api.get(&format!("/api/memos/{id}/audio")).await;
    assert_eq!(audio.status, 200);
    assert_eq!(audio.header("content-type"), Some("audio/wav"));
    let dry = akapela_dsp::wav::read_bytes(&audio.body).unwrap();
    assert_eq!((dry.channels, dry.sample_rate, dry.frames()), (1, 48_000, 72_000));
}

#[tokio::test]
async fn a_memo_needs_audio_and_a_name() {
    let api = TestApi::new();
    let res = api.multipart(Method::POST, "/api/memos", &[("meta", None, br#"{"name":"x"}"#)]).await;
    assert_eq!((res.status.as_u16(), code(&res)), (400, json!("noFileUploaded")));
    assert_eq!(create(&api, json!({ "name": " " }), 1.0).await.status, 400);
    let res = api
        .multipart(
            Method::POST,
            "/api/memos",
            &[("file", Some("memo.wav"), b"not audio"), ("meta", None, br#"{"name":"x"}"#)],
        )
        .await;
    assert_eq!(code(&res), "audioUndecodable");
}

#[tokio::test]
async fn the_list_is_newest_first_and_searched_by_name_or_note() {
    let api = TestApi::new();
    memo_id(&api, "Warm-up scales").await;
    create(&api, json!({ "name": "Hook idea", "note": "the bridge in D" }), 0.5).await;
    assert_eq!(names(&api.get("/api/memos").await.json()), ["Hook idea", "Warm-up scales"]);
    assert_eq!(names(&api.get("/api/memos?q=BRIDGE").await.json()), ["Hook idea"]);
    assert_eq!(names(&api.get("/api/memos?q=warm").await.json()), ["Warm-up scales"]);
    assert!(names(&api.get("/api/memos?q=chorus").await.json()).is_empty());
}

#[tokio::test]
async fn renaming_noting_trimming_and_shaping_change_only_what_is_sent() {
    let api = TestApi::new();
    let id = memo_id(&api, "Idea").await;
    let path = format!("/api/memos/{id}");
    let res = api.put(&path, json!({ "name": "Chorus idea", "note": "faster" })).await;
    assert_eq!((res.json()["name"].clone(), res.json()["note"].clone()), (json!("Chorus idea"), json!("faster")));
    let res = api.put(&path, json!({ "trimStartMs": 200, "trimEndMs": 800 })).await;
    assert_eq!((res.json()["trimStartMs"].clone(), res.json()["trimEndMs"].clone()), (json!(200), json!(800)));
    let sound = MemoSound { pitch_semitones: 3, ..MemoSound::default() };
    let res = api.put(&path, json!({ "sound": sound })).await;
    assert_eq!(res.json()["sound"]["pitchSemitones"], 3);
    assert_eq!(res.json()["name"], "Chorus idea");
    assert_eq!(res.json()["trimEndMs"], 800);

    for bad in [
        json!({}),
        json!({ "name": "" }),
        json!({ "trimStartMs": 900 }),
        json!({ "trimEndMs": 5_000 }),
        json!({ "sound": { "pitchOn": true } }),
    ] {
        assert_eq!(api.put(&path, bad.clone()).await.status, 400, "{bad}");
    }
    // The end put back at the end of the recording.
    assert_eq!(api.put(&path, json!({ "trimEndMs": null })).await.json()["trimEndMs"], Value::Null);
    assert_eq!(api.put("/api/memos/nope", json!({ "name": "x" })).await.status, 404);
}

#[tokio::test]
async fn deleting_a_memo_takes_its_files_with_it() {
    let api = TestApi::new();
    let id = memo_id(&api, "Gone soon").await;
    assert_eq!(api.del(&format!("/api/memos/{id}")).await.status, 204);
    assert_eq!(api.get(&format!("/api/memos/{id}")).await.status, 404);
    assert_eq!(code(&api.get(&format!("/api/memos/{id}/audio")).await), "memoNotFound");
    assert!(!api.dir.path().join("memos").join(&id).exists());
    assert_eq!(api.del(&format!("/api/memos/{id}")).await.status, 404);
}

#[tokio::test]
async fn an_export_is_a_light_job_on_the_jobs_page_that_downloads_named_for_its_memo() {
    let api = TestApi::new();
    let id = memo_id(&api, "Hook: v2").await;
    api.put(&format!("/api/memos/{id}"), json!({ "trimStartMs": 250 })).await;
    let export = format!("/api/memos/{id}/export");
    assert_eq!(code(&api.get(&export).await), "memoNotExported");

    let res = api.post(&export, json!({ "format": "mp3" })).await;
    assert_eq!(res.status, 202);
    assert_eq!(res.json()["exportFormat"], "mp3");
    assert_eq!(res.json()["job"]["type"], "exportMemo");
    let jobs = api.get("/api/jobs").await.json();
    let row = jobs.as_array().unwrap().iter().find(|row| row["type"] == "exportMemo").unwrap().clone();
    assert_eq!(
        (row["lane"].clone(), row["memo"]["name"].clone(), row["track"].clone()),
        (json!("light"), json!("Hook: v2"), Value::Null)
    );

    run_jobs(&api);
    let memo = api.get(&format!("/api/memos/{id}")).await.json();
    assert_eq!(memo["job"]["state"], "succeeded");
    assert!(memo["exportedAt"].is_i64());
    let file = api.get(&export).await;
    assert_eq!(file.status, 200);
    assert_eq!(file.header("content-type"), Some("audio/mpeg"));
    let disposition = file.header("content-disposition").unwrap();
    assert!(disposition.starts_with("attachment; filename=\"Hook- v2.mp3\""), "{disposition}");
    let exported = akapela_core::decode::bytes(file.body.clone()).unwrap();
    assert!((exported.seconds() - 0.75).abs() < 0.06, "{}", exported.seconds());

    // In the singer's Audio Format when none is picked; a bad one is refused.
    api.put("/api/settings", json!({ "audioFormat": "flac" })).await;
    assert_eq!(api.post(&export, json!({})).await.json()["exportFormat"], "flac");
    assert_eq!(api.post(&export, json!({ "format": "ogg" })).await.status, 400);
}

#[tokio::test]
async fn memo_presets_ship_four_and_the_singers_own_can_be_saved_and_deleted() {
    let api = TestApi::new();
    assert_eq!(names(&api.get("/api/memo-presets").await.json()), ["Warm", "Bright", "Telephone", "Hall"]);
    let sound = MemoSound { pitch_semitones: -7, ..MemoSound::default() };
    let res = api.post("/api/memo-presets", json!({ "name": "Robot", "sound": sound })).await;
    assert_eq!(res.status, 201);
    let id = res.json()["id"].as_str().unwrap().to_owned();
    let res = api.post("/api/memo-presets", json!({ "name": "robot", "sound": sound })).await;
    assert_eq!((res.status.as_u16(), code(&res)), (409, json!("memoPresetNameTaken")));
    assert_eq!(api.post("/api/memo-presets", json!({ "name": "x" })).await.status, 400);
    // Kept apart from the Track Presets.
    assert!(!names(&api.get("/api/presets").await.json()).contains(&"Robot"));
    let res = api.del("/api/memo-presets/memo-preset-hall").await;
    assert_eq!((res.status.as_u16(), code(&res)), (409, json!("memoPresetBuiltIn")));
    assert_eq!(api.del(&format!("/api/memo-presets/{id}")).await.status, 204);
    assert_eq!(api.del(&format!("/api/memo-presets/{id}")).await.status, 404);
}

#[tokio::test]
async fn a_memo_recorded_on_a_connected_device_plays_on_another() {
    let api = TestApi::new();
    let phone = RemoteBackend::new(api.serve().await);
    let tv = RemoteBackend::new(api.serve().await);
    let mut audio = tone(1.0, 44_100, 1);
    audio.channels = 1;
    let meta = MemoMeta { name: "From the phone".into(), note: String::new(), sound: MemoSound::default() };
    let made = phone.create_memo(meta, audio.clone()).await.unwrap().memo;
    let listed = tv.memos(String::new()).await.unwrap();
    assert_eq!(listed[0].memo.id, made.id);
    let heard = tv.memo_audio(made.id.clone()).await.unwrap();
    assert_eq!((heard.sample_rate, heard.channels, heard.frames()), (44_100, 1, audio.frames()));
    let renamed = tv
        .update_memo(made.id.clone(), MemoUpdate { name: Some("Renamed".into()), ..MemoUpdate::default() })
        .await
        .unwrap();
    assert_eq!(renamed.memo.name, "Renamed");
    let asked = tv.export_memo(made.id.clone(), Some(akapela_core::AudioFormat::Wav)).await.unwrap();
    assert!(asked.job.is_some());
    run_jobs(&api);
    let bytes = phone.memo_export(made.id.clone()).await.unwrap();
    assert_eq!(akapela_dsp::wav::read_bytes(&bytes).unwrap().channels, 2);
    let presets = phone.memo_presets().await.unwrap();
    assert_eq!(presets.len(), 4);
    phone.delete_memo(made.id.clone()).await.unwrap();
    assert!(tv.memos(String::new()).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_backup_with_memos_restores_them() {
    let source = TestApi::new();
    let id = memo_id(&source, "Keep me").await;
    source.put(&format!("/api/memos/{id}"), json!({ "trimStartMs": 100 })).await;
    let dry = source.get(&format!("/api/memos/{id}/audio")).await.body;
    let backup = source.get("/api/backup").await.body;

    let api = TestApi::new();
    memo_id(&api, "Replaced").await;
    let confirm = b"true";
    let res = api
        .multipart(
            Method::POST,
            "/api/backup/restore",
            &[("file", Some("akapela-backup.tar.gz"), &backup), ("confirm", None, confirm)],
        )
        .await;
    assert_eq!(res.status, 202, "{:?}", String::from_utf8_lossy(&res.body));
    assert_eq!(names(&api.get("/api/memos").await.json()), ["Keep me"]);
    assert_eq!(api.get(&format!("/api/memos/{id}")).await.json()["trimStartMs"], 100);
    assert_eq!(api.get(&format!("/api/memos/{id}/audio")).await.body, dry);
}
