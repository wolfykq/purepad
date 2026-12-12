//! Slint GUI glue: connects the window to the audio backend.
//!
//! All callbacks run on the main thread (the Slint event loop), so they operate
//! on cheap clones of [`PlayerControl`], which is internally synchronized.

use std::time::Duration;

use anyhow::Result;
use slint::{ComponentHandle, Timer, TimerMode};

use crate::audio::output;
use crate::audio::player::PlayerControl;
use crate::cli::Cli;

slint::include_modules!();

// Volume slider range (dB). 0 dB sits near the right end of the track.
const MIN_VOLUME_DB: f32 = -60.0;
const MAX_VOLUME_DB: f32 = 12.0;

/// Build the window, wire every callback and run the Slint event loop.
pub fn run_gui(player: PlayerControl, peak_db: Option<f32>, cli: &Cli) -> Result<()> {
    let window = MainWindow::new()?;

    // --- Initial property values from the CLI and the player ---
    window.set_file_path(cli.file.display().to_string().into());
    window.set_device_name(cli.device.clone().into());
    window.set_peak_db(
        peak_db
            .map(|db| format!("{db:.1} dBFS"))
            .unwrap_or_else(|| "--.- dBFS".to_string())
            .into(),
    );
    window.set_time_total(
        player
            .duration()
            .map(format_time)
            .unwrap_or_else(|| "--:--".to_string())
            .into(),
    );
    window.set_time_current(format_time(player.position()).into());
    set_volume(&window, player.volume_db());

    // Playback starts immediately, so reflect the real state.
    let playing = !player.is_paused();
    window.set_playing(playing);
    window.set_status_text(if playing { "Playing…" } else { "Paused" }.into());

    // --- Play / pause ---
    {
        let player = player.clone();
        let window_weak = window.as_weak();
        window.on_play_clicked(move || {
            player.set_paused(false);
            window_weak
                .upgrade_in_event_loop(|w| {
                    w.set_playing(true);
                    w.set_status_text("Playing…".into());
                })
                .ok();
        });
    }
    {
        let player = player.clone();
        let window_weak = window.as_weak();
        window.on_pause_clicked(move || {
            player.set_paused(true);
            window_weak
                .upgrade_in_event_loop(|w| {
                    w.set_playing(false);
                    w.set_status_text("Paused".into());
                })
                .ok();
        });
    }

    // --- Toggle play/pause (Space bar) ---
    {
        let player = player.clone();
        let window_weak = window.as_weak();
        window.on_toggle_playback(move || {
            let paused = player.toggle_pause();
            window_weak
                .upgrade_in_event_loop(move |w| {
                    w.set_playing(!paused);
                    w.set_status_text(if paused { "Paused" } else { "Playing…" }.into());
                })
                .ok();
        });
    }

    // --- Seek relative (±5 s buttons) ---
    {
        let player = player.clone();
        window.on_seek_relative(move |delta| player.seek_relative(delta as f64));
    }

    // --- Seek to a fraction of the track (position slider, on release) ---
    {
        let player = player.clone();
        window.on_seek_from_slider(move |fraction| {
            if let Some(duration) = player.duration() {
                let target = (fraction as f64 * duration).clamp(0.0, duration);
                player.seek(target);
            }
        });
    }

    // --- Volume slider moved: read the new value and apply it ---
    {
        let player = player.clone();
        let window_weak = window.as_weak();
        window.on_adjust_volume_from_slider(move || {
            let Some(w) = window_weak.upgrade() else {
                return;
            };
            let target_db = slider_to_db(w.get_volume_slider());
            player.set_volume_multiplier(db_to_linear(target_db));
            w.set_volume_db(format!("{target_db:+.1} dB").into());
        });
    }

    // --- Adjust volume by a dB delta (Up/Down keys) ---
    {
        let player = player.clone();
        let window_weak = window.as_weak();
        window.on_adjust_volume_db(move |delta| {
            let new_db = player.adjust_volume_db(delta);
            window_weak
                .upgrade_in_event_loop(move |w| set_volume(&w, new_db))
                .ok();
        });
    }

    // --- Reset volume to 0 dB ---
    {
        let player = player.clone();
        let window_weak = window.as_weak();
        window.on_reset_volume(move || {
            player.set_volume_multiplier(1.0);
            window_weak
                .upgrade_in_event_loop(|w| set_volume(&w, 0.0))
                .ok();
        });
    }

    // --- Refresh the list of real output devices (no virtual devices) ---
    {
        let window_weak = window.as_weak();
        window.on_device_refresh(move || {
            let devices = output::list_output_devices();
            let list = if devices.is_empty() {
                "(none)".to_string()
            } else {
                devices.join(", ")
            };
            window_weak
                .upgrade_in_event_loop(move |w| {
                    w.set_status_text(format!("Devices: {list}").into());
                })
                .ok();
        });
    }

    // --- Escape quits by hiding the window (which ends the event loop) ---
    {
        let window_weak = window.as_weak();
        window.on_request_quit(move || {
            if let Some(w) = window_weak.upgrade() {
                let _ = w.hide();
            }
        });
    }

    // --- Title-bar close button: hide the window instead of ignoring it ---
    window
        .window()
        .on_close_requested(|| slint::CloseRequestResponse::HideWindow);

    // --- Periodic position updater (100 ms) ---
    let timer = Timer::default();
    {
        let player = player.clone();
        let duration = player.duration();
        let window_weak = window.as_weak();
        timer.start(TimerMode::Repeated, Duration::from_millis(100), move || {
            let position = player.position();
            let finished = player.is_finished();
            window_weak
                .upgrade_in_event_loop(move |w| {
                    w.set_time_current(format_time(position).into());
                    if let Some(total) = duration {
                        if total > 0.0 {
                            w.set_progress((position / total).clamp(0.0, 1.0) as f32);
                        }
                    }
                    if finished {
                        w.set_playing(false);
                        w.set_status_text("Finished".into());
                    }
                })
                .ok();
        });
    }

    // The timer lives until `run` returns; dropping it here stops the updates.
    window.run()?;
    drop(timer);

    Ok(())
}

