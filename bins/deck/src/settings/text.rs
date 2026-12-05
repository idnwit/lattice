//! Every text the deck adds to Settings › Connectivity, in one place. The rows' own titles
//! and descriptions live in `lattice-deck-ui` (`settings::connectivity`).
//!
//! Visible text follows the spec where the canvas differs; where the spec gives none, the
//! canvas's ("Settings · Connectivity · states").

/// The Settings tab's name in the tab bar (specs/features/settings.md, rule 16).
pub(crate) const TAB: &str = "Settings";

/// `direct`'s schema default, after `modified · default` (rule 24; key table).
pub(crate) const DIRECT_DEFAULT: &str = "true";

/// Code of a write the file refused: the key in another form.
pub(crate) const INVALID: &str = "settings.invalid";
/// Its message.
///
/// TBD: the canvas and the spec give no message for `settings.invalid`; is this
/// one right?
pub(crate) const INVALID_TEXT: &str =
    "settings.toml holds this key in another form. Edit the file by hand. Not saved.";

/// Code of a `settings.toml` that is not TOML the deck never writes it.
pub(crate) const PARSE: &str = "settings.parse";
/// Its message.
///
/// TBD: the canvas and the spec give no message for `settings.parse`; is this one right?
pub(crate) const PARSE_TEXT: &str = "settings.toml is not valid TOML. Fix the file. Not saved.";

/// Code of a write that failed on the disk.
pub(crate) const WRITE: &str = "settings.write";
/// Its message.
///
/// TBD: the canvas and the spec give no message for a failed write; is this one right?
pub(crate) const WRITE_TEXT: &str = "settings.toml could not be written. Not saved.";
