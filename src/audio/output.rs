//! Audio output through cpal, fed from a lock-free ring buffer.
//!
//! The realtime callback only reads from the ring buffer, applies a linear
//! volume multiplier and writes to the device. It never allocates after the
//! first invocation and never blocks.

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
use std::sync::Arc;

use anyhow::{anyhow, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
use ringbuf::traits::Consumer;
use ringbuf::HeapCons;

/// State shared between the producer (decoder thread) and the realtime
/// callback.
pub struct OutputState {
    /// Linear volume multiplier stored as `f32` bits.
    volume: AtomicU32,
    /// Number of samples currently sitting in the ring buffer.
    buffered: AtomicI64,
    /// Set by the producer to request a buffer flush (used on seek).
    flush: AtomicBool,
}

impl OutputState {
    pub fn new(volume: f32) -> Self {
        Self {
            volume: AtomicU32::new(volume.to_bits()),
            buffered: AtomicI64::new(0),
            flush: AtomicBool::new(false),
        }
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
    }

    pub fn set_volume(&self, volume: f32) {
        self.volume.store(volume.to_bits(), Ordering::Relaxed);
    }

    pub fn buffered(&self) -> i64 {
        self.buffered.load(Ordering::Relaxed)
    }

    pub fn add_buffered(&self, delta: i64) {
        self.buffered.fetch_add(delta, Ordering::Relaxed);
    }

    pub fn request_flush(&self) {
        self.flush.store(true, Ordering::Release);
    }

    /// Returns true while a flush is still pending.
    pub fn flush_pending(&self) -> bool {
        self.flush.load(Ordering::Acquire)
    }
}

/// Chosen output stream format for a device.
pub struct OutputConfig {
    pub config: StreamConfig,
    pub sample_format: SampleFormat,
}

/// List the names of all available output devices.
pub fn list_output_devices() -> Vec<String> {
    let host = cpal::default_host();
    match host.output_devices() {
        Ok(devices) => devices.filter_map(|d| d.name().ok()).collect(),
        Err(_) => Vec::new(),
    }
}

/// The system default output device.
pub fn default_device() -> Option<Device> {
    cpal::default_host().default_output_device()
}

/// Find an output device by (case-insensitive) partial name match.
pub fn find_device(name: &str) -> Option<Device> {
    let needle = name.to_lowercase();
    let devices = cpal::default_host().output_devices().ok()?;
    devices.into_iter().find(|device| {
        device
            .name()
            .map(|n| n.to_lowercase().contains(&needle))
            .unwrap_or(false)
    })
}

/// Pick a stream config for the device, preferring one that already matches
/// the file's sample rate and uses `f32` samples.
pub fn select_config(device: &Device, sample_rate: u32, _channels: usize) -> Result<OutputConfig> {
    if let Ok(ranges) = device.supported_output_configs() {
        let mut best: Option<cpal::SupportedStreamConfigRange> = None;
        for range in ranges {
            let rate_matches = range.min_sample_rate().0 <= sample_rate
                && sample_rate <= range.max_sample_rate().0;
            if !rate_matches {
                continue;
            }
            let is_f32 = range.sample_format() == SampleFormat::F32;
            let replace = match &best {
                None => true,
                Some(current) => is_f32 && current.sample_format() != SampleFormat::F32,
            };
            if replace {
                best = Some(range);
            }
        }
        if let Some(range) = best {
            let chosen = range.with_sample_rate(cpal::SampleRate(sample_rate));
            return Ok(OutputConfig {
                config: chosen.config(),
                sample_format: chosen.sample_format(),
            });
        }
    }

    let default = device
        .default_output_config()
        .context("device has no default output config")?;
    Ok(OutputConfig {
        config: default.config(),
        sample_format: default.sample_format(),
    })
}

/// Build and start an output stream that pulls samples from `consumer`.
pub fn build_stream(
    device: &Device,
    out: &OutputConfig,
    consumer: HeapCons<f32>,
    state: Arc<OutputState>,
) -> Result<Stream> {
    match out.sample_format {
        SampleFormat::F32 => build_typed::<f32>(device, &out.config, consumer, state),
        SampleFormat::I16 => build_typed::<i16>(device, &out.config, consumer, state),
        SampleFormat::U16 => build_typed::<u16>(device, &out.config, consumer, state),
        SampleFormat::I32 => build_typed::<i32>(device, &out.config, consumer, state),
        SampleFormat::U32 => build_typed::<u32>(device, &out.config, consumer, state),
        SampleFormat::I8 => build_typed::<i8>(device, &out.config, consumer, state),
        SampleFormat::U8 => build_typed::<u8>(device, &out.config, consumer, state),
        SampleFormat::F64 => build_typed::<f64>(device, &out.config, consumer, state),
        other => Err(anyhow!("unsupported sample format: {other:?}")),
    }
}

fn build_typed<T>(
    device: &Device,
    config: &StreamConfig,
    mut consumer: HeapCons<f32>,
    state: Arc<OutputState>,
) -> Result<Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let mut scratch: Vec<f32> = Vec::new();
    let err_fn = |err| log::error!("output stream error: {err}");

    let stream = device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                if scratch.len() != data.len() {
                    scratch.resize(data.len(), 0.0);
                }

                // A seek asked us to drop whatever is still queued.
                if state.flush.swap(false, Ordering::AcqRel) {
                    let mut drained = 0usize;
                    loop {
                        let n = consumer.pop_slice(&mut scratch);
                        drained += n;
                        if n < scratch.len() {
                            break;
                        }
                    }
                    state.buffered.fetch_sub(drained as i64, Ordering::Relaxed);
                }

                let n = consumer.pop_slice(&mut scratch);
                state.buffered.fetch_sub(n as i64, Ordering::Relaxed);

                // Underrun: pad the rest of the buffer with silence.
                for sample in &mut scratch[n..] {
                    *sample = 0.0;
                }

                let volume = state.volume();
                for (out, sample) in data.iter_mut().zip(scratch.iter()) {
                    *out = T::from_sample(*sample * volume);
                }
            },
            err_fn,
            None,
        )
        .context("failed to build output stream")?;

    stream.play().context("failed to start output stream")?;
    Ok(stream)
}
