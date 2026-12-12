# Purepad — Implementation Plan: Slint GUI (for agent)

## Context

**Current state:** Purepad is a console-based audio player in Rust. The backend (`audio/`) is fully implemented and isolated:
- `decoder.rs` — streaming decode (symphonia), seek
- `output.rs` — cpal output, lock-free ringbuf, atomic volume/flush
- `player.rs` — dual-thread player, `PlayerControl` (thread-safe, `Clone + Send`)
- `normalize.rs` — peak/RMS analysis, gain calculation
- `cli.rs` — clap argument parser
- `tui.rs` — crossterm raw-mode controls

**Goal:** Replace the TUI (`crossterm`) with a minimal GUI using **Slint 1.19**. Do **NOT** touch the backend (`audio/`). Keep CLI arguments for specifying file, device, volume, and start position.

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

### 1.3 Remove crossterm

Remove `crossterm = "0.28"` from `[dependencies]`.

**After removing crossterm**, `src/tui.rs` will no longer compile. Do NOT delete `src/tui.rs` yet — keep it as a reference for the control logic in Phase 3. You will delete it later.

### 1.4 Temporary stub in main.rs

Comment out the import and call to `tui::run_control_loop` in `src/main.rs`, temporarily replacing it with a stub that waits indefinitely:

```rust
// TODO: remove after Slint UI is wired
while !player.control().is_finished() {
    std::thread::sleep(Duration::from_millis(100));
}
```

**Commit:** `build: add Slint 1.19 dependencies and build.rs`

---

## Phase 2: Slint UI — design and markup
**Branch:** `phase-2-ui-layout`

### 2.1 File `ui/app.slint`

Create **new file** `ui/app.slint`.

**Window layout (minimal design):**

```
┌──────────────────────────────────────────────┐
│  🎵 Purepad                                  │
├──────────────────────────────────────────────┤
│  File: [________________] [Browse...]        │
│  Device: [Fifine Micropho_] [Refresh]  ← real output device, NOT virtual
│  Peak: -3.2 dBFS  │  Duration: 03:45         │
├──────────────────────────────────────────────┤
│  ▶ 01:23 ═════════○══════════ 03:45          │
│  [⏮ -5s] [⏭ +5s]  [⏯ Pause]│
│  [⏮ -5s] [⏭ +5s]  [⏯ Pause]                │
├──────────────────────────────────────────────┤
│  Vol: -6.0 dB  [════════○═══════]│
│  [Reset Vol]                                 │
├──────────────────────────────────────────────┤
│  Status: Playing...                          │
└──────────────────────────────────────────────┘
```

**Full `.slint` code:**

```slint
// ui/app.slint — minimal Purepad GUI
import { Slider, LineEdit } from "std-widgets.slint";

export component MainWindow inherits Window {
    title: "Purepad";
    preferred-width: 520px;
    preferred-height: 360px;

    // --- Properties (read/write from Rust) ---
    in-out property <string> file-path: "";
    in-out property <string> device-name: "default";
    in-out property <string> status-text: "Ready";
    in-out property <string> time-current: "00:00";
    in-out property <string> time-total: "--:--";
    in-out property <string> volume-db: "+0.0 dB";
    in-out property <string> peak-db: "--.- dBFS";
    in-out property <bool> playing: false;
    in-out property <float> progress: 0.0;         // 0.0 .. 1.0
    in-out property <float> volume-slider: 0.5;     // 0.0 .. 1.0 mapped to dB

    // --- Callbacks (invoked by UI, handled by Rust) ---
    callback play-clicked();
    callback pause-clicked();
    callback seek-relative(/* delta */ float);
    callback seek-absolute(/* seconds */ float);
    callback adjust-volume-db(/* delta */ float);
    callback reset-volume();
    callback device-refresh();

    // --- Layout ---
    VerticalLayout {
        padding: 12px;
        spacing: 8px;

        // Row 1: file path + browse
        HorizontalLayout {
            spacing: 6px;
            alignment: start;
            Text { text: "File:"; vertical-alignment: center; }
            LineEdit {
                text <=> root.file-path;
                placeholder-text: "Path to audio file...";
            }
            Button {
                text: "Pick...";
                clicked => { root.file-path = "File picker not implemented yet"; }
            }
        }

        // Row 2: device
        HorizontalLayout {
            spacing: 6px;
            Text { text: "Device:"; vertical-alignment: center; }
            LineEdit {
                text <=> root.device-name;
                placeholder-text: "default";
            }
            Button {
                text: "Refresh";
                clicked => { root.device-refresh(); }
            }
        }

        // Row 3: info line (peak + duration)
        HorizontalLayout {
            spacing: 16px;
            Text { text: "Peak: " + root.peak-db; }
            Text { text: "Duration: " + root.time-total; }
        }

        // Row 4: progress bar + time labels
        HorizontalLayout {
            spacing: 8px;
            Text { text: root.time-current; font-size: 14px; }
            Slider {
                min: 0.0;
                max: 1.0;
                value <=> root.progress;
                changed(pos) => {
                    // seek position via callback — Rust multiplies by duration
                    root.seek-absolute(pos);
                }
            }
            Text { text: root.time-total; font-size: 14px; }
        }

        // Row 5: transport buttons
        HorizontalLayout {
            spacing: 8px;
            alignment: center;
            Button {
                text: "⏮ -5s";
                clicked => { root.seek-relative(-5.0); }
            }
            Button {
                text: root.playing ? "⏸ Pause" : "▶ Play";
                clicked => {
                    if root.playing {
                        root.pause-clicked();
                    } else {
                        root.play-clicked();
                    }
                }
            }
            Button {
                text: "⏭ +5s";
                clicked => { root.seek-relative(5.0); }
            }
        }

        // Row 6: volume slider
        HorizontalLayout {
            spacing: 8px;
            Text { text: "Vol: " + root.volume-db; }
            Slider {
                min: 0.0;
                max: 1.0;
                value <=> root.volume-slider;
            }
            Button {
                text: "Reset";
                clicked => { root.reset-volume(); }
            }
        }

        // Row 7: status bar
        Text {
            text: root.status-text;
            font-size: 12px;
            color: #888888;
        }
    }
}
```

