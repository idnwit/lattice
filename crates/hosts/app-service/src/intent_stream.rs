//! The worker end of one intent channel (WH-103..WH-117).

use bytes::Bytes;
use lattice_reliable_contract::{ReliableRecvStream, ReliableSendStream};
use lattice_rpc::{Channel, ChannelReader, ChannelWriter, INTENT_CHANNEL_ID, RpcError};
use lattice_wasm_runtime::{IntentFrame, IntentReply, MAX_INTENT_BYTES};
use tokio::sync::{mpsc, oneshot};

use crate::intent::IntentRequest;

/// Max frames of one channel read and not yet answered (WH-114).
pub(crate) const INTENT_STREAM_WINDOW: usize = 16;

/// Longest wire method a frame may hold while it waits (WH-120).
pub(crate) const INTENT_STREAM_METHOD_MAX_BYTES: usize = 1_024;

/// The pending answer of one submitted frame.
type Answer = oneshot::Receiver<Option<Bytes>>;

/// Serves one intent channel: submits its frames to the service owner in
/// order and writes one reply per frame, until the deck finishes.
pub(crate) async fn serve<S, R>(
    channel: Channel<S, R>,
    requests: mpsc::Sender<IntentRequest>,
) -> Result<(), RpcError>
where
    S: ReliableSendStream,
    R: ReliableRecvStream,
{
    let id = channel.channel_id();
    if id != INTENT_CHANNEL_ID {
        return Err(RpcError::UnknownChannel(id));
    }
    let (mut writer, reader) = channel.split();
    // The writer holds one answer outside the queue.
    let (answers, pending) = mpsc::channel(INTENT_STREAM_WINDOW - 1);
    let (read, written) = tokio::join!(
        read_frames(reader, requests, answers),
        write_replies(&mut writer, pending),
    );
    match (read, written) {
        (Ok(()), Ok(())) => writer.finish(),
        (Ok(()), Err(error)) => Err(error),
        (Err(error), written) => {
            // WH-110: the channel is unusable; a failed reset changes nothing.
            drop((writer.reset(), written));
            Err(error)
        }
    }
}

/// Reads frames within the window and hands each to the owner.
async fn read_frames<R: ReliableRecvStream>(
    mut reader: ChannelReader<R>,
    requests: mpsc::Sender<IntentRequest>,
    answers: mpsc::Sender<Answer>,
) -> Result<(), RpcError> {
    loop {
        // The writer only ends after this sender drops.
        let Ok(place) = answers.reserve().await else {
            return Ok(());
        };
        let Some(frame) = reader.read_postcard::<IntentFrame>().await? else {
            return Ok(());
        };
        let (reply, answer) = oneshot::channel();
        // A refused frame keeps no bytes: its dropped reply reads unserved.
        if let Some(request) = bounded(frame, reply)
            && requests.send(request).await.is_err()
        {
            return Err(RpcError::InvalidState {
                operation: "intent channel without a service",
            });
        }
        place.send(answer);
    }
}

/// The request for `frame`, unless it exceeds a bound (WH-120).
fn bounded(frame: IntentFrame, reply: oneshot::Sender<Option<Bytes>>) -> Option<IntentRequest> {
    let (method, payload) = frame.into_parts();
    if method.len() > INTENT_STREAM_METHOD_MAX_BYTES || payload.len() > MAX_INTENT_BYTES {
        return None;
    }
    Some(IntentRequest {
        method,
        payload: Bytes::from(payload),
        reply,
        streamed: true,
    })
}

