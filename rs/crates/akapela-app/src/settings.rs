//! Settings in layout A (#99): a list of sections down the side, each with a
//! line saying what it is set to, and the open section's cards beside it. A
//! phone shows the list alone, and a section in its place once tapped. Each
//! card says whose it is: this device's, or everyone's on this Akapela.

use akapela_core::api::VersionInfo;
use akapela_core::format::format_megabytes;
use akapela_core::i18n::{ErrorText, Language, Param, Translator};
use akapela_core::prefs::{Appearance, DevicePrefs};
use akapela_core::{AppSettings, Backend, BackupFile, SeparationModel, SeparationModelInfo, SettingsChanges};
use dioxus::prelude::*;

use crate::AppBackend;
use crate::device::{use_prefs, use_t};
use crate::ui::{Chip, ErrorMessage, Icon, IconName, Panel};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    General,
    Singing,
    VocalRemoval,
    Library,
    About,
}

impl Section {
    const ALL: [Section; 5] =
        [Section::General, Section::Singing, Section::VocalRemoval, Section::Library, Section::About];

    fn key(self) -> &'static str {
        match self {
            Section::General => "general",
            Section::Singing => "singing",
            Section::VocalRemoval => "vocalRemoval",
            Section::Library => "library",
            Section::About => "about",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Section::General => IconName::Settings2,
            Section::Singing => IconName::Mic,
            Section::VocalRemoval => IconName::AudioLines,
            Section::Library => IconName::Library,
            Section::About => IconName::Info,
        }
    }
}

/// Who a card's choices are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    /// Kept on this device, for whoever uses it.
    Device,
    /// Kept by the Server, for every device on it.
    Everyone,
}

fn on_off(t: &Translator, on: bool) -> String {
    t.t(if on { "settings.summary.on" } else { "settings.summary.off" })
}

fn model_label(t: &Translator, model: SeparationModel) -> String {
    t.t(&format!("separationModels.labels.{}", model.as_str()))
}

/// The line under a section's name: what it is set to, at a glance.
fn summary(t: &Translator, section: Section, prefs: &DevicePrefs, settings: Option<&AppSettings>) -> String {
    let parts: Vec<String> = match section {
        Section::General => vec![
            prefs.language.map_or_else(|| t.t("settings.summary.automatic"), |language| language.name().to_string()),
            t.t(&format!("settings.appearance.options.{}", prefs.appearance.as_str())),
        ],
        Section::Singing => match settings {
            None => Vec::new(),
            Some(settings) => vec![
                t.t(if settings.mic_processing_default {
                    "settings.recording.processingOn"
                } else {
                    "settings.recording.processingOff"
                }),
                t.t(&format!("lyricsProviders.{}", settings.default_lyrics_provider.as_str())),
            ],
        },
        Section::VocalRemoval => match settings {
            None => Vec::new(),
            Some(settings) => {
                let mut parts = vec![model_label(t, settings.separation_model)];
                if settings.hardware.gpu.is_some() {
                    parts.push(format!("GPU {}", on_off(t, settings.hardware_acceleration)));
                }
                parts.push(settings.audio_format.label().to_string());
                parts
            }
        },
        Section::Library => {
            let mut parts = vec![t.t("settings.backup.heading")];
            if settings.is_some_and(|settings| settings.yt_dlp_updatable) {
                parts.push(t.t("settings.ytDlp.heading"));
            }
            parts
        }
        Section::About => {
            let build = VersionInfo::this_build();
            vec![format!("{} {}", build.app, build.version)]
        }
    };
    parts.join(" · ")
}

