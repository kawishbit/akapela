//! Renames a Track and replaces its cover art. The title and artist are the
//! Track's own, what the Library lists it by; the Song the Lyrics are looked
//! up by is changed in the Song panel, and nothing here touches it.

use akapela_core::i18n::ErrorText;
use akapela_core::{Backend, ImportState, TRACK_FIELD_MAX_LENGTH, TrackDetails, TrackWithJob};
use dioxus::prelude::*;

use crate::AppBackend;
use crate::device::use_t;
use crate::ui::{ErrorMessage, Icon, IconName};

/// A picked image, and how the dialog shows it before it is saved.
#[derive(Clone, PartialEq)]
struct PickedCover {
    bytes: Vec<u8>,
    preview: String,
}

impl PickedCover {
    fn new(bytes: Vec<u8>) -> PickedCover {
        let kind = akapela_core::cover::uploaded_cover_extension(&bytes).unwrap_or("png");
        let kind = if kind == "jpg" { "jpeg" } else { kind };
        let preview = format!("data:image/{kind};base64,{}", base64(&bytes));
        PickedCover { bytes, preview }
    }
}

/// Standard base64, for a data URL.
fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n =
            (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// `saved` once everything went through; `changed` when the title and
/// artist were saved but the cover was then refused, so the page shows the
/// new name while the dialog stays open on the cover's error.
#[component]
pub fn TrackEditDialog(
    track: TrackWithJob,
    onsaved: EventHandler<()>,
    onchanged: EventHandler<()>,
    oncancel: EventHandler<()>,
) -> Element {
    let backend = use_context::<AppBackend>();
    let t = use_t();
    let mut title = use_signal(|| track.track.title.clone());
    let mut artist = use_signal(|| track.track.artist.clone().unwrap_or_default());
    let mut cover = use_signal(|| None::<PickedCover>);
    let mut saving = use_signal(|| false);
    let mut error = use_signal(|| None::<ErrorText>);

    // The import writes the Source's artwork, so the cover waits until it is done.
    let locked = track.track.import_state == ImportState::Importing;
    let can_save = !title().trim().is_empty() && !saving();
    let shown = cover().map(|c| c.preview).unwrap_or_else(|| backend.cover_url(&track.track));

    let save = {
        let backend = backend.clone();
        let track = track.clone();
        move || {
            if !can_save {
                return;
            }
            saving.set(true);
            error.set(None);
            let backend = backend.clone();
            let track = track.clone();
            spawn(async move {
                let mut renamed = false;
                let next_artist = Some(artist().trim().to_owned()).filter(|a| !a.is_empty());
                let next_title = title();
                let outcome = async {
                    if title().trim() != track.track.title || next_artist != track.track.artist {
                        let details = TrackDetails::new(&next_title, next_artist.as_deref())?;
                        backend.save_track_details(track.track.id.clone(), details).await?;
                        renamed = true;
                    }
                    if let Some(picked) = cover() {
                        backend.replace_cover(track.track.id.clone(), picked.bytes).await?;
                    }
                    Ok::<(), akapela_core::Error>(())
                }
                .await;
                saving.set(false);
                match outcome {
                    Ok(()) => onsaved.call(()),
                    Err(failure) => {
                        error.set(Some(t.describe_error(&failure, None)));
                        if renamed {
                            onchanged.call(());
                        }
                    }
                }
            });
        }
    };
    let mut submit = save.clone();

    rsx! {
        div {
            class: "fixed inset-0 z-40 flex items-end justify-center bg-black/70 p-4 sm:items-center",
            role: "presentation",
            onclick: move |_| if !saving() { oncancel.call(()) },
            onkeydown: move |event| if event.key() == Key::Escape && !saving() { oncancel.call(()) },
            form {
                class: "w-full max-w-md rounded-[20px] bg-card p-6 shadow-[var(--shadow-heavy)]",
                role: "dialog",
                "aria-modal": "true",
                "aria-label": t.t("trackEdit.title"),
                onclick: move |event| event.stop_propagation(),
                onsubmit: move |event| {
                    event.prevent_default();
                    submit();
                },
                h2 { class: "text-lg font-semibold leading-[1.3]", {t.t("trackEdit.title")} }
                div { class: "mt-5 flex gap-4",
                    CoverPicker { locked, shown, onpicked: move |bytes| cover.set(Some(PickedCover::new(bytes))) }
                    div { class: "flex min-w-0 flex-1 flex-col gap-3",
                        label { class: "flex flex-col gap-1 text-xs font-bold text-text-muted",
                            {t.t("trackEdit.titleLabel")}
                            input {
                                r#type: "text",
                                required: true,
                                autofocus: true,
                                maxlength: "{TRACK_FIELD_MAX_LENGTH}",
                                class: "h-11 rounded-pill bg-surface-mid px-4 text-sm font-normal text-text placeholder:text-text-muted focus:outline-none focus:shadow-[var(--shadow-inset-border)]",
                                value: "{title}",
                                oninput: move |event| title.set(event.value()),
                            }
                        }
                        label { class: "flex flex-col gap-1 text-xs font-bold text-text-muted",
                            {t.t("trackEdit.artistLabel")}
                            input {
                                r#type: "text",
                                placeholder: t.t("common.unknownArtist"),
                                maxlength: "{TRACK_FIELD_MAX_LENGTH}",
                                class: "h-11 rounded-pill bg-surface-mid px-4 text-sm font-normal text-text placeholder:text-text-muted focus:outline-none focus:shadow-[var(--shadow-inset-border)]",
                                value: "{artist}",
                                oninput: move |event| artist.set(event.value()),
                            }
                        }
                    }
                }
                p { class: "mt-3 text-xs text-text-muted", {t.t("trackEdit.hint")} }
                div { class: "mt-3", ErrorMessage { error: error() } }
                div { class: "mt-6 flex justify-end gap-2",
                    button {
                        r#type: "button",
                        class: "rounded-pill px-5 py-3 text-sm font-bold text-text-muted transition hover:text-text disabled:opacity-60",
                        disabled: saving(),
                        onclick: move |_| oncancel.call(()),
                        {t.t("common.cancel")}
                    }
                    button {
                        r#type: "submit",
                        class: "inline-flex items-center gap-2 rounded-pill bg-text px-6 py-3 text-sm font-bold text-ground transition hover:brightness-90 disabled:opacity-60",
                        disabled: !can_save,
                        if saving() { Icon { name: IconName::LoaderCircle, class: "size-4 animate-spin" } }
                        {t.t("common.save")}
                    }
                }
            }
        }
    }
}

/// The cover, which opens the picker; locked while the Track imports.
#[component]
fn CoverPicker(locked: bool, shown: String, onpicked: EventHandler<Vec<u8>>) -> Element {
    let t = use_t();
    let class = "group relative size-28 shrink-0 overflow-hidden rounded-[6px] bg-surface-mid";
    let look = if locked { "cursor-not-allowed opacity-60" } else { "cursor-pointer" };
    let title = locked.then(|| t.t("trackEdit.coverLocked"));
    let face = rsx! {
        img { src: "{shown}", alt: "", class: "size-full object-cover" }
        span { class: "absolute inset-0 flex flex-col items-center justify-center gap-1 bg-black/60 text-xs font-bold text-text opacity-0 transition group-hover:opacity-100 group-focus-visible:opacity-100",
            Icon { name: IconName::ImagePlus, class: "size-5" }
            {t.t("trackEdit.change")}
        }
    };

    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
    return rsx! {
        button {
            r#type: "button",
            class: "{class} {look}",
            "aria-label": t.t("trackEdit.chooseCover"),
            disabled: locked,
            title,
            onclick: move |_| {
                spawn(async move {
                    let picked = rfd::AsyncFileDialog::new().add_filter("Image", &["png", "jpg", "jpeg", "webp"]).pick_file().await;
                    if let Some(file) = picked {
                        onpicked.call(file.read().await);
                    }
                });
            },
            {face}
        }
    };

    #[cfg(any(target_os = "android", target_arch = "wasm32"))]
    rsx! {
        label { class: "{class} {look}", "aria-label": t.t("trackEdit.chooseCover"), title,
            {face}
            input {
                r#type: "file",
                accept: "image/png,image/jpeg,image/webp",
                class: "hidden",
                disabled: locked,
                onchange: move |event| {
                    if let Some(file) = event.files().into_iter().next() {
                        spawn(async move {
                            if let Ok(bytes) = file.read_bytes().await {
                                onpicked.call(bytes.to_vec());
                            }
                        });
                    }
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_pads_as_the_standard_says() {
        assert_eq!(super::base64(b""), "");
        assert_eq!(super::base64(b"f"), "Zg==");
        assert_eq!(super::base64(b"fo"), "Zm8=");
        assert_eq!(super::base64(b"foo"), "Zm9v");
        assert_eq!(super::base64(b"foobar"), "Zm9vYmFy");
    }
}
