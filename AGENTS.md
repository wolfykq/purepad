# Project Rules & Context

## 1. Language & Token Efficiency
- **Thinking & Reasoning:** Think, plan, and perform all internal reasoning (`<thought>` / reasoning blocks) **strictly in English**. English uses significantly fewer tokens than Russian and yields higher accuracy for Rust programming.
- **Code & Comments:** Write all code, identifiers, commit messages, logs, and inline comments **strictly in English**.
- **User Communication:** Reply to the user in **Russian**, keeping answers concise and action-oriented.

## 2. Environment & Stack
- **OS & Environment:** Arch Linux, Wayland (Hyprland), PipeWire.
- **Language:** Rust (2021 edition).
- **Goal:** Lightweight soundpad (`rustpad`) playing audio directly to the default output device (no virtual microphones).
- **Key Crates:**
  - Audio: `rodio` (isolated in a dedicated `std::thread` due to `!Send` on `OutputStream`, controlled via `std::sync::mpsc`).
  - GUI: `eframe` / `egui`.
  - CLI & IPC: `clap` + Unix Domain Socket (`$XDG_RUNTIME_DIR/rustpad.sock`).
  - Config: `serde` + `toml` (`~/.config/rustpad/config.toml`).

## 3. Build & Verification (Token Optimization)
- **NEVER run `cargo run` or launch the GUI binary.** You are running in a headless environment without access to audio hardware or a display server.
- **Verify code ONLY using:**
  ```bash
  cargo check --message-format=short
  ```
- Do NOT run `cargo build` or `cargo test` unless explicitly requested by the user.
- Fix compiler warnings (`dead_code`, `unused_imports`) only after the core logic compiles cleanly.

## 4. Coding Conventions & Architecture
- **No Global Hotkey Crates:** Do NOT use `rdev`, `global-hotkey`, or X11-dependent crates—they fail under Wayland/Hyprland. All external triggers must go through CLI flags -> Unix Domain Socket.
- **Thread Safety:** Keep `rodio::OutputStream` strictly inside its own `std::thread`. Never try to send it across threads or store it in `egui::App`.
- **Error Handling:** Use `anyhow::Result` for application-level errors and avoid `.unwrap()` in production paths (especially when reading configs, parsing socket messages, or decoding audio files).
- **Modularity:** Keep files small and focused (`main.rs`, `audio.rs`, `ipc.rs`, `config.rs`, `ui.rs`). Avoid monolithic files over 300 lines.

## 5. Agent Workflow & Budget Guardrails
- Follow `SPEC.md` step by step. Implement only the current requested module before moving to the next.
- **3-Strike Rule:** If `cargo check` fails on the exact same error after **3 consecutive attempts**, STOP editing, explain the blocker concisely, and ask the user for guidance. Do not loop endlessly.
- Before writing code with unfamiliar crate APIs (`rodio`, `eframe`), check actual crate versions in `Cargo.toml` or use available documentation tools instead of guessing deprecated methods.
