//! The Jobs page and the list behind it, which the Jobs tab's badge counts.

use std::time::Duration;

use akapela_core::i18n::{ErrorText, Language, Param, Translator};
use akapela_core::{
    Backend, ErrorCode, JobDetail, JobListEntry, JobSections, JobState, JobTake, JobType, Lane, PlaylistImportGroup,
    SeparationModel, TrackId, active_job_count, playlist_import_groups,
};
use dioxus::prelude::*;

use crate::AppBackend;
use crate::device::use_t;
use crate::icons::IconName;
use crate::shell::{Screen, use_screen};
use crate::timer::sleep;
use crate::ui::{ConfirmDialog, ErrorMessage, Icon, PrimaryButton};

/// Every Job, as the backend lists them, shared by the Jobs page and the tab's badge.
#[derive(Clone, Copy)]
pub struct JobsState {
    pub list: Signal<Vec<JobListEntry>>,
    pub loaded: Signal<bool>,
    pub error: Signal<Option<ErrorText>>,
}

impl JobsState {
    pub fn active_count(&self) -> usize {
        active_job_count(&self.list.read())
    }

    /// Reads the list again now, after something started a Job.
    pub async fn refresh(self, backend: &AppBackend, t: Translator) {
        reload(backend, self, t).await;
    }
}

/// While anything is queued or running the list is read about once a
/// second; while all is quiet, every few seconds, which is how a Job started
/// on another device turns up.
const BUSY_POLL: Duration = Duration::from_millis(1000);
const IDLE_POLL: Duration = Duration::from_millis(5000);

/// Reads the list into `state`.
async fn reload(backend: &AppBackend, mut state: JobsState, t: Translator) {
    match backend.list_jobs().await {
        Ok(list) => {
            state.list.set(list);
            state.error.set(None);
        }
        Err(error) => state.error.set(Some(t.describe_error(&error, None))),
    }
    state.loaded.set(true);
}

/// Provides the shared list, and keeps it fresh.
pub fn use_jobs_provider(backend: AppBackend) -> JobsState {
    let t = use_t();
    let state = use_context_provider(|| JobsState {
        list: Signal::new(Vec::new()),
        loaded: Signal::new(false),
        error: Signal::new(None),
    });
    use_future(move || {
        let backend = backend.clone();
        async move {
            loop {
                reload(&backend, state, t).await;
                sleep(if state.active_count() > 0 { BUSY_POLL } else { IDLE_POLL }).await;
            }
        }
    });
    state
}

pub fn use_jobs() -> JobsState {
    use_context::<JobsState>()
}

/// What a Job is doing, in a word. A type without one of its own still gets a row.
pub fn activity(job_type: JobType, t: &Translator) -> String {
    match job_type {
        JobType::Import => t.t("jobs.activity.import"),
        JobType::Separate => t.t("jobs.activity.separate"),
        JobType::Render => t.t("jobs.activity.render"),
        JobType::ExportMemo => t.t("jobs.activity.exportMemo"),
        JobType::Noop => t.t("jobs.activity.other"),
    }
}

/// What a queued Job waits behind. The UI never says "Lane".
pub fn queued_behind(lane: Lane, t: &Translator) -> String {
    match lane {
        Lane::Heavy => t.t("jobs.waitsHeavy"),
        Lane::Playlist => t.t("jobs.waitsPlaylist"),
        Lane::Light => t.t("jobs.waitsLight"),
    }
}

/// The line a Job adds about what it is doing, in words. A row from before
/// the tokens holds English already, shown as it is.
pub fn detail_text(detail: Option<&str>, model: Option<SeparationModel>, t: &Translator) -> Option<String> {
    let detail = detail.filter(|d| !d.is_empty())?;
    let model = Param::from(model.unwrap_or_default().as_str());
    Some(match JobDetail::parse(detail) {
        Some(JobDetail::DownloadingModel) => t.with("jobs.detail.downloadingModel", &[("model", model)]),
        Some(JobDetail::FinishedOnCpu) => t.t("jobs.detail.finishedOnCpu"),
        None => detail.to_owned(),
    })
}

