use super::*;
use crate::{JobDetail, LyricsLine, SongProviderIds};
use akapela_dsp::wav;

const NUXT_DB: &[u8] = include_bytes!("../../fixtures/nuxt-akapela.db");

fn tone(seconds: f32, rate: u32, channels: usize) -> Audio {
    let frames = (seconds * rate as f32) as usize;
    let samples = (0..frames)
        .flat_map(|i| {
            let s = (i as f32 / rate as f32 * 440.0 * std::f32::consts::TAU).sin() * 0.5;
            std::iter::repeat_n(s, channels)
        })
        .collect();
    Audio { samples, sample_rate: rate, channels }
}

fn nuxt_library() -> (tempfile::TempDir, Library) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(DATABASE_FILE), NUXT_DB).unwrap();
    let library = Library::open(dir.path()).unwrap();
    (dir, library)
}

fn schema(db: &Connection) -> Vec<(String, String, Option<String>)> {
    db.prepare("SELECT type, name, sql FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

fn history(db: &Connection) -> Vec<(String, i64)> {
    db.prepare("SELECT hash, created_at FROM __drizzle_migrations ORDER BY created_at")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn a_fresh_library_has_the_schema_and_history_of_a_fresh_nuxt_install() {
    let (_nuxt_dir, nuxt) = nuxt_library();
    let dir = tempfile::tempdir().unwrap();
    let fresh = Library::open(dir.path()).unwrap();

    assert!(dir.path().join("akapela.db").exists());
    assert_eq!(fresh.with_db(schema), nuxt.with_db(schema));
    assert_eq!(fresh.with_db(history), nuxt.with_db(history));
}

#[test]
fn a_nuxt_library_reads_back_every_track() {
    let (_dir, library) = nuxt_library();
    let tracks = library.tracks().unwrap();
    assert_eq!(tracks.iter().map(|t| t.id.0.as_str()).collect::<Vec<_>>(), ["track-importing", "track-ready"]);

    let importing = &tracks[0];
    assert_eq!(importing.import_state, ImportState::Importing);
    assert_eq!(importing.separation_state, SeparationState::None);
    assert_eq!(importing.duration_ms, None);
    assert_eq!(importing.adjustments, Adjustments::default());
    assert_eq!(importing.stem_levels, StemLevels::default());
    assert_eq!(importing.lyrics_provider, LyricsProviderName::Lrclib);
    assert_eq!(importing.song, None);

    let ready = library.track(&TrackId("track-ready".into())).unwrap();
    assert_eq!(ready.title, "Yesterday");
    assert_eq!(ready.artist.as_deref(), Some("The Beatles"));
    assert_eq!(ready.duration_ms, Some(125_000));
    assert_eq!(ready.cover_path.as_deref(), Some("cover.jpg"));
    assert_eq!(ready.source_kind, SourceKind::Youtube);
    assert_eq!((ready.import_state, ready.separation_state), (ImportState::Ready, SeparationState::Ready));
    assert_eq!(ready.backing_source, BackingSource::Stems);
    assert_eq!(ready.stem_levels, StemLevels { guide_vocal: 0.25, instrumental: 0.75 });
    assert_eq!(ready.stems_model, Some(SeparationModel::KimVocal2));
    assert_eq!(
        ready.adjustments,
        Adjustments {
            pitch_semitones: -2,
            tempo_percent: 90,
            linked: false,
            reverb_amount: 30,
            lowpass_hz: 9000,
            effects_target: EffectsTarget::Both
        }
    );
    let song = ready.song.unwrap();
    assert_eq!((song.artist.as_str(), song.title.as_str()), ("The Beatles", "Yesterday"));
    assert_eq!(
        song.provider_ids,
        SongProviderIds::from([(LyricsProviderName::Lrclib, "123".into()), (LyricsProviderName::Genius, "456".into())])
    );
    assert_eq!(song.album_art_url.as_deref(), Some("https://i.scdn.co/a.jpg"));
    assert_eq!((ready.lyrics_provider, ready.lyrics_offset_ms), (LyricsProviderName::Genius, -300));
    assert_eq!((ready.title_edited, ready.artist_edited, ready.cover_edited), (true, false, true));
    assert_eq!((ready.created_at, ready.updated_at), (1000, 2000));

    let lyrics = library.lyrics(&ready.id).unwrap().unwrap();
    assert_eq!(
        (lyrics.provider, lyrics.kind, lyrics.fetched_at),
        (LyricsProviderName::Lrclib, LyricsKind::Synced, 2500)
    );
    assert_eq!(
        lyrics.lines,
        vec![LyricsLine::synced("Yesterday", 12_340), LyricsLine::synced("All my troubles", 15_000)]
    );
    assert_eq!(library.lyrics(&importing.id).unwrap(), None);
}

#[test]
fn a_nuxt_library_reads_back_takes_and_mixes() {
    let (_dir, library) = nuxt_library();
    let takes = library.takes(&TrackId("track-ready".into())).unwrap();
    assert_eq!(takes.len(), 1);
    let take = &takes[0];
    assert_eq!((take.start_position_ms, take.duration_ms, take.file_path.as_str()), (1500, 60_000, "takes/take-1.wav"));
    assert_eq!(take.adjustments.effects_target, EffectsTarget::Both);
    assert_eq!((take.backing_source, take.stem_levels), (BackingSource::Stems, StemLevels::default()));
    assert_eq!((take.latency_nudge_ms, take.vocal_gain, take.backing_gain), (-40, 1.5, 0.75));
    assert!(library.take_path(take).ends_with("tracks/track-ready/takes/take-1.wav"));

    let mixes = library.mixes(&take.id).unwrap();
    assert_eq!(mixes.len(), 1);
    let mix = &mixes[0];
    assert_eq!(
        (mix.mp3_path.as_deref(), mix.wav_path.as_deref(), mix.wav_requested),
        (Some("mixes/mix-1.mp3"), None, false)
    );
    assert_eq!(mix.adjustments(), take.adjustments);
    assert_eq!((mix.backing_source, mix.job_id.as_str()), (BackingSource::Stems, "job-render"));
}

#[test]
fn a_nuxt_library_reads_back_jobs_presets_settings_and_the_queue() {
    let (_dir, library) = nuxt_library();
    let jobs = library.jobs().unwrap();
    assert_eq!(jobs.iter().map(|j| j.id.as_str()).collect::<Vec<_>>(), ["job-old", "job-failed", "job-render"]);
    let old = &jobs[0];
    assert_eq!((old.job_type, old.state), (JobType::Import, JobState::Failed));
    assert_eq!(
        (old.error.as_deref(), old.error_code, &old.error_params),
        (Some("SourceError: yt-dlp exploded"), None, &None)
    );
    let failed = &jobs[1];
    assert_eq!(failed.error_code, Some(ErrorCode::modelDownloadFailed));
    assert_eq!(failed.error_params.as_ref().unwrap()["model"], "Kim_Vocal_2");
    assert_eq!(failed.separation_model, Some(SeparationModel::KimVocal2));
    assert_eq!(failed.detail.as_deref().and_then(JobDetail::parse), Some(JobDetail::DownloadingModel));
    assert_eq!(
        (failed.playlist_import_id.as_deref(), failed.playlist_import_name.as_deref(), failed.playlist_import_separate),
        (Some("playlist-1"), Some("Road trip"), Some(true))
    );
    assert!(jobs[2].state.is_finished() && jobs[2].playlist_import_separate.is_none());

    let presets = library.presets().unwrap();
    assert_eq!(
        presets.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        ["preset-slowed-and-reverb", "preset-nightcore", "preset-practice", "preset-mine"]
    );
    assert!(presets[..3].iter().all(|p| p.built_in) && !presets[3].built_in);
    assert_eq!(presets[0].adjustments().tempo_percent, 85);

    assert_eq!(
        library.settings().unwrap(),
        Settings {
            default_lyrics_provider: LyricsProviderName::Genius,
            mic_processing_default: true,
            monitoring_default: true,
            cpu_cores: Some(3),
            separation_model: Some(SeparationModel::InstHq4),
            audio_format: AudioFormat::Flac,
            hardware_acceleration: false,
        }
    );

    let queue = library.queue().unwrap();
    assert_eq!(queue.iter().map(|q| q.id.as_str()).collect::<Vec<_>>(), ["queue-1", "queue-2"]);
    assert_eq!((queue[0].singer_name.as_deref(), queue[1].singer_name.as_deref()), (Some("Ana"), None));
}

#[test]
fn a_fresh_library_reads_the_default_settings_and_the_built_in_presets() {
    let dir = tempfile::tempdir().unwrap();
    let library = Library::open(dir.path()).unwrap();
    assert_eq!(library.settings().unwrap(), Settings::default());
    let presets = library.presets().unwrap();
    assert_eq!(
        presets.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
        ["Slowed and Reverb", "Nightcore", "Practice"]
    );
    assert!(library.queue().unwrap().is_empty() && library.jobs().unwrap().is_empty());
}

#[test]
fn instrumental_rows_from_before_stem_levels_become_stems_at_zero_and_one() {
    let dir = tempfile::tempdir().unwrap();
    let before = Library::open_with(dir.path(), &migrate::before("0024_stem_levels")).unwrap();
    before.with_db(|db| {
        for source in ["original", "instrumental"] {
            db.execute(
                "INSERT INTO tracks (id, title, source_kind, source_ref, import_state, backing_source, created_at, updated_at)
                 VALUES (?1, 'Song', 'upload', 'song.wav', 'ready', ?2, 1, 1)",
                params![format!("track-{source}"), source],
            )
            .unwrap();
            db.execute(
                "INSERT INTO takes (id, track_id, start_position_ms, duration_ms, file_path, adjustments, backing_source,
                 created_at, updated_at) VALUES (?1, ?2, 0, 1000, 'takes/x.wav', '{}', ?3, 1, 1)",
                params![format!("take-{source}"), format!("track-{source}"), source],
            )
            .unwrap();
            db.execute(
                "INSERT INTO mixes (id, take_id, pitch_semitones, tempo_percent, linked, backing_source, latency_nudge_ms,
                 vocal_gain, backing_gain, job_id, created_at, updated_at) VALUES (?1, ?2, 0, 100, 0, ?3, 0, 1, 1, 'j', 1, 1)",
                params![format!("mix-{source}"), format!("take-{source}"), source],
            )
            .unwrap();
        }
    });
    drop(before);

    let after = Library::open(dir.path()).unwrap();
    for table in ["tracks", "takes", "mixes"] {
        let rows: Vec<(String, String)> = after.with_db(|db| {
            db.prepare(&format!("SELECT backing_source, stem_levels FROM {table} ORDER BY id"))
                .unwrap()
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        });
        assert_eq!(rows.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["stems", "original"], "{table}");
        for (_, levels) in rows {
            assert_eq!(serde_json::from_str::<StemLevels>(&levels).unwrap(), StemLevels::default());
        }
    }
    let tracks = after.tracks().unwrap();
    assert_eq!(tracks.len(), 2);
}

#[test]
fn failed_jobs_from_before_codes_keep_their_text_and_have_no_code() {
    let dir = tempfile::tempdir().unwrap();
    let before = Library::open_with(dir.path(), &migrate::before("0022_job_error_codes")).unwrap();
    before.with_db(|db| {
        db.execute(
            "INSERT INTO jobs (id, type, state, progress, error, created_at, finished_at)
             VALUES ('old', 'noop', 'failed', 0, 'SourceError: yt-dlp exploded', 1, 2)",
            [],
        )
        .unwrap();
    });
    drop(before);

    let jobs = Library::open(dir.path()).unwrap().jobs().unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].error.as_deref(), Some("SourceError: yt-dlp exploded"));
    assert_eq!((jobs[0].error_code, &jobs[0].error_params), (None, &None));
}

