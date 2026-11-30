//! An in-memory transport that hands out scripted worker connections.

#![expect(clippy::disallowed_types, reason = "test fake")]

use super::*;

/// How a connection was closed, if it was.
pub(super) type Closed = Arc<Mutex<Option<CloseReason>>>;

/// One scripted worker connection: its NodeId, deck ← worker, deck → worker, close slot.
pub(super) type Scripted = (NodeId, DuplexStream, DuplexStream, Closed);

/// Hands out the scripted worker connections sent on its channel; closes with it.
pub(super) struct Workers(pub(super) tokio::sync::Mutex<mpsc::UnboundedReceiver<Scripted>>);
pub(super) struct Accepted(NodeId, Mutex<Option<(DuplexStream, DuplexStream)>>, Closed);
pub(super) struct PipeSend(Option<DuplexStream>);
pub(super) struct PipeRecv(DuplexStream);

impl Transport for Workers {
    type Conn = Accepted;

    async fn connect(&self, _peer: NodeId) -> Result<Accepted, TransportError> {
        Err(TransportError::Unreachable)
    }

    async fn accept(&self) -> Result<(NodeId, Accepted), TransportError> {
        let next = self.0.lock().await.recv().await;
        match next {
            Some((peer, r, w, closed)) => {
                Ok((peer, Accepted(peer, Mutex::new(Some((r, w))), closed)))
            }
            None => Err(TransportError::Closed),
        }
    }

    fn local_id(&self) -> NodeId {
        id(1)
    }

    async fn shutdown(&self) {}

    fn network_changed(&self) {}
}

impl Conn for Accepted {
    type Send = PipeSend;
    type Recv = PipeRecv;

    async fn open_bi(&self) -> Result<(PipeSend, PipeRecv), TransportError> {
        Err(TransportError::Closed)
    }

    async fn accept_bi(&self) -> Result<(PipeSend, PipeRecv), TransportError> {
        let (r, w) = self
            .1
            .lock()
            .unwrap()
            .take()
            .ok_or(TransportError::Closed)?;
        Ok((PipeSend(Some(w)), PipeRecv(r)))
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
        self.0
    }

    fn close(&self, reason: CloseReason) {
        *self.2.lock().unwrap() = Some(reason);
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
