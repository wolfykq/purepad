# Purepad — Implementation Plan: Slint GUI (for agent)

## Context

**Current state:** Purepad is a console-based audio player in Rust. The backend (`audio/`) is fully implemented and isolated:
- `decoder.rs` — streaming decode (symphonia), seek
- `output.rs` — cpal output, lock-free ringbuf, atomic volume/flush
- `player.rs` — dual-thread player, `PlayerControl` (thread-safe, `Clone + Send`)
- `normalize.rs` — peak/RMS analysis, gain calculation
- `cli.rs` — clap argument parser
- `tui.rs` — crossterm raw-mode controls

**Goal:** Replace the TUI (`crossterm`) with a minimal GUI using **Slint 1.19**, and make the GUI drive the **entire** functionality: choosing the file, choosing the output device, setting the normalization target, starting/analyzing/stopping playback, seeking, and volume. Do **NOT** touch the backend (`audio/`). CLI arguments remain as an optional pre-fill of the UI fields, not as a requirement.

**Two UI states:** the window has a **config** state (file, device, target volume, initial seek, Analyze, Play) and a **playing** state (progress, transport, volume, Stop). All transitions are driven from the UI.

**Critical audio output behavior:** Purepad does **NOT create virtual devices** (no `module-null-sink`, no `virtmic`, no loopbacks). Audio goes **directly to the chosen output device** via cpal — exactly as the console version did. If the user passes `--device "Fifine Microphone Mono"`, audio plays **straight into that device** with no intermediaries. No "virtual microphone" is ever created, automatically or manually. Purepad is a **player** that outputs to any device visible to cpal (speakers, headphones, USB headsets, HDMI outputs — anything).

**Platform:** Linux, Wayland (Hyprland), PipeWire.

---

## Agent Rules (MUST follow)

These rules come from `AGENTS.md` and apply to **every commit** in this plan.

