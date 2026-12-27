//! The words on a Track's page: the Lyrics panel (where they come from, the
//! words themselves following the player, typing or pasting them) and the Song
//! panel (which Song the Track is, picked from a provider's matches or typed).

use std::rc::Rc;

use akapela_core::format::format_duration;
use akapela_core::i18n::{DescribeOptions, ErrorText, Translator};
use akapela_core::{
    Backend, ErrorCode, ImportState, Lyrics, LyricsFetch, LyricsKind, LyricsProviderName, LyricsTrouble,
    MANUAL_LYRICS_MAX_LENGTH, SONG_FIELD_MAX_LENGTH, SongGuess, SongMatch, SongSearch, Track, TrackLyrics, TrackSong,
    current_line_index, lyrics_text,
};
use dioxus::prelude::*;

use crate::AppBackend;
use crate::device::use_t;
use crate::icons::IconName;
use crate::lyrics_view::center_line;
use crate::player::use_player;
use crate::ui::{ConfirmDialog, ErrorMessage, Icon};

/// A Lyrics Provider as a singer reads it: a service's own name, or Manual in their Language.
fn provider_name(t: Translator, provider: LyricsProviderName) -> String {
    t.t(&format!("lyricsProviders.{}", provider.as_str()))
}

/// The chip beside the heading: Synced or Plain, and from where.
pub fn lyrics_chip(t: Translator, lyrics: &Lyrics) -> String {
    let provider = provider_name(t, lyrics.provider);
    let key = if lyrics.kind == LyricsKind::Synced { "lyricsPanel.chipSynced" } else { "lyricsPanel.chipPlain" };
    t.with(key, &[("provider", provider.as_str().into())])
}

fn lyrics_summary(t: Translator, lyrics: &Lyrics) -> String {
    let provider = provider_name(t, lyrics.provider);
    let count = lyrics.lines.len() as i64;
    let key = if lyrics.kind == LyricsKind::Synced { "lyricsPanel.summarySynced" } else { "lyricsPanel.summaryPlain" };
    t.plural(key, count, &[("provider", provider.as_str().into()), ("count", count.into())])
}

/// Why there are no Lyrics, in the words that say what to do about it.
pub fn empty_reason(t: Translator, track: &Track, error: Option<&LyricsTrouble>) -> String {
    if let Some(error) = error {
        return t
            .describe_failure(
                Some(&error.failure),
                Some(&error.message),
                DescribeOptions { keep_details: false, headline: None },
            )
            .message;
    }
    if track.song.is_none() {
        return t.t("lyricsPanel.noSong");
    }
    if track.lyrics_provider == LyricsProviderName::Manual {
        return t.t("lyricsPanel.manual");
    }
    t.with("lyricsPanel.notFound", &[("provider", provider_name(t, track.lyrics_provider).as_str().into())])
}

/// Both panels, sharing the Track's Lyrics: confirming a Song fetches them,
/// and the Lyrics panel shows them. `onchanged` reloads the page, since a
/// Song can bring an artist and a cover with it.
#[component]
pub fn WordsPanels(track: Track, onchanged: EventHandler<()>) -> Element {
    let backend = use_context::<AppBackend>();
    let mut lyrics = use_signal(|| None::<Lyrics>);
    let mut error = use_signal(|| None::<LyricsTrouble>);
    let id = track.id.clone();
    let loaded = use_resource(move || {
        let (backend, id) = (backend.clone(), id.clone());
        async move { backend.lyrics(id).await }
    });
    use_effect(move || {
        if let Some(Ok(found)) = &*loaded.read() {
            lyrics.set(found.clone());
        }
    });
    let changed = move |answer: TrackLyrics| {
        lyrics.set(answer.lyrics);
        error.set(answer.lyrics_error);
        onchanged.call(());
    };
    rsx! {
        LyricsPanel { track: track.clone(), lyrics: lyrics(), error: error(), onchanged: changed }
        SongPanel { track, onconfirmed: changed }
    }
}

