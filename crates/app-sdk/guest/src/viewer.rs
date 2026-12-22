use std::fmt::Display;
use std::marker::PhantomData;

use lattice_input_events::{InputEventRecord, decode_event};
use lattice_view_tree::{ViewTree, encode_tree};

use crate::abi::viewer::{self as wit, Guest};
use crate::cell::with_state;

/// Guest error text for event bytes that fail the input-event contract.
pub const INVALID_INPUT_EVENT: &str = "invalid input event";

/// Deck-side app logic exported as the `viewer` world.
///
/// The SDK keeps exactly one value per component instance, created with
/// [`Default`] before the first export runs. Viewer exports are pure
/// (WR-7): they perform no I/O beyond the declared host calls of WR-62. The
/// value itself holds viewer-local state, which `load`, `handle`, and
/// `query_result` may change.
pub trait Viewer: Default + 'static {
    /// App-owned error whose display text becomes the guest error string.
    type Error: Display;

    /// Replaces the shown state with committed canonical state bytes (WR-31).
    ///
    /// # Errors
    ///
    /// An app error keeps the previous value; the host shows a failed
    /// placeholder (WR-49).
    fn load(&mut self, state: &[u8]) -> Result<(), Self::Error>;

    /// The view tree for one render environment; the SDK encodes it.
    fn render(&self, env: &RenderEnv) -> ViewTree;

    /// Translates one decoded input event into actions, in send order (WR-46).
    ///
    /// # Errors
    ///
    /// An app error is a viewer app-error (WR-27).
    fn handle(&self, _event: &InputEventRecord) -> Result<Vec<Action>, Self::Error> {
        Ok(Vec::new())
    }

    /// [`Viewer::handle`] for a viewer whose input changes its local state.
    /// Every export calls this; override one of the two.
    ///
    /// # Errors
    ///
    /// An app error is a viewer app-error (WR-27).
    fn handle_mut(&mut self, event: &InputEventRecord) -> Result<Vec<Action>, Self::Error> {
        self.handle(event)
    }

    /// Refreshes cached settings after `load` or a snapshot change (ST-39).
    ///
    /// # Errors
    ///
    /// An app error follows viewer failure policy (WR-49, WR-70).
    fn settings_changed(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Processes one 1.1.0 query response delivered by the deck (WH-68).
    ///
    /// # Errors
    ///
    /// An app error follows viewer failure policy.
    fn query_result(&mut self, _method: &str, _response: Option<&[u8]>) -> Result<(), Self::Error> {
        Ok(())
    }
}

/// The render environment of one `render` call (WA-6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderEnv {
    instance: String,
    project: Option<String>,
    focused_instance: Option<String>,
    focused_project: Option<String>,
}

impl RenderEnv {
    /// The ID-25 identity of the instance being rendered.
    pub fn instance(&self) -> &str {
        &self.instance
    }

    /// The optional ID-25 project binding of the instance being rendered.
    pub fn project(&self) -> Option<&str> {
        self.project.as_deref()
    }

    /// The optional ID-25 instance in the deck-local focus context.
    pub fn focused_instance(&self) -> Option<&str> {
        self.focused_instance.as_deref()
    }

    /// The optional ID-25 project in the deck-local focus context.
    pub fn focused_project(&self) -> Option<&str> {
        self.focused_project.as_deref()
    }
}

impl From<wit::RenderEnv> for RenderEnv {
    fn from(env: wit::RenderEnv) -> Self {
        Self {
            instance: env.instance,
            project: env.project,
            focused_instance: env.focused_instance,
            focused_project: env.focused_project,
        }
    }
}

impl From<crate::abi::v1_1::viewer_v1_1::RenderEnv> for RenderEnv {
    fn from(env: crate::abi::v1_1::viewer_v1_1::RenderEnv) -> Self {
        Self {
            instance: env.instance,
            project: env.project,
            focused_instance: env.focused_instance,
            focused_project: env.focused_project,
        }
    }
}

#[cfg(feature = "v1_2")]
impl From<crate::abi::v1_2::viewer_v1_2::RenderEnv> for RenderEnv {
    fn from(env: crate::abi::v1_2::viewer_v1_2::RenderEnv) -> Self {
        Self {
            instance: env.instance,
            project: env.project,
            focused_instance: env.focused_instance,
            focused_project: env.focused_project,
        }
    }
}

#[cfg(feature = "async")]
impl From<crate::abi::v1_3::viewer_v1_3::RenderEnv> for RenderEnv {
    fn from(env: crate::abi::v1_3::viewer_v1_3::RenderEnv) -> Self {
        Self {
            instance: env.instance,
            project: env.project,
            focused_instance: env.focused_instance,
            focused_project: env.focused_project,
        }
    }
}

#[cfg(feature = "v1_4")]
impl From<crate::abi::v1_4::viewer_v1_4::RenderEnv> for RenderEnv {
    fn from(env: crate::abi::v1_4::viewer_v1_4::RenderEnv) -> Self {
        Self {
            instance: env.instance,
            project: env.project,
            focused_instance: env.focused_instance,
            focused_project: env.focused_project,
        }
    }
}

/// One viewer action: a final action segment and its payload (WR-8, WR-44).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    method: String,
    payload: Vec<u8>,
}

impl Action {
    /// Creates an action for the final `<action>` segment `method`.
    pub fn new(method: impl Into<String>, payload: Vec<u8>) -> Self {
        Self {
            method: method.into(),
            payload,
        }
    }

    /// The final action segment.
    pub fn method(&self) -> &str {
        &self.method
    }

    /// The opaque payload bytes.
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
}

impl From<Action> for wit::Action {
    fn from(action: Action) -> Self {
        Self {
            method: action.method,
            payload: action.payload,
        }
    }
}

/// `Guest` implementation of the viewer world for app type `V`.
#[doc(hidden)]
pub struct ViewerExport<V>(PhantomData<V>);

impl<V: Viewer> Guest for ViewerExport<V> {
    fn load(bytes: Vec<u8>) -> Result<(), String> {
        with_state(|viewer: &mut V| viewer.load(&bytes).map_err(|error| error.to_string()))?
    }

    fn render(env: wit::RenderEnv) -> Vec<u8> {
        let env = RenderEnv::from(env);
        // A busy cell yields empty bytes, which fail the VE-29 gate as a
        // malformed tree; WR-33 makes it unreachable.
        with_state(|viewer: &mut V| encode_tree(&viewer.render(&env))).unwrap_or_default()
    }

    fn handle(event: Vec<u8>) -> Result<Vec<wit::Action>, String> {
        let record = decode_event(&event).map_err(|_| INVALID_INPUT_EVENT.to_owned())?;
        let actions = with_state(|viewer: &mut V| viewer.handle_mut(&record))?
            .map_err(|error| error.to_string())?;
        Ok(actions.into_iter().map(wit::Action::from).collect())
    }
}
