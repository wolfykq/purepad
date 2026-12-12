//! Playback engine: coordinates the decoder thread and the cpal callback.
//!
//! ```text
//! decoder thread ──► ring buffer ──► cpal callback ──► device
//!        ▲                  ▲
//!        │ seek (mpsc)      │ flush / volume / buffered (atomics)
//!        └──────────── PlayerControl ────────────┘
//! ```

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::{Context, Result};
use cpal::{Device, Stream};
use ringbuf::traits::{Producer, Split};
use ringbuf::HeapRb;

use super::decoder::AudioDecoder;
use super::output::{self, OutputConfig, OutputState};

/// Handle used by the UI to control playback. Cheap to clone.
#[derive(Clone)]
pub struct PlayerControl {
    seek_tx: Sender<f64>,
    position_ms: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    output: Arc<OutputState>,
    duration: Option<f64>,
}

impl PlayerControl {
    /// Seek to an absolute position in seconds.
    pub fn seek(&self, seconds: f64) {
        let seconds = seconds.max(0.0);
        let seconds = match self.duration {
            Some(d) if d > 0.0 => seconds.min(d),
            _ => seconds,
        };
        let _ = self.seek_tx.send(seconds);
    }

    /// Seek relative to the current position.
    pub fn seek_relative(&self, delta: f64) {
        self.seek(self.position() + delta);
    }

    /// Current playback position in seconds.
    pub fn position(&self) -> f64 {
        self.position_ms.load(Ordering::Relaxed) as f64 / 1000.0
    }

    /// Total duration in seconds, if known.
    pub fn duration(&self) -> Option<f64> {
        self.duration
    }

    /// Pause or resume playback.
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
    }

    /// Toggle pause and return the new state.
    pub fn toggle_pause(&self) -> bool {
        let new = !self.is_paused();
        self.set_paused(new);
        new
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    /// Has playback reached the end of the file?
    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Relaxed)
    }

    /// Current linear volume multiplier.
    pub fn volume_multiplier(&self) -> f32 {
        self.output.volume()
    }

    /// Set the linear volume multiplier.
    pub fn set_volume_multiplier(&self, multiplier: f32) {
        self.output
            .set_volume(multiplier.clamp(MIN_VOLUME, MAX_VOLUME));
    }

    /// Adjust the volume by `delta_db` decibels (relative to the current level).
    pub fn adjust_volume_db(&self, delta_db: f32) -> f32 {
        let multiplier = self.volume_multiplier() * 10f32.powf(delta_db / 20.0);
        self.set_volume_multiplier(multiplier);
        self.volume_db()
    }

    /// Current volume level in dB.
    pub fn volume_db(&self) -> f32 {
        20.0 * self.volume_multiplier().log10()
    }
}

/// Lower/upper bounds for the linear volume multiplier (~120 dB range).
const MIN_VOLUME: f32 = 1e-6;
const MAX_VOLUME: f32 = 1e6;

/// Owns the output stream and the decoder thread.
pub struct Player {
    control: PlayerControl,
    _stream: Stream,
    decoder_handle: Option<JoinHandle<()>>,
    shutdown: Arc<AtomicBool>,
}

impl Player {
    /// Start playback. Returns immediately; decoding happens on a worker thread.
    pub fn play(
        mut decoder: AudioDecoder,
        device: &Device,
        out: &OutputConfig,
        start_position: f64,
        gain: f32,
    ) -> Result<Self> {
        let out_rate = out.config.sample_rate.0;
        let out_channels = out.config.channels as usize;

        // Two seconds of audio buffered between decoder and device.
        let capacity = (out_rate as usize * out_channels * 2).max(out_channels * 1024);
        let (producer, consumer) = HeapRb::<f32>::new(capacity).split();

        let output = Arc::new(OutputState::new(gain));
        let position_ms = Arc::new(AtomicU64::new((start_position.max(0.0) * 1000.0) as u64));
        let paused = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let shutdown = Arc::new(AtomicBool::new(false));
        let (seek_tx, seek_rx) = mpsc::channel();

        if start_position > 0.0 {
            decoder.seek(start_position)?;
        }

        // Build the stream on this (main) thread before handing samples to it.
        let stream = output::build_stream(device, out, consumer, output.clone())?;

        let duration = decoder.duration();

        let ctx = DecodeContext {
            decoder,
            producer,
            out_rate,
            out_channels,
            seek_rx,
            position_ms: position_ms.clone(),
            paused: paused.clone(),
            finished: finished.clone(),
            shutdown: shutdown.clone(),
            output: output.clone(),
        };

        let decoder_handle = thread::Builder::new()
            .name("purepad-decoder".into())
            .spawn(move || decode_loop(ctx))
            .context("failed to spawn decoder thread")?;

        let control = PlayerControl {
            seek_tx,
            position_ms,
            paused,
            finished,
            output,
            duration,
        };

        Ok(Self {
            control,
            _stream: stream,
            decoder_handle: Some(decoder_handle),
            shutdown,
        })
    }

