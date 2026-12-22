//! Typed read-only filesystem capability boundary of the 1.2.0 `fs-host`
//! interface (`docs/specs/app_sdk/04-fs.md`, `15-wasm-runtime-wit-1-2.md`).

use std::fmt;

use crate::bounds::{
    DIR_LISTING_MAX_ENTRIES, MAX_ETAG_BYTES, RELPATH_MAX_BYTES, TEXT_READ_MAX_BYTES,
};
use crate::error::WasmRuntimeError;

/// A validated project-relative path of FS-3 and FS-33.
///
/// Empty names the project root. Other paths are slash-separated nonempty
/// UTF-8 segments with no leading or trailing slash, no `.` or `..`, no NUL,
/// and at most [`RELPATH_MAX_BYTES`] bytes.
#[derive(Clone, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct RelPath(String);

impl RelPath {
    /// The empty path naming the project root.
    pub fn root() -> Self {
        Self(String::new())
    }

    /// Validates one `RelPath` string.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::InvalidRelPath`] when the path violates FS-33.
    pub fn try_new(path: impl Into<String>) -> Result<Self, WasmRuntimeError> {
        let path = path.into();
        validate_rel_path(&path)?;
        Ok(Self(path))
    }

    /// The path text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether this is the empty root path.
    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }
}

/// Validates one `RelPath` text under FS-33.
///
/// # Errors
///
/// [`WasmRuntimeError::InvalidRelPath`] when the path violates FS-33.
pub fn validate_rel_path(path: &str) -> Result<(), WasmRuntimeError> {
    if path.len() > RELPATH_MAX_BYTES
        || path.starts_with('/')
        || path.ends_with('/')
        || path.bytes().any(|byte| byte == 0)
    {
        return Err(WasmRuntimeError::InvalidRelPath);
    }
    if path.is_empty() {
        return Ok(());
    }
    if path
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return Err(WasmRuntimeError::InvalidRelPath);
    }
    Ok(())
}

/// Validates one `Entry` name as a single path segment (FS-34).
///
/// # Errors
///
/// [`WasmRuntimeError::InvalidFsEntry`] with `what = "name"`.
pub fn validate_entry_name(name: &str) -> Result<(), WasmRuntimeError> {
    if name.len() > RELPATH_MAX_BYTES
        || name.contains('/')
        || name.contains('\0')
        || name == "."
        || name == ".."
    {
        return Err(WasmRuntimeError::InvalidFsEntry { what: "name" });
    }
    Ok(())
}

/// File entry kind of the WIT `entry-kind` enum (WA-28).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum EntryKind {
    /// Regular file.
    File,
    /// Directory.
    Dir,
    /// Symbolic link, reported without following it.
    Symlink,
}

impl EntryKind {
    /// Stable lowercase token matching the WIT spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Dir => "dir",
            Self::Symlink => "symlink",
        }
    }
}

/// One validated directory entry or `stat` result (FS-34, WA-29).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FsEntry {
    name: String,
    kind: EntryKind,
    size: u64,
    mtime: i64,
    etag: Option<String>,
}

impl FsEntry {
    /// Creates one validated entry.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::InvalidFsEntry`] when the name is not a path
    /// segment, `etag` is present on a non-file, missing on a file, or over
    /// [`MAX_ETAG_BYTES`].
    pub fn try_new(
        name: String,
        kind: EntryKind,
        size: u64,
        mtime: i64,
        etag: Option<String>,
    ) -> Result<Self, WasmRuntimeError> {
        validate_entry_name(&name)?;
        match (&etag, kind) {
            (Some(token), EntryKind::File) => {
                if token.is_empty() || token.len() > MAX_ETAG_BYTES {
                    return Err(WasmRuntimeError::InvalidFsEntry { what: "etag" });
                }
            }
            (None, EntryKind::File) => {
                return Err(WasmRuntimeError::InvalidFsEntry { what: "etag" });
            }
            (Some(_), _) => return Err(WasmRuntimeError::InvalidFsEntry { what: "etag" }),
            (None, _) => {}
        }
        Ok(Self {
            name,
            kind,
            size,
            mtime,
            etag,
        })
    }

