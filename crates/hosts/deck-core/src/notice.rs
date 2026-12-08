//! The input notice of each pane (specs/core/01-connectivity.md › Input notice). Sans-IO: the
//! link owner feeds inputs and link phases; views render [`Notice`]s.
//!
//! Per pane (keyed by instance id) the deck keeps two lists: inputs in flight, sent since the
//! stall began, and inputs not delivered. Only counts and the last [`NOTICE_INPUTS`] labels
//! are kept.

use std::collections::{BTreeMap, VecDeque};

use lattice_app::view::EventKind;

use crate::reconnect::LinkPhase;

/// Inputs a notice lists under its text (specs/core/01-connectivity.md › Input notice).
const NOTICE_INPUTS: usize = 3;

/// How an empty submit shows in the list.
const EMPTY_LINE: &str = "(empty line)";

/// Which notice a pane shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    /// Input sent while `stalled`: waiting bar, no action.
    InFlight,
    /// Not delivered, and some input was in flight when the link was lost: error, `Dismiss`.
    LinkLost,
    /// Not delivered, every input refused offline (rule 12): error, `Dismiss`.
    Offline,
}

/// What one pane's notice shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    kind: NoticeKind,
    count: usize,
    last: Vec<String>,
}

impl Notice {
    /// Which notice.
    pub fn kind(&self) -> NoticeKind {
        self.kind
    }

    /// How many inputs it counts.
    pub fn count(&self) -> usize {
        self.count
    }

    /// The line (`stalled · 2 inputs in flight · arrives in order when the link recovers`).
    pub fn text(&self) -> String {
        let n = self.count;
        let inputs = if n == 1 { "input" } else { "inputs" };
        match self.kind {
            NoticeKind::InFlight => format!(
                "stalled · {n} {inputs} in flight · arrives in order when the link recovers"
            ),
            NoticeKind::LinkLost => format!("link lost · {n} {inputs} not delivered · not resent"),
            NoticeKind::Offline => {
                format!("deck.offline · {n} {inputs} not delivered · not resent")
            }
        }
    }

    /// The last inputs, oldest first, joined by ` · ` (`git status · cargo build`).
    pub fn inputs(&self) -> String {
        let mut shown: Vec<&str> = self
            .last
            .iter()
            .map(|l| match l.trim() {
                "" => EMPTY_LINE,
                l => l,
            })
            .collect();
        if self.count > self.last.len() {
            shown.push("…");
        }
        shown.join(" · ")
    }

    /// The notice offers `Dismiss`.
    pub fn dismissable(&self) -> bool {
        self.kind != NoticeKind::InFlight
    }
}

/// One list: a count and the last labels.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Batch {
    count: usize,
    last: VecDeque<String>,
    /// Some input in it was in flight when the link was lost.
    lost: bool,
}

impl Batch {
    fn push(&mut self, label: String) {
        self.count = self.count.saturating_add(1);
        self.last.push_back(label);
        while self.last.len() > NOTICE_INPUTS {
            self.last.pop_front();
        }
    }

    /// Appends `newer`, which came after every input here.
    fn append(&mut self, newer: Batch) {
        self.count = self.count.saturating_add(newer.count);
        self.lost |= newer.lost;
        for label in newer.last {
            self.last.push_back(label);
        }
        while self.last.len() > NOTICE_INPUTS {
            self.last.pop_front();
        }
    }

    fn notice(&self, kind: NoticeKind) -> Option<Notice> {
        (self.count > 0).then(|| Notice {
            kind,
            count: self.count,
            last: self.last.iter().cloned().collect(),
        })
    }
}

/// The two lists of one pane.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Lists {
    in_flight: Batch,
    undelivered: Batch,
}

impl Lists {
    fn notice(&self) -> Option<Notice> {
        let kind = if self.undelivered.lost {
            NoticeKind::LinkLost
        } else {
            NoticeKind::Offline
        };
        self.in_flight
            .notice(NoticeKind::InFlight)
            .or_else(|| self.undelivered.notice(kind))
    }

    fn is_empty(&self) -> bool {
        self.in_flight.count == 0 && self.undelivered.count == 0
    }
}

/// The input notices of every pane.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Notices {
    panes: BTreeMap<u64, Lists>,
}

impl Notices {
    /// The user gave input `label` to instance `iid` while the link was in `phase`.
    pub fn input(&mut self, iid: u64, phase: LinkPhase, label: String) {
        let lists = self.panes.entry(iid).or_default();
        match phase {
            LinkPhase::Up(_) => {}
            LinkPhase::Stalled(_) => lists.in_flight.push(label),
            LinkPhase::Connecting | LinkPhase::Lost => lists.undelivered.push(label),
        }
        self.panes.retain(|_, l| !l.is_empty());
    }

    /// The link moved to `phase`: `up` clears the in-flight lists, `lost` moves them to
    /// the not-delivered lists.
    pub fn link(&mut self, phase: LinkPhase) {
        for lists in self.panes.values_mut() {
            let in_flight = std::mem::take(&mut lists.in_flight);
            match phase {
                LinkPhase::Up(_) => {}
                LinkPhase::Lost => lists.undelivered.append(Batch {
                    lost: in_flight.count > 0,
                    ..in_flight
                }),
                LinkPhase::Stalled(_) | LinkPhase::Connecting => lists.in_flight = in_flight,
            }
        }
        self.panes.retain(|_, l| !l.is_empty());
    }

    /// `Dismiss`: empties the not-delivered list of `iid`.
    pub fn dismiss(&mut self, iid: u64) {
        if let Some(lists) = self.panes.get_mut(&iid) {
            lists.undelivered = Batch::default();
        }
        self.panes.retain(|_, l| !l.is_empty());
    }

    /// Keeps the lists of the instances `live` names; a closed instance loses both.
    pub fn retain(&mut self, live: impl Fn(u64) -> bool) {
        self.panes.retain(|iid, _| live(*iid));
    }

    /// The notice `iid` shows, if any.
    pub fn notice(&self, iid: u64) -> Option<Notice> {
        self.panes.get(&iid).and_then(Lists::notice)
    }

    /// Every pane's notice, by instance id.
    pub fn notices(&self) -> BTreeMap<u64, Notice> {
        self.panes
            .iter()
            .filter_map(|(iid, l)| l.notice().map(|n| (*iid, n)))
            .collect()
    }
}

/// The label of a UI event that is input, `None` for one that is not (a resize).
/// TBD (specs/core/01-connectivity.md › Input notice): key and press labels in the canvas.
pub fn input_label(kind: &EventKind) -> Option<String> {
    match kind {
        EventKind::Submit(text) => Some(text.clone()),
        EventKind::Press => Some("press".to_owned()),
        EventKind::Resize { .. } => None,
        EventKind::Key(k) => {
            // One character carries its own shift (`G`); a named key is lowercase (`enter`).
            let single = k.key.chars().count() == 1;
            let mods = [
                (k.ctrl, "ctrl+"),
                (k.alt, "alt+"),
                (k.shift && !single, "shift+"),
                (k.meta, "meta+"),
            ];
            let mut label: String = mods.iter().filter(|m| m.0).map(|m| m.1).collect();
            if single {
                label.push_str(&k.key);
            } else {
                label.push_str(&k.key.to_lowercase());
            }
            Some(label)
        }
    }
}

#[cfg(test)]
mod tests;
