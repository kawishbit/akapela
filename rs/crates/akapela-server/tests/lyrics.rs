//! The Lyrics and Song routes, ported from tests/api/lyrics.test.ts and
//! songs.test.ts. The providers and the web are fakes; the last tests go
//! through a Remote backend, so both ends are the ones the App uses.

mod harness;

use akapela_core::LyricsProviderName::{Genius, Lrclib, Manual};
use akapela_core::{
    Backend, FetchedLyrics, LyricsFetch, LyricsKind, LyricsLine, RemoteBackend, SongGuess, SongMatch, TrackId,
};
use axum::http::StatusCode;
use harness::{TestApi, song_match};
use serde_json::{Value, json};

const ALBUM_ART: &str = "https://images.genius.com/help.jpg";

fn on_lrclib() -> SongMatch {
    SongMatch {
        album: Some("Help!".into()),
        duration_ms: Some(125_000),
        ..song_match("The Beatles", "Yesterday", Lrclib)
    }
}

fn on_genius() -> SongMatch {
    let mut found = song_match("The Beatles", "Yesterday", Genius);
    found.album = Some("Help!".into());
    found.song.album_art_url = Some(ALBUM_ART.into());
    found
}

fn synced() -> FetchedLyrics {
    FetchedLyrics {
        kind: LyricsKind::Synced,
        lines: vec![LyricsLine::synced("Yesterday", 12_340), LyricsLine::synced("All my troubles", 15_000)],
    }
}

fn from_genius() -> FetchedLyrics {
    FetchedLyrics {
        kind: LyricsKind::Plain,
        lines: vec![LyricsLine::plain("Yesterday"), LyricsLine::plain("All my troubles seemed so far away")],
    }
}

/// The Lyrics side of the settings, out of everything `/api/settings` answers.
fn lyrics_settings(settings: Value) -> Value {
    let pick = |field: &str| settings[field].clone();
    json!({
        "defaultLyricsProvider": pick("defaultLyricsProvider"),
        "lyricsProviders": pick("lyricsProviders"),
        "ytDlpUpdatable": pick("ytDlpUpdatable"),
    })
}

const PASTED: &str = "Yesterday\nAll my troubles seemed so far away\n\nSuddenly";

/// A Track whose title is the file name, which is what the guesser reads. Its
/// import never runs: nothing here needs its audio.
fn import(api: &TestApi, file_name: &str) -> String {
    api.library().start_upload(file_name, b"not audio").unwrap().track.id.0
}

fn yesterday(api: &TestApi) -> String {
    import(api, "The Beatles - Yesterday (Karaoke Version).mp3")
}

fn song_body(found: &SongMatch) -> Value {
    serde_json::to_value(&found.song).unwrap()
}

async fn confirm(api: &TestApi, id: &str, body: Value) -> harness::TestResponse {
    api.put(&format!("/api/tracks/{id}/song"), body).await
}

async fn pick(api: &TestApi, id: &str, provider: &str, overwrite: bool) -> harness::TestResponse {
    api.post(&format!("/api/tracks/{id}/lyrics"), json!({ "provider": provider, "overwriteManual": overwrite })).await
}

async fn lyrics_of(api: &TestApi, id: &str) -> Value {
    api.get(&format!("/api/tracks/{id}/lyrics")).await.json()
}

async fn track(api: &TestApi, id: &str) -> Value {
    api.get(&format!("/api/tracks/{id}")).await.json()
}

fn message(response: &harness::TestResponse) -> String {
    response.json()["statusMessage"].as_str().unwrap_or_default().to_owned()
}

// Choosing where a Track gets its Lyrics.

