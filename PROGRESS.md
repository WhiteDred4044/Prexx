# Prexx progress

## Completed

- System locale detection now resolves to a supported language or English, with live switching.
- Expanded the theme engine with full-surface palettes, explicit accents, optional contrast locking, custom color editing, backgrounds, and glass controls. Eco and hidden windows disable blur.
- Added per-file conflict settings, custom suffixes and incrementing names, binary/decimal units, read-only output folder selection, and warning toasts with error copying.
- Completed outputs can be saved again or selected for a fresh Compress run. Processing choices reset for each new file and session.
- Corrected false image warnings, added PNG quality reduction and metadata retention, and updated quality estimates. Output folders use the OS folder handler.
- Changed Rust processing, storage, desktop integration and i18n modules, frontend theme/workspace files, translations, tests and README.

## Verification

- Windows `npm run build`, `cargo check --offline`, `cargo test --offline` and `cargo build --offline --features custom-protocol` passed. Tests: 23 passed.
- Visually checked the Windows settings, custom theme editor, and explicit blue accent on High Contrast.

## Remaining issues and next step

- File-manager selection APIs vary by desktop. Windows Explorer selection and clipboard fallback are available. Third-party managers may require copying files first.
- Quality estimates remain approximate. Video codecs depend on the local FFmpeg installation.
- Next step: manually verify tray hotkeys and output-folder opening with a configured third-party file manager on each target OS.
