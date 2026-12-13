//! Small helpers shared by the Slint glue.

use anyhow::{anyhow, Result};

use crate::audio::output;

/// Lowest volume the slider can select (dB).
pub const MIN_VOLUME_DB: f32 = -24.0;
/// Highest volume the slider can select (dB).
pub const MAX_VOLUME_DB: f32 = 24.0;

/// Format seconds as `MM:SS`.
pub fn format_time(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

/// Map the 0.0 .. 1.0 slider range to a dB level (0.5 is 0 dB).
pub fn slider_to_db(position: f32) -> f32 {
    MIN_VOLUME_DB + position.clamp(0.0, 1.0) * (MAX_VOLUME_DB - MIN_VOLUME_DB)
}

/// Map a dB level to the 0.0 .. 1.0 slider range.
pub fn db_to_slider(db: f32) -> f32 {
    ((db - MIN_VOLUME_DB) / (MAX_VOLUME_DB - MIN_VOLUME_DB)).clamp(0.0, 1.0)
}

/// Convert a dB level to a linear amplitude multiplier.
pub fn db_to_linear(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// Resolve an output device from a UI value ("default" or a partial name).
pub fn resolve_device(name: &str) -> Result<cpal::Device> {
    if name == "default" {
        return output::default_device().ok_or_else(|| anyhow!("no default output device found"));
    }
    if let Some(device) = output::find_device(name) {
        return Ok(device);
    }
    let available = output::list_output_devices();
    let list = if available.is_empty() {
        "(none)".to_string()
    } else {
        available.join(", ")
    };
    Err(anyhow!(
        "output device not found: '{name}'\navailable devices: {list}"
    ))
}