/// Which Take a Mix is of: "Take 2, 14:03", since a Track can have several
/// queued for mixing at once. The time is written the chosen Language's way.
pub fn take_label(take: &JobTake, t: &Translator) -> String {
    use chrono::{Local, TimeZone};
    let time = match Local.timestamp_millis_opt(take.created_at).single() {
        Some(sung) => match t.language {
            Language::Id => sung.format("%H.%M").to_string(),
            Language::En => sung.format("%I:%M %p").to_string(),
        },
        None => String::new(),
    };
    t.with("jobs.takeLabel", &[("number", Param::from(take.number)), ("time", Param::from(time))])
}

#[component]
pub fn JobsPage() -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let state = use_jobs();
    let mut busy_id = use_signal(|| None::<String>);
    let mut clearing = use_signal(|| false);
    let mut action_error = use_signal(|| None::<ErrorText>);
    let mut screen = use_screen();
    // The Playlist Import the singer asked to cancel, held until they confirm.
    let mut pending_cancel = use_signal(|| None::<PlaylistImportGroup>);
    let mut cancelling_group = use_signal(|| None::<String>);

    // Cancel or retry one Job, then read the list again.
    let act = {
        let backend = backend.clone();
        move |id: String, retry: bool| {
            let backend = backend.clone();
            busy_id.set(Some(id.clone()));
            action_error.set(None);
            spawn(async move {
                let done = if retry { backend.retry_job(id).await } else { backend.cancel_job(id).await };
                if let Err(error) = done {
                    action_error.set(Some(t.describe_error(&error, None)));
                }
                reload(&backend, state, t).await;
                busy_id.set(None);
            });
        }
    };
    let clear = {
        let backend = backend.clone();
        move |_| {
            let backend = backend.clone();
            clearing.set(true);
            action_error.set(None);
            spawn(async move {
                if let Err(error) = backend.clear_finished_jobs().await {
                    action_error.set(Some(t.describe_error(&error, None)));
                }
                reload(&backend, state, t).await;
                clearing.set(false);
            });
        }
    };

    let cancel_all = {
        let backend = backend.clone();
        move |_| {
            let Some(group) = pending_cancel() else { return };
            let backend = backend.clone();
            cancelling_group.set(Some(group.id.clone()));
            action_error.set(None);
            spawn(async move {
                match backend.cancel_playlist_import(group.id).await {
                    Ok(_) => pending_cancel.set(None),
                    Err(error) => action_error.set(Some(t.describe_error(&error, None))),
                }
                reload(&backend, state, t).await;
                cancelling_group.set(None);
            });
        }
    };

    let list = state.list.read().clone();
    // A Playlist Import's Jobs are one row each; everything else is listed as it always was.
    let (groups, others) = playlist_import_groups(&list);
    let sections = JobSections::of(&others);
    // Clear finished clears a group's finished Jobs too, so it is offered when only they are left.
    let finished_in_groups = groups.iter().any(|group| group.jobs.iter().any(|entry| !entry.is_active()));
    let shown_error = action_error().or_else(|| (state.error)());
    let busy = busy_id();

    rsx! {
        main { class: "mx-auto max-w-3xl px-6 pb-44 pt-6 sm:pb-32",
            h1 { class: "mb-6 text-4xl font-black leading-none tracking-tight sm:text-5xl", {t.t("jobs.title")} }
            div { class: "mb-4", ErrorMessage { error: shown_error } }
            if !(state.loaded)() {
                div { class: "flex items-center gap-2 text-sm text-text-muted",
                    Icon { name: IconName::LoaderCircle, class: "size-4 animate-spin" }
                    {t.t("jobs.loading")}
                }
            } else if list.is_empty() {
                div { class: "flex flex-col items-center gap-4 rounded-[20px] bg-surface px-6 py-12 text-center",
                    Icon { name: IconName::ListChecks, class: "size-10 text-text-muted" }
                    p { class: "text-base text-text-muted", {t.t("jobs.empty")} }
                    PrimaryButton { onclick: move |_| screen.set(Screen::Library(String::new())), {t.t("jobs.goToLibrary")} }
                }
            } else {
                if !groups.is_empty() {
                    section { class: "mb-8", "aria-label": t.t("jobs.playlistImport.heading"),
                        h2 { class: "mb-3 text-lg font-semibold", {t.t("jobs.playlistImport.heading")} }
                        ul { class: "flex flex-col gap-2",
                            for group in groups {
                                PlaylistImportRow {
                                    key: "{group.id}",
                                    cancelling: cancelling_group().as_deref() == Some(group.id.as_str()),
                                    busy_id: busy.clone(),
                                    group: group.clone(),
                                    oncancelall: move |group| pending_cancel.set(Some(group)),
                                    oncancel: { let mut act = act.clone(); move |id| act(id, false) },
                                    onretry: { let mut act = act.clone(); move |id| act(id, true) },
                                }
                            }
                        }
                    }
                }
                for (key, heading, entries) in [
                    ("running", t.t("jobs.running"), sections.running),
                    ("queued", t.t("jobs.queued"), sections.queued),
                ] {
                    if !entries.is_empty() {
                        section { key: "{key}", class: "mb-8", "aria-label": "{heading}",
                            h2 { class: "mb-3 text-lg font-semibold", "{heading}" }
                            ul { class: "flex flex-col gap-2",
                                for entry in entries {
                                    JobRow {
                                        key: "{entry.job.id}",
                                        busy: busy.as_deref() == Some(entry.job.id.as_str()),
                                        entry: entry.clone(),
                                        oncancel: { let mut act = act.clone(); move |id| act(id, false) },
                                        onretry: { let mut act = act.clone(); move |id| act(id, true) },
                                    }
                                }
                            }
                        }
                    }
                }
                if !sections.finished.is_empty() || finished_in_groups {
                    section { "aria-label": t.t("jobs.finished"),
                        div { class: "mb-3 flex flex-wrap items-center justify-between gap-2",
                            h2 { class: "text-lg font-semibold", {t.t("jobs.finished")} }
                            button {
                                r#type: "button",
                                class: "inline-flex items-center gap-2 rounded-pill border border-border-light px-4 py-2 text-sm font-bold text-text transition hover:border-text disabled:opacity-60",
                                disabled: clearing(),
                                onclick: clear,
                                if clearing() { Icon { name: IconName::LoaderCircle, class: "size-3.5 animate-spin" } }
                                {t.t("jobs.clearFinished")}
                            }
                        }
                        ul { class: "flex flex-col gap-2",
                            for entry in sections.finished {
                                JobRow {
                                    key: "{entry.job.id}",
                                    busy: busy.as_deref() == Some(entry.job.id.as_str()),
                                    entry: entry.clone(),
                                    oncancel: { let mut act = act.clone(); move |id| act(id, false) },
                                    onretry: { let mut act = act.clone(); move |id| act(id, true) },
                                }
                            }
                        }
                    }
                }
            }
            ConfirmDialog {
                open: pending_cancel.read().is_some(),
                title: t.t("jobs.playlistImport.cancelTitle"),
                message: pending_cancel
                    .read()
                    .as_ref()
                    .map(|group| t.with("jobs.playlistImport.cancelMessage", &[("name", Param::from(group.name.as_str()))]))
                    .unwrap_or_default(),
                confirm_label: t.t("jobs.playlistImport.cancelAll"),
                busy: cancelling_group().is_some(),
                onconfirm: cancel_all,
                oncancel: move |_| pending_cancel.set(None),
            }
        }
    }
}

