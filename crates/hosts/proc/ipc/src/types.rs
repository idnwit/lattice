use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};

use crate::bounds::{
    MAX_PTY_COLS, MAX_PTY_ROWS, MAX_SPAWN_NAME_BYTES, PROTOCOL_VERSION, SIGNAL_MAX, SIGNAL_MIN,
};
use crate::tags::tag;
use lattice_proc_wire::FrameError;

/// PTY size `{ cols, rows }` in `1..=MAX_PTY_COLS` by `1..=MAX_PTY_ROWS` (PR-40).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Size {
    cols: u16,
    rows: u16,
}

#[derive(Deserialize)]
struct SizeWire {
    cols: u16,
    rows: u16,
}

impl<'de> Deserialize<'de> for Size {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = SizeWire::deserialize(deserializer)?;
        Self::try_new(wire.cols, wire.rows).map_err(|_| D::Error::custom("size out of bounds"))
    }
}

impl Size {
    /// Validates and builds a PTY size.
    ///
    /// # Errors
    ///
    /// [`FrameError::BadValue`] with tag `COLS` or `ROWS` when zero or above
    /// the PTY bounds.
    pub fn try_new(cols: u16, rows: u16) -> Result<Self, FrameError> {
        if cols == 0 || cols > MAX_PTY_COLS {
            return Err(FrameError::BadValue(tag::COLS));
        }
        if rows == 0 || rows > MAX_PTY_ROWS {
            return Err(FrameError::BadValue(tag::ROWS));
        }
        Ok(Self { cols, rows })
    }

    /// Columns.
    pub fn cols(self) -> u16 {
        self.cols
    }

    /// Rows.
    pub fn rows(self) -> u16 {
        self.rows
    }
}

/// How a process ended (PR-40): variant `0 = code(i32)`, `1 = signal(i32)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExitStatus {
    /// Exited with a status code.
    Code(i32),
    /// Terminated by a signal number.
    Signal(i32),
}

/// App-facing process signal enum (PR-40), variants `0..=8` in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Signal {
    /// `SIGHUP`.
    Hup,
    /// `SIGINT`.
    Int,
    /// `SIGTERM`.
    Term,
    /// `SIGKILL`.
    Kill,
    /// `SIGQUIT`.
    Quit,
    /// `SIGUSR1`.
    Usr1,
    /// `SIGUSR2`.
    Usr2,
    /// `SIGCONT`.
    Cont,
    /// `SIGSTOP`.
    Stop,
}

impl Signal {
    /// Linux signal number of this signal.
    pub fn signo(self) -> i32 {
        match self {
            Self::Hup => 1,
            Self::Int => 2,
            Self::Term => 15,
            Self::Kill => 9,
            Self::Quit => 3,
            Self::Usr1 => 10,
            Self::Usr2 => 12,
            Self::Cont => 18,
            Self::Stop => 19,
        }
    }

    /// Maps a Linux signal number to its app-facing signal, if named.
    pub fn from_signo(signo: i32) -> Option<Self> {
        match signo {
            1 => Some(Self::Hup),
            2 => Some(Self::Int),
            15 => Some(Self::Term),
            9 => Some(Self::Kill),
            3 => Some(Self::Quit),
            10 => Some(Self::Usr1),
            12 => Some(Self::Usr2),
            18 => Some(Self::Cont),
            19 => Some(Self::Stop),
            _ => None,
        }
    }
}

/// Whether `signo` is within the accepted signal range (LP-34).
pub fn valid_signo(signo: i32) -> bool {
    (SIGNAL_MIN..=SIGNAL_MAX).contains(&signo)
}

/// Validates the LP-18 `Hello` fields: version equals [`PROTOCOL_VERSION`]
/// and R9 assigns no feature bits, so `features` must be zero.
///
/// # Errors
///
/// [`FrameError::BadValue`] with tag `VERSION` or `FEATURES` when invalid.
pub fn validate_hello(version: u16, features: u64) -> Result<(), FrameError> {
    if version != PROTOCOL_VERSION {
        return Err(FrameError::BadValue(tag::VERSION));
    }
    if features != 0 {
        return Err(FrameError::BadValue(tag::FEATURES));
    }
    Ok(())
}

/// Payload of one journal entry and stored process event (LP-22, PR-52):
/// variant `0 = output(bytes)`, `1 = exit(ExitStatus)`, `2 = resize(Size)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntryKind {
    /// Output bytes read from a PTY.
    Output {
        /// Raw output bytes; nonempty in a stored record.
        bytes: Vec<u8>,
    },
    /// Process exit status.
    Exit {
        /// How the process ended.
        status: ExitStatus,
    },
    /// PTY resize.
    Resize {
        /// New size.
        size: Size,
    },
}

/// Validated spawn template name: `[a-z][a-z0-9_]*`, at most
/// [`MAX_SPAWN_NAME_BYTES`] bytes (PR-41).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TemplateName(String);

