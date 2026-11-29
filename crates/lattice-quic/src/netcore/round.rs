//! Rounds: `REGISTER`s and their one retry timer (10-netcore.md, rules 8, 13–15, 18).

use super::relays::{LastRegister, Reg, Round, RoundKind};
use super::{Action, Ctx, REGISTER_FAST};
use lattice_relay_proto::REGISTER_RETRY;

/// Builds and sends one `REGISTER` on `reg`, and remembers it (rule 13).
pub(super) fn register(reg: &mut Reg, ctx: &mut Ctx<'_>) {
    let Some(nonce) = ctx.nonces.next() else {
        // The retry is already scheduled (Relay rule 13).
        tracing::error!("os rng failed: REGISTER skipped");
        return;
    };
    let mut bytes = Vec::new();
    reg.client
        .register(ctx.key, nonce, ctx.wall_ms / 1000, &mut bytes);
    reg.last_register = Some(LastRegister {
        at: ctx.now,
        failed: false,
    });
    ctx.out.push(Action::Send {
        to: reg.addr,
        bytes,
    });
}

/// Opens a round on `reg`: a `REGISTER` at once, the first retry after `REGISTER_FAST`
/// (rules 13, 14). A stopped registration stays stopped (rule 15).
pub(super) fn open(reg: &mut Reg, ctx: &mut Ctx<'_>, kind: RoundKind) {
    if reg.client.stopped().is_some() {
        return;
    }
    reg.probe = None;
    reg.round = Some(Round {
        kind,
        wait: REGISTER_FAST,
        retry_at: ctx.now.saturating_add(REGISTER_FAST),
    });
    tracing::debug!(relay = %reg.addr, ?kind, "round opened");
    register(reg, ctx);
}

/// Rule 13: a suspect round, unless a round is open whose last `REGISTER` is younger than
/// `REGISTER_FAST` and did not fail with `unreachable`.
pub(super) fn network_changed(reg: &mut Reg, ctx: &mut Ctx<'_>) {
    let fresh = reg
        .last_register
        .is_some_and(|l| !l.failed && ctx.now.saturating_sub(l.at) < REGISTER_FAST);
    if reg.round.is_some() && fresh {
        return;
    }
    open(reg, ctx, RoundKind::Suspect);
}

/// Rule 18: `unreachable` to a registration opens one round; inside a round it only marks
/// the last `REGISTER` failed.
pub(super) fn send_failed(reg: &mut Reg, ctx: &mut Ctx<'_>) {
    if reg.round.is_none() {
        open(reg, ctx, RoundKind::Suspect);
        return;
    }
    if let Some(last) = &mut reg.last_register {
        last.failed = true;
    }
}

/// Rule 14 and Relay rule 22: a nonce-matched `COOKIE`. In a round the `REGISTER` with
/// the new cookie goes out at once and the wait resets to `REGISTER_FAST`; outside one the
/// client's own timer sends it now.
pub(super) fn answered(reg: &mut Reg, ctx: &mut Ctx<'_>) {
    match &mut reg.round {
        Some(round) => {
            round.wait = REGISTER_FAST;
            round.retry_at = ctx.now.saturating_add(REGISTER_FAST);
            register(reg, ctx);
        }
        None => drive(reg, ctx),
    }
}

/// Rule 8 and 14: due `REGISTER`s and `KEEPALIVE`s. In a round the round's timer sends
/// `REGISTER`, doubling its wait up to `REGISTER_RETRY`; the client only keeps alive.
pub(super) fn drive(reg: &mut Reg, ctx: &mut Ctx<'_>) {
    if reg.client.stopped().is_some() {
        return;
    }
    let mut bytes = Vec::new();
    match &mut reg.round {
        Some(round) => {
            if ctx.now >= round.retry_at {
                round.wait = round.wait.saturating_mul(2).min(REGISTER_RETRY);
                round.retry_at = ctx.now.saturating_add(round.wait);
                register(reg, ctx);
            }
            reg.client.poll_keepalive(ctx.now, &mut bytes);
        }
        None if reg.client.poll_register(ctx.now) => register(reg, ctx),
        None => {
            reg.client.poll_keepalive(ctx.now, &mut bytes);
        }
    }
    if !bytes.is_empty() {
        ctx.out.push(Action::Send {
            to: reg.addr,
            bytes,
        });
    }
}