/// One Playlist Import: its name and how far it has got, as one row that
/// opens into its Jobs, shown as any Job is. Cancel all cancels every one of
/// them still queued or running, once the singer confirms.
#[component]
fn PlaylistImportRow(
    group: PlaylistImportGroup,
    busy_id: Option<String>,
    cancelling: bool,
    oncancelall: EventHandler<PlaylistImportGroup>,
    oncancel: EventHandler<String>,
    onretry: EventHandler<String>,
) -> Element {
    let t = use_t();
    let mut open = use_signal(|| false);
    let list_id = format!("playlist-import-{}", group.id);
    let progress = t.with(
        "jobs.playlistImport.progress",
        &[
            ("imported", Param::from(group.imported as i64)),
            ("separated", Param::from(group.separated as i64)),
            ("songs", Param::from(group.songs as i64)),
        ],
    );
    let name = Param::from(group.name.as_str());
    rsx! {
        li { class: "rounded-[16px] bg-surface",
            div { class: "flex items-center gap-3 p-3",
                div { class: "flex size-14 shrink-0 items-center justify-center rounded-[6px] bg-surface-mid",
                    if group.active {
                        Icon { name: IconName::LoaderCircle, class: "size-6 animate-spin text-accent-text" }
                    } else {
                        Icon { name: IconName::ListMusic, class: "size-6 text-text-muted" }
                    }
                }
                div { class: "min-w-0 flex-1",
                    p { class: "truncate text-xs font-bold text-text-muted", {t.t("jobs.playlistImport.eyebrow")} }
                    p { class: "truncate text-base font-bold", title: "{group.name}", "{group.name}" }
                    p { class: "text-sm text-text-muted", "{progress}" }
                    if group.failed > 0 {
                        p { class: "mt-0.5 flex items-center gap-1.5 text-sm text-negative",
                            Icon { name: IconName::CircleX, class: "size-3.5 shrink-0" }
                            {t.with("jobs.playlistImport.failed", &[("count", Param::from(group.failed as i64))])}
                        }
                    }
                }
                div { class: "flex shrink-0 flex-col items-end gap-2 sm:flex-row sm:items-center",
                    if group.active {
                        button {
                            r#type: "button",
                            class: "inline-flex items-center gap-2 rounded-pill border border-border-light px-4 py-2 text-sm font-bold text-text transition hover:border-text disabled:opacity-60",
                            disabled: cancelling,
                            "aria-label": t.with("jobs.playlistImport.cancelAllLabel", &[("name", name)]),
                            onclick: { let group = group.clone(); move |_| oncancelall.call(group.clone()) },
                            if cancelling {
                                Icon { name: IconName::LoaderCircle, class: "size-3.5 animate-spin" }
                            } else {
                                Icon { name: IconName::X, class: "size-3.5" }
                            }
                            span { class: "hidden sm:inline", {t.t("jobs.playlistImport.cancelAll")} }
                        }
                    }
                    button {
                        r#type: "button",
                        class: "flex size-10 items-center justify-center rounded-full text-text-muted transition hover:bg-surface-mid hover:text-text",
                        "aria-expanded": if open() { "true" } else { "false" },
                        "aria-controls": "{list_id}",
                        "aria-label": if open() { t.t("jobs.playlistImport.hide") } else { t.t("jobs.playlistImport.show") },
                        onclick: move |_| open.toggle(),
                        Icon { name: IconName::ChevronDown, class: if open() { "size-5 rotate-180 transition-transform" } else { "size-5 transition-transform" } }
                    }
                }
            }
            if open() {
                ul { id: "{list_id}", class: "flex flex-col gap-1 border-t border-surface-mid py-1",
                    for entry in group.jobs.iter() {
                        JobRow {
                            key: "{entry.job.id}",
                            busy: busy_id.as_deref() == Some(entry.job.id.as_str()),
                            entry: entry.clone(),
                            oncancel: move |id| oncancel.call(id),
                            onretry: move |id| onretry.call(id),
                        }
                    }
                }
            }
        }
    }
}

