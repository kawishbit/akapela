//! Tonight: the home screen, and what is on the TV at a party. Who is up now
//! is the biggest thing on it, who is next sits beside them in the order they
//! will sing, and the Library waits underneath as a row of posters to pick
//! from. Before there is anything to sing it is where the first song comes in.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use akapela_core::i18n::{ErrorText, Param};
use akapela_core::{Backend, ImportState, QueueEntryWithTrack, SeparationState, TrackId, TrackWithJob};
use dioxus::prelude::*;

use crate::device::use_t;
use crate::icons::IconName;
use crate::importer::{ChooseFiles, LinkForm, upload_formats, use_importer};
use crate::library::{CardDialogs, TrackCard, use_card_actions};
use crate::queue::{SingerAvatar, split_around, use_add_to_queue, use_queue, use_turns, worth_showing};
use crate::shell::{Screen, use_screen};
use crate::timer::sleep;
use crate::ui::{ConfirmDialog, ErrorMessage, Icon};
use crate::{AppBackend, LibraryVersion};

/// A row of posters: what is ready first, so the shelf offers songs that can be sung.
const SHELF_SIZE: usize = 12;

/// While anything on the shelf imports or separates, the Library is read again this often.
const SHELF_POLL: Duration = Duration::from_millis(2000);

pub fn shelf(tracks: &[TrackWithJob]) -> Vec<TrackWithJob> {
    let mut shelf = tracks.to_vec();
    // Stable, so each half keeps the Library's own order.
    shelf.sort_by_key(|track| track.track.import_state != ImportState::Ready);
    shelf.truncate(SHELF_SIZE);
    shelf
}

/// A row being dragged by its handle: where it started in the whole Queue,
/// and the box of each place in Next up when it was picked up.
#[derive(Clone, Debug, PartialEq)]
struct Drag {
    id: String,
    from: usize,
    slots: Vec<(f64, f64)>,
}

/// The place in Next up a pointer at `y` is over, if any.
fn slot_at(slots: &[(f64, f64)], y: f64) -> Option<usize> {
    slots.iter().position(|(top, bottom)| y >= *top && y <= *bottom)
}

