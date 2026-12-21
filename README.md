# HeadMorph

HeadMorph corrects the tonal balance of headphones. On Linux system audio goes through a virtual PipeWire sink, passes through a minimum-phase FIR correction (Denon AH-D7200 corrected towards Beyerdynamic DT 770 Pro in the MVP), and is played to an explicitly selected physical output. The same Rust workspace also builds for Windows and macOS (see Cross-platform builds below).

Status: stages 0-6 of the development plan are implemented; the MVP was accepted on the target machine on 2026-12-20 (listening check on Denon AH-D7200 vs DT 770 Pro, output-loss/reconnect scenario, tray and volume controls). After acceptance, a catalog of available headphone measurements with on-demand CSV download, a unified settings window and a multilingual UI (English, Russian, German, French, Spanish, Serbian Latin, Italian) were added. Version `0.1.2` is not tagged yet; see `docs/release-notes/0.1.2.md`.

## Architecture (MVP)

```
system audio
    |
    v
PipeWire virtual sink (loopback node owned by HeadMorph)
    |
    v
cpal capture -> dsp-core FIR (2048/4096/8192 taps @ 48 kHz, min-phase; 2048 default) -> cpal playback
                                                                   |
                                                                   v
                                                    selected physical output
```

- Tonal correction only: no room, HRTF/BRIR, crossfeed, or DAW plugin. Linux uses PipeWire virtual nodes; Windows/macOS builds use cpal default host plus an external virtual audio cable.
- The filter is a minimum-phase FIR at 48 kHz, synthesized offline from `G(f) = L_DT770(f) - L_Denon(f)` on a common log-frequency grid with 1/3-octave smoothing, clamped to +/-12 dB. Default length is 2048 taps; the settings window and `profile-gen --taps` also offer 4096/8192 for better low-frequency accuracy at higher CPU cost. Preamp is `-(max G + 1 dB)`.
- The correction profile is data: a TOML file with provenance (source, rig, date), sample rate, FIR coefficients, preamp and a licensing note.

## Layout

| Path | Role |
|---|---|
| `crates/dsp-core` | FIR synthesis, magnitude response measurement, offline and streaming convolution |
| `crates/profile` | measurement CSV parsing, correction curve, profile model and validation |
| `tools/profile-gen` | offline CLI: two CSV curves -> profile; WAV -> processed WAV |
| `crates/headmorph` | application binary (audio pipeline, PipeWire backend on Linux / cpal default host elsewhere, tray, unified settings window); plus the `pw_spike` example (stage 3, Linux-only) |
| `crates/headmorph/data/models.csv` | bundled catalog of oratory1990 over-ear headphone measurements (`model;url`) |
| `docs/architecture/architecture.md` | approved MVP architecture, version 1.0 |
| `docs/development/plan.md` | stages 0-6 with deliverables and acceptance gates |
| `docs/decisions.md` | locked project decisions journal |

## Requirements

- NixOS 26.05 with flakes enabled (the dev shell provides Rust, PipeWire, ALSA, GTK4, pkg-config and clang).
- A running PipeWire session with WirePlumber.
- `curl` for downloading a model CSV on first selection (available in a standard NixOS system profile).

## Build and test

```sh
nix develop --command cargo test
nix develop --command cargo build
```

The selectable FIR length defaults to 2048 taps; 4096/8192 target low-frequency accuracy below ~100 Hz and increase convolution CPU roughly ×2/×4 (the minimum-phase processing latency stays 256 samples). The dev profile uses `opt-level = 1`: the streaming FIR convolution must finish well inside the PipeWire quantum, and a fully unoptimized debug build overran it and caused xruns/clicks. Use `--release` for playback when convenient.

## Cross-platform builds (Windows and macOS)

The workspace compiles for Windows and macOS without changes to the Linux path. Exact requirements, commands and the verification boundary (what was type-checked from Linux vs what still needs a native OS) are in `docs/development/cross-platform-build.md`.

