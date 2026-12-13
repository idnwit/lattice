//! Offline drift check: the committed components match their recorded sources.
//!
//! `components/SOURCE_HASH` holds a BLAKE3 hash over every file the
//! components are built from (see `SOURCE_ROOTS`). `regen.sh` rewrites it by
//! running this test with `LATTICE_DEMO_WRITE_SOURCE_HASH=1`.

#![expect(
    clippy::expect_used,
    reason = "test helpers fail loudly when source files are unreadable"
)]

use std::fs;
use std::path::{Path, PathBuf};

/// Repo-relative files and directories compiled into the components.
const SOURCE_ROOTS: [&str; 9] = [
    "crates/apps/demo/common",
    "crates/apps/demo/runner",
    "crates/apps/demo/viewer",
    "crates/app-sdk/guest",
    "crates/app-sdk/view-tree",
    "crates/app-sdk/input-events",
    "crates/sync/state",
    "crates/app-sdk/wasm-runtime/wit",
    "rust-toolchain.toml",
];

const WRITE_ENV: &str = "LATTICE_DEMO_WRITE_SOURCE_HASH";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..")
}

fn collect(root: &Path, relative: &Path, files: &mut Vec<PathBuf>) {
    let path = root.join(relative);
    if path.is_file() {
        files.push(relative.to_path_buf());
        return;
    }
    for entry in fs::read_dir(&path).expect("source directory is readable") {
        let name = entry.expect("directory entry is readable").file_name();
        collect(root, &relative.join(name), files);
    }
}

/// Hashes each file as: path with `/` separators, NUL, length (u64 LE), bytes.
fn source_hash() -> String {
    let root = repo_root();
    let mut files = Vec::new();
    for source in SOURCE_ROOTS {
        collect(&root, Path::new(source), &mut files);
    }
    let mut keyed: Vec<(String, PathBuf)> = files
        .into_iter()
        .map(|file| {
            let key = file
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            (key, file)
        })
        .collect();
    keyed.sort();
    let mut hasher = blake3::Hasher::new();
    for (key, file) in keyed {
        let bytes = fs::read(root.join(file)).expect("source file is readable");
        hasher.update(key.as_bytes());
        hasher.update(&[0]);
        hasher.update(&(bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
    }
    hasher.finalize().to_hex().to_string()
}

#[test]
fn committed_components_match_recorded_sources() {
    let recorded_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("components/SOURCE_HASH");
    let current = source_hash();
    if std::env::var_os(WRITE_ENV).is_some() {
        fs::write(&recorded_path, format!("{current}\n")).expect("SOURCE_HASH is writable");
    }
    let recorded = fs::read_to_string(&recorded_path).expect("SOURCE_HASH is committed");
    assert_eq!(
        recorded.trim(),
        current,
        "demo component sources changed: run crates/apps/demo/package/regen.sh"
    );
}
