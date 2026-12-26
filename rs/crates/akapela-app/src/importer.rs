//! Bringing songs into the Library from anywhere: the Import dialog, the
//! empty Library, and a drop anywhere on the window. One shared state, so a
//! file dropped on any page shows its progress and its error in the same
//! place, and every way in behaves the same.

use akapela_core::i18n::{DescribeOptions, ErrorText, Param, Translator};
use akapela_core::{Backend, CodedFailure, ErrorCode, UPLOAD_EXTENSIONS, upload_extension};
use dioxus::html::FileData;
use dioxus::prelude::*;

use crate::device::use_t;
use crate::ui::{ErrorMessage, Icon, IconName};
use crate::{AppBackend, LibraryVersion};

#[derive(Clone, Copy)]
pub struct Importer {
    pub dialog_open: Signal<bool>,
    uploading: Signal<usize>,
    pub error: Signal<Option<ErrorText>>,
}

pub fn use_importer_provider() -> Importer {
    use_context_provider(|| Importer {
        dialog_open: Signal::new(false),
        uploading: Signal::new(0),
        error: Signal::new(None),
    })
}

pub fn use_importer() -> Importer {
    use_context::<Importer>()
}

/// A file the singer picked or dropped, read only when its turn comes.
pub enum Picked {
    Html(FileData),
    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
    Native(rfd::FileHandle),
}

impl Picked {
    fn name(&self) -> String {
        match self {
            Picked::Html(file) => file.name(),
            #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
            Picked::Native(file) => file.file_name(),
        }
    }

    async fn bytes(&self) -> Result<Vec<u8>, String> {
        match self {
            Picked::Html(file) => file.read_bytes().await.map(|b| b.to_vec()).map_err(|e| e.to_string()),
            #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
            Picked::Native(file) => Ok(file.read().await),
        }
    }
}

/// The file types Akapela imports, listed the way the singer's Language lists alternatives.
pub fn upload_formats(t: &Translator) -> String {
    let names: Vec<String> = UPLOAD_EXTENSIONS.iter().map(|e| e.to_uppercase()).collect();
    let or = if t.language == akapela_core::i18n::Language::Id { "atau" } else { "or" };
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{}, {or} {last}", rest.join(", ")),
        _ => names.join(""),
    }
}

