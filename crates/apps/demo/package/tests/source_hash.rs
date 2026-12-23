//! Offline drift check: the committed components match their recorded sources.
//!
//! `components/SOURCE_HASH` holds a BLAKE3 hash over every guest-side file the
//! frozen 1.0 components are built from (see `SOURCE_ROOTS` and
//! `OPTIONAL_ROOTS`) and over the locked versions of the guests' dependency
//! closure. `regen.sh` rewrites it by running this test with
//! `LATTICE_DEMO_WRITE_SOURCE_HASH=1`.
//!
//! The raw root `Cargo.toml` is not hashed: unrelated workspace members and
//! dependencies evolve independently of the frozen 1.0 guests. Instead the
//! hash includes a canonical extraction of guest-build-relevant workspace
//! configuration: `[workspace] resolver` when present, `[workspace.package]`
//! `edition` and `rust-version`, and every `[profile*]`/`[workspace.lints*]`
//! entry when present. Guest dependency versions, sources, and resolved
//! feature sets stay covered by the locked dependency closure.
//!
//! Frozen 1.0 contract sources are excluded from the hash: the append-only
//! contract crates `crates/app-sdk/view-tree` and `crates/app-sdk/input-events`,
//! the guest SDK source under `crates/app-sdk/guest`, and the WIT snapshot
//! under `crates/app-sdk/wasm-runtime/wit`. Additive 1.1 changes to those
//! directories must not invalidate the frozen 1.0 package hashes. Their frozen
//! 1.0 contract baseline is tracked explicitly by hashing
//! `crates/app-sdk/guest/FROZEN_1_0_CONTRACTS.md`; contract golden tests and
//! `crates/hosts/app-runtime/tests/frozen_packages.rs` prove the visible v0
//! behavior of the committed components under the current contracts.

#![expect(
    clippy::expect_used,
    reason = "test helpers fail loudly when source files are unreadable"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

