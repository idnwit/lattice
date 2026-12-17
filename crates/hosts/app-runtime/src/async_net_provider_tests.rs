use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lattice_wasm_engine::RawNetProvider;
use lattice_wasm_runtime::NetTarget;

use super::{
    ConnectFuture, Connector, DnsResolver, NetError, ResolveFuture, TokioNetProvider,
    map_stream_error,
};

#[expect(
    clippy::disallowed_types,
    reason = "provider unit test fake records resolver and connector calls across async tasks"
)]
type TestMutex<T> = std::sync::Mutex<T>;

struct FakeResolver {
    responses: Vec<Vec<SocketAddr>>,
    delay: Duration,
    calls: Arc<TestMutex<usize>>,
}

impl DnsResolver for FakeResolver {
    fn resolve<'a>(&'a self, _host: &'a str, _port: u16) -> ResolveFuture<'a> {
        let calls = Arc::clone(&self.calls);
        let delay = self.delay;
        let response = {
            let mut count = calls.lock().expect("resolver calls");
            let index = (*count).min(self.responses.len().saturating_sub(1));
            *count += 1;
            self.responses.get(index).cloned().unwrap_or_default()
        };
        Box::pin(async move {
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            Ok(response)
        })
    }
}

struct FakeConnector {
    delay: Duration,
    calls: Arc<TestMutex<Vec<SocketAddr>>>,
}

impl Connector for FakeConnector {
    fn connect<'a>(&'a self, address: SocketAddr) -> ConnectFuture<'a> {
        let calls = Arc::clone(&self.calls);
        let delay = self.delay;
        Box::pin(async move {
            calls.lock().expect("connector calls").push(address);
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            Err(std::io::Error::other("fake connect failure"))
        })
    }
}

fn address(ip: &str, port: u16) -> SocketAddr {
    SocketAddr::new(ip.parse().expect("test ip"), port)
}

type FakeParts = (
    TokioNetProvider<FakeResolver>,
    Arc<TestMutex<usize>>,
    Arc<TestMutex<Vec<SocketAddr>>>,
);

fn make_provider(
    responses: Vec<Vec<SocketAddr>>,
    resolver_delay: Duration,
    connector_delay: Duration,
    timeout: Duration,
) -> FakeParts {
    let resolver_calls = Arc::new(TestMutex::new(0));
    let connector_calls = Arc::new(TestMutex::new(Vec::new()));
    let resolver = FakeResolver {
        responses,
        delay: resolver_delay,
        calls: Arc::clone(&resolver_calls),
    };
    let connector = Box::new(FakeConnector {
        delay: connector_delay,
        calls: Arc::clone(&connector_calls),
    });
    let provider = TokioNetProvider::with_test_parts(resolver, connector, timeout);
    (provider, resolver_calls, connector_calls)
}

fn target(host: &str, port: u16) -> NetTarget {
    NetTarget::try_new(host, port).expect("test target")
}

#[tokio::test]
async fn connect_uses_one_deadline_across_multiple_dns_addresses() {
    let addresses = vec![
        address("192.0.2.1", 443),
        address("192.0.2.2", 443),
        address("192.0.2.3", 443),
    ];
    let (provider, resolver_calls, connector_calls) = make_provider(
        vec![addresses],
        Duration::ZERO,
        Duration::from_millis(70),
        Duration::from_millis(100),
    );
    let started = Instant::now();
    let error = provider
        .connect(target("example.com", 443))
        .await
        .err()
        .expect("all attempts fail");
    let elapsed = started.elapsed();
    assert_eq!(error, NetError::ConnectFailed);
    assert!(
        elapsed < Duration::from_millis(180),
        "deadline must cover all addresses, elapsed={elapsed:?}"
    );
    assert_eq!(*resolver_calls.lock().expect("resolver calls"), 1);
    assert!(
        connector_calls.lock().expect("connector calls").len() <= 2,
        "provider must not start every address after deadline"
    );
}

#[tokio::test]
async fn connect_shares_deadline_between_dns_lookup_and_connect() {
    let addresses = vec![
        address("192.0.2.10", 443),
        address("192.0.2.11", 443),
        address("192.0.2.12", 443),
    ];
    let (provider, resolver_calls, connector_calls) = make_provider(
        vec![addresses],
        Duration::from_millis(40),
        Duration::from_millis(50),
        Duration::from_millis(100),
    );
    let started = Instant::now();
    let error = provider
        .connect(target("example.com", 443))
        .await
        .err()
        .expect("attempts fail");
    let elapsed = started.elapsed();
    assert_eq!(error, NetError::ConnectFailed);
    assert!(
        elapsed < Duration::from_millis(180),
        "DNS time must count in the one deadline, elapsed={elapsed:?}"
    );
    assert_eq!(*resolver_calls.lock().expect("resolver calls"), 1);
    assert!(connector_calls.lock().expect("connector calls").len() <= 2);
}

