//! Wasmtime-generated host trait implementations for the 1.3.0 async runner
//! capability imports.

use std::sync::Arc;

use lattice_wasm_runtime as runtime;
use wasmtime::component::{Accessor, HasSelf, Resource};

use crate::async_host::{AsyncFsFile, AsyncNetHost, AsyncTcpStream, HostFile, HostTcpStream};
use crate::async_store::AsyncHostState;
use crate::bindings::runner_bindings_v1_3::lattice::app::fs_async_host as wit_fs;
use crate::bindings::runner_bindings_v1_3::lattice::app::net_host as wit_net;
use crate::bindings::runner_bindings_v1_3::lattice::app::process_host as wit_process;
use crate::bindings::runner_bindings_v1_3::lattice::app::types as wit;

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

fn check_net_read_bound(max_bytes: u64) -> Result<usize, wit::NetError> {
    if max_bytes > runtime::MAX_TRANSFER_CHUNK_BYTES as u64 {
        return Err(wit::NetError::TooLarge);
    }
    usize::try_from(max_bytes).map_err(|_| wit::NetError::TooLarge)
}

impl<T> wit_fs::HostWithStore<T> for HasSelf<AsyncHostState> {
    async fn open(
        accessor: AccessorState<'_, T>,
        path: String,
        mode: wit::OpenMode,
    ) -> Result<Resource<wit_fs::File>, wit::FsError> {
        let mode = runtime_open_mode(mode);
        let read = !mode.needs_write();
        let host = fs_host(accessor, read)?;
        let file = host.open(path, mode).await.map_err(wit_fs_error)?;
        accessor.with(|mut access| {
            access
                .get()
                .table
                .push(HostFile::new(file))
                .map_err(|_| wit::FsError::Denied)
        })
    }

    async fn read_dir(
        accessor: AccessorState<'_, T>,
        path: String,
    ) -> Result<wit::DirListing, wit::FsError> {
        let host = fs_host(accessor, true)?;
        let listing = host.read_dir(path).await.map_err(wit_fs_error)?;
        Ok(wit_dir_listing(listing))
    }

    async fn stat(
        accessor: AccessorState<'_, T>,
        path: String,
    ) -> Result<wit::Entry, wit::FsError> {
        let host = fs_host(accessor, true)?;
        let entry = host.stat(path).await.map_err(wit_fs_error)?;
        Ok(wit_fs_entry(entry))
    }

    async fn mkdir(
        accessor: AccessorState<'_, T>,
        path: String,
        parents: bool,
    ) -> Result<(), wit::FsError> {
        let host = fs_host(accessor, false)?;
        host.mkdir(path, parents).await.map_err(wit_fs_error)
    }

    async fn rename(
        accessor: AccessorState<'_, T>,
        from_path: String,
        to_path: String,
        overwrite: bool,
    ) -> Result<(), wit::FsError> {
        let host = fs_host(accessor, false)?;
        host.rename(from_path, to_path, overwrite)
            .await
            .map_err(wit_fs_error)
    }

    async fn remove(
        accessor: AccessorState<'_, T>,
        path: String,
        mode: wit::RemoveMode,
        if_match: Option<String>,
    ) -> Result<(), wit::FsError> {
        let host = fs_host(accessor, false)?;
        host.remove(path, runtime_remove_mode(mode), if_match)
            .await
            .map_err(wit_fs_error)
    }

    async fn write_file(
        accessor: AccessorState<'_, T>,
        path: String,
        bytes: Vec<u8>,
        if_match: Option<String>,
    ) -> Result<String, wit::FsError> {
        if bytes.len() > runtime::WRITE_MAX_BYTES {
            return Err(wit::FsError::TooLarge);
        }
        let host = fs_host(accessor, false)?;
        host.write_file(path, bytes, if_match)
            .await
            .map_err(wit_fs_error)
    }

