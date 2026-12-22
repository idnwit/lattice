//! Dedicated runner thread for one live 1.3.0 async runner instance.
//!
//! The synchronous app-host driver never blocks a thread on the caller's
//! runtime: this thread owns both a current-thread tokio runtime and the
//! [`AsyncRunnerInstance`], and receives every synchronous operation through
//! one bounded command channel.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::JoinHandle;
use std::time::Duration;

use lattice_wasm_engine::{AsyncRunnerInstance, CompiledAsyncRunner, ProcessHost, WasmEngineError};
use lattice_wasm_runtime::{ProcessEvent, TimerGrant, TimerPort};

use crate::async_fs_provider::TokioFsProvider;
use crate::async_net_provider::TokioNetProvider;
use crate::async_policy::{PolicyFsHost, PolicyNetHost};

/// `RUNNER_CLOSE_TIMEOUT`: longest wait for provider syscalls already in
/// progress when an instance closes (WR-99).
const RUNNER_CLOSE_TIMEOUT: Duration = Duration::from_secs(1);

type Reply<T> = SyncSender<Result<T, WasmEngineError>>;

/// One synchronous transaction hook that needs no async export future.
#[derive(Clone, Copy, Debug)]
pub(super) enum Hook {
    StartSucceeded,
    StartFailed,
    FinishIntent,
    AbortIntent,
    FinishTick,
    AbortTick,
    FinishProcessEvent,
    AbortProcessEvent,
    FinishQuery,
    AbortQuery,
}

/// One command executed serially on the runner thread.
enum Command {
    Init(Vec<u8>, Reply<()>),
    InitReplay(Vec<u8>, Reply<()>),
    Load(Vec<u8>, Reply<()>),
    Intent(String, Vec<u8>, Reply<()>),
    Tick(Reply<()>),
    State(Reply<Vec<u8>>),
    StateDelta(Reply<Vec<u8>>),
    ProcessEvent(ProcessEvent, Reply<()>),
    Query(String, Vec<u8>, Reply<Vec<u8>>),
    Hook(Hook, Reply<()>),
    TakeFinishCommitted(Reply<bool>),
    IsDead(Reply<bool>),
}

/// Handle to the thread that owns one live 1.3.0/1.4.0 async runner instance.
pub(super) struct RunnerThread {
    commands: Option<SyncSender<Command>>,
    join: Option<JoinHandle<()>>,
}

struct ThreadPorts {
    process: Box<dyn ProcessHost>,
    fs: PolicyFsHost<TokioFsProvider>,
    net: PolicyNetHost<TokioNetProvider>,
    timer: Option<Arc<dyn TimerPort>>,
    timer_grant: Option<TimerGrant>,
}

impl RunnerThread {
    /// Starts the runner thread and waits for instantiation to complete on it.
    pub(super) fn spawn(
        compiled: Arc<CompiledAsyncRunner>,
        process: Box<dyn ProcessHost>,
        fs: PolicyFsHost<TokioFsProvider>,
        net: PolicyNetHost<TokioNetProvider>,
        timer: Option<Arc<dyn TimerPort>>,
        timer_grant: Option<TimerGrant>,
    ) -> Result<Self, WasmEngineError> {
        // Both channels are bounded: commands use a rendezvous slot and every
        // reply slot holds the single response for its command.
        let (commands_tx, commands_rx) = sync_channel(0);
        let (ready_tx, ready_rx) = sync_channel(1);
        let ports = ThreadPorts {
            process,
            fs,
            net,
            timer,
            timer_grant,
        };
        let join = std::thread::Builder::new()
            .name("lattice-runner-async".to_owned())
            .spawn(move || run(compiled, ports, commands_rx, ready_tx))
            .map_err(|_| WasmEngineError::Engine)?;
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                commands: Some(commands_tx),
                join: Some(join),
            }),
            Ok(Err(error)) => {
                join_exited(join);
                Err(error)
            }
            Err(_) => {
                join_exited(join);
                Err(WasmEngineError::Engine)
            }
        }
    }

    fn call<T>(&self, make: impl FnOnce(Reply<T>) -> Command) -> Result<T, WasmEngineError> {
        let (reply_tx, reply_rx) = sync_channel(1);
        let Some(commands) = &self.commands else {
            return Err(WasmEngineError::Engine);
        };
        if commands.send(make(reply_tx)).is_err() {
            return Err(WasmEngineError::Engine);
        }
        match reply_rx.recv() {
            Ok(result) => result,
            Err(_) => Err(WasmEngineError::Engine),
        }
    }

    pub(super) fn init(&self, params: &[u8]) -> Result<(), WasmEngineError> {
        let params = params.to_vec();
        self.call(|reply| Command::Init(params, reply))
    }

    pub(super) fn init_replay(&self, params: &[u8]) -> Result<(), WasmEngineError> {
        let params = params.to_vec();
        self.call(|reply| Command::InitReplay(params, reply))
    }

    pub(super) fn load(&self, state: &[u8]) -> Result<(), WasmEngineError> {
        let state = state.to_vec();
        self.call(|reply| Command::Load(state, reply))
    }

    pub(super) fn intent(&self, method: &str, payload: &[u8]) -> Result<(), WasmEngineError> {
        let method = method.to_owned();
        let payload = payload.to_vec();
        self.call(|reply| Command::Intent(method, payload, reply))
    }

    pub(super) fn tick(&self) -> Result<(), WasmEngineError> {
        self.call(Command::Tick)
    }

    pub(super) fn state(&self) -> Result<Vec<u8>, WasmEngineError> {
        self.call(Command::State)
    }

    pub(super) fn state_delta(&self) -> Result<Vec<u8>, WasmEngineError> {
        self.call(Command::StateDelta)
    }

    pub(super) fn process_event(&self, event: &ProcessEvent) -> Result<(), WasmEngineError> {
        let event = event.clone();
        self.call(|reply| Command::ProcessEvent(event, reply))
    }

    pub(super) fn query(&self, method: &str, payload: &[u8]) -> Result<Vec<u8>, WasmEngineError> {
        let method = method.to_owned();
        let payload = payload.to_vec();
        self.call(|reply| Command::Query(method, payload, reply))
    }

    pub(super) fn hook(&self, hook: Hook) -> Result<(), WasmEngineError> {
        self.call(|reply| Command::Hook(hook, reply))
    }

    pub(super) fn take_finish_committed(&self) -> bool {
        self.call(Command::TakeFinishCommitted).unwrap_or(false)
    }

    pub(super) fn is_dead(&self) -> bool {
        self.call(Command::IsDead).unwrap_or(true)
    }
}

