//! Playing-state callbacks: pause, stop, seek, volume, keyboard and timers.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::{CloseRequestResponse, ComponentHandle, TimerMode};

use super::helpers::{db_to_linear, db_to_slider, format_time, slider_to_db};
use super::{GuiState, MainWindow};

/// Wire pause, stop, seek, volume and Escape.
pub fn wire(window: &MainWindow, state: &Rc<RefCell<GuiState>>) {
    wire_pause(window, state);
    wire_stop(window, state);
    wire_seek(window, state);
    wire_volume(window, state);
    wire_quit(window, state);
}

/// Reset the window to the config state after a session ends.
fn show_config(w: &MainWindow, status: &str) {
    w.set_ui_state("config".into());
    w.set_paused(false);
    w.set_progress(0.0);
    w.set_time_current("00:00".into());
    w.set_status_text(status.into());
}

fn wire_pause(window: &MainWindow, state: &Rc<RefCell<GuiState>>) {
    let state = state.clone();
    let win_weak = window.as_weak();
    window.on_pause_clicked(move || {
        let new_paused = {
            let st = state.borrow();
            let Some(control) = st.control.as_ref() else {
                return;
            };
            control.toggle_pause()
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

fn wire_stop(window: &MainWindow, state: &Rc<RefCell<GuiState>>) {
    let state = state.clone();
    let win_weak = window.as_weak();
    window.on_stop_clicked(move || {
        state.borrow_mut().stop();
        win_weak
            .upgrade_in_event_loop(move |w| show_config(&w, "Stopped. Ready."))
            .ok();
    });
}

fn wire_seek(window: &MainWindow, state: &Rc<RefCell<GuiState>>) {
    {
        let state = state.clone();
        window.on_seek_relative(move |delta| {
            let st = state.borrow();
            if let Some(control) = st.control.as_ref() {
                control.seek_relative(delta as f64);
            }
        });
    }
    {
        // `changed` fires on every pixel of the drag. Store the target and
        // seek only once the user stops moving the slider for 150 ms.
        let state = state.clone();
        window.on_seek_absolute(move |fraction| {
            let mut st = state.borrow_mut();
            let Some(duration) = st.duration.filter(|d| *d > 0.0) else {
                return;
            };
            let target = (fraction as f64 * duration).clamp(0.0, duration);
            // Ignore updates written by the position timer itself.
            if let Some(control) = st.control.as_ref() {
                if (target - control.position()).abs() < 0.5 {
                    return;
                }
            }
            st.pending_seek = Some(target);
            st.scrubbing = true;

            let weak = Rc::downgrade(&state);
            st.seek_timer.start(
                TimerMode::SingleShot,
                Duration::from_millis(150),
                move || {
                    let Some(state) = weak.upgrade() else {
                        return;
                    };
                    let mut st = state.borrow_mut();
                    st.scrubbing = false;
                    if let Some(target) = st.pending_seek.take() {
                        if let Some(control) = st.control.as_ref() {
                            if (target - control.position()).abs() > 1.0 {
                                control.seek(target);
                            }
                        }
                    }
                },
            );
        });
    }
}

fn wire_volume(window: &MainWindow, state: &Rc<RefCell<GuiState>>) {
    {
        let state = state.clone();
        let win_weak = window.as_weak();
        window.on_adjust_volume_from_slider(move || {
            let Some(w) = win_weak.upgrade() else {
                return;
            };
            let target_db = slider_to_db(w.get_volume_slider());
            {
                let st = state.borrow();
                if let Some(control) = st.control.as_ref() {
                    control.set_volume_multiplier(db_to_linear(target_db));
                }
            }
            w.set_volume_db(format!("{target_db:+.1} dB").into());
        });
    }
    {
        let state = state.clone();
        let win_weak = window.as_weak();
        window.on_adjust_volume_db(move |delta| {
            let new_db = {
                let st = state.borrow();
                let Some(control) = st.control.as_ref() else {
                    return;
                };
                control.adjust_volume_db(delta)
            };
            win_weak
                .upgrade_in_event_loop(move |w| set_volume(&w, new_db))
                .ok();
        });
    }
    {
        let state = state.clone();
        let win_weak = window.as_weak();
        window.on_reset_volume(move || {
            {
                let st = state.borrow();
                if let Some(control) = st.control.as_ref() {
                    control.set_volume_multiplier(1.0);
                }
            }
            win_weak
                .upgrade_in_event_loop(move |w| set_volume(&w, 0.0))
                .ok();
        });
    }
}

/// Escape: stop back to config, or close the window when already stopped.
fn wire_quit(window: &MainWindow, state: &Rc<RefCell<GuiState>>) {
    let state = state.clone();
    let win_weak = window.as_weak();
    window.on_request_quit(move || {
        let Some(w) = win_weak.upgrade() else {
            return;
        };
        let playing = state.borrow().control.is_some();
        if playing {
            state.borrow_mut().stop();
            show_config(&w, "Stopped. Ready.");
        } else {
            let _ = w.hide();
        }
    });
}

/// Start the 100 ms position updater and the close handler.
pub fn start_timers(window: &MainWindow, state: &Rc<RefCell<GuiState>>) {
    let state_weak = Rc::downgrade(state);
    let win_weak = window.as_weak();
    state.borrow().position_timer.start(
        TimerMode::Repeated,
        Duration::from_millis(100),
        move || {
            let Some(state) = state_weak.upgrade() else {
                return;
            };
            let Some(w) = win_weak.upgrade() else {
                return;
            };
            if w.get_ui_state().as_str() != "playing" {
                return;
            }
            let (position, finished, duration, scrubbing) = {
                let st = state.borrow();
                let Some(control) = st.control.as_ref() else {
                    return;
                };
                (
                    control.position(),
                    control.is_finished(),
                    st.duration,
                    st.scrubbing,
                )
            };
            // The borrow is released: updating `progress` re-enters the
            // `seek-absolute` callback, which borrows the state again.
            w.set_time_current(format_time(position).into());
            if !scrubbing {
                if let Some(total) = duration {
                    if total > 0.0 {
                        w.set_progress((position / total).clamp(0.0, 1.0) as f32);
                    }
                }
            }
            if finished {
                w.set_paused(true);
                w.set_status_text("Finished".into());
            }
        },
    );

    let state = state.clone();
    window.window().on_close_requested(move || {
        state.borrow_mut().stop();
        CloseRequestResponse::HideWindow
    });
}

/// Write the volume (as dB) to both the label and the slider.
fn set_volume(window: &MainWindow, db: f32) {
    window.set_volume_db(format!("{db:+.1} dB").into());
    window.set_volume_slider(db_to_slider(db));
}