    /// A cloneable control handle for the UI.
    pub fn control(&self) -> PlayerControl {
        self.control.clone()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(handle) = self.decoder_handle.take() {
            let _ = handle.join();
        }
    }
}

struct DecodeContext {
    decoder: AudioDecoder,
    producer: ringbuf::HeapProd<f32>,
    out_rate: u32,
    out_channels: usize,
    seek_rx: Receiver<f64>,
    position_ms: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    shutdown: Arc<AtomicBool>,
    output: Arc<OutputState>,
}

fn decode_loop(mut ctx: DecodeContext) {
    let in_rate = ctx.decoder.sample_rate();
    let in_channels = ctx.decoder.channels();
    let mut resampler = Resampler::new(in_channels, in_rate, ctx.out_rate);

    let mut resampled: Vec<f32> = Vec::new();
    let mut converted: Vec<f32> = Vec::new();
    let mut decoder_done = false;
    let mut was_paused = false;

    loop {
        if ctx.shutdown.load(Ordering::Relaxed) {
            break;
        }

        // Drain any pending seek commands.
        loop {
            match ctx.seek_rx.try_recv() {
                Ok(position) => {
                    if let Err(err) = ctx.decoder.seek(position) {
                        log::warn!("seek to {position:.2}s failed: {err:#}");
                    }
                    decoder_done = false;
                    resampler.reset();
                    flush_buffer(&ctx);
                    ctx.position_ms
                        .store((position * 1000.0) as u64, Ordering::Relaxed);
                    ctx.finished.store(false, Ordering::Relaxed);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    ctx.shutdown.store(true, Ordering::Relaxed);
                    break;
                }
            }
        }

        if ctx.shutdown.load(Ordering::Relaxed) {
            break;
        }

        // Pause: stop feeding the device and drop anything already queued.
        let paused = ctx.paused.load(Ordering::Relaxed);
        if paused {
            if !was_paused {
                flush_buffer(&ctx);
                was_paused = true;
            }
            thread::sleep(Duration::from_millis(10));
            continue;
        }
        was_paused = false;

        if decoder_done {
            // Let the queued audio drain before reporting the end.
            if ctx.output.buffered() <= 0 {
                ctx.finished.store(true, Ordering::Relaxed);
            }
            thread::sleep(Duration::from_millis(20));
            continue;
        }

        match ctx.decoder.next_chunk() {
            None => decoder_done = true,
            Some(Ok((samples, start_frame))) => {
                let position = start_frame as f64 / in_rate as f64;
                ctx.position_ms
                    .store((position * 1000.0) as u64, Ordering::Relaxed);

                resampled.clear();
                resampler.process(&samples, &mut resampled);

                converted.clear();
                map_channels(&resampled, in_channels, ctx.out_channels, &mut converted);

                if !push_samples(&mut ctx, &converted) {
                    return;
                }
            }
            Some(Err(err)) => log::warn!("decode error: {err:#}"),
        }
    }
}

/// Push converted samples into the ring buffer, waiting when it is full.
/// Returns false if the engine was shut down while waiting.
fn push_samples(ctx: &mut DecodeContext, samples: &[f32]) -> bool {
    let mut offset = 0;
    while offset < samples.len() {
        if ctx.shutdown.load(Ordering::Relaxed) {
            return false;
        }
        let pushed = ctx.producer.push_slice(&samples[offset..]);
        if pushed == 0 {
            thread::sleep(Duration::from_millis(2));
        } else {
            ctx.output.add_buffered(pushed as i64);
            offset += pushed;
        }
    }
    true
}

/// Ask the realtime callback to drop queued samples, then wait briefly for it.
fn flush_buffer(ctx: &DecodeContext) {
    ctx.output.request_flush();
    let mut waited = 0;
    while ctx.output.flush_pending() && waited < 200 {
        thread::sleep(Duration::from_millis(1));
        waited += 1;
    }
}

