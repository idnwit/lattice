//! Per-instance pending intents: written to one channel at once, bounded by
//! count and bytes until answered (WH-46 to WH-50).

use std::collections::VecDeque;
use std::task::{Context, Poll, Waker};

use lattice_deck_bridge::AppIntent;
use lattice_wasm_runtime::{IntentFrame, IntentReply, IntentResult, decode_intent_result};

use crate::intent_channel::IntentLink;
use crate::task::DeckTask;

/// Max unanswered intents of one attachment, unsent ones included (WH-47).
pub const DECK_INTENT_PENDING_LEN: usize = 4_096;

/// Max method plus payload bytes of those intents (WH-47).
pub const DECK_INTENT_PENDING_BYTES: usize = 1 << 20;

// One largest intent, with its method, always fits an empty attachment.
const _: () = assert!(DECK_INTENT_PENDING_BYTES >= 2 * lattice_wasm_runtime::MAX_INTENT_BYTES);

/// Channel streams one connection may hold before a new intent channel is
/// refused (WH-121): 112 of the transport's 128, leaving room for calls.
pub const DECK_CHANNEL_STREAMS_MAX: usize = 112;

/// Notice code of an intent answered with `IntentResult::error` (FB-24).
pub const INTENT_APP_ERROR: &str = "intent.app_error";

/// Notice code of an intent reset without `IntentResult` (FB-24).
pub const INTENT_RESET: &str = "intent.reset";

/// Notice code of an intent refused at a pending bound (FB-24, WH-48).
pub const INTENT_QUEUE_FULL: &str = "intent.queue_full";

/// Final outcome of one intent as seen by the deck.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CallOutcome {
    /// The worker answered with a canonical `IntentResult`.
    Answered(IntentResult),
    /// Unserved, lost with its channel, or answered non-canonically.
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

    fn of(reply: IntentReply) -> Self {
        match reply {
            IntentReply::Served(bytes) => {
                decode_intent_result(&bytes).map_or(Self::Reset, Self::Answered)
            }
            IntentReply::Unserved => Self::Reset,
        }
    }
}

/// One unanswered intent.
struct Pending {
    label: String,
    bytes: usize,
}

/// The intents of one viewer attachment that have no outcome yet, in order,
/// and the channel carrying them. Dropping it discards unwritten intents and
/// finishes the channel (WH-50).
#[derive(Default)]
pub(crate) struct IntentQueue {
    pending: VecDeque<Pending>,
    bytes: usize,
    link: Option<IntentLink>,
    finished: VecDeque<(String, CallOutcome)>,
}

impl IntentQueue {
    /// Whether a live channel holds a stream of the connection.
    pub(crate) fn has_channel(&self) -> bool {
        self.link.as_ref().is_some_and(|link| !link.is_closed())
    }

    /// Hands one intent to the channel without waiting for earlier answers,
    /// or gives it back at a bound (WH-48). `open` supplies the channel when
    /// none is live, or `None` when no stream is left for one (WH-121); the
    /// returned task drives a new one.
    pub(crate) fn push(
        &mut self,
        intent: AppIntent,
        open: impl FnOnce() -> Option<(IntentLink, DeckTask)>,
    ) -> Result<Option<DeckTask>, AppIntent> {
        self.collect(&mut Context::from_waker(Waker::noop()));
        let bytes = intent.method().len() + intent.payload().len();
        if self.pending.len() >= DECK_INTENT_PENDING_LEN
            || self.bytes + bytes > DECK_INTENT_PENDING_BYTES
        {
            return Err(intent);
        }
        if self.link.as_ref().is_some_and(IntentLink::is_closed) {
            self.lose_link();
        }
        let mut task = None;
        if self.link.is_none() {
            let Some((link, driver)) = open() else {
                return Err(intent);
            };
            self.link = Some(link);
            task = Some(driver);
        }
        let Some(link) = self.link.as_ref() else {
            return Err(intent);
        };
        link.send(IntentFrame::new(
            intent.method().to_owned(),
            intent.payload().to_vec(),
        ));
        self.bytes += bytes;
        self.pending.push_back(Pending {
            label: intent_label(&intent),
            bytes,
        });
        Ok(task)
    }

    /// Takes the next finished intent with its notice label.
    pub(crate) fn take_finished(&mut self) -> Option<(String, CallOutcome)> {
        self.collect(&mut Context::from_waker(Waker::noop()));
        self.finished.pop_front()
    }

    /// Gives up the channel of a replaced connection and returns the labels
    /// of every unanswered intent; none is sent again (RC-10, WH-112).
    pub(crate) fn abandon(&mut self) -> Vec<String> {
        self.collect(&mut Context::from_waker(Waker::noop()));
        self.link = None;
        self.bytes = 0;
        self.pending
            .drain(..)
            .map(|pending| pending.label)
            .collect()
    }

    /// Ready when an intent has finished.
    pub(crate) fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        self.collect(cx);
        if self.finished.is_empty() {
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    }

    /// Pairs every arrived reply with the oldest pending intent (WH-106).
    fn collect(&mut self, cx: &mut Context<'_>) {
        while let Some(link) = self.link.as_mut() {
            match link.poll_reply(cx) {
                Poll::Ready(Some(reply)) => self.finish(CallOutcome::of(reply)),
                Poll::Ready(None) => self.lose_link(),
                Poll::Pending => return,
            }
        }
    }

    fn finish(&mut self, outcome: CallOutcome) {
        let Some(pending) = self.pending.pop_front() else {
            return;
        };
        self.bytes -= pending.bytes;
        self.finished.push_back((pending.label, outcome));
    }

    /// The channel ended: every unanswered intent is reset (WH-112), and the
    /// next one opens a new channel (WH-113).
    fn lose_link(&mut self) {
        self.link = None;
        while !self.pending.is_empty() {
            self.finish(CallOutcome::Reset);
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
