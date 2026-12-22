//! 1.3.0 and 1.4.0 async filesystem capability exposed through standard
//! `futures::io` traits (`docs/specs/app_sdk/04-fs-async.md`).

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll};

use futures::io::{AsyncRead, AsyncSeek, AsyncWrite};

use crate::MAX_TRANSFER_CHUNK_BYTES;
#[cfg(not(feature = "v1_4"))]
use crate::abi::v1_3::runner_v1_3::lattice::app::fs_async_host as wit_fs;
#[cfg(not(feature = "v1_4"))]
pub use crate::abi::v1_3::runner_v1_3::lattice::app::types::{
    DirListing, Entry, EntryKind, FsError, OpenMode, RemoveMode, SeekWhence,
};
#[cfg(feature = "v1_4")]
use crate::abi::v1_4::runner_v1_4::lattice::app::fs_async_host as wit_fs;
#[cfg(feature = "v1_4")]
pub use crate::abi::v1_4::runner_v1_4::lattice::app::types::{
    DirListing, Entry, EntryKind, FsError, FsUsage, OpenMode, RemoveMode, SeekWhence,
};

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

/// Raw asynchronous file operations behind [`AsyncFile`].
pub trait RawFile {
    /// Reads at most `max_bytes`, returning empty at EOF.
    fn read(&self, max_bytes: u64) -> BoxFuture<'_, Result<Vec<u8>, FsError>>;
    /// Writes all `bytes`.
    fn write(&self, bytes: Vec<u8>) -> BoxFuture<'_, Result<u64, FsError>>;
    /// Seeks and returns the new offset.
    fn seek(&self, offset: i64, whence: SeekWhence) -> BoxFuture<'_, Result<u64, FsError>>;
    /// Returns the handle metadata entry.
    fn stat(&self) -> BoxFuture<'_, Result<Entry, FsError>>;
}

impl RawFile for wit_fs::File {
    fn read(&self, max_bytes: u64) -> BoxFuture<'_, Result<Vec<u8>, FsError>> {
        Box::pin(wit_fs::File::read(self, max_bytes))
    }

    fn write(&self, bytes: Vec<u8>) -> BoxFuture<'_, Result<u64, FsError>> {
        Box::pin(wit_fs::File::write(self, bytes))
    }

    fn seek(&self, offset: i64, whence: SeekWhence) -> BoxFuture<'_, Result<u64, FsError>> {
        Box::pin(wit_fs::File::seek(self, offset, whence))
    }

    fn stat(&self) -> BoxFuture<'_, Result<Entry, FsError>> {
        Box::pin(wit_fs::File::stat(self))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OpKey {
    Read(usize),
    Write(usize),
    Seek(i64, SeekWhence),
}

enum OpResult {
    Read(Vec<u8>),
    Write(u64),
    Seek(u64),
}

type Pending = Pin<Box<dyn Future<Output = Result<OpResult, FsError>>>>;

struct InFlight {
    key: OpKey,
    future: Pending,
}

/// One opened filesystem handle implementing `AsyncRead`, `AsyncWrite`, and
/// `AsyncSeek`.
pub struct AsyncFile<R: RawFile + 'static> {
    inner: Rc<R>,
    pending: Option<InFlight>,
    closed: bool,
}

impl<R: RawFile + 'static> AsyncFile<R> {
    fn new(inner: R) -> Self {
        Self {
            inner: Rc::new(inner),
            pending: None,
            closed: false,
        }
    }

    fn poll_op(
        &mut self,
        cx: &mut Context<'_>,
        key: OpKey,
        start: impl FnOnce(Rc<R>) -> Pending,
    ) -> Poll<Result<OpResult, FsError>> {
        let reuse = self
            .pending
            .as_ref()
            .is_some_and(|in_flight| in_flight.key == key);
        if !reuse {
            self.pending = None;
        }
        if self.pending.is_none() {
            let mut future = start(Rc::clone(&self.inner));
            match future.as_mut().poll(cx) {
                Poll::Ready(result) => return Poll::Ready(result),
                Poll::Pending => {
                    self.pending = Some(InFlight { key, future });
                    return Poll::Pending;
                }
            }
        }
        let Some(in_flight) = self.pending.as_mut() else {
            return Poll::Ready(Err(FsError::Io));
        };
        match in_flight.future.as_mut().poll(cx) {
            Poll::Ready(result) => {
                self.pending = None;
                Poll::Ready(result)
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

fn closed_error() -> io::Error {
    io::Error::other("closed")
}

fn unexpected_result() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "host returned an unexpected operation result",
    )
}

impl<R: RawFile + 'static> AsyncRead for AsyncFile<R> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        if buf.is_empty() {
            return Poll::Ready(Ok(0));
        }
        let this = self.get_mut();
        if this.closed {
            return Poll::Ready(Err(closed_error()));
        }
        let max = buf.len().min(MAX_TRANSFER_CHUNK_BYTES);
        let max_text = u64::try_from(max).unwrap_or(u64::MAX);
        match this.poll_op(cx, OpKey::Read(max), move |inner| {
            Box::pin(async move { inner.read(max_text).await.map(OpResult::Read) })
        }) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(error)) => Poll::Ready(Err(io_error(error))),
            Poll::Ready(Ok(OpResult::Read(bytes))) => {
                if bytes.len() > buf.len() || bytes.len() > max {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "host read returned more bytes than requested",
                    )));
                }
                buf[..bytes.len()].copy_from_slice(&bytes);
                Poll::Ready(Ok(bytes.len()))
            }
            Poll::Ready(Ok(_)) => Poll::Ready(Err(unexpected_result())),
        }
    }
}

