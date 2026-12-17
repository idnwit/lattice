//! Anchored handle recheck and blocking operations for open files.

use std::io::{Read, Seek, SeekFrom, Write};

use lattice_wasm_engine::{AsyncFsFile, BoxFuture, FsScopePath};
use lattice_wasm_runtime::{FsEntry, FsError, MAX_TRANSFER_CHUNK_BYTES, SeekWhence};
use rustix::fs::fstat;

use super::meta::entry_from_stat;
use super::resolve::{FileId, FsResolver, map_errno, map_io};

pub(super) struct TokioFsFile {
    file: Option<std::fs::File>,
    resolver: FsResolver,
    scope: FsScopePath,
    root_id: FileId,
    file_id: FileId,
    name: String,
}

impl TokioFsFile {
    pub(super) fn new(
        file: std::fs::File,
        resolver: FsResolver,
        scope: FsScopePath,
        root_id: FileId,
        file_id: FileId,
        name: String,
    ) -> Self {
        Self {
            file: Some(file),
            resolver,
            scope,
            root_id,
            file_id,
            name,
        }
    }

    async fn io_op<T, F>(&mut self, op: F) -> Result<T, FsError>
    where
        T: Send + 'static,
        F: FnOnce(&mut std::fs::File) -> Result<T, FsError> + Send + 'static,
    {
        let Some(mut file) = self.file.take() else {
            return Err(FsError::Denied);
        };
        let resolver = self.resolver.clone();
        let scope = self.scope.clone();
        let root_id = self.root_id;
        let file_id = self.file_id;
        let joined = tokio::task::spawn_blocking(move || {
            resolver.verify_handle(&scope, root_id, file_id)?;
            let result = op(&mut file);
            Ok::<_, FsError>((file, result))
        })
        .await;
        match joined {
            Ok(Ok((file, result))) => {
                self.file = Some(file);
                result
            }
            Ok(Err(error)) => Err(error),
            Err(_) => Err(FsError::Io),
        }
    }
}

fn seek_position(offset: i64, whence: SeekWhence) -> Result<SeekFrom, FsError> {
    match whence {
        SeekWhence::Start => u64::try_from(offset)
            .map(SeekFrom::Start)
            .map_err(|_| FsError::Io),
        SeekWhence::Current => Ok(SeekFrom::Current(offset)),
        SeekWhence::End => Ok(SeekFrom::End(offset)),
    }
}

impl AsyncFsFile for TokioFsFile {
    fn read(&mut self, max_bytes: u64) -> BoxFuture<'_, Result<Vec<u8>, FsError>> {
        Box::pin(async move {
            if max_bytes > MAX_TRANSFER_CHUNK_BYTES as u64 {
                return Err(FsError::TooLarge);
            }
            let Ok(length) = usize::try_from(max_bytes) else {
                return Err(FsError::TooLarge);
            };
            self.io_op(move |file| {
                let mut buffer = vec![0_u8; length];
                let read = file.read(&mut buffer).map_err(|error| map_io(&error))?;
                buffer.truncate(read);
                Ok(buffer)
            })
            .await
        })
    }

    fn write(&mut self, bytes: Vec<u8>) -> BoxFuture<'_, Result<u64, FsError>> {
        Box::pin(async move {
            if bytes.len() > MAX_TRANSFER_CHUNK_BYTES {
                return Err(FsError::TooLarge);
            }
            let length = u64::try_from(bytes.len()).map_err(|_| FsError::TooLarge)?;
            self.io_op(move |file| {
                file.write_all(&bytes).map_err(|error| map_io(&error))?;
                file.flush().map_err(|error| map_io(&error))?;
                Ok(length)
            })
            .await
        })
    }

    fn seek(&mut self, offset: i64, whence: SeekWhence) -> BoxFuture<'_, Result<u64, FsError>> {
        Box::pin(async move {
            let position = seek_position(offset, whence)?;
            self.io_op(move |file| file.seek(position).map_err(|error| map_io(&error)))
                .await
        })
    }

    fn stat(&mut self) -> BoxFuture<'_, Result<FsEntry, FsError>> {
        Box::pin(async move {
            let name = self.name.clone();
            let stat = self
                .io_op(move |file| fstat(&*file).map_err(map_errno))
                .await?;
            entry_from_stat(&name, &stat)
        })
    }
}