Short version:
- Windows (Rust MSVC): install GTK4 with `vcpkg install gtk:x64-windows` and `pkg-config-lite`, set `PKG_CONFIG_PATH` to `<vcpkg>\installed\x64-windows\lib\pkgconfig`, then `cargo build --release -p headmorph`. MSYS2's old MINGW64 repo no longer ships GTK4.
- macOS (Apple Silicon): install GTK4 and `pkg-config` with Homebrew, then `cargo build --release -p headmorph`.
- On Windows/macOS there are no PipeWire virtual nodes: install an external virtual audio cable (VB-Cable/BlackHole), make its output the system output and its input the default input; HeadMorph captures the default input and plays to the selected physical output. `wpctl` volume control and the `pw_spike` example remain Linux-only.
- GitHub Actions builds and publishes the platform packages on a `v*` tag (`release.yml`, same pattern as `andy-ide`): Linux `.tar.gz`, `.deb`, `.rpm` and `.AppImage`; Windows `.zip` and `.msi`; macOS binary `.zip`, `.app.zip`, `.dmg` and `.pkg`. The workflow checks the tag against `Cargo.toml` and does not run implicitly on a plain branch push. Linux packages require PipeWire/ALSA/GTK4 runtime libraries; the Windows `.msi` bundles the vcpkg GTK4 DLLs; the macOS packages contain the executable/app but not Homebrew GTK4 libraries, and macOS packages are unsigned.

## Offline profile generation and WAV preview

Measurement curves are local files and stay out of git (see `tmp/headphone-measurements/autoeq-oratory1990/`):

```sh
nix develop --command cargo run -p profile-gen -- build \
  --source-csv "tmp/headphone-measurements/autoeq-oratory1990/Denon AH-D7200.csv" \
  --target-csv "tmp/headphone-measurements/autoeq-oratory1990/Beyerdynamic DT 770 Pro.csv" \
  --out tmp/profiles/denon-ah-d7200-to-dt770-pro.toml
```

`build` refuses to write a profile whose magnitude response misses the already 1/3-octave-smoothed target by more than 1.0 dB between 100 Hz and 10 kHz (the response is not smoothed a second time, which would create false failures on narrow 8-10 kHz peaks). The generated profile stays under `tmp/` (git-ignored) until the measurement licensing terms are confirmed.

Apply a profile to a WAV file at the profile sample rate (48 kHz):

```sh
nix develop --command cargo run -p profile-gen -- apply \
  --profile tmp/profiles/denon-ah-d7200-to-dt770-pro.toml \
  --input input.wav --output output.wav
```

The output is a 32-bit float WAV with the preamp applied.

## Application (stages 4-5)

`headmorph` reads `~/.config/headmorph/config.toml` (`source_model`, `target_model`, `output`, optional `measurements_dir`, `fir_taps` = 2048/4096/8192, default 2048, `language` = `en`/`ru`/`de`/`fr`/`es`/`sr_latn`/`it`, default `en`). Use `--config <path>` to override the config path. An old stage-4 `profile = "..."` config is migrated on load to the source/target model names from that profile.

Headphone models come from the bundled catalog (`crates/headmorph/data/models.csv`, columns `model;url`, 522 headphone measurements from AutoEq/oratory1990 over-ear) plus any additional `Name.csv` (`frequency,raw`) files in the local measurement library (`~/.local/share/headmorph/measurements/` by default; change it with `set-measurements-dir` or `measurements_dir`). `models` lists all catalog models and local files. When a catalog model is selected in the tray menu (or with `set-source`/`set-target`) and its CSV is not present locally, HeadMorph downloads it with `curl` into `~/.local/share/headmorph/measurements/<Model>.csv`, validates the CSV and uses it for correction. A pair profile is synthesized on demand and cached under `~/.cache/headmorph/profiles/` with a content hash of both CSVs and the selected FIR length (`fir_taps`).

```sh
mkdir -p ~/.local/share/headmorph/measurements
cp tmp/headphone-measurements/autoeq-oratory1990/*.csv ~/.local/share/headmorph/measurements/

nix develop --command cargo run -p headmorph -- models
nix develop --command cargo run -p headmorph -- set-source "Denon AH-D7200"
nix develop --command cargo run -p headmorph -- set-target "Beyerdynamic DT 770 Pro"
nix develop --command cargo run -p headmorph -- outputs
nix develop --command cargo run -p headmorph -- set-output "Steinberg UR22C"
nix develop --command cargo run -p headmorph -- show-config
nix develop --command cargo run -p headmorph -- run     # headless
nix develop --command cargo run -p headmorph -- tray    # tray GUI
```

`run` creates the virtual loopback pair (`headmorph-sink` / `headmorph-source`), captures from the virtual source, applies the selected pair's profile through a 256-sample-latency streaming FIR, and plays to the selected physical output at 48 kHz stereo F32. Select `HeadMorph Virtual Sink` as the system output to route system audio through the app. If the selected output disappears, playback stops with a warning and exit code 1; there is no automatic switch to another output. Physical output volume is not changed automatically: the level is remembered at startup and restored on exit, while in-session adjustment is done in the unified `Настройки…` GTK4 window (0–100% slider). When the same selected physical output reconnects, playback resumes automatically (no auto-switch to a different output).

