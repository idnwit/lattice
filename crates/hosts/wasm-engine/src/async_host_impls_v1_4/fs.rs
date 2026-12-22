//! Async filesystem capability host trait implementations for 1.4.0.

use super::*;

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
                .push(HostFile::new(file, mode))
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

    async fn statvfs(
        accessor: AccessorState<'_, T>,
        path: String,
    ) -> Result<wit::FsUsage, wit::FsError> {
        let host = fs_host(accessor, true)?;
        let usage = host.statvfs(path).await.map_err(wit_fs_error)?;
        Ok(wit_fs_usage(usage))
    }
}

impl<T> wit_fs::HostFileWithStore<T> for HasSelf<AsyncHostState> {
    async fn read(
        accessor: AccessorState<'_, T>,
        self_: Resource<wit_fs::File>,
        max_bytes: u64,
    ) -> Result<Vec<u8>, wit::FsError> {
        let _ = fs_host(accessor, true)?;
        let _ = check_read_bound(max_bytes)?;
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
        let mode = file_mode(accessor, &self_)?;
        accessor.with(|mut access| {
            let state = access.get();
            let allowed = if mode.needs_read() {
                state.fs_read_allowed()
            } else {
                state.fs_write_allowed()
            };
            if !allowed {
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
