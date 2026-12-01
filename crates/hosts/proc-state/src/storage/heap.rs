//! A region on the heap: tests and proptests.

use super::Storage;

/// A region held in a `Vec<u8>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heap(Vec<u8>);

impl Heap {
    /// A region over bytes read back from another region (the `resume` path in tests).
    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
}

impl Storage for Heap {
    fn create(len: usize) -> std::io::Result<Self> {
        Ok(Self(vec![0; len]))
    }

    fn bytes(&self) -> &[u8] {
        &self.0
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }
}