**Key Slint syntax points (1.5 compat mode):**
- `in-out property` → Rust can both read and write
- `callback` → UI invokes, Rust handles
- `test <=> root.prop` → two-way binding
- `changed(pos) => { ... }` → fires when slider moves
- `clicked => { ... }` → button pressed
- Inheritance: `inherits Window` (exactly one 't' in `inherits`)

**Important about Slider:**
- Slint Slider returns a float from min to max (0.0 .. 1.0)
- Tracking "when the user releases the slider" → use `changed()` callback
- There is NO `moved()` in Slint
- Complexity: seeking should happen on slider release, not every pixel. Solution: in Rust handler `seek-absolte`, add debounce or coefficient. For v1 — simple implementation: seek on every `changed`. Acceptable for a first GUI.

### 2.2 Verify compilation

```bash
cargo check --message-format=short
```

At this stage, `cargo check` must pass **successfully** — `build.rs` compiles `app.slint`, Rust code receives `MainWindow` from the `include_modules!()` macro.

**Possible errors:**
- `unknown type Slider` → add `import { Slider } from "std-widgets.slint";` at the top
- `unknown type LineEdit` → add `import { LineEdit } from "std-widgets.slint";`
- `expected 'inherits'` → check for exactly one 't' in `inherits`

**Commit:** `feat: add minimal Slint UI layout (app.slint)`

---

## Phase 3: Rust glue — connecting UI to the audio backend
**Branch:** `phase-3-glue`

### 3.1 New file `src/ui.rs`

**Task:** Replace `src/tui.rs`. Create a function `run_gui(player, peak_db, cli)` that:
1. Creates `MainWindow::new()`
2. Sets initial property values from CLI and PlayerControl
3. Wires button and slider callbacks to PlayerControl methods
4. Starts a Slint `Timer` for periodic position updates (every 100ms)
5. Calls `window.run()` → enters the Slint event loop

