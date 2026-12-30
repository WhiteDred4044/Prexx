# Prexx

Prexx is a local desktop file processor built with Rust and egui. It has no accounts, telemetry, upload features, or network access at runtime. Building from source downloads Rust dependencies unless they are already cached.

## Run

Install a stable Rust toolchain. Windows builds require the MSVC C++ build tools and Windows SDK. Linux builds require the native libraries used by the windowing and file-dialog backends. macOS requires Xcode command-line tools.

~~~sh
cargo build
cargo test
cargo run
~~~

For a release build, use `cargo build --release`. Open files with `cargo run -- path/to/file path/to/folder`, or drop them into the window. The application stores settings and rotating logs in the platform's local application data directory.

### Test folder

~~~sh
cargo test --test pipeline
cargo run -- tests/fixtures/example.json
cargo run -- --run --dry-run tests/fixtures/example.json
~~~

The pipeline tests create temporary inputs and outputs. In the GUI, add the fixture, open Compress, enable Minify JSON, and start the batch. Results are written beside the input unless an output folder is configured.

## Modes

| Mode | Behavior |
|---|---|
| Compress | Default. Uses quality-first image encoding, FFmpeg video encoding, or explicitly selected JSON cleanup and text ZIP packaging. Optional size cap, delta, or percentage targets. |
| Convert only | Changes an image format or remuxes video streams. Image conversion may re-encode. Video conversion uses stream copy and fails if the destination container cannot carry the streams. |
| Compress + Convert | Enable **Also convert format** in the Compress options dialog. There is no third global shortcut. |

Image targets are JPG, PNG, WebP, BMP and TIFF. JPEG quality and image dimensions are reduced progressively when a size target requires it. PNG and WebP use lossless encoders. Original bytes are retained when a same-format compression would be larger and metadata retention is enabled. JPEG APP1/APP2 metadata is retained where possible. Other encoders may discard metadata, which produces a warning. Animated GIF processing is rejected to avoid flattening frames. Conversion to JPEG cannot retain transparency.

Video processing requires FFmpeg and, for duration-based estimates, FFprobe. Supported containers include MP4, MKV, MOV and WebM. Encoding uses H.264 or VP9 depending on the container. Actual codec availability depends on the installed FFmpeg build. Size targets are estimates and may be exceeded, in which case the result is marked with a warning. Stream copy may fail for incompatible audio or video codecs. Configure the FFmpeg executable in Settings or place binaries in `tools/` or PATH. FFprobe is discovered alongside the configured executable, in `tools/`, or on PATH.

JSON minification validates the input and removes whitespace outside strings without rewriting tokens. An explicit Rust cleanup option removes ordinary comments using a Rust lexer while preserving documentation comments and literals. Other source languages are never silently rewritten. The ZIP option packages each text file separately, optionally applying selected Rust cleanup first. Invalid formats and unsupported operations return typed error codes.

## Desktop and idle behavior

On Windows, enable the tray in Settings to use close-to-tray, optional minimize-to-tray, and the tray menu's Quit completely action. Start with Windows registers the current executable for the current user. Startup launches hidden when the tray is enabled. Hidden windows release preview textures and skip UI rendering. The event loop waits for OS events when idle. Active jobs update progress on a timer. The windowing and graphics runtime remains resident, so idle RAM is not zero.

Global shortcuts default to Shift+Alt+C and Shift+Alt+V. The OS registration API does not distinguish left and right Shift. Change shortcuts in Settings if another application owns them. On Windows, the shortcut attempts to read the selected items from the foreground Explorer window through Shell automation. Other file managers may not expose their selection. The fallback reads copied file paths from the clipboard. Drag-and-drop, file pickers and command-line paths work independently of selection capture.

Global hotkeys on Linux require X11. Wayland compositors may prevent registration or focusing. macOS and Linux support the main window and CLI, but tray integration and OS startup are currently Windows-only. Clipboard fallback on macOS and Linux accepts textual paths and may require `pbpaste`, `wl-paste`, or `xclip`.

## Processing and safety

Outputs use a temporary file in the destination directory followed by an atomic persist. Existing source files are never intentionally overwritten. Conflict policies are suffix, overwrite existing output, and skip. Folder selection can preserve the input tree under a custom output directory. Parallel workers are limited by the worker setting and an estimated memory budget. The budget is an admission heuristic, not an operating-system memory limit.

Pause stops workers between files. Cancel stops further work and terminates an active FFmpeg process. An image encode already in progress may finish before cancellation takes effect. Progress and throughput for video are derived from FFmpeg timestamps; batch ETA is approximate. Images and JSON show completion at file boundaries.

The inspector loads previews on selection. For completed image jobs, Compare output loads a second preview. Reports export as JSON, CSV or Markdown. Diagnostics show tool versions, CPU count and available disk space. Diagnostic exports can redact displayed paths. Logs rotate at approximately 2 MB, retaining three backups.

## Architecture

- `src/model.rs` contains mode routing, settings, target math and compatibility rules.
- `src/engine.rs` implements image, video, JSON and ZIP processing.
- `src/queue.rs` owns worker scheduling, cancellation and progress events.
- `src/storage.rs` owns atomic output, settings, reports and rotating logs.
- `src/integration.rs` handles file selection and folder opening.
- `src/desktop.rs` handles OS hotkeys and Windows tray integration.
- `src/main.rs` contains the desktop UI and CLI entry point.
- `src/i18n.rs` loads embedded JSON bundles from `locales/`. Add a language as `locales/<code>.json` and rebuild. Missing keys fall back to English. System locale is used when no language is selected.

## CLI

~~~sh
cargo run -- --help
cargo run -- --run --dry-run --output results path/to/file.png
cargo run -- --run --convert jpg --output results path/to/file.png
~~~

CLI batch results are emitted as JSON lines. A failed job produces a nonzero exit status. Use the GUI for detailed compression settings and presets.
