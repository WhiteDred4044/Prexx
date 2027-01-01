# Prexx

Prexx is a local desktop utility for quality-first file compression and conversion. The desktop shell uses Tauri 2, the interface uses TypeScript and CSS, and file processing runs in Rust. No account, telemetry, or cloud service is used.

## Run locally

Install Rust with Cargo, Node.js with npm, and the platform prerequisites for Tauri 2. Windows requires the Microsoft C++ build tools and WebView2 Runtime. Linux requires the WebKitGTK and desktop development packages described in the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/). macOS requires Xcode Command Line Tools.

```sh
npm ci
npm run tauri -- dev
```

For a distributable build and tests

```sh
npm run tauri -- build
cargo check
cargo test
```

To build the embedded frontend without creating an installer

```sh
npm run build
cargo build --features custom-protocol
```

FFmpeg and FFprobe are optional for images and text, and required for video processing and inspection. Prexx checks the configured FFmpeg path, the local `tools/` directory, and PATH. FFprobe is located beside the configured FFmpeg executable or through the same discovery process. The advanced Settings section includes environment diagnostics and the local log viewer. Appearance settings include built-in and custom themes, accent overrides, backgrounds, and optional glass surfaces. Eco mode and hidden windows disable glass blur. Size units can be switched between binary and decimal.

## Workspace

Drop files or folders onto the card, click it to browse files, use the folder button, or paste copied file paths. The selected file's options appear immediately. Compress is the default mode. Enable **Also convert format** to combine compression and conversion. **Convert only** requests a format change without a size target. Container-only video conversion uses stream copying and can fail if the destination does not support the source codecs. Image format changes may require re-encoding.

Each added file starts with maximum quality, original dimensions, aspect lock and metadata retention enabled. Conversion starts off. Processing options are not restored automatically; named presets can be applied explicitly. The quality slider and optional size cap share an estimated output size. Image estimates use the processing encoder for smaller images and a bounded sample for larger images. Estimates remain approximate for sampled images and video. A requested cap is best effort and a result can exceed it. Lossless image formats cannot always achieve a smaller output without resizing. JPEG metadata is retained when supported; other image encoders may discard it. Animated GIF processing is blocked. JSON minification validates input first. Rust comment removal is explicit and preserves documentation comments and string literals. Other text can be packaged as ZIP.

Outputs are written to temporary files before atomic publication. Existing outputs are auto-numbered, given a custom suffix, overwritten, or skipped according to Settings or the per-file override. A custom suffix that is already taken reports a conflict. Click a queue row to select its checkbox. Use the options button to open its settings. Download again copies existing outputs to a chosen folder without processing them again. Originals are never intentionally overwritten. Pausing takes effect between files. Cancellation interrupts active video work; image work completes at its next processing boundary.

## Background and shortcuts

Enable tray operation in Settings to close to the tray. Minimize to tray and Windows startup are separate options. Use the tray menu to show the window or quit completely. Idle operation has no directory watchers or application polling. The webview is event-driven and preview data is discarded when hidden. The operating system webview and tray still have a platform-dependent baseline memory cost.

The default shortcuts are LShift+Alt+C for Compress and LShift+Alt+V for Convert only. The shortcut library treats left and right Shift alike. On Windows, Prexx captures the foreground window before showing itself, then tries Explorer's Shell selection and UI Automation selection values. Third-party managers must expose absolute file paths through accessibility for automatic capture to work. If they do not, copy files in the manager and use Paste files, drag and drop, or pass paths on the command line. Clipboard fallback reads the existing clipboard and does not change it. On Linux and macOS, clipboard fallback requires the relevant system tools. Opening an output folder delegates to the OS folder handler on Windows, the default URI handler on Linux, and open on macOS. A third-party manager must be configured as the system handler to receive the request. Wayland may restrict global shortcuts. Tray and global shortcut support depend on the desktop environment.

## Local data and languages

Settings and rotating logs are stored in the user's local application data directory. Set `PREXX_DATA_DIR` to use another local directory, for example during testing. The frontend and translation bundles are embedded in production builds. The first launch follows the system locale when a supported translation exists and falls back to English. Settings can switch between English and Polish immediately. Add a `locales/<code>.json` bundle and rebuild to add a language. Missing keys fall back to English.

## Module layout

- `src/engine.rs` and `src/model.rs` implement processing, targets, routing and format compatibility.
- `src/queue.rs` runs batch workers and controls pause and cancellation.
- `src/storage.rs` handles atomic writes, naming, reports, settings and log rotation.
- `src/integration.rs` handles desktop selection and clipboard integration.
- `src/workspace.rs` supplies file inspection and estimates.
- `src/desktop.rs` connects the Tauri window, tray, shortcuts and commands to the Rust modules.
- `frontend/` contains the event-driven workspace, settings and theme styles.
- `src/i18n.rs` and `locales/` provide translation and fallback.

## Test folder

Run the tests with `cargo test`. The integration tests create temporary inputs and outputs. The FFmpeg test runs when FFmpeg is available. To try the workspace manually, launch the app and add `tests/fixtures/example.json`, enable JSON minification, choose a separate output folder, and start processing.

The CLI can also be used locally

```sh
cargo run -- --run --dry-run tests/fixtures/example.json
cargo run -- --run --minify-json --output ./results tests/fixtures/example.json
```

Use `--convert FORMAT` with `--run` for conversion. Run `cargo run -- --help` for the available arguments.
