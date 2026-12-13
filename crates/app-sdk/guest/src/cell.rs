use std::any::Any;

/// Error text returned when an export finds the guest state already in use.
///
/// WR-33 forbids nested and re-entrant invocations, so a correct host never
/// triggers it.
pub(crate) const STATE_BUSY: &str = "guest state is busy";

/// Single-owner slot for the one app value of a component instance.
#[expect(
    clippy::disallowed_types,
    reason = "WIT exports are free functions; a component instance is single-threaded, WR-33 serializes every invocation, and this RefCell is the sole owner of guest state (decisions.md, lattice-app-guest exception)"
)]
type StateCell = std::cell::RefCell<Option<Box<dyn Any>>>;

thread_local! {
    /// The one guest state of this component instance.
    static STATE: StateCell = const { StateCell::new(None) };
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
        let mut slot = cell.try_borrow_mut().map_err(|_| STATE_BUSY)?;
        let mut value: Box<T> = match slot.take().map(|value| value.downcast::<T>()) {
            Some(Ok(value)) => value,
            Some(Err(_)) | None => Box::default(),
        };
        let result = f(&mut value);
        *slot = Some(value);
        Ok(result)
    })
}
