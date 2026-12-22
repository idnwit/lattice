use std::marker::PhantomData;

use lattice_input_events::decode_event;
use lattice_view_tree::encode_tree;

use crate::abi::v1_4::viewer_v1_4;
use crate::cell::with_state;
use crate::viewer::{INVALID_INPUT_EVENT, RenderEnv, Viewer};

/// `Guest` implementation of the 1.4.0 viewer world for app type `V`.
#[doc(hidden)]
pub struct ViewerExportV1_4<V>(PhantomData<V>);

impl<V: Viewer> viewer_v1_4::Guest for ViewerExportV1_4<V> {
    fn load(bytes: Vec<u8>) -> Result<(), String> {
        with_state(|viewer: &mut V| viewer.load(&bytes).map_err(|error| error.to_string()))?
    }

    fn render(env: viewer_v1_4::RenderEnv) -> Vec<u8> {
        let env = RenderEnv::from(env);
        with_state(|viewer: &mut V| encode_tree(&viewer.render(&env))).unwrap_or_default()
    }

    fn handle(event: Vec<u8>) -> Result<Vec<viewer_v1_4::Action>, String> {
        let record = decode_event(&event).map_err(|_| INVALID_INPUT_EVENT.to_owned())?;
        let actions = with_state(|viewer: &mut V| viewer.handle_mut(&record))?
            .map_err(|error| error.to_string())?;
        Ok(actions
            .into_iter()
            .map(|action| viewer_v1_4::Action {
                method: action.method().to_owned(),
                payload: action.payload().to_vec(),
            })
            .collect())
    }

    fn settings_changed() -> Result<(), String> {
        with_state(|viewer: &mut V| viewer.settings_changed().map_err(|error| error.to_string()))?
    }

    fn query_result(method: String, response: Option<Vec<u8>>) -> Result<(), String> {
        with_state(|viewer: &mut V| {
            viewer
                .query_result(&method, response.as_deref())
                .map_err(|error| error.to_string())
        })?
    }
}
