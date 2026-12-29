//! Playlist Imports, ported from tests/api/playlist-imports.test.ts and
//! tests/unit/playlist-follow-up.test.ts. Spotify is a fake reader; a YouTube
//! playlist goes through the real reader over yt-dlp's faked listing; the
//! search, the download and the Lyrics Provider are fakes too.

mod harness;

use akapela_core::{
    Backend, ErrorCode, FetchedLyrics, ImportState, JobState, JobType, Lane, LyricsKind, LyricsLine,
    LyricsProviderName, Playlist, PlaylistImportStart, PlaylistKind, PlaylistSong, RemoteBackend, SeparationState,
    SongGuess, SourceMetadata, TrackId, TrackSong, YoutubeSearchResult,
};
use harness::{TestApi, song_match, tone};
use serde_json::{Value, json};

const URL: &str = "https://open.spotify.com/playlist/37i9dQZF1DX4UtSsGT1Sbe?si=abc";
const YOUTUBE_URL: &str = "https://www.youtube.com/playlist?list=PLx0sYbCqOb8TBPRdmBHs5Iftvv9TPboYG";

fn spotify_song(artist: &str, title: &str, duration_ms: i64) -> PlaylistSong {
    let id = title.to_lowercase().replace(|c: char| !c.is_ascii_alphanumeric(), "");
    PlaylistSong { service_id: format!("spotify:track:{id}"), artist: artist.into(), title: title.into(), duration_ms }
}

fn under_pressure() -> PlaylistSong {
    spotify_song("Queen, David Bowie", "Under Pressure", 248_000)
}
fn dont_stop() -> PlaylistSong {
    spotify_song("Queen", "Don't Stop Me Now", 209_000)
}
fn take_on_me() -> PlaylistSong {
    spotify_song("a-ha", "Take On Me", 225_000)
}

fn serve_playlist(api: &TestApi, songs: Vec<PlaylistSong>) {
    let total = Some(songs.len() as i64);
    *api.spotify.playlist.lock().unwrap() =
        Some(Playlist { name: "All Out 80s".into(), kind: PlaylistKind::Playlist, total, left_out: 0, songs });
}

fn serve_eighties(api: &TestApi) {
    serve_playlist(api, vec![under_pressure(), dont_stop(), take_on_me()]);
}

fn song_json(song: &PlaylistSong) -> Value {
    serde_json::to_value(song).unwrap()
}

fn with(mut value: Value, extra: Value) -> Value {
    value.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    value
}

async fn preview(api: &TestApi, url: &str) -> harness::TestResponse {
    api.post("/api/playlist-imports/preview", json!({ "url": url })).await
}

async fn start(api: &TestApi, ids: &[String], url: &str) -> Value {
    let started = api.post("/api/playlist-imports", json!({ "url": url, "serviceIds": ids })).await;
    assert_eq!(started.status, 200, "{:?}", String::from_utf8_lossy(&started.body));
    started.json()
}

fn ids(songs: &[PlaylistSong]) -> Vec<String> {
    songs.iter().map(|song| song.service_id.clone()).collect()
}

/// A Track imported by hand, with a Song confirmed on it. Its import never runs.
fn track_with_song(api: &TestApi, artist: &str, title: &str) -> String {
    let id = api.library().start_upload(&format!("{title}.mp3"), b"ID3").unwrap().track.id;
    let song =
        TrackSong { artist: artist.into(), title: title.into(), provider_ids: Default::default(), album_art_url: None };
    api.library().save_song(&id, &song).unwrap();
    id.0
}

fn labelled(api: &TestApi, playlist_import_id: &str) -> Vec<akapela_core::Job> {
    let mut jobs: Vec<_> = api
        .library()
        .jobs()
        .unwrap()
        .into_iter()
        .filter(|job| job.playlist_import_id.as_deref() == Some(playlist_import_id))
        .collect();
    jobs.sort_by_key(|job| job.created_at);
    jobs
}

fn track_count(api: &TestApi) -> usize {
    api.library().tracks().unwrap().len()
}

/// Runs the playlist Lane until it is empty. Separations are left queued:
/// their slice runs them.
fn run_playlist_lane(api: &TestApi) {
    while api.backend.runner().run_once(Some(Lane::Playlist)).unwrap() {}
}

/// A video yt-dlp will hand over for any link: a second of tone.
fn downloadable(api: &TestApi, title: &str, song: Option<SongGuess>) {
    *api.sources.audio.lock().unwrap() = akapela_dsp::wav::pcm16_bytes(&tone(1.0, 44_100, 2)).unwrap();
    *api.sources.metadata.lock().unwrap() =
        SourceMetadata { title: title.into(), duration_ms: Some(1000), thumbnail_url: None, song };
}