/// Settings: the sections, and the open one's cards.
#[component]
pub fn SettingsPage() -> Element {
    let t = use_t();
    let prefs = use_prefs();
    let backend = use_context::<AppBackend>();
    // `None` is the list on a phone; a wide screen shows General until another is picked.
    let mut open = use_signal(|| None::<Section>);
    let mut settings = use_signal(|| None::<AppSettings>);
    let mut load_error = use_signal(|| None::<ErrorText>);
    use_future(move || {
        let backend = backend.clone();
        async move {
            match backend.settings().await {
                Ok(loaded) => settings.set(Some(loaded)),
                Err(failure) => load_error.set(Some(t.describe_error(&failure, None))),
            }
        }
    });

    let current = settings.read().clone();
    let shown = open().unwrap_or(Section::General);
    let phone_open = open().is_some();
    rsx! {
        main { class: "mx-auto max-w-6xl px-6 pb-44 pt-6 sm:pb-32",
            if phone_open {
                button {
                    r#type: "button",
                    class: "mb-4 inline-flex h-11 items-center gap-1 rounded-pill pr-4 text-sm font-bold text-text-muted transition hover:text-text lg:hidden",
                    onclick: move |_| open.set(None),
                    Icon { name: IconName::ChevronLeft, class: "size-5" }
                    {t.t("settings.title")}
                }
            }
            h1 {
                class: if phone_open { "mb-6 hidden text-4xl font-black leading-none tracking-tight sm:text-5xl lg:block" } else { "mb-6 text-4xl font-black leading-none tracking-tight sm:text-5xl" },
                {t.t("settings.title")}
            }
            div { class: "lg:grid lg:grid-cols-[18rem_minmax(0,1fr)] lg:items-start lg:gap-8",
                nav {
                    class: if phone_open { "hidden flex-col gap-1 lg:sticky lg:top-24 lg:flex" } else { "flex flex-col gap-1 lg:sticky lg:top-24" },
                    "aria-label": t.t("settings.title"),
                    for section in Section::ALL {
                        button {
                            key: "{section.key()}",
                            r#type: "button",
                            class: if section == shown {
                                "flex min-h-14 w-full items-center gap-3 rounded-[14px] px-3 py-2.5 text-left transition lg:bg-surface"
                            } else {
                                "flex min-h-14 w-full items-center gap-3 rounded-[14px] px-3 py-2.5 text-left transition hover:bg-surface"
                            },
                            "aria-current": if section == shown { "page" } else { "false" },
                            onclick: move |_| open.set(Some(section)),
                            span { class: "flex size-9 shrink-0 items-center justify-center rounded-full bg-surface-mid text-text",
                                Icon { name: section.icon(), class: "size-4" }
                            }
                            span { class: "min-w-0 flex-1",
                                span { class: "block text-sm font-extrabold text-text", {t.t(&format!("settings.sections.{}", section.key()))} }
                                span { class: "block truncate text-xs text-text-muted", {summary(&t, section, &prefs.read(), current.as_ref())} }
                            }
                            Icon { name: IconName::ChevronRight, class: "size-4 shrink-0 text-text-muted lg:hidden" }
                        }
                    }
                }
                div { class: if phone_open { "flex flex-col gap-4" } else { "hidden flex-col gap-4 lg:flex" },
                    h2 { class: "text-2xl font-black tracking-tight text-text", {t.t(&format!("settings.sections.{}", shown.key()))} }
                    match shown {
                        Section::General => rsx! { GeneralSection {} },
                        Section::About => rsx! { AboutSection {} },
                        Section::Library if current.is_none() => rsx! { BackupPanel {} },
                        server_section => match current {
                            Some(loaded) => rsx! { ServerSection { section: server_section, loaded, settings } },
                            None => rsx! {
                                if load_error().is_some() {
                                    Panel { ErrorMessage { error: load_error() } }
                                } else {
                                    Icon { name: IconName::LoaderCircle, class: "size-5 animate-spin text-text-muted" }
                                }
                            },
                        },
                    }
                }
            }
        }
    }
}

/// A card: its heading, whose it is, a line on what it does, and its controls.
#[component]
fn Card(heading: String, scope: Scope, #[props(default)] body: Option<String>, children: Element) -> Element {
    let t = use_t();
    let (icon, tag) = match scope {
        Scope::Device => (IconName::Monitor, t.t("settings.scope.device")),
        Scope::Everyone => (IconName::Users, t.t("settings.scope.everyone")),
    };
    rsx! {
        Panel {
            div { class: "flex flex-wrap items-start justify-between gap-2",
                h3 { class: "text-lg font-extrabold tracking-tight text-text", "{heading}" }
                span { class: "inline-flex items-center gap-1.5 rounded-pill bg-surface-mid px-3 py-1 text-[11px] font-bold text-text-muted",
                    Icon { name: icon, class: "size-3" }
                    "{tag}"
                }
            }
            if let Some(body) = body {
                p { class: "mt-1 text-sm text-text-muted", "{body}" }
            }
            {children}
        }
    }
}

