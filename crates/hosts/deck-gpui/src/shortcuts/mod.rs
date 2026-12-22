//! Editable deck shortcuts (`docs/specs/ui/11-shortcuts.md`): the actions,
//! the chord type, the live bindings, the conflict table, and labels.
//!
//! Pure data: no GPUI and no I/O. The host loads and stores the changes.

mod action;
mod bindings;
mod chord;
mod conflict;
mod label;

pub use action::Platform;
pub use bindings::{Rejected, Shortcuts};

pub(crate) use action::{Action, Group};
pub(crate) use bindings::{OptionKey, Resolved};
pub(crate) use chord::{Chord, Key, Mods, NamedKey};
pub(crate) use conflict::{Refusal, Verdict};

#[cfg(test)]
mod tests;
