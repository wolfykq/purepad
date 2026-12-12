//! Peak/RMS loudness analysis and linear gain calculation.
//!
//! Digital audio works in dBFS, where `0 dBFS` is full scale. The "120 dB"
//! from the requirements is a control *range*, not an absolute level, so the
//! target is clamped to `[-120, 0]` dBFS.

use anyhow::Result;

use super::decoder::AudioDecoder;

/// Lowest allowed target level (dBFS).
pub const MIN_TARGET_DB: f32 = -120.0;
/// Highest allowed target level (dBFS).
pub const MAX_TARGET_DB: f32 = 0.0;
/// Level reported for (near) silent files.
pub const SILENCE_DB: f32 = -120.0;
/// Boost above this is considered suspicious and triggers a warning.
pub const MAX_GAIN_DB: f32 = 40.0;

/// Loudness measurements of a decoded file.
#[derive(Debug, Clone, Copy)]
pub struct LoudnessInfo {
    /// Peak level in dBFS.
    pub peak_db: f32,
    /// RMS level in dBFS.
    pub rms_db: f32,
    /// Duration in seconds.
    pub duration: f64,
}

/// Analyze an audio file for loudness without storing its samples.
///
/// This decodes the whole stream, so the decoder is left at the end of the
/// file; call `AudioDecoder::seek(0.0)` afterwards to play from the start.
pub fn analyze(decoder: &mut AudioDecoder) -> Result<LoudnessInfo> {
    let channels = decoder.channels().max(1) as u64;
    let sample_rate = decoder.sample_rate() as f64;

    let mut max_abs = 0.0f32;
    let mut rms_sum = 0.0f64;
    let mut sample_count = 0u64;
    let mut frame_count = 0u64;

    while let Some(chunk) = decoder.next_chunk() {
        let (samples, _start_frame) = chunk?;
        frame_count += samples.len() as u64 / channels;
        for &sample in &samples {
            let abs = sample.abs();
            if abs > max_abs {
                max_abs = abs;
            }
            rms_sum += (sample as f64) * (sample as f64);
        }
        sample_count += samples.len() as u64;
    }

    let peak_db = if max_abs > 0.0 {
        linear_to_db(max_abs)
    } else {
        SILENCE_DB
    };
    let rms = if sample_count > 0 {
        (rms_sum / sample_count as f64).sqrt() as f32
    } else {
        0.0
    };
    let rms_db = if rms > 0.0 {
        linear_to_db(rms)
    } else {
        SILENCE_DB
    };
    let duration = if sample_rate > 0.0 {
        frame_count as f64 / sample_rate
    } else {
        0.0
    };

    Ok(LoudnessInfo {
        peak_db,
        rms_db,
        duration,
    })
}

/// Clamp a requested target level to the safe `[-120, 0]` dBFS range.
pub fn clamp_target(target_db: f32, _info: &LoudnessInfo) -> f32 {
    if target_db.is_nan() {
        MAX_TARGET_DB
    } else {
        target_db.clamp(MIN_TARGET_DB, MAX_TARGET_DB)
    }
}

/// Linear gain multiplier needed to bring `info`'s peak up/down to `target_db`.
///
/// A negative result attenuates; a positive one boosts (never clipped here).
pub fn gain_for_target(info: &LoudnessInfo, target_db: f32) -> f32 {
    db_to_linear(target_db - info.peak_db)
}

/// Convert a linear amplitude to decibels.
pub fn linear_to_db(linear: f32) -> f32 {
    20.0 * linear.log10()
}

/// Convert decibels to a linear amplitude.
pub fn db_to_linear(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_round_trip() {
        assert!((db_to_linear(0.0) - 1.0).abs() < 1e-6);
        assert!((db_to_linear(20.0) - 10.0).abs() < 1e-4);
        assert!((db_to_linear(-20.0) - 0.1).abs() < 1e-6);
        assert!((linear_to_db(1.0)).abs() < 1e-6);
    }

    #[test]
    fn gain_boosts_quiet_files() {
        let info = LoudnessInfo {
            peak_db: -6.0,
            rms_db: -18.0,
            duration: 1.0,
        };
        let gain = gain_for_target(&info, 0.0);
        assert!((gain - 1.9953).abs() < 1e-3, "gain = {gain}");
    }

    #[test]
    fn gain_attenuates_loud_files() {
        let info = LoudnessInfo {
            peak_db: -3.0,
            rms_db: -12.0,
            duration: 1.0,
        };
        let gain = gain_for_target(&info, -6.0);
        assert!((gain - 0.7079).abs() < 1e-3, "gain = {gain}");
    }

    #[test]
    fn target_is_clamped() {
        let info = LoudnessInfo {
            peak_db: -6.0,
            rms_db: -18.0,
            duration: 1.0,
        };
        assert_eq!(clamp_target(5.0, &info), 0.0);
        assert_eq!(clamp_target(-500.0, &info), -120.0);
        assert_eq!(clamp_target(-6.0, &info), -6.0);
    }
}