/// One Job, with its actions on the row itself.
#[component]
fn JobRow(entry: JobListEntry, busy: bool, oncancel: EventHandler<String>, onretry: EventHandler<String>) -> Element {
    let t = use_t();
    let job = &entry.job;
    // A Job with no target never had a Track; one whose Track or Memo has gone did.
    let title = match (&entry.track, &entry.memo, &job.target_id) {
        (Some(track), _, _) => track.title.clone(),
        (None, Some(memo), _) => memo.name.clone(),
        (None, None, Some(_)) if job.job_type == JobType::ExportMemo => t.t("jobs.removedMemo"),
        (None, None, Some(_)) => t.t("jobs.removedTrack"),
        (None, None, None) => t.t("jobs.backgroundJob"),
    };
    let activity = activity(job.job_type, &t);
    let detail = detail_text(job.detail.as_deref(), job.separation_model, &t);
    let failure = (job.state == JobState::Failed).then(|| t.describe_job_failure(job));
    let progress = Param::from(job.progress);
    let state_label = match job.state {
        JobState::Queued => queued_behind(entry.lane, &t),
        JobState::Running => match &detail {
            Some(detail) => {
                t.with("jobs.progressDetail", &[("detail", Param::from(detail.as_str())), ("progress", progress)])
            }
            None => t.with("jobs.progress", &[("progress", progress)]),
        },
        JobState::Succeeded => detail.clone().unwrap_or_else(|| t.t("jobs.done")),
        JobState::Cancelled => t.t("jobs.cancelled"),
        JobState::Failed => String::new(),
    };
    let names = [("activity", Param::from(activity.as_str())), ("title", Param::from(title.as_str()))];
    let id = job.id.clone();
    let active = entry.is_active();
    let mut screen = use_screen();

    rsx! {
        li { id: "{job.id}", class: "flex scroll-mt-24 items-center gap-3 rounded-[16px] bg-surface p-3 transition-shadow",
            if let Some(track) = &entry.track {
                button {
                    r#type: "button",
                    class: "size-14 shrink-0 rounded-[6px] bg-surface-mid outline-none focus-visible:ring-2 focus-visible:ring-text",
                    "aria-label": t.with("jobs.open", &[("title", Param::from(title.as_str()))]),
                    onclick: { let track = TrackId(track.id.clone()); move |_| screen.set(Screen::Track(track.clone())) },
                }
            } else if entry.memo.is_some() {
                button {
                    r#type: "button",
                    class: "flex size-14 shrink-0 items-center justify-center rounded-[6px] bg-surface-mid text-violet outline-none focus-visible:ring-2 focus-visible:ring-text",
                    "aria-label": t.with("jobs.open", &[("title", Param::from(title.as_str()))]),
                    onclick: move |_| screen.set(Screen::Memos),
                    crate::ui::Icon { name: crate::ui::IconName::Mic, class: "size-6" }
                }
            } else {
                div { class: "size-14 shrink-0 rounded-[6px] bg-surface-mid" }
            }
            div { class: "min-w-0 flex-1",
                p { class: "truncate text-xs font-bold text-text-muted", "{activity}" }
                p { class: "truncate text-base font-bold", title: "{title}", "{title}" }
                if let Some(take) = &entry.take {
                    p { class: "truncate text-sm text-text-muted", {take_label(take, &t)} }
                }
                // Fixed when the Separation was asked for, so a row queued before
                // the default changed still says what it will actually run.
                if job.job_type == JobType::Separate {
                    p { class: "truncate text-sm text-text-muted", {job.separation_model.unwrap_or_default().as_str()} }
                }
                if job.state == JobState::Running {
                    div {
                        class: "mt-2 h-1 w-full max-w-48 overflow-hidden rounded-pill bg-surface-mid",
                        role: "progressbar",
                        "aria-valuenow": "{job.progress}",
                        "aria-valuemin": "0",
                        "aria-valuemax": "100",
                        "aria-label": t.with("jobs.progressLabel", &names),
                        div { class: "h-full rounded-pill bg-neon transition-[width] duration-500", style: "width: {job.progress}%" }
                    }
                }
                if let Some(failure) = failure {
                    div { class: "mt-1 flex min-w-0 items-start gap-1.5",
                        Icon { name: IconName::CircleX, class: "mt-0.5 size-3.5 shrink-0 text-negative" }
                        div { class: "min-w-0", ErrorMessage { error: Some(failure) } }
                    }
                } else {
                    p { class: "mt-1 flex min-w-0 items-center gap-1.5 text-sm text-text-muted",
                        match job.state {
                            JobState::Running => rsx! { Icon { name: IconName::LoaderCircle, class: "size-3.5 shrink-0 animate-spin text-accent-text" } },
                            JobState::Succeeded => rsx! { Icon { name: IconName::CircleCheck, class: "size-3.5 shrink-0 text-accent-text" } },
                            JobState::Cancelled => rsx! { Icon { name: IconName::Ban, class: "size-3.5 shrink-0" } },
                            _ => rsx! {},
                        }
                        span { class: "line-clamp-2", "{state_label}" }
                    }
                }
            }
            if active {
                button {
                    r#type: "button",
                    class: "inline-flex shrink-0 items-center gap-2 rounded-pill border border-border-light px-4 py-2 text-sm font-bold text-text transition hover:border-text disabled:opacity-60",
                    disabled: busy,
                    "aria-label": t.with("jobs.cancelLabel", &names),
                    onclick: { let id = id.clone(); move |_| oncancel.call(id.clone()) },
                    Icon { name: IconName::X, class: "size-3.5" }
                    span { class: "hidden sm:inline", {t.t("jobs.cancel")} }
                }
            } else if let (JobState::Failed, Some(ErrorCode::noYoutubeMatch), Some(track)) = (job.state, job.error_code, &entry.track) {
                // Found nothing on YouTube: searching again would too, so its Track's page asks for a link.
                button {
                    r#type: "button",
                    class: "inline-flex shrink-0 items-center gap-2 rounded-pill bg-surface-mid px-4 py-2 text-sm font-bold text-text transition hover:bg-card",
                    "aria-label": t.with("jobs.pasteLinkLabel", &[("title", Param::from(title.as_str()))]),
                    onclick: { let track = TrackId(track.id.clone()); move |_| screen.set(Screen::Track(track.clone())) },
                    Icon { name: IconName::Link, class: "size-3.5" }
                    span { class: "hidden sm:inline", {t.t("jobs.pasteLink")} }
                }
            } else if job.state == JobState::Failed {
                button {
                    r#type: "button",
                    class: "inline-flex shrink-0 items-center gap-2 rounded-pill bg-surface-mid px-4 py-2 text-sm font-bold text-text transition hover:bg-card disabled:opacity-60",
                    disabled: busy,
                    "aria-label": t.with("jobs.retryLabel", &names),
                    onclick: move |_| onretry.call(id.clone()),
                    Icon { name: IconName::RotateCcw, class: "size-3.5" }
                    span { class: "hidden sm:inline", {t.t("common.retry")} }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EN: Translator = Translator { language: Language::En };

    #[test]
    fn says_what_each_type_of_job_is_doing() {
        assert_eq!(activity(JobType::Import, &EN), "Importing");
        assert_eq!(activity(JobType::Separate, &EN), "Separating");
        assert_eq!(activity(JobType::Render, &EN), "Mixing");
        assert_eq!(activity(JobType::Noop, &EN), "Working");
    }

    #[test]
    fn puts_a_token_into_words_naming_the_jobs_own_model() {
        let model = SeparationModel::parse("Inst_HQ_3");
        assert!(model.is_some(), "Inst_HQ_3 is one of the models");
        assert_eq!(detail_text(Some("downloadingModel"), model, &EN).unwrap(), "Downloading Inst_HQ_3");
        assert_eq!(detail_text(Some("finishedOnCpu"), None, &EN).unwrap(), "Finished on CPU: the GPU failed");
    }

    #[test]
    fn shows_a_line_from_before_the_tokens_as_it_is_and_nothing_as_nothing() {
        assert_eq!(detail_text(Some("Downloading Inst_Main"), None, &EN).unwrap(), "Downloading Inst_Main");
        assert_eq!(detail_text(None, None, &EN), None);
    }

    #[test]
    fn says_what_a_queued_job_waits_behind_without_saying_lane() {
        assert_eq!(queued_behind(Lane::Heavy, &EN), "Waits for other Separations");
        assert_eq!(queued_behind(Lane::Light, &EN), "Waits for imports and Mixes");
        assert_eq!(queued_behind(Lane::Playlist, &EN), "Waits for other imports from playlists");
    }

    #[test]
    fn names_a_take_by_its_number_and_time_in_the_chosen_languages_clock() {
        use chrono::{Local, TimeZone};
        let sung = Local.with_ymd_and_hms(2026, 9, 26, 14, 3, 0).single().unwrap().timestamp_millis();
        let take = JobTake { id: "k".into(), number: 2, created_at: sung };
        let id = take_label(&take, &Translator { language: Language::Id });
        assert!(id.starts_with("Take 2, ") || id.starts_with("Rekaman 2, ") || id.contains(" 2, "), "{id}");
        // Indonesian writes the time with a dot.
        assert!(id.contains("14.03"), "{id}");
        assert!(take_label(&take, &EN).ends_with("02:03 PM"));
    }
}
