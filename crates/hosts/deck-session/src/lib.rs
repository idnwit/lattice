#![doc = include_str!("../README.md")]

mod directory;
mod error;
mod fetch;
mod intent_channel;
mod jobs;
mod link;
mod platform;
mod queue;
mod serve;
mod session;
mod slot;
mod stream;
mod task;
mod telemetry;
mod viewers;

pub use error::{InputOutcome, SessionInputError};
pub use platform::{CallReceiver, PlatformOutcome, PlatformRpc};
pub use queue::{
    DECK_CHANNEL_STREAMS_MAX, DECK_INTENT_PENDING_BYTES, DECK_INTENT_PENDING_LEN, INTENT_APP_ERROR,
    INTENT_QUEUE_FULL, INTENT_RESET,
};
pub use serve::DeckPackages;
pub use session::{
    CreateError, CreateFailure, CreateId, CreatePhase, CreateRequest, CreateStartError,
    CreateState, CreateTarget, DeckSession, MAX_ACTIVE_CREATES, MAX_TERMINAL_CREATES,
};

pub use task::DeckTask;
pub use viewers::{
    AppSchema, CompileViewer, DECK_MAX_CACHE_BYTES, DECK_MAX_CACHED_PACKAGES, DeckViewer,
    FetchTimer, SendViewerFactory, ViewerPackages,
};
