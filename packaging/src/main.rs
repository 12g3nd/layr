use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

const REGISTER: &str = include_str!("../register.js");
const WORKER: &str = include_str!("../service-worker.js");

fn inventory(root: &Path, dir: &Path, assets: &mut BTreeMap<String, String>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || name.starts_with("Open Layr") || name == "sw.js" {
            continue;
        }
        if entry.file_type()?.is_dir() {
            inventory(root, &path, assets)?;
        } else if entry.file_type()?.is_file() {
            let relative = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let digest = Sha256::digest(fs::read(&path)?);
            assets.insert(relative, format!("sha256-{}", STANDARD.encode(digest)));
        }
    }
    Ok(())
}

fn package(stage: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let index = stage.join("index.html");
    let html = fs::read_to_string(&index)?;
    let tag = r#"<script defer src="./offline-register.js"></script>"#;
    if !html.contains(tag) {
        if !html.contains("</head>") {
            return Err("missing HTML head in generated shell".into());
        }
        fs::write(
            &index,
            html.replacen("</head>", &format!("{tag}</head>"), 1),
        )?;
    }
    fs::write(stage.join("offline-register.js"), REGISTER)?;
    let mut assets = BTreeMap::new();
    inventory(stage, stage, &mut assets)?;
    let manifest = serde_json::to_string(&assets)?;
    let mut digest = Sha256::new();
    digest.update(WORKER);
    digest.update(&manifest);
    let version = format!("{:x}", digest.finalize());
    let shell = serde_json::to_string(&fs::read_to_string(&index)?)?;
    fs::write(
        stage.join("sw.js"),
        WORKER
            .replace("__VERSION__", &version)
            .replace("__MANIFEST__", &manifest)
            .replace("__SHELL_HTML__", &shell),
    )?;
    let launcher = stage.join(if cfg!(windows) {
        "Open Layr.exe"
    } else {
        "Open Layr"
    });
    let paths: Vec<_> = assets.keys().map(String::as_str).chain(["sw.js"]).collect();
    let status = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("open.rs"))
        .args([
            "--edition=2021",
            "-C",
            "opt-level=s",
            "-C",
            "debuginfo=0",
            "-C",
            "strip=symbols",
        ])
        .arg("-o")
        .arg(&launcher)
        .env("LAYR_FILES", paths.join("\n"))
        .status()?;
    if !status.success() {
        return Err("could not build the local launcher".into());
    }
    // MSVC can emit a .pdb alongside the launcher even with debuginfo disabled.
    let symbols = launcher.with_extension("pdb");
    if symbols.is_file() {
        fs::remove_file(symbols)?;
    }
    println!(
        "Layr offline shell {} ({} assets)",
        &version[..12],
        assets.len()
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if env::var("TRUNK_PROFILE").as_deref() == Ok("release") {
        package(&PathBuf::from(env::var("TRUNK_STAGING_DIR")?))?;
    }
    Ok(())
}
