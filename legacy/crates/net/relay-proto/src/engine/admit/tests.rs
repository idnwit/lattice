//! `admit` unit tests: cookies and the rate limit (rules 18–20).

use super::*;
use std::net::Ipv6Addr;

fn addr(last: u8, port: u16) -> SocketAddr {
    SocketAddr::from(([192, 0, 2, last], port))
}

#[test]
fn a_cookie_is_bound_to_its_address_and_two_buckets() {
    let c = Cookies::new([7; 32]);
    let t = 1_000_020; // bucket 33_334 starts at 1_000_020
    let cookie = c.issue(addr(1, 1), t);
    assert!(c.valid(addr(1, 1), t, cookie));
    assert!(c.valid(addr(1, 1), t + 59, cookie), "next bucket");
    assert!(!c.valid(addr(1, 1), t + 60, cookie), "two buckets on");
    assert!(!c.valid(addr(1, 2), t, cookie), "other port");
    assert!(!c.valid(addr(2, 1), t, cookie), "other ip");
    assert!(!c.valid(addr(1, 1), t, [0; 16]), "zero is no cookie");
    assert!(
        !Cookies::new([8; 32]).valid(addr(1, 1), t, cookie),
        "other secret"
    );
    let mapped = SocketAddr::new(
        Ipv6Addr::from([0, 0, 0, 0, 0, 0xFFFF, 0xC000, 0x0201]).into(),
        1,
    );
    assert!(c.valid(mapped, t, cookie), "v4-mapped is the same source");
}

#[test]
fn a_flooding_source_is_rate_limited() {
    let mut r = RateLimit::default();
    let ip = addr(1, 1).ip();
    let t0 = Duration::from_secs(10);
    let passed = (0..30).filter(|_| r.allow(ip, t0)).count();
    assert_eq!(passed, 20, "burst");
    assert!(!r.allow(ip, t0 + Duration::from_millis(50)));
    assert!(
        r.allow(ip, t0 + Duration::from_millis(100)),
        "10 per second refill"
    );
    assert!(
        r.allow(addr(2, 1).ip(), t0),
        "another source has its own bucket"
    );
}

fn v6(s: &str) -> IpAddr {
    s.parse().unwrap_or(IpAddr::V6(Ipv6Addr::UNSPECIFIED))
}

/// Rule 20: an IPv6 /48 is one source, so one site cannot spend more by rotating its
/// /64s; an IPv4 address is one source, and its v4-mapped form spends the same bucket.
#[test]
fn an_ipv6_slash_48_is_one_source() {
    let mut r = RateLimit::default();
    let t = Duration::ZERO;
    let spent = (0..40u16)
        .filter(|net| {
            r.allow(
                IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 1, *net, 0, 0, 0, 1)),
                t,
            )
        })
        .count();
    assert_eq!(spent, 20, "one /48, one burst, whatever its /64s");
    assert!(
        r.allow(v6("2001:db8:2::1"), t),
        "another /48 is independent"
    );

    let v4 = addr(1, 1).ip();
    let mapped = v6("::ffff:192.0.2.1");
    for _ in 0..10 {
        assert!(r.allow(v4, t));
        assert!(r.allow(mapped, t));
    }
    assert!(!r.allow(v4, t), "v4-mapped spends the IPv4 bucket");
    assert!(
        r.allow(addr(2, 1).ip(), t),
        "another IPv4 address is independent"
    );
}