/// Repo-relative guest-side files and directories compiled into the frozen
/// 1.0 components. Frozen contract crates are excluded; see the module docs.
const SOURCE_ROOTS: [&str; 7] = [
    "crates/apps/demo/common",
    "crates/apps/demo/runner",
    "crates/apps/demo/viewer",
    "crates/sync/state",
    "crates/app-sdk/guest/FROZEN_1_0_CONTRACTS.md",
    "rust-toolchain.toml",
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

/// Canonical guest-build-relevant workspace configuration from the root
/// manifest. Unrelated members, dependencies, and workspace metadata are
/// ignored; guest dependency changes are covered by `locked_closure`.
fn guest_workspace_config(text: &str) -> String {
    let mut entries: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut section = String::new();
    let mut pending: Option<(String, Option<String>, String)> = None;
    for raw in text.lines() {
        let stripped = strip_comment(raw);
        let line = stripped.trim();
        if let Some((pending_section, key, value)) = pending.take() {
            let merged = merge_line(value, line);
            if value_complete(&merged) {
                if let Some(key) = key {
                    entries.insert((pending_section, key), canonical_value(&merged));
                }
            } else {
                pending = Some((pending_section, key, merged));
            }
            continue;
        }
        if line.is_empty() {
            continue;
        }
        if let Some(name) = table_header(line) {
            section = name;
            continue;
        }
        if let Some((key, value)) = split_assignment(line) {
            let wanted = if wants_key(&section, &key) {
                Some(key)
            } else {
                None
            };
            if value_complete(&value) {
                if let Some(key) = wanted {
                    entries.insert((section.clone(), key), canonical_value(&value));
                }
            } else {
                pending = Some((section.clone(), wanted, value));
            }
        }
    }
    if let Some((section, Some(key), value)) = pending {
        entries.insert((section, key), canonical_value(&value));
    }
    render_config(&entries)
}

fn render_config(entries: &BTreeMap<(String, String), String>) -> String {
    let mut out = String::new();
    let mut current = String::new();
    for ((section, key), value) in entries {
        if *section != current {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push('[');
            out.push_str(section);
            out.push_str("]\n");
            current = section.clone();
        }
        out.push_str(key);
        out.push('=');
        out.push_str(value);
        out.push('\n');
    }
    out
}

fn wants_key(section: &str, key: &str) -> bool {
    match section {
        "workspace" => key == "resolver",
        "workspace.package" => matches!(key, "edition" | "rust-version"),
        _ => wants_table(section),
    }
}

fn wants_table(section: &str) -> bool {
    matches!(section, "profile" | "workspace.lints")
        || section.starts_with("profile.")
        || section.starts_with("workspace.lints.")
}

fn merge_line(mut accumulated: String, line: &str) -> String {
    if !line.is_empty() {
        if !accumulated.is_empty() {
            accumulated.push(' ');
        }
        accumulated.push_str(line);
    }
    accumulated
}

fn strip_comment(line: &str) -> String {
    let mut out = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in line.chars() {
        if let Some(active) = quote {
            out.push(ch);
            advance_string(active, ch, &mut quote, &mut escaped);
        } else if ch == '#' {
            break;
        } else {
            if ch == '"' || ch == '\'' {
                quote = Some(ch);
            }
            out.push(ch);
        }
    }
    out
}

fn advance_string(active: char, ch: char, quote: &mut Option<char>, escaped: &mut bool) {
    if active == '"' && *escaped {
        *escaped = false;
    } else if active == '"' && ch == '\\' {
        *escaped = true;
    } else if ch == active {
        *quote = None;
    }
}

fn table_header(line: &str) -> Option<String> {
    if !line.starts_with('[') || !line.ends_with(']') || line.starts_with("[[") {
        return None;
    }
    let inner = line.strip_prefix('[')?.strip_suffix(']')?.trim();
    Some(inner.to_owned())
}

fn split_assignment(line: &str) -> Option<(String, String)> {
    let index = find_outside_strings(line, '=')?;
    let key = line.get(..index)?.trim().to_owned();
    let value = line.get(index + 1..)?.trim().to_owned();
    if key.is_empty() {
        return None;
    }
    Some((key, value))
}

fn find_outside_strings(text: &str, target: char) -> Option<usize> {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (index, ch) in text.char_indices() {
        if let Some(active) = quote {
            advance_string(active, ch, &mut quote, &mut escaped);
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch == target {
            return Some(index);
        }
    }
    None
}

fn value_complete(value: &str) -> bool {
    let mut brackets = 0_i32;
    let mut braces = 0_i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in value.chars() {
        if let Some(active) = quote {
            advance_string(active, ch, &mut quote, &mut escaped);
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '[' => brackets += 1,
            ']' => brackets -= 1,
            '{' => braces += 1,
            '}' => braces -= 1,
            _ => {}
        }
    }
    brackets == 0 && braces == 0 && quote.is_none()
}

fn canonical_value(value: &str) -> String {
    let mut out = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut pending_space = false;
    for ch in value.chars() {
        if let Some(active) = quote {
            out.push(ch);
            advance_string(active, ch, &mut quote, &mut escaped);
            continue;
        }
        if ch == '"' || ch == '\'' {
            if pending_space && needs_space(out.chars().last()) {
                out.push(' ');
            }
            pending_space = false;
            quote = Some(ch);
            out.push(ch);
        } else if ch.is_whitespace() {
            pending_space = true;
        } else if is_punctuation(ch) {
            pending_space = false;
            out.push(ch);
        } else {
            if pending_space && needs_space(out.chars().last()) {
                out.push(' ');
            }
            pending_space = false;
            out.push(ch);
        }
    }
    out
}

fn is_punctuation(ch: char) -> bool {
    matches!(ch, '[' | ']' | '{' | '}' | '=' | ',')
}

fn needs_space(last: Option<char>) -> bool {
    last.is_some_and(|ch| !is_punctuation(ch))
}

/// Sorted tracked source keys and repo-relative paths under `root`.
fn tracked_sources(root: &Path) -> Vec<(String, PathBuf)> {
    let mut files = Vec::new();
    for source in SOURCE_ROOTS {
        collect(root, Path::new(source), &mut files);
    }
    for source in OPTIONAL_ROOTS {
        if root.join(source).exists() {
            collect(root, Path::new(source), &mut files);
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
    keyed
}

/// Hashes each file as: path with `/` separators, NUL, length (u64 LE), bytes.
fn source_hash() -> String {
    let root = repo_root();
    let mut hasher = blake3::Hasher::new();
    for (key, file) in tracked_sources(&root) {
        let bytes = fs::read(root.join(file)).expect("source file is readable");
        hasher.update(key.as_bytes());
        hasher.update(&[0]);
        hasher.update(&(bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
    }
    hasher.update(b"workspace-config\0");
    let manifest =
        fs::read_to_string(root.join("Cargo.toml")).expect("workspace manifest is readable");
    let config = guest_workspace_config(&manifest);
    hasher.update(&(config.len() as u64).to_le_bytes());
    hasher.update(config.as_bytes());
    hasher.update(b"lock\0");
    for package in locked_closure() {
        hasher.update(package.as_bytes());
        hasher.update(b"\n");
    }
    hasher.finalize().to_hex().to_string()
}

/// Sorted `name@version source features=[...]` of every non-dev package the
/// guests reach for `GUEST_TARGET`, read from `Cargo.lock` through
/// `cargo metadata`. Resolved features catch feature toggles inherited through
/// workspace dependency declarations.
///
/// Only this closure is hashed, so unrelated lockfile changes need no regen.
/// Path packages omit their source, which embeds this machine's layout.
fn locked_closure() -> BTreeSet<String> {
    closure_lines(&cargo_metadata(), &GUEST_CRATES)
}

fn closure_lines(metadata: &Value, guest_crates: &[&str]) -> BTreeSet<String> {
    let packages = metadata["packages"].as_array().expect("packages array");
    let nodes = metadata["resolve"]["nodes"]
        .as_array()
        .expect("resolve nodes");
    let mut stack: Vec<&str> = packages
        .iter()
        .filter(|package| guest_crates.contains(&package["name"].as_str().unwrap_or_default()))
        .filter_map(|package| package["id"].as_str())
        .collect();
    assert_eq!(
        stack.len(),
        guest_crates.len(),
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
        let node_pkg = packages
            .iter()
            .find(|package| package["id"].as_str() == Some(id))
            .expect("package exists");
        let node_name = node_pkg["name"].as_str();
        let is_guest_sdk = node_name == Some("lattice-app-guest") && node_pkg["source"].is_null();
        let is_wit_bindgen = node_name == Some("wit-bindgen");
        let deps = node["deps"].as_array().expect("deps array");
        stack.extend(
            deps.iter()
                .filter(|dep| is_non_dev(dep))
                // `futures` is optional behind `lattice-app-guest/async` and
                // `wit-bindgen/async-spawn`, enabled by sibling 1.4+ apps.
                .filter(|dep| {
                    !((is_guest_sdk || is_wit_bindgen) && dep["name"].as_str() == Some("futures"))
                })
                .filter_map(|dep| dep["pkg"].as_str()),
        );
    }
    packages
        .iter()
        .filter(|package| seen.contains(package["id"].as_str().unwrap_or_default()))
        .map(|package| closure_line(package, nodes))
        .collect()
}

fn closure_line(package: &Value, nodes: &[Value]) -> String {
    let name = package["name"].as_str().expect("package name");
    let version = package["version"].as_str().expect("package version");
    let source = package["source"].as_str().unwrap_or("path");
    let id = package["id"].as_str().expect("package id");
    let node = nodes
        .iter()
        .find(|node| node["id"].as_str() == Some(id))
        .expect("resolved node exists");
    let mut features: Vec<&str> = node["features"]
        .as_array()
        .map(|values| values.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    // `cargo metadata` unifies features across sibling workspace members; frozen 1.0
    // guests are built alone by `regen.sh` and never enable additive SDK worlds.
    if name == "lattice-app-guest" && source == "path" {
        features.retain(|feature| !matches!(*feature, "v1_2" | "async" | "v1_4"));
    }
    if name == "wit-bindgen" {
        features.retain(|feature| *feature != "async-spawn");
    }
    // The relay's web server turns on `default`, which only names `std`; that
    // one is on for the guests anyway and stays hashed.
    if name == "serde_core" {
        features.retain(|feature| *feature != "default");
    }
    features.sort_unstable();
    format!(
        "{name}@{version} {source} features=[{}]",
        features.join(",")
    )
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
fn workspace_config_extraction_is_stable_across_unrelated_changes() {
    let manifest =
        fs::read_to_string(repo_root().join("Cargo.toml")).expect("workspace manifest is readable");
    let base = guest_workspace_config(&manifest);
    let with_member = manifest.replacen(
        "members = [",
        "members = [\n    \"crates/hosts/proc/dummy\",",
        1,
    );
    let with_dependency = manifest.replacen(
        "[workspace.dependencies]",
        "[workspace.dependencies]\ndummy = \"1\"",
        1,
    );
    assert_eq!(guest_workspace_config(&with_member), base, "case=member");
    assert_eq!(
        guest_workspace_config(&with_dependency),
        base,
        "case=dependency"
    );
    let changed = manifest.replacen("edition = \"2024\"", "edition = \"2021\"", 1);
    assert_ne!(guest_workspace_config(&changed), base, "case=edition");
}

#[test]
fn workspace_config_extraction_canonicalizes_relevant_sections() {
    let base = "[workspace]\nresolver = \"3\"\nmembers = [\"a\"]\n[workspace.package]\nedition = \"2024\"\nrust-version = \"1.97\"\nrepository = \"x\"\n[workspace.dependencies]\nfoo = \"1\"\n[profile.release]\ncodegen-units = 1\n[workspace.lints.rust]\nunsafe_code = \"forbid\"\n";
    let reordered = "# comment\n[workspace]\nmembers = [\"b\", \"c\"]\nresolver=\"3\"\n[workspace.package]\nrust-version = \"1.97\"\nedition = \"2024\"\nrepository = \"y\"\n[workspace.dependencies]\nbar = \"2\"\n[profile.release]\ncodegen-units=1\n[workspace.lints.rust]\nunsafe_code=\"forbid\"\n";
    assert_eq!(
        guest_workspace_config(base),
        guest_workspace_config(reordered)
    );
    for (from, to) in [
        ("codegen-units = 1", "codegen-units = 2"),
        ("unsafe_code = \"forbid\"", "unsafe_code = \"deny\""),
        ("rust-version = \"1.97\"", "rust-version = \"1.98\""),
        ("resolver = \"3\"", "resolver = \"2\""),
    ] {
        assert_ne!(
            guest_workspace_config(&base.replace(from, to)),
            guest_workspace_config(base),
            "case={from}"
        );
    }
}

#[test]
fn additive_guest_sdk_and_wit_sources_stay_outside_the_frozen_hash() {
    assert!(!SOURCE_ROOTS.contains(&"crates/app-sdk/guest"));
    assert!(!SOURCE_ROOTS.contains(&"crates/app-sdk/wasm-runtime/wit"));
    assert!(SOURCE_ROOTS.contains(&"crates/app-sdk/guest/FROZEN_1_0_CONTRACTS.md"));
    let root = repo_root();
    let keys: Vec<String> = tracked_sources(&root)
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    assert!(
        keys.iter()
            .any(|key| key == "crates/app-sdk/guest/FROZEN_1_0_CONTRACTS.md"),
        "baseline file is hashed explicitly"
    );
    assert!(
        !keys
            .iter()
            .any(|key| key.starts_with("crates/app-sdk/guest/")
                && key != "crates/app-sdk/guest/FROZEN_1_0_CONTRACTS.md"),
        "guest SDK source is excluded"
    );
    assert!(
        !keys
            .iter()
            .any(|key| key.starts_with("crates/app-sdk/wasm-runtime/wit/")),
        "WIT snapshot is excluded"
    );
    assert!(
        !SOURCE_ROOTS
            .iter()
            .any(|root| *root == "crates/app-sdk/guest"
                || *root == "crates/app-sdk/wasm-runtime/wit"),
        "additive files under excluded directories cannot enter the hash"
    );
}

#[test]
fn locked_closure_tracks_guest_dependency_features_only() {
    let metadata = cargo_metadata();
    let base = closure_lines(&metadata, &GUEST_CRATES);
    assert!(
        base.iter()
            .any(|line| line.contains("wit-bindgen@0.63.0") && line.contains("features=[")),
        "resolved guest features are hashed"
    );
    let mut changed = metadata.clone();
    let id = changed["packages"]
        .as_array()
        .expect("packages")
        .iter()
        .find(|package| package["name"].as_str() == Some("wit-bindgen"))
        .and_then(|package| package["id"].as_str())
        .expect("wit-bindgen package")
        .to_owned();
    let node = changed["resolve"]["nodes"]
        .as_array_mut()
        .expect("nodes")
        .iter_mut()
        .find(|node| node["id"].as_str() == Some(id.as_str()))
        .expect("wit-bindgen node");
    node["features"]
        .as_array_mut()
        .expect("features")
        .push(Value::String("probe_feature".to_owned()));
    assert_ne!(
        closure_lines(&changed, &GUEST_CRATES),
        base,
        "case=guest-feature"
    );
    let mut unrelated = metadata;
    unrelated["packages"]
        .as_array_mut()
        .expect("packages")
        .push(serde_json::json!({
            "id": "registry+https://example.invalid#unrelated@1.0.0",
            "name": "unrelated_dep",
            "version": "1.0.0",
            "source": "registry+https://example.invalid"
        }));
    assert_eq!(
        closure_lines(&unrelated, &GUEST_CRATES),
        base,
        "case=unrelated-package"
    );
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
        "demo guest sources changed: frozen 1.0 components no longer match their recorded baseline; see README before regenerating"
    );
}
