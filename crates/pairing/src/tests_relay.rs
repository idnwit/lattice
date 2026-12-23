//! `[relay] addr` rules PAIR-36 to PAIR-42.

use super::*;
use lattice_identity::NodeKey;
use lattice_link_contract::{Chain, PeerAddr};
use std::net::SocketAddr;

fn worker() -> String {
    let chain = Chain::direct("192.0.2.1:9000".parse().expect("socket addr")).to_text();
    format!("[node]\nrole = \"worker\"\nchains = [\"{chain}\"]\n")
}

fn with_relay(addr: &str) -> String {
    format!("{}\n[relay]\naddr = \"{addr}\"\n", worker())
}

#[test]
fn relay_addr_is_optional_and_absent_means_no_relay() {
    let config = Config::parse(&worker()).expect("PAIR-39: no [relay] table");
    assert_eq!(config.relay(), None, "case=absent");
}

#[test]
fn relay_addr_parses_the_udp_host_port_form() {
    let cases = [
        ("udp://192.0.2.7:7000", "192.0.2.7:7000"),
        ("udp://[2001:db8::1]:7000", "[2001:db8::1]:7000"),
    ];
    for (text, want) in cases {
        let config = Config::parse(&with_relay(text)).expect("PAIR-37 form");
        let want: SocketAddr = want.parse().expect("socket addr");
        assert_eq!(config.relay(), Some(want), "case={text}");
    }
}

#[test]
fn malformed_relay_addr_is_config_parse() {
    let cases = [
        "192.0.2.7:7000",
        "tcp://192.0.2.7:7000",
        "udp://192.0.2.7:0",
        "udp://192.0.2.7",
        "udp://",
        "udp://relay.example:7000",
    ];
    for text in cases {
        let error = Config::parse(&with_relay(text)).expect_err("PAIR-38");
        assert_eq!(error.code(), "config.parse", "case={text}");
    }
    let extra = format!("{}port = 1\n", with_relay("udp://192.0.2.7:7000"));
    let error = Config::parse(&extra).expect_err("unknown [relay] key");
    assert_eq!(error.code(), "config.parse", "case=unknown_key");
}

#[test]
fn relay_addr_roundtrips_and_survives_a_pairing_rewrite() {
    let dir = tempfile::tempdir().expect("data dir");
    let text = with_relay("udp://192.0.2.7:7000");
    std::fs::write(dir.path().join(CONFIG_FILE), &text).expect("seed config");
    let mut config = load_config(dir.path()).expect("load");
    let peer = NodeKey::from_seed([9; 32]).node_id();
    let chain = Chain::direct("192.0.2.9:9001".parse().expect("socket addr"));
    let pin = PeerPin::new(peer, None, vec![PeerAddr::new(peer, chain)]).expect("pin");
    upsert_and_save_config(dir.path(), &mut config, pin).expect("PAIR-42 rewrite");
    let reloaded = load_config(dir.path()).expect("reload");
    assert_eq!(reloaded.relay(), config.relay(), "case=kept");
    assert!(reloaded.relay().is_some(), "case=present");
    let rendered = reloaded.to_toml().expect("toml");
    assert!(
        rendered.contains("addr = \"udp://192.0.2.7:7000\""),
        "case=form {rendered}"
    );
}

#[test]
fn relay_addr_never_enters_the_peer_payload() {
    let dir = tempfile::tempdir().expect("data dir");
    let config = Config::parse(&with_relay("udp://192.0.2.7:7000")).expect("config");
    let key = load_or_create_identity(dir.path()).expect("identity");
    let payload = render_config_payload(&config, &key);
    assert!(
        !payload.contains("192.0.2.7:7000"),
        "case=PAIR-40 {payload}"
    );
}

#[test]
fn set_relay_replaces_removes_and_refuses_malformed_text() {
    let mut config = Config::parse(&worker()).expect("config");
    config
        .set_relay(Some("udp://192.0.2.7:7000"))
        .expect("PAIR-57");
    let want: SocketAddr = "192.0.2.7:7000".parse().expect("socket addr");
    assert_eq!(config.relay(), Some(want), "case=set");
    let error = config
        .set_relay(Some("relay.example:7000"))
        .expect_err("PAIR-38");
    assert_eq!(error.code(), "config.parse", "case=malformed");
    assert_eq!(config.relay(), Some(want), "case=unchanged");
    config.set_relay(None).expect("PAIR-58");
    assert_eq!(config.relay(), None, "case=none");
}

#[test]
fn a_deck_ignores_the_relay_table_an_earlier_version_wrote() {
    for addr in ["udp://192.0.2.7:7000", "not a relay"] {
        let text = format!("[node]\nrole = \"deck\"\nchains = []\n\n[relay]\naddr = \"{addr}\"\n");
        let config = Config::parse(&text).expect("PAIR-77: the deck still starts");
        assert_eq!(config.relay(), None, "case={addr}");
    }
}