#[test]
fn a_full_source_table_evicts_the_idle_most_source() {
    let mut r = RateLimit::default();
    r.set_max_sources(2);
    let (a, b, c) = (addr(1, 1).ip(), addr(2, 1).ip(), addr(3, 1).ip());
    let ms = Duration::from_millis;
    assert_eq!((0..20).filter(|_| r.allow(a, ms(0))).count(), 20);
    assert_eq!((0..20).filter(|_| r.allow(b, ms(10))).count(), 20);
    assert!(
        r.allow(a, ms(100)),
        "a is used again, so b is now the idle-most"
    );
    assert_eq!(
        r.by_use.len(),
        r.sources(),
        "a refresh leaves no stale entry"
    );
    assert!(r.allow(c, ms(100)), "a new source is never locked out");
    assert_eq!(r.sources(), 2, "the table stays bounded");
    assert_eq!(r.by_use.len(), r.sources(), "index and map agree");
    assert!(
        !r.allow(a, ms(130)),
        "insertion order would have evicted a; LRU keeps its spent bucket"
    );
    assert!(
        r.allow(b, ms(130)),
        "the idle-most source was evicted: it has a full bucket again"
    );
}

/// A refused `REGISTER` writes nothing: its spent bucket keeps its last use, so a
/// flooding source never refreshes its place and never evicts another.
#[test]
fn a_refused_register_creates_no_source_state() {
    let mut r = RateLimit::default();
    r.set_max_sources(2);
    let ms = Duration::from_millis;
    let (flood, quiet, new) = (addr(1, 1).ip(), addr(2, 1).ip(), addr(3, 1).ip());
    assert_eq!((0..20).filter(|_| r.allow(flood, ms(0))).count(), 20);
    assert!(r.allow(quiet, ms(1)));
    for t in 2..50 {
        assert!(!r.allow(flood, ms(t)), "t={t}");
    }
    assert_eq!(r.sources(), 2);
    assert_eq!(r.by_use.first().map(|e| e.0), Some(ms(0)), "no refresh");
    assert!(r.allow(new, ms(50)), "a new source evicts the idle-most");
    assert!(r.buckets.contains_key(&source_key(quiet)), "not evicted");
    assert!(!r.buckets.contains_key(&source_key(flood)));
}

#[test]
fn full_buckets_are_forgotten() {
    let mut r = RateLimit::default();
    let t = Duration::ZERO;
    assert!(r.allow(addr(1, 1).ip(), t));
    assert!(r.allow(v6("2001:db8::1"), t));
    r.expire(t + Duration::from_millis(5));
    assert_eq!(r.sources(), 2, "not refilled yet");
    r.expire(t + Duration::from_millis(100));
    assert_eq!(r.sources(), 0);
    assert!(r.by_use.is_empty());
}

/// Independent oracle for rule 19: the expected bytes come from Python's `blake3` 1.0.11,
/// not from this crate. Input = `bucket 8 BE || v4-mapped ip 16 || port 2 BE`, 26 bytes:
///
/// ```text
/// python3 -m venv venv && ./venv/bin/pip install blake3
/// ./venv/bin/python -c 'import blake3,struct,ipaddress
/// key=bytes(range(32)); b=1_700_000_000//30
/// for ip,p in [("::ffff:192.0.2.1",4433),("2001:db8::1",443)]:
///     d=struct.pack(">Q",b)+ipaddress.IPv6Address(ip).packed+struct.pack(">H",p)
///     print(blake3.blake3(d,key=key).digest()[:16].hex())'
/// ```
#[test]
fn the_cookie_matches_the_rule_19_vector() {
    let mut secret = [0u8; 32];
    for (i, b) in (0u8..).zip(secret.iter_mut()) {
        *b = i;
    }
    let c = Cookies::new(secret);
    let unix = 1_700_000_000;
    let cases = [
        (
            "ipv4",
            SocketAddr::from(([192, 0, 2, 1], 4433)),
            0x7407_af79_3352_14f0_4b48_6abb_6944_e0b8_u128,
        ),
        (
            "ipv6",
            SocketAddr::new(v6("2001:db8::1"), 443),
            0xbdc0_e7c6_b439_0d22_1b7b_2112_8408_29cd_u128,
        ),
    ];
    for (name, src, want) in cases {
        assert_eq!(c.issue(src, unix), want.to_be_bytes(), "case={name}");
    }
}
