//! Per-instance intent queue: one call in flight, FIFO behind it.

use std::collections::VecDeque;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use lattice_deck_bridge::AppIntent;
use lattice_wasm_runtime::IntentResult;
use tokio::sync::oneshot;

/// Max intents of one instance waiting behind its in-flight call (WH-47).
pub const DECK_INTENT_QUEUE_LEN: usize = 16;

/// Notice code of an intent answered with `IntentResult::error` (FB-24).
pub const INTENT_APP_ERROR: &str = "intent.app_error";

/// Notice code of an intent call reset without `IntentResult` (FB-24).
pub const INTENT_RESET: &str = "intent.reset";

/// Notice code of an intent refused at a full queue (FB-24, WH-48).
pub const INTENT_QUEUE_FULL: &str = "intent.queue_full";

/// Final outcome of one intent call as seen by the deck.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CallOutcome {
    /// The worker answered with a canonical `IntentResult`.
    Answered(IntentResult),
    /// The call reset, failed in transport, or answered non-canonically.
    Reset,
}

impl CallOutcome {
    /// Notice code of a failed outcome; `None` for `IntentResult::Ok`.
    pub(crate) fn failure_code(&self) -> Option<&'static str> {
        match self {
            Self::Answered(IntentResult::Ok) => None,
            Self::Answered(IntentResult::Error(_)) => Some(INTENT_APP_ERROR),
            Self::Reset => Some(INTENT_RESET),
        }
    }
}

struct InFlight {
    label: String,
    reply: oneshot::Receiver<CallOutcome>,
    /// The outcome once received, kept until taken.
    done: Option<CallOutcome>,
}

impl InFlight {
    /// Receives the outcome without blocking; a dropped call task is a reset.
    fn poll_done(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        if self.done.is_none() {
            match Pin::new(&mut self.reply).poll(cx) {
                Poll::Ready(outcome) => {
                    self.done = Some(outcome.unwrap_or(CallOutcome::Reset));
                }
                Poll::Pending => return Poll::Pending,
            }
        }
        Poll::Ready(())
    }
}

/// FIFO of intents for one instance with at most one call in flight (WR-47).
#[derive(Default)]
pub(crate) struct IntentQueue {
    waiting: VecDeque<AppIntent>,
    in_flight: Option<InFlight>,
}

impl IntentQueue {
    /// Queues one intent, or hands it back when the queue is full (WH-48).
    pub(crate) fn push(&mut self, intent: AppIntent) -> Result<(), AppIntent> {
        if self.waiting.len() >= DECK_INTENT_QUEUE_LEN {
            return Err(intent);
        }
        self.waiting.push_back(intent);
        Ok(())
    }

    /// Takes the finished in-flight outcome with its notice label.
    ///
    /// A dropped call task counts as a reset; nothing is retried (WH-49).
    pub(crate) fn take_finished(&mut self) -> Option<(String, CallOutcome)> {
        let in_flight = self.in_flight.as_mut()?;
        if in_flight.poll_done(&mut Context::from_waker(Waker::noop())) == Poll::Pending {
            return None;
        }
        let done = self.in_flight.take()?;
        Some((done.label, done.done?))
    }

    /// Drops every waiting intent and returns their notice labels; the
    /// in-flight call ends with its connection (RC-10).
    pub(crate) fn drop_waiting(&mut self) -> Vec<String> {
        self.waiting
            .drain(..)
            .map(|intent| intent_label(&intent))
            .collect()
    }

    /// Next intent to send, only while no call is in flight (WH-46).
    pub(crate) fn next_to_send(&mut self) -> Option<AppIntent> {
        if self.in_flight.is_some() {
            return None;
        }
        self.waiting.pop_front()
    }

    /// Marks one sent intent as the in-flight call.
    pub(crate) fn start(&mut self, label: String, reply: oneshot::Receiver<CallOutcome>) {
        self.in_flight = Some(InFlight {
            label,
            reply,
            done: None,
        });
    }

    /// Ready when the in-flight call has finished.
    pub(crate) fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        match self.in_flight.as_mut() {
            Some(in_flight) => in_flight.poll_done(cx),
            None => Poll::Pending,
        }
    }
}

/// Notice label of an intent: its final `<action>` segment (FB-25).
pub(crate) fn intent_label(intent: &AppIntent) -> String {
    intent
        .method()
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_owned()
}
