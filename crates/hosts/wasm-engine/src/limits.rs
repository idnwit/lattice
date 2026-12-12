use lattice_wasm_runtime::{MAX_CALL_FUEL, MAX_CALL_TIME_MS, MAX_GUEST_MEMORY_BYTES};

/// Resource limits enforced on every component instance of one engine.
///
/// [`EngineLimits::default`] is exactly the WR-23 production configuration:
/// `MAX_GUEST_MEMORY_BYTES` per instance, `MAX_CALL_FUEL` per invocation,
/// and the `MAX_CALL_TIME_MS` wall-clock backstop. The struct exists so
/// tests and embedding harnesses can run smaller budgets without touching
/// production policy; production hosts use the defaults. `WasmEngine::new`
/// clamps every larger caller-supplied value to the spec maximum so
/// configuration can tighten but never weaken WR-23.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EngineLimits {
    /// Largest linear memory of one component instance in bytes.
    pub memory_bytes: usize,
    /// Deterministic fuel budget reset before every invocation (WR-25).
    pub call_fuel: u64,
    /// Wall-clock backstop of one invocation in milliseconds.
    pub call_time_ms: u64,
}

impl EngineLimits {
    /// Returns these limits clamped to the immutable WR-23 production
    /// maxima. Smaller budgets are intentional for tests and embedding
    /// harnesses, but no caller-supplied value may weaken the sandbox.
    pub(crate) const fn clamped_to_spec_maxima(self) -> Self {
        Self {
            memory_bytes: if self.memory_bytes > MAX_GUEST_MEMORY_BYTES {
                MAX_GUEST_MEMORY_BYTES
            } else {
                self.memory_bytes
            },
            call_fuel: if self.call_fuel > MAX_CALL_FUEL {
                MAX_CALL_FUEL
            } else {
                self.call_fuel
            },
            call_time_ms: if self.call_time_ms > MAX_CALL_TIME_MS {
                MAX_CALL_TIME_MS
            } else {
                self.call_time_ms
            },
        }
    }
}

impl Default for EngineLimits {
    fn default() -> Self {
        Self {
            memory_bytes: MAX_GUEST_MEMORY_BYTES,
            call_fuel: MAX_CALL_FUEL,
            call_time_ms: MAX_CALL_TIME_MS,
        }
    }
}

/// Epoch tick interval of the engine's interruption thread in milliseconds.
///
/// The wall-clock backstop is host hardening, so approximate deadlines are
/// acceptable: one invocation is interrupted after at most `call_time_ms`
/// plus one tick of slack. Five milliseconds keeps the idle cost of the
/// ticker negligible while making the backstop accurate enough for a
/// one-second production budget.
pub(crate) const EPOCH_TICK_MS: u64 = 5;

/// Epoch ticks armed before one invocation for `call_time_ms`.
pub(crate) fn epoch_deadline_ticks(call_time_ms: u64) -> u64 {
    call_time_ms.div_ceil(EPOCH_TICK_MS).saturating_add(1)
}
