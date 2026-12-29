//! Presets: saving the Adjustments in force under a name, and deleting the
//! singer's own. The built-ins ship with the app and stay.

use rusqlite::params;

use super::{Library, database, new_id, now_ms};
use crate::{
    BUILT_IN_PRESET_UNDELETABLE_MESSAGE, DUPLICATE_PRESET_NAME_MESSAGE, Error, ErrorCode, Preset, PresetCreate, Result,
};

/// Case-insensitive, so "Nightcore" and "nightcore" collide the way a singer would expect.
pub(super) fn fold_name(name: &str) -> String {
    icu_normalizer::ComposingNormalizerBorrowed::new_nfc().normalize(name).to_lowercase()
}

impl Library {
    /// Saves Adjustments under a name. A name any Preset already has,
    /// built-in or not, is refused: two pills reading the same would confuse.
    pub fn create_preset(&self, input: &PresetCreate) -> Result<Preset> {
        let needle = fold_name(&input.name);
        if self.presets()?.iter().any(|preset| fold_name(&preset.name) == needle) {
            return Err(Error::new(ErrorCode::presetNameTaken, DUPLICATE_PRESET_NAME_MESSAGE));
        }
        let now = now_ms();
        let adjustments = input.adjustments;
        let preset = Preset {
            id: new_id(),
            name: input.name.clone(),
            pitch_semitones: adjustments.pitch_semitones,
            tempo_percent: adjustments.tempo_percent,
            linked: adjustments.linked,
            reverb_amount: adjustments.reverb_amount,
            lowpass_hz: adjustments.lowpass_hz,
            built_in: false,
            created_at: now,
            updated_at: now,
        };
        self.db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO presets (id, name, pitch_semitones, tempo_percent, linked, reverb_amount, lowpass_hz,
                                  built_in, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?8)",
                params![
                    preset.id,
                    preset.name,
                    preset.pitch_semitones,
                    preset.tempo_percent,
                    preset.linked,
                    preset.reverb_amount,
                    preset.lowpass_hz,
                    now
                ],
            )
            .map_err(database)?;
        Ok(preset)
    }

    /// Deletes one of the singer's Presets. A built-in is refused, saying it ships with the app.
    pub fn delete_preset(&self, id: &str) -> Result<()> {
        let preset = self
            .presets()?
            .into_iter()
            .find(|preset| preset.id == id)
            .ok_or_else(|| Error::new(ErrorCode::presetNotFound, "Preset not found"))?;
        if preset.built_in {
            return Err(Error::new(ErrorCode::presetBuiltIn, BUILT_IN_PRESET_UNDELETABLE_MESSAGE));
        }
        self.db.lock().unwrap().execute("DELETE FROM presets WHERE id = ?1", params![id]).map_err(database)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