#[test]
fn remembers_adjustments_across_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let adjustments = Adjustments { pitch_semitones: -2, tempo_percent: 90, ..Adjustments::default() };
    let id = {
        let library = Library::open(dir.path()).unwrap();
        let track = library.import_audio("Song", "song.wav", tone(0.5, 48_000, 1)).unwrap();
        library.set_adjustments(&track.id, &adjustments).unwrap();
        track.id
    };

    let library = Library::open(dir.path()).unwrap();

    assert_eq!(library.track(&id).unwrap().adjustments, adjustments);
}

#[test]
fn saves_takes_newest_first_and_deletes_them_with_the_track() {
    let dir = tempfile::tempdir().unwrap();
    let library = Library::open(dir.path()).unwrap();
    let track = library.import_audio("Song", "song.wav", tone(2.0, 48_000, 2)).unwrap();
    let adjustments = Adjustments { pitch_semitones: 3, tempo_percent: 110, ..Adjustments::default() };
    let take = |audio, start| NewTake {
        audio,
        start_position_seconds: start,
        adjustments,
        backing_source: BackingSource::Original,
        stem_levels: StemLevels::default(),
    };

    let first = library.save_take(&track.id, take(tone(1.0, 48_000, 1), 0.25)).unwrap();
    let second = library.save_take(&track.id, take(tone(0.5, 48_000, 1), 1.0)).unwrap();

    assert_eq!((first.start_position_ms, first.duration_ms, first.adjustments), (250, 1000, adjustments));
    assert_eq!(library.takes(&track.id).unwrap(), vec![second.clone(), first.clone()]);
    // Stored at the masters' rate, whatever the microphone's.
    assert_eq!(wav::read(library.take_path(&first)).unwrap().frames(), 44_100);

    library.delete_track(&track.id).unwrap();

    assert!(library.tracks().unwrap().is_empty());
    assert!(library.takes(&track.id).unwrap().is_empty());
    assert!(!library.take_path(&first).exists());
}

