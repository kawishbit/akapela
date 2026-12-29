//! Ported from tests/unit/playlists.test.ts, over the same Spotify fixtures,
//! now in `fixtures/spotify`. No test reaches Spotify or YouTube.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::{Value, json};

use super::*;
use crate::providers::HttpResponse;
use crate::providers::fake::block_on;
use crate::{PlaylistKind, YoutubeSearchResult};

fn fixture(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/spotify").join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A stand-in web: each URL answers with its page, anything else with a 404.
#[derive(Default)]
struct Pages {
    pages: HashMap<String, (u16, String)>,
    asked: Mutex<Vec<String>>,
}

impl Pages {
    fn with(pages: &[(String, String)]) -> Arc<Pages> {
        Arc::new(Pages {
            pages: pages.iter().map(|(url, body)| (url.clone(), (200, body.clone()))).collect(),
            asked: Mutex::default(),
        })
    }
}

impl Http for Pages {
    fn get(
        &self,
        url: String,
        _: Vec<(&'static str, String)>,
    ) -> BoxFuture<'_, std::result::Result<HttpResponse, String>> {
        self.asked.lock().unwrap().push(url.clone());
        let (status, body) = self.pages.get(&url).cloned().unwrap_or((404, "not found".into()));
        Box::pin(async move { Ok(HttpResponse { status, content_type: "text/html".into(), body: body.into_bytes() }) })
    }
}

fn spotify(kind: PlaylistKind, id: &str) -> PlaylistLink {
    PlaylistLink { service: PlaylistService::Spotify, kind, id: id.into() }
}

fn playlist_50() -> PlaylistLink {
    spotify(PlaylistKind::Playlist, "37i9dQZF1DX4UtSsGT1Sbe")
}
fn playlist_150() -> PlaylistLink {
    spotify(PlaylistKind::Playlist, "5ABHKGoOzxkaa28ttQV9sE")
}
fn album() -> PlaylistLink {
    spotify(PlaylistKind::Album, "2yuTRGIackbcReLUXOYBqU")
}

fn embed_url(link: &PlaylistLink) -> String {
    format!("https://open.spotify.com/embed/{}/{}", link.kind.as_str(), link.id)
}
fn page_url(link: &PlaylistLink) -> String {
    playlist_url(link)
}

fn read(pages: &[(String, String)], link: PlaylistLink) -> Result<Playlist> {
    block_on(SpotifyEmbedReader::new(Pages::with(pages)).read(link))
}

/// An embed page that lists `count` songs, cut from the 150 fixture's 100.
fn embed_listing(count: usize) -> String {
    let html = fixture("playlist-150-embed.html");
    let script = NEXT_DATA.captures(&html).unwrap().get(1).unwrap();
    let mut data: Value = serde_json::from_str(script.as_str()).unwrap();
    let list = data["props"]["pageProps"]["state"]["data"]["entity"]["trackList"].as_array_mut().unwrap();
    list.truncate(count);
    format!("{}{}{}", &html[..script.start()], data, &html[script.end()..])
}

#[test]
fn reads_a_playlist_of_50_its_name_every_song_and_each_artist_as_spotify_writes_it() {
    let link = playlist_50();
    let playlist = read(
        &[(embed_url(&link), fixture("playlist-50-embed.html")), (page_url(&link), fixture("playlist-50-page.html"))],
        link,
    )
    .unwrap();
    assert_eq!(
        (playlist.name.as_str(), playlist.kind, playlist.total),
        ("All Out 80s", PlaylistKind::Playlist, Some(50))
    );
    assert_eq!(playlist.songs.len(), 50);
    let first = &playlist.songs[0];
    assert!(first.service_id.starts_with("spotify:track:"), "{first:?}");
    assert_eq!(
        (first.artist.as_str(), first.title.as_str(), first.duration_ms),
        // Spotify joins artists with a no-break space, and it is kept as written.
        ("Queen,\u{a0}David Bowie", "Under Pressure - Remastered 2011", 248_440)
    );
    let ids: std::collections::HashSet<_> = playlist.songs.iter().map(|s| &s.service_id).collect();
    assert_eq!(ids.len(), 50);
}

#[test]
fn refuses_a_playlist_of_150_whose_embed_lists_100_with_the_total() {
    let link = playlist_150();
    let error = read(
        &[(embed_url(&link), fixture("playlist-150-embed.html")), (page_url(&link), fixture("playlist-150-page.html"))],
        link,
    )
    .unwrap_err();
    assert_eq!(error.code(), ErrorCode::playlistTooLong);
    assert_eq!(error.failure.params["total"], json!(150));
}

#[test]
fn refuses_exactly_100_listed_with_no_total_since_there_may_be_more() {
    let link = playlist_150();
    let error = read(&[(embed_url(&link), embed_listing(100))], link).unwrap_err();
    assert_eq!(error.code(), ErrorCode::playlistTooLong);
    assert_eq!(error.failure.params["total"], json!("100+"));
}

#[test]
fn reads_99_listed_with_no_total_and_100_when_the_total_says_that_is_all() {
    let link = playlist_150();
    let playlist = read(&[(embed_url(&link), embed_listing(99))], link.clone()).unwrap();
    assert_eq!((playlist.total, playlist.songs.len()), (None, 99));

    let page = fixture("playlist-150-page.html").replace("content=\"150\"", "content=\"100\"");
    let playlist = read(&[(embed_url(&link), embed_listing(100)), (page_url(&link), page)], link).unwrap();
    assert_eq!(playlist.songs.len(), 100);
}

#[test]
fn reads_an_album_the_same_way() {
    let link = album();
    let album =
        read(&[(embed_url(&link), fixture("album-embed.html")), (page_url(&link), fixture("album-page.html"))], link)
            .unwrap();
    assert_eq!((album.name.as_str(), album.kind), ("Jazz (2011 Remaster)", PlaylistKind::Album));
    let titles: Vec<&str> = album.songs.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Mustapha - Remastered 2011",
            "Fat Bottomed Girls - Single Version",
            "Jealousy - Remastered 2011",
            "Bicycle Race - Remastered 2011"
        ]
    );
}

