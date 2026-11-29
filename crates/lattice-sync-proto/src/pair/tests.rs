use super::*;
use crate::contact::PublicAddr;
use crate::host::HostPort;
use crate::{Decoded, FrameDecoder, FrameError, Message, encode};
use lattice_key::{NodeKey, SecretKeyBytes};
use proptest::prelude::*;

fn id(seed: u8) -> NodeId {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id()
}

fn deck() -> NodeId {
    id(5)
}

fn direct(addr: &str) -> Contact {
    Contact::Direct(addr.parse().unwrap())
}

fn relay(at: &str) -> Contact {
    Contact::Relay(PublicAddr::new(at.parse().unwrap(), id(6)))
}

fn invite(addr: &str) -> Invite {
    Invite::new(deck(), direct(addr), PairSecret::new([7; 32]))
}

/// Canonical hosts: DNS names, IPv4 and IPv6 literals.
fn arb_host() -> impl Strategy<Value = String> {
    prop_oneof![
        "[a-z][a-z0-9-]{0,20}[a-z0-9](\\.[a-z][a-z0-9]{0,10}){0,3}",
        any::<[u8; 4]>().prop_map(|b| std::net::Ipv4Addr::from(b).to_string()),
        any::<[u16; 8]>().prop_map(|w| std::net::Ipv6Addr::from(w).to_string()),
    ]
}

fn arb_contact() -> impl Strategy<Value = Contact> {
    let relay = (arb_host(), 1u16.., any::<u8>()).prop_map(|(host, port, seed)| {
        let at = HostPort::new(host.parse().unwrap(), port).unwrap();
        Contact::Relay(PublicAddr::new(at, id(seed)))
    });
    // The wire form carries ip and port; an IPv6 scope id or flow label is not part of it.
    let direct = (any::<std::net::IpAddr>(), any::<u16>())
        .prop_map(|(ip, port)| Contact::Direct(std::net::SocketAddr::new(ip, port)));
    prop_oneof![relay, direct]
}

proptest! {
    /// specs/01-pairing.md, Invariant 1.
    #[test]
    fn invite_code_roundtrips(contact in arb_contact(), seed in any::<u8>(), secret in any::<[u8; 32]>()) {
        let inv = Invite::new(id(seed), contact, PairSecret::new(secret));
        let code = inv.encode();
        prop_assert!(code.starts_with(INVITE_PREFIX));
        prop_assert!(code.len() <= INVITE_CODE_MAX);
        prop_assert_eq!(Invite::decode(&code), Ok(inv.clone()));
        prop_assert_eq!(Invite::decode(&format!(" {}\n", code.to_uppercase())), Ok(inv));
    }

    /// No panic on any code text.
    #[test]
    fn invite_decode_never_panics(text in ".{0,1100}") {
        drop(Invite::decode(&text));
        drop(Invite::decode(&format!("{INVITE_PREFIX}{text}")));
    }

    /// specs/01-pairing.md, Invariant 4: any bytes on a pairing stream.
    #[test]
    fn pair_request_decode_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..6000)) {
        let mut dec = FrameDecoder::with_max(PAIR_FRAME_MAX);
        dec.push(&bytes);
        while let Ok(Some(_)) = dec.next() {}
    }
}

#[test]
fn a_pair_request_roundtrips_through_a_pairing_frame() {
    for contact in [direct("10.0.0.2:7441"), relay("relay.example.com:7400")] {
        let msg = Message::PairRequest {
            secret: PairSecret::new([1; 32]),
            name: "build-01".to_owned(),
            contact,
        };
        let mut wire = Vec::new();
        encode(&msg, &mut wire).unwrap();
        let mut dec = FrameDecoder::with_max(PAIR_FRAME_MAX);
        dec.push(&wire);
        assert_eq!(dec.next(), Ok(Some(Decoded::Message(msg))));
    }
}