#[tokio::test]
async fn a_new_track_starts_on_the_default_provider_and_older_ones_keep_theirs() {
    let api = TestApi::new();
    let first = yesterday(&api);
    assert_eq!(track(&api, &first).await["lyricsProvider"], "lrclib");

    let saved = api.put("/api/settings", json!({ "defaultLyricsProvider": "genius" })).await;
    assert_eq!(saved.status, StatusCode::OK);
    assert_eq!(
        lyrics_settings(saved.json()),
        json!({ "defaultLyricsProvider": "genius", "lyricsProviders": ["lrclib", "genius", "manual"], "ytDlpUpdatable": false })
    );
    let second = import(&api, "Björk - Army of Me.mp3");

    assert_eq!(track(&api, &second).await["lyricsProvider"], "genius");
    assert_eq!(track(&api, &first).await["lyricsProvider"], "lrclib");
}

#[tokio::test]
async fn picking_a_provider_fetches_the_confirmed_song_from_it_and_remembers_it() {
    let api = TestApi::new();
    api.lrclib.has_lyrics("Yesterday", synced());
    api.genius.has_lyrics("Yesterday", from_genius());
    let id = yesterday(&api);
    confirm(&api, &id, song_body(&on_lrclib())).await;

    let picked = pick(&api, &id, "genius", false).await;
    assert_eq!(picked.status, StatusCode::OK);
    let picked = picked.json();
    assert_eq!(picked["track"]["lyricsProvider"], "genius");
    assert_eq!(picked["lyrics"]["provider"], "genius");
    assert_eq!(picked["lyrics"]["kind"], "plain");
    assert_eq!(picked["lyrics"]["lines"], serde_json::to_value(from_genius().lines).unwrap());
    assert_eq!(lyrics_of(&api, &id).await["provider"], "genius");
}

#[tokio::test]
async fn asking_again_with_no_provider_refetches_from_the_tracks_own() {
    let api = TestApi::new();
    let id = yesterday(&api);
    confirm(&api, &id, song_body(&on_lrclib())).await;
    assert_eq!(lyrics_of(&api, &id).await, Value::Null);

    api.lrclib.has_lyrics("Yesterday", synced());
    let again = api.post(&format!("/api/tracks/{id}/lyrics"), json!({})).await.json();
    assert_eq!(again["lyrics"]["provider"], "lrclib");
    // An empty body asks the same.
    let empty = api.request(axum::http::Method::POST, &format!("/api/tracks/{id}/lyrics"), &[], None).await;
    assert_eq!(empty.status, StatusCode::OK);
}

#[tokio::test]
async fn a_track_with_no_song_only_remembers_the_choice() {
    let api = TestApi::new();
    let id = yesterday(&api);
    let picked = pick(&api, &id, "genius", false).await.json();
    assert_eq!(picked["track"]["lyricsProvider"], "genius");
    assert_eq!(picked["track"]["song"], Value::Null);
    assert_eq!(picked["lyrics"], Value::Null);
}

#[tokio::test]
async fn songs_are_offered_by_the_tracks_provider_and_manual_searches_nowhere() {
    let api = TestApi::new();
    api.lrclib.knows(vec![on_lrclib()]);
    api.genius.knows(vec![on_genius()]);
    let id = yesterday(&api);
    async fn songs(api: &TestApi, id: &str) -> Value {
        api.get(&format!("/api/tracks/{id}/songs")).await.json()
    }

    let found = songs(&api, &id).await;
    assert_eq!(found["provider"], "lrclib");
    assert_eq!(found["matches"], json!([on_lrclib()]));
    pick(&api, &id, "genius", false).await;
    assert_eq!(songs(&api, &id).await["matches"], json!([on_genius()]));
    pick(&api, &id, "manual", false).await;
    let manual = songs(&api, &id).await;
    assert_eq!((manual["provider"].clone(), manual["matches"].clone()), (json!("manual"), json!([])));
}

