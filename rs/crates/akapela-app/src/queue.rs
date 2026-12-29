//! The Queue as this device sees it, and taking turns from it: who is
//! asked "Who's singing?", singing an entry, the choice an entry still
//! separating offers first, and the Up next offer when a turn ends.

use std::time::Duration;

use akapela_core::i18n::{ErrorText, Param, Translator};
use akapela_core::{
    Backend, ErrorCode, QueueEntryWithTrack, Readiness, TrackId, entry_readiness, move_item, singer_hue,
    singer_initial, up_next_label,
};
use dioxus::prelude::*;

use crate::AppBackend;
use crate::device::use_t;
use crate::icons::IconName;
use crate::shell::{Screen, use_screen};
use crate::timer::sleep;
use crate::ui::{ErrorMessage, Icon};

/// While Tonight is showing, the Queue is read about every three seconds, as
/// a couple of seconds' lag on who is next costs nothing; elsewhere, now and
/// then, and whenever the screen changes.
const TONIGHT_POLL: Duration = Duration::from_millis(3000);
const IDLE_POLL: Duration = Duration::from_millis(15_000);

/// The Queue: one per install, shared by every device in the house.
#[derive(Clone, Copy)]
pub struct QueueState {
    pub entries: Signal<Vec<QueueEntryWithTrack>>,
    pub loaded: Signal<bool>,
    pub error: Signal<Option<ErrorText>>,
    /// While a row is being dragged, a poll must not move it out from under the finger.
    pub holding: Signal<bool>,
}

impl QueueState {
    /// Reads the Queue now.
    pub async fn refresh(mut self, backend: &AppBackend, t: Translator) {
        match backend.queue().await {
            Ok(list) => {
                if !*self.holding.peek() {
                    self.entries.set(list);
                }
                self.error.set(None);
            }
            Err(error) => self.error.set(Some(t.describe_error(&error, None))),
        }
        self.loaded.set(true);
    }

    /// How many entries name this Track, which a delete's confirmation mentions.
    pub fn count_for(&self, track: &TrackId) -> usize {
        self.entries.read().iter().filter(|entry| &entry.track_id == track).count()
    }

    /// Shows an entry at `index` without asking the server: what a drag does before it lets go.
    pub fn preview(mut self, id: &str, index: i64) {
        let from = self.entries.peek().iter().position(|entry| entry.id == id);
        if let Some(from) = from {
            let moved = move_item(&self.entries.peek(), from, index);
            self.entries.set(moved);
        }
    }

    /// Drops an entry from this screen's list at once, when it has just been
    /// used up, so Up next never offers the singer who just sang.
    pub fn forget(mut self, id: &str) {
        self.entries.write().retain(|entry| entry.id != id);
    }

    /// Drops a deleted Track's entries at once; the server took them with it.
    pub fn forget_track(mut self, track: &TrackId) {
        self.entries.write().retain(|entry| &entry.track_id != track);
    }

    /// Runs one change, then reads the Queue back, whatever happened.
    pub async fn change<T>(
        self,
        backend: &AppBackend,
        t: Translator,
        request: impl Future<Output = akapela_core::Result<T>>,
    ) -> akapela_core::Result<T> {
        let done = request.await;
        self.refresh(backend, t).await;
        done
    }

    /// Shows the new order at once and then asks the server, whose answer the
    /// refresh brings back: the same order, unless another device moved
    /// something in between, in which case theirs wins.
    pub async fn move_to(
        self,
        backend: &AppBackend,
        t: Translator,
        id: String,
        index: i64,
    ) -> akapela_core::Result<()> {
        self.preview(&id, index);
        self.change(backend, t, backend.move_queue_entry(id, index)).await.map(drop)
    }

    pub async fn play_next(self, backend: &AppBackend, t: Translator, id: String) -> akapela_core::Result<()> {
        self.preview(&id, 0);
        self.change(backend, t, backend.play_queue_entry_next(id)).await.map(drop)
    }
}

