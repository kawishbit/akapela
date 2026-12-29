//! Backup and restore, ported from tests/api/backup.test.ts. The Nuxt tests
//! could not restore through the route, which exited the process; here the
//! exit is `main`'s, so a whole restore goes through it.

mod harness;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use akapela_core::{Backend, BackupFile, RemoteBackend};
use axum::http::Method;
use harness::{TestApi, tone};
use serde_json::Value;

fn run_jobs(api: &TestApi) {
    while api.backend.runner().run_once(None).unwrap() {}
}

/// A Track that has finished importing, from real audio. Answers its id.
async fn imported_track(api: &TestApi, name: &str) -> String {
    let wav = akapela_dsp::wav::pcm16_bytes(&tone(0.2, 44_100, 2)).unwrap();
    let track = api.multipart(Method::POST, "/api/tracks", &[("file", Some(name), &wav)]).await;
    let id = track.json()["id"].as_str().unwrap().to_owned();
    run_jobs(api);
    id
}

async fn titles(api: &TestApi) -> Vec<String> {
    let mut titles: Vec<String> = api
        .get("/api/tracks")
        .await
        .json()
        .as_array()
        .unwrap()
        .iter()
        .map(|track| track["title"].as_str().unwrap().to_owned())
        .collect();
    titles.sort();
    titles
}

async fn restore(api: &TestApi, archive: &[u8], confirm: bool) -> harness::TestResponse {
    let confirm = confirm.to_string();
    api.multipart(
        Method::POST,
        "/api/backup/restore",
        &[("file", Some("akapela-backup.tar.gz"), archive), ("confirm", None, confirm.as_bytes())],
    )
    .await
}

fn code(response: &harness::TestResponse) -> Value {
    response.json()["data"]["code"].clone()
}

#[tokio::test]
async fn downloads_a_gzip_archive_named_for_the_day() {
    let api = TestApi::new();
    let res = api.get("/api/backup").await;
    assert_eq!(res.status, 200);
    assert_eq!(res.header("content-type"), Some("application/gzip"));
    let disposition = res.header("content-disposition").unwrap();
    assert!(disposition.starts_with("attachment; filename=\"akapela-backup-20"), "{disposition}");
    assert!(disposition.ends_with(".tar.gz\""), "{disposition}");
    assert_eq!(&res.body[..2], &[0x1f, 0x8b]);
    assert_eq!(res.header("content-length"), Some(res.body.len().to_string().as_str()));
}

#[tokio::test]
async fn restoring_with_no_file_is_refused() {
    let api = TestApi::new();
    let res = api.multipart(Method::POST, "/api/backup/restore", &[("confirm", None, b"true")]).await;
    assert_eq!(res.status, 400);
    assert_eq!(code(&res), "noFileUploaded");
    let res = api.post("/api/backup/restore", serde_json::json!({})).await;
    assert_eq!(res.status, 400);
    assert_eq!(code(&res), "noFileUploaded");
}

#[tokio::test]
async fn restoring_over_a_library_without_confirming_is_refused_and_changes_nothing() {
    let api = TestApi::new();
    imported_track(&api, "Mine.wav").await;
    let backup = TestApi::new().get("/api/backup").await.body;

    let res = restore(&api, &backup, false).await;
    assert_eq!(res.status, 409);
    assert_eq!(code(&res), "restoreNeedsConfirmation");
    assert_eq!(titles(&api).await, ["Mine"]);
}

#[tokio::test]
async fn an_empty_library_restores_without_confirming() {
    let source = TestApi::new();
    imported_track(&source, "Theirs.wav").await;
    let backup = source.get("/api/backup").await.body;

    let api = TestApi::new();
    let res = restore(&api, &backup, false).await;
    assert_eq!(res.status, 202, "{:?}", String::from_utf8_lossy(&res.body));
    assert_eq!(titles(&api).await, ["Theirs"]);
}

#[tokio::test]
async fn restoring_a_file_that_is_not_a_backup_fails_before_anything_is_touched() {
    let api = TestApi::new();
    imported_track(&api, "Mine.wav").await;
    let res = restore(&api, b"not a backup archive", true).await;
    assert_eq!(res.status, 400);
    assert_eq!(code(&res), "invalidBackup");
    assert_eq!(titles(&api).await, ["Mine"]);
    assert!(!api.dir.path().join(".restore-upload.tar.gz").exists());
}

