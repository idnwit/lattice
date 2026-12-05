use super::*;
use lattice_key::{NodeKey, SecretKeyBytes};
use proptest::prelude::*;

fn id(seed: u8) -> NodeId {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id()
}

fn contact(at: &str) -> Contact {
    Contact::new(id(3), at.parse().unwrap())
}

/// Canonical hosts: DNS names, IPv4 and IPv6 literals.
pub(crate) fn arb_host() -> impl Strategy<Value = String> {
    prop_oneof![
        "[a-z][a-z0-9-]{0,20}[a-z0-9](\\.[a-z][a-z0-9]{0,10}){0,3}",
        any::<[u8; 4]>().prop_map(|b| std::net::Ipv4Addr::from(b).to_string()),
        any::<[u16; 8]>().prop_map(|w| std::net::Ipv6Addr::from(w).to_string()),
    ]
}

/// Any valid contact.
pub(crate) fn arb_contact() -> impl Strategy<Value = Contact> {
    (arb_host(), 1u16.., any::<u8>()).prop_map(|(host, port, seed)| {
        let at = HostPort::new(host.parse().unwrap(), port).unwrap();
        Contact::new(id(seed), at)
    })
}

proptest! {
    /// specs/core/01-connectivity.md, Invariant 1: the text form round-trips.
    #[test]
    fn contact_text_roundtrips(c in arb_contact()) {
        let text = c.to_string();
        prop_assert!(text.starts_with("udp://"));
        prop_assert_eq!(text.parse::<Contact>(), Ok(c));
    }
}

#[test]
fn the_text_form_names_the_node_and_brackets_ipv6() {
    let hex = id(3).to_string();
    let cases = [
        (
            "relay.example.com:7400",
            format!("udp://{hex}@relay.example.com:7400"),
        ),
        ("10.0.0.2:7441", format!("udp://{hex}@10.0.0.2:7441")),
        (
            "[2001:db8::1]:7400",
            format!("udp://{hex}@[2001:db8::1]:7400"),
        ),
    ];
    for (at, want) in cases {
        assert_eq!(contact(at).to_string(), want, "case={at}");
    }
}

#[test]
fn contact_text_rejects_non_canonical_forms() {
    let hex = id(3).to_string();
    for case in [
        format!("udp://{hex}@Relay.example.com:7400"),
        format!("udp://{hex}@relay.example.com:0"),
        format!("udp://{}@relay.example.com:7400", hex.to_uppercase()),
        format!("udp://{hex}relay.example.com:7400"),
        format!("tcp://{hex}@relay.example.com:7400"),
        "udp://relay.example.com:7400".to_owned(),
        "udp://xyz@relay.example.com:7400".to_owned(),
        "relay.example.com:7400".to_owned(),
        "10.0.0.2:7441".to_owned(),
    ] {
        assert_eq!(case.parse::<Contact>(), Err(ContactError), "case={case}");
    }
}

#[test]
fn the_ui_form_shows_host_port_and_the_short_node_id() {
    let hex = id(3).to_string();
    let want = format!(
        "relay.example.com:7400 · {}…{}",
        &hex[..4],
        &hex[hex.len() - 4..]
    );
    assert_eq!(contact("relay.example.com:7400").ui(), want);
}

#[test]
fn contact_wire_refuses_a_non_canonical_host() {
    for (host, port) in [("Relay.example.com", 7400), ("127.1", 7400), ("a.com", 0)] {
        let wire = ContactWire {
            scheme: Scheme::Udp,
            node: id(3),
            host: host.to_owned(),
            port,
        };
        let bytes = postcard::to_allocvec(&wire).unwrap();
        assert!(
            postcard::from_bytes::<Contact>(&bytes).is_err(),
            "case={host}:{port}"
        );
    }
}

#[test]
fn an_unknown_scheme_tag_does_not_decode() {
    let mut bytes = postcard::to_allocvec(&contact("10.0.0.2:7441")).unwrap();
    assert_eq!(bytes[0], 0, "udp is tag 0");
    bytes[0] = 1;
    assert!(postcard::from_bytes::<Contact>(&bytes).is_err());
}