#[component]
pub fn TonightPage() -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let version = use_context::<LibraryVersion>().0;
    let queue = use_queue();
    let turns = use_turns();
    let mut screen = use_screen();
    let actions = use_card_actions();
    let mut tick = use_signal(|| 0u32);
    let mut busy_id = use_signal(|| None::<String>);
    let mut action_error = use_signal(|| None::<ErrorText>);
    let mut confirming_clear = use_signal(|| false);
    let mut clearing = use_signal(|| false);
    let mut dragging = use_signal(|| None::<Drag>);
    let mut rows = use_signal(HashMap::<String, Rc<MountedData>>::new);
    let mut focus_handle = use_signal(|| None::<String>);

    let tracks = use_resource({
        let backend = backend.clone();
        move || {
            version();
            tick();
            let backend = backend.clone();
            async move { backend.tracks(String::new()).await }
        }
    });
    use_future(move || async move {
        loop {
            sleep(SHELF_POLL).await;
            let working = matches!(&*tracks.peek(), Some(Ok(list)) if list.iter().any(|track| {
                track.track.import_state == ImportState::Importing
                    || track.track.separation_state == SeparationState::Separating
            }));
            if working {
                tick += 1;
            }
        }
    });

    // One change to an entry at a time, reporting any failure but the entry already being gone.
    let act = {
        let backend = backend.clone();
        move |id: String, change: Change| {
            let backend = backend.clone();
            busy_id.set(Some(id.clone()));
            action_error.set(None);
            spawn(async move {
                let done = match change {
                    Change::Remove => queue.change(&backend, t, backend.remove_queue_entry(id)).await,
                    Change::PlayNext => queue.play_next(&backend, t, id).await,
                    Change::Rename(name) => {
                        queue.change(&backend, t, backend.rename_queue_entry(id, Some(name))).await.map(drop)
                    }
                    Change::Move(index) => queue.move_to(&backend, t, id, index).await,
                };
                if let Err(error) = done
                    && worth_showing(&error)
                {
                    action_error.set(Some(t.describe_error(&error, None)));
                }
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
                match queue.change(&backend, t, backend.clear_queue()).await {
                    Ok(_) => confirming_clear.set(false),
                    Err(error) => action_error.set(Some(t.describe_error(&error, None))),
                }
                clearing.set(false);
            });
        }
    };

    // Picked up by its handle: the boxes of Next up's places are measured
    // once, and the row is shown where it would land as the pointer crosses them.
    let start_drag = move |id: String| {
        let entries = queue.entries.peek().clone();
        let Some(from) = entries.iter().position(|entry| entry.id == id) else { return };
        let mut holding = queue.holding;
        holding.set(true);
        dragging.set(Some(Drag { id, from, slots: Vec::new() }));
        let mounted: Vec<Option<Rc<MountedData>>> =
            entries.iter().skip(1).map(|entry| rows.peek().get(&entry.id).cloned()).collect();
        spawn(async move {
            let mut slots = Vec::new();
            for row in mounted {
                let Some(row) = row else { return };
                let Ok(rect) = row.get_client_rect().await else { return };
                slots.push((rect.min_y(), rect.max_y()));
            }
            if let Some(drag) = dragging.write().as_mut() {
                drag.slots = slots;
            }
        });
    };
    let drag_over = move |event: PointerEvent| {
        let Some(drag) = dragging.peek().clone() else { return };
        let Some(slot) = slot_at(&drag.slots, event.client_coordinates().y) else { return };
        let at = queue.entries.peek().iter().position(|entry| entry.id == drag.id);
        if at != Some(slot + 1) {
            queue.preview(&drag.id, slot as i64 + 1);
        }
    };
    let end_drag = {
        let act = act.clone();
        move |_: PointerEvent| {
            let Some(drag) = dragging.take() else { return };
            let mut holding = queue.holding;
            holding.set(false);
            let to = queue.entries.peek().iter().position(|entry| entry.id == drag.id);
            if let Some(to) = to.filter(|to| *to != drag.from) {
                let mut act = act.clone();
                act(drag.id, Change::Move(to as i64));
            }
        }
    };

    let entries = queue.entries.read().clone();
    let count = entries.len();
    let up_now = entries.first().cloned();
    let waiting: Vec<QueueEntryWithTrack> = entries.iter().skip(1).cloned().collect();
    let list: Vec<TrackWithJob> = match &*tracks.read() {
        Some(Ok(list)) => list.clone(),
        _ => Vec::new(),
    };
    let library_loaded = matches!(&*tracks.read(), Some(Ok(_)));
    // Before the first import, the stage is where the first song comes in.
    let first_run = library_loaded && list.is_empty();
    let shown_error = action_error().or_else(|| (actions.error)()).or_else(|| (queue.error)());
    let busy = busy_id();
    let dragged = dragging.read().as_ref().map(|drag| drag.id.clone());
    let refresh = move || {
        let mut tick = tick;
        tick += 1;
    };
    let retry = {
        let backend = backend.clone();
        move |id: TrackId| actions.retry(backend.clone(), t, id, refresh)
    };

    rsx! {
        main { class: "mx-auto max-w-7xl px-6 pb-44 pt-6 sm:pb-32",
            h1 { class: "sr-only", {t.t("nav.tonight")} }
            if first_run {
                FirstRun {}
            } else {
                section {
                    class: "relative grid grid-cols-1 overflow-hidden rounded-[24px] bg-surface lg:min-h-[380px] lg:grid-cols-[minmax(0,1fr)_380px]",
                    "aria-label": t.t("tonight.stage"),
                    div { class: "pointer-events-none absolute inset-0 overflow-hidden", "aria-hidden": "true",
                        if let Some(up) = &up_now {
                            img { src: backend.cover_url_of(&up.track.id, up.track.updated_at), alt: "", class: "size-full scale-125 object-cover opacity-50 blur-3xl" }
                        } else {
                            div { class: "size-full bg-[radial-gradient(ellipse_at_20%_10%,color-mix(in_srgb,var(--color-violet)_32%,transparent),transparent_60%)]" }
                        }
                        div { class: "absolute inset-0 bg-gradient-to-r from-surface/30 to-surface/80" }
                    }
                    div { class: "relative flex min-w-0 flex-col p-6 sm:p-9",
                        if let Some(up) = up_now.clone() {
                            Stage {
                                entry: up.clone(),
                                busy: busy.as_deref() == Some(up.id.as_str()),
                                onsing: move |entry| turns.sing(entry, screen),
                                onskip: { let mut act = act.clone(); move |id| act(id, Change::Remove) },
                            }
                        } else if (queue.loaded)() {
                            h2 { class: "text-5xl font-black leading-none tracking-tight sm:text-7xl lg:mt-auto", {t.t("tonight.nobodyTitle")} }
                            p { class: "mt-4 max-w-lg text-base text-text-muted sm:text-lg", {t.t("tonight.nobodyBody")} }
                        } else {
                            div { class: "flex items-center gap-2 text-sm text-text-muted lg:mt-auto",
                                Icon { name: IconName::LoaderCircle, class: "size-4 animate-spin" }
                                {t.t("queue.loading")}
                            }
                        }
                    }
                    aside {
                        class: "relative flex flex-col gap-2 border-t border-border/60 bg-ground/45 p-4 backdrop-blur sm:p-5 lg:border-l lg:border-t-0",
                        "aria-label": t.t("queue.listLabel"),
                        div { class: "flex items-center justify-between gap-3 px-1.5",
                            h2 { class: "text-sm font-extrabold text-text-muted", {t.t("tonight.nextUp")} }
                            div { class: "flex items-center gap-2 text-sm text-text-muted",
                                if !waiting.is_empty() {
                                    span { {t.plural("queue.waiting", waiting.len() as i64, &[])} }
                                }
                                if count > 0 {
                                    button {
                                        r#type: "button",
                                        class: "rounded-pill px-2 py-1 text-xs font-bold text-text-muted transition hover:bg-card hover:text-text",
                                        onclick: move |_| confirming_clear.set(true),
                                        {t.t("queue.clear")}
                                    }
                                }
                            }
                        }
                        if !waiting.is_empty() {
                            ol {
                                class: if dragged.is_some() { "flex select-none flex-col gap-0.5" } else { "flex flex-col gap-0.5" },
                                onpointermove: drag_over,
                                onpointerup: end_drag.clone(),
                                onpointercancel: end_drag.clone(),
                                onpointerleave: end_drag,
                                for (index, entry) in waiting.iter().enumerate() {
                                    QueueRow {
                                        key: "{entry.id}",
                                        entry: entry.clone(),
                                        index: index + 1,
                                        count,
                                        busy: busy.as_deref() == Some(entry.id.as_str()),
                                        dragging: dragged.as_deref() == Some(entry.id.as_str()),
                                        focus_handle,
                                        onmounted: { let id = entry.id.clone(); move |row: Rc<MountedData>| { rows.write().insert(id.clone(), row); } },
                                        onremove: { let mut act = act.clone(); move |id| act(id, Change::Remove) },
                                        onplaynext: { let mut act = act.clone(); move |id| act(id, Change::PlayNext) },
                                        onrename: { let mut act = act.clone(); move |(id, name)| act(id, Change::Rename(name)) },
                                        onmove: { let mut act = act.clone(); move |(id, to): (String, usize)| {
                                            focus_handle.set(Some(id.clone()));
                                            act(id, Change::Move(to as i64));
                                        } },
                                        ondragstart: start_drag,
                                        onsing: move |entry| turns.sing(entry, screen),
                                    }
                                }
                            }
                        } else if (queue.loaded)() && up_now.is_some() {
                            p { class: "px-1.5 py-3 text-sm text-text-muted", {t.t("tonight.nobodyNext")} }
                        }
                        div { class: "mt-auto pt-2", QueueAddSong {} }
                    }
                }
            }

            if shown_error.is_some() {
                div { class: "mt-4 rounded-[12px] bg-surface p-3", ErrorMessage { error: shown_error } }
            }

            section { class: "mt-8", "aria-labelledby": "pick-a-song",
                div { class: "mb-4 flex items-baseline justify-between gap-4",
                    h2 { id: "pick-a-song", class: "text-2xl font-extrabold tracking-tight", {t.t("tonight.pickASong")} }
                    if !list.is_empty() {
                        button {
                            r#type: "button",
                            class: "inline-flex items-center gap-1.5 text-sm font-bold text-text-muted transition hover:text-text",
                            onclick: move |_| screen.set(Screen::Library(String::new())),
                            {t.plural("tonight.seeAll", list.len() as i64, &[])}
                            Icon { name: IconName::ArrowRight, class: "size-4" }
                        }
                    } else if first_run {
                        span { class: "text-sm text-text-muted", {t.t("tonight.slotsHint")} }
                    }
                }
                if first_run {
                    div { class: "grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-6", "aria-hidden": "true",
                        for slot in 1..=6 {
                            span {
                                key: "{slot}",
                                class: if slot > 4 { "hidden aspect-square rounded-[16px] border-[1.5px] border-dashed border-border-light/60 lg:block" } else { "aspect-square rounded-[16px] border-[1.5px] border-dashed border-border-light/60" },
                            }
                        }
                    }
                } else {
                    div { class: "grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-6",
                        for track in shelf(&list) {
                            TrackCard {
                                key: "{track.track.id}",
                                track: track.clone(),
                                onedit: move |id| actions.edit(id),
                                ondelete: move |track| actions.ask_delete(track),
                                onretry: retry.clone(),
                                onretried: move |_| tick += 1,
                            }
                        }
                    }
                }
            }

            ConfirmDialog {
                open: confirming_clear(),
                title: t.t("queue.clearTitle"),
                message: t.plural("queue.clearMessage", count as i64, &[]),
                confirm_label: t.t("queue.clear"),
                busy: clearing(),
                onconfirm: clear,
                oncancel: move |_| confirming_clear.set(false),
            }
            CardDialogs { actions, tracks: list.clone(), onchanged: move |_| tick += 1 }
        }
    }
}

