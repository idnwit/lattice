//! OS network changes and wakes (specs/02-connectivity.md › Loss detection, FR2, FR6;
//! 10-netcore.md › Placement).
//!
//! macOS: NSH's `network()` follows Network.framework's path monitor (`nw_path_monitor`),
//! and `wake_count()` counts `NSWorkspaceDidWakeNotification`s. An effect on the engine thread
//! reads both and sends each value it sees as [`Cmd::Os`] to the link task. It keeps nothing:
//! the link task owns the last value and turns each change after the first into a network
//! change ([`seen`]), which calls `Transport::network_changed` and feeds `Link`. iOS: M2.7.
//!
//! TBD (specs/02-connectivity.md): `network()` changes only with the link kind, `expensive`
//! or `constrained`, so a Wi-Fi → Wi-Fi switch with no offline gap is not seen.

use nsh_core::platform::Network;
use nsh_core::prelude::*;

#[cfg(target_os = "macos")]
use crate::link::Cmd;
use crate::link::CmdTx;

/// What the OS reported: the default route's network and the wake count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Seen {
    network: Network,
    wakes: u32,
}

impl Seen {
    #[cfg(target_os = "macos")]
    fn now() -> Self {
        Self {
            network: network(),
            wakes: wake_count(),
        }
    }
}

/// Keeps `now` as the last value. True when it is a change worth a `NetworkChanged`: it
/// differs from a value seen before. The first value is no change: the deck just started.
pub(crate) fn seen(last: &mut Option<Seen>, now: Seen) -> bool {
    let before = last.replace(now);
    let changed = before.is_some_and(|b| b != now);
    if changed {
        tracing::info!(
            network = now.network.kind.name(),
            wakes = now.wakes,
            "OS network change or wake"
        );
    }
    changed
}

/// Sends what the OS reports, on start and on each change, for the life of the calling
/// component.
#[cfg(target_os = "macos")]
pub(crate) fn follow(cmds: Stored<CmdTx>) {
    effect(move || {
        let now = Seen::now();
        if !cmds.with(|tx| tx.send(Cmd::Os(now)).is_ok()) {
            tracing::debug!("link task gone; OS change not sent");
        }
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
            let mut last = before;
            assert_eq!(seen(&mut last, now), want, "case={name}");
            assert_eq!(last, Some(now), "case={name}: kept as the last value");
        }
    }

    #[test]
    fn a_repeated_value_is_one_change() {
        let mut last = None;
        let sent = [
            at(NetworkKind::Wifi, 0),
            at(NetworkKind::None, 0),
            at(NetworkKind::None, 0),
        ];
        let changes = sent.iter().filter(|s| seen(&mut last, **s)).count();
        assert_eq!(changes, 1);
    }
}