#[test]
fn leaves_out_a_song_spotify_will_not_play_rather_than_failing_on_it() {
    let link = album();
    let html = fixture("album-embed.html").replacen("\"isPlayable\":true", "\"isPlayable\":false", 1);
    let album = read(&[(embed_url(&link), html)], link).unwrap();
    assert!(!album.songs.iter().any(|s| s.title == "Mustapha - Remastered 2011"));
    assert_eq!(album.left_out, 1);
}

#[test]
fn a_page_without_next_data_or_whose_data_changed_shape_is_unreadable() {
    let link = playlist_50();
    let error = read(&[(embed_url(&link), fixture("no-next-data.html"))], link).unwrap_err();
    assert_eq!(error.code(), ErrorCode::playlistUnreadable);
    assert!(error.message.contains("no __NEXT_DATA__"), "{}", error.message);

    let link = album();
    let html = fixture("album-embed.html").replace("\"trackList\"", "\"tracks\"");
    assert_eq!(read(&[(embed_url(&link), html)], link).unwrap_err().code(), ErrorCode::playlistUnreadable);
}

#[test]
fn a_404_is_not_found_and_another_failure_is_not_blamed_on_the_page() {
    assert_eq!(read(&[], playlist_50()).unwrap_err().code(), ErrorCode::playlistNotFound);

    let link = playlist_50();
    let pages =
        Arc::new(Pages { pages: HashMap::from([(embed_url(&link), (503, String::new()))]), asked: Mutex::default() });
    let error = block_on(SpotifyEmbedReader::new(pages).read(link)).unwrap_err();
    assert_eq!(error.code(), ErrorCode::unexpected);
    assert!(error.message.contains("HTTP 503"), "{}", error.message);
}