#[component]
fn LyricsPanel(
    track: Track,
    lyrics: Option<Lyrics>,
    error: Option<LyricsTrouble>,
    onchanged: EventHandler<TrackLyrics>,
) -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let player = use_player();
    let mut busy = use_signal(|| false);
    let mut fetching = use_signal(|| None::<LyricsProviderName>);
    let mut action_error = use_signal(|| None::<ErrorText>);
    // The fetch the singer is being asked about, held until they answer.
    let mut pending_fetch = use_signal(|| None::<LyricsProviderName>);
    let mut editing = use_signal(|| false);
    let mut draft = use_signal(String::new);
    let mut saving_default = use_signal(|| false);
    let mut settings_asked = use_signal(|| 0u32);
    let settings = use_resource({
        let backend = backend.clone();
        move || {
            settings_asked();
            let backend = backend.clone();
            async move { backend.lyrics_settings().await }
        }
    });
    let settings = settings.read().as_ref().and_then(|answer| answer.as_ref().ok()).cloned();
    let providers = settings.as_ref().map(|s| s.lyrics_providers.clone()).unwrap_or_default();

    // The words follow the player while it has this Track.
    let state = player.state.read();
    let current = match &lyrics {
        Some(lyrics) if state.holds(&track.id) => current_line_index(
            lyrics.kind,
            &lyrics.lines,
            state.position_ms as f64,
            track.lyrics_offset_ms,
            state.duration_ms as f64,
        ),
        _ => None,
    };
    drop(state);
    let mut list = use_signal(|| None::<Rc<MountedData>>);
    let mut lines = use_signal(Vec::<Option<Rc<MountedData>>>::new);
    use_effect(use_reactive!(|current| {
        let line = current.and_then(|index| lines.peek().get(index).cloned().flatten());
        if let (Some(list), Some(line)) = (list.peek().clone(), line) {
            spawn(async move { center_line(&list, &line, true).await });
        }
    }));

    let fetch_from = {
        let (backend, id) = (backend.clone(), track.id.clone());
        move |provider: LyricsProviderName, overwrite_manual: bool| {
            let (backend, id) = (backend.clone(), id.clone());
            busy.set(true);
            fetching.set(Some(provider));
            action_error.set(None);
            spawn(async move {
                match backend.fetch_lyrics(id, LyricsFetch { provider: Some(provider), overwrite_manual }).await {
                    Ok(answer) => {
                        pending_fetch.set(None);
                        editing.set(false);
                        onchanged.call(answer);
                    }
                    Err(error) if error.code() == ErrorCode::manualLyricsOverwrite => pending_fetch.set(Some(provider)),
                    Err(error) => action_error.set(Some(t.describe_error(&error, None))),
                }
                busy.set(false);
                fetching.set(None);
            });
        }
    };
    let mut save_typed = {
        let (backend, id) = (backend.clone(), track.id.clone());
        move |_| {
            let (backend, id, text) = (backend.clone(), id.clone(), draft());
            busy.set(true);
            action_error.set(None);
            spawn(async move {
                match backend.save_manual_lyrics(id, text).await {
                    Ok(answer) => {
                        editing.set(false);
                        onchanged.call(answer);
                    }
                    Err(error) => action_error.set(Some(t.describe_error(&error, None))),
                }
                busy.set(false);
            });
        }
    };
    let set_default = {
        let backend = backend.clone();
        let provider = track.lyrics_provider;
        move |_| {
            let backend = backend.clone();
            saving_default.set(true);
            spawn(async move {
                if let Err(error) = backend.set_default_lyrics_provider(provider).await {
                    action_error.set(Some(t.describe_error(&error, None)));
                }
                saving_default.set(false);
                settings_asked += 1;
            });
        }
    };

    let chip = lyrics.as_ref().filter(|_| !editing()).map(|lyrics| lyrics_chip(t, lyrics));
    let summary = lyrics.as_ref().map(|lyrics| lyrics_summary(t, lyrics));
    let can_set_default = settings.as_ref().is_some_and(|settings| {
        track.lyrics_provider != settings.default_lyrics_provider
            && settings.lyrics_providers.contains(&track.lyrics_provider)
    });
    let has_song = track.song.is_some();
    let count = lyrics.as_ref().map_or(0, |lyrics| lyrics.lines.len());
    let small_button = "inline-flex h-9 items-center gap-1.5 rounded-pill bg-card px-3.5 text-xs font-bold text-text transition hover:bg-card-alt disabled:opacity-60";

    rsx! {
        section { class: "flex flex-col rounded-[18px] bg-surface p-5",
            h2 { class: "flex items-center justify-between gap-3 text-[17px] font-extrabold tracking-tight text-text",
                {t.t("lyricsPanel.heading")}
                if let Some(chip) = chip {
                    span {
                        class: "inline-flex h-[26px] min-w-0 items-center gap-1.5 rounded-pill bg-accent/14 px-2.5 text-xs font-bold text-accent-text",
                        title: summary.clone().unwrap_or_default(),
                        Icon { name: IconName::Check, class: "size-3.5 shrink-0" }
                        span { class: "truncate", "{chip}" }
                    }
                }
            }
            if !editing() {
                if let Some(lyrics) = lyrics.clone() {
                    ol {
                        class: "relative mt-3 max-h-64 overflow-y-auto pr-1 [mask-image:linear-gradient(transparent,#000_12%,#000_88%,transparent)] [scrollbar-width:thin]",
                        "aria-label": summary.clone().unwrap_or_default(),
                        onmounted: move |event| list.set(Some(event.data())),
                        for (index, line) in lyrics.lines.into_iter().enumerate() {
                            li {
                                key: "{index}",
                                class: if current == Some(index) { "min-h-[1.875rem] py-[3px] text-base font-bold text-text transition-colors" } else { "min-h-[1.875rem] py-[3px] text-base font-bold text-text-muted transition-colors" },
                                onmounted: move |event| {
                                    let mut all = lines.write();
                                    all.resize(count, None);
                                    if let Some(slot) = all.get_mut(index) {
                                        *slot = Some(event.data());
                                    }
                                },
                                "{line.text}"
                            }
                        }
                    }
                } else {
                    p { class: if error.is_some() { "mt-3 text-sm text-negative" } else { "mt-3 text-sm text-text-muted" },
                        {empty_reason(t, &track, error.as_ref())}
                    }
                }
                div { class: "mt-4 flex flex-wrap items-center gap-2",
                    // Where the Lyrics come from. Providers this Akapela has no token for are not here at all.
                    div { class: "flex items-center gap-0.5 rounded-pill bg-card p-[3px]", role: "group", "aria-label": t.t("lyricsPanel.providerLabel"),
                        for provider in providers {
                            button {
                                key: "{provider.as_str()}",
                                r#type: "button",
                                class: if provider == track.lyrics_provider { "inline-flex h-8 items-center gap-1.5 rounded-pill bg-text px-3 text-xs font-bold text-ground transition disabled:opacity-60" } else { "inline-flex h-8 items-center gap-1.5 rounded-pill px-3 text-xs font-bold text-text-muted transition hover:text-text disabled:opacity-60" },
                                "aria-pressed": "{provider == track.lyrics_provider}",
                                disabled: busy(),
                                onclick: {
                                    let (mut fetch_from, current) = (fetch_from.clone(), track.lyrics_provider);
                                    move |_| if provider != current { fetch_from(provider, false) }
                                },
                                if fetching() == Some(provider) {
                                    Icon { name: IconName::LoaderCircle, class: "size-3.5 animate-spin" }
                                }
                                {provider_name(t, provider)}
                            }
                        }
                    }
                    if has_song && track.lyrics_provider != LyricsProviderName::Manual {
                        button {
                            r#type: "button",
                            class: small_button,
                            disabled: busy(),
                            onclick: {
                                let (mut fetch_from, provider) = (fetch_from.clone(), track.lyrics_provider);
                                move |_| fetch_from(provider, false)
                            },
                            Icon { name: if busy() { IconName::LoaderCircle } else { IconName::RefreshCw }, class: if busy() { "size-3.5 animate-spin" } else { "size-3.5" } }
                            {t.t("lyricsPanel.fetchAgain")}
                        }
                    }
                    button {
                        r#type: "button",
                        class: small_button,
                        onclick: {
                            let lyrics = lyrics.clone();
                            move |_| {
                                draft.set(lyrics.as_ref().map(|lyrics| lyrics_text(&lyrics.lines)).unwrap_or_default());
                                editing.set(true);
                            }
                        },
                        Icon { name: if lyrics.is_some() { IconName::Pencil } else { IconName::ClipboardPaste }, class: "size-3.5" }
                        if lyrics.is_some() { {t.t("lyricsPanel.edit")} } else { {t.t("lyricsPanel.paste")} }
                    }
                }
                if can_set_default {
                    button {
                        r#type: "button",
                        class: "mt-1 inline-flex h-8 items-center self-start rounded-pill text-xs font-bold text-text-muted transition hover:text-text disabled:opacity-60",
                        disabled: saving_default(),
                        onclick: set_default,
                        {t.with("lyricsPanel.useForNew", &[("provider", provider_name(t, track.lyrics_provider).as_str().into())])}
                    }
                }
            } else {
                // Typing or pasting the words. Whatever comes out of here is Manual.
                form {
                    class: "mt-3",
                    onsubmit: move |event| { event.prevent_default(); save_typed(()) },
                    label { class: "text-sm text-text-muted", r#for: "lyrics-text", {t.t("lyricsPanel.editHint")} }
                    textarea {
                        id: "lyrics-text",
                        rows: "12",
                        class: "mt-2 w-full rounded-[12px] bg-surface-mid p-3 font-mono text-sm leading-relaxed text-text placeholder:text-text-muted focus:outline-none focus:shadow-[var(--shadow-inset-border)]",
                        maxlength: "{MANUAL_LYRICS_MAX_LENGTH}",
                        placeholder: t.t("lyricsPanel.placeholder"),
                        spellcheck: "false",
                        value: "{draft}",
                        oninput: move |event| draft.set(event.value()),
                    }
                    div { class: "mt-3 flex flex-wrap items-center gap-2",
                        button {
                            r#type: "submit",
                            class: "inline-flex h-11 items-center gap-2 rounded-pill bg-accent shadow-glow px-6 text-sm font-bold text-accent-ink transition hover:brightness-110 disabled:opacity-60",
                            disabled: busy() || draft().trim().is_empty(),
                            if busy() {
                                Icon { name: IconName::LoaderCircle, class: "size-4 animate-spin" }
                            }
                            {t.t("lyricsPanel.save")}
                        }
                        button {
                            r#type: "button",
                            class: "inline-flex h-11 items-center rounded-pill px-4 text-sm font-bold text-text-muted transition hover:text-text",
                            onclick: move |_| editing.set(false),
                            {t.t("common.cancel")}
                        }
                    }
                }
            }
            div { class: "mt-3", ErrorMessage { error: action_error() } }
            ConfirmDialog {
                open: pending_fetch().is_some(),
                title: t.t("lyricsPanel.replaceTitle"),
                message: t.with("lyricsPanel.replaceMessage", &[("provider", pending_fetch().map(|p| provider_name(t, p)).unwrap_or_default().as_str().into())]),
                confirm_label: t.t("songPanel.replace"),
                busy: busy(),
                onconfirm: {
                    let mut fetch_from = fetch_from.clone();
                    move |_| if let Some(provider) = pending_fetch() { fetch_from(provider, true) }
                },
                oncancel: move |_| pending_fetch.set(None),
            }
        }
    }
}