/// Provides the Queue, and keeps it fresh.
pub fn use_queue_provider(backend: AppBackend, screen: Signal<Screen>) -> QueueState {
    let t = use_t();
    let state = use_context_provider(|| QueueState {
        entries: Signal::new(Vec::new()),
        loaded: Signal::new(false),
        error: Signal::new(None),
        holding: Signal::new(false),
    });
    use_context_provider(|| AddToQueue { pending: Signal::new(None), confirmation: Signal::new(None) });
    use_context_provider(|| Turns { ended: Signal::new(None), turn: Signal::new(None), choosing: Signal::new(None) });
    use_future({
        let backend = backend.clone();
        move || {
            let backend = backend.clone();
            async move {
                loop {
                    state.refresh(&backend, t).await;
                    let on_tonight = *screen.peek() == Screen::Tonight;
                    sleep(if on_tonight { TONIGHT_POLL } else { IDLE_POLL }).await;
                }
            }
        }
    });
    // Arriving anywhere reads it again, so a count or an offer is never stale for long.
    use_effect(move || {
        screen.read();
        let backend = backend.clone();
        spawn(async move { state.refresh(&backend, t).await });
    });
    state
}

pub fn use_queue() -> QueueState {
    use_context::<QueueState>()
}

/// "Who's singing?" and appending the entry, from anywhere: a Library card,
/// the Track page, Tonight's own search. One dialog for the whole App, so
/// every way in behaves the same. Nothing navigates: people add several
/// songs in a row.
#[derive(Clone, Copy)]
pub struct AddToQueue {
    pending: Signal<Option<(TrackId, String)>>,
    confirmation: Signal<Option<String>>,
}

impl AddToQueue {
    /// Opens the dialog for a Track.
    pub fn ask(mut self, id: TrackId, title: String) {
        self.confirmation.set(None);
        self.pending.set(Some((id, title)));
    }
}

pub fn use_add_to_queue() -> AddToQueue {
    use_context::<AddToQueue>()
}

/// How the last visit to a Sing screen ended, which decides whether Up next is offered.
#[derive(Clone, Debug, PartialEq)]
pub struct EndedTurn {
    pub track_id: TrackId,
    /// Whether a Take was recorded, so Review offers Up next rather than the Track page.
    pub recorded: bool,
}

/// Taking turns: the entry being sung, how the last turn ended, and the
/// entry waiting on the choice its missing Stems ask for.
#[derive(Clone, Copy)]
pub struct Turns {
    pub ended: Signal<Option<EndedTurn>>,
    pub turn: Signal<Option<QueueEntryWithTrack>>,
    pub choosing: Signal<Option<QueueEntryWithTrack>>,
}

pub fn use_turns() -> Turns {
    use_context::<Turns>()
}

impl Turns {
    /// Singing a Queue Entry, from Tonight or from Up next: one way in, so
    /// both behave the same. A ready Track goes straight to its Sing screen;
    /// one still separating, or whose Separation failed, asks first.
    pub fn sing(mut self, entry: QueueEntryWithTrack, mut screen: Signal<Screen>) {
        if entry_readiness(&entry) != Readiness::Ready {
            self.choosing.set(Some(entry));
            return;
        }
        let track = entry.track_id.clone();
        self.turn.set(Some(entry));
        screen.set(Screen::Sing(track));
    }
}

/// The turn a Sing screen for `track` is: the entry it was opened for, if
/// any. It is used up exactly once, when this visit ends, whichever way it
/// ends, through the server so every other device sees it go; and how the
/// visit ended is kept, for Up next.
pub fn use_queue_turn(track: TrackId, recorded: Signal<bool>) -> Option<QueueEntryWithTrack> {
    let mut turns = use_turns();
    let queue = use_queue();
    let backend = use_context::<AppBackend>();
    let t = use_t();
    // Remembered once seen, so the entry being used up does not make the name vanish mid-song.
    let entry = use_hook({
        let track = track.clone();
        move || turns.turn.peek().clone().filter(|entry| entry.track_id == track)
    });
    use_drop({
        let entry = entry.clone();
        move || {
            turns.turn.set(None);
            turns.ended.set(Some(EndedTurn { track_id: track.clone(), recorded: *recorded.peek() }));
            let Some(entry) = entry else { return };
            queue.forget(&entry.id);
            // Outlives the screen. Gone already means another device took it out first: the same outcome.
            dioxus::core::spawn_forever(async move {
                let _ = backend.remove_queue_entry(entry.id).await;
                queue.refresh(&backend, t).await;
            });
        }
    });
    entry
}

/// A singer as a coloured initial; a microphone when nobody said who is singing.
#[component]
pub fn SingerAvatar(name: Option<String>, size: u32, #[props(default)] class: String) -> Element {
    let font = (size as f64 * 0.42).round();
    match name {
        Some(name) => rsx! {
            span {
                class: "flex shrink-0 items-center justify-center rounded-full font-extrabold leading-none text-white {class}",
                style: "width: {size}px; height: {size}px; font-size: {font}px; background-color: hsl({singer_hue(&name)} 62% 46%)",
                "aria-hidden": "true",
                {singer_initial(&name)}
            }
        },
        None => rsx! {
            span {
                class: "flex shrink-0 items-center justify-center rounded-full bg-card-alt leading-none text-text-muted {class}",
                style: "width: {size}px; height: {size}px",
                "aria-hidden": "true",
                Icon { name: IconName::MicVocal, class: "h-[45%] w-[45%]" }
            }
        },
    }
}

