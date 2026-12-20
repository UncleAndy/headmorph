# Кроссплатформенная сборка HeadMorph (Windows и macOS)

## Что перенесено, а что остаётся Linux-специфичным

| Слой | Linux | Windows / macOS |
|---|---|---|
| `dsp-core`, `profile`, `tools/profile-gen` | без изменений | без изменений (чистый Rust) |
| аудио-хост cpal | `HostId::PipeWire` (включён feature `pipewire`) | `cpal::default_host()` (WASAPI / CoreAudio) |
| виртуальные узлы | `libpipewire-module-loopback` (`headmorph-sink` / `headmorph-source`) | узлы не создаются; захват идёт с системного входа по умолчанию, поэтому нужен внешний виртуальный кабель (VB-Cable / BlackHole / Loopback), выставленный входом по умолчанию |
| выбор физического выхода | устройства cpal PipeWire с фильтрацией своих узлов | все выходные устройства cpal, кроме служебных |
| громкость выхода | `wpctl` (запоминание/возврат при выходе, слайдер) | пока не реализована: `remember_output_volume`/`restore_output_volume` — no-op, `set_output_volume` возвращает честную ошибку «not implemented», слайдер в окне есть, но менять системный микшер не будет |
| `pw_spike` example | полный PipeWire spike | заглушка с сообщением «requires Linux and PipeWire» |
| интерфейс | GTK4 (`gtk4` crate), трей `tray-icon`/`muda`, уведомления `notify-rust` | те же крейты и тот же `settings_window.rs`/`tray.rs`; нужны установленные GTK4 и системные зависимости |

Ветка Linux не ослаблена: те же зависимости (включая `cpal` с feature `pipewire` и прямой `pipewire`) и то же поведение; проверка `cargo test`/`clippy`/`fmt` остаётся обязательной.

## Требования и команды

### Windows (MSYS2, GNU target)

Нужны MSYS2 MINGW64, Rust (rustup) и GTK4 из MSYS2 (она же приносит pkg-config и DLL для запуска):

```sh
pacman -S --needed   mingw-w64-x86_64-toolchain   mingw-w64-x86_64-gtk4   mingw-w64-x86_64-pkgconf
rustup target add x86_64-pc-windows-gnu
cargo build --release -p headmorph --target x86_64-pc-windows-gnu
```

Запускать `cargo` нужно из окружения MSYS2 MINGW64, чтобы `pkg-config` нашёл `gtk4.pc`, а mingw-линкер — DLL-импорты GTK4. Для запуска бинарника из обычной консоли Windows добавьте `C:\msys64\mingw64\bin` в `PATH` (там лежат GTK4 и runtime DLL).

### macOS (Apple Silicon / Intel)

Нужны Xcode Command Line Tools, Rust и GTK4 из Homebrew:

```sh
brew install gtk4 pkg-config rustup-init
# или системный rustup; затем:
cargo build --release -p headmorph
```

Homebrew ставит `gtk4.pc` в `<prefix>/lib/pkgconfig`; при необходимости добавьте префикс Homebrew в `PKG_CONFIG_PATH`. Получается обычный исполняемый файл `target/release/headmorph` (запуск из терминала; упаковка в `.app`/подпись пока не делались). Для уведомлений `notify-rust` собирает маленький ObjC-модуль (`mac-notification-sys`), поэтому нужны Xcode CLT и `clang`.

### Linux (без изменений)

```sh
nix develop --command cargo test
nix develop --command cargo build
```

## Проверка, выполненная на Linux-хосте

Проверялось (без запуска Windows/macOS-бинарников):

- `cargo tree --target x86_64-pc-windows-gnu -p headmorph` и `--target aarch64-apple-darwin`: `pipewire`, `pipewire-sys`, `libspa`, `libspa-sys`, `alsa` отсутствуют; `cpal` без feature `pipewire`; присутствуют платформенные backend-крейты (`windows-sys`, `tauri-winrt-notification`; `objc2-*`, `mac-notification-sys`, `coreaudio-rs`).
- `cargo check --all-targets --target x86_64-pc-windows-gnu` и `cargo clippy --all-targets --target x86_64-pc-windows-gnu -- -D warnings -A clippy::chunks_exact_to_as_chunks` — успешно. Для проверки на Linux GTK4 брался из Nix `gtk4.dev` (`PKG_CONFIG_ALLOW_CROSS=1`), а линковка под Windows не выполнялась — это делает только Windows-сборка в MSYS2/CI.
- `cargo check --all-targets --target aarch64-apple-darwin` и соответствующий clippy — успешно. `mac-notification-sys` при кросс-проверке пропускает ObjC-компиляцию через `DOCS_RS=1`; настоящая сборка ObjC и линковка выполняются только на macOS с Xcode CLT.
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` в `nix develop` (Linux) — 13/1/40/16/4 тестов, зелёные.

## Что ещё не проверено и что нужно на целевой ОС

- Реальная линковка и запуск на Windows/macOS, перечисление устройств cpal, выбор 48 кГц stereo F32, захват с системного входа по умолчанию и отсутствие звука при неверной маршрутизации.
- На Windows/macOS нет встроенных виртуальных узлов: пользователь должен установить внешний виртуальный кабель (VB-Cable / BlackHole), выбрать его выход как системный выход, а его вход — входом по умолчанию для HeadMorph. Приложение захватывает default input и выводит на выбранный физический выход.
- Регулировка громкости физического выхода через `wpctl` остаётся Linux-only; на Windows/macOS её нужно делать средствами ОС (WASAPI/CoreAudio) отдельной задачей.
- Трей на Windows/macOS (`tray-icon` backend) и GTK4-окно требуют проверки на рабочем столе: в частности, на macOS приложение должно запускаться в основном потоке (как обычный GUI), а на Windows — с доступными GTK4 DLL в `PATH`.

## GitHub Actions release build

`.github/workflows/release.yml` follows the `andy-ide` pattern:

- `push` of a tag `v*` (or manual `workflow_dispatch`) checks that the tag equals the version in `Cargo.toml`;
- the `test` job runs `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` on Ubuntu;
- `linux` builds `cargo build --release --locked -p headmorph` on Ubuntu 24.04 and packs `headmorph-<version>-x86_64-unknown-linux-gnu.tar.gz`;
- `windows` builds `x86_64-pc-windows-gnu` in MSYS2 MINGW64 with `mingw-w64-x86_64-gtk4`, packs the exe with its `/mingw64` DLL dependencies and `headmorph-<version>-x86_64-pc-windows-gnu.zip`;
- `macos` builds `x86_64-apple-darwin` on `macos-26-intel` and `aarch64-apple-darwin` on `macos-14` with Homebrew `gtk4`, packs each `headmorph-<version>-<arch>-apple-darwin.zip`; an unavailable macOS runner does not block the other platforms;
- `publish` gathers all archives, writes `SHA256SUMS`, creates/updates the GitHub release for the tag (or a draft on manual dispatch). Release notes are taken from `docs/release-notes/<version>.md` when present.

The Linux tarball and macOS zip contain the executable only (plus README/LICENSE); Linux needs PipeWire/ALSA/GTK4 runtime libraries, macOS needs `brew install gtk4`. The Windows zip collects the MSYS2 GTK4 DLLs found by `ldd`; GTK4 data files from MSYS2 are not bundled yet.

Do not tag or push without an explicit request; the workflow only runs once a tag/commit reaches GitHub.

