//! Deck-side 1.1.0 viewer host port, effect dispatch port, and per-instance
//! hosted factory.

use std::sync::Arc;

use lattice_app_package::{PackageError, SettingsSnapshot};
use lattice_wasm_engine::{
    CompiledViewerV1_1, CompiledViewerV1_2, CompiledViewerV1_3, CompiledViewerV1_4, ViewerHost,
    WasmEngineError,
};
use lattice_wasm_runtime::{EffectCall, parse_effect_call};
use lattice_workspace::InstanceId;

use crate::viewer::{ViewerDriver, ViewerFactory};

/// The viewer instance an effect came from, so the deck can gate it (EF-30).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectOrigin {
    worker: String,
    instance: InstanceId,
}

impl EffectOrigin {
    /// Names `instance` of the worker with deck id `worker`; scoped instance
    /// ids repeat across workers, so both are needed.
    pub fn new(worker: impl Into<String>, instance: InstanceId) -> Self {
        Self {
            worker: worker.into(),
            instance,
        }
    }

    /// Deck id of the instance's worker.
    pub fn worker(&self) -> &str {
        &self.worker
    }

    /// The viewing instance.
    pub const fn instance(&self) -> &InstanceId {
        &self.instance
    }
}

/// Local dispatch port for accepted viewer effects (EF-1, EF-4, EF-25).
///
/// The deck binary supplies the real dispatcher; deterministic tests supply
/// a recording fake. Implementations are shared across instances, so they
/// must be thread-safe and must not block the caller.
pub trait EffectDispatcher: Send + Sync {
    /// Dispatches one validated effect in call order (EF-28).
    ///
    /// # Errors
    ///
    /// A bounded host refusal string; the engine bounds and returns it to the
    /// guest. OS delivery outcomes stay host-local (EF-14, EF-18).
    fn dispatch(&self, origin: Option<&EffectOrigin>, effect: EffectCall) -> Result<(), String>;
}

/// Fail-closed effect dispatcher for hosts that have not wired effects.
///
/// It returns an error instead of reporting an accepted effect as `ok`
/// (EF-25); the production deck supplies its own dispatcher.
#[derive(Clone, Copy, Debug, Default)]
pub struct UnavailableEffects;

impl EffectDispatcher for UnavailableEffects {
    fn dispatch(&self, _origin: Option<&EffectOrigin>, _effect: EffectCall) -> Result<(), String> {
        Err("effects unavailable".to_owned())
    }
}

/// Deck-side [`ViewerHost`] of one 1.1.0 viewer instance.
///
/// The host caches one validated canonical `SettingsSnapshot` and returns it
/// without recomputation (ST-37, ST-38). Effect and query calls arrive only
/// after the engine validated their method, payload, bounds, and context
/// (EF-25, EF-26, WH-67); accepted effects are parsed back into an
/// [`EffectCall`] and dispatched through the injected [`EffectDispatcher`].
pub struct DeckViewerHost {
    settings_snapshot: Vec<u8>,
    effects: Arc<dyn EffectDispatcher>,
    origin: Option<EffectOrigin>,
}

impl std::fmt::Debug for DeckViewerHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeckViewerHost")
            .field("settings_snapshot_bytes", &self.settings_snapshot.len())
            .finish_non_exhaustive()
    }
}

impl DeckViewerHost {
    /// Creates one host over canonical `SettingsSnapshot` bytes and an effect
    /// dispatcher.
    ///
    /// # Errors
    ///
    /// Any [`SettingsSnapshot::decode`] validation error for the supplied
    /// bytes; the host is never created with invalid snapshot bytes.
    pub fn try_new(
        settings_snapshot: Vec<u8>,
        effects: Arc<dyn EffectDispatcher>,
    ) -> Result<Self, PackageError> {
        let snapshot = SettingsSnapshot::decode(&settings_snapshot)?;
        Ok(Self {
            settings_snapshot: snapshot.encode(),
            effects,
            origin: None,
        })
    }

    /// Records the instance whose effects this host dispatches.
    #[must_use]
    pub(crate) fn with_origin(mut self, origin: Option<EffectOrigin>) -> Self {
        self.origin = origin;
        self
    }

    /// The cached canonical `SettingsSnapshot` bytes.
    pub fn settings_snapshot_bytes(&self) -> &[u8] {
        &self.settings_snapshot
    }
}

impl ViewerHost for DeckViewerHost {
    fn settings_snapshot(&mut self) -> Vec<u8> {
        self.settings_snapshot.clone()
    }

    fn effect(&mut self, method: &str, payload: &[u8]) -> Result<(), String> {
        let effect = parse_effect_call(method, payload).map_err(str::to_owned)?;
        self.effects.dispatch(self.origin.as_ref(), effect)
    }

    fn query(&mut self, _method: &str, _payload: &[u8]) -> Result<(), String> {
        Ok(())
    }

    fn replace_settings_snapshot(&mut self, snapshot: Vec<u8>) -> bool {
        let Ok(parsed) = SettingsSnapshot::decode(&snapshot) else {
            return false;
        };
        let snapshot = parsed.encode();
        if snapshot == self.settings_snapshot {
            return false;
        }
        self.settings_snapshot = snapshot;
        true
    }
}