    async fn read_text(
        accessor: AccessorState<'_, T>,
        path: String,
    ) -> Result<String, wit::FsError> {
        let host = fs_host(accessor, true)?;
        let text = host.read_text(path).await.map_err(wit_fs_error)?;
        if text.len() > runtime::TEXT_READ_MAX_BYTES {
            return Err(wit::FsError::TooLarge);
        }
        Ok(text)
    }
}

impl<T> wit_fs::HostFileWithStore<T> for HasSelf<AsyncHostState> {
    async fn read(
        accessor: AccessorState<'_, T>,
        self_: Resource<wit_fs::File>,
        max_bytes: u64,
    ) -> Result<Vec<u8>, wit::FsError> {
        let _ = fs_host(accessor, true)?;
        let bound = check_read_bound(max_bytes)?;
        if bound == 0 {
            return Ok(Vec::new());
        }
        let mut file = take_file(accessor, &self_)?;
        let result = file.read(max_bytes).await.map_err(wit_fs_error);
        put_file(accessor, &self_, file)?;
        result
    }

    async fn write(
        accessor: AccessorState<'_, T>,
        self_: Resource<wit_fs::File>,
        bytes: Vec<u8>,
    ) -> Result<u64, wit::FsError> {
        let _ = fs_host(accessor, false)?;
        if bytes.len() > runtime::MAX_TRANSFER_CHUNK_BYTES {
            return Err(wit::FsError::TooLarge);
        }
        let mut file = take_file(accessor, &self_)?;
        let result = file.write(bytes).await.map_err(wit_fs_error);
        put_file(accessor, &self_, file)?;
        result
    }

    async fn seek(
        accessor: AccessorState<'_, T>,
        self_: Resource<wit_fs::File>,
        offset: i64,
        whence: wit::SeekWhence,
    ) -> Result<u64, wit::FsError> {
        accessor.with(|mut access| {
            let state = access.get();
            if !(state.fs_read_allowed() || state.fs_write_allowed()) {
                return Err(wit::FsError::Denied);
            }
            Ok(())
        })?;
        let mut file = take_file(accessor, &self_)?;
        let result = file
            .seek(offset, runtime_seek_whence(whence))
            .await
            .map_err(wit_fs_error);
        put_file(accessor, &self_, file)?;
        result
    }

    async fn stat(
        accessor: AccessorState<'_, T>,
        self_: Resource<wit_fs::File>,
    ) -> Result<wit::Entry, wit::FsError> {
        let _ = fs_host(accessor, true)?;
        let mut file = take_file(accessor, &self_)?;
        let result = file.stat().await.map_err(wit_fs_error);
        put_file(accessor, &self_, file)?;
        result.map(wit_fs_entry)
    }
}

impl wit_fs::HostFile for AsyncHostState {
    fn drop(&mut self, rep: Resource<wit_fs::File>) -> wasmtime::Result<()> {
        let _file = self.table.delete(rep)?;
        Ok(())
    }
}

impl wit_fs::Host for AsyncHostState {}

impl<T> wit_net::HostWithStore<T> for HasSelf<AsyncHostState> {
    async fn connect(
        accessor: AccessorState<'_, T>,
        host: String,
        port: u16,
    ) -> Result<Resource<wit_net::TcpStream>, wit::NetError> {
        let net = net_host(accessor)?;
        let stream = net.connect(host, port).await.map_err(wit_net_error)?;
        accessor.with(|mut access| {
            access
                .get()
                .table
                .push(HostTcpStream::new(stream))
                .map_err(|_| wit::NetError::Denied)
        })
    }
}

impl<T> wit_net::HostTcpStreamWithStore<T> for HasSelf<AsyncHostState> {
    async fn read(
        accessor: AccessorState<'_, T>,
        self_: Resource<wit_net::TcpStream>,
        max_bytes: u64,
    ) -> Result<Vec<u8>, wit::NetError> {
        let _ = net_host(accessor)?;
        let bound = check_net_read_bound(max_bytes)?;
        if bound == 0 {
            return Ok(Vec::new());
        }
        let mut stream = take_stream(accessor, &self_)?;
        let result = stream.read(max_bytes).await.map_err(wit_net_error);
        put_stream(accessor, &self_, stream)?;
        result
    }

