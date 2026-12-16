//! Serves the web spike the way the real server will have to: with the
//! cross-origin isolation headers that give the page `SharedArrayBuffer`,
//! which the Rust AudioWorklet needs to share memory with the page.
//!
//! Usage: akapela-spike-server <web-dir> <backing.wav> [port]
//!   GET  /             the page and its wasm (from <web-dir>)
//!   GET  /backing.wav  the Backing Track
//!   POST /takes        saves the uploaded Take WAV to the temp directory

use std::path::PathBuf;

use axum::{Router, body::Bytes, http::HeaderValue, routing::post};
use tower_http::{services::{ServeDir, ServeFile}, set_header::SetResponseHeaderLayer};

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let web_dir = PathBuf::from(args.next().expect("usage: akapela-spike-server <web-dir> <backing.wav> [port]"));
    let backing = PathBuf::from(args.next().expect("missing <backing.wav>"));
    let port: u16 = args.next().map(|p| p.parse().expect("port")).unwrap_or(8080);

    let app = Router::new()
        .route_service("/backing.wav", ServeFile::new(backing))
        .route("/takes", post(save_take))
        .fallback_service(ServeDir::new(web_dir))
        .layer(SetResponseHeaderLayer::overriding(
            axum::http::header::HeaderName::from_static("cross-origin-opener-policy"),
            HeaderValue::from_static("same-origin"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            axum::http::header::HeaderName::from_static("cross-origin-embedder-policy"),
            HeaderValue::from_static("require-corp"),
        ));

    // Loopback only: a browser grants the microphone to http://localhost.
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.expect("bind");
    println!("http://localhost:{port}");
    axum::serve(listener, app).await.expect("serve");
}

async fn save_take(body: Bytes) -> String {
    let path = std::env::temp_dir().join("akapela-web-take.wav");
    match tokio::fs::write(&path, &body).await {
        Ok(()) => format!("{} ({} bytes)", path.display(), body.len()),
        Err(e) => format!("could not save: {e}"),
    }
}