#[tokio::test]
async fn only_lyrics_providers_are_lyrics_providers() {
    let api = TestApi::new();
    let id = yesterday(&api);
    for provider in [json!("spotify"), json!(""), json!("LRCLIB"), json!(42)] {
        let refused = api.post(&format!("/api/tracks/{id}/lyrics"), json!({ "provider": provider })).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{provider}");
        assert!(message(&refused).contains("Lyrics Provider"));
    }
    assert_eq!(api.post("/api/tracks/nope/lyrics", json!({})).await.status, StatusCode::NOT_FOUND);
    assert_eq!(api.get("/api/tracks/nope/lyrics").await.status, StatusCode::NOT_FOUND);
}

// An Akapela with no Genius token.

#[tokio::test]
async fn without_a_token_genius_is_not_offered_and_a_track_cannot_be_put_on_it() {
    let api = TestApi::new();
    api.genius.set_available(false);
    assert_eq!(
        lyrics_settings(api.get("/api/settings").await.json()),
        json!({ "defaultLyricsProvider": "lrclib", "lyricsProviders": ["lrclib", "manual"], "ytDlpUpdatable": false })
    );
    let id = yesterday(&api);

    let refused = pick(&api, &id, "genius", false).await;
    assert_eq!(refused.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        refused.json()["data"],
        json!({ "code": "lyricsProviderUnavailable", "params": { "provider": "Genius" } })
    );
    assert!(message(&refused).contains("Genius is not configured"));
    assert_eq!(track(&api, &id).await["lyricsProvider"], "lrclib");

    let refused = api.put("/api/settings", json!({ "defaultLyricsProvider": "genius" })).await;
    assert_eq!(refused.json()["data"]["code"], "lyricsProviderUnavailable");

    api.lrclib.has_lyrics("Yesterday", synced());
    let confirmed = confirm(&api, &id, song_body(&on_lrclib())).await.json();
    assert_eq!(confirmed["lyrics"]["kind"], "synced");
    let typed = api.put(&format!("/api/tracks/{id}/lyrics"), json!({ "text": PASTED })).await.json();
    assert_eq!(typed["lyrics"]["provider"], "manual");
}

#[tokio::test]
async fn a_track_left_on_genius_by_a_token_since_gone_says_so() {
    let api = TestApi::new();
    api.genius.has_lyrics("Yesterday", from_genius());
    let id = yesterday(&api);
    pick(&api, &id, "genius", false).await;
    confirm(&api, &id, song_body(&on_genius())).await;

    api.genius.set_available(false);
    let again = api.post(&format!("/api/tracks/{id}/lyrics"), json!({})).await.json();
    assert_eq!(again["lyricsError"]["code"], "lyricsProviderUnavailable");
    assert!(again["lyricsError"]["message"].as_str().unwrap().contains("Genius is not configured"));
}

#[tokio::test]
async fn the_default_falls_back_when_its_provider_goes_and_bad_ones_are_refused() {
    let api = TestApi::new();
    api.put("/api/settings", json!({ "defaultLyricsProvider": "genius" })).await;
    for body in [json!({ "defaultLyricsProvider": "spotify" }), json!({ "defaultLyricsProvider": 42 }), json!({})] {
        assert_eq!(api.put("/api/settings", body.clone()).await.status, StatusCode::BAD_REQUEST, "{body}");
    }
    assert_eq!(api.get("/api/settings").await.json()["defaultLyricsProvider"], "genius");
    api.genius.set_available(false);
    assert_eq!(api.get("/api/settings").await.json()["defaultLyricsProvider"], "lrclib");
}

// The album art of a Song confirmed on Genius.

#[tokio::test]
async fn album_art_becomes_the_cover_replacing_the_placeholder() {
    let api = TestApi::new();
    api.genius.has_lyrics("Yesterday", from_genius());
    let id = yesterday(&api);
    pick(&api, &id, "genius", false).await;

    let confirmed = confirm(&api, &id, song_body(&on_genius())).await.json();
    assert_eq!(*api.images.requested.lock().unwrap(), [ALBUM_ART]);
    assert_eq!(confirmed["track"]["coverPath"], "cover.jpg");

    let cover = api.get(&format!("/api/tracks/{id}/cover")).await;
    assert_eq!(cover.status, StatusCode::OK);
    assert_eq!(cover.header("content-type"), Some("image/jpeg"));
    assert_eq!(cover.body, api.images.image.lock().unwrap().bytes);
    let files: Vec<_> = std::fs::read_dir(api.library().track_dir(&TrackId(id)))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with("cover."))
        .collect();
    assert_eq!(files, ["cover.jpg"]);
}

