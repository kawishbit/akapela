//! The whole Library, as a wall of posters or one Track per row. The search
//! is the header box's; the filter chips and the page are kept while the
//! singer is elsewhere, so coming back from a Track lands where they left.

use std::time::Duration;

use akapela_core::i18n::{ErrorText, Param, Translator};
use akapela_core::library_view::{
    LIBRARY_PAGE_SIZE, LibraryFilter, LibrarySort, LibraryView, PageLink, library_filter_counts, page_links, paginate,
    sort_library,
};
use akapela_core::{Backend, ImportState, JobState, SeparationState, TrackId, TrackWithJob};
use dioxus::prelude::*;

use crate::device::{use_prefs, use_t};
use crate::importer::{ChooseFiles, upload_formats, use_importer};
use crate::jobs::use_jobs;
use crate::timer::sleep;
use crate::track_edit::TrackEditDialog;
use crate::ui::{ConfirmDialog, ErrorMessage, Icon, IconName};
use crate::{AppBackend, LibraryVersion, Screen, clock};

/// Where the singer was on the Library: kept for the next visit.
#[derive(Clone, Copy)]
pub struct LibraryPlace {
    filter: Signal<LibraryFilter>,
    page: Signal<usize>,
}

pub fn use_library_place_provider() {
    use_context_provider(|| LibraryPlace { filter: Signal::new(LibraryFilter::All), page: Signal::new(1) });
}

/// While anything imports or separates, the list is read again this often.
const POLL: Duration = Duration::from_millis(1000);

fn is_working(track: &TrackWithJob) -> bool {
    track.track.import_state == ImportState::Importing || track.track.separation_state == SeparationState::Separating
}

/// How far an import has got: its Job's progress while it runs.
fn progress(track: &TrackWithJob) -> f64 {
    track.job.as_ref().filter(|job| job.state == JobState::Running).map_or(0.0, |job| job.progress as f64)
}

/// What a card says about an import still going.
fn import_label(track: &TrackWithJob, t: &Translator) -> String {
    match &track.job {
        Some(job) if job.state != JobState::Queued => {
            t.with("trackCard.importing", &[("progress", Param::from(job.progress))])
        }
        _ => t.t("trackCard.waiting"),
    }
}

fn filter_key(filter: LibraryFilter) -> String {
    format!("library.filters.{}", filter.as_str())
}

/// Shared look of the two segmented toggles in the header.
fn segment(on: bool) -> &'static str {
    if on { "bg-text text-ground" } else { "text-text-muted hover:text-text" }
}