/// A choice shown as a segmented pill.
#[component]
fn Segment(
    pressed: bool,
    onclick: EventHandler<MouseEvent>,
    #[props(default)] lang: Option<String>,
    #[props(default)] disabled: bool,
    children: Element,
) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: if pressed {
                "inline-flex h-11 items-center gap-1.5 rounded-pill bg-text px-5 text-xs font-bold text-ground transition disabled:opacity-60"
            } else {
                "inline-flex h-11 items-center gap-1.5 rounded-pill px-5 text-xs font-bold text-text-muted transition hover:text-text disabled:opacity-60"
            },
            "aria-pressed": "{pressed}",
            lang,
            disabled,
            onclick: move |event| onclick.call(event),
            {children}
        }
    }
}

#[component]
fn GeneralSection() -> Element {
    let t = use_t();
    let mut prefs = use_prefs();
    let language = prefs.read().language;
    let appearance = prefs.read().appearance;
    rsx! {
        Card { heading: t.t("settings.language.heading"), scope: Scope::Device, body: t.t("settings.language.body"),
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
        Card { heading: t.t("settings.appearance.heading"), scope: Scope::Device, body: t.t("settings.appearance.body"),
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
    }
}

#[component]
fn AboutSection() -> Element {
    let t = use_t();
    let build = VersionInfo::this_build();
    rsx! {
        Card { heading: t.t("settings.about.heading"), scope: Scope::Device,
            p { class: "mt-2 text-sm text-text", {t.with("settings.about.version", &[("version", Param::from(build.version.as_str()))])} }
        }
    }
}

/// The sections the Server keeps. Each control saves the one change it makes
/// and shows what the Server answered, so a refusal leaves the old choice.
#[component]
fn ServerSection(section: Section, loaded: AppSettings, settings: Signal<Option<AppSettings>>) -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let mut saving = use_signal(|| false);
    let mut error = use_signal(|| None::<ErrorText>);
    let save = use_callback(move |changes: SettingsChanges| {
        let backend = backend.clone();
        saving.set(true);
        error.set(None);
        spawn(async move {
            match backend.save_settings(changes).await {
                Ok(saved) => settings.set(Some(saved)),
                Err(failure) => error.set(Some(t.describe_error(&failure, None))),
            }
            saving.set(false);
        });
    });
    let busy = saving();
    rsx! {
        match section {
            Section::Singing => rsx! { SingingCards { loaded, busy, save } },
            Section::VocalRemoval => rsx! { VocalRemovalCards { loaded, busy, save } },
            _ => rsx! {
                BackupPanel {}
                if loaded.yt_dlp_updatable {
                    YtDlpPanel {}
                }
            },
        }
        if error().is_some() {
            Panel { ErrorMessage { error: error() } }
        }
    }
}

#[component]
fn SingingCards(loaded: AppSettings, busy: bool, save: Callback<SettingsChanges>) -> Element {
    let t = use_t();
    let processing = loaded.mic_processing_default;
    let monitoring = loaded.monitoring_default;
    rsx! {
        Card { heading: t.t("settings.recording.heading"), scope: Scope::Everyone, body: t.t("settings.recording.body"),
            div { class: "mt-3 flex flex-wrap gap-2",
                Chip {
                    active: processing,
                    onclick: move |_| if !busy { save(SettingsChanges { mic_processing_default: Some(!processing), ..Default::default() }) },
                    {t.t(if processing { "settings.recording.processingOn" } else { "settings.recording.processingOff" })}
                }
                Chip {
                    active: monitoring,
                    onclick: move |_| if !busy { save(SettingsChanges { monitoring_default: Some(!monitoring), ..Default::default() }) },
                    Icon { name: IconName::Headphones, class: "size-3.5" }
                    {t.t(if monitoring { "settings.recording.monitoringOn" } else { "settings.recording.monitoringOff" })}
                }
            }
        }
        Card { heading: t.t("settings.lyricsProvider.heading"), scope: Scope::Everyone, body: t.t("settings.lyricsProvider.body"),
            div { class: "mt-3 flex flex-wrap items-center gap-1 rounded-pill bg-surface-mid p-1", role: "group", "aria-label": t.t("settings.lyricsProvider.heading"),
                for provider in loaded.lyrics_providers.iter().copied() {
                    Segment {
                        key: "{provider.as_str()}",
                        pressed: provider == loaded.default_lyrics_provider,
                        disabled: busy,
                        onclick: move |_| save(SettingsChanges { default_lyrics_provider: Some(provider), ..Default::default() }),
                        {t.t(&format!("lyricsProviders.{}", provider.as_str()))}
                    }
                }
            }
        }
    }
}

#[component]
fn VocalRemovalCards(loaded: AppSettings, busy: bool, save: Callback<SettingsChanges>) -> Element {
    let t = use_t();
    let total = loaded.hardware.cores;
    let cores = loaded.cpu_cores;
    let gpu_line = match &loaded.hardware.gpu {
        Some(name) => t.with("settings.separation.gpu", &[("name", Param::from(name.as_str()))]),
        None => t.t("settings.separation.noGpu"),
    };
    let format = loaded.audio_format;
    rsx! {
        Card { heading: t.t("settings.separation.heading"), scope: Scope::Everyone, body: t.t("settings.separation.body"),
            p { class: "mt-3 text-sm font-bold text-text",
                {t.plural("settings.separation.hardware", total as i64, &[("gpu", Param::from(gpu_line.as_str()))])}
            }
            div { class: "mt-5",
                h4 { class: "text-sm font-extrabold text-text", {t.t("settings.separation.coresHeading")} }
                p { class: "mt-1 text-sm text-text-muted", {t.t("settings.separation.coresBody")} }
                div { class: "mt-3 flex items-center gap-3",
                    button {
                        r#type: "button",
                        class: "flex size-11 items-center justify-center rounded-full bg-surface-mid text-text transition hover:bg-card disabled:opacity-40",
                        "aria-label": t.t("settings.separation.fewerCores"),
                        disabled: busy || cores <= 1,
                        onclick: move |_| save(SettingsChanges { cpu_cores: Some(cores as i64 - 1), ..Default::default() }),
                        Icon { name: IconName::Minus }
                    }
                    span { class: "min-w-16 text-center",
                        span { class: "text-2xl font-black tabular-nums text-text", "{cores}" }
                        span { class: "ml-1 text-xs text-text-muted", {t.with("settings.separation.coresOf", &[("total", Param::from(total as i64))])} }
                    }
                    button {
                        r#type: "button",
                        class: "flex size-11 items-center justify-center rounded-full bg-surface-mid text-text transition hover:bg-card disabled:opacity-40",
                        "aria-label": t.t("settings.separation.moreCores"),
                        disabled: busy || cores >= total,
                        onclick: move |_| save(SettingsChanges { cpu_cores: Some(cores as i64 + 1), ..Default::default() }),
                        Icon { name: IconName::Plus }
                    }
                }
            }
            if let Some(gpu) = loaded.hardware.gpu.clone() {
                div { class: "mt-5",
                    h4 { class: "text-sm font-extrabold text-text", {t.t("settings.separation.accelerationHeading")} }
                    p { class: "mt-1 text-sm text-text-muted", {t.t("settings.separation.accelerationBody")} }
                    div { class: "mt-3",
                        Chip {
                            active: loaded.hardware_acceleration,
                            onclick: {
                                let on = loaded.hardware_acceleration;
                                move |_| if !busy { save(SettingsChanges { hardware_acceleration: Some(!on), ..Default::default() }) }
                            },
                            {t.with(
                                if loaded.hardware_acceleration { "settings.separation.accelerationOn" } else { "settings.separation.accelerationOff" },
                                &[("gpu", Param::from(gpu.as_str()))],
                            )}
                        }
                    }
                }
            }
            div { class: "mt-5",
                h4 { class: "text-sm font-extrabold text-text", {t.t("settings.separation.modelHeading")} }
                p { class: "mt-1 text-sm text-text-muted", {t.t("settings.separation.modelBody")} }
                p { class: "mt-1 text-sm text-text-muted", {t.t("separationModels.intro")} }
                div { class: "mt-3 grid gap-2 sm:grid-cols-2", role: "group", "aria-label": t.t("settings.separation.modelHeading"),
                    for info in loaded.separation_models.iter().cloned() {
                        ModelChoice { key: "{info.name.as_str()}", chosen: info.name == loaded.separation_model, info, busy, save }
                    }
                }
            }
        }
        Card { heading: t.t("settings.storage.heading"), scope: Scope::Everyone,
            h4 { class: "mt-3 text-sm font-extrabold text-text", {t.t("settings.storage.formatHeading")} }
            p { class: "mt-1 text-sm text-text-muted", {t.t("settings.storage.formatBody")} }
            div { class: "mt-3 flex flex-wrap items-center gap-1 self-start rounded-pill bg-surface-mid p-1", role: "group", "aria-label": t.t("settings.storage.formatHeading"),
                for option in loaded.audio_formats.iter().copied() {
                    Segment {
                        key: "{option.as_str()}",
                        pressed: option == format,
                        disabled: busy,
                        onclick: move |_| save(SettingsChanges { audio_format: Some(option), ..Default::default() }),
                        "{option.label()}"
                    }
                }
            }
            p { class: "mt-2 text-sm text-text-muted", {t.t(&format!("audioFormats.descriptions.{}", format.as_str()))} }
        }
    }
}

/// One Separation Model to pick: what it is good for, whether it is here
/// yet, and how it trades speed against how much of the singer it removes.
#[component]
fn ModelChoice(info: SeparationModelInfo, chosen: bool, busy: bool, save: Callback<SettingsChanges>) -> Element {
    let t = use_t();
    let model = info.name;
    let scales = model.scales();
    let presence = if info.downloaded {
        t.t("separationModels.downloaded")
    } else {
        t.with(
            "separationModels.notDownloaded",
            &[("size", Param::from(format_megabytes(info.download_bytes, t.language).as_str()))],
        )
    };
    rsx! {
        button {
            r#type: "button",
            class: if chosen {
                "flex flex-col gap-1.5 rounded-[14px] bg-card p-3.5 text-left ring-2 ring-accent transition disabled:opacity-60"
            } else {
                "flex flex-col gap-1.5 rounded-[14px] bg-surface-mid p-3.5 text-left transition hover:bg-card disabled:opacity-60"
            },
            "aria-pressed": "{chosen}",
            disabled: busy,
            onclick: move |_| if !chosen { save(SettingsChanges { separation_model: Some(model), ..Default::default() }) },
            span { class: "flex flex-wrap items-center gap-2",
                span { class: "text-sm font-extrabold text-text", {model_label(&t, model)} }
                if model.is_recommended() {
                    span { class: "rounded-pill bg-accent px-2 py-0.5 text-[11px] font-bold text-accent-ink", {t.t("separationModels.recommended")} }
                }
            }
            span { class: "text-xs text-text-muted", {t.t(&format!("separationModels.pickIf.{}", model.as_str()))} }
            span { class: "mt-1 flex flex-wrap items-center gap-x-4 gap-y-1",
                Dots { label: t.t("separationModels.speed"), value: scales.speed }
                Dots { label: t.t("separationModels.vocalRemoval"), value: scales.vocal_removal }
            }
            span { class: if info.downloaded { "text-[11px] font-bold text-accent-text" } else { "text-[11px] font-bold text-text-muted" }, "{presence}" }
        }
    }
}

/// A scale out of 3, drawn as dots and read out as words.
#[component]
fn Dots(label: String, value: u8) -> Element {
    let t = use_t();
    let spoken = t.with(
        "separationModels.scale",
        &[("label", Param::from(label.as_str())), ("value", Param::from(value as i64))],
    );
    rsx! {
        span { class: "inline-flex items-center gap-1.5 text-[11px] font-bold text-text-muted", role: "img", "aria-label": "{spoken}",
            "{label}"
            for dot in 1..=3u8 {
                span { key: "{dot}", class: if dot <= value { "size-1.5 rounded-full bg-violet" } else { "size-1.5 rounded-full bg-card-alt" } }
            }
        }
    }
}

/// The whole Library as one file, and back. Restoring replaces everything,
/// so it asks first. A Server restarts on the restored Library, and the page
/// waits for it to come back; an App on this device has it open already.
#[component]
fn BackupPanel() -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let mut screen = use_context::<Signal<crate::Screen>>();
    let mut pending = use_signal(|| None::<(String, BackupFile)>);
    let saving = use_signal(|| false);
    let mut restoring = use_signal(|| false);
    let mut restarting = use_signal(|| false);
    let mut error = use_signal(|| None::<ErrorText>);
    let busy = saving() || restoring() || restarting();
    let button = "inline-flex h-12 items-center gap-2 rounded-pill bg-surface-mid px-5 text-xs font-bold text-text transition hover:bg-card disabled:opacity-60 aria-disabled:opacity-60";

    let confirm = {
        let backend = backend.clone();
        move |_| {
            let Some((_, file)) = pending() else { return };
            let backend = backend.clone();
            restoring.set(true);
            error.set(None);
            spawn(async move {
                match backend.restore_backup(file, true).await {
                    Ok(outcome) => {
                        pending.set(None);
                        restoring.set(false);
                        if outcome.restarting {
                            restarting.set(true);
                            if !came_back(&backend).await {
                                restarting.set(false);
                                error.set(Some(ErrorText::plain(t.t("settings.backup.notBack"))));
                                return;
                            }
                        }
                        // Everything on screen was the old Library's.
                        screen.set(crate::Screen::Library(String::new()));
                    }
                    Err(failure) => {
                        restoring.set(false);
                        error.set(Some(t.describe_error(&failure, None)));
                    }
                }
            });
        }
    };

    rsx! {
        Card { heading: t.t("settings.backup.heading"), scope: Scope::Everyone, body: t.t("settings.backup.body"),
            div { class: "mt-3 flex flex-wrap items-center gap-2",
                DownloadBackup { class: button, busy, saving, error }
                PickBackup { class: button, busy, pending, error }
            }
            if restarting() {
                p { class: "mt-3 flex items-center gap-2 text-sm font-bold", role: "status",
                    Icon { name: IconName::LoaderCircle, class: "size-4 shrink-0 animate-spin text-accent-text" }
                    {t.t("settings.backup.restarting")}
                }
            }
            div { class: "mt-3", ErrorMessage { error: error() } }
        }
        crate::ui::ConfirmDialog {
            open: pending().is_some(),
            title: t.t("settings.backup.confirmTitle"),
            message: t.with("settings.backup.confirmMessage", &[("file", Param::from(pending().map(|(name, _)| name).unwrap_or_default().as_str()))]),
            confirm_label: t.t("settings.backup.confirm"),
            busy: restoring(),
            onconfirm: confirm,
            oncancel: move |_| pending.set(None),
        }
    }
}

