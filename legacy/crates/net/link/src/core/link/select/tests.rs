//! `select` and the better count (13-path-control.md, rules 21–23; invariants 3, 4).

#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

use super::*;
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn alive(rtt: u64) -> Seen {
    Seen {
        rtt: Some(ms(rtt)),
        ..Seen::default()
    }
}

fn dead(rtt: u64) -> Seen {
    Seen {
        rtt: Some(ms(rtt)),
        dead: true,
        ..Seen::default()
    }
}

/// Rule 21: a dead `current` fails over to the alive path with the lowest RTT.
#[test]
fn select_fails_over_to_the_lowest_rtt() {
    let paths = [dead(20), alive(60), alive(40), alive(50)];
    assert_eq!(select(0, &paths), 2);
}

/// Rule 21: ties go to list order.
#[test]
fn select_ties_go_to_list_order() {
    let paths = [alive(40), dead(10), alive(40)];
    assert_eq!(select(1, &paths), 0);
}

/// Rule 21: with no path alive, a dead `current` is kept.
#[test]
fn select_keeps_a_dead_current_when_none_is_alive() {
    let paths = [dead(40), dead(20), Seen::default()];
    assert_eq!(select(1, &paths), 1);
}

/// Rule 21 (owner, D63): a new `current`, with no sample yet, is kept.
#[test]
fn select_keeps_a_new_current() {
    let paths = [alive(40), Seen::default()];
    assert_eq!(select(1, &paths), 1);
}

/// Rule 22: one round of better samples, the selector input after `rounds` ticks of the
/// fresh samples `relay` (current) and `direct`.
fn rounds(series: &[(u64, Option<u64>)]) -> Vec<usize> {
    let mut paths = [alive(40), alive(40)];
    let mut current = 0;
    let mut picks = Vec::new();
    for (relay, direct) in series {
        paths[0].rtt = Some(ms(*relay));
        paths[1].fresh = direct.map(ms);
        if let Some(d) = direct {
            paths[1].rtt = Some(ms(*d));
        }
        count_better(current, &mut paths);
        current = select(current, &paths);
        picks.push(current);
    }
    picks
}

/// Rule 22: samples around the margin (40 ms current: below 30 ms counts) never switch
/// unless 2 rounds in a row are below it.
#[test]
fn jitter_around_the_margin_never_switches() {
    let series = [
        (40, Some(29)),
        (40, Some(31)),
        (40, Some(29)),
        (40, Some(30)),
        (40, Some(28)),
        (40, Some(35)),
    ];
    assert_eq!(rounds(&series), vec![0; 6]);
}

/// Rule 22: one low outlier counts for one round only, a round without a fresh sample
/// included.
#[test]
fn one_low_outlier_counts_once() {
    let series = [(40, Some(5)), (40, None), (40, Some(5)), (40, Some(45))];
    assert_eq!(rounds(&series), vec![0; 4]);
}

/// Rule 22: two better rounds in a row switch; rule 23: the switch resets the count.
#[test]
fn two_better_rounds_switch() {
    let series = [(40, Some(20)), (40, Some(20))];
    assert_eq!(rounds(&series), vec![0, 1]);
}

/// Rule 22: a path is better only by the margin, at least `MARGIN_ABS` and `rtt_cur / 5`.
#[test]
fn the_margin_is_the_larger_of_10_ms_and_a_fifth() {
    let cases = [(20, 10, 9), (40, 30, 29), (100, 80, 79), (500, 400, 399)];
    for (cur, at, below) in cases {
        let mut paths = [
            alive(cur),
            Seen {
                fresh: Some(ms(at)),
                ..alive(at)
            },
        ];
        count_better(0, &mut paths);
        assert_eq!(paths[1].better, 0, "case=cur {cur} at {at}");
        paths[1].fresh = Some(ms(below));
        count_better(0, &mut paths);
        assert_eq!(paths[1].better, 1, "case=cur {cur} below {below}");
    }
}

fn config() -> Config {
    Config {
        cases: 512,
        rng_seed: RngSeed::Fixed(0x5e1e_c700),
        ..Config::default()
    }
}

fn seen() -> impl Strategy<Value = Seen> {
    (
        proptest::option::of(1..500_u64),
        any::<bool>(),
        proptest::option::of(1..500_u64),
        0..4_u8,
    )
        .prop_map(|(rtt, dead, fresh, better)| Seen {
            rtt: rtt.map(ms),
            dead,
            fresh: fresh.map(ms),
            better,
        })
}

/// One tick of one path: its fresh sample, or a loss.
fn tick() -> impl Strategy<Value = Option<u64>> {
    proptest::option::weighted(0.8, 1..200_u64)
}

proptest! {
    #![proptest_config(config())]

    /// Invariant 4: `select` is pure; it names a path of the list.
    #[test]
    fn select_is_pure(paths in proptest::collection::vec(seen(), 1..6), current in 0..6_usize) {
        let current = current % paths.len();
        let once = select(current, &paths);
        prop_assert_eq!(select(current, &paths), once);
        prop_assert!(once < paths.len());
    }

    /// Invariant 3: between failovers, no upgrade without `BETTER_ROUNDS` consecutive rounds
    /// whose fresh sample beat the current path by the margin. Oracle: the sample history.
    #[test]
    fn no_upgrade_without_2_better_rounds(
        series in proptest::collection::vec(proptest::collection::vec(tick(), 3), 1..40),
    ) {
        let mut paths = [Seen::default(); 3];
        let mut misses = [0_u8; 3];
        let mut current = 0;
        let mut history: Vec<Vec<(Option<Duration>, Option<Duration>)>> = vec![Vec::new(); 3];
        for round in &series {
            for (i, sample) in round.iter().enumerate() {
                let p = &mut paths[i];
                p.fresh = sample.map(ms);
                misses[i] = if sample.is_some() { 0 } else { misses[i].saturating_add(1) };
                p.dead = misses[i] >= 2;
                if let Some(s) = sample {
                    p.rtt = Some(ms(*s));
                }
            }
            let rtt_cur = paths[current].rtt.filter(|_| paths[current].alive());
            for (i, p) in paths.iter().enumerate() {
                history[i].push((p.fresh, rtt_cur));
            }
            let was = current;
            let was_alive = paths[was].alive() || paths[was].rtt.is_none() && !paths[was].dead;
            count_better(current, &mut paths);
            current = select(current, &paths);
            if current != was {
                for p in &mut paths {
                    p.better = 0;
                }
            }
            if current != was && was_alive {
                let h = &history[current];
                prop_assert!(h.len() >= 2, "switch on round 1");
                for (fresh, cur) in &h[h.len() - 2..] {
                    let (Some(fresh), Some(cur)) = (fresh, cur) else {
                        return Err(TestCaseError::fail("a switch on a round without a sample"));
                    };
                    let bar = cur.saturating_sub(MARGIN_ABS.max(*cur / 5));
                    prop_assert!(*fresh < bar, "fresh {fresh:?} not below {bar:?}");
                }
            }
        }
    }
}
