//! Offline drift check: the committed components match their recorded sources.
//!
//! `components/SOURCE_HASH` holds a BLAKE3 hash over every file the
//! components are built from (see `SOURCE_ROOTS` and `OPTIONAL_ROOTS`) and
//! over the locked versions of the guests' dependency closure. `regen.sh`
//! rewrites it by running this test with `LATTICE_DEMO_WRITE_SOURCE_HASH=1`.

#![expect(
    clippy::expect_used,
    reason = "test helpers fail loudly when source files are unreadable"
)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

/// Repo-relative files and directories compiled into the components.
const SOURCE_ROOTS: [&str; 11] = [
    "crates/apps/demo/common",
    "crates/apps/demo/runner",
    "crates/apps/demo/viewer",
    "crates/app-sdk/guest",
    "crates/app-sdk/view-tree",
    "crates/app-sdk/input-events",
    "crates/sync/state",
    "crates/app-sdk/wasm-runtime/wit",
    "rust-toolchain.toml",
    "Cargo.toml",
    "crates/hosts/wasm-engine/fixtures/componentize",
];

/// Build configuration hashed only when present.
const OPTIONAL_ROOTS: [&str; 1] = [".cargo/config.toml"];

/// Guest crates whose resolved dependency closure is hashed.
const GUEST_CRATES: [&str; 2] = ["lattice-demo-runner", "lattice-demo-viewer"];

/// Target the committed components are built for.
const GUEST_TARGET: &str = "wasm32-unknown-unknown";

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
    for source in OPTIONAL_ROOTS {
        if root.join(source).exists() {
            collect(&root, Path::new(source), &mut files);
        }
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
    hasher.update(b"lock\0");
    for package in locked_closure() {
        hasher.update(package.as_bytes());
        hasher.update(b"\n");
    }
    hasher.finalize().to_hex().to_string()
}

/// Sorted `name@version` plus source of every non-dev package the guests
/// reach for `GUEST_TARGET`, read from `Cargo.lock` through `cargo metadata`.
///
/// Only this closure is hashed, so unrelated lockfile changes need no regen.
/// Path packages omit their source, which embeds this machine's layout.
fn locked_closure() -> BTreeSet<String> {
    let metadata = cargo_metadata();
    let packages = metadata["packages"].as_array().expect("packages array");
    let nodes = metadata["resolve"]["nodes"]
        .as_array()
        .expect("resolve nodes");
    let mut stack: Vec<&str> = packages
        .iter()
        .filter(|package| GUEST_CRATES.contains(&package["name"].as_str().unwrap_or_default()))
        .filter_map(|package| package["id"].as_str())
        .collect();
    assert_eq!(
        stack.len(),
        GUEST_CRATES.len(),
        "every guest crate resolves"
    );
    let mut seen = BTreeSet::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        let node = nodes
            .iter()
            .find(|node| node["id"].as_str() == Some(id))
            .expect("resolved node exists");
        let deps = node["deps"].as_array().expect("deps array");
        stack.extend(
            deps.iter()
                .filter(|dep| is_non_dev(dep))
                .filter_map(|dep| dep["pkg"].as_str()),
        );
    }
    packages
        .iter()
        .filter(|package| seen.contains(package["id"].as_str().unwrap_or_default()))
        .map(|package| {
            let name = package["name"].as_str().expect("package name");
            let version = package["version"].as_str().expect("package version");
            let source = package["source"].as_str().unwrap_or("path");
            format!("{name}@{version} {source}")
        })
        .collect()
}

fn is_non_dev(dep: &Value) -> bool {
    dep["dep_kinds"].as_array().is_some_and(|kinds| {
        kinds
            .iter()
            .any(|kind| kind["kind"].as_str() != Some("dev"))
    })
}

fn cargo_metadata() -> Value {
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--format-version", "1", "--offline", "--locked"])
        .args(["--filter-platform", GUEST_TARGET])
        .arg("--manifest-path")
        .arg(repo_root().join("Cargo.toml"))
        .output()
        .expect("cargo metadata runs");
    assert!(
        output.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("cargo metadata emits JSON")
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