/// Waits for a restarting Server to answer again, for up to two minutes.
async fn came_back(backend: &AppBackend) -> bool {
    for _ in 0..120 {
        crate::timer::sleep(std::time::Duration::from_secs(1)).await;
        if backend.settings().await.is_ok() {
            return true;
        }
    }
    false
}

/// "Download backup": the browser downloads it from the Server; the Desktop
/// App asks where to save it. Android has nowhere to ask yet.
#[component]
fn DownloadBackup(class: String, busy: bool, saving: Signal<bool>, error: Signal<Option<ErrorText>>) -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let _ = (&busy, &saving, &error);

    #[cfg(target_arch = "wasm32")]
    return rsx! {
        a { href: backend.backup_url(), download: "", class,
            Icon { name: IconName::Download, class: "size-3.5" }
            {t.t("settings.backup.download")}
        }
    };

    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
    return rsx! {
        button {
            r#type: "button",
            class,
            disabled: busy,
            onclick: move |_| {
                let backend = backend.clone();
                let name = akapela_core::backup_file_name(&akapela_core::utc_date(crate::dates::now_ms()));
                spawn(async move {
                    let Some(file) = rfd::AsyncFileDialog::new().set_file_name(&name).add_filter("tar.gz", &["gz"]).save_file().await else {
                        return;
                    };
                    saving.set(true);
                    error.set(None);
                    if let Err(failure) = backend.save_backup(file.path().to_path_buf()).await {
                        error.set(Some(t.describe_error(&failure, None)));
                    }
                    saving.set(false);
                });
            },
            if saving() {
                Icon { name: IconName::LoaderCircle, class: "size-3.5 animate-spin" }
            } else {
                Icon { name: IconName::Download, class: "size-3.5" }
            }
            {t.t("settings.backup.download")}
        }
    };

    #[cfg(target_os = "android")]
    {
        let _ = (t, backend, class);
        rsx! {}
    }
}

