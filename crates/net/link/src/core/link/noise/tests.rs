#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

use super::*;
use crate::core::link::entropy::Entropy;
use crate::harness::key;
use lattice_relay_proto::LinkMsg;

fn draw(seed: u8) -> Draw {
    Draw::new(Entropy::Seeded([seed; 32]))
}

/// Rules 7, 9, 19, 20: an `INIT` and its `RESP` give both sides the same keys, and each
/// `mac1` verifies only under its receiver's key.
#[test]
fn init_and_resp_split_the_same_keys() {
    let (a, b) = (key(1), key(2));
    let b_pub = b.node_id().x25519_public().unwrap();
    let a_pub = a.node_id().x25519_public().unwrap();
    let hello = Hello {
        node: a.node_id(),
        boot: 7,
        counter: 1,
    };
    let sender = SessionIndex::from_bytes([1, 2, 3, 4]);
    let (hs, parts) = start_init(
        draw(1),
        a.x25519_secret().as_bytes(),
        &b_pub,
        &hello,
        sender,
    )
    .unwrap();
    let init = finish_init(&parts, [0; 8], &b_pub, None);
    let msg = LinkMsg::Init(init.clone());
    assert!(mac1_ok(&msg, &mac1_key(&b_pub), init.mac1()));
    assert!(
        !mac1_ok(&msg, &mac1_key(&a_pub), init.mac1()),
        "case=other key"
    );
    let (rhs, remote, got) = read_init(draw(2), b.x25519_secret().as_bytes(), &init).unwrap();
    assert_eq!((remote, got), (a_pub, hello));
    let receiver = SessionIndex::from_bytes([5, 6, 7, 8]);
    let (rkeys, resp) = write_resp(rhs, receiver, sender, &remote).unwrap();
    assert!(mac1_ok(
        &LinkMsg::Resp(resp.clone()),
        &mac1_key(&a_pub),
        resp.mac1()
    ));
    let ikeys = read_resp(hs, &resp).unwrap();
    let mut sealed = [0; 64];
    let n = ikeys.write_message(0, b"hi", &mut sealed).unwrap();
    let mut plain = [0; 64];
    let m = rkeys.read_message(0, &sealed[..n], &mut plain).unwrap();
    assert_eq!(&plain[..m], b"hi");
}

/// Rule 9: `mac2` verifies only under the cookie it was made with.
#[test]
fn mac2_needs_the_cookie() {
    let (a, b) = (key(1), key(2));
    let b_pub = b.node_id().x25519_public().unwrap();
    let hello = Hello {
        node: a.node_id(),
        boot: 1,
        counter: 1,
    };
    let sender = SessionIndex::from_bytes([1; 4]);
    let (_, parts) = start_init(
        draw(3),
        a.x25519_secret().as_bytes(),
        &b_pub,
        &hello,
        sender,
    )
    .unwrap();
    let init = finish_init(&parts, [0; 8], &b_pub, Some(&[5; 16]));
    let msg = LinkMsg::Init(init.clone());
    assert!(mac2_ok(&msg, &[5; 16], init.mac2()));
    assert!(!mac2_ok(&msg, &[6; 16], init.mac2()));
    assert!(
        mac1_ok(&msg, &mac1_key(&b_pub), init.mac1()),
        "case=mac1 unchanged"
    );
}
