//! Streaming audio decoder built on top of symphonia.
//!
//! The decoder never loads a whole file into memory: it pulls one packet at a
//! time and hands back interleaved `f32` PCM frames.

use std::fs::File;
use std::path::Path;

use anyhow::{anyhow, Context, Result};
use log::{debug, warn};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

/// A chunk of decoded audio: interleaved `f32` samples plus the index of the
/// first frame (in frames, at the file's native sample rate).
pub type Chunk = (Vec<f32>, u64);

pub struct AudioDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    sample_rate: u32,
    channels: usize,
    total_frames: Option<u64>,
    /// Number of frames returned so far (used as the playback position).
    frame_cursor: u64,
    /// After a seek, drop packets whose timestamp is below this value.
    skip_until_ts: Option<u64>,
}

impl AudioDecoder {
    /// Open an audio file and detect its format and codec.
    pub fn open(path: &Path) -> Result<Self> {
        let file =
            File::open(path).with_context(|| format!("failed to open '{}'", path.display()))?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());

        // Give the probe a hint based on the file extension (optional).
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }

        let probed = symphonia::default::get_probe()
            .format(
                &hint,
                mss,
                &FormatOptions::default(),
                &MetadataOptions::default(),
            )
            .with_context(|| format!("unsupported audio format: '{}'", path.display()))?;
        let format = probed.format;

        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or_else(|| anyhow!("no supported audio track in '{}'", path.display()))?;

        let track_id = track.id;
        let sample_rate = track.codec_params.sample_rate.unwrap_or(44_100);
        let channels = track.codec_params.channels.map(|c| c.count()).unwrap_or(2);
        let total_frames = track.codec_params.n_frames;
        let codec_params = track.codec_params.clone();

        let decoder = symphonia::default::get_codecs()
            .make(&codec_params, &DecoderOptions::default())
            .context("unsupported codec")?;

        debug!(
            "opened '{}': {sample_rate} Hz, {channels} ch, {total_frames:?} frames",
            path.display()
        );

        Ok(Self {
            format,
            decoder,
            track_id,
            sample_rate,
            channels,
            total_frames,
            frame_cursor: 0,
            skip_until_ts: None,
        })
    }

    /// Sample rate of the decoded audio.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Number of channels in the decoded audio.
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Total duration in seconds, if the container reports it.
    pub fn duration(&self) -> Option<f64> {
        self.total_frames
            .map(|frames| frames as f64 / self.sample_rate as f64)
    }

    /// Decode the next chunk of audio.
    ///
    /// Returns `None` at end of stream. Errors from individual corrupt packets
    /// are skipped; only unrecoverable errors are surfaced.
    pub fn next_chunk(&mut self) -> Option<Result<Chunk>> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(packet) => packet,
                Err(SymphoniaError::IoError(ref e))
                    if e.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    return None
                }
                Err(SymphoniaError::ResetRequired) => {
                    warn!("stream reset required (chained stream), stopping decode");
                    return None;
                }
                Err(e) => return Some(Err(e.into())),
            };

            if packet.track_id() != self.track_id {
                continue;
            }

            // Skip everything until we reach the requested seek position.
            if let Some(required) = self.skip_until_ts {
                if packet.ts() < required {
                    continue;
                }
                self.skip_until_ts = None;
            }

            let decoded = match self.decoder.decode(&packet) {
                Ok(decoded) => decoded,
                Err(SymphoniaError::DecodeError(_)) | Err(SymphoniaError::IoError(_)) => continue,
                Err(e) => return Some(Err(e.into())),
            };

            let frames = decoded.frames();
            if frames == 0 {
                continue;
            }

            let spec = *decoded.spec();
            let mut sample_buf = SampleBuffer::<f32>::new(frames as u64, spec);
            sample_buf.copy_interleaved_ref(decoded);

            let start_frame = self.frame_cursor;
            self.frame_cursor += frames as u64;

            return Some(Ok((sample_buf.samples().to_vec(), start_frame)));
        }
    }

    /// Seek to a position in seconds.
    pub fn seek(&mut self, seconds: f64) -> Result<()> {
        let seconds = seconds.max(0.0);
        let seeked = self.format.seek(
            SeekMode::Accurate,
            SeekTo::Time {
                time: Time::from(seconds),
                track_id: Some(self.track_id),
            },
        )?;

        self.decoder.reset();
        self.skip_until_ts = Some(seeked.required_ts);
        self.frame_cursor = (seconds * self.sample_rate as f64).round() as u64;
        Ok(())
    }
}
