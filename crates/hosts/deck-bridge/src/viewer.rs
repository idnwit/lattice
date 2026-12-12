use lattice_wasm_engine::{CompiledViewer, ViewerInstance, WasmEngineError};
use lattice_wasm_runtime::{Action, RenderEnv};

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

/// Factory port producing independent WASM viewer component instances.
pub trait ViewerFactory {
    /// Instantiates one fresh viewer with no loaded state.
    fn instantiate_viewer(&self) -> Result<Box<dyn ViewerDriver>, WasmEngineError>;
}

impl ViewerFactory for CompiledViewer {
    fn instantiate_viewer(&self) -> Result<Box<dyn ViewerDriver>, WasmEngineError> {
        Ok(Box::new(CompiledViewer::instantiate(self)?))
    }
}
