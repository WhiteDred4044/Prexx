use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    Compress,
    Convert,
    CompressConvert,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ModeState {
    pub convert_only: bool,
    pub also_convert: bool,
}
impl ModeState {
    pub fn mode(&self) -> Mode {
        if self.convert_only {
            Mode::Convert
        } else if self.also_convert {
            Mode::CompressConvert
        } else {
            Mode::Compress
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    #[default]
    Quality,
    Cap,
    Delta,
    Percent,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SizeUnit {
    KiB,
    #[default]
    MiB,
    GiB,
}
impl SizeUnit {
    fn bytes(self) -> f64 {
        match self {
            Self::KiB => 1024.0,
            Self::MiB => 1_048_576.0,
            Self::GiB => 1_073_741_824.0,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Options {
    pub target: Target,
    pub amount: f64,
    pub margin: f64,
    pub format: String,
    pub quality: u8,
    pub max_width: u32,
    pub keep_metadata: bool,
    pub fps: f64,
    pub mute: bool,
    pub trim_start: f64,
    pub trim_end: f64,
    pub cleanup_json: bool,
    #[serde(default)]
    pub package_text: bool,
    #[serde(default)]
    pub unit: SizeUnit,
    #[serde(default = "default_audio_bitrate")]
    pub audio_bitrate: u32,
    #[serde(default)]
    pub audio_channels: u8,
    #[serde(default)]
    pub audio_copy: bool,
    #[serde(default)]
    pub strip_rust_comments: bool,
    #[serde(default)]
    pub image_width: Option<u32>,
    #[serde(default)]
    pub image_height: Option<u32>,
    #[serde(default = "default_true")]
    pub lock_aspect: bool,
}
fn default_true() -> bool {
    true
}
fn default_audio_bitrate() -> u32 {
    128
}
impl Default for Options {
    fn default() -> Self {
        Self {
            target: Target::Quality,
            amount: 10.0,
            margin: 0.95,
            format: String::new(),
            quality: 90,
            max_width: 0,
            keep_metadata: true,
            fps: 0.0,
            mute: false,
            trim_start: 0.0,
            trim_end: 0.0,
            cleanup_json: false,
            package_text: false,
            unit: SizeUnit::MiB,
            audio_bitrate: 128,
            audio_channels: 0,
            audio_copy: false,
            strip_rust_comments: false,
            image_width: None,
            image_height: None,
            lock_aspect: true,
        }
    }
}
pub fn target_bytes(original: u64, options: &Options) -> Result<Option<u64>, &'static str> {
    if !options.amount.is_finite()
        || !options.margin.is_finite()
        || options.amount < 0.0
        || !(0.0 < options.margin && options.margin <= 1.0)
    {
        return Err("E_TARGET");
    }
    let value = match options.target {
        Target::Quality => return Ok(None),
        Target::Cap => options.amount * options.unit.bytes() * options.margin,
        Target::Delta => original as f64 - options.amount * options.unit.bytes(),
        Target::Percent if options.amount <= 100.0 => {
            original as f64 * (1.0 - options.amount / 100.0)
        }
        Target::Percent => return Err("E_TARGET"),
    };
    if value < 1.0 || value > u64::MAX as f64 {
        return Err("E_TARGET");
    }
    Ok(Some(value as u64))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Image,
    Video,
    Json,
    Text,
    Other,
}
pub fn kind(path: &Path) -> Kind {
    match extension(path).as_str() {
        "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" | "tiff" | "tif" => Kind::Image,
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "m4v" => Kind::Video,
        "json" => Kind::Json,
        "txt" | "js" | "ts" | "jsx" | "tsx" | "css" | "html" | "c" | "cpp" | "h" | "hpp" | "py"
        | "lua" | "rs" | "go" | "java" | "cs" | "sh" | "md" => Kind::Text,
        _ => Kind::Other,
    }
}
pub fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}
pub fn compatible(path: &Path, format: &str) -> Result<(), &'static str> {
    if format.is_empty() || format.eq_ignore_ascii_case(&extension(path)) {
        return Ok(());
    }
    let valid = match kind(path) {
        Kind::Image => matches!(format, "jpg" | "jpeg" | "png" | "webp" | "bmp" | "tiff"),
        Kind::Video => matches!(format, "mp4" | "mkv" | "webm" | "mov"),
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err("E_FORMAT")
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Background {
    #[default]
    Visible,
    Tray,
    Quit,
}
pub fn background_transition(tray_enabled: bool, quit: bool) -> Background {
    if quit {
        Background::Quit
    } else if tray_enabled {
        Background::Tray
    } else {
        Background::Quit
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Conflict {
    #[default]
    Suffix,
    Overwrite,
    Skip,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub language: String,
    pub theme: String,
    pub compact: bool,
    pub tray: bool,
    pub workers: usize,
    pub output: PathBuf,
    pub conflict: Conflict,
    pub ffmpeg: PathBuf,
    pub compress_key: String,
    pub convert_key: String,
    pub mode: ModeState,
    pub filter: String,
    pub presets: Vec<(String, Options)>,
    pub overrides: std::collections::BTreeMap<PathBuf, Options>,
    pub window_size: [f32; 2],
    pub window_position: Option<[f32; 2]>,
    pub start_with_os: bool,
    pub minimize_to_tray: bool,
    pub memory_budget_mib: usize,
    pub default_options: Options,
    pub preserve_tree: bool,
    pub accent: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            language: String::new(),
            theme: "Dark".into(),
            compact: false,
            tray: false,
            workers: 1,
            output: PathBuf::new(),
            conflict: Conflict::Suffix,
            ffmpeg: PathBuf::new(),
            compress_key: "LShift+Alt+C".into(),
            convert_key: "LShift+Alt+V".into(),
            mode: ModeState::default(),
            filter: String::new(),
            presets: Vec::new(),
            overrides: Default::default(),
            window_size: [1100.0, 720.0],
            window_position: None,
            start_with_os: false,
            minimize_to_tray: false,
            memory_budget_mib: 1024,
            default_options: Options::default(),
            preserve_tree: true,
            accent: "Blue".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn routing() {
        let mut state = ModeState::default();
        assert_eq!(state.mode(), Mode::Compress);
        state.also_convert = true;
        assert_eq!(state.mode(), Mode::CompressConvert);
        state.convert_only = true;
        assert_eq!(state.mode(), Mode::Convert);
    }
    #[test]
    fn targets() {
        let mut o = Options {
            target: Target::Percent,
            amount: 25.0,
            ..Options::default()
        };
        assert_eq!(target_bytes(1000, &o), Ok(Some(750)));
        o.target = Target::Delta;
        o.amount = 0.0001;
        assert_eq!(target_bytes(1000, &o), Ok(Some(895)));
        o.target = Target::Cap;
        o.amount = 1.0;
        o.margin = 1.0;
        assert_eq!(target_bytes(1000, &o), Ok(Some(1_048_576)));
        o.amount = f64::NAN;
        assert!(target_bytes(1000, &o).is_err());
    }
    #[test]
    fn guardrails() {
        assert!(compatible(Path::new("a.mp4"), "exe").is_err());
        assert!(compatible(Path::new("a.txt"), "png").is_err());
        assert!(compatible(Path::new("a.jpg"), "png").is_ok());
    }
    #[test]
    fn background() {
        assert_eq!(background_transition(true, false), Background::Tray);
        assert_eq!(background_transition(false, false), Background::Quit);
        assert_eq!(background_transition(true, true), Background::Quit);
    }
}