impl<R: RawFile + 'static> AsyncWrite for AsyncFile<R> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        if buf.is_empty() {
            return Poll::Ready(Ok(0));
        }
        let this = self.get_mut();
        if this.closed {
            return Poll::Ready(Err(closed_error()));
        }
        let len = buf.len().min(MAX_TRANSFER_CHUNK_BYTES);
        let bytes = buf[..len].to_vec();
        match this.poll_op(cx, OpKey::Write(len), move |inner| {
            Box::pin(async move { inner.write(bytes).await.map(OpResult::Write) })
        }) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(error)) => Poll::Ready(Err(io_error(error))),
            Poll::Ready(Ok(OpResult::Write(count))) => {
                let Ok(count) = usize::try_from(count) else {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "host write count out of range",
                    )));
                };
                if count > len {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "host write returned more bytes than supplied",
                    )));
                }
                Poll::Ready(Ok(count))
            }
            Poll::Ready(Ok(_)) => Poll::Ready(Err(unexpected_result())),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_close(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        this.pending = None;
        this.closed = true;
        Poll::Ready(Ok(()))
    }
}

impl<R: RawFile + 'static> AsyncSeek for AsyncFile<R> {
    fn poll_seek(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        pos: io::SeekFrom,
    ) -> Poll<io::Result<u64>> {
        let (offset, whence) = match pos {
            io::SeekFrom::Start(value) => match i64::try_from(value) {
                Ok(offset) => (offset, SeekWhence::Start),
                Err(_) => {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "seek offset out of range",
                    )));
                }
            },
            io::SeekFrom::Current(offset) => (offset, SeekWhence::Current),
            io::SeekFrom::End(offset) => (offset, SeekWhence::End),
        };
        let this = self.get_mut();
        if this.closed {
            return Poll::Ready(Err(closed_error()));
        }
        match this.poll_op(cx, OpKey::Seek(offset, whence), move |inner| {
            Box::pin(async move { inner.seek(offset, whence).await.map(OpResult::Seek) })
        }) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(error)) => Poll::Ready(Err(io_error(error))),
            Poll::Ready(Ok(OpResult::Seek(position))) => Poll::Ready(Ok(position)),
            Poll::Ready(Ok(_)) => Poll::Ready(Err(unexpected_result())),
        }
    }
}

/// An opened async filesystem handle over the WIT `file` resource.
pub type File = AsyncFile<wit_fs::File>;

fn io_error(error: FsError) -> io::Error {
    io::Error::other(error_message(error))
}

/// Stable message of one typed filesystem error.
pub fn error_message(error: FsError) -> &'static str {
    match error {
        FsError::NotFound => "not_found",
        FsError::Denied => "denied",
        FsError::TooLarge => "too_large",
        FsError::Io => "io",
        FsError::Exists => "exists",
        FsError::Changed => "changed",
        FsError::NotEmpty => "not_empty",
    }
}

/// Opens one file with `mode`.
///
/// # Errors
///
/// The typed [`FsError`] returned by the host.
pub async fn open(path: &str, mode: OpenMode) -> Result<File, FsError> {
    let file = wit_fs::open(path.to_owned(), mode).await?;
    Ok(AsyncFile::new(file))
}

/// Reads the sorted entries of one directory.
///
/// # Errors
///
/// The typed [`FsError`] returned by the host.
pub async fn read_dir(path: &str) -> Result<DirListing, FsError> {
    wit_fs::read_dir(path.to_owned()).await
}

/// Reads one path's metadata entry.
///
/// # Errors
///
/// The typed [`FsError`] returned by the host.
pub async fn stat(path: &str) -> Result<Entry, FsError> {
    wit_fs::stat(path.to_owned()).await
}

/// Creates one directory.
///
/// # Errors
///
/// The typed [`FsError`] returned by the host.
pub async fn mkdir(path: &str, parents: bool) -> Result<(), FsError> {
    wit_fs::mkdir(path.to_owned(), parents).await
}

/// Renames one path to another.
///
/// # Errors
///
/// The typed [`FsError`] returned by the host.
pub async fn rename(from: &str, to: &str, overwrite: bool) -> Result<(), FsError> {
    wit_fs::rename(from.to_owned(), to.to_owned(), overwrite).await
}

/// Removes one path.
///
/// # Errors
///
/// The typed [`FsError`] returned by the host.
pub async fn remove(path: &str, mode: RemoveMode, if_match: Option<&str>) -> Result<(), FsError> {
    wit_fs::remove(path.to_owned(), mode, if_match.map(str::to_owned)).await
}

/// Atomically writes one file and returns its new etag.
///
/// # Errors
///
/// The typed [`FsError`] returned by the host.
pub async fn write_file(
    path: &str,
    bytes: &[u8],
    if_match: Option<&str>,
) -> Result<String, FsError> {
    wit_fs::write_file(path.to_owned(), bytes.to_vec(), if_match.map(str::to_owned)).await
}

/// Reads one file as UTF-8 text.
///
/// # Errors
///
/// The typed [`FsError`] returned by the host.
pub async fn read_text(path: &str) -> Result<String, FsError> {
    wit_fs::read_text(path.to_owned()).await
}

/// Returns aggregate usage of the filesystem containing `path` (FS-69).
///
/// # Errors
///
/// The typed [`FsError`] returned by the host.
#[cfg(feature = "v1_4")]
pub async fn statvfs(path: &str) -> Result<FsUsage, FsError> {
    wit_fs::statvfs(path.to_owned()).await
}

#[cfg(test)]
#[path = "fs_tests.rs"]
mod tests;