/// specs/01-pairing.md, Invariant 4: the length prefix alone refuses a long body.
#[test]
fn a_pairing_frame_over_4_kib_is_refused_unread() {
    let len = u32::try_from(PAIR_FRAME_MAX + 1).unwrap();
    let mut dec = FrameDecoder::with_max(PAIR_FRAME_MAX);
    dec.push(&len.to_be_bytes());
    assert_eq!(dec.next(), Err(FrameError::TooLong));
    let mut at_max = FrameDecoder::with_max(PAIR_FRAME_MAX);
    at_max.push(&u32::try_from(PAIR_FRAME_MAX).unwrap().to_be_bytes());
    assert_eq!(at_max.next(), Ok(None), "a body at the limit is read");
}

/// specs/01-pairing.md, Invite code: the removed messages' tags decode as unsupported.
#[test]
fn retired_pairing_tags_are_unsupported_and_never_sent() {
    for retired in [Message::RetiredPairDenied, Message::RetiredPairDone] {
        assert_eq!(
            encode(&retired, &mut Vec::new()),
            Err(FrameError::Malformed)
        );
        let body = postcard::to_allocvec(&retired).unwrap();
        let mut wire = u32::try_from(body.len()).unwrap().to_be_bytes().to_vec();
        wire.extend_from_slice(&body);
        let mut dec = FrameDecoder::new();
        dec.push(&wire);
        assert_eq!(dec.next(), Ok(Some(Decoded::Unsupported)));
    }
}

/// specs/01-pairing.md, Invariant 8: a 253-byte host still fits the 1024-byte code limit.
#[test]
fn an_invite_with_a_max_length_contact_fits_the_code_limit() {
    let host = format!(
        "{}.{}.{}.{}",
        "a".repeat(63),
        "b".repeat(63),
        "c".repeat(63),
        "d".repeat(61)
    );
    assert_eq!(host.len(), 253);
    let at = format!("{host}:65535");
    let inv = Invite::new(deck(), relay(&at), PairSecret::new([0xff; 32]));
    let code = inv.encode();
    assert!(code.len() <= INVITE_CODE_MAX, "len={}", code.len());
    assert_eq!(Invite::decode(&code), Ok(inv));
}

#[test]
fn invite_code_rejects_trailing_bytes() {
    let inv = invite("10.0.0.2:9");
    let mut bytes = postcard::to_allocvec(&inv).unwrap();
    bytes.push(0);
    let mut code = INVITE_PREFIX.to_owned();
    base32_encode(&bytes, &mut code);
    assert_eq!(Invite::decode(&code), Err(InviteError::Malformed));
}

/// specs/01-pairing.md, Invariant 1: a non-canonical relay host fails the whole code.
#[test]
fn an_invite_with_a_non_canonical_host_is_invalid() {
    #[derive(serde::Serialize)]
    enum Wire {
        Relay {
            host: String,
            port: u16,
            relay_id: NodeId,
        },
    }
    #[derive(serde::Serialize)]
    struct Raw(NodeId, Wire, PairSecret);
    let raw = Raw(
        deck(),
        Wire::Relay {
            host: "Relay.Example.com".to_owned(),
            port: 7400,
            relay_id: id(6),
        },
        PairSecret::new([7; 32]),
    );
    let mut code = INVITE_PREFIX.to_owned();
    base32_encode(&postcard::to_allocvec(&raw).unwrap(), &mut code);
    assert_eq!(
        Invite::decode(&code).map_err(|e| e.code()),
        Err("pair.invalid_code")
    );
}

#[test]
fn bad_invite_codes_are_refused() {
    let good = invite("10.0.0.2:9").encode();
    let body = &good[INVITE_PREFIX.len()..];
    let cases = [
        ("empty", String::new(), InviteError::Prefix),
        (
            "other version",
            format!("lattice2:{body}"),
            InviteError::Prefix,
        ),
        (
            "not base32",
            format!("{INVITE_PREFIX}{body}!"),
            InviteError::Malformed,
        ),
        (
            "truncated",
            good[..good.len() - 8].to_owned(),
            InviteError::Malformed,
        ),
        (
            "too long",
            format!("{INVITE_PREFIX}{}", "a".repeat(INVITE_CODE_MAX)),
            InviteError::Malformed,
        ),
    ];
    for (name, code, want) in cases {
        assert_eq!(Invite::decode(&code), Err(want), "case={name}");
    }
}

