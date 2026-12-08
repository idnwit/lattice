//! A scripted worker connection for the deck's pairing round trip.

#![expect(clippy::disallowed_types, reason = "test fake")]

use super::*;

/// How the connection was closed, if it was.
pub(super) type Closed = Arc<Mutex<Option<CloseReason>>>;

/// The deck's end of one connection: `open_bi` hands out the pipes once.
pub(super) struct FakeConn {
    pub(super) pipes: Mutex<Option<(DuplexStream, DuplexStream)>>,
    pub(super) closed: Closed,
}

pub(super) struct PipeSend(Option<DuplexStream>);
pub(super) struct PipeRecv(DuplexStream);

impl Conn for FakeConn {
    type Send = PipeSend;
    type Recv = PipeRecv;

    async fn open_bi(&self) -> Result<(PipeSend, PipeRecv), TransportError> {
        let (r, w) = self
            .pipes
            .lock()
            .unwrap()
            .take()
            .ok_or(TransportError::Closed)?;
        Ok((PipeSend(Some(w)), PipeRecv(r)))
    }

    async fn accept_bi(&self) -> Result<(PipeSend, PipeRecv), TransportError> {
        Err(TransportError::Closed)
    }

    fn send_datagram(&self, _bytes: Bytes) -> Result<(), TransportError> {
        Err(TransportError::Closed)
    }

    async fn recv_datagram(&self) -> Result<Bytes, TransportError> {
        Err(TransportError::Closed)
    }

    fn path(&self) -> PathInfo {
        PathInfo::new(PathKind::Direct, Duration::from_millis(1))
    }

    async fn status_changed(&mut self) -> Result<LinkStatus, TransportError> {
        std::future::pending().await
    }

    fn remote_id(&self) -> NodeId {
        NodeKey::from_secret(SecretKeyBytes::new([1; 32])).node_id()
    }

    fn close(&self, reason: CloseReason) {
        *self.closed.lock().unwrap() = Some(reason);
    }
}

impl SendStream for PipeSend {
    async fn write_all(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
        let w = self.0.as_mut().ok_or(TransportError::Closed)?;
        w.write_all(bytes)
            .await
            .map_err(|e| TransportError::Io(e.to_string()))
    }

    fn finish(&mut self) -> Result<(), TransportError> {
        self.0.take().map(drop).ok_or(TransportError::Closed)
    }
}

impl RecvStream for PipeRecv {
    async fn read(&mut self, buf: &mut [u8]) -> Result<Option<usize>, TransportError> {
        match self.0.read(buf).await {
            Ok(0) => Ok(None),
            Ok(n) => Ok(Some(n)),
            Err(e) => Err(TransportError::Io(e.to_string())),
        }
    }
}
