//! Command-line interface definition and helpers.
//!
//! Every argument is optional: the GUI can be filled in at runtime, and the
//! flags only pre-fill the corresponding fields.

use std::path::PathBuf;

use clap::Parser;

/// Play an audio file to any output device with interactive seek and volume control.
#[derive(Debug, Parser)]
#[command(
    name = "purepad",
    about = "Play an audio file to an output device of your choice",
    version
)]
pub struct Cli {
    /// Path to the audio file (optional — can be set in the GUI).
    pub file: Option<PathBuf>,

    /// Output device name or partial match (e.g. "hdmi", "headphones", "usb").
    /// Use "default" for the system default device.
    #[arg(short, long, default_value = "default")]
    pub device: String,

    /// Target volume in dBFS (peak normalization, 0 = 0 dBFS).
    ///
    /// If not set, the file is played at its original volume.
    #[arg(short, long, value_name = "DB", allow_negative_numbers = true)]
    pub volume_db: Option<f32>,

    /// Seek to this position before starting (e.g. "1:30", "90").
    #[arg(short, long)]
    pub seek: Option<String>,
}

/// Parse `"1:30"` → 90 seconds, `"45"` → 45 seconds.
pub fn parse_duration(s: &str) -> Result<f64, String> {
    let s = s.trim();
    let seconds = match s.split_once(':') {
        Some((minutes, seconds)) => {
            let minutes: f64 = minutes
                .trim()
                .parse()
                .map_err(|_| format!("invalid minutes in '{s}'"))?;
            let seconds: f64 = seconds
                .trim()
                .parse()
                .map_err(|_| format!("invalid seconds in '{s}'"))?;
            minutes * 60.0 + seconds
        }
        None => s.parse().map_err(|_| format!("invalid seconds in '{s}'"))?,
    };

    if !seconds.is_finite() || seconds < 0.0 {
        return Err(format!("invalid duration '{s}'"));
    }

    Ok(seconds)
}

#[cfg(test)]
mod tests {
    use super::parse_duration;

    #[test]
    fn parses_plain_seconds() {
        assert_eq!(parse_duration("45").unwrap(), 45.0);
        assert_eq!(parse_duration("12.5").unwrap(), 12.5);
    }

    #[test]
    fn parses_minutes_and_seconds() {
        assert_eq!(parse_duration("1:30").unwrap(), 90.0);
        assert_eq!(parse_duration("0:05").unwrap(), 5.0);
        assert_eq!(parse_duration("10:00").unwrap(), 600.0);
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse_duration("abc").is_err());
        assert!(parse_duration("1:xx").is_err());
        assert!(parse_duration("-5").is_err());
    }
}
