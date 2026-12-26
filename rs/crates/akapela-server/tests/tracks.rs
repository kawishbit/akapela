//! The Library page's routes, ported from tests/api/tracks.test.ts and
//! track-editing.test.ts, through a Remote backend so both ends of each
//! request are the ones the App uses.

mod harness;

use akapela_core::{Backend, ErrorCode, ImportState, JobState, RemoteBackend, TrackDetails};
use harness::{TestApi, tone};

fn wav(seconds: f32) -> Vec<u8> {
    akapela_dsp::wav::pcm16_bytes(&tone(seconds, 48_000, 2)).unwrap()
}

fn png() -> Vec<u8> {
    [&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A][..], &[0; 16]].concat()
}

fn run_jobs(api: &TestApi) {
    while api.backend.runner().run_once(None).unwrap() {}
}

#[tokio::test]
async fn an_uploaded_file_becomes_a_track_once_its_import_has_run() {
    let api = TestApi::new();
    let remote = RemoteBackend::new(api.serve().await);

    let uploaded = remote.upload("Yesterday.wav".into(), wav(1.0)).await.unwrap();
    assert_eq!(uploaded.track.title, "Yesterday");
    assert_eq!(uploaded.track.import_state, ImportState::Importing);
    assert_eq!(uploaded.job.as_ref().unwrap().state, JobState::Queued);

    run_jobs(&api);

    let listed = remote.tracks(String::new()).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].track.import_state, ImportState::Ready);
    assert_eq!(listed[0].track.duration_ms, Some(1000));
    assert_eq!(listed[0].job.as_ref().unwrap().state, JobState::Succeeded);
    let one = api.get(&format!("/api/tracks/{}", uploaded.track.id)).await.json();
    assert_eq!(one["job"]["state"], "succeeded");
    assert_eq!(one["separationJobId"], serde_json::Value::Null);
}

#[tokio::test]
async fn an_upload_that_is_not_audio_akapela_imports_is_refused() {
    let api = TestApi::new();
    let remote = RemoteBackend::new(api.serve().await);
    let refused = remote.upload("notes.txt".into(), b"hello".to_vec()).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::unsupportedUpload);
    let empty = api
        .request(axum::http::Method::POST, "/api/tracks", &[("content-type", "multipart/form-data; boundary=x")], None)
        .await;
    assert_eq!(empty.status, 400);
    assert!(remote.tracks(String::new()).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_track_is_renamed_and_given_cover_art_which_is_then_served() {
    let api = TestApi::new();
    let remote = RemoteBackend::new(api.serve().await);
    let id = remote.upload("song.wav".into(), wav(0.5)).await.unwrap().track.id;

    let while_importing = remote.replace_cover(id.clone(), png()).await.unwrap_err();
    assert_eq!(while_importing.code(), ErrorCode::coverWhileImporting);
    run_jobs(&api);

    let renamed = remote
        .save_track_details(id.clone(), TrackDetails { title: "Hey Jude".into(), artist: Some("The Beatles".into()) })
        .await
        .unwrap();
    assert_eq!((renamed.track.title.as_str(), renamed.track.artist.as_deref()), ("Hey Jude", Some("The Beatles")));
    let field = remote.poster_field(id.clone()).await.unwrap().expect("a placeholder has a field");
    assert!(field.color.starts_with("rgb(") && field.edge.is_none());
    let placeholder = api.get(&format!("/api/tracks/{id}/cover")).await;
    assert_eq!(placeholder.header("content-type"), Some("image/svg+xml"));
    assert!(String::from_utf8_lossy(&placeholder.body).contains(">H</text>"));

    let invalid = api.put(&format!("/api/tracks/{id}/details"), serde_json::json!({ "title": "  " })).await;
    assert_eq!(invalid.json()["data"]["code"], "invalidRequest");

    let refused = remote.replace_cover(id.clone(), b"<svg/>".to_vec()).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::unsupportedCover);
    let covered = remote.replace_cover(id.clone(), png()).await.unwrap();
    assert!(covered.track.cover_edited);
    let served = api.get(&format!("/api/tracks/{id}/cover")).await;
    assert_eq!(served.header("content-type"), Some("image/png"));
    assert_eq!(served.body, png());
    // Not a PNG anything can decode, so there is no field to paint.
    assert_eq!(remote.poster_field(id).await.unwrap(), None);
}

#[tokio::test]
async fn a_failed_import_is_retried_and_anything_else_is_not() {
    let api = TestApi::new();
    let remote = RemoteBackend::new(api.serve().await);
    let id = remote.upload("broken.mp3".into(), b"not audio".to_vec()).await.unwrap().track.id;
    assert_eq!(remote.retry_import(id.clone(), None).await.unwrap_err().code(), ErrorCode::notRetryable);
    run_jobs(&api);
    let failed = &remote.tracks(String::new()).await.unwrap()[0];
    assert_eq!(failed.track.import_state, ImportState::Failed);
    assert_eq!(failed.job.as_ref().unwrap().error_code, Some(ErrorCode::audioUndecodable));

    let retried = remote.retry_import(id, None).await.unwrap();
    assert_eq!(retried.track.import_state, ImportState::Importing);
}

#[tokio::test]
async fn deleting_a_track_takes_its_jobs_and_files() {
    let api = TestApi::new();
    let remote = RemoteBackend::new(api.serve().await);
    let id = remote.upload("song.wav".into(), wav(0.5)).await.unwrap().track.id;
    run_jobs(&api);
    let dir = api.library().track_dir(&id);
    assert!(dir.exists());

    remote.delete_track(id.clone()).await.unwrap();

    assert!(!dir.exists());
    assert!(remote.list_jobs().await.unwrap().is_empty());
    assert_eq!(remote.delete_track(id).await.unwrap_err().code(), ErrorCode::trackNotFound);
}
