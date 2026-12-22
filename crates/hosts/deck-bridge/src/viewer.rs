use std::sync::Arc;

use lattice_wasm_engine::{
    CompiledViewer, ViewerInstance, ViewerInstanceV1_1, ViewerInstanceV1_2, ViewerInstanceV1_3,
    ViewerInstanceV1_4, WasmEngineError,
};
use lattice_wasm_runtime::{Action, RenderEnv};

use crate::bridge::DeckBridge;
use crate::host::EffectOrigin;

/// Synchronous invocation port of one live viewer component instance.
///
/// Implementations must preserve the viewer world's strict serialization and
/// initial-load ordering. The production implementation is
/// [`ViewerInstance`]; deterministic tests can script this narrow boundary.
pub trait ViewerDriver {
    /// Invokes viewer `load` with canonical committed state bytes.
    fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError>;

    /// Invokes viewer `render` and returns uninterpreted tree bytes.
    fn render(&mut self, env: &RenderEnv) -> Result<Vec<u8>, WasmEngineError>;

    /// Invokes viewer `handle` with canonical input-event bytes.
    fn handle(&mut self, event: &[u8]) -> Result<Vec<Action>, WasmEngineError>;

    /// Whether this component instance is dead and refuses further calls.
    fn is_dead(&self) -> bool;

    /// Invokes 1.1.0 viewer `settings-changed` (ST-39, WR-63).
    ///
    /// Older viewers have no such export, so the default is a no-op.
    fn settings_changed(&mut self) -> Result<(), WasmEngineError> {
        Ok(())
    }

    /// The pending 1.1.0 read-only app query method and payload (WH-67).
    fn pending_query(&self) -> Option<(String, Vec<u8>)> {
        None
    }

    /// Delivers one 1.1.0 `query-result` response or failed-call `None`.
    fn query_result(
        &mut self,
        _method: &str,
        _response: Option<&[u8]>,
    ) -> Result<(), WasmEngineError> {
        Ok(())
    }

    /// Replaces the cached settings snapshot; returns whether bytes changed.
    fn replace_settings_snapshot(&mut self, _snapshot: Vec<u8>) -> bool {
        false
    }
}

impl ViewerDriver for ViewerInstance {
    fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError> {
        ViewerInstance::load(self, state)
    }

    fn render(&mut self, env: &RenderEnv) -> Result<Vec<u8>, WasmEngineError> {
        ViewerInstance::render(self, env)
    }

    fn handle(&mut self, event: &[u8]) -> Result<Vec<Action>, WasmEngineError> {
        ViewerInstance::handle(self, event)
    }

    fn is_dead(&self) -> bool {
        ViewerInstance::is_dead(self)
    }
}

impl ViewerDriver for ViewerInstanceV1_1 {
    fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError> {
        ViewerInstanceV1_1::load(self, state)
    }

    fn render(&mut self, env: &RenderEnv) -> Result<Vec<u8>, WasmEngineError> {
        ViewerInstanceV1_1::render(self, env)
    }

    fn handle(&mut self, event: &[u8]) -> Result<Vec<Action>, WasmEngineError> {
        ViewerInstanceV1_1::handle(self, event)
    }

    fn is_dead(&self) -> bool {
        ViewerInstanceV1_1::is_dead(self)
    }

    fn settings_changed(&mut self) -> Result<(), WasmEngineError> {
        ViewerInstanceV1_1::settings_changed(self)
    }

    fn pending_query(&self) -> Option<(String, Vec<u8>)> {
        ViewerInstanceV1_1::pending_query(self)
            .map(|(method, payload)| (method.to_owned(), payload.to_vec()))
    }

    fn query_result(
        &mut self,
        method: &str,
        response: Option<&[u8]>,
    ) -> Result<(), WasmEngineError> {
        ViewerInstanceV1_1::query_result(self, method, response)
    }

    fn replace_settings_snapshot(&mut self, snapshot: Vec<u8>) -> bool {
        ViewerInstanceV1_1::replace_settings_snapshot(self, snapshot)
    }
}

impl ViewerDriver for ViewerInstanceV1_2 {
    fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError> {
        ViewerInstanceV1_2::load(self, state)
    }

    fn render(&mut self, env: &RenderEnv) -> Result<Vec<u8>, WasmEngineError> {
        ViewerInstanceV1_2::render(self, env)
    }

    fn handle(&mut self, event: &[u8]) -> Result<Vec<Action>, WasmEngineError> {
        ViewerInstanceV1_2::handle(self, event)
    }

    fn is_dead(&self) -> bool {
        ViewerInstanceV1_2::is_dead(self)
    }

    fn settings_changed(&mut self) -> Result<(), WasmEngineError> {
        ViewerInstanceV1_2::settings_changed(self)
    }

    fn pending_query(&self) -> Option<(String, Vec<u8>)> {
        ViewerInstanceV1_2::pending_query(self)
            .map(|(method, payload)| (method.to_owned(), payload.to_vec()))
    }

