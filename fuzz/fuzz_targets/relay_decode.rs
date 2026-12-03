//! Relay decoder: no panic on any bytes (01-transport.md, Relay invariant 1), peer control
//! included (13-path-control.md, invariant 9), and the link frames and session records
//! (16-link-handshake.md › Wire; D64 step 2). `seeds/relay_decode` holds one valid link frame
//! or record per file.
//!
//! ```sh
//! cd fuzz
//! mkdir -p corpus/relay_decode
//! cargo +nightly fuzz run relay_decode corpus/relay_decode seeds/relay_decode \
//!   -- -max_total_time=300
//! ```

#![no_main]

use lattice_relay_proto::{LinkMsg, LinkRecord, PeerMsg, SignedCandidates, classify, decode};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    drop(classify(data));
    drop(decode(data));
    std::hint::black_box(PeerMsg::decode(data));
    std::hint::black_box(SignedCandidates::decode(data));
    std::hint::black_box(LinkMsg::decode(data));
    std::hint::black_box(LinkRecord::decode(data));
});
