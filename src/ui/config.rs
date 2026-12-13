//! Config-state callbacks: device refresh, analysis and starting playback.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use log::warn;
use slint::ComponentHandle;

use crate::audio::decoder::AudioDecoder;
use crate::audio::player::{Player, PlayerControl};
use crate::audio::{normalize, output};
use crate::cli::{self, Cli};

use super::helpers::{format_time, resolve_device};
use super::{optional_db, MainWindow};

/// Wire refresh, analyze and play.
pub fn wire(
    window: &MainWindow,
    player_cell: &Rc<RefCell<Option<PlayerControl>>>,
    duration_cell: &Rc<RefCell<Option<f64>>>,
    cli: &Cli,
) {
    wire_refresh(window);
    wire_analyze(window);
    wire_play(window, player_cell, duration_cell);
    preselect_file(window, cli);
}

/// Pre-fill the fields from the CLI (all editable afterwards).
fn preselect_file(window: &MainWindow, cli: &Cli) {
    if let Some(ref file) = cli.file {
        window.set_file_path(file.display().to_string().into());
    }
    window.set_device_name(cli.device.clone().into());
    if let Some(ref seek) = cli.seek {
        window.set_initial_seek_text(seek.clone().into());
    }
    if let Some(v) = cli.volume_db {
        window.set_target_volume_text(format!("{v:.1}").into());
    }
    window.set_status_text("Ready. Fill in file path and press Play.".into());
}

/// List the real output devices exposed by cpal.
fn wire_refresh(window: &MainWindow) {
    let win_weak = window.as_weak();
    window.on_refresh_devices(move || {
        let devices = output::list_output_devices();
        let list = if devices.is_empty() {
            "(none)".to_string()
        } else {
            devices.join(", ")
        };
        win_weak
            .upgrade_in_event_loop(move |w| {
                w.set_available_devices(list.into());
                w.set_status_text("Device list refreshed.".into());
            })
            .ok();
    });
}

/// Analyze the file without playing it.
fn wire_analyze(window: &MainWindow) {
    let win_weak = window.as_weak();
    window.on_analyze_clicked(move || {
        let Some(w) = win_weak.upgrade() else {
            return;
        };
        let file_path = w.get_file_path().to_string();
        if file_path.is_empty() {
            w.set_status_text("Error: no file specified.".into());
            return;
        }
        let mut decoder = match AudioDecoder::open(Path::new(&file_path)) {
            Ok(d) => d,
            Err(e) => {
                w.set_status_text(format!("Error: {e:#}").into());
                return;
            }
        };
        match normalize::analyze(&mut decoder) {
            Ok(info) => {
                w.set_peak_db(format!("{:.1} dBFS", info.peak_db).into());
                w.set_rms_db(format!("{:.1} dBFS", info.rms_db).into());
                w.set_time_total(format_time(info.duration).into());
                w.set_status_text(
                    format!(
                        "Analysis complete: {:.1}s, peak {:.1} dBFS. Ready to play.",
                        info.duration, info.peak_db
                    )
                    .into(),
                );
            }
            Err(e) => w.set_status_text(format!("Analysis error: {e:#}").into()),
        }
    });
}

/// Open decoder → resolve device → normalize → seek → start player.
fn wire_play(
    window: &MainWindow,
    player_cell: &Rc<RefCell<Option<PlayerControl>>>,
    duration_cell: &Rc<RefCell<Option<f64>>>,
) {
    let pc = player_cell.clone();
    let dc = duration_cell.clone();
    let win_weak = window.as_weak();
    window.on_play_clicked(move || {
        let Some(w) = win_weak.upgrade() else {
            return;
        };

        let file_path = w.get_file_path().to_string();
        if file_path.is_empty() {
            w.set_status_text("Error: no file specified.".into());
            return;
        }
        let mut decoder = match AudioDecoder::open(Path::new(&file_path)) {
            Ok(d) => d,
            Err(e) => {
                w.set_status_text(format!("Error opening file: {e:#}").into());
                return;
            }
        };

        let device = match resolve_device(&w.get_device_name()) {
            Ok(d) => d,
            Err(e) => {
                w.set_status_text(format!("Error: {e:#}").into());
                return;
            }
        };
        let out = match output::select_config(&device, decoder.sample_rate(), decoder.channels()) {
            Ok(c) => c,
            Err(e) => {
                w.set_status_text(format!("Error: {e:#}").into());
                return;
            }
        };

        let (gain, peak_db, rms_db) = match normalization_gain(&mut decoder, &w) {
            Ok(result) => result,
            Err(status) => {
                w.set_status_text(status.into());
                return;
            }
        };

        let start_pos = match initial_seek(&decoder, &w) {
            Ok(pos) => pos,
            Err(status) => {
                w.set_status_text(status.into());
                return;
            }
        };

        let player = match Player::play(decoder, &device, &out, start_pos, gain) {
            Ok(p) => p,
            Err(e) => {
                w.set_status_text(format!("Error starting playback: {e:#}").into());
                return;
            }
        };
        let control = player.control();
        *dc.borrow_mut() = control.duration();
        *pc.borrow_mut() = Some(control);

        w.set_ui_state("playing".into());
        w.set_paused(false);
        w.set_peak_db(optional_db(peak_db).into());
        w.set_rms_db(optional_db(rms_db).into());
        w.set_gain_db(format!("{:+.1} dB", normalize::linear_to_db(gain)).into());
        w.set_status_text("Playing...".into());

        // Keep the Player (and its cpal Stream) alive for the session.
        std::mem::forget(player);
    });
}

/// Apply the optional target volume. Returns gain plus peak/RMS if analyzed.
fn normalization_gain(
    decoder: &mut AudioDecoder,
    w: &MainWindow,
) -> Result<(f32, Option<f32>, Option<f32>), String> {
    let target_text = w.get_target_volume_text().to_string();
    if target_text.trim().is_empty() {
        return Ok((1.0, None, None));
    }
    let target_db = target_text
        .trim()
        .parse::<f32>()
        .map_err(|_| "Invalid target volume. Use e.g. -6.0".to_string())?;
    let info = normalize::analyze(decoder).map_err(|e| format!("Analysis error: {e:#}"))?;
    let target = normalize::clamp_target(target_db, &info);
    let gain = normalize::gain_for_target(&info, target);
    let gain_db = normalize::linear_to_db(gain);
    if gain_db > normalize::MAX_GAIN_DB {
        warn!("gain of {gain_db:+.1} dB is unusually large");
    }
    let _ = decoder.seek(0.0);
    Ok((gain, Some(info.peak_db), Some(info.rms_db)))
}

/// Parse the optional initial seek, clamped to the file duration.
fn initial_seek(decoder: &AudioDecoder, w: &MainWindow) -> Result<f64, String> {
    let seek_text = w.get_initial_seek_text().to_string();
    if seek_text.trim().is_empty() {
        return Ok(0.0);
    }
    let seconds = cli::parse_duration(&seek_text).map_err(|e| format!("Invalid seek: {e}"))?;
    Ok(match decoder.duration() {
        Some(dur) if dur > 0.0 => seconds.min(dur),
        _ => seconds,
    })
}