#[tokio::test]
async fn a_confirmed_restore_replaces_the_library_and_the_server_carries_on() {
    let source = TestApi::new();
    let id = imported_track(&source, "Theirs.wav").await;
    source.post("/api/queue", serde_json::json!({ "trackId": id, "singerName": "Sara" })).await;
    let backing = source.get(&format!("/api/tracks/{id}/backing")).await.body;
    let backup = source.get("/api/backup").await.body;

    let api = TestApi::new();
    imported_track(&api, "Mine.wav").await;
    let res = restore(&api, &backup, true).await;
    assert_eq!(res.status, 202);
    // No supervisor here: the Library was reopened in place, and nothing restarts.
    assert_eq!(res.json()["restarting"], false);

    assert_eq!(titles(&api).await, ["Theirs"]);
    assert_eq!(api.get(&format!("/api/tracks/{id}/backing")).await.body, backing);
    assert_eq!(api.get("/api/queue").await.json()[0]["singerName"], "Sara");
    assert!(!api.dir.path().join(".restore-upload.tar.gz").exists());
    assert!(!api.dir.path().join(".restore-staging").exists());
    // A Job asked for now runs against the restored Library.
    imported_track(&api, "After.wav").await;
    assert_eq!(titles(&api).await, ["After", "Theirs"]);
}

#[tokio::test]
async fn under_a_supervisor_the_server_says_it_is_restarting_and_asks_to() {
    let calls = Arc::new(AtomicUsize::new(0));
    let api = TestApi::new().with_after_restore({
        let calls = calls.clone();
        move || {
            calls.fetch_add(1, Ordering::SeqCst);
        }
    });
    let backup = TestApi::new().get("/api/backup").await.body;
    let res = restore(&api, &backup, true).await;
    assert_eq!(res.status, 202);
    assert_eq!(res.json()["restarting"], true);
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // A refused restore asks for nothing.
    restore(&api, b"nope", true).await;
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

/// What node-tar wrote for the Nuxt app: ustar headers, a folder entry for
/// each folder, and the database already checkpointed.
fn nuxt_style_archive(from: &std::path::Path) -> Vec<u8> {
    let mut archive = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default()));
    let append_file = |archive: &mut tar::Builder<_>, name: &str, bytes: &[u8]| {
        let mut header = tar::Header::new_ustar();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_mode(0o644);
        header.set_size(bytes.len() as u64);
        header.set_cksum();
        archive.append_data(&mut header, name, bytes).unwrap();
    };
    append_file(&mut archive, "akapela.db", &std::fs::read(from.join("akapela.db")).unwrap());
    let tracks = from.join("tracks");
    let directory = |archive: &mut tar::Builder<_>, name: &str| {
        let mut header = tar::Header::new_ustar();
        header.set_entry_type(tar::EntryType::Directory);
        header.set_mode(0o755);
        header.set_size(0);
        header.set_cksum();
        archive.append_data(&mut header, name, std::io::empty()).unwrap();
    };
    directory(&mut archive, "tracks/");
    for track in std::fs::read_dir(&tracks).unwrap() {
        let track = track.unwrap();
        let id = track.file_name().into_string().unwrap();
        directory(&mut archive, &format!("tracks/{id}/"));
        for file in std::fs::read_dir(track.path()).unwrap() {
            let file = file.unwrap();
            let name = format!("tracks/{id}/{}", file.file_name().into_string().unwrap());
            append_file(&mut archive, &name, &std::fs::read(file.path()).unwrap());
        }
    }
    archive.into_inner().unwrap().finish().unwrap()
}

#[tokio::test]
async fn a_backup_written_the_way_the_nuxt_app_wrote_them_restores() {
    let source = TestApi::new();
    let id = imported_track(&source, "From Nuxt.wav").await;
    // The checkpoint the Nuxt app made before archiving.
    drop(source.get("/api/backup").await);
    let archive = nuxt_style_archive(source.dir.path());

    let api = TestApi::new();
    assert_eq!(restore(&api, &archive, true).await.status, 202);
    assert_eq!(titles(&api).await, ["From Nuxt"]);
    let backing = api.get(&format!("/api/tracks/{id}/backing")).await;
    assert_eq!(backing.status, 200);
    assert_eq!(backing.body, source.get(&format!("/api/tracks/{id}/backing")).await.body);
}

#[tokio::test]
async fn a_remote_device_downloads_a_backup_and_restores_it() {
    let source = TestApi::new();
    imported_track(&source, "Shared.wav").await;
    let source_remote = RemoteBackend::new(source.serve().await);
    let scratch = tempfile::tempdir().unwrap();
    let saved = scratch.path().join("backup.tar.gz");
    source_remote.save_backup(saved.clone()).await.unwrap();

    let api = TestApi::new();
    imported_track(&api, "Mine.wav").await;
    let remote = RemoteBackend::new(api.serve().await);
    let refused = remote.restore_backup(BackupFile::Path(saved.clone()), false).await.unwrap_err();
    assert_eq!(refused.code(), akapela_core::ErrorCode::restoreNeedsConfirmation);
    let outcome = remote.restore_backup(BackupFile::Path(saved), true).await.unwrap();
    assert!(!outcome.restarting);
    assert_eq!(titles(&api).await, ["Shared"]);
}