fn search_result(id: &str, title: &str, uploader: &str, duration_ms: i64) -> YoutubeSearchResult {
    YoutubeSearchResult {
        url: format!("https://www.youtube.com/watch?v={id}"),
        title: title.into(),
        uploader: Some(uploader.into()),
        duration_ms: Some(duration_ms),
    }
}

mod previewing {
    use super::*;

    #[tokio::test]
    async fn lists_the_playlists_name_kind_total_and_songs_each_new() {
        let api = TestApi::new();
        serve_eighties(&api);
        let res = preview(&api, URL).await;
        assert_eq!(res.status, 200);
        let body = res.json();
        assert_eq!(
            (body["name"].clone(), body["kind"].clone(), body["total"].clone()),
            (json!("All Out 80s"), json!("playlist"), json!(3))
        );
        assert_eq!(body["service"], "spotify");
        let expected: Vec<Value> = [under_pressure(), dont_stop(), take_on_me()]
            .iter()
            .map(|song| with(song_json(song), json!({ "state": "new" })))
            .collect();
        assert_eq!(body["songs"], json!(expected));
        let read = api.spotify.read.lock().unwrap().clone();
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].id, "37i9dQZF1DX4UtSsGT1Sbe");
    }

    #[tokio::test]
    async fn a_song_another_track_has_is_in_the_library_with_that_track() {
        let api = TestApi::new();
        serve_eighties(&api);
        let existing = track_with_song(&api, "Queen", "Don't Stop Me Now");
        let songs = preview(&api, URL).await.json()["songs"].clone();
        assert_eq!(songs[1], with(song_json(&dont_stop()), json!({ "state": "inLibrary", "trackId": existing })));
        assert_eq!(songs[0]["state"], "new");
    }

    #[tokio::test]
    async fn a_song_repeated_is_a_duplicate_after_its_first_time_and_a_remaster_is_not() {
        let api = TestApi::new();
        let again = PlaylistSong { service_id: "spotify:track:again".into(), ..dont_stop() };
        serve_playlist(
            &api,
            vec![dont_stop(), spotify_song("Queen", "Don't Stop Me Now - Remastered 2011", 210_000), again],
        );
        let songs = preview(&api, URL).await.json()["songs"].clone();
        let states: Vec<&Value> = songs.as_array().unwrap().iter().map(|song| &song["state"]).collect();
        assert_eq!(states, [&json!("new"), &json!("new"), &json!("duplicate")]);
    }

    #[tokio::test]
    async fn a_mix_or_a_link_that_is_no_playlist_is_refused_without_reading_it() {
        let api = TestApi::new();
        let mix = preview(&api, "https://www.youtube.com/playlist?list=RDdQw4w9WgXcQ").await;
        assert_eq!((mix.status.as_u16(), mix.json()["data"]["code"].clone()), (400, json!("unsupportedYoutubeList")));
        let track = preview(&api, "https://open.spotify.com/track/37i9dQZF1DX4UtSsGT1Sbe").await;
        assert_eq!((track.status.as_u16(), track.json()["data"]["code"].clone()), (400, json!("invalidPlaylistLink")));
        assert!(api.spotify.read.lock().unwrap().is_empty());
        assert!(api.sources.listed.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn passes_the_readers_refusal_through_with_its_code_and_anything_else_is_a_502() {
        let api = TestApi::new();
        for (error, status) in [
            (akapela_core::playlist_too_long(json!(150)), 422),
            (akapela_core::Error::new(ErrorCode::playlistNotFound, "gone"), 404),
            (akapela_core::Error::new(ErrorCode::playlistUnreadable, "changed"), 502),
            (akapela_core::Error::unexpected("Spotify answered HTTP 503"), 502),
        ] {
            *api.spotify.error.lock().unwrap() = Some(error.clone());
            let res = preview(&api, URL).await;
            assert_eq!(res.status.as_u16(), status, "{error:?}");
            let body = res.json();
            assert_eq!(body["data"], serde_json::to_value(&error.failure).unwrap());
            assert_eq!(body["statusMessage"], error.message);
        }
    }

    #[tokio::test]
    async fn with_no_separations_to_go_on_estimates_about_70_s_per_4_minutes() {
        let api = TestApi::new();
        serve_eighties(&api);
        let rate = preview(&api, URL).await.json()["separationMsPerAudioMs"].as_f64().unwrap();
        assert!((rate - 70.0 / 240.0).abs() < 1e-9);
    }
}

mod starting {
    use super::*;

    #[tokio::test]
    async fn makes_a_track_per_chosen_song_its_song_confirmed_with_one_labelled_import_job_each() {
        let api = TestApi::new();
        serve_eighties(&api);
        let body = start(&api, &ids(&[under_pressure(), take_on_me()]), URL).await;
        assert_eq!(body["skipped"], json!([]));
        let created = body["created"].as_array().unwrap();
        assert_eq!(created.len(), 2);
        let first = &created[0];
        assert_eq!(first["title"], "Under Pressure");
        assert_eq!(first["artist"], "Queen, David Bowie");
        assert_eq!(first["song"]["artist"], "Queen, David Bowie");
        assert_eq!(first["song"]["title"], "Under Pressure");
        assert_eq!(first["durationMs"], 248_000);
        assert_eq!((first["sourceKind"].clone(), first["sourceRef"].clone()), (json!("youtube"), json!("")));
        assert_eq!(first["importState"], "importing");

        let id = body["playlistImportId"].as_str().unwrap();
        let jobs = labelled(&api, id);
        let summary: Vec<(JobType, String, String)> = jobs
            .iter()
            .map(|job| (job.job_type, job.target_id.clone().unwrap(), job.playlist_import_name.clone().unwrap()))
            .collect();
        assert_eq!(
            summary,
            [
                (JobType::Import, created[0]["id"].as_str().unwrap().to_owned(), "All Out 80s".to_owned()),
                (JobType::Import, created[1]["id"].as_str().unwrap().to_owned(), "All Out 80s".to_owned()),
            ]
        );
        let lanes: Vec<Value> =
            api.get("/api/jobs").await.json().as_array().unwrap().iter().map(|j| j["lane"].clone()).collect();
        assert_eq!(lanes, [json!("playlist"), json!("playlist")]);
    }

    #[tokio::test]
    async fn skips_a_song_another_track_has_by_now_and_says_so() {
        let api = TestApi::new();
        serve_eighties(&api);
        let existing = track_with_song(&api, "Queen", "Don't Stop Me Now");
        let body = start(&api, &ids(&[dont_stop(), take_on_me()]), URL).await;
        let titles: Vec<&Value> = body["created"].as_array().unwrap().iter().map(|t| &t["title"]).collect();
        assert_eq!(titles, [&json!("Take On Me")]);
        assert_eq!(body["skipped"], json!([with(song_json(&dont_stop()), json!({ "trackId": existing }))]));
    }

    #[tokio::test]
    async fn two_imports_of_one_playlist_started_together_make_each_track_once() {
        let api = TestApi::new();
        serve_eighties(&api);
        let all = ids(&[under_pressure(), dont_stop(), take_on_me()]);
        let (first, second) = tokio::join!(start(&api, &all, URL), start(&api, &all, URL));
        let count = |body: &Value, key: &str| body[key].as_array().unwrap().len();
        assert_eq!(count(&first, "created") + count(&second, "created"), 3);
        assert_eq!(count(&first, "skipped") + count(&second, "skipped"), 3);
        assert_eq!(track_count(&api), 3);
    }

    #[tokio::test]
    async fn a_song_repeated_is_made_once_and_ids_the_playlist_does_not_list_are_ignored() {
        let api = TestApi::new();
        let again = PlaylistSong { service_id: "spotify:track:again".into(), ..dont_stop() };
        serve_playlist(&api, vec![dont_stop(), again.clone()]);
        let body =
            start(&api, &[dont_stop().service_id, again.service_id, "spotify:track:not-in-it".into()], URL).await;
        assert_eq!(body["created"].as_array().unwrap().len(), 1);
        assert_eq!(body["skipped"].as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_malformed_request_or_a_refusal_to_read_creates_nothing() {
        let api = TestApi::new();
        serve_eighties(&api);
        for body in [
            json!({ "url": URL }),
            json!({ "url": URL, "serviceIds": [] }),
            json!({ "url": URL, "serviceIds": [42] }),
            json!({ "url": URL, "serviceIds": [take_on_me().service_id], "separate": "yes" }),
        ] {
            assert_eq!(api.post("/api/playlist-imports", body.clone()).await.status, 400, "{body}");
        }
        *api.spotify.error.lock().unwrap() = Some(akapela_core::playlist_too_long(json!(150)));
        let refused =
            api.post("/api/playlist-imports", json!({ "url": URL, "serviceIds": [take_on_me().service_id] })).await;
        assert_eq!(refused.status, 422);
        assert_eq!(track_count(&api), 0);
    }

    #[tokio::test]
    async fn whether_to_separate_is_remembered_on_its_jobs_and_is_on_unless_turned_off() {
        let api = TestApi::new();
        serve_eighties(&api);
        let on = start(&api, &ids(&[take_on_me()]), URL).await;
        assert_eq!(on["created"][0]["job"]["playlistImportSeparate"], true);
        let off = api
            .post(
                "/api/playlist-imports",
                json!({ "url": URL, "serviceIds": [dont_stop().service_id], "separate": false }),
            )
            .await
            .json();
        assert_eq!(off["created"][0]["job"]["playlistImportSeparate"], false);
    }

    #[tokio::test]
    async fn cancelling_one_of_its_imports_deletes_that_track_which_frees_its_song() {
        let api = TestApi::new();
        serve_eighties(&api);
        let body = start(&api, &ids(&[take_on_me()]), URL).await;
        let job = labelled(&api, body["playlistImportId"].as_str().unwrap()).remove(0);
        assert_eq!(api.post(&format!("/api/jobs/{}/cancel", job.id), json!({})).await.status, 200);
        let track = body["created"][0]["id"].as_str().unwrap();
        assert_eq!(api.get(&format!("/api/tracks/{track}")).await.status, 404);
        assert_eq!(start(&api, &ids(&[take_on_me()]), URL).await["created"].as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn the_app_starts_and_previews_through_its_remote_backend_too() {
        let api = TestApi::new();
        let remote = RemoteBackend::new(api.serve().await);
        serve_eighties(&api);
        let preview = remote.preview_playlist(URL.into()).await.unwrap();
        assert_eq!(preview.tickable().count(), 3);
        let started = remote
            .start_playlist_import(PlaylistImportStart {
                url: URL.into(),
                service_ids: ids(&[take_on_me()]),
                separate: false,
            })
            .await
            .unwrap();
        assert_eq!(started.created[0].track.title, "Take On Me");
        assert_eq!(started.created[0].job.as_ref().unwrap().playlist_import_separate, Some(false));
        assert_eq!(remote.cancel_playlist_import(started.playlist_import_id.clone()).await.unwrap(), 1);
        assert_eq!(remote.cancel_playlist_import(started.playlist_import_id).await.unwrap(), 0);
        let refused = remote.preview_playlist("https://example.com".into()).await.unwrap_err();
        assert_eq!(refused.code(), ErrorCode::invalidPlaylistLink);
    }
}

mod importing_from_spotify {
    use super::*;

    #[tokio::test]
    async fn finds_the_song_on_youtube_keeps_its_title_fetches_its_lyrics_and_queues_its_separation() {
        let api = TestApi::new();
        serve_eighties(&api);
        api.lrclib.knows(vec![song_match("Queen", "Don't Stop Me Now", LyricsProviderName::Lrclib)]);
        api.lrclib.has_lyrics(
            "Don't Stop Me Now",
            FetchedLyrics { kind: LyricsKind::Plain, lines: vec![LyricsLine::plain("Tonight I'm gonna have myself")] },
        );
        *api.sources.results.lock().unwrap() = vec![
            search_result("aaaaaaaaaaa", "Queen - Don't Stop Me Now (Official Video)", "Queen Official", 209_000),
            search_result("bbbbbbbbbbb", "Don't Stop Me Now (Remastered 2011)", "Queen - Topic", 211_000),
        ];
        downloadable(&api, "Don't Stop Me Now (Remastered 2011)", None);
        let remaster = spotify_song("Queen", "Don't Stop Me Now - Remastered 2011", 209_000);
        serve_playlist(&api, vec![remaster.clone()]);
        let body = start(&api, &ids(&[remaster]), URL).await;
        let id = TrackId(body["created"][0]["id"].as_str().unwrap().to_owned());

        run_playlist_lane(&api);

        assert_eq!(*api.sources.searched.lock().unwrap(), ["Queen - Don't Stop Me Now - Remastered 2011"]);
        let track = api.library().track(&id).unwrap();
        assert_eq!(track.import_state, ImportState::Ready);
        // The Topic upload, which is the recording itself, and kept as the Source for a retry.
        assert_eq!(track.source_ref, "https://www.youtube.com/watch?v=bbbbbbbbbbb");
        // The playlist's title, not the video's; the Song as Spotify gave it, with the provider's handle.
        assert_eq!(track.title, "Don't Stop Me Now - Remastered 2011");
        let song = track.song.unwrap();
        assert_eq!(song.title, "Don't Stop Me Now - Remastered 2011");
        assert_eq!(
            song.provider_ids.get(&LyricsProviderName::Lrclib).map(String::as_str),
            Some("Queen:Don't Stop Me Now")
        );
        // Searched without the edition note, at the length the playlist listed.
        let searched = api.lrclib.searched.lock().unwrap().clone();
        assert_eq!(searched[0].guess.title, "Don't Stop Me Now");
        assert_eq!(searched[0].duration_ms, Some(209_000));
        assert_eq!(api.library().lyrics(&id).unwrap().unwrap().provider, LyricsProviderName::Lrclib);
        // Then a Separation, with the default Model, as part of the same Playlist Import.
        assert_eq!(track.separation_state, SeparationState::Separating);
        let separation = api.library().jobs().unwrap().into_iter().find(|j| j.job_type == JobType::Separate).unwrap();
        assert_eq!(separation.playlist_import_id.as_deref(), body["playlistImportId"].as_str());
        assert_eq!(separation.separation_model, Some(akapela_core::SeparationModel::default()));
        assert_eq!(separation.lane(), Lane::Heavy);
        assert_eq!(separation.state, JobState::Queued);
    }

    #[tokio::test]
    async fn tries_the_first_of_several_artists_alone_and_is_fine_with_no_lyrics() {
        let api = TestApi::new();
        api.lrclib.knows(vec![song_match("Queen", "Under Pressure", LyricsProviderName::Lrclib)]);
        api.lrclib.match_artist.store(true, std::sync::atomic::Ordering::SeqCst);
        *api.sources.results.lock().unwrap() =
            vec![search_result("aaaaaaaaaaa", "Under Pressure", "Queen - Topic", 248_000)];
        downloadable(&api, "Under Pressure", None);
        serve_playlist(&api, vec![spotify_song("Queen, David Bowie", "Under Pressure - Remastered 2011", 248_000)]);
        let body = api
            .post(
                "/api/playlist-imports",
                json!({ "url": URL, "serviceIds": ["spotify:track:underpressureremastered2011"], "separate": false }),
            )
            .await
            .json();
        let id = TrackId(body["created"][0]["id"].as_str().unwrap().to_owned());
        run_playlist_lane(&api);
        let artists: Vec<String> = api.lrclib.searched.lock().unwrap().iter().map(|q| q.guess.artist.clone()).collect();
        assert_eq!(artists, ["Queen, David Bowie", "Queen"]);
        let track = api.library().track(&id).unwrap();
        assert_eq!(track.import_state, ImportState::Ready);
        let song = track.song.as_ref().unwrap();
        assert_eq!(
            song.provider_ids.get(&LyricsProviderName::Lrclib).map(String::as_str),
            Some("Queen:Under Pressure")
        );
        // The provider has no words for it, which is fine.
        assert!(api.library().lyrics(&id).unwrap().is_none());
        // Turned off, so nothing to separate.
        assert_eq!(track.separation_state, SeparationState::None);
        assert!(!api.library().jobs().unwrap().iter().any(|j| j.job_type == JobType::Separate));
    }

    #[tokio::test]
    async fn a_lyrics_provider_that_fails_leaves_the_track_ready_and_still_separates_it() {
        let api = TestApi::new();
        *api.lrclib.search_error.lock().unwrap() = Some(api.lrclib.unreachable());
        *api.sources.results.lock().unwrap() =
            vec![search_result("aaaaaaaaaaa", "Take On Me", "a-ha - Topic", 225_000)];
        downloadable(&api, "Take On Me", None);
        serve_playlist(&api, vec![take_on_me()]);
        let id = start(&api, &ids(&[take_on_me()]), URL).await["created"][0]["id"].as_str().unwrap().to_owned();
        run_playlist_lane(&api);
        let track = api.library().track(&TrackId(id)).unwrap();
        assert_eq!((track.import_state, track.separation_state), (ImportState::Ready, SeparationState::Separating));
    }

    #[tokio::test]
    async fn found_nothing_on_youtube_it_fails_asking_for_a_link_and_is_retried_from_one() {
        let api = TestApi::new();
        let remote = RemoteBackend::new(api.serve().await);
        // Nothing within ten seconds of the song.
        *api.sources.results.lock().unwrap() = vec![search_result("aaaaaaaaaaa", "Take On Me (Live)", "a-ha", 300_000)];
        serve_playlist(&api, vec![take_on_me()]);
        let body = start(&api, &ids(&[take_on_me()]), URL).await;
        let playlist_import_id = body["playlistImportId"].as_str().unwrap().to_owned();
        let id = TrackId(body["created"][0]["id"].as_str().unwrap().to_owned());
        run_playlist_lane(&api);

        let failed = remote.track_with_job(id.clone()).await.unwrap();
        assert_eq!(failed.track.import_state, ImportState::Failed);
        let job = failed.job.clone().unwrap();
        assert_eq!(job.error_code, Some(ErrorCode::noYoutubeMatch));
        assert_eq!(job.error_params.as_ref().unwrap()["artist"], "a-ha");
        assert!(failed.needs_youtube_link());

        // Not from the Jobs page, which has no link to give, nor without one.
        let refused = api.post(&format!("/api/jobs/{}/retry", job.id), json!({})).await;
        assert_eq!(
            (refused.status.as_u16(), refused.json()["data"]["code"].clone()),
            (409, json!("youtubeLinkNeeded"))
        );
        let refused = api.post(&format!("/api/tracks/{id}/retry"), json!({})).await;
        assert_eq!(refused.json()["data"]["code"], "youtubeLinkNeeded");
        let refused =
            api.post(&format!("/api/tracks/{id}/retry"), json!({ "url": "https://open.spotify.com/track/x" })).await;
        assert_eq!(
            (refused.status.as_u16(), refused.json()["data"]["code"].clone()),
            (400, json!("invalidYoutubeUrl"))
        );

        // Its Song stays reserved meanwhile.
        let other = api.library().start_upload("x.mp3", b"ID3").unwrap().track.id;
        let song = TrackSong {
            artist: "a-ha".into(),
            title: "Take On Me".into(),
            provider_ids: Default::default(),
            album_art_url: None,
        };
        assert_eq!(api.library().save_song(&other, &song).unwrap_err().code(), ErrorCode::songInLibrary);

        let retried = remote.retry_import(id.clone(), Some("https://youtu.be/djV11Xbc914".into())).await.unwrap();
        assert_eq!(retried.track.import_state, ImportState::Importing);
        assert_eq!(retried.track.source_ref, "https://www.youtube.com/watch?v=djV11Xbc914");
        assert_eq!(retried.track.song.as_ref().unwrap().title, "Take On Me");
        assert_eq!(retried.job.as_ref().unwrap().playlist_import_id.as_deref(), Some(playlist_import_id.as_str()));
        assert_eq!(retried.job.unwrap().lane(), Lane::Playlist);

        downloadable(&api, "a-ha - Take On Me (Official Video)", None);
        run_playlist_lane(&api);
        let track = remote.track(id).await.unwrap();
        assert_eq!((track.import_state, track.title.as_str()), (ImportState::Ready, "Take On Me"));
        // The link was used as it was; nothing was searched again.
        assert_eq!(api.sources.searched.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_failed_download_retried_from_the_jobs_page_keeps_its_label_its_lane_and_its_choice() {
        let api = TestApi::new();
        *api.sources.results.lock().unwrap() =
            vec![search_result("djV11Xbc914", "Take On Me", "a-ha - Topic", 225_000)];
        *api.sources.download_error.lock().unwrap() =
            Some(akapela_core::Error::new(ErrorCode::ytDlpFailed, "ERROR: HTTP Error 403"));
        serve_playlist(&api, vec![take_on_me()]);
        let body = api
            .post(
                "/api/playlist-imports",
                json!({ "url": URL, "serviceIds": [take_on_me().service_id], "separate": false }),
            )
            .await
            .json();
        let job = body["created"][0]["job"]["id"].as_str().unwrap().to_owned();
        run_playlist_lane(&api);
        assert_eq!(api.library().job(&job).unwrap().state, JobState::Failed);

        let retried = api.post(&format!("/api/jobs/{job}/retry"), json!({})).await.json();
        assert_eq!(retried["playlistImportId"], body["playlistImportId"]);
        assert_eq!(
            (retried["playlistImportName"].clone(), retried["playlistImportSeparate"].clone()),
            (json!("All Out 80s"), json!(false))
        );
        let listed = api.get("/api/jobs").await.json();
        let row = listed.as_array().unwrap().iter().find(|j| j["id"] == retried["id"]).unwrap().clone();
        assert_eq!(row["lane"], "playlist");
    }
}

mod cancel_all {
    use super::*;

    #[tokio::test]
    async fn cancels_only_that_playlist_imports_unfinished_jobs_each_the_usual_way() {
        let api = TestApi::new();
        *api.sources.results.lock().unwrap() =
            vec![search_result("aaaaaaaaaaa", "Under Pressure", "Queen - Topic", 248_000)];
        downloadable(&api, "Under Pressure", None);
        serve_eighties(&api);
        let mine = start(&api, &ids(&[under_pressure()]), URL).await;
        // The first imports and queues its Separation; the next two are still queued.
        run_playlist_lane(&api);
        let separating = mine["created"][0]["id"].as_str().unwrap().to_owned();
        let more = start(&api, &ids(&[dont_stop(), take_on_me()]), URL).await;
        let by_hand = api.library().start_upload("mine.mp3", b"ID3").unwrap().track.id;

        let id = mine["playlistImportId"].as_str().unwrap();
        assert_eq!(
            api.post(&format!("/api/playlist-imports/{id}/cancel"), json!({})).await.json(),
            json!({ "cancelled": 1 })
        );
        // Its Separation is cancelled, and the Track it was for stays, imported.
        let track = api.library().track(&TrackId(separating)).unwrap();
        assert_eq!((track.import_state, track.separation_state), (ImportState::Ready, SeparationState::None));

        let id = more["playlistImportId"].as_str().unwrap();
        assert_eq!(
            api.post(&format!("/api/playlist-imports/{id}/cancel"), json!({})).await.json(),
            json!({ "cancelled": 2 })
        );
        for created in more["created"].as_array().unwrap() {
            assert_eq!(api.get(&format!("/api/tracks/{}", created["id"].as_str().unwrap())).await.status, 404);
        }
        // Someone else's import, by hand, goes on.
        assert_eq!(api.library().track(&by_hand).unwrap().import_state, ImportState::Importing);
        assert_eq!(
            api.post(&format!("/api/playlist-imports/{id}/cancel"), json!({})).await.json(),
            json!({ "cancelled": 0 })
        );

        // Clearing finished Jobs takes the groups' rows with them.
        api.post("/api/jobs/clear", json!({})).await;
        let listed = api.get("/api/jobs").await.json();
        assert!(listed.as_array().unwrap().iter().all(|job| job["playlistImportId"].is_null()), "{listed}");
    }
}

mod from_youtube {
    use super::*;

    const KARAOKE: (&str, &str, &str, f64) = ("dQw4w9WgXcQ", "Bohemian Rhapsody (Karaoke Version)", "Sing King", 359.0);
    const TOPIC: (&str, &str, &str, f64) = ("fJ9rUzIMcZQ", "Bohemian Rhapsody", "Queen - Topic", 354.0);

    fn serve_youtube(api: &TestApi, videos: &[(&str, &str, &str, f64)], private: usize) {
        let mut entries: Vec<Value> = videos
            .iter()
            .map(|(id, title, channel, duration)| json!({ "id": id, "title": title, "channel": channel, "duration": duration }))
            .collect();
        entries.extend((0..private).map(|n| json!({ "id": format!("private{n:04}"), "title": "[Private video]" })));
        let listing = json!({ "_type": "playlist", "title": "Karaoke Night", "playlist_count": entries.len(), "entries": entries });
        *api.sources.playlist.lock().unwrap() = Some(listing.to_string());
    }

    #[tokio::test]
    async fn previews_each_video_as_new_and_says_how_many_were_left_out() {
        let api = TestApi::new();
        serve_youtube(&api, &[KARAOKE, TOPIC], 2);
        let body = preview(&api, YOUTUBE_URL).await.json();
        assert_eq!(
            (body["name"].clone(), body["service"].clone(), body["leftOut"].clone()),
            (json!("Karaoke Night"), json!("youtube"), json!(2))
        );
        assert_eq!(
            body["songs"],
            json!([
                { "serviceId": KARAOKE.0, "artist": "Sing King", "title": KARAOKE.1, "durationMs": 359_000, "state": "new" },
                { "serviceId": TOPIC.0, "artist": "Queen", "title": TOPIC.1, "durationMs": 354_000, "state": "new" },
            ])
        );
        assert_eq!(*api.sources.listed.lock().unwrap(), [YOUTUBE_URL]);
        assert!(api.spotify.read.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_video_already_a_tracks_source_is_in_the_library_and_a_repeat_is_a_duplicate() {
        let api = TestApi::new();
        serve_youtube(&api, &[KARAOKE, TOPIC, KARAOKE], 0);
        let existing = api.library().start_youtube("https://youtu.be/fJ9rUzIMcZQ").unwrap().track.id.0;
        let songs = preview(&api, YOUTUBE_URL).await.json()["songs"].clone();
        let states: Vec<&Value> = songs.as_array().unwrap().iter().map(|s| &s["state"]).collect();
        assert_eq!(states, [&json!("new"), &json!("inLibrary"), &json!("duplicate")]);
        assert_eq!(songs[1]["trackId"], existing);
    }

    #[tokio::test]
    async fn two_videos_with_the_channel_and_title_of_one_song_are_both_new() {
        let api = TestApi::new();
        serve_youtube(&api, &[KARAOKE, ("aaaaaaaaaaa", KARAOKE.1, KARAOKE.2, KARAOKE.3)], 0);
        track_with_song(&api, "Sing King", KARAOKE.1);
        let songs = preview(&api, YOUTUBE_URL).await.json()["songs"].clone();
        assert!(songs.as_array().unwrap().iter().all(|s| s["state"] == "new"), "{songs}");
    }

    #[tokio::test]
    async fn a_playlist_youtube_has_no_public_copy_of_is_not_found() {
        let api = TestApi::new();
        let res = preview(&api, YOUTUBE_URL).await;
        assert_eq!((res.status.as_u16(), res.json()["data"]["code"].clone()), (404, json!("playlistNotFound")));
    }

    #[tokio::test]
    async fn makes_a_track_per_chosen_video_with_its_link_and_title_and_no_song_and_skips_one_there_by_now() {
        let api = TestApi::new();
        serve_youtube(&api, &[KARAOKE, TOPIC], 0);
        let existing = api.library().start_youtube("https://youtu.be/dQw4w9WgXcQ").unwrap().track.id.0;
        let body = start(&api, &[KARAOKE.0.into(), TOPIC.0.into()], YOUTUBE_URL).await;
        let created = body["created"].as_array().unwrap();
        assert_eq!(created.len(), 1);
        let track = &created[0];
        assert_eq!(
            (track["title"].clone(), track["artist"].clone(), track["song"].clone()),
            (json!(TOPIC.1), Value::Null, Value::Null)
        );
        assert_eq!(track["durationMs"], 354_000);
        assert_eq!(track["sourceRef"], format!("https://www.youtube.com/watch?v={}", TOPIC.0));
        assert_eq!(body["skipped"][0]["trackId"], existing);
        assert_eq!(body["skipped"][0]["serviceId"], KARAOKE.0);
        let jobs = labelled(&api, body["playlistImportId"].as_str().unwrap());
        assert_eq!(jobs[0].playlist_import_name.as_deref(), Some("Karaoke Night"));
    }

    #[tokio::test]
    async fn once_imported_a_video_takes_the_song_youtube_names_unless_another_track_has_it() {
        let api = TestApi::new();
        api.lrclib.knows(vec![song_match("Queen", "Bohemian Rhapsody", LyricsProviderName::Lrclib)]);
        api.lrclib.has_lyrics(
            "Bohemian Rhapsody",
            FetchedLyrics { kind: LyricsKind::Plain, lines: vec![LyricsLine::plain("Is this the real life?")] },
        );
        let named = SongGuess { artist: "Queen".into(), title: "Bohemian Rhapsody".into() };
        downloadable(&api, "Queen - Bohemian Rhapsody (Official Video)", Some(named));
        serve_youtube(&api, &[TOPIC, ("aaaaaaaaaaa", "Bohemian Rhapsody (Live)", "Queen", 354.0)], 0);
        let body = start(&api, &[TOPIC.0.into(), "aaaaaaaaaaa".into()], YOUTUBE_URL).await;
        let first = TrackId(body["created"][0]["id"].as_str().unwrap().to_owned());
        let second = TrackId(body["created"][1]["id"].as_str().unwrap().to_owned());
        run_playlist_lane(&api);

        let track = api.library().track(&first).unwrap();
        // The listing's title stays; the Song and its artist are YouTube's.
        assert_eq!((track.title.as_str(), track.artist.as_deref()), (TOPIC.1, Some("Queen")));
        assert_eq!(track.song.as_ref().unwrap().title, "Bohemian Rhapsody");
        assert_eq!(api.library().lyrics(&first).unwrap().unwrap().provider, LyricsProviderName::Lrclib);
        assert_eq!(track.separation_state, SeparationState::Separating);
        // The second names the same Song, which the first has: it goes on without one, and is separated all the same.
        let track = api.library().track(&second).unwrap();
        assert!(track.song.is_none());
        assert_eq!((track.import_state, track.separation_state), (ImportState::Ready, SeparationState::Separating));
        assert!(api.sources.searched.lock().unwrap().is_empty());
    }
}