enum CompiledViewerKind {
    V1_1(CompiledViewerV1_1),
    V1_2(CompiledViewerV1_2),
    V1_3(CompiledViewerV1_3),
    V1_4(CompiledViewerV1_4),
}

/// Factory of 1.1.0 through 1.4.0 viewer instances sharing one compiled artifact,
/// one validated package settings snapshot, and one effect dispatcher.
pub struct HostedViewerFactory {
    compiled: CompiledViewerKind,
    settings_snapshot: Vec<u8>,
    effects: Arc<dyn EffectDispatcher>,
}

impl std::fmt::Debug for HostedViewerFactory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HostedViewerFactory(..)")
    }
}

impl HostedViewerFactory {
    /// Builds one factory over a compiled 1.1.0 viewer, its canonical
    /// `SettingsSnapshot` bytes, and the deck effect dispatcher.
    ///
    /// # Errors
    ///
    /// Any [`SettingsSnapshot::decode`] validation error for the supplied
    /// snapshot bytes.
    pub fn new(
        compiled: CompiledViewerV1_1,
        settings_snapshot: Vec<u8>,
        effects: Arc<dyn EffectDispatcher>,
    ) -> Result<Self, PackageError> {
        Self::with_compiled(
            CompiledViewerKind::V1_1(compiled),
            settings_snapshot,
            effects,
        )
    }

    /// Builds one factory over a compiled 1.2.0 viewer.
    ///
    /// # Errors
    ///
    /// Any [`SettingsSnapshot::decode`] validation error for the supplied
    /// snapshot bytes.
    pub fn new_v1_2(
        compiled: CompiledViewerV1_2,
        settings_snapshot: Vec<u8>,
        effects: Arc<dyn EffectDispatcher>,
    ) -> Result<Self, PackageError> {
        Self::with_compiled(
            CompiledViewerKind::V1_2(compiled),
            settings_snapshot,
            effects,
        )
    }

    /// Builds one factory over a compiled 1.3.0 viewer.
    ///
    /// # Errors
    ///
    /// Any [`SettingsSnapshot::decode`] validation error for the supplied
    /// snapshot bytes.
    pub fn new_v1_3(
        compiled: CompiledViewerV1_3,
        settings_snapshot: Vec<u8>,
        effects: Arc<dyn EffectDispatcher>,
    ) -> Result<Self, PackageError> {
        Self::with_compiled(
            CompiledViewerKind::V1_3(compiled),
            settings_snapshot,
            effects,
        )
    }

    /// Builds one factory over a compiled 1.4.0 viewer (WA-56).
    ///
    /// # Errors
    ///
    /// Any [`SettingsSnapshot::decode`] validation error for the supplied
    /// snapshot bytes.
    pub fn new_v1_4(
        compiled: CompiledViewerV1_4,
        settings_snapshot: Vec<u8>,
        effects: Arc<dyn EffectDispatcher>,
    ) -> Result<Self, PackageError> {
        Self::with_compiled(
            CompiledViewerKind::V1_4(compiled),
            settings_snapshot,
            effects,
        )
    }

    fn with_compiled(
        compiled: CompiledViewerKind,
        settings_snapshot: Vec<u8>,
        effects: Arc<dyn EffectDispatcher>,
    ) -> Result<Self, PackageError> {
        let snapshot = SettingsSnapshot::decode(&settings_snapshot)?;
        Ok(Self {
            compiled,
            settings_snapshot: snapshot.encode(),
            effects,
        })
    }

    /// The package's cached canonical `SettingsSnapshot` bytes.
    pub fn settings_snapshot_bytes(&self) -> &[u8] {
        &self.settings_snapshot
    }
}

impl ViewerFactory for HostedViewerFactory {
    fn instantiate_viewer(&self) -> Result<Box<dyn ViewerDriver>, WasmEngineError> {
        self.instantiate_viewer_for(None)
    }

    fn instantiate_viewer_for(
        &self,
        origin: Option<&EffectOrigin>,
    ) -> Result<Box<dyn ViewerDriver>, WasmEngineError> {
        let host =
            DeckViewerHost::try_new(self.settings_snapshot.clone(), Arc::clone(&self.effects))
                .map_err(|_| WasmEngineError::Engine)?
                .with_origin(origin.cloned());
        match &self.compiled {
            CompiledViewerKind::V1_1(compiled) => {
                let instance = compiled.instantiate(host)?;
                Ok(Box::new(instance))
            }
            CompiledViewerKind::V1_2(compiled) => {
                let instance = compiled.instantiate(host)?;
                Ok(Box::new(instance))
            }
            CompiledViewerKind::V1_3(compiled) => {
                let instance = compiled.instantiate(host)?;
                Ok(Box::new(instance))
            }
            CompiledViewerKind::V1_4(compiled) => {
                let instance = compiled.instantiate(host)?;
                Ok(Box::new(instance))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::HostedViewerFactory;

    #[test]
    fn v1_4_factory_constructor_exists() {
        let _ = HostedViewerFactory::new_v1_4;
    }
}
