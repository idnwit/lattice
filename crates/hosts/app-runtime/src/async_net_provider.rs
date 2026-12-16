//! Tokio-backed outbound TCP provider for the 1.3.0 `net` capability.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use lattice_wasm_engine::{AsyncTcpStream, BoxFuture, RawNetProvider};
use lattice_wasm_runtime::{MAX_TRANSFER_CHUNK_BYTES, NetError, NetTarget};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Named connect timeout for one outbound TCP attempt (NET-12).
const NET_CONNECT_TIMEOUT_MS: u64 = 10_000;

/// Raw outbound TCP provider applying the DNS rebinding and loopback policy.
#[derive(Clone, Copy, Debug, Default)]
pub struct TokioNetProvider;

impl TokioNetProvider {
    /// Builds one provider with the default NET-12 bounds.
    pub const fn new() -> Self {
        Self
    }

    async fn connect_impl(&self, target: NetTarget) -> Result<Box<dyn AsyncTcpStream>, NetError> {
        let timeout = Duration::from_millis(NET_CONNECT_TIMEOUT_MS);
        if let Ok(ip) = target.host().parse::<IpAddr>() {
            let address = SocketAddr::new(ip, target.port());
            let stream = tokio::time::timeout(timeout, tokio::net::TcpStream::connect(address))
                .await
                .map_err(|_| NetError::ConnectFailed)?
                .map_err(|_| NetError::ConnectFailed)?;
            return Ok(Box::new(TokioTcpStream::new(stream)));
        }
        let addresses = tokio::time::timeout(
            timeout,
            tokio::net::lookup_host((target.host(), target.port())),
        )
        .await
        .map_err(|_| NetError::Dns)?
        .map_err(|_| NetError::Dns)?;
        let resolved: Vec<SocketAddr> = addresses.collect();
        if resolved.is_empty() {
            return Err(NetError::Dns);
        }
        if resolved
            .iter()
            .any(|address| forbidden_dns_address(address.ip()))
        {
            return Err(NetError::Denied);
        }
        let mut last_error = NetError::ConnectFailed;
        for address in resolved {
            match tokio::time::timeout(timeout, tokio::net::TcpStream::connect(address)).await {
                Ok(Ok(stream)) => return Ok(Box::new(TokioTcpStream::new(stream))),
                Ok(Err(_)) => last_error = NetError::ConnectFailed,
                Err(_) => last_error = NetError::ConnectFailed,
            }
        }
        Err(last_error)
    }
}

impl RawNetProvider for TokioNetProvider {
    fn connect(
        &self,
        target: NetTarget,
    ) -> BoxFuture<'_, Result<Box<dyn AsyncTcpStream>, NetError>> {
        Box::pin(self.connect_impl(target))
    }
}

fn forbidden_dns_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => forbidden_v4(v4),
        IpAddr::V6(v6) => forbidden_v6(v6),
    }
}

fn forbidden_v4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_broadcast()
        || ip.is_link_local()
        || ip.is_private()
        || octets[0] == 0
        || (octets[0] == 100 && (64..128).contains(&octets[1]))
}

fn forbidden_v6(ip: Ipv6Addr) -> bool {
    let segments = ip.segments();
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (segments[0] & 0xfe00) == 0xfc00
        || (segments[0] & 0xffc0) == 0xfe80
        || ip.to_ipv4_mapped().is_some_and(forbidden_v4)
}

struct TokioTcpStream {
    stream: tokio::net::TcpStream,
}

impl TokioTcpStream {
    fn new(stream: tokio::net::TcpStream) -> Self {
        Self { stream }
    }
}

impl AsyncTcpStream for TokioTcpStream {
    fn read(&mut self, max_bytes: u64) -> BoxFuture<'_, Result<Vec<u8>, NetError>> {
        Box::pin(async move {
            if max_bytes > MAX_TRANSFER_CHUNK_BYTES as u64 {
                return Err(NetError::TooLarge);
            }
            let Ok(length) = usize::try_from(max_bytes) else {
                return Err(NetError::TooLarge);
            };
            if length == 0 {
                return Ok(Vec::new());
            }
            let mut buffer = vec![0_u8; length];
            let read = self
                .stream
                .read(&mut buffer)
                .await
                .map_err(|_| NetError::Io)?;
            if read == 0 && length > 0 {
                return Ok(Vec::new());
            }
            buffer.truncate(read);
            Ok(buffer)
        })
    }

    fn write(&mut self, bytes: Vec<u8>) -> BoxFuture<'_, Result<u64, NetError>> {
        Box::pin(async move {
            if bytes.len() > MAX_TRANSFER_CHUNK_BYTES {
                return Err(NetError::TooLarge);
            }
            let length = u64::try_from(bytes.len()).map_err(|_| NetError::TooLarge)?;
            self.stream
                .write_all(&bytes)
                .await
                .map_err(|_| NetError::Closed)?;
            self.stream.flush().await.map_err(|_| NetError::Closed)?;
            Ok(length)
        })
    }

    fn shutdown(&mut self) -> BoxFuture<'_, Result<(), NetError>> {
        Box::pin(async move { self.stream.shutdown().await.map_err(|_| NetError::Closed) })
    }
}
