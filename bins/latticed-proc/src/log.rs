//! Log file of the daemon: `<data dir>/logs/proc.log` (docs/specs/features/logs.md).
//!
//! A copy of the pure logic of `bins/latticed/src/logs.rs` (spec 12, proc copy note). Keep the
//! two in sync. std only: this crate may depend on nothing else (`scripts/check-proc-deps.sh`).
//! Errors drop the line (spec 12, rule 13). Nothing is written to stderr here: the existing
//! `eprintln!` lines keep their output.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Source name of this binary's file (spec 12, rule 2).
const SOURCE: &str = "proc";
/// Largest file before rotation, in bytes (spec 12, rule 9).
const MAX_BYTES: u64 = 12 * 1024 * 1024;
/// Rotated files older than this are deleted (spec 12, rule 11).
const RETENTION: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// Data dir override, as `latticed` reads it (spec 01-pairing.md, Files).
const DATA_DIR_ENV: &str = "LATTICE_DATA_DIR";

/// Levels this daemon writes. The file level is `info` (spec 12, rule 3), so there is no
/// `debug` or `trace` here: the daemon never logs at those levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Level {
    Error,
    Warn,
    Info,
}

impl Level {
    fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
        }
    }
}

/// Writes one line `time level proc module message` to `<data dir>/logs/proc.log`.
/// `module` is the Rust module path of the call site. Never panics, never blocks on a lock.
pub(crate) fn write(level: Level, module: &str, message: &str) {
    let Some(dir) = log_dir() else { return };
    let now = now_ms();
    let line = format!("{}{message}\n", line_prefix(now, level, module));
    append(&dir, line.as_bytes(), now).ok();
}

/// `<data dir>/logs`, created with mode 0700. `None` when no data dir or no directory.
fn log_dir() -> Option<PathBuf> {
    let dir = data_dir()?.join("logs");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .ok()?;
    Some(dir)
}

/// The data dir as `latticed` resolves it: `$LATTICE_DATA_DIR`, else the OS data dir.
fn data_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(DATA_DIR_ENV) {
        return Some(PathBuf::from(dir));
    }
    let home = PathBuf::from(std::env::var_os("HOME")?);
    if cfg!(target_os = "macos") {
        return Some(home.join("Library/Application Support/lattice"));
    }
    Some(match std::env::var_os("XDG_DATA_HOME") {
        Some(xdg) => PathBuf::from(xdg).join("lattice"),
        None => home.join(".local/share/lattice"),
    })
}

/// Appends `bytes` to `proc.log`. Rotates first when they would pass [`MAX_BYTES`].
fn append(dir: &Path, bytes: &[u8], now: u64) -> io::Result<()> {
    let path = dir.join(format!("{SOURCE}.log"));
    let len = fs::metadata(&path).map_or(0, |m| m.len());
    let grown = len.saturating_add(u64::try_from(bytes.len()).unwrap_or(u64::MAX));
    if len > 0 && grown > MAX_BYTES {
        fs::rename(&path, dir.join(format!("{SOURCE}-{now}.log")))?;
        prune(dir, now).ok();
    }
    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    file.write_all(bytes)
}

/// Deletes `proc-<ms>.log` files whose time is older than [`RETENTION`] at `now`.
fn prune(dir: &Path, now: u64) -> io::Result<()> {
    let prefix = format!("{SOURCE}-");
    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(stamp) = name
            .strip_prefix(&prefix)
            .and_then(|rest| rest.strip_suffix(".log"))
            .and_then(|ms| ms.parse::<u64>().ok())
        else {
            continue;
        };
        if Duration::from_millis(now.saturating_sub(stamp)) > RETENTION {
            fs::remove_file(dir.join(name))?;
        }
    }
    Ok(())
}

/// The line prefix of spec 12, rule 4: `time level source module `, `time` as rule 5.
fn line_prefix(unix_ms: u64, level: Level, module: &str) -> String {
    format!(
        "{} {:<5} {SOURCE} {module} ",
        rfc3339_millis(unix_ms),
        level.as_str()
    )
}

/// `YYYY-MM-DDTHH:MM:SS.mmmZ` in UTC for `unix_ms` milliseconds since the epoch.
fn rfc3339_millis(unix_ms: u64) -> String {
    let secs = unix_ms / 1000;
    let millis = unix_ms % 1000;
    let days = i64::try_from(secs / 86_400).unwrap_or(i64::MAX);
    let of_day = secs % 86_400;
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{millis:03}Z",
        of_day / 3600,
        (of_day % 3600) / 60,
        of_day % 60
    )
}

/// Howard Hinnant's `civil_from_days`: the proleptic Gregorian date of `days` after 1970-01-01.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (
        y,
        u32::try_from(m).unwrap_or(1),
        u32::try_from(d).unwrap_or(1),
    )
}

/// Current time in milliseconds since the Unix epoch; 0 before the epoch.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("latticed-proc-logs-{name}-{}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        fs::create_dir_all(&dir).expect("test dir");
        dir
    }

    #[test]
    fn a_line_has_time_level_source_module_then_the_message() {
        let prefix = line_prefix(1_796_290_502_418, Level::Warn, "latticed_proc::upgrade");
        assert_eq!(
            prefix, "2026-12-03T09:35:02.418Z warn  proc latticed_proc::upgrade ",
            "case=prefix"
        );
        assert_eq!(
            line_prefix(0, Level::Info, "latticed_proc"),
            "1970-01-01T00:00:00.000Z info  proc latticed_proc ",
            "case=epoch"
        );
    }

    #[test]
    fn the_time_is_utc_with_three_millisecond_digits() {
        assert_eq!(
            rfc3339_millis(951_782_400_999),
            "2000-02-29T00:00:00.999Z",
            "case=leap day"
        );
    }

    #[test]
    fn a_line_past_the_size_limit_starts_a_new_file() {
        let dir = scratch("rotate");
        // A full file is rotated by the next line that would pass the limit.
        fs::write(dir.join("proc.log"), vec![b'a'; MAX_BYTES as usize]).expect("full file");
        append(&dir, &[b'b'; 60], 2_000).expect("second line");
        assert_eq!(
            fs::read(dir.join("proc.log")).expect("current"),
            vec![b'b'; 60],
            "case=current"
        );
        assert_eq!(
            fs::metadata(dir.join("proc-2000.log"))
                .expect("rotated")
                .len(),
            MAX_BYTES,
            "case=rotated holds the full file"
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rotated_files_past_retention_are_deleted() {
        let dir = scratch("prune");
        let day: u64 = 24 * 60 * 60 * 1000;
        fs::write(dir.join("proc-0.log"), b"old").expect("old file");
        fs::write(dir.join("proc-9000000000.log"), b"new").expect("recent file");
        fs::write(dir.join("worker-0.log"), b"other source").expect("other source");
        prune(&dir, 8 * day).expect("prune");
        assert!(
            !dir.join("proc-0.log").exists(),
            "case=past 7 days is deleted"
        );
        assert!(
            dir.join("proc-9000000000.log").exists(),
            "case=recent is kept"
        );
        assert!(
            dir.join("worker-0.log").exists(),
            "case=other source is kept"
        );
        fs::remove_dir_all(&dir).ok();
    }
}
