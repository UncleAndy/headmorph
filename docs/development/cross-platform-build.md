# Кроссплатформенная сборка HeadMorph (Windows и macOS)

## Что перенесено, а что остаётся Linux-специфичным

| Слой | Linux | Windows / macOS |
|---|---|---|
| `dsp-core`, `profile`, `tools/profile-gen` | без изменений | без изменений (чистый Rust) |
| аудио-хост cpal | `HostId::PipeWire` (включён feature `pipewire`) | `cpal::default_host()` (WASAPI / CoreAudio) |
| виртуальные узлы | `libpipewire-module-loopback` (`headmorph-sink` / `headmorph-source`) | узлы не создаются; захват идёт с системного входа по умолчанию, поэтому нужен внешний виртуальный кабель (VB-Cable / BlackHole / Loopback), выставленный входом по умолчанию |
| выбор физического выхода | устройства cpal PipeWire с фильтрацией своих узлов | все выходные устройства cpal, кроме служебных |
| громкость выхода | `wpctl` (запоминание/возврат при выходе, слайдер) | пока не реализована: `remember_output_volume`/`restore_output_volume` — no-op, `set_output_volume` возвращает честную ошибку «not implemented» |
| `pw_spike` example | полный PipeWire spike | заглушка «requires Linux and PipeWire» |
| интерфейс | GTK4 (`gtk4` crate), трей `tray-icon`/`muda`, уведомления `notify-rust` | те же крейты и тот же `settings_window.rs`/`tray.rs`; нужны установленные GTK4 и системные зависимости |

Ветка Linux не ослаблена: те же зависимости (включая `cpal` с feature `pipewire` и прямой `pipewire`) и то же поведение; проверка `cargo test`/`clippy`/`fmt` остаётся обязательной.

## Требования и команды

### Windows (Rust MSVC + vcpkg GTK4)

Нужны Visual Studio Build Tools (C++), Rust MSVC, vcpkg и `pkg-config-lite`. В vcpkg порт GTK4 называется `gtk` (сейчас это GTK 4.x, не GTK 3):

```powershell
choco install pkgconfiglite -y
& "$env:VCPKG_INSTALLATION_ROOT\vcpkg.exe" install gtk:x64-windows
$env:PKG_CONFIG_PATH = "$env:VCPKG_INSTALLATION_ROOT\installed\x64-windows\lib\pkgconfig"
cargo build --release --locked -p headmorph
```

Цель Rust — обычная `x86_64-pc-windows-msvc` (на Windows по умолчанию). Для переноса `target\release\headmorph.exe` скопируйте рядом DLL из `installed\x64-windows\bin\*.dll` (CI так и упаковывает). GTK4-схемы/data-файлы vcpkg пока не бандлятся — на машине без vcpkg/GTK4 может понадобиться задать `GSETTINGS_SCHEMA_DIR`; это отдельная задача.

MSYS2-путь `x86_64-pc-windows-gnu` с `mingw-w64-x86_64-gtk4` больше не работает: в MSYS2 GTK4 теперь собирается только в окружениях UCRT64/CLANG64, а не в старом MINGW64. Исходники по-прежнему кросс-проверяются под `x86_64-pc-windows-gnu` (см. ниже), но нативная сборка Windows — через vcpkg/MSVC.

### macOS (Apple Silicon)

Нужны Xcode Command Line Tools, Rust и GTK4 из Homebrew:

```sh
brew install gtk4 pkg-config
cargo build --release --locked -p headmorph --target aarch64-apple-darwin
```

Получается исполняемый файл `target/aarch64-apple-darwin/release/headmorph` (запуск из терминала; упаковка в `.app`/подпись пока не делались). Для уведомлений `notify-rust` собирает маленький ObjC-модуль (`mac-notification-sys`), поэтому нужны Xcode CLT и `clang`. Для запуска вне Homebrew-окружения нужен установленный `gtk4` (библиотеки ищутся по путям Homebrew).

