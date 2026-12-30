# Prexx progress

## Completed

- Replaced egui with a Tauri 2 shell and an embedded TypeScript/CSS frontend. The workspace has a unified drop/browse card, immediate per-file controls, quality and size estimates, conversion toggle, queue filtering and batch progress.
- Added complete dark, light, contrast, Nord and amber themes, accent and density settings, live English/Polish switching, and advanced settings for shortcuts, presets, diagnostics and logs.
- Kept Rust processing, atomic output, compatibility checks, queue controls, reports, tray integration and selection fallback. Added image dimensions, video controls, window geometry persistence and an optional local data directory.
- Changed `frontend/`, `src/`, `locales/`, `tests/pipeline.rs`, `Cargo.toml`, `Cargo.lock`, `build.rs`, Tauri configuration and capabilities, npm configuration, icons, scripts, README and ignore rules.

## Verification

- Windows Node 24, npm 11, Tauri CLI 2.13, Rust/Cargo and WebView2 were available.
- `npm run build` and `cargo check --offline` passed.
- `cargo test --offline` passed 16 tests, including the FFmpeg remux integration test.
- `cargo build --offline --features custom-protocol` and `npm run tauri -- build --debug --no-bundle` passed for the embedded Windows application.
- The embedded Windows app was visually checked for file selection, inline options and theme switching.

## Known issues and next step

- Global shortcut libraries do not distinguish left and right Shift. Explorer selection depends on the foreground Explorer window; other managers use clipboard, drag/drop or CLI fallback.
- Tray interaction, startup registration and non-Windows builds still need platform-specific manual verification. The system webview retains its baseline memory while hidden.
- Size estimates are approximate. Pause applies between files, and the worker memory ceiling is an estimate. Video codec availability depends on the local FFmpeg installation.
- Next step: run `npm run tauri -- build` on each target platform, then verify tray, shortcuts and selection in an interactive desktop session.
