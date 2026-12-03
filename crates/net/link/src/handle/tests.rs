//! `LinkHandle`, `LinkPort` and `bind` (15-link.md › Handle).

use super::*;
use lattice_key::SecretKeyBytes;

fn key(seed: u8) -> NodeKey {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32]))
}

#[test]
fn error_codes_are_stable_and_namespaced() {
    assert_eq!(
        ConfigError::NonLoopbackBind.code(),
        "link.non_loopback_bind"
    );
}

#[test]
fn non_loopback_bind_is_refused() {
    for bad in [
        "0.0.0.0:0",
        "[::]:0",
        "192.168.1.10:4433",
        "[2001:db8::1]:0",
    ] {
        let addr = bad.parse().unwrap();
        let got = LinkConfig::direct(key(1), addr).err();
        assert_eq!(got, Some(ConfigError::NonLoopbackBind), "case={bad}");
    }
    for ok in ["127.0.0.1:0", "[::1]:0"] {
        assert!(
            LinkConfig::direct(key(1), ok.parse().unwrap()).is_ok(),
            "case={ok}"
        );
    }
}

/// The handle answers what the owner answers; a gone owner fails every call.
#[tokio::test]
async fn the_handle_reaches_the_port_until_it_is_gone() {
    let relay = HomeRelay::unpinned("127.0.0.1:9".parse().unwrap());
    let cfg = LinkConfig::relay(key(1), relay, "127.0.0.1:0".parse().unwrap());
    let (mut parts, handle) = bind(cfg).await.unwrap();
    assert_ne!(handle.local_addr().port(), 0, "a :0 bind resolves");
    let home = handle.home();
    let first = home.borrow().unwrap();
    assert_eq!(first.registration(), Registration::Registering);
    assert!(first.is_home());
    assert_eq!(handle.relay_statuses().len(), 1);

    let asked = tokio::spawn({
        let handle = handle.clone();
        async move { handle.trust(vec![key(2).node_id()]).await }
    });
    match parts.port.recv().await {
        Some(PortCall {
            call: LinkCall::Trust(set),
            reply,
        }) => {
            assert_eq!(set, vec![key(2).node_id()]);
            reply.send(LinkReply::Trusted(Trusted::Replaced)).unwrap();
        }
        other => panic!("not a trust call: {other:?}"),
    }
    assert_eq!(asked.await.unwrap(), Ok(Trusted::Replaced));

    drop(parts);
    assert_eq!(handle.trust(Vec::new()).await, Err(TransportError::Closed));
    assert!(!handle.set_home(relay).await, "no node, no home");
    assert!(!handle.clear_home().await, "no node, no clear");
}

/// The home watch changes only when the home status did (12-node.md, rule 19).
#[tokio::test]
async fn publish_moves_the_home_watch_only_on_a_change() {
    let relay = HomeRelay::unpinned("127.0.0.1:9".parse().unwrap());
    let cfg = LinkConfig::relay(key(1), relay, "127.0.0.1:0".parse().unwrap());
    let (parts, handle) = bind(cfg).await.unwrap();
    let mut home = handle.home();
    let same = handle.relay_statuses();
    let other = RelayStatus::new(
        "127.0.0.1:8".parse().unwrap(),
        None,
        Registration::Registering,
    );
    parts.port.publish([same.clone(), vec![other]].concat());
    assert!(!home.has_changed().unwrap(), "the home status is the same");
    assert_eq!(handle.relay_statuses().len(), 2);
    let observed = "127.0.0.1:7".parse().unwrap();
    let registered = RelayStatus::home(relay.addr(), None, Registration::Registered { observed });
    parts.port.publish(vec![registered]);
    assert!(home.has_changed().unwrap());
    assert_eq!(*home.borrow_and_update(), Some(registered));
}

/// 15-link.md › Handle: a node bound without a relay has a home watch; it shows a home
/// relay once one is set, and `None` again once it is cleared, while an extra stays.
#[tokio::test]
async fn the_home_watch_exists_without_a_relay() {
    let cfg = LinkConfig::direct(key(1), "127.0.0.1:0".parse().unwrap()).unwrap();
    let (parts, handle) = bind(cfg).await.unwrap();
    let mut home = handle.home();
    assert_eq!(*home.borrow_and_update(), None);
    let at = "127.0.0.1:9".parse().unwrap();
    let set = RelayStatus::home(at, None, Registration::Registering);
    parts.port.publish(vec![set]);
    assert_eq!(*home.borrow_and_update(), Some(set));
    let extra = RelayStatus::new(at, None, Registration::Registering);
    parts.port.publish(vec![extra]);
    assert!(home.has_changed().unwrap());
    assert_eq!(*home.borrow_and_update(), None, "an extra is no home");
    assert_eq!(handle.relay_statuses(), vec![extra]);
}

/// 15-link.md › Handle: `test_home` asks the owner and answers its RTT; a gone node fails
/// `transport.closed`.
#[tokio::test]
async fn test_home_reaches_the_port() {
    let cfg = LinkConfig::direct(key(1), "127.0.0.1:0".parse().unwrap()).unwrap();
    let (mut parts, handle) = bind(cfg).await.unwrap();
    let asked = tokio::spawn({
        let handle = handle.clone();
        async move { handle.test_home().await }
    });
    match parts.port.recv().await {
        Some(PortCall {
            call: LinkCall::TestHome,
            reply,
        }) => {
            let rtt = Ok(std::time::Duration::from_millis(31));
            reply.send(LinkReply::Tested(rtt)).unwrap();
        }
        other => panic!("not a test call: {other:?}"),
    }
    assert_eq!(
        asked.await.unwrap(),
        Ok(std::time::Duration::from_millis(31))
    );
    drop(parts);
    let gone = handle.test_home().await;
    assert_eq!(gone, Err(RelayTestError::Closed));
    assert_eq!(gone.unwrap_err().code(), "transport.closed");
}

/// 13-path-control.md, rule 37: `set_direct` asks the owner; `with_direct` reaches the
/// parts; a gone node answers `false`.
#[tokio::test]
async fn set_direct_reaches_the_port() {
    let cfg = LinkConfig::direct(key(1), "127.0.0.1:0".parse().unwrap()).unwrap();
    let (parts, _) = bind(cfg).await.unwrap();
    assert_eq!(parts.direct, Direct::On, "on by default");
    let cfg = LinkConfig::direct(key(1), "127.0.0.1:0".parse().unwrap()).unwrap();
    let (mut parts, handle) = bind(cfg.with_direct(Direct::Off)).await.unwrap();
    assert_eq!(parts.direct, Direct::Off);
    let asked = tokio::spawn({
        let handle = handle.clone();
        async move { handle.set_direct(Direct::On).await }
    });
    match parts.port.recv().await {
        Some(PortCall {
            call: LinkCall::SetDirect(Direct::On),
            reply,
        }) => reply.send(LinkReply::DirectSet).unwrap(),
        other => panic!("not a direct call: {other:?}"),
    }
    assert!(asked.await.unwrap());
    drop(parts);
    assert!(!handle.set_direct(Direct::Off).await, "no node");
}
