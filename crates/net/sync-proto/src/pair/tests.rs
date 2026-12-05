use super::*;
use crate::contact::tests::arb_contact;
use crate::{Decoded, FrameDecoder, FrameError, Message, encode};
use lattice_key::{NodeKey, SecretKeyBytes};
use proptest::prelude::*;

fn id(seed: u8) -> NodeId {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id()
}

fn deck() -> NodeId {
    id(5)
}

fn contact(at: &str) -> Contact {
    Contact::new(deck(), at.parse().unwrap())
}

fn info(at: &str) -> ConnectInfo {
    ConnectInfo::new(contact(at), PairId::new([3; 16]), PairKey::new([7; 32]))
}

proptest! {
    /// specs/core/01-connectivity.md, Invariant 1.
    #[test]
    fn connect_info_roundtrips(
        contact in arb_contact(),
        id in any::<[u8; 16]>(),
        key in any::<[u8; 32]>(),
    ) {
        let info = ConnectInfo::new(contact.clone(), PairId::new(id), PairKey::new(key));
        prop_assert_eq!(info.worker(), contact.node());
        let code = info.encode();
        prop_assert!(code.len() <= CONNECT_INFO_MAX);
        prop_assert_eq!(ConnectInfo::decode(&code), Ok(info.clone()));
        prop_assert_eq!(ConnectInfo::decode(&format!(" {}\n", code.to_uppercase())), Ok(info));
    }

    /// No panic on any text.
    #[test]
    fn connect_info_decode_never_panics(text in ".{0,1100}") {
        drop(ConnectInfo::decode(&text));
    }

    /// specs/core/01-connectivity.md, Invariant 4: any bytes on a pairing stream.
    #[test]
    fn pair_request_decode_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..6000)) {
        let mut dec = FrameDecoder::with_max(PAIR_FRAME_MAX);
        dec.push(&bytes);
        while let Ok(Some(_)) = dec.next() {}
    }
}

#[test]
fn a_pair_request_roundtrips_through_a_pairing_frame() {
    for contact in [contact("10.0.0.2:7441"), contact("relay.example.com:7400")] {
        let msg = Message::PairRequest {
            pair_id: PairId::new([2; 16]),
            deck_id: contact.node(),
            name: "build-01".to_owned(),
            mac: PairMac::new([9; 32]),
        };
        let mut wire = Vec::new();
        encode(&msg, &mut wire).unwrap();
        let mut dec = FrameDecoder::with_max(PAIR_FRAME_MAX);
        dec.push(&wire);
        assert_eq!(dec.next(), Ok(Some(Decoded::Message(msg))));
    }
}

/// specs/core/01-connectivity.md, Invariant 4: the length prefix alone refuses a long body.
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

/// specs/core/01-connectivity.md, Connect info: the removed messages' tags decode as unsupported.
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

/// specs/core/01-connectivity.md, Invariant 8: a 253-byte host still fits the 1024-byte code limit.
#[test]
fn connect_info_with_a_max_length_contact_fits_the_limit() {
    let host = format!(
        "{}.{}.{}.{}",
        "a".repeat(63),
        "b".repeat(63),
        "c".repeat(63),
        "d".repeat(61)
    );
    assert_eq!(host.len(), 253);
    let at = format!("{host}:65535");
    let inv = ConnectInfo::new(
        contact(&at),
        PairId::new([0xff; 16]),
        PairKey::new([0xff; 32]),
    );
    let code = inv.encode();
    assert!(code.len() <= CONNECT_INFO_MAX, "len={}", code.len());
    assert_eq!(ConnectInfo::decode(&code), Ok(inv));
}

#[test]
fn connect_info_rejects_trailing_bytes() {
    let inv = info("10.0.0.2:9");
    let mut bytes = postcard::to_allocvec(&inv).unwrap();
    bytes.push(0);
    let mut code = String::new();
    base32_encode(&bytes, &mut code);
    assert_eq!(ConnectInfo::decode(&code), Err(ConnectInfoError));
}

