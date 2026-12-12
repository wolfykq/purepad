# purepad

A lightweight, streaming audio player for Linux with a [Slint] GUI. It plays a
file **directly to any output device** visible to cpal — speakers, headphones,
USB headsets, HDMI outputs, or the system default. `purepad` never creates
virtual devices or loads PipeWire/PulseAudio modules; if you want to route the
sound somewhere specific, create that route yourself and point `--device` at it.

`purepad` is built for low memory and low CPU use:

- **Streaming decode** with [symphonia] — the file is never fully loaded into RAM.
- **Lock-free SPSC ring buffer** ([ringbuf]) between the decoder thread and the
  realtime audio callback; no allocation in the audio path.
- **Direct output** through [cpal] to the default device or a named one.
- **Peak normalization** to a target dBFS level (up to 120 dB of range).
- **Slint GUI**: seek, pause, volume, device list, keyboard shortcuts.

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

The GUI needs a running Wayland or X11 session.

## Routing the output

`purepad` writes PCM straight to the device you select — there is no hidden
virtual device. To send the sound into a conferencing app, create a null sink
(and its monitor source) yourself and select it as the device:

```bash
pactl load-module module-null-sink sink_name=mic_sink
pactl load-module module-remap-source master=mic_sink.monitor source_name=virtmic
```

Then pick `virtmic` as the microphone in your app and play into the sink:

```bash
purepad audio.wav --device mic_sink
```

The `Refresh` button in the GUI lists the devices the system currently exposes.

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

Playback starts as soon as the window opens; the transport button then shows
`⏸ Pause`.

| Control | Action |
|---------|--------|
| `▶ Play` / `⏸ Pause` button | Start / pause playback |
| `⏮ -5s` / `⏭ +5s` buttons | Seek ∓5 seconds |
| Position slider | Drag and release to seek |
| Volume slider | Change volume in real time |
| `Reset` button | Volume back to 0 dB |
| `Refresh` button | List the available output devices |

Keyboard shortcuts (active unless a text field or slider has focus):

| Key | Action |
|-----|--------|
| `Space` | Play / pause |
| `←` / `→` | Seek ∓5 seconds |
| `↑` / `↓` | Volume ±3 dB |
| `Esc` | Quit |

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
[slint]: https://slint.dev