/// What a row asks of the Queue.
#[derive(Clone, Debug)]
enum Change {
    Remove,
    PlayNext,
    Rename(String),
    Move(i64),
}

/// Who is up now, in huge type over the blurred cover, with Start singing and Skip.
#[component]
fn Stage(
    entry: QueueEntryWithTrack,
    busy: bool,
    onsing: EventHandler<QueueEntryWithTrack>,
    onskip: EventHandler<String>,
) -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let mut screen = use_screen();
    let headline = entry.singer_name.clone().unwrap_or_else(|| entry.track.title.clone());
    let artist = match (&entry.track.artist, &entry.singer_name) {
        (Some(artist), _) => artist.clone(),
        (None, Some(_)) => String::new(),
        (None, None) => t.t("common.unknownArtist"),
    };
    let track = entry.track_id.clone();
    rsx! {
        p { class: "flex items-center gap-2.5 text-sm font-extrabold text-accent-text",
            SingerAvatar { name: entry.singer_name.clone(), size: 28 }
            {t.t("tonight.upNow")}
        }
        h2 { class: "mt-6 break-words text-6xl font-black leading-[0.95] tracking-[-0.045em] sm:text-8xl lg:mt-auto", title: "{headline}", "{headline}" }
        div { class: "mt-4 flex min-w-0 items-center gap-3",
            img {
                src: backend.cover_url_of(&entry.track.id, entry.track.updated_at),
                alt: "",
                class: "size-11 shrink-0 rounded-[8px] bg-surface-mid object-cover",
                width: "44",
                height: "44",
            }
            p { class: "min-w-0 text-base text-text-muted sm:text-lg",
                if entry.singer_name.is_some() {
                    button {
                        r#type: "button",
                        class: "font-bold text-text hover:underline",
                        onclick: move |_| screen.set(Screen::Track(track.clone())),
                        "{entry.track.title}"
                    }
                    if entry.track.artist.is_some() { " · " }
                }
                span { "{artist}" }
            }
        }
        if entry.track.separation_state == SeparationState::Separating {
            p { class: "mt-3 flex items-center gap-1.5 text-sm font-bold text-text-muted",
                Icon { name: IconName::LoaderCircle, class: "size-4 animate-spin text-accent-text" }
                {t.with("queueRow.separating", &[("progress", Param::from(entry.track.separation_progress.unwrap_or(0.0).round() as i64))])}
            }
        }
        div { class: "mt-7 flex flex-wrap gap-3",
            button {
                r#type: "button",
                class: "inline-flex h-14 items-center gap-2.5 rounded-pill bg-accent px-7 text-base font-extrabold text-accent-ink shadow-glow transition hover:brightness-110 disabled:opacity-60",
                disabled: busy,
                onclick: { let entry = entry.clone(); move |_| onsing.call(entry.clone()) },
                Icon { name: IconName::MicVocal, class: "size-5" }
                {t.t("tonight.startSinging")}
            }
            button {
                r#type: "button",
                class: "inline-flex h-14 items-center gap-2 rounded-pill bg-card/80 px-6 text-base font-bold text-text backdrop-blur transition hover:bg-card-alt disabled:opacity-60",
                disabled: busy,
                "aria-label": t.with("tonight.skipLabel", &[("name", Param::from(headline.as_str()))]),
                onclick: { let id = entry.id.clone(); move |_| onskip.call(id.clone()) },
                Icon { name: IconName::SkipForward, class: "size-4" }
                {t.t("tonight.skip")}
            }
        }
    }
}

