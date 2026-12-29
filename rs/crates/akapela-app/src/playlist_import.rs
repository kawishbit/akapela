//! The checklist a Playlist Import starts from, opened from the import field
//! with a Spotify playlist or album link, or a YouTube playlist link. Every
//! song new here is ticked; one already in the Library, or earlier in the same
//! list, cannot be. One switch says whether each is separated once imported:
//! off for a playlist of karaoke videos, which have no vocals to remove. Start
//! creates the Tracks and goes to the Jobs page, where the import is followed.

use std::collections::HashSet;

use akapela_core::format::format_duration;
use akapela_core::i18n::{ErrorText, Param, Translator};
use akapela_core::{
    Backend, PlaylistImportStart, PlaylistPreview, PreviewSong, PreviewSongState, TrackId, separation_estimate_ms,
};
use dioxus::prelude::*;

use crate::AppBackend;
use crate::device::use_t;
use crate::icons::IconName;
use crate::jobs::use_jobs;
use crate::shell::{Screen, use_screen};
use crate::ui::{ErrorMessage, Icon, PrimaryButton};

const MINUTE: f64 = 60_000.0;

/// An estimate in the words the summary reads it in, rounded kindly: whole
/// minutes up to ten, then to five minutes, then from an hour up to ten
/// minutes. It is a guess, and says so by being round.
pub fn format_estimate(ms: f64, t: &Translator) -> String {
    if ms < MINUTE {
        return t.t("playlistImport.estimate.underMinute");
    }
    let minutes = ms / MINUTE;
    let say_minutes = |minutes: i64| t.with("playlistImport.estimate.minutes", &[("minutes", Param::from(minutes))]);
    if minutes < 10.0 {
        return say_minutes(minutes.round() as i64);
    }
    let by_five = (minutes / 5.0).round() as i64 * 5;
    if by_five < 60 {
        return say_minutes(by_five);
    }
    let rounded = (minutes / 10.0).round() as i64 * 10;
    let (hours, rest) = (rounded / 60, rounded % 60);
    if rest == 0 {
        t.with("playlistImport.estimate.hours", &[("hours", Param::from(hours))])
    } else {
        t.with("playlistImport.estimate.hoursMinutes", &[("hours", Param::from(hours)), ("minutes", Param::from(rest))])
    }
}

/// What the summary above Start says about the ticked songs.
pub fn summary(preview: &PlaylistPreview, ticked: &[&PreviewSong], separate: bool, t: &Translator) -> String {
    let count = ticked.len() as i64;
    if count == 0 {
        return t.t("playlistImport.nothingTicked");
    }
    if !separate {
        return t.plural("playlistImport.summaryNoSeparation", count, &[]);
    }
    let durations = ticked.iter().map(|song| song.song.duration_ms);
    let estimate = separation_estimate_ms(preview.separation_ms_per_audio_ms, durations);
    let time = format_estimate(estimate, t);
    t.plural("playlistImport.summary", count, &[("time", Param::from(time.as_str()))])
}

#[component]
pub fn PlaylistImportPage(url: String) -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let mut screen = use_screen();
    let preview = use_resource({
        let (backend, url) = (backend.clone(), url.clone());
        move || {
            let (backend, url) = (backend.clone(), url.clone());
            async move { backend.preview_playlist(url).await }
        }
    });

    rsx! {
        main { class: "mx-auto max-w-3xl px-6 pb-44 pt-6 sm:pb-32",
            button {
                r#type: "button",
                class: "mb-4 inline-flex h-11 items-center gap-2 rounded-pill pr-4 text-sm font-bold text-text-muted transition hover:text-text",
                onclick: move |_| screen.set(Screen::Library(String::new())),
                Icon { name: IconName::ArrowLeft, class: "size-4" }
                {t.t("common.library")}
            }
            match &*preview.read() {
                None => rsx! {
                    div { class: "flex items-center gap-2 text-sm text-text-muted",
                        Icon { name: IconName::LoaderCircle, class: "size-4 animate-spin" }
                        {t.t("playlistImport.loading")}
                    }
                },
                Some(Err(error)) => rsx! {
                    section { class: "flex flex-col items-start gap-4 rounded-[20px] bg-surface p-5",
                        h1 { class: "text-4xl font-black leading-none tracking-tight", {t.t("playlistImport.title")} }
                        ErrorMessage { error: Some(t.describe_error(error, None)) }
                        PrimaryButton { onclick: move |_| screen.set(Screen::Library(String::new())), {t.t("playlistImport.back")} }
                    }
                },
                Some(Ok(loaded)) => rsx! { Checklist { url: url.clone(), preview: loaded.clone() } },
            }
        }
    }
}

