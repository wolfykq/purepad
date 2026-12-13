//! Slint GUI glue with full lifecycle management.
//!
//! Everything is driven from the window: opening, analyzing, playing, pausing,
//! seeking and stopping. The active session lives in [`GuiState`], which is
//! owned through `Rc<RefCell<...>>` by all callbacks.
//!
//! All callbacks run on the main thread (the Slint event loop) and operate on
//! cheap, internally synchronized [`PlayerControl`] clones.

use std::cell::RefCell;
use std::rc::Rc;

use anyhow::Result;
use slint::{ComponentHandle, Timer};

use crate::audio::player::{Player, PlayerControl};
use crate::cli::Cli;

mod config;
mod helpers;
mod playback;

slint::include_modules!();

/// Long-lived UI state: the active session plus the timers that drive it.
pub(crate) struct GuiState {
    /// Owns the cpal stream and the decoder thread. `None` in the config state.
    player: Option<Player>,
    /// Cloneable handle to the live player, `None` in the config state.
    control: Option<PlayerControl>,
    /// Duration snapshot of the active session.
    duration: Option<f64>,
    /// Debounced seek target (see `playback::wire_seek`).
    pending_seek: Option<f64>,
    position_timer: Timer,
    seek_timer: Timer,
}

impl Default for GuiState {
    fn default() -> Self {
        Self {
            player: None,
            control: None,
            duration: None,
            pending_seek: None,
            position_timer: Timer::default(),
            seek_timer: Timer::default(),
        }
    }
}

impl GuiState {
    /// Drop the active session, joining the decoder thread.
    fn stop(&mut self) {
        self.pending_seek = None;
        self.duration = None;
        self.control = None;
        self.player = None;
    }
}

/// Build the window, wire every callback and run the Slint event loop.
pub fn run_gui(cli: &Cli) -> Result<()> {
    let window = MainWindow::new()?;
    let state = Rc::new(RefCell::new(GuiState::default()));

    config::wire(&window, &state, cli);
    playback::wire(&window, &state);
    playback::start_timers(&window, &state);

    window.set_ui_state("config".into());
    window.run()?;

    Ok(())
}

/// Format an optional dBFS measurement for the info line.
fn optional_db(value: Option<f32>) -> String {
    value
        .map(|v| format!("{v:.1} dBFS"))
        .unwrap_or_else(|| "--.- dBFS".into())
}
