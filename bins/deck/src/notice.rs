//! A pane's input notice (specs/core/01-connectivity.md › Input notice; components.md › Link
//! notice). The link task owns the counts ([`lattice_deck_core::Notices`]); this draws them.

use std::collections::BTreeMap;

use lattice_deck_core::{Notice, NoticeKind};
use lattice_deck_ui::components::{LinkNotice, Status, link_notice};
use nsh_core::prelude::*;

/// The Link notice props of `notice`: the `waiting` bar in flight, the error square after.
pub(crate) fn props(notice: &Notice) -> LinkNotice {
    LinkNotice {
        status: match notice.kind() {
            NoticeKind::InFlight => Status::Waiting,
            NoticeKind::LinkLost | NoticeKind::Offline => Status::Error,
        },
        text: notice.text(),
        inputs: notice.inputs(),
        dismiss: notice.dismissable(),
    }
}

/// The notice of instance `iid` while it has one; `on_dismiss` hears `Dismiss`.
pub(crate) fn pane_notice(
    notices: Signal<BTreeMap<u64, Notice>>,
    iid: u64,
    mobile: bool,
    on_dismiss: impl Fn(u64) + Clone + 'static,
) -> AnyElement {
    dynamic(move || {
        let notice = notices.with(|m| m.get(&iid).map(props));
        let on_dismiss = on_dismiss.clone();
        notice.map(|n| link_notice(&n, mobile, move || on_dismiss(iid)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_deck_core::{LinkPhase, Notices};

    #[test]
    fn in_flight_shows_the_waiting_bar_and_not_delivered_the_error_square() {
        let mut n = Notices::default();
        n.input(4, LinkPhase::Lost, "ls".to_owned());
        let lost = props(&n.notice(4).unwrap());
        assert_eq!((lost.status, lost.dismiss), (Status::Error, true));
        assert_eq!(
            lost.text,
            "deck.offline · 1 input not delivered · not resent"
        );
        assert_eq!(lost.inputs, "ls");
        let path = lattice_transport::PathInfo::new(
            lattice_transport::PathKind::Relay,
            std::time::Duration::from_millis(3),
        );
        n.input(5, LinkPhase::Stalled(path), "pwd".to_owned());
        let held = props(&n.notice(5).unwrap());
        assert_eq!((held.status, held.dismiss), (Status::Waiting, false));
    }
}
