//! Tokio-backed asynchronous file handle.

use std::io::SeekFrom;

use lattice_wasm_engine::{AsyncFsFile, BoxFuture};
use lattice_wasm_runtime::{FsEntry, FsError, MAX_TRANSFER_CHUNK_BYTES, SeekWhence};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use super::resolve::{entry_from_metadata, map_io};

pub(super) struct TokioFsFile {
    file: tokio::fs::File,
    name: String,
}

impl TokioFsFile {
    pub(super) fn new(file: tokio::fs::File, name: String) -> Self {
        Self { file, name }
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
            if length == 0 {
                return Ok(Vec::new());
            }
            let mut buffer = vec![0_u8; length];
            let read = self
                .file
                .read(&mut buffer)
                .await
                .map_err(|error| map_io(&error))?;
            buffer.truncate(read);
            Ok(buffer)
        })
    }

    fn write(&mut self, bytes: Vec<u8>) -> BoxFuture<'_, Result<u64, FsError>> {
        Box::pin(async move {
            if bytes.len() > MAX_TRANSFER_CHUNK_BYTES {
                return Err(FsError::TooLarge);
            }
            let length = u64::try_from(bytes.len()).map_err(|_| FsError::TooLarge)?;
            self.file
                .write_all(&bytes)
                .await
                .map_err(|error| map_io(&error))?;
            self.file.flush().await.map_err(|error| map_io(&error))?;
            Ok(length)
        })
    }

    fn seek(&mut self, offset: i64, whence: SeekWhence) -> BoxFuture<'_, Result<u64, FsError>> {
        let position = match whence {
            SeekWhence::Start => {
                let Ok(offset) = u64::try_from(offset) else {
                    return Box::pin(async { Err(FsError::Io) });
                };
                SeekFrom::Start(offset)
            }
            SeekWhence::Current => SeekFrom::Current(offset),
            SeekWhence::End => SeekFrom::End(offset),
        };
        Box::pin(async move {
            self.file
                .seek(position)
                .await
                .map_err(|error| map_io(&error))
        })
    }

    fn stat(&mut self) -> BoxFuture<'_, Result<FsEntry, FsError>> {
        Box::pin(async move {
            let metadata = self.file.metadata().await.map_err(|error| map_io(&error))?;
            entry_from_metadata(&self.name, &metadata)
        })
    }
}