    /// The entry name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The entry kind.
    pub const fn kind(&self) -> EntryKind {
        self.kind
    }

    /// The entry size in bytes.
    pub const fn size(&self) -> u64 {
        self.size
    }

    /// The modification time in Unix epoch milliseconds.
    pub const fn mtime(&self) -> i64 {
        self.mtime
    }

    /// The file etag token, present only for regular files.
    pub fn etag(&self) -> Option<&str> {
        self.etag.as_deref()
    }
}

/// One validated directory listing (FS-17, FS-36, WA-29).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirListing {
    entries: Vec<FsEntry>,
    truncated: bool,
}

impl DirListing {
    /// Creates one validated listing.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::InvalidFsEntry`] when the list exceeds
    /// [`DIR_LISTING_MAX_ENTRIES`] or is not strictly sorted by `name`.
    pub fn try_new(entries: Vec<FsEntry>, truncated: bool) -> Result<Self, WasmRuntimeError> {
        if entries.len() > DIR_LISTING_MAX_ENTRIES {
            return Err(WasmRuntimeError::InvalidFsEntry { what: "entries" });
        }
        if entries.iter().any(|entry| entry.name.is_empty()) {
            return Err(WasmRuntimeError::InvalidFsEntry { what: "name" });
        }
        if !entries.windows(2).all(|pair| pair[0].name < pair[1].name) {
            return Err(WasmRuntimeError::InvalidFsEntry { what: "order" });
        }
        Ok(Self { entries, truncated })
    }

    /// The sorted entries.
    pub fn entries(&self) -> &[FsEntry] {
        &self.entries
    }

    /// Whether more entries existed past [`DIR_LISTING_MAX_ENTRIES`].
    pub const fn truncated(&self) -> bool {
        self.truncated
    }
}

/// Aggregate filesystem usage returned by `statvfs` (FS-69, WA-57).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct FsUsage {
    total: u64,
    used: u64,
}

impl FsUsage {
    /// Creates one usage record with total and used bytes.
    pub const fn new(total: u64, used: u64) -> Self {
        Self { total, used }
    }

    /// The filesystem size in bytes.
    pub const fn total(self) -> u64 {
        self.total
    }

    /// The used bytes of the filesystem.
    pub const fn used(self) -> u64 {
        self.used
    }
}

/// Typed `fs-error` result of `fs-host` (WA-28, FS-16).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum FsError {
    /// Path does not exist.
    NotFound,
    /// Confinement refused access.
    Denied,
    /// Size exceeds the method or read limit.
    TooLarge,
    /// Other local filesystem failure.
    Io,
    /// Destination already exists.
    Exists,
    /// `if_match` did not match the current file version.
    Changed,
    /// Directory removal requires empty contents.
    NotEmpty,
}

impl FsError {
    /// Stable snake-case token matching [04-fs.md](../../../docs/specs/app_sdk/04-fs.md).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::Denied => "denied",
            Self::TooLarge => "too_large",
            Self::Io => "io",
            Self::Exists => "exists",
            Self::Changed => "changed",
            Self::NotEmpty => "not_empty",
        }
    }
}

impl fmt::Display for FsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::error::Error for FsError {}

