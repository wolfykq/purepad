# Testing

`purepad` decodes audio and writes it to a cpal output device through a Slint
GUI. Automated tests cover the pure logic (duration parsing, gain math,
resampling, channel mapping, volume mapping); everything that touches real audio
hardware or the display is verified manually.

## Automated tests

```bash
cargo test
```

| Test | Covers |
|------|--------|
| `cli::tests` | `MM:SS` / plain-second duration parsing and rejection of garbage |
| `normalize::tests` | dB↔linear conversion, gain for target, target clamping |
| `player::tests` | resampler (passthrough, up/downsample, chunk continuity), channel mapping |
| `ui::helpers::tests` | time formatting, dB↔slider round trip (0 dB at midpoint), linear multiplier |

The suite currently has 17 tests.

Other CI checks:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
```

## Selecting an output device

The **Device** field shows the device chosen with `--device` (default:
`default`). Click **Refresh Devs** to list every real output device the system
exposes; the names appear under the Device field.

The device value accepts a partial, case-insensitive match. If the requested
device isn't found, the status line lists all available devices.

Omitting `--device` (or passing `--device default`) uses the system default.
The device is resolved when **▶ Play** is pressed.

## Manual testing without speakers

A virtual null sink lets you observe the output silently. This sink is created
by you for testing only — `purepad` itself never creates virtual devices:

```bash
pactl load-module module-null-sink sink_name=mic_sink
pactl load-module module-remap-source master=mic_sink.monitor source_name=virtmic
```

Then either select the sink in the Device field (or a partial match such as
`null`) or record the monitor with `parecord --device=mic_sink.monitor out.wav`.

## Format / channel matrix

Open one file of each format from the GUI (or pass it on the command line),
press **▶ Play**, and confirm clean audio, correct pitch and a moving progress
bar:

| Case | Command |
|------|---------|
| WAV mono | `purepad mono.wav --device mic_sink` |
| WAV stereo | `purepad stereo.wav --device mic_sink` |
| MP3 | `purepad track.mp3 --device mic_sink` |
| FLAC | `purepad track.flac --device mic_sink` |
| OGG Vorbis | `purepad track.ogg --device mic_sink` |

Also confirm resampling: play a 44.1 kHz file to a 48 kHz device and vice versa
(pitch must stay correct, not shifted).

## Full-control GUI manual test matrix

The window starts in the **config** state. Everything below is driven from the
UI; CLI flags only pre-fill fields.

| Scenario | Expectation |
|----------|-------------|
| `purepad` (no args) | GUI opens in config state with empty fields |
| `purepad file.mp3` | GUI opens in config state, file field pre-filled |
| Type a path, click `▶ Play` | Plays without any CLI arguments |
| Click `Refresh Devs` | Real device list appears under the Device field |
| Click `▶ Analyze` | Peak/RMS/duration shown; status confirms analysis |
| Click `▶ Play` | Switches to playing state, audio starts, progress moves |
| Click `⏸ Pause` / `▶ Resume` | Pause/resume; progress freezes/resumes |
| Drag position slider | Seeks once the drag stops (debounced) |
| Click `-5s` / `+5s` | Seeks ∓5 seconds |
| Drag volume slider | Volume changes in real-time; label tracks |
| Click `Reset` | Volume returns to 0 dB |
| Click `■ Stop` | Returns to config state; decoder thread joined |
| Play again after Stop | New session starts cleanly |
| `--device hdmi` | Device field pre-filled with `hdmi` |
| `--volume-db -6` | Target field pre-filled; normalization applied on Play |
| `--seek 1:30` | Seek field pre-filled; playback starts at 01:30 |
| Close window | Process exits cleanly, no dangling `purepad-decoder` thread |

### Keyboard shortcuts

Shortcuts are active in the playing state (text fields are gone then).

| Key | Action |
|-----|--------|
| `Space` | Pause / resume |
| `←` / `→` | Seek ∓5 seconds |
| `↑` / `↓` | Volume ±3 dB |
| `Esc` | Back to config, or quit when already stopped |

## Edge cases

- **File not found** → error in the status line; the window stays open in the
  config state.
- **Non-audio file** (e.g. `file.txt`) → status line shows the unsupported
  format error; no playback starts.
- **Unknown device** → status line lists the available devices; no playback
  starts.
- **Invalid target volume / seek text** → clear error, no playback starts.
- **Gain > 40 dB** → logs a warning about an unusually quiet file.
- **Seek past the end** → clamped to the duration; playback finishes.
- **Seek to 0 on a fresh file** → no audible glitch (buffer is flushed).
- **Progress slider dragged to the end** → file finishes, status shows
  `Finished`.
- **Stop during playback** → audio halts immediately, decoder thread joined,
  no leak.
- **Close the window or press `Esc` twice** → process exits, no dangling
  `purepad-decoder` thread.
- **Memory** → stream is decoded in place; RSS should stay flat regardless of
  file size (verify with `heaptrack` or `/usr/bin/time -v`).
