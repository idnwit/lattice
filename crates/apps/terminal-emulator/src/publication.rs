use std::time::Duration;

use lattice_terminal_grid::{GridOp, GridPatch, Snapshot, diff_snapshots};

use crate::error::EmulatorError;
use crate::state::TerminalState;

/// Outcome of one emulator publication point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Publication {
    /// A synchronized update holds publication until `deadline`.
    Held {
        /// Monotonic time at which the hold expires and publication resumes.
        deadline: Duration,
    },
    /// The visible screen and cursor equal the last published snapshot.
    Unchanged,
    /// One patch transforming the last published screen into the current one.
    Patch(GridPatch),
}

/// Computes one publication outcome at monotonic time `now`.
pub(crate) fn publish(
    state: &mut TerminalState,
    now: Duration,
) -> Result<Publication, EmulatorError> {
    if state.sync_update_open {
        let deadline = state.sync_hold_deadline.unwrap_or(now);
        if now < deadline {
            return Ok(Publication::Held { deadline });
        }
        state.sync_update_open = false;
        state.sync_hold_deadline = None;
    }
    let current = state.snapshot()?;
    if current == state.last_published {
        return Ok(Publication::Unchanged);
    }
    let patch = build_patch(state, &current)?;
    state.last_published = current;
    state.force_replace = false;
    Ok(Publication::Patch(patch))
}

fn build_patch(state: &TerminalState, current: &Snapshot) -> Result<GridPatch, EmulatorError> {
    if state.force_replace {
        return replace_patch(current);
    }
    match diff_snapshots(&state.last_published, current) {
        Some(patch) => Ok(patch),
        None => replace_patch(current),
    }
}

fn replace_patch(current: &Snapshot) -> Result<GridPatch, EmulatorError> {
    GridPatch::try_new(vec![GridOp::Replace(current.clone())]).map_err(EmulatorError::from)
}
