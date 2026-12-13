//! Playing-state callbacks: pause, stop, seek, volume and the position timer.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::{CloseRequestResponse, ComponentHandle, Timer, TimerMode};

use crate::audio::player::PlayerControl;

use super::helpers::{db_to_linear, db_to_slider, format_time, slider_to_db};
use super::MainWindow;

/// Wire pause, stop, seek and volume.
pub fn wire(
    window: &MainWindow,
    player_cell: &Rc<RefCell<Option<PlayerControl>>>,
    duration_cell: &Rc<RefCell<Option<f64>>>,
) {
    wire_pause(window, player_cell);
    wire_stop(window, player_cell, duration_cell);
    wire_seek(window, player_cell);
    wire_volume(window, player_cell);
}

fn wire_pause(window: &MainWindow, player_cell: &Rc<RefCell<Option<PlayerControl>>>) {
    let pc = player_cell.clone();
    let win_weak = window.as_weak();
    window.on_pause_clicked(move || {
        let new_paused = if let Some(control) = pc.borrow().as_ref() {
            control.toggle_pause()
        } else {
            return;
        };
        win_weak
            .upgrade_in_event_loop(move |w| {
                w.set_paused(new_paused);
                w.set_status_text(if new_paused {
                    "Paused".into()
                } else {
                    "Playing...".into()
                });
            })
            .ok();
    });
}

fn wire_stop(
    window: &MainWindow,
    player_cell: &Rc<RefCell<Option<PlayerControl>>>,
    duration_cell: &Rc<RefCell<Option<f64>>>,
) {
    let pc = player_cell.clone();
    let dc = duration_cell.clone();
    let win_weak = window.as_weak();
    window.on_stop_clicked(move || {
        *pc.borrow_mut() = None;
        *dc.borrow_mut() = None;
        win_weak
            .upgrade_in_event_loop(move |w| {
                w.set_ui_state("config".into());
                w.set_paused(false);
                w.set_progress(0.0);
                w.set_time_current("00:00".into());
                w.set_status_text("Stopped. Ready.".into());
            })
            .ok();
    });
}

fn wire_seek(window: &MainWindow, player_cell: &Rc<RefCell<Option<PlayerControl>>>) {
    {
        let pc = player_cell.clone();
        window.on_seek_relative(move |delta| {
            if let Some(control) = pc.borrow().as_ref() {
                control.seek_relative(delta as f64);
            }
        });
    }
    {
        // `changed` fires on every pixel of the drag. Store the target and
        // seek only once the user stops moving the slider for 150 ms.
        let pc = player_cell.clone();
        let pending_seek: Rc<RefCell<Option<f64>>> = Rc::new(RefCell::new(None));
        let seek_timer = Rc::new(Timer::default());
        window.on_seek_absolute(move |fraction| {
            let dur = match pc.borrow().as_ref().and_then(|c| c.duration()) {
                Some(d) if d > 0.0 => d,
                _ => return,
            };
            *pending_seek.borrow_mut() = Some((fraction as f64 * dur).clamp(0.0, dur));

            let pc = pc.clone();
            let pending_seek = pending_seek.clone();
            seek_timer.start(TimerMode::SingleShot, Duration::from_millis(150), move || {
                if let Some(target) = pending_seek.borrow_mut().take() {
                    if let Some(control) = pc.borrow().as_ref() {
                        if (target - control.position()).abs() > 1.0 {
                            control.seek(target);
                        }
                    }
                }
            });
        });
    }
}

fn wire_volume(window: &MainWindow, player_cell: &Rc<RefCell<Option<PlayerControl>>>) {
    {
        let pc = player_cell.clone();
        let win_weak = window.as_weak();
        window.on_adjust_volume_from_slider(move || {
            let Some(w) = win_weak.upgrade() else {
                return;
            };
            let target_db = slider_to_db(w.get_volume_slider());
            if let Some(control) = pc.borrow().as_ref() {
                control.set_volume_multiplier(db_to_linear(target_db));
            }
            w.set_volume_db(format!("{target_db:+.1} dB").into());
        });
    }
    {
        let pc = player_cell.clone();
        let win_weak = window.as_weak();
        window.on_adjust_volume_db(move |delta| {
            let new_db = if let Some(control) = pc.borrow().as_ref() {
                control.adjust_volume_db(delta)
            } else {
                return;
            };
            win_weak
                .upgrade_in_event_loop(move |w| set_volume(&w, new_db))
                .ok();
        });
    }
    {
        let pc = player_cell.clone();
        let win_weak = window.as_weak();
        window.on_reset_volume(move || {
            if let Some(control) = pc.borrow().as_ref() {
                control.set_volume_multiplier(1.0);
            }
            win_weak
                .upgrade_in_event_loop(move |w| set_volume(&w, 0.0))
                .ok();
        });
    }
}

/// Start the 100 ms position updater and the close handler.
pub fn wire_lifecycle(
    window: &MainWindow,
    player_cell: &Rc<RefCell<Option<PlayerControl>>>,
    duration_cell: &Rc<RefCell<Option<f64>>>,
) {
    let pc = player_cell.clone();
    let dc = duration_cell.clone();
    let win_weak = window.as_weak();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(100), move || {
        let Some(w) = win_weak.upgrade() else {
            return;
        };
        if w.get_ui_state().as_str() != "playing" {
            return;
        }
        let (pos, finished) = {
            let control = pc.borrow();
            match control.as_ref() {
                Some(control) => (control.position(), control.is_finished()),
                None => return,
            }
        };
        w.set_time_current(format_time(pos).into());
        if let Some(dur) = *dc.borrow() {
            if dur > 0.0 {
                w.set_progress((pos / dur).clamp(0.0, 1.0) as f32);
            }
        }
        if finished {
            w.set_paused(true);
            w.set_status_text("Finished".into());
        }
    });
    // Leak the timer: it must live until the event loop ends.
    std::mem::forget(timer);

    let pc = player_cell.clone();
    window.window().on_close_requested(move || {
        *pc.borrow_mut() = None;
        CloseRequestResponse::HideWindow
    });
}

/// Write the volume (as dB) to both the label and the slider.
fn set_volume(window: &MainWindow, db: f32) {
    window.set_volume_db(format!("{db:+.1} dB").into());
    window.set_volume_slider(db_to_slider(db));
}
