//! Decoding an imported file into PCM. Pure Rust (symphonia), so the same
//! import runs on every native platform without ffmpeg.

use std::fs::File;
use std::path::Path;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use crate::{Audio, Error, ErrorCode, Result};

/// Decodes the first audio track of a WAV, FLAC, MP3, AAC/M4A or Ogg Vorbis
/// file into interleaved f32 samples.
pub fn file(path: impl AsRef<Path>) -> Result<Audio> {
    let path = path.as_ref();
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(extension);
    }
    stream(MediaSourceStream::new(Box::new(File::open(path)?), Default::default()), hint)
}

/// Decodes audio already in memory, such as a Backing Track a Server sent.
pub fn bytes(bytes: Vec<u8>) -> Result<Audio> {
    stream(MediaSourceStream::new(Box::new(std::io::Cursor::new(bytes)), Default::default()), Hint::new())
}

/// Gapless, so an MP3 Akapela wrote, whose LAME tag records the encoder
/// delay and padding, decodes onto the source's own samples.
const FORMAT: FormatOptions =
    FormatOptions { enable_gapless: true, prebuild_seek_index: false, seek_index_fill_rate: 20 };

fn stream(source: MediaSourceStream, hint: Hint) -> Result<Audio> {
    let probed = symphonia::default::get_probe()
        .format(&hint, source, &FORMAT, &MetadataOptions::default())
        .map_err(decode_error)?;
    let mut format = probed.format;
    let track =
        format.default_track().ok_or_else(|| Error::new(ErrorCode::audioUndecodable, "the file has no audio"))?;
    let track_id = track.id;
    let mut decoder =
        symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default()).map_err(decode_error)?;

    let mut samples = Vec::new();
    let mut sample_rate = track.codec_params.sample_rate.unwrap_or(0);
    let mut channels = track.codec_params.channels.map(|c| c.count()).unwrap_or(0);
    let mut buffer: Option<SampleBuffer<f32>> = None;
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            // The end of the stream surfaces as an unexpected EOF.
            Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymphoniaError::ResetRequired) => break,
            Err(e) => return Err(decode_error(e)),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            // A corrupt frame is skipped rather than failing the whole import.
            Err(SymphoniaError::DecodeError(_)) => continue,
            // A last frame cut short ends the stream.
            Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(decode_error(e)),
        };
        let spec = *decoded.spec();
        sample_rate = spec.rate;
        channels = spec.channels.count();
        let buffer = buffer.get_or_insert_with(|| SampleBuffer::new(decoded.capacity() as u64, spec));
        if buffer.capacity() < decoded.capacity() * channels {
            *buffer = SampleBuffer::new(decoded.capacity() as u64, spec);
        }
        buffer.copy_interleaved_ref(decoded);
        samples.extend_from_slice(buffer.samples());
    }

    if samples.is_empty() || sample_rate == 0 || channels == 0 {
        return Err(Error::new(ErrorCode::audioUndecodable, "the file has no audio"));
    }
    Ok(Audio { samples, sample_rate, channels })
}

fn decode_error(error: SymphoniaError) -> Error {
    match error {
        SymphoniaError::Unsupported(what) => {
            Error::new(ErrorCode::audioUndecodable, format!("unsupported format ({what})"))
        }
        other => Error::new(ErrorCode::audioUndecodable, other.to_string()),
    }
}
