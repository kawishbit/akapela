//! Where a Track's stored audio is, and how it is written, whatever Audio
//! Format it was written in (ADR 0016). The Backing Track master and each Stem
//! have a fixed basename in the Track directory — `backing`, `instrumental`,
//! `vocals` — and an extension that says which format that one file is.
//!
//! Every stored master is 44.1 kHz stereo 16-bit. WAV goes through hound,
//! FLAC through flacenc (pure Rust), MP3 through LAME compiled in, always
//! 320 kbps CBR with an Info frame and LAME tag, so a gapless decoder — ours,
//! and the browser's — lands on sample 0. Durations come from each file's own
//! header, never from decoding it.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use akapela_dsp::Audio;
use akapela_dsp::wav::{self, pcm16};

use crate::{AudioFormat, Error, Result};

/// `basename.ext` for a stored audio file in `format`.
pub fn audio_file_name(basename: &str, format: AudioFormat) -> String {
    format!("{basename}.{}", format.as_str())
}

/// The Audio Format a stored file is in, from its extension.
pub fn audio_format_of(path: &Path) -> Option<AudioFormat> {
    let extension = path.extension()?.to_str()?.to_lowercase();
    AudioFormat::parse(&extension)
}

/// What a stored audio file is served as, so the browser decodes it as what it is.
pub fn audio_content_type(path: &Path) -> &'static str {
    match audio_format_of(path) {
        Some(AudioFormat::Wav) => "audio/wav",
        Some(AudioFormat::Flac) => "audio/flac",
        Some(AudioFormat::Mp3) => "audio/mpeg",
        None => "application/octet-stream",
    }
}

/// The file named `basename` under `dir`, in whichever format it was written.
pub fn find_audio_file(dir: &Path, basename: &str) -> Option<PathBuf> {
    AudioFormat::ALL.iter().map(|format| dir.join(audio_file_name(basename, *format))).find(|p| p.exists())
}

/// Writes `audio` as `dir/basename.<format>`: encoded beside it first and
/// renamed into place, so a half-written file is never what is read. Any copy
/// in another format is removed once it is, so a Track never holds two.
pub fn store(dir: &Path, basename: &str, audio: &Audio, format: AudioFormat) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(audio_file_name(basename, format));
    let part = dir.join(format!("{basename}.part.{}", format.as_str()));
    let written = encode(audio, format).and_then(|bytes| Ok(std::fs::write(&part, bytes)?));
    if let Err(error) = written {
        let _ = std::fs::remove_file(&part);
        return Err(error);
    }
    std::fs::rename(&part, &path)?;
    for other in AudioFormat::ALL.iter().filter(|other| **other != format) {
        let _ = std::fs::remove_file(dir.join(audio_file_name(basename, *other)));
    }
    Ok(path)
}

/// `audio` as 16-bit PCM in `format`.
pub fn encode(audio: &Audio, format: AudioFormat) -> Result<Vec<u8>> {
    match format {
        AudioFormat::Wav => wav(audio),
        AudioFormat::Flac => flac(audio),
        AudioFormat::Mp3 => mp3(audio),
    }
}

fn wav(audio: &Audio) -> Result<Vec<u8>> {
    wav::pcm16_bytes(audio).map_err(|e| Error::unexpected(format!("WAV: {e}")))
}

fn flac(audio: &Audio) -> Result<Vec<u8>> {
    use flacenc::component::BitRepr;
    use flacenc::error::Verify;

    let fail = |what: String| Error::unexpected(format!("FLAC: {what}"));
    let samples: Vec<i32> = audio.samples.iter().map(|&s| pcm16(s) as i32).collect();
    let config = flacenc::config::Encoder::default().into_verified().map_err(|(_, e)| fail(format!("{e:?}")))?;
    let source = flacenc::source::MemSource::from_samples(&samples, audio.channels, 16, audio.sample_rate as usize);
    let stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size)
        .map_err(|e| fail(format!("{e:?}")))?;
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream.write(&mut sink).map_err(|e| fail(format!("{e:?}")))?;
    let mut bytes = sink.as_slice().to_vec();
    // STREAMINFO's minimum block size leaves out the last block, which is
    // shorter; flacenc counts it, and a reader then takes the fixed-size
    // stream for a variable one and refuses every frame.
    if bytes.len() >= 12 && &bytes[0..4] == b"fLaC" {
        bytes.copy_within(10..12, 8);
    }
    Ok(bytes)
}

