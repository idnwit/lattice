//! Every text the deck adds to Settings › Connectivity, in one place. The rows' own titles
//! and descriptions live in `lattice-deck-ui` (`settings::connectivity`).
//!
//! Visible text follows the spec where the canvas differs; where the spec gives none, the
//! canvas's ("Settings · Connectivity · states").

/// The Settings tab's name in the tab bar (specs/10-settings.md, rule 16).
pub(crate) const TAB: &str = "Settings";

/// `relay`'s schema default, after `modified · default` (rule 24; key table).
pub(crate) const RELAY_DEFAULT: &str = "none";
/// `direct`'s schema default, after `modified · default` (rule 24; key table).
pub(crate) const DIRECT_DEFAULT: &str = "true";

/// Code of a Home relay input that is not `none` or a canonical relay URL (rule 29).
pub(crate) const PATTERN_MISMATCH: &str = "settings.pattern_mismatch";
/// Its message (canvas "Settings · Connectivity · states").
pub(crate) const PATTERN_MISMATCH_TEXT: &str =
    "Expected udp://[<relay id>@]host:port or none, host in lower case. Not saved.";

/// Code of a write the file refused: the key in another form (rule 29c).
pub(crate) const INVALID: &str = "settings.invalid";
/// Its message.
///
/// TBD: the canvas and the spec give no message for `settings.invalid` (rule 29c); is this
/// one right?
pub(crate) const INVALID_TEXT: &str =
    "settings.toml holds this key in another form. Edit the file by hand. Not saved.";

/// Code of a `settings.toml` that is not TOML (rule 29b): the deck never writes it.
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