```rust
// src/ui.rs — Slint GUI glue
use std::rc::Rc;
use std::cell::RefCell;
use std::time::Duration;

use anyhow::Result;
use slint::{ComponentHandle, Timer, TimerMode, Weak};

use crate::audio::player::PlayerControl;
use crate::cli::Cli;

// Include the generated Slint code from build.rs
slint::include_modules!();

pub fn run_gui(
    player: PlayerControl,
    peak_db: Option<f32>,
    cli: &Cli,
) -> Result<()> {
    let window = MainWindow::new()?;

    // --- Set initial properties from CLI args ---
    window.set_file-path(cli.file.display().to_string().into());
    window.set_device-name(cli.device.clone().into());
    window.set_peak-db(
        peak_db.map(|v| format!("{:.1} dBFS", v)).unwrap_or_else(|| "--.- dBFS".into()).into()
    );
    window.set_time-total(
        player.duration().map(format_time).unwrap_or_else(|| "--:--".into()).into()
    );
    window.set_status-text("Ready — press Play to start".into());

    // --- Wipe up callbacks ---
    let player_weak = Rc::new(RefCell::new(player));

    // Play
    {
        let pw = player_weak.clone();
        let win_weak = window.as_weak();
        window.on_play-clicked(move || {
            let mut p = pw.borrow_mut();
            p.set_paused(false);
            win_weak.upgrade_in_event_loop(move |w| {
                w.set_playing(true);
                w.set_status-text("Playing...".into());
            }).ok();
        });
    }

    // Pause
    {
        let pw = player_weak.clone();
        let win_weak = window.as_weak();
        window.on_pause-clicked(move || {
            let p = pw.borrow();
            p.set_paused(true);
            win_weak.upgrade_in_event_loop(move |w| {
                w.set_playing(false);
                w.set_status-text("Paused".into());
            }).ok();
        });
    }

    // Seek relative (±5s / ±30s buttons)
    {
        let pw = player_weak.clone();
        window.on_seek-relative(move |delta| {
            let p = pw.borrow();
            p.seek_relative(delta);
        });
    }

    // Seek absolute (from slider)
    {
        let pw = player_weak.clone();
        window.on_seek-absolute(move |fraction| {
            let p = pw.borrow();
            if let Some(duration) = p.duration() {
                let target = (fraction * duration).clamp(0.0, duration);
                let current = p.position();
                if (target - current).abs() > 1.0 {
                    p.seek(targert);
                }
            }
        });
    }

    // Adjust volume by dB delta
    {
        let pw = player_weak.clone();
        let win_weak = window.as_weak();
        window.on_adjust-volume-db(move |delta| {
            let p = pw.borrow();
            let new_db = p.adjust_volume_db(delta);
            win_weak.upgrade_in_event_loop(move |w| {
                w.set_volume-db(format!("{:+.1} dB", new_db).into());
                w.set_volume-slider(db_to_slider(new_db));
            }).ok();
        });
    }

    // Reset volume to 0 dB
    {
        let pw = player_weak.clone();
        let win_weak = window.as_weak();
        window.on_reset-volume(move || {
            let p = pw.borrow();
            p.set_volume_multiplier(1.0);
            win_weak.upgrade_in_event_loop(move |w| {
                w.set_volume-db("+0.0 dB".into());
                w.set_volume-slider(0.5);
            }).ok();
        });
    }

    // --- Periodic position updater (100ms timer) ---
    {
        let pw = player_weak.clone();
        let dur_opt = pw.borrow().duration(); // snapshot duration
        let win_weak = window.as_weak();
        let timer = Timer::default();
        timer.start(TimerMode::Repeated, Duration::from_millis(100), mve || {
            let p = pw.borrow();
            let pos = p.position();
            let finished = p.is_finished();
            drop(p); // release borrow before upgrade

            win_weak.upgrade_in_event_loop(move |w| {
                w.set_time-current(format_time(pos).into());
                if let Some(dur) = dur_opt {
                    if dur > 0.0 {
                        w.set_progress((pos / dur).clamp(0.0, 1.0) as f32);
                    }
                }
                if finished {
                    w.set_playing(false);
                    w.set_status-text("Finished".into());
                }
            }).ok();
        });
        // Leak timer intentionally — it must live until the event loop ends
        std::mem::forget(timer);
    }

    // --- Run the event loop ---
    window.set_playing(false);
    window.run()?;

    Ok(())
}

// --- Helpers ---

fn format_time(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

/// Map dB volume to slider 0..1 range.
/// -120 dB → 0.0,  0 dB → 0.5,  +40 dB → 1.0
fn db_to_slider(db: f32) -> f32 {
    let norm = (db + 120.0) / 160.0; // 160 dB range centered on 0
    norm.clamp(0.0, 1.0)
}

/// Map slider 0..1 to dB.
fn slider_to_db(slider: f32) -> f32 {
    slider * 160.0 - 120.0
}
```

### 3.2 Key architectural decisions

**Why `Rc<RefCell<PlayerControl>>` and not `Arc<Mutrex<>>`:**
- PlayerControl is already `Clone + Send`, all fields are atomics/mutexes internally
- Slint callbacks execute on the main thread (event loop)
- `Rc` is sufficient (single-threaded access)
- Timer also runs on the main thread (`!Send`) → everything is single-threaded → `Rc<RefCell<>>` works

