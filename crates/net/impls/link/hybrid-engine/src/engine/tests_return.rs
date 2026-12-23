//! Return after a long silence (CX-80 to CX-82, I-RL-2): no wake, address
//! change, or restart is ever signalled to an engine.

use super::tests_sim::{RETURN_BOUND, Sim, address};
use proptest::prelude::*;
use std::time::Duration;

const HOURS: Duration = Duration::from_secs(3_600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Party {
    Client,
    Worker,
    Relay,
}

const CLIENT: usize = 1;
const WORKER: usize = 0;

fn paired(seed: u64) -> Sim {
    let mut sim = Sim::new(seed);
    let relay = sim.relay(address(1, 7_000));
    let worker = sim.worker(1, address(2, 7_001), relay);
    let client = sim.client(2, address(3, 7_002));
    assert_eq!((worker, client), (WORKER, CLIENT));
    sim.run(Duration::from_secs(1));
    sim.pair(client, worker, relay);
    assert!(sim.connects_within(client, worker, Duration::from_secs(5)));
    sim
}

fn silence(sim: &mut Sim, party: Party, freeze: bool) {
    match party {
        Party::Client => sim.sleep(CLIENT, freeze),
        Party::Worker => sim.sleep(WORKER, freeze),
        Party::Relay => sim.relay_down(0, freeze),
    }
}

fn resume(sim: &mut Sim, party: Party) {
    match party {
        Party::Client => sim.wake(CLIENT),
        Party::Worker => sim.wake(WORKER),
        Party::Relay => sim.relay_up(0),
    }
}

fn returns(order: [Party; 3], freeze: bool) {
    let mut sim = paired(11);
    for party in order {
        silence(&mut sim, party, freeze);
        sim.run(Duration::from_secs(600));
    }
    sim.run(HOURS);
    for party in order {
        resume(&mut sim, party);
        sim.run(Duration::from_secs(60));
    }
    assert!(
        sim.connects_within(CLIENT, WORKER, RETURN_BOUND),
        "case=order={order:?} freeze={freeze}"
    );
}

#[test]
fn hours_of_silence_in_any_order_end_connected() {
    use Party::{Client, Relay, Worker};
    let orders = [
        [Client, Worker, Relay],
        [Client, Relay, Worker],
        [Worker, Client, Relay],
        [Worker, Relay, Client],
        [Relay, Client, Worker],
        [Relay, Worker, Client],
    ];
    for order in orders {
        for freeze in [false, true] {
            returns(order, freeze);
        }
    }
}

#[test]
fn a_return_takes_at_most_the_bound_for_each_single_silence() {
    for party in [Party::Client, Party::Worker, Party::Relay] {
        for freeze in [false, true] {
            let mut sim = paired(12);
            silence(&mut sim, party, freeze);
            sim.run(HOURS);
            resume(&mut sim, party);
            if party == Party::Relay {
                sim.relay_restart(0);
            }
            assert!(
                sim.connects_within(CLIENT, WORKER, RETURN_BOUND),
                "case={party:?} freeze={freeze}"
            );
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Event {
    Silence(Party, bool),
    Resume(Party),
    Restart,
    Move(Party, u8),
}

fn party() -> impl Strategy<Value = Party> {
    prop_oneof![Just(Party::Client), Just(Party::Worker), Just(Party::Relay)]
}

fn event() -> impl Strategy<Value = Event> {
    prop_oneof![
        (party(), any::<bool>()).prop_map(|(party, freeze)| Event::Silence(party, freeze)),
        party().prop_map(Event::Resume),
        Just(Event::Restart),
        (
            prop_oneof![Just(Party::Client), Just(Party::Worker)],
            0..8u8
        )
            .prop_map(|(party, port)| Event::Move(party, port)),
    ]
}

fn apply(sim: &mut Sim, event: Event) {
    match event {
        Event::Silence(party, freeze) => silence(sim, party, freeze),
        Event::Resume(party) => resume(sim, party),
        Event::Restart => sim.relay_restart(0),
        Event::Move(Party::Client, port) => {
            sim.move_node(CLIENT, address(30, 2_000 + u16::from(port)));
        }
        Event::Move(_, port) => sim.move_node(WORKER, address(20, 1_000 + u16::from(port))),
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// I-RL-2 over random schedules with loss.
    #[test]
    fn any_schedule_ends_connected_within_the_bound(
        events in proptest::collection::vec((event(), 0..90_000u64), 1..12),
        seed in any::<u64>(),
        loss in 0..400u32,
    ) {
        let mut sim = paired(13);
        sim.loss = loss;
        sim.reseed(seed);
        for (event, pause) in &events {
            apply(&mut sim, *event);
            sim.run(Duration::from_millis(*pause));
        }
        sim.loss = 0;
        for party in [Party::Client, Party::Worker, Party::Relay] {
            resume(&mut sim, party);
        }
        prop_assert!(sim.connects_within(CLIENT, WORKER, RETURN_BOUND));
    }
}

/// Both `CONFIRM`s of the responder can be lost; later records confirm.
#[test]
fn a_lost_confirm_never_leaves_payload_gated() {
    let mut sim = paired(13);
    sim.loss = 355;
    sim.reseed(9_745_694_286_263_593_662);
    let schedule = [
        (Event::Move(Party::Worker, 0), 11_250),
        (Event::Restart, 14_250),
        (Event::Restart, 0),
        (Event::Resume(Party::Client), 250),
        (Event::Silence(Party::Worker, false), 1_750),
    ];
    for (event, pause) in schedule {
        apply(&mut sim, event);
        sim.run(Duration::from_millis(pause));
    }
    sim.loss = 0;
    resume(&mut sim, Party::Worker);
    assert!(sim.connects_within(CLIENT, WORKER, RETURN_BOUND));
}
