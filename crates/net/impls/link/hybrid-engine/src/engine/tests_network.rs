//! Clients and workers over real relay engines.

use super::tests_sim::{RETURN_BOUND, Sim, address};
use lattice_link_contract::PeerState;
use std::time::Duration;

const SOON: Duration = Duration::from_secs(5);

/// One relay, one worker, one client without any relay setting.
fn one_of_each(seed: u64) -> (Sim, usize, usize) {
    let mut sim = Sim::new(seed);
    let relay = sim.relay(address(1, 7_000));
    let worker = sim.worker(1, address(2, 7_001), relay);
    let client = sim.client(2, address(3, 7_002));
    sim.run(Duration::from_secs(1));
    sim.pair(client, worker, relay);
    (sim, client, worker)
}

#[test]
fn a_client_without_a_relay_setting_reaches_a_worker() {
    let (mut sim, client, worker) = one_of_each(1);
    assert!(sim.connects_within(client, worker, SOON), "case=cx_72");
}

#[test]
fn two_workers_on_two_relays_serve_one_client() {
    let mut sim = Sim::new(2);
    let (first, second) = (sim.relay(address(1, 7_000)), sim.relay(address(8, 7_000)));
    let a = sim.worker(1, address(2, 7_001), first);
    let b = sim.worker(3, address(4, 7_001), second);
    let client = sim.client(2, address(3, 7_002));
    sim.run(Duration::from_secs(1));
    sim.pair(client, a, first);
    sim.pair(client, b, second);
    assert!(sim.connects_within(client, a, SOON), "case=first_relay");
    assert!(sim.connects_within(client, b, SOON), "case=second_relay");
}

#[test]
fn two_clients_behind_one_ip_keep_their_own_sessions() {
    let mut sim = Sim::new(3);
    let relay = sim.relay(address(1, 7_000));
    let worker = sim.worker(1, address(2, 7_001), relay);
    let first = sim.client(2, address(9, 4_000));
    let second = sim.client(3, address(9, 4_001));
    sim.run(Duration::from_secs(1));
    sim.pair(first, worker, relay);
    sim.pair(second, worker, relay);
    assert!(sim.connects_within(first, worker, SOON), "case=first");
    assert!(sim.connects_within(second, worker, SOON), "case=second");
    assert!(sim.connected(first, worker), "case=first_still");
}

#[test]
fn a_client_address_change_keeps_the_session() {
    let (mut sim, client, worker) = one_of_each(4);
    assert!(sim.connects_within(client, worker, SOON));
    let before = sim.session_index(worker, client);
    sim.move_node(client, address(5, 9_999));
    assert!(sim.connects_within(client, worker, SOON), "case=cx_78");
    assert_eq!(
        sim.session_index(worker, client),
        before,
        "case=same_session"
    );
}

#[test]
fn a_relay_restart_is_survived() {
    let (mut sim, client, worker) = one_of_each(5);
    assert!(sim.connects_within(client, worker, SOON));
    sim.relay_restart(0);
    sim.run(Duration::from_secs(1));
    assert!(sim.connects_within(client, worker, RETURN_BOUND));
}

#[test]
fn a_worker_address_change_is_survived() {
    let (mut sim, client, worker) = one_of_each(6);
    assert!(sim.connects_within(client, worker, SOON));
    sim.move_node(worker, address(6, 8_888));
    sim.run(Duration::from_secs(1));
    assert!(
        sim.connects_within(client, worker, RETURN_BOUND),
        "case=cx_62"
    );
}

#[test]
fn a_lost_register_repeats_and_the_client_gets_through() {
    let mut sim = Sim::new(7);
    sim.drop_registers = 3;
    let relay = sim.relay(address(1, 7_000));
    let worker = sim.worker(1, address(2, 7_001), relay);
    let client = sim.client(2, address(3, 7_002));
    sim.pair(client, worker, relay);
    assert!(
        sim.connects_within(client, worker, RETURN_BOUND),
        "case=cx_17"
    );
}

#[test]
fn an_init_flood_never_blocks_an_established_session_or_its_rehandshake() {
    let (mut sim, client, worker) = one_of_each(8);
    assert!(sim.connects_within(client, worker, SOON));
    let worker_id = sim.id(worker);
    for step in 0..40_u64 {
        sim.flood_init(worker, 100);
        sim.run(Duration::from_millis(250));
        assert_eq!(
            sim.engine(client).state(worker_id),
            Some(PeerState::Up),
            "case=established step={step}"
        );
    }
    sim.restart_client(client, 2);
    sim.pair(client, worker, 0);
    for _ in 0..40 {
        sim.flood_init(worker, 100);
        sim.run(Duration::from_millis(250));
        if sim.connected(client, worker) {
            return;
        }
    }
    panic!("case=cx_79_rehandshake_blocked");
}
