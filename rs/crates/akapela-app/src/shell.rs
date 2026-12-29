//! The way around Akapela (DESIGN.md §5): the header with the tabs as a
//! pill, the search-or-paste box, Import and Settings; the tabs along the
//! bottom at phone width; and the pages that are still to be ported.

use akapela_core::i18n::Language;
use akapela_core::navigation::NavigationHistory;
use akapela_core::prefs::Appearance;
use akapela_core::{TakeId, TrackId};
use dioxus::prelude::*;

use crate::device::{use_prefs, use_t};
use crate::ui::{Icon, IconName, Logo, Panel, PrimaryButton};

/// Where the singer is.
#[derive(Clone, Debug, PartialEq)]
pub enum Screen {
    Tonight,
    /// The Library, narrowed by what the search box holds.
    Library(String),
    Memos,
    Jobs,
    Settings,
    /// A Track's page.
    Track(TrackId),
    Sing(TrackId),
    /// Reviewing one of a Track's Takes.
    Review(TrackId, TakeId),
    /// The checklist a Playlist Import starts from, for the playlist or album at this link.
    PlaylistImport(String),
}

impl Screen {
    fn tab(&self) -> Option<Tab> {
        match self {
            Screen::Tonight => Some(Tab::Tonight),
            Screen::Library(_)
            | Screen::Track(_)
            | Screen::Sing(_)
            | Screen::Review(..)
            | Screen::PlaylistImport(_) => Some(Tab::Library),
            Screen::Memos => Some(Tab::Memos),
            Screen::Jobs => Some(Tab::Jobs),
            Screen::Settings => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Tonight,
    Library,
    Memos,
    Jobs,
}

impl Tab {
    const ALL: [Tab; 4] = [Tab::Tonight, Tab::Library, Tab::Memos, Tab::Jobs];

    fn key(self) -> &'static str {
        match self {
            Tab::Tonight => "nav.tonight",
            Tab::Library => "nav.library",
            Tab::Memos => "nav.memos",
            Tab::Jobs => "nav.jobs",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Tab::Tonight => IconName::Users,
            Tab::Library => IconName::Library,
            Tab::Memos => IconName::Mic,
            Tab::Jobs => IconName::Activity,
        }
    }

    fn screen(self) -> Screen {
        match self {
            Tab::Tonight => Screen::Tonight,
            Tab::Library => Screen::Library(String::new()),
            Tab::Memos => Screen::Memos,
            Tab::Jobs => Screen::Jobs,
        }
    }
}

/// What a tab's badge says: how many Jobs are queued or running. Hidden at zero.
fn badge(count: usize) -> Option<String> {
    match count {
        0 => None,
        1..=99 => Some(count.to_string()),
        _ => Some("99+".into()),
    }
}

/// A tab's name for a screen reader, with the count its badge shows.
fn tab_label(tab: Tab, active_jobs: usize, t: &akapela_core::i18n::Translator) -> String {
    match tab {
        Tab::Jobs if active_jobs > 0 => {
            t.with("jobsLink.labelActive", &[("count", akapela_core::i18n::Param::from(active_jobs))])
        }
        Tab::Jobs => t.t("jobsLink.label"),
        _ => t.t(tab.key()),
    }
}

impl Tab {
    fn badge(self, active_jobs: usize) -> Option<String> {
        if self == Tab::Jobs { badge(active_jobs) } else { None }
    }
}

/// A header tab's look: the current one sits on a card.
fn pill_look(current: bool) -> &'static str {
    if current { "bg-card text-text" } else { "text-text-muted hover:text-text" }
}

/// A bottom tab's look.
fn tab_look(current: bool) -> &'static str {
    if current { "text-text" } else { "text-text-muted" }
}

/// The App's own Back and Forward, over the screens visited. Every change of
/// screen is a visit; the buttons move first, so their own change is not one.
pub fn use_navigation_provider(screen: Signal<Screen>) -> Signal<NavigationHistory<Screen>> {
    let mut history = use_context_provider(|| Signal::new(NavigationHistory::new(screen.peek().clone())));
    use_effect(move || {
        let place = screen();
        if *history.peek().current() != place {
            history.write().visit(place);
        }
    });
    history
}

