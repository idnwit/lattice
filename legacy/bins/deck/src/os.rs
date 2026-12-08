//! OS network changes and wakes (specs/core/01-connectivity.md › Loss detection, FR2, FR6;
//! 10-netcore.md › Placement).
//!
//! macOS: NSH's `network()` follows Network.framework's path monitor (`nw_path_monitor`),
//! and `wake_count()` counts `NSWorkspaceDidWakeNotification`s. An effect on the engine thread
//! reads both and writes each value it sees into the [`OsSeen`] latch ([`CmdTx::os`]). It
//! keeps nothing itself. The latch keeps the last value and counts each change after the
//! first ([`seen`]). The link task turns each new count into one network change, which calls
//! `Transport::network_changed` and feeds `Link`; changes it has not read yet coalesce. The
//! latch is never queued, so a full command queue loses no change. iOS: M2.7.
//!
//! TBD (specs/core/01-connectivity.md): `network()` changes only with the link kind, `expensive`
//! or `constrained`, so a Wi-Fi → Wi-Fi switch with no offline gap is not seen.

use nsh_core::platform::Network;
use nsh_core::prelude::*;

use crate::queue::CmdTx;

/// What the OS reported: the default route's network and the wake count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Seen {
    network: Network,
    wakes: u32,
}

impl Seen {
    #[cfg(test)]
    pub(crate) fn new(network: Network, wakes: u32) -> Self {
        Self { network, wakes }
    }

    #[cfg(target_os = "macos")]
    fn now() -> Self {
        Self {
            network: network(),
            wakes: wake_count(),
        }
    }
}

/// The OS latch: what the OS said last, and how many changes came after the first value.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct OsSeen {
    last: Option<Seen>,
    changes: u64,
}

impl OsSeen {
    /// Changes after the first value. Each new count is worth one `NetworkChanged`.
    pub(crate) fn changes(&self) -> u64 {
        self.changes
    }
}

/// Keeps `now` as the last value. True when it is a change worth a `NetworkChanged`: it
/// differs from a value seen before; it then counts. The first value is no change: the deck
/// just started.
#[cfg_attr(
    all(not(target_os = "macos"), not(test)),
    expect(
        dead_code,
        reason = "only the macOS OS effect feeds it (os.rs); iOS: M2.7"
    )
)]
pub(crate) fn seen(os: &mut OsSeen, now: Seen) -> bool {
    let before = os.last.replace(now);
    let changed = before.is_some_and(|b| b != now);
    if changed {
        os.changes = os.changes.wrapping_add(1);
        tracing::info!(
            network = now.network.kind.name(),
            wakes = now.wakes,
            "OS network change or wake"
        );
    }
    changed
}

/// Writes what the OS reports into the latch, on start and on each change, for the life of
/// the calling component.
#[cfg(target_os = "macos")]
pub(crate) fn follow(cmds: Stored<CmdTx>) {
    effect(move || {
        let now = Seen::now();
        cmds.with(|tx| tx.os(now));
    });
}

/// Other targets: no OS events yet (iOS: M2.7).
#[cfg(not(target_os = "macos"))]
pub(crate) fn follow(_cmds: Stored<CmdTx>) {}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::platform::NetworkKind;

    fn at(kind: NetworkKind, wakes: u32) -> Seen {
        Seen {
            network: Network::new(kind),
            wakes,
        }
    }

    #[test]
    fn each_change_after_the_first_value_is_a_network_change() {
        let wifi = at(NetworkKind::Wifi, 0);
        let cases = [
            ("first value", None, wifi, false),
            ("same", Some(wifi), wifi, false),
            (
                "wifi → cellular",
                Some(wifi),
                at(NetworkKind::Cellular, 0),
                true,
            ),
            ("offline", Some(wifi), at(NetworkKind::None, 0), true),
            ("wake", Some(wifi), at(NetworkKind::Wifi, 1), true),
        ];
        for (name, before, now, want) in cases {
            let mut os = OsSeen {
                last: before,
                changes: 0,
            };
            assert_eq!(seen(&mut os, now), want, "case={name}");
            assert_eq!(os.last, Some(now), "case={name}: kept as the last value");
            assert_eq!(os.changes(), u64::from(want), "case={name}: counted");
        }
    }

    #[test]
    fn a_repeated_value_is_one_change() {
        let mut os = OsSeen::default();
        let sent = [
            at(NetworkKind::Wifi, 0),
            at(NetworkKind::None, 0),
            at(NetworkKind::None, 0),
        ];
        let changes = sent.iter().filter(|s| seen(&mut os, **s)).count();
        assert_eq!((changes, os.changes()), (1, 1));
    }
}
