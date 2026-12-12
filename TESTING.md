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
| `ui::tests` | time formatting, dB↔slider round trip, linear multiplier |

Other CI checks:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
```

## Selecting an output device

The **Device** field shows the device chosen with `--device` (default:
`default`). Click **Refresh** to list every real output device the system
exposes; the names appear in the status line.

The `--device` flag accepts a partial, case-insensitive match. If the requested
device isn't found, `purepad` prints all available devices and exits.

Omitting `--device` (or passing `--device default`) uses the system default.

## Manual testing without speakers

A virtual null sink lets you observe the output silently. This sink is created
by you for testing only — `purepad` itself never creates virtual devices:

```bash
pactl load-module module-null-sink sink_name=mic_sink
pactl load-module module-remap-source master=mic_sink.monitor source_name=virtmic
```

Then either select the sink with `--device mic_sink` (or a partial match such as
`null`) or record the monitor with `parecord --device=mic_sink.monitor out.wav`.

## Format / channel matrix

Play one file of each format and confirm clean audio, correct pitch and a moving
progress bar:

| Case | Command |
|------|---------|
| WAV mono | `purepad mono.wav --device mic_sink` |
| WAV stereo | `purepad stereo.wav --device mic_sink` |
| MP3 | `purepad track.mp3 --device mic_sink` |
| FLAC | `purepad track.flac --device mic_sink` |
| OGG Vorbis | `purepad track.ogg --device mic_sink` |

Also confirm resampling: play a 44.1 kHz file to a 48 kHz device and vice versa
(pitch must stay correct, not shifted).

## GUI manual test matrix

Playback starts as soon as the window opens, so the button shows `⏸ Pause`.

| Scenario | Expectation |
|----------|-------------|
| `purepad file.mp3` | GUI opens, file path shown, button shows `⏸ Pause` |
| Click `⏸ Pause` | Audio pauses, progress bar freezes, button shows `▶ Play` |
| Click `▶ Play` | Playback resumes, progress bar moves |
| Drag position slider | Seeks to the released position |
| Click `-5s` / `+5s` | Seeks ∓5 seconds |
| Drag volume slider | Volume changes in real-time, label follows |
| Click `Reset` | Volume returns to 0 dB |
| `--device hdmi` | Device field shows `hdmi` |
| `--volume-db -6` | Normalization applied, peak shown in the info line |
| `--seek 1:30` | Playback starts at 01:30 |
| Click `Refresh` | Status line lists the available output devices |
| Close the window | Process exits cleanly |

### Keyboard shortcuts

The window keeps keyboard focus unless a text field or slider is focused.

| Key | Action |
|-----|--------|
| `Space` | Play / pause |
| `←` / `→` | Seek ∓5 seconds |
| `↑` / `↓` | Volume ±3 dB |
| `Esc` | Quit (hides the window) |

## Edge cases

- **File not found** → `error: failed to open '...'`, exit code 1.
- **Non-audio file** (e.g. `file.txt`) → `error: unsupported audio format: ...`.
- **Unknown device** → lists available devices, exit code 1.
- **Gain > 40 dB** → prints a warning about an unusually quiet file.
- **Seek past the end** → clamped to the duration; playback finishes.
- **Seek to 0 on a fresh file** → no audible glitch (buffer is flushed).
- **Close the window or press `Esc`** → process exits, no dangling
  `purepad-decoder` thread.
- **Memory** → stream is decoded in place; RSS should stay flat regardless of
  file size (verify with `heaptrack` or `/usr/bin/time -v`).
