# ClipKit

A high-performance, native GUI media toolkit for downloads and FFmpeg transcoding - built in Rust with [Slint](https://slint.dev) 1.17 (native widget style) and Tokio, aligned with Apple Human Interface Guidelines.

![Download workspace](docs/screenshots/01-download-pane.png)

| HDR-aware transcoder | Engine & FFmpeg management |
|:---:|:---:|
| ![Transcoder](docs/screenshots/03-transcoder-pane.png) | ![Engine management](docs/screenshots/04-settings-engine.png) |

| Advanced download options | Ceramic light theme |
|:---:|:---:|
| ![Advanced options](docs/screenshots/02-download-advanced.png) | ![Light theme](docs/screenshots/06-light-mode.png) |

Full interface tour: [SCREENSHOTS.md](docs/SCREENSHOTS.md).

## Features

- **Simple & advanced download modes** - paste a URL and press Enter, or tune quality, subtitles, metadata and SponsorBlock.
- **Engine version manager** - fetch, download and activate releases with SHA-256 checksum verification, or use a system-installed binary.
- **Download queue** - multiple concurrent downloads with real-time progress, speed and ETA.
- **Transcoder** - convert downloaded files via FFmpeg with built-in presets and HDR-aware options (tone-map to SDR, preserve HDR/Dolby Vision metadata).
- **Settings & live theme switching** - configure paths, theme (Dark / Ceramic Light), GPU acceleration and engine versions.
- **Apple HIG-aligned UI** - native macOS menubar with Cocoa activation, traffic-light inset spacing and a sculpted coral icon identity.

## Requirements

- [Rust stable toolchain](https://rustup.rs/) (edition 2021, 1.70+)
- A C linker (MSVC on Windows, Xcode CLT on macOS, `gcc` on Linux)
- Linux system packages listed in `.github/workflows/ci.yml`
- `ffmpeg` for transcoding only; the download engine can be managed from the app

## Build & Run

```bash
cargo build                  # debug build of the whole workspace
cargo build --release -p gui  # release build; binary at target/release/clipkit (clipkit.exe on Windows)
cargo run --release -p gui   # build and run the app
```

Native builds for Windows, macOS and Linux are available from the [v1.0 release page](https://github.com/palaashatri/rust-clipkit/releases/tag/v1.0).

## Usage

1. Open **Settings → Engine Management**, click **Check for versions**, then **Download & activate** the desired download-engine release.
2. In the **Download** pane, paste a URL and click **Download** - or queue several and watch progress, speed and ETA.
3. Use the **Transcoder** pane to convert files with built-in presets and HDR-aware options.

## License

MIT. See [LICENSE](LICENSE).
