# ClipKit

![ClipKit Hero](docs/screenshots/01-download-pane.png)

## Build / Run / Install

Requires the [Rust stable toolchain](https://rustup.rs/) (edition 2021, 1.70+) and a C linker (MSVC on Windows, Xcode CLT on macOS, `gcc` on Linux). Linux system packages are listed in `.github/workflows/ci.yml`. `ffmpeg` is required for transcoding only; the download engine can be managed from the app's Settings.

```bash
cargo build                 # debug build of the whole workspace
cargo build --release -p gui # release build of the app
cargo run --release -p gui  # build and run the app
```

The compiled binary lives at `target/release/clipkit` (or `clipkit.exe` on Windows). Native builds for Windows, macOS and Linux are available from the [v1.0 release page](https://github.com/palaashatri/rust-clipkit/releases/tag/v1.0).

## License

MIT. See [LICENSE](LICENSE).
