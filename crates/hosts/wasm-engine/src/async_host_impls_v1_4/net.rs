//! Async network capability host trait implementations for 1.4.0.

use super::*;

impl<T> wit_net::HostWithStore<T> for HasSelf<AsyncHostState> {
    async fn connect(
        accessor: AccessorState<'_, T>,
        host: String,
        port: u16,
    ) -> Result<Resource<wit_net::TcpStream>, wit::NetError> {
        let net = net_host(accessor)?;
        let stream = net.connect(host, port).await.map_err(wit_net_error)?;
        accessor.with(|mut access| {
            access
                .get()
                .table
                .push(HostTcpStream::new(stream))
                .map_err(|_| wit::NetError::Denied)
        })
    }
}

impl<T> wit_net::HostTcpStreamWithStore<T> for HasSelf<AsyncHostState> {
    async fn read(
        accessor: AccessorState<'_, T>,
        self_: Resource<wit_net::TcpStream>,
        max_bytes: u64,
    ) -> Result<Vec<u8>, wit::NetError> {
        let _ = net_host(accessor)?;
        let _ = check_net_read_bound(max_bytes)?;
        let mut stream = take_stream(accessor, &self_)?;
        let result = stream.read(max_bytes).await.map_err(wit_net_error);
        put_stream(accessor, &self_, stream)?;
        result
    }

    async fn write(
        accessor: AccessorState<'_, T>,
        self_: Resource<wit_net::TcpStream>,
        bytes: Vec<u8>,
    ) -> Result<u64, wit::NetError> {
        let _ = net_host(accessor)?;
        if bytes.len() > runtime::MAX_TRANSFER_CHUNK_BYTES {
            return Err(wit::NetError::TooLarge);
        }
        let mut stream = take_stream(accessor, &self_)?;
        let result = stream.write(bytes).await.map_err(wit_net_error);
        put_stream(accessor, &self_, stream)?;
        result
    }

    async fn shutdown(
        accessor: AccessorState<'_, T>,
        self_: Resource<wit_net::TcpStream>,
    ) -> Result<(), wit::NetError> {
        let _ = net_host(accessor)?;
        let mut stream = take_stream(accessor, &self_)?;
        let result = stream.shutdown().await.map_err(wit_net_error);
        put_stream(accessor, &self_, stream)?;
        result
    }
}

impl wit_net::HostTcpStream for AsyncHostState {
    fn drop(&mut self, rep: Resource<wit_net::TcpStream>) -> wasmtime::Result<()> {
        let _stream = self.table.delete(rep)?;
        Ok(())
    }
}

impl wit_net::Host for AsyncHostState {}
