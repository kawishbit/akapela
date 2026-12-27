//! A Take's Mixes: each one's settings, and while it renders its progress or
//! why it failed, with Retry. A rendered Mix plays in place and downloads as
//! MP3, or as WAV when one was rendered. Shown on the Review screen, and
//! compact under each Take in the Takes panel.

use akapela_core::format::{format_gain, format_pitch, format_tempo};
use akapela_core::i18n::{ErrorText, Translator};
use akapela_core::{Backend, JobState, MixWithJob, TakeId, TrackId};
use dioxus::prelude::*;

use crate::AppBackend;
use crate::dates::format_date;
use crate::device::use_t;
use crate::icons::IconName;
use crate::ui::{ConfirmDialog, ErrorMessage, Icon};

/// What a Mix that has not finished says about itself.
#[derive(Clone, Debug, PartialEq)]
pub enum MixStatus {
    Ready,
    Waiting,
    Rendering(Option<i64>),
    Failed(ErrorText),
}

pub fn mix_status(mix: &MixWithJob, t: &Translator) -> MixStatus {
    if mix.mix.mp3_path.is_some() {
        return MixStatus::Ready;
    }
    match &mix.job {
        None => MixStatus::Waiting,
        Some(job) => match job.state {
            JobState::Queued => MixStatus::Waiting,
            JobState::Running => MixStatus::Rendering(Some(job.progress)),
            JobState::Failed => MixStatus::Failed(t.describe_job_failure(job)),
            _ => MixStatus::Rendering(None),
        },
    }
}

/// How often a screen with a Mix still rendering checks on it.
pub const MIX_POLL: std::time::Duration = std::time::Duration::from_secs(1);

#[component]
pub fn MixList(
    track_id: TrackId,
    take_id: TakeId,
    mixes: Vec<MixWithJob>,
    #[props(default)] compact: bool,
    onchanged: EventHandler<()>,
) -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let mut busy = use_signal(|| None::<String>);
    let mut pending_delete = use_signal(|| None::<String>);
    let mut action_error = use_signal(|| None::<ErrorText>);

    if mixes.is_empty() {
        return rsx! {
            p { class: "text-xs text-text-muted", {t.t("mixList.empty")} }
        };
    }

    let confirm = {
        let (backend, track_id, take_id) = (backend.clone(), track_id.clone(), take_id.clone());
        move |_| {
            let Some(mix_id) = pending_delete() else { return };
            let (backend, track_id, take_id) = (backend.clone(), track_id.clone(), take_id.clone());
            busy.set(Some(mix_id.clone()));
            action_error.set(None);
            spawn(async move {
                match backend.delete_mix(track_id, take_id, mix_id).await {
                    Ok(()) => {
                        pending_delete.set(None);
                        onchanged.call(());
                    }
                    Err(error) => action_error.set(Some(t.describe_error(&error, None))),
                }
                busy.set(None);
            });
        }
    };

    rsx! {
        div {
            ul { class: "flex flex-col gap-3",
                for mix in mixes {
                    MixRow {
                        key: "{mix.mix.id}",
                        track_id: track_id.clone(),
                        take_id: take_id.clone(),
                        mix: mix.clone(),
                        compact,
                        busy: busy() == Some(mix.mix.id.clone()),
                        ondelete: move |id| pending_delete.set(Some(id)),
                        onretry: {
                            let (backend, track_id, take_id) = (backend.clone(), track_id.clone(), take_id.clone());
                            move |mix_id: String| {
                                let (backend, track_id, take_id) = (backend.clone(), track_id.clone(), take_id.clone());
                                busy.set(Some(mix_id.clone()));
                                action_error.set(None);
                                spawn(async move {
                                    match backend.retry_mix(track_id, take_id, mix_id).await {
                                        Ok(_) => onchanged.call(()),
                                        Err(error) => action_error.set(Some(t.describe_error(&error, None))),
                                    }
                                    busy.set(None);
                                });
                            }
                        },
                        onerror: move |error| action_error.set(Some(error)),
                    }
                }
            }
            div { class: "mt-2", ErrorMessage { error: action_error() } }
            ConfirmDialog {
                open: pending_delete().is_some(),
                title: t.t("mixList.deleteTitle"),
                message: t.t("mixList.deleteMessage"),
                confirm_label: t.t("mixList.delete"),
                busy: busy().is_some() && busy() == pending_delete(),
                onconfirm: confirm,
                oncancel: move |_| pending_delete.set(None),
            }
        }
    }
}

