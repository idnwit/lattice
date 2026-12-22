//! Wasmtime-generated host trait implementations for the 1.4.0 async runner
//! capability imports (`fs-async-host`, `net-host`, `process-host`).
//! `timer-host` lives in `async_host_impls::timer`.

use std::sync::Arc;

use lattice_wasm_runtime as runtime;
use wasmtime::component::{Accessor, HasSelf, Resource};

use crate::async_host::{AsyncFsFile, AsyncNetHost, AsyncTcpStream, HostFile, HostTcpStream};
use crate::async_store::AsyncHostState;
use crate::bindings::runner_bindings_v1_4::lattice::app::fs_async_host as wit_fs;
use crate::bindings::runner_bindings_v1_4::lattice::app::net_host as wit_net;
use crate::bindings::runner_bindings_v1_4::lattice::app::process_host as wit_process;
use crate::bindings::runner_bindings_v1_4::lattice::app::types as wit;

type AccessorState<'a, T> = &'a Accessor<T, HasSelf<AsyncHostState>>;

impl wit::Host for AsyncHostState {}

fn wit_fs_error(error: runtime::FsError) -> wit::FsError {
    match error {
        runtime::FsError::NotFound => wit::FsError::NotFound,
        runtime::FsError::Denied => wit::FsError::Denied,
        runtime::FsError::TooLarge => wit::FsError::TooLarge,
        runtime::FsError::Io => wit::FsError::Io,
        runtime::FsError::Exists => wit::FsError::Exists,
        runtime::FsError::Changed => wit::FsError::Changed,
        runtime::FsError::NotEmpty => wit::FsError::NotEmpty,
    }
}

fn wit_net_error(error: runtime::NetError) -> wit::NetError {
    match error {
        runtime::NetError::Denied => wit::NetError::Denied,
        runtime::NetError::InvalidTarget => wit::NetError::InvalidTarget,
        runtime::NetError::Dns => wit::NetError::Dns,
        runtime::NetError::ConnectFailed => wit::NetError::ConnectFailed,
        runtime::NetError::Closed => wit::NetError::Closed,
        runtime::NetError::TooLarge => wit::NetError::TooLarge,
        runtime::NetError::Io => wit::NetError::Io,
    }
}

fn runtime_open_mode(mode: wit::OpenMode) -> runtime::OpenMode {
    match mode {
        wit::OpenMode::Read => runtime::OpenMode::Read,
        wit::OpenMode::Write => runtime::OpenMode::Write,
        wit::OpenMode::ReadWrite => runtime::OpenMode::ReadWrite,
    }
}

fn runtime_seek_whence(whence: wit::SeekWhence) -> runtime::SeekWhence {
    match whence {
        wit::SeekWhence::Start => runtime::SeekWhence::Start,
        wit::SeekWhence::Current => runtime::SeekWhence::Current,
        wit::SeekWhence::End => runtime::SeekWhence::End,
    }
}

fn runtime_remove_mode(mode: wit::RemoveMode) -> runtime::RemoveMode {
    match mode {
        wit::RemoveMode::Trash => runtime::RemoveMode::Trash,
        wit::RemoveMode::Permanent => runtime::RemoveMode::Permanent,
    }
}

fn wit_entry_kind(kind: runtime::EntryKind) -> wit::EntryKind {
    match kind {
        runtime::EntryKind::File => wit::EntryKind::File,
        runtime::EntryKind::Dir => wit::EntryKind::Dir,
        runtime::EntryKind::Symlink => wit::EntryKind::Symlink,
    }
}

fn wit_fs_entry(entry: runtime::FsEntry) -> wit::Entry {
    wit::Entry {
        name: entry.name().to_owned(),
        kind: wit_entry_kind(entry.kind()),
        size: entry.size(),
        mtime: entry.mtime(),
        etag: entry.etag().map(str::to_owned),
    }
}

fn wit_dir_listing(listing: runtime::DirListing) -> wit::DirListing {
    wit::DirListing {
        entries: listing
            .entries()
            .iter()
            .cloned()
            .map(wit_fs_entry)
            .collect(),
        truncated: listing.truncated(),
    }
}

