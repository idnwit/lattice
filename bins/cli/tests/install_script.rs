//! Runs `install.sh` against a release directory on disk, with the real
//! `lattice` program and stand-ins for the other ones
//! (`docs/specs/operations/01-install-update.md`).
#![cfg(target_os = "linux")]
#![expect(
    clippy::expect_used,
    reason = "test failures are explicit harness failures"
)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const RELAY: &str = "udp://192.0.2.7:7000";

struct Machine {
    root: tempfile::TempDir,
}

impl Machine {
    fn new() -> Self {
        let machine = Self {
            root: tempfile::tempdir().expect("tempdir"),
        };
        let target = format!("{}-unknown-linux-musl", std::env::consts::ARCH);
        let real = fs::read(env!("CARGO_BIN_EXE_lattice")).expect("lattice program");
        machine.list(&["dev", "latticed-v0.2.0"]);
        machine.publish("lattice", &target, &real);
        for name in ["latticed", "latticed-proc", "lattice-relay"] {
            machine.publish(name, &target, b"#!/bin/sh\n");
        }
        machine.publish("lattice-deck", "x86_64-unknown-linux-gnu", b"#!/bin/sh\n");
        machine
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn data(&self, home: &str, name: &str) -> PathBuf {
        self.path(home).join(".local/share").join(name)
    }

    fn config(&self, home: &str, name: &str) -> String {
        fs::read_to_string(self.data(home, name).join("config.toml")).expect("config")
    }

    /// Writes the release list as the GitHub API answers it, newest first.
    fn list(&self, tags: &[&str]) {
        let releases: Vec<_> = tags
            .iter()
            .map(|tag| serde_json::json!({ "id": 1, "tag_name": tag, "draft": false }))
            .collect();
        let text = serde_json::to_string(&releases).expect("release list");
        fs::create_dir_all(self.path("releases")).expect("releases");
        fs::write(self.path("releases/list.json"), text).expect("release list");
    }

    /// Packs one program as its release asset with a `.sha256` file.
    fn publish(&self, name: &str, target: &str, bytes: &[u8]) {
        let stage = self.path("stage");
        let dev = self.path("releases/dev");
        fs::create_dir_all(&stage).expect("stage");
        fs::create_dir_all(&dev).expect("releases");
        let program = stage.join(name);
        fs::write(&program, bytes).expect("program");
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("mode");
        let asset = format!("{name}-{target}.tar.gz");
        let packed = Command::new("tar")
            .arg("-C")
            .arg(&stage)
            .arg("-czf")
            .arg(dev.join(&asset))
            .arg(name)
            .status()
            .expect("tar");
        assert!(packed.success(), "case=pack_{name}");
        let sum = Command::new("sha256sum")
            .arg(&asset)
            .current_dir(&dev)
            .output()
            .expect("sha256sum");
        fs::write(dev.join(format!("{asset}.sha256")), sum.stdout).expect("checksum");
    }

    /// Runs the script for one home directory, with no terminal to ask on.
    fn install(&self, home: &str, args: &[&str]) -> Output {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../install.sh");
        fs::create_dir_all(self.path(home)).expect("home");
        Command::new("sh")
            .arg(script)
            .args(args)
            .args(["--yes", "--no-service"])
            .env_clear()
            .env("PATH", std::env::var_os("PATH").expect("PATH"))
            .env("HOME", self.path(home))
            .env(
                "LATTICE_RELEASES_API",
                format!("file://{}", self.path("releases/list.json").display()),
            )
            .env(
                "LATTICE_RELEASES_URL",
                format!("file://{}", self.path("releases").display()),
            )
            .output()
            .expect("install.sh runs")
    }

    fn installed(&self, home: &str, args: &[&str]) -> String {
        let output = self.install(home, args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "case={args:?} stderr={stderr}");
        String::from_utf8(output.stdout).expect("UTF-8 output")
    }

    fn pairing_text(&self, home: &str, data: &str) -> String {
        let output = Command::new(env!("CARGO_BIN_EXE_lattice"))
            .arg("--data-dir")
            .arg(self.data(home, data))
            .arg("pair")
            .output()
            .expect("lattice pair");
        String::from_utf8(output.stdout).expect("UTF-8 payload")
    }
}

fn peers(config: &str) -> usize {
    config.matches("[[peers]]").count()
}

#[cfg(target_arch = "x86_64")]
#[test]
fn deck_and_worker_on_one_machine_are_paired_and_a_second_run_changes_nothing() {
    let machine = Machine::new();
    machine.installed("home", &["deck", "worker"]);
    let worker = machine.config("home", "lattice-worker");
    let deck = machine.config("home", "lattice");
    assert!(worker.contains("/ip4/127.0.0.1/udp/7100"), "case=loopback");
    assert_eq!((peers(&worker), peers(&deck)), (1, 1), "case=paired");
    let entry = machine
        .path("home")
        .join(".local/share/applications/dev.lattice.deck.desktop");
    assert!(entry.exists(), "case=menu_entry");

    let again = machine.installed("home", &["deck", "worker"]);
    assert_eq!(again.matches("is up to date").count(), 4, "case=kept");
    assert!(!again.contains("downloading"), "case=no_download");
    assert_eq!(
        machine.config("home", "lattice-worker"),
        worker,
        "case=worker"
    );
    assert_eq!(machine.config("home", "lattice"), deck, "case=deck");
}

#[cfg(target_arch = "x86_64")]
#[test]
fn a_relayed_worker_and_a_deck_on_two_machines_pair_by_text() {
    let machine = Machine::new();
    machine.installed("server", &["worker", "--relay", RELAY]);
    assert!(
        machine.config("server", "lattice-worker").contains(RELAY),
        "case=worker_relay"
    );
    let text = machine.pairing_text("server", "lattice-worker");
    assert!(text.contains("\"name\":\""), "case=IU-52 {text}");
    let shown = machine.installed("laptop", &["deck", "--pair", text.trim()]);
    let deck = machine.config("laptop", "lattice");
    assert_eq!(peers(&deck), 1, "case=deck_pins_worker");
    assert!(deck.contains(RELAY), "case=deck_learns_relay");
    let back = machine.pairing_text("laptop", "lattice");
    assert!(shown.contains(back.trim()), "case=shows_the_way_back");
}

#[test]
fn a_wrong_checksum_replaces_nothing() {
    let machine = Machine::new();
    machine.installed("home", &["worker"]);
    let program = machine.path("home/.local/bin/latticed");
    let before = fs::read(&program).expect("installed program");
    let target = format!("{}-unknown-linux-musl", std::env::consts::ARCH);
    machine.publish("latticed", &target, b"#!/bin/sh\n# new\n");
    machine.publish("latticed-proc", &target, b"#!/bin/sh\n# new\n");
    let asset = machine.path(&format!("releases/dev/latticed-proc-{target}.tar.gz"));
    fs::write(asset, b"damaged").expect("damage");

    let output = machine.install("home", &["worker"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "case=fails");
    assert!(stderr.contains("wrong checksum"), "case=reason {stderr}");
    assert_eq!(fs::read(&program).expect("program"), before, "case=kept");
}

#[test]
fn a_changed_program_is_replaced_and_uninstall_keeps_the_configuration() {
    let machine = Machine::new();
    machine.installed("home", &["worker"]);
    let target = format!("{}-unknown-linux-musl", std::env::consts::ARCH);
    machine.publish("latticed", &target, b"#!/bin/sh\n# new\n");
    let output = machine.installed("home", &["worker"]);
    assert_eq!(output.matches("downloading").count(), 1, "case=only_one");
    let program = machine.path("home/.local/bin/latticed");
    let bytes = fs::read(&program).expect("program");
    assert_eq!(bytes, b"#!/bin/sh\n# new\n", "case=replaced");

    machine.installed("home", &["uninstall"]);
    assert!(!program.exists(), "case=removed");
    machine.config("home", "lattice-worker");
}

#[test]
fn a_dry_run_or_a_refused_argument_writes_nothing() {
    let machine = Machine::new();
    machine.installed("home", &["worker", "--dry-run"]);
    for args in [
        &["worker", "--relay", "relay.example:7000"][..],
        &["worker", "--port", "0"],
        &["worker", "--reach", "moon"],
        &["worker", "--version", "stable"],
        &["worker", "--version", "v1/../dev"],
        &["tab"],
        &[],
    ] {
        let output = machine.install("home", args);
        assert!(!output.status.success(), "case={args:?}");
    }
    let left = fs::read_dir(machine.path("home")).expect("home").count();
    assert_eq!(left, 0, "case=empty_home");
}

#[test]
fn the_newest_version_is_the_default_and_dev_stays_dev() {
    let machine = Machine::new();
    let shown = machine.installed("early", &["relay"]);
    assert!(shown.contains("version dev"), "case=no_version_yet");

    let releases = machine.path("releases");
    fs::rename(releases.join("dev"), releases.join("v0.3.0")).expect("version assets");
    machine.list(&["latticed-v0.9.0", "v0.3.0", "dev", "v0.2.0"]);
    let shown = machine.installed("home", &["relay"]);
    assert!(shown.contains("version v0.3.0"), "case=newest {shown}");
    let shown = machine.installed("home", &["relay", "--version", "v0.3.0"]);
    assert!(shown.contains("lattice is up to date"), "case=named");

    fs::rename(releases.join("v0.3.0"), releases.join("dev")).expect("dev assets");
    let shown = machine.installed("early", &["relay"]);
    assert!(shown.contains("version dev"), "case=dev_stays {shown}");

    fs::remove_file(releases.join("list.json")).expect("no list");
    let output = machine.install("home", &["relay"]);
    assert!(!output.status.success(), "case=no_silent_switch_to_dev");
}
