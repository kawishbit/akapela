//! Spike: the Sing screen's core loop in Dioxus over the native engine. Load a
//! Backing Track, play it, change pitch and tempo live, record a Take, save it.

use std::time::Duration;

use akapela_audio::{Engine, Status};
use akapela_dsp::{Adjustments, wav};
use dioxus::prelude::*;

fn main() {
    dioxus::launch(App);
}

/// Android asks for the microphone at runtime, and the engine opens the
/// microphone when it starts, so it starts only once that is allowed.
#[component]
fn App() -> Element {
    #[cfg(target_os = "android")]
    {
        let mut allowed = use_signal(|| akapela_audio::android::microphone_allowed().unwrap_or(false));
        use_future(move || async move {
            while !allowed() {
                tokio::time::sleep(Duration::from_millis(300)).await;
                allowed.set(akapela_audio::android::microphone_allowed().unwrap_or(false));
            }
        });
        if !allowed() {
            return rsx! {
                style { {CSS} }
                main {
                    h1 { "Akapela spike" }
                    p { "Akapela records your voice, so it needs the microphone." }
                    button { onclick: move |_| { let _ = akapela_audio::android::request_microphone(); }, "Allow microphone" }
                }
            };
        }
    }
    rsx! { Sing {} }
}

/// A Backing Track with no file: a chord progression with a beat, so pitch
/// and tempo changes are easy to hear on a device with no tracks on it.
fn test_backing() -> akapela_dsp::Audio {
    let rate = 48_000u32;
    let seconds = 32.0f32;
    let chords: [[f32; 3]; 4] = [[261.6, 329.6, 392.0], [220.0, 261.6, 329.6], [174.6, 220.0, 261.6], [196.0, 246.9, 293.7]];
    let frames = (seconds * rate as f32) as usize;
    let mut samples = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let t = i as f32 / rate as f32;
        let chord = chords[(t / 2.0) as usize % 4];
        let beat = t % 0.5;
        let click = if beat < 0.03 { (1.0 - beat / 0.03) * (t * 1000.0 * std::f32::consts::TAU).sin() * 0.3 } else { 0.0 };
        let tone: f32 = chord.iter().map(|f| (t * f * std::f32::consts::TAU).sin()).sum::<f32>() * 0.12;
        let s = tone + click;
        samples.extend_from_slice(&[s, s]);
    }
    akapela_dsp::Audio { samples, sample_rate: rate, channels: 2 }
}

/// Where a Take is saved: the temp directory, except on Android, where an app
/// can only write to its own files directory.
fn take_dir() -> std::path::PathBuf {
    #[cfg(target_os = "android")]
    if let Ok(dir) = akapela_audio::android::files_dir() {
        return dir;
    }
    std::env::temp_dir()
}

/// The WAV path given on the command line. Android loads the app as a library
/// with no process arguments, and reading them there segfaults.
fn initial_path() -> String {
    if cfg!(target_os = "android") {
        return String::new();
    }
    std::env::args().nth(1).unwrap_or_default()
}