/// Writes the replies in frame order.
///
/// After a failed write the remaining answers are still awaited, so every
/// frame already read keeps running (WH-117).
async fn write_replies<S: ReliableSendStream>(
    writer: &mut ChannelWriter<S>,
    mut pending: mpsc::Receiver<Answer>,
) -> Result<(), RpcError> {
    let mut written = Ok(());
    while let Some(answer) = pending.recv().await {
        let reply = match answer.await {
            Ok(Some(bytes)) => IntentReply::Served(bytes.to_vec()),
            Ok(None) | Err(_) => IntentReply::Unserved,
        };
        if written.is_ok() {
            written = writer.write_postcard(&reply).await;
        }
    }
    written
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::{Pin, pin};
    use std::task::{Context, Poll, Waker};
    use std::time::{Duration, Instant};

    use bytes::Bytes;
    use lattice_link_contract::NodeId;
    use lattice_reliable_memory::conn_pair;
    use lattice_rpc::{INTENT_CHANNEL_ID, Incoming, RpcConn};
    use lattice_wasm_runtime::{IntentFrame, IntentReply, MAX_INTENT_BYTES};
    use tokio::sync::mpsc;

    use super::{INTENT_STREAM_METHOD_MAX_BYTES, INTENT_STREAM_WINDOW, serve};

    /// Polls `future` until it completes or makes no progress for a while.
    fn drive<F: Future>(future: Pin<&mut F>) -> Option<F::Output> {
        let mut future = future;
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
    fn no_frame_is_read_past_the_window_wh_114() {
        let node = |byte| NodeId::from_bytes([byte; 32]);
        let (deck, worker) = conn_pair(node(1), node(2)).expect("pair");
        let (deck, worker) = (RpcConn::new(deck), RpcConn::new(worker));
        let mut open = pin!(async {
            let channel = deck.open_channel(INTENT_CHANNEL_ID).await.expect("open");
            let (mut writer, reader) = channel.split();
            for _ in 0..INTENT_STREAM_WINDOW + 8 {
                let frame = IntentFrame::new("app.a.b.c".to_owned(), Vec::new());
                writer.write_postcard(&frame).await.expect("write");
            }
            (writer, reader)
        });
        let _halves = complete(open.as_mut());
        let mut accept = pin!(worker.accept());
        let Ok(Incoming::Channel(channel)) = complete(accept.as_mut()) else {
            panic!("case=channel");
        };
        let (requests, mut submitted) = mpsc::channel(64);
        let mut served = pin!(serve(channel, requests));
        assert!(drive(served.as_mut()).is_none(), "case=unanswered");
        let mut held = Vec::new();
        while let Ok(request) = submitted.try_recv() {
            held.push(request);
        }
        assert_eq!(held.len(), INTENT_STREAM_WINDOW, "case=window");
        drop(held.remove(0));
        assert!(drive(served.as_mut()).is_none(), "case=still-open");
        assert!(submitted.try_recv().is_ok(), "case=one-more");
    }

    #[test]
    fn an_oversized_frame_is_unserved_and_never_submitted_wh_120() {
        let node = |byte| NodeId::from_bytes([byte; 32]);
        let (deck, worker) = conn_pair(node(1), node(2)).expect("pair");
        let (deck, worker) = (RpcConn::new(deck), RpcConn::new(worker));
        let (requests, mut submitted) = mpsc::channel(8);
        let served = async move {
            let Ok(Incoming::Channel(channel)) = worker.accept().await else {
                panic!("case=channel");
            };
            serve(channel, requests).await
        };
        let owner = async move {
            let request = submitted.recv().await.expect("one request");
            assert_eq!(request.method, "app.a.b.c", "case=only-the-bounded-frame");
            assert!(request.payload.is_empty(), "case=only-the-bounded-frame");
            drop(request.reply.send(Some(Bytes::from_static(b"ok"))));
        };
        let deck_side = async move {
            let channel = deck.open_channel(INTENT_CHANNEL_ID).await.expect("open");
            let (mut writer, mut reader) = channel.split();
            for frame in [
                IntentFrame::new("app.a.b.c".to_owned(), vec![0; MAX_INTENT_BYTES + 1]),
                IntentFrame::new("a".repeat(INTENT_STREAM_METHOD_MAX_BYTES + 1), Vec::new()),
                IntentFrame::new("app.a.b.c".to_owned(), Vec::new()),
            ] {
                writer.write_postcard(&frame).await.expect("write");
            }
            let mut replies = Vec::new();
            for _ in 0..3 {
                replies.push(reader.read_postcard::<IntentReply>().await.expect("read"));
            }
            replies
        };
        let mut run = pin!(async {
            tokio::select! {
                _ = served => panic!("case=serve-ended"),
                (replies, ()) = async { tokio::join!(deck_side, owner) } => replies,
            }
        });
        let replies = complete(run.as_mut());
        let unserved = Some(IntentReply::Unserved);
        let ok = Some(IntentReply::Served(b"ok".to_vec()));
        assert_eq!(replies, [unserved.clone(), unserved, ok], "case=order");
    }
}