#[tokio::test]
async fn connect_bounds_slow_dns_lookup_with_the_same_deadline() {
    let (provider, resolver_calls, connector_calls) = make_provider(
        vec![vec![address("192.0.2.20", 443)]],
        Duration::from_millis(200),
        Duration::ZERO,
        Duration::from_millis(70),
    );
    let started = Instant::now();
    let error = provider
        .connect(target("example.com", 443))
        .await
        .err()
        .expect("lookup times out");
    let elapsed = started.elapsed();
    assert_eq!(error, NetError::Dns);
    assert!(
        elapsed < Duration::from_millis(150),
        "slow DNS must obey the connect deadline, elapsed={elapsed:?}"
    );
    assert_eq!(*resolver_calls.lock().expect("resolver calls"), 1);
    assert!(connector_calls.lock().expect("connector calls").is_empty());
}

#[tokio::test]
async fn connect_resolves_once_and_refuses_rebinding_to_forbidden_address() {
    let first = vec![address("192.0.2.30", 443), address("192.0.2.31", 443)];
    let second = vec![address("127.0.0.1", 443)];
    let (provider, resolver_calls, connector_calls) = make_provider(
        vec![first, second],
        Duration::ZERO,
        Duration::ZERO,
        Duration::from_millis(100),
    );
    let error = provider
        .connect(target("example.com", 443))
        .await
        .err()
        .expect("connect fails");
    assert_eq!(error, NetError::ConnectFailed);
    assert_eq!(*resolver_calls.lock().expect("resolver calls"), 1);
    {
        let calls = connector_calls.lock().expect("connector calls");
        assert_eq!(calls.len(), 2);
        assert!(
            calls
                .iter()
                .all(|addr| addr.ip().to_string().starts_with("192.0.2."))
        );
    }

    let mixed = vec![address("192.0.2.32", 443), address("127.0.0.1", 443)];
    let (provider, resolver_calls, connector_calls) = make_provider(
        vec![mixed],
        Duration::ZERO,
        Duration::ZERO,
        Duration::from_millis(100),
    );
    let error = provider
        .connect(target("example.com", 443))
        .await
        .err()
        .expect("forbidden address denies");
    assert_eq!(error, NetError::Denied);
    assert_eq!(*resolver_calls.lock().expect("resolver calls"), 1);
    assert!(connector_calls.lock().expect("connector calls").is_empty());
}

#[tokio::test]
async fn connect_bracketed_ipv6_literal_skips_dns_and_connects_exact_literal() {
    let (provider, resolver_calls, connector_calls) = make_provider(
        vec![vec![address("127.0.0.1", 80)]],
        Duration::ZERO,
        Duration::ZERO,
        Duration::from_millis(100),
    );
    let parsed = target("[::1]", 443);
    assert_eq!(parsed.host(), "::1");
    let error = provider
        .connect(parsed)
        .await
        .err()
        .expect("fake connector fails");
    assert_eq!(error, NetError::ConnectFailed);
    assert_eq!(*resolver_calls.lock().expect("resolver calls"), 0);
    let calls = connector_calls.lock().expect("connector calls");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0], "[::1]:443".parse::<SocketAddr>().expect("v6"));
}

#[tokio::test]
async fn connect_literal_ip_deadline_maps_to_connect_failed() {
    let (provider, resolver_calls, connector_calls) = make_provider(
        Vec::new(),
        Duration::ZERO,
        Duration::from_millis(150),
        Duration::from_millis(50),
    );
    let error = provider
        .connect(target("192.0.2.1", 443))
        .await
        .err()
        .expect("connect times out");
    assert_eq!(error, NetError::ConnectFailed);
    assert_eq!(*resolver_calls.lock().expect("resolver calls"), 0);
    assert_eq!(connector_calls.lock().expect("connector calls").len(), 1);
}

#[test]
fn stream_error_mapping_matches_net_error_table() {
    use std::io::{Error, ErrorKind};
    for (kind, expected, case) in [
        (ErrorKind::BrokenPipe, NetError::Closed, "broken-pipe"),
        (ErrorKind::ConnectionReset, NetError::Closed, "reset"),
        (ErrorKind::ConnectionAborted, NetError::Closed, "aborted"),
        (ErrorKind::NotConnected, NetError::Closed, "not-connected"),
        (ErrorKind::UnexpectedEof, NetError::Closed, "eof"),
        (ErrorKind::TimedOut, NetError::Io, "timeout"),
        (ErrorKind::Other, NetError::Io, "other"),
    ] {
        assert_eq!(
            map_stream_error(&Error::from(kind)),
            expected,
            "case={case}"
        );
    }
}
