//! Slint GUI glue with full lifecycle management.
//!
//! The player lives in `Rc<RefCell<Option<PlayerControl>>>`: `None` in the
//! config state, `Some` while playing. Every transition (open, analyze, play,
//! stop) is driven from the window.
//!
//! All callbacks run on the main thread (the Slint event loop) and operate on
//! cheap, internally synchronized [`PlayerControl`] clones.

use std::cell::RefCell;
use std::rc::Rc;

use anyhow::Result;
use slint::ComponentHandle;

use crate::audio::player::PlayerControl;
use crate::cli::Cli;

mod config;
mod helpers;
mod playback;

slint::include_modules!();

/// Build the window, wire every callback and run the Slint event loop.
pub fn run_gui(cli: &Cli) -> Result<()> {
    let window = MainWindow::new()?;

    // None in the config state, Some while a session is live.
    let player_cell: Rc<RefCell<Option<PlayerControl>>> = Rc::new(RefCell::new(None));
    let duration_cell: Rc<RefCell<Option<f64>>> = Rc::new(RefCell::new(None));

    config::wire(&window, &player_cell, &duration_cell, cli);
    playback::wire(&window, &player_cell, &duration_cell);
    playback::wire_lifecycle(&window, &player_cell, &duration_cell);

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