fn mp3(audio: &Audio) -> Result<Vec<u8>> {
    use mp3lame_encoder::{Bitrate, Builder, DualPcm, FlushGap, MonoPcm, Quality};

    let fail = |what: String| Error::unexpected(format!("MP3: {what}"));
    let mut builder = Builder::new().ok_or_else(|| fail("LAME would not start".into()))?;
    builder.set_num_channels(audio.channels as u8).map_err(|e| fail(e.to_string()))?;
    builder.set_sample_rate(audio.sample_rate).map_err(|e| fail(e.to_string()))?;
    builder.set_brate(Bitrate::Kbps320).map_err(|e| fail(e.to_string()))?;
    builder.set_quality(Quality::NearBest).map_err(|e| fail(e.to_string()))?;
    // The Info frame and its LAME tag carry the encoder delay and padding.
    builder.set_to_write_vbr_tag(true).map_err(|e| fail(e.to_string()))?;
    let mut encoder = builder.build().map_err(|e| fail(e.to_string()))?;

    let frames = audio.frames();
    let mut bytes = Vec::with_capacity(mp3lame_encoder::max_required_buffer_size(frames));
    if audio.channels == 1 {
        let mono: Vec<i16> = audio.samples.iter().map(|&s| pcm16(s)).collect();
        encoder.encode_to_vec(MonoPcm(&mono), &mut bytes).map_err(|e| fail(e.to_string()))?;
    } else {
        let left: Vec<i16> = audio.samples.chunks_exact(audio.channels).map(|f| pcm16(f[0])).collect();
        let right: Vec<i16> = audio.samples.chunks_exact(audio.channels).map(|f| pcm16(f[1])).collect();
        encoder.encode_to_vec(DualPcm { left: &left, right: &right }, &mut bytes).map_err(|e| fail(e.to_string()))?;
    }
    bytes.reserve(7200);
    encoder.flush_to_vec::<FlushGap>(&mut bytes).map_err(|e| fail(e.to_string()))?;
    // LAME left room for the Info frame at the start; it can only be filled
    // once the whole stream is known.
    let mut tag = Vec::with_capacity(encoder.lame_tag_size());
    encoder.lame_tag_encode_to_vec(&mut tag);
    if tag.is_empty() || tag.len() > bytes.len() {
        return Err(fail("LAME wrote no Info frame".into()));
    }
    bytes[..tag.len()].copy_from_slice(&tag);
    Ok(bytes)
}

/// The duration of a stored master or Stem, in milliseconds, read from the
/// file's own header in whichever Audio Format it is.
pub fn duration_ms(path: &Path) -> Result<i64> {
    let fail = |why: &str| Error::unexpected(format!("could not read the duration of {}: {why}", path.display()));
    let format = audio_format_of(path).ok_or_else(|| fail("it is not named as any Audio Format"))?;
    let mut file = File::open(path).map_err(|e| fail(&e.to_string()))?;
    match format {
        AudioFormat::Wav => wav_duration_ms(&mut file),
        AudioFormat::Flac => flac_duration_ms(&mut file),
        AudioFormat::Mp3 => mp3_duration_ms(&mut file),
    }
    .map_err(|why| fail(&why))
}

fn read_at(file: &mut File, offset: u64, buffer: &mut [u8]) -> std::result::Result<usize, String> {
    file.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
    let mut read = 0;
    while read < buffer.len() {
        match file.read(&mut buffer[read..]).map_err(|e| e.to_string())? {
            0 => break,
            n => read += n,
        }
    }
    Ok(read)
}

fn ms(samples: f64, rate: f64) -> i64 {
    (samples / rate * 1000.0).round() as i64
}

/// A PCM WAV's data chunk over its byte rate. A data chunk whose declared
/// size is unset or overruns the file is measured to the end of the file.
fn wav_duration_ms(file: &mut File) -> std::result::Result<i64, String> {
    let file_bytes = file.metadata().map_err(|e| e.to_string())?.len();
    let mut header = [0u8; 12];
    if read_at(file, 0, &mut header)? < 12 || &header[0..4] != b"RIFF" || &header[8..12] != b"WAVE" {
        return Err("it is not a WAV file".into());
    }
    let mut byte_rate = 0u32;
    let mut offset = 12u64;
    let mut chunk = [0u8; 16];
    while offset + 8 <= file_bytes {
        read_at(file, offset, &mut chunk[..8])?;
        let size = u32::from_le_bytes(chunk[4..8].try_into().unwrap());
        let body = offset + 8;
        match &chunk[0..4] {
            b"fmt " => {
                read_at(file, body, &mut chunk)?;
                byte_rate = u32::from_le_bytes(chunk[8..12].try_into().unwrap());
            }
            b"data" => {
                if byte_rate == 0 {
                    return Err("its audio comes before its format".into());
                }
                let remaining = file_bytes - body;
                let data = if size == u32::MAX || size as u64 > remaining { remaining } else { size as u64 };
                return Ok(ms(data as f64, byte_rate as f64));
            }
            _ => {}
        }
        offset = body + size as u64 + (size % 2) as u64;
    }
    Err("it has no audio data".into())
}