#[tokio::test]
async fn art_that_will_not_load_or_is_not_an_image_leaves_the_cover_alone() {
    for break_it in [
        (|api: &TestApi| api.images.fail.store(true, std::sync::atomic::Ordering::SeqCst)) as fn(&TestApi),
        |api: &TestApi| api.images.image.lock().unwrap().content_type = "text/html".into(),
    ] {
        let api = TestApi::new();
        let id = yesterday(&api);
        pick(&api, &id, "genius", false).await;
        break_it(&api);
        let confirmed = confirm(&api, &id, song_body(&on_genius())).await.json();
        assert_eq!(confirmed["track"]["song"]["title"], "Yesterday");
        assert_eq!(confirmed["track"]["coverPath"], "cover.svg");
    }
}

#[tokio::test]
async fn a_song_with_no_album_art_leaves_the_cover_alone() {
    let api = TestApi::new();
    let id = yesterday(&api);
    let confirmed = confirm(&api, &id, song_body(&on_lrclib())).await.json();
    assert!(api.images.requested.lock().unwrap().is_empty());
    assert_eq!(confirmed["track"]["coverPath"], "cover.svg");
}

// Lyrics typed by hand.

#[tokio::test]
async fn typed_lyrics_are_manual_and_plain_and_replace_fetched_ones() {
    let api = TestApi::new();
    api.lrclib.has_lyrics("Yesterday", synced());
    let id = yesterday(&api);
    confirm(&api, &id, song_body(&on_lrclib())).await;

    let typed = api.put(&format!("/api/tracks/{id}/lyrics"), json!({ "text": PASTED })).await;
    assert_eq!(typed.status, StatusCode::OK);
    let typed = typed.json();
    assert_eq!(typed["track"]["lyricsProvider"], "manual");
    assert_eq!(typed["lyrics"]["provider"], "manual");
    assert_eq!(typed["lyrics"]["kind"], "plain");
    assert_eq!(
        typed["lyrics"]["lines"],
        json!([{ "text": "Yesterday" }, { "text": "All my troubles seemed so far away" }, { "text": "" }, { "text": "Suddenly" }])
    );
    assert_eq!(lyrics_of(&api, &id).await["provider"], "manual");
}

#[tokio::test]
async fn typed_lyrics_survive_confirming_the_song_while_on_manual() {
    let api = TestApi::new();
    let id = yesterday(&api);
    api.put(&format!("/api/tracks/{id}/lyrics"), json!({ "text": PASTED })).await;
    let confirmed = confirm(&api, &id, song_body(&on_lrclib())).await.json();
    assert_eq!(confirmed["track"]["song"]["title"], "Yesterday");
    assert_eq!(confirmed["lyrics"]["provider"], "manual");
}

#[tokio::test]
async fn what_is_not_lyrics_is_refused_and_leaves_the_track_alone() {
    let api = TestApi::new();
    api.lrclib.has_lyrics("Yesterday", synced());
    let id = yesterday(&api);
    confirm(&api, &id, song_body(&on_lrclib())).await;
    for body in [
        json!({ "text": "" }),
        json!({ "text": "  \n " }),
        json!({ "text": 42 }),
        json!({}),
        json!({ "text": "x".repeat(50_001) }),
    ] {
        let refused = api.put(&format!("/api/tracks/{id}/lyrics"), body).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST);
        assert!(message(&refused).contains("one line of text per line sung"));
    }
    assert_eq!(track(&api, &id).await["lyricsProvider"], "lrclib");
    assert_eq!(lyrics_of(&api, &id).await["provider"], "lrclib");
    assert_eq!(api.put("/api/tracks/nope/lyrics", json!({ "text": PASTED })).await.status, StatusCode::NOT_FOUND);
}

