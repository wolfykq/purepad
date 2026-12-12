//! purepad — play an audio file to any output device.

mod audio;
mod cli;
// NOTE: `tui` is kept on disk as a reference for the control logic but is no
// longer compiled; the Slint GUI replaces it (see src/ui.rs).
// mod tui;

use std::time::Duration;

use anyhow::{anyhow, Result};
use clap::Parser;

use audio::decoder::AudioDecoder;
use audio::player::Player;
use audio::{normalize, output};
use cli::Cli;

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    if let Err(err) = run() {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();

    // 1. Open the file and detect its format.
    let mut decoder = AudioDecoder::open(&cli.file)?;

    // 2. Resolve the output device and a matching stream config.
    let device = resolve_device(&cli.device)?;
    let out = output::select_config(&device, decoder.sample_rate(), decoder.channels())?;

    // 3. Optional peak normalization: one analysis pass, then rewind.
    let (gain, peak_db) = if let Some(target_db) = cli.volume_db {
        let info = normalize::analyze(&mut decoder)?;
        let target = normalize::clamp_target(target_db, &info);
        let gain = normalize::gain_for_target(&info, target);
        let gain_db = normalize::linear_to_db(gain);
        if gain_db > normalize::MAX_GAIN_DB {
            eprintln!("warning: gain of {gain_db:+.1} dB is unusually large (very quiet file?)");
        }
        println!(
            "Analyzed {:.1}s: peak {:.1} dBFS, rms {:.1} dBFS -> target {:.1} dBFS -> gain {gain_db:+.1} dB",
            info.duration, info.peak_db, info.rms_db, target
        );
        decoder.seek(0.0)?;
        (gain, Some(info.peak_db))
    } else {
        (1.0, None)
    };

    // 4. Starting position (clamped to the known duration).
    let start_position = cli
        .seek
        .as_deref()
        .map(cli::parse_duration)
        .transpose()
        .map_err(|err| anyhow!(err))?;
    let mut start_position = start_position.unwrap_or(0.0);
    if let Some(duration) = decoder.duration() {
        if duration > 0.0 {
            start_position = start_position.min(duration);
        }
    }

    // 5. Start playback and wait for it to finish.
    let player = Player::play(decoder, &device, &out, start_position, gain)?;

    // TODO: remove after the Slint UI is wired up.
    let _ = peak_db;
    while !player.control().is_finished() {
        std::thread::sleep(Duration::from_millis(100));
    }

    Ok(())
}

/// Resolve an output device from the CLI value ("default" or a partial name).
fn resolve_device(name: &str) -> Result<cpal::Device> {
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
