use crate::model::{Conflict, Settings};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone)]
pub struct AppError {
    pub code: &'static str,
    pub detail: String,
}
impl AppError {
    pub fn new(code: &'static str, detail: impl ToString) -> Self {
        Self {
            code,
            detail: detail.to_string(),
        }
    }
}
impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.detail)
    }
}
impl std::error::Error for AppError {}
impl From<io::Error> for AppError {
    fn from(e: io::Error) -> Self {
        Self::new("E_IO", e)
    }
}
pub fn data_dir() -> PathBuf {
    if let Some(path) = std::env::var_os("PREXX_DATA_DIR") {
        return PathBuf::from(path);
    }
    ProjectDirs::from("org", "Prexx", "Prexx")
        .map(|d| d.data_local_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from(".prexx"))
}
pub fn load_settings() -> Result<Settings, AppError> {
    let path = data_dir().join("settings.json");
    if !path.exists() {
        return Ok(Settings::default());
    }
    let data = fs::read(path)?;
    serde_json::from_slice(&data).map_err(|e| AppError::new("E_IO", e))
}
pub fn save_settings(settings: &Settings) -> Result<(), AppError> {
    let dir = data_dir();
    fs::create_dir_all(&dir)?;
    let data = serde_json::to_vec_pretty(settings).map_err(|e| AppError::new("E_IO", e))?;
    atomic_write(&dir.join("settings.json"), &data, true)
}
pub fn atomic_write(path: &Path, data: &[u8], overwrite: bool) -> Result<(), AppError> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(data)?;
    temp.as_file().sync_all()?;
    if overwrite {
        temp.persist(path).map_err(|e| AppError::from(e.error))?;
    } else {
        temp.persist_noclobber(path)
            .map_err(|e| AppError::from(e.error))?;
    }
    Ok(())
}
pub fn output_path(
    input: &Path,
    dir: &Path,
    format: &str,
    conflict: &Conflict,
) -> Result<Option<PathBuf>, AppError> {
    output_path_with_suffix(input, dir, format, conflict, "_custom")
}
pub fn output_path_with_suffix(
    input: &Path,
    dir: &Path,
    format: &str,
    conflict: &Conflict,
    suffix: &str,
) -> Result<Option<PathBuf>, AppError> {
    if matches!(conflict, Conflict::Custom)
        && (suffix.is_empty()
            || suffix.len() > 64
            || suffix
                .chars()
                .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
            || suffix.ends_with([' ', '.']))
    {
        return Err(AppError::new("E_SUFFIX", "Invalid custom suffix"));
    }
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| AppError::new("E_IO", "Invalid file name"))?;
    let ext = if format.is_empty() {
        input.extension().and_then(|s| s.to_str()).unwrap_or("")
    } else {
        format
    };
    let base = dir.join(if ext.is_empty() {
        format!("{stem}_prexx")
    } else {
        format!("{stem}_prexx.{ext}")
    });
    if !base.exists() {
        return Ok(Some(base));
    }
    match conflict {
        Conflict::Skip => Ok(None),
        Conflict::Overwrite => Ok(Some(base)),
        Conflict::Custom => {
            let candidate = dir.join(if ext.is_empty() {
                format!("{stem}_prexx{suffix}")
            } else {
                format!("{stem}_prexx{suffix}.{ext}")
            });
            if candidate.exists() {
                return Err(AppError::new("E_CONFLICT", "Custom output already exists"));
            }
            Ok(Some(candidate))
        }
        Conflict::Suffix => {
            for n in 1..=100_000 {
                let p = dir.join(if ext.is_empty() {
                    format!("{stem}_prexx_{n}")
                } else {
                    format!("{stem}_prexx_{n}.{ext}")
                });
                if !p.exists() {
                    return Ok(Some(p));
                }
            }
            Err(AppError::new("E_IO", "No available output name"))
        }
    }
}
pub fn log(level: &str, message: &str) -> Result<(), AppError> {
    static LOG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = data_dir().join("logs");
    fs::create_dir_all(&dir)?;
    let path = dir.join("prexx.log");
    if fs::metadata(&path)
        .map(|m| m.len() > 2_000_000)
        .unwrap_or(false)
    {
        let oldest = dir.join("prexx.log.3");
        if oldest.exists() {
            fs::remove_file(oldest)?;
        }
        for n in (1..=2).rev() {
            let from = dir.join(format!("prexx.log.{n}"));
            if from.exists() {
                fs::rename(from, dir.join(format!("prexx.log.{}", n + 1)))?;
            }
        }
        fs::rename(&path, dir.join("prexx.log.1"))?;
    }
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(f, "{time} [{level}] {message}")?;
    Ok(())
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReportRow {
    pub input: PathBuf,
    pub output: Option<PathBuf>,
    pub status: String,
    pub before: u64,
    pub after: u64,
    pub elapsed_ms: u128,
    pub message: String,
}
pub fn report(rows: &[ReportRow], extension: &str) -> Result<Vec<u8>, AppError> {
    match extension {
        "json" => serde_json::to_vec_pretty(rows).map_err(|e| AppError::new("E_IO", e)),
        "csv" => {
            fn quote(s: &str) -> String {
                format!("\"{}\"", s.replace('"', "\"\""))
            }
            let mut s = String::from("input,output,status,before,after,elapsed_ms,message\n");
            for r in rows {
                s.push_str(&format!(
                    "{},{},{},{},{},{},{}\n",
                    quote(&r.input.to_string_lossy()),
                    quote(
                        &r.output
                            .as_ref()
                            .map(|p| p.to_string_lossy().into_owned())
                            .unwrap_or_default()
                    ),
                    quote(&r.status),
                    r.before,
                    r.after,
                    r.elapsed_ms,
                    quote(&r.message)
                ));
            }
            Ok(s.into_bytes())
        }
        "md" => {
            let mut s = String::from("| File | Status | Before | After |\n|---|---|---:|---:|\n");
            for r in rows {
                s.push_str(&format!(
                    "| {} | {} | {} | {} |\n",
                    r.input.display().to_string().replace('|', "\\|"),
                    r.status,
                    r.before,
                    r.after
                ));
            }
            Ok(s.into_bytes())
        }
        _ => Err(AppError::new("E_IO", "Unsupported report format")),
    }
}
pub fn display_size(bytes: u64, system: &str) -> String {
    let (base, labels) = if system == "Decimal" {
        (1000.0_f64, ["KB", "MB", "GB"])
    } else {
        (1024.0_f64, ["KiB", "MiB", "GiB"])
    };
    let value = bytes as f64;
    let (divisor, label, precision) = if value >= base.powi(3) {
        (base.powi(3), labels[2], 2)
    } else if value >= base.powi(2) {
        (base.powi(2), labels[1], 2)
    } else {
        (base, labels[0], 1)
    };
    format!("{:.*} {}", precision, value / divisor, label)
}
pub fn report_in_units(
    rows: &[ReportRow],
    extension: &str,
    system: &str,
) -> Result<Vec<u8>, AppError> {
    if extension == "json" {
        let mut values = Vec::new();
        for row in rows {
            let mut value = serde_json::to_value(row).map_err(|e| AppError::new("E_IO", e))?;
            if let Some(object) = value.as_object_mut() {
                object.insert(
                    "before_display".into(),
                    display_size(row.before, system).into(),
                );
                object.insert(
                    "after_display".into(),
                    display_size(row.after, system).into(),
                );
            }
            values.push(value);
        }
        return serde_json::to_vec_pretty(&values).map_err(|e| AppError::new("E_IO", e));
    }
    let quote = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let mut text = match extension {
        "csv" => String::from("input,output,status,before_size,after_size,elapsed_ms,message\n"),
        "md" => String::from("| File | Status | Before | After |\n|---|---|---:|---:|\n"),
        _ => return Err(AppError::new("E_IO", "Unsupported report format")),
    };
    for row in rows {
        let before = display_size(row.before, system);
        let after = display_size(row.after, system);
        if extension == "csv" {
            text.push_str(&format!(
                "{},{},{},{},{},{},{}\n",
                quote(&row.input.to_string_lossy()),
                quote(
                    &row.output
                        .as_ref()
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_default()
                ),
                quote(&row.status),
                quote(&before),
                quote(&after),
                row.elapsed_ms,
                quote(&row.message)
            ));
        } else {
            text.push_str(&format!(
                "| {} | {} | {} | {} |\n",
                row.input.display().to_string().replace('|', "\\|"),
                row.status,
                before,
                after
            ));
        }
    }
    Ok(text.into_bytes())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn suffix() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("a_prexx.png"), b"x")?;
        let p = output_path(Path::new("a.png"), dir.path(), "", &Conflict::Suffix)?;
        assert_eq!(p, Some(dir.path().join("a_prexx_1.png")));
        Ok(())
    }
    #[test]
    fn custom_and_incrementing_names() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("a_prexx.png"), b"x")?;
        fs::write(dir.path().join("a_prexx_1.png"), b"x")?;
        let input = Path::new("a.png");
        assert_eq!(
            output_path_with_suffix(input, dir.path(), "", &Conflict::Suffix, "_small")?,
            Some(dir.path().join("a_prexx_2.png"))
        );
        assert_eq!(
            output_path_with_suffix(input, dir.path(), "", &Conflict::Custom, "_small")?,
            Some(dir.path().join("a_prexx_small.png"))
        );
        assert!(
            output_path_with_suffix(input, dir.path(), "", &Conflict::Custom, "../bad").is_err()
        );
        fs::write(dir.path().join("a_prexx_small.png"), b"x")?;
        assert_eq!(
            output_path_with_suffix(input, dir.path(), "", &Conflict::Custom, "_small")
                .err()
                .map(|e| e.code),
            Some("E_CONFLICT")
        );
        Ok(())
    }
    #[test]
    fn size_systems() {
        assert_eq!(display_size(1_000_000, "Decimal"), "1.00 MB");
        assert_eq!(display_size(1_048_576, "Binary"), "1.00 MiB");
    }
}