    fn query_result(
        &mut self,
        method: &str,
        response: Option<&[u8]>,
    ) -> Result<(), WasmEngineError> {
        ViewerInstanceV1_2::query_result(self, method, response)
    }

    fn replace_settings_snapshot(&mut self, snapshot: Vec<u8>) -> bool {
        ViewerInstanceV1_2::replace_settings_snapshot(self, snapshot)
    }
}

impl ViewerDriver for ViewerInstanceV1_3 {
    fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError> {
        ViewerInstanceV1_3::load(self, state)
    }

    fn render(&mut self, env: &RenderEnv) -> Result<Vec<u8>, WasmEngineError> {
        ViewerInstanceV1_3::render(self, env)
    }

    fn handle(&mut self, event: &[u8]) -> Result<Vec<Action>, WasmEngineError> {
        ViewerInstanceV1_3::handle(self, event)
    }

    fn is_dead(&self) -> bool {
        ViewerInstanceV1_3::is_dead(self)
    }

    fn settings_changed(&mut self) -> Result<(), WasmEngineError> {
        ViewerInstanceV1_3::settings_changed(self)
    }

    fn pending_query(&self) -> Option<(String, Vec<u8>)> {
        ViewerInstanceV1_3::pending_query(self)
            .map(|(method, payload)| (method.to_owned(), payload.to_vec()))
    }

    fn query_result(
        &mut self,
        method: &str,
        response: Option<&[u8]>,
    ) -> Result<(), WasmEngineError> {
        ViewerInstanceV1_3::query_result(self, method, response)
    }

    fn replace_settings_snapshot(&mut self, snapshot: Vec<u8>) -> bool {
        ViewerInstanceV1_3::replace_settings_snapshot(self, snapshot)
    }
}

impl ViewerDriver for ViewerInstanceV1_4 {
    fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError> {
        ViewerInstanceV1_4::load(self, state)
    }

    fn render(&mut self, env: &RenderEnv) -> Result<Vec<u8>, WasmEngineError> {
        ViewerInstanceV1_4::render(self, env)
    }

    fn handle(&mut self, event: &[u8]) -> Result<Vec<Action>, WasmEngineError> {
        ViewerInstanceV1_4::handle(self, event)
    }

    fn is_dead(&self) -> bool {
        ViewerInstanceV1_4::is_dead(self)
    }

    fn settings_changed(&mut self) -> Result<(), WasmEngineError> {
        ViewerInstanceV1_4::settings_changed(self)
    }

    fn pending_query(&self) -> Option<(String, Vec<u8>)> {
        ViewerInstanceV1_4::pending_query(self)
            .map(|(method, payload)| (method.to_owned(), payload.to_vec()))
    }

    fn query_result(
        &mut self,
        method: &str,
        response: Option<&[u8]>,
    ) -> Result<(), WasmEngineError> {
        ViewerInstanceV1_4::query_result(self, method, response)
    }

    fn replace_settings_snapshot(&mut self, snapshot: Vec<u8>) -> bool {
        ViewerInstanceV1_4::replace_settings_snapshot(self, snapshot)
    }
}

/// Factory port producing independent WASM viewer component instances.
pub trait ViewerFactory {
    /// Instantiates one fresh viewer with no loaded state.
    fn instantiate_viewer(&self) -> Result<Box<dyn ViewerDriver>, WasmEngineError>;

    /// Instantiates one viewer whose effects carry `origin`; a factory whose
    /// viewers have no effects ignores it.
    ///
    /// # Errors
    ///
    /// Those of [`Self::instantiate_viewer`].
    fn instantiate_viewer_for(
        &self,
        _origin: Option<&EffectOrigin>,
    ) -> Result<Box<dyn ViewerDriver>, WasmEngineError> {
        self.instantiate_viewer()
    }
}

impl ViewerFactory for CompiledViewer {
    fn instantiate_viewer(&self) -> Result<Box<dyn ViewerDriver>, WasmEngineError> {
        Ok(Box::new(CompiledViewer::instantiate(self)?))
    }
}

/// A factory whose viewers all carry one effect origin.
struct FromOrigin {
    factory: Arc<dyn ViewerFactory>,
    origin: EffectOrigin,
}

impl ViewerFactory for FromOrigin {
    fn instantiate_viewer(&self) -> Result<Box<dyn ViewerDriver>, WasmEngineError> {
        self.factory.instantiate_viewer_for(Some(&self.origin))
    }
}

impl DeckBridge {
    /// Names the worker of this instance, so its effects carry their origin;
    /// without it the deck drops its clipboard writes (EF-30).
    #[must_use]
    #[expect(
        clippy::arc_with_non_send_sync,
        reason = "the bridge holds its factory as an Arc and stays on the deck owner thread"
    )]
    pub fn with_effect_worker(mut self, worker: &str) -> Self {
        let origin = EffectOrigin::new(worker, self.iid.clone());
        let factory = Arc::clone(&self.viewer_factory);
        self.viewer_factory = Arc::new(FromOrigin { factory, origin });
        self
    }
}
