# purepad

A lightweight, streaming audio player for Linux that plays a file into a
**virtual microphone**. Point your conferencing/streaming app at the virtual
source and play sounds into the call — no virtual cable plumbing required
beyond one PulseAudio/PipeWire module.

`purepad` is built for low memory and low CPU use:

- **Streaming decode** with [symphonia] — the file is never fully loaded into RAM.
- **Lock-free SPSC ring buffer** ([ringbuf]) between the decoder thread and the
  realtime audio callback; no allocation in the audio path.
- **Direct output** through [cpal] to the default device or a named one.
- **Peak normalization** to a target dBFS level (up to 120 dB of range).
- **Interactive terminal controls**: seek, pause, volume.

## Install

From a local checkout:

```bash
cargo install --path .
```

Or, once published:

```bash
cargo install purepad
```

Building from source on Debian/Ubuntu requires the ALSA development headers:

```bash
sudo apt-get install libasound2-dev
```

## Virtual microphone setup

PipeWire/PulseAudio exposes a "null sink"; its monitor becomes a source you can
select in your apps.

```bash
pactl load-module module-null-sink sink_name=mic_sink
pactl load-module module-remap-source master=mic_sink.monitor source_name=virtmic
```

Then select `virtmic` as the microphone in your app and play into the sink:

```bash
purepad audio.wav --device mic_sink
```

To make it permanent, add the two `pactl` lines to your PipeWire/PulseAudio
startup configuration.

## Usage

```bash
purepad audio.wav --device virtmic --volume-db -6
```

### Options

| Flag | Description |
|------|-------------|
| `<FILE>` | Path to the audio file (required). |
| `-d, --device <NAME>` | Output device: `default`, or a partial, case-insensitive name match (e.g. `mic_sink`, `pulse`). |
| `-v, --volume-db <DB>` | Target peak level in dBFS (`0` = full scale, `-120`..`0`). Runs one analysis pass and normalizes to it. Omit to play at the original volume. |
| `-s, --seek <TIME>` | Start position, `MM:SS` or seconds (e.g. `1:30` or `90`). |
| `-h, --help` | Show help. |
| `-V, --version` | Show version. |

### Controls

| Key | Action |
|-----|--------|
| `←` / `→` | Seek ∓5 seconds |
| `Shift+←` / `Shift+→` | Seek ∓30 seconds |
| `↑` / `↓` | Volume ±3 dB |
| `Space` | Pause / resume |
| `0`-`9`, `:` | Type a timestamp, then `Enter` to seek |
| `q` / `Esc` / `Ctrl+C` | Quit |

Supported formats: MP3, AAC/M4A, FLAC, OGG Vorbis, WAV. Sample rate and channel
count are converted to whatever the output device accepts.

## How it works

```
Audio file ──► symphonia decoder ──► ring buffer ──► cpal callback ──► device
                     ▲                    ▲
                     │ seek (mpsc)        │ volume / flush / level (atomics)
                     └────────── PlayerControl ──────────┘
```

The decoder runs on its own thread and streams PCM into a lock-free ring buffer.
A cpal callback drains that buffer in the realtime audio thread, applies the
volume multiplier and writes to the device. Seeking and pausing go through an
`mpsc` channel and atomics, so the audio callback never blocks.

See [TESTING.md](TESTING.md) for the manual test matrix and edge cases.

## License

MIT — see [LICENSE](LICENSE).

[symphonia]: https://github.com/pdeljanov/symphonia
[cpal]: https://github.com/RustAudio/cpal
[ringbuf]: https://github.com/agerasev/ringbuf
