//! 1.3.0 outbound TCP capability exposed through standard `futures::io`
//! traits (`docs/specs/app_sdk/04-net.md`).

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll};

use futures::io::{AsyncRead, AsyncWrite};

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

enum OpResult {
    Read(Vec<u8>),
    Write(u64),
    Shutdown,
}

type Pending = Pin<Box<dyn Future<Output = Result<OpResult, NetError>>>>;

/// One outbound TCP stream implementing `AsyncRead` and `AsyncWrite`.
pub struct AsyncTcpStream<R: RawTcpStream + 'static> {
    inner: Rc<R>,
    pending: Option<Pending>,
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
        start: impl FnOnce(Rc<R>) -> Pending,
    ) -> Poll<Result<OpResult, NetError>> {
        if self.pending.is_none() {
            self.pending = Some(start(Rc::clone(&self.inner)));
        }
        let Some(pending) = self.pending.as_mut() else {
            return Poll::Ready(Err(NetError::Io));
        };
        match pending.as_mut().poll(cx) {
            Poll::Ready(result) => {
                self.pending = None;
                Poll::Ready(result)
            }
            Poll::Pending => Poll::Pending,
        }
    }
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
        let max = u64::try_from(buf.len()).unwrap_or(u64::MAX);
        let this = self.get_mut();
        match this.poll_op(cx, move |inner| {
            Box::pin(async move { inner.read(max).await.map(OpResult::Read) })
        }) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(error)) => Poll::Ready(Err(io_error(error))),
            Poll::Ready(Ok(OpResult::Read(bytes))) => {
                if bytes.len() > buf.len() {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "host read returned more bytes than requested",
                    )));
                }
                buf[..bytes.len()].copy_from_slice(&bytes);
                Poll::Ready(Ok(bytes.len()))
            }
            Poll::Ready(Ok(_)) => Poll::Ready(Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "host returned an unexpected operation result",
            ))),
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
        let bytes = buf.to_vec();
        let this = self.get_mut();
        match this.poll_op(cx, move |inner| {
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
                if count > buf.len() {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "host write returned more bytes than supplied",
                    )));
                }
                Poll::Ready(Ok(count))
            }
            Poll::Ready(Ok(_)) => Poll::Ready(Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "host returned an unexpected operation result",
            ))),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_close(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.pending.is_none() && this.closed {
            return Poll::Ready(Ok(()));
        }
        match this.poll_op(cx, move |inner| {
            Box::pin(async move { inner.shutdown().await.map(|()| OpResult::Shutdown) })
        }) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(error)) => Poll::Ready(Err(io_error(error))),
            Poll::Ready(Ok(_)) => {
                this.closed = true;
                Poll::Ready(Ok(()))
            }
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
mod tests {
    use std::task::Context;

    use futures::io::{AsyncRead, AsyncWrite};

    use super::*;

    struct FakeStream;

    impl RawTcpStream for FakeStream {
        fn read(&self, max_bytes: u64) -> BoxFuture<'_, Result<Vec<u8>, NetError>> {
            Box::pin(async move {
                let amount = usize::try_from(max_bytes).unwrap_or(0).min(2);
                Ok(vec![b'z'; amount])
            })
        }

        fn write(&self, bytes: Vec<u8>) -> BoxFuture<'_, Result<u64, NetError>> {
            Box::pin(async move { Ok(bytes.len() as u64) })
        }

        fn shutdown(&self) -> BoxFuture<'_, Result<(), NetError>> {
            Box::pin(async { Ok(()) })
        }
    }

    fn context() -> Context<'static> {
        let waker = futures::task::noop_waker();
        let waker = Box::leak(Box::new(waker));
        Context::from_waker(waker)
    }

    #[test]
    fn async_tcp_stream_implements_futures_io_read_write_and_close() {
        let mut stream = AsyncTcpStream::new(FakeStream);
        let mut cx = context();
        let mut buffer = [0_u8; 8];
        match Pin::new(&mut stream).poll_read(&mut cx, &mut buffer) {
            Poll::Ready(Ok(2)) => assert_eq!(&buffer[..2], b"zz"),
            other => panic!("unexpected read result: {other:?}"),
        }
        match Pin::new(&mut stream).poll_write(&mut cx, b"abc") {
            Poll::Ready(Ok(3)) => {}
            other => panic!("unexpected write result: {other:?}"),
        }
        match Pin::new(&mut stream).poll_close(&mut cx) {
            Poll::Ready(Ok(())) => {}
            other => panic!("unexpected close result: {other:?}"),
        }
    }
}
