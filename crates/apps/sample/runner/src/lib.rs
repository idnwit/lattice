#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt;

use lattice_app_guest::sync_state::{Node, Registry, decode_node};
use lattice_app_guest::{Runner, export_runner};

/// Larger than the 64 MiB `MAX_GUEST_MEMORY_BYTES` instance cap.
const GROW_BYTES: usize = 80 * 1024 * 1024;

/// Modes `arm_<mode>` accepts.
const MODES: [&str; 4] = ["loop", "grow", "panic", "viewer"];

/// Why the sample runner refused a call.
#[derive(Debug)]
enum SampleError {
    NonEmptyParams,
    InvalidState,
    InvalidPayload,
    UnknownAction,
}

impl fmt::Display for SampleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::NonEmptyParams => "init params must be empty",
            Self::InvalidState => "invalid sample state",
            Self::InvalidPayload => "intent payload must be empty",
            Self::UnknownAction => "unknown sample action",
        };
        f.write_str(text)
    }
}

/// The sample runner state: a bump counter and the armed failure mode.
#[derive(Default)]
struct SampleRunner {
    count: f64,
    armed: String,
}

impl SampleRunner {
    fn decode(bytes: &[u8]) -> Result<(f64, String), SampleError> {
        let Ok(Node::Map(entries)) = decode_node(bytes, &Registry::new()) else {
            return Err(SampleError::InvalidState);
        };
        let count = match entries.get("count") {
            Some(Node::Number(number)) => number.get(),
            _ => return Err(SampleError::InvalidState),
        };
        let armed = match entries.get("armed") {
            Some(Node::String(armed)) => armed.clone(),
            _ => return Err(SampleError::InvalidState),
        };
        if entries.len() != 2 || count.fract() != 0.0 || count < 0.0 {
            return Err(SampleError::InvalidState);
        }
        Ok((count, armed))
    }
}

/// Runs one armed failure mode; modes other than the three crash modes do
/// nothing.
#[expect(
    clippy::panic,
    reason = "the panic mode is the trap this fixture exists for"
)]
fn misbehave(mode: &str) {
    match mode {
        "loop" => {
            let mut counter = 0_u64;
            loop {
                counter = counter.wrapping_add(1);
                std::hint::black_box(counter);
            }
        }
        "grow" => {
            let mut memory = Vec::<u8>::with_capacity(GROW_BYTES);
            memory.resize(GROW_BYTES, 1);
            std::hint::black_box(&memory);
        }
        "panic" => panic!("sample runner panic"),
        _ => {}
    }
}

impl Runner for SampleRunner {
    type Error = SampleError;

    fn init(&mut self, params: &[u8]) -> Result<(), SampleError> {
        if !params.is_empty() {
            return Err(SampleError::NonEmptyParams);
        }
        *self = Self::default();
        Ok(())
    }

    fn load(&mut self, state: &[u8]) -> Result<(), SampleError> {
        let (count, armed) = Self::decode(state)?;
        misbehave(&armed);
        self.count = count;
        self.armed = armed;
        Ok(())
    }

    fn intent(&mut self, method: &str, payload: &[u8]) -> Result<(), SampleError> {
        if !payload.is_empty() {
            return Err(SampleError::InvalidPayload);
        }
        match method {
            "bump" => self.count += 1.0,
            "crash" => misbehave(&self.armed),
            _ => {
                let mode = method
                    .strip_prefix("arm_")
                    .filter(|mode| MODES.contains(mode))
                    .ok_or(SampleError::UnknownAction)?;
                mode.clone_into(&mut self.armed);
            }
        }
        Ok(())
    }

    fn state(&self) -> Node {
        // `count` stays a finite integer: it starts at 0 and only adds 1.
        let count = Node::number(self.count).unwrap_or(Node::Null);
        let entries = BTreeMap::from([
            ("armed".to_owned(), Node::string(&self.armed)),
            ("count".to_owned(), count),
        ]);
        Node::Map(entries)
    }
}

export_runner!(SampleRunner);
