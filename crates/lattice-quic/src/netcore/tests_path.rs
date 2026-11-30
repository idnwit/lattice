//! The path selector over a path list, and the path control invariants over random RTT
//! and loss series (13-path-control.md, rules 9–10, 21–23, Invariants 1, 3, 4).

use super::path::{BETTER_ROUNDS, MISSED_DEAD, Path, count_better, select};
use super::tests::*;
use super::tests_ping::{round, rtts, two_paths};
use super::*;
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};

fn ms(v: u64) -> Duration {
    Duration::from_millis(v)
}

/// A path with one sample of `rtt` ms (`None`: new), `missed` misses and `better` rounds.
fn path(rtt: Option<u64>, missed: u8, better: u8) -> Path {
    let mut p = Path::new(r(), false);
    if let Some(v) = rtt {
        p.answered(ms(v));
    }
    p.missed = missed;
    p.better = better;
    p
}

const DEAD: u8 = MISSED_DEAD;

/// One case: name, `current`, the paths as (RTT, missed, better), the answer.
type Case = (&'static str, usize, &'static [(Option<u64>, u8, u8)], usize);

#[test]
fn select_over_a_path_list() {
    let b = BETTER_ROUNDS;
    let cases: [Case; 8] = [
        ("one path", 0, &[(Some(50), 0, 0)], 0),
        (
            "dead current: lowest alive",
            0,
            &[(Some(5), DEAD, 0), (Some(90), 1, 0), (Some(40), 0, 0)],
            2,
        ),
        (
            "dead current: ties go to list order",
            2,
            &[(Some(40), 0, 0), (Some(40), 0, 0), (None, DEAD, 0)],
            0,
        ),
        (
            "dead current, none alive: keep it",
            1,
            &[(None, 0, 0), (Some(9), DEAD, 0), (Some(1), DEAD, 0)],
            1,
        ),
        (
            "better for BETTER_ROUNDS",
            0,
            &[(Some(100), 0, 0), (Some(20), 0, 2)],
            1,
        ),
        (
            "better for 1 round",
            0,
            &[(Some(100), 0, 0), (Some(20), 0, 1)],
            0,
        ),
        (
            "two better: the lowest RTT",
            0,
            &[(Some(100), 0, 0), (Some(30), 0, 3), (Some(20), 0, 2)],
            2,
        ),
        (
            "a new current is not dead",
            0,
            &[(None, 1, 0), (Some(20), 0, 0)],
            0,
        ),
    ];
    assert_eq!(b, 2, "the cases assume BETTER_ROUNDS = 2");
    for (name, current, rows, want) in cases {
        let paths: Vec<Path> = rows.iter().map(|(r, m, b)| path(*r, *m, *b)).collect();
        assert_eq!(select(current, &paths), want, "case={name}");
    }
}

#[test]
fn the_margin_is_10_ms_or_a_fifth() {
    // (current RTT, other RTT, counts as better)
    let cases = [
        (30, 19, true),
        (30, 20, false),
        (100, 79, true),
        (100, 80, false),
    ];
    for (cur, other, want) in cases {
        let mut paths = [path(Some(cur), 0, 0), path(Some(other), 0, 0)];
        count_better(0, &mut paths);
        assert_eq!(paths[1].better == 1, want, "case=({cur}, {other})");
        assert_eq!(paths[0].better, 0, "case=({cur}, {other}): current");
    }
}

/// One generated round: each path's RTT in ms, or a loss.
fn series() -> impl Strategy<Value = Vec<(Option<u16>, Option<u16>)>> {
    let rtt = || proptest::option::weighted(0.75, 1u16..400);
    proptest::collection::vec((rtt(), rtt()), 1..40)
}

/// The test's own record of one path: its answered samples, the misses the core counted
/// at the last tick, whether the last ping is still unanswered, and the last round's
/// sample.
#[derive(Debug, Default, Clone)]
struct Seen {
    samples: Vec<Duration>,
    lost: u8,
    pending: bool,
    newest: Option<Duration>,
}

impl Seen {
    fn rtt(&self) -> Option<Duration> {
        self.samples.iter().rev().take(3).min().copied()
    }

    fn alive(&self) -> bool {
        self.rtt().is_some() && self.lost < MISSED_DEAD
    }

    /// The tick: an unanswered last ping is a miss.
    fn tick(&mut self) {
        if self.pending {
            self.lost = self.lost.saturating_add(1);
        }
        self.pending = true;
    }