`tray` runs the tray icon (`tray-icon` with the `ksni` backend): status line, `Запустить/Остановить`, `Настройки…`, `Выход из приложения`. `Настройки…` opens the unified GTK4 settings window inside the tray process: it contains the interface language selector (English, Русский, Deutsch, Français, Español, Srpski (latinica), Italiano; default English), the physical output selector, the output volume slider (0–100%), the FIR length selector (2048/4096/8192 taps; default 2048), and source/target model pickers (`Наушники` and `Целевой звук`, all catalog models plus local CSVs, each with a search field). Switching language updates the settings window, tray menu, tooltip and subsequent notifications immediately and is saved to config without restarting audio. The window height follows the visible controls: it grows when a model list is expanded and shrinks when collapsed, capped to the monitor height with scrolling for oversized content. A missing catalog CSV is downloaded on selection and the pair profile is rebuilt; choices are saved to config. Icon colours: grey idle, green running, red error; errors also trigger a desktop notification (`notify-rust`). Virtual nodes live for the whole tray process and, when a physical output is selected, capture/playback starts immediately in bypass mode: in the stopped state the FIR is skipped but the profile preamp gain is still applied, so toggling `Запустить`/`Остановить` does not jump in loudness; `Запустить` enables correction and `Остановить` disables only tonal correction without stopping audio. Tone correction direction is `G(f) = target(f) - source(f)` (the model in `Наушники` is corrected toward `Целевой звук`; `source → target`). If the selected output disappears, the tray remembers the mode and automatically resumes when the same output returns.

## PipeWire spike (stage 3)

The `pw_spike` example creates the virtual loopback pair (`headmorph-spike-sink` / `headmorph-spike-source`) in its own PipeWire context and prints the devices seen through the cpal PipeWire host. Run it in a normal desktop PipeWire + WirePlumber session:

```sh
nix develop --command cargo run -p headmorph --example pw_spike -- --list
nix develop --command cargo run -p headmorph --example pw_spike -- --self-test --seconds 3
nix develop --command cargo run -p headmorph --example pw_spike -- --output "<substring of physical output>" --seconds 5
```

`--self-test` plays a 440 Hz tone into the virtual sink and captures it from the paired source. `--output` plays the tone to an explicitly selected physical output; add `--fallback-native` to retry at the device default rate if 48 kHz is rejected. The nodes exist only while the process runs.

## Limitations (MVP)

- On Linux the system output must be selected manually as `HeadMorph Virtual Sink`; on Windows/macOS an external virtual audio cable feeds the default input (no in-process virtual nodes yet).
- Tonal correction only: no crossfeed, HRTF/BRIR, reverb, or DAW plugin. Windows/macOS compilation is supported; PipeWire virtual nodes, `wpctl` volume control and `pw_spike` stay Linux-only.
- Measurement curves belong to oratory1990/AutoEq; the bundled catalog contains only model names and raw GitHub URLs, and downloaded CSV files/derived profiles are kept locally and not committed. The catalog currently covers oratory1990 over-ear headphone measurements (filtered by files containing `frequency,raw`); in-ear models are not included yet. The DT 770 Pro impedance variant used by the measurement is not confirmed; the measurement rig is oratory1990.
- If the selected physical output disappears, playback stops with a warning; when the same output returns, playback resumes automatically. No automatic switch to a different output.
- Physical output volume is not changed at startup; remembered level is restored on application exit, and other in-session adjustment is done only via the `Настройки…` window.

## Data sources and licensing

- Project code is MIT-licensed (see `LICENSE`).
- Measurement curves: oratory1990 via AutoEq (`measurements/oratory1990/data/over-ear`). AutoEq's code is MIT, but the measurements belong to their authors; raw measurements and derived profiles are never committed to this repository. Confirm the specific data terms before redistributing a profile.
- DAC/AMP and other hardware-related notes are kept in `docs/idea/idea.md` (research dump, not a specification).

## Documentation

- `docs/architecture/architecture.md` - MVP architecture (approved, v1.0)
- `docs/development/plan.md` - development plan
- `docs/development/cross-platform-build.md` - Windows/macOS build instructions and verification status
- `docs/decisions.md` - decisions journal
- `docs/idea/idea.md` - raw research notes