/// What a match is listed with under its name: the album, its length, and
/// whether the provider says it is instrumental.
pub fn match_details(t: Translator, found: &SongMatch) -> String {
    let mut details = found.album.clone().unwrap_or_else(|| t.t("songPanel.unknownAlbum"));
    if let Some(ms) = found.duration_ms {
        details += &format!(" · {}", format_duration(Some(ms)));
    }
    if found.instrumental {
        details += &format!(" · {}", t.t("songPanel.instrumental"));
    }
    details
}

#[component]
fn SongPanel(track: Track, onconfirmed: EventHandler<TrackLyrics>) -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let mut choosing = use_signal(|| false);
    let mut artist = use_signal(String::new);
    let mut title = use_signal(String::new);
    let mut search = use_signal(|| None::<SongSearch>);
    let mut searching = use_signal(|| false);
    let mut search_error = use_signal(|| None::<ErrorText>);
    let mut confirming = use_signal(|| None::<String>);
    let mut confirm_error = use_signal(|| None::<ErrorText>);
    // The Song the singer is being asked about, held until they answer.
    let mut pending = use_signal(|| None::<(TrackSong, String)>);

    let run_search = {
        let (backend, id) = (backend.clone(), track.id.clone());
        move |use_typed: bool| {
            let (backend, id) = (backend.clone(), id.clone());
            let requested = if use_typed {
                SongGuess { artist: artist.peek().trim().to_owned(), title: title.peek().trim().to_owned() }
            } else {
                SongGuess { artist: String::new(), title: String::new() }
            };
            searching.set(true);
            search_error.set(None);
            spawn(async move {
                match backend.search_songs(id, requested).await {
                    Ok(found) => {
                        if !use_typed {
                            artist.set(found.artist.clone());
                            title.set(found.title.clone());
                        }
                        search.set(Some(found));
                    }
                    Err(error) => search_error.set(Some(t.describe_error(&error, None))),
                }
                searching.set(false);
            });
        }
    };
    let mut open_chooser = {
        let mut run_search = run_search.clone();
        move || {
            choosing.set(true);
            if search.peek().is_none() {
                run_search(false);
            }
        }
    };
    // A ready Track with no Song is what the singer came here to fix, so the search runs unasked.
    let unconfirmed = track.import_state == ImportState::Ready && track.song.is_none();
    use_hook({
        let mut open_chooser = open_chooser.clone();
        move || {
            if unconfirmed {
                open_chooser();
            }
        }
    });

    let confirm = {
        let (backend, id) = (backend.clone(), track.id.clone());
        move |song: TrackSong, key: String, overwrite_manual: bool| {
            let (backend, id) = (backend.clone(), id.clone());
            confirming.set(Some(key.clone()));
            confirm_error.set(None);
            spawn(async move {
                match backend.confirm_song(id, song.clone(), overwrite_manual).await {
                    Ok(answer) => {
                        pending.set(None);
                        choosing.set(false);
                        search.set(None);
                        onconfirmed.call(answer);
                    }
                    // Confirming fetches Lyrics, which would replace typed ones: ask first.
                    Err(error) if error.code() == ErrorCode::manualLyricsOverwrite => pending.set(Some((song, key))),
                    Err(error) => confirm_error.set(Some(t.describe_error(&error, None))),
                }
                confirming.set(None);
            });
        }
    };

    let typed_artist = artist().trim().to_owned();
    let typed_title = title().trim().to_owned();
    let can_confirm_typed = !typed_artist.is_empty() && !typed_title.is_empty();
    let input = "h-11 min-w-0 flex-1 rounded-pill bg-surface-mid px-4 text-sm text-text placeholder:text-text-muted focus:outline-none focus:shadow-[var(--shadow-inset-border)]";
    let provider = search().map(|found| found.provider);

    rsx! {
        section { class: "rounded-[18px] bg-surface p-5",
            h2 { class: "text-[17px] font-extrabold tracking-tight text-text", {t.t("songPanel.heading")} }
            if let Some(song) = track.song.clone().filter(|_| !choosing()) {
                div { class: "mt-3 flex flex-col gap-3 sm:flex-row sm:items-center sm:gap-4",
                    div { class: "min-w-0 sm:flex-1",
                        p { class: "truncate text-base font-bold", "{song.artist} · {song.title}" }
                        p { class: "mt-0.5 truncate text-sm text-text-muted",
                            {t.with("songPanel.lookedUpOn", &[("provider", provider_name(t, track.lyrics_provider).as_str().into())])}
                        }
                    }
                    button {
                        r#type: "button",
                        class: "inline-flex h-10 shrink-0 items-center rounded-pill bg-card px-4 text-sm font-bold text-text transition hover:bg-card-alt",
                        onclick: move |_| open_chooser(),
                        {t.t("songPanel.change")}
                    }
                }
            } else {
                p { class: "mt-1 text-sm text-text-muted", {t.t("songPanel.intro")} }
                form {
                    class: "mt-3 flex flex-col gap-2 sm:flex-row",
                    onsubmit: {
                        let mut run_search = run_search.clone();
                        move |event: FormEvent| { event.prevent_default(); run_search(true) }
                    },
                    input {
                        r#type: "text",
                        class: input,
                        placeholder: t.t("songPanel.artist"),
                        "aria-label": t.t("songPanel.artist"),
                        maxlength: "{SONG_FIELD_MAX_LENGTH}",
                        value: "{artist}",
                        oninput: move |event| artist.set(event.value()),
                    }
                    input {
                        r#type: "text",
                        class: input,
                        placeholder: t.t("songPanel.title"),
                        "aria-label": t.t("songPanel.title"),
                        maxlength: "{SONG_FIELD_MAX_LENGTH}",
                        value: "{title}",
                        oninput: move |event| title.set(event.value()),
                    }
                    button {
                        r#type: "submit",
                        class: "inline-flex h-11 shrink-0 items-center justify-center gap-2 rounded-pill bg-surface-mid px-5 text-sm font-bold text-text transition hover:bg-card disabled:opacity-60",
                        disabled: searching() || typed_title.is_empty(),
                        Icon { name: if searching() { IconName::LoaderCircle } else { IconName::Search }, class: if searching() { "size-4 animate-spin" } else { "size-4" } }
                        {t.t("songPanel.search")}
                    }
                }
                div { class: "mt-3", ErrorMessage { error: search_error() } }
                match search() {
                    Some(found) if !found.matches.is_empty() => rsx! {
                        ul { class: "mt-3 flex flex-col gap-1",
                            for (index, found) in found.matches.into_iter().enumerate() {
                                {
                                    let key = provider.and_then(|p| found.song.provider_ids.get(&p).cloned()).unwrap_or_else(|| index.to_string());
                                    let busy_here = confirming().as_deref() == Some(key.as_str());
                                    rsx! {
                                        li { key: "{key}",
                                            button {
                                                r#type: "button",
                                                class: "flex w-full items-center gap-3 rounded-[6px] px-3 py-2 text-left transition hover:bg-surface-mid disabled:opacity-60",
                                                disabled: confirming().is_some(),
                                                onclick: {
                                                    let (mut confirm, song, key) = (confirm.clone(), found.song.clone(), key.clone());
                                                    move |_| confirm(song.clone(), key.clone(), false)
                                                },
                                                if busy_here {
                                                    Icon { name: IconName::LoaderCircle, class: "size-4 shrink-0 animate-spin text-accent-text" }
                                                } else {
                                                    Icon { name: IconName::Check, class: "size-4 shrink-0 text-text-muted" }
                                                }
                                                span { class: "min-w-0 flex-1",
                                                    span { class: "block truncate text-sm font-bold", "{found.song.artist} · {found.song.title}" }
                                                    span { class: "block truncate text-xs text-text-muted", {match_details(t, &found)} }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    },
                    Some(found) if !searching() => rsx! {
                        p { class: "mt-3 text-sm text-text-muted",
                            {t.with("songPanel.noMatches", &[
                                ("artist", if found.artist.is_empty() { t.t("songPanel.thatArtist") } else { found.artist.clone() }.as_str().into()),
                                ("title", found.title.as_str().into()),
                            ])}
                        }
                    },
                    _ => rsx! {},
                }
                if !typed_title.is_empty() && typed_artist.is_empty() {
                    p { class: "mt-3 text-sm text-text-muted", {t.t("songPanel.addArtist")} }
                }
                div { class: "mt-3 flex flex-wrap items-center gap-2",
                    button {
                        r#type: "button",
                        class: "inline-flex h-11 items-center gap-2 rounded-pill bg-surface-mid px-5 text-sm font-bold text-text transition hover:bg-card disabled:opacity-60",
                        disabled: !can_confirm_typed || confirming().is_some(),
                        onclick: {
                            let (mut confirm, artist, title) = (confirm.clone(), typed_artist.clone(), typed_title.clone());
                            move |_| {
                                let song = TrackSong { artist: artist.clone(), title: title.clone(), provider_ids: Default::default(), album_art_url: None };
                                confirm(song, "typed".into(), false)
                            }
                        },
                        if confirming().as_deref() == Some("typed") {
                            Icon { name: IconName::LoaderCircle, class: "size-4 animate-spin" }
                        }
                        if can_confirm_typed {
                            {t.with("songPanel.useTyped", &[("song", format!("{typed_artist} · {typed_title}").as_str().into())])}
                        } else {
                            {t.t("songPanel.useWhatITyped")}
                        }
                    }
                    if track.song.is_some() {
                        button {
                            r#type: "button",
                            class: "inline-flex h-11 items-center rounded-pill px-4 text-sm font-bold text-text-muted transition hover:text-text",
                            onclick: move |_| choosing.set(false),
                            {t.t("common.cancel")}
                        }
                    }
                }
                div { class: "mt-3", ErrorMessage { error: confirm_error() } }
            }
            ConfirmDialog {
                open: pending().is_some(),
                title: t.t("songPanel.replaceTitle"),
                message: t.t("songPanel.replaceMessage"),
                confirm_label: t.t("songPanel.replace"),
                busy: confirming().is_some(),
                onconfirm: {
                    let mut confirm = confirm.clone();
                    move |_| if let Some((song, key)) = pending() { confirm(song, key, true) }
                },
                oncancel: move |_| pending.set(None),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use akapela_core::i18n::Language;
    use akapela_core::{LyricsLine, SongProviderIds, TrackId};

    use super::*;

    const EN_T: Translator = Translator { language: Language::En };

    fn lyrics(kind: LyricsKind, provider: LyricsProviderName, count: usize) -> Lyrics {
        Lyrics {
            track_id: TrackId("t".into()),
            provider,
            kind,
            lines: (0..count).map(|i| LyricsLine::plain(format!("line {i}"))).collect(),
            fetched_at: 0,
        }
    }

    #[test]
    fn the_chip_and_summary_say_what_kind_and_from_where() {
        assert_eq!(lyrics_chip(EN_T, &lyrics(LyricsKind::Synced, LyricsProviderName::Lrclib, 2)), "Synced · LRCLIB");
        assert_eq!(lyrics_chip(EN_T, &lyrics(LyricsKind::Plain, LyricsProviderName::Genius, 2)), "Plain · Genius");
        assert_eq!(
            lyrics_summary(EN_T, &lyrics(LyricsKind::Synced, LyricsProviderName::Lrclib, 1)),
            "Synced Lyrics from LRCLIB · 1 line"
        );
    }

    #[test]
    fn a_match_lists_its_album_length_and_whether_it_has_words() {
        let mut found = SongMatch {
            song: TrackSong {
                artist: "The Beatles".into(),
                title: "Yesterday".into(),
                provider_ids: SongProviderIds::new(),
                album_art_url: None,
            },
            album: None,
            duration_ms: None,
            instrumental: false,
        };
        assert_eq!(match_details(EN_T, &found), "Unknown album");
        found.album = Some("Help!".into());
        found.duration_ms = Some(125_000);
        found.instrumental = true;
        assert_eq!(match_details(EN_T, &found), "Help! · 2:05 · instrumental");
    }
}
