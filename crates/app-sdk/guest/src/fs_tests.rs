use std::future::Future;
use std::io;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll};

use futures::io::{AsyncRead, AsyncReadExt, AsyncSeek, AsyncWrite, AsyncWriteExt};

use super::{AsyncFile, RawFile, *};

#[expect(
    clippy::disallowed_types,
    reason = "guest unit test fake shares recorded chunk calls with the test thread"
)]
type TestMutex<T> = std::sync::Mutex<T>;

fn context() -> Context<'static> {
    let waker = Box::leak(Box::new(futures::task::noop_waker()));
    Context::from_waker(waker)
}

fn block_on<F: Future>(future: F) -> F::Output {
    let waker = futures::task::noop_waker();
    let mut cx = Context::from_waker(&waker);
    let mut future = Box::pin(future);
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut cx) {
            return output;
        }
    }
}

#[derive(Default)]
struct MemoryState {
    data: Vec<u8>,
    offset: usize,
    reads: Vec<u64>,
    writes: Vec<usize>,
}

#[derive(Clone)]
struct MemoryFile {
    state: Rc<TestMutex<MemoryState>>,
}

impl MemoryFile {
    fn new(data: Vec<u8>) -> (Self, Rc<TestMutex<MemoryState>>) {
        let state = Rc::new(TestMutex::new(MemoryState {
            data,
            ..MemoryState::default()
        }));
        (
            Self {
                state: Rc::clone(&state),
            },
            state,
        )
    }
}

impl RawFile for MemoryFile {
    fn read(&self, max_bytes: u64) -> BoxFuture<'_, Result<Vec<u8>, FsError>> {
        if max_bytes > MAX_TRANSFER_CHUNK_BYTES as u64 {
            return Box::pin(async { Err(FsError::TooLarge) });
        }
        let mut state = self.state.lock().expect("memory file state");
        state.reads.push(max_bytes);
        let max = usize::try_from(max_bytes).unwrap_or(0);
        let start = state.offset.min(state.data.len());
        let end = start.saturating_add(max).min(state.data.len());
        let bytes = state.data[start..end].to_vec();
        state.offset = end;
        Box::pin(async move { Ok(bytes) })
    }

    fn write(&self, bytes: Vec<u8>) -> BoxFuture<'_, Result<u64, FsError>> {
        if bytes.len() > MAX_TRANSFER_CHUNK_BYTES {
            return Box::pin(async { Err(FsError::TooLarge) });
        }
        let mut state = self.state.lock().expect("memory file state");
        state.writes.push(bytes.len());
        let end = state.offset.saturating_add(bytes.len());
        if state.data.len() < end {
            state.data.resize(end, 0);
        }
        let offset = state.offset;
        state.data[offset..end].copy_from_slice(&bytes);
        state.offset = end;
        let count = bytes.len() as u64;
        Box::pin(async move { Ok(count) })
    }

    fn seek(&self, offset: i64, whence: SeekWhence) -> BoxFuture<'_, Result<u64, FsError>> {
        let mut state = self.state.lock().expect("memory file state");
        let base = match whence {
            SeekWhence::Start => 0,
            SeekWhence::Current => i64::try_from(state.offset).unwrap_or(i64::MAX),
            SeekWhence::End => i64::try_from(state.data.len()).unwrap_or(i64::MAX),
        };
        let Some(next) = base.checked_add(offset) else {
            return Box::pin(async { Err(FsError::Io) });
        };
        if next < 0 {
            return Box::pin(async { Err(FsError::Io) });
        }
        state.offset = usize::try_from(next).unwrap_or(usize::MAX);
        Box::pin(async move { Ok(next as u64) })
    }

    fn stat(&self) -> BoxFuture<'_, Result<Entry, FsError>> {
        Box::pin(async { Err(FsError::Denied) })
    }
}

#[test]
fn async_file_implements_futures_io_read_write_and_seek() {
    let (raw, state) = MemoryFile::new(b"abcdef".to_vec());
    let mut file = AsyncFile::new(raw);
    let mut cx = context();
    let mut buffer = [0_u8; 8];
    match Pin::new(&mut file).poll_read(&mut cx, &mut buffer) {
        Poll::Ready(Ok(6)) => assert_eq!(&buffer[..6], b"abcdef"),
        other => panic!("unexpected read result: {other:?}"),
    }
    match Pin::new(&mut file).poll_write(&mut cx, b"xy") {
        Poll::Ready(Ok(2)) => {}
        other => panic!("unexpected write result: {other:?}"),
    }
    assert!(matches!(
        Pin::new(&mut file).poll_flush(&mut cx),
        Poll::Ready(Ok(()))
    ));
    match Pin::new(&mut file).poll_seek(&mut cx, io::SeekFrom::Start(5)) {
        Poll::Ready(Ok(5)) => {}
        other => panic!("unexpected seek result: {other:?}"),
    }
    match Pin::new(&mut file).poll_seek(&mut cx, io::SeekFrom::Current(-1)) {
        Poll::Ready(Ok(4)) => {}
        other => panic!("unexpected seek result: {other:?}"),
    }
    match Pin::new(&mut file).poll_seek(&mut cx, io::SeekFrom::End(0)) {
        Poll::Ready(Ok(8)) => {}
        other => panic!("unexpected seek result: {other:?}"),
    }
    assert!(matches!(
        Pin::new(&mut file).poll_close(&mut cx),
        Poll::Ready(Ok(()))
    ));
    assert!(
        state
            .lock()
            .expect("state")
            .reads
            .iter()
            .all(|max| *max <= 65_536)
    );
}