impl TemplateName {
    /// Validates a template name.
    ///
    /// # Errors
    ///
    /// [`FrameError::BadValue`] with tag `TEMPLATE` when the name is empty,
    /// too long, or outside the grammar.
    pub fn try_new(name: String) -> Result<Self, FrameError> {
        let bytes = name.as_bytes();
        if bytes.is_empty() || bytes.len() > MAX_SPAWN_NAME_BYTES {
            return Err(FrameError::BadValue(tag::TEMPLATE));
        }
        let mut iter = bytes.iter();
        let Some(first) = iter.next() else {
            return Err(FrameError::BadValue(tag::TEMPLATE));
        };
        let first_ok = first.is_ascii_lowercase();
        let rest_ok =
            iter.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_');
        if !first_ok || !rest_ok {
            return Err(FrameError::BadValue(tag::TEMPLATE));
        }
        Ok(Self(name))
    }

    /// The name text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// `Close` signal mode (LP-44): `0 = close` sends `SIGHUP`, `1 = kill`
/// sends `SIGKILL`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseMode {
    /// Graceful close: `SIGHUP`.
    Close,
    /// Explicit kill: `SIGKILL`.
    Kill,
}

impl CloseMode {
    /// The wire value.
    pub fn raw(self) -> u8 {
        match self {
            Self::Close => 0,
            Self::Kill => 1,
        }
    }

    /// Reads the wire value.
    pub fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Close),
            1 => Some(Self::Kill),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_checks_bounds() {
        assert_eq!(Size::try_new(1, 1).unwrap().cols(), 1);
        assert_eq!(
            Size::try_new(MAX_PTY_COLS, MAX_PTY_ROWS).unwrap().rows(),
            MAX_PTY_ROWS
        );
        assert_eq!(Size::try_new(0, 24), Err(FrameError::BadValue(tag::COLS)));
        assert_eq!(Size::try_new(80, 0), Err(FrameError::BadValue(tag::ROWS)));
        assert!(Size::try_new(MAX_PTY_COLS.saturating_add(1), 24).is_err());
    }

    #[test]
    fn deserialization_enforces_size_bounds() {
        assert!(postcard::from_bytes::<Size>(&[0, 0]).is_err());
        assert!(postcard::from_bytes::<Size>(&[0, 1]).is_err());
        assert!(postcard::from_bytes::<Size>(&[1, 0]).is_err());
        assert_eq!(
            postcard::from_bytes::<Size>(&[0x80, 0x20, 1]).unwrap(),
            Size::try_new(MAX_PTY_COLS, 1).unwrap()
        );
        assert!(postcard::from_bytes::<Size>(&[0x81, 0x20, 1]).is_err());
        assert_eq!(
            postcard::to_allocvec(&Size::try_new(80, 24).unwrap()).unwrap(),
            vec![80, 24]
        );
        assert!(postcard::from_bytes::<EntryKind>(&[2, 0, 0]).is_err());
    }

    #[test]
    fn hello_validation_enforces_lp_18() {
        assert_eq!(validate_hello(PROTOCOL_VERSION, 0), Ok(()));
        assert_eq!(
            validate_hello(2, 0),
            Err(FrameError::BadValue(tag::VERSION))
        );
        assert_eq!(
            validate_hello(1, 1),
            Err(FrameError::BadValue(tag::FEATURES))
        );
        assert_eq!(
            validate_hello(0, 0),
            Err(FrameError::BadValue(tag::VERSION))
        );
    }

    #[test]
    fn signal_signed_numbers_cover_named_variants() {
        let all = [
            Signal::Hup,
            Signal::Int,
            Signal::Term,
            Signal::Kill,
            Signal::Quit,
            Signal::Usr1,
            Signal::Usr2,
            Signal::Cont,
            Signal::Stop,
        ];
        for signal in all {
            assert_eq!(Signal::from_signo(signal.signo()), Some(signal));
            assert!(valid_signo(signal.signo()));
        }
        assert!(!valid_signo(0));
        assert!(!valid_signo(SIGNAL_MAX.saturating_add(1)));
        assert!(valid_signo(SIGNAL_MAX));
        assert!(Signal::from_signo(7).is_none());
    }

    #[test]
    fn template_names_enforce_the_grammar() {
        assert_eq!(
            TemplateName::try_new("shell".to_owned()).unwrap().as_str(),
            "shell"
        );
        assert!(TemplateName::try_new("a_1".to_owned()).is_ok());
        for bad in ["", "Shell", "1shell", "_shell", "sh-ell", "sh ell"] {
            assert_eq!(
                TemplateName::try_new(bad.to_owned()),
                Err(FrameError::BadValue(tag::TEMPLATE)),
                "case={bad}"
            );
        }
        let long = "a".repeat(MAX_SPAWN_NAME_BYTES.saturating_add(1));
        assert!(TemplateName::try_new(long).is_err());
    }

    #[test]
    fn close_mode_wire_values() {
        assert_eq!(CloseMode::Close.raw(), 0);
        assert_eq!(CloseMode::Kill.raw(), 1);
        assert_eq!(CloseMode::from_raw(0), Some(CloseMode::Close));
        assert_eq!(CloseMode::from_raw(1), Some(CloseMode::Kill));
        assert_eq!(CloseMode::from_raw(2), None);
    }
}
