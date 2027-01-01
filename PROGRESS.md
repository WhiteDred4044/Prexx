# Prexx progress

## Round 2 completed

- Image estimates now use the processing encoder for smaller images and a bounded sample for larger images. The frontend debounces estimates and passes the active conversion mode.
- Rust emits per-file and byte-weighted batch progress. Image stages and encoder writes report progress, and FFmpeg progress is mapped to the same event stream.
- Added static mesh, aurora and wallpaper backgrounds and synchronized native, HEX and RGB color inputs.
- Queue rows toggle checkboxes, show the exact output filename, and provide separate file options. Download again copies existing outputs to a chosen directory.
- Removed the minimize-time unminimize call and track tray-hidden state separately. The file picker has a dialog lock and cooldown.
- Windows shortcuts capture the foreground window before showing Prexx. Selection uses Shell and accessibility values with clipboard fallback. Registration failures appear in the UI.
- Windows release builds already use the GUI subsystem. Helper processes run without console windows.
- Updated frontend workspace and styles, translations, Rust desktop integration, processing, queue and estimation modules, pipeline tests and README.

## Verification

- Windows: cargo check --offline and cargo test --offline passed, with 25 tests passing.
- npm run build passed.
- cargo build --offline --features custom-protocol passed.
- Opened the local app and inspected Settings and the RGB/HEX editor. Live global shortcuts and minimize/restore were not verified across file managers.

## Remaining issues and next step

- Third-party selection depends on the paths exposed by the file manager. Clipboard, drag and drop, and CLI paths remain available.
- Large-image estimates and video estimates remain approximate. Video codecs require local FFmpeg.
- Next step: manually verify both global shortcuts, minimize/restore and output-folder opening with Explorer and the configured third-party manager.