/// Back and Forward, beside the logo.
#[component]
fn HistoryButtons() -> Element {
    let t = use_t();
    let mut screen = use_screen();
    let mut history = use_context::<Signal<NavigationHistory<Screen>>>();
    let look = "flex size-8 shrink-0 items-center justify-center rounded-full bg-surface-mid text-text transition hover:bg-card disabled:opacity-40 disabled:hover:bg-surface-mid";
    rsx! {
        div { class: "flex shrink-0 items-center gap-2",
            button {
                r#type: "button",
                class: look,
                disabled: !history.read().can_go_back(),
                "aria-label": t.t("titleBar.back"),
                onclick: move |_| {
                    let place = history.write().back().cloned();
                    if let Some(place) = place {
                        screen.set(place);
                    }
                },
                Icon { name: IconName::ChevronLeft, class: "size-4" }
            }
            button {
                r#type: "button",
                class: look,
                disabled: !history.read().can_go_forward(),
                "aria-label": t.t("titleBar.forward"),
                onclick: move |_| {
                    let place = history.write().forward().cloned();
                    if let Some(place) = place {
                        screen.set(place);
                    }
                },
                Icon { name: IconName::ChevronRight, class: "size-4" }
            }
        }
    }
}

pub fn use_screen() -> Signal<Screen> {
    use_context::<Signal<Screen>>()
}

/// The page header: the logo, then the navigation.
#[component]
pub fn AppHeader(onimport: EventHandler<()>) -> Element {
    let t = use_t();
    let mut screen = use_screen();
    rsx! {
        header { class: "sticky top-0 z-30 flex items-center gap-4 bg-ground/90 px-6 py-4 backdrop-blur",
            button {
                r#type: "button",
                class: "flex shrink-0 items-center gap-2.5 rounded-[10px] font-extrabold tracking-tight",
                "aria-label": t.t("nav.home"),
                onclick: move |_| screen.set(Screen::Tonight),
                Logo {}
                span { class: "hidden text-lg lg:inline", "Akapela" }
            }
            HistoryButtons {}
            AppNav { onimport }
        }
    }
}

/// The tabs, the search-or-paste box, Import, and Settings.
#[component]
fn AppNav(onimport: EventHandler<()>) -> Element {
    let t = use_t();
    let mut screen = use_screen();
    let current = screen.read().tab();
    let on_settings = *screen.read() == Screen::Settings;
    let active_jobs = crate::jobs::use_jobs().active_count();
    let settings_look =
        if on_settings { "bg-surface-mid text-text" } else { "text-text-muted hover:bg-surface-mid hover:text-text" };
    rsx! {
        div { class: "flex min-w-0 flex-1 items-center gap-4 sm:ml-[18px]",
            nav { class: "hidden shrink-0 items-center gap-1 rounded-pill bg-surface p-1 sm:flex", "aria-label": t.t("nav.main"),
                for tab in Tab::ALL {
                    button {
                        key: "{tab.key()}",
                        r#type: "button",
                        class: "flex h-[38px] items-center gap-2 rounded-pill px-3.5 text-sm font-bold transition lg:px-[18px] {pill_look(current == Some(tab))}",
                        "aria-current": if current == Some(tab) { "page" } else { "false" },
                        "aria-label": tab_label(tab, active_jobs, &t),
                        onclick: move |_| screen.set(tab.screen()),
                        Icon { name: tab.icon(), class: if current == Some(tab) { "size-4 shrink-0 text-accent-text" } else { "size-4 shrink-0" } }
                        span { class: "hidden lg:inline", "aria-hidden": "true", {t.t(tab.key())} }
                        if let Some(badge) = tab.badge(active_jobs) {
                            span {
                                class: "flex size-5 shrink-0 items-center justify-center rounded-full bg-accent text-[11px] font-extrabold leading-none text-accent-ink",
                                "aria-hidden": "true",
                                "{badge}"
                            }
                        }
                    }
                }
            }
            SearchBox {}
            button {
                r#type: "button",
                class: "inline-flex h-[42px] shrink-0 items-center gap-2 rounded-pill bg-accent px-3.5 text-sm font-bold text-accent-ink shadow-glow transition hover:brightness-110 lg:px-5",
                "aria-label": t.t("nav.import"),
                onclick: move |_| onimport.call(()),
                Icon { name: IconName::Plus, class: "size-4" }
                span { class: "hidden lg:inline", {t.t("nav.import")} }
            }
            button {
                r#type: "button",
                class: "flex size-[42px] shrink-0 items-center justify-center rounded-full transition {settings_look}",
                "aria-label": t.t("nav.settings"),
                onclick: move |_| screen.set(Screen::Settings),
                Icon { name: IconName::Settings, class: "size-5" }
            }
        }
    }
}

