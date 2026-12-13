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

The Device field is pre-filled with `mic_sink`; press **▶ Play** in the window.

The **Refresh Devs** button lists the devices the system currently exposes.

## Usage

```bash
purepad                              # open the GUI with empty fields
purepad audio.wav --device virtmic   # pre-fill the GUI and press Play
```

Everything can be set from the window: the file path, the output device, a
normalization target, an optional initial seek position, and the transport.

### Options

Every flag is optional and only pre-fills the corresponding field in the GUI.

| Flag | Description |
|------|-------------|
| `<FILE>` | Path to the audio file (optional — editable in the GUI). |
| `-d, --device <NAME>` | Output device: `default`, or a partial, case-insensitive name match (e.g. `mic_sink`, `pulse`). |
| `-v, --volume-db <DB>` | Target peak level in dBFS (`0` = full scale, `-120`..`0`). Filled into the Target Volume field; applied on Play. |
| `-s, --seek <TIME>` | Initial position, `MM:SS` or seconds (e.g. `1:30` or `90`). |
| `-h, --help` | Show help. |
| `-V, --version` | Show version. |

### Controls

The window has two states. In the **config** state choose the file and device,
optionally analyze the file and set a target level, then click **▶ Play**.

| Control | Action |
|---------|--------|
| File field | Path to the audio file |
| `Refresh Devs` | List the available output devices under the Device field |
| Device field | Output device name (`default` or a partial match) |
| Target Volume | Normalization target in dBFS (empty = original volume) |
| `▶ Analyze` | Measure peak/RMS/duration without playing |
| `▶ Play` | Start the selected file |

In the **playing** state:

| Control | Action |
|---------|--------|
| `⏸ Pause` / `▶ Resume` | Pause or resume playback |
| `⏮ -5s` / `⏭ +5s` | Seek ∓5 seconds |
| Position slider | Drag and release to seek (debounced) |
| Volume slider | Change volume in real time |
| `Reset` | Volume back to 0 dB |
| `■ Stop` | Stop and return to the config state |

Keyboard shortcuts (active in the playing state):

| Key | Action |
|-----|--------|
| `Space` | Pause / resume |
| `←` / `→` | Seek ∓5 seconds |
| `↑` / `↓` | Volume ±3 dB |
| `Esc` | Back to config, or quit when already stopped |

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
