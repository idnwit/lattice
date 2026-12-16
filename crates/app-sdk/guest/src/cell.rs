use std::any::Any;

#[cfg(feature = "async")]
use futures::channel::oneshot;
#[cfg(feature = "async")]
use futures::future::AbortHandle;

#[cfg(feature = "async")]
use crate::task::MAX_GUEST_SPAWNED_TASKS;

/// Error text returned when an export finds the guest state already in use.
///
/// WR-33 forbids nested and re-entrant invocations, so a correct host never
/// triggers it.
pub(crate) const STATE_BUSY: &str = "guest state is busy";

/// Error text returned when a spawned task cannot be registered.
#[cfg(feature = "async")]
pub(crate) const TASK_SCOPE_BUSY: &str = "task scope is busy";

/// Error text returned when the per-export spawned-task limit is reached.
#[cfg(feature = "async")]
pub(crate) const TASK_LIMIT: &str = "spawned task limit reached";

/// One registered spawned task: its cancellation handle and completion join.
#[cfg(feature = "async")]
pub(crate) struct TaskSlot {
    pub(crate) abort: AbortHandle,
    pub(crate) done: oneshot::Receiver<()>,
}

struct GuestInstance {
    value: Option<Box<dyn Any>>,
    busy: bool,
    #[cfg(feature = "async")]
    task_scope_active: bool,
    #[cfg(feature = "async")]
    tasks: Vec<TaskSlot>,
}

/// Single-owner slot for the one app value and task scope of a component
/// instance.
#[expect(
    clippy::disallowed_types,
    reason = "WIT exports are free functions; a component instance is single-threaded, WR-33 serializes every invocation, and this RefCell is the sole owner of guest state and task scope (decisions.md, lattice-app-guest exception)"
)]
type StateCell = std::cell::RefCell<GuestInstance>;

thread_local! {
    /// The one guest instance cell of this component instance.
    static STATE: StateCell = const {
        StateCell::new(GuestInstance {
            value: None,
            busy: false,
            #[cfg(feature = "async")]
            task_scope_active: false,
            #[cfg(feature = "async")]
            tasks: Vec::new(),
        })
    };
}

/// Runs `f` with exclusive access to the guest's one `T` value.
///
/// The cell starts empty and holds `T::default()` from its first access. A
/// cell holding another type is reset, so a module only ever sees the type
/// its export macro names.
///
/// # Errors
///
/// [`STATE_BUSY`] when an invocation is already using the value.
pub(crate) fn with_state<T, R>(f: impl FnOnce(&mut T) -> R) -> Result<R, &'static str>
where
    T: Default + 'static,
{
    STATE.with(|cell| {
        let mut instance = cell.try_borrow_mut().map_err(|_| STATE_BUSY)?;
        if instance.busy {
            return Err(STATE_BUSY);
        }
        let mut value: Box<T> = match instance.value.take().map(|value| value.downcast::<T>()) {
            Some(Ok(value)) => value,
            Some(Err(_)) | None => Box::default(),
        };
        instance.busy = true;
        let result = f(&mut value);
        instance.value = Some(value);
        instance.busy = false;
        Ok(result)
    })
}

/// Takes the guest's one `T` value out for an async export invocation.
///
/// The cell is not borrowed across await points; the caller returns the value
/// through [`put_state`] after the invocation future resolves.
///
/// # Errors
///
/// [`STATE_BUSY`] when another invocation is active.
#[cfg(feature = "async")]
pub(crate) fn take_state<T>() -> Result<Box<T>, &'static str>
where
    T: Default + 'static,
{
    STATE.with(|cell| {
        let mut instance = cell.try_borrow_mut().map_err(|_| STATE_BUSY)?;
        if instance.busy {
            return Err(STATE_BUSY);
        }
        instance.busy = true;
        let value: Box<T> = match instance.value.take().map(|value| value.downcast::<T>()) {
            Some(Ok(value)) => value,
            Some(Err(_)) | None => Box::default(),
        };
        Ok(value)
    })
}

/// Restores the guest value taken by [`take_state`].
#[cfg(feature = "async")]
pub(crate) fn put_state<T: 'static>(value: Box<T>) {
    STATE.with(|cell| {
        if let Ok(mut instance) = cell.try_borrow_mut() {
            instance.value = Some(value);
            instance.busy = false;
        }
        // A failed borrow is unreachable: the cell is never borrowed across
        // await points, and the invocation is single-owner under WR-33.
    });
}

/// Whether an export invocation is currently holding the guest value busy.
#[cfg(feature = "async")]
pub(crate) fn state_busy() -> bool {
    STATE.with(|cell| {
        cell.try_borrow()
            .map(|instance| instance.busy)
            .unwrap_or(true)
    })
}

/// Starts one export task scope.
///
/// # Errors
///
/// [`TASK_SCOPE_BUSY`] when a previous scope still owns tasks.
#[cfg(feature = "async")]
pub(crate) fn begin_task_scope() -> Result<(), &'static str> {
    STATE.with(|cell| {
        let mut instance = cell.try_borrow_mut().map_err(|_| TASK_SCOPE_BUSY)?;
        if instance.task_scope_active {
            return Err(TASK_SCOPE_BUSY);
        }
        instance
            .tasks
            .retain_mut(|slot| matches!(slot.done.try_recv(), Ok(None)));
        if !instance.tasks.is_empty() {
            return Err(TASK_SCOPE_BUSY);
        }
        instance.task_scope_active = true;
        Ok(())
    })
}

/// Registers one spawned task in the active export scope.
///
/// # Errors
///
/// [`TASK_SCOPE_BUSY`] when no export scope is active, or [`TASK_LIMIT`] when
/// `MAX_GUEST_SPAWNED_TASKS` already run in the scope.
#[cfg(feature = "async")]
pub(crate) fn register_task(slot: TaskSlot) -> Result<(), &'static str> {
    STATE.with(|cell| {
        let mut instance = cell.try_borrow_mut().map_err(|_| TASK_SCOPE_BUSY)?;
        if !instance.task_scope_active {
            return Err(TASK_SCOPE_BUSY);
        }
        instance
            .tasks
            .retain_mut(|slot| matches!(slot.done.try_recv(), Ok(None)));
        if instance.tasks.len() >= MAX_GUEST_SPAWNED_TASKS {
            return Err(TASK_LIMIT);
        }
        instance.tasks.push(slot);
        Ok(())
    })
}

/// Cancels and joins every task in the active scope, then closes the scope.
#[cfg(feature = "async")]
pub(crate) async fn finish_task_scope() {
    let slots = take_scope_tasks();
    for mut slot in slots {
        slot.abort.abort();
        // The spawned wrapper always sends completion when its future ends;
        // a dropped sender also ends the join.
        if (&mut slot.done).await.is_err() {
            // The task was cancelled with its sender dropped; join complete.
        }
    }
}

/// Cancels every task in the active scope without awaiting completion.
#[cfg(feature = "async")]
pub(crate) fn abort_task_scope() {
    let slots = take_scope_tasks();
    for slot in slots {
        slot.abort.abort();
    }
}

#[cfg(feature = "async")]
fn take_scope_tasks() -> Vec<TaskSlot> {
    STATE.with(|cell| match cell.try_borrow_mut() {
        Ok(mut instance) => {
            instance.task_scope_active = false;
            std::mem::take(&mut instance.tasks)
        }
        Err(_) => Vec::new(),
    })
}
