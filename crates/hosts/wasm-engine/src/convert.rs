//! Conversions between the contract crate's canonical process records and
//! wasmtime's generated WIT boundary types.

use lattice_wasm_runtime as runtime;

use crate::bindings::runner_bindings_v1_1::lattice::app::types as wit;

fn proc_ref(proc: runtime::ProcRef) -> wit::ProcRef {
    wit::ProcRef {
        proc: proc.proc(),
        epoch: proc.epoch(),
    }
}

fn size(size: runtime::Size) -> wit::Size {
    wit::Size {
        cols: size.cols(),
        rows: size.rows(),
    }
}

fn exit_status(status: runtime::ExitStatus) -> wit::ExitStatus {
    match status {
        runtime::ExitStatus::Code(code) => wit::ExitStatus::Code(code),
        runtime::ExitStatus::Signal(signal) => wit::ExitStatus::Signal(signal),
    }
}

pub(crate) fn process_event(event: &runtime::ProcessEvent) -> wit::ProcEvent {
    match event {
        runtime::ProcessEvent::Output(output) => wit::ProcEvent::Output(wit::ProcOutput {
            proc: proc_ref(output.proc()),
            bytes: output.bytes().to_vec(),
        }),
        runtime::ProcessEvent::Exit(exit) => wit::ProcEvent::Exit(wit::ProcExit {
            proc: proc_ref(exit.proc()),
            status: exit_status(exit.status()),
        }),
        runtime::ProcessEvent::Resize(resize) => wit::ProcEvent::Resize(wit::ProcResize {
            proc: proc_ref(resize.proc()),
            size: size(resize.size()),
        }),
        runtime::ProcessEvent::Gap => wit::ProcEvent::Gap,
    }
}

pub(crate) fn process_event_v1_2(
    event: &runtime::ProcessEvent,
) -> crate::bindings::runner_bindings_v1_2::lattice::app::types::ProcEvent {
    use crate::bindings::runner_bindings_v1_2::lattice::app::types as wit;
    match event {
        runtime::ProcessEvent::Output(output) => wit::ProcEvent::Output(wit::ProcOutput {
            proc: wit::ProcRef {
                proc: output.proc().proc(),
                epoch: output.proc().epoch(),
            },
            bytes: output.bytes().to_vec(),
        }),
        runtime::ProcessEvent::Exit(exit) => wit::ProcEvent::Exit(wit::ProcExit {
            proc: wit::ProcRef {
                proc: exit.proc().proc(),
                epoch: exit.proc().epoch(),
            },
            status: match exit.status() {
                runtime::ExitStatus::Code(code) => wit::ExitStatus::Code(code),
                runtime::ExitStatus::Signal(signal) => wit::ExitStatus::Signal(signal),
            },
        }),
        runtime::ProcessEvent::Resize(resize) => wit::ProcEvent::Resize(wit::ProcResize {
            proc: wit::ProcRef {
                proc: resize.proc().proc(),
                epoch: resize.proc().epoch(),
            },
            size: wit::Size {
                cols: resize.size().cols(),
                rows: resize.size().rows(),
            },
        }),
        runtime::ProcessEvent::Gap => wit::ProcEvent::Gap,
    }
}
