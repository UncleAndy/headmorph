<p align="center">
  <img src="packaging/linux/headmorph.png" width="120" alt="HeadMorph icon">
</p>

<h1 align="center">HeadMorph</h1>

<p align="center">
  Headphone tonal correction for Linux, Windows and macOS.<br>
  Routes system audio through a virtual sink, applies a minimum-phase FIR correction
  from your headphones to a target sound, and plays the result to the physical output you choose.
</p>

<p align="center">
  <a href="https://github.com/UncleAndy/headmorph/releases"><img src="https://img.shields.io/badge/version-0.1.2-blue?style=flat-square" alt="Version 0.1.2"></a>
  <img src="https://img.shields.io/badge/platform-Linux%20%7C%20Windows%20%7C%20macOS-informational?style=flat-square" alt="Platforms: Linux, Windows, macOS">
  <img src="https://img.shields.io/badge/language-Rust-orange?style=flat-square" alt="Rust">
  <img src="https://img.shields.io/badge/license-MIT-green?style=flat-square" alt="MIT License">
</p>

## What is HeadMorph?

HeadMorph makes your headphones sound closer to another headphone model. Pick the
headphones you own and the sound you want to match; HeadMorph builds a correction
filter from their measured frequency responses and applies it to system audio in
real time.

No DAW, no VST host, no system-wide equalizer configuration. Just a tray icon, a
settings window and a PipeWire virtual sink.

> [!NOTE]
> HeadMorph works with **measured headphone models**, not with presets invented by
> ear. The built-in catalog contains 522 oratory1990/AutoEq over-ear measurements.

## Features

- **Two-model correction** — source headphones → target sound; changing either model
  rebuilds and caches the correction profile automatically.
- **Searchable model library** — 522 catalog models plus local `Name.csv`
  measurement files; missing catalog CSVs are downloaded on demand with `curl`.
- **Real-time FIR filtering** — minimum-phase filters with selectable length:
  `2048` (default), `4096` or `8192` taps.
- **Tray and unified Settings… window** — Start/Stop, status, physical output
  selector, output volume (0–100%), FIR length, model pickers and language selector.
- **Volume safety** — output level is saved at startup and restored on exit; in bypass
  mode the profile preamp is still applied, so toggling correction does not change
  loudness.
- **Reconnect handling** — if the selected physical output disappears, playback pauses
  and resumes automatically when the same output returns.
- **Seven interface languages** — English (default), Русский, Deutsch, Français,
  Español, Srpski (latinica), Italiano; changes apply live.
- **Adaptive window height** — the settings window grows/shrinks with the expanded
  model lists and scrolls if the content is taller than the monitor.
- **Cross-platform release builds** — Linux, Windows and macOS packages are built by
  GitHub Actions.

## How it works

### Linux (PipeWire)

HeadMorph creates the virtual PipeWire sink/source pair itself. Select
**HeadMorph Virtual Sink** as the system output.

```mermaid
flowchart LR
    A["System audio"] --> B["HeadMorph Virtual Sink<br/>PipeWire virtual sink"]
    B --> C["HeadMorph capture<br/>virtual source"]
    C --> D["Minimum-phase FIR<br/>2048 / 4096 / 8192 taps"]
    D --> E["Selected physical output"]
```

### Windows (external virtual audio cable)

Windows has no in-process virtual audio node, so the system output is routed through
an external cable such as VB-Cable or another virtual audio device.

```mermaid
flowchart LR
    A["System audio"] --> B["CABLE Input<br/>VB-Cable playback endpoint"]
    B -->|"virtual cable"| C["CABLE Output<br/>VB-Cable recording endpoint"]
    C --> D["HeadMorph capture<br/>default input"]
    D --> E["Minimum-phase FIR<br/>2048 / 4096 / 8192 taps"]
    E --> F["Selected physical output<br/>headphones / DAC / speakers"]
```

### macOS (external virtual audio device)

macOS also needs an external loopback device. BlackHole 2ch is the documented
example: the system outputs to BlackHole, HeadMorph captures it as the default input
and plays the corrected signal to the selected physical output.

