#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod desktop;
use prexx::{
    model::{Mode, Options, Settings},
    queue, storage,
};
use std::path::{Path, PathBuf};

fn cli(args: &[String], mut settings: Settings) -> Result<(), Box<dyn std::error::Error>> {
    let mut options = Options::default();
    let mut files = Vec::new();
    let mut convert = false;
    let mut dry = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--run" => {}
            "--dry-run" => dry = true,
            "--minify-json" => options.cleanup_json = true,
            "--convert" => {
                options.format = iter.next().ok_or("Missing format")?.clone();
                convert = true;
            }
            "--output" => {
                settings.output = iter.next().ok_or("Missing output directory")?.into();
            }
            s if s.starts_with("--") => return Err(format!("Unknown option: {s}").into()),
            s => queue::collect(Path::new(s), &mut files)?,
        }
    }
    if files.is_empty() {
        return Err("No input files".into());
    }
    let jobs = files
        .into_iter()
        .map(|path| queue::Job {
            path,
            options: options.clone(),
            relative_dir: PathBuf::new(),
            mode: None,
        })
        .collect();
    let (_, rx) = queue::start(
        jobs,
        if convert {
            Mode::Convert
        } else {
            Mode::Compress
        },
        settings,
        dry,
    );
    let mut failed = false;
    while let Ok(event) = rx.recv() {
        match event {
            queue::Event::Finished(_, row) => println!("{}", serde_json::to_string(&row)?),
            queue::Event::Failed(_, e) => {
                eprintln!("{e}");
                failed = true;
            }
            queue::Event::Complete => break,
            _ => {}
        }
    }
    if failed {
        return Err("One or more files failed".into());
    }
    Ok(())
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("Prexx [FILE_OR_FOLDER ...]\nPrexx --run [--convert FORMAT] [--minify-json] [--output DIR] [--dry-run] FILE_OR_FOLDER ...");
        return Ok(());
    }
    let settings = storage::load_settings().unwrap_or_else(|e| {
        let _ = storage::log("WARN", &e.to_string());
        Settings::default()
    });
    if args.iter().any(|a| a == "--run") {
        return cli(&args, settings);
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .manage(desktop::AppState::new(settings))
        .setup(|app| desktop::setup(app.handle()))
        .on_window_event(desktop::window_event)
        .invoke_handler(tauri::generate_handler![
            desktop::bootstrap,
            desktop::translations,
            desktop::update_settings,
            desktop::pick_files,
            desktop::collect_files,
            desktop::summarize_files,
            desktop::inspect_file,
            desktop::estimate,
            desktop::start_batch,
            desktop::control_batch,
            desktop::window_action,
            desktop::export_report,
            desktop::open_folder,
            desktop::resave_outputs,
            desktop::copy_report,
            desktop::copy_text,
            desktop::paste_files,
            desktop::diagnostics,
            desktop::read_logs,
            desktop::exchange_presets
        ])
        .run(tauri::generate_context!())?;
    Ok(())
}
