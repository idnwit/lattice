//! The `secret` of the payload: parsed, rendered last, and never saved or
//! shown.

use super::*;
use lattice_link_contract::{Chain, PairingSecret};

const HEX: &str = "000102030405060708090a0b0c0d0e0f";

#[test]
fn the_secret_is_rendered_last_and_never_saved_or_shown() {
    let dir = tempfile::tempdir().expect("dir");
    let worker = load_or_create_identity(dir.path()).expect("identity");
    let chain = Chain::parse("/ip4/127.0.0.1/udp/9001").expect("chain");
    let config = Config::new(Role::Worker, vec![chain], Some("w".into())).expect("config");
    let secret = PairingSecret::from_hex(HEX).expect("secret");
    let text = render_invite_payload(&config, &worker, &secret);
    let tail = format!("\"secret\":\"{HEX}\"}}\n");
    assert!(text.ends_with(&tail), "case=order {text}");

    let deck_dir = tempfile::tempdir().expect("dir");
    let deck = load_or_create_identity(deck_dir.path()).expect("identity");
    let pin = parse_payload(&text, deck.node_id(), Role::Deck).expect("payload");
    assert_eq!(pin.secret(), Some(secret), "case=parsed");
    assert!(
        !format!("{pin:?}").contains("secret: Some(PairingSecret(0"),
        "case=debug"
    );
    assert!(format!("{pin:?}").contains("redacted"), "case=redacted");

    let mut saved = Config::new(Role::Deck, Vec::new(), None).expect("config");
    // Twice: the insert and the replace.
    for case in ["insert", "replace"] {
        upsert_and_save_config(deck_dir.path(), &mut saved, pin.clone()).expect("save");
        let stored = saved.peers().first().expect("peer");
        assert_eq!(stored.secret(), None, "case={case}_memory");
        let file = std::fs::read_to_string(deck_dir.path().join(CONFIG_FILE)).expect("file");
        assert!(
            !file.contains(HEX) && !file.contains("secret"),
            "case={case}_file"
        );
    }
}

#[test]
fn a_secret_that_is_not_32_lowercase_hex_is_pair_json() {
    let dir = tempfile::tempdir().expect("dir");
    let worker = load_or_create_identity(dir.path()).expect("identity");
    let id = worker.node_id().to_hex();
    let local = lattice_link_contract::NodeId::from_bytes([1; 32]);
    let upper = HEX.to_uppercase();
    for secret in [
        "null",
        "7",
        "\"\"",
        "\"0001\"",
        &format!("\"{upper}\""),
        &format!("\"{HEX}00\""),
    ] {
        let text =
            format!("{{\"version\":1,\"peer_id\":\"{id}\",\"addresses\":[],\"secret\":{secret}}}");
        let error = parse_payload(&text, local, Role::Worker).expect_err("rejected");
        assert_eq!(error.code(), "pair.json", "case={secret}");
    }
}
