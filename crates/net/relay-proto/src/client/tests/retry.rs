//! The one retry timer of a registration (01-transport.md, Relay rules 13 and 15;
//! 10-netcore.md, rules 13 and 14).

use super::*;

fn secs(s: f64) -> Duration {
    Duration::from_secs_f64(s)
}

/// The times in `0..until` at which `poll_register` says a `REGISTER` is due, polled at
/// every deadline. Each due `REGISTER` is sent and never answered.
fn register_times(c: &mut RelayClient, from: Duration, until: Duration) -> Vec<Duration> {
    let mut got = Vec::new();
    let mut nonce = 100u8;
    let mut now = from;
    while now < until {
        if c.poll_register(now) {
            got.push(now);
            nonce = nonce.wrapping_add(1);
            sent(c, [nonce; 16]);
        }
        match c.next_deadline() {
            Some(d) if d > now => now = d,
            _ => break,
        }
    }
    got
}

/// A client registered at 0 with token 1.
fn registered() -> RelayClient {
    let mut c = RelayClient::new(Some(id(0)));
    assert!(c.poll_register(Duration::ZERO));
    sent(&mut c, NONCE);
    c.on_datagram(Duration::ZERO, &reg_ok(NONCE, 1));
    c
}

/// Relay rule 13, 10-netcore.md rule 14: unanswered, the waits are 1, 2, 4, 5, 5 s.
#[test]
fn unanswered_registers_wait_1_2_4_5_5_s() {
    let mut c = RelayClient::new(Some(id(0)));
    assert!(c.retrying(), "a new client registers");
    let got = register_times(&mut c, Duration::ZERO, secs(17.5));
    let want = [0.0, 1.0, 3.0, 7.0, 12.0, 17.0].map(secs);
    assert_eq!(got, want);
}

/// 10-netcore.md, rule 13: a suspect registration sends a `REGISTER` at once, keeps its
/// token, and restarts its waits at `REGISTER_FAST`, however far they had grown.
#[test]
fn suspect_registers_at_once_and_restarts_the_backoff() {
    let mut c = registered();
    assert!(!c.retrying());
    c.suspect(secs(10.0));
    assert!(c.retrying());
    assert_eq!(token_of(&c), Some(Token::from_bytes([1; 8])), "token kept");
    let got = register_times(&mut c, secs(10.0), secs(18.0));
    assert_eq!(got, [10.0, 11.0, 13.0, 17.0].map(secs));
    c.suspect(secs(18.5));
    let got = register_times(&mut c, secs(18.5), secs(20.0));
    assert_eq!(got, [18.5, 19.5].map(secs), "a suspect restarts at 1 s");
}

/// A nonce-matched `REG_OK` ends the retries; the next suspect starts at 1 s again.
#[test]
fn a_reg_ok_ends_the_retries() {
    let mut c = registered();
    c.suspect(secs(10.0));
    assert_eq!(
        register_times(&mut c, secs(10.0), secs(14.0)),
        [10.0, 11.0, 13.0].map(secs)
    );
    sent(&mut c, [5; 16]);
    c.on_datagram(secs(14.0), &reg_ok([5; 16], 2));
    assert!(!c.retrying());
    assert_eq!(token_of(&c), Some(Token::from_bytes([2; 8])));
    assert_eq!(register_times(&mut c, secs(14.0), secs(30.0)), []);
}

/// 10-netcore.md, rule 13: a `REG_OK` for either of the last 2 `REGISTER`s counts, so one
/// network change inside a relay RTT never voids the answer. An older one does not.
#[test]
fn a_reg_ok_matching_either_of_the_last_2_nonces_is_accepted() {
    let cases: [(&str, &[u8], u8); 5] = [
        ("the last", &[3], 3),
        ("the one before", &[2], 2),
        ("the one before, then the last", &[2, 3], 3),
        ("the last, then the one before", &[3, 2], 3),
        ("older than 2", &[1], 1),
    ];
    for (name, answers, want) in cases {
        let mut c = RelayClient::new(Some(id(0)));
        for n in 1..=3u8 {
            sent(&mut c, [n; 16]);
        }
        for n in answers {
            c.on_datagram(Duration::ZERO, &reg_ok([*n; 16], *n));
        }
        let got = token_of(&c).map(|t| t == Token::from_bytes([want; 8]));
        let accepted = want != 1;
        assert_eq!(got, accepted.then_some(true), "case={name}");
    }
}

/// Relay rule 16: a `PONG` with a new address makes the registration suspect; more of them
/// while it retries change nothing, so a spoofed `PONG` costs one backoff, never the token.
#[test]
fn a_new_observed_address_is_suspect_once() {
    let mut c = registered();
    let t = secs(30.0);
    assert!(matches!(
        c.on_datagram(t, &pong(4001)),
        Some(ClientEvent::AddrChanged { .. })
    ));
    assert!(c.poll_register(t), "due at once");
    c.on_datagram(t + secs(0.5), &pong(4002));
    assert!(!c.poll_register(t + secs(0.5)), "no restart while retrying");
    assert!(c.poll_register(t + secs(1.0)));
    assert_eq!(token_of(&c), Some(Token::from_bytes([1; 8])));
}

/// Relay rules 26–28: a stopped client stays stopped; suspect sends nothing.
#[test]
fn a_stopped_client_ignores_suspect() {
    let mut c = RelayClient::new(None);
    sent(&mut c, [1; 16]);
    c.on_datagram(Duration::ZERO, &cookie_from(None, [9; 16], [1; 16]));
    assert_eq!(c.stopped(), Some(IdError::Missing));
    c.suspect(secs(1.0));
    assert!(!c.retrying());
    assert_eq!(c.next_deadline(), None);
}

/// Rule 15: a `REG_OK` for the older of the last 2 nonces installs its token, but only the
/// newest ends the retries. If the newest one is lost, a `REGISTER` still goes out.
#[test]
fn an_older_reg_ok_keeps_the_retries_until_the_newest() {
    let mut c = registered();
    c.suspect(secs(10.0));
    assert!(c.poll_register(secs(10.0)));
    sent(&mut c, [5; 16]);
    c.suspect(secs(10.1));
    assert!(c.poll_register(secs(10.1)));
    sent(&mut c, [6; 16]);
    c.on_datagram(secs(10.2), &reg_ok([5; 16], 2));
    assert_eq!(token_of(&c), Some(Token::from_bytes([2; 8])), "its token");
    assert!(c.retrying(), "the newest is still open");
    let got = register_times(&mut c, secs(10.2), secs(15.2));
    assert_eq!(got.first(), Some(&secs(11.1)), "the newest was lost: retry");
    assert_eq!(got, [11.1, 13.1].map(secs));
    c.on_datagram(secs(16.0), &reg_ok([102; 16], 3));
    assert!(!c.retrying(), "the newest REG_OK ends it");
}
