//! The settings row, as Settings reads and saves it.

use rusqlite::params;

use super::{Library, SETTINGS_ROW_ID, database, now_ms};
use crate::{
    AppSettings, AudioFormat, Error, Result, SeparationModel, SeparationModelInfo, Services, SettingsChanges,
    cpu_cores_for,
};

/// Where Separation Model weights are cached, and where an older install kept them.
const MODELS_DIRS: [&str; 2] = ["cache/models", "models"];

impl Library {
    /// Whether `model` is cached here, in either layout. Only a download that
    /// passed its hash check is renamed into place, so a file here is the whole model.
    pub fn model_is_downloaded(&self, model: SeparationModel) -> bool {
        MODELS_DIRS.iter().any(|dir| self.dir().join(dir).join(model.file_name()).is_file())
    }

    /// The singer's choices, and the machine they are choosing for.
    pub fn app_settings(&self, services: &Services) -> Result<AppSettings> {
        let saved = self.settings()?;
        let lyrics = services.lyrics_settings(saved.default_lyrics_provider);
        let hardware = services.hardware.clone();
        Ok(AppSettings {
            default_lyrics_provider: lyrics.default_lyrics_provider,
            lyrics_providers: lyrics.lyrics_providers,
            mic_processing_default: saved.mic_processing_default,
            monitoring_default: saved.monitoring_default,
            yt_dlp_updatable: lyrics.yt_dlp_updatable,
            separation_model: saved.separation_model.unwrap_or_default(),
            separation_models: SeparationModel::ALL
                .iter()
                .map(|&name| SeparationModelInfo {
                    name,
                    downloaded: self.model_is_downloaded(name),
                    download_bytes: name.download_bytes(),
                })
                .collect(),
            audio_format: saved.audio_format,
            audio_formats: AudioFormat::ALL.to_vec(),
            // A choice saved on bigger hardware is kept, and only clamped here.
            cpu_cores: cpu_cores_for(saved.cpu_cores, hardware.cores),
            hardware,
            hardware_acceleration: saved.hardware_acceleration,
        })
    }

    /// Saves whichever choices changed. A Lyrics Provider this Akapela cannot
    /// offer, or more cores than this machine has, is refused, and nothing is saved.
    pub fn save_settings(&self, services: &Services, changes: &SettingsChanges) -> Result<AppSettings> {
        if let Some(name) = changes.default_lyrics_provider
            && !services.offers(name)
        {
            return Err(super::lyrics::unavailable(name));
        }
        let cpu_cores = changes.checked_cpu_cores(services.hardware.cores)?;
        if *changes == SettingsChanges::default() {
            return Err(Error::invalid(crate::NOTHING_TO_SAVE_MESSAGE));
        }
        self.with_db(|db| {
            db.execute(
                "INSERT INTO settings (id, updated_at) VALUES (?1, ?2) ON CONFLICT(id) DO NOTHING",
                params![SETTINGS_ROW_ID, now_ms()],
            )?;
            db.execute(
                "UPDATE settings SET
                    default_lyrics_provider = coalesce(?2, default_lyrics_provider),
                    mic_processing_default = coalesce(?3, mic_processing_default),
                    monitoring_default = coalesce(?4, monitoring_default),
                    cpu_cores = coalesce(?5, cpu_cores),
                    separation_model = coalesce(?6, separation_model),
                    audio_format = coalesce(?7, audio_format),
                    hardware_acceleration = coalesce(?8, hardware_acceleration),
                    updated_at = ?9
                 WHERE id = ?1",
                params![
                    SETTINGS_ROW_ID,
                    changes.default_lyrics_provider.map(|name| name.as_str()),
                    changes.mic_processing_default,
                    changes.monitoring_default,
                    cpu_cores,
                    changes.separation_model.map(|model| model.as_str()),
                    changes.audio_format.map(|format| format.as_str()),
                    changes.hardware_acceleration,
                    now_ms(),
                ],
            )
        })
        .map_err(database)?;
        self.app_settings(services)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Hardware, LyricsProviderName};

    fn library() -> (tempfile::TempDir, Library) {
        let dir = tempfile::tempdir().unwrap();
        let library = Library::open(dir.path()).unwrap();
        (dir, library)
    }

    fn on(cores: u32) -> Services {
        Services { hardware: Hardware { cores, gpu: None }, ..Services::offline() }
    }

    #[test]
    fn a_fresh_install_reads_the_defaults_for_its_machine() {
        let (_dir, library) = library();
        let settings = library.app_settings(&on(8)).unwrap();
        assert_eq!(settings.cpu_cores, 7);
        assert_eq!(settings.hardware, Hardware { cores: 8, gpu: None });
        assert_eq!((settings.mic_processing_default, settings.monitoring_default), (false, false));
        assert!(settings.hardware_acceleration);
        assert_eq!(settings.audio_format, AudioFormat::Wav);
        assert_eq!(settings.audio_formats, [AudioFormat::Wav, AudioFormat::Flac, AudioFormat::Mp3]);
        assert_eq!(settings.separation_model, SeparationModel::InstMain);
        assert_eq!(settings.separation_models.len(), SeparationModel::ALL.len());
        assert!(settings.separation_models.iter().all(|model| !model.downloaded));
    }

    #[test]
    fn saves_one_choice_leaving_the_others_alone() {
        let (_dir, library) = library();
        let services = on(8);
        let save = |changes: SettingsChanges| library.save_settings(&services, &changes).unwrap();
        save(SettingsChanges { mic_processing_default: Some(true), ..Default::default() });
        save(SettingsChanges { audio_format: Some(AudioFormat::Flac), cpu_cores: Some(2), ..Default::default() });
        let settings = save(SettingsChanges { separation_model: Some(SeparationModel::KimInst), ..Default::default() });
        assert!(settings.mic_processing_default && !settings.monitoring_default);
        assert_eq!((settings.audio_format, settings.cpu_cores), (AudioFormat::Flac, 2));
        assert_eq!(settings.separation_model, SeparationModel::KimInst);
        assert_eq!(library.settings().unwrap().default_lyrics_provider, LyricsProviderName::default());
    }

    #[test]
    fn refuses_more_cores_than_the_machine_has_and_saves_nothing() {
        let (_dir, library) = library();
        let services = on(8);
        let changes = SettingsChanges { cpu_cores: Some(9), monitoring_default: Some(true), ..Default::default() };
        assert!(library.save_settings(&services, &changes).is_err());
        assert!(!library.app_settings(&services).unwrap().monitoring_default);
    }

    #[test]
    fn clamps_cores_saved_on_bigger_hardware_and_keeps_them() {
        let (_dir, library) = library();
        library.save_settings(&on(16), &SettingsChanges { cpu_cores: Some(12), ..Default::default() }).unwrap();
        assert_eq!(library.app_settings(&on(4)).unwrap().cpu_cores, 4);
        assert_eq!(library.settings().unwrap().cpu_cores, Some(12));
    }

    #[test]
    fn says_which_models_are_here_in_either_layout() {
        let (dir, library) = library();
        for (folder, model) in [("cache/models", SeparationModel::InstHq4), ("models", SeparationModel::KimInst)] {
            std::fs::create_dir_all(dir.path().join(folder)).unwrap();
            std::fs::write(dir.path().join(folder).join(model.file_name()), b"weights").unwrap();
        }
        let settings = library.app_settings(&on(8)).unwrap();
        let here: Vec<SeparationModel> =
            settings.separation_models.iter().filter(|model| model.downloaded).map(|model| model.name).collect();
        assert_eq!(here, [SeparationModel::InstHq4, SeparationModel::KimInst]);
    }
}
