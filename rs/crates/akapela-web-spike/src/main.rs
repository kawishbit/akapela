//! Spike: the Sing screen's core loop in the browser, all Rust. The page
//! fetches the Backing Track, plays it through the stretch in a Rust
//! AudioWorklet, records the microphone, and uploads the Take.

#[cfg(target_arch = "wasm32")]
fn main() {
    // Spike: also print panics onto the page, so they are visible without devtools.
    std::panic::set_hook(Box::new(|info| {
        console_error_panic_hook::hook(info);
        if let Some(body) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.body()) {
            let _ = body.insert_adjacent_text("afterbegin", &format!("PANIC: {info}"));
        }
    }));
    dioxus::launch(app::App);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    eprintln!("akapela-web-spike runs in the browser: build it with rs/spike/build-web.sh");
}

#[cfg(target_arch = "wasm32")]
mod app {
    use akapela_audio::{Status, WebEngine};
    use akapela_dsp::{Adjustments, wav};
    use dioxus::prelude::*;
    use wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::JsFuture;

    async fn fetch_bytes(url: &str) -> Result<Vec<u8>, String> {
        let window = web_sys::window().ok_or("no window")?;
        let response: web_sys::Response =
            JsFuture::from(window.fetch_with_str(url)).await.map_err(|e| format!("{e:?}"))?.unchecked_into();
        if !response.ok() {
            return Err(format!("{url}: HTTP {}", response.status()));
        }
        let buffer = JsFuture::from(response.array_buffer().map_err(|e| format!("{e:?}"))?)
            .await
            .map_err(|e| format!("{e:?}"))?;
        Ok(js_sys::Uint8Array::new(&buffer).to_vec())
    }

    async fn upload(url: &str, bytes: &[u8]) -> Result<String, String> {
        let window = web_sys::window().ok_or("no window")?;
        let init = web_sys::RequestInit::new();
        init.set_method("POST");
        init.set_body(&JsValue::from(js_sys::Uint8Array::from(bytes)));
        let response: web_sys::Response = JsFuture::from(window.fetch_with_str_and_init(url, &init))
            .await
            .map_err(|e| format!("{e:?}"))?
            .unchecked_into();
        let text = JsFuture::from(response.text().map_err(|e| format!("{e:?}"))?)
            .await
            .map_err(|e| format!("{e:?}"))?;
        Ok(text.as_string().unwrap_or_default())
    }

    #[component]
    pub fn App() -> Element {
        let engine = use_hook(WebEngine::new);
        let mut status = use_signal(Status::default);
        let mut semitones = use_signal(|| 0.0f64);
        let mut tempo = use_signal(|| 1.0f64);
        let mut message = use_signal(String::new);
        let mut mic_open = use_signal(|| false);

        let isolated = js_sys::Reflect::get(&js_sys::global(), &"crossOriginIsolated".into())
            .ok()
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let poll = engine.clone();
        use_future(move || {
            let engine = poll.clone();
            async move {
                loop {
                    status.set(engine.status());
                    gloo_timers::future::TimeoutFuture::new(50).await;
                }
            }
        });

        let load = engine.clone();
        use_future(move || {
            let engine = load.clone();
            async move {
                let decoded = fetch_bytes("/backing.wav")
                    .await
                    .and_then(|b| wav::read_bytes(&b).map_err(|e| e.to_string()));
                match decoded {
                    Ok(audio) => {
                        message.set(format!("Loaded {:.1}s at {} Hz", audio.seconds(), audio.sample_rate));
                        engine.load(audio);
                    }
                    Err(e) => message.set(format!("Could not load the Backing Track: {e}")),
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
                h1 { "Akapela web spike" }
                p { class: "devices",
                    "crossOriginIsolated: {isolated}" br {}
                    "Out: {s.output_device} · {s.output_rate} Hz" br {}
                    "In: {s.input_device} · {s.input_rate} Hz"
                }
                if let Some(error) = &s.error { p { class: "error", "{error}" } }

                section {
                    div { class: "row",
                        if s.playing {
                            button { onclick: { let e = engine.clone(); move |_| e.stop() }, "Stop" }
                        } else {
                            button {
                                disabled: s.duration_seconds == 0.0,
                                onclick: { let e = engine.clone(); move |_| if let Err(err) = e.play() { message.set(err) } },
                                "Play"
                            }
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
                        if !mic_open() {
                            button {
                                onclick: {
                                    let engine = engine.clone();
                                    move |_| {
                                        let engine = engine.clone();
                                        spawn(async move {
                                            match engine.open_microphone().await {
                                                Ok(()) => mic_open.set(true),
                                                Err(e) => message.set(format!("Microphone: {e}")),
                                            }
                                        });
                                    }
                                },
                                "Open microphone"
                            }
                        } else if s.recording {
                            button { class: "rec",
                                onclick: {
                                    let engine = engine.clone();
                                    move |_| {
                                        let Some(take) = engine.stop_recording() else {
                                            message.set("No Take captured".into());
                                            return;
                                        };
                                        let summary = format!(
                                            "Take: {:.1}s from backing {:.2}s",
                                            take.audio.seconds(), take.backing_offset_seconds
                                        );
                                        spawn(async move {
                                            let saved = match wav::to_bytes(&take.audio) {
                                                Ok(bytes) => upload("/takes", &bytes).await.unwrap_or_else(|e| e),
                                                Err(e) => e.to_string(),
                                            };
                                            message.set(format!("{summary} → {saved}"));
                                        });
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
button { padding:8px 14px; border-radius:6px; border:0; background:var(--fg); color:var(--bg); font-weight:600; cursor:pointer; }
button:disabled { opacity:.4; cursor:default; }
button.rec { background:var(--accent); color:white; }
.bar, .meter { height:8px; background:var(--track); border-radius:4px; overflow:hidden; }
.bar div { height:100%; background:var(--fg); }
.meter div { height:100%; background:var(--accent); transition:width 50ms; }
.devices, .message { color:var(--muted); font-size:13px; }
.error { color:var(--accent); }
"#;
}