#[component]
fn Sing() -> Element {
    let engine = use_hook(Engine::start);
    let mut status = use_signal(Status::default);
    let mut path = use_signal(initial_path);
    let mut semitones = use_signal(|| 0.0f64);
    let mut tempo = use_signal(|| 1.0f64);
    let mut message = use_signal(String::new);

    // Poll the engine for the playhead and the meter.
    let poll = engine.clone();
    use_future(move || {
        let engine = poll.clone();
        async move {
            loop {
                status.set(engine.status());
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    });

    let adjust = {
        let engine = engine.clone();
        move || engine.adjust(Adjustments { semitones: semitones(), tempo: tempo() })
    };
    let s = status.read().clone();
    let progress = if s.duration_seconds > 0.0 { s.position_seconds / s.duration_seconds * 100.0 } else { 0.0 };

    rsx! {
        style { {CSS} }
        main {
            h1 { "Akapela spike" }
            p { class: "devices",
                "Out: {s.output_device} · {s.output_rate} Hz" br {}
                "In: {s.input_device} · {s.input_rate} Hz"
            }
            if let Some(error) = &s.error { p { class: "error", "{error}" } }

            section {
                label { "Backing Track (WAV)" }
                div { class: "row",
                    input { value: "{path}", oninput: move |e| path.set(e.value()) }
                    button {
                        onclick: {
                            let engine = engine.clone();
                            move |_| match wav::read(path()) {
                                Ok(audio) => {
                                    message.set(format!("Loaded {:.1}s at {} Hz", audio.seconds(), audio.sample_rate));
                                    engine.load(audio, Adjustments { semitones: semitones(), tempo: tempo() });
                                }
                                Err(e) => message.set(format!("Could not read: {e}")),
                            }
                        },
                        "Load"
                    }
                }
                button {
                    onclick: {
                        let engine = engine.clone();
                        move |_| {
                            let audio = test_backing();
                            message.set(format!("Test backing: {:.0}s chords and a beat", audio.seconds()));
                            engine.load(audio, Adjustments { semitones: semitones(), tempo: tempo() });
                        }
                    },
                    "Use test backing"
                }
            }

            section {
                div { class: "row",
                    if s.playing {
                        button { onclick: { let e = engine.clone(); move |_| e.stop() }, "Stop" }
                    } else {
                        button { disabled: s.duration_seconds == 0.0, onclick: { let e = engine.clone(); move |_| e.play() }, "Play" }
                    }
                    span { "{s.position_seconds:.1}s / {s.duration_seconds:.1}s" }
                }
                div { class: "bar", div { style: "width: {progress}%" } }
            }

            section {
                label { "Pitch: {semitones():+.0} st" }
                input { r#type: "range", min: "-6", max: "6", step: "1", value: "{semitones}",
                    oninput: { let adjust = adjust.clone(); move |e: FormEvent| {
                        semitones.set(e.value().parse().unwrap_or(0.0)); adjust();
                    }}
                }
                label { "Tempo: {tempo():.2}×" }
                input { r#type: "range", min: "0.75", max: "1.25", step: "0.05", value: "{tempo}",
                    oninput: { let adjust = adjust.clone(); move |e: FormEvent| {
                        tempo.set(e.value().parse().unwrap_or(1.0)); adjust();
                    }}
                }
            }

            section {
                label { "Microphone" }
                div { class: "meter", div { style: "width: {(s.input_peak.sqrt() * 100.0).min(100.0)}%" } }
                div { class: "row",
                    if s.recording {
                        button { class: "rec",
                            onclick: {
                                let engine = engine.clone();
                                move |_| match engine.stop_recording() {
                                    Some(take) => {
                                        let out = take_dir().join("akapela-spike-take.wav");
                                        match wav::write(&out, &take.audio) {
                                            Ok(()) => message.set(format!(
                                                "Take: {:.1}s from backing {:.2}s → {}",
                                                take.audio.seconds(), take.backing_offset_seconds, out.display()
                                            )),
                                            Err(e) => message.set(format!("Could not save: {e}")),
                                        }
                                    }
                                    None => message.set("No Take captured".into()),
                                }
                            },
                            "Stop recording ({s.recorded_seconds:.1}s)"
                        }
                    } else {
                        button { onclick: { let e = engine.clone(); move |_| e.record() }, "Record Take" }
                    }
                }
            }

            p { class: "message", "{message}" }
            p { class: "devices", "Underruns: {s.underruns}" }
        }
    }
}

const CSS: &str = r#"
:root { color-scheme: light dark; --bg:#fafaf9; --fg:#1c1917; --muted:#78716c; --accent:#e11d48; --track:#e7e5e4; }
@media (prefers-color-scheme: dark) { :root { --bg:#1c1917; --fg:#fafaf9; --muted:#a8a29e; --track:#44403c; } }
body { margin:0; background:var(--bg); color:var(--fg); font:15px/1.5 system-ui, sans-serif; }
main { max-width:560px; margin:0 auto; padding:24px 16px; }
h1 { font-size:22px; margin:0 0 8px; }
section { margin:20px 0; display:grid; gap:8px; }
label { font-weight:600; }
.row { display:flex; gap:8px; align-items:center; }
.row input { flex:1; min-width:0; }
input[type=text], input:not([type]) { padding:8px; border-radius:6px; border:1px solid var(--track); background:transparent; color:inherit; }
button { padding:8px 14px; border-radius:6px; border:0; background:var(--fg); color:var(--bg); font-weight:600; cursor:pointer; }
button:disabled { opacity:.4; cursor:default; }
button.rec { background:var(--accent); color:white; }
.bar, .meter { height:8px; background:var(--track); border-radius:4px; overflow:hidden; }
.bar div { height:100%; background:var(--fg); }
.meter div { height:100%; background:var(--accent); transition:width 50ms; }
.devices, .message { color:var(--muted); font-size:13px; }
.error { color:var(--accent); }
"#;
