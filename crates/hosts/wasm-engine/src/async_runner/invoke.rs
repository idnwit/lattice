//! Cancellation-safe invocation plumbing shared by async runner exports.

use super::*;

/// Cancellation guard for one in-flight export future.
///
/// Dropping the export future before resolution drops the detached store
/// (cancelling pending work and closing handles) and marks this instance dead
/// so later calls fail closed with `dead`.
struct InvocationCancelGuard<'a> {
    order: &'a mut RunnerInvocationOrder,
    dead: &'a mut bool,
    armed: bool,
}

impl Drop for InvocationCancelGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            *self.dead = true;
            self.order.mark_dead();
        }
    }
}

impl AsyncRunnerInstance {
    pub(super) async fn invoke<R: Send + 'static>(
        &mut self,
        kind: CallKind,
        call: impl for<'a> FnOnce(&'a RunnerBindings, AccessorState<'a>) -> CallFuture<'a, R>,
    ) -> Result<R, WasmEngineError> {
        let limits = self.limits;
        let timeout_ms = limits.call_time_ms.max(1);
        let Self {
            store: store_slot,
            bindings,
            order,
            dead,
            ..
        } = self;
        let Some(store_ref) = store_slot.as_mut() else {
            return Err(WasmEngineError::Dead);
        };
        arm_invocation(store_ref, limits)?;
        store_ref.data_mut().call_kind = kind;
        let mut store = store_slot.take().ok_or(WasmEngineError::Engine)?;
        let bindings = &*bindings;
        let mut guard = InvocationCancelGuard {
            order: &mut *order,
            dead: &mut *dead,
            armed: true,
        };
        let outcome = {
            let future = store.run_concurrent(async |accessor| call(bindings, accessor).await);
            tokio::time::timeout(Duration::from_millis(timeout_ms), future).await
        };
        guard.armed = false;
        drop(guard);
        match outcome {
            Ok(Ok(Ok(value))) => {
                store.data_mut().call_kind = CallKind::Idle;
                *store_slot = Some(store);
                Ok(value)
            }
            Ok(Ok(Err(_))) | Ok(Err(_)) | Err(_) => {
                // The detached store drops here, cancelling pending guest and
                // host futures and closing resource-table handles.
                drop(store);
                *dead = true;
                order.mark_dead();
                Err(WasmEngineError::Trap)
            }
        }
    }

    pub(super) fn check_alive(&self) -> Result<(), WasmEngineError> {
        if self.dead {
            Err(WasmEngineError::Dead)
        } else {
            Ok(())
        }
    }

    pub(super) fn finish(
        &mut self,
        export: RunnerExport,
        completion: RunnerCompletion,
    ) -> Result<(), WasmEngineError> {
        self.order.finish(export, completion)?;
        Ok(())
    }

    pub(super) fn fail_dead(&mut self, error: WasmEngineError) -> WasmEngineError {
        self.dead = true;
        self.order.mark_dead();
        if let Some(store) = self.store.as_mut() {
            store.data_mut().abort_process_transaction();
        }
        // Dropping the store cancels any pending guest/host async tasks.
        self.store.take();
        error
    }

    pub(super) fn abort_process_transaction(&mut self) {
        if let Some(store) = self.store.as_mut() {
            store.data_mut().abort_process_transaction();
        }
    }

    pub(super) fn begin_process_transaction(&mut self, mode: ProcessTransactionMode) {
        if let Some(store) = self.store.as_mut() {
            store.data_mut().begin_process_transaction(mode);
        }
    }

    pub(super) fn reserve_process_input(&mut self) {
        if let Some(store) = self.store.as_mut() {
            store.data_mut().reserve_process_input();
        }
    }

    pub(super) fn process_transaction_active(&self) -> bool {
        self.store
            .as_ref()
            .is_some_and(|store| store.data().process_tx.is_some())
    }

    pub(super) fn complete_unit(
        &mut self,
        export: RunnerExport,
        result: Result<Result<(), String>, WasmEngineError>,
    ) -> Result<(), WasmEngineError> {
        match result {
            Err(error) => Err(error),
            Ok(Ok(())) => {
                self.finish(export, RunnerCompletion::Success)?;
                Ok(())
            }
            Ok(Err(guest_error)) => Err(self.complete_guest_error(export, guest_error)),
        }
    }

    pub(super) fn complete_guest_error(
        &mut self,
        export: RunnerExport,
        guest_error: String,
    ) -> WasmEngineError {
        self.abort_process_transaction();
        match validate_guest_error(&guest_error) {
            Ok(()) => match self.finish(export, RunnerCompletion::AppError) {
                Ok(()) => WasmEngineError::AppError(guest_error),
                Err(error) => error,
            },
            Err(_) => self.fail_dead(WasmEngineError::InvalidEncoding),
        }
    }
}

pub(super) fn convert_process_event_v1_4(
    event: &ProcessEvent,
) -> runner_bindings_v1_4::lattice::app::types::ProcEvent {
    use runner_bindings_v1_4::lattice::app::types as wit;
    match event {
        ProcessEvent::Output(output) => wit::ProcEvent::Output(wit::ProcOutput {
            proc: wit::ProcRef {
                proc: output.proc().proc(),
                epoch: output.proc().epoch(),
            },
            bytes: output.bytes().to_vec(),
        }),
        ProcessEvent::Exit(exit) => wit::ProcEvent::Exit(wit::ProcExit {
            proc: wit::ProcRef {
                proc: exit.proc().proc(),
                epoch: exit.proc().epoch(),
            },
            status: match exit.status() {
                lattice_wasm_runtime::ExitStatus::Code(code) => wit::ExitStatus::Code(code),
                lattice_wasm_runtime::ExitStatus::Signal(signal) => wit::ExitStatus::Signal(signal),
            },
        }),
        ProcessEvent::Resize(resize) => wit::ProcEvent::Resize(wit::ProcResize {
            proc: wit::ProcRef {
                proc: resize.proc().proc(),
                epoch: resize.proc().epoch(),
            },
            size: wit::Size {
                cols: resize.size().cols(),
                rows: resize.size().rows(),
            },
        }),
        ProcessEvent::Gap => wit::ProcEvent::Gap,
    }
}

pub(super) fn convert_process_event(
    event: &ProcessEvent,
) -> runner_bindings_v1_3::lattice::app::types::ProcEvent {
    use runner_bindings_v1_3::lattice::app::types as wit;
    match event {
        ProcessEvent::Output(output) => wit::ProcEvent::Output(wit::ProcOutput {
            proc: wit::ProcRef {
                proc: output.proc().proc(),
                epoch: output.proc().epoch(),
            },
            bytes: output.bytes().to_vec(),
        }),
        ProcessEvent::Exit(exit) => wit::ProcEvent::Exit(wit::ProcExit {
            proc: wit::ProcRef {
                proc: exit.proc().proc(),
                epoch: exit.proc().epoch(),
            },
            status: match exit.status() {
                lattice_wasm_runtime::ExitStatus::Code(code) => wit::ExitStatus::Code(code),
                lattice_wasm_runtime::ExitStatus::Signal(signal) => wit::ExitStatus::Signal(signal),
            },
        }),
        ProcessEvent::Resize(resize) => wit::ProcEvent::Resize(wit::ProcResize {
            proc: wit::ProcRef {
                proc: resize.proc().proc(),
                epoch: resize.proc().epoch(),
            },
            size: wit::Size {
                cols: resize.size().cols(),
                rows: resize.size().rows(),
            },
        }),
        ProcessEvent::Gap => wit::ProcEvent::Gap,
    }
}
