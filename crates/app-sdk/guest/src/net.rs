//! 1.3.0 outbound TCP capability exposed through standard `futures::io`
//! traits (`docs/specs/app_sdk/04-net.md`).

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll};

use futures::io::{AsyncRead, AsyncWrite};

use crate::MAX_TRANSFER_CHUNK_BYTES;
use crate::abi::v1_3::runner_v1_3::lattice::app::net_host as wit_net;
pub use crate::abi::v1_3::runner_v1_3::lattice::app::types::NetError;

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

/// Raw asynchronous stream operations behind [`TcpStream`].
pub trait RawTcpStream {
    /// Reads at most `max_bytes`, returning empty at EOF.
    fn read(&self, max_bytes: u64) -> BoxFuture<'_, Result<Vec<u8>, NetError>>;
    /// Writes all `bytes`.
    fn write(&self, bytes: Vec<u8>) -> BoxFuture<'_, Result<u64, NetError>>;
    /// Shuts down the write half.
    fn shutdown(&self) -> BoxFuture<'_, Result<(), NetError>>;
}

impl RawTcpStream for wit_net::TcpStream {
    fn read(&self, max_bytes: u64) -> BoxFuture<'_, Result<Vec<u8>, NetError>> {
        Box::pin(wit_net::TcpStream::read(self, max_bytes))
    }

    fn write(&self, bytes: Vec<u8>) -> BoxFuture<'_, Result<u64, NetError>> {
        Box::pin(wit_net::TcpStream::write(self, bytes))
    }

    fn shutdown(&self) -> BoxFuture<'_, Result<(), NetError>> {
        Box::pin(wit_net::TcpStream::shutdown(self))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OpKey {
    Read(usize),
    Write(usize),
    Shutdown,
}

enum OpResult {
    Read(Vec<u8>),
    Write(u64),
    Shutdown,
}

type Pending = Pin<Box<dyn Future<Output = Result<OpResult, NetError>>>>;

struct InFlight {
    key: OpKey,
    future: Pending,
}

/// One outbound TCP stream implementing `AsyncRead` and `AsyncWrite`.
pub struct AsyncTcpStream<R: RawTcpStream + 'static> {
    inner: Rc<R>,
    pending: Option<InFlight>,
    closed: bool,
}

impl<R: RawTcpStream + 'static> AsyncTcpStream<R> {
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
    ) -> Poll<Result<OpResult, NetError>> {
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
            return Poll::Ready(Err(NetError::Io));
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

fn unexpected_result() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "host returned an unexpected operation result",
    )
}

impl<R: RawTcpStream + 'static> AsyncRead for AsyncTcpStream<R> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        if buf.is_empty() {
            return Poll::Ready(Ok(0));
        }
        let max = buf.len().min(MAX_TRANSFER_CHUNK_BYTES);
        let max_text = u64::try_from(max).unwrap_or(u64::MAX);
        let this = self.get_mut();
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

impl<R: RawTcpStream + 'static> AsyncWrite for AsyncTcpStream<R> {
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
            return Poll::Ready(Err(io_error(NetError::Closed)));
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

    fn poll_close(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.closed {
            return Poll::Ready(Ok(()));
        }
        match this.poll_op(cx, OpKey::Shutdown, move |inner| {
            Box::pin(async move { inner.shutdown().await.map(|()| OpResult::Shutdown) })
        }) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(error)) => Poll::Ready(Err(io_error(error))),
            Poll::Ready(Ok(OpResult::Shutdown)) => {
                this.closed = true;
                Poll::Ready(Ok(()))
            }
            Poll::Ready(Ok(_)) => Poll::Ready(Err(unexpected_result())),
        }
    }
}

/// An outbound TCP stream over the WIT `tcp-stream` resource.
pub type TcpStream = AsyncTcpStream<wit_net::TcpStream>;

fn io_error(error: NetError) -> io::Error {
    io::Error::other(error_message(error))
}

/// Stable message of one typed network error.
pub fn error_message(error: NetError) -> &'static str {
    match error {
        NetError::Denied => "denied",
        NetError::InvalidTarget => "invalid_target",
        NetError::Dns => "dns",
        NetError::ConnectFailed => "connect_failed",
        NetError::Closed => "closed",
        NetError::TooLarge => "too_large",
        NetError::Io => "io",
    }
}

/// Opens one outbound TCP connection to `host:port`.
///
/// # Errors
///
/// The typed [`NetError`] returned by the host.
pub async fn connect(host: &str, port: u16) -> Result<TcpStream, NetError> {
    let stream = wit_net::connect(host.to_owned(), port).await?;
    Ok(AsyncTcpStream::new(stream))
}

#[cfg(test)]
#[path = "net_tests.rs"]
mod tests;
