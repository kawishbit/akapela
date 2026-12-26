// Makes fixtures/nuxt-akapela.db: a library as the Nuxt app leaves it, made by
// its own migrator, with a row in every table. The Rust Library must open,
// migrate and read it back unchanged.
//
//   node rs/crates/akapela-core/fixtures/make-nuxt-db.mjs   (from the repository root)
import { createRequire } from 'node:module'
import { rmSync } from 'node:fs'
import { join } from 'node:path'

const root = process.cwd()
const require = createRequire(join(root, 'package.json'))
const Database = require('better-sqlite3')
const { drizzle } = require('drizzle-orm/better-sqlite3')
const { migrate } = require('drizzle-orm/better-sqlite3/migrator')

const out = join(root, 'rs/crates/akapela-core/fixtures/nuxt-akapela.db')
for (const suffix of ['', '-wal', '-shm']) rmSync(out + suffix, { force: true })

const sqlite = new Database(out)
sqlite.pragma('journal_mode = WAL')
sqlite.pragma('busy_timeout = 5000')
sqlite.pragma('foreign_keys = ON')
migrate(drizzle(sqlite), { migrationsFolder: join(root, 'server/db/migrations') })

const run = (sql, ...args) => sqlite.prepare(sql).run(...args)
const adjustments = JSON.stringify({ pitchSemitones: -2, tempoPercent: 90, linked: false, reverbAmount: 30, lowpassHz: 9000, effectsTarget: 'both' })

run(`INSERT INTO tracks (id, title, artist, duration_ms, cover_path, source_kind, source_ref, import_state, separation_state,
       backing_source, stem_levels, stems_model, adjustments, song_artist, song_title, song_provider_ids, song_album_art_url,
       lyrics_provider, lyrics_offset_ms, title_edited, artist_edited, cover_edited, created_at, updated_at)
     VALUES ('track-ready', 'Yesterday', 'The Beatles', 125000, 'cover.jpg', 'youtube', 'https://www.youtube.com/watch?v=dQw4w9WgXcQ',
       'ready', 'ready', 'stems', '{"guideVocal":0.25,"instrumental":0.75}', 'Kim_Vocal_2', ?, 'The Beatles', 'Yesterday',
       '{"lrclib":"123","genius":"456"}', 'https://i.scdn.co/a.jpg', 'genius', -300, 1, 0, 1, 1000, 2000)`, adjustments)
run(`INSERT INTO tracks (id, title, source_kind, source_ref, created_at, updated_at)
     VALUES ('track-importing', 'song.mp3', 'upload', 'song.mp3', 3000, 3000)`)
run(`INSERT INTO lyrics (track_id, provider, kind, lines, fetched_at)
     VALUES ('track-ready', 'lrclib', 'synced', '[{"text":"Yesterday","atMs":12340},{"text":"All my troubles","atMs":15000}]', 2500)`)
run(`INSERT INTO takes (id, track_id, start_position_ms, duration_ms, file_path, adjustments, backing_source, stem_levels,
       latency_nudge_ms, vocal_gain, backing_gain, created_at, updated_at)
     VALUES ('take-1', 'track-ready', 1500, 60000, 'takes/take-1.wav', ?, 'stems', '{"guideVocal":0,"instrumental":1}', -40, 1.5, 0.75, 4000, 4500)`, adjustments)
run(`INSERT INTO jobs (id, type, target_id, state, progress, created_at, started_at, finished_at)
     VALUES ('job-render', 'render', 'mix-1', 'succeeded', 100, 4600, 4601, 4700)`)
run(`INSERT INTO mixes (id, take_id, mp3_path, wav_path, wav_requested, pitch_semitones, tempo_percent, linked, reverb_amount,
       lowpass_hz, effects_target, backing_source, stem_levels, latency_nudge_ms, vocal_gain, backing_gain, job_id, created_at, updated_at)
     VALUES ('mix-1', 'take-1', 'mixes/mix-1.mp3', NULL, 0, -2, 90, 0, 30, 9000, 'both', 'stems', '{"guideVocal":0,"instrumental":1}',
       -40, 1.5, 0.75, 'job-render', 4600, 4700)`)
run(`INSERT INTO jobs (id, type, target_id, state, progress, error, error_code, error_params, created_at, finished_at, separation_model,
       detail, playlist_import_id, playlist_import_name, playlist_import_separate)
     VALUES ('job-failed', 'separate', 'track-ready', 'failed', 40, 'Error: model download failed', 'modelDownloadFailed',
       '{"model":"Kim_Vocal_2"}', 5000, 5100, 'Kim_Vocal_2', 'downloadingModel', 'playlist-1', 'Road trip', 1)`)
run(`INSERT INTO jobs (id, type, state, progress, error, created_at, finished_at)
     VALUES ('job-old', 'import', 'failed', 0, 'SourceError: yt-dlp exploded', 6000, 6001)`)
run(`INSERT INTO presets (id, name, pitch_semitones, tempo_percent, linked, reverb_amount, lowpass_hz, built_in, created_at, updated_at)
     VALUES ('preset-mine', 'Late night', 1, 95, 0, 40, 12000, 0, 7000, 7000)`)
run(`INSERT INTO settings (id, default_lyrics_provider, mic_processing_default, monitoring_default, cpu_cores, separation_model,
       audio_format, hardware_acceleration, updated_at)
     VALUES (1, 'genius', 1, 1, 3, 'Inst_HQ_4', 'flac', 0, 8000)`)
run(`INSERT INTO queue_entries (id, track_id, singer_name, position, created_at) VALUES ('queue-2', 'track-importing', NULL, 1, 9001)`)
run(`INSERT INTO queue_entries (id, track_id, singer_name, position, created_at) VALUES ('queue-1', 'track-ready', 'Ana', 0, 9000)`)

sqlite.pragma('journal_mode = DELETE')
sqlite.close()
console.log(`wrote ${out}`)
