//! Runtime construction failures.

use lattice_app_host::AppHostError;
use thiserror::Error;

/// Failure to build a [`crate::WorkerRuntime`].
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum RuntimeError {
    /// The app host failed to register `/instances`, `/workspace`, or
    /// `/projects`.
    #[error("app host failure: {0}")]
    Host(#[from] AppHostError),
    /// The random source failed to draw a stream incarnation (SP-73).
    #[error("the random source failed")]
    Entropy,
    /// The loaded workspace store tree does not parse into the typed
    /// workspace model. Unreachable past `WorkspaceStore::load`, which
    /// validates the whole tree; the variant exists so construction never
    /// silently discards a store (WST-6).
    #[error("the workspace store tree does not parse")]
    WorkspaceTree,
    /// The process daemon socket was unreachable or its handshake or startup
    /// journal read failed (LD-28).
    #[error("process daemon unavailable: {0}")]
    Proc(String),
    /// The wasmtime engine rejected its configuration or reported a
    /// host-side classification, bounded to non-guest diagnostic detail.
    #[error("wasm engine unavailable: {0}")]
    Engine(String),
}

impl From<lattice_wasm_engine::WasmEngineError> for RuntimeError {
    fn from(error: lattice_wasm_engine::WasmEngineError) -> Self {
        Self::Engine(engine_diagnostic(&error))
    }
}

fn engine_diagnostic(error: &lattice_wasm_engine::WasmEngineError) -> String {
    use lattice_wasm_engine::WasmEngineError as EngineError;
    match error {
        // Guest-authored app-error strings stay out of host startup errors.
        EngineError::AppError(_) => error.code().to_owned(),
        EngineError::ForbiddenImport { name } => format!("{}: {name}", error.code()),
        EngineError::WrongWorld { world, detail } => {
            format!("{}: {world}: {detail}", error.code())
        }
        EngineError::Process(cause) => format!("{}: {cause}", error.code()),
        _ => format!("{}: {error}", error.code()),
    }
}

impl RuntimeError {
    /// Stable machine-readable code for logs.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Host(error) => error.code(),
            Self::Entropy => "app_runtime.entropy",
            Self::WorkspaceTree => "app_runtime.workspace_tree",
            Self::Proc(_) => "latticed.proc",
            Self::Engine(_) => "app_runtime.engine",
        }
    }
}

#[cfg(test)]
mod tests {
    use lattice_app_host::AppHostError;

    use super::RuntimeError;

    #[test]
    fn codes_are_stable() {
        assert_eq!(RuntimeError::Entropy.code(), "app_runtime.entropy");
        let host = AppHostError::ReservedStream {
            name: "/instances".to_owned(),
        };
        assert_eq!(RuntimeError::from(host).code(), "app_host.reserved_stream");
        assert_eq!(
            RuntimeError::Engine("wasm_engine.engine".to_owned()).code(),
            "app_runtime.engine"
        );
    }

    #[test]
    fn engine_error_preserves_safe_diagnostic_detail() {
        use lattice_wasm_engine::WasmEngineError;

        let forbidden = RuntimeError::from(WasmEngineError::ForbiddenImport {
            name: "wasi".to_owned(),
        });
        assert_eq!(forbidden.code(), "app_runtime.engine");
        assert!(
            forbidden
                .to_string()
                .contains("wasm_engine.forbidden_import"),
            "case=classification error={forbidden:?}"
        );
        assert!(forbidden.to_string().contains("wasi"), "case=detail");

        let guest = RuntimeError::from(WasmEngineError::AppError("guest-secret".to_owned()));
        assert!(
            guest.to_string().contains("app-error"),
            "case=guest-classification error={guest:?}"
        );
        assert!(
            !guest.to_string().contains("guest-secret"),
            "case=guest-data-hidden error={guest:?}"
        );
    }
}