#[component]
pub fn LibraryScreen(query: String) -> Element {
    let backend = use_context::<AppBackend>();
    let version = use_context::<LibraryVersion>().0;
    let place = use_context::<LibraryPlace>();
    let mut prefs = use_prefs();
    let jobs = use_jobs();
    let t = use_t();
    let mut tick = use_signal(|| 0u32);
    let actions = use_card_actions();
    let action_error = actions.error;

    let tracks = use_resource({
        let backend = backend.clone();
        use_reactive!(|query| {
            version();
            tick();
            let backend = backend.clone();
            async move { backend.tracks(query).await }
        })
    });
    // Imports and Separations show their progress without a reload.
    use_future(move || async move {
        loop {
            sleep(POLL).await;
            let working = matches!(&*tracks.peek(), Some(Ok(list)) if list.iter().any(is_working));
            if working {
                tick += 1;
            }
        }
    });

    let refresh = {
        let backend = backend.clone();
        move || {
            let backend = backend.clone();
            spawn(async move {
                tick += 1;
                jobs.refresh(&backend, t).await;
            });
        }
    };

    let retry = {
        let (backend, refresh) = (backend.clone(), refresh.clone());
        move |id: TrackId| actions.retry(backend.clone(), t, id, refresh.clone())
    };

    let list: Vec<TrackWithJob> = match &*tracks.read() {
        Some(Ok(list)) => list.clone(),
        _ => Vec::new(),
    };
    let loading = tracks.read().is_none();
    let load_error = match &*tracks.read() {
        Some(Err(error)) => Some(t.describe_error(error, None)),
        _ => None,
    };
    let view = prefs.read().library_view;
    let sort = prefs.read().library_sort;
    let filter = (place.filter)();
    let counts = library_filter_counts(list.iter().map(|t| &t.track));
    let shown: Vec<TrackWithJob> = list.iter().filter(|t| filter.matches(&t.track)).cloned().collect();
    let current = paginate(&sort_library(&shown, sort), (place.page)(), LIBRARY_PAGE_SIZE);

    rsx! {
        main { class: "mx-auto max-w-7xl px-6 pb-44 pt-6 sm:pb-32",
            header { class: "mb-5 flex flex-wrap items-end justify-between gap-4",
                div {
                    h1 { class: "text-4xl font-black leading-none tracking-tight sm:text-5xl", {t.t("library.title")} }
                    if !query.trim().is_empty() {
                        p { class: "mt-2 text-sm text-text-muted",
                            {t.with("library.searchingFor", &[("query", Param::from(query.trim()))])}
                        }
                    }
                }
                if !list.is_empty() {
                    div { class: "flex flex-wrap items-center gap-2",
                        div { class: "flex items-center gap-1 rounded-pill bg-surface p-1", role: "group", "aria-label": t.t("library.sort.label"),
                            for option in LibrarySort::ALL {
                                button {
                                    r#type: "button",
                                    class: "h-8 rounded-pill px-3.5 text-xs font-bold transition {segment(option == sort)}",
                                    "aria-pressed": "{option == sort}",
                                    onclick: move |_| prefs.write().library_sort = option,
                                    {t.t(&format!("library.sort.{}", option.as_str()))}
                                }
                            }
                        }
                        div { class: "flex items-center gap-1 rounded-pill bg-surface p-1", role: "group", "aria-label": t.t("library.view"),
                            for option in LibraryView::ALL {
                                button {
                                    r#type: "button",
                                    class: "flex size-8 items-center justify-center rounded-pill transition {segment(option == view)}",
                                    "aria-pressed": "{option == view}",
                                    "aria-label": t.t(&format!("library.views.{}", option.as_str())),
                                    title: t.t(&format!("library.views.{}", option.as_str())),
                                    onclick: move |_| prefs.write().library_view = option,
                                    Icon { name: if option == LibraryView::Grid { IconName::LayoutGrid } else { IconName::List } }
                                }
                            }
                        }
                    }
                }
            }

            if !list.is_empty() {
                nav { class: "mb-6 flex flex-wrap gap-2", "aria-label": t.t("library.filters.label"),
                    for (option, count) in LibraryFilter::ALL.into_iter().zip(counts) {
                        button {
                            r#type: "button",
                            class: "inline-flex h-9 items-center gap-1.5 rounded-pill px-4 text-sm font-bold transition {chip(option == filter)}",
                            "aria-current": if option == filter { "true" },
                            onclick: move |_| {
                                let (mut filter, mut page) = (place.filter, place.page);
                                filter.set(option);
                                page.set(1);
                            },
                            {t.t(&filter_key(option))}
                            span { class: "tabular-nums opacity-70", "{count}" }
                        }
                    }
                }
            }

            if action_error().is_some() || load_error.is_some() {
                div { class: "mb-6 rounded-[12px] bg-surface p-3", ErrorMessage { error: action_error().or(load_error.clone()) } }
            }

            if !current.items.is_empty() {
                if view == LibraryView::Grid {
                    section { class: "grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6", "aria-label": t.t("library.tracks"),
                        for track in current.items.iter().cloned() {
                            TrackCard {
                                key: "{track.track.id}",
                                track: track.clone(),
                                onedit: move |id| actions.edit(id),
                                ondelete: move |track| actions.ask_delete(track),
                                onretry: retry.clone(),
                                onretried: { let refresh = refresh.clone(); move |_| refresh() },
                            }
                        }
                    }
                } else {
                    section { class: "rounded-[20px] bg-surface p-1.5 sm:p-2", "aria-label": t.t("library.tracks"),
                        ul { class: "flex flex-col",
                            for track in current.items.iter().cloned() {
                                TrackRow {
                                    key: "{track.track.id}",
                                    track: track.clone(),
                                    onedit: move |id| actions.edit(id),
                                    ondelete: move |track| actions.ask_delete(track),
                                    onretry: retry.clone(),
                                    onretried: { let refresh = refresh.clone(); move |_| refresh() },
                                }
                            }
                        }
                    }
                }
                if current.page_count > 1 {
                    Pager { page: current.page, page_count: current.page_count, first: current.first, last: current.last, total: current.total }
                }
            } else if !loading && (!query.trim().is_empty() || !list.is_empty()) {
                section { class: "flex flex-col items-center justify-center rounded-[22px] bg-surface px-6 py-16 text-center",
                    div { class: "mb-5 flex size-20 items-center justify-center rounded-full bg-card",
                        Icon { name: IconName::Music2, class: "size-9 text-text-muted" }
                    }
                    h2 { class: "text-xl font-extrabold tracking-tight",
                        if query.trim().is_empty() {
                            {t.t("library.noFilterMatches")}
                        } else {
                            {t.with("library.noMatches", &[("query", Param::from(query.trim()))])}
                        }
                    }
                    p { class: "mt-2 max-w-sm text-sm text-text-muted",
                        if query.trim().is_empty() { {t.t("library.noFilterMatchesHint")} } else { {t.t("library.noMatchesHint")} }
                    }
                }
            } else if !loading && load_error.is_none() {
                DropHere {}
            }

            CardDialogs { actions, tracks: list.clone(), onchanged: { let refresh = refresh.clone(); move |_| refresh() } }
        }
    }
}

