# ClipKit

A high-performance, native GUI media toolkit for downloads and FFmpeg transcoding — built in Rust with [Iced](https://github.com/iced-rs/iced) 0.12 and Tokio, aligned with Apple Human Interface Guidelines.

![ClipKit Hero](docs/screenshots/01-download-pane.png)

## Downloads

**ClipKit v1.0** is distributed as native builds for Windows, macOS, and Linux.

- Release page: <https://github.com/palaashatri/rust-clipkit/releases/tag/v1.0>
- Full v1.0 docs + download links: [`docs/v1.0.md`](docs/v1.0.md)

> Direct download links in `docs/v1.0.md` resolve once the `v1.0` tag is pushed and the **Release** workflow has published the GitHub Release.

## Screenshots & interface tour

| Download Workspace (Dark) | Advanced Download Options |
|:---:|:---:|
| ![Download](docs/screenshots/01-download-pane.png) | ![Advanced Options](docs/screenshots/02-download-advanced.png) |

| HDR-Aware Transcoder | Engine & FFmpeg Management |
|:---:|:---:|
| ![Transcoder](docs/screenshots/03-transcoder-pane.png) | ![Engine Management](docs/screenshots/04-settings-engine.png) |

| About & Identity Showcase | Ceramic Light Theme |
|:---:|:---:|
| ![About](docs/screenshots/05-settings-about.png) | ![Light Theme](docs/screenshots/06-light-mode.png) |

*For full details on every screen and control, see the [Interface & Visual Tour](docs/SCREENSHOTS.md).*

## Features

- **Simple & advanced download modes** — paste a URL and press Enter, or tune quality, subtitles, metadata, and SponsorBlock.
- **Engine version manager** — fetch, download, and activate releases with cryptographic SHA-256 checksum verification; or use a system-installed binary.
- **Download queue** — multiple concurrent downloads with real-time progress, speed, and ETA.
- **Transcoder** — convert downloaded files via FFmpeg with built-in presets and HDR-aware options (tone-map to SDR, preserve HDR/DV metadata).
- **Settings & live theme switching** — configure paths, theme (Dark / Ceramic Light), GPU acceleration, and engine versions.
- **Apple HIG-aligned UI** — native macOS menubar with Cocoa activation, traffic-light inset spacing, and 3D sculpted coral icon identity.

## Release pipeline

- **CI:** `fmt`, `clippy -D warnings`, workspace tests, and release build on push/PR (`.github/workflows/ci.yml`).
- **Release:** tag `v1.0` (or any `v*` tag) triggers `.github/workflows/release.yml`, which verifies the workspace, builds Windows, macOS, and Linux artifacts, and publishes a GitHub Release (`.github/workflows/release.yml`).
- **Security:** engine updater validates SHA-256 sums against official release `SHA2-256SUMS` before marking binaries executable.
- **Reproducibility:** `Cargo.lock` committed with locked dependency resolution.

## Prerequisites

### Build tools

- [Rust stable toolchain](https://rustup.rs/) (edition 2021, 1.70+)
- A C linker (MSVC on Windows, Xcode CLT on macOS, `gcc` on Linux)

Linux system packages for building from source are listed in `.github/workflows/ci.yml` (`pkg-config`, `libxkbcommon-dev`, `libwayland-dev`, `wayland-protocols`, `libx11-dev`, `libxcb1-dev`, `libxcb-shape0-dev`, `libxcb-xfixes0-dev`, `libxcb-render0-dev`, `libvulkan-dev`, `libgles2-mesa-dev`, `libglib2.0-dev`, `libgtk-3-dev`).

### Runtime tools

- **Download Engine** — ClipKit can download and manage it for you from the *Engine Management* tab in Settings. Alternatively install it manually and use "Use system engine".
- **ffmpeg** — required for transcoding only. Install from [ffmpeg.org](https://ffmpeg.org/download.html) and make sure it is on your `PATH`, or point the app to its location in Settings.

## Building

```bash
cargo build                 # debug build of the whole workspace
cargo build --release -p gui  # release build of the app; binary is target/release/clipkit (or clipkit.exe on Windows)
```

The compiled binary lives at `target/release/clipkit` (or `clipkit.exe` on Windows).

### Windows: Application Control policy

On Windows machines with Application Control policies (e.g. corporate Windows), Cargo's build scripts may be blocked when run from user-writable directories. Build with `CARGO_TARGET_DIR` pointing to a protected location:

```powershell
$env:CARGO_TARGET_DIR = "C:\ProgramData\clipkit-build"
cargo build --release -p gui
# Binary: C:\ProgramData\clipkit-build\release\clipkit.exe
```

### Release bundles

Run the script for your platform from the repository root:

```bash
# macOS (.app + .dmg)
./scripts/bundle_macos.sh

# Linux x86_64 (tar.gz + AppImage when appimagetool is available)
bash ./scripts/bundle_linux.sh

# Linux ARM64 (including native ARM64 builds)
bash ./scripts/bundle_linux.sh aarch64-unknown-linux-gnu
```

```powershell
# Windows (.exe in dist; release pipeline zips it)
.\scripts\bundle_windows.bat
```

When cross-compiling, pass the Rust target triple as the first argument, for example
`./scripts/bundle_macos.sh x86_64-apple-darwin`. On Linux ARM64, pass
`aarch64-unknown-linux-gnu` even for a native build so the bundle filenames use
the ARM64 labels. See the [Linux prerequisites](docs/v1.0.md#linux) for AppImage setup.

The Windows script reads from the default Cargo `target` directory. If you set
`CARGO_TARGET_DIR`, build and copy the executable from that directory instead.
From the repository root in PowerShell:

```powershell
cargo build --release -p gui
if ($LASTEXITCODE -ne 0) { throw "ClipKit build failed" }
New-Item -ItemType Directory -Path dist -Force | Out-Null
Copy-Item -LiteralPath (Join-Path $env:CARGO_TARGET_DIR 'release\clipkit.exe') -Destination 'dist\ClipKit.exe'
```

If you add `--target` to the Cargo build command, include that target triple
before `release` in the copy path. To zip the bundle as CI does, run
`Compress-Archive -Path dist\ClipKit.exe -DestinationPath dist\ClipKit.zip -Force`.

## Running

```bash
cargo run --release -p gui
```

Or run the binary directly after building.

## First run / user workflow

1. Go to the **Settings** pane and select the **Engine Management** tab.
2. Click **Check for versions** to load the release list.
3. Click **Download & activate** on the desired release — ClipKit downloads the correct binary for your OS.
4. Switch to the **Download** pane, paste a URL, and click **Download**.
5. Optionally queue multiple downloads; progress, speed, and ETA update in real time.
6. If ffmpeg is installed, it is detected automatically on startup; otherwise a warning appears in the **Transcoder** pane and you can set the path in **Settings**.
7. Use the **Transcoder** pane to convert files with built-in presets and HDR-aware options.

## Project layout

```
crates/
  core/             # Config, models (DownloadJob, TranscodeJob, …), presets
  yt_dlp_backend/   # GitHub release fetcher, binary downloader, engine process manager
  transcoder/       # ffmpeg detection and transcode engine (HDR/DV handling)
  gui/              # Iced application — all panes and app state
```

## Architecture notes

- All heavy work (process I/O, HTTP) runs inside Tokio tasks.
- Events flow from background tasks → `tokio::sync::broadcast` channel → Iced subscription → UI messages. The UI thread is never blocked.
- Config is persisted to the platform-appropriate directory (`%APPDATA%\clipkit` on Windows, `~/.config/clipkit` on Linux/macOS).
- Engine binaries are stored in `%LOCALAPPDATA%\clipkit\bin\<version>\` (Windows) or `~/.local/share/clipkit/bin/<version>/` (Linux/macOS).

## HDR / Dolby Vision notes

| Source | Preset choice | Behaviour |
|--------|---------------|-----------|
| HDR10  | Preserve HDR  | Passes through `-color_primaries bt2020 -color_trc smpte2084` |
| HDR10  | Tone-map to SDR | `tonemap(hable) + format(yuv420p)` filter chain |
| Dolby Vision | Copy codec + Preserve HDR | Stream-copies video; DV metadata preserved if container supports it (MKV / MP4) |
| Dolby Vision | Re-encode + Preserve HDR | Outputs HDR10 (DV metadata stripped — clear warning shown) |

## License

MIT
