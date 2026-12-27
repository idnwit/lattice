//! The deck end of one intent channel (WH-103 to WH-113).

use std::task::{Context, Poll};

use lattice_reliable_contract::{ReliableConn, ReliableRecvStream, ReliableSendStream};
use lattice_rpc::{ChannelReader, ChannelWriter, INTENT_CHANNEL_ID, RpcConn, RpcError};
use lattice_wasm_runtime::{IntentFrame, IntentReply};
use tokio::sync::{mpsc, oneshot};

use crate::queue::DECK_INTENT_PENDING_LEN;
use crate::task::DeckTask;

/// The session's handles on one channel driver.
pub(crate) struct IntentLink {
    frames: mpsc::Sender<IntentFrame>,
    replies: mpsc::Receiver<IntentReply>,
    /// Dropping it stops the driver before its next unwritten frame (WH-50).
    _stop: oneshot::Sender<()>,
}

impl IntentLink {
    /// Whether the driver ended.
    pub(crate) fn is_closed(&self) -> bool {
        self.frames.is_closed()
    }

    /// Queues one frame for writing.
    pub(crate) fn send(&self, frame: IntentFrame) {
        // The queue holds every pending intent, so only an ended driver
        // refuses; its replies then close and reset the intent.
        drop(self.frames.try_send(frame));
    }

    /// The next reply; `None` once the channel ended.
    pub(crate) fn poll_reply(&mut self, cx: &mut Context<'_>) -> Poll<Option<IntentReply>> {
        self.replies.poll_recv(cx)
    }
}

/// Opens one intent channel: the link reaches the session at once, and the
/// task writes its frames as they arrive (WH-46).
pub(crate) fn open_intent_channel<C>(rpc: RpcConn<C>) -> (IntentLink, DeckTask)
where
    C: ReliableConn + Sync + 'static,
{
    let (frames, queued) = mpsc::channel(DECK_INTENT_PENDING_LEN);
    let (answers, replies) = mpsc::channel(DECK_INTENT_PENDING_LEN);
    let (stop, stopped) = oneshot::channel();
    let task: DeckTask = Box::pin(async move {
        // A failed open drops both queues: the session sees a closed link.
        let Ok(channel) = rpc.open_channel(INTENT_CHANNEL_ID).await else {
            return;
        };
        let (writer, reader) = channel.split();
        let write = write_frames(writer, queued, stopped);
        let read = read_replies(reader, answers);
        tokio::pin!(write, read);
        tokio::select! {
            // A finished writer still drains replies; a failed one ends both.
            written = &mut write => if written.is_ok() { read.await },
            () = &mut read => {}
        }
    });
    let link = IntentLink {
        frames,
        replies,
        _stop: stop,
    };
    (link, task)
}

/// Writes queued frames until the session drops the link, then finishes.
async fn write_frames<S: ReliableSendStream>(
    mut writer: ChannelWriter<S>,
    mut queued: mpsc::Receiver<IntentFrame>,
    mut stopped: oneshot::Receiver<()>,
) -> Result<(), RpcError> {
    loop {
        let frame = tokio::select! {
            biased;
            _ = &mut stopped => None,
            frame = queued.recv() => frame,
        };
        let Some(frame) = frame else {
            return writer.finish();
        };
        writer.write_postcard(&frame).await?;
    }
}

/// Forwards replies until the channel ends; a detached session discards them.
async fn read_replies<R: ReliableRecvStream>(
    mut reader: ChannelReader<R>,
    answers: mpsc::Sender<IntentReply>,
) {
    while let Ok(Some(reply)) = reader.read_postcard().await {
        drop(answers.send(reply).await);
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Context, Poll, Waker};
    use std::time::{Duration, Instant};

    use lattice_link_contract::NodeId;
    use lattice_reliable_memory::conn_pair;
    use lattice_rpc::{Incoming, RpcConn};
    use lattice_wasm_runtime::IntentFrame;

    use super::open_intent_channel;

    /// Polls `future` until it completes or stops making progress.
    fn drive<F: Future + ?Sized>(mut future: Pin<&mut F>) -> Option<F::Output> {
        let mut cx = Context::from_waker(Waker::noop());
        for _ in 0..1_000 {
            if let Poll::Ready(output) = future.as_mut().poll(&mut cx) {
                return Some(output);
            }
            std::thread::yield_now();
        }
        None
    }

    /// Drives `future` to its output. Accepting a stream waits for the broker
    /// thread of the memory connection, which a busy machine runs late.
    fn complete<F: Future>(mut future: Pin<&mut F>) -> F::Output {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(output) = drive(future.as_mut()) {
                return output;
            }
            assert!(Instant::now() < deadline, "case=timed-out");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_dropped_link_discards_unwritten_frames_and_finishes_wh_50() {
        let node = |byte| NodeId::from_bytes([byte; 32]);
        let (deck, worker) = conn_pair(node(1), node(2)).expect("pair");
        let worker = RpcConn::new(worker);
        let (link, mut task) = open_intent_channel(RpcConn::new(deck));
        link.send(IntentFrame::new("app.a.b.c".to_owned(), Vec::new()));
        drop(link);
        drive(task.as_mut());
        let mut accept = std::pin::pin!(worker.accept());
        let Ok(Incoming::Channel(channel)) = complete(accept.as_mut()) else {
            panic!("case=channel");
        };
        let (_writer, mut reader) = channel.split();
        let mut read = std::pin::pin!(reader.read_postcard::<IntentFrame>());
        let got = complete(read.as_mut());
        assert_eq!(got.expect("finished cleanly"), None, "case=no-frame");
    }
}