/// Deleting, editing and retrying a Track from its card: the same on the
/// Library and on Tonight's shelf.
#[derive(Clone, Copy, PartialEq)]
pub struct CardActions {
    pending_delete: Signal<Option<TrackWithJob>>,
    deleting: Signal<bool>,
    editing: Signal<Option<TrackId>>,
    pub error: Signal<Option<ErrorText>>,
}

pub fn use_card_actions() -> CardActions {
    CardActions {
        pending_delete: use_signal(|| None),
        deleting: use_signal(|| false),
        editing: use_signal(|| None),
        error: use_signal(|| None),
    }
}

impl CardActions {
    pub fn edit(mut self, id: TrackId) {
        self.editing.set(Some(id));
    }

    pub fn ask_delete(mut self, track: TrackWithJob) {
        self.pending_delete.set(Some(track));
    }

    /// Imports a failed Track again, then reads the list back.
    pub fn retry(mut self, backend: AppBackend, t: Translator, id: TrackId, refresh: impl Fn() + 'static) {
        self.error.set(None);
        spawn(async move {
            if let Err(error) = backend.retry_import(id, None).await {
                self.error.set(Some(t.describe_error(&error, None)));
            }
            refresh();
        });
    }
}

/// The confirmation a delete asks for, saying when the Track is in the
/// Queue, and the dialog that edits a Track: both for the cards in `tracks`.
#[component]
pub fn CardDialogs(actions: CardActions, tracks: Vec<TrackWithJob>, onchanged: EventHandler<()>) -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let player = crate::player::use_player();
    let queue = crate::queue::use_queue();
    let CardActions { mut pending_delete, mut deleting, mut editing, mut error } = actions;

    let confirm_delete = move |_| {
        let Some(track) = pending_delete() else { return };
        deleting.set(true);
        error.set(None);
        let backend = backend.clone();
        spawn(async move {
            match backend.delete_track(track.track.id.clone()).await {
                Ok(()) => {
                    // A deleted Track can no longer play.
                    if player.state.peek().holds(&track.track.id) {
                        player.close();
                    }
                    pending_delete.set(None);
                    queue.forget_track(&track.track.id);
                }
                Err(failure) => error.set(Some(t.describe_error(&failure, None))),
            }
            deleting.set(false);
            onchanged.call(());
        });
    };
    let delete_message = pending_delete()
        .map(|track| {
            let title = Param::from(track.track.title.as_str());
            // Deleting a Track takes its Queue Entries with it; say so, so it is not a surprise.
            match queue.count_for(&track.track.id) as i64 {
                0 => t.with("library.deleteMessage", &[("title", title)]),
                queued => t.plural("library.deleteMessageQueued", queued, &[("title", title)]),
            }
        })
        .unwrap_or_default();
    let editing_track = editing().and_then(|id| tracks.iter().find(|t| t.track.id == id).cloned());

    rsx! {
        ConfirmDialog {
            open: pending_delete().is_some(),
            title: t.t("library.deleteTitle"),
            message: delete_message,
            confirm_label: t.t("library.delete"),
            busy: deleting(),
            onconfirm: confirm_delete,
            oncancel: move |_| pending_delete.set(None),
        }
        if let Some(track) = editing_track {
            TrackEditDialog {
                key: "{track.track.id}",
                track,
                onsaved: move |_| { editing.set(None); onchanged.call(()) },
                onchanged: move |_| onchanged.call(()),
                oncancel: move |_| editing.set(None),
            }
        }
    }
}