/// "Restore from backup": picks the file, which the confirm then restores.
#[component]
fn PickBackup(
    class: String,
    busy: bool,
    pending: Signal<Option<(String, BackupFile)>>,
    error: Signal<Option<ErrorText>>,
) -> Element {
    let t = use_t();

    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
    return rsx! {
        button {
            r#type: "button",
            class,
            disabled: busy,
            onclick: move |_| {
                spawn(async move {
                    let picked = rfd::AsyncFileDialog::new().add_filter("tar.gz", &["gz", "tgz"]).pick_file().await;
                    if let Some(file) = picked {
                        error.set(None);
                        pending.set(Some((file.file_name(), BackupFile::Path(file.path().to_path_buf()))));
                    }
                });
            },
            Icon { name: IconName::Upload, class: "size-3.5" }
            {t.t("settings.backup.restore")}
        }
    };

    #[cfg(any(target_os = "android", target_arch = "wasm32"))]
    rsx! {
        label { class: "{class} cursor-pointer", "aria-disabled": busy,
            Icon { name: IconName::Upload, class: "size-3.5" }
            {t.t("settings.backup.restore")}
            input {
                r#type: "file",
                class: "sr-only",
                accept: ".tar.gz,application/gzip",
                tabindex: "-1",
                disabled: busy,
                onchange: move |event| {
                    let Some(file) = event.files().into_iter().next() else { return };
                    spawn(async move {
                        match file.read_bytes().await {
                            Ok(bytes) => {
                                error.set(None);
                                pending.set(Some((file.name(), BackupFile::Bytes(bytes.to_vec()))));
                            }
                            Err(failure) => error.set(Some(t.describe_error(&akapela_core::Error::unexpected(failure.to_string()), None))),
                        }
                    });
                },
            }
        }
    }
}