fn youtube_list() -> PlaylistLink {
    PlaylistLink {
        service: PlaylistService::Youtube,
        kind: PlaylistKind::Playlist,
        id: "PLx0sYbCqOb8TBPRdmBHs5Iftvv9TPboYG".into(),
    }
}

/// yt-dlp's `-J --flat-playlist` answer for a playlist with these entries.
fn flat_playlist(entries: Vec<Value>, count: Option<usize>) -> String {
    let count = count.unwrap_or(entries.len());
    json!({ "_type": "playlist", "title": "Karaoke Night", "playlist_count": count, "entries": entries }).to_string()
}

fn video(id: &str, title: &str, channel: &str, duration: Option<f64>) -> Value {
    json!({ "_type": "url", "id": id, "title": title, "channel": channel, "duration": duration, "availability": null })
}

/// yt-dlp: answers every listing with `answer`, and remembers what it was asked.
struct Lister {
    answer: Result<String>,
    asked: Mutex<Vec<(String, usize)>>,
}

impl SourceFetcher for Lister {
    fn fetch_metadata(&self, _: &str, _: &dyn Fn() -> bool) -> Result<crate::SourceMetadata> {
        unreachable!()
    }
    fn download_audio(
        &self,
        _: &str,
        _: &std::path::Path,
        _: &mut dyn FnMut(f64),
        _: &dyn Fn() -> bool,
    ) -> Result<std::path::PathBuf> {
        unreachable!()
    }
    fn search_youtube(&self, _: &str, _: &dyn Fn() -> bool) -> Result<Vec<YoutubeSearchResult>> {
        unreachable!()
    }
    fn list_playlist(&self, url: &str, limit: usize, _: &dyn Fn() -> bool) -> Result<String> {
        self.asked.lock().unwrap().push((url.to_owned(), limit));
        self.answer.clone()
    }
}

fn list(answer: Result<String>) -> (Result<Playlist>, Vec<(String, usize)>) {
    let lister = Arc::new(Lister { answer, asked: Mutex::default() });
    let read = block_on(YoutubePlaylistReader::new(lister.clone()).read(youtube_list()));
    let asked = lister.asked.lock().unwrap().clone();
    (read, asked)
}

#[test]
fn reads_a_youtube_playlists_name_and_each_video() {
    let (playlist, asked) = list(Ok(flat_playlist(
        vec![
            video("dQw4w9WgXcQ", "Bohemian Rhapsody (Karaoke Version)", "Sing King", Some(359.0)),
            video("fJ9rUzIMcZQ", "Bohemian Rhapsody", "Queen - Topic", Some(354.6)),
        ],
        None,
    )));
    assert_eq!(asked, [("https://www.youtube.com/playlist?list=PLx0sYbCqOb8TBPRdmBHs5Iftvv9TPboYG".to_owned(), 101)]);
    let song = |id: &str, artist: &str, title: &str, duration_ms| PlaylistSong {
        service_id: id.into(),
        artist: artist.into(),
        title: title.into(),
        duration_ms,
    };
    assert_eq!(
        playlist.unwrap(),
        Playlist {
            name: "Karaoke Night".into(),
            kind: PlaylistKind::Playlist,
            total: Some(2),
            left_out: 0,
            songs: vec![
                song("dQw4w9WgXcQ", "Sing King", "Bohemian Rhapsody (Karaoke Version)", 359_000),
                song("fJ9rUzIMcZQ", "Queen", "Bohemian Rhapsody", 354_600),
            ],
        }
    );
}

#[test]
fn leaves_out_private_and_deleted_videos_and_counts_them() {
    let mut private = video("aaaaaaaaaaa", "[Private video]", "", None);
    private["channel"] = Value::Null;
    let mut deleted = video("bbbbbbbbbbb", "[Deleted video]", "", None);
    deleted["channel"] = Value::Null;
    let mut members = video("ccccccccccc", "Members only", "Someone", Some(200.0));
    members["availability"] = json!("subscriber_only");
    let (playlist, _) = list(Ok(flat_playlist(
        vec![video("dQw4w9WgXcQ", "Take On Me", "a-ha", Some(225.0)), private, deleted, members],
        None,
    )));
    let playlist = playlist.unwrap();
    assert_eq!(playlist.songs.iter().map(|s| s.service_id.as_str()).collect::<Vec<_>>(), ["dQw4w9WgXcQ"]);
    assert_eq!((playlist.left_out, playlist.total), (3, Some(4)));
}