Homebrew публикует бутылки `gtk4` только для arm64 macOS (в т.ч. `arm64_tahoe` для macOS 26); для x86_64 macOS бутылок нет, и Intel-сборка компилировала бы GTK4 и зависимости из исходников. Поэтому CI собирает `aarch64-apple-darwin` на стандартном `macos-26` (arm64).

### Linux (без изменений)

```sh
nix develop --command cargo test
nix develop --command cargo build
```

## Проверка, выполненная на Linux-хосте

- `cargo tree --target x86_64-pc-windows-gnu -p headmorph` и `--target aarch64-apple-darwin`: `pipewire`, `pipewire-sys`, `libspa`, `libspa-sys`, `alsa` отсутствуют; `cpal` без feature `pipewire`; присутствуют платформенные backend-крейты.
- `cargo check --all-targets --target x86_64-pc-windows-gnu` и clippy — успешно (GTK4 для проверки брался из Nix `gtk4.dev` с `PKG_CONFIG_ALLOW_CROSS=1`, линковка под Windows не выполнялась).
- `cargo check --all-targets --target aarch64-apple-darwin` и clippy — успешно (`mac-notification-sys` при кросс-проверке пропускает ObjC-компиляцию через `DOCS_RS=1`).
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` в `nix develop` (Linux) — 13/1/40/16/4 тестов, зелёные.

## GitHub Actions release build

`.github/workflows/release.yml` follows the `andy-ide` pattern:

- `push` of a tag `v*` (or manual `workflow_dispatch`) checks that the tag equals the version in `Cargo.toml`;
- `test` on Ubuntu 24.04 runs `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace --no-fail-fast`; перед `apt-get update` удаляется источник Microsoft (`packages.microsoft.com` иногда отдаёт 403 на раннерах);
- `linux` builds `cargo build --release --locked -p headmorph` on Ubuntu 24.04 and packs `headmorph-<version>-x86_64-unknown-linux-gnu.tar.gz`, plus `.deb`/`.rpm` via nFPM (`packaging/linux/nfpm.yaml`) and `.AppImage` via `appimagetool` (`packaging/linux/AppRun`, desktop entry, SVG/PNG icon);
- `windows` restores `C:\vcpkg\installed\x64-windows` from the Actions cache (`vcpkg-gtk-x64-windows-<hash of vcpkg.exe>`), installs `gtk:x64-windows` via vcpkg + `pkg-config-lite`, builds `x86_64-pc-windows-msvc`, saves the installed tree back to the cache immediately after the GTK4 step, packs `headmorph.exe` with `installed\x64-windows\bin\*.dll` as `.zip`, and generates a per-machine `.msi` with `wixl` from MSYS2 `msitools` (`packaging/windows/make_wxs.py`); the first run with a new vcpkg builds GTK4, later runs restore the cache;
- `macos` runs on `macos-26` (arm64), installs Homebrew `gtk4 pkg-config`, builds `aarch64-apple-darwin`, packs the binary zip, an unsigned ad-hoc-signed `HeadMorph.app` (`.app.zip`), a `.dmg` with an Applications shortcut, and a `.pkg` installing `HeadMorph.app` into `/Applications` (`packaging/macos/Info.plist.in`);
- `publish` gathers all archives, writes `SHA256SUMS`, creates/updates the GitHub release for the tag (or a draft on manual dispatch). Release notes are taken from `docs/release-notes/<version>.md` when present.

Linux packages need PipeWire/ALSA/GTK4 runtime libraries (the `.deb`/`.rpm` declare them; the AppImage does not bundle them). The Windows `.zip`/`.msi` collect the vcpkg GTK4 DLLs; GTK4 data files from vcpkg are not bundled yet. macOS `.app`/`.dmg`/`.pkg` are unsigned and link against Homebrew GTK4 (`brew install gtk4`); they do not bundle Homebrew dylibs.

Do not tag or push without an explicit request; the workflow only runs once a tag/commit reaches GitHub.