#[test]
fn async_file_clamps_guest_chunks_for_large_futures_read_and_write() {
    let data = vec![b'a'; 200_000];
    let (raw, state) = MemoryFile::new(data);
    let mut file = AsyncFile::new(raw);
    let mut out = Vec::new();
    block_on(AsyncReadExt::read_to_end(&mut file, &mut out)).expect("read_to_end");
    assert_eq!(out.len(), 200_000);
    assert!(out.iter().all(|byte| *byte == b'a'));
    {
        let state = state.lock().expect("state");
        assert!(state.reads.len() >= 4);
        assert!(state.reads.iter().all(|max| *max <= 65_536));
    }

    let (raw, state) = MemoryFile::new(Vec::new());
    let mut file = AsyncFile::new(raw);
    let payload = vec![b'b'; 200_000];
    block_on(AsyncWriteExt::write_all(&mut file, &payload)).expect("write_all");
    let state = state.lock().expect("state");
    assert_eq!(state.data, payload);
    assert!(state.writes.len() >= 4);
    assert!(state.writes.iter().all(|len| *len <= 65_536));
}

struct StaleState {
    read_polls: usize,
    writes: usize,
}

struct StaleReadFile {
    state: Rc<TestMutex<StaleState>>,
}

impl RawFile for StaleReadFile {
    fn read(&self, _max_bytes: u64) -> BoxFuture<'_, Result<Vec<u8>, FsError>> {
        let state = Rc::clone(&self.state);
        Box::pin(futures::future::poll_fn(move |cx| {
            let mut state = state.lock().expect("stale state");
            state.read_polls += 1;
            if state.read_polls == 1 {
                cx.waker().wake_by_ref();
                Poll::Pending
            } else {
                Poll::Ready(Ok(vec![b'r'; 4]))
            }
        }))
    }

    fn write(&self, bytes: Vec<u8>) -> BoxFuture<'_, Result<u64, FsError>> {
        let state = Rc::clone(&self.state);
        Box::pin(async move {
            state.lock().expect("stale state").writes += 1;
            Ok(bytes.len() as u64)
        })
    }

    fn seek(&self, offset: i64, _whence: SeekWhence) -> BoxFuture<'_, Result<u64, FsError>> {
        Box::pin(async move { Ok(offset.max(0) as u64) })
    }

    fn stat(&self) -> BoxFuture<'_, Result<Entry, FsError>> {
        Box::pin(async { Err(FsError::Denied) })
    }
}

#[cfg(feature = "v1_4")]
#[test]
fn v1_4_fs_statvfs_and_usage_record_are_exposed() {
    let usage = FsUsage {
        total: 4096,
        used: 1024,
    };
    assert_eq!(usage.total, 4096);
    assert_eq!(usage.used, 1024);
    let _ = statvfs;
}

#[test]
fn async_file_discards_stale_pending_read_before_write_and_close() {
    let state = Rc::new(TestMutex::new(StaleState {
        read_polls: 0,
        writes: 0,
    }));
    let raw = StaleReadFile {
        state: Rc::clone(&state),
    };
    let mut file = AsyncFile::new(raw);
    let mut cx = context();
    let mut buffer = [0_u8; 8];
    assert!(matches!(
        Pin::new(&mut file).poll_read(&mut cx, &mut buffer),
        Poll::Pending
    ));
    match Pin::new(&mut file).poll_write(&mut cx, b"xy") {
        Poll::Ready(Ok(2)) => {}
        other => panic!("unexpected write result: {other:?}"),
    }
    {
        let state = state.lock().expect("stale state");
        assert_eq!(state.writes, 1);
        assert_eq!(state.read_polls, 1);
    }

    let state = Rc::new(TestMutex::new(StaleState {
        read_polls: 0,
        writes: 0,
    }));
    let raw = StaleReadFile {
        state: Rc::clone(&state),
    };
    let mut file = AsyncFile::new(raw);
    assert!(matches!(
        Pin::new(&mut file).poll_read(&mut cx, &mut buffer),
        Poll::Pending
    ));
    assert!(matches!(
        Pin::new(&mut file).poll_close(&mut cx),
        Poll::Ready(Ok(()))
    ));
    assert!(matches!(
        Pin::new(&mut file).poll_write(&mut cx, b"xy"),
        Poll::Ready(Err(_))
    ));
    assert_eq!(state.lock().expect("stale state").read_polls, 1);
}
