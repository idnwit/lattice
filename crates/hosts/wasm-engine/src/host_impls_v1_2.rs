//! Wasmtime-generated host trait implementations for 1.2.0 capability
//! imports, including the runner-only `fs-host` interface.

use lattice_wasm_runtime as runtime;
use wasmtime::component::__internal::String as WitString;

use crate::bindings::runner_bindings_v1_2::lattice::app::fs_host as wit_fs;
use crate::bindings::runner_bindings_v1_2::lattice::app::process_host as wit_process;
use crate::bindings::runner_bindings_v1_2::lattice::app::types as runner_types;
use crate::bindings::viewer_bindings_v1_2::lattice::app::{
    effects_host as wit_effects, query_host as wit_query, settings_host as wit_settings,
    types as viewer_types,
};
use crate::store::HostState;

type WitProcRef = runner_types::ProcRef;
type WitSize = runner_types::Size;
type WitSignal = runner_types::Signal;
type WitProcError = runner_types::ProcError;
type WitEntry = runner_types::Entry;
type WitEntryKind = runner_types::EntryKind;
type WitDirListing = runner_types::DirListing;
type WitFsError = runner_types::FsError;

impl runner_types::Host for HostState {}
impl viewer_types::Host for HostState {}

fn wit_proc_error(error: runtime::ProcessError) -> WitProcError {
    match error {
        runtime::ProcessError::NoGrant => WitProcError::NoGrant,
        runtime::ProcessError::UnknownTemplate => WitProcError::UnknownTemplate,
        runtime::ProcessError::InvalidTemplate => WitProcError::InvalidTemplate,
        runtime::ProcessError::UnknownProc => WitProcError::UnknownProc,
        runtime::ProcessError::StaleEpoch => WitProcError::StaleEpoch,
        runtime::ProcessError::SizeOutOfRange => WitProcError::SizeOutOfRange,
        runtime::ProcessError::WriteTooLarge => WitProcError::WriteTooLarge,
        runtime::ProcessError::InputFull => WitProcError::InputFull,
        runtime::ProcessError::SpawnFailed => WitProcError::SpawnFailed,
        runtime::ProcessError::LimitReached => WitProcError::LimitReached,
        runtime::ProcessError::Closing => WitProcError::Closing,
        runtime::ProcessError::ProcessGone => WitProcError::ProcessGone,
    }
}

fn wit_proc_ref(proc: runtime::ProcRef) -> WitProcRef {
    WitProcRef {
        proc: proc.proc(),
        epoch: proc.epoch(),
    }
}

fn validate_wit_proc_ref(proc: WitProcRef) -> Result<runtime::ProcRef, WitProcError> {
    if proc.proc == 0 {
        return Err(WitProcError::UnknownProc);
    }
    if proc.epoch == 0 {
        return Err(WitProcError::StaleEpoch);
    }
    runtime::ProcRef::try_new(proc.proc, proc.epoch).map_err(|_| WitProcError::UnknownProc)
}

fn runtime_size(size: WitSize) -> Result<runtime::Size, WitProcError> {
    runtime::Size::try_new(size.cols, size.rows).map_err(|_| WitProcError::SizeOutOfRange)
}

fn runtime_signal(signal: WitSignal) -> runtime::Signal {
    match signal {
        WitSignal::Hup => runtime::Signal::Hup,
        WitSignal::Int => runtime::Signal::Int,
        WitSignal::Term => runtime::Signal::Term,
        WitSignal::Kill => runtime::Signal::Kill,
        WitSignal::Quit => runtime::Signal::Quit,
        WitSignal::Usr1 => runtime::Signal::Usr1,
        WitSignal::Usr2 => runtime::Signal::Usr2,
        WitSignal::Cont => runtime::Signal::Cont,
        WitSignal::Stop => runtime::Signal::Stop,
    }
}

