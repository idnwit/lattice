//! The relay RTT and the last answer (01-transport.md, Relay rule 30;
//! specs/02-connectivity.md, rules 25, 26, 28).

use super::*;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A client registered at 0 with token 1.
fn registered() -> RelayClient {
    let mut c = RelayClient::new(Some(id(0)));
    sent(&mut c, NONCE);
    assert!(c.on_datagram(Duration::ZERO, &reg_ok(NONCE, 1)).is_some());
    c
}

/// Rule 30: a `KEEPALIVE` and the next `PONG` give a sample; that `PONG` is the last
/// answer.
#[test]
fn a_keepalive_pong_gives_the_relay_rtt() {
    let mut c = registered();
    assert_eq!(c.rtt(), None, "no keepalive yet");
    assert!(c.poll_keepalive(KEEPALIVE_INTERVAL, &mut Vec::new()));
    c.on_datagram(KEEPALIVE_INTERVAL + ms(40), &pong(4000));
    assert_eq!(c.rtt(), Some(ms(40)));
    assert_eq!(c.last_ack(), Some(KEEPALIVE_INTERVAL + ms(40)));
}

/// Rule 30: a `PONG` later than `RTT_SAMPLE_MAX` gives no sample, but it is an answer.
#[test]
fn a_late_pong_gives_no_rtt_sample() {
    let mut c = registered();
    assert!(c.poll_keepalive(KEEPALIVE_INTERVAL, &mut Vec::new()));
    let late = KEEPALIVE_INTERVAL + RTT_SAMPLE_MAX + ms(1);
    c.on_datagram(late, &pong(4000));
    assert_eq!(c.rtt(), None);
    assert_eq!(c.last_ack(), Some(late));
}

/// Rule 30: only the first `PONG` after a `KEEPALIVE` samples; the latest sample stays.
#[test]
fn a_second_pong_keeps_the_sample() {
    let mut c = registered();
    assert!(c.poll_keepalive(KEEPALIVE_INTERVAL, &mut Vec::new()));
    c.on_datagram(KEEPALIVE_INTERVAL + ms(40), &pong(4000));
    c.on_datagram(KEEPALIVE_INTERVAL + ms(900), &pong(4000));
    assert_eq!(c.rtt(), Some(ms(40)));
    assert_eq!(c.last_ack(), Some(KEEPALIVE_INTERVAL + ms(900)));
}

/// Rule 30: an accepted `REG_OK` is an answer; an unmatched one is not.
#[test]
fn an_accepted_reg_ok_is_the_last_answer() {
    let mut c = RelayClient::new(Some(id(0)));
    assert_eq!(c.last_ack(), None);
    sent(&mut c, NONCE);
    c.on_datagram(ms(10), &reg_ok([9; 16], 1));
    assert_eq!(c.last_ack(), None, "not our REGISTER");
    c.on_datagram(ms(30), &reg_ok(NONCE, 1));
    assert_eq!(c.last_ack(), Some(ms(30)));
}

/// specs/02-connectivity.md, rule 28: a `KEEPALIVE` on demand goes at once, samples as
/// any other, and leaves the 25 s schedule. Unregistered, none goes.
#[test]
fn keepalive_now_sends_at_once_and_keeps_the_schedule() {
    let mut idle = RelayClient::new(Some(id(0)));
    assert!(!idle.keepalive_now(ms(5), &mut Vec::new()));
    let mut c = registered();
    let mut out = Vec::new();
    assert!(c.keepalive_now(Duration::from_secs(3), &mut out));
    assert!(matches!(
        crate::decode(&out),
        Ok(RelayMsg::Keepalive { .. })
    ));
    assert_eq!(c.next_deadline(), Some(KEEPALIVE_INTERVAL), "schedule kept");
    c.on_datagram(Duration::from_secs(3) + ms(20), &pong(4000));
    assert_eq!(c.rtt(), Some(ms(20)));
}