/// Whether what was typed into the box is a link to import rather than words
/// to search for. Generous on purpose: anything that reads as a URL is offered
/// as an import, and the importer says plainly what it cannot take.
pub fn looks_like_link(text: &str) -> bool {
    let text = text.trim().to_lowercase();
    [
        "http://",
        "https://",
        "www.",
        "youtu.be/",
        "youtube.com/",
        "m.youtube.com/",
        "music.youtube.com/",
        "open.spotify.com/",
    ]
    .iter()
    .any(|prefix| text.starts_with(prefix))
}

/// The one box: words search the Library, a link imports it.
#[component]
fn SearchBox() -> Element {
    let t = use_t();
    let mut screen = use_screen();
    let mut text = use_signal(String::new);
    let importer = crate::importer::use_importer();
    let backend = use_context::<crate::AppBackend>();
    let version = use_context::<crate::LibraryVersion>().0;
    // Whether Enter on the link failed, so the box says why instead of what Enter does.
    let mut failed = use_signal(|| false);
    // The box follows the Library's search, and empties when the singer leaves it.
    use_effect(move || {
        let query = match &*screen.read() {
            Screen::Library(query) => query.clone(),
            _ => String::new(),
        };
        if !looks_like_link(&text.peek()) && *text.peek() != query {
            text.set(query);
        }
    });
    let is_link = looks_like_link(&text());
    rsx! {
        form {
            role: "search",
            class: "relative ml-auto w-full min-w-32 max-w-96 flex-1",
            onsubmit: move |event| {
                event.prevent_default();
                let link = text.peek().trim().to_owned();
                if !looks_like_link(&link) || importer.importing_link() {
                    return;
                }
                failed.set(false);
                let backend = backend.clone();
                spawn(async move {
                    match importer.import_link(backend, link, t, version).await {
                        Some(crate::importer::Linked::Track) => {
                            text.set(String::new());
                            screen.set(Screen::Library(String::new()));
                        }
                        // The checklist is open already.
                        Some(crate::importer::Linked::Playlist) => text.set(String::new()),
                        None => failed.set(true),
                    }
                });
            },
            Icon {
                name: if is_link { IconName::Link } else { IconName::Search },
                class: "pointer-events-none absolute left-3.5 top-1/2 size-4 -translate-y-1/2 text-text-muted",
            }
            input {
                r#type: "search",
                autocomplete: "off",
                spellcheck: "false",
                placeholder: t.t("nav.searchOrPaste"),
                "aria-label": t.t("nav.searchLabel"),
                class: "h-[42px] w-full appearance-none rounded-pill bg-surface pl-10 pr-10 text-sm text-text shadow-[var(--shadow-inset-border)] outline-none placeholder:text-text-muted focus:shadow-[var(--shadow-inset-border),0_0_0_2px_var(--color-text)] [&::-webkit-search-cancel-button]:hidden",
                value: "{text}",
                enterkeyhint: "go",
                oninput: move |event| {
                    let value = event.value();
                    failed.set(false);
                    text.set(value.clone());
                    if !looks_like_link(&value) {
                        screen.set(Screen::Library(value.trim().to_owned()));
                    }
                },
                onkeydown: move |event| if event.key() == Key::Escape {
                    failed.set(false);
                    text.set(String::new());
                    if matches!(*screen.peek(), Screen::Library(_)) {
                        screen.set(Screen::Library(String::new()));
                    }
                },
            }
            if importer.importing_link() {
                Icon { name: IconName::LoaderCircle, class: "absolute right-3 top-1/2 size-4 -translate-y-1/2 animate-spin text-text-muted" }
            } else if !text().is_empty() {
                button {
                    r#type: "button",
                    class: "absolute right-1 top-1/2 flex size-8 -translate-y-1/2 items-center justify-center rounded-full text-text-muted hover:text-text",
                    "aria-label": t.t("library.clearSearch"),
                    onclick: move |_| {
                        failed.set(false);
                        text.set(String::new());
                        screen.set(Screen::Library(String::new()));
                    },
                    Icon { name: IconName::X, class: "size-4" }
                }
            }
            // What Enter will do with a link, and why it did not.
            if is_link && (failed() || !importer.importing_link()) {
                div { class: "absolute left-0 right-0 top-full z-50 mt-2 rounded-[14px] bg-card p-3 text-left text-sm shadow-[var(--shadow-heavy)]", role: "status",
                    if failed() {
                        crate::ui::ErrorMessage { error: (importer.error)() }
                    } else {
                        p { class: "font-bold text-text", {t.t("nav.enterToImport")} }
                    }
                }
            }
        }
    }
}