/// One Queue Entry in Next up: who is singing, what, and the ways to change
/// it. The handle is how an entry moves: dragged with a finger or a mouse,
/// or focused and moved with the arrow keys, so reordering is never mouse-only.
#[component]
fn QueueRow(
    entry: QueueEntryWithTrack,
    /// Its place in the whole Queue, counted from 0: who is up now is 0.
    index: usize,
    count: usize,
    busy: bool,
    dragging: bool,
    focus_handle: Signal<Option<String>>,
    onmounted: EventHandler<Rc<MountedData>>,
    onremove: EventHandler<String>,
    onplaynext: EventHandler<String>,
    onrename: EventHandler<(String, String)>,
    onmove: EventHandler<(String, usize)>,
    ondragstart: EventHandler<String>,
    onsing: EventHandler<QueueEntryWithTrack>,
) -> Element {
    let t = use_t();
    let mut editing = use_signal(|| false);
    let mut draft = use_signal(String::new);
    let mut handle = use_signal(|| None::<Rc<MountedData>>);
    let id = entry.id.clone();

    // Moved with the keys, the row is drawn anew in its place; the focus follows it there.
    use_effect({
        let id = id.clone();
        move || {
            if focus_handle().as_deref() == Some(id.as_str())
                && let Some(handle) = handle()
            {
                focus_handle.set(None);
                spawn(async move {
                    let _ = handle.set_focus(true).await;
                });
            }
        }
    });

    let title = Param::from(entry.track.title.as_str());
    let entry_name = match &entry.singer_name {
        Some(name) => t.with("queueRow.entryFor", &[("title", title.clone()), ("name", Param::from(name.as_str()))]),
        None => entry.track.title.clone(),
    };
    let named = |key: &str| t.with(key, &[("entry", Param::from(entry_name.as_str()))]);
    let current_name = entry.singer_name.clone().unwrap_or_default();
    let mut finish = {
        let (id, current_name) = (id.clone(), current_name.clone());
        move |save: bool| {
            if !editing() {
                return;
            }
            editing.set(false);
            if save && draft().trim() != current_name {
                onrename.call((id.clone(), draft()));
            }
        }
    };
    let row = if dragging { "relative z-10 bg-card shadow-[var(--shadow-heavy)]" } else { "hover:bg-card/70" };
    let action = "flex size-9 items-center justify-center rounded-full text-text-muted transition hover:bg-card disabled:opacity-60";

    rsx! {
        li {
            class: "group flex items-center gap-2 rounded-[14px] p-1.5 transition sm:gap-3 {row}",
            onmounted: move |event| onmounted.call(event.data()),
            button {
                r#type: "button",
                class: "flex size-9 shrink-0 cursor-grab touch-none items-center justify-center rounded-full text-text-muted transition hover:bg-card hover:text-text active:cursor-grabbing",
                "aria-label": t.with("queueRow.move", &[
                    ("entry", Param::from(entry_name.as_str())),
                    ("position", Param::from(index as i64 + 1)),
                    ("count", Param::from(count as i64)),
                ]),
                onmounted: move |event| handle.set(Some(event.data())),
                onpointerdown: {
                    let id = id.clone();
                    move |event: PointerEvent| {
                        let mouse = event.pointer_type() == "mouse";
                        if mouse && event.trigger_button() != Some(dioxus::html::input_data::MouseButton::Primary) {
                            return;
                        }
                        event.prevent_default();
                        ondragstart.call(id.clone());
                    }
                },
                onkeydown: {
                    let id = id.clone();
                    move |event: KeyboardEvent| match event.key() {
                        Key::ArrowUp if index > 0 => {
                            event.prevent_default();
                            onmove.call((id.clone(), index - 1));
                        }
                        Key::ArrowDown if index + 1 < count => {
                            event.prevent_default();
                            onmove.call((id.clone(), index + 1));
                        }
                        _ => {}
                    }
                },
                Icon { name: IconName::GripVertical, class: "size-4" }
            }
            SingerAvatar { name: entry.singer_name.clone(), size: 40 }
            div { class: "min-w-0 flex-1",
                if editing() {
                    input {
                        r#type: "text",
                        maxlength: "80",
                        autocomplete: "off",
                        placeholder: t.t("queueRow.whoPlaceholder"),
                        class: "w-full max-w-48 appearance-none rounded-pill bg-ground px-3 py-1 text-sm text-text shadow-[var(--shadow-inset-border)] outline-none focus:shadow-[var(--shadow-inset-border),0_0_0_2px_var(--color-text)]",
                        "aria-label": t.with("queueRow.whoLabel", &[("title", title.clone())]),
                        value: "{draft}",
                        onmounted: move |event| async move { let _ = event.set_focus(true).await; },
                        oninput: move |event| draft.set(event.value()),
                        onkeydown: {
                            let mut finish = finish.clone();
                            move |event: KeyboardEvent| match event.key() {
                                Key::Enter => { event.prevent_default(); finish(true) }
                                Key::Escape => { event.prevent_default(); finish(false) }
                                _ => {}
                            }
                        },
                        onblur: move |_| finish(true),
                    }
                } else {
                    button {
                        r#type: "button",
                        class: if entry.singer_name.is_some() { "group/name -ml-1 inline-flex max-w-full items-center gap-1.5 rounded-pill px-1 text-base font-bold text-text transition hover:text-text" } else { "group/name -ml-1 inline-flex max-w-full items-center gap-1.5 rounded-pill px-1 text-base text-text-muted transition hover:text-text" },
                        "aria-label": match &entry.singer_name {
                            Some(name) => t.with("queueRow.rename", &[("name", Param::from(name.as_str()))]),
                            None => t.with("queueRow.addWho", &[("title", title.clone())]),
                        },
                        onclick: move |_| {
                            draft.set(current_name.clone());
                            editing.set(true);
                        },
                        span { class: "truncate",
                            {entry.singer_name.clone().unwrap_or_else(|| t.t("queueRow.addName"))}
                        }
                        Icon { name: IconName::Pencil, class: "size-3 shrink-0 opacity-0 transition group-hover/name:opacity-100 group-focus-visible/name:opacity-100" }
                    }
                }
                p { class: "truncate text-sm text-text-muted", title: "{entry.track.title}", "{entry.track.title}" }
                // Queued before its Stems exist: honest about it, without blocking anyone.
                if entry.track.separation_state == SeparationState::Separating {
                    p { class: "flex items-center gap-1.5 text-xs font-bold text-text-muted",
                        Icon { name: IconName::LoaderCircle, class: "size-3 shrink-0 animate-spin text-accent-text" }
                        {t.with("queueRow.separating", &[("progress", Param::from(entry.track.separation_progress.unwrap_or(0.0).round() as i64))])}
                    }
                } else if entry.track.separation_state == SeparationState::Failed {
                    p { class: "flex items-center gap-1.5 text-xs font-bold text-negative",
                        Icon { name: IconName::CircleX, class: "size-3 shrink-0" }
                        {t.t("queueRow.separationFailed")}
                    }
                }
            }
            // Out of the way until the row is pointed at, on a screen with a pointer.
            div { class: "flex shrink-0 items-center transition sm:opacity-0 sm:focus-within:opacity-100 sm:group-hover:opacity-100",
                button {
                    r#type: "button",
                    class: "{action} hover:text-text",
                    disabled: busy,
                    "aria-label": named("queueRow.sing"),
                    title: t.t("common.sing"),
                    onclick: { let entry = entry.clone(); move |_| onsing.call(entry.clone()) },
                    Icon { name: IconName::MicVocal, class: "size-4" }
                }
                if index > 0 {
                    button {
                        r#type: "button",
                        class: "{action} hover:text-text",
                        disabled: busy,
                        "aria-label": named("queueRow.playNext"),
                        title: t.t("queueRow.playNextShort"),
                        onclick: { let id = id.clone(); move |_| onplaynext.call(id.clone()) },
                        Icon { name: IconName::ChevronsUp, class: "size-4" }
                    }
                }
                button {
                    r#type: "button",
                    class: "{action} hover:text-negative",
                    disabled: busy,
                    "aria-label": named("queueRow.remove"),
                    title: t.t("queueRow.removeShort"),
                    onclick: { let id = id.clone(); move |_| onremove.call(id.clone()) },
                    Icon { name: IconName::Trash2, class: "size-4" }
                }
            }
        }
    }
}