    async fn write(
        accessor: AccessorState<'_, T>,
        self_: Resource<wit_net::TcpStream>,
        bytes: Vec<u8>,
    ) -> Result<u64, wit::NetError> {
        let _ = net_host(accessor)?;
        if bytes.len() > runtime::MAX_TRANSFER_CHUNK_BYTES {
            return Err(wit::NetError::TooLarge);
        }
        let mut stream = take_stream(accessor, &self_)?;
        let result = stream.write(bytes).await.map_err(wit_net_error);
        put_stream(accessor, &self_, stream)?;
        result
    }

    async fn shutdown(
        accessor: AccessorState<'_, T>,
        self_: Resource<wit_net::TcpStream>,
    ) -> Result<(), wit::NetError> {
        let _ = net_host(accessor)?;
        let mut stream = take_stream(accessor, &self_)?;
        let result = stream.shutdown().await.map_err(wit_net_error);
        put_stream(accessor, &self_, stream)?;
        result
    }
}

impl wit_net::HostTcpStream for AsyncHostState {
    fn drop(&mut self, rep: Resource<wit_net::TcpStream>) -> wasmtime::Result<()> {
        let _stream = self.table.delete(rep)?;
        Ok(())
    }
}

impl wit_net::Host for AsyncHostState {}

// Legacy process-host import of the 1.3.0 runner world ---------------------

fn wit_proc_error(error: runtime::ProcessError) -> wit::ProcError {
    match error {
        runtime::ProcessError::NoGrant => wit::ProcError::NoGrant,
        runtime::ProcessError::UnknownTemplate => wit::ProcError::UnknownTemplate,
        runtime::ProcessError::InvalidTemplate => wit::ProcError::InvalidTemplate,
        runtime::ProcessError::UnknownProc => wit::ProcError::UnknownProc,
        runtime::ProcessError::StaleEpoch => wit::ProcError::StaleEpoch,
        runtime::ProcessError::SizeOutOfRange => wit::ProcError::SizeOutOfRange,
        runtime::ProcessError::WriteTooLarge => wit::ProcError::WriteTooLarge,
        runtime::ProcessError::InputFull => wit::ProcError::InputFull,
        runtime::ProcessError::SpawnFailed => wit::ProcError::SpawnFailed,
        runtime::ProcessError::LimitReached => wit::ProcError::LimitReached,
        runtime::ProcessError::Closing => wit::ProcError::Closing,
        runtime::ProcessError::ProcessGone => wit::ProcError::ProcessGone,
    }
}

fn runtime_proc_ref(proc: wit::ProcRef) -> Result<runtime::ProcRef, wit::ProcError> {
    if proc.proc == 0 {
        return Err(wit::ProcError::UnknownProc);
    }
    if proc.epoch == 0 {
        return Err(wit::ProcError::StaleEpoch);
    }
    runtime::ProcRef::try_new(proc.proc, proc.epoch).map_err(|_| wit::ProcError::UnknownProc)
}

fn runtime_size_wit(size: wit::Size) -> Result<runtime::Size, wit::ProcError> {
    runtime::Size::try_new(size.cols, size.rows).map_err(|_| wit::ProcError::SizeOutOfRange)
}

fn runtime_signal_wit(signal: wit::Signal) -> runtime::Signal {
    match signal {
        wit::Signal::Hup => runtime::Signal::Hup,
        wit::Signal::Int => runtime::Signal::Int,
        wit::Signal::Term => runtime::Signal::Term,
        wit::Signal::Kill => runtime::Signal::Kill,
        wit::Signal::Quit => runtime::Signal::Quit,
        wit::Signal::Usr1 => runtime::Signal::Usr1,
        wit::Signal::Usr2 => runtime::Signal::Usr2,
        wit::Signal::Cont => runtime::Signal::Cont,
        wit::Signal::Stop => runtime::Signal::Stop,
    }
}

