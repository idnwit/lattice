//! Pairing stream decoder: no panic on any bytes, split anywhere (specs/core/01-connectivity.md,
//! Invariant 4).
//!
//! The first byte picks the read size, so one input also covers split frames.
//! Seeds: real `PairRequest` frames in `seeds/`. libFuzzer writes new inputs into the FIRST
//! corpus dir only, so that dir must be `corpus/` (gitignored), never the seeds:
//!
//! ```sh
//! cd fuzz
//! mkdir -p corpus/pair_request_decode
//! cargo +nightly fuzz run pair_request_decode corpus/pair_request_decode \
//!     seeds/pair_request_decode -- -max_total_time=300
//! ```

#![no_main]

use lattice_sync_proto::{FrameDecoder, PAIR_FRAME_MAX};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&chunk, bytes)) = data.split_first() else {
        return;
    };
    let mut dec = FrameDecoder::with_max(PAIR_FRAME_MAX);
    for piece in bytes.chunks(usize::from(chunk).max(1)) {
        dec.push(piece);
        // A framing error ends the stream; any outcome is fine as long as it returns.
        while let Ok(Some(_)) = dec.next() {}
    }
});