impl Drop for RunnerThread {
    fn drop(&mut self) {
        // Closing the command channel lets the runner thread leave its loop
        // and drop the instance and runtime before join returns.
        drop(self.commands.take());
        if let Some(thread) = self.join.take()
            && thread.join().is_err()
        {
            // The runner thread panicked; nothing remains to recover on drop.
        }
    }
}

fn join_exited(thread: JoinHandle<()>) {
    if thread.join().is_err() {
        // The runner thread panicked after startup; startup already failed.
    }
}

fn send_reply<T>(reply: Reply<T>, result: Result<T, WasmEngineError>) {
    if reply.send(result).is_err() {
        // The driver dropped its receiver; the reply is intentionally discarded.
    }
}

fn run(
    compiled: Arc<CompiledAsyncRunner>,
    ports: ThreadPorts,
    commands: Receiver<Command>,
    ready: SyncSender<Result<(), WasmEngineError>>,
) {
    // This thread has no ambient tokio runtime, so it owns one exclusively.
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => {
            send_reply(ready, Err(WasmEngineError::Engine));
            return;
        }
    };
    let mut instance = match runtime.block_on(compiled.instantiate_with_timer(
        ports.process,
        ports.fs,
        ports.net,
        ports.timer,
        ports.timer_grant,
    )) {
        Ok(instance) => instance,
        Err(error) => {
            send_reply(ready, Err(error));
            return;
        }
    };
    if ready.send(Ok(())).is_err() {
        // The driver dropped while waiting for startup; scope exit drops the
        // instance before the runtime that owns its store.
        return;
    }
    while let Ok(command) = commands.recv() {
        dispatch(&runtime, &mut instance, command);
    }
    // The instance must drop before the runtime that owns its store.
    drop(instance);
    close_runtime(runtime);
}

/// Dropping a runtime waits forever for a blocking syscall that never returns.
fn close_runtime(runtime: tokio::runtime::Runtime) {
    runtime.shutdown_timeout(RUNNER_CLOSE_TIMEOUT);
}

fn dispatch(
    runtime: &tokio::runtime::Runtime,
    instance: &mut AsyncRunnerInstance,
    command: Command,
) {
    match command {
        Command::Init(params, reply) => {
            send_reply(reply, runtime.block_on(instance.init(&params)));
        }
        Command::InitReplay(params, reply) => {
            send_reply(reply, runtime.block_on(instance.init_replay(&params)));
        }
        Command::Load(state, reply) => {
            send_reply(reply, runtime.block_on(instance.load(&state)));
        }
        Command::Intent(method, payload, reply) => {
            send_reply(reply, runtime.block_on(instance.intent(&method, &payload)));
        }
        Command::Tick(reply) => {
            send_reply(reply, runtime.block_on(instance.tick()));
        }
        Command::State(reply) => {
            send_reply(reply, runtime.block_on(instance.state()));
        }
        Command::StateDelta(reply) => {
            send_reply(reply, runtime.block_on(instance.state_delta()));
        }
        Command::ProcessEvent(event, reply) => {
            send_reply(reply, runtime.block_on(instance.process_event(&event)));
        }
        Command::Query(method, payload, reply) => {
            send_reply(reply, runtime.block_on(instance.query(&method, &payload)));
        }
        Command::Hook(hook, reply) => {
            let result = match hook {
                Hook::StartSucceeded => instance.start_transaction_succeeded(),
                Hook::StartFailed => instance.start_transaction_failed(),
                Hook::FinishIntent => instance.finish_intent_transaction(),
                Hook::AbortIntent => instance.abort_intent_transaction(),
                Hook::FinishTick => instance.finish_tick_transaction(),
                Hook::AbortTick => instance.abort_tick_transaction(),
                Hook::FinishProcessEvent => instance.finish_process_event_transaction(),
                Hook::AbortProcessEvent => instance.abort_process_event_transaction(),
                Hook::FinishQuery => instance.finish_query_transaction(),
                Hook::AbortQuery => instance.abort_query_transaction(),
            };
            send_reply(reply, result);
        }
        Command::TakeFinishCommitted(reply) => {
            send_reply(reply, Ok(instance.take_finish_committed()));
        }
        Command::IsDead(reply) => {
            send_reply(reply, Ok(instance.is_dead()));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn close_abandons_a_stalled_provider_syscall_wr_99() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let (release, stalled) = sync_channel::<()>(0);
        let (started_tx, started) = sync_channel(1);
        drop(runtime.spawn_blocking(move || {
            started_tx.send(()).expect("test waits for the start");
            stalled.recv()
        }));
        started.recv().expect("blocking task started");
        let closing = Instant::now();
        close_runtime(runtime);
        assert!(
            closing.elapsed() < RUNNER_CLOSE_TIMEOUT * 10,
            "case=close-is-bounded"
        );
        drop(release);
    }
}
