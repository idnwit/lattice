//! Frames of the intent channel between a deck and a worker (WH-103..WH-110).

use serde::{Deserialize, Serialize};

/// One intent from a deck: the PM-7 wire method and payload of the
/// equivalent one-shot call (WH-105).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntentFrame {
    method: String,
    payload: Vec<u8>,
}

impl IntentFrame {
    /// Builds a frame; the worker validates both parts on dispatch.
    #[must_use]
    pub const fn new(method: String, payload: Vec<u8>) -> Self {
        Self { method, payload }
    }

    /// Splits the frame into its wire method and payload.
    #[must_use]
    pub fn into_parts(self) -> (String, Vec<u8>) {
        (self.method, self.payload)
    }

    /// The wire method.
    #[must_use]
    pub fn method(&self) -> &str {
        &self.method
    }

    /// The payload bytes.
    #[must_use]
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
}

/// The worker's answer to one [`IntentFrame`], in frame order (WH-106).
///
/// Variant order is normative and append-only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum IntentReply {
    /// The exact response bytes of the equivalent one-shot call (WH-107).
    Served(Vec<u8>),
    /// A one-shot call would have been reset (WH-108).
    Unserved,
}

#[cfg(test)]
mod tests {
    use super::{IntentFrame, IntentReply};

    #[test]
    fn intent_stream_frames_encode_canonically_wh_103() {
        let frame = IntentFrame::new("a.b".to_owned(), vec![7]);
        let bytes = postcard::to_allocvec(&frame).expect("encode frame");
        assert_eq!(bytes, [3, b'a', b'.', b'b', 1, 7], "case=frame");
        for (reply, want) in [
            (IntentReply::Served(vec![0]), vec![0, 1, 0]),
            (IntentReply::Unserved, vec![1]),
        ] {
            let bytes = postcard::to_allocvec(&reply).expect("encode reply");
            assert_eq!(bytes, want, "case={reply:?}");
        }
    }
}
