//! Streaming a file from the data directory with HTTP range support, so a
//! client can seek within a Backing Track and fetch it for decoding. Files
//! are only ever reached through here, never served as static assets.

use std::path::Path;

use akapela_core::api::ErrorBody;
use akapela_core::{CodedFailure, Error, ErrorCode};
use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use crate::ApiError;

/// A single `bytes=start-end` range, inclusive, read against a file size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Range {
    Bytes { start: u64, end: u64 },
    Unsatisfiable,
}

/// The range a `Range` header asks for, or `None` for the whole file,
/// which is also what a header this does not understand gets.
pub fn parse_range(header: Option<&str>, size: u64) -> Option<Range> {
    let spec = header?.trim().strip_prefix("bytes=")?;
    let (start_text, end_text) = spec.split_once('-')?;
    let digits = |text: &str| text.chars().all(|c| c.is_ascii_digit());
    if !digits(start_text) || !digits(end_text) || (start_text.is_empty() && end_text.is_empty()) {
        return None;
    }
    let number = |text: &str| text.parse::<u64>().unwrap_or(u64::MAX);
    let (start, end) = if start_text.is_empty() {
        // A suffix range: the last N bytes.
        let suffix = number(end_text);
        if suffix == 0 {
            return Some(Range::Unsatisfiable);
        }
        (size.saturating_sub(suffix), size.wrapping_sub(1))
    } else {
        let end = if end_text.is_empty() { size.wrapping_sub(1) } else { number(end_text).min(size.wrapping_sub(1)) };
        (number(start_text), end)
    };
    if size == 0 || start >= size || start > end {
        return Some(Range::Unsatisfiable);
    }
    Some(Range::Bytes { start, end })
}

/// The file at `path`, whole or the range the request asked for.
pub async fn send_file(path: &Path, content_type: &str, request: &HeaderMap) -> Result<Response, ApiError> {
    let not_found = || ApiError(Error::new(ErrorCode::fileNotFound, "File not found"));
    let metadata = tokio::fs::metadata(path).await.map_err(|_| not_found())?;
    if !metadata.is_file() {
        return Err(not_found());
    }
    let size = metadata.len();
    let range = parse_range(request.get(header::RANGE).and_then(|value| value.to_str().ok()), size);

    let mut headers = HeaderMap::new();
    if range == Some(Range::Unsatisfiable) {
        headers.insert(header::CONTENT_RANGE, value(&format!("bytes */{size}")));
        let body = ErrorBody {
            status_code: 416,
            status_message: "Range not satisfiable".into(),
            data: CodedFailure::new(ErrorCode::invalidRequest),
        };
        return Ok((StatusCode::RANGE_NOT_SATISFIABLE, headers, axum::Json(body)).into_response());
    }

    headers.insert(header::CONTENT_TYPE, value(content_type));
    headers.insert(header::ACCEPT_RANGES, value("bytes"));
    headers.insert(header::CACHE_CONTROL, value("private, no-cache"));
    let mut file = tokio::fs::File::open(path).await.map_err(|_| not_found())?;
    let (status, start, length) = match range {
        Some(Range::Bytes { start, end }) => {
            headers.insert(header::CONTENT_RANGE, value(&format!("bytes {start}-{end}/{size}")));
            (StatusCode::PARTIAL_CONTENT, start, end - start + 1)
        }
        _ => (StatusCode::OK, 0, size),
    };
    headers.insert(header::CONTENT_LENGTH, value(&length.to_string()));
    file.seek(std::io::SeekFrom::Start(start)).await.map_err(|e| ApiError(e.into()))?;
    let body = Body::from_stream(tokio_util::io::ReaderStream::new(file.take(length)));
    Ok((status, headers, body).into_response())
}

fn value(text: &str) -> HeaderValue {
    HeaderValue::from_str(text).expect("a header value made here is ASCII")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_read_as_the_nuxt_server_read_them() {
        let bytes = |start, end| Some(Range::Bytes { start, end });
        assert_eq!(parse_range(None, 100), None);
        assert_eq!(parse_range(Some("bytes=0-9"), 100), bytes(0, 9));
        assert_eq!(parse_range(Some("bytes=90-"), 100), bytes(90, 99));
        assert_eq!(parse_range(Some("bytes=90-500"), 100), bytes(90, 99));
        assert_eq!(parse_range(Some("bytes=-10"), 100), bytes(90, 99));
        assert_eq!(parse_range(Some("bytes=-500"), 100), bytes(0, 99));
        assert_eq!(parse_range(Some("bytes=-0"), 100), Some(Range::Unsatisfiable));
        assert_eq!(parse_range(Some("bytes=100-"), 100), Some(Range::Unsatisfiable));
        assert_eq!(parse_range(Some("bytes=9-3"), 100), Some(Range::Unsatisfiable));
        assert_eq!(parse_range(Some("bytes=-"), 100), None);
        assert_eq!(parse_range(Some("items=0-9"), 100), None);
        assert_eq!(parse_range(Some("bytes=0-9,20-29"), 100), None);
    }
}