```mermaid
flowchart LR
    A["System audio"] --> B["BlackHole 2ch<br/>system output"]
    B -->|"virtual loopback"| C["BlackHole 2ch<br/>default input"]
    C --> D["HeadMorph capture<br/>default input"]
    D --> E["Minimum-phase FIR<br/>2048 / 4096 / 8192 taps"]
    E --> F["Selected physical output<br/>headphones / DAC / speakers"]
```

### Correction pipeline

- The correction is `G(f) = target(f) − source(f)`, smoothed on a common
  log-frequency grid (1/3-octave), clamped to ±12 dB and realized as a
  minimum-phase FIR at 48 kHz. Preamp is `−(max G + 1 dB)`.
- Profiles are cached under `~/.cache/headmorph/profiles/` with a content hash of
  both measurement CSVs and the selected FIR length.

## Download

Release packages are published on the
[GitHub Releases](https://github.com/UncleAndy/headmorph/releases) page together with
`SHA256SUMS`.

| Platform | Packages | Notes |
|---|---|---|
| **Linux x86_64** | `.AppImage`, `.deb`, `.rpm`, `.tar.gz` | Self-contained: GTK4, PipeWire, ALSA and curl dependencies are bundled privately with license notices. Requires glibc 2.39+ (built on Ubuntu 24.04). |
| **Windows x86_64** | `.msi`, `.zip` | Bundles the vcpkg GTK4 runtime DLLs, GTK data files and license notices. Use an external virtual audio cable for system capture. |
| **macOS arm64** | `.app.zip`, `.dmg`, `.pkg`, `.zip` | `.app` bundles Homebrew GTK4 dylibs and resources with license notices; no Homebrew needed at runtime. Use an external virtual audio cable for system capture. Packages are unsigned. |

> [!WARNING]
> macOS packages are not signed or notarized yet. On first launch you may need to
> allow the app in **System Settings → Privacy & Security**.

## Quick start

### Linux

```sh
headmorph tray
```

1. Start `headmorph tray`.
2. Select **HeadMorph Virtual Sink** as the system output in your desktop sound
   settings.
3. Open the tray menu → **Settings…** and choose:
   - **Headphones (the model you own)**
   - **Target sound (what we match)**
   - the physical output device
   - optional volume and FIR length
4. Click **Start** in the tray menu. **Stop** switches to bypass (the preamp stays
   applied) without stopping audio routing.

For a headless session use `headmorph run`.

### Windows and macOS

Windows and macOS builds use an external virtual audio cable utility; there are no
in-process virtual audio nodes on these platforms yet. See
[Virtual audio cable setup](#virtual-audio-cable-setup-windows-and-macos) below for
the full routing steps.

## Virtual audio cable setup (Windows and macOS)

Linux uses the built-in PipeWire virtual sink (`HeadMorph Virtual Sink`) and does
not need any extra audio utility. On Windows and macOS the application captures the
**default input device** and plays the corrected signal to the **physical output**
selected in **Settings…**. To feed system audio into that default input, install an
external virtual audio cable utility.

The cable is not bundled with HeadMorph and has its own license and installer.
HeadMorph does not switch the system output to the cable or restore it after exit —
you select the cable manually before starting HeadMorph and switch back afterwards.

### Windows (VB-Cable or another virtual audio cable)

VB-Audio Virtual Cable is a small donationware utility that presents two endpoints:
a playback endpoint (`CABLE Input`) and a recording endpoint (`CABLE Output`).

1. Download and install VB-Cable from <https://vb-audio.com/Cable/>, then restart
   Windows if the installer asks for it.
2. Open **Settings → System → Sound** (or the classic **Sound** control panel):
   - set **Output** to `CABLE Input (VB-Audio Virtual Cable)`;
   - set **Input** to `CABLE Output (VB-Audio Virtual Cable)` and make it the default
     recording device.
3. Open **Sound → Control Panel → Playback → CABLE Input → Properties → Advanced**
   and set the default format to **2 channels, 48000 Hz** (16, 24 or 32-bit).
   Do the same for `CABLE Output` under **Recording**: HeadMorph opens both sides as
   48 kHz stereo F32. If another application uses a different rate, choose 48000 Hz
   here or check the cable's own format settings.
4. Start HeadMorph (`headmorph tray` or the installed app), open the tray menu →
   **Settings…**, and select your real headphones, DAC or speakers as the physical
   **Output** — do **not** select `CABLE Input` or `CABLE Output` there.
5. Choose **Headphones** and **Target sound**, then click **Start** in the tray menu.
   System audio now goes through the virtual cable, into HeadMorph, through the FIR
   correction, and out to the selected physical device.
6. When you exit HeadMorph, switch the Windows default output back to your speakers
   or headphones; Windows leaves `CABLE Input` as the default output otherwise.

Use the Windows mixer or the device volume for level control. HeadMorph's output
volume slider is Linux/PipeWire-only (`wpctl`) and is disabled on Windows; the same
applies to volume restoration on exit.

### macOS (BlackHole or another virtual audio device)

BlackHole is a free virtual audio loopback driver for macOS. Use a 2-channel variant
(for example BlackHole 2ch) and install it from <https://existential.audio/blackhole/>
(or the matching Homebrew package), then restart the Mac or audio services if the
installer asks.

1. Open **Audio MIDI Setup** (in `/Applications/Utilities`). Select **BlackHole 2ch**
   for both input and output and set **Format** to **48000 Hz, 2 channels** (or the
   closest supported 48 kHz format). Verify the same format for your physical
   headphones/DAC.
2. Open **System Settings → Sound**:
   - set **Output** to **BlackHole 2ch**;
   - set **Input** to **BlackHole 2ch**.
3. Start HeadMorph (`headmorph tray` or the installed app), open the tray menu →
   **Settings…**, and select your real headphones, DAC or speakers as the physical
   **Output** — do **not** select BlackHole there.
4. Choose **Headphones** and **Target sound**, then click **Start** in the tray menu.
   If macOS asks for microphone/audio-input permission for HeadMorph (or for the
   terminal that launched it), grant it so the BlackHole input can be captured.
5. When you exit HeadMorph, switch the macOS default output back to your speakers or
   headphones; macOS leaves BlackHole 2ch selected otherwise.

macOS has no HeadMorph `wpctl` volume control either: use the macOS volume controls
for the physical output. The settings window's volume slider is Linux-only.

### Notes for any external cable

- The cable must expose a **playback endpoint** (used as the system output) and a
  **capture endpoint** (selected as the default input).
- HeadMorph opens the default input and the physical output as **48 kHz stereo
  F32**. If playback is silent or distorted, check that the cable and the physical
  output are configured for 48000 Hz and stereo in the OS audio settings.
- Only the **physical output** selected in HeadMorph is under the application's
  control. The virtual cable stays the system output until you change it manually.
- A cable such as VB-Cable, BlackHole or Loopback is a separate third-party product;
  its license and installation are independent of HeadMorph.

## Configuration

`headmorph` reads `config.toml`:

- Linux: `~/.config/headmorph/config.toml`
- Windows: `%APPDATA%\headmorph\config.toml`

Use `headmorph --config <path> ...` to override the path.

| Key | Values | Default | Purpose |
|---|---|---|---|
| `source_model` | catalog or local model name | — | Headphones you own |
| `target_model` | catalog or local model name | — | Target sound to match |
| `output` | physical output identifier | — | Playback device |
| `fir_taps` | `2048`, `4096`, `8192` | `2048` | FIR filter length |
| `language` | `en`, `ru`, `de`, `fr`, `es`, `sr_latn`, `it` | `en` | Interface language |
| `measurements_dir` | directory path | `~/.local/share/headmorph/measurements/` | Local CSV library |

A legacy `profile = "..."` config is migrated to `source_model` / `target_model`
when loaded.

## Build from source

The project is a Rust workspace. On NixOS, the included flake provides Rust,
PipeWire, ALSA, GTK4, pkg-config and clang/libclang:

```sh
nix develop --command cargo build --release -p headmorph
nix develop --command cargo test --workspace
```

Without Nix, install the GTK4, PipeWire and ALSA development packages, `pkg-config`
and `clang`/`libclang`, then run:

```sh
cargo build --release -p headmorph
cargo test --workspace
```

Platform-specific build notes and CI verification boundaries are in
[`docs/development/cross-platform-build.md`](docs/development/cross-platform-build.md).
The release workflow is [`.github/workflows/release.yml`](.github/workflows/release.yml);
tag pushes `v*` build and publish the packages above.

## Using the CLI

```sh
headmorph outputs
headmorph models
headmorph set-source "Denon AH-D7200"
headmorph set-target "Beyerdynamic DT 770 Pro"
headmorph set-output "Steinberg UR22C"
headmorph show-config
headmorph run
headmorph tray
```

`headmorph --help` lists all commands, including `set-measurements-dir` and
`set-profile`.

<details>
<summary><strong>Offline profile generation and WAV preview</strong></summary>

Measurement curves are kept locally and are not committed to the repository.

```sh
nix develop --command cargo run -p profile-gen -- build \
  --source-csv "tmp/headphone-measurements/autoeq-oratory1990/Denon AH-D7200.csv" \
  --target-csv "tmp/headphone-measurements/autoeq-oratory1990/Beyerdynamic DT 770 Pro.csv" \
  --out tmp/profiles/denon-ah-d7200-to-dt770-pro.toml
```

`build` refuses to write a profile when the 1/3-octave-smoothed response misses the
target by more than 1.0 dB between 100 Hz and 10 kHz. Generated profiles stay under
`tmp/` (git-ignored) until measurement licensing terms are confirmed.

Apply a profile to a WAV file at 48 kHz:

```sh
nix develop --command cargo run -p profile-gen -- apply \
  --profile tmp/profiles/denon-ah-d7200-to-dt770-pro.toml \
  --input input.wav --output output.wav
```

The output is a 32-bit float WAV with the preamp applied.

</details>

## Project layout

| Path | Role |
|---|---|
| `crates/dsp-core` | FIR synthesis, magnitude response measurement, offline and streaming convolution |
| `crates/profile` | measurement CSV parsing, correction curve, profile model and validation |
| `crates/headmorph` | application binary: audio pipeline, PipeWire backend on Linux / cpal default host elsewhere, tray and settings window; `pw_spike` example |
| `tools/profile-gen` | offline CLI: two CSV curves → profile; WAV → processed WAV |
| `packaging/` | Linux nFPM config, desktop entry, icon and AppImage launcher; macOS `Info.plist`; Windows WiX generator |
| `docs/` | architecture, development plan, decisions journal and release notes |

## Documentation

- [Architecture](docs/architecture/architecture.md)
- [Development plan](docs/development/plan.md)
- [Decisions journal](docs/decisions.md)
- [Cross-platform build notes](docs/development/cross-platform-build.md)
- [Release notes](docs/release-notes/0.1.2.md)

## Limitations

- The profile matches measured **magnitude** responses only; phase correction, HRTF,
  crossfeed and reverb are not implemented.
- HeadMorph does not switch to another physical output automatically and does not
  start automatically at login.
- On Windows and macOS there are no in-process virtual audio nodes and no `wpctl`
  volume control: an external virtual audio cable (VB-Cable, BlackHole or similar)
  is required for system audio capture, and the settings-window volume slider is
  inactive there. See [Virtual audio cable setup](#virtual-audio-cable-setup-windows-and-macos).
- The catalog currently covers oratory1990 over-ear measurements; in-ear models are
  not included yet. The DT 770 Pro impedance variant used by the measurement is not
  confirmed; the rig is oratory1990.
- Linux packages bundle their runtime libraries privately; they target glibc 2.39+
  (Ubuntu 24.04). Windows packages bundle the vcpkg GTK4 DLLs and data files;
  macOS packages bundle Homebrew GTK4 dylibs and resources, but remain unsigned.

## Data sources and licensing

- Project code is **MIT** licensed (see [`LICENSE`](LICENSE)).
- Measurement curves come from **oratory1990 via AutoEq**
  (`measurements/oratory1990/data/over-ear`). AutoEq's code is MIT, but the
  measurements belong to their authors; raw measurements and derived profiles are
  never committed to this repository. Confirm the specific data terms before
  redistributing a profile.
- The bundled catalog (`crates/headmorph/data/models.csv`) stores only model names
  and raw GitHub URLs.
