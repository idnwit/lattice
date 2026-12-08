//! The active worker's link state, and the worker rail built from the worker list
//! (specs/core/01-connectivity.md, Link states; specs/core/01-connectivity.md, UI rule 1). Sans-IO.

use lattice_deck_core::{ActiveWorker, LinkPhase, WorkerList, monogram};
use lattice_deck_ui::components::{RailItem, Status};
use lattice_transport::{PathInfo, PathKind};

/// What the link to the active worker is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LinkState {
    /// No paired worker.
    NoWorker,
    /// Dialing `worker`.
    Connecting { worker: String },
    /// Linked to `worker` over `path`.
    Up { worker: String, path: PathInfo },
    /// Linked to `worker`, but its peer pings stopped; the connection lives (FR7).
    Stalled { worker: String, path: PathInfo },
    /// The link to `worker` ended or did not open; `code` says why. The deck dials again.
    Lost { worker: String, code: String },
}

impl LinkState {
    /// What `Link` in `phase` shows for `worker`; `code` is why the last link ended.
    pub(crate) fn of(phase: LinkPhase, worker: &str, code: &str) -> Self {
        let worker = worker.to_owned();
        match phase {
            LinkPhase::Connecting => Self::Connecting { worker },
            LinkPhase::Up(path) => Self::Up { worker, path },
            LinkPhase::Stalled(path) => Self::Stalled { worker, path },
            LinkPhase::Lost => Self::Lost {
                worker,
                code: code.to_owned(),
            },
        }
    }

    /// The state glyph: shape + hue.
    pub(crate) fn status(&self) -> Status {
        match self {
            Self::NoWorker => Status::Offline,
            Self::Connecting { .. } => Status::Idle,
            Self::Up { path, .. } => match path.kind() {
                PathKind::Direct => Status::Online,
                PathKind::Relay => Status::Relay,
            },
            // The `waiting` bar: a shape of its own, never hue alone (Link states).
            Self::Stalled { .. } => Status::Waiting,
            Self::Lost { .. } => Status::Error,
        }
    }

    /// The status bar text (`build-01 · direct · 3ms`).
    pub(crate) fn text(&self) -> String {
        match self {
            Self::NoWorker => "no worker".to_owned(),
            Self::Connecting { worker } => format!("{worker} · connecting"),
            Self::Up { worker, path } => format!("{worker} · {path}"),
            // No RTT: a stalled link has no alive path, so no sample (D58).
            Self::Stalled { worker, path } => {
                let kind = match path.kind() {
                    PathKind::Direct => "direct",
                    PathKind::Relay => "relay",
                };
                format!("{worker} · stalled · {kind}")
            }
            Self::Lost { worker, code } => format!("{worker} · reconnecting · {code}"),
        }
    }
}