/// `file: reason` for each file refused, one per line, as one failure.
fn refusals(t: &Translator, failures: Vec<(String, ErrorText)>) -> ErrorText {
    let message = failures
        .iter()
        .map(|(file, why)| {
            t.with(
                "library.uploadFailed",
                &[("file", Param::from(file.as_str())), ("reason", Param::from(why.message.as_str()))],
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let details: Vec<String> = failures.into_iter().filter_map(|(_, why)| why.details).collect();
    ErrorText { message, details: (!details.is_empty()).then(|| details.join("\n\n")) }
}

impl Importer {
    pub fn uploading(&self) -> bool {
        (self.uploading)() > 0
    }

    pub fn open(mut self) {
        self.error.set(None);
        self.dialog_open.set(true);
    }

    pub fn close(mut self) {
        self.dialog_open.set(false);
    }

    /// Uploads each file in turn, showing each Track as soon as it exists.
    /// Answers whether every one went in.
    pub async fn upload(
        mut self,
        backend: AppBackend,
        files: Vec<Picked>,
        t: Translator,
        mut version: Signal<u32>,
    ) -> bool {
        self.error.set(None);
        let jobs = use_jobs_in_scope();
        let mut failures = Vec::new();
        for file in files {
            let name = file.name();
            self.uploading += 1;
            let outcome = match file.bytes().await {
                Ok(bytes) => backend.upload(name.clone(), bytes).await.map_err(|e| t.describe_error(&e, None)),
                Err(why) => Err(ErrorText { message: t.t("errors.unexpected"), details: Some(why) }),
            };
            self.uploading -= 1;
            match outcome {
                Ok(_) => {
                    version += 1;
                    if let Some(jobs) = jobs {
                        jobs.refresh(&backend, t).await;
                    }
                }
                Err(why) => failures.push((name, why)),
            }
        }
        let ok = failures.is_empty();
        if !ok {
            self.error.set(Some(refusals(&t, failures)));
        }
        ok
    }

    /// A drop on the window. Anything unsupported is refused by name rather
    /// than silently skipped, and a mixed drop imports none of it rather than some.
    pub async fn drop(mut self, backend: AppBackend, files: Vec<Picked>, t: Translator, version: Signal<u32>) -> bool {
        let refused: Vec<(String, ErrorText)> = files
            .iter()
            .filter(|file| upload_extension(&file.name()).is_none())
            .map(|file| {
                let failure = CodedFailure::new(ErrorCode::unsupportedUpload);
                (file.name(), t.describe_failure(Some(&failure), None, DescribeOptions::default()))
            })
            .collect();
        if !refused.is_empty() {
            self.error.set(Some(ErrorText { details: None, ..refusals(&t, refused) }));
            return false;
        }
        self.upload(backend, files, t, version).await
    }
}

fn use_jobs_in_scope() -> Option<crate::jobs::JobsState> {
    try_consume_context::<crate::jobs::JobsState>()
}

/// The native picker, which reads each file only when it is uploaded.
#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
async fn pick_files() -> Vec<Picked> {
    rfd::AsyncFileDialog::new()
        .add_filter("Audio", &UPLOAD_EXTENSIONS)
        .pick_files()
        .await
        .unwrap_or_default()
        .into_iter()
        .map(Picked::Native)
        .collect()
}

/// "Choose files": the picker, then the upload. Drawn as `class` asks.
#[component]
pub fn ChooseFiles(class: String, icon_class: String) -> Element {
    let importer = use_importer();
    let backend = use_context::<AppBackend>();
    let version = use_context::<LibraryVersion>().0;
    let t = use_t();
    let label = t.t("importForm.chooseFiles");
    let icon = rsx! {
        if importer.uploading() {
            Icon { name: IconName::LoaderCircle, class: "{icon_class} animate-spin" }
        } else {
            Icon { name: IconName::Upload, class: "{icon_class}" }
        }
    };

    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
    return rsx! {
        button {
            r#type: "button",
            class: "{class}",
            disabled: importer.uploading(),
            onclick: move |_| {
                let backend = backend.clone();
                spawn(async move {
                    let files = pick_files().await;
                    if !files.is_empty() && importer.upload(backend, files, t, version).await {
                        importer.close();
                    }
                });
            },
            {icon}
            "{label}"
        }
    };

    #[cfg(any(target_os = "android", target_arch = "wasm32"))]
    {
        let accept = UPLOAD_EXTENSIONS.iter().map(|e| format!(".{e}")).collect::<Vec<_>>().join(",");
        rsx! {
            label { class: "{class} cursor-pointer", "aria-disabled": importer.uploading(),
                {icon}
                "{label}"
                input {
                    r#type: "file",
                    class: "sr-only",
                    accept: "{accept}",
                    multiple: true,
                    tabindex: "-1",
                    disabled: importer.uploading(),
                    onchange: move |event| {
                        let files: Vec<Picked> = event.files().into_iter().map(Picked::Html).collect();
                        let backend = backend.clone();
                        spawn(async move {
                            if !files.is_empty() && importer.upload(backend, files, t, version).await {
                                importer.close();
                            }
                        });
                    },
                }
            }
        }
    }
}

/// The Import dialog the header's Import opens: choose files, or paste a link.
#[component]
pub fn ImportDialog() -> Element {
    let importer = use_importer();
    let t = use_t();
    if !(importer.dialog_open)() {
        return rsx! {};
    }
    let formats = upload_formats(&t);
    rsx! {
        div {
            class: "fixed inset-0 z-40 flex items-end justify-center bg-black/70 p-4 sm:items-center",
            role: "presentation",
            onclick: move |_| importer.close(),
            onkeydown: move |event| if event.key() == Key::Escape { importer.close() },
            section {
                class: "w-full max-w-xl rounded-[20px] bg-surface p-6 shadow-[var(--shadow-heavy)] sm:p-7",
                role: "dialog",
                "aria-modal": "true",
                "aria-label": t.t("importDialog.title"),
                onclick: move |event| event.stop_propagation(),
                div { class: "mb-1 flex items-start justify-between gap-4",
                    h2 { class: "text-2xl font-black tracking-tight", {t.t("importDialog.title")} }
                    button {
                        r#type: "button",
                        class: "-mr-2 -mt-1 flex size-10 shrink-0 items-center justify-center rounded-full text-text-muted transition hover:bg-surface-mid hover:text-text",
                        "aria-label": t.t("importDialog.close"),
                        onclick: move |_| importer.close(),
                        Icon { name: IconName::X, class: "size-5" }
                    }
                }
                p { class: "mb-5 text-sm text-text-muted", {t.t("library.pasteLink")} }
                div { class: "flex flex-col gap-3",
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
        }
    }
}

/// Lets a drop anywhere on the window import, and says so while something
/// is dragged over it. Wraps the whole page.
#[component]
pub fn DropZone(children: Element) -> Element {
    let importer = use_importer();
    let backend = use_context::<AppBackend>();
    let version = use_context::<LibraryVersion>().0;
    let t = use_t();
    let mut depth = use_signal(|| 0i32);
    rsx! {
        div {
            class: "contents",
            ondragenter: move |event| {
                event.prevent_default();
                depth += 1;
            },
            ondragover: move |event| event.prevent_default(),
            ondragleave: move |_| depth.set((depth() - 1).max(0)),
            ondrop: move |event| {
                event.prevent_default();
                depth.set(0);
                let files: Vec<Picked> = event.data_transfer().files().into_iter().map(Picked::Html).collect();
                if files.is_empty() {
                    return;
                }
                // The dialog shows the upload going, and stays open to say what was refused.
                importer.open();
                let backend = backend.clone();
                spawn(async move {
                    if importer.drop(backend, files, t, version).await {
                        importer.close();
                    }
                });
            },
            {children}
            if depth() > 0 {
                div {
                    class: "pointer-events-none fixed inset-3 z-50 flex items-center justify-center rounded-[22px] border-2 border-dashed border-accent bg-ground/85",
                    "aria-hidden": "true",
                    p { class: "text-2xl font-black tracking-tight text-text", {t.t("library.dropToImport")} }
                }
            }
        }
    }
}