// Fetching over Lyrics typed by hand.

async fn track_with_typed_lyrics(api: &TestApi) -> String {
    api.lrclib.has_lyrics("Yesterday", synced());
    let id = yesterday(api);
    api.put(&format!("/api/tracks/{id}/lyrics"), json!({ "text": PASTED })).await;
    id
}

#[tokio::test]
async fn fetching_over_typed_lyrics_waits_until_the_singer_says_so() {
    let api = TestApi::new();
    let id = track_with_typed_lyrics(&api).await;
    confirm(&api, &id, song_body(&on_lrclib())).await;

    let refused = pick(&api, &id, "lrclib", false).await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert!(message(&refused).contains("typed by hand"));
    assert_eq!(track(&api, &id).await["lyricsProvider"], "manual");
    assert_eq!(lyrics_of(&api, &id).await["provider"], "manual");

    let replaced = pick(&api, &id, "lrclib", true).await.json();
    assert_eq!(replaced["track"]["lyricsProvider"], "lrclib");
    assert_eq!(replaced["lyrics"]["kind"], "synced");
}

#[tokio::test]
async fn confirming_a_song_over_typed_lyrics_is_refused_the_same_way() {
    let api = TestApi::new();
    let id = track_with_typed_lyrics(&api).await;
    // Picking a provider with no Song fetches nothing, so the words are still there.
    pick(&api, &id, "lrclib", false).await;

    let refused = confirm(&api, &id, song_body(&on_lrclib())).await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert_eq!(refused.json()["data"]["code"], "manualLyricsOverwrite");
    assert_eq!(track(&api, &id).await["song"], Value::Null);
    assert_eq!(lyrics_of(&api, &id).await["provider"], "manual");

    let mut body = song_body(&on_lrclib());
    body["overwriteManual"] = json!(true);
    let confirmed = confirm(&api, &id, body).await.json();
    assert_eq!(confirmed["lyrics"]["kind"], "synced");
}

#[tokio::test]
async fn a_provider_that_is_down_says_why_and_clears_the_old_words() {
    let api = TestApi::new();
    let id = track_with_typed_lyrics(&api).await;
    confirm(&api, &id, song_body(&on_lrclib())).await;
    *api.lrclib.fetch_error.lock().unwrap() = Some(api.lrclib.unreachable());

    let attempted = pick(&api, &id, "lrclib", true).await.json();
    assert_eq!(attempted["lyrics"], Value::Null);
    assert_eq!(attempted["lyricsError"]["code"], "lyricsProviderUnreachable");
    assert!(attempted["lyricsError"]["message"].as_str().unwrap().contains("LRCLIB could not be reached"));
}

// Searching for the Song a Track represents.

#[tokio::test]
async fn the_guess_comes_from_the_title_tried_both_ways_round() {
    let api = TestApi::new();
    api.lrclib.knows(vec![on_lrclib()]);
    let id = yesterday(&api);
    let found = api.get(&format!("/api/tracks/{id}/songs")).await;
    assert_eq!(found.status, StatusCode::OK);
    assert_eq!(
        found.json(),
        json!({ "artist": "The Beatles", "title": "Yesterday", "provider": "lrclib", "matches": [on_lrclib()] })
    );
    let searched = api.lrclib.searched.lock().unwrap()[0].clone();
    assert_eq!(searched.duration_ms, None);

    let id = import(&api, "Yesterday - The Beatles.mp3");
    let found = api.get(&format!("/api/tracks/{id}/songs")).await.json();
    assert_eq!((found["artist"].clone(), found["title"].clone()), (json!("The Beatles"), json!("Yesterday")));
}