/// Write the volume (as dB) to both the label and the slider.
fn set_volume(window: &MainWindow, db: f32) {
    window.set_volume_db(format!("{db:+.1} dB").into());
    window.set_volume_slider(db_to_slider(db));
}

/// Map a dB level to the 0.0 .. 1.0 slider range.
fn db_to_slider(db: f32) -> f32 {
    ((db - MIN_VOLUME_DB) / (MAX_VOLUME_DB - MIN_VOLUME_DB)).clamp(0.0, 1.0)
}

/// Map the 0.0 .. 1.0 slider range back to a dB level.
fn slider_to_db(position: f32) -> f32 {
    MIN_VOLUME_DB + position.clamp(0.0, 1.0) * (MAX_VOLUME_DB - MIN_VOLUME_DB)
}

/// Convert a dB level to a linear amplitude multiplier.
fn db_to_linear(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

fn format_time(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

#[cfg(test)]
mod tests {
    use super::{db_to_linear, db_to_slider, format_time, slider_to_db};

    #[test]
    fn formats_time() {
        assert_eq!(format_time(0.0), "00:00");
        assert_eq!(format_time(90.0), "01:30");
        assert_eq!(format_time(3599.0), "59:59");
    }

    #[test]
    fn volume_slider_round_trips() {
        for db in [-60.0f32, -24.0, 0.0, 12.0] {
            let round_tripped = slider_to_db(db_to_slider(db));
            assert!((round_tripped - db).abs() < 0.01, "{db} -> {round_tripped}");
        }
    }

    #[test]
    fn zero_db_has_unit_multiplier() {
        assert!((db_to_linear(0.0) - 1.0).abs() < 1e-6);
    }
}