#[component]
fn MixRow(
    track_id: TrackId,
    take_id: TakeId,
    mix: MixWithJob,
    compact: bool,
    busy: bool,
    ondelete: EventHandler<String>,
    onretry: EventHandler<String>,
    onerror: EventHandler<ErrorText>,
) -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let date = format_date(mix.mix.created_at, &t);
    let summary = t.with(
        "mixList.summary",
        &[
            ("pitch", format_pitch(mix.mix.pitch_semitones as f64, t.language).into()),
            ("tempo", format_tempo(mix.mix.tempo_percent as i64).into()),
            ("vocal", format_gain(mix.mix.vocal_gain).into()),
            ("backing", format_gain(mix.mix.backing_gain).into()),
        ],
    );
    let status = mix_status(&mix, &t);
    let id = mix.mix.id.clone();
    let has_wav = mix.mix.wav_path.is_some();
    let downloads = rsx! {
        Download { track_id: track_id.clone(), take_id: take_id.clone(), mix_id: id.clone(), wav: false, date: date.clone(), compact, onerror }
        if has_wav {
            Download { track_id: track_id.clone(), take_id: take_id.clone(), mix_id: id.clone(), wav: true, date: date.clone(), compact, onerror }
        }
    };

    rsx! {
        li { class: if compact { "rounded-[12px] bg-surface-mid px-3 py-2" } else { "rounded-[6px] bg-card p-3" },
            div { class: "flex flex-wrap items-center justify-between gap-2",
                div { class: "min-w-0 flex-1",
                    p { class: "text-xs font-bold", "{date}" }
                    p { class: "text-xs text-text-muted", "{summary}" }
                }
                if compact && status == MixStatus::Ready {
                    {downloads.clone()}
                }
                button {
                    r#type: "button",
                    class: if compact { "flex size-7 shrink-0 items-center justify-center rounded-full text-text-muted transition hover:text-negative disabled:opacity-60" } else { "flex size-9 shrink-0 items-center justify-center rounded-full text-text-muted transition hover:text-negative disabled:opacity-60" },
                    disabled: busy,
                    "aria-label": t.with("mixList.deleteLabel", &[("date", date.clone().into())]),
                    onclick: {
                        let id = id.clone();
                        move |_| ondelete.call(id.clone())
                    },
                    if busy {
                        Icon { name: IconName::LoaderCircle, class: "size-4 animate-spin" }
                    } else {
                        Icon { name: IconName::Trash2, class: "size-4" }
                    }
                }
            }
            match status {
                MixStatus::Ready => rsx! {
                    div { class: if compact { "mt-1 flex items-center gap-2" } else { "mt-3 flex items-center gap-2" },
                        audio {
                            class: "h-9 min-w-0 flex-1",
                            controls: true,
                            preload: "none",
                            src: backend.mix_url(&track_id, &take_id, &id, false),
                            "aria-label": t.with("mixList.playback", &[("date", date.clone().into())]),
                        }
                        if !compact {
                            {downloads}
                        }
                    }
                },
                MixStatus::Failed(failure) => rsx! {
                    div { class: "mt-2 flex items-center gap-2 text-xs text-negative",
                        Icon { name: IconName::CircleX, class: "size-4 shrink-0" }
                        span { class: "min-w-0 flex-1 truncate", title: failure.details.clone().unwrap_or_default(), "{failure.message}" }
                        button {
                            r#type: "button",
                            class: "inline-flex shrink-0 items-center gap-1 rounded-pill bg-surface px-3 py-1.5 font-bold text-text transition hover:bg-card disabled:opacity-60",
                            disabled: busy,
                            onclick: {
                                let id = id.clone();
                                move |_| onretry.call(id.clone())
                            },
                            Icon { name: IconName::RotateCcw, class: "size-3" }
                            {t.t("common.retry")}
                        }
                    }
                },
                MixStatus::Waiting | MixStatus::Rendering(_) => rsx! {
                    div { class: "mt-2 flex items-center gap-2 text-xs text-text-muted",
                        Icon { name: IconName::LoaderCircle, class: "size-4 shrink-0 animate-spin" }
                        span { class: "min-w-0 flex-1 truncate",
                            match status {
                                MixStatus::Rendering(Some(progress)) => t.with("mixList.renderingProgress", &[("progress", progress.into())]),
                                MixStatus::Rendering(None) => t.t("mixList.rendering"),
                                _ => t.t("mixList.waiting"),
                            }
                        }
                    }
                },
            }
        }
    }
}