/// "Who's singing?": one optional field. Enter adds with the name; Escape
/// adds with none, since the common case is someone who just wants their
/// song on. The field starts empty every time: the next person is a
/// different person.
#[component]
pub fn AddToQueueDialog() -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let queue = use_queue();
    let AddToQueue { mut pending, mut confirmation } = use_add_to_queue();
    let mut name = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut failure = use_signal(|| None::<ErrorText>);

    // The confirmation is quiet and brief.
    use_effect(move || {
        if confirmation().is_some() {
            spawn(async move {
                sleep(Duration::from_millis(2500)).await;
                confirmation.set(None);
            });
        }
    });

    let add = {
        let backend = backend.clone();
        move |singer: String| {
            if busy() {
                return;
            }
            let Some((id, title)) = pending() else { return };
            let backend = backend.clone();
            busy.set(true);
            failure.set(None);
            spawn(async move {
                let singer = Some(singer.trim().to_owned()).filter(|s| !s.is_empty());
                match queue.change(&backend, t, backend.add_to_queue(id, singer)).await {
                    Ok(_) => {
                        pending.set(None);
                        name.set(String::new());
                        confirmation.set(Some(t.with("addToQueue.added", &[("title", Param::from(title.as_str()))])));
                    }
                    Err(error) => failure.set(Some(t.describe_error(&error, None))),
                }
                busy.set(false);
            });
        }
    };

    rsx! {
        if let Some((_, title)) = pending() {
            div {
                class: "fixed inset-0 z-40 flex items-end justify-center bg-black/70 p-4 sm:items-center",
                role: "presentation",
                onclick: move |_| { pending.set(None); name.set(String::new()); },
                onkeydown: {
                    let mut add = add.clone();
                    move |event: KeyboardEvent| if event.key() == Key::Escape {
                        event.prevent_default();
                        add(String::new());
                    }
                },
                form {
                    class: "w-full max-w-sm rounded-[20px] bg-card p-6 shadow-[var(--shadow-heavy)]",
                    role: "dialog",
                    "aria-modal": "true",
                    "aria-label": t.t("addToQueue.title"),
                    onclick: move |event| event.stop_propagation(),
                    onsubmit: {
                        let mut add = add.clone();
                        move |event: FormEvent| {
                            event.prevent_default();
                            add(name());
                        }
                    },
                    h2 { class: "text-lg font-semibold leading-[1.3]", {t.t("addToQueue.title")} }
                    p { class: "mt-1 truncate text-sm text-text-muted", "{title}" }
                    label { r#for: "add-to-queue-name", class: "mt-4 block text-sm font-bold", {t.t("addToQueue.who")} }
                    input {
                        id: "add-to-queue-name",
                        r#type: "text",
                        autocomplete: "off",
                        maxlength: "80",
                        placeholder: t.t("addToQueue.optional"),
                        class: "mt-2 w-full appearance-none rounded-pill bg-surface-mid px-5 py-3 text-base text-text shadow-[var(--shadow-inset-border)] outline-none placeholder:text-text-muted focus:shadow-[var(--shadow-inset-border),0_0_0_2px_var(--color-text)]",
                        "aria-describedby": "add-to-queue-hint",
                        value: "{name}",
                        onmounted: move |event| async move { let _ = event.set_focus(true).await; },
                        oninput: move |event| name.set(event.value()),
                    }
                    p { id: "add-to-queue-hint", class: "mt-2 text-xs text-text-muted", {t.t("addToQueue.hint")} }
                    div { class: "mt-3", ErrorMessage { error: failure() } }
                    div { class: "mt-6 flex justify-end gap-2",
                        button {
                            r#type: "button",
                            class: "rounded-pill px-5 py-3 text-sm font-bold text-text-muted transition hover:text-text",
                            onclick: move |_| { pending.set(None); name.set(String::new()); },
                            {t.t("common.cancel")}
                        }
                        button {
                            r#type: "submit",
                            class: "rounded-pill bg-accent px-6 py-3 text-sm font-bold text-accent-ink shadow-glow transition hover:brightness-110 disabled:opacity-60",
                            disabled: busy(),
                            {t.t("addToQueue.add")}
                        }
                    }
                }
            }
        }
        div {
            class: "pointer-events-none fixed inset-x-0 bottom-24 z-40 flex justify-center px-4",
            role: "status",
            "aria-live": "polite",
            if let Some(message) = confirmation() {
                p { class: "inline-flex items-center gap-2 rounded-pill bg-text px-4 py-2 text-sm font-bold text-ground shadow-[var(--shadow-heavy)]",
                    Icon { name: IconName::Check, class: "size-4" }
                    "{message}"
                }
            }
        }
    }
}

