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

```mermaid
flowchart LR
    A["System audio"] --> B["Virtual sink / capture"]
    B --> C["Minimum-phase FIR<br/>2048 / 4096 / 8192 taps"]
    C --> D["Selected physical output"]
```

- **Linux:** HeadMorph creates a PipeWire virtual sink/source pair. Select
  **HeadMorph Virtual Sink** as the system output.
- **Windows / macOS:** use an external virtual audio cable, for example VB-Cable or
  BlackHole, as the system output and capture the default input.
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

1. Install a virtual audio cable (VB-Cable on Windows, BlackHole on macOS).
2. Set the cable's output as the system output and its input as the default input.
3. Start HeadMorph (`headmorph tray` or the installed app), select the physical
   output in **Settings…**, then start correction.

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
  volume control; an external virtual audio cable is required.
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
