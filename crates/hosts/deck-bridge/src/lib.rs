#![doc = include_str!("../README.md")]

mod bridge;
mod error;
mod host;
mod outcome;
mod viewer;

pub use bridge::DeckBridge;
pub use error::{DeckBridgeError, InputError, QueryResultError};
pub use host::{
    DeckViewerHost, EffectDispatcher, EffectOrigin, HostedViewerFactory, UnavailableEffects,
};
pub use outcome::{AppIntent, AppQuery, RenderOutcome, StateRefresh, ViewerUnavailable};
pub use viewer::{ViewerDriver, ViewerFactory};

#[cfg(test)]
mod tests;
