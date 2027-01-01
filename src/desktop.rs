use prexx::{
    i18n::Translator,
    integration,
    model::{Mode, Options, Settings},
    queue, storage, workspace,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

pub struct AppState {
    settings: Mutex<Settings>,
    running: Mutex<Option<queue::Control>>,
    keys: Mutex<Vec<Shortcut>>,
    quitting: AtomicBool,
    suspended: AtomicBool,
    hidden_to_tray: AtomicBool,
    shortcut_error: Mutex<Option<String>>,
}
impl AppState {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings: Mutex::new(settings),
            running: Mutex::new(None),
            keys: Mutex::new(Vec::new()),
            quitting: AtomicBool::new(false),
            suspended: AtomicBool::new(false),
            hidden_to_tray: AtomicBool::new(false),
            shortcut_error: Mutex::new(None),
        }
    }
}
fn settings(state: &AppState) -> Settings {
    state
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}
fn parse_shortcut(text: &str) -> Result<Shortcut, String> {
    let normalized = text
        .split('+')
        .map(|s| {
            if s.trim().eq_ignore_ascii_case("LShift") || s.trim().eq_ignore_ascii_case("RShift") {
                "Shift"
            } else {
                s.trim()
            }
        })
        .collect::<Vec<_>>()
        .join("+");
    normalized.parse::<Shortcut>().map_err(|e| e.to_string())
}
fn show(app: &AppHandle) {
    let state = app.state::<AppState>();
    state.hidden_to_tray.store(false, Ordering::Relaxed);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        if window.is_minimized().unwrap_or(false) {
            let _ = window.unminimize();
        }
        let _ = window.set_focus();
    }
    if state.suspended.swap(false, Ordering::Relaxed) {
        let _ = app.emit("workspace-visible", ());
    }
}
fn register_keys(app: &AppHandle, state: &AppState, config: &Settings) -> Result<(), String> {
    let keys = [
        parse_shortcut(&config.compress_key)?,
        parse_shortcut(&config.convert_key)?,
    ];
    if keys[0].id() == keys[1].id() {
        return Err("E_SHORTCUT".into());
    }
    let old = std::mem::take(&mut *state.keys.lock().unwrap_or_else(|e| e.into_inner()));
    let plugin = app.global_shortcut();
    for key in &old {
        let _ = plugin.unregister(*key);
    }
    fn register(app: &AppHandle, key: Shortcut, mode: &'static str) -> Result<(), String> {
        app.global_shortcut()
            .on_shortcut(key, move |app, _, event| {
                if event.state != ShortcutState::Pressed {
                    return;
                }
                let hwnd = integration::foreground_window();
                let app = app.clone();
                show(&app);
                std::thread::spawn(move || {
                    let paths = integration::selected_files_for(hwnd);
                    let _ = app.emit("open-action", json!({ "mode": mode, "paths": paths }));
                });
            })
            .map_err(|e| e.to_string())
    }
    if let Err(error) =
        register(app, keys[0], "compress").and_then(|_| register(app, keys[1], "convert"))
    {
        for key in keys {
            let _ = plugin.unregister(key);
        }
        let mut restored = Vec::new();
        for (i, key) in old.into_iter().enumerate() {
            if register(app, key, if i == 0 { "compress" } else { "convert" }).is_ok() {
                restored.push(key);
            }
        }
        *state.keys.lock().unwrap_or_else(|e| e.into_inner()) = restored;
        return Err(error);
    }
    *state.keys.lock().unwrap_or_else(|e| e.into_inner()) = keys.to_vec();
    Ok(())
}
fn tray_menu(app: &AppHandle, language: &str) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    let tr = Translator::new(language);
    let show = tauri::menu::MenuItem::with_id(app, "show", tr.t("show"), true, None::<&str>)?;
    let quit = tauri::menu::MenuItem::with_id(app, "quit", tr.t("quit"), true, None::<&str>)?;
    tauri::menu::Menu::with_items(app, &[&show, &quit])
}
pub fn setup(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let state = app.state::<AppState>();
    let config = settings(&state);
    if let Some(window) = app.get_webview_window("main") {
        let [width, height] = config.window_size;
        if width >= 760.0 && height >= 520.0 {
            window.set_size(tauri::LogicalSize::new(width, height))?;
        }
        if let Some([x, y]) = config.window_position {
            window.set_position(tauri::LogicalPosition::new(x, y))?;
        }
    }
    if let Err(e) = register_keys(app, &state, &config) {
        let _ = storage::log("WARN", &e);
        *state
            .shortcut_error
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(e);
    }
    let tray = tauri::tray::TrayIconBuilder::with_id("prexx")
        .icon(tauri::image::Image::from_bytes(include_bytes!(
            "../icons/icon.png"
        ))?)
        .tooltip("Prexx")
        .menu(&tray_menu(app, &config.language)?)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => show(app),
            "quit" => request_quit(app),
            _ => {}
        })
        .build(app)?;
    tray.set_visible(config.tray)?;
    if config.tray && std::env::args().any(|a| a == "--background") {
        state.suspended.store(true, Ordering::Relaxed);
        state.hidden_to_tray.store(true, Ordering::Relaxed);
        if let Some(window) = app.get_webview_window("main") {
            window.hide()?;
        }
    }
    Ok(())
}
fn request_quit(app: &AppHandle) {
    let state = app.state::<AppState>();
    state.quitting.store(true, Ordering::Relaxed);
    let active = state
        .running
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let Some(control) = active {
        control.cancel();
    } else {
        app.exit(0);
    }
}
pub fn window_event(window: &tauri::Window, event: &WindowEvent) {
    let state = window.state::<AppState>();
    match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            save_window_geometry(window, &state);
            let transition = prexx::model::background_transition(
                settings(&state).tray,
                state.quitting.load(Ordering::Relaxed),
            );
            if transition == prexx::model::Background::Tray {
                state.hidden_to_tray.store(true, Ordering::Relaxed);
                state.suspended.store(true, Ordering::Relaxed);
                let _ = window.emit("workspace-hidden", ());
                let _ = window.hide();
            } else {
                request_quit(window.app_handle());
            }
        }
        WindowEvent::Resized(_) if window.is_minimized().unwrap_or(false) => {
            if !state.suspended.swap(true, Ordering::Relaxed) {
                let _ = window.emit("workspace-hidden", ());
            }
            let config = settings(&state);
            if config.tray && config.minimize_to_tray {
                state.hidden_to_tray.store(true, Ordering::Relaxed);
                let _ = window.hide();
            }
        }
        WindowEvent::Focused(true) | WindowEvent::Resized(_)
            if !state.hidden_to_tray.load(Ordering::Relaxed)
                && !window.is_minimized().unwrap_or(false)
                && window.is_visible().unwrap_or(false)
                && state.suspended.swap(false, Ordering::Relaxed) =>
        {
            let _ = window.emit("workspace-visible", ());
        }
        WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) => {
            let _ = window.emit("files-dropped", paths);
        }
        _ => {}
    }
}
fn save_window_geometry(window: &tauri::Window, state: &AppState) {
    if window.is_minimized().unwrap_or(false) || window.is_maximized().unwrap_or(false) {
        return;
    }
    let scale = window.scale_factor().unwrap_or(1.0);
    let mut config = state.settings.lock().unwrap_or_else(|e| e.into_inner());
    if let Ok(size) = window.inner_size() {
        let size = size.to_logical::<f32>(scale);
        config.window_size = [size.width, size.height];
    }
    if let Ok(position) = window.outer_position() {
        let position = position.to_logical::<f32>(scale);
        config.window_position = Some([position.x, position.y]);
    }
    let _ = storage::save_settings(&config);
}
#[tauri::command]
pub fn bootstrap(state: State<'_, AppState>) -> Value {
    let config = settings(&state);
    let tr = Translator::new(&config.language);
    let paths = std::env::args()
        .skip(1)
        .filter(|a| a != "--background")
        .collect::<Vec<_>>();
    json!({ "settings": config, "messages": tr.messages(), "language": tr.language(), "suspended": state.suspended.load(Ordering::Relaxed), "shortcut_error": *state.shortcut_error.lock().unwrap_or_else(|e| e.into_inner()), "languages": Translator::languages().collect::<Vec<_>>(), "paths": paths })
}
#[tauri::command]
pub fn translations(language: String) -> Value {
    let tr = Translator::new(&language);
    json!({ "messages": tr.messages(), "language": tr.language() })
}
#[tauri::command]
pub fn update_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    config: Settings,
) -> Result<(), String> {
    prexx::model::validate_themes(&config.custom_themes).map_err(str::to_owned)?;
    if !matches!(config.size_system.as_str(), "Binary" | "Decimal") {
        return Err("E_UNITS".into());
    }
    let previous = settings(&state);
    if previous.compress_key != config.compress_key || previous.convert_key != config.convert_key {
        register_keys(&app, &state, &config).map_err(|e| format!("E_SHORTCUT: {e}"))?;
        *state
            .shortcut_error
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
    }
    #[cfg(windows)]
    if previous.start_with_os != config.start_with_os {
        startup(config.start_with_os)?;
    }
    if let Some(tray) = app.tray_by_id("prexx") {
        tray.set_visible(config.tray).map_err(|e| e.to_string())?;
        tray.set_menu(Some(
            tray_menu(&app, &config.language).map_err(|e| e.to_string())?,
        ))
        .map_err(|e| e.to_string())?;
    }
    storage::save_settings(&config).map_err(|e| e.to_string())?;
    *state.settings.lock().unwrap_or_else(|e| e.into_inner()) = config;
    Ok(())
}
#[cfg(windows)]
fn startup(enabled: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    let mut cmd = std::process::Command::new("reg");
    if enabled {
        cmd.args(["add", key, "/v", "Prexx", "/t", "REG_SZ", "/d"])
            .arg(format!("\"{}\" --background", exe.display()))
            .arg("/f");
    } else {
        cmd.args(["delete", key, "/v", "Prexx", "/f"]);
    }
    let out = cmd.output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}
