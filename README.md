# TruePhone

TruePhone corrects the tonal balance of headphones on Linux. System audio goes through a virtual PipeWire sink, passes through a minimum-phase FIR correction (Denon AH-D7200 corrected towards Beyerdynamic DT 770 Pro in the MVP), and is played to an explicitly selected physical output.

Status: stages 0-4 of the development plan are implemented - workspace, build environment, profile data model, offline minimum-phase FIR generation and WAV preview, a streaming FIR convolver with a fixed 256-sample latency and no allocations on the audio path, a PipeWire spike (verified in a sandbox and on the target machine), and the application audio pipeline with config, state machine and output-loss handling (verified in a sandbox; hardware end-to-end acceptance on the target machine is pending). The tray application (stage 5) is not implemented yet.

## Architecture (MVP)

```
system audio
    |
    v
PipeWire virtual sink (loopback node owned by TruePhone)
    |
    v
cpal capture -> dsp-core FIR (2048 taps @ 48 kHz, min-phase) -> cpal playback
                                                                   |
                                                                   v
                                                    selected physical output
```

- Tonal correction only: no room, HRTF/BRIR, crossfeed, profile catalogue, DAW plugin or Windows support in the MVP.
- The filter is a minimum-phase FIR of 2048 taps at 48 kHz, synthesized offline from `G(f) = L_DT770(f) - L_Denon(f)` on a common log-frequency grid with 1/3-octave smoothing, clamped to +/-12 dB. Preamp is `-(max G + 1 dB)`.
- The correction profile is data: a TOML file with provenance (source, rig, date), sample rate, FIR coefficients, preamp and a licensing note.

## Layout

| Path | Role |
|---|---|
| `crates/dsp-core` | FIR synthesis, magnitude response measurement, offline and streaming convolution |
| `crates/profile` | measurement CSV parsing, correction curve, profile model and validation |
| `tools/profile-gen` | offline CLI: two CSV curves -> profile; WAV -> processed WAV |
| `crates/truephone-app` | application binary (PipeWire backend, pipeline, tray); placeholder until stage 4, plus the `pw_spike` example (stage 3) |
| `docs/architecture/architecture.md` | approved MVP architecture, version 1.0 |
| `docs/development/plan.md` | stages 0-6 with deliverables and acceptance gates |
| `docs/decisions.md` | locked project decisions journal |

## Requirements

- NixOS 26.05 with flakes enabled (the dev shell provides Rust, PipeWire, ALSA, pkg-config and clang).
- A running PipeWire session with WirePlumber.

## Build and test

```sh
nix develop --command cargo test
nix develop --command cargo build
```

The dev profile uses `opt-level = 1`: the streaming FIR convolution must finish well inside the PipeWire quantum, and a fully unoptimized debug build overran it and caused xruns/clicks. Use `--release` for playback when convenient.

## Offline profile generation and WAV preview

Measurement curves are local files and stay out of git (see `tmp/headphone-measurements/autoeq-oratory1990/`):

```sh
nix develop --command cargo run -p profile-gen -- build \
  --source-csv "tmp/headphone-measurements/autoeq-oratory1990/Denon AH-D7200.csv" \
  --target-csv "tmp/headphone-measurements/autoeq-oratory1990/Beyerdynamic DT 770 Pro.csv" \
  --out tmp/profiles/denon-ah-d7200-to-dt770-pro.toml
```

`build` refuses to write a profile whose smoothed magnitude response misses the target by more than 1.0 dB between 100 Hz and 10 kHz. The generated profile stays under `tmp/` (git-ignored) until the measurement licensing terms are confirmed.

Apply a profile to a WAV file at the profile sample rate (48 kHz):

```sh
nix develop --command cargo run -p profile-gen -- apply \
  --profile tmp/profiles/denon-ah-d7200-to-dt770-pro.toml \
  --input input.wav --output output.wav
```

The output is a 32-bit float WAV with the preamp applied.

## Application (stages 4-5)

`truephone-app` reads `~/.config/truephone/config.toml` (`source_model`, `target_model`, `output`, optional `measurements_dir`). Use `--config <path>` to override the config path. An old stage-4 `profile = "..."` config is migrated on load to the source/target model names from that profile.

