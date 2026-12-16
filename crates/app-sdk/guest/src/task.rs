//! Guest task spawning backed by `wit-bindgen` async-spawn
//! (`docs/specs/app_sdk/15-wasm-runtime-spawn.md`).

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use futures::channel::oneshot;
use futures::future::{AbortHandle, Abortable};

use crate::cell::{self, TASK_LIMIT, TASK_SCOPE_BUSY, TaskSlot};

/// Largest live spawned tasks in one export scope (SPAWN-3).
pub const MAX_GUEST_SPAWNED_TASKS: usize = 16;

/// Failure of [`spawn`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpawnError {
    /// `spawn` was called outside an active async export scope.
    NoActiveExport,
    /// The per-export spawned task bound was reached.
    LimitReached,
}

impl SpawnError {
    /// Stable machine-readable code.
    pub const fn code(self) -> &'static str {
        match self {
            Self::NoActiveExport => "spawn.no_active_export",
            Self::LimitReached => "spawn.limit_reached",
        }
    }
}

impl fmt::Display for SpawnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for SpawnError {}

/// Handle to a spawned guest task.
///
/// Awaiting it yields the task output, or `None` when the task was cancelled.
/// Dropping the handle detaches nothing beyond the export scope: all tasks
/// are cancelled and joined when the active export ends (SPAWN-4).
pub struct JoinHandle<T> {
    inner: wit_bindgen::JoinHandle<Option<T>>,
    abort: AbortHandle,
}

impl<T> JoinHandle<T> {
    /// Requests cancellation of the task.
    pub fn cancel(&mut self) {
        self.abort.abort();
    }
}

impl<T> Future for JoinHandle<T> {
    type Output = Option<T>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<T>> {
        match Pin::new(&mut self.inner).poll(cx) {
            Poll::Ready(Some(Some(value))) => Poll::Ready(Some(value)),
            Poll::Ready(_) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

/// Spawns `future` to run concurrently with the active async export.
///
/// # Errors
///
/// [`SpawnError::NoActiveExport`] outside an async export invocation, or
/// [`SpawnError::LimitReached`] at `MAX_GUEST_SPAWNED_TASKS`.
pub fn spawn<T: 'static>(
    future: impl Future<Output = T> + 'static,
) -> Result<JoinHandle<T>, SpawnError> {
    let (abort, registration) = AbortHandle::new_pair();
    let (done_tx, done_rx) = oneshot::channel();
    let slot = TaskSlot {
        abort: abort.clone(),
        done: done_rx,
    };
    if let Err(error) = cell::register_task(slot) {
        return Err(if error == TASK_LIMIT {
            SpawnError::LimitReached
        } else {
            debug_assert_eq!(error, TASK_SCOPE_BUSY);
            SpawnError::NoActiveExport
        });
    }
    let inner = wit_bindgen::spawn_local(async move {
        let result = Abortable::new(future, registration).await.ok();
        // Completion is only observed by the export scope; a closed receiver
        // means the scope was cancelled or dropped.
        if done_tx.send(()).is_err() {
            // The scope already dropped this task's join receiver.
        }
        result
    });
    Ok(JoinHandle { inner, abort })
}

/// Cooperatively yields the active guest task to the component-model
/// executor.
pub async fn yield_now() {
    wit_bindgen::yield_async().await;
}

/// Runs one export future inside its task scope and cancels/joins remaining
/// spawned tasks when it ends (SPAWN-4, SPAWN-5).
pub(crate) async fn run_export<T>(future: impl Future<Output = T>) -> Result<T, &'static str> {
    cell::begin_task_scope()?;
    let guard = ScopeGuard;
    let output = future.await;
    cell::finish_task_scope().await;
    std::mem::forget(guard);
    Ok(output)
}

struct ScopeGuard;

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        cell::abort_task_scope();
    }
}