#[tokio::test]
async fn what_the_singer_typed_is_searched_instead_and_nothing_found_is_the_guess() {
    let api = TestApi::new();
    api.lrclib.knows(vec![on_lrclib()]);
    let id = import(&api, "some_file_name.mp3");
    let found = api.get(&format!("/api/tracks/{id}/songs?artist=The%20Beatles&title=Yesterday")).await.json();
    assert_eq!(found["matches"], json!([on_lrclib()]));

    api.lrclib.knows(vec![]);
    let id = yesterday(&api);
    assert_eq!(
        api.get(&format!("/api/tracks/{id}/songs")).await.json(),
        json!({ "artist": "The Beatles", "title": "Yesterday", "provider": "lrclib", "matches": [] })
    );
}

#[tokio::test]
async fn an_unreachable_provider_is_reported_rather_than_no_matches() {
    let api = TestApi::new();
    *api.lrclib.search_error.lock().unwrap() = Some(api.lrclib.unreachable());
    let id = yesterday(&api);
    let failed = api.get(&format!("/api/tracks/{id}/songs")).await;
    assert_eq!(failed.status, StatusCode::BAD_GATEWAY);
    assert!(message(&failed).contains("LRCLIB could not be reached"));
    assert_eq!(api.get("/api/tracks/nope/songs").await.status, StatusCode::NOT_FOUND);
}

// Confirming the Song a Track represents.

#[tokio::test]
async fn confirming_stores_the_song_fetches_its_lyrics_and_names_the_artist() {
    let api = TestApi::new();
    api.lrclib.has_lyrics("Yesterday", synced());
    let id = yesterday(&api);
    let confirmed = confirm(&api, &id, song_body(&on_lrclib())).await;
    assert_eq!(confirmed.status, StatusCode::OK);
    let confirmed = confirmed.json();
    assert_eq!(confirmed["track"]["artist"], "The Beatles");
    assert_eq!(confirmed["track"]["song"], song_body(&on_lrclib()));
    assert_eq!(confirmed["lyrics"]["lines"], serde_json::to_value(synced().lines).unwrap());
    assert_eq!(track(&api, &id).await["song"]["providerIds"], json!({ "lrclib": "The Beatles:Yesterday" }));
}

#[tokio::test]
async fn a_song_typed_by_hand_is_confirmed_with_no_ids_and_maybe_no_lyrics() {
    let api = TestApi::new();
    api.lrclib.has_lyrics(
        "Army of Me",
        FetchedLyrics { kind: LyricsKind::Plain, lines: vec![LyricsLine::plain("Stand up")] },
    );
    let id = import(&api, "some_file_name.mp3");
    let confirmed = confirm(&api, &id, json!({ "artist": "Björk", "title": "Army of Me" })).await.json();
    assert_eq!(confirmed["track"]["song"]["providerIds"], json!({}));
    assert_eq!(confirmed["lyrics"]["lines"], json!([{ "text": "Stand up" }]));

    // Changing to a Song with no Lyrics clears the words of the one before.
    let changed = confirm(&api, &id, json!({ "artist": "Nobody", "title": "Unknown" })).await.json();
    assert_eq!((changed["track"]["song"]["title"].clone(), changed["lyrics"].clone()), (json!("Unknown"), Value::Null));
    assert_eq!(lyrics_of(&api, &id).await, Value::Null);
}

#[tokio::test]
async fn a_song_changed_while_the_provider_is_down_drops_the_old_words() {
    let api = TestApi::new();
    api.lrclib.has_lyrics("Yesterday", synced());
    let id = yesterday(&api);
    confirm(&api, &id, song_body(&on_lrclib())).await;
    *api.lrclib.fetch_error.lock().unwrap() = Some(api.lrclib.unreachable());

    let changed = confirm(&api, &id, json!({ "artist": "Björk", "title": "Army of Me" })).await.json();
    assert_eq!(changed["track"]["song"]["title"], "Army of Me");
    assert_eq!(changed["lyrics"], Value::Null);
    assert!(changed["lyricsError"]["message"].as_str().unwrap().contains("LRCLIB could not be reached"));
}

