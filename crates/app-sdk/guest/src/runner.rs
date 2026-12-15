use std::fmt::Display;
use std::marker::PhantomData;

use lattice_sync_state::{Node, encode_node};

use crate::abi::runner::Guest;
use crate::cell::with_state;
use crate::process::ProcEvent;

/// Worker-side app logic exported as the `runner` world.
///
/// The SDK keeps exactly one value per component instance, created with
/// [`Default`] before the first export runs. The host invokes `init` or
/// `load` first, then `intent` and `state` in serialized order (WR-41,
/// WR-33).
pub trait Runner: Default + 'static {
    /// App-owned error whose display text becomes the guest error string.
    type Error: Display;

    /// Initializes a new instance from create parameters (WA-17).
    ///
    /// # Errors
    ///
    /// An app error fails the initialization transaction.
    fn init(&mut self, params: &[u8]) -> Result<(), Self::Error>;

    /// Restores committed canonical state bytes (WR-42).
    ///
    /// # Errors
    ///
    /// An app error fails the recovery transaction; the value must stay
    /// unchanged.
    fn load(&mut self, state: &[u8]) -> Result<(), Self::Error>;

    /// Applies one intent: the final action segment and its payload (WA-10).
    ///
    /// # Errors
    ///
    /// An app error must leave the state unchanged (WH-13).
    fn intent(&mut self, method: &str, payload: &[u8]) -> Result<(), Self::Error>;

    /// The complete root state node; the SDK encodes it canonically (WR-31).
    fn state(&self) -> Node;

    /// Optional exact 1.1.0 state-delta bytes after `state` (WH-51).
    ///
    /// Empty bytes select the WH-10 root `set` commit.
    fn state_delta(&self) -> Vec<u8> {
        Vec::new()
    }

    /// Handles one typed 1.1.0 process event (WH-55).
    ///
    /// # Errors
    ///
    /// An app error leaves committed state unchanged.
    fn process_event(&mut self, _event: &ProcEvent) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Handles one 1.1.0 read-only app query (WH-64).
    ///
    /// # Errors
    ///
    /// An app error resets the query call without a response.
    fn query(&mut self, _method: &str, _payload: &[u8]) -> Result<Vec<u8>, Self::Error> {
        Ok(Vec::new())
    }
}

/// `Guest` implementation of the runner world for app type `R`.
#[doc(hidden)]
pub struct RunnerExport<R>(PhantomData<R>);

impl<R: Runner> Guest for RunnerExport<R> {
    fn init(params: Vec<u8>) -> Result<(), String> {
        with_state(|runner: &mut R| runner.init(&params).map_err(|error| error.to_string()))?
    }

    fn load(bytes: Vec<u8>) -> Result<(), String> {
        with_state(|runner: &mut R| runner.load(&bytes).map_err(|error| error.to_string()))?
    }

    fn intent(method: String, payload: Vec<u8>) -> Result<(), String> {
        with_state(|runner: &mut R| {
            runner
                .intent(&method, &payload)
                .map_err(|error| error.to_string())
        })?
    }

    fn state() -> Vec<u8> {
        // A busy cell yields empty bytes, which the host rejects as
        // `invalid-encoding`; WR-33 makes it unreachable.
        with_state(|runner: &mut R| encode_node(&runner.state())).unwrap_or_default()
    }
}
