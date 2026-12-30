#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod desktop;
use desktop::{Action, Desktop};
use eframe::egui::{self, Color32, RichText, Vec2, ViewportCommand};
use prexx::{
    engine,
    i18n::Translator,
    integration,
    model::{self, Conflict, Kind, Mode, Options, Settings, SizeUnit, Target},
    queue::{self, Event},
    storage::{self, ReportRow},
};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::Receiver,
    time::Instant,
};

struct Entry {
    path: PathBuf,
    relative_dir: PathBuf,
    status: String,
    report: Option<ReportRow>,
    progress: f64,
    rate: f64,
}
#[derive(PartialEq)]
enum Panel {
    None,
    Options,
    Settings,
    Diagnostics,
    Logs,
}
struct App {
    settings: Settings,
    tr: Translator,
    desktop: Desktop,
    entries: Vec<Entry>,
    selected: Option<usize>,
    panel: Panel,
    options: Options,
    file_options: bool,
    dry_run: bool,
    running: Option<(queue::Control, Receiver<Event>, Vec<usize>, Instant)>,
    paused: bool,
    hidden: bool,
    quit: bool,
    message: String,
    preview: Option<egui::TextureHandle>,
    metadata: String,
    diagnostics: String,
    diagnostics_redacted: String,
    redact: bool,
    log_text: String,
    log_filter: String,
    log_level: String,
    preset_name: String,
    options_backup: Option<Options>,
    startup_enabled: bool,
    comparison: Option<egui::TextureHandle>,
    registered_keys: (String, String),
}
impl App {
    fn new(
        cc: &eframe::CreationContext<'_>,
        mut settings: Settings,
        paths: Vec<PathBuf>,
        hidden: bool,
    ) -> Self {
        let tr = Translator::new(&settings.language);
        let mut desktop = Desktop::new(&cc.egui_ctx);
        let mut message = desktop
            .keys(&settings.compress_key, &settings.convert_key)
            .err()
            .unwrap_or_default();
        let mut hidden = hidden;
        if let Err(e) = desktop.tray(settings.tray, tr.t("show"), tr.t("quit")) {
            message = e;
            settings.tray = false;
            hidden = false;
            cc.egui_ctx
                .send_viewport_cmd(ViewportCommand::Visible(true));
        }
        let options = settings.default_options.clone();
        let startup_enabled = settings.start_with_os;
        let registered_keys = (settings.compress_key.clone(), settings.convert_key.clone());
        let mut app = Self {
            settings,
            tr,
            desktop,
            entries: Vec::new(),
            selected: None,
            panel: Panel::None,
            options,
            file_options: false,
            dry_run: false,
            running: None,
            paused: false,
            hidden,
            quit: false,
            message,
            preview: None,
            metadata: String::new(),
            diagnostics: String::new(),
            diagnostics_redacted: String::new(),
            redact: true,
            log_text: String::new(),
            log_filter: String::new(),
            log_level: "ALL".into(),
            preset_name: String::new(),
            options_backup: None,
            startup_enabled,
            comparison: None,
            registered_keys,
        };
        for path in paths {
            app.add(&path);
        }
        app
    }
    fn add(&mut self, path: &Path) {
        if self.running.is_some() {
            return;
        }
        let mut files = Vec::new();
        if let Err(e) = queue::collect(path, &mut files) {
            self.message = e.to_string();
        }
        let root = if path.is_dir() { path.parent() } else { None };
        for path in files {
            let relative_dir = root
                .and_then(|r| path.parent().and_then(|p| p.strip_prefix(r).ok()))
                .unwrap_or(Path::new(""))
                .to_owned();
            if !self.entries.iter().any(|e| e.path == path) {
                self.entries.push(Entry {
                    path,
                    relative_dir,
                    status: "queued".into(),
                    report: None,
                    progress: 0.0,
                    rate: 0.0,
                });
            }
        }
    }
    fn select(&mut self, index: usize, ctx: &egui::Context) {
        self.selected = Some(index);
        self.preview = None;
        self.comparison = None;
        self.metadata.clear();
        let Some(entry) = self.entries.get(index) else {
            return;
        };
        match model::kind(&entry.path) {
            Kind::Image => match image::open(&entry.path) {
                Ok(img) => {
                    self.metadata =
                        format!("{} × {} px · {:?}", img.width(), img.height(), img.color());
                    let thumb = img.thumbnail(320, 220).to_rgba8();
                    let size = [thumb.width() as usize, thumb.height() as usize];
                    let color = egui::ColorImage::from_rgba_unmultiplied(size, thumb.as_raw());
                    self.preview =
                        Some(ctx.load_texture("inspector", color, egui::TextureOptions::LINEAR));
                }
                Err(e) => self.metadata = e.to_string(),
            },
            Kind::Video => match engine::probe(&entry.path, &self.settings) {
                Ok(info) => self.metadata = serde_json::to_string_pretty(&info).unwrap_or_default(),
                Err(e) => self.metadata = e.to_string(),
            },
            Kind::Json | Kind::Text => match std::fs::read_to_string(&entry.path) {
                Ok(s) => self.metadata = format!("UTF-8 · {} lines", s.lines().count()),
                Err(e) => self.metadata = e.to_string(),
            },
            _ => {}
        }
    }
    fn options_panel(&mut self, convert: bool) {
        self.settings.mode.convert_only = convert;
        if convert {
            self.settings.mode.also_convert = false;
        }
        self.file_options = false;
        self.panel = Panel::Options;
    }
    fn start(&mut self) {
        if self.running.is_some() {
            return;
        }
        let mut jobs = Vec::new();
        let mut indexes = Vec::new();
        for (i, entry) in self.entries.iter_mut().enumerate() {
            if entry.status != "queued" && entry.status != "failed" && entry.status != "blocked" {
                continue;
            }
            let options = self
                .settings
                .overrides
                .get(&entry.path)
                .cloned()
                .unwrap_or_else(|| self.options.clone());
            jobs.push(queue::Job {
                path: entry.path.clone(),
                options,
                relative_dir: entry.relative_dir.clone(),
            });
            indexes.push(i);
            entry.status = "queued".into();
            entry.report = None;
            entry.progress = 0.0;
            entry.rate = 0.0;
        }
        if jobs.is_empty() {
            return;
        }
        let (control, rx) = queue::start(
            jobs,
            self.settings.mode.mode(),
            self.settings.clone(),
            self.dry_run,
        );
        self.running = Some((control, rx, indexes, Instant::now()));
        self.paused = false;
        self.panel = Panel::None;
    }
    fn events(&mut self, ctx: &egui::Context) {
        while let Ok(action) = self.desktop.events.try_recv() {
            match action {
                Action::Quit => {
                    self.quit = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                Action::Show => {
                    self.hidden = false;
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                    if let Some(i) = self.selected {
                        self.select(i, ctx);
                    }
                }
                Action::Compress | Action::Convert => {
                    let convert = matches!(action, Action::Convert);
                    for p in integration::selected_files() {
                        self.add(&p);
                    }
                    self.hidden = false;
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                    self.options_panel(convert);
                }
            }
        }
        let mut finished = false;
        if let Some((_, rx, indexes, _)) = &self.running {
            while let Ok(event) = rx.try_recv() {
                match event {
                    Event::Started(i) => {
                        if let Some(e) = indexes.get(i).and_then(|n| self.entries.get_mut(*n)) {
                            e.status = "running".into();
                        }
                    }
                    Event::Progress(i, fraction, rate) => {
                        if let Some(e) = indexes.get(i).and_then(|n| self.entries.get_mut(*n)) {
                            e.progress = fraction;
                            e.rate = rate;
                        }
                    }
                    Event::Finished(i, row) => {
                        if let Some(e) = indexes.get(i).and_then(|n| self.entries.get_mut(*n)) {
                            e.status = row.status.to_ascii_lowercase();
                            e.report = Some(row);
                        }
                    }
                    Event::Failed(i, error) => {
                        if let Some(e) = indexes.get(i).and_then(|n| self.entries.get_mut(*n)) {
                            e.status =
                                if error.starts_with("E_TOOL") || error.starts_with("E_FORMAT") {
                                    "blocked"
                                } else {
                                    "failed"
                                }
                                .into();
                            self.message = error;
                        }
                    }
                    Event::Complete => finished = true,
                }
            }
        }
        if finished {
            self.running = None;
            self.paused = false;
            for entry in &mut self.entries {
                if entry.status == "running" {
                    entry.status = "failed".into();
                }
            }
        }
    }
    fn persist(&mut self) {
        if let Err(e) = storage::save_settings(&self.settings) {
            self.message = e.to_string();
        }
    }
    fn reports(&self) -> Vec<ReportRow> {
        self.entries
            .iter()
            .filter_map(|e| e.report.clone())
            .collect()
    }
    fn export(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("JSON", &["json"])
            .add_filter("CSV", &["csv"])
            .add_filter("Markdown", &["md"])
            .save_file()
        {
            let ext = model::extension(&path);
            match storage::report(&self.reports(), &ext)
                .and_then(|b| storage::atomic_write(&path, &b, true))
            {
                Ok(()) => {}
                Err(e) => self.message = e.to_string(),
            }
        }
    }
    fn diagnostics(&mut self) {
        let mut private_paths = Vec::new();
        let mut lines = vec![format!(
            "CPU cores: {}",
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1)
        )];
        for name in ["ffmpeg", "ffprobe"] {
            let override_path = if name == "ffmpeg" {
                self.settings.ffmpeg.clone()
            } else {
                PathBuf::new()
            };
            if let Some(path) = engine::find_tool(name, &override_path) {
                private_paths.push(path.to_string_lossy().into_owned());
                let version = std::process::Command::new(&path)
                    .arg("-version")
                    .output()
                    .ok()
                    .map(|o| {
                        String::from_utf8_lossy(&o.stdout)
                            .lines()
                            .next()
                            .unwrap_or_default()
                            .to_owned()
                    })
                    .unwrap_or_default();
                lines.push(format!("{} · {}\n{}", name, path.display(), version));
            } else {
                lines.push(format!("{name}: {}", self.tr.t("missing")));
            }
        }
        for path in self
            .entries
            .first()
            .and_then(|e| e.path.parent())
            .into_iter()
            .chain(
                std::iter::once(self.settings.output.as_path())
                    .filter(|p| !p.as_os_str().is_empty()),
            )
        {
            private_paths.push(path.to_string_lossy().into_owned());
            let mut existing = path;
            while !existing.exists() {
                let Some(parent) = existing.parent() else {
                    break;
                };
                existing = parent;
            }
            match fs2::available_space(existing) {
                Ok(bytes) => lines.push(format!("{} · {} free", path.display(), size(bytes))),
                Err(e) => lines.push(e.to_string()),
            }
        }
        self.diagnostics = lines.join("\n\n");
        self.diagnostics_redacted = self.diagnostics.clone();
        for path in private_paths {
            if !path.is_empty() {
                self.diagnostics_redacted = self.diagnostics_redacted.replace(&path, "[redacted]");
            }
        }
        self.panel = Panel::Diagnostics;
    }
    fn load_logs(&mut self) {
        self.log_text =
            std::fs::read_to_string(storage::data_dir().join("logs/prexx.log")).unwrap_or_default();
    }
    fn apply_settings(&mut self) -> bool {
        match self
            .desktop
            .keys(&self.settings.compress_key, &self.settings.convert_key)
        {
            Ok(()) => {}
            Err(e) => {
                self.message = e;
                return false;
            }
        }
        self.registered_keys = (
            self.settings.compress_key.clone(),
            self.settings.convert_key.clone(),
        );
        self.tr = Translator::new(&self.settings.language);
        #[cfg(windows)]
        if self.settings.start_with_os != self.startup_enabled {
            match desktop::startup(self.settings.start_with_os) {
                Ok(()) => self.startup_enabled = self.settings.start_with_os,
                Err(e) => {
                    self.message = e;
                    self.settings.start_with_os = self.startup_enabled;
                }
            }
        }
        if let Err(e) = self
            .desktop
            .tray(self.settings.tray, self.tr.t("show"), self.tr.t("quit"))
        {
            self.message = e;
            self.settings.tray = false;
        }
        self.persist();
        true
    }
    fn end_file_options(&mut self) {
        if let Some(options) = self.options_backup.take() {
            self.options = options;
        }
        self.file_options = false;
    }
}
fn status_color(status: &str) -> Color32 {
    match status {
        "done" => Color32::from_rgb(44, 153, 110),
        "failed" | "blocked" => Color32::from_rgb(206, 75, 75),
        "warning" => Color32::from_rgb(207, 142, 41),
        "running" => Color32::from_rgb(75, 125, 225),
        _ => Color32::from_gray(120),
    }
}
fn size(n: u64) -> String {
    if n >= 1_073_741_824 {
        format!("{:.2} GiB", n as f64 / 1_073_741_824.0)
    } else if n >= 1_048_576 {
        format!("{:.2} MiB", n as f64 / 1_048_576.0)
    } else {
        format!("{:.1} KiB", n as f64 / 1024.0)
    }
}
fn accent_color(name: &str) -> Color32 {
    match name {
        "Teal" => Color32::from_rgb(25, 132, 133),
        "Violet" => Color32::from_rgb(117, 83, 190),
        "Orange" => Color32::from_rgb(177, 91, 29),
        _ => Color32::from_rgb(52, 99, 195),
    }
}
fn theme(ctx: &egui::Context, name: &str, compact: bool, accent_name: &str) {
    let name = if name == "System" {
        if ctx.system_theme() == Some(egui::Theme::Light) {
            "Light"
        } else {
            "Dark"
        }
    } else {
        name
    };
    let mut visuals = if name == "Light" {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    let accent = match name {
        "Nord / Slate" => Color32::from_rgb(94, 129, 172),
        "Terminal / Amber" => Color32::from_rgb(205, 145, 45),
        "High Contrast" => Color32::from_rgb(255, 205, 0),
        _ => accent_color(accent_name),
    };
    if name == "Dark" {
        visuals.panel_fill = Color32::from_rgb(27, 32, 42);
        visuals.window_fill = Color32::from_rgb(35, 41, 53);
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(47, 55, 70);
        visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(47, 55, 70);
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(64, 77, 99);
        visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(64, 77, 99);
    }
    for widget in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = egui::CornerRadius::same(6);
    }
    visuals.window_corner_radius = egui::CornerRadius::same(10);
    visuals.selection.bg_fill = accent;
    visuals.widgets.active.bg_fill = accent;
    visuals.widgets.hovered.bg_stroke.color = accent;
    if name == "High Contrast" {
        visuals.panel_fill = Color32::BLACK;
        visuals.override_text_color = Some(Color32::WHITE);
    }
    if name == "Nord / Slate" {
        visuals.panel_fill = Color32::from_rgb(43, 51, 65);
    }
    if name == "Terminal / Amber" {
        visuals.panel_fill = Color32::from_rgb(23, 20, 13);
    }
    ctx.set_visuals(visuals);
    ctx.style_mut(|s| {
        s.override_text_style = Some(egui::TextStyle::Body);
        s.text_styles
            .insert(egui::TextStyle::Body, egui::FontId::proportional(15.0));
        s.text_styles
            .insert(egui::TextStyle::Button, egui::FontId::proportional(15.0));
        s.spacing.button_padding = Vec2::new(13.0, 7.0);
        s.spacing.interact_size = Vec2::new(40.0, 30.0);
        s.spacing.item_spacing = if compact {
            Vec2::new(6.0, 4.0)
        } else {
            Vec2::new(10.0, 9.0)
        };
    });
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.events(ctx);
        if self.settings.tray
            && self.settings.minimize_to_tray
            && !self.hidden
            && ctx.input(|i| i.viewport().minimized == Some(true))
        {
            self.hidden = true;
            self.preview = None;
            self.comparison = None;
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            self.persist();
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.settings.tray && !self.quit {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.hidden = true;
                self.preview = None;
                self.comparison = None;
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                self.persist();
            } else if let Some((control, _, _, _)) = &self.running {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.quit = true;
                control.cancel();
                self.hidden = false;
                ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            } else {
                self.persist();
            }
        }
        if self.quit && self.running.is_none() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if self.running.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if self.hidden {
            return;
        }
        theme(
            ctx,
            &self.settings.theme,
            self.settings.compact,
            &self.settings.accent,
        );
        if let Some(rect) = ctx.input(|i| i.viewport().inner_rect) {
            self.settings.window_size = [rect.width(), rect.height()];
        }
        if let Some(rect) = ctx.input(|i| i.viewport().outer_rect) {
            self.settings.window_position = Some([rect.min.x, rect.min.y]);
        }
        let dropped = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect::<Vec<_>>()
        });
        for path in dropped {
            self.add(&path);
        }
        let tr = self.tr.clone();
        let t = |s| tr.t(s);
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("P")
                        .strong()
                        .size(22.0)
                        .color(Color32::from_rgb(100, 150, 255)),
                );
                ui.heading(RichText::new("Prexx").size(23.0).strong());
                ui.weak(" /  LOCAL");
            });
            ui.add_space(8.0);
            self.toolbar(ui);
            ui.add_space(8.0);
        });
        egui::TopBottomPanel::bottom("footer").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                let completed = self
                    .entries
                    .iter()
                    .filter(|e| !matches!(e.status.as_str(), "queued" | "running"))
                    .count();
                let total = self.entries.len();
                let partial: f64 = self
                    .entries
                    .iter()
                    .filter(|e| e.status == "running")
                    .map(|e| e.progress)
                    .sum();
                let fraction = if total == 0 {
                    0.0
                } else {
                    ((completed as f64 + partial) / total as f64) as f32
                };
                ui.add(
                    egui::ProgressBar::new(fraction)
                        .desired_width(160.0)
                        .show_percentage(),
                );
                ui.label(format!("{completed} / {total}"));
                if let Some((control, _, _, start)) = &self.running {
                    ui.label(format!(
                        "{} {:.1}s",
                        t("elapsed"),
                        start.elapsed().as_secs_f64()
                    ));
                    let rate: f64 = self
                        .entries
                        .iter()
                        .filter(|e| e.status == "running")
                        .map(|e| e.rate)
                        .sum();
                    if rate > 0.0 {
                        ui.label(format!("{rate:.1} MiB/s"));
                    }
                    if fraction > 0.0 {
                        let eta = start.elapsed().as_secs_f64() * (1.0 - fraction as f64)
                            / fraction as f64;
                        ui.label(format!("{} {:.0}s", t("eta"), eta));
                    }
                    if ui
                        .button(if self.paused { t("resume") } else { t("pause") })
                        .clicked()
                    {
                        self.paused = !self.paused;
                        if self.paused {
                            control.pause();
                        } else {
                            control.resume();
                        }
                    }
                    if ui.button(t("cancel")).clicked() {
                        control.cancel();
                    }
                    ui.spinner();
                } else {
                    if ui.button(t("retry")).clicked() {
                        for e in &mut self.entries {
                            if matches!(e.status.as_str(), "failed" | "blocked") {
                                e.status = "queued".into();
                            }
                        }
                    }
                    if ui.button(t("clear")).clicked() {
                        self.entries.clear();
                        self.selected = None;
                        self.preview = None;
                    }
                }
                if ui.button(t("report")).clicked() {
                    self.export();
                }
                if ui.button(t("copy_report")).clicked() {
                    match storage::report(&self.reports(), "md") {
                        Ok(bytes) => ctx.copy_text(String::from_utf8_lossy(&bytes).into_owned()),
                        Err(e) => self.message = e.to_string(),
                    }
                }
                if ui.button(t("open_output")).clicked() {
                    let path = if !self.settings.output.as_os_str().is_empty() {
                        Some(self.settings.output.clone())
                    } else {
                        self.entries
                            .first()
                            .and_then(|e| e.path.parent())
                            .map(Path::to_owned)
                    };
                    if let Some(p) = path {
                        if let Err(e) = integration::open_folder(&p) {
                            self.message = e.to_string();
                        }
                    }
                }
            });
            if !self.message.is_empty() {
                ui.horizontal(|ui| {
                    let code = self.message.split(':').next().unwrap_or_default();
                    if code.starts_with("E_") {
                        ui.colored_label(Color32::from_rgb(215, 100, 75), tr.t(code));
                    }
                    ui.label(&self.message);
                    if ui.small_button("×").clicked() {
                        self.message.clear();
                    }
                });
            }
        });
        egui::SidePanel::right("inspector")
            .default_width(290.0)
            .min_width(190.0)
            .resizable(true)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.inspector(ui));
            });
        egui::CentralPanel::default().show(ctx, |ui| self.queue_ui(ui, ctx));
        match self.panel {
            Panel::Options => self.options_ui(ctx),
            Panel::Settings => self.settings_ui(ctx),
            Panel::Diagnostics | Panel::Logs => {
                let logs = self.panel == Panel::Logs;
                let mut open = true;
                egui::Window::new(if logs { t("logs") } else { t("diagnostics") })
                    .open(&mut open)
                    .default_width(560.0)
                    .show(ctx, |ui| {
                        if logs {
                            ui.text_edit_singleline(&mut self.log_filter)
                                .on_hover_text(t("filter_logs"));
                            egui::ComboBox::from_id_salt("log_level")
                                .selected_text(&self.log_level)
                                .show_ui(ui, |ui| {
                                    for level in ["ALL", "DEBUG", "INFO", "WARN", "ERROR"] {
                                        ui.selectable_value(
                                            &mut self.log_level,
                                            level.into(),
                                            level,
                                        );
                                    }
                                });
                            if ui.button(t("refresh")).clicked() {
                                self.load_logs();
                            }
                        } else {
                            ui.checkbox(&mut self.redact, t("redact"));
                            if ui.button(t("export")).clicked() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("Text", &["txt"])
                                    .save_file()
                                {
                                    let text = if self.redact {
                                        &self.diagnostics_redacted
                                    } else {
                                        &self.diagnostics
                                    };
                                    if let Err(e) =
                                        storage::atomic_write(&path, text.as_bytes(), true)
                                    {
                                        self.message = e.to_string();
                                    }
                                }
                            }
                        }
                        let content = if logs {
                            self.log_text
                                .lines()
                                .filter(|l| {
                                    l.to_lowercase().contains(&self.log_filter.to_lowercase())
                                })
                                .filter(|l| {
                                    self.log_level == "ALL"
                                        || l.contains(&format!("[{}]", self.log_level))
                                })
                                .collect::<Vec<_>>()
                                .join("\n")
                        } else {
                            self.diagnostics.clone()
                        };
                        egui::ScrollArea::vertical()
                            .max_height(380.0)
                            .show(ui, |ui| {
                                ui.monospace(content);
                            });
                    });
                if !open {
                    self.panel = Panel::None;
                }
            }
            Panel::None => {}
        }
        if self.running.is_none()
            && !self.entries.is_empty()
            && self.entries.iter().all(|e| e.status != "queued")
        {
            egui::Window::new(t("summary"))
                .collapsible(true)
                .default_open(false)
                .show(ctx, |ui| {
                    let rows = self.reports();
                    let before: u64 = rows.iter().map(|r| r.before).sum();
                    let after: u64 = rows.iter().map(|r| r.after).sum();
                    ui.label(format!(
                        "{} {} ({:.1}%)",
                        t("saved"),
                        size(before.saturating_sub(after)),
                        if before == 0 {
                            0.0
                        } else {
                            100.0 * before.saturating_sub(after) as f64 / before as f64
                        }
                    ));
                    for status in ["done", "warning", "failed", "blocked", "skipped"] {
                        ui.label(format!(
                            "{} · {}",
                            t(status),
                            self.entries.iter().filter(|e| e.status == status).count()
                        ));
                    }
                });
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("Prexx [FILE_OR_FOLDER ...]\nPrexx --run [--convert FORMAT] [--output DIR] [--dry-run] FILE_OR_FOLDER ...");
        return Ok(());
    }
    let settings = storage::load_settings().unwrap_or_else(|e| {
        let _ = storage::log("WARN", &e.to_string());
        Settings::default()
    });
    if args.iter().any(|a| a == "--run") {
        let mut settings = settings;
        let mut options = Options::default();
        let mut files = Vec::new();
        let mut convert = false;
        let mut dry = false;
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            match arg.as_str() {
                "--run" => {}
                "--dry-run" => dry = true,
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
                Event::Started(_) => {}
                Event::Progress(_, _, _) => {}
                Event::Finished(_, row) => println!("{}", serde_json::to_string(&row)?),
                Event::Failed(_, e) => {
                    eprintln!("{e}");
                    failed = true;
                }
                Event::Complete => break,
            }
        }
        if failed {
            return Err("One or more files failed".into());
        }
        return Ok(());
    }
    let hidden = args.iter().any(|a| a == "--background") && settings.tray;
    let paths = args
        .into_iter()
        .filter(|a| a != "--background")
        .map(PathBuf::from)
        .collect();
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size(settings.window_size)
        .with_min_inner_size([640.0, 420.0])
        .with_visible(!hidden);
    let viewport = if let Some([x, y]) = settings.window_position {
        viewport.with_position([x, y])
    } else {
        viewport
    };
    let native = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "Prexx",
        native,
        Box::new(move |cc| Ok(Box::new(App::new(cc, settings, paths, hidden)))),
    )
    .map_err(|e| e.to_string().into())
}
impl App {
    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr.clone();
        let t = |s| tr.t(s);
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("add_files")).clicked() {
                if let Some(paths) = rfd::FileDialog::new().pick_files() {
                    for p in paths {
                        self.add(&p);
                    }
                }
            }
            if ui.button(t("add_folder")).clicked() {
                if let Some(p) = rfd::FileDialog::new().pick_folder() {
                    self.add(&p);
                }
            }
            if ui.button(t("paste")).clicked() {
                let paths = integration::clipboard_files();
                if paths.is_empty() {
                    self.message = t("selection_note").into();
                }
                for p in paths {
                    self.add(&p);
                }
            }
            ui.separator();
            if ui
                .add_enabled(
                    self.running.is_none(),
                    egui::Button::new(RichText::new(t("compress")).strong())
                        .fill(accent_color(&self.settings.accent))
                        .min_size(Vec2::new(105.0, 30.0)),
                )
                .clicked()
            {
                self.options_panel(false);
            }
            if ui
                .add_enabled(self.running.is_none(), egui::Button::new(t("convert")))
                .clicked()
            {
                self.options_panel(true);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(t("settings")).clicked() {
                    self.panel = Panel::Settings;
                }
            });
        });
    }
    fn queue_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tr = self.tr.clone();
        let t = |s| tr.t(s);
        ui.horizontal(|ui| {
            ui.heading(t("queue"));
            ui.label(format!("{}", self.entries.len()));
            ui.text_edit_singleline(&mut self.settings.filter)
                .on_hover_text(t("search"));
        });
        let height = if self.entries.is_empty() { 160.0 } else { 60.0 };
        let (rect, response) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), height),
            egui::Sense::hover(),
        );
        let accent = accent_color(&self.settings.accent);
        let fill = ui.visuals().widgets.inactive.weak_bg_fill;
        ui.painter().rect(
            rect,
            12.0,
            fill,
            egui::Stroke::new(1.0_f32, accent),
            egui::StrokeKind::Inside,
        );
        let center = rect.center();
        if self.entries.is_empty() {
            ui.painter().text(
                center - Vec2::new(0.0, 23.0),
                egui::Align2::CENTER_CENTER,
                "↓",
                egui::FontId::proportional(32.0),
                accent,
            );
        }
        ui.painter().text(
            center + Vec2::new(0.0, if self.entries.is_empty() { 22.0 } else { 0.0 }),
            egui::Align2::CENTER_CENTER,
            t("drop"),
            egui::FontId::proportional(16.0),
            ui.visuals().text_color(),
        );
        response.on_hover_text(t("drop"));
        let mut selected = None;
        let mut remove = None;
        egui::ScrollArea::vertical()
            .id_salt("queue")
            .max_height(ui.available_height().max(120.0))
            .show(ui, |ui| {
                for (i, entry) in self.entries.iter().enumerate() {
                    let name = entry.path.file_name().unwrap_or_default().to_string_lossy();
                    if !name
                        .to_lowercase()
                        .contains(&self.settings.filter.to_lowercase())
                    {
                        continue;
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(self.selected == Some(i), name.as_ref())
                            .on_hover_text(entry.path.display().to_string())
                            .clicked()
                        {
                            selected = Some(i);
                        }
                        ui.colored_label(status_color(&entry.status), t(&entry.status));
                        if entry.status == "running" {
                            ui.add(
                                egui::ProgressBar::new(entry.progress as f32).desired_width(70.0),
                            );
                        }
                        if let Ok(m) = std::fs::metadata(&entry.path) {
                            ui.weak(size(m.len()));
                        }
                        if ui
                            .add_enabled(self.running.is_none(), egui::Button::new("×").small())
                            .on_hover_text(t("remove"))
                            .clicked()
                        {
                            remove = Some(i);
                        }
                    });
                }
            });
        if let Some(i) = selected {
            self.select(i, ctx);
        }
        if let Some(i) = remove {
            self.entries.remove(i);
            self.selected = None;
            self.preview = None;
        }
    }
    fn inspector(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr.clone();
        let t = |s| tr.t(s);
        ui.heading(t("details"));
        ui.separator();
        let Some(entry) = self.selected.and_then(|i| self.entries.get(i)) else {
            ui.weak(t("no_selection"));
            return;
        };
        ui.label(entry.path.display().to_string());
        let width = if self.comparison.is_some() {
            (ui.available_width() - 12.0) / 2.0
        } else {
            ui.available_width()
        };
        ui.horizontal(|ui| {
            for tex in [&self.preview, &self.comparison].into_iter().flatten() {
                let dimensions = tex.size_vec2();
                let scale = (width / dimensions.x).min(1.0);
                ui.image((tex.id(), dimensions * scale));
            }
        });
        ui.label(&self.metadata);
        if let Some(row) = &entry.report {
            ui.label(format!("{} → {}", size(row.before), size(row.after)));
            if !row.message.is_empty() {
                ui.label(&row.message);
            }
            if model::kind(&entry.path) == Kind::Image && ui.button(t("compare")).clicked() {
                if let Some(path) = &row.output {
                    match image::open(path) {
                        Ok(img) => {
                            let thumb = img.thumbnail(320, 220).to_rgba8();
                            let color = egui::ColorImage::from_rgba_unmultiplied(
                                [thumb.width() as usize, thumb.height() as usize],
                                thumb.as_raw(),
                            );
                            self.comparison = Some(ui.ctx().load_texture(
                                "output",
                                color,
                                egui::TextureOptions::LINEAR,
                            ));
                        }
                        Err(e) => self.message = e.to_string(),
                    }
                }
            }
        }
        if ui
            .add_enabled(self.running.is_none(), egui::Button::new(t("override")))
            .clicked()
        {
            self.options_backup = Some(self.options.clone());
            self.options = self
                .settings
                .overrides
                .get(&entry.path)
                .cloned()
                .unwrap_or_else(|| self.options.clone());
            self.file_options = true;
            self.settings.mode.convert_only = false;
            self.panel = Panel::Options;
        }
        if ui.button(t("clear_override")).clicked() {
            self.settings.overrides.remove(&entry.path);
            self.persist();
        }
    }
    fn option_fields(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr.clone();
        let t = |s| tr.t(s);
        let mode = self.settings.mode.mode();
        let kinds = self
            .entries
            .iter()
            .map(|e| model::kind(&e.path))
            .collect::<Vec<_>>();
        let selected_kind = if self.file_options {
            self.selected
                .and_then(|i| self.entries.get(i))
                .map(|e| model::kind(&e.path))
        } else {
            None
        };
        let has = |kind| {
            selected_kind
                .map(|k| k == kind)
                .unwrap_or_else(|| kinds.contains(&kind))
        };
        if mode != Mode::Convert {
            let mut also = self.settings.mode.also_convert;
            if !self.file_options && ui.checkbox(&mut also, t("also_convert")).changed() {
                self.settings.mode.also_convert = also;
            }
            ui.label(t("target"));
            egui::ComboBox::from_id_salt("target")
                .selected_text(t(match self.options.target {
                    Target::Quality => "quality",
                    Target::Cap => "cap",
                    Target::Delta => "delta",
                    Target::Percent => "percent",
                }))
                .show_ui(ui, |ui| {
                    for (value, label) in [
                        (Target::Quality, "quality"),
                        (Target::Cap, "cap"),
                        (Target::Delta, "delta"),
                        (Target::Percent, "percent"),
                    ] {
                        ui.selectable_value(&mut self.options.target, value, t(label));
                    }
                });
            if self.options.target != Target::Quality {
                ui.add(
                    egui::DragValue::new(&mut self.options.amount)
                        .range(0.0..=1_000_000.0)
                        .prefix(" "),
                );
                if self.options.target == Target::Percent {
                    ui.label("%");
                } else {
                    ui.horizontal(|ui| {
                        for unit in [SizeUnit::KiB, SizeUnit::MiB, SizeUnit::GiB] {
                            ui.selectable_value(&mut self.options.unit, unit, format!("{unit:?}"));
                        }
                    });
                }
                if self.options.target == Target::Cap {
                    ui.add(
                        egui::Slider::new(&mut self.options.margin, 0.1..=1.0).text(t("margin")),
                    );
                }
            }
            if has(Kind::Image) || has(Kind::Video) {
                ui.add(
                    egui::Slider::new(&mut self.options.quality, 1..=100).text(t("quality_value")),
                );
                ui.add(
                    egui::DragValue::new(&mut self.options.max_width)
                        .range(0..=16384)
                        .prefix(format!("{} ", t("width"))),
                );
            }
            if has(Kind::Image) || has(Kind::Video) {
                ui.checkbox(&mut self.options.keep_metadata, t("metadata"));
            }
            if has(Kind::Video) {
                ui.add(
                    egui::DragValue::new(&mut self.options.fps)
                        .range(0.0..=240.0)
                        .prefix(format!("{} ", t("fps"))),
                );
                ui.checkbox(&mut self.options.mute, t("mute"));
                ui.add_enabled(
                    !self.options.mute,
                    egui::Checkbox::new(&mut self.options.audio_copy, t("audio_copy")),
                );
                ui.add_enabled(
                    !self.options.mute && !self.options.audio_copy,
                    egui::DragValue::new(&mut self.options.audio_bitrate)
                        .range(16..=512)
                        .prefix(format!("{} ", t("audio_rate"))),
                );
                ui.add_enabled(
                    !self.options.mute && !self.options.audio_copy,
                    egui::DragValue::new(&mut self.options.audio_channels)
                        .range(0..=8)
                        .prefix(format!("{} ", t("channels"))),
                );
                ui.add(
                    egui::DragValue::new(&mut self.options.trim_start)
                        .range(0.0..=86400.0)
                        .prefix(format!("{} ", t("start"))),
                );
                ui.add(
                    egui::DragValue::new(&mut self.options.trim_end)
                        .range(0.0..=86400.0)
                        .prefix(format!("{} ", t("end"))),
                );
            }
            if has(Kind::Json) {
                ui.checkbox(&mut self.options.cleanup_json, t("cleanup"));
            }
            if has(Kind::Json) || has(Kind::Text) {
                ui.checkbox(&mut self.options.package_text, t("package"));
            }
            if self
                .entries
                .iter()
                .any(|e| model::extension(&e.path) == "rs")
            {
                ui.checkbox(&mut self.options.strip_rust_comments, t("rust_comments"))
                    .on_hover_text(t("rust_note"));
            }
        }
        if self.settings.mode.mode() != Mode::Compress {
            ui.label(t("format"));
            let kind = self
                .selected
                .and_then(|i| self.entries.get(i))
                .or_else(|| self.entries.first())
                .map(|e| model::kind(&e.path));
            let formats: &[&str] = match kind {
                Some(Kind::Image) => &["jpg", "png", "webp", "bmp", "tiff"],
                Some(Kind::Video) => &["mp4", "mkv", "webm", "mov"],
                _ => &[],
            };
            egui::ComboBox::from_id_salt("format")
                .selected_text(if self.options.format.is_empty() {
                    t("original")
                } else {
                    &self.options.format
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.options.format, String::new(), t("original"));
                    for f in formats {
                        ui.selectable_value(&mut self.options.format, (*f).into(), *f);
                    }
                });
            ui.colored_label(Color32::from_rgb(200, 145, 55), t("reencode"));
        }
        ui.checkbox(&mut self.dry_run, t("dry_run"))
            .on_hover_text(t("dry_note"));
    }
    fn options_ui(&mut self, ctx: &egui::Context) {
        let tr = self.tr.clone();
        let t = |s| tr.t(s);
        let mut open = true;
        let mut close = false;
        let mut run = false;
        egui::Window::new(t("options"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(430.0)
            .show(ctx, |ui| {
                if let Some(e) = self
                    .selected
                    .and_then(|i| self.entries.get(i))
                    .or_else(|| self.entries.first())
                {
                    let bytes = std::fs::metadata(&e.path).map(|m| m.len()).unwrap_or(0);
                    ui.label(format!("{} · {}", e.path.display(), size(bytes)));
                }
                egui::ScrollArea::vertical()
                    .max_height(430.0)
                    .show(ui, |ui| self.option_fields(ui));
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .button(if self.file_options {
                            t("apply_file")
                        } else {
                            t("run")
                        })
                        .clicked()
                    {
                        run = true;
                    }
                    if ui.button(t("cancel")).clicked() {
                        close = true;
                    }
                });
            });
        if run {
            if self.file_options {
                if let Some(e) = self.selected.and_then(|i| self.entries.get(i)) {
                    self.settings
                        .overrides
                        .insert(e.path.clone(), self.options.clone());
                    self.persist();
                }
                self.panel = Panel::None;
                self.end_file_options();
            } else {
                self.settings.default_options = self.options.clone();
                self.persist();
                self.start();
            }
        } else if close || !open {
            self.panel = Panel::None;
            self.end_file_options();
        }
    }
    fn settings_ui(&mut self, ctx: &egui::Context) {
        let tr = self.tr.clone();
        let t = |s| tr.t(s);
        let mut open = true;
        let mut save = false;
        egui::Window::new(t("settings"))
            .open(&mut open)
            .default_width(460.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(520.0)
                    .show(ui, |ui| {
                        ui.label(t("language"));
                        egui::ComboBox::from_id_salt("language")
                            .selected_text(match self.settings.language.as_str() {
                                "en" => "English",
                                "pl" => "Polski",
                                _ => t("system"),
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.settings.language,
                                    String::new(),
                                    t("system"),
                                );
                                for code in Translator::languages() {
                                    let label = match code {
                                        "en" => "English",
                                        "pl" => "Polski",
                                        _ => code,
                                    };
                                    ui.selectable_value(
                                        &mut self.settings.language,
                                        code.into(),
                                        label,
                                    );
                                }
                            });
                        self.tr = Translator::new(&self.settings.language);
                        ui.label(t("theme"));
                        egui::ComboBox::from_id_salt("theme")
                            .selected_text(&self.settings.theme)
                            .show_ui(ui, |ui| {
                                for (n, key) in [
                                    ("Dark", "dark"),
                                    ("Light", "light"),
                                    ("High Contrast", "contrast"),
                                    ("Nord / Slate", "nord"),
                                    ("Terminal / Amber", "amber"),
                                    ("System", "system"),
                                ] {
                                    ui.selectable_value(&mut self.settings.theme, n.into(), t(key));
                                }
                            });
                        ui.label(t("accent"));
                        ui.horizontal_wrapped(|ui| {
                            for color in ["Blue", "Teal", "Violet", "Orange"] {
                                ui.selectable_value(
                                    &mut self.settings.accent,
                                    color.into(),
                                    RichText::new("●").color(accent_color(color)),
                                )
                                .on_hover_text(color);
                            }
                        });
                        ui.checkbox(&mut self.settings.compact, t("compact"));
                        #[cfg(windows)]
                        {
                            ui.checkbox(&mut self.settings.tray, t("tray"));
                            ui.add_enabled(
                                self.settings.tray,
                                egui::Checkbox::new(
                                    &mut self.settings.minimize_to_tray,
                                    t("minimize"),
                                ),
                            );
                            ui.checkbox(&mut self.settings.start_with_os, t("startup"));
                        }
                        ui.add(
                            egui::Slider::new(&mut self.settings.workers, 1..=16)
                                .text(t("workers")),
                        );
                        ui.add(
                            egui::Slider::new(&mut self.settings.memory_budget_mib, 256..=8192)
                                .text(t("memory")),
                        );
                        ui.label(t("output"));
                        ui.horizontal(|ui| {
                            let mut path = self.settings.output.to_string_lossy().into_owned();
                            if ui.text_edit_singleline(&mut path).changed() {
                                self.settings.output = path.into();
                            }
                            if ui.button(t("browse")).clicked() {
                                if let Some(p) = rfd::FileDialog::new().pick_folder() {
                                    self.settings.output = p;
                                }
                            }
                        });
                        ui.checkbox(&mut self.settings.preserve_tree, t("tree"));
                        ui.label(t("conflict"));
                        egui::ComboBox::from_id_salt("conflict")
                            .selected_text(t(match self.settings.conflict {
                                Conflict::Suffix => "suffix",
                                Conflict::Overwrite => "overwrite",
                                Conflict::Skip => "skip",
                            }))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.settings.conflict,
                                    Conflict::Suffix,
                                    t("suffix"),
                                );
                                ui.selectable_value(
                                    &mut self.settings.conflict,
                                    Conflict::Overwrite,
                                    t("overwrite"),
                                );
                                ui.selectable_value(
                                    &mut self.settings.conflict,
                                    Conflict::Skip,
                                    t("skip"),
                                );
                            });
                        ui.label(t("ffmpeg"));
                        ui.horizontal(|ui| {
                            let mut path = self.settings.ffmpeg.to_string_lossy().into_owned();
                            if ui.text_edit_singleline(&mut path).changed() {
                                self.settings.ffmpeg = path.into();
                            }
                            if ui.button(t("browse")).clicked() {
                                if let Some(p) = rfd::FileDialog::new().pick_file() {
                                    self.settings.ffmpeg = p;
                                }
                            }
                        });
                        ui.label(t("hotkeys"));
                        ui.horizontal(|ui| {
                            ui.label(t("compress"));
                            ui.text_edit_singleline(&mut self.settings.compress_key);
                        });
                        ui.horizontal(|ui| {
                            ui.label(t("convert"));
                            ui.text_edit_singleline(&mut self.settings.convert_key);
                        });
                        ui.weak(t("selection_note"));
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button(t("diagnostics")).clicked() {
                                self.diagnostics();
                            }
                            if ui.button(t("logs")).clicked() {
                                self.load_logs();
                                self.panel = Panel::Logs;
                            }
                        });
                        ui.label(t("preset"));
                        ui.text_edit_singleline(&mut self.preset_name);
                        if ui.button(t("add")).clicked() && !self.preset_name.trim().is_empty() {
                            self.settings
                                .presets
                                .push((self.preset_name.clone(), self.options.clone()));
                            self.preset_name.clear();
                        }
                        let mut load = None;
                        for (i, (name, _)) in self.settings.presets.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(name);
                                if ui.button(t("load")).clicked() {
                                    load = Some(i);
                                }
                            });
                        }
                        if let Some(i) = load {
                            if let Some((_, o)) = self.settings.presets.get(i) {
                                self.options = o.clone();
                            }
                        }
                        ui.horizontal(|ui| {
                            if ui.button(t("export")).clicked() {
                                if let Some(p) = rfd::FileDialog::new()
                                    .add_filter("JSON", &["json"])
                                    .save_file()
                                {
                                    match serde_json::to_vec_pretty(&self.settings.presets) {
                                        Ok(b) => {
                                            if let Err(e) = storage::atomic_write(&p, &b, true) {
                                                self.message = e.to_string();
                                            }
                                        }
                                        Err(e) => self.message = e.to_string(),
                                    }
                                }
                            }
                            if ui.button(t("import")).clicked() {
                                if let Some(p) = rfd::FileDialog::new()
                                    .add_filter("JSON", &["json"])
                                    .pick_file()
                                {
                                    match std::fs::read(p).map_err(|e| e.to_string()).and_then(
                                        |b| {
                                            serde_json::from_slice::<Vec<(String, Options)>>(&b)
                                                .map_err(|e| e.to_string())
                                        },
                                    ) {
                                        Ok(presets) => self.settings.presets.extend(presets),
                                        Err(e) => self.message = e,
                                    }
                                }
                            }
                        });
                    });
                if ui.button(t("save")).clicked() {
                    save = true;
                }
            });
        if save && self.apply_settings() {
            self.panel = Panel::None;
        } else if !open && self.panel == Panel::Settings {
            if !self.apply_settings() {
                self.settings.compress_key = self.registered_keys.0.clone();
                self.settings.convert_key = self.registered_keys.1.clone();
                self.persist();
            }
            self.panel = Panel::None;
        }
    }
}