fn chip(on: bool) -> &'static str {
    if on { "bg-text text-ground" } else { "bg-surface text-text-muted hover:text-text" }
}

/// Nothing in the Library at all: the whole page is somewhere to drop songs.
#[component]
fn DropHere() -> Element {
    let importer = use_importer();
    let t = use_t();
    let formats = upload_formats(&t);
    rsx! {
        section { class: "mt-[18px] flex min-h-[min(560px,65vh)] flex-col items-center justify-center gap-3.5 rounded-[22px] border-2 border-dashed border-border bg-surface/60 px-6 py-14 text-center",
            div { class: "flex size-[84px] items-center justify-center rounded-full bg-card text-accent-text",
                Icon { name: IconName::Upload, class: "size-9" }
            }
            h2 { class: "text-[30px] font-black tracking-[-0.03em]", {t.t("library.dropTitle")} }
            p { class: "max-w-[46ch] text-text-muted", {t.with("library.dropBody", &[("formats", Param::from(formats.as_str()))])} }
            div { class: "flex flex-wrap justify-center gap-2.5",
                ChooseFiles {
                    class: "inline-flex h-[52px] items-center gap-2 rounded-pill bg-accent px-[26px] text-[15px] font-bold text-accent-ink shadow-glow transition hover:brightness-110 disabled:opacity-60",
                    icon_class: "size-5",
                }
                button {
                    r#type: "button",
                    class: "inline-flex h-[52px] items-center gap-2 rounded-pill border border-border px-[26px] text-[15px] font-bold text-text transition hover:border-text",
                    onclick: move |_| importer.open(),
                    Icon { name: IconName::Link, class: "size-5" }
                    {t.t("library.dropPasteLink")}
                }
            }
            if !(importer.dialog_open)() {
                div { class: "max-w-xl whitespace-pre-wrap", ErrorMessage { error: (importer.error)() } }
            }
        }
    }
}

#[component]
fn Pager(page: usize, page_count: usize, first: usize, last: usize, total: usize) -> Element {
    let place = use_context::<LibraryPlace>();
    let t = use_t();
    let go = move |to: usize| {
        let mut page = place.page;
        page.set(to);
    };
    let arrow = "flex size-10 items-center justify-center rounded-full text-text-muted transition hover:bg-surface-mid hover:text-text";
    let off = "flex size-10 items-center justify-center text-text-muted opacity-40";
    rsx! {
        nav { class: "mt-8 flex flex-col items-center gap-3 sm:flex-row sm:justify-between", "aria-label": t.t("library.pagination"),
            p { class: "text-sm text-text-muted",
                {t.with("library.showing", &[("first", Param::from(first as i64)), ("last", Param::from(last as i64)), ("total", Param::from(total as i64))])}
            }
            ul { class: "flex items-center gap-1",
                li {
                    if page > 1 {
                        button { r#type: "button", class: arrow, "aria-label": t.t("library.previousPage"), onclick: move |_| go(page - 1),
                            Icon { name: IconName::ChevronLeft }
                        }
                    } else {
                        span { class: off, "aria-hidden": "true", Icon { name: IconName::ChevronLeft } }
                    }
                }
                for (index, link) in page_links(page, page_count).into_iter().enumerate() {
                    li { key: "{index}",
                        match link {
                            PageLink::Gap => rsx! { span { class: "flex size-10 items-center justify-center text-sm text-text-muted", "aria-hidden": "true", "…" } },
                            PageLink::Page(n) => rsx! {
                                button {
                                    r#type: "button",
                                    class: "flex h-10 min-w-10 items-center justify-center rounded-pill px-3 text-sm font-bold tabular-nums transition {pager_look(n == page)}",
                                    "aria-label": t.with("library.page", &[("page", Param::from(n as i64))]),
                                    "aria-current": if n == page { "page" },
                                    onclick: move |_| go(n),
                                    "{n}"
                                }
                            },
                        }
                    }
                }
                li {
                    if page < page_count {
                        button { r#type: "button", class: arrow, "aria-label": t.t("library.nextPage"), onclick: move |_| go(page + 1),
                            Icon { name: IconName::ChevronRight }
                        }
                    } else {
                        span { class: off, "aria-hidden": "true", Icon { name: IconName::ChevronRight } }
                    }
                }
            }
        }
    }
}

