use std::{
    collections::hash_map::DefaultHasher,
    env, fs,
    hash::{Hash, Hasher},
    path::Path,
};

// Trunk emits stable names for classic workers. Fingerprint their build inputs
// so a new UI always opens matching worker glue and WASM, including worker-only edits.
fn fingerprint(path: &Path, hash: &mut DefaultHasher) {
    path.hash(hash);
    if path.is_file() {
        fs::read(path).expect("read worker build input").hash(hash);
        return;
    }
    let mut entries = fs::read_dir(path)
        .expect("read worker source directory")
        .map(|entry| entry.expect("read source entry").path())
        .collect::<Vec<_>>();
    entries.sort();
    for entry in entries {
        fingerprint(&entry, hash);
    }
}

fn main() {
    let mut hash = DefaultHasher::new();
    for input in [
        "../../Cargo.toml",
        "../../Cargo.lock",
        "../engine/Cargo.toml",
        "../engine/src",
        "../worker/Cargo.toml",
        "../worker/src",
        "Cargo.toml",
        "build.rs",
        "src",
        "layr-worker.js",
    ] {
        println!("cargo:rerun-if-changed={input}");
        fingerprint(Path::new(input), &mut hash);
    }
    env::var("PROFILE").unwrap_or_default().hash(&mut hash);
    env::var("CARGO_ENCODED_RUSTFLAGS")
        .unwrap_or_default()
        .hash(&mut hash);
    println!("cargo:rustc-env=LAYR_WORKER_BUILD={:016x}", hash.finish());
}