    /// The round's answer, if any.
    fn answer(&mut self, got: Option<u16>) {
        self.newest = got.map(|v| ms(v.into()));
        if let Some(v) = got {
            self.samples.push(ms(v.into()));
            self.lost = 0;
            self.pending = false;
        }
    }
}

/// Plays `rounds` from the two-path start; `check` sees each round's oracle and actions
/// right after its tick and answers, with `before`: the oracle at the tick, pre-answers.
fn play(
    rounds: Vec<(Option<u16>, Option<u16>)>,
    mut check: impl FnMut(&Sim, &[Seen; 2], &[Seen; 2], &[Action]) -> Result<(), TestCaseError>,
) -> Result<(), TestCaseError> {
    let mut s = two_paths();
    let mut seen = [Seen::default(), Seen::default()];
    for (k, (r_ms, x_ms)) in (0i64..).zip(rounds) {
        seen.iter_mut().for_each(Seen::tick);
        let before = seen.clone();
        let acts = round(
            &mut s,
            k * 1000,
            rtts(r_ms.map(i64::from), x_ms.map(i64::from)),
        );
        seen[0].answer(r_ms);
        seen[1].answer(x_ms);
        check(&s, &before, &seen, &acts)?;
    }
    Ok(())
}

proptest! {
    #![proptest_config(Config {
        cases: 256,
        rng_seed: RngSeed::Fixed(0x9a7e_0016),
        ..Config::default()
    })]

    /// Invariant 4.
    #[test]
    fn select_is_pure(rows in proptest::collection::vec((proptest::option::of(1u64..500), 0u8..4, 0u8..4), 1..6), cur in 0usize..6) {
        let paths: Vec<Path> = rows.iter().map(|(r, m, b)| path(*r, *m, *b)).collect();
        let copy = paths.clone();
        prop_assert_eq!(select(cur, &paths), select(cur, &copy));
        prop_assert_eq!(paths, copy);
    }

    /// Invariant 1: while some path is alive and `current` is not new, `current` is alive
    /// and the RTT, as shown, is the min of its last 3 samples; with none alive there is no
    /// RTT, and with none alive or new the peer is stalled.
    #[test]
    fn latency_is_known_while_a_path_is_alive(rounds in series()) {
        let mut shown = Duration::ZERO;
        play(rounds, |s, _, seen, acts| {
            if let Some(st) = statuses(acts).last() {
                shown = st.rtt;
            }
            let current = s.core.peers[&worker()].current;
            let (healthy, rtt) = s.core.link(worker());
            let new = seen[current].samples.is_empty() && seen[current].lost < MISSED_DEAD;
            if seen.iter().any(Seen::alive) && !new {
                prop_assert!(seen[current].alive(), "current {current}: {seen:?}");
                prop_assert_eq!(Some(rtt), seen[current].rtt());
                prop_assert!(shown.abs_diff(rtt) < ms(1), "shown {:?}, rtt {:?}", shown, rtt);
            }
            if !seen.iter().any(Seen::alive) {
                prop_assert_eq!((rtt, shown), (Duration::ZERO, Duration::ZERO), "no alive path, no RTT");
            }
            prop_assert_eq!(healthy, seen.iter().any(|p| p.lost < MISSED_DEAD));
            Ok(())
        })?;
    }

    /// Invariant 3: between failovers, no upgrade without `BETTER_ROUNDS` consecutive
    /// rounds whose fresh sample beats the margin.
    #[test]
    fn no_flapping(rounds in series()) {
        let (mut cur, mut streak) = (0usize, [0u8; 2]);
        play(rounds, |s, before, _, acts| {
            let (other, c) = (1 - cur, &before[cur]);
            let bar = c.rtt().filter(|_| c.alive()).map(|v| v.saturating_sub(ms(10).max(v / 5)));
            let o = &before[other];
            let beats = o.alive() && o.newest.zip(bar).is_some_and(|(r, b)| r < b);
            streak[other] = if beats { streak[other].saturating_add(1) } else { 0 };
            let now = s.core.peers[&worker()].current;
            if now != cur {
                let failover = !c.alive();
                prop_assert!(failover || streak[now] >= BETTER_ROUNDS, "{:?}", acts);
                cur = now;
                streak = [0; 2];
            }
            Ok(())
        })?;
    }
}
