use super::*;

fn sine(seconds: f64) -> Audio {
    let rate = 44_100u32;
    let frames = (rate as f64 * seconds) as usize;
    let samples = (0..frames)
        .flat_map(|i| {
            let t = i as f64 / rate as f64;
            [
                (t * 440.0 * std::f64::consts::TAU).sin() as f32 * 0.5,
                (t * 660.0 * std::f64::consts::TAU).sin() as f32 * 0.25,
            ]
        })
        .collect();
    Audio { samples, sample_rate: rate, channels: 2 }
}

fn stored(format: AudioFormat, audio: &Audio) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = store(dir.path(), "backing", audio, format).unwrap();
    (dir, path)
}

#[test]
fn a_wav_reads_back_within_16_bit_quantization() {
    let audio = sine(0.5);
    let (_dir, path) = stored(AudioFormat::Wav, &audio);
    let decoded = crate::decode::file(&path).unwrap();
    assert_eq!((decoded.sample_rate, decoded.channels, decoded.frames()), (44_100, 2, audio.frames()));
    let worst = audio.samples.iter().zip(&decoded.samples).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(worst <= 1.0 / 32_767.0, "{worst}");
}

#[test]
fn flac_keeps_every_sample_of_the_16_bit_wav() {
    let audio = sine(0.5);
    let (_wav_dir, wav) = stored(AudioFormat::Wav, &audio);
    let (_flac_dir, flac) = stored(AudioFormat::Flac, &audio);
    assert_eq!(crate::decode::file(&flac).unwrap().samples, crate::decode::file(&wav).unwrap().samples);
}

#[test]
fn flac_streaminfo_gives_the_duration_the_wav_header_gives() {
    let audio = sine(1.25);
    let (_a, wav) = stored(AudioFormat::Wav, &audio);
    let (_b, flac) = stored(AudioFormat::Flac, &audio);
    assert_eq!(duration_ms(&wav).unwrap(), 1250);
    assert_eq!(duration_ms(&flac).unwrap(), 1250);
}

#[test]
fn an_mp3_is_320_kbps_cbr_with_an_info_frame() {
    let (_dir, path) = stored(AudioFormat::Mp3, &sine(1.0));
    let bytes = std::fs::read(&path).unwrap();
    let header = u32::from_be_bytes(bytes[0..4].try_into().unwrap());
    assert_eq!(header >> 21, 0x7FF);
    assert_eq!((header >> 12) & 0xF, 14, "the 320 kbps bitrate index");
    assert_eq!(&bytes[36..40], b"Info", "CBR writes Info, not Xing");
}

#[test]
fn an_mp3_reads_its_duration_from_the_info_frame_as_exactly_the_sources() {
    let audio = sine(1.5);
    let (_dir, path) = stored(AudioFormat::Mp3, &audio);
    assert_eq!(duration_ms(&path).unwrap(), 1500);
}

#[test]
fn an_mp3_decodes_onto_the_source_sample_for_sample_in_length_and_offset() {
    let audio = sine(1.0);
    let (_dir, path) = stored(AudioFormat::Mp3, &audio);
    let decoded = crate::decode::file(&path).unwrap();
    assert_eq!(decoded.frames(), audio.frames());
    // Lossy, but lined up: the best lag is 0, and close to the source there.
    let error = |lag: isize| -> f64 {
        (2000..40_000)
            .map(|i| {
                let j = (i as isize + lag) as usize;
                (audio.samples[i * 2] - decoded.samples[j * 2]).powi(2) as f64
            })
            .sum()
    };
    let best = (-50..=50).min_by(|a, b| error(*a).total_cmp(&error(*b))).unwrap();
    assert_eq!(best, 0);
}

#[test]
fn storing_in_one_format_removes_the_copy_in_another() {
    let dir = tempfile::tempdir().unwrap();
    store(dir.path(), "backing", &sine(0.1), AudioFormat::Wav).unwrap();
    store(dir.path(), "backing", &sine(0.1), AudioFormat::Flac).unwrap();
    assert_eq!(find_audio_file(dir.path(), "backing").unwrap(), dir.path().join("backing.flac"));
    assert!(!dir.path().join("backing.wav").exists());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "no part file is left behind");
}

#[test]
fn finds_nothing_when_there_is_nothing() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(find_audio_file(dir.path(), "backing"), None);
}

#[test]
fn serves_each_format_as_what_it_is() {
    assert_eq!(audio_content_type(Path::new("a/backing.flac")), "audio/flac");
    assert_eq!(audio_content_type(Path::new("a/backing.MP3")), "audio/mpeg");
    assert_eq!(audio_content_type(Path::new("a/backing.wav")), "audio/wav");
    assert_eq!(audio_content_type(Path::new("a/backing.ogg")), "application/octet-stream");
}

#[test]
fn reads_past_chunks_written_ahead_of_the_audio() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("backing.wav");
    let mut bytes = b"RIFF\0\0\0\0WAVE".to_vec();
    bytes.extend(b"fmt \x10\0\0\0");
    bytes.extend([1, 0, 2, 0]); // PCM, stereo
    bytes.extend(44_100u32.to_le_bytes());
    bytes.extend((44_100u32 * 4).to_le_bytes());
    bytes.extend([4, 0, 16, 0]);
    bytes.extend(b"LIST\x03\0\0\0abc\0"); // an odd chunk, padded
    bytes.extend(b"data");
    bytes.extend((44_100u32 * 2).to_le_bytes());
    bytes.extend(vec![0u8; 44_100 * 2]);
    std::fs::write(&path, bytes).unwrap();
    assert_eq!(duration_ms(&path).unwrap(), 500);
}

#[test]
fn a_wav_with_no_audio_chunk_has_no_duration() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("backing.wav");
    std::fs::write(&path, b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0\x44\xac\0\0\x10\xb1\x02\0\x04\0\x10\0").unwrap();
    assert!(duration_ms(&path).unwrap_err().to_string().contains("no audio data"));
}

#[test]
fn a_file_that_is_not_flac_has_no_flac_duration() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("backing.flac");
    std::fs::write(&path, b"not a flac file at all, just some bytes here").unwrap();
    assert!(duration_ms(&path).unwrap_err().to_string().contains("not a FLAC file"));
}
