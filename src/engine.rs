use crate::{
    integration::background_command,
    model::{self, Kind, Mode, Options, Settings},
    storage::{self, AppError, ReportRow},
};
use image::{
    codecs::{
        jpeg::JpegEncoder,
        png::{CompressionType, FilterType, PngEncoder},
    },
    DynamicImage, ImageEncoder,
};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

pub fn find_tool(name: &str, override_path: &Path) -> Option<PathBuf> {
    if !override_path.as_os_str().is_empty() && override_path.is_file() {
        return Some(override_path.to_owned());
    }
    let exe = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    };
    let local = Path::new("tools").join(&exe);
    if local.is_file() {
        return Some(local);
    }
    std::env::var_os("PATH").and_then(|p| {
        std::env::split_paths(&p)
            .map(|d| d.join(&exe))
            .find(|p| p.is_file())
    })
}
pub fn probe(path: &Path, settings: &Settings) -> Result<serde_json::Value, AppError> {
    let override_path = settings
        .ffmpeg
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| {
            p.join(if cfg!(windows) {
                "ffprobe.exe"
            } else {
                "ffprobe"
            })
        })
        .unwrap_or_default();
    let tool =
        find_tool("ffprobe", &override_path).ok_or_else(|| AppError::new("E_TOOL", "ffprobe"))?;
    let out = background_command(tool)
        .args([
            "-v",
            "error",
            "-show_format",
            "-show_streams",
            "-of",
            "json",
        ])
        .arg(path)
        .output()?;
    if !out.status.success() {
        return Err(AppError::new(
            "E_PROCESS",
            String::from_utf8_lossy(&out.stderr),
        ));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| AppError::new("E_PROCESS", e))
}
pub fn minify_json(input: &str) -> Result<String, AppError> {
    let _: serde_json::Value =
        serde_json::from_str(input).map_err(|e| AppError::new("E_JSON", e))?;
    let mut result = String::with_capacity(input.len());
    let mut quoted = false;
    let mut escaped = false;
    for c in input.chars() {
        if quoted {
            result.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                quoted = false;
            }
        } else if c == '"' {
            quoted = true;
            result.push(c);
        } else if !c.is_whitespace() {
            result.push(c);
        }
    }
    Ok(result)
}
pub fn strip_rust_comments(input: &str) -> Result<String, AppError> {
    use rustc_lexer::TokenKind;
    let mut result = String::with_capacity(input.len());
    let mut offset = 0;
    for token in rustc_lexer::tokenize(input) {
        let end = offset + token.len;
        let text = input
            .get(offset..end)
            .ok_or_else(|| AppError::new("E_PROCESS", "Invalid token boundary"))?;
        match token.kind {
            TokenKind::BlockComment { terminated: false } => {
                return Err(AppError::new("E_PROCESS", "Unterminated Rust comment"))
            }
            TokenKind::LineComment | TokenKind::BlockComment { .. }
                if !text.starts_with("///")
                    && !text.starts_with("//!")
                    && !text.starts_with("/**")
                    && !text.starts_with("/*!") =>
            {
                result.push(' ');
                for c in text.chars() {
                    if c == '\n' {
                        result.push('\n');
                    }
                }
            }
            _ => result.push_str(text),
        }
        offset = end;
    }
    Ok(result)
}
fn jpeg_metadata(original: &[u8], encoded: Vec<u8>) -> Vec<u8> {
    if !original.starts_with(&[0xff, 0xd8]) || !encoded.starts_with(&[0xff, 0xd8]) {
        return encoded;
    }
    let mut result = vec![0xff, 0xd8];
    let mut pos = 2;
    while pos + 4 <= original.len() && original[pos] == 0xff {
        let marker = original[pos + 1];
        if marker == 0xda || marker == 0xd9 {
            break;
        }
        let len = u16::from_be_bytes([original[pos + 2], original[pos + 3]]) as usize;
        if len < 2 || pos + 2 + len > original.len() {
            break;
        }
        if marker == 0xe1 || marker == 0xe2 {
            result.extend_from_slice(&original[pos..pos + 2 + len]);
        }
        pos += 2 + len;
    }
    result.extend_from_slice(&encoded[2..]);
    result
}
fn png_metadata(original: &[u8], encoded: Vec<u8>) -> Vec<u8> {
    const SIGNATURE: &[u8] = &[137, 80, 78, 71, 13, 10, 26, 10];
    if !original.starts_with(SIGNATURE) || !encoded.starts_with(SIGNATURE) || encoded.len() < 33 {
        return encoded;
    }
    let mut chunks = Vec::new();
    let mut pos = 8usize;
    while let Some(header) = original.get(pos..pos.saturating_add(8)) {
        let len = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
        let Some(end) = pos.checked_add(len).and_then(|n| n.checked_add(12)) else {
            break;
        };
        let Some(chunk) = original.get(pos..end) else {
            break;
        };
        if matches!(
            &header[4..8],
            b"eXIf" | b"iCCP" | b"tEXt" | b"zTXt" | b"iTXt"
        ) {
            chunks.extend_from_slice(chunk);
        }
        pos = end;
    }
    if chunks.is_empty() {
        return encoded;
    }
    let mut result = Vec::with_capacity(encoded.len() + chunks.len());
    result.extend_from_slice(&encoded[..33]);
    result.extend_from_slice(&chunks);
    result.extend_from_slice(&encoded[33..]);
    result
}
struct EncodingWriter<'a> {
    bytes: Vec<u8>,
    expected: usize,
    next_update: usize,
    progress: &'a mut dyn FnMut(f64),
    start: f64,
    span: f64,
}
impl std::io::Write for EncodingWriter<'_> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.bytes.extend_from_slice(data);
        if self.bytes.len() >= self.next_update {
            let fraction = (self.bytes.len() as f64 / self.expected.max(1) as f64).min(0.99);
            (self.progress)(self.start + self.span * fraction);
            self.next_update = self
                .bytes
                .len()
                .saturating_add((self.expected / 100).max(4096));
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
fn encode_image(
    image: &DynamicImage,
    format: &str,
    quality: u8,
    progress: &mut dyn FnMut(f64),
    start: f64,
    span: f64,
) -> Result<Vec<u8>, AppError> {
    let expected = (image.width() as usize)
        .saturating_mul(image.height() as usize)
        .saturating_mul(if format == "png" { 2 } else { 1 })
        .max(1024);
    let mut writer = EncodingWriter {
        bytes: Vec::new(),
        expected,
        next_update: 0,
        progress,
        start,
        span,
    };
    let err = |e: image::ImageError| AppError::new("E_PROCESS", e);
    match format {
        "jpg" | "jpeg" => JpegEncoder::new_with_quality(&mut writer, quality)
            .encode_image(&DynamicImage::ImageRgb8(image.to_rgb8()))
            .map_err(err)?,
        "png" => {
            PngEncoder::new_with_quality(&mut writer, CompressionType::Best, FilterType::Adaptive)
                .write_image(
                    image.as_bytes(),
                    image.width(),
                    image.height(),
                    image.color().into(),
                )
                .map_err(err)?
        }
        "webp" | "bmp" | "tiff" | "tif" => {
            let kind = match format {
                "webp" => image::ImageFormat::WebP,
                "bmp" => image::ImageFormat::Bmp,
                _ => image::ImageFormat::Tiff,
            };
            image
                .write_to(&mut std::io::Cursor::new(&mut writer.bytes), kind)
                .map_err(err)?;
        }
        _ => return Err(AppError::new("E_FORMAT", format)),
    }
    (writer.progress)(start + span);
    Ok(writer.bytes)
}
fn image_bytes(
    input: &[u8],
    format: &str,
    options: &Options,
    target: Option<u64>,
    mode: Mode,
    progress: &mut dyn FnMut(f64),
) -> Result<(Vec<u8>, String), AppError> {
    let original = image::load_from_memory(input).map_err(|e| AppError::new("E_PROCESS", e))?;
    progress(0.18);
    let mut img = if mode != Mode::Convert {
        match (options.image_width, options.image_height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => {
                if options.lock_aspect {
                    original.resize(w, h, image::imageops::FilterType::Lanczos3)
                } else {
                    original.resize_exact(w, h, image::imageops::FilterType::Lanczos3)
                }
            }
            _ if options.max_width > 0 && original.width() > options.max_width => original.resize(
                options.max_width,
                u32::MAX,
                image::imageops::FilterType::Lanczos3,
            ),
            _ => original,
        }
    } else {
        original
    };
    progress(0.30);
    let mut best = Vec::new();
    let mut met = false;
    let q_start = if mode == Mode::Convert {
        100
    } else {
        options.quality.clamp(1, 100)
    };
    if mode != Mode::Convert && q_start < 100 && matches!(format, "png" | "webp") {
        let step = 1 + (100 - q_start) / 5;
        let mut pixels = img.to_rgba8();
        let width = pixels.width().max(1) as usize;
        let height = pixels.height().max(1) as usize;
        for (row, line) in pixels.rows_mut().enumerate() {
            for pixel in line.take(width) {
                for channel in &mut pixel.0[..3] {
                    *channel = ((*channel as u16 / step as u16) * step as u16) as u8;
                }
            }
            if row % 64 == 0 {
                progress(0.30 + 0.12 * row as f64 / height as f64);
            }
        }
        img = DynamicImage::ImageRgba8(pixels);
    }
    progress(0.43);
    let mut attempt = 0_i32;
    for scale in 0..8 {
        let mut q = q_start;
        loop {
            let (stage, span) = if target.is_some() {
                let remainder = 0.65_f64.powi(attempt.min(30));
                (0.43 + 0.48 * (1.0 - remainder), 0.48 * 0.35 * remainder)
            } else {
                (0.43, 0.49)
            };
            progress(stage);
            let mut bytes = encode_image(&img, format, q, progress, stage, span)?;
            attempt += 1;
            if options.keep_metadata && matches!(format, "jpg" | "jpeg") {
                bytes = jpeg_metadata(input, bytes);
            } else if options.keep_metadata && format == "png" {
                bytes = png_metadata(input, bytes);
            }
            if best.is_empty() || bytes.len() < best.len() {
                best = bytes.clone();
            }
            if target.map(|t| bytes.len() as u64 <= t).unwrap_or(true) {
                best = bytes;
                met = true;
                break;
            }
            if mode == Mode::Convert || !matches!(format, "jpg" | "jpeg") || q <= 1 {
                break;
            }
            q = q.saturating_sub(5).max(1);
        }
        if met
            || mode == Mode::Convert
            || (options.image_width.is_none() && options.max_width == 0)
            || scale == 7
            || img.width() <= 32
            || img.height() <= 32
        {
            break;
        }
        let w = (img.width() as f32 * 0.85) as u32;
        let h = (img.height() as f32 * 0.85) as u32;
        img = img.resize(w.max(1), h.max(1), image::imageops::FilterType::Lanczos3);
    }
    progress(0.94);
    Ok((
        best,
        if met {
            String::new()
        } else {
            "Size target could not be reached within quality limits".into()
        },
    ))
}
fn has_image_metadata(bytes: &[u8], extension: &str) -> bool {
    if extension == "png" {
        let mut pos = 8usize;
        while let Some(header) = bytes.get(pos..pos.saturating_add(8)) {
            let len = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
            if matches!(
                &header[4..8],
                b"eXIf" | b"iCCP" | b"tEXt" | b"zTXt" | b"iTXt"
            ) {
                return true;
            }
            let Some(next) = pos.checked_add(len).and_then(|n| n.checked_add(12)) else {
                break;
            };
            if next <= pos {
                break;
            }
            pos = next;
        }
    } else if matches!(extension, "jpg" | "jpeg") {
        let mut pos = 2usize;
        while let Some(header) = bytes.get(pos..pos.saturating_add(4)) {
            if header[0] != 0xff || matches!(header[1], 0xda | 0xd9) {
                break;
            }
            if matches!(header[1], 0xe1 | 0xe2) {
                return true;
            }
            let len = u16::from_be_bytes([header[2], header[3]]) as usize;
            if len < 2 {
                break;
            }
            pos = pos.saturating_add(2 + len);
        }
    }
    false
}
fn video(
    input: &Path,
    temp: &Path,
    format: &str,
    options: &Options,
    mode: Mode,
    target: Option<u64>,
    settings: &Settings,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f64),
) -> Result<(), AppError> {
    let ffmpeg =
        find_tool("ffmpeg", &settings.ffmpeg).ok_or_else(|| AppError::new("E_TOOL", "ffmpeg"))?;
    let duration = probe(input, settings)
        .ok()
        .and_then(|v| {
            v["format"]["duration"]
                .as_str()
                .and_then(|s| s.parse::<f64>().ok())
        })
        .map(|d| {
            if options.trim_end > options.trim_start {
                options.trim_end - options.trim_start
            } else {
                (d - options.trim_start).max(0.1)
            }
        });
    let progress_file = tempfile::NamedTempFile::new()?;
    let mut cmd = background_command(ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"]);
    cmd.arg("-progress").arg(progress_file.path());
    if options.trim_start > 0.0 {
        cmd.args(["-ss", &options.trim_start.to_string()]);
    }
    cmd.arg("-i").arg(input);
    if options.trim_end > options.trim_start {
        cmd.args(["-t", &(options.trim_end - options.trim_start).to_string()]);
    }
    if mode == Mode::Convert {
        cmd.args(["-c", "copy"]);
    } else {
        let crf = ((100 - options.quality.clamp(1, 100)) as u32 * 2)
            .min(51)
            .to_string();
        if format == "webm" {
            let vp9_crf = ((100 - options.quality.clamp(1, 100)) as u32 * 3)
                .min(63)
                .to_string();
            cmd.args(["-c:v", "libvpx-vp9", "-crf", &vp9_crf]);
        } else {
            cmd.args(["-c:v", "libx264", "-crf", &crf, "-preset", "medium"]);
        }
        if let Some(bytes) = target {
            let info = probe(input, settings)?;
            let duration = info["format"]["duration"]
                .as_str()
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(0.0);
            if duration > 0.0 {
                let effective = if options.trim_end > options.trim_start {
                    options.trim_end - options.trim_start
                } else {
                    (duration - options.trim_start).max(0.1)
                };
                let rate = ((bytes as f64 * 8.0 / effective)
                    - if options.mute { 0.0 } else { 128000.0 })
                .max(16000.0) as u64;
                cmd.args(["-b:v", &rate.to_string()]);
            }
        }
        let mut filters = Vec::new();
        if options.max_width > 0 {
            filters.push(format!("scale='min({},iw)':-2", options.max_width));
        }
        if options.fps > 0.0 {
            filters.push(format!("fps={}", options.fps));
        }
        if !filters.is_empty() {
            cmd.args(["-vf", &filters.join(",")]);
        }
        if options.mute {
            cmd.arg("-an");
        } else if options.audio_copy && options.audio_channels == 0 {
            cmd.args(["-c:a", "copy"]);
        } else {
            cmd.args([
                "-c:a",
                if format == "webm" { "libopus" } else { "aac" },
                "-b:a",
                &format!("{}k", options.audio_bitrate.clamp(16, 512)),
            ]);
            if options.audio_channels > 0 {
                cmd.args(["-ac", &options.audio_channels.clamp(1, 8).to_string()]);
            }
        }
    }
    if !options.keep_metadata {
        cmd.args(["-map_metadata", "-1"]);
    }
    let mux = match format {
        "mkv" => "matroska",
        "mp4" => "mp4",
        "mov" => "mov",
        "webm" => "webm",
        "avi" => "avi",
        "m4v" => "mp4",
        _ => return Err(AppError::new("E_FORMAT", format)),
    };
    cmd.args(["-f", mux]).arg(temp).stdout(Stdio::null());
    let mut errors = tempfile::tempfile()?;
    cmd.stderr(Stdio::from(errors.try_clone()?));
    let mut child = cmd.spawn()?;
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(AppError::new("E_CANCEL", "Cancelled"));
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if let Some(duration) = duration.filter(|d| *d > 0.0) {
            if let Ok(text) = fs::read_to_string(progress_file.path()) {
                if let Some(us) = text
                    .lines()
                    .filter_map(|line| line.strip_prefix("out_time_us="))
                    .filter_map(|n| n.parse::<f64>().ok())
                    .last()
                {
                    progress(0.08 + 0.86 * (us / 1_000_000.0 / duration).clamp(0.0, 1.0));
                }
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    if !status.success() {
        use std::io::Seek;
        errors.rewind()?;
        let mut message = String::new();
        errors.read_to_string(&mut message)?;
        return Err(AppError::new("E_PROCESS", message));
    }
    Ok(())
}
pub fn process(
    input: &Path,
    options: &Options,
    mode: Mode,
    settings: &Settings,
    cancel: &Arc<AtomicBool>,
    dry_run: bool,
) -> Result<ReportRow, AppError> {
    process_with_progress(input, options, mode, settings, cancel, dry_run, &mut |_| {})
}
pub fn process_with_progress(
    input: &Path,
    options: &Options,
    mode: Mode,
    settings: &Settings,
    cancel: &Arc<AtomicBool>,
    dry_run: bool,
    progress: &mut dyn FnMut(f64),
) -> Result<ReportRow, AppError> {
    let start = Instant::now();
    progress(0.02);
    let before = fs::metadata(input)?.len();
    if let (Some(w), Some(h)) = (options.image_width, options.image_height) {
        if w == 0 || h == 0 || w > 16384 || h > 16384 || u64::from(w) * u64::from(h) > 100_000_000 {
            return Err(AppError::new("E_TARGET", "Invalid image dimensions"));
        }
    }
    if !options.fps.is_finite()
        || !options.trim_start.is_finite()
        || !options.trim_end.is_finite()
        || options.fps < 0.0
        || options.trim_start < 0.0
        || options.trim_end < 0.0
        || (options.trim_end > 0.0 && options.trim_end <= options.trim_start)
    {
        return Err(AppError::new("E_TARGET", "Invalid video options"));
    }
    let package = options.package_text
        && mode != Mode::Convert
        && matches!(model::kind(input), Kind::Text | Kind::Json);
    let format = if package {
        "zip".into()
    } else if mode == Mode::Compress || options.format.is_empty() {
        model::extension(input)
    } else {
        options.format.to_ascii_lowercase()
    };
    if !package {
        model::compatible(input, &format).map_err(|c| AppError::new(c, &format))?;
    }
    let target = if mode == Mode::Convert {
        None
    } else {
        model::target_bytes(before, options).map_err(|c| AppError::new(c, "Invalid target"))?
    };
    let dir = if settings.output.as_os_str().is_empty() {
        input.parent().unwrap_or(Path::new(".")).to_path_buf()
    } else {
        settings.output.clone()
    };
    let conflict = options.conflict.as_ref().unwrap_or(&settings.conflict);
    let suffix = options
        .custom_suffix
        .as_deref()
        .unwrap_or(&settings.custom_suffix);
    let out = storage::output_path_with_suffix(input, &dir, &format, conflict, suffix)?;
    let mut row = ReportRow {
        input: input.to_owned(),
        output: out.clone(),
        status: "Skipped".into(),
        before,
        after: 0,
        elapsed_ms: 0,
        message: String::new(),
    };
    let Some(out) = out else {
        return Ok(row);
    };
    if out.exists() && fs::canonicalize(&out)? == fs::canonicalize(input)? {
        return Err(AppError::new("E_IO", "Output is the input"));
    }
    if dry_run {
        row.status = "Done".into();
        row.output = None;
        row.message = "Dry run".into();
        return Ok(row);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(AppError::new("E_CANCEL", "Cancelled"));
    }
    fs::create_dir_all(&dir)?;
    let mut warning = String::new();
    if package {
        use std::io::Write;
        let name = input
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| AppError::new("E_IO", "Invalid file name"))?;
        let mut archive = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let zip_options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        archive
            .start_file(name, zip_options)
            .map_err(|e| AppError::new("E_PROCESS", e))?;
        if options.strip_rust_comments && model::extension(input) == "rs" {
            archive.write_all(strip_rust_comments(&fs::read_to_string(input)?)?.as_bytes())?;
        } else {
            archive.write_all(&fs::read(input)?)?;
        }
        let bytes = archive
            .finish()
            .map_err(|e| AppError::new("E_PROCESS", e))?
            .into_inner();
        storage::atomic_write(&out, &bytes, matches!(conflict, model::Conflict::Overwrite))?;
    } else {
        match model::kind(input) {
            Kind::Image => {
                if model::extension(input) == "gif" {
                    return Err(AppError::new(
                        "E_FORMAT",
                        "Animated GIF processing is not supported",
                    ));
                }
                let bytes = fs::read(input)?;
                progress(0.08);
                let (mut encoded, note) = if mode == Mode::Convert
                    && format == model::extension(input)
                    && options.keep_metadata
                {
                    (bytes.clone(), String::new())
                } else {
                    image_bytes(&bytes, &format, options, target, mode, progress)?
                };
                let _ = note;
                if mode == Mode::Compress
                    && encoded.len() >= bytes.len()
                    && options.max_width == 0
                    && options.image_width.is_none()
                    && options.image_height.is_none()
                    && options.keep_metadata
                {
                    encoded = bytes.clone();
                    warning.clear();
                }
                let unchanged = encoded == bytes;
                let source_format = model::extension(input);
                let metadata_copied = (matches!(format.as_str(), "jpg" | "jpeg")
                    && matches!(source_format.as_str(), "jpg" | "jpeg"))
                    || (format == "png" && source_format == "png");
                if options.keep_metadata
                    && !unchanged
                    && !metadata_copied
                    && has_image_metadata(&bytes, &model::extension(input))
                {
                    warning.push_str(" Image metadata is not retained by this encoder.");
                }
                progress(0.97);
                storage::atomic_write(
                    &out,
                    &encoded,
                    matches!(conflict, model::Conflict::Overwrite),
                )?;
            }
            Kind::Video => {
                let temp = tempfile::NamedTempFile::new_in(&dir)?;
                video(
                    input,
                    temp.path(),
                    &format,
                    options,
                    mode,
                    target,
                    settings,
                    cancel,
                    progress,
                )?;
                progress(0.97);
                temp.as_file().sync_all()?;
                if matches!(conflict, model::Conflict::Overwrite) {
                    temp.persist(&out).map_err(|e| AppError::from(e.error))?;
                } else {
                    temp.persist_noclobber(&out)
                        .map_err(|e| AppError::from(e.error))?;
                }
            }
            Kind::Text
                if model::extension(input) == "rs"
                    && options.strip_rust_comments
                    && mode != Mode::Convert =>
            {
                let cleaned = strip_rust_comments(&fs::read_to_string(input)?)?;
                storage::atomic_write(
                    &out,
                    cleaned.as_bytes(),
                    matches!(conflict, model::Conflict::Overwrite),
                )?;
            }
            Kind::Json if options.cleanup_json && mode != Mode::Convert => {
                let text = fs::read_to_string(input)?;
                let compact = minify_json(&text)?;
                storage::atomic_write(
                    &out,
                    compact.as_bytes(),
                    matches!(conflict, model::Conflict::Overwrite),
                )?;
            }
            Kind::Text | Kind::Json if mode == Mode::Compress => {
                let bytes = fs::read(input)?;
                storage::atomic_write(
                    &out,
                    &bytes,
                    matches!(conflict, model::Conflict::Overwrite),
                )?;
            }
            _ => {
                return Err(AppError::new(
                    "E_FORMAT",
                    "No safe processor for this file type",
                ))
            }
        }
    }
    row.after = fs::metadata(&out)?.len();
    progress(1.0);
    if let Some(t) = target {
        if row.after > t {
            warning.push_str(" Output exceeds the requested size.");
        }
    }
    if mode == Mode::Compress && row.after > before {
        warning.push_str(" Output is larger than the original.");
    }
    row.status = if warning.is_empty() {
        "Done"
    } else {
        "Warning"
    }
    .into();
    row.message = warning;
    row.elapsed_ms = start.elapsed().as_millis();
    Ok(row)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rust_cleanup_preserves_literals_and_docs() -> Result<(), AppError> {
        let input =
            "/// docs\nlet s = r#\"// literal\"#; /* outer /* inner */ end */ let n = 1; // note\n";
        let cleaned = strip_rust_comments(input)?;
        assert!(cleaned.contains("/// docs"));
        assert!(cleaned.contains("r#\"// literal\"#"));
        assert!(!cleaned.contains("outer"));
        assert!(strip_rust_comments("/* unfinished").is_err());
        Ok(())
    }
    #[test]
    fn cleanup() -> Result<(), AppError> {
        assert_eq!(
            minify_json(" { \"a b\" : \"x \\\" y\", \"n\": 1 } ")?,
            "{\"a b\":\"x \\\" y\",\"n\":1}"
        );
        assert!(minify_json("{broken}").is_err());
        Ok(())
    }
}

/// Predict with the same encoder used by processing. Large images use a bounded sample.
pub fn predict_image(path: &Path, options: &Options, mode: Mode) -> Result<u64, AppError> {
    let source = model::extension(path);
    let format = if mode == Mode::Compress || options.format.is_empty() {
        source.clone()
    } else {
        options.format.to_ascii_lowercase()
    };
    model::compatible(path, &format).map_err(|c| AppError::new(c, &format))?;
    let (width, height) =
        image::image_dimensions(path).map_err(|e| AppError::new("E_PROCESS", e))?;
    let mut prediction_options = options.clone();
    prediction_options.target = model::Target::Quality;
    if u64::from(width) * u64::from(height) <= 8_000_000 {
        let input = fs::read(path)?;
        if mode == Mode::Convert && format == source && options.keep_metadata {
            return Ok(input.len() as u64);
        }
        let (encoded, _) = image_bytes(
            &input,
            &format,
            &prediction_options,
            None,
            mode,
            &mut |_| {},
        )?;
        let size = encoded.len() as u64;
        if mode == Mode::Compress
            && options.image_width.is_none()
            && options.image_height.is_none()
            && options.max_width == 0
            && options.keep_metadata
        {
            return Ok(size.min(input.len() as u64));
        }
        return Ok(size);
    }
    let image = image::open(path).map_err(|e| AppError::new("E_PROCESS", e))?;
    let sample = image.thumbnail(1200, 1200);
    let sample_area = u64::from(sample.width()) * u64::from(sample.height());
    let mut buffer = std::io::Cursor::new(Vec::new());
    sample
        .write_to(&mut buffer, image::ImageFormat::Png)
        .map_err(|e| AppError::new("E_PROCESS", e))?;
    let scale = f64::from(sample.width()) / f64::from(width.max(1));
    prediction_options.image_width = options
        .image_width
        .map(|w| (f64::from(w) * scale).round().max(1.0) as u32);
    prediction_options.image_height = options
        .image_height
        .map(|h| (f64::from(h) * scale).round().max(1.0) as u32);
    prediction_options.max_width = if options.max_width == 0 {
        0
    } else {
        (f64::from(options.max_width) * scale).round().max(1.0) as u32
    };
    prediction_options.keep_metadata = false;
    let (encoded, _) = image_bytes(
        &buffer.into_inner(),
        &format,
        &prediction_options,
        None,
        mode,
        &mut |_| {},
    )?;
    let ratio = (u64::from(width) * u64::from(height)) as f64 / sample_area.max(1) as f64;
    let size = (encoded.len() as f64 * ratio).round() as u64;
    if mode == Mode::Compress
        && options.image_width.is_none()
        && options.image_height.is_none()
        && options.max_width == 0
        && options.keep_metadata
    {
        return Ok(size.min(fs::metadata(path)?.len()));
    }
    Ok(size)
}