fn pager_look(on: bool) -> &'static str {
    if on { "bg-text text-ground" } else { "text-text-muted hover:bg-surface-mid hover:text-text" }
}

/// What a failed import says, and its way to try again: a pasted link for a
/// Playlist Import's Track that found nothing, else Retry.
#[component]
fn FailedImport(
    track: TrackWithJob,
    lines: &'static str,
    onretry: EventHandler<TrackId>,
    onretried: EventHandler<()>,
) -> Element {
    let t = use_t();
    let failure = track.job.as_ref().map(|job| t.describe_job_failure(job));
    let id = track.track.id.clone();
    rsx! {
        p { class: "{lines} text-xs text-negative", title: failure.as_ref().and_then(|f| f.details.clone()),
            {failure.as_ref().map(|f| f.message.clone()).unwrap_or_default()}
        }
        if track.needs_youtube_link() {
            LinkRetry { id: id.clone(), title: track.track.title.clone(), onretried }
        } else {
            button {
                r#type: "button",
                class: "relative inline-flex items-center justify-center gap-2 self-start rounded-pill bg-surface-mid px-4 py-2 text-sm font-bold text-text transition hover:bg-card",
                onclick: move |event| {
                    event.stop_propagation();
                    onretry.call(id.clone());
                },
                Icon { name: IconName::RotateCcw, class: "size-3.5" }
                {t.t("common.retry")}
            }
        }
    }
}

/// A link to import a Track from, for one whose own search found nothing.
#[component]
pub(crate) fn LinkRetry(id: TrackId, title: String, onretried: EventHandler<()>) -> Element {
    let backend = use_context::<AppBackend>();
    let t = use_t();
    let mut url = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<ErrorText>);
    rsx! {
        form {
            class: "relative flex flex-col gap-2",
            novalidate: true,
            onsubmit: move |event| {
                event.prevent_default();
                let (backend, id) = (backend.clone(), id.clone());
                busy.set(true);
                error.set(None);
                spawn(async move {
                    match backend.retry_import(id, Some(url().trim().to_owned())).await {
                        Ok(_) => onretried.call(()),
                        Err(failure) => error.set(Some(t.describe_error(&failure, None))),
                    }
                    busy.set(false);
                });
            },
            div { class: "flex flex-col gap-2",
                input {
                    r#type: "url",
                    inputmode: "url",
                    autocomplete: "off",
                    spellcheck: "false",
                    placeholder: "https://youtu.be/",
                    "aria-label": t.with("youtubeLink.label", &[("title", Param::from(title.as_str()))]),
                    class: "min-w-0 flex-1 appearance-none rounded-pill bg-surface-mid px-4 py-2 text-sm text-text shadow-[var(--shadow-inset-border)] outline-none placeholder:text-text-muted focus:shadow-[var(--shadow-inset-border),0_0_0_2px_var(--color-text)]",
                    value: "{url}",
                    oninput: move |event| url.set(event.value()),
                    onclick: move |event| event.stop_propagation(),
                }
                button {
                    r#type: "submit",
                    class: "inline-flex shrink-0 items-center justify-center gap-2 rounded-pill bg-surface-mid px-4 py-2 text-sm font-bold text-text transition hover:bg-card disabled:opacity-60",
                    disabled: busy() || url().trim().is_empty(),
                    if busy() {
                        Icon { name: IconName::LoaderCircle, class: "size-3.5 animate-spin" }
                    } else {
                        Icon { name: IconName::Plus, class: "size-3.5" }
                    }
                    {t.t("youtubeLink.import")}
                }
            }
            ErrorMessage { error: error() }
        }
    }
}