/// Saves a Mix's MP3 or WAV. The Desktop App asks where, and the Web App
/// lets the browser download it. The Android App plays it in place only.
#[component]
fn Download(
    track_id: TrackId,
    take_id: TakeId,
    mix_id: String,
    wav: bool,
    date: String,
    compact: bool,
    onerror: EventHandler<ErrorText>,
) -> Element {
    let t = use_t();
    let label = t.t(if wav { "mixList.downloadWav" } else { "mixList.downloadMp3" });
    let class = if compact {
        "inline-flex h-7 shrink-0 items-center gap-1 rounded-pill bg-card px-2.5 text-xs font-bold text-text-muted transition hover:bg-card-alt hover:text-text"
    } else {
        "inline-flex h-8 shrink-0 items-center gap-1 rounded-pill bg-surface px-2.5 text-xs font-bold text-text-muted transition hover:bg-card hover:text-text"
    };
    let format = if wav { "WAV" } else { "MP3" };
    let _ = (&date, &onerror);

    #[cfg(target_arch = "wasm32")]
    {
        let backend = use_context::<AppBackend>();
        return rsx! {
            a { href: backend.mix_url(&track_id, &take_id, &mix_id, wav), download: "", class, "aria-label": label,
                Icon { name: IconName::Download, class: "size-3" }
                "{format}"
            }
        };
    }

    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
    {
        let backend = use_context::<AppBackend>();
        let extension = if wav { "wav" } else { "mp3" };
        return rsx! {
            button {
                r#type: "button",
                class,
                "aria-label": label,
                onclick: move |_| {
                    let (backend, track_id, take_id, mix_id) = (backend.clone(), track_id.clone(), take_id.clone(), mix_id.clone());
                    let name = format!("Akapela Mix {}.{extension}", date.replace([':', '/', '\\'], "-"));
                    spawn(async move {
                        let Some(file) = rfd::AsyncFileDialog::new().set_file_name(&name).add_filter(format, &[extension]).save_file().await else {
                            return;
                        };
                        let saved = match backend.mix_audio(track_id, take_id, mix_id, wav).await {
                            Ok(bytes) => file.write(&bytes).await.map_err(|e| akapela_core::Error::unexpected(e.to_string())),
                            Err(error) => Err(error),
                        };
                        if let Err(error) = saved {
                            onerror.call(t.describe_error(&error, None));
                        }
                    });
                },
                Icon { name: IconName::Download, class: "size-3" }
                "{format}"
            }
        };
    }

    #[cfg(target_os = "android")]
    {
        let _ = (track_id, take_id, mix_id, wav, label, class, format);
        rsx! {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use akapela_core::{Job, Mix};

    fn mix(mp3: bool, job: Option<(JobState, i64)>) -> MixWithJob {
        let json = serde_json::json!({
            "id": "m", "takeId": "t", "mp3Path": if mp3 { serde_json::json!("mixes/m.mp3") } else { serde_json::json!(null) },
            "wavPath": null, "wavRequested": false, "pitchSemitones": 0, "tempoPercent": 100, "linked": false,
            "reverbAmount": 0, "lowpassHz": 20000, "effectsTarget": "backing", "backingSource": "original",
            "stemLevels": { "guideVocal": 0, "instrumental": 1 }, "latencyNudgeMs": 0, "vocalGain": 1, "backingGain": 1,
            "jobId": "j", "createdAt": 0, "updatedAt": 0,
        });
        let mix: Mix = serde_json::from_value(json).unwrap();
        let job = job.map(|(state, progress)| {
            serde_json::from_value::<Job>(serde_json::json!({
                "id": "j", "type": "render", "targetId": "m", "state": state.as_str(), "progress": progress,
                "error": null, "errorCode": null, "errorParams": null, "createdAt": 0, "startedAt": null, "finishedAt": null,
                "traceParent": null, "separationModel": null, "detail": null, "playlistImportId": null,
                "playlistImportName": null, "playlistImportSeparate": null,
            }))
            .unwrap()
        });
        MixWithJob { mix, job }
    }

    #[test]
    fn a_mix_says_where_its_render_is() {
        let t = Translator::new(akapela_core::i18n::Language::En);
        assert_eq!(mix_status(&mix(true, Some((JobState::Succeeded, 100))), &t), MixStatus::Ready);
        assert_eq!(mix_status(&mix(false, Some((JobState::Queued, 0))), &t), MixStatus::Waiting);
        assert_eq!(mix_status(&mix(false, None), &t), MixStatus::Waiting);
        assert_eq!(mix_status(&mix(false, Some((JobState::Running, 42))), &t), MixStatus::Rendering(Some(42)));
        assert!(matches!(mix_status(&mix(false, Some((JobState::Failed, 10))), &t), MixStatus::Failed(_)));
    }
}