/// Add a song, under Next up, so the one screen a guest is handed is enough
/// on its own: a search over the Library, the Library's own, and picking a
/// result asks "Who's singing?" as every other way in does. Importing is the
/// Library's job: a song that isn't there is out of reach here, and the
/// empty result says so.
#[component]
fn QueueAddSong() -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let add_to_queue = use_add_to_queue();
    let mut screen = use_screen();
    let mut open = use_signal(|| false);
    let mut query = use_signal(String::new);
    let results = use_resource(move || {
        let (backend, query, open) = (backend.clone(), query(), open());
        async move {
            if !open {
                return Ok(Vec::new());
            }
            backend.tracks(query.trim().to_owned()).await
        }
    });

    if !open() {
        return rsx! {
            button {
                r#type: "button",
                class: "inline-flex h-11 w-full items-center justify-center gap-2 rounded-pill border border-border-light px-5 text-sm font-bold text-text transition hover:border-text",
                onclick: move |_| { query.set(String::new()); open.set(true); },
                Icon { name: IconName::Plus, class: "size-4" }
                {t.t("queueAdd.open")}
            }
        };
    }
    let searching = results.read().is_none();
    // A Track still importing cannot be sung, so it is not offered.
    let found: Vec<TrackWithJob> = match &*results.read() {
        Some(Ok(list)) => list.iter().filter(|track| track.track.import_state == ImportState::Ready).cloned().collect(),
        _ => Vec::new(),
    };
    let (before, after) = split_around(&t.t("queueAdd.noMatches"), "library");
    rsx! {
        section { class: "rounded-[16px] bg-card p-3 shadow-[var(--shadow-heavy)]", "aria-label": t.t("queueAdd.label"),
            div { class: "flex items-center gap-2",
                div { class: "relative min-w-0 flex-1",
                    Icon { name: IconName::Search, class: "pointer-events-none absolute left-4 top-1/2 size-4 -translate-y-1/2 text-text-muted" }
                    input {
                        r#type: "search",
                        autocomplete: "off",
                        enterkeyhint: "search",
                        placeholder: t.t("queueAdd.search"),
                        "aria-label": t.t("queueAdd.searchLabel"),
                        class: "w-full appearance-none rounded-pill bg-ground py-3 pl-11 pr-4 text-base text-text shadow-[var(--shadow-inset-border)] outline-none placeholder:text-text-muted focus:shadow-[var(--shadow-inset-border),0_0_0_2px_var(--color-text)]",
                        value: "{query}",
                        onmounted: move |event| async move { let _ = event.set_focus(true).await; },
                        oninput: move |event| query.set(event.value()),
                        onkeydown: move |event| if event.key() == Key::Escape { open.set(false) },
                    }
                }
                button {
                    r#type: "button",
                    class: "flex size-11 shrink-0 items-center justify-center rounded-full text-text-muted transition hover:bg-surface-mid hover:text-text",
                    "aria-label": t.t("queueAdd.close"),
                    onclick: move |_| open.set(false),
                    Icon { name: IconName::X, class: "size-4" }
                }
            }
            if !searching && found.is_empty() {
                p { class: "px-2 pb-1 pt-4 text-sm text-text-muted", role: "status",
                    "{before}"
                    button {
                        r#type: "button",
                        class: "font-bold text-text underline",
                        onclick: move |_| screen.set(Screen::Library(String::new())),
                        {t.t("queueAdd.library")}
                    }
                    "{after}"
                }
            } else {
                ul { class: "mt-2 flex max-h-72 flex-col overflow-y-auto", "aria-label": t.t("queueAdd.results"),
                    for track in found {
                        li { key: "{track.track.id}",
                            AddSongResult { track: track.clone(), onpick: move |(id, title)| add_to_queue.ask(id, title) }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn AddSongResult(track: TrackWithJob, onpick: EventHandler<(TrackId, String)>) -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let artist = track.track.artist.clone().unwrap_or_else(|| t.t("common.unknownArtist"));
    rsx! {
        button {
            r#type: "button",
            class: "flex w-full items-center gap-3 rounded-[10px] p-2 text-left transition hover:bg-card-alt focus-visible:bg-card-alt focus-visible:outline-none",
            "aria-label": t.with("queueAdd.add", &[("title", Param::from(track.track.title.as_str()))]),
            onclick: { let (id, title) = (track.track.id.clone(), track.track.title.clone()); move |_| onpick.call((id.clone(), title.clone())) },
            img {
                src: backend.cover_url(&track.track),
                alt: "",
                class: "size-10 shrink-0 rounded-[4px] bg-surface-mid object-cover",
                loading: "lazy",
                width: "40",
                height: "40",
            }
            span { class: "min-w-0 flex-1",
                span { class: "block truncate text-sm font-bold", "{track.track.title}" }
                span { class: "block truncate text-xs text-text-muted", "{artist}" }
            }
            Icon { name: IconName::ListPlus, class: "size-4 shrink-0 text-text-muted" }
        }
    }
}

/// Before the first song: bring one in, and what happens after.
#[component]
fn FirstRun() -> Element {
    let t = use_t();
    let importer = use_importer();
    let formats = upload_formats(&t);
    let steps = [
        (IconName::Download, "import"),
        (IconName::Layers, "separate"),
        (IconName::Type, "lyrics"),
        (IconName::MicVocal, "sing"),
    ];
    rsx! {
        section { class: "relative grid grid-cols-1 overflow-hidden rounded-[22px] bg-surface lg:min-h-[400px] lg:grid-cols-[minmax(0,1fr)_380px]",
            div { class: "stage-backdrop", "aria-hidden": "true" }
            div { class: "relative flex flex-col justify-center p-6 sm:p-10",
                h2 { class: "text-4xl font-black leading-none tracking-[-0.045em] sm:text-6xl", {t.t("tonight.firstTitle")} }
                p { class: "mb-[26px] mt-3.5 max-w-[52ch] text-base text-text-muted sm:text-[17px]", {t.t("tonight.firstBody")} }
                div { class: "flex max-w-2xl flex-col gap-3",
                    LinkForm { ondone: move |_| {} }
                    div { class: "flex flex-wrap items-center gap-x-3 gap-y-2",
                        ChooseFiles {
                            class: "inline-flex h-11 items-center gap-2 rounded-pill border border-border-light px-5 text-sm font-bold text-text transition hover:border-text disabled:opacity-60",
                            icon_class: "size-4",
                        }
                        p { class: "min-w-0 text-sm text-text-muted",
                            {t.with("importForm.formats", &[("formats", Param::from(formats.as_str()))])}
                        }
                    }
                    ErrorMessage { error: (importer.error)() }
                }
            }
            aside { class: "relative flex flex-col justify-center gap-[18px] bg-ground/45 p-6 backdrop-blur-[10px] sm:p-7",
                h3 { class: "text-sm font-extrabold text-text-muted", {t.t("tonight.howTitle")} }
                ol { class: "flex flex-col gap-5",
                    for (icon, step) in steps {
                        li { key: "{step}", class: "flex items-center gap-4",
                            span { class: "flex size-11 shrink-0 items-center justify-center rounded-full bg-card text-accent-text",
                                Icon { name: icon, class: "size-5" }
                            }
                            span { class: "min-w-0",
                                span { class: "block font-bold", {t.t(&format!("tonight.steps.{step}.title"))} }
                                span { class: "block text-sm text-text-muted", {t.t(&format!("tonight.steps.{step}.body"))} }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_place_a_pointer_is_over() {
        let slots = [(0.0, 40.0), (42.0, 82.0), (84.0, 124.0)];
        assert_eq!(slot_at(&slots, 10.0), Some(0));
        assert_eq!(slot_at(&slots, 82.0), Some(1));
        assert_eq!(slot_at(&slots, 100.0), Some(2));
        assert_eq!(slot_at(&slots, 83.0), None);
        assert_eq!(slot_at(&slots, 200.0), None);
    }
}