#[tauri::command]
pub async fn pick_files(folder: bool) -> Result<Vec<PathBuf>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if folder {
            rfd::FileDialog::new().pick_folder().into_iter().collect()
        } else {
            rfd::FileDialog::new().pick_files().unwrap_or_default()
        }
    })
    .await
    .map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn collect_files(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut files = Vec::new();
        for path in paths {
            queue::collect(&path, &mut files).map_err(|e| e.to_string())?;
        }
        Ok(files)
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn summarize_files(paths: Vec<PathBuf>) -> Result<Vec<workspace::FileInfo>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        paths
            .iter()
            .map(|p| workspace::summary(p).map_err(|e| e.to_string()))
            .collect()
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn inspect_file(
    path: PathBuf,
    state: State<'_, AppState>,
) -> Result<workspace::FileInfo, String> {
    let config = settings(&state);
    tauri::async_runtime::spawn_blocking(move || {
        workspace::inspect(&path, &config).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn estimate(
    path: PathBuf,
    options: Options,
    mode: Option<Mode>,
) -> Result<workspace::Estimate, String> {
    tauri::async_runtime::spawn_blocking(move || {
        workspace::estimate_mode(&path, &options, mode.unwrap_or(Mode::Compress))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}
#[derive(Deserialize)]
pub struct UiJob {
    path: PathBuf,
    options: Options,
    relative_dir: PathBuf,
    mode: Option<Mode>,
}
#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum BatchEvent {
    Started {
        index: usize,
    },
    Progress {
        index: usize,
        fraction: f64,
        rate: f64,
        overall: f64,
    },
    Finished {
        index: usize,
        row: storage::ReportRow,
    },
    Failed {
        index: usize,
        error: String,
    },
    Complete,
}
#[tauri::command]
pub fn start_batch(
    app: AppHandle,
    state: State<'_, AppState>,
    jobs: Vec<UiJob>,
    mode: Mode,
    dry_run: bool,
) -> Result<(), String> {
    let mut running = state.running.lock().unwrap_or_else(|e| e.into_inner());
    if running.is_some() {
        return Err("E_BUSY".into());
    }
    let jobs = jobs
        .into_iter()
        .map(|j| queue::Job {
            path: j.path,
            options: j.options,
            relative_dir: j.relative_dir,
            mode: j.mode,
        })
        .collect();
    let (control, rx) = queue::start(jobs, mode, settings(&state), dry_run);
    *running = Some(control);
    std::thread::spawn(move || {
        while let Ok(event) = rx.recv() {
            let payload = match event {
                queue::Event::Started(index) => BatchEvent::Started { index },
                queue::Event::Progress(index, fraction, rate, overall) => BatchEvent::Progress {
                    index,
                    fraction,
                    rate,
                    overall,
                },
                queue::Event::Finished(index, row) => BatchEvent::Finished { index, row },
                queue::Event::Failed(index, error) => BatchEvent::Failed { index, error },
                queue::Event::Complete => {
                    let state = app.state::<AppState>();
                    *state.running.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    let _ = app.emit("batch-event", BatchEvent::Complete);
                    if state.quitting.load(Ordering::Relaxed) {
                        app.exit(0);
                    }
                    break;
                }
            };
            let _ = app.emit("batch-event", payload);
        }
    });
    Ok(())
}
#[tauri::command]
pub fn control_batch(state: State<'_, AppState>, action: String) -> Result<(), String> {
    let running = state.running.lock().unwrap_or_else(|e| e.into_inner());
    let control = running.as_ref().ok_or("E_BUSY")?;
    match action.as_str() {
        "pause" => control.pause(),
        "resume" => control.resume(),
        "cancel" => control.cancel(),
        _ => return Err("E_BUSY".into()),
    }
    Ok(())
}
#[tauri::command]
pub fn window_action(app: AppHandle, action: String) -> Result<(), String> {
    let window = app.get_webview_window("main").ok_or("E_IO")?;
    match action.as_str() {
        "drag" => window.start_dragging(),
        "minimize" => window.minimize(),
        "maximize" => {
            if window.is_maximized().unwrap_or(false) {
                window.unmaximize()
            } else {
                window.maximize()
            }
        }
        "close" => window.close(),
        _ => return Err("E_IO".into()),
    }
    .map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn export_report(
    state: State<'_, AppState>,
    rows: Vec<storage::ReportRow>,
) -> Result<bool, String> {
    let system = settings(&state).size_system;
    tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("JSON", &["json"])
            .add_filter("CSV", &["csv"])
            .add_filter("Markdown", &["md"])
            .save_file()
        else {
            return Ok(false);
        };
        let data = storage::report_in_units(&rows, &prexx::model::extension(&path), &system)
            .map_err(|e| e.to_string())?;
        storage::atomic_write(&path, &data, true).map_err(|e| e.to_string())?;
        Ok(true)
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub fn open_folder(path: PathBuf) -> Result<(), String> {
    let dir = if path.is_dir() {
        Some(path.as_path())
    } else {
        path.parent()
    };
    let dir = dir.ok_or("E_OPEN")?;
    integration::open_folder(dir).map_err(|e| format!("E_OPEN: {e}"))
}
#[tauri::command]
pub async fn resave_outputs(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(dir) = rfd::FileDialog::new().pick_folder() else {
            return Ok(Vec::new());
        };
        let mut saved = Vec::new();
        for path in paths {
            let name = path.file_name().ok_or("E_RESAVE")?;
            let mut dest = dir.join(name);
            for n in 1..=100_000 {
                if !dest.exists() {
                    break;
                }
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .ok_or("E_RESAVE")?;
                let ext = path
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default();
                dest = dir.join(if ext.is_empty() {
                    format!("{stem}_{n}")
                } else {
                    format!("{stem}_{n}.{ext}")
                });
            }
            let mut source = std::fs::File::open(&path).map_err(|e| format!("E_RESAVE: {e}"))?;
            let mut temp =
                tempfile::NamedTempFile::new_in(&dir).map_err(|e| format!("E_RESAVE: {e}"))?;
            std::io::copy(&mut source, &mut temp).map_err(|e| format!("E_RESAVE: {e}"))?;
            temp.as_file()
                .sync_all()
                .map_err(|e| format!("E_RESAVE: {e}"))?;
            temp.persist_noclobber(&dest)
                .map_err(|e| format!("E_RESAVE: {}", e.error))?;
            saved.push(dest);
        }
        Ok(saved)
    })
    .await
    .map_err(|e| format!("E_RESAVE: {e}"))?
}
#[tauri::command]
pub fn copy_report(
    state: State<'_, AppState>,
    rows: Vec<storage::ReportRow>,
) -> Result<(), String> {
    let data = storage::report_in_units(&rows, "md", &settings(&state).size_system)
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8(data).map_err(|e| e.to_string())?;
    integration::copy_text(&text).map_err(|e| e.to_string())
}
#[tauri::command]
pub fn copy_text(text: String) -> Result<(), String> {
    integration::copy_text(&text).map_err(|e| format!("E_CLIPBOARD: {e}"))
}
#[tauri::command]
pub async fn paste_files() -> Result<Vec<PathBuf>, String> {
    tauri::async_runtime::spawn_blocking(integration::clipboard_files)
        .await
        .map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn diagnostics(state: State<'_, AppState>, paths: Vec<PathBuf>) -> Result<Value, String> {
    let config = settings(&state);
    tauri::async_runtime::spawn_blocking(move || {
        let mut tools = Vec::new();
        for name in ["ffmpeg", "ffprobe"] {
            let override_path = if name == "ffmpeg" {
                config.ffmpeg.clone()
            } else {
                config.ffmpeg.parent().map(|p| p.join(if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" })).unwrap_or_default()
            };
            let found = prexx::engine::find_tool(name, &override_path);
            let version = found.as_ref().and_then(|path| {
                integration::background_command(path).arg("-version").output().ok()
            }).and_then(|out| String::from_utf8_lossy(&out.stdout).lines().next().map(str::to_owned));
            tools.push(json!({ "name": name, "path": found, "version": version }));
        }
        let disks: Vec<_> = paths.iter().chain(std::iter::once(&config.output)).map(|path| {
            let mut existing = path.as_path();
            while !existing.exists() {
                match existing.parent() {
                    Some(parent) if !parent.as_os_str().is_empty() => existing = parent,
                    _ => { existing = std::path::Path::new("."); break; }
                }
            }
            json!({ "path": path, "available": fs2::available_space(existing).ok() })
        }).collect();
        json!({ "cores": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1), "tools": tools, "disks": disks })
    }).await.map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn read_logs() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(|| {
        use std::io::{Read, Seek, SeekFrom};
        let path = storage::data_dir().join("logs").join("prexx.log");
        if !path.exists() {
            return Ok(String::new());
        }
        let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let len = file.metadata().map_err(|e| e.to_string())?.len();
        file.seek(SeekFrom::Start(len.saturating_sub(65_536)))
            .map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn exchange_presets(
    presets: Vec<(String, Options)>,
    import: bool,
) -> Result<Option<Vec<(String, Options)>>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dialog = rfd::FileDialog::new().add_filter("JSON", &["json"]);
        if import {
            let Some(path) = dialog.pick_file() else {
                return Ok(None);
            };
            let metadata = std::fs::metadata(&path).map_err(|e| e.to_string())?;
            if metadata.len() > 1_048_576 {
                return Err("E_IO: Preset file is too large".into());
            }
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            let values = serde_json::from_slice(&bytes).map_err(|e| format!("E_JSON: {e}"))?;
            Ok(Some(values))
        } else {
            let Some(path) = dialog.save_file() else {
                return Ok(None);
            };
            let bytes = serde_json::to_vec_pretty(&presets).map_err(|e| e.to_string())?;
            storage::atomic_write(&path, &bytes, true).map_err(|e| e.to_string())?;
            Ok(None)
        }
    })
    .await
    .map_err(|e| e.to_string())?
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortcut_shift_aliases_and_modes() -> Result<(), String> {
        let compress = parse_shortcut("LShift+Alt+C")?;
        let right_shift = parse_shortcut("RShift+Alt+C")?;
        let convert = parse_shortcut("LShift+Alt+V")?;
        assert_eq!(compress.id(), right_shift.id());
        assert_ne!(compress.id(), convert.id());
        assert!(parse_shortcut("not-a-key").is_err());
        Ok(())
    }
}
