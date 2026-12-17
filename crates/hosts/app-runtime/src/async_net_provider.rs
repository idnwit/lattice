//! Tokio-backed outbound TCP provider for the 1.3.0 `net` capability.

use std::fmt;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::time::Duration;

use lattice_wasm_engine::{AsyncTcpStream, BoxFuture, RawNetProvider};
use lattice_wasm_runtime::{MAX_CALL_TIME_MS, MAX_TRANSFER_CHUNK_BYTES, NetError, NetTarget};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// One connection deadline covering DNS resolution and every connect attempt
/// for one `connect` call (NET-12).
const NET_CONNECT_TIMEOUT_MS: u64 = MAX_CALL_TIME_MS;

/// One boxed asynchronous DNS resolution future.
pub(crate) type ResolveFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<SocketAddr>, NetError>> + Send + 'a>>;

/// Injectable DNS resolver of the outbound TCP provider (NET-14, NET-17).
pub trait DnsResolver: Send + Sync {
    /// Resolves `host:port` once for one connection attempt.
    fn resolve<'a>(&'a self, host: &'a str, port: u16) -> ResolveFuture<'a>;
}

/// System resolver backed by [`tokio::net::lookup_host`].
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemResolver;

impl DnsResolver for SystemResolver {
    fn resolve<'a>(&'a self, host: &'a str, port: u16) -> ResolveFuture<'a> {
        Box::pin(async move {
            let addresses = tokio::net::lookup_host((host, port))
                .await
                .map_err(|_| NetError::Dns)?;
            Ok(addresses.collect())
        })
    }
}

type ConnectFuture<'a> =
    Pin<Box<dyn Future<Output = std::io::Result<tokio::net::TcpStream>> + Send + 'a>>;

trait Connector: Send + Sync {
    fn connect<'a>(&'a self, address: SocketAddr) -> ConnectFuture<'a>;
}

struct SystemConnector;

impl Connector for SystemConnector {
    fn connect<'a>(&'a self, address: SocketAddr) -> ConnectFuture<'a> {
        Box::pin(tokio::net::TcpStream::connect(address))
    }
}

/// Raw outbound TCP provider applying the DNS rebinding and loopback policy.
pub struct TokioNetProvider<R: DnsResolver = SystemResolver> {
    resolver: R,
    connector: Box<dyn Connector>,
    timeout: Duration,
}

impl<R: DnsResolver> fmt::Debug for TokioNetProvider<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TokioNetProvider(..)")
    }
}

impl TokioNetProvider<SystemResolver> {
    /// Builds one provider with the system resolver and NET-12 deadline.
    pub fn new() -> Self {
        Self::with_resolver(SystemResolver)
    }
}

impl Default for TokioNetProvider<SystemResolver> {
    fn default() -> Self {
        Self::new()
    }
}

impl<R: DnsResolver> TokioNetProvider<R> {
    /// Builds one provider with an injected DNS resolver and NET-12 deadline.
    pub fn with_resolver(resolver: R) -> Self {
        Self {
            resolver,
            connector: Box::new(SystemConnector),
            timeout: Duration::from_millis(NET_CONNECT_TIMEOUT_MS),
        }
    }

    #[cfg(test)]
    fn with_test_parts(resolver: R, connector: Box<dyn Connector>, timeout: Duration) -> Self {
        Self {
            resolver,
            connector,
            timeout,
        }
    }

    async fn connect_impl(&self, target: NetTarget) -> Result<Box<dyn AsyncTcpStream>, NetError> {
        let deadline = tokio::time::Instant::now() + self.timeout;
        if let Ok(ip) = target.host().parse::<IpAddr>() {
            let address = SocketAddr::new(ip, target.port());
            let stream = tokio::time::timeout_at(deadline, self.connector.connect(address))
                .await
                .map_err(|_| NetError::ConnectFailed)?
                .map_err(|_| NetError::ConnectFailed)?;
            return Ok(Box::new(TokioTcpStream::new(stream)));
        }
        let resolved = tokio::time::timeout_at(
            deadline,
            self.resolver.resolve(target.host(), target.port()),
        )
        .await
        .map_err(|_| NetError::Dns)?
        .map_err(|_| NetError::Dns)?;
        if resolved.is_empty() {
            return Err(NetError::Dns);
        }
        if resolved
            .iter()
            .any(|address| forbidden_dns_address(address.ip()))
        {
            return Err(NetError::Denied);
        }
        for address in resolved {
            if tokio::time::Instant::now() >= deadline {
                return Err(NetError::ConnectFailed);
            }
            match tokio::time::timeout_at(deadline, self.connector.connect(address)).await {
                Ok(Ok(stream)) => return Ok(Box::new(TokioTcpStream::new(stream))),
                Ok(Err(_)) => {}
                Err(_) => return Err(NetError::ConnectFailed),
            }
        }
        Err(NetError::ConnectFailed)
    }
}

impl<R: DnsResolver> RawNetProvider for TokioNetProvider<R> {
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

fn map_stream_error(error: &std::io::Error) -> NetError {
    use std::io::ErrorKind;
    match error.kind() {
        ErrorKind::BrokenPipe
        | ErrorKind::ConnectionReset
        | ErrorKind::ConnectionAborted
        | ErrorKind::NotConnected
        | ErrorKind::UnexpectedEof => NetError::Closed,
        _ => NetError::Io,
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
                .map_err(|error| map_stream_error(&error))?;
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
                .map_err(|error| map_stream_error(&error))?;
            self.stream
                .flush()
                .await
                .map_err(|error| map_stream_error(&error))?;
            Ok(length)
        })
    }

    fn shutdown(&mut self) -> BoxFuture<'_, Result<(), NetError>> {
        Box::pin(async move { self.stream.shutdown().await.map_err(|_| NetError::Closed) })
    }
}

#[cfg(test)]
#[path = "async_net_provider_tests.rs"]
mod tests;
