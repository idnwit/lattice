//! Harness tests of pushed reads (12-node.md, rule 17).

use super::Cmd;
use super::tests::{A, B, LIMIT, connected, read, streams};
use crate::msg::{READ_CHUNKS, Value};
use std::time::Duration;

#[test]
fn a_slow_reader_holds_the_writer_back() {
    // 12-node.md, rule 17 and invariant 19. The harness fails any push past the channel.
    // More than the stream's receive window (quinn-proto's 1.25 MB) and the channel.
    const BULK: usize = 3_000_000;
    let mut h = super::harness::Harness::new();
    let (a, b) = connected(&mut h);
    let (sa, sb) = streams(&mut h, a.key, b.key);
    let bytes = vec![9u8; BULK].into();
    let w = h.cmd(
        A,
        Cmd::Write {
            conn: a.key,
            stream: sa.id,
            bytes,
        },
    );
    h.run_for(Duration::from_secs(10));
    assert_eq!(h.queued(B, sb), READ_CHUNKS, "the channel is full");
    assert_eq!(h.take(A, w), None, "flow control holds the writer");
    let got = read(&mut h, B, sb, BULK).map(|v| v.len());
    assert_eq!(got, Ok(BULK));
    assert_eq!(h.wait(A, w, LIMIT), Some(Value::Done(Ok(()))));
}
