//! What the Library stores besides Tracks: Takes, Mixes, Jobs, the Queue and
//! Lyrics, with the fields the UI reads.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{
    Adjustments, Audio, BackingSource, EffectsTarget, ErrorCode, JobState, JobType, LyricsKind, LyricsLine,
    LyricsProviderName, SeparationModel, StemLevels, TakeId, TrackId,
};

/// One recorded attempt at singing a Track: the dry vocal, where in the
/// Backing Track it began, and what was heard while singing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Take {
    pub id: TakeId,
    pub track_id: TrackId,
    /// Song position the Backing Track was at when this Take began.
    pub start_position_ms: i64,
    pub duration_ms: i64,
    /// Relative to the Track's directory.
    pub file_path: String,
    pub adjustments: Adjustments,
    /// What was sung over, fixed at record time.
    pub backing_source: BackingSource,
    /// Where the next Mix starts from; the Review screen changes them.
    pub stem_levels: StemLevels,
    pub latency_nudge_ms: i64,
    pub vocal_gain: f64,
    pub backing_gain: f64,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A Take as the engine hands it over, before the Library stores it.
#[derive(Clone, Debug)]
pub struct NewTake {
    /// The dry vocal, at the microphone's own rate; stored at 44.1 kHz.
    pub audio: Audio,
    pub start_position_seconds: f64,
    pub adjustments: Adjustments,
    pub backing_source: BackingSource,
    pub stem_levels: StemLevels,
}

/// A rendered export of one Take. Every render parameter is copied onto the
/// row when it is asked for, so a later render never changes what this one
/// reproduces. The paths stay `None` until the render Job finishes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mix {
    pub id: String,
    pub take_id: TakeId,
    pub mp3_path: Option<String>,
    pub wav_path: Option<String>,
    pub wav_requested: bool,
    pub pitch_semitones: i32,
    pub tempo_percent: i32,
    pub linked: bool,
    pub reverb_amount: i32,
    pub lowpass_hz: i32,
    pub effects_target: EffectsTarget,
    pub backing_source: BackingSource,
    pub stem_levels: StemLevels,
    pub latency_nudge_ms: i64,
    pub vocal_gain: f64,
    pub backing_gain: f64,
    pub job_id: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A Mix together with the render Job that produces its files.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MixWithJob {
    #[serde(flatten)]
    pub mix: Mix,
    pub job: Option<Job>,
}

impl MixWithJob {
    /// Still queued or rendering, so a screen showing it keeps checking on it.
    pub fn in_progress(&self) -> bool {
        self.mix.mp3_path.is_none()
            && self.job.as_ref().is_some_and(|job| matches!(job.state, JobState::Queued | JobState::Running))
    }
}

impl Mix {
    /// What the shared engine renders this Mix with: the stretch at the
    /// Take's tempo, the Effects where the Effects Target aims them, the
    /// nudge, and both gains, the Backing Track's scaled by `backing_level`
    /// (what a single Stem is heard at; 1 otherwise).
    pub fn render_settings(&self, backing_level: f64) -> akapela_dsp::MixSettings {
        let adjustments = self.adjustments();
        akapela_dsp::MixSettings {
            stretch: adjustments.stretch(),
            backing_effects: adjustments.backing_effects(),
            vocal: akapela_dsp::VocalMix {
                nudge_ms: self.latency_nudge_ms,
                vocal_gain: self.vocal_gain as f32,
                backing_gain: (self.backing_gain * backing_level) as f32,
                effects: adjustments.vocal_effects(),
            },
        }
    }

    pub fn adjustments(&self) -> Adjustments {
        Adjustments {
            pitch_semitones: self.pitch_semitones,
            tempo_percent: self.tempo_percent,
            linked: self.linked,
            reverb_amount: self.reverb_amount,
            lowpass_hz: self.lowpass_hz,
            effects_target: self.effects_target,
        }
    }
}

/// Long-running work: imports, renders and Separations.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: String,
    #[serde(rename = "type")]
    pub job_type: JobType,
    pub target_id: Option<String>,
    pub state: JobState,
    pub progress: i64,
    /// Why it failed, as the raw English caught, for logs and the Details.
    pub error: Option<String>,
    /// What the singer reads. `None` on a Job that failed before codes
    /// existed reads as `unexpected`.
    pub error_code: Option<ErrorCode>,
    pub error_params: Option<Map<String, Value>>,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    pub trace_parent: Option<String>,
    pub separation_model: Option<SeparationModel>,
    /// A `JobDetail` token, or English on rows from before the tokens.
    pub detail: Option<String>,
    pub playlist_import_id: Option<String>,
    pub playlist_import_name: Option<String>,
    pub playlist_import_separate: Option<bool>,
}

/// Who sings next: a Track and, if someone said, the singer's name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueEntry {
    pub id: String,
    pub track_id: TrackId,
    pub singer_name: Option<String>,
    pub position: i64,
    pub created_at: i64,
}

/// The Lyrics of one Track, replaced wholesale when fetched again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Lyrics {
    pub track_id: TrackId,
    pub provider: LyricsProviderName,
    pub kind: LyricsKind,
    pub lines: Vec<LyricsLine>,
    pub fetched_at: i64,
}