/// `message` with `{slot}` replaced by `link`, for a sentence with a link inside it.
pub fn split_around(message: &str, slot: &str) -> (String, String) {
    let marker = format!("{{{slot}}}");
    match message.split_once(&marker) {
        Some((before, after)) => (before.to_owned(), after.to_owned()),
        None => (message.to_owned(), String::new()),
    }
}

/// The choice an entry whose Stems are not there yet offers before anyone
/// is on the Sing screen: sing over the original, or leave it for now, which
/// moves the entry down one place rather than losing the request. A failed
/// Separation offers the same, worded for the failure, with the way to retry
/// it on the Track page.
#[component]
pub fn SingChoiceDialog() -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let queue = use_queue();
    let mut turns = use_turns();
    let mut screen = use_screen();
    let mut busy = use_signal(|| false);
    let mut failure = use_signal(|| None::<ErrorText>);

    let Some(choosing) = (turns.choosing)() else { return rsx! {} };
    let entries = queue.entries.read().clone();
    // The Queue's own copy, as polls update it, so the percentage keeps moving.
    let live = entries.iter().find(|entry| entry.id == choosing.id).cloned().unwrap_or_else(|| choosing.clone());
    let index = entries.iter().position(|entry| entry.id == choosing.id);
    let last = index.is_none_or(|index| index + 1 >= entries.len());
    let failed = entry_readiness(&choosing) == Readiness::Failed;
    let title = Param::from(choosing.track.title.as_str());
    let progress = Param::from(live.track.separation_progress.unwrap_or(0.0).round() as i64);

    // The Track sings over its original audio until its first Separation
    // succeeds; the Take records what was actually sung over either way.
    let sing_over_original = {
        let entry = choosing.clone();
        move |_| {
            turns.choosing.set(None);
            let track = entry.track_id.clone();
            turns.turn.set(Some(entry.clone()));
            screen.set(Screen::Sing(track));
        }
    };
    let leave_for_now = {
        let entry = choosing.clone();
        move |_| {
            if busy() {
                return;
            }
            if last {
                turns.choosing.set(None);
                return;
            }
            let (backend, id, to) = (backend.clone(), entry.id.clone(), index.unwrap_or(0) as i64 + 1);
            busy.set(true);
            failure.set(None);
            spawn(async move {
                match queue.move_to(&backend, t, id, to).await {
                    Ok(()) => turns.choosing.set(None),
                    Err(error) => failure.set(Some(t.describe_error(&error, None))),
                }
                busy.set(false);
            });
        }
    };
    let (before, after) = split_around(&t.with("singChoice.failedMessage", &[("title", title.clone())]), "link");
    let track = choosing.track_id.clone();

    rsx! {
        div {
            class: "fixed inset-0 z-40 flex items-end justify-center bg-black/70 p-4 sm:items-center",
            role: "presentation",
            onclick: move |_| turns.choosing.set(None),
            onkeydown: move |event| if event.key() == Key::Escape { turns.choosing.set(None) },
            div {
                class: "w-full max-w-sm rounded-[20px] bg-card p-6 shadow-[var(--shadow-heavy)]",
                role: "dialog",
                "aria-modal": "true",
                "aria-labelledby": "sing-choice-title",
                "aria-describedby": "sing-choice-message",
                onclick: move |event| event.stop_propagation(),
                h2 { id: "sing-choice-title", class: "text-lg font-semibold leading-[1.3]",
                    if failed { {t.t("singChoice.failedTitle")} } else { {t.t("singChoice.separatingTitle")} }
                }
                p { id: "sing-choice-message", class: "mt-2 text-sm text-text-muted",
                    if failed {
                        "{before}"
                        button {
                            r#type: "button",
                            class: "font-bold text-text underline",
                            onclick: move |_| {
                                turns.choosing.set(None);
                                screen.set(Screen::Track(track.clone()));
                            },
                            {t.t("singChoice.retryLink")}
                        }
                        "{after}"
                    } else {
                        {t.with("singChoice.separatingMessage", &[("title", title), ("progress", progress)])}
                    }
                }
                div { class: "mt-3", ErrorMessage { error: failure() } }
                div { class: "mt-6 flex flex-col gap-2",
                    button {
                        r#type: "button",
                        class: "rounded-pill bg-accent px-6 py-3 text-sm font-bold text-accent-ink shadow-glow transition hover:brightness-110 disabled:opacity-60",
                        disabled: busy(),
                        onmounted: move |event| async move { let _ = event.set_focus(true).await; },
                        onclick: sing_over_original,
                        {t.t("singChoice.singOverOriginal")}
                    }
                    button {
                        r#type: "button",
                        class: "rounded-pill border border-border-light px-6 py-3 text-sm font-bold text-text transition hover:border-text disabled:opacity-60",
                        disabled: busy(),
                        onclick: leave_for_now,
                        {t.t("singChoice.leaveForNow")}
                    }
                }
            }
        }
    }
}

