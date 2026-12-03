//! The link's clocks: which session sends, key life and the hard age, rekeys, `CONFIRM`s,
//! wakes and path changes (16-link-handshake.md, rules 19–21, 24–26, 29).

use super::budget::COOKIE_LIFE;
use super::origin::Path;
use super::peers::Peer;
use super::session::{Role, Session};
use super::{LinkCore, REKEY_TIMEOUT, Slot, TICK};
use lattice_key::NodeId;
use lattice_relay_proto::SessionIndex;
use std::time::Duration;

/// The initiator rekeys a held peer's session this long after its handshake (rule 24).
const REKEY_AFTER: Duration = Duration::from_secs(120);
/// An unheld session's keys die this long after its handshake (rule 25).
const REJECT_AFTER: Duration = Duration::from_secs(180);
/// A held peer's last session outlives [`REJECT_AFTER`] until this long passes without a
/// record from the peer (rule 25; QUIC's idle timeout).
const SURVIVE_OUTAGE: Duration = Duration::from_secs(120);
/// No session sends past this age, held or not (rule 25): 2 × [`REJECT_AFTER`].
const REJECT_AFTER_MAX: Duration = Duration::from_secs(360);

/// Whether `s` may still send (rule 25).
fn alive(s: &Session, now: Duration, held: bool) -> bool {
    let age = s.age(now);
    age < REJECT_AFTER_MAX && (held || age < REJECT_AFTER)
}

impl LinkCore {
    /// The session we send on to `node` (rule 21): among live confirmed sessions confirmed
    /// within [`REKEY_TIMEOUT`] of the newest, the one whose initiator has the lower static
    /// key; the newer on a tie.
    pub(super) fn send_index(&self, now: Duration, node: &NodeId) -> Option<SessionIndex> {
        let peer = self.peers.get(node)?;
        let held = peer.held(now);
        let live: Vec<(SessionIndex, &Session, Duration)> = peer
            .sessions
            .iter()
            .filter_map(|i| self.sending(i).map(|s| (*i, s)))
            .filter(|(_, s)| alive(s, now, held))
            .filter_map(|(i, s)| s.confirmed().map(|c| (i, s, c)))
            .collect();
        let newest = live.iter().map(|(_, _, c)| *c).max()?;
        live.into_iter()
            .filter(|(_, _, c)| c.saturating_add(REKEY_TIMEOUT) > newest)
            .min_by(|a, b| a.1.initiator().cmp(b.1.initiator()).then(b.2.cmp(&a.2)))
            .map(|(i, _, _)| i)
    }

    /// Whether `s`'s keys still live (rule 25): within their key life and, past
    /// [`REJECT_AFTER`], heard within [`SURVIVE_OUTAGE`]. Checked on every use, so a key
    /// dies on time even between ticks.
    pub(super) fn keys_live(&self, now: Duration, s: &Session) -> bool {
        let held = self.peers.get(&s.node()).is_some_and(|p| p.held(now));
        let silent = now.saturating_sub(s.heard()) >= SURVIVE_OUTAGE;
        alive(s, now, held) && !(s.age(now) >= REJECT_AFTER && silent)
    }

    /// Housekeeping at [`TICK`] and every deadline (rules 19–21, 24–25, 28–29).
    pub(super) fn tick(&mut self, now: Duration) {
        // Pings go once per `TICK`, not at every deadline (13-path-control.md, rule 7).
        let ping = self.next_tick.is_none_or(|t| now >= t);
        if ping {
            self.next_tick = Some(now.saturating_add(TICK));
        }
        self.serve_proven(now);
        self.expire_slots(now);
        self.confirm_again(now);
        self.drive_dials(now);
        self.rekey_due(now);
        self.drive_attempts(now);
        self.answer_waits(now);
        if ping {
            self.ping_tick(now);
        }
        self.punch_tick(now);
        self.expire_home_tests(now);
        self.prune(now);
    }

    /// Ends what timed out: unanswered `INIT`s and half-open sessions at [`REKEY_TIMEOUT`]
    /// (rule 19), sessions at their key life or hard age (rule 25), and sessions another
    /// one replaced [`REKEY_TIMEOUT`] ago (rule 21).
    fn expire_slots(&mut self, now: Duration) {
        let ended: Vec<SessionIndex> = self
            .slots
            .iter()
            .filter(|(i, slot)| match slot {
                Slot::Pending(p) => now >= p.sent.saturating_add(REKEY_TIMEOUT),
                Slot::Session(s) => self.session_over(now, **i, s),
            })
            .map(|(i, _)| *i)
            .collect();
        for index in ended {
            self.end_session(index);
        }
    }

