use crate::bounds::MX_HISTORY_TICKS;
use crate::codec::{decode_patch, decode_snapshot, encode_snapshot};
use crate::error::MetricsError;
use crate::types::{History, Patch};

/// Pure deterministic patch apply on validated [`History`] and [`Patch`] (`MXE-7`).
///
/// Runs the three steps of `16-metrics-encoding.md` in order:
/// 1. Append `patch.new_mounts()` to `mounts`.
/// 2. Append `patch.sample()` to `samples`.
/// 3. When `sample.tick() >= MX_HISTORY_TICKS`, evict samples whose tick is
///    at most `sample.tick() - MX_HISTORY_TICKS`.
///
/// The resulting [`History`] is re-validated via [`History::try_new`] so
/// any post-apply invariant violation fails cleanly (`MXE-9`).
///
/// # Errors
///
/// [`MetricsError`] when appending mounts or sample violates any validation
/// table rule.
pub fn apply_patch(history: &History, patch: &Patch) -> Result<History, MetricsError> {
    let mut mounts = history.mounts().to_vec();
    mounts.extend(patch.new_mounts().iter().cloned());

    let mut samples = history.samples().to_vec();
    let new_sample = patch.sample().clone();
    let new_tick = new_sample.tick();
    samples.push(new_sample);

    if new_tick >= MX_HISTORY_TICKS {
        let cutoff = new_tick.saturating_sub(MX_HISTORY_TICKS);
        samples.retain(|sample| sample.tick() > cutoff);
    }

    History::try_new(history.started_at(), mounts, samples)
}

/// Applies canonical snapshot and patch bytes atomically (`MXE-7`, `MXE-9`).
///
/// Both payloads are strictly decoded and validated first; the result is the
/// canonical postcard snapshot encoding of the validated post-apply history.
///
/// # Errors
///
/// Any decode, validation, or apply error.
pub fn apply_patch_bytes(state: &[u8], patch: &[u8]) -> Result<Vec<u8>, MetricsError> {
    let old = decode_snapshot(state)?;
    let patch = decode_patch(patch)?;
    let next = apply_patch(&old, &patch)?;
    Ok(encode_snapshot(&next))
}