fn wit_fs_error(error: runtime::FsError) -> WitFsError {
    match error {
        runtime::FsError::NotFound => WitFsError::NotFound,
        runtime::FsError::Denied => WitFsError::Denied,
        runtime::FsError::TooLarge => WitFsError::TooLarge,
        runtime::FsError::Io => WitFsError::Io,
        runtime::FsError::Exists | runtime::FsError::Changed | runtime::FsError::NotEmpty => {
            WitFsError::Io
        }
    }
}

fn wit_entry(kind: runtime::EntryKind) -> WitEntryKind {
    match kind {
        runtime::EntryKind::File => WitEntryKind::File,
        runtime::EntryKind::Dir => WitEntryKind::Dir,
        runtime::EntryKind::Symlink => WitEntryKind::Symlink,
    }
}

fn wit_fs_entry(entry: runtime::FsEntry) -> WitEntry {
    let kind = wit_entry(entry.kind());
    WitEntry {
        name: entry.name().to_owned(),
        kind,
        size: entry.size(),
        mtime: entry.mtime(),
        etag: entry.etag().map(str::to_owned),
    }
}

fn wit_dir_listing(listing: runtime::DirListing) -> WitDirListing {
    let truncated = listing.truncated();
    let entries = listing
        .entries()
        .iter()
        .cloned()
        .map(wit_fs_entry)
        .collect();
    WitDirListing { entries, truncated }
}

impl wit_process::Host for HostState {
    fn spawn(&mut self, template: WitString, size: WitSize) -> Result<WitProcRef, WitProcError> {
        let size = runtime_size(size)?;
        let result = self
            .host_process_spawn(&template, size)
            .map_err(wit_proc_error)?;
        Ok(wit_proc_ref(result))
    }

    fn write(&mut self, proc: WitProcRef, bytes: Vec<u8>) -> Result<(), WitProcError> {
        let proc = validate_wit_proc_ref(proc)?;
        self.host_process_write(proc, &bytes)
            .map_err(wit_proc_error)
    }

    fn resize(&mut self, proc: WitProcRef, size: WitSize) -> Result<(), WitProcError> {
        let proc = validate_wit_proc_ref(proc)?;
        let size = runtime_size(size)?;
        self.host_process_resize(proc, size).map_err(wit_proc_error)
    }

    fn signal(&mut self, proc: WitProcRef, signal: WitSignal) -> Result<(), WitProcError> {
        let proc = validate_wit_proc_ref(proc)?;
        self.host_process_signal(proc, runtime_signal(signal))
            .map_err(wit_proc_error)
    }

    fn finish(&mut self) -> Result<(), WitProcError> {
        self.host_process_finish().map_err(wit_proc_error)
    }
}

impl wit_settings::Host for HostState {
    fn settings_snapshot(&mut self) -> Vec<u8> {
        self.host_settings_snapshot()
    }
}

impl wit_effects::Host for HostState {
    fn effect(&mut self, method: WitString, payload: Vec<u8>) -> Result<(), WitString> {
        self.host_effect(&method, &payload)
    }
}

impl wit_query::Host for HostState {
    fn query(&mut self, method: WitString, payload: Vec<u8>) -> Result<(), WitString> {
        self.host_query(&method, &payload)
    }
}

impl wit_fs::Host for HostState {
    fn read_dir(&mut self, path: WitString) -> Result<WitDirListing, WitFsError> {
        let path = runtime::RelPath::try_new(path).map_err(|_| WitFsError::Denied)?;
        let listing = self.host_fs_read_dir(&path).map_err(wit_fs_error)?;
        Ok(wit_dir_listing(listing))
    }

    fn stat(&mut self, path: WitString) -> Result<WitEntry, WitFsError> {
        let path = runtime::RelPath::try_new(path).map_err(|_| WitFsError::Denied)?;
        let entry = self.host_fs_stat(&path).map_err(wit_fs_error)?;
        Ok(wit_fs_entry(entry))
    }

    fn read_text(&mut self, path: WitString) -> Result<String, WitFsError> {
        let path = runtime::RelPath::try_new(path).map_err(|_| WitFsError::Denied)?;
        self.host_fs_read_text(&path).map_err(wit_fs_error)
    }
}