#[component]
fn Checklist(url: String, preview: PlaylistPreview) -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let jobs = use_jobs();
    let mut screen = use_screen();
    let mut ticked = use_signal({
        let preview = preview.clone();
        move || preview.tickable().map(|song| song.song.service_id.clone()).collect::<HashSet<String>>()
    });
    let mut separate = use_signal(|| true);
    let mut starting = use_signal(|| false);
    let mut start_error = use_signal(|| None::<ErrorText>);

    let tickable: Vec<&PreviewSong> = preview.tickable().collect();
    let ticked_songs: Vec<&PreviewSong> =
        tickable.iter().copied().filter(|song| ticked.read().contains(&song.song.service_id)).collect();
    let all_ticked = !tickable.is_empty() && ticked_songs.len() == tickable.len();
    let summary_text = summary(&preview, &ticked_songs, separate(), &t);
    let ticked_ids: Vec<String> = ticked_songs.iter().map(|song| song.song.service_id.clone()).collect();
    let tickable_ids: Vec<String> = tickable.iter().map(|song| song.song.service_id.clone()).collect();
    let nothing_tickable = tickable.is_empty();
    let listed = preview.songs.len() as i64;

    let start = move |_| {
        if ticked_ids.is_empty() || starting() {
            return;
        }
        let backend = backend.clone();
        let start = PlaylistImportStart { url: url.clone(), service_ids: ticked_ids.clone(), separate: separate() };
        starting.set(true);
        start_error.set(None);
        spawn(async move {
            match backend.start_playlist_import(start).await {
                Ok(_) => {
                    jobs.refresh(&backend, t).await;
                    screen.set(Screen::Jobs);
                }
                Err(error) => start_error.set(Some(t.describe_error(&error, None))),
            }
            starting.set(false);
        });
    };

    rsx! {
        header { class: "mb-4",
            p { class: "text-xs font-bold uppercase tracking-[1.4px] text-violet",
                {format!("{} · {}", t.t(&format!("playlistImport.kinds.{}", preview.kind.as_str())), t.plural("playlistImport.count", listed, &[]))}
            }
            h1 { class: "mt-1 break-words text-4xl font-black leading-none tracking-tight", "{preview.name}" }
            p { class: "mt-2 text-sm text-text-muted", {t.t(&format!("playlistImport.intro.{}", preview.service.as_str()))} }
            if preview.left_out > 0 {
                p { class: "mt-2 text-sm text-text-muted", {t.plural("playlistImport.leftOut", preview.left_out, &[])} }
            }
        }
        div { class: "mb-4 rounded-[20px] bg-surface p-4",
            label { class: "mb-3 flex cursor-pointer items-start gap-3",
                input {
                    r#type: "checkbox",
                    class: "mt-0.5 size-5 shrink-0 accent-[var(--color-accent)]",
                    checked: separate(),
                    onchange: move |event| separate.set(event.checked()),
                }
                span { class: "min-w-0 flex-1",
                    span { class: "block text-sm font-bold", {t.t("playlistImport.separate")} }
                    span { class: "block text-xs text-text-muted", {t.t("playlistImport.separateHint")} }
                }
            }
            div { class: "flex flex-col gap-3 sm:flex-row sm:items-center",
                p { class: "min-w-0 flex-1 text-sm", "aria-live": "polite", "{summary_text}" }
                PrimaryButton {
                    class: "shrink-0",
                    disabled: ticked_songs.is_empty() || starting(),
                    onclick: start,
                    if starting() {
                        Icon { name: IconName::LoaderCircle, class: "size-4 animate-spin" }
                    } else {
                        Icon { name: IconName::Play, class: "size-4" }
                    }
                    {t.t("playlistImport.start")}
                }
            }
            div { class: "mt-3", ErrorMessage { error: start_error() } }
        }
        div { class: "mb-3 flex justify-end",
            button {
                r#type: "button",
                class: "inline-flex h-11 items-center rounded-pill px-4 text-sm font-bold text-text-muted transition hover:text-text disabled:opacity-60",
                disabled: nothing_tickable,
                onclick: move |_| {
                    if all_ticked {
                        ticked.write().clear();
                    } else {
                        ticked.set(tickable_ids.iter().cloned().collect());
                    }
                },
                if all_ticked { {t.t("playlistImport.untickAll")} } else { {t.t("playlistImport.tickAll")} }
            }
        }
        ul { class: "flex flex-col gap-1",
            for (index, song) in preview.songs.iter().enumerate() {
                SongRow {
                    key: "{index}:{song.song.service_id}",
                    song: song.clone(),
                    ticked: song.state == PreviewSongState::New && ticked.read().contains(&song.song.service_id),
                    ontoggle: move |id: String| {
                        let mut ticked = ticked.write();
                        if !ticked.remove(&id) {
                            ticked.insert(id);
                        }
                    },
                }
            }
        }
    }
}

