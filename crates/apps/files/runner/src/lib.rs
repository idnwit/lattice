#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

use lattice_app_guest::fs_host::{self, Entry, EntryKind, FsError};
use lattice_app_guest::sync_state::Node;
use lattice_app_guest::{Runner, export_runner_v1_2};
use lattice_files_common::{
    FilesError, FsDirListing, FsEntry, FsEntryKind, FsPort, FsPortError, RunnerLogic,
};

struct GuestFs;

impl FsPort for GuestFs {
    fn read_dir(&self, path: &str) -> Result<FsDirListing, FsPortError> {
        let listing = fs_host::read_dir(path).map_err(map_fs_error)?;
        Ok(FsDirListing {
            entries: listing.entries.into_iter().map(map_entry).collect(),
            truncated: listing.truncated,
        })
    }
}

fn map_fs_error(error: FsError) -> FsPortError {
    match error {
        FsError::NotFound => FsPortError::NotFound,
        FsError::Denied => FsPortError::Denied,
        FsError::TooLarge => FsPortError::TooLarge,
        FsError::Io => FsPortError::Io,
    }
}

fn map_entry(entry: Entry) -> FsEntry {
    FsEntry {
        name: entry.name,
        kind: match entry.kind {
            EntryKind::Dir => FsEntryKind::Dir,
            EntryKind::File => FsEntryKind::File,
            EntryKind::Symlink => FsEntryKind::Symlink,
        },
        size: entry.size,
        mtime: entry.mtime,
        etag: entry.etag,
    }
}

/// The files manager runner: SDK adapter over [`RunnerLogic`].
#[derive(Default)]
struct FilesRunner(RunnerLogic);

impl Runner for FilesRunner {
    type Error = FilesError;

    fn init(&mut self, params: &[u8]) -> Result<(), FilesError> {
        self.0.init(params, &GuestFs)
    }

    fn load(&mut self, state: &[u8]) -> Result<(), FilesError> {
        self.0.load(state)
    }

    fn intent(&mut self, method: &str, payload: &[u8]) -> Result<(), FilesError> {
        self.0.intent(method, payload, &GuestFs)
    }

    fn state(&self) -> Node {
        self.0.state().to_node()
    }
}

export_runner_v1_2!(FilesRunner);
