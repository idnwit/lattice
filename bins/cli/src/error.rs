use lattice_node::NodeError;
use lattice_pairing::PairingError;

/// One deterministic development-CLI failure.
///
/// `code` is stable machine-readable output. `message` is operator-facing
/// diagnostic text and is not part of the stable contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CliError {
    code: &'static str,
    message: String,
}

impl CliError {
    /// Creates a failure with an exact stable class.
    #[must_use]
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// Stable machine-readable class.
    #[must_use]
    pub(crate) const fn code(&self) -> &'static str {
        self.code
    }

    /// Operator-facing diagnostic text.
    #[must_use]
    pub(crate) fn message(&self) -> &str {
        &self.message
    }

    /// Argument grammar or bounds failure.
    #[must_use]
    pub(crate) fn usage(message: impl Into<String>) -> Self {
        Self::new("cli.usage", message)
    }

    /// Pairing configuration or pin-selection failure in a probe.
    #[must_use]
    pub(crate) fn config(message: impl Into<String>) -> Self {
        Self::new("cli.config", message)
    }

    /// Transport connection failure.
    #[must_use]
    pub(crate) fn connect(message: impl Into<String>) -> Self {
        Self::new("cli.connect", message)
    }

    /// Whole-probe invocation deadline failure.
    #[must_use]
    pub(crate) fn timeout(message: impl Into<String>) -> Self {
        Self::new("cli.timeout", message)
    }

    /// Protocol failure, including resets and fixture error responses.
    #[must_use]
    pub(crate) fn protocol(message: impl Into<String>) -> Self {
        Self::new("cli.protocol", message)
    }

    /// Well-formed but incorrect fixture data.
    #[must_use]
    pub(crate) fn verify(message: impl Into<String>) -> Self {
        Self::new("cli.verify", message)
    }

    /// Local or process I/O failure.
    #[must_use]
    pub(crate) fn io(message: impl Into<String>) -> Self {
        Self::new("cli.io", message)
    }

    /// A failure of the running node, under its stable class.
    #[must_use]
    pub(crate) fn node(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(code, message)
    }

    /// Preserves one stable pairing error class and its diagnostic text.
    #[must_use]
    pub(crate) fn pairing(error: &PairingError) -> Self {
        Self::new(error.code(), error.to_string())
    }
}

/// Maps one node startup failure per DCLI-20: pairing config or identity
/// failures pass through their stable PAIR classes, anything else is `cli.io`.
#[must_use]
pub(crate) fn node_start_error(error: NodeError) -> CliError {
    match error {
        NodeError::Pairing(error) => CliError::pairing(&error),
        other => CliError::io(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_mapping_preserves_pairing_classes() {
        let parse = node_start_error(NodeError::Pairing(PairingError::ConfigParse));
        assert_eq!(parse.code(), "config.parse", "case=config_parse");
        let duplicate = node_start_error(NodeError::Pairing(PairingError::ConfigDuplicate));
        assert_eq!(
            duplicate.code(),
            "config.duplicate",
            "case=config_duplicate"
        );
        let identity = node_start_error(NodeError::Pairing(PairingError::IdentityCorrupt));
        assert_eq!(identity.code(), "identity.corrupt", "case=identity");
        let owner = node_start_error(NodeError::OwnerJoin);
        assert_eq!(owner.code(), "cli.io", "case=other");
    }

    #[test]
    fn stable_cli_classes_are_exact() {
        let cases = [
            (CliError::usage("u"), "cli.usage"),
            (CliError::config("c"), "cli.config"),
            (CliError::connect("c"), "cli.connect"),
            (CliError::timeout("t"), "cli.timeout"),
            (CliError::protocol("p"), "cli.protocol"),
            (CliError::verify("v"), "cli.verify"),
            (CliError::io("i"), "cli.io"),
        ];
        for (error, code) in cases {
            assert_eq!(error.code(), code, "case={code}");
        }
    }

    #[test]
    fn pairing_mapping_preserves_stable_class() {
        let error = CliError::pairing(&PairingError::PairSelf);
        assert_eq!(error.code(), "pair.self", "case=pair_self");
        assert!(!error.message().is_empty(), "case=message");
    }
}
