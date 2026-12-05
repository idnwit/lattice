//! Log files of the worker: one rotating file under `<data dir>/logs/` (docs/specs/features/logs.md).
//!
//! No lock: each line is one `append` call, opened in append mode, so the file needs no owner
//! task. Rotation is a rename. A failed write drops its line (rule 13).

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tracing::Subscriber;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields};
use tracing_subscriber::registry::LookupSpan;

/// Source name of this binary's file (rule 2).
pub(crate) const SOURCE: &str = "worker";
/// Largest file before rotation, in bytes (rule 9, proposed).
pub(crate) const MAX_BYTES: u64 = 12 * 1024 * 1024;
/// Rotated files older than this are deleted (rule 11, proposed).
pub(crate) const RETENTION: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// Least severe level written to the file (rule 3, proposed).
pub(crate) const FILE_LEVEL: Level = Level::Info;

/// The five levels of rule 6, most severe first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Level {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl Level {
    pub(crate) fn from_tracing(level: &tracing::Level) -> Self {
        match *level {
            tracing::Level::ERROR => Self::Error,
            tracing::Level::WARN => Self::Warn,
            tracing::Level::INFO => Self::Info,
            tracing::Level::DEBUG => Self::Debug,
            tracing::Level::TRACE => Self::Trace,
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
            Self::Trace => "trace",
        }
    }
}

/// True when an event at `event` is at least as severe as `min` (rule 3).
pub(crate) fn passes(event: Level, min: Level) -> bool {
    event <= min
}

/// The line prefix of rule 4: `time level source module `, with `time` as rule 5.
pub(crate) fn line_prefix(unix_ms: u64, level: Level, source: &str, module: &str) -> String {
    format!(
        "{} {:<5} {} {} ",
        rfc3339_millis(unix_ms),
        level.as_str(),
        source,
        module
    )
}

/// `YYYY-MM-DDTHH:MM:SS.mmmZ` in UTC for `unix_ms` milliseconds since the epoch.
pub(crate) fn rfc3339_millis(unix_ms: u64) -> String {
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

/// The log dir of one source. Cheap to clone: it is the writer handed to `tracing` per event.
#[derive(Debug, Clone)]
pub(crate) struct LogDir {
    dir: PathBuf,
    source: &'static str,
    max_bytes: u64,
}

impl LogDir {
    pub(crate) fn new(dir: &Path, source: &'static str, max_bytes: u64) -> Self {
        Self {
            dir: dir.to_path_buf(),
            source,
            max_bytes,
        }
    }

    /// The file lines go to now.
    pub(crate) fn current(&self) -> PathBuf {
        self.dir.join(format!("{}.log", self.source))
    }

    /// Appends `bytes` to the current file. Rotates first when they would pass the size limit.
    pub(crate) fn append(&self, bytes: &[u8], now_ms: u64) -> io::Result<()> {
        let path = self.current();
        let len = fs::metadata(&path).map_or(0, |m| m.len());
        let grown = len.saturating_add(bytes.len() as u64);
        if len > 0 && grown > self.max_bytes {
            self.rotate(now_ms)?;
        }
        let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
        file.write_all(bytes)
    }

    /// Renames the current file to `<source>-<now_ms>.log`, then deletes rotated files past retention.
    pub(crate) fn rotate(&self, now_ms: u64) -> io::Result<()> {
        fs::rename(
            self.current(),
            self.dir.join(format!("{}-{now_ms}.log", self.source)),
        )?;
        self.prune(now_ms)
    }

    /// Deletes `<source>-<ms>.log` files whose time is older than [`RETENTION`] at `now_ms`.
    pub(crate) fn prune(&self, now_ms: u64) -> io::Result<()> {
        let prefix = format!("{}-", self.source);
        for entry in fs::read_dir(&self.dir)? {
            let name = entry?.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some(stamp) = name
                .strip_prefix(&prefix)
                .and_then(|rest| rest.strip_suffix(".log"))
                .and_then(|ms| ms.parse::<u64>().ok())
            else {
                continue;
            };
            let age = now_ms.saturating_sub(stamp);
            if Duration::from_millis(age) > RETENTION {
                fs::remove_file(self.dir.join(name))?;
            }
        }
        Ok(())
    }
}

impl Write for LogDir {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.append(buf, now_ms())?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogDir {
    type Writer = LogDir;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// Current time in milliseconds since the Unix epoch; 0 before the epoch.
pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Formats an event as rule 4 says: the prefix, then the fields (`message` first, then `key=value`).
pub(crate) struct LineFormat;

impl<S, N> FormatEvent<S, N> for LineFormat
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &tracing::Event<'_>,
    ) -> fmt::Result {
        let meta = event.metadata();
        let level = Level::from_tracing(meta.level());
        writer.write_str(&line_prefix(now_ms(), level, SOURCE, meta.target()))?;
        ctx.format_fields(writer.by_ref(), event)?;
        writeln!(writer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("latticed-logs-{name}-{}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        fs::create_dir_all(&dir).expect("test dir");
        dir
    }

    #[test]
    fn a_line_has_time_level_source_module_then_the_message() {
        let prefix = line_prefix(1_796_290_502_418, Level::Warn, "worker", "latticed::relay");
        assert_eq!(
            prefix, "2026-12-03T09:35:02.418Z warn  worker latticed::relay ",
            "case=prefix"
        );
        let info = line_prefix(0, Level::Info, "proc", "latticed_proc");
        assert_eq!(
            info, "1970-01-01T00:00:00.000Z info  proc latticed_proc ",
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
    fn the_file_level_keeps_info_and_drops_debug() {
        let cases = [
            (Level::Error, true),
            (Level::Info, true),
            (Level::Debug, false),
            (Level::Trace, false),
        ];
        for (event, want) in cases {
            assert_eq!(passes(event, FILE_LEVEL), want, "case={}", event.as_str());
        }
    }

    #[test]
    fn a_line_past_the_size_limit_starts_a_new_file() {
        let dir = scratch("rotate");
        let logs = LogDir::new(&dir, "worker", 100);
        logs.append(&[b'a'; 60], 1_000).expect("first line");
        logs.append(&[b'b'; 60], 2_000).expect("second line");
        let current = fs::read(logs.current()).expect("current file");
        assert_eq!(
            current,
            vec![b'b'; 60],
            "case=current holds the second line"
        );
        let rotated = fs::read(dir.join("worker-2000.log")).expect("rotated file");
        assert_eq!(rotated, vec![b'a'; 60], "case=rotated holds the first line");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_file_at_exactly_the_limit_is_not_rotated() {
        let dir = scratch("exact");
        let logs = LogDir::new(&dir, "worker", 100);
        logs.append(&[b'a'; 100], 1_000).expect("fills the file");
        assert!(
            !dir.join("worker-1000.log").exists(),
            "case=no rotation at the limit"
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rotated_files_past_retention_are_deleted() {
        let dir = scratch("prune");
        let logs = LogDir::new(&dir, "worker", 100);
        let day = 24 * 60 * 60 * 1000;
        fs::write(dir.join("worker-0.log"), b"old").expect("old file");
        fs::write(dir.join("worker-9000000000.log"), b"new").expect("recent file");
        fs::write(dir.join("proc-0.log"), b"other source").expect("other source");
        logs.prune(8 * day).expect("prune");
        assert!(
            !dir.join("worker-0.log").exists(),
            "case=past 7 days is deleted"
        );
        assert!(
            dir.join("worker-9000000000.log").exists(),
            "case=recent is kept"
        );
        assert!(dir.join("proc-0.log").exists(), "case=other source is kept");
        fs::remove_dir_all(&dir).ok();
    }
}