#[test]
fn an_uploaded_take_is_stored_as_delivered_and_a_phase_one_row_still_loads() {
    let dir = tempfile::tempdir().unwrap();
    let library = Library::open(dir.path()).unwrap();
    let track = library.import_audio("Song", "song.wav", tone(1.0, 48_000, 2)).unwrap();
    let meta = crate::TakeUploadMeta {
        start_position_ms: 12_000,
        duration_ms: 8_000,
        adjustments: Adjustments { pitch_semitones: 2, tempo_percent: 90, ..Adjustments::default() },
        backing_source: BackingSource::Original,
        stem_levels: StemLevels::default(),
    };
    let take = library.create_take(&track.id, meta, b"RIFF....").unwrap();
    assert_eq!(std::fs::read(library.take_path(&take)).unwrap(), b"RIFF....");

    // A row written before the Effects existed, never re-saved since.
    library
        .db
        .lock()
        .unwrap()
        .execute(
            "UPDATE takes SET adjustments = ?1 WHERE id = ?2",
            [r#"{"pitchSemitones":2,"tempoPercent":90,"linked":false}"#, &take.id.0],
        )
        .unwrap();
    let loaded = &library.takes(&track.id).unwrap()[0];
    assert_eq!(loaded.adjustments, take.adjustments);
    assert_eq!(
        library.create_take(&TrackId("nope".into()), loaded_meta(loaded), b"x").unwrap_err().code(),
        ErrorCode::trackNotFound
    );
}

fn uploaded(library: &Library, track_id: &TrackId) -> crate::Take {
    let meta = crate::TakeUploadMeta {
        start_position_ms: 1_000,
        duration_ms: 500,
        adjustments: Adjustments { tempo_percent: 90, ..Adjustments::default() },
        backing_source: BackingSource::Original,
        stem_levels: StemLevels { guide_vocal: 0.4, instrumental: 1.0 },
    };
    library.create_take(track_id, meta, b"RIFF....").unwrap()
}

fn review(take: &crate::Take) -> crate::TakeReviewUpdate {
    crate::TakeReviewUpdate {
        latency_nudge_ms: 80,
        vocal_gain: 1.2,
        backing_gain: 0.9,
        adjustments: Adjustments { pitch_semitones: 3, ..take.adjustments },
        stem_levels: None,
    }
}

#[test]
fn a_review_is_saved_on_the_take_and_survives_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let library = Library::open(dir.path()).unwrap();
    let track = library.import_audio("Song", "song.wav", tone(1.0, 48_000, 2)).unwrap();
    let take = uploaded(&library, &track.id);

    let saved = library.update_take_review(&track.id, &take.id, review(&take)).unwrap();
    assert_eq!((saved.latency_nudge_ms, saved.vocal_gain, saved.backing_gain), (80, 1.2, 0.9));
    assert_eq!(saved.adjustments.pitch_semitones, 3);
    // Left out, the Take's own Stem Levels stay.
    assert_eq!(saved.stem_levels, StemLevels { guide_vocal: 0.4, instrumental: 1.0 });
    drop(library);

    let reopened = Library::open(dir.path()).unwrap();
    assert_eq!(reopened.take(&track.id, &take.id).unwrap(), saved);
    let levels = StemLevels { guide_vocal: 0.0, instrumental: 0.7 };
    let named = reopened
        .update_take_review(&track.id, &take.id, crate::TakeReviewUpdate { stem_levels: Some(levels), ..review(&take) })
        .unwrap();
    assert_eq!(reopened.takes(&track.id).unwrap()[0].stem_levels, levels);
    assert_eq!(named.stem_levels, levels);
}

