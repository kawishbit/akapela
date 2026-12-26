use std::path::Path;

use crate::Audio;

pub fn read(path: impl AsRef<Path>) -> Result<Audio, hound::Error> {
    decode(hound::WavReader::open(path)?)
}

/// For the browser, where a Backing Track arrives as fetched bytes.
pub fn read_bytes(bytes: &[u8]) -> Result<Audio, hound::Error> {
    decode(hound::WavReader::new(std::io::Cursor::new(bytes))?)
}

/// Float WAV in memory, for uploading a Take.
pub fn to_bytes(audio: &Audio) -> Result<Vec<u8>, hound::Error> {
    let mut cursor = std::io::Cursor::new(Vec::new());
    let mut writer = hound::WavWriter::new(&mut cursor, float_spec(audio))?;
    for &s in &audio.samples {
        writer.write_sample(s)?;
    }
    writer.finalize()?;
    Ok(cursor.into_inner())
}

fn float_spec(audio: &Audio) -> hound::WavSpec {
    hound::WavSpec {
        channels: audio.channels as u16,
        sample_rate: audio.sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    }
}

fn decode<R: std::io::Read>(mut reader: hound::WavReader<R>) -> Result<Audio, hound::Error> {
    let spec = reader.spec();
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f32;
            reader.samples::<i32>().map(|s| s.map(|s| s as f32 * scale)).collect::<Result<_, _>>()?
        }
    };
    Ok(Audio { samples, sample_rate: spec.sample_rate, channels: spec.channels as usize })
}

/// Writes 32-bit float WAV, the format Takes are captured in (ADR 0006).
pub fn write(path: impl AsRef<Path>, audio: &Audio) -> Result<(), hound::Error> {
    let mut writer = hound::WavWriter::create(path, float_spec(audio))?;
    for &s in &audio.samples {
        writer.write_sample(s)?;
    }
    writer.finalize()
}

fn pcm16_spec(audio: &Audio) -> hound::WavSpec {
    hound::WavSpec {
        channels: audio.channels as u16,
        sample_rate: audio.sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    }
}

/// A sample as 16-bit PCM, rounded to the nearest step.
pub fn pcm16(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16
}

/// Writes 16-bit PCM WAV, what the app stores Backing Tracks as today.
pub fn write_pcm16(path: impl AsRef<Path>, audio: &Audio) -> Result<(), hound::Error> {
    let mut writer = hound::WavWriter::create(path, pcm16_spec(audio))?;
    for &s in &audio.samples {
        writer.write_sample(pcm16(s))?;
    }
    writer.finalize()
}

/// 16-bit PCM WAV in memory: a stored master in the WAV Audio Format.
pub fn pcm16_bytes(audio: &Audio) -> Result<Vec<u8>, hound::Error> {
    let mut cursor = std::io::Cursor::new(Vec::new());
    let mut writer = hound::WavWriter::new(&mut cursor, pcm16_spec(audio))?;
    for &s in &audio.samples {
        writer.write_sample(pcm16(s))?;
    }
    writer.finalize()?;
    Ok(cursor.into_inner())
}