/// The tabs along the bottom of a phone, where a thumb reaches them.
#[component]
pub fn MobileTabs() -> Element {
    let t = use_t();
    let mut screen = use_screen();
    let current = screen.read().tab();
    let active_jobs = crate::jobs::use_jobs().active_count();
    rsx! {
        nav {
            class: "fixed inset-x-0 bottom-0 z-20 grid grid-cols-4 border-t border-border bg-surface/95 backdrop-blur sm:hidden",
            style: "padding-bottom: env(safe-area-inset-bottom)",
            "aria-label": t.t("nav.main"),
            for tab in Tab::ALL {
                button {
                    key: "{tab.key()}",
                    r#type: "button",
                    class: "relative flex h-16 flex-col items-center justify-center gap-1 text-[11px] font-bold transition {tab_look(current == Some(tab))}",
                    "aria-current": if current == Some(tab) { "page" } else { "false" },
                    "aria-label": tab_label(tab, active_jobs, &t),
                    onclick: move |_| screen.set(tab.screen()),
                    span { class: "relative",
                        Icon { name: tab.icon(), class: if current == Some(tab) { "size-6 text-accent-text" } else { "size-6" } }
                        if let Some(badge) = tab.badge(active_jobs) {
                            span {
                                class: "absolute -right-3 -top-1.5 flex size-[18px] items-center justify-center rounded-full bg-accent text-[10px] font-extrabold leading-none text-accent-ink",
                                "aria-hidden": "true",
                                "{badge}"
                            }
                        }
                    }
                    span { "aria-hidden": "true", {t.t(tab.key())} }
                }
            }
        }
    }
}

/// A page still to be ported: its title, and a word that it is coming back.
#[component]
pub fn PlaceholderPage(title_key: String) -> Element {
    let t = use_t();
    rsx! {
        main { class: "mx-auto max-w-7xl px-6 pb-44 pt-6 sm:pb-32",
            h1 { class: "mb-6 text-4xl font-black leading-none tracking-tight sm:text-5xl", {t.t(&title_key)} }
            Panel { p { class: "text-sm text-text-muted", {t.t("errorPage.comingSoon")} } }
        }
    }
}

/// A choice shown as a segmented pill, as Settings draws them.
#[component]
fn Segment(
    pressed: bool,
    onclick: EventHandler<MouseEvent>,
    #[props(default)] lang: Option<String>,
    children: Element,
) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: if pressed {
                "inline-flex h-11 items-center gap-1.5 rounded-pill bg-text px-5 text-xs font-bold text-ground transition"
            } else {
                "inline-flex h-11 items-center gap-1.5 rounded-pill px-5 text-xs font-bold text-text-muted transition hover:text-text"
            },
            "aria-pressed": "{pressed}",
            lang,
            onclick: move |event| onclick.call(event),
            {children}
        }
    }
}

/// Settings, so far: what belongs to this device, its Language and Appearance.
#[component]
pub fn SettingsPage() -> Element {
    let t = use_t();
    let mut prefs = use_prefs();
    let language = prefs.read().language;
    let appearance = prefs.read().appearance;
    rsx! {
        main { class: "mx-auto max-w-3xl px-6 pb-44 pt-6 sm:pb-32",
            h1 { class: "mb-6 text-4xl font-black leading-none tracking-tight sm:text-5xl", {t.t("settings.title")} }
            div { class: "flex flex-col gap-4",
                Panel {
                    h2 { class: "text-lg font-extrabold tracking-tight text-text", {t.t("settings.language.heading")} }
                    p { class: "mt-1 text-sm text-text-muted", {t.t("settings.language.body")} }
                    div { class: "mt-3 flex flex-wrap items-center gap-1 rounded-pill bg-surface-mid p-1", role: "group", "aria-label": t.t("settings.language.heading"),
                        Segment { pressed: language.is_none(), onclick: move |_| prefs.write().language = None, {t.t("settings.language.automatic")} }
                        for option in Language::ALL {
                            Segment {
                                key: "{option.as_str()}",
                                pressed: language == Some(option),
                                lang: option.as_str().to_string(),
                                onclick: move |_| prefs.write().language = Some(option),
                                "{option.name()}"
                            }
                        }
                    }
                }
                Panel {
                    h2 { class: "text-lg font-extrabold tracking-tight text-text", {t.t("settings.appearance.heading")} }
                    p { class: "mt-1 text-sm text-text-muted", {t.t("settings.appearance.body")} }
                    div { class: "mt-3 flex flex-wrap items-center gap-1 rounded-pill bg-surface-mid p-1", role: "group", "aria-label": t.t("settings.appearance.heading"),
                        for option in Appearance::ALL {
                            Segment {
                                key: "{option.as_str()}",
                                pressed: appearance == option,
                                onclick: move |_| prefs.write().appearance = option,
                                Icon {
                                    name: match option { Appearance::Light => IconName::Sun, Appearance::Dark => IconName::Moon, Appearance::System => IconName::Monitor },
                                    class: "size-3.5",
                                }
                                {t.t(&format!("settings.appearance.options.{}", option.as_str()))}
                            }
                        }
                    }
                }
                YtDlpPanel {}
            }
        }
    }
}