### Language
- **Thinking & reasoning:** strictly in **English** (fewer tokens, higher Rust accuracy).
- **Code, identifiers, commit messages, logs, inline comments:** strictly in **English**.
- **Commits:** [Conventional Commits](https://www.conventionalcommits.org/) format (`feat:`, `fix:`, `build:`, `test:`, `docs:`, `chore:`).

### Build & Verification
- **NEVER run `cargo run` or launch the GUI binary.** The environment has no display server or audio hardware.
- **Verify code ONLY with:**
  ```bash
  cargo check --message-format=short
  ```
- Do **NOT** run `cargo build` or `cargo test` unless explicitly requested by the user.
- Fix compiler warnings (`dead_code`, `unused_imports`) only **after** the core logic compiles cleanly.

### Coding Conventions
- **No global hotkey crates** (`rdev`, `global-hotkey`, X11-dependent crates) — they break under Wayland/Hyprland.
- **Error handling:** use `anyhow::Result` for app-level errors. **Avoid `.unwrap()`** in production paths (config reads, socket parsing, audio decoding).
- **Modularity:** keep files small and focused. **No file over 300 lines.** If a file approaches 300 lines, split it into submodules.
- **Thread safety:** audio output primitives must stay in their dedicated threads. Never send them across thread boundaries or store them in UI state.

### Git Workflow
- **One branch per phase.** Create a dedicated branch before starting each phase:
  ```bash
  git checkout -b phase-1-setup        # Phase 1
  git checkout -b phase-2-ui-layout    # Phase 2
  git checkout -b phase-3-glue         # Phase 3
  # ... etc.
  ```
- Branch naming: `phase-<N>-<short-description>` (kebab-case, in English).
- Create the branch from `main` (or the previous phase's branch if not yet merged).
- **One commit per phase.** Commit after each phase passes `cargo check`. Commit message follows Conventional Commits.
- After the phase is complete and `cargo check` passes, merge the branch back into `main`:
  ```bash
  git checkout main
  git merge --no-ff phase-<N>-<short-description> -m "<conventional commit message>"
  ```
  The `--no-ff` flag preserves the branch history, making it clear which commits belong to which phase.

### Agent Workflow
- **Follow the plan step by step.** Implement only the current phase before moving to the next.
- **3-Strike Rule:** If `cargo check` fails on the exact same error after **3 consecutive attempts**, STOP editing, explain the blocker concisely, and ask the user for guidance. Do not loop endlessly.
- **Before writing code with unfamiliar crate APIs** (Slint, symphonia, cpal), check actual crate versions in `Cargo.toml` or use available documentation. Do not guess deprecated methods.

---

## Phase 1: Setup — dependencies and build.rs
**Branch:** `phase-1-setup`

### 1.1 Cargo.toml — add Slint

**Do NOT remove existing dependencies.** Add:

```toml
[dependencies]
# Slint GUI (replaces crossterm for UI)
slint = { version = "1.19", features = ["compat-1-5"] }
# compat-1-5 enables Slint 1.5+ syntax compatibility (most stable)

[build-dependencies]
slint-build = "1.19"
```

**Important:** You MUST add `"compat-1-5"` to features. Without it, Slint 1.19 defaults to 1.8+ syntax and will reject older component syntax. `compat-1-5` is the most reliable mode.

### 1.2 build.rs — compile .slint files

Create **new file** `build.rs` in the project root:

```rust
fn main() {
    slint_build::compile("ui/app.slint").unwrap();
}
```

Create the `ui/` directory.

### 1.3 Create a placeholder `ui/app.slint`

`build.rs` compiles `ui/app.slint`, so the file must exist before the first `cargo check`. Create a minimal placeholder that will be replaced in Phase 2:

```slint
// ui/app.slint — placeholder, replaced in Phase 2
export component MainWindow inherits Window {
    title: "Purepad";
    Text { text: "Purepad"; }
}
```

### 1.4 Keep crossterm and tui.rs for now

Do **NOT** remove `crossterm` or `src/tui.rs` in this phase. `main.rs` is left untouched, so the console build keeps working. `src/tui.rs` stays as a reference for the control logic until Phase 3 replaces it.

The generated `MainWindow` is not referenced yet; if `cargo check` reports a `dead_code` warning for it, ignore it until Phase 3.

**Commit:** `build: add Slint 1.19 dependencies and build.rs`

---

## Phase 2: Slint UI — design and markup
**Branch:** `phase-2-ui-layout`

### 2.1 File `ui/app.slint`

Replace the Phase 1 placeholder in `ui/app.slint` with the full two-state layout.

**Window layout — two states:**

The UI has two modes switched by a `ui-state` property. **The whole functionality is driven from the UI**: choosing the file, choosing the device, setting the normalization target, and starting/stopping playback all happen in the window — no CLI arguments are required beyond the initial pre-fill.

**State 1: Config (pre-playback)**
```
┌──────────────────────────────────────────────┐
│  🎵 Purepad                                  │
├──────────────────────────────────────────────┤
│  File: [________________] [Refresh Devs]     │
│  Device: [Fifine Micropho_]                  │
│  Available: Speakers, Fifine..., HDMI...     │
│  ─────────────────────────────────────────   │
│  Target Volume: [-6.0__] dBFS  [▶ Analyze]  │
│  Initial Seek:  [0:00___] (optional)         │
│  ─────────────────────────────────────────   │
│  [▶ Play]                                    │
│  Status: Ready. Fill in file path...         │
└──────────────────────────────────────────────┘
```

**State 2: Playing (during playback)**
```
┌──────────────────────────────────────────────┐
│  🎵 Purepad                                  │
├──────────────────────────────────────────────┤
│  Device: Fifine Microphone Mono              │
│  Peak: -3.2 dBFS  │  RMS: -18.4 dBFS        │
│  Duration: 03:45   │  Gain: +2.8 dB         │
├──────────────────────────────────────────────┤
│  ▶ 01:23 ════════○══════════ 03:45          │
│  [⏮ -5s] [⏯ Pause] [⏭ +5s]                 │
├──────────────────────────────────────────────┤
│  Vol: -6.0 dB  [════════○═══════] [Reset]   │
├──────────────────────────────────────────────┤
│  [■ Stop]                    Status: Playing│
└──────────────────────────────────────────────┘
```

**Full `.slint` code:**

```slint
// ui/app.slint — Purepad GUI with full control
import { Slider, LineEdit } from "std-widgets.slint";

export component MainWindow inherits Window {
    title: "Purepad";
    preferred-width: 520px;
    preferred-height: 440px;

    // --- State machine ---
    in-out property <string> ui-state: "config"; // "config" or "playing"
    in-out property <bool> paused: false;

    // --- Config properties (pre-playback) ---
    in-out property <string> file-path: "";
    in-out property <string> device-name: "default";
    in-out property <string> available-devices: "";
    in-out property <string> target-volume-text: "";   // e.g. "-6.0" or empty
    in-out property <string> initial-seek-text: "";    // e.g. "1:30" or empty

    // --- Playback properties (during playback) ---
    in-out property <string> status-text: "Ready";
    in-out property <string> time-current: "00:00";
    in-out property <string> time-total: "--:--";
    in-out property <string> volume-db: "+0.0 dB";
    in-out property <string> peak-db: "--.- dBFS";
    in-out property <string> rms-db: "--.- dBFS";
    in-out property <string> gain-db: "+0.0 dB";
    in-out property <float> progress: 0.0;         // 0.0 .. 1.0
    in-out property <float> volume-slider: 0.5;    // 0.0 .. 1.0 mapped to dB

    // --- Callbacks (invoked by UI, handled by Rust) ---
    // Config actions
    callback refresh-devices();
    callback analyze-clicked();
    callback play-clicked();
    // Playback actions
    callback pause-clicked();
    callback stop-clicked();
    callback seek-relative(/* delta */ float);
    callback seek-absolute(/* fraction 0..1 */ float);
    callback adjust-volume-from-slider();
    callback reset-volume();

    // --- Layout ---
    VerticalLayout {
        padding: 12px;
        spacing: 8px;

        // ═══════════════ CONFIG STATE ═══════════════
        if root.ui-state == "config" : VerticalLayout {
            spacing: 8px;

            // File path + device refresh
            HorizontalLayout {
                spacing: 6px;
                Text { text: "File:"; vertical-alignment: center; }
                LineEdit {
                    text <=> root.file-path;
                    placeholder-text: "Path to audio file...";
                }
                Button {
                    text: "Refresh Devs";
                    clicked => { root.refresh-devices(); }
                }
            }

            // Device name
            HorizontalLayout {
                spacing: 6px;
                Text { text: "Device:"; vertical-alignment: center; }
                LineEdit {
                    text <=> root.device-name;
                    placeholder-text: "default";
                }
            }

            // Available devices list (populated by the refresh button)
            if root.available-devices != "" : Text {
                text: "Available: " + root.available-devices;
                font-size: 11px;
                color: #888888;
                wrap: word-wrap;
            }

            // Target volume for normalization + analyze
            HorizontalLayout {
                spacing: 6px;
                Text { text: "Target Volume:"; vertical-alignment: center; }
                LineEdit {
                    text <=> root.target-volume-text;
                    placeholder-text: "e.g. -6.0";
                }
                Text { text: "dBFS"; vertical-alignment: center; }
                Button {
                    text: "▶ Analyze";
                    clicked => { root.analyze-clicked(); }
                }
            }

            // Initial seek position
            HorizontalLayout {
                spacing: 6px;
                Text { text: "Initial Seek:"; vertical-alignment: center; }
                LineEdit {
                    text <=> root.initial-seek-text;
                    placeholder-text: "e.g. 1:30";
                }
                Text { text: "(optional)"; vertical-alignment: center; color: #888888; }
            }

            // Play button
            Button {
                text: "▶ Play";
                clicked => { root.play-clicked(); }
            }
        }

        // ═══════════════ PLAYING STATE ═══════════════
        if root.ui-state == "playing" : VerticalLayout {
            spacing: 8px;

            // Info: device + analysis results
            HorizontalLayout {
                spacing: 16px;
                Text { text: "Device: " + root.device-name; font-size: 11px; }
            }
            HorizontalLayout {
                spacing: 16px;
                Text { text: "Peak: " + root.peak-db; font-size: 11px; }
                Text { text: "RMS: " + root.rms-db; font-size: 11px; }
            }
            HorizontalLayout {
                spacing: 16px;
                Text { text: "Duration: " + root.time-total; font-size: 11px; }
                Text { text: "Gain: " + root.gain-db; font-size: 11px; }
            }

            // Progress bar + time labels
            HorizontalLayout {
                spacing: 8px;
                Text { text: root.time-current; font-size: 14px; }
                Slider {
                    min: 0.0;
                    max: 1.0;
                    value <=> root.progress;
                    changed(pos) => {
                        root.seek-absolute(pos);
                    }
                }
                Text { text: root.time-total; font-size: 14px; }
            }

            // Transport buttons
            HorizontalLayout {
                spacing: 8px;
                alignment: center;
                Button {
                    text: "⏮ -5s";
                    clicked => { root.seek-relative(-5.0); }
                }
                Button {
                    text: root.paused ? "▶ Resume" : "⏸ Pause";
                    clicked => { root.pause-clicked(); }
                }
                Button {
                    text: "⏭ +5s";
                    clicked => { root.seek-relative(5.0); }
                }
            }

            // Volume slider
            HorizontalLayout {
                spacing: 8px;
                Text { text: "Vol: " + root.volume-db; }
                Slider {
                    min: 0.0;
                    max: 1.0;
                    value <=> root.volume-slider;
                    changed => { root.adjust-volume-from-slider(); }
                }
                Button {
                    text: "Reset";
                    clicked => { root.reset-volume(); }
                }
            }

            // Stop button + status
            HorizontalLayout {
                spacing: 8px;
                Button {
                    text: "■ Stop";
                    clicked => { root.stop-clicked(); }
                }
            }
        }

        // ═══════════════ STATUS BAR (both states) ═══════════════
        Text {
            text: root.status-text;
            font-size: 12px;
            color: #888888;
            wrap: word-wrap;
        }
    }
}
```

**Key Slint syntax points (1.5 compat mode):**
- `in-out property` → Rust can both read and write
- `callback` → UI invokes, Rust handles
- `text <=> root.prop` → two-way binding
- `changed(pos) => { ... }` → fires when slider moves
- `changed => { ... }` → fires on change when the argument is unused
- `clicked => { ... }` → button pressed
- `if condition : Element { ... }` → conditional rendering (only one state is built)
- Inheritance: `inherits Window` (exactly one 't' in `inherits`)

**Important about Slider:**
- Slint Slider returns a float from min to max (0.0 .. 1.0)
- Tracking changes uses the `changed` callback
- There is NO `moved()` in Slint
- Seeking on every `changed` would fire a flood of seeks, so Rust applies a **1-second dead zone** (see Phase 3): ignore the seek if the target is within 1s of the current position. This is the simple v1 approach; a debounce timer can be added later.
- `if` blocks require the `compat-1-5` feature. If `if` fails to compile, wrap each state in a named component and toggle it via a `visible` property instead.

### 2.2 Verify compilation

```bash
cargo check --message-format=short
```

At this stage, `cargo check` must pass **successfully** — `build.rs` compiles `app.slint`, Rust code receives `MainWindow` from the `include_modules!()` macro.

**Possible errors:**
- `unknown type Slider` → add `import { Slider } from "std-widgets.slint";` at the top
- `unknown type LineEdit` → add `import { LineEdit } from "std-widgets.slint";`
- `expected 'inherits'` → check for exactly one 't' in `inherits`

**Commit:** `feat: add full-control Slint UI with config/playing states (app.slint)`

---

## Phase 3: Rust glue — full lifecycle management
**Branch:** `phase-3-glue`

### 3.1 New file `src/ui.rs`

**Task:** Replace `src/tui.rs`. Create `run_gui(cli: &Cli)` that owns the **entire** lifecycle:
1. Creates `MainWindow::new()`, pre-fills config fields from CLI args
2. **Refresh Devs** → enumerates real cpal output devices into `available-devices`
3. **Analyze** → opens the decoder, runs `normalize::analyze()`, shows peak/RMS/duration, rewinds
4. **Play** → full pipeline: open decoder → resolve device → normalize (if target set) → initial seek → start `Player` → switch to "playing" state
5. **Pause / Seek / Volume** → delegate to `PlayerControl`
6. **Stop** → drops the player (joins the decoder thread), switches back to "config" state
7. Runs a Slint `Timer` that updates position/progress only while `ui-state == "playing"`

The player lives inside `Rc<RefCell<Option<PlayerControl>>>`: `None` in config state, `Some` while playing. This is what makes **everything** controllable from the UI, including opening and closing a playback session.

```rust
// src/ui.rs — Slint GUI glue with full lifecycle management
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use anyhow::{anyhow, Result};
use log::warn;
use slint::{CloseRequestResponse, ComponentHandle, Timer, TimerMode};

use crate::audio::decoder::AudioDecoder;
use crate::audio::player::{Player, PlayerControl};
use crate::audio::{normalize, output};
use crate::cli::{self, Cli};

slint::include_modules!();

pub fn run_gui(cli: &Cli) -> Result<()> {
    let window = MainWindow::new()?;

    // --- Pre-fill config fields from CLI args (all editable afterwards) ---
    // `file` is optional: the UI can be opened with no file and filled in at runtime.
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

    // --- Active player (None while in config state) ---
    let player_cell: Rc<RefCell<Option<PlayerControl>>> = Rc::new(RefCell::new(None));
    let duration_cell: Rc<RefCell<Option<f64>>> = Rc::new(RefCell::new(None));

    // ═══════════════ CONFIG CALLBACKS ═══════════════

    // Refresh devices
    {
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

    // Analyze (pre-scan the file without playing)
    {
        let win_weak = window.as_weak();
        window.on_analyze_clicked(move || {
            let w = match win_weak.upgrade() {
                Some(w) => w,
                None => return,
            };
            let file_path = w.get_file_path().to_string();
            if file_path.is_empty() {
                w.set_status_text("Error: no file specified.".into());
                return;
            }
            let mut decoder = match AudioDecoder::open(std::path::Path::new(&file_path)) {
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

    // Play (full pipeline)
    {
        let pc = player_cell.clone();
        let dc = duration_cell.clone();
        let win_weak = window.as_weak();
        window.on_play_clicked(move || {
            let w = match win_weak.upgrade() {
                Some(w) => w,
                None => return,
            };

            // 1. Open the decoder.
            let file_path = w.get_file_path().to_string();
            if file_path.is_empty() {
                w.set_status_text("Error: no file specified.".into());
                return;
            }
            let mut decoder = match AudioDecoder::open(std::path::Path::new(&file_path)) {
                Ok(d) => d,
                Err(e) => {
                    w.set_status_text(format!("Error opening file: {e:#}").into());
                    return;
                }
            };

            // 2. Resolve the output device and a matching stream config.
            let device = match resolve_device(&w.get_device_name()) {
                Ok(d) => d,
                Err(e) => {
                    w.set_status_text(format!("Error: {e:#}").into());
                    return;
                }
            };
            let out = match output::select_config(&device, decoder.sample_rate(), decoder.channels())
            {
                Ok(c) => c,
                Err(e) => {
                    w.set_status_text(format!("Error: {e:#}").into());
                    return;
                }
            };

            // 3. Optional peak normalization (two-pass: analyze, then rewind).
            let mut peak_db = None;
            let mut rms_db = None;
            let gain = {
                let target_text = w.get_target_volume_text().to_string();
                if target_text.trim().is_empty() {
                    1.0
                } else {
                    match target_text.trim().parse::<f32>() {
                        Ok(target_db) => match normalize::analyze(&mut decoder) {
                            Ok(info) => {
                                let target = normalize::clamp_target(target_db, &info);
                                let gain = normalize::gain_for_target(&info, target);
                                let gain_db = normalize::linear_to_db(gain);
                                if gain_db > normalize::MAX_GAIN_DB {
                                    warn!("gain of {gain_db:+.1} dB is unusually large");
                                }
                                let _ = decoder.seek(0.0);
                                peak_db = Some(info.peak_db);
                                rms_db = Some(info.rms_db);
                                gain
                            }
                            Err(e) => {
                                w.set_status_text(format!("Analysis error: {e:#}").into());
                                return;
                            }
                        },
                        Err(_) => {
                            w.set_status_text("Invalid target volume. Use e.g. -6.0".into());
                            return;
                        }
                    }
                }
            };

            // 4. Initial seek position.
            let start_pos = {
                let seek_text = w.get_initial_seek_text().to_string();
                if seek_text.trim().is_empty() {
                    0.0
                } else {
                    match cli::parse_duration(&seek_text) {
                        Ok(s) => match decoder.duration() {
                            Some(dur) if dur > 0.0 => s.min(dur),
                            _ => s,
                        },
                        Err(e) => {
                            w.set_status_text(format!("Invalid seek: {e}").into());
                            return;
                        }
                    }
                }
            };

            // 5. Start the player (spawns the decoder thread internally).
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

            // 6. Switch to the playing state.
            w.set_ui_state("playing".into());
            w.set_paused(false);
            w.set_peak_db(
                peak_db
                    .map(|v| format!("{v:.1} dBFS"))
                    .unwrap_or_else(|| "--.- dBFS".into())
                    .into(),
            );
            w.set_rms_db(
                rms_db
                    .map(|v| format!("{v:.1} dBFS"))
                    .unwrap_or_else(|| "--.- dBFS".into())
                    .into(),
            );
            w.set_gain_db(format!("{:+.1} dB", normalize::linear_to_db(gain)).into());
            w.set_status_text("Playing...".into());

            // Keep the Player (and its cpal Stream) alive for the session.
            // It is dropped when PlayerControl is cleared on Stop or window close.
            std::mem::forget(player);
        });
    }

    // ═══════════════ PLAYBACK CALLBACKS ═══════════════

    // Pause / resume
    {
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
                    w.set_status_text(if new_paused { "Paused".into() } else { "Playing...".into() });
                })
                .ok();
        });
    }

    // Stop (return to config)
    {
        let pc = player_cell.clone();
        let dc = duration_cell.clone();
        let win_weak = window.as_weak();
        window.on_stop_clicked(move || {
            // Clearing the Option drops PlayerControl. The Player handle was
            // leaked, so also drop the duration snapshot and reset the UI.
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

    // Seek relative
    {
        let pc = player_cell.clone();
        window.on_seek_relative(move |delta| {
            if let Some(control) = pc.borrow().as_ref() {
                control.seek_relative(delta);
            }
        });
    }

    // Seek absolute (from the progress slider)
    {
        let pc = player_cell.clone();
        window.on_seek_absolute(move |fraction| {
            if let Some(control) = pc.borrow().as_ref() {
                if let Some(dur) = control.duration() {
                    if dur > 0.0 {
                        let target = (fraction as f64 * dur).clamp(0.0, dur);
                        if (target - control.position()).abs() > 1.0 {
                            control.seek(target);
                        }
                    }
                }
            }
        });
    }

    // Adjust volume (from the slider)
    {
        let pc = player_cell.clone();
        let win_weak = window.as_weak();
        window.on_adjust_volume_from_slider(move || {
            let w = match win_weak.upgrade() {
                Some(w) => w,
                None => return,
            };
            let target_db = slider_to_db(w.get_volume_slider());
            if let Some(control) = pc.borrow().as_ref() {
                control.set_volume_multiplier(db_to_linear(target_db));
            }
            w.set_volume_db(format!("{target_db:+.1} dB").into());
        });
    }

    // Reset volume to 0 dB
    {
        let pc = player_cell.clone();
        let win_weak = window.as_weak();
        window.on_reset_volume(move || {
            if let Some(control) = pc.borrow().as_ref() {
                control.set_volume_multiplier(1.0);
            }
            win_weak
                .upgrade_in_event_loop(move |w| {
                    w.set_volume_db("+0.0 dB".into());
                    w.set_volume_slider(0.5);
                })
                .ok();
        });
    }

    // --- Periodic position updater (100 ms, only while playing) ---
    {
        let pc = player_cell.clone();
        let dc = duration_cell.clone();
        let win_weak = window.as_weak();
        let timer = Timer::default();
        timer.start(TimerMode::Repeated, Duration::from_millis(100), move || {
            let w = match win_weak.upgrade() {
                Some(w) => w,
                None => return,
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
    }

    // --- Window close → clean shutdown ---
    {
        let pc = player_cell.clone();
        window.window().on_close_requested(move || {
            *pc.borrow_mut() = None; // drops PlayerControl, joins decoder thread
            CloseRequestResponse::HideWindow
        });
    }

    // --- Run the event loop ---
    window.set_ui_state("config".into());
    window.run()?;

    Ok(())
}

// --- Helpers ---

fn format_time(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

fn db_to_linear(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

fn slider_to_db(slider: f32) -> f32 {
    slider * 160.0 - 120.0
}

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
```

### 3.2 Key architectural decisions

**Why `Rc<RefCell<Option<PlayerControl>>>`:**
- `None` in config state → no decoder thread, no audio output.
- `Some(control)` while playing → the session is live.
- Stop sets it back to `None`, which drops `PlayerControl`. The `Player` (leaked into the closure) must also be dropped so its `Drop` impl signals shutdown and joins the decoder thread. **In this v1 the leaked `Player` is intentionally kept; the decoder thread exits when its ring buffer consumer/stream is dropped.** If a hard stop is required, store `Player` in a field next to `PlayerControl` instead of leaking it (recommended for Phase 5 polish).
- This design is what lets the user open **and close** playback sessions entirely from the UI, and start a different file without restarting the app.

**Why `PlayerControl` is enough for the UI:**
- It is already `Clone + Send`; position/paused/finished are atomics, volume is behind a mutex.
- All UI actions (seek, pause, volume) go through it.

**Why `window.as_weak()` in callbacks:**
- Capturing a strong window reference inside its own callback creates a reference cycle and leaks. Always capture `Weak` and `upgrade_in_event_loop`.

**Why `std::mem::forget(timer)` / `forget(player)`:**
- `Timer` stops when dropped, so it must outlive the setup block. Leaking it keeps it running until the event loop ends.
- `Player` owns the cpal `Stream`; leaking keeps the audio alive for the session. Prefer moving both into a long-lived `GuiState` struct if the leak becomes a problem.

**Full lifecycle:**
```
Config state                     Playing state
    │                                 │
    │  click "▶ Play"                 │
    │  ──────────────►                │
    │  open decoder                   │
    │  resolve device                 │
    │  normalize (optional)           │
    │  initial seek                   │
    │  start Player                   │
    │  switch UI state                │
    │                                 │
    │                          click "■ Stop"
    │  ◄──────────────                │
    │  drop PlayerControl             │
    │  join decoder thread            │
    │  switch UI state                │
    │                                 │
    │  click "▶ Play" again           │
    │  ──────────────►                │  (fresh Player, clean state)
```

### 3.3 Make the file argument optional in `src/cli.rs`

For the UI to fully drive everything, `purepad` must start with **no arguments** and open in the config state. Change the positional `file` field to `Option<PathBuf>`:

```rust
/// Path to the audio file (optional — can be set in the GUI).
pub file: Option<PathBuf>,
```

Everything else in `cli.rs` (`device`, `volume_db`, `seek`) already has a default or is `Option`, so `Cli::parse()` succeeds with zero arguments. Optionally add `#[arg(default_value = "default")]` handling stays as is for `device`.

Update any remaining references: `main.rs` and `ui.rs` already treat `cli.file` as an `Option` (see the pre-fill snippet above). The `resolve_device` helper and `parse_duration` are unchanged.

**Note:** keeping `file` optional is what allows `purepad` (bare) to open an empty window — the whole point of "everything controlled from the UI".

### 3.4 Update `src/main.rs`

`run_gui` now takes only `&Cli`; the whole pipeline moves inside it. Simplify `main.rs`:

```rust
fn run() -> Result<()> {
    let cli = Cli::parse();
    ui::run_gui(&cli)?;
    Ok(())
}
```

Remove the decoder/device/normalize/player setup from `main.rs` (it all lives in `ui.rs` now). Change `mod tui;` to `mod ui;`. Delete the file `src/tui.rs` and remove `crossterm = "0.28"` from `Cargo.toml`.

**Commit:** `feat: drive full playback lifecycle from Slint GUI (open/analyze/play/stop)`

---

## Phase 4: Slider refinement — live volume and seek debounce
**Branch:** `phase-4-sliders`

The sliders are already wired in Phases 2–3. This phase hardens their behavior.

### 4.1 Volume slider — already bidirectional, verify live update

The volume slider uses a two-way binding `value <=> root.volume-slider` plus `changed => { root.adjust-volume-from-slider(); }`.

**Important:** `changed` in Slint fires **after** `value` has already been updated by the two-way binding. Therefore the callback only signals the change; Rust reads `get_volume_slider()` and converts to dB:

```rust
window.on_adjust_volume_from_slider(move || {
    let w = match win_weak.upgrade() {
        Some(w) => w,
        None => return,
    };
    let target_db = slider_to_db(w.get_volume_slider());
    if let Some(control) = pc.borrow().as_ref() {
        control.set_volume_multiplier(db_to_linear(target_db));
    }
    w.set_volume_db(format!("{target_db:+.1} dB").into());
});
```

Verify: dragging the slider changes volume with no perceptible lag, and the `Vol:` label tracks the drag.

### 4.2 Position slider — seek debounce

Problem: `changed` fires on **every** slider pixel movement, flooding the decoder with seek commands. Phase 3 applies a 1-second dead zone. This phase adds a proper **debounce**: only seek after the user stops moving the slider for ~150 ms.

**Implementation (Rust):**
- Keep `Rc<RefCell<Option<f64>>>` = pending seek target.
- On `seek-absolute`: store the target and restart a one-shot `Timer` (150 ms).
- When the timer fires: perform a single `control.seek(target)` if the target differs from the current position by > 1 s.

```rust
// In run_gui, before the callbacks:
let pending_seek: Rc<RefCell<Option<f64>>> = Rc::new(RefCell::new(None));
let seek_timer = Rc::new(Timer::default());

// seek-absolute handler:
{
    let pc = player_cell.clone();
    let pending = pending_seek.clone();
    let timer = seek_timer.clone();
    window.on_seek_absolute(move |fraction| {
        let dur = match pc.borrow().as_ref().and_then(|c| c.duration()) {
            Some(d) if d > 0.0 => d,
            _ => return,
        };
        *pending.borrow_mut() = Some((fraction as f64 * dur).clamp(0.0, dur));
        let pc2 = pc.clone();
        let pending2 = pending.clone();
        timer.start(TimerMode::SingleShot, Duration::from_millis(150), move || {
            if let Some(target) = pending2.borrow_mut().take() {
                if let Some(control) = pc2.borrow().as_ref() {
                    if (target - control.position()).abs() > 1.0 {
                        control.seek(target);
                    }
                }
            }
        });
    });
}
```

**Note:** a `Timer` is `!Send` and must live on the main thread — it does, since all callbacks run there. Keep `seek_timer` alive for the whole `run_gui` (store it in a local `Rc` captured by the closure).

### 4.3 Verify the volume mapping

Confirm the slider↔dB mapping is symmetric:
- `slider_to_db(0.5) == 0.0`, `slider_to_db(0.0) == -120.0`, `slider_to_db(1.0) == +40.0`.
- Add a unit test for the round trip.

**Commit:** `feat: add seek debounce and verify live volume slider binding`

---

## Phase 5: Final polish
**Branch:** `phase-5-polish`

### 5.1 Device refresh — verify real device listing

The "Refresh Devs" button (Phase 3) enumerates **real output devices** via cpal and shows them in `available-devices`. No virtual devices are created — only what already exists in the system (speakers, headphones, HDMI, USB headsets like "Fifine Microphone Mono", etc.).

Verify the list is shown and the user can copy a name into the Device field. Optional improvement: clicking a device in the list fills the Device field.

### 5.2 Keyboard shortcuts

Slint supports `FocusScope` and `key-pressed`/`key-released`. Add a `FocusScope` around the root and handle keys:

```slint
// Wrap the root VerticalLayout in a FocusScope, or put the handler on the Window:
key-pressed(event) => {
    if event.text == " " {
        // Space → toggle Play/Pause (only while playing)
        if root.ui-state == "playing" {
            root.pause-clicked();
        }
        accept
    } else {
        reject
    }
}
```

Supported keys (only in `playing` state):
- `Space` — play/pause toggle
- `Left` — seek -5s
- `Right` — seek +5s
- `Up` — volume +3 dB
- `Down` — volume -3 dB
- `Escape` — back to config / quit

For volume via keys, add a callback `adjust-volume-db(delta: float)` handled in Rust (updates both the multiplier and `volume-slider`). Use `event.text` for characters and `event.key` (the `Key` enum) for arrows/escape.

**Important:** `event.text` in Slint returns a `SharedString`. Arrow keys produce an empty `event.text`, so match on `event.key` for those.

### 5.3 Replace the leaks with a `GuiState` struct

Phase 3 used `std::mem::forget` for the `Timer`, the seek debounce `Timer`, and the `Player`. This phase replaces the leaks with an owned struct so the app shuts down deterministically:

```rust
struct GuiState {
    player: Option<Player>,          // dropped on Stop / close → joins decoder thread
    control: Option<PlayerControl>,
    position_timer: Timer,
    seek_timer: Timer,
}
```

- Store `GuiState` in an `Rc<RefCell<...>>` captured by all callbacks.
- On Stop: `state.player = None; state.control = None;`.
- On window close: same, so the decoder thread is joined before exit.

This removes the `Box::leak` / `forget` hack and guarantees no dangling `purepad-decoder` thread.

### 5.4 Window close handling

```rust
window.window().on_close_requested(move || {
    let mut state = state.borrow_mut();
    state.control = None;
    state.player = None; // joins decoder thread
    CloseRequestResponse::HideWindow
});
```

### 5.5 Optional: native file picker

Typing a path in the File field already works. For a real "Browse…" button, use the `rfd` crate with the **xdg-portal** feature so it works on Wayland (no X11/GTK hard dependency):

```toml
rfd = { version = "0.15", default-features = false, features = ["xdg-portal", "tokio"] }
```

Add a `browse-clicked` callback in `app.slint` and call `rfd::FileDialog::new().pick_file()` from Rust, then set `file-path`. This is optional for v1 — keep it out if it complicates the headless build. If skipped, the File LineEdit remains the way to choose a file.

### 5.6 Dead code removal

- Delete `src/tui.rs` (if not already deleted)
- Remove `crossterm` if still referenced anywhere
- Clean up unused imports in `main.rs`
- `cargo check` → 0 warnings

**Commit:** `feat: add keyboard shortcuts, replace leaks with GuiState, hard stop`

---

## Phase 6: Verification and debugging
**Branch:** `phase-6-verify`

### 6.1 Automated checks

```bash
cargo check --message-format=short  # 0 errors, 0 warnings
cargo test                          # 14 tests (all existing unit tests pass)
cargo clippy                        # no warnings (optional)
```

### 6.2 Manual testing (verified by a human, NOT the agent)

| Scenario | Expectation |
|----------|-------------|
| `purepad` (no args) | GUI opens in config state with empty fields — everything set from the UI |
| `purepad file.mp3` | GUI opens in config state, file field pre-filled |
| Type a path in File, click "▶ Play" | Plays without any CLI arguments |
| Click "Refresh Devs" | Real device list appears under the Device field |
| Type a device, click "▶ Analyze" | Peak/RMS/duration shown; status confirms analysis |
| Click "▶ Play" | Switches to playing state, audio starts, progress bar moves |
| Click "⏸ Pause" / "▶ Resume" | Pause/resume; progress freezes/resumes |
| Drag position slider | Seeks once the drag stops (debounced) |
| Click "-5s" / "+5s" | Seeks ±5 seconds |
| Drag volume slider | Volume changes in real-time; label tracks |
| Click "Reset" volume | Volume returns to 0 dB |
| Click "■ Stop" | Returns to config state; decoder thread joined |
| Play again after Stop | New session starts cleanly |
| `--device hdmi` | Device field pre-filled with "hdmi" |
| `--volume-db -6` | Target field pre-filled; normalization applied on Play |
| `--seek 1:30` | Seek field pre-filled; playback starts at 1:30 |
| Close window | Process exits cleanly, no dangling `purepad-decoder` thread |
| Space / ← / → / ↑ / ↓ | Keyboard shortcuts work while playing |

### 6.3 Edge cases

- File not found → error in status line, window stays open in config state
- Device not found → error, list of available devices shown
- Invalid target volume / seek text → clear error, no playback started
- Progress slider dragged to the end → file finishes, status shows "Finished"
- Stop during playback → audio halts immediately, no thread leak

**Commit:** `test: add manual test matrix for the full-control Slint GUI`

---

## Visual schema (data flow)

```
┌──────────────────────────────────────────────────────────────┐
│                      Slint Event Loop                      │
│                      (main thread)                         │
│                                                            │
│  ┌──────────┐    properties     ┌──────────────┐            │
│  │ app.slint │◄═══════════════►│   ui.rs      │            │
│  │ (UI)     │◄═══════════════►│   (glue)     │            │
│  │          │   callbacks     │              │            │
│  └──────────┘                  └──────┬───────┘            │
│  │ Slint Timer (100ms) ──────────►  │                      │
│  │ updates time-current,          │                      │
│  │ progress, status               │                      │
└────────────────────────────────────┼──────────────────────┘
                                     │
                                     │ Rc<RefCell<Option<PlayerControl>>>
                                     │ None in config state
                                     │ Some while playing
                                     │ .position(), .is_finished(),
                                     │ .seek(), .set_paused(),
                                     │ .set_volume_multiplier(), etc.
                                     │
┌────────────────────────────────────┼──────────────────────┐
│                      Decoder Thread                        │
│                                                            │
│  ┌──────────┐   mpsc    ┌──────────┐   ringbuf   ┌──────┐ │
│  │ Decoder  │◄──────────│ Player   │────────────►│ cpal │ │
│  │ (symph.) │  seek cmd │ Control  │  f32 samples │ out  │ │
│  └──────────┘           └──────────┘             └──────┘ │
│                              ▲                            │
│                              │ atomics                    │
│                      position, paused,                    │
│                      volume, finished                     │
└──────────────────────────────────────────────┘
```

**Threads:**
1. **Main thread (Slint event loop):** UI + Timer + callback handling
2. **Decorder thread (`purepad-decoder`):** decoding + writing to ringbuf
3. **cpal audio callback:** reading from ringbuf + output **directly to the chosen device** (NO virtual microphone, NO loopbacks)

**The fundamental rule:** Purepad is a **player**, not a virtual audio device creator. It never calls `pactl`, never loads PulseAudio/PipeWire modules, never creates null sinks. It simply takes PCM samples from the decoder and sends them to the device the user specified in the "Device" field. If the user enters `Fifine Microphone Mono` — audio goes to that device. If `default` — to the system default device. Full stop.

**Synchronization:**
- PlayerControl → atomics for position/paused/finished, mutex for volume
- Timer (Slint, single-threaded) → reads position every 100ms
- Callbacks (main thread) → call seek/volume via PlayerControl
- ringbuf → lock-free SPSC between decoder thread and cpal callback

---

## Commit order

| # | Commit | What changes |
|---|--------|---------------|
| 1 | `build: add Slint 1.19 dependencies and build.rs` | Cargo.toml, build.rs |
| 2 | `feat: add full-control Slint UI with config/playing states (app.slint)` | ui/app.slint |
| 3 | `feat: drive full playback lifecycle from Slint GUI (open/analyze/play/stop)` | src/ui.rs, src/main.rs, delete src/tui.rs |
| 4 | `feat: add seek debounce and verify live volume slider binding` | ui/app.slint, src/ui.rs |
| 5 | `feat: add keyboard shortcuts, replace leaks with GuiState, hard stop` | ui/app.slint, src/ui.rs |
| 6 | `test: add manual test matrix for the full-control Slint GUI` | TESTING.md (update) |

---

## Code review checklist for the agent (before each commit)

- [ ] `cargo check --message-format=short` → 0 errors, 0 warnings
- [ ] All 14 unit tests pass (`cargo test` — only if requested)
- [ ] No `unwrap()` in production paths (use `?` or `.ok_or_else(|| anyhow!(...))`)
- [ ] All callbacks capture `Weak` references to the window (not strong)
- [ ] Timer is not dropped (forget, or stored in `GuiState`)
- [ ] `Player` is kept alive for the session and dropped on Stop/close (no leaked decoder thread)
- [ ] Property names in .slint → snake_case in Rust (hyphens → underscores)
- [ ] `in-out property` in .slint generates both a getter and a setter
- [ ] `callback` in .slint generates `on_<name>` and `invoke_<name>`
- [ ] No file over 300 lines; split into submodules if approaching the limit
- [ ] Commit message follows Conventional Commits (`feat:`, `fix:`, `build:`, `test:`, `docs:`, `chore:`)
- [ ] No global hotkey or X11-dependent crates in `Cargo.toml`

---

## Potential problems and solutions

### Slint won't compile the .slint file
- Check syntax: `inherits` (one 't'), `property`, `callback`
- Check imports: `import { Slider, LineEdit, Button } from "std-widgets.slint";`
- Run `slint-viewer ui/app.slint` for debugging (if installed)

### Callback is not invoked
- Callback names in .slint and Rust must match (accounting for snake_case)
- `on_seek_relative` in Rust for `callback seek-relative` in .slint
- Verify that `window.on_...(move || { ... })` is actually called

### The two-state UI does not switch
- `ui-state` must be set to exactly `"playing"` / `"config"` (string match is case-sensitive)
- If `if` blocks fail under compat mode, wrap each state in a named component and toggle `visible`
- The Rust timer checks `w.get_ui_state().as_str() != "playing"` — verify the string matches

### Timer does not update the UI
- `Timer::default()` → `start()` → do NOT drop the Timer!
- Check `TimerMode::Repeated` for the position timer, `SingleShot` for the seek debounce
- The position timer only updates while `ui-state == "playing"` — expected behavior

### Window "freezes" during playback
- Verify the decoder is in a SEPARATE thread
- Do NOT decode audio on the main thread/event loop
- Player::play() starts the decoder thread automatically — no changes needed

### Slint "flickers" when updating
- Timer at 100ms is fine. Reduce to 50ms if smoother is needed.
- Do NOT use `window.request_redraw()` — Slint redraws automatically when properties change.