#[test]
fn a_review_may_not_change_the_tempo_a_take_was_sung_at() {
    let dir = tempfile::tempdir().unwrap();
    let library = Library::open(dir.path()).unwrap();
    let track = library.import_audio("Song", "song.wav", tone(1.0, 48_000, 2)).unwrap();
    let take = uploaded(&library, &track.id);

    let mut faster = review(&take);
    faster.adjustments.tempo_percent += 10;
    assert_eq!(library.update_take_review(&track.id, &take.id, faster).unwrap_err().code(), ErrorCode::tempoLocked);
    assert_eq!(library.takes(&track.id).unwrap(), vec![take]);
}

#[test]
fn deleting_a_take_removes_its_file_and_every_mix_rendered_from_it() {
    let dir = tempfile::tempdir().unwrap();
    let library = Library::open(dir.path()).unwrap();
    let track = library.import_audio("Song", "song.wav", tone(1.0, 48_000, 2)).unwrap();
    let take = uploaded(&library, &track.id);
    let mixes = library.track_dir(&track.id).join("mixes");
    std::fs::create_dir_all(&mixes).unwrap();
    std::fs::write(mixes.join("m.mp3"), b"mp3").unwrap();
    std::fs::write(mixes.join("m.wav"), b"wav").unwrap();
    library.with_db(|db| {
        db.execute(
            "INSERT INTO mixes (id, take_id, mp3_path, wav_path, pitch_semitones, tempo_percent, linked, backing_source,
             latency_nudge_ms, vocal_gain, backing_gain, job_id, created_at, updated_at)
             VALUES ('m', ?1, 'mixes/m.mp3', 'mixes/m.wav', 0, 100, 0, 'original', 0, 1, 1, 'j', 1, 1)",
            [&take.id.0],
        )
        .unwrap();
    });

    library.delete_take(&track.id, &take.id).unwrap();
    assert!(library.takes(&track.id).unwrap().is_empty());
    assert!(library.mixes(&take.id).unwrap().is_empty());
    assert!(!library.take_path(&take).exists());
    assert!(!mixes.join("m.mp3").exists() && !mixes.join("m.wav").exists());
    assert_eq!(library.delete_take(&track.id, &take.id).unwrap_err().code(), ErrorCode::takeNotFound);
}

