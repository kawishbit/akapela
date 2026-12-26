//! The seam every feature slice plugs into, end to end: the version route,
//! refusals in the Nuxt shape, Range streaming, and the Track list through
//! Local, the routes, and Remote.

mod harness;

use akapela_core::{Adjustments, Backend, ErrorCode, RemoteBackend, TrackId};
use harness::{TestApi, tone};
use serde_json::json;

#[tokio::test]
async fn says_it_is_an_akapela_and_which_release() {
    let api = TestApi::new();
    let res = api.get("/api/version").await;
    assert_eq!(res.status, 200);
    assert_eq!(res.json(), json!({ "app": "akapela", "version": akapela_core::api::VERSION }));
}

#[tokio::test]
async fn a_refusal_carries_a_code_beside_its_english() {
    let api = TestApi::new();
    let res = api.get("/api/tracks/nope").await;
    assert_eq!(res.status, 404);
    let body = res.json();
    assert_eq!(body["statusMessage"], "Track not found");
    assert_eq!(body["data"], json!({ "code": "trackNotFound", "params": {} }));
}

#[tokio::test]
async fn a_malformed_request_shares_a_code_its_english_saying_what_was_wrong() {
    let api = TestApi::new();
    let track = api.library().import_audio("Song", "song.wav", tone(0.5, 44_100, 1)).unwrap();
    let res = api.put(&format!("/api/tracks/{}/adjustments", track.id), json!({ "tempoPercent": 300 })).await;
    assert_eq!(res.status, 400);
    let body = res.json();
    assert_eq!(body["data"]["code"], "invalidRequest");
    assert_eq!(body["statusMessage"], akapela_core::INVALID_ADJUSTMENTS_MESSAGE);
}

#[tokio::test]
async fn range_requests_return_206_with_the_right_bytes() {
    let api = TestApi::new();
    let track = api.library().import_audio("Song", "song.wav", tone(0.5, 44_100, 1)).unwrap();
    let path = format!("/api/tracks/{}/backing", track.id);
    let whole = api.get(&path).await;
    assert_eq!(whole.status, 200);
    assert_eq!(whole.header("accept-ranges"), Some("bytes"));
    assert_eq!(whole.header("content-type"), Some("audio/wav"));
    let size = whole.body.len();
    assert_eq!(whole.header("content-length"), Some(size.to_string().as_str()));

    let part = api.request(axum::http::Method::GET, &path, &[("range", "bytes=10-19")], None).await;
    assert_eq!(part.status, 206);
    assert_eq!(part.header("content-range"), Some(format!("bytes 10-19/{size}").as_str()));
    assert_eq!(part.body, whole.body[10..20]);

    let tail = api.request(axum::http::Method::GET, &path, &[("range", "bytes=-4")], None).await;
    assert_eq!((tail.status, tail.body.as_slice()), (axum::http::StatusCode::PARTIAL_CONTENT, &whole.body[size - 4..]));

    let beyond = api.request(axum::http::Method::GET, &path, &[("range", &format!("bytes={size}-"))], None).await;
    assert_eq!(beyond.status, 416);
    assert_eq!(beyond.header("content-range"), Some(format!("bytes */{size}").as_str()));
    assert_eq!(beyond.json()["data"]["code"], "invalidRequest");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_tracks_come_back_through_local_and_through_remote() {
    let api = TestApi::new();
    let first = api.library().import_audio("Yesterday", "yesterday.wav", tone(0.5, 44_100, 2)).unwrap();
    api.library().import_audio("Hello", "hello.wav", tone(0.25, 44_100, 1)).unwrap();
    let remote = RemoteBackend::new(api.serve().await);

    assert_eq!(remote.version().await.unwrap(), akapela_core::api::VersionInfo::this_build());
    let local_list = api.backend.tracks(String::new()).await.unwrap();
    assert_eq!(local_list.len(), 2);
    assert_eq!(remote.tracks(String::new()).await.unwrap(), local_list);
    assert_eq!(remote.tracks("yester".into()).await.unwrap(), api.backend.tracks("yester".into()).await.unwrap());
    assert_eq!(remote.track(first.id.clone()).await.unwrap(), api.backend.track(first.id.clone()).await.unwrap());

    let adjustments = Adjustments { pitch_semitones: 2, tempo_percent: 120, ..Adjustments::default() };
    let changed = remote.set_adjustments(first.id.clone(), adjustments).await.unwrap();
    assert_eq!(changed.adjustments, adjustments);
    assert_eq!(api.backend.track(first.id.clone()).await.unwrap(), changed);

    assert_eq!(remote.takes(first.id.clone()).await.unwrap(), vec![]);
    let backing = remote.backing(first.id.clone()).await.unwrap();
    assert_eq!((backing.sample_rate, backing.channels, backing.frames()), (44_100, 2, 22_050));

    remote.delete_track(first.id.clone()).await.unwrap();
    assert_eq!(api.backend.tracks(String::new()).await.unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_error_raised_in_core_reaches_the_client_as_the_same_code() {
    let api = TestApi::new();
    let remote = RemoteBackend::new(api.serve().await);
    let local = api.backend.track(TrackId("nope".into())).await.unwrap_err();
    let through_remote = remote.track(TrackId("nope".into())).await.unwrap_err();
    assert_eq!(through_remote, local);
    assert_eq!(through_remote.code(), ErrorCode::trackNotFound);

    let track = api.library().import_audio("Song", "song.wav", tone(0.25, 44_100, 1)).unwrap();
    let bad = Adjustments { tempo_percent: 400, ..Adjustments::default() };
    let refused = remote.set_adjustments(track.id, bad).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::invalidRequest);
}

#[tokio::test]
async fn the_web_app_is_served_cross_origin_isolated() {
    let web = tempfile::tempdir().unwrap();
    std::fs::write(web.path().join("index.html"), "<!doctype html><div id=main></div>").unwrap();
    std::fs::create_dir_all(web.path().join("pkg")).unwrap();
    std::fs::write(web.path().join("pkg/akapela_bg.wasm"), b"\0asm").unwrap();
    let api = TestApi::new().with_web(web.path());

    for path in ["/", "/pkg/akapela_bg.wasm", "/api/version"] {
        let response = api.get(path).await;
        assert_eq!(response.status, 200, "{path}");
        assert_eq!(response.header("cross-origin-opener-policy"), Some("same-origin"), "{path}");
        assert_eq!(response.header("cross-origin-embedder-policy"), Some("require-corp"), "{path}");
    }
    assert_eq!(api.get("/pkg/akapela_bg.wasm").await.header("content-type"), Some("application/wasm"));
    // The page's own routes come back to the page.
    let deep = api.get("/library").await;
    assert_eq!(deep.status, 200);
    assert!(String::from_utf8_lossy(&deep.body).contains("id=main"));
    // A missing API route stays an API refusal, not the page.
    assert_eq!(api.get("/api/nothing-here").await.status, 404);
}
