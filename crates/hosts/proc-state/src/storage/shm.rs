//! A region in shared memory that survives `execve` (14-proc-state.md, rule 15).
//!
//! Linux: `memfd_create`. macOS: `shm_open`, then `shm_unlink` at once, so no name is left
//! behind. Both are mapped `MAP_SHARED`. This module never parses the bytes.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use super::Storage;

/// A region mapped from a memory fd. The fd keeps `FD_CLOEXEC` until the daemon clears it
/// for an upgrade.
#[derive(Debug)]
pub struct Shm {
    map: map::Map,
    fd: OwnedFd,
}

impl Shm {
    /// Maps a region fd inherited across `execve`. Its length is the fd's size.
    ///
    /// # Errors
    ///
    /// The OS error of `fstat` or `mmap`; `InvalidData` for an empty fd.
    pub fn open(fd: OwnedFd) -> io::Result<Self> {
        let len = rustix::fs::fstat(&fd)?.st_size;
        let len = usize::try_from(len).map_err(|_| io::ErrorKind::InvalidData)?;
        let map = map::Map::new(fd.as_fd(), len)?;
        Ok(Self { map, fd })
    }

    /// The region's fd.
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

impl Storage for Shm {
    fn create(len: usize) -> io::Result<Self> {
        let fd = new_fd()?;
        let size = u64::try_from(len).map_err(|_| io::ErrorKind::InvalidInput)?;
        rustix::fs::ftruncate(&fd, size)?;
        let map = map::Map::new(fd.as_fd(), len)?;
        Ok(Self { map, fd })
    }

    fn bytes(&self) -> &[u8] {
        self.map.bytes()
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        self.map.bytes_mut()
    }
}

/// A new anonymous memory fd with `FD_CLOEXEC`.
#[cfg(target_os = "linux")]
fn new_fd() -> io::Result<OwnedFd> {
    use rustix::fs::{MemfdFlags, memfd_create};
    Ok(memfd_create("latticed-proc", MemfdFlags::CLOEXEC)?)
}

/// A new anonymous memory fd with `FD_CLOEXEC`: a `shm_open` object, unlinked at once.
#[cfg(not(target_os = "linux"))]
fn new_fd() -> io::Result<OwnedFd> {
    use rustix::fs::Mode;
    use rustix::shm;
    /// Names tried before giving up; a clash needs another process with our pid and clock.
    const ATTEMPTS: u32 = 16;
    let pid = rustix::process::getpid().as_raw_nonzero().get();
    let clock = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let flags = shm::OFlags::CREATE | shm::OFlags::EXCL | shm::OFlags::RDWR;
    for attempt in 0..ATTEMPTS {
        // macOS names hold at most 31 bytes: "/lp.<pid>.<nonce>" in hex fits.
        let name = format!("/lp.{pid:x}.{:x}", clock.wrapping_add(attempt));
        match shm::open(name.as_str(), flags, Mode::RUSR | Mode::WUSR) {
            Ok(fd) => {
                shm::unlink(name.as_str())?;
                rustix::io::fcntl_setfd(&fd, rustix::io::FdFlags::CLOEXEC)?;
                return Ok(fd);
            }
            Err(rustix::io::Errno::EXIST) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

#[allow(
    unsafe_code,
    reason = "mmap, munmap and the slice over the mapping have no safe API (14-proc-state.md, Brick)"
)]
mod map {
    use std::io;
    use std::os::fd::BorrowedFd;
    use std::ptr::NonNull;

    use rustix::mm::{MapFlags, ProtFlags};

    /// A `MAP_SHARED` read-write mapping of a whole memory fd.
    #[derive(Debug)]
    pub(super) struct Map {
        ptr: NonNull<u8>,
        len: usize,
    }

    impl Map {
        pub(super) fn new(fd: BorrowedFd<'_>, len: usize) -> io::Result<Self> {
            if len == 0 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let prot = ProtFlags::READ | ProtFlags::WRITE;
            // SAFETY: a null hint lets the kernel pick a fresh range, so the mapping aliases
            // no Rust object. `fd` is a memfd or an unlinked shm object of exactly `len`
            // bytes (`ftruncate` at create, `fstat` at open). Only this process writes it: the
            // fd is `FD_CLOEXEC` except across our own `execve`, the old mapping is gone
            // after it, and a forked child shares the mapping only until its `exec`.
            let ptr = unsafe {
                rustix::mm::mmap(std::ptr::null_mut(), len, prot, MapFlags::SHARED, fd, 0)?
            };
            let ptr = NonNull::new(ptr.cast::<u8>()).ok_or(io::ErrorKind::Other)?;
            Ok(Self { ptr, len })
        }

        pub(super) fn bytes(&self) -> &[u8] {
            // SAFETY: `ptr..ptr+len` is our live mapping (see `new`), readable, and no
            // `&mut` to it exists while `&self` is borrowed.
            unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
        }

        pub(super) fn bytes_mut(&mut self) -> &mut [u8] {
            // SAFETY: as in `bytes`, writable, and `&mut self` makes this the only borrow.
            unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
        }
    }

    impl Drop for Map {
        fn drop(&mut self) {
            // SAFETY: unmaps exactly the range `new` mapped; no slice of it outlives
            // `&mut self`.
            if unsafe { rustix::mm::munmap(self.ptr.as_ptr().cast(), self.len) }.is_err() {
                // A failed munmap leaks the range; Drop cannot report it.
            }
        }
    }
}