/// "Update yt-dlp": the click that replaces a rebuild. yt-dlp breaks every
/// few months because YouTube changes under it; where Akapela keeps its own
/// copy, fetching the latest release is the whole fix. Shown only there.
#[component]
fn YtDlpPanel() -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let mut updating = use_signal(|| false);
    let mut version = use_signal(|| None::<String>);
    let mut error = use_signal(|| None::<ErrorText>);
    rsx! {
        Card { heading: t.t("settings.ytDlp.heading"), scope: Scope::Everyone, body: t.t("settings.ytDlp.body"),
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
                    {t.with("settings.ytDlp.updated", &[("version", Param::from(landed.as_str()))])}
                }
            }
            div { class: "mt-3", ErrorMessage { error: error() } }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use akapela_core::{AudioFormat, Hardware, LyricsProviderName};

    fn english() -> Translator {
        Translator::new(Language::En)
    }

    #[test]
    fn each_section_says_what_it_is_set_to() {
        let t = english();
        let prefs =
            DevicePrefs { language: Some(Language::Id), appearance: Appearance::Dark, ..DevicePrefs::default() };
        assert_eq!(summary(&t, Section::General, &prefs, None), "Bahasa Indonesia · Dark");
        let mut settings = AppSettings {
            mic_processing_default: true,
            default_lyrics_provider: LyricsProviderName::Manual,
            separation_model: SeparationModel::Karaoke2,
            audio_format: AudioFormat::Flac,
            ..AppSettings::default()
        };
        assert_eq!(summary(&t, Section::Singing, &prefs, Some(&settings)), "Processing on · Manual");
        assert_eq!(summary(&t, Section::VocalRemoval, &prefs, Some(&settings)), "Keeps backing vocals · FLAC");
        settings.hardware = Hardware { cores: 8, gpu: Some("CUDA".into()) };
        settings.hardware_acceleration = false;
        assert_eq!(
            summary(&t, Section::VocalRemoval, &prefs, Some(&settings)),
            "Keeps backing vocals · GPU off · FLAC"
        );
        // Before the Server has answered, its sections say nothing rather than guess.
        assert_eq!(summary(&t, Section::Singing, &prefs, None), "");
    }

    #[test]
    fn the_library_section_names_backup_and_yt_dlp_where_it_can_be_updated() {
        let t = english();
        let prefs = DevicePrefs::default();
        assert_eq!(summary(&t, Section::Library, &prefs, None), "Backup");
        let settings = AppSettings { yt_dlp_updatable: true, ..AppSettings::default() };
        assert_eq!(summary(&t, Section::Library, &prefs, Some(&settings)), "Backup · YouTube imports");
    }
}
