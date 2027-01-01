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
fn explicit_image_dimensions_are_applied() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("dimensions.png");
    image::RgbImage::from_pixel(100, 50, image::Rgb([30, 60, 90])).save(&input)?;
    let settings = Settings {
        output: dir.path().join("out"),
        ..Settings::default()
    };
    let options = Options {
        image_width: Some(40),
        image_height: Some(30),
        lock_aspect: false,
        ..Options::default()
    };
    let row = engine::process(
        &input,
        &options,
        Mode::Compress,
        &settings,
        &Arc::new(AtomicBool::new(false)),
        false,
    )?;
    let output = row.output.as_ref().ok_or("Missing output")?;
    assert_eq!(image::image_dimensions(output)?, (40, 30));
    Ok(())
}
#[test]
fn compressed_png_is_done_when_smaller() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("texture.png");
    let image = image::RgbImage::from_fn(128, 128, |x, y| {
        image::Rgb([
            ((x * 17 + y * 31) % 256) as u8,
            ((x * 43 + y * 7) % 256) as u8,
            ((x * 11 + y * 53) % 256) as u8,
        ])
    });
    image.save(&input)?;
    let settings = Settings {
        output: dir.path().join("out"),
        ..Settings::default()
    };
    let options = Options {
        quality: 80,
        ..Options::default()
    };
    let row = engine::process(
        &input,
        &options,
        Mode::Compress,
        &settings,
        &Arc::new(AtomicBool::new(false)),
        false,
    )?;
    assert!(row.after < row.before);
    assert_eq!(row.status, "Done");
    assert!(row.output.as_ref().is_some_and(|p| p.is_file()));
    Ok(())
}

#[test]
fn estimate_tracks_target_and_quality() -> Result<(), Box<dyn std::error::Error>> {
    use prexx::model::{SizeUnit, Target};
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("sample.jpg");
    image::RgbImage::from_pixel(100, 100, image::Rgb([30, 60, 90])).save(&input)?;
    let options = Options {
        target: Target::Cap,
        amount: 0.5,
        unit: SizeUnit::KiB,
        margin: 1.0,
        ..Options::default()
    };
    let estimate = prexx::workspace::estimate(&input, &options)?;
    assert!((1..=100).contains(&estimate.suggested_quality));
    let high = prexx::workspace::estimate(
        &input,
        &Options {
            quality: 100,
            ..Options::default()
        },
    )?;
    let low = prexx::workspace::estimate(
        &input,
        &Options {
            quality: 10,
            ..Options::default()
        },
    )?;
    assert!(low.output < high.output);
    Ok(())
}

#[test]
fn size_target_respects_original_dimensions_and_dry_run_writes_nothing(
) -> Result<(), Box<dyn std::error::Error>> {
    use prexx::model::{SizeUnit, Target};
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("sample.png");
    image::RgbImage::from_pixel(100, 50, image::Rgb([30, 60, 90])).save(&input)?;
    let output = dir.path().join("out");
    let settings = Settings {
        output: output.clone(),
        ..Settings::default()
    };
    let options = Options {
        target: Target::Cap,
        amount: 0.01,
        unit: SizeUnit::KiB,
        margin: 1.0,
        ..Options::default()
    };
    let cancel = Arc::new(AtomicBool::new(false));
    engine::process(&input, &options, Mode::Compress, &settings, &cancel, true)?;
    assert!(!output.exists());
    let row = engine::process(&input, &options, Mode::Compress, &settings, &cancel, false)?;
    assert_eq!(
        image::image_dimensions(row.output.as_ref().ok_or("Missing output")?)?,
        (100, 50)
    );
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

#[test]
fn image_prediction_matches_encoded_output_and_progress() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("texture.png");
    let image = image::RgbImage::from_fn(160, 120, |x, y| {
        image::Rgb([
            ((x * 17 + y * 31) % 256) as u8,
            ((x * 43 + y * 7) % 256) as u8,
            ((x * 11 + y * 53) % 256) as u8,
        ])
    });
    image.save(&input)?;
    let settings = Settings {
        output: dir.path().join("out"),
        ..Settings::default()
    };
    let options = Options {
        quality: 60,
        ..Options::default()
    };
    let predicted = prexx::workspace::estimate(&input, &options)?;
    let mut stages = Vec::new();
    let row = engine::process_with_progress(
        &input,
        &options,
        Mode::Compress,
        &settings,
        &Arc::new(AtomicBool::new(false)),
        false,
        &mut |p| stages.push(p),
    )?;
    assert_eq!(predicted.output, row.after);
    assert_eq!(row.status, "Done");
    assert!(stages.len() > 5);
    assert!(stages.windows(2).all(|p| p[0] <= p[1]));
    assert_eq!(stages.last().copied(), Some(1.0));
    Ok(())
}

#[test]
fn converted_image_prediction_uses_requested_format() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("sample.png");
    image::RgbImage::from_pixel(100, 70, image::Rgb([30, 60, 90])).save(&input)?;
    let settings = Settings {
        output: dir.path().join("out"),
        ..Settings::default()
    };
    let options = Options {
        quality: 80,
        format: "jpg".into(),
        ..Options::default()
    };
    let prediction = prexx::workspace::estimate_mode(&input, &options, Mode::CompressConvert)?;
    let row = engine::process(
        &input,
        &options,
        Mode::CompressConvert,
        &settings,
        &Arc::new(AtomicBool::new(false)),
        false,
    )?;
    assert_eq!(prediction.output, row.after);
    assert_eq!(row.status, "Done");
    Ok(())
}