/// A Track as a poster: the cover fills the card and the title sits on it.
/// Status rides on the cover; editing and deleting wait for a hover.
#[component]
pub fn TrackCard(
    track: TrackWithJob,
    onedit: EventHandler<TrackId>,
    ondelete: EventHandler<TrackWithJob>,
    onretry: EventHandler<TrackId>,
    onretried: EventHandler<()>,
) -> Element {
    let backend = use_context::<AppBackend>();
    let mut screen = use_context::<Signal<Screen>>();
    let t = use_t();
    let add_to_queue = crate::queue::use_add_to_queue();
    let id = track.track.id.clone();
    let title = track.track.title.clone();
    let ready = track.track.import_state == ImportState::Ready;
    let dim = if ready { "" } else { "opacity-40" };
    let artist = track.track.artist.clone().unwrap_or_else(|| t.t("common.unknownArtist"));
    let duration = if ready { format!(" · {}", clock(track.track.duration_ms.unwrap_or(0))) } else { String::new() };
    let percent = progress(&track);
    let label = import_label(&track, &t);
    let named = |key: &str| t.with(key, &[("title", Param::from(title.as_str()))]);
    rsx! {
        article { class: "group relative flex flex-col gap-2", "aria-busy": "{track.track.import_state == ImportState::Importing}",
            div { class: "relative aspect-square overflow-hidden rounded-[16px] bg-surface-mid shadow-[var(--shadow-medium)]",
                img {
                    src: backend.cover_url(&track.track),
                    alt: named("trackCard.cover"),
                    class: "size-full object-cover transition duration-300 group-hover:scale-[1.03] {dim}",
                    loading: "lazy",
                    width: "512",
                    height: "512",
                }
                button {
                    r#type: "button",
                    class: "absolute inset-0 flex flex-col justify-end rounded-[16px] bg-gradient-to-b from-transparent from-45% to-black/85 p-3 text-left text-white [text-shadow:0_1px_3px_rgb(0_0_0/0.6)] outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-text",
                    "aria-label": named("trackCard.open"),
                    onclick: { let id = id.clone(); move |_| screen.set(Screen::Track(id.clone())) },
                    span { class: "block truncate text-[15px] font-extrabold leading-tight", title: "{title}", "{title}" }
                    span { class: "block truncate text-xs text-white/75", "{artist}{duration}" }
                }
                if track.track.import_state == ImportState::Importing {
                    button {
                        r#type: "button",
                        class: "absolute inset-x-3 top-3 flex flex-col gap-2 rounded-[10px] bg-black/70 p-2.5 text-left text-white outline-none backdrop-blur hover:bg-black/85 focus-visible:ring-2 focus-visible:ring-text",
                        "aria-label": t.with("trackCard.importOnJobs", &[("status", Param::from(label.as_str()))]),
                        onclick: move |_| screen.set(Screen::Jobs),
                        span { class: "flex items-center gap-1.5 text-xs font-bold",
                            Icon { name: IconName::LoaderCircle, class: "size-3.5 animate-spin text-accent" }
                            "{label}"
                        }
                        ProgressBar { percent, track_class: "bg-white/20" }
                    }
                } else if track.track.separation_state == SeparationState::Separating {
                    button {
                        r#type: "button",
                        class: "absolute left-3 top-3 inline-flex items-center gap-1.5 rounded-pill bg-black/70 px-3 py-1.5 text-xs font-bold text-white outline-none backdrop-blur hover:bg-black/85 focus-visible:ring-2 focus-visible:ring-text",
                        "aria-label": named("trackCard.separatingOnJobs"),
                        onclick: move |_| screen.set(Screen::Jobs),
                        Icon { name: IconName::AudioLines, class: "size-3.5 text-accent" }
                        {t.t("trackCard.separating")}
                    }
                } else if track.track.import_state == ImportState::Failed {
                    span { class: "pointer-events-none absolute left-3 top-3 inline-flex items-center gap-1.5 rounded-pill bg-black/70 px-3 py-1.5 text-xs font-bold text-white backdrop-blur",
                        Icon { name: IconName::CircleX, class: "size-3.5 text-negative" }
                        {t.t("trackCard.failed")}
                    }
                }
                div { class: "pointer-events-none absolute right-2.5 top-2.5 flex gap-1.5",
                    button {
                        r#type: "button",
                        class: "pointer-events-auto flex size-9 items-center justify-center rounded-full bg-black/60 text-white backdrop-blur transition hover:bg-black/80 focus-visible:opacity-100 sm:opacity-0 sm:group-hover:opacity-100",
                        "aria-label": named("trackCard.edit"),
                        title: t.t("trackCard.editShort"),
                        onclick: { let id = id.clone(); move |_| onedit.call(id.clone()) },
                        Icon { name: IconName::Pencil }
                    }
                    button {
                        r#type: "button",
                        class: "pointer-events-auto flex size-9 items-center justify-center rounded-full bg-black/60 text-white backdrop-blur transition hover:text-negative focus-visible:opacity-100 sm:opacity-0 sm:group-hover:opacity-100",
                        "aria-label": named("trackCard.delete"),
                        onclick: { let track = track.clone(); move |_| ondelete.call(track.clone()) },
                        Icon { name: IconName::Trash2 }
                    }
                    // A separating Track can be queued; one still importing cannot be sung.
                    if ready {
                        button {
                            r#type: "button",
                            class: "pointer-events-auto flex size-9 items-center justify-center rounded-full bg-accent text-accent-ink shadow-glow transition hover:brightness-110",
                            "aria-label": named("trackCard.addToQueue"),
                            title: t.t("trackCard.addToQueueShort"),
                            onclick: { let (id, title) = (id.clone(), title.clone()); move |_| add_to_queue.ask(id.clone(), title.clone()) },
                            Icon { name: IconName::Plus }
                        }
                    }
                }
            }
            if track.track.import_state == ImportState::Failed {
                div { class: "flex flex-col gap-2",
                    FailedImport { track: track.clone(), lines: "line-clamp-3", onretry, onretried }
                }
            }
        }
    }
}

