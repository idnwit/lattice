//! Wasmtime-generated viewer host trait implementations for the 1.4.0
//! package version (WA-49, WA-56).

use wasmtime::component::__internal::String as WitString;

use crate::bindings::viewer_bindings_v1_4::lattice::app::{
    effects_host as wit_effects, query_host as wit_query, settings_host as wit_settings,
    types as viewer_types,
};
use crate::store::HostState;

impl viewer_types::Host for HostState {}

impl wit_settings::Host for HostState {
    fn settings_snapshot(&mut self) -> Vec<u8> {
        self.host_settings_snapshot()
    }
}

impl wit_effects::Host for HostState {
    fn effect(&mut self, method: WitString, payload: Vec<u8>) -> Result<(), WitString> {
        self.host_effect(&method, &payload)
    }
}

impl wit_query::Host for HostState {
    fn query(&mut self, method: WitString, payload: Vec<u8>) -> Result<(), WitString> {
        self.host_query(&method, &payload)
    }
}
