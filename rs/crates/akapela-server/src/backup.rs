//! Backup and restore: `GET /api/backup` and `POST /api/backup/restore`.
//!
//! A restore reopens the Library in place, so the Server carries on either
//! way. Where it runs under a supervisor, `main` also asks it to exit once
//! the answer is sent, so a fresh process starts on the restored files, as
//! the Nuxt Server did; the Web App waits for it to come back.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use akapela_core::api::paths;
use akapela_core::{Backend, BackupFile, Error, ErrorCode, LocalBackend, RestoreOutcome};
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Multipart, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use tokio::io::AsyncWriteExt;

use crate::{ApiError, ApiResult};

/// What the Server does once a restore's answer is on its way: `main` exits,
/// for its supervisor to start it again on the restored files.
#[derive(Clone)]
pub struct AfterRestore(pub Arc<dyn Fn() + Send + Sync>);

pub fn routes() -> Router<LocalBackend> {
    Router::new()
        .route(paths::BACKUP, get(download))
        // A backup is the whole Library: no size limit.
        .route(paths::BACKUP_RESTORE, post(restore).layer(DefaultBodyLimit::disable()))
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Opens the file at `path` for reading and lets it go: it is gone once the
/// handle closes, however the download ends.
fn open_once(path: &Path) -> std::io::Result<std::fs::File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const GENERIC_READ: u32 = 0x8000_0000;
        const DELETE: u32 = 0x0001_0000;
        const SHARE_ALL: u32 = 0x1 | 0x2 | 0x4;
        const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
        std::fs::OpenOptions::new()
            .read(true)
            .access_mode(GENERIC_READ | DELETE)
            .share_mode(SHARE_ALL)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
            .open(path)
    }
    #[cfg(not(windows))]
    {
        let file = std::fs::File::open(path)?;
        std::fs::remove_file(path)?;
        Ok(file)
    }
}

/// A fresh name in the system's temp folder.
fn temp_path(stem: &str) -> PathBuf {
    std::env::temp_dir().join(format!("{stem}-{}-{}.tar.gz", std::process::id(), now_ms()))
}

/// The whole Library as a gzipped tar: the database and every Track's files, never `cache/`.
async fn download(State(backend): State<LocalBackend>) -> ApiResult<Response> {
    let path = temp_path("akapela-backup");
    if let Err(error) = backend.save_backup(path.clone()).await {
        let _ = std::fs::remove_file(&path);
        return Err(error.into());
    }
    let file = open_once(&path).map_err(Error::from)?;
    let length = file.metadata().map(|m| m.len()).ok();
    let body = Body::from_stream(tokio_util::io::ReaderStream::new(tokio::fs::File::from_std(file)));
    let name = akapela_core::backup_file_name(&akapela_core::utc_date(now_ms()));
    let mut response = (
        [
            (header::CONTENT_TYPE, "application/gzip".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\"")),
        ],
        body,
    )
        .into_response();
    if let Some(length) = length {
        response.headers_mut().insert(header::CONTENT_LENGTH, length.into());
    }
    Ok(response)
}

/// Replaces the Library with the backup uploaded under `file`. Over a Library
/// with a Track in it, only with `confirm` set to `true`. Answers 202.
async fn restore(
    State(backend): State<LocalBackend>,
    after: Option<Extension<AfterRestore>>,
    multipart: Result<Multipart, axum::extract::multipart::MultipartRejection>,
) -> ApiResult<Response> {
    let no_file = || ApiError(Error::new(ErrorCode::noFileUploaded, "No backup file uploaded"));
    let mut multipart = multipart.map_err(|_| no_file())?;
    // Beside the Library, so staging it is a read on the same disk.
    let upload = backend.library().dir().join(".restore-upload.tar.gz");
    let received = receive(&mut multipart, &upload).await;
    let outcome = match received {
        Ok((true, confirmed)) => {
            backend.restore_backup(BackupFile::Path(upload.clone()), confirmed).await.map_err(ApiError::from)
        }
        Ok((false, _)) => Err(no_file()),
        Err(error) => Err(error),
    };
    let _ = std::fs::remove_file(&upload);
    outcome?;
    let restarting = after.is_some();
    if let Some(Extension(after)) = after {
        (after.0)();
    }
    Ok((StatusCode::ACCEPTED, Json(RestoreOutcome { restarting })).into_response())
}

/// Writes the `file` part to `to` as it arrives. Answers whether there was
/// one, and whether `confirm` said `true`.
async fn receive(multipart: &mut Multipart, to: &Path) -> ApiResult<(bool, bool)> {
    let malformed = |e: axum::extract::multipart::MultipartError| ApiError(Error::invalid(e.body_text()));
    let (mut file_arrived, mut confirmed) = (false, false);
    while let Some(mut field) = multipart.next_field().await.map_err(malformed)? {
        match field.name() {
            Some("file") if field.file_name().is_some_and(|name| !name.is_empty()) => {
                let mut file = tokio::fs::File::create(to).await.map_err(Error::from)?;
                while let Some(chunk) = field.chunk().await.map_err(malformed)? {
                    file.write_all(&chunk).await.map_err(Error::from)?;
                }
                file.flush().await.map_err(Error::from)?;
                file_arrived = true;
            }
            Some("confirm") => confirmed = field.text().await.map_err(malformed)? == "true",
            _ => {}
        }
    }
    Ok((file_arrived, confirmed))
}
