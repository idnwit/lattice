#![doc = include_str!("../README.md")]

mod add_worker;
mod connectivity;
mod data;
mod instances;
mod interp;
mod link;
mod net;
mod notice;
mod os;
mod pairing;
mod queue;
mod rail;
mod resubscribe;
mod root;
mod settings;
mod status;
mod trust;
mod workspace;

pub use data::hold_deck_dir;
pub use root::DeckApp;

use nsh_core::prelude::*;

/// The deck's NSH component set. The `nsh` CLI's runners (iOS, packaging)
/// look it up to mount [`DeckApp`] as the app root (`nsh.json` `"root"`).
#[native_module("lattice-deck/native")]
fn native(registry: &mut Registry) {
    registry.register::<DeckApp>();
}
