#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

use super::*;
use proptest::prelude::*;
use std::collections::BTreeSet;

fn v4(n: u16) -> Source {
    let [hi, lo] = n.to_be_bytes();
    Source::V4([10, 9, hi, lo])
}

fn at(secs: u64, ms: u64) -> Duration {
    Duration::from_secs(secs) + Duration::from_millis(ms)
}

/// Rules 14, 16: one slot every 15.625 ms, 64 a window, each source at most 8.
#[test]
fn slots_come_on_a_fixed_pace() {
    let mut q = Fair::default();
    for n in 0..64 {
        assert!(q.offer(at(1, 0), v4(n), n));
    }
    assert!(!q.offer(at(1, 0), v4(64), 64), "case=full");
    assert_eq!(q.poll(at(1, 0)), Some(0));
    assert_eq!(q.poll(at(1, 0)), None, "case=the next slot is later");
    assert_eq!(q.deadline(), Some(at(1, 0) + SLOT));
    let mut served = 1;
    while q.poll(at(1, 999)).is_some() {
        served += 1;
    }
    assert_eq!(served, 64);
    assert!(q.offer(at(1, 999), v4(1), 1));
    assert_eq!(q.poll(at(1, 999)), None, "case=the window is used up");
    assert_eq!(q.deadline(), Some(at(2, 0)));
    assert_eq!(q.poll(at(2, 0)), Some(1));
}

/// Rule 16: a source gets at most 8 slots a window; its ninth `INIT` is dropped.
#[test]
fn a_source_gets_at_most_eight_a_window() {
    let mut q = Fair::default();
    let mut got = 0;
    for ms in 0..1000 {
        q.offer(at(1, ms), v4(1), ms);
        while q.poll(at(1, ms)).is_some() {
            got += 1;
        }
    }
    assert_eq!(got, SOURCE_INITS);
    assert!(!q.offer(at(1, 999), v4(1), 0));
}

/// Rule 17: a newer `INIT` replaces its source's queued one and keeps its place.
#[test]
fn a_newer_init_keeps_its_place() {
    let mut q = Fair::default();
    q.offer(at(1, 0), v4(1), 1);
    q.offer(at(1, 0), v4(2), 2);
    q.offer(at(1, 0), v4(1), 10);
    assert_eq!(q.poll(at(1, 0)), Some(10));
    assert_eq!(q.poll(at(1, 999)), Some(2));
    assert_eq!(q.deadline(), None);
}

/// One window of the flood: the attackers offer first at every instant, then the
/// newcomer; a source served offers again at once. Returns the slots each source got.
fn flood(
    q: &mut Fair<Source>,
    secs: u64,
    attackers: &[Source],
    newcomer: Source,
) -> BTreeMap<Source, u32> {
    let mut served = BTreeMap::new();
    for ms in 0..1000 {
        let now = at(secs, ms);
        for s in attackers {
            q.offer(now, *s, *s);
        }
        q.offer(now, newcomer, newcomer);
        while let Some(s) = q.poll(now) {
            *served.entry(s).or_default() += 1;
            q.offer(now, s, s);
        }
    }
    served
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    /// Invariant 3, rule 17: attackers change their sources every window; a backlogged
    /// first contact still gets min(8, 64 / (k + 1)) `INIT`s in every window, the first
    /// included. `k` counts the attacker sources that sent or still waited in that window.
    #[test]
    fn first_contact_gets_its_fair_share(
        plan in prop::collection::vec((0u16..70, 0u16..200), 2..6),
    ) {
        let mut q = Fair::default();
        let newcomer = v4(9999);
        for (w, (k, off)) in plan.iter().enumerate() {
            let attackers: Vec<Source> = (0..*k).map(|i| v4(off + i)).collect();
            let mut held: BTreeSet<Source> = q.queue.iter().map(|(s, _)| *s).collect();
            held.remove(&newcomer);
            held.extend(attackers.iter().copied());
            let served = flood(&mut q, w as u64 + 1, &attackers, newcomer);
            let total: u32 = served.values().sum();
            prop_assert!(total <= PROVEN_SHARE, "case=window {w}: {total} slots");
            prop_assert!(served.values().all(|n| *n <= SOURCE_INITS));
            let k = held.len() as u32;
            let got = served.get(&newcomer).copied().unwrap_or(0);
            let fair = (PROVEN_SHARE / (k + 1)).min(SOURCE_INITS);
            prop_assert!(got >= fair, "case=window {w}: k {k}, got {got}, fair {fair}");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Rule 17, at any `k`: attackers churn their sources every 100 ms; a newcomer queued
    /// behind `n` sources gets its `INIT` served within `n + 1` slots.
    #[test]
    fn a_newcomer_waits_at_most_one_round(k in 0u16..90, churn in 1u16..300, arrive in 0u64..2500) {
        let mut q = Fair::default();
        let newcomer = v4(9999);
        let mut ahead = None;
        let mut slots = 0;
        for ms in 0..4000 {
            let now = at(1, ms);
            let base = (ms / 100) as u16 * churn % 5000;
            for i in 0..k {
                q.offer(now, v4(base + i), v4(base + i));
            }
            if ms == arrive {
                let n = q.queue.len();
                if q.offer(now, newcomer, newcomer) {
                    ahead = Some(n);
                }
            }
            while let Some(s) = q.poll(now) {
                if ahead.is_none() {
                    continue;
                }
                slots += 1;
                if s == newcomer {
                    let n = ahead.unwrap();
                    prop_assert!(slots <= n + 1, "case={n} ahead, served after {slots} slots");
                    return Ok(());
                }
            }
        }
        prop_assert!(ahead.is_none(), "case=queued but never served");
    }
}