#[component]
fn SongRow(song: PreviewSong, ticked: bool, ontoggle: EventHandler<String>) -> Element {
    let t = use_t();
    let mut screen = use_screen();
    let new = song.state == PreviewSongState::New;
    let row = if new { "cursor-pointer hover:bg-surface-mid" } else { "opacity-50" };
    let label = t.with(
        "playlistImport.songLabel",
        &[("title", Param::from(song.song.title.as_str())), ("artist", Param::from(song.song.artist.as_str()))],
    );
    let id = song.song.service_id.clone();
    rsx! {
        li {
            label { class: "flex items-center gap-3 rounded-[6px] px-3 py-2 {row}",
                input {
                    r#type: "checkbox",
                    class: "size-5 shrink-0 accent-[var(--color-accent)]",
                    checked: ticked,
                    disabled: !new,
                    "aria-label": "{label}",
                    onchange: move |_| if new { ontoggle.call(id.clone()) },
                }
                span { class: "min-w-0 flex-1",
                    span { class: "block truncate text-sm font-bold", "{song.song.title}" }
                    span { class: "block truncate text-xs text-text-muted", "{song.song.artist}" }
                }
                span { class: "shrink-0 text-right text-xs text-text-muted",
                    match (song.state, &song.track_id) {
                        (PreviewSongState::InLibrary, Some(track)) => rsx! {
                            button {
                                r#type: "button",
                                class: "block font-bold text-text underline-offset-2 hover:underline",
                                onclick: { let track = TrackId(track.clone()); move |event: MouseEvent| {
                                    event.prevent_default();
                                    screen.set(Screen::Track(track.clone()));
                                } },
                                {t.t("playlistImport.inLibrary")}
                            }
                        },
                        (PreviewSongState::Duplicate, _) => rsx! {
                            span { class: "block font-bold", {t.t("playlistImport.duplicate")} }
                        },
                        _ => rsx! {},
                    }
                    if song.song.duration_ms > 0 {
                        span { class: "block tabular-nums", {format_duration(Some(song.song.duration_ms))} }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use akapela_core::i18n::Language;
    use akapela_core::{PlaylistKind, PlaylistService, PlaylistSong};

    use super::*;

    const EN: Translator = Translator { language: Language::En };
    const MIN: f64 = MINUTE;

    #[test]
    fn rounds_an_estimate_kindly() {
        assert_eq!(format_estimate(30_000.0, &EN), "under a minute");
        assert_eq!(format_estimate(4.4 * MIN, &EN), "4 min");
        assert_eq!(format_estimate(9.4 * MIN, &EN), "9 min");
        assert_eq!(format_estimate(23.0 * MIN, &EN), "25 min");
        assert_eq!(format_estimate(56.0 * MIN, &EN), "55 min");
        // 58 minutes rounds to an hour by fives, so it is read in hours.
        assert_eq!(format_estimate(58.0 * MIN, &EN), "1 h");
        assert_eq!(format_estimate(84.0 * MIN, &EN), "1 h 20 min");
        assert_eq!(format_estimate(122.0 * MIN, &EN), "2 h");
    }

    fn song(id: &str, duration_ms: i64) -> PreviewSong {
        PreviewSong {
            song: PlaylistSong { service_id: id.into(), artist: "A".into(), title: id.into(), duration_ms },
            state: PreviewSongState::New,
            track_id: None,
        }
    }

    #[test]
    fn sums_up_the_ticked_songs_with_and_without_separating() {
        let songs = vec![song("a", 4 * 60_000), song("b", 4 * 60_000)];
        let preview = PlaylistPreview {
            name: "Mix".into(),
            service: PlaylistService::Spotify,
            kind: PlaylistKind::Playlist,
            total: Some(2),
            left_out: 0,
            songs: songs.clone(),
            separation_ms_per_audio_ms: 1.0,
        };
        let ticked: Vec<&PreviewSong> = preview.songs.iter().collect();
        assert_eq!(summary(&preview, &ticked, true, &EN), "Import 2 songs. Separating them will take about 8 min.");
        assert_eq!(summary(&preview, &ticked[..1], false, &EN), "Import 1 song.");
        assert_eq!(summary(&preview, &[], true, &EN), "Tick the songs you want to import.");
    }
}