/// Up next: when a turn ends and the Queue is not empty, whoever is first is
/// offered, and only offered. Sing opens their Sing screen; Not now leaves
/// the Queue exactly as it is. Nothing starts on its own: no countdown, no
/// autoplay. Shown where the turn ended: on Review after a Take
/// (`recorded`), or on the Track page after leaving without recording.
#[component]
pub fn UpNextPrompt(track_id: TrackId, recorded: bool) -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let queue = use_queue();
    let mut turns = use_turns();
    let screen = use_screen();
    let mut busy = use_signal(|| false);
    let here = EndedTurn { track_id: track_id.clone(), recorded };

    // The offer belongs to the moment the turn ended; once the singer moves
    // on from where it was made, it is over.
    use_drop({
        let here = here.clone();
        move || {
            if turns.ended.peek().as_ref() == Some(&here) {
                turns.ended.set(None);
            }
        }
    });

    let first = queue.entries.read().first().cloned();
    let showing = (turns.ended)().as_ref() == Some(&here);
    let Some(first) = first.filter(|_| showing) else { return rsx! {} };

    // The Queue is read again first: another device may have taken this
    // entry out, or put someone ahead of it. Then the prompt offers whoever
    // is first now, rather than opening a turn that is gone.
    let sing = {
        let offered = first.id.clone();
        move |_| {
            if busy() {
                return;
            }
            let (backend, offered) = (backend.clone(), offered.clone());
            busy.set(true);
            spawn(async move {
                queue.refresh(&backend, t).await;
                let now = queue.entries.peek().first().cloned();
                if let Some(now) = now.filter(|now| now.id == offered) {
                    turns.ended.set(None);
                    turns.sing(now, screen);
                }
                busy.set(false);
            });
        }
    };

    rsx! {
        section {
            class: "mb-6 flex flex-wrap items-center gap-3 rounded-[20px] bg-surface p-4 shadow-[0_0_0_2px_var(--color-accent)]",
            "aria-label": t.t("upNext.label"),
            p { class: "min-w-0 flex-1 text-base",
                span { class: "font-bold", {t.t("upNext.label")} }
                " {up_next_label(&first)}"
            }
            div { class: "flex gap-2",
                button {
                    r#type: "button",
                    class: "rounded-pill px-4 py-2 text-sm font-bold text-text-muted transition hover:text-text",
                    onclick: move |_| turns.ended.set(None),
                    {t.t("upNext.notNow")}
                }
                button {
                    r#type: "button",
                    class: "inline-flex items-center gap-2 rounded-pill bg-accent px-5 py-2 text-sm font-bold text-accent-ink shadow-glow transition hover:brightness-110 disabled:opacity-60",
                    disabled: busy(),
                    onclick: sing,
                    Icon { name: IconName::MicVocal, class: "size-4" }
                    {t.t("common.sing")}
                }
            }
        }
    }
}

/// Whether a failure to change an entry is worth showing: one already gone
/// means another device took it out first, and the refresh has caught up.
pub fn worth_showing(error: &akapela_core::Error) -> bool {
    error.code() != ErrorCode::queueEntryGone
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_a_sentence_around_its_link() {
        let (before, after) = split_around("Import it from the {library} first.", "library");
        assert_eq!((before.as_str(), after.as_str()), ("Import it from the ", " first."));
        assert_eq!(split_around("No slot here.", "library"), ("No slot here.".to_owned(), String::new()));
    }
}
