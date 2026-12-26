//! On a Standalone App's first launch, the offer to bring a Nuxt-era library
//! over (`akapela_core::bring_over`). The original is only ever read.

use std::path::PathBuf;

use akapela_core::DATABASE_FILE;
use akapela_core::i18n::Param;
use dioxus::prelude::*;

use crate::device::use_t;
use crate::icons::IconName;
use crate::ui::{Icon, Logo, PrimaryButton, SecondaryButton};

/// The Nuxt-era library to offer, when this App has no library of its own yet.
pub fn offer(library: &std::path::Path) -> Option<PathBuf> {
    if cfg!(target_os = "android") || std::env::var_os("AKAPELA_SERVER").is_some() {
        return None;
    }
    if library.join(DATABASE_FILE).exists() {
        return None;
    }
    let working_dir = std::env::current_dir().unwrap_or_default();
    // The Desktop App kept its library under Electron's user data folder,
    // named after the product (or the package, in development).
    #[cfg(not(target_os = "android"))]
    let user_data: Vec<PathBuf> =
        dirs::config_dir().map(|dir| vec![dir.join("Akapela"), dir.join("akapela-desktop")]).unwrap_or_default();
    #[cfg(target_os = "android")]
    let user_data: Vec<PathBuf> = Vec::new();
    user_data
        .iter()
        .flat_map(|dir| akapela_core::bring_over::nuxt_libraries(dir, &working_dir))
        .find(|found| found != library)
}

#[component]
pub fn BringOverPage(from: PathBuf, to: PathBuf, ondone: EventHandler<()>) -> Element {
    let t = use_t();
    let mut copying = use_signal(|| false);
    let mut failure = use_signal(|| None::<String>);
    let path = from.display().to_string();

    let bring = move |_| {
        let (from, to) = (from.clone(), to.clone());
        copying.set(true);
        failure.set(None);
        spawn(async move {
            let result =
                tokio::task::spawn_blocking(move || akapela_core::bring_over::bring_over(&from, &to).map(drop))
                    .await
                    .unwrap_or_else(|error| Err(akapela_core::Error::unexpected(error.to_string())));
            copying.set(false);
            match result {
                Ok(()) => ondone.call(()),
                Err(error) => failure.set(Some(error.to_string())),
            }
        });
    };

    rsx! {
        main { class: "flex min-h-dvh flex-col items-center justify-center gap-5 bg-ground p-6 text-center text-text",
            Logo { class: "size-14 rounded-[12px] shadow-glow" }
            h1 { class: "text-3xl font-black tracking-tight sm:text-4xl", {t.t("bringOver.title")} }
            p { class: "max-w-md text-text-muted", {t.with("bringOver.body", &[("path", Param::from(&path))])} }
            if let Some(details) = failure() {
                div { class: "max-w-md rounded-2xl bg-card p-4 text-left text-sm", role: "alert",
                    p { class: "flex items-center gap-2 font-bold text-negative",
                        Icon { name: IconName::CircleAlert }
                        {t.t("bringOver.failed")}
                    }
                    details { class: "mt-2 text-text-muted",
                        summary { class: "cursor-pointer select-none text-xs font-bold", {t.t("errors.details")} }
                        pre { class: "mt-1 whitespace-pre-wrap break-words font-mono text-xs", "{details}" }
                    }
                }
            }
            if copying() {
                p { class: "flex items-center gap-2 font-bold",
                    Icon { name: IconName::LoaderCircle, class: "size-5 animate-spin" }
                    {t.t("bringOver.copying")}
                }
            } else {
                div { class: "flex flex-wrap justify-center gap-3",
                    PrimaryButton { onclick: bring, {t.t("bringOver.bring")} }
                    SecondaryButton { onclick: move |_| ondone.call(()), {t.t("bringOver.fresh")} }
                }
            }
        }
    }
}