#[tokio::test]
async fn what_is_not_a_song_is_refused_and_confirms_nothing() {
    let api = TestApi::new();
    let id = yesterday(&api);
    for body in [
        json!({ "artist": "The Beatles" }),
        json!({ "title": "Yesterday" }),
        json!({ "artist": "", "title": "Yesterday" }),
        json!({ "artist": "The Beatles", "title": "   " }),
        json!({ "artist": "The Beatles", "title": "x".repeat(301) }),
        json!({ "artist": 42, "title": "Yesterday" }),
        json!("The Beatles - Yesterday"),
    ] {
        let refused = confirm(&api, &id, body.clone()).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{body}");
        assert!(message(&refused).contains("A Song needs an artist and a title"));
    }
    assert_eq!(track(&api, &id).await["song"], Value::Null);
    assert_eq!(confirm(&api, "nope", song_body(&on_lrclib())).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn deleting_the_track_takes_its_lyrics_and_frees_its_song() {
    let api = TestApi::new();
    api.lrclib.has_lyrics("Yesterday", synced());
    let first = import(&api, "first.mp3");
    let second = import(&api, "second.mp3");
    confirm(&api, &first, song_body(&on_lrclib())).await;
    api.del(&format!("/api/tracks/{first}")).await;
    assert_eq!(api.library().lyrics(&TrackId(first)).unwrap(), None);
    assert_eq!(confirm(&api, &second, song_body(&on_lrclib())).await.status, StatusCode::OK);
}

// No two Tracks share a Song.

#[tokio::test]
async fn a_song_another_track_has_is_refused_naming_it() {
    let api = TestApi::new();
    let first = import(&api, "first.mp3");
    let second = import(&api, "second.mp3");
    confirm(&api, &first, song_body(&on_lrclib())).await;

    let refused = confirm(&api, &second, song_body(&on_lrclib())).await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert_eq!(refused.json()["data"], json!({ "code": "songInLibrary", "params": { "title": "first" } }));
    let unchanged = track(&api, &second).await;
    assert_eq!((unchanged["song"].clone(), unchanged["artist"].clone()), (Value::Null, Value::Null));
    assert_eq!(track(&api, &first).await["song"]["title"], "Yesterday");
    // Its own Song again is no clash.
    assert_eq!(confirm(&api, &first, song_body(&on_lrclib())).await.status, StatusCode::OK);

    for (artist, title) in [
        ("the beatles", "Yesterday"),
        ("The Beatles", "yesterday"),
        ("The Beatles feat. Someone", "Yesterday"),
        ("The Beatles", "Yesterday - Remastered 2009"),
    ] {
        let third = import(&api, "third.mp3");
        let other = confirm(&api, &third, json!({ "artist": artist, "title": title })).await;
        assert_eq!(other.status, StatusCode::OK, "{artist} · {title} is another Song");
    }
}

#[tokio::test]
async fn whitespace_is_trimmed_and_the_clash_is_found_before_asking_about_typed_lyrics() {
    let api = TestApi::new();
    let first = import(&api, "first.mp3");
    let second = import(&api, "second.mp3");
    confirm(&api, &first, json!({ "artist": "  The Beatles ", "title": " Yesterday  " })).await;
    assert_eq!(track(&api, &first).await["song"]["artist"], "The Beatles");
    api.put(&format!("/api/tracks/{second}/lyrics"), json!({ "text": "my own words" })).await;

    let refused = confirm(&api, &second, song_body(&on_lrclib())).await;
    assert_eq!(refused.json()["data"]["code"], "songInLibrary");
}

#[tokio::test]
async fn of_two_confirmations_of_one_song_at_once_exactly_one_succeeds() {
    let api = TestApi::new();
    let first = import(&api, "first.mp3");
    let second = import(&api, "second.mp3");
    let body = song_body(&on_lrclib());
    let (a, b) = tokio::join!(confirm(&api, &first, body.clone()), confirm(&api, &second, body.clone()));
    let mut statuses = [a.status.as_u16(), b.status.as_u16()];
    statuses.sort();
    assert_eq!(statuses, [200, 409]);
}

// A Track's Lyrics Offset.

#[tokio::test]
async fn the_lyrics_offset_is_saved_survives_a_refetch_and_refuses_odd_values() {
    let api = TestApi::new();
    api.lrclib.has_lyrics("Yesterday", synced());
    let id = yesterday(&api);
    let saved = api.put(&format!("/api/tracks/{id}/lyrics-offset"), json!({ "offsetMs": -1_500 })).await;
    assert_eq!(saved.status, StatusCode::OK);
    assert_eq!(saved.json()["lyricsOffsetMs"], -1_500);

    confirm(&api, &id, song_body(&on_lrclib())).await;
    assert_eq!(track(&api, &id).await["lyricsOffsetMs"], -1_500);

    for body in [
        json!({ "offsetMs": 250 }),
        json!({ "offsetMs": 30_100 }),
        json!({ "offsetMs": -30_100 }),
        json!({ "offsetMs": "300" }),
        json!({ "offsetMs": 1.5 }),
        json!({}),
    ] {
        let refused = api.put(&format!("/api/tracks/{id}/lyrics-offset"), body.clone()).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{body}");
        assert!(message(&refused).contains("whole tenth of a second"));
    }
    assert_eq!(track(&api, &id).await["lyricsOffsetMs"], -1_500);
    assert_eq!(api.put("/api/tracks/nope/lyrics-offset", json!({ "offsetMs": 0 })).await.status, StatusCode::NOT_FOUND);
}

// Through a Remote backend.

#[tokio::test]
async fn the_remote_backend_reads_back_what_the_routes_answer() {
    let api = TestApi::new();
    api.lrclib.knows(vec![on_lrclib()]);
    api.lrclib.has_lyrics("Yesterday", synced());
    let remote = RemoteBackend::new(api.serve().await);
    let id = TrackId(yesterday(&api));

    let search =
        remote.search_songs(id.clone(), SongGuess { artist: String::new(), title: String::new() }).await.unwrap();
    assert_eq!(search.matches, vec![on_lrclib()]);
    let typed = remote
        .search_songs(id.clone(), SongGuess { artist: "The Beatles".into(), title: "Yesterday".into() })
        .await
        .unwrap();
    assert_eq!(typed.title, "Yesterday");

    let confirmed = remote.confirm_song(id.clone(), on_lrclib().song, false).await.unwrap();
    assert_eq!(confirmed.lyrics.as_ref().unwrap().lines, synced().lines);
    assert_eq!(confirmed.lyrics_error, None);
    assert_eq!(remote.lyrics(id.clone()).await.unwrap().unwrap().kind, LyricsKind::Synced);

    let typed = remote.save_manual_lyrics(id.clone(), PASTED.into()).await.unwrap();
    assert_eq!(typed.track.track.lyrics_provider, Manual);
    let refused =
        remote.fetch_lyrics(id.clone(), LyricsFetch { provider: Some(Lrclib), overwrite_manual: false }).await;
    assert_eq!(refused.unwrap_err().code(), akapela_core::ErrorCode::manualLyricsOverwrite);
    let fetched = remote.fetch_lyrics(id.clone(), LyricsFetch { provider: Some(Lrclib), overwrite_manual: true }).await;
    assert_eq!(fetched.unwrap().lyrics.unwrap().provider, Lrclib);

    assert_eq!(remote.save_lyrics_offset(id.clone(), 700).await.unwrap().lyrics_offset_ms, 700);
    assert_eq!(remote.set_default_lyrics_provider(Genius).await.unwrap().default_lyrics_provider, Genius);
    assert_eq!(remote.lyrics_settings().await.unwrap().lyrics_providers, [Lrclib, Genius, Manual]);
}