fn wit_fs_usage(usage: runtime::FsUsage) -> wit::FsUsage {
    wit::FsUsage {
        total: usage.total(),
        used: usage.used(),
    }
}

fn fs_host<T>(
    accessor: AccessorState<'_, T>,
    read: bool,
) -> Result<Arc<dyn crate::async_host::AsyncFsHost>, wit::FsError> {
    accessor.with(|mut access| {
        let state = access.get();
        let allowed = if read {
            state.fs_read_allowed()
        } else {
            state.fs_write_allowed()
        };
        if !allowed {
            return Err(wit::FsError::Denied);
        }
        state.fs_host.clone().ok_or(wit::FsError::Denied)
    })
}

fn net_host<T>(accessor: AccessorState<'_, T>) -> Result<Arc<dyn AsyncNetHost>, wit::NetError> {
    accessor.with(|mut access| {
        let state = access.get();
        if !state.net_allowed() {
            return Err(wit::NetError::Denied);
        }
        state.net_host.clone().ok_or(wit::NetError::Denied)
    })
}

fn take_file<T>(
    accessor: AccessorState<'_, T>,
    resource: &Resource<wit_fs::File>,
) -> Result<Box<dyn AsyncFsFile>, wit::FsError> {
    accessor.with(|mut access| {
        let slot = access
            .get()
            .table
            .get_mut::<HostFile>(resource)
            .map_err(|_| wit::FsError::Denied)?;
        slot.inner.take().ok_or(wit::FsError::Denied)
    })
}

fn put_file<T>(
    accessor: AccessorState<'_, T>,
    resource: &Resource<wit_fs::File>,
    file: Box<dyn AsyncFsFile>,
) -> Result<(), wit::FsError> {
    accessor.with(|mut access| {
        let slot = access
            .get()
            .table
            .get_mut::<HostFile>(resource)
            .map_err(|_| wit::FsError::Denied)?;
        slot.inner = Some(file);
        Ok(())
    })
}

fn take_stream<T>(
    accessor: AccessorState<'_, T>,
    resource: &Resource<wit_net::TcpStream>,
) -> Result<Box<dyn AsyncTcpStream>, wit::NetError> {
    accessor.with(|mut access| {
        let slot = access
            .get()
            .table
            .get_mut::<HostTcpStream>(resource)
            .map_err(|_| wit::NetError::Denied)?;
        slot.inner.take().ok_or(wit::NetError::Denied)
    })
}

fn put_stream<T>(
    accessor: AccessorState<'_, T>,
    resource: &Resource<wit_net::TcpStream>,
    stream: Box<dyn AsyncTcpStream>,
) -> Result<(), wit::NetError> {
    accessor.with(|mut access| {
        let slot = access
            .get()
            .table
            .get_mut::<HostTcpStream>(resource)
            .map_err(|_| wit::NetError::Denied)?;
        slot.inner = Some(stream);
        Ok(())
    })
}

fn check_read_bound(max_bytes: u64) -> Result<usize, wit::FsError> {
    if max_bytes > runtime::MAX_TRANSFER_CHUNK_BYTES as u64 {
        return Err(wit::FsError::TooLarge);
    }
    usize::try_from(max_bytes).map_err(|_| wit::FsError::TooLarge)
}

fn file_mode<T>(
    accessor: AccessorState<'_, T>,
    resource: &Resource<wit_fs::File>,
) -> Result<runtime::OpenMode, wit::FsError> {
    accessor.with(|mut access| {
        access
            .get()
            .table
            .get::<HostFile>(resource)
            .map(|slot| slot.mode)
            .map_err(|_| wit::FsError::Denied)
    })
}

fn check_net_read_bound(max_bytes: u64) -> Result<usize, wit::NetError> {
    if max_bytes > runtime::MAX_TRANSFER_CHUNK_BYTES as u64 {
        return Err(wit::NetError::TooLarge);
    }
    usize::try_from(max_bytes).map_err(|_| wit::NetError::TooLarge)
}

mod fs;
mod net;
mod process;
