# Testing

`purepad` decodes audio and writes it to a cpal output device. Automated tests
cover the pure logic (duration parsing, gain math, resampling, channel mapping);
everything that touches real audio hardware is verified manually.

## Automated tests

```bash
cargo test
```

| Test | Covers |
|------|--------|
| `cli::tests` | `MM:SS` / plain-second duration parsing and rejection of garbage |
| `normalize::tests` | dB↔linear conversion, gain for target, target clamping |
| `player::tests` | resampler (passthrough, up/downsample, chunk continuity), channel mapping |
| `tui::tests` | status-line time formatting |

## Selecting an output device

List available devices:

```bash
purepad --help   # shows --device flag
```

The `--device` flag accepts a partial, case-insensitive match. If the
requested device isn't found, `purepad` prints all available devices and exits.

Omitting `--device` (or passing `--device default`) uses the system default.

## Manual testing without speakers

A virtual null sink lets you observe the output silently:

```bash
pactl load-module module-null-sink sink_name=mic_sink
pactl load-module module-remap-source master=mic_sink.monitor source_name=virtmic
```

Then either select the sink with `--device mic_sink` (or a partial match such as
`null`) or record the monitor with `parecord --device=mic_sink.monitor out.wav`.

## Format / channel matrix

Play one file of each format and confirm clean audio, correct pitch and a live
status line:

| Case | Command |
|------|---------|
| WAV mono | `purepad mono.wav --device mic_sink` |
| WAV stereo | `purepad stereo.wav --device mic_sink` |
| MP3 | `purepad track.mp3 --device mic_sink` |
| FLAC | `purepad track.flac --device mic_sink` |
| OGG Vorbis | `purepad track.ogg --device mic_sink` |

Also confirm resampling: play a 44.1 kHz file to a 48 kHz device and vice versa
(pitch must stay correct, not shifted).

## Interactive controls

| Action | Expectation |
|--------|-------------|
| `→` / `←` | jump ±5 s, audio restarts at the new position |
| `Shift+→` / `Shift+←` | jump ±30 s |
| `↑` / `↓` | volume ±3 dB, audible immediately (no 2 s lag) |
| `Space` | pause/resume; pause is immediate |
| `1` `:` `3` `0` `Enter` | seek to 01:30 |
| `Esc` with pending input | cancels the input, does not quit |
| `q` / `Esc` / `Ctrl+C` | quit and restore the terminal |

## Edge cases

- **File not found** → `error: failed to open '...'`, exit code 1.
- **Non-audio file** (e.g. `file.txt`) → `error: unsupported audio format: ...`.
- **Unknown device** → lists available devices, exit code 1.
- **Gain > 40 dB** → prints a warning about an unusually quiet file.
- **Seek past the end** → clamped to the duration; playback finishes.
- **Seek to 0 on a fresh file** → no audible glitch (buffer is flushed).
- **Ctrl+C / `q`** → terminal restored, no dangling `purepad-decoder` thread.
- **Piped input** (no TTY) → plays to the end without the control loop.
- **Memory** → stream is decoded in place; RSS should stay flat regardless of
  file size (verify with `heaptrack` or `/usr/bin/time -v`).