**Why `window.as_weak()` in callbacks:**
- Callbacks must capture only a weak reference to the window, otherwise → reference cycle and leak
- `upgrade_in_event_loop()` — safe way to update UI from a callback on the main thread

**Why `std::mem::forget(timer)`:**
- Timer stops on drop. But it must live for the entire lifetime of the window.
- `forget` prevents drop. The window discards the Timer when the event loop ends.

**Alternative:** Store the Timer in a struct that lives until the end of `run()`:
```rust
struct GuiState {
    _timer: Timer,
}
```
But `forget` is simpler for v1.

### 3.3 Update `src/main.rs`

Replace the temporary stub and the `tui` import with `ui`:

```rust
// Remove: mod tui;
// Add:
mod ui;

// In the run() function, replace:
// tui::run_control_loop(player.control(), peak_db)?;
// With:
ui::run_gui(player.control(), peak_db, &cli)?;
```

Delete the file `src/tui.rs`.

**Commit:** `feat: wire Slint GUI to audio backend (ui.rs)`

---

## Phase 4: UI improvements — volume slider and position slider
**Branch:** `phase-4-sliders`

### 4.1 Volume slider — bidirectional binding

Problem: the volume slider must:
- Move when the user drags it
- Change volume in real-time as it moves

Slint solution:
```slint
Slider {
    min: 0.0;
    max: 1.0;
    value <=> root.volume-slider;
    changed(pos) => {
        // slider→dB conversion happens in Rust
        root.adjust-volume-from-slider();
    }
}
```

**Important:** `changed()` in Slint fires **after** `value` has already been updated by the two-way binding `<=>`. Therefore the callback only needs to signal the change; Rust reads `get_volume-slider()` and converts to dB.

**Revised approach in `ui.rs`:**
- Slider changes → callback `adjust-volume-from-slider`
- Rust reads `window.get_volume-slider()` → `slider_to_db(value)` → `player.set_volume_multiplier(...)`

```rust
window.on_adjust-volume-from-slider(move || {
    let w = win_weak.upgrade().unwrap();
    let slider_val = w.get_volume-slider();
    let target_db = slider_to_db(slider_val);
    let p = pw.borrow();
    p.set_volume_multiplier(db_to_linear(target_db));
    w.set_volume-db(format!("{:+.1} dB", target_db).into());
});
```

### 4.2 Position slider — seek on release

Problem: `changed()` fires on EVERY slider pixel movement. This would flood seek commands.

**Solution (compromise for v1):**
- Seek only when the change is significant (> 1 second difference)
- Or add debounce logic in Rust

**Simple implementation (no debounce):**
```rust
window.on_seek-absolute(move |fraction| {
    let p = pw.borrow();
    if let Some(dur) = p.duration() {
        let target = (fraction * dur).clamp(0.0, dur);
        let current = p.position();
        if (target - current).abs() > 1.0 {
            p.seek(targert);
        }
    }
});
```

### 4.3 Clean up redundant callbacks from .slint

Replace `adjust-volume-db(delta)` and `seek-absolte(fraction)` with:
```slint
callback adjust-volume-from-slider();
callback seek-from-slider(/* fraction */ float);
```

And keep `seek-relative(delta)` only for the ±5s buttons.

**Commit:** `feat: add volume and position sliders with bidirectional binding`

---

## Phase 5: Final polish
**Branch:** `phase-5-polish`

### 5.1 Device refresh

The "Refresh" button must enumerate **real output devices** via cpal and display them in the UI. No virtual devices are created — only what already exists in the system (speakers, headphones, HDMI, USB headsets like "Fifine Microphone Mono", etc.).

Options:
- **Simple:** show the list in the status line
- **Complex:** ComboBox with the list (but ComboBox in Slint 1.5 may be unstable)

For v1: on "Refresh" click → Rust reads `output::list_output_devices()` → updates `status-text`.

```rust
window.on_device-refresh(move || {
    let devices = crate::audio::output::list_output_devices();
    let list = if devices.is_empty() {
        "(none)".to_string()
    } else {
        devices.join(", ")
    };
    win_weak.upgrade_in_event_loop(move |w| {
        w.set_status-text(format!("Devices: {}", list).into());
    }).ok();
});
```