impl AsyncHostState {
    fn process_denied(&self) -> Option<runtime::ProcessError> {
        let allowed = match self.call_kind {
            crate::store::CallKind::Runner(
                runtime::RunnerExport::Init
                | runtime::RunnerExport::Intent
                | runtime::RunnerExport::ProcessEvent,
            ) => {
                self.has_process_transaction(crate::host::ProcessTransactionMode::Live)
                    || self.has_process_transaction(crate::host::ProcessTransactionMode::Replay)
            }
            crate::store::CallKind::Runner(runtime::RunnerExport::Query) => {
                self.has_process_transaction(crate::host::ProcessTransactionMode::Discard)
            }
            _ => false,
        };
        if !allowed || self.process_host.is_none() {
            Some(runtime::ProcessError::NoGrant)
        } else {
            None
        }
    }

    fn host_process_spawn(
        &mut self,
        template: &str,
        size: runtime::Size,
    ) -> Result<runtime::ProcRef, runtime::ProcessError> {
        if let Some(error) = self.process_denied() {
            return Err(error);
        }
        self.process_host
            .as_mut()
            .ok_or(runtime::ProcessError::NoGrant)?
            .spawn(template, size)
    }

    fn host_process_write(
        &mut self,
        proc: runtime::ProcRef,
        bytes: &[u8],
    ) -> Result<(), runtime::ProcessError> {
        if let Some(error) = self.process_denied() {
            return Err(error);
        }
        self.process_host
            .as_mut()
            .ok_or(runtime::ProcessError::NoGrant)?
            .write(proc, bytes)
    }

    fn host_process_resize(
        &mut self,
        proc: runtime::ProcRef,
        size: runtime::Size,
    ) -> Result<(), runtime::ProcessError> {
        if let Some(error) = self.process_denied() {
            return Err(error);
        }
        self.process_host
            .as_mut()
            .ok_or(runtime::ProcessError::NoGrant)?
            .resize(proc, size)
    }

    fn host_process_signal(
        &mut self,
        proc: runtime::ProcRef,
        signal: runtime::Signal,
    ) -> Result<(), runtime::ProcessError> {
        if let Some(error) = self.process_denied() {
            return Err(error);
        }
        self.process_host
            .as_mut()
            .ok_or(runtime::ProcessError::NoGrant)?
            .signal(proc, signal)
    }

    fn host_process_finish(&mut self) -> Result<(), runtime::ProcessError> {
        if let Some(error) = self.process_denied() {
            return Err(error);
        }
        self.process_host
            .as_mut()
            .ok_or(runtime::ProcessError::NoGrant)?
            .finish()
    }
}

impl wit_process::Host for AsyncHostState {
    fn spawn(&mut self, template: String, size: wit::Size) -> Result<wit::ProcRef, wit::ProcError> {
        let size = runtime_size_wit(size)?;
        let proc = self
            .host_process_spawn(&template, size)
            .map_err(wit_proc_error)?;
        Ok(wit::ProcRef {
            proc: proc.proc(),
            epoch: proc.epoch(),
        })
    }

    fn write(&mut self, proc: wit::ProcRef, bytes: Vec<u8>) -> Result<(), wit::ProcError> {
        let proc = runtime_proc_ref(proc)?;
        self.host_process_write(proc, &bytes)
            .map_err(wit_proc_error)
    }

    fn resize(&mut self, proc: wit::ProcRef, size: wit::Size) -> Result<(), wit::ProcError> {
        let proc = runtime_proc_ref(proc)?;
        let size = runtime_size_wit(size)?;
        self.host_process_resize(proc, size).map_err(wit_proc_error)
    }

    fn signal(&mut self, proc: wit::ProcRef, signal: wit::Signal) -> Result<(), wit::ProcError> {
        let proc = runtime_proc_ref(proc)?;
        self.host_process_signal(proc, runtime_signal_wit(signal))
            .map_err(wit_proc_error)
    }

    fn finish(&mut self) -> Result<(), wit::ProcError> {
        self.host_process_finish().map_err(wit_proc_error)
    }
}