#[component]
fn ProgressBar(percent: f64, track_class: &'static str) -> Element {
    let width = percent.clamp(0.0, 100.0);
    rsx! {
        span {
            class: "block h-1 w-full overflow-hidden rounded-pill {track_class}",
            role: "progressbar",
            "aria-valuenow": "{width.round()}",
            "aria-valuemin": "0",
            "aria-valuemax": "100",
            span { class: "block h-full rounded-pill bg-neon transition-[width] duration-500", style: "width: {width}%" }
        }
    }
}

/// A Track as one row of the list view: the card, laid out to scan rather than to browse.
#[component]
fn TrackRow(
    track: TrackWithJob,
    onedit: EventHandler<TrackId>,
    ondelete: EventHandler<TrackWithJob>,
    onretry: EventHandler<TrackId>,
    onretried: EventHandler<()>,
) -> Element {
    let backend = use_context::<AppBackend>();
    let mut screen = use_context::<Signal<Screen>>();
    let t = use_t();
    let add_to_queue = crate::queue::use_add_to_queue();
    let id = track.track.id.clone();
    let title = track.track.title.clone();
    let ready = track.track.import_state == ImportState::Ready;
    let dim = if ready { "" } else { "opacity-40" };
    let artist = track.track.artist.clone().unwrap_or_else(|| t.t("common.unknownArtist"));
    let percent = progress(&track);
    let label = import_label(&track, &t);
    let named = |key: &str| t.with(key, &[("title", Param::from(title.as_str()))]);
    let action = "flex size-10 items-center justify-center rounded-full text-text-muted transition hover:bg-card";
    rsx! {
        li { class: "group relative flex items-center gap-3 rounded-[12px] px-2 py-2 transition hover:bg-card sm:gap-4 sm:px-3",
            "aria-busy": "{track.track.import_state == ImportState::Importing}",
            button {
                r#type: "button",
                class: "absolute inset-0 rounded-[12px] outline-none focus-visible:ring-2 focus-visible:ring-text",
                "aria-label": named("trackCard.open"),
                onclick: { let id = id.clone(); move |_| screen.set(Screen::Track(id.clone())) },
            }
            div { class: "pointer-events-none relative size-12 shrink-0 overflow-hidden rounded-[4px] bg-surface-mid shadow-[var(--shadow-medium)]",
                img { src: backend.cover_url(&track.track), alt: named("trackCard.cover"), class: "size-full object-cover {dim}", loading: "lazy", width: "96", height: "96" }
                if track.track.import_state == ImportState::Failed {
                    div { class: "absolute inset-0 flex items-center justify-center", Icon { name: IconName::CircleX, class: "size-6 text-negative" } }
                }
            }
            div { class: "min-w-0 flex-1",
                h3 { class: "truncate text-base font-bold", title: "{title}", "{title}" }
                p { class: "truncate text-sm text-text-muted", "{artist}" }
                if track.track.import_state == ImportState::Importing {
                    button {
                        r#type: "button",
                        class: "relative mt-1.5 flex w-full max-w-56 items-center gap-2 rounded-[4px] outline-none hover:underline focus-visible:ring-2 focus-visible:ring-text",
                        "aria-label": t.with("trackCard.importOnJobs", &[("status", Param::from(label.as_str()))]),
                        onclick: move |_| screen.set(Screen::Jobs),
                        span { class: "shrink-0 text-xs font-bold text-text", "{label}" }
                        ProgressBar { percent, track_class: "bg-surface-mid" }
                    }
                } else if track.track.import_state == ImportState::Failed {
                    div { class: "mt-1.5 flex flex-col gap-2",
                        FailedImport { track: track.clone(), lines: "line-clamp-2", onretry, onretried }
                    }
                }
            }
            if ready && track.track.separation_state == SeparationState::Separating {
                button {
                    r#type: "button",
                    class: "relative hidden shrink-0 items-center gap-1.5 rounded-pill bg-surface-mid px-3 py-1.5 text-xs font-bold text-text outline-none hover:bg-card focus-visible:ring-2 focus-visible:ring-text sm:inline-flex",
                    "aria-label": named("trackCard.separatingOnJobs"),
                    onclick: move |_| screen.set(Screen::Jobs),
                    Icon { name: IconName::AudioLines, class: "size-3.5 text-accent-text" }
                    {t.t("trackCard.separating")}
                }
            }
            if ready {
                span { class: "pointer-events-none w-12 shrink-0 text-right text-sm tabular-nums text-text-muted",
                    {clock(track.track.duration_ms.unwrap_or(0))}
                }
            }
            div { class: "relative flex shrink-0 items-center gap-1",
                button {
                    r#type: "button",
                    class: "{action} hover:text-text",
                    "aria-label": named("trackCard.edit"),
                    title: t.t("trackCard.editShort"),
                    onclick: { let id = id.clone(); move |_| onedit.call(id.clone()) },
                    Icon { name: IconName::Pencil }
                }
                button {
                    r#type: "button",
                    class: "{action} hover:text-negative",
                    "aria-label": named("trackCard.delete"),
                    onclick: { let track = track.clone(); move |_| ondelete.call(track.clone()) },
                    Icon { name: IconName::Trash2 }
                }
                if ready {
                    button {
                        r#type: "button",
                        class: "flex size-10 items-center justify-center rounded-full bg-accent text-accent-ink shadow-glow transition hover:brightness-110",
                        "aria-label": named("trackCard.addToQueue"),
                        title: t.t("trackCard.addToQueueShort"),
                        onclick: { let (id, title) = (id.clone(), title.clone()); move |_| add_to_queue.ask(id.clone(), title.clone()) },
                        Icon { name: IconName::Plus }
                    }
                }
            }
        }
    }
}
