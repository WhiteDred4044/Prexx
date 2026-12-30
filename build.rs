use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=locales");
    let mut bundles = String::from("const BUNDLES: &[(&str, &str)] = &[\n");
    let mut paths = fs::read_dir("locales")?
        .map(|e| e.map(|v| v.path()))
        .collect::<Result<Vec<_>, _>>()?;
    paths.sort();
    for path in paths {
        if path.extension().and_then(|v| v.to_str()) != Some("json") {
            continue;
        }
        let Some(code) = path.file_stem().and_then(|v| v.to_str()) else {
            continue;
        };
        let absolute = fs::canonicalize(&path)?;
        bundles.push_str(&format!("({code:?}, include_str!({absolute:?})),\n"));
    }
    bundles.push_str("];\n");
    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or("Missing OUT_DIR")?);
    fs::write(out.join("bundles.rs"), bundles)?;
    tauri_build::build();
    Ok(())
}
