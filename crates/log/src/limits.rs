//! Rotation, retention, line, and buffer bounds: the code constants of
//! `docs/specs/operations/02-logs.md` › Constants (LG-23, LG-24; SM-24).

use tracing::Level;

/// `LOG_FILE_MAX_BYTES`: largest active or rotated file. The active file rotates before a
/// line would grow it past this bound (`docs/specs/operations/02-logs.md`, LG-9, LG-24).
pub(crate) const LOG_FILE_MAX_BYTES: u64 = 8 * 1024 * 1024;

/// `LOG_MAX_FILES`: the active file plus rotated files kept per component; with
/// [`LOG_FILE_MAX_BYTES`] it bounds one component to 64 MiB on disk
/// (`docs/specs/operations/02-logs.md`, LG-11, LG-12, LG-24).
pub(crate) const LOG_MAX_FILES: usize = 8;

/// `LOG_MAX_LINE_BYTES`: largest line, LF included. Larger events have their field values
/// truncated (`docs/specs/operations/02-logs.md`, LG-19, LG-20, LG-23).
pub(crate) const LOG_MAX_LINE_BYTES: usize = 16 * 1024;

/// `LOG_DEFAULT_LEVEL`: lowest level written, in the file and on stderr
/// (`docs/specs/operations/02-logs.md`, LG-8).
pub(crate) const LOG_DEFAULT_LEVEL: Level = Level::INFO;

/// Formatted lines the non-blocking writer buffers between logging threads and the file
/// writer thread. When it is full, new lines are dropped, never waited for. An
/// implementation bound outside the spec's table.
pub(crate) const LOG_BUFFER_LINES: usize = 1024;

/// Longest a stop waits for the writer to flush, so a stuck output (a full stdout pipe nobody
/// reads, a hung disk) never hangs the component's exit. An implementation bound outside the
/// spec's table.
pub(crate) const LOG_STOP_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// Worst-case bytes the writer queue holds: [`LOG_BUFFER_LINES`] full-size lines.
pub(crate) const LOG_BUFFER_MAX_BYTES: usize = 16 * 1024 * 1024;

/// Name of the log directory under a node's data directory, `<data_dir>/logs/`
/// (`docs/specs/operations/02-logs.md` › Location). The relay passes its `--log-dir` instead.
pub const LOG_DIR_NAME: &str = "logs";

// LG-23: every rotated file holds at least one whole line.
const _: () = assert!((LOG_MAX_LINE_BYTES as u64) < LOG_FILE_MAX_BYTES);
// The queue's memory stays within its stated bound.
const _: () = assert!(LOG_BUFFER_LINES * LOG_MAX_LINE_BYTES <= LOG_BUFFER_MAX_BYTES);

/// Bounds of one pipeline; tests shrink them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Limits {
    /// Largest file in bytes.
    pub(crate) max_file_bytes: u64,
    /// Most files kept, the active one included; 0 behaves as 1.
    pub(crate) max_files: usize,
    /// Largest line, LF included.
    pub(crate) max_line_bytes: usize,
}

impl Limits {
    /// The production bounds.
    pub(crate) const DEFAULT: Self = Self {
        max_file_bytes: LOG_FILE_MAX_BYTES,
        max_files: LOG_MAX_FILES,
        max_line_bytes: LOG_MAX_LINE_BYTES,
    };
}
