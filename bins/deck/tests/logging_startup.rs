//! Deck binary startup-log contract: file creation, append across restart,
//! owner-only modes, refusal of unusable or symlinked paths, and stable
//! error codes (`docs/specs/operations/02-logs.md`; LG-2, LG-3, LG-4, LG-17,
//! LG-18).

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use lattice_link_contract::Chain;
use lattice_pairing::{Config, Role, save_config};

const BIN: &str = env!("CARGO_BIN_EXE_lattice-deck");
const LOG_NAME: &str = "lattice-deck.jsonl";

type TestResult = Result<(), Box<dyn Error>>;

fn run_deck(data_dir: &Path) -> std::io::Result<Output> {
    Command::new(BIN).arg("--data-dir").arg(data_dir).output()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn log_path(data_dir: &Path) -> PathBuf {
    data_dir.join("logs").join(LOG_NAME)
}

fn json_lines(path: &Path) -> Result<Vec<serde_json::Value>, Box<dyn Error>> {
    let text = fs::read_to_string(path)?;
    let mut lines = Vec::new();
    for line in text.lines() {
        lines.push(serde_json::from_str(line)?);
    }
    Ok(lines)
}

#[cfg(unix)]
fn mode(path: &Path) -> std::io::Result<u32> {
    use std::os::unix::fs::PermissionsExt as _;
    Ok(fs::metadata(path)?.permissions().mode() & 0o777)
}

#[test]
fn startup_creates_owner_only_log_before_config_and_appends_across_restart() -> TestResult {
    let dir = tempfile::tempdir().expect("temp dir");
    let first = run_deck(dir.path())?;
    assert!(!first.status.success(), "case=first-fails");
    assert!(
        stderr(&first).starts_with("config.io:"),
        "case=config-code stderr={}",
        stderr(&first)
    );
    let log = log_path(dir.path());
    assert!(log.is_file(), "case=log-created");
    #[cfg(unix)]
    {
        assert_eq!(mode(&dir.path().join("logs"))?, 0o700, "case=dir-mode");
        assert_eq!(mode(&log)?, 0o600, "case=file-mode");
    }
    let after_first = json_lines(&log)?;
    let last = after_first.last().expect("first run wrote a line");
    assert_eq!(last["level"], "ERROR", "case=level");
    assert_eq!(last["fields"]["message"], "deck failed", "case=message");
    assert_eq!(last["fields"]["code"], "config.io", "case=code");
    assert!(
        last["timestamp"]
            .as_str()
            .is_some_and(|text| text.ends_with('Z') && text.contains('.')),
        "case=timestamp"
    );

    let second = run_deck(dir.path())?;
    assert!(!second.status.success(), "case=second-fails");
    let after_second = json_lines(&log)?;
    assert!(
        after_second.len() > after_first.len(),
        "case=appended before={} after={}",
        after_first.len(),
        after_second.len()
    );
    let failures = after_second
        .iter()
        .filter(|line| line["fields"]["message"] == "deck failed")
        .count();
    assert!(failures >= 2, "case=two-runs failures={failures}");
    Ok(())
}

#[test]
fn a_role_failure_is_logged_with_deck_role_code() -> TestResult {
    let dir = tempfile::tempdir().expect("temp dir");
    let chain = Chain::direct("192.0.2.1:9000".parse().expect("endpoint"));
    let config = Config::new(Role::Worker, vec![chain], None).expect("worker config");
    save_config(dir.path(), &config)?;
    let output = run_deck(dir.path())?;
    assert!(!output.status.success(), "case=fails");
    assert!(
        stderr(&output).starts_with("deck.role:"),
        "case=deck-role stderr={}",
        stderr(&output)
    );
    let lines = json_lines(&log_path(dir.path()))?;
    let failure = lines
        .iter()
        .rev()
        .find(|line| line["fields"]["message"] == "deck failed")
        .expect("role failure line");
    assert_eq!(failure["fields"]["code"], "deck.role", "case=role-code");
    assert!(
        !lines
            .iter()
            .any(|line| line["fields"]["message"] == "deck node started"),
        "case=no-node"
    );
    Ok(())
}

fn assert_deck_io_failure(root: &Path, detail: &str) -> TestResult {
    let output = run_deck(root)?;
    let text = stderr(&output);
    assert!(!output.status.success(), "case=fails detail={detail}");
    assert!(
        text.starts_with("deck.io:"),
        "case=deck-io detail={detail} stderr={text}"
    );
    assert!(
        text.contains(detail),
        "case=detail detail={detail} stderr={text}"
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn symlinked_or_loose_log_paths_are_deck_io_startup_failures() -> TestResult {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    let root = tempfile::tempdir().expect("temp dir");
    let real = root.path().join("real");
    fs::create_dir(&real)?;
    fs::set_permissions(&real, fs::Permissions::from_mode(0o700))?;
    symlink(&real, root.path().join("logs"))?;
    assert_deck_io_failure(root.path(), "log.symlink")?;
    assert_eq!(
        fs::read_dir(&real)?.count(),
        0,
        "case=dir-symlink-untouched"
    );

    let root = tempfile::tempdir().expect("temp dir");
    let logs = root.path().join("logs");
    fs::create_dir(&logs)?;
    fs::set_permissions(&logs, fs::Permissions::from_mode(0o700))?;
    let target = root.path().join("target");
    fs::write(&target, "keep")?;
    symlink(&target, logs.join(LOG_NAME))?;
    assert_deck_io_failure(root.path(), "log.symlink")?;
    assert_eq!(fs::read_to_string(&target)?, "keep");

    let root = tempfile::tempdir().expect("temp dir");
    let logs = root.path().join("logs");
    fs::create_dir(&logs)?;
    fs::set_permissions(&logs, fs::Permissions::from_mode(0o755))?;
    assert_deck_io_failure(root.path(), "log.permissions")?;
    Ok(())
}

#[test]
fn a_non_directory_log_path_is_a_deck_io_startup_failure() -> TestResult {
    let root = tempfile::tempdir().expect("temp dir");
    fs::write(root.path().join("logs"), "not a directory")?;
    assert_deck_io_failure(root.path(), "log.io")?;
    Ok(())
}

#[test]
fn help_and_version_exit_zero_with_stdout() -> TestResult {
    // DK-21 / IU-13 / IU-18: `--version` exits 0 with a single line on stdout
    // containing two whitespace-separated fields: `lattice-deck <build version>`.
    let version = Command::new(BIN).arg("--version").output()?;
    assert_eq!(version.status.code(), Some(0), "case=version_exit");
    let version_stdout = std::str::from_utf8(&version.stdout)?;
    assert_eq!(version_stdout.lines().count(), 1, "case=DK-21_single_line");
    let version_line = version_stdout
        .strip_suffix('\n')
        .expect("case=DK-21_trailing_lf");
    let fields: Vec<&str> = version_line.split_whitespace().collect();
    assert_eq!(
        fields.len(),
        2,
        "case=DK-21_IU-13_two_fields stdout={version_stdout:?}"
    );
    assert_eq!(fields[0], "lattice-deck", "case=DK-21_package");
    assert_eq!(
        fields[1],
        env!("CARGO_PKG_VERSION"),
        "case=IU-13_build_version"
    );
    assert_eq!(
        version_stdout,
        format!("lattice-deck {}\n", env!("CARGO_PKG_VERSION")),
        "case=version_stdout"
    );
    assert!(version.stderr.is_empty(), "case=version_stderr");

    let help = Command::new(BIN).arg("--help").output()?;
    assert_eq!(help.status.code(), Some(0), "case=help_exit");
    assert!(
        String::from_utf8_lossy(&help.stdout).contains("--data-dir"),
        "case=help_stdout"
    );
    assert!(help.stderr.is_empty(), "case=help_stderr");
    Ok(())
}

#[test]
fn cli_value_errors_use_deck_usage() -> TestResult {
    let cases: &[(&str, &[&str])] = &[
        ("bad_bind", &["--bind", "not-an-addr"]),
        ("bad_width", &["--width", "wide"]),
        ("malformed_worker", &["--worker", "not-hex"]),
        ("malformed_relay", &["--relay", "udp://127.0.0.1:7000"]),
    ];
    for (name, args) in cases {
        let output = Command::new(BIN).args(*args).output()?;
        let text = stderr(&output);
        assert_eq!(
            output.status.code(),
            Some(1),
            "case={name}_exit stderr={text}"
        );
        assert!(
            text.starts_with("deck.usage:"),
            "case={name}_code stderr={text}"
        );
        assert_eq!(
            text.lines().count(),
            1,
            "case={name}_one_line stderr={text}"
        );
    }
    Ok(())
}
