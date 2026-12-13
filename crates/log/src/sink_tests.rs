use super::LineSink;
use crate::limits::LOG_MAX_LINE_BYTES;
use crate::worker::Msg;
use std::io::Write;
use std::sync::mpsc::{TrySendError, sync_channel};
use std::thread;
use std::time::Duration;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::{Registry, fmt};

const CAPACITY: usize = 4;
const EMITTED: usize = 10;
/// Generous bound for a test machine; a blocking sink would never finish.
const DEADLINE: Duration = Duration::from_secs(10);

#[test]
fn a_full_buffer_drops_lines_instead_of_blocking() {
    // No writer thread drains `rx`: the channel fills after CAPACITY lines.
    let (tx, rx) = sync_channel(CAPACITY);
    let (done_tx, done_rx) = sync_channel(1);
    let emitter = thread::spawn(move || {
        let subscriber = Registry::default().with(
            fmt::layer()
                .json()
                .with_writer(LineSink::new(tx, LOG_MAX_LINE_BYTES)),
        );
        tracing::subscriber::with_default(subscriber, || {
            for seq in 0..EMITTED {
                tracing::info!(seq, "line");
            }
        });
        done_tx.send(()).unwrap();
    });
    done_rx
        .recv_timeout(DEADLINE)
        .expect("emitting into a full buffer must not block");
    emitter.join().unwrap();
    let kept: Vec<String> = rx
        .try_iter()
        .map(|msg| match msg {
            Msg::Line(line) => String::from_utf8(line).unwrap(),
            Msg::Shutdown => panic!("no shutdown was sent"),
        })
        .collect();
    // The oldest CAPACITY lines are kept; the newer ones are dropped.
    assert_eq!(kept.len(), CAPACITY);
    for (seq, line) in kept.iter().enumerate() {
        assert!(
            line.contains(&format!("\"seq\":{seq}")),
            "seq={seq} line={line}"
        );
    }
}

#[test]
fn a_line_after_shutdown_is_dropped() {
    let (tx, rx) = sync_channel(CAPACITY);
    let sink = LineSink::new(tx, LOG_MAX_LINE_BYTES);
    drop(rx);
    let mut writer = sink.make_writer();
    writer.write_all(b"{}\n").unwrap();
    // Dropping the writer sends; with the writer thread gone it must neither panic nor block.
    drop(writer);
    assert!(matches!(
        sink.tx.try_send(Msg::Shutdown),
        Err(TrySendError::Disconnected(_))
    ));
}
