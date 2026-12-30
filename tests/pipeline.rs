use prexx::{
    engine,
    model::{Mode, Options, Settings},
    storage,
};
use std::{
    fs,
    sync::{atomic::AtomicBool, Arc},
};

#[test]
fn video_remux_when_ffmpeg_is_available() -> Result<(), Box<dyn std::error::Error>> {
    let Some(ffmpeg) = engine::find_tool("ffmpeg", std::path::Path::new("")) else {
        return Ok(());
    };
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("sample.mp4");
    let status = std::process::Command::new(ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=blue:s=64x64:d=0.5",
            "-c:v",
            "mpeg4",
            "-y",
        ])
        .arg(&input)
        .status()?;
    if !status.success() {
        return Err("Could not generate test video".into());
    }
    let settings = Settings {
        output: dir.path().join("out"),
        ..Settings::default()
    };
    let options = Options {
        format: "mkv".into(),
        ..Options::default()
    };
    let row = engine::process(
        &input,
        &options,
        Mode::Convert,
        &settings,
        &Arc::new(AtomicBool::new(false)),
        false,
    )?;
    assert!(row.output.as_ref().map(|p| p.is_file()).unwrap_or(false));
    assert!(row.after > 0);
    Ok(())
}

#[test]
fn json_and_archive_pipeline() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("sample.json");
    fs::write(&input, r#"{ "a": "hello world", "b": [1, 2] }"#)?;
    let settings = Settings {
        output: dir.path().join("out"),
        ..Settings::default()
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let options = Options {
        cleanup_json: true,
        ..Options::default()
    };
    let row = engine::process(&input, &options, Mode::Compress, &settings, &cancel, false)?;
    let output = row.output.as_ref().ok_or("Missing output")?;
    assert_eq!(
        fs::read_to_string(output)?,
        r#"{"a":"hello world","b":[1,2]}"#
    );
    assert!(fs::read_to_string(&input)?.contains("{ "));
    let packaged = engine::process(
        &input,
        &Options {
            package_text: true,
            ..Options::default()
        },
        Mode::Compress,
        &settings,
        &cancel,
        false,
    )?;
    let archive_path = packaged.output.as_ref().ok_or("Missing archive")?;
    let mut archive = zip::ZipArchive::new(fs::File::open(archive_path)?)?;
    assert_eq!(archive.by_index(0)?.name(), "sample.json");
    Ok(())
}

#[test]
fn image_pipeline_and_report() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("sample.png");
    image::RgbImage::from_pixel(32, 32, image::Rgb([30, 60, 90])).save(&input)?;
    let settings = Settings {
        output: dir.path().join("out"),
        ..Settings::default()
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let options = Options {
        format: "jpg".into(),
        ..Options::default()
    };
    let row = engine::process(&input, &options, Mode::Convert, &settings, &cancel, false)?;
    let output = row.output.as_ref().ok_or("Missing output")?;
    assert_eq!(image::open(output)?.width(), 32);
    assert!(input.exists());
    let report = storage::report(&[row], "csv")?;
    assert!(String::from_utf8(report)?.contains("before,after"));
    Ok(())
}

#[test]
fn invalid_input_leaves_original_unchanged() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("invalid.json");
    fs::write(&input, "{broken}")?;
    let settings = Settings {
        output: dir.path().join("out"),
        ..Settings::default()
    };
    let options = Options {
        cleanup_json: true,
        ..Options::default()
    };
    let error = engine::process(
        &input,
        &options,
        Mode::Compress,
        &settings,
        &Arc::new(AtomicBool::new(false)),
        false,
    )
    .err()
    .ok_or("Expected error")?;
    assert_eq!(error.code, "E_JSON");
    assert_eq!(fs::read_to_string(input)?, "{broken}");
    Ok(())
}