/// "Update yt-dlp": the click that replaces a rebuild. yt-dlp breaks every
/// few months because YouTube changes under it; where Akapela keeps its own
/// copy, fetching the latest release is the whole fix. Shown only there.
#[component]
fn YtDlpPanel() -> Element {
    use akapela_core::Backend;
    let t = use_t();
    let backend = use_context::<crate::AppBackend>();
    let updatable = use_resource({
        let backend = backend.clone();
        move || {
            let backend = backend.clone();
            async move { backend.lyrics_settings().await.is_ok_and(|settings| settings.yt_dlp_updatable) }
        }
    });
    let mut updating = use_signal(|| false);
    let mut version = use_signal(|| None::<String>);
    let mut error = use_signal(|| None::<akapela_core::i18n::ErrorText>);
    if updatable() != Some(true) {
        return rsx! {};
    }
    rsx! {
        Panel {
            h2 { class: "text-lg font-extrabold tracking-tight text-text", {t.t("settings.ytDlp.heading")} }
            p { class: "mt-1 text-sm text-text-muted", {t.t("settings.ytDlp.body")} }
            div { class: "mt-3 flex flex-wrap items-center gap-2",
                button {
                    r#type: "button",
                    class: "inline-flex h-12 items-center gap-2 rounded-pill bg-surface-mid px-5 text-xs font-bold text-text transition hover:bg-card disabled:opacity-60",
                    disabled: updating(),
                    onclick: move |_| {
                        let backend = backend.clone();
                        updating.set(true);
                        version.set(None);
                        error.set(None);
                        spawn(async move {
                            match backend.update_yt_dlp().await {
                                Ok(landed) => version.set(Some(landed)),
                                Err(failure) => error.set(Some(t.describe_error(&failure, None))),
                            }
                            updating.set(false);
                        });
                    },
                    if updating() {
                        Icon { name: IconName::LoaderCircle, class: "size-3.5 animate-spin" }
                    } else {
                        Icon { name: IconName::RefreshCw, class: "size-3.5" }
                    }
                    {t.t("settings.ytDlp.update")}
                }
            }
            if let Some(landed) = version() {
                p { class: "mt-3 text-sm font-bold", role: "status",
                    {t.with("settings.ytDlp.updated", &[("version", akapela_core::i18n::Param::from(landed.as_str()))])}
                }
            }
            div { class: "mt-3", crate::ui::ErrorMessage { error: error() } }
        }
    }
}

/// What the app shows when it cannot go on: a missing page, or a failure.
#[component]
pub fn ErrorPage(message: String, details: Option<String>, onback: EventHandler<()>) -> Element {
    let t = use_t();
    rsx! {
        div { class: "flex min-h-dvh flex-col items-center justify-center gap-4 bg-ground p-6 text-center text-text",
            Icon { name: IconName::TriangleAlert, class: "size-10 text-negative" }
            h1 { class: "text-3xl font-black tracking-tight", "{message}" }
            if let Some(details) = &details {
                details { class: "max-w-sm text-sm text-text-muted",
                    summary { class: "cursor-pointer select-none text-xs font-bold", {t.t("errors.details")} }
                    pre { class: "mt-1 whitespace-pre-wrap break-words text-left font-mono text-xs", "{details}" }
                }
            }
            PrimaryButton { onclick: move |_| onback.call(()), {t.t("errorPage.back")} }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_told_from_words() {
        for link in ["https://youtu.be/dQw4w9WgXcQ", "YouTube.com/watch?v=x", "www.example.com", " music.youtube.com/x"]
        {
            assert!(looks_like_link(link), "{link}");
        }
        for words in ["yesterday", "the beatles - yesterday", "spotify:album:1"] {
            assert!(!looks_like_link(words), "{words}");
        }
    }
}