/// STREAMINFO's total samples over its sample rate.
fn flac_duration_ms(file: &mut File) -> std::result::Result<i64, String> {
    let mut head = [0u8; 42];
    if read_at(file, 0, &mut head)? < 42 || &head[0..4] != b"fLaC" {
        return Err("it is not a FLAC file".into());
    }
    if head[4] & 0x7F != 0 {
        return Err("its first block is not STREAMINFO".into());
    }
    let sample_rate = ((head[18] as u32) << 12) | ((head[19] as u32) << 4) | ((head[20] as u32) >> 4);
    let total = ((head[21] & 0x0F) as u64) << 32 | u32::from_be_bytes(head[22..26].try_into().unwrap()) as u64;
    if sample_rate == 0 {
        return Err("its sample rate is zero".into());
    }
    if total == 0 {
        return Err("it does not say how long it is".into());
    }
    Ok(ms(total as f64, sample_rate as f64))
}

/// The Info frame's frame count times the samples each holds, less the
/// encoder delay and padding its LAME tag records. A file without one is
/// refused rather than estimated from its bitrate.
fn mp3_duration_ms(file: &mut File) -> std::result::Result<i64, String> {
    let mut head = [0u8; 10];
    read_at(file, 0, &mut head)?;
    let mut offset = 0u64;
    if &head[0..3] == b"ID3" {
        let size = ((head[6] as u64) << 21) | ((head[7] as u64) << 14) | ((head[8] as u64) << 7) | head[9] as u64;
        offset = 10 + size + if head[5] & 0x10 != 0 { 10 } else { 0 };
    }
    let mut frame = [0u8; 4 + 32 + 120 + 36];
    let read = read_at(file, offset, &mut frame)?;
    if read < 4 {
        return Err("it has no audio frames".into());
    }
    let header = u32::from_be_bytes(frame[0..4].try_into().unwrap());
    if header >> 21 != 0x7FF {
        return Err("it does not start with an MP3 frame".into());
    }
    let version = (header >> 19) & 3;
    let layer = (header >> 17) & 3;
    let mono = (header >> 6) & 3 == 3;
    if layer != 1 {
        return Err("it is not MPEG layer III".into());
    }
    let mpeg1 = version == 3;
    let side_info = match (mpeg1, mono) {
        (true, true) => 17,
        (true, false) => 32,
        (false, true) => 9,
        (false, false) => 17,
    };
    let mut at = 4 + side_info;
    let tag = &frame[at..at + 4];
    if tag != b"Xing" && tag != b"Info" {
        return Err("it has no Xing or Info frame to say how long it is".into());
    }
    let flags = u32::from_be_bytes(frame[at + 4..at + 8].try_into().unwrap());
    at += 8;
    if flags & 1 == 0 {
        return Err("its Info frame does not count its frames".into());
    }
    let frames = u32::from_be_bytes(frame[at..at + 4].try_into().unwrap()) as i64;
    at += 4;
    if flags & 2 != 0 {
        at += 4;
    }
    if flags & 4 != 0 {
        at += 100;
    }
    if flags & 8 != 0 {
        at += 4;
    }
    let (mut delay, mut padding) = (0i64, 0i64);
    if read >= at + 24 {
        delay = ((frame[at + 21] as i64) << 4) | (frame[at + 22] as i64 >> 4);
        padding = (((frame[at + 22] & 0x0F) as i64) << 8) | frame[at + 23] as i64;
    }
    let rates: [u32; 3] = match version {
        3 => [44_100, 48_000, 32_000],
        2 => [22_050, 24_000, 16_000],
        _ => [11_025, 12_000, 8_000],
    };
    let sample_rate = *rates.get(((header >> 10) & 3) as usize).ok_or("its sample rate is not one MP3 has")?;
    let samples = frames * if mpeg1 { 1152 } else { 576 } - delay - padding;
    Ok(ms(samples as f64, sample_rate as f64))
}

#[cfg(test)]
mod tests;