/// Validates the byte bound of one `read-text` result (FS-18, WA-30).
///
/// # Errors
///
/// [`WasmRuntimeError::Bound`] with `what = "text-read-bytes"`.
pub fn validate_read_text(text: &str) -> Result<(), WasmRuntimeError> {
    if text.len() > TEXT_READ_MAX_BYTES {
        return Err(WasmRuntimeError::Bound {
            what: "text-read-bytes",
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, kind: EntryKind) -> FsEntry {
        let etag = (kind == EntryKind::File).then(|| "e1".to_owned());
        FsEntry::try_new(name.to_owned(), kind, 1, 2, etag).expect("valid entry")
    }

    #[test]
    fn rel_path_rules_reject_noncanonical_and_escaping_forms() {
        for valid in [
            "",
            "a",
            "a/b",
            "src/main.rs",
            &"a".repeat(RELPATH_MAX_BYTES),
        ] {
            assert_eq!(validate_rel_path(valid), Ok(()), "case=valid:{valid}");
        }
        for invalid in [
            "/a",
            "a/",
            "a//b",
            ".",
            "..",
            "a/./b",
            "a/../b",
            "a\0b",
            &"a".repeat(RELPATH_MAX_BYTES + 1),
        ] {
            assert_eq!(
                validate_rel_path(invalid),
                Err(WasmRuntimeError::InvalidRelPath),
                "case=invalid:{invalid}"
            );
        }
        assert!(RelPath::root().is_root());
        assert_eq!(RelPath::try_new("a/b").expect("valid").as_str(), "a/b");
    }

    #[test]
    fn entry_and_listing_validation_enforce_fs_34_to_36() {
        assert_eq!(EntryKind::File.as_str(), "file");
        assert_eq!(EntryKind::Dir.as_str(), "dir");
        assert_eq!(EntryKind::Symlink.as_str(), "symlink");
        let file = entry("a", EntryKind::File);
        assert_eq!(file.name(), "a");
        assert_eq!(file.kind(), EntryKind::File);
        assert_eq!(file.size(), 1);
        assert_eq!(file.mtime(), 2);
        assert_eq!(file.etag(), Some("e1"));
        assert!(matches!(
            FsEntry::try_new("a".to_owned(), EntryKind::Dir, 0, 0, Some("e".to_owned())),
            Err(WasmRuntimeError::InvalidFsEntry { what: "etag" })
        ));
        assert!(matches!(
            FsEntry::try_new("a".to_owned(), EntryKind::File, 0, 0, None),
            Err(WasmRuntimeError::InvalidFsEntry { what: "etag" })
        ));
        assert!(matches!(
            FsEntry::try_new("a/b".to_owned(), EntryKind::Dir, 0, 0, None),
            Err(WasmRuntimeError::InvalidFsEntry { what: "name" })
        ));
        let root = FsEntry::try_new(String::new(), EntryKind::Dir, 0, 0, None)
            .expect("root stat name is empty");
        assert!(matches!(
            DirListing::try_new(vec![root], false),
            Err(WasmRuntimeError::InvalidFsEntry { what: "name" })
        ));
        let listing = DirListing::try_new(
            vec![entry("a", EntryKind::File), entry("b", EntryKind::Dir)],
            true,
        )
        .expect("sorted listing");
        assert_eq!(listing.entries().len(), 2);
        assert!(listing.truncated());
        assert!(matches!(
            DirListing::try_new(
                vec![entry("b", EntryKind::Dir), entry("a", EntryKind::File)],
                false
            ),
            Err(WasmRuntimeError::InvalidFsEntry { what: "order" })
        ));
        let too_many = (0..=DIR_LISTING_MAX_ENTRIES)
            .map(|index| entry(&format!("{index:05}"), EntryKind::Dir))
            .collect();
        assert!(matches!(
            DirListing::try_new(too_many, false),
            Err(WasmRuntimeError::InvalidFsEntry { what: "entries" })
        ));
    }

    #[test]
    fn fs_69_fs_usage_exposes_total_and_used() {
        let usage = FsUsage::new(4096, 1024);
        assert_eq!(usage.total(), 4096);
        assert_eq!(usage.used(), 1024);
    }

    #[test]
    fn fs_error_tokens_and_read_text_bound_are_exact() {
        let cases = [
            (FsError::NotFound, "not_found"),
            (FsError::Denied, "denied"),
            (FsError::TooLarge, "too_large"),
            (FsError::Io, "io"),
            (FsError::Exists, "exists"),
            (FsError::Changed, "changed"),
            (FsError::NotEmpty, "not_empty"),
        ];
        for (error, want) in cases {
            assert_eq!(error.as_str(), want, "case={want}");
            assert_eq!(error.to_string(), want, "case={want}");
        }
        assert_eq!(validate_read_text(&"x".repeat(TEXT_READ_MAX_BYTES)), Ok(()));
        assert_eq!(
            validate_read_text(&"x".repeat(TEXT_READ_MAX_BYTES + 1)),
            Err(WasmRuntimeError::Bound {
                what: "text-read-bytes"
            })
        );
    }
}