### 5.2 Keyboard shortcuts

Slint supports `FocusScope` and `key-pressed`/`key-relesed`. Add:

```slint
// In the root VerticalLayout:
key-pressed(event) => {
    if event.text == " " {
        // Space → Play/Pause
        if root.playing {
            root.pause-clicked();
        } else {
            root.play-clicked();
        }
        return accept;
    }
    reject
}
```

Supported keys:
- `Space` — play/pause
- `Left` — seek -5s
- `Right` — seek +5s
- `Up` — volume +3 dB
- `Down` — volume -3 dB
- `Escape` — quit (call `window.hide()`)

**Important:** `event.text` in Slint returns a `SharedString`. For arrow keys — check `event.text == ""` and `event.modifiers`. Use `event.key` enum for non-character keys if available.

### 5.3 Window close handling

```rust
window.on_close_requested(move || {
    slint::CloseRequestResponse::HideWindow
});
```

### 5.4 Dead code removal

- Delete `src/tui.rs` (if not already deleted)
- Clean up unused imports in `main.rs`
- `cargo check` → 0 warnings

**Commit:** `feat: add device refresh, keybord shortcuts, window close handling`

---

## Phase 6: Verification and debugging
**Branch:** `phase-6-verify`

### 6.1 Automated checks

```bash
cago check --message-format=short  # 0 errors, 0 warnings
cago test                          # 14 tests (all existing unit tests pass)
cago clippy                        # no warnings (optional)
```

### 6.2 Manual testing (verified by a human, NOT the agent)

| Scenario | Expectation |
|----------|-------------|
| `purepad file.mp3` | GUI opens with the file path, Play button active |
| Click "▶ Play" | Playback starts, progress bar moves |
| Click "⏸ Pause" | Pause, progress bar freezes |
| Drag position slider | Seeks to the new position |
| Click "-5s" / "+5s" | Seeks ±5 seconds |
| Drag volume slider | Volume changes in real-time |
| Click "Reset" volume | Volume returns to 0 dB |
| `--device hdmi` | Device field shows "hdmi" |
| `--volume-db -6` | Normalization applied, peak shown |
| `--seek 1:30` | Playback starts at 1:30 |
| Close window | Process exits cleanly |
| Space (keyboard) | Play/Pause |
| ← / → (keyboard) | Seek ±5s |

### 6.3 Edge cases

- File not found → error in status line, window stays open
- Device not found → error, list of available devices shown
- Dragging slider to end → file finishes, Play button changes to "Finished"

**Commit:** `test: add manual test matrix for Slint GUI`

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
                                     │ Rc<RefCell<PlayerControl>>
                                     │ .position(), .is_finished(),
                                     │ .seek(), .set_paused(),
                                     │ .adjust_volume_db(), etc.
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
| 2 | `feat: add minimal Slint UI layout (app.slint)` | ui/app.slint |
| 3 | `feat: wire Slint GUI to audio backend (ui.rs)` | src/ui.rs, src/main.rs, delete src/tui.rs |
| 4 | `feat: add volume and position sliders with bidirectional binding` | ui/app.slint, src/ui.rs |
| 5 | `feat: add device refresh, keybord shortcuts, window close handling` | ui/app.slint, src/ui.rs |
| 6 | `test: add manual test matrix for Slint GUI` | TESTING.md (update) |

---

## Code review checklist for the agent (before each commit)

- [ ] `cargo check --message-format=short` → 0 errors, 0 warnings
- [ ] All 14 unit tests pass (`cargo test` — only if requested)
- [ ] No `unwrap()` in production paths (use `?` or `.ok_or_else(|| anyhow!(...))`)
- [ ] All callbacks capture `Weak` references to the window (not strong)
- [ ] Timer is not dropped (forget or stored in GuiState)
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
- `on_seek-relative` in Rust for `callback seek-relative` in .slint
- Verify that `window.on_...(move || { ... })` is actually called

### Timer does not update the UI
- Timer::default() → start() → do NOT drop the Timer!
- Check `TimerMode::Repeated` (not `SingleShot`)

### Window "freezes" during playback
- Verify the decoder is in a SEPARATE thread
- Do NOT decode audio on the main thread/event loop
- Player::play() starts the decoder thread automatically — no changes needed

### Slint "flickers" when updating
- Timer at 100ms is fine. Reduce to 50ms if smoother is needed.
- Do NOT use `window.request_redraw()` — Slint redraws automatically when properties change.