#[test]
fn base32_matches_rfc4648_vectors() {
    // RFC 4648 section 10, lower case, padding removed.
    let cases: [(&[u8], &str); 6] = [
        (b"f", "my"),
        (b"fo", "mzxq"),
        (b"foo", "mzxw6"),
        (b"foob", "mzxw6yq"),
        (b"fooba", "mzxw6ytb"),
        (b"foobar", "mzxw6ytboi"),
    ];
    for (bytes, text) in cases {
        let mut out = String::new();
        base32_encode(bytes, &mut out);
        assert_eq!(out, text, "case={text}");
        assert_eq!(base32_decode(text).as_deref(), Some(bytes), "case={text}");
    }
}

#[test]
fn secrets_compare_by_value_and_never_print() {
    let a = PairSecret::new([1; 32]);
    let mut other = [1; 32];
    other[31] = 2;
    assert!(a.matches(&PairSecret::new([1; 32])));
    assert!(!a.matches(&PairSecret::new(other)));
    let shown = format!("{a:?} {:?}", invite("10.0.0.2:9"));
    assert!(!shown.contains("[1, 1"), "shown={shown}");
    assert!(shown.contains("redacted"), "shown={shown}");
}

#[test]
fn error_codes_are_stable_and_namespaced() {
    assert_eq!(InviteError::Prefix.code(), "pair.invalid_code");
    assert_eq!(InviteError::Malformed.code(), "pair.invalid_code");
}

#[test]
fn base32_decoding_is_canonical_only() {
    // `f` is `my`: the last 2 bits of `y` are spare and must be zero.
    let cases = [
        ("one byte", "my", Some(&b"f"[..])),
        ("non-zero spare bits", "mz", None),
        ("length 1 mod 8", "m", None),
        ("length 3 mod 8", "mzx", None),
        ("length 6 mod 8", "mzxw6y", None),
        ("padding", "my======", None),
    ];
    for (name, text, want) in cases {
        assert_eq!(base32_decode(text).as_deref(), want, "case={name}");
    }
}

#[test]
fn an_invite_code_with_stray_bits_is_malformed() {
    // The first of these whose code ends with spare bits (not every payload length does).
    let inv = ["10.0.0.2:9", "10.0.0.2:300", "10.0.0.2:20000"]
        .into_iter()
        .map(invite)
        .find(|i| !((i.encode().len() - INVITE_PREFIX.len()) * 5).is_multiple_of(8))
        .expect("one payload length leaves spare bits");
    let good = inv.encode();
    // Set the lowest spare bit of the last symbol: same bytes, another spelling.
    let last = good.as_bytes()[good.len() - 1];
    let v = BASE32.iter().position(|&s| s == last).unwrap();
    let mut stray = good[..good.len() - 1].to_owned();
    stray.push(char::from(BASE32[v | 1]));
    assert_ne!(stray, good);
    assert_eq!(Invite::decode(&stray), Err(InviteError::Malformed));
    assert_eq!(Invite::decode(&good), Ok(inv));
}

#[test]
fn peer_names_drop_controls_and_format_chars_and_are_capped() {
    let long = "x".repeat(NAME_MAX_CHARS + 10);
    let capped = "x".repeat(NAME_MAX_CHARS);
    let cases = [
        ("plain", "build-01", "build-01"),
        ("newline", "evil\nname", "evil name"),
        ("bidi override", "gpu\u{202e}10-ddab", "gpu10-ddab"),
        ("zero width and bom", "\u{feff}a\u{200b}b\u{2066}", "ab"),
        ("soft hyphen", "a\u{ad}b", "ab"),
        ("tag characters", "x\u{e0041}y", "xy"),
        ("trimmed", "  deck \r", "deck"),
        ("capped", long.as_str(), capped.as_str()),
        ("multibyte kept", "máy-chủ", "máy-chủ"),
    ];
    for (name, input, want) in cases {
        assert_eq!(one_line_name(input), want, "case={name}");
    }
}
