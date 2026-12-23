//! Bounded HTTP connections (RB-31): a fixed count, each with a fixed lifetime.

use crate::bounds::{RELAY_STATUS_CONNECTION_TTL, RELAY_STATUS_MAX_CONNECTIONS};
use axum::serve::Listener;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Sleep;

/// Pause after a failed accept, such as when no file descriptor is left.
const ACCEPT_RETRY: Duration = Duration::from_millis(500);

pub(super) struct LimitedListener {
    inner: TcpListener,
    /// Every open connection holds one clone, so the count is the number of them plus one.
    open: Arc<()>,
}

impl LimitedListener {
    pub(super) fn new(inner: TcpListener) -> Self {
        Self {
            inner,
            open: Arc::new(()),
        }
    }
}

impl Listener for LimitedListener {
    type Io = LimitedStream;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            match self.inner.accept().await {
                // Without a free slot the stream drops here, which closes it.
                Ok((stream, address)) => {
                    if Arc::strong_count(&self.open) <= RELAY_STATUS_MAX_CONNECTIONS {
                        let slot = Arc::clone(&self.open);
                        return (LimitedStream::new(stream, slot), address);
                    }
                }
                Err(_) => tokio::time::sleep(ACCEPT_RETRY).await,
            }
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        self.inner.local_addr()
    }
}

/// One connection that holds its slot and fails after its lifetime, so a client that sends
/// or reads nothing cannot keep the slot.
pub(super) struct LimitedStream {
    inner: TcpStream,
    lifetime: Pin<Box<Sleep>>,
    _slot: Arc<()>,
}

impl LimitedStream {
    fn new(inner: TcpStream, slot: Arc<()>) -> Self {
        Self {
            inner,
            lifetime: Box::pin(tokio::time::sleep(RELAY_STATUS_CONNECTION_TTL)),
            _slot: slot,
        }
    }

    fn expired(&mut self, cx: &mut Context<'_>) -> bool {
        self.lifetime.as_mut().poll(cx).is_ready()
    }
}

fn timed_out<T>() -> Poll<io::Result<T>> {
    Poll::Ready(Err(io::ErrorKind::TimedOut.into()))
}

impl AsyncRead for LimitedStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.expired(cx) {
            return timed_out();
        }
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for LimitedStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        if self.expired(cx) {
            return timed_out();
        }
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}
