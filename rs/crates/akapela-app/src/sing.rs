//! The Sing screen: play the Backing Track, change pitch and tempo live,
//! record a Take, and see the Takes already sung.

use std::time::Duration;

use akapela_audio::{Engine, Status};
use akapela_core::{Adjustments, Backend, NewTake, TEMPO_PERCENT_MAX, TEMPO_PERCENT_MIN, TrackId};
use dioxus::prelude::*;

use crate::{AppBackend, Screen, clock};

#[component]
pub fn SingScreen(id: TrackId) -> Element {
    let backend = use_context::<AppBackend>();
    let engine = use_context::<Engine>();
    let mut screen = use_context::<Signal<Screen>>();
    let mut status = use_signal(Status::default);
    let mut adjustments = use_signal(Adjustments::default);
    let mut message = use_signal(String::new);
    let mut saving = use_signal(|| false);
    let mut takes_refresh = use_signal(|| 0u32);

    // Load the Track, hand its Backing Track to the engine, and restore the
    // Adjustments last used on it.
    let track = use_resource({
        let (backend, engine, id) = (backend.clone(), engine.clone(), id.clone());
        move || {
            let (backend, engine, id) = (backend.clone(), engine.clone(), id.clone());
            async move {
                let track = backend.track(id.clone()).await?;
                let backing = backend.backing(id).await?;
                adjustments.set(track.adjustments);
                engine.load(backing, track.adjustments.stretch());
                Ok::<_, akapela_core::Error>(track)
            }
        }
    });

    let takes = use_resource({
        let (backend, id) = (backend.clone(), id.clone());
        move || {
            takes_refresh();
            let (backend, id) = (backend.clone(), id.clone());
            async move { backend.takes(id).await }
        }
    });

    // Poll the engine for the playhead and the meter.
    use_future({
        let engine = engine.clone();
        move || {
            let engine = engine.clone();
            async move {
                loop {
                    status.set(engine.status());
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
        }
    });

    // Leaving the screen stops the music; a Take still recording is dropped.
    use_drop({
        let engine = engine.clone();
        move || {
            std::thread::spawn(move || {
                if engine.status().recording {
                    let _ = engine.stop_recording();
                }
                engine.stop();
            });
        }
    });

    let adjust = {
        let (backend, engine, id) = (backend.clone(), engine.clone(), id.clone());
        move || {
            let chosen = adjustments();
            engine.adjust(chosen.stretch());
            let (backend, id) = (backend.clone(), id.clone());
            spawn(async move {
                if let Err(e) = backend.set_adjustments(id, chosen).await {
                    message.set(format!("Could not remember the Adjustments: {e}"));
                }
            });
        }
    };

    let record = {
        let engine = engine.clone();
        move |_| {
            message.set(String::new());
            if !status.peek().playing {
                engine.play();
            }
            engine.record();
        }
    };

    let stop_recording = {
        let (backend, engine, id) = (backend.clone(), engine.clone(), id.clone());
        move |_| {
            let (backend, engine, id) = (backend.clone(), engine.clone(), id.clone());
            let (sung, backing_source, stem_levels) = match &*track.peek() {
                Some(Ok(track)) => (adjustments(), track.backing_source, track.stem_levels),
                _ => (adjustments(), Default::default(), Default::default()),
            };
            saving.set(true);
            spawn(async move {
                // Collecting the last buffered samples blocks for a moment.
                let take = tokio::task::spawn_blocking(move || {
                    let take = engine.stop_recording();
                    engine.stop();
                    take
                })
                .await
                .ok()
                .flatten();
                match take {
                    Some(take) => {
                        let new = NewTake {
                            audio: take.audio,
                            start_position_seconds: take.backing_offset_seconds,
                            adjustments: sung,
                            backing_source,
                            stem_levels,
                        };
                        match backend.save_take(id, new).await {
                            Ok(saved) => message.set(format!("Saved a {} Take", clock(saved.duration_ms))),
                            Err(e) => message.set(format!("Could not save the Take: {e}")),
                        }
                    }
                    None => message.set("No Take was captured".into()),
                }
                saving.set(false);
                takes_refresh += 1;
            });
        }
    };

    let s = status.read().clone();
    let progress = if s.duration_seconds > 0.0 { s.position_seconds / s.duration_seconds * 100.0 } else { 0.0 };
    let level = (s.input_peak.sqrt() * 100.0).min(100.0);
    let ready = matches!(&*track.read(), Some(Ok(_))) && s.duration_seconds > 0.0;
    let pitch = adjustments().pitch_semitones;
    let tempo = adjustments().tempo_percent;
    let pitch_fill = (pitch + 12) as f64 / 24.0 * 100.0;
    let tempo_fill = (tempo as i64 - TEMPO_PERCENT_MIN) as f64 / (TEMPO_PERCENT_MAX - TEMPO_PERCENT_MIN) as f64 * 100.0;

    rsx! {
        main { class: "page sing",
            header { class: "bar",
                button { class: "secondary", onclick: move |_| screen.set(Screen::Library), "← Library" }
            }
            match &*track.read() {
                None => rsx! { p { class: "muted", "Loading…" } },
                Some(Err(e)) => rsx! { p { class: "error", "Could not open this Track: {e}" } },
                Some(Ok(track)) => rsx! {
                    p { class: "eyebrow", "Sing" }
                    h1 { class: "title", "{track.title}" }
                },
            }
            if let Some(error) = &s.error { p { class: "error", "Audio: {error}" } }

            section { class: "panel",
                div { class: "progress", div { style: "width: {progress}%" } }
                div { class: "row spread",
                    span { class: "muted", "{clock((s.position_seconds * 1000.0) as i64)}" }
                    span { class: "muted", "{clock((s.duration_seconds * 1000.0) as i64)}" }
                }
                div { class: "transport",
                    if s.playing {
                        button { class: "round", disabled: s.recording, onclick: { let e = engine.clone(); move |_| e.stop() }, "Stop" }
                    } else {
                        button { class: "round", disabled: !ready, onclick: { let e = engine.clone(); move |_| e.play() }, "Play" }
                    }
                    if s.recording {
                        button { class: "rec recording", style: "--level: {level}%", disabled: saving(), onclick: stop_recording,
                            "Stop {s.recorded_seconds:.0}s"
                        }
                    } else {
                        button { class: "rec", style: "--level: {level}%", disabled: !ready || saving(), onclick: record,
                            if saving() { "Saving…" } else { "Record" }
                        }
                    }
                }
            }

            section { class: "panel",
                h2 { "Adjustments" }
                label { r#for: "pitch", "Pitch {pitch:+} st" }
                input { id: "pitch", r#type: "range", min: "-12", max: "12", step: "1", value: "{pitch}",
                    style: "--range-fill: {pitch_fill}%",
                    oninput: { let adjust = adjust.clone(); move |e: FormEvent| {
                        adjustments.write().pitch_semitones = e.value().parse().unwrap_or(0); adjust();
                    }}
                }
                label { r#for: "tempo", "Tempo {tempo}%" }
                input { id: "tempo", r#type: "range", min: "{TEMPO_PERCENT_MIN}", max: "{TEMPO_PERCENT_MAX}", step: "1", value: "{tempo}",
                    style: "--range-fill: {tempo_fill}%",
                    oninput: { let adjust = adjust.clone(); move |e: FormEvent| {
                        adjustments.write().tempo_percent = e.value().parse().unwrap_or(100); adjust();
                    }}
                }
            }

            if !message().is_empty() { p { class: "muted", "{message}" } }

            section { class: "panel",
                h2 { "Takes" }
                match &*takes.read() {
                    None => rsx! { p { class: "muted", "Loading…" } },
                    Some(Err(e)) => rsx! { p { class: "error", "Could not read the Takes: {e}" } },
                    Some(Ok(list)) if list.is_empty() => rsx! { p { class: "muted", "No Takes yet. Press Record and sing." } },
                    Some(Ok(list)) => rsx! {
                        ol { class: "takes",
                            for (n, take) in list.iter().enumerate() {
                                li { key: "{take.id}",
                                    span { class: "take-name", "Take {list.len() - n}" }
                                    span { class: "muted",
                                        "{clock(take.duration_ms)} from {clock(take.start_position_ms)} · "
                                        "{take.adjustments.pitch_semitones:+} st · {take.adjustments.tempo_percent}%"
                                    }
                                }
                            }
                        }
                    },
                }
            }
            p { class: "muted small", "{s.output_device} · {s.output_rate} Hz → {s.input_device} · {s.input_rate} Hz · underruns {s.underruns}" }
        }
    }
}
