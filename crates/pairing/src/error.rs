use std::io;
use std::path::PathBuf;

/// One pairing, configuration, or identity failure.
///
/// `Display` is diagnostic text for operators. Machine users must consume
/// [`PairingError::code`], whose strings are stable API.
#[derive(Debug, thiserror::Error)]
pub enum PairingError {
    /// Payload text is not one bounded JSON object, or a field type or value is invalid.
    #[error("invalid pair payload JSON")]
    PairJson,
    /// Payload `version` is not exactly numeric `1`.
    #[error("unsupported pair payload version")]
    PairVersion,
    /// Payload `peer_id` is not a valid connectivity identity.
    #[error("invalid pair payload peer_id")]
    PairPeerId,
    /// A payload address is malformed.
    #[error("malformed pair payload address")]
    PairAddress,
    /// A payload address embeds a peer id different from the payload peer id.
    #[error("pair payload address peer mismatch")]
    PairPeerMismatch,
    /// A deck-side pairing payload carries no dialable addresses.
    #[error("pair payload has no addresses")]
    PairNoAddresses,
    /// The payload names the local node.
    #[error("cannot pair with the local node")]
    PairSelf,
    /// `config.toml` fails to parse or violates the pairing schema.
    #[error("invalid config.toml")]
    ConfigParse,
    /// `config.toml` contains a duplicate pinned peer id.
    #[error("duplicate peer_id in config.toml")]
    ConfigDuplicate,
    /// Reading or atomically writing `config.toml` failed.
    #[error("config.toml I/O failed at {path}: {source}")]
    ConfigIo {
        /// The file or directory involved in the failure.
        path: PathBuf,
        /// The underlying I/O failure.
        #[source]
        source: io::Error,
    },
    /// Reading or writing the identity key file failed.
    #[error("identity key I/O failed at {path}: {source}")]
    IdentityIo {
        /// The file or directory involved in the failure.
        path: PathBuf,
        /// The underlying I/O failure.
        #[source]
        source: io::Error,
    },
    /// The identity key file does not contain exactly one 32-byte seed.
    #[error("identity key file is corrupt")]
    IdentityCorrupt,
}

impl PairingError {
    /// Stable machine-readable error class.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::PairJson => "pair.json",
            Self::PairVersion => "pair.version",
            Self::PairPeerId => "pair.peer_id",
            Self::PairAddress => "pair.address",
            Self::PairPeerMismatch => "pair.peer_mismatch",
            Self::PairNoAddresses => "pair.no_addresses",
            Self::PairSelf => "pair.self",
            Self::ConfigParse => "config.parse",
            Self::ConfigDuplicate => "config.duplicate",
            Self::ConfigIo { .. } => "config.io",
            Self::IdentityIo { .. } => "identity.io",
            Self::IdentityCorrupt => "identity.corrupt",
        }
    }

    pub(crate) fn config_io(path: PathBuf, source: io::Error) -> Self {
        Self::ConfigIo { path, source }
    }

    pub(crate) fn identity_io(path: PathBuf, source: io::Error) -> Self {
        Self::IdentityIo { path, source }
    }
}

/// Convenient result alias for this crate.
pub type Result<T> = std::result::Result<T, PairingError>;
