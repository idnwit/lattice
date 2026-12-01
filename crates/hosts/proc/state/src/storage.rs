//! Where a region's bytes live: shared memory in the daemon, a `Vec` in tests.

mod heap;
mod shm;

pub use heap::Heap;
pub use shm::Shm;

/// A fixed-size byte region. It never grows or shrinks (14-proc-state.md › Region layout).
pub trait Storage: Sized {
    /// A new region of `len` zero bytes.
    ///
    /// # Errors
    ///
    /// The OS error when the memory cannot be created or mapped.
    fn create(len: usize) -> std::io::Result<Self>;

    /// The region's bytes.
    fn bytes(&self) -> &[u8];

    /// The region's bytes, for writing.
    fn bytes_mut(&mut self) -> &mut [u8];
}
