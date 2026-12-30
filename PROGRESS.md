# Prexx progress

## Implemented

- Rust desktop application, CLI, queue, worker controls and Windows tray/hotkeys in `src/`.
- Image and FFmpeg video processing, JSON minification, ZIP packaging, atomic outputs, compatibility checks, reports and rotating logs.
- English/Polish bundles in `locales/`, generated bundle discovery in `build.rs`, settings and presets.
- Unit tests in modules and end-to-end tests in `tests/pipeline.rs`. Usage and platform limitations in `README.md`.

## Verification

- Windows `cargo check --offline` passed.
- Windows `cargo test --offline` passed, 13 tests including image, ZIP, JSON and FFmpeg remux pipelines.
- Windows `cargo build --offline` passed.
- The main window and options dialog were inspected interactively. Styling was adjusted after inspection.

## Known issues and TODOs

- Windows tray and Explorer selection require interactive verification. Linux/macOS tray and startup are unavailable.
- Global shortcuts cannot distinguish left Shift. Wayland may reject global registration.
- Pause applies between files. Memory budget is estimated. Cleanup supports validated JSON and explicit Rust comment removal; other text can be packaged without modification.
- GUI has not been visually inspected. Video encoders depend on the local FFmpeg build.

## Resume

For further work, verify tray and Explorer selection interactively on Windows, then run `cargo check`, `cargo test` and `cargo build`. The workspace toolchain can be used by setting `RUSTUP_HOME` to `.tools/rustup` and `CARGO_HOME` to `.tools/cargo`.
