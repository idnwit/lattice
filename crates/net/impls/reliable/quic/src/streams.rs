use lattice_reliable_contract::{
    ReliableError, ReliableRecvStream, ReliableSendStream, StreamPriority,
};

/// Placeholder reliable send stream.
#[derive(Debug)]
pub struct QuicSendStream;

impl ReliableSendStream for QuicSendStream {
    async fn write_all(&mut self, _bytes: &[u8]) -> Result<(), ReliableError> {
        Err(ReliableError::Unimplemented)
    }

    fn finish(&mut self) -> Result<(), ReliableError> {
        Err(ReliableError::Unimplemented)
    }

    fn set_priority(&mut self, _priority: StreamPriority) -> Result<(), ReliableError> {
        Err(ReliableError::Unimplemented)
    }
}

/// Placeholder reliable receive stream.
#[derive(Debug)]
pub struct QuicRecvStream;

impl ReliableRecvStream for QuicRecvStream {
    async fn read(&mut self, _buf: &mut [u8]) -> Result<Option<usize>, ReliableError> {
        Err(ReliableError::Unimplemented)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_streams_return_unimplemented() {
        let mut send = QuicSendStream;
        assert_eq!(
            send.finish().unwrap_err(),
            ReliableError::Unimplemented,
            "case=finish"
        );
        assert_eq!(
            send.set_priority(StreamPriority::INPUT).unwrap_err(),
            ReliableError::Unimplemented,
            "case=priority"
        );
        let _recv = QuicRecvStream;
    }
}