    fn session_over(&self, now: Duration, index: SessionIndex, s: &Session) -> bool {
        let Some(confirmed) = s.confirmed() else {
            return now >= s.born().saturating_add(REKEY_TIMEOUT);
        };
        if self.peers.get(&s.node()).is_none() || !self.keys_live(now, s) {
            return true;
        }
        let chosen = self.send_index(now, &s.node()).filter(|c| *c != index);
        chosen.and_then(|c| self.sending(&c)).is_some_and(|c| {
            let both = c.confirmed().map_or(confirmed, |cc| cc.max(confirmed));
            now >= both.saturating_add(REKEY_TIMEOUT)
        })
    }

    /// Removes a slot, and a session from its peer.
    fn end_session(&mut self, index: SessionIndex) {
        if let Some(Slot::Session(s)) = self.slots.remove(&index)
            && let Some(peer) = self.peers.get_mut(&s.node())
        {
            peer.sessions.retain(|i| *i != index);
        }
    }

    /// Rule 20: the initiator's last `CONFIRM`, 50 ms after the one before its first QUIC.
    fn confirm_again(&mut self, now: Duration) {
        let mut due = Vec::new();
        for slot in self.slots.values_mut() {
            if let Slot::Session(s) = slot
                && let Some(bytes) = s.confirm_due(now)
            {
                due.push((s.path(), s.node(), bytes));
            }
        }
        for (path, node, bytes) in due {
            self.push(path, node, bytes);
        }
    }

    /// Rules 24, 25, 29: a held peer whose session we started reaches [`REKEY_AFTER`], or a
    /// held peer with no live session, re-handshakes. Unheld peers get no rekey (rule 36).
    fn rekey_due(&mut self, now: Duration) {
        let due: Vec<NodeId> = self
            .peers
            .iter()
            .filter(|(n, p)| p.held(now) && !self.attempts.contains_key(*n))
            .filter(|(n, _)| self.dial_hold(n).is_none())
            .filter(|(n, _)| self.rekey_needed(now, n, true))
            .map(|(n, _)| *n)
            .collect();
        for node in due {
            self.start_attempt(now, node, None);
        }
    }

    /// Whether `node`'s session to send on is missing or old: older than [`REKEY_AFTER`]
    /// and, with `own`, started by us.
    fn rekey_needed(&self, now: Duration, node: &NodeId, own: bool) -> bool {
        let Some(s) = self.send_index(now, node).and_then(|i| self.sending(&i)) else {
            return true;
        };
        s.age(now) >= REKEY_AFTER && (!own || s.role() == Role::Initiator)
    }

    /// Rule 24: after a `REG_OK` or a `NetworkChanged`, held peers `routed` picks rekey at
    /// once when their session is older than [`REKEY_AFTER`] or has no live keys.
    pub(super) fn rekey_held(&mut self, now: Duration, routed: impl Fn(&Peer) -> bool) {
        let due: Vec<NodeId> = self
            .peers
            .iter()
            .filter(|(_, p)| p.held(now) && !p.sessions.is_empty() && routed(p))
            .filter(|(n, _)| self.rekey_needed(now, n, false))
            .map(|(n, _)| *n)
            .collect();
        for node in due {
            self.start_attempt(now, node, None);
        }
    }

    /// An OS path change or a wake (rules 24, 47): registrations re-register, held peers
    /// rekey, and every path of every held peer gets a `PING` now (13-path-control.md,
    /// rule 18).
    pub(super) fn network_changed(&mut self, now: Duration) {
        self.regs.suspect_all(now);
        self.rekey_held(now, |_| true);
        self.ping_now(now, |_| true, false);
    }

    /// Rule 26: a wall clock jump of `WAKE_JUMP` ends every session older than
    /// [`REJECT_AFTER`] by the wall clock; the next `REG_OK` rekeys their held peers.
    pub(super) fn wake(&mut self, _now: Duration, wall: u64) {
        let limit = u64::try_from(REJECT_AFTER.as_millis()).unwrap_or(u64::MAX);
        let ended: Vec<SessionIndex> = self
            .slots
            .iter()
            .filter(|(_, slot)| {
                matches!(slot, Slot::Session(s) if wall.saturating_sub(s.born_wall()) >= limit)
            })
            .map(|(i, _)| *i)
            .collect();
        for index in ended {
            self.end_session(index);
        }
    }

    /// Ends extra registrations no dial or peer uses (rule 47), and expired cookies.
    fn prune(&mut self, now: Duration) {
        self.prune_regs();
        self.given
            .retain(|_, (_, at)| now < at.saturating_add(COOKIE_LIFE));
    }

    /// Ends extra registrations no dial or peer uses (rule 47).
    pub(super) fn prune_regs(&mut self) {
        let used: Vec<Path> = self
            .dials
            .iter()
            .filter_map(|d| d.relay().map(Path::relay))
            .chain(self.peers.iter().flat_map(|(_, p)| p.paths.iter().copied()))
            .filter(|p| matches!(p, Path::Relay(_)))
            .collect();
        self.regs.prune(|addr| used.contains(&Path::relay(addr)));
    }
}