#[test]
fn refuses_a_youtube_playlist_of_more_than_100_with_its_total() {
    let entries = (0..101).map(|i| video(&format!("v{i:010}"), &format!("Song {i}"), "x", Some(200.0))).collect();
    let error = list(Ok(flat_playlist(entries, Some(240)))).0.unwrap_err();
    assert_eq!(error.code(), ErrorCode::playlistTooLong);
    assert_eq!(error.failure.params["total"], json!(240));
}

#[test]
fn a_playlist_yt_dlp_says_does_not_exist_is_not_found_and_anything_else_is_passed_on() {
    let missing = Error::new(ErrorCode::ytDlpFailed, "YouTube said: The playlist does not exist.");
    assert_eq!(list(Err(missing)).0.unwrap_err().code(), ErrorCode::playlistNotFound);
    let failed = Error::new(ErrorCode::ytDlpFailed, "HTTP Error 503");
    assert_eq!(list(Err(failed.clone())).0.unwrap_err(), failed);
    assert_eq!(list(Ok("not json".into())).0.unwrap_err().code(), ErrorCode::playlistUnreadable);
}

#[test]
fn reads_each_link_with_the_reader_for_its_service() {
    struct Named(&'static str);
    impl PlaylistReader for Named {
        fn read(&self, link: PlaylistLink) -> BoxFuture<'_, Result<Playlist>> {
            let name = self.0.to_owned();
            Box::pin(async move { Ok(Playlist { name, kind: link.kind, total: Some(0), left_out: 0, songs: vec![] }) })
        }
    }
    let reader =
        ServicePlaylistReader { spotify: Arc::new(Named("from Spotify")), youtube: Arc::new(Named("from YouTube")) };
    assert_eq!(block_on(reader.read(youtube_list())).unwrap().name, "from YouTube");
    assert_eq!(block_on(reader.read(album())).unwrap().name, "from Spotify");
}

/// The real thing: reads a real public Spotify playlist and a real YouTube
/// Music album. Needs the network; the YouTube half also fetches the pinned
/// yt-dlp and Deno (see `ytdlp::tests`), into AKAPELA_TOOLS_TEST_DIR if set.
#[test]
#[ignore = "reads Spotify and YouTube over the network"]
fn the_real_services_list_a_real_playlist_and_album() {
    let http: Arc<dyn Http> = Arc::new(crate::providers::ReqwestHttp::default());
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    // Spotify's own "All Out 80s".
    let link = crate::parse_playlist_link("https://open.spotify.com/playlist/37i9dQZF1DX4UtSsGT1Sbe").unwrap();
    let playlist = runtime.block_on(SpotifyEmbedReader::new(http).read(link)).unwrap();
    assert!(!playlist.songs.is_empty(), "{playlist:?}");

    let dir = std::env::var_os("AKAPELA_TOOLS_TEST_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("akapela-tools-test"));
    let sources = Arc::new(crate::ytdlp::YtDlp::new(crate::tools::ToolPaths::managed(dir.join("bin"))));
    // An album on YouTube Music; set AKAPELA_TEST_ALBUM to read another.
    let album = std::env::var("AKAPELA_TEST_ALBUM")
        .unwrap_or_else(|_| "https://music.youtube.com/playlist?list=OLAK5uy_kNBvTM4hh0S4KSd7xRGOcEuf8iMSKTdNE".into());
    let album = crate::parse_playlist_link(&album).unwrap();
    let album = runtime.block_on(YoutubePlaylistReader::new(sources).read(album)).unwrap();
    assert!(!album.songs.is_empty(), "{album:?}");
}
