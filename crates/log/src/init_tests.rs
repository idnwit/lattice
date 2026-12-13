use super::*;
use crate::limits::LOG_STOP_WAIT;
use std::sync::mpsc::sync_channel;
use std::time::{Duration, Instant};

/// An output stuck like a full stdout pipe nobody reads, until `release` fires.
struct Stuck {
    release: Receiver<()>,
}

impl LineOutput for Stuck {
    fn write_line(&mut self, _line: &[u8]) -> io::Result<()> {
        // Err: the test ended without a release; unblocking is all that matters.
        self.release.recv().ok();
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn dropping_the_guard_never_waits_past_the_stop_bound_on_a_stuck_output() {
    let (tx, rx) = sync_channel(4);
    let (release_tx, release) = sync_channel(1);
    let guard = spawn_writer(tx.clone(), rx, Stuck { release }).unwrap();
    tx.send(Msg::Line(b"{}\n".to_vec())).unwrap();
    let unstick = LOG_STOP_WAIT * 3;
    std::thread::spawn(move || {
        std::thread::sleep(unstick);
        release_tx.send(()).ok();
    });
    let started = Instant::now();
    drop(guard);
    let elapsed = started.elapsed();
    assert!(
        elapsed < LOG_STOP_WAIT + Duration::from_millis(500),
        "case=bounded_stop elapsed={elapsed:?}"
    );
}

#[test]
fn stop_flushes_a_healthy_output_and_reports_it() {
    let dir = tempfile::tempdir().unwrap();
    let (_dispatch, guard) = build(
        &dir.path().join("logs"),
        "relay",
        Stderr::Off,
        Limits::DEFAULT,
        4,
    )
    .unwrap();
    assert!(guard.stop(), "case=flushed");
    assert!(guard.stop(), "case=second_stop_returns_at_once");
}