/// Linear-interpolation resampler operating on interleaved frames.
struct Resampler {
    channels: usize,
    step: f64,
    /// Global output position, in input-frame units (continues across chunks).
    position: f64,
    /// Global index of the next input frame.
    frame_index: u64,
    previous: Vec<f32>,
    have_previous: bool,
}

impl Resampler {
    fn new(channels: usize, in_rate: u32, out_rate: u32) -> Self {
        let step = if out_rate == 0 {
            1.0
        } else {
            in_rate as f64 / out_rate as f64
        };
        Self {
            channels,
            step: step.max(f64::EPSILON),
            position: 0.0,
            frame_index: 0,
            previous: vec![0.0; channels.max(1)],
            have_previous: false,
        }
    }

    fn reset(&mut self) {
        self.position = 0.0;
        self.frame_index = 0;
        self.have_previous = false;
    }

    fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        let channels = self.channels;
        if channels == 0 || input.is_empty() {
            return;
        }

        // Same rate: straight copy.
        if (self.step - 1.0).abs() < 1e-9 {
            output.extend_from_slice(input);
            self.frame_index += (input.len() / channels) as u64;
            return;
        }

        for current in input.chunks_exact(channels) {
            if !self.have_previous {
                self.previous.copy_from_slice(current);
                self.have_previous = true;
            }

            let lower = self.frame_index as f64 - 1.0;
            let upper = self.frame_index as f64;
            while self.position <= upper {
                let frac = (self.position - lower).clamp(0.0, 1.0) as f32;
                for channel in 0..channels {
                    let value =
                        self.previous[channel] + (current[channel] - self.previous[channel]) * frac;
                    output.push(value);
                }
                self.position += self.step;
            }
            self.previous.copy_from_slice(current);
            self.frame_index += 1;
        }
    }
}

/// Convert interleaved frames from `in_channels` to `out_channels`.
fn map_channels(input: &[f32], in_channels: usize, out_channels: usize, output: &mut Vec<f32>) {
    if in_channels == 0 || out_channels == 0 {
        return;
    }
    if in_channels == out_channels {
        output.extend_from_slice(input);
        return;
    }

    let frames = input.len() / in_channels;
    for frame_index in 0..frames {
        let frame = &input[frame_index * in_channels..(frame_index + 1) * in_channels];
        for channel in 0..out_channels {
            let value = if out_channels == 1 && in_channels > 1 {
                frame.iter().sum::<f32>() / in_channels as f32
            } else {
                frame[channel % in_channels]
            };
            output.push(value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampler_passthrough_when_rates_match() {
        let mut r = Resampler::new(1, 48_000, 48_000);
        let mut out = Vec::new();
        r.process(&[1.0, 2.0, 3.0, 4.0], &mut out);
        assert_eq!(out, vec![1.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn resampler_downsamples_by_two() {
        let mut r = Resampler::new(1, 4, 2);
        let mut out = Vec::new();
        r.process(&[0.0, 1.0, 2.0, 3.0, 4.0, 5.0], &mut out);
        assert_eq!(out, vec![0.0, 2.0, 4.0]);
    }

    #[test]
    fn resampler_upsamples_by_two() {
        let mut r = Resampler::new(1, 2, 4);
        let mut out = Vec::new();
        r.process(&[0.0, 1.0], &mut out);
        assert_eq!(out, vec![0.0, 0.5, 1.0]);
    }

    #[test]
    fn resampler_is_continuous_across_chunks() {
        let mut whole = Resampler::new(1, 2, 4);
        let mut whole_out = Vec::new();
        whole.process(&[0.0, 1.0, 2.0, 3.0], &mut whole_out);

        let mut chunked = Resampler::new(1, 2, 4);
        let mut chunked_out = Vec::new();
        chunked.process(&[0.0, 1.0], &mut chunked_out);
        chunked.process(&[2.0, 3.0], &mut chunked_out);

        assert_eq!(whole_out, chunked_out);
    }

    #[test]
    fn maps_mono_to_stereo() {
        let mut out = Vec::new();
        map_channels(&[0.5, -0.5], 1, 2, &mut out);
        assert_eq!(out, vec![0.5, 0.5, -0.5, -0.5]);
    }

    #[test]
    fn maps_stereo_to_mono_by_averaging() {
        let mut out = Vec::new();
        map_channels(&[1.0, 0.0, 0.5, 0.5], 2, 1, &mut out);
        assert_eq!(out, vec![0.5, 0.5]);
    }
}