/// One rail entry per paired worker, in pairing order. The active one is selected and
/// shows the link state; the others show offline (M1 links one worker; UI rule 12).
pub(crate) fn rail_items(
    workers: &WorkerList,
    active: &ActiveWorker,
    link: &LinkState,
) -> Vec<RailItem> {
    let active = active.id();
    workers
        .workers()
        .iter()
        .map(|w| {
            let selected = Some(w.id()) == active;
            RailItem {
                mono: monogram(&w.name),
                status: Some(if selected {
                    link.status()
                } else {
                    Status::Offline
                }),
                selected,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_key::{NodeKey, SecretKeyBytes};
    use std::time::Duration;

    fn list(names: &[&str]) -> WorkerList {
        let mut list = WorkerList::default();
        for (i, name) in names.iter().enumerate() {
            let seed = u8::try_from(i + 1).unwrap();
            let id = NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id();
            list.add(lattice_deck_core::PairedWorker {
                contact: lattice_sync_proto::Contact::new(id, "172.16.55.6:7441".parse().unwrap()),
                name: (*name).to_owned(),
            });
        }
        list
    }

    fn up(kind: PathKind) -> LinkState {
        LinkState::Up {
            worker: "build-01".to_owned(),
            path: PathInfo::new(kind, Duration::from_millis(3)),
        }
    }

    #[test]
    fn link_states_map_to_shape_and_text() {
        let lost = LinkState::Lost {
            worker: "build-01".to_owned(),
            code: "transport.closed".to_owned(),
        };
        let connecting = LinkState::Connecting {
            worker: "build-01".to_owned(),
        };
        let stalled = |kind| LinkState::Stalled {
            worker: "build-01".to_owned(),
            path: PathInfo::new(kind, Duration::from_millis(3)),
        };
        let cases = [
            (LinkState::NoWorker, Status::Offline, "no worker"),
            (
                stalled(PathKind::Relay),
                Status::Waiting,
                "build-01 · stalled · relay",
            ),
            (
                stalled(PathKind::Direct),
                Status::Waiting,
                "build-01 · stalled · direct",
            ),
            (connecting, Status::Idle, "build-01 · connecting"),
            (
                up(PathKind::Direct),
                Status::Online,
                "build-01 · direct · 3ms",
            ),
            (up(PathKind::Relay), Status::Relay, "build-01 · relay · 3ms"),
            (
                lost,
                Status::Error,
                "build-01 · reconnecting · transport.closed",
            ),
        ];
        for (state, status, text) in cases {
            assert_eq!(
                (state.status(), state.text().as_str()),
                (status, text),
                "case={state:?}"
            );
        }
    }

    #[test]
    fn link_phases_map_to_link_states() {
        let path = PathInfo::new(PathKind::Relay, Duration::from_millis(3));
        let cases = [
            (LinkPhase::Connecting, "build-01 · connecting"),
            (LinkPhase::Up(path), "build-01 · relay · 3ms"),
            (LinkPhase::Stalled(path), "build-01 · stalled · relay"),
            (
                LinkPhase::Lost,
                "build-01 · reconnecting · transport.closed",
            ),
        ];
        for (phase, text) in cases {
            let state = LinkState::of(phase, "build-01", "transport.closed");
            assert_eq!(state.text(), text, "case={phase:?}");
        }
    }

    #[test]
    fn a_stalled_link_shows_the_waiting_bar_on_the_rail() {
        let stalled = LinkState::Stalled {
            worker: "build-01".to_owned(),
            path: PathInfo::new(PathKind::Relay, Duration::from_millis(3)),
        };
        let list = list(&["build-01"]);
        let rail = rail_items(&list, &ActiveWorker::latest(&list), &stalled);
        assert_eq!(rail[0].status, Some(Status::Waiting));
    }

    #[test]
    fn the_rail_has_one_entry_per_paired_worker_and_the_latest_is_active() {
        let list = list(&["build-01", "gpu-02"]);
        let rail = rail_items(&list, &ActiveWorker::latest(&list), &up(PathKind::Direct));
        let want = [
            ("B1", Some(Status::Offline), false),
            ("G2", Some(Status::Online), true),
        ];
        assert_eq!(entries(&rail), want);
    }

    #[test]
    fn the_rail_selects_the_picked_worker_not_the_latest() {
        let list = list(&["build-01", "gpu-02"]);
        let mut active = ActiveWorker::latest(&list);
        let first = list.workers()[0].id();
        assert_eq!(
            active.select(&list, first),
            lattice_deck_core::Selected::Changed
        );
        let rail = rail_items(&list, &active, &up(PathKind::Direct));
        let want = [
            ("B1", Some(Status::Online), true),
            ("G2", Some(Status::Offline), false),
        ];
        assert_eq!(entries(&rail), want);
    }

    fn entries(rail: &[RailItem]) -> Vec<(&str, Option<Status>, bool)> {
        rail.iter()
            .map(|r| (r.mono.as_str(), r.status, r.selected))
            .collect()
    }

    #[test]
    fn no_paired_worker_means_an_empty_rail() {
        let list = WorkerList::default();
        let rail = rail_items(&list, &ActiveWorker::latest(&list), &LinkState::NoWorker);
        assert!(rail.is_empty());
    }
}