Headphone models come from CSV files in the measurement library (`~/.local/share/truephone/measurements/` by default; change it with `set-measurements-dir` or `measurements_dir`). Adding a model means dropping a `Name.csv` (`frequency,raw`) file there. A pair profile is synthesized on demand and cached under `~/.cache/truephone/profiles/` with a content hash of both CSVs.

```sh
mkdir -p ~/.local/share/truephone/measurements
cp tmp/headphone-measurements/autoeq-oratory1990/*.csv ~/.local/share/truephone/measurements/

nix develop --command cargo run -p truephone-app -- models
nix develop --command cargo run -p truephone-app -- set-source "Denon AH-D7200"
nix develop --command cargo run -p truephone-app -- set-target "Beyerdynamic DT 770 Pro"
nix develop --command cargo run -p truephone-app -- outputs
nix develop --command cargo run -p truephone-app -- set-output "Steinberg UR22C"
nix develop --command cargo run -p truephone-app -- show-config
nix develop --command cargo run -p truephone-app -- run     # headless
nix develop --command cargo run -p truephone-app -- tray    # tray GUI
```

`run` creates the virtual loopback pair (`truephone-sink` / `truephone-source`), captures from the virtual source, applies the selected pair's profile through a 256-sample-latency streaming FIR, and plays to the selected physical output at 48 kHz stereo F32. Select `TruePhone Virtual Sink` as the system output to route system audio through the app. If the selected output disappears, playback stops with a warning and exit code 1; there is no automatic output switch. Physical output volume is not changed automatically: the level is remembered at startup and restored on exit, while in-session adjustment is done from the tray menu item `Громкость выхода…` (a small GTK4 window with a 0–100% slider).

`tray` runs the tray icon (`tray-icon` with the `ksni` backend): status line, `Запустить/Остановить`, `Выход` (physical outputs, own sink excluded), `Громкость выхода…` (root menu item opening the GTK4 slider window for the selected physical output), `Наушники` and `Целевой звук` (models from the measurement library), `Выход из приложения`. Icon colours: grey idle, green running, red error; errors also trigger a desktop notification (`notify-rust`). Choices are saved to the config on change. Virtual nodes live for the whole tray process and, when a physical output is selected, capture/playback starts immediately in bypass mode: in the stopped state the FIR is skipped but the profile preamp gain is still applied, so toggling `Запустить`/`Остановить` does not jump in loudness; `Запустить` enables correction and `Остановить` disables only tonal correction without stopping audio. Tone correction direction is `G(f) = target(f) - source(f)` (the model in `Наушники` is corrected toward `Целевой звук`; `source → target`).

## PipeWire spike (stage 3)

The `pw_spike` example creates the virtual loopback pair (`truephone-spike-sink` / `truephone-spike-source`) in its own PipeWire context and prints the devices seen through the cpal PipeWire host. Run it in a normal desktop PipeWire + WirePlumber session:

```sh
nix develop --command cargo run -p truephone-app --example pw_spike -- --list
nix develop --command cargo run -p truephone-app --example pw_spike -- --self-test --seconds 3
nix develop --command cargo run -p truephone-app --example pw_spike -- --output "<substring of physical output>" --seconds 5
```

`--self-test` plays a 440 Hz tone into the virtual sink and captures it from the paired source. `--output` plays the tone to an explicitly selected physical output; add `--fallback-native` to retry at the device default rate if 48 kHz is rejected. The nodes exist only while the process runs.

## Data sources and licensing

- Project code is MIT-licensed (see `LICENSE`).
- Measurement curves: oratory1990 via AutoEq (`measurements/oratory1990/data/over-ear`). AutoEq's code is MIT, but the measurements belong to their authors; raw measurements and derived profiles are never committed to this repository. Confirm the specific data terms before redistributing a profile.
- DAC/AMP and other hardware-related notes are kept in `docs/idea/idea.md` (research dump, not a specification).

## Documentation

- `docs/architecture/architecture.md` - MVP architecture (approved, v1.0)
- `docs/development/plan.md` - development plan
- `docs/decisions.md` - decisions journal
- `docs/idea/idea.md` - raw research notes
