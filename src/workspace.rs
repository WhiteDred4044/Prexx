use crate::{
    engine,
    model::{self, Kind, Mode, Options, Settings, Target},
    storage::AppError,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Serialize;
use std::{io::Cursor, path::Path};

#[derive(Serialize)]
pub struct FileInfo {
    pub path: String,
    pub name: String,
    pub kind: String,
    pub extension: String,
    pub bytes: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub duration: Option<f64>,
    pub preview: Option<String>,
    pub detail: String,
}
pub fn summary(path: &Path) -> Result<FileInfo, AppError> {
    let bytes = std::fs::metadata(path)?.len();
    let kind = model::kind(path);
    let mut info = FileInfo {
        path: path.to_string_lossy().into_owned(),
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        kind: match kind {
            Kind::Image => "image",
            Kind::Video => "video",
            Kind::Json | Kind::Text => "text",
            Kind::Other => "other",
        }
        .into(),
        extension: model::extension(path),
        bytes,
        width: None,
        height: None,
        fps: None,
        duration: None,
        preview: None,
        detail: String::new(),
    };
    if kind == Kind::Image {
        if let Ok((w, h)) = image::image_dimensions(path) {
            info.width = Some(w);
            info.height = Some(h);
        }
    }
    Ok(info)
}
pub fn inspect(path: &Path, settings: &Settings) -> Result<FileInfo, AppError> {
    let mut info = summary(path)?;
    match model::kind(path) {
        Kind::Image => {
            let image = image::open(path).map_err(|e| AppError::new("E_PROCESS", e))?;
            info.width = Some(image.width());
            info.height = Some(image.height());
            info.detail = format!(
                "{} × {} · {:?}",
                image.width(),
                image.height(),
                image.color()
            );
            let mut buffer = Cursor::new(Vec::new());
            image
                .thumbnail(640, 400)
                .write_to(&mut buffer, image::ImageFormat::Png)
                .map_err(|e| AppError::new("E_PROCESS", e))?;
            info.preview = Some(format!(
                "data:image/png;base64,{}",
                STANDARD.encode(buffer.into_inner())
            ));
        }
        Kind::Video => {
            if let Ok(probe) = engine::probe(path, settings) {
                if let Some(stream) = probe["streams"]
                    .as_array()
                    .and_then(|a| a.iter().find(|s| s["codec_type"] == "video"))
                {
                    info.width = stream["width"].as_u64().and_then(|n| u32::try_from(n).ok());
                    info.height = stream["height"]
                        .as_u64()
                        .and_then(|n| u32::try_from(n).ok());
                    info.fps = stream["r_frame_rate"].as_str().and_then(|s| {
                        let (a, b) = s.split_once('/')?;
                        let (a, b) = (a.parse::<f64>().ok()?, b.parse::<f64>().ok()?);
                        if b > 0.0 {
                            Some(a / b)
                        } else {
                            None
                        }
                    });
                    info.duration = probe["format"]["duration"]
                        .as_str()
                        .and_then(|s| s.parse().ok());
                    info.detail = format!(
                        "{} · {} s",
                        stream["codec_name"].as_str().unwrap_or_default(),
                        probe["format"]["duration"].as_str().unwrap_or_default()
                    );
                }
            }
        }
        Kind::Text | Kind::Json => {
            if let Ok(text) = std::fs::read_to_string(path) {
                info.detail = format!("UTF-8 · {} lines", text.lines().count());
            }
        }
        Kind::Other => {}
    }
    Ok(info)
}
#[derive(Serialize)]
pub struct Estimate {
    pub original: u64,
    pub output: u64,
    pub saved: u64,
    pub suggested_quality: u8,
}
pub fn estimate(path: &Path, options: &Options) -> Result<Estimate, AppError> {
    estimate_mode(path, options, Mode::Compress)
}
pub fn estimate_mode(path: &Path, options: &Options, mode: Mode) -> Result<Estimate, AppError> {
    let original = std::fs::metadata(path)?.len();
    let q = f64::from(options.quality.clamp(1, 100)) / 100.0;
    let mut ratio = match model::kind(path) {
        Kind::Image => match model::extension(path).as_str() {
            "jpg" | "jpeg" => (q * q).max(0.08),
            "png" | "webp" => (0.25 + 0.75 * q.sqrt()).min(1.0),
            _ => 1.0,
        },
        Kind::Video => (q * q).max(0.1),
        Kind::Text | Kind::Json
            if options.package_text || options.cleanup_json || options.strip_rust_comments =>
        {
            0.65
        }
        _ => 1.0,
    };
    if let (Some(w), Some(h)) = (options.image_width, options.image_height) {
        if let Ok((ow, oh)) = image::image_dimensions(path) {
            if ow > 0 && oh > 0 {
                ratio *= (f64::from(w) * f64::from(h) / (f64::from(ow) * f64::from(oh))).min(10.0);
            }
        }
    }
    let output = if model::kind(path) == Kind::Image && model::extension(path) != "gif" {
        engine::predict_image(path, options, mode)?
    } else {
        (original as f64 * ratio).round() as u64
    };
    let mut suggested_quality = options.quality;
    if options.target == Target::Cap {
        if let Some(cap) = model::target_bytes(original, options)
            .map_err(|c| AppError::new(c, "Invalid target"))?
        {
            if output > 0 {
                suggested_quality = (f64::from(options.quality)
                    * (cap as f64 / output as f64).sqrt())
                .round()
                .clamp(1.0, 100.0) as u8;
            }
        }
    }
    Ok(Estimate {
        original,
        output,
        saved: original.saturating_sub(output),
        suggested_quality,
    })
}
