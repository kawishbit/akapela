//! Importing from a YouTube link, ported from tests/api/tracks.test.ts (the
//! `{ url }` half), tests/api/tools.test.ts and the YouTube path of
//! tests/unit/jobs/import-track.test.ts, with yt-dlp faked.

mod harness;

use std::sync::atomic::Ordering;

use akapela_core::{Backend, Error, ErrorCode, ImportState, JobState, RemoteBackend, SourceMetadata, TrackDetails};
use harness::{TestApi, tone};
use serde_json::json;

const LINK: &str = "https://youtu.be/dQw4w9WgXcQ";
const CANONICAL: &str = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";

fn run_jobs(api: &TestApi) {
    while api.backend.runner().run_once(None).unwrap() {}
}

/// A video yt-dlp will answer for: a second of tone, and its title and length.
fn video(api: &TestApi, title: &str, thumbnail: Option<&str>) {
    *api.sources.audio.lock().unwrap() = akapela_dsp::wav::pcm16_bytes(&tone(1.0, 44_100, 2)).unwrap();
    *api.sources.metadata.lock().unwrap() = SourceMetadata {
        title: title.into(),
        duration_ms: Some(1000),
        thumbnail_url: thumbnail.map(str::to_owned),
        song: None,
    };
}

#[tokio::test]
async fn a_pasted_link_becomes_a_track_titled_after_its_video() {
    let api = TestApi::new();
    let remote = RemoteBackend::new(api.serve().await);
    video(&api, "Rick Astley - Never Gonna Give You Up", Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hq.jpg"));

    let created = api.post("/api/tracks", json!({ "url": LINK })).await;
    assert_eq!(created.status, 201);
    let created = created.json();
    assert_eq!(created["title"], "youtu.be/dQw4w9WgXcQ");
    assert_eq!(created["sourceKind"], "youtube");
    assert_eq!(created["sourceRef"], CANONICAL);
    assert_eq!(created["importState"], "importing");
    assert_eq!(created["job"]["state"], "queued");

    run_jobs(&api);

    let track = &remote.tracks(String::new()).await.unwrap()[0];
    assert_eq!(track.track.title, "Rick Astley - Never Gonna Give You Up");
    assert_eq!(track.track.import_state, ImportState::Ready);
    assert_eq!(track.track.duration_ms, Some(1000));
    assert_eq!(track.job.as_ref().unwrap().state, JobState::Succeeded);
    // Metadata first, then the audio, both from the canonical link.
    assert_eq!(*api.sources.fetched.lock().unwrap(), vec![CANONICAL.to_owned(), CANONICAL.to_owned()]);
    // The thumbnail became the cover.
    assert_eq!(*api.images.requested.lock().unwrap(), vec!["https://i.ytimg.com/vi/dQw4w9WgXcQ/hq.jpg".to_owned()]);
    let cover = api.get(&format!("/api/tracks/{}/cover", track.track.id)).await;
    assert_eq!(cover.header("content-type"), Some("image/jpeg"));
    assert!(!track.track.cover_edited);
    // The Backing Track is there to sing over.
    assert_eq!(api.get(&format!("/api/tracks/{}/backing", track.track.id)).await.status, 200);
}

#[tokio::test]
async fn the_app_imports_a_link_through_its_backend_too() {
    let api = TestApi::new();
    let remote = RemoteBackend::new(api.serve().await);
    video(&api, "A Video", None);
    let created = remote.import_link(LINK.into()).await.unwrap();
    assert_eq!(created.track.source_ref, CANONICAL);
    run_jobs(&api);
    assert_eq!(remote.track(created.track.id).await.unwrap().import_state, ImportState::Ready);
    // A thumbnail-less video keeps its placeholder.
    assert!(api.images.requested.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_link_that_names_no_single_video_is_refused() {
    let api = TestApi::new();
    for body in [
        json!({ "url": "https://example.com/watch?v=dQw4w9WgXcQ" }),
        json!({ "url": "not a link" }),
        json!({ "url": 7 }),
        json!({}),
    ] {
        let refused = api.post("/api/tracks", body.clone()).await;
        assert_eq!(refused.status, 400, "{body}");
        assert_eq!(refused.json()["data"]["code"], "invalidYoutubeUrl", "{body}");
    }
    assert!(api.library().tracks().unwrap().is_empty());
}

#[tokio::test]
async fn a_classified_yt_dlp_failure_fails_the_import_with_its_code() {
    let api = TestApi::new();
    let remote = RemoteBackend::new(api.serve().await);
    *api.sources.metadata_error.lock().unwrap() =
        Some(Error::new(ErrorCode::videoUnavailable, "ERROR: [youtube] dQw4w9WgXcQ: Video unavailable"));
    let id = remote.import_link(LINK.into()).await.unwrap().track.id;
    run_jobs(&api);

    let failed = remote.track_with_job(id.clone()).await.unwrap();
    assert_eq!(failed.track.import_state, ImportState::Failed);
    let job = failed.job.unwrap();
    assert_eq!(job.error_code, Some(ErrorCode::videoUnavailable));
    assert!(job.error.unwrap().contains("Video unavailable"));

    // Retried once YouTube answers, it imports.
    *api.sources.metadata_error.lock().unwrap() = None;
    video(&api, "Back Again", None);
    remote.retry_import(id.clone(), None).await.unwrap();
    run_jobs(&api);
    let track = remote.track(id).await.unwrap();
    assert_eq!((track.import_state, track.title.as_str()), (ImportState::Ready, "Back Again"));
}

#[tokio::test]
async fn a_title_or_cover_the_singer_set_survives_a_retried_import() {
    let api = TestApi::new();
    let remote = RemoteBackend::new(api.serve().await);
    video(&api, "Video Title", Some("https://i.ytimg.com/a.jpg"));
    *api.sources.download_error.lock().unwrap() = Some(Error::new(ErrorCode::ytDlpFailed, "ERROR: HTTP Error 403"));
    let id = remote.import_link(LINK.into()).await.unwrap().track.id;
    run_jobs(&api);
    let failed = remote.track_with_job(id.clone()).await.unwrap();
    assert_eq!(failed.track.import_state, ImportState::Failed);
    assert_eq!(failed.job.unwrap().error_code, Some(ErrorCode::ytDlpFailed));
    // The metadata landed before the download failed.
    assert_eq!(failed.track.title, "Video Title");

    remote.save_track_details(id.clone(), TrackDetails { title: "My Title".into(), artist: None }).await.unwrap();
    let png = [&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A][..], &[0; 16]].concat();
    remote.replace_cover(id.clone(), png.clone()).await.unwrap();
    *api.sources.download_error.lock().unwrap() = None;
    remote.retry_import(id.clone(), None).await.unwrap();
    run_jobs(&api);

    let track = remote.track(id.clone()).await.unwrap();
    assert_eq!((track.import_state, track.title.as_str()), (ImportState::Ready, "My Title"));
    assert_eq!(api.get(&format!("/api/tracks/{id}/cover")).await.body, png);
}

#[test]
fn cancelling_a_download_removes_the_half_imported_track() {
    let api = TestApi::new();
    video(&api, "Long Video", None);
    api.sources.hold.store(true, Ordering::SeqCst);
    let track = api.library().start_youtube(LINK).unwrap();
    let job = track.job.unwrap().id;

    let runner = api.backend.runner().clone();
    let running = std::thread::spawn(move || runner.run_once(None).unwrap());
    // Wait for the download to start: it reports halfway before it holds.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while api.library().job(&job).unwrap().progress < 30 {
        assert!(std::time::Instant::now() < deadline, "the download never started");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let cancelled = api.backend.runner().cancel(&job).unwrap();
    assert!(running.join().unwrap());

    assert_eq!(cancelled.state, JobState::Cancelled);
    assert!(api.library().tracks().unwrap().is_empty());
    assert!(!api.library().track_dir(&track.track.id).exists());
}

#[tokio::test]
async fn settings_offer_an_update_only_where_akapela_keeps_its_own_yt_dlp() {
    let api = TestApi::new();
    let remote = RemoteBackend::new(api.serve().await);
    assert_eq!(api.get("/api/settings").await.json()["ytDlpUpdatable"], false);
    let refused = api.post("/api/tools/yt-dlp", json!({})).await;
    assert_eq!((refused.status.as_u16(), refused.json()["data"]["code"].clone()), (409, json!("ytDlpNotManaged")));
    assert_eq!(remote.update_yt_dlp().await.unwrap_err().code(), ErrorCode::ytDlpNotManaged);

    api.sources.updatable.store(true, Ordering::SeqCst);
    assert!(remote.lyrics_settings().await.unwrap().yt_dlp_updatable);
    let updated = api.post("/api/tools/yt-dlp", json!({})).await;
    assert_eq!((updated.status.as_u16(), updated.json()), (200, json!({ "version": "2099.01.01" })));
    assert_eq!(remote.update_yt_dlp().await.unwrap(), "2099.01.01");
}