#[test]
fn a_take_belongs_to_its_own_track_only() {
    let dir = tempfile::tempdir().unwrap();
    let library = Library::open(dir.path()).unwrap();
    let a = library.import_audio("A", "a.wav", tone(1.0, 48_000, 2)).unwrap();
    let b = library.import_audio("B", "b.wav", tone(1.0, 48_000, 2)).unwrap();
    let take = uploaded(&library, &a.id);

    assert_eq!(library.take(&b.id, &take.id).unwrap_err().code(), ErrorCode::takeNotFound);
    assert_eq!(library.delete_take(&b.id, &take.id).unwrap_err().code(), ErrorCode::takeNotFound);
    assert_eq!(library.update_take_review(&b.id, &take.id, review(&take)).unwrap_err().code(), ErrorCode::takeNotFound);
    assert_eq!(library.takes(&a.id).unwrap(), vec![take]);
}

fn loaded_meta(take: &crate::Take) -> crate::TakeUploadMeta {
    crate::TakeUploadMeta {
        start_position_ms: take.start_position_ms,
        duration_ms: take.duration_ms,
        adjustments: take.adjustments,
        backing_source: take.backing_source,
        stem_levels: take.stem_levels,
    }
}

#[test]
fn a_missing_track_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let library = Library::open(dir.path()).unwrap();
    let missing = TrackId("nope".into());

    assert_eq!(library.track(&missing).unwrap_err().code(), ErrorCode::trackNotFound);
    assert_eq!(
        library.set_adjustments(&missing, &Adjustments::default()).unwrap_err().code(),
        ErrorCode::trackNotFound
    );
    assert_eq!(library.delete_track(&missing).unwrap_err().code(), ErrorCode::trackNotFound);
}
