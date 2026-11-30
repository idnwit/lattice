//! Lattice deck: the native control center, built with NSH (pure Rust).
//!
//! The M1 PoC shell (D40) over `lattice-deck-ui`: tabs, splits, the `+` menu and the app
//! picker of the built-in apps, and one WASM viewer per live pane (D42). The deck holds the
//! app list (`lattice-builtin-apps`) and serves packages to the worker (D44).
//!
//! - `workspace`: tabs, split trees, panes, focus, as data.
//! - `link`: the link to the active worker; `instances`: the viewers over it.
//! - `notice`: a pane's input notice; `os`: OS network changes and wakes (macOS).
//! - `pairing`, `invite`: the Add worker dialog and the deck side of pairing (D53).
//! - `net`: the deck transport from the relay setting, its contact, and link dials (D54).
//! - `rail`, `status`: the worker rail and the link state.
//! - `data`: the data dir (`LATTICE_DATA_DIR`, else the OS data dir).
//! - `interp`: the view-tree interpreter.
//! - [`DeckApp`]: the root component; [`hold_deck_dir`]: one deck per data dir.

mod data;
mod instances;
mod interp;
mod invite;
mod link;
mod net;
mod notice;
mod os;
mod pairing;
mod rail;
mod resubscribe;
mod root;
mod status;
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