/// specs/core/01-connectivity.md, Invariant 1: a non-canonical relay host fails the whole code.
#[test]
fn connect_info_with_a_non_canonical_host_is_invalid() {
    #[derive(serde::Serialize)]
    enum Scheme {
        Udp,
    }
    #[derive(serde::Serialize)]
    struct Wire(Scheme, NodeId, String, u16);
    #[derive(serde::Serialize)]
    struct Raw(Wire, PairId, PairKey);
    let raw = Raw(
        Wire(Scheme::Udp, deck(), "Relay.Example.com".to_owned(), 7400),
        PairId::new([3; 16]),
        PairKey::new([7; 32]),
    );
    let mut code = String::new();
    base32_encode(&postcard::to_allocvec(&raw).unwrap(), &mut code);
    assert_eq!(
        ConnectInfo::decode(&code).map_err(|e| e.code()),
        Err("pair.invalid_code")
    );
}

#[test]
fn bad_connect_info_is_refused() {
    let good = info("10.0.0.2:9").encode();
    let cases = [
        ("empty", String::new()),
        ("not base32", format!("{good}!")),
        ("old prefix", format!("lattice1:{good}")),
        ("truncated", good[..good.len() - 8].to_owned()),
        ("too long", "a".repeat(CONNECT_INFO_MAX + 1)),
    ];
    for (name, code) in cases {
        assert_eq!(
            ConnectInfo::decode(&code),
            Err(ConnectInfoError),
            "case={name}"
        );
    }
}

/// specs/core/01-connectivity.md, Connect info: no prefix and no version.
#[test]
fn connect_info_has_no_prefix() {
    let code = info("10.0.0.2:9").encode();
    assert!(!code.contains(':'), "code={code}");
    assert!(
        code.bytes()
            .all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b))
    );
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

/// specs/core/01-connectivity.md, Invariant 16.
#[test]
fn the_pair_key_is_redacted_in_debug() {
    let key = PairKey::new([1; 32]);
    let shown = format!("{key:?} {:?}", info("10.0.0.2:9"));
    assert!(!shown.contains("[1, 1"), "shown={shown}");
    assert!(shown.contains("redacted"), "shown={shown}");
}

#[test]
fn a_pair_key_compares_by_value() {
    let mut other = [1; 32];
    other[31] = 2;
    let a = PairKey::new([1; 32]);
    assert!(a.matches(&PairKey::new([1; 32])));
    assert!(!a.matches(&PairKey::new(other)));
}

#[test]
fn a_pair_id_prints_as_a_uuid() {
    let id = PairId::new([0xab; 16]);
    assert_eq!(id.to_string(), "abababab-abab-abab-abab-abababababab");
}

#[test]
fn error_codes_are_stable_and_namespaced() {
    assert_eq!(ConnectInfoError.code(), "pair.invalid_code");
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
fn connect_info_with_stray_bits_is_malformed() {
    // The first of these whose code ends with spare bits (not every payload length does).
    let inv = ["10.0.0.2:9", "10.0.0.2:300", "10.0.0.2:20000"]
        .into_iter()
        .map(info)
        .find(|i| !(i.encode().len() * 5).is_multiple_of(8))
        .expect("one payload length leaves spare bits");
    let good = inv.encode();
    // Set the lowest spare bit of the last symbol: same bytes, another spelling.
    let last = good.as_bytes()[good.len() - 1];
    let bumped = char::from(BASE32[BASE32.iter().position(|&c| c == last).unwrap() | 1]);
    let bad = format!("{}{bumped}", &good[..good.len() - 1]);
    assert_eq!(ConnectInfo::decode(&bad), Err(ConnectInfoError));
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

/// Seeds of the fuzz target `pair_request_decode` (`fuzz/seeds/pair_request_decode/`): real
/// encoded `PairRequest` frames. `LATTICE_WRITE_FUZZ_SEEDS=1` rewrites them.
#[test]
fn the_pair_request_fuzz_seeds_decode_to_pair_requests() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fuzz/seeds/pair_request_decode");
    let seeds = [("direct", "build-01"), ("relay", "ci-runner")];
    for (file, name) in seeds {
        let msg = Message::PairRequest {
            pair_id: PairId::new([2; 16]),
            deck_id: deck(),
            name: name.to_owned(),
            mac: PairMac::new([9; 32]),
        };
        let mut wire = Vec::new();
        encode(&msg, &mut wire).unwrap();
        let path = dir.join(file);
        if std::env::var_os("LATTICE_WRITE_FUZZ_SEEDS").is_some() {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(&path, &wire).unwrap();
        }
        assert_eq!(std::fs::read(&path).unwrap(), wire, "{}", path.display());
        let mut dec = FrameDecoder::with_max(PAIR_FRAME_MAX);
        dec.push(&wire);
        assert_eq!(dec.next(), Ok(Some(Decoded::Message(msg))));
    }
}
