use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll};

use futures::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use super::{AsyncTcpStream, RawTcpStream, *};

#[expect(
    clippy::disallowed_types,
    reason = "guest unit test fake shares recorded stream calls with the test thread"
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
    read_data: Vec<u8>,
    read_offset: usize,
    written: Vec<u8>,
    reads: Vec<u64>,
    writes: Vec<usize>,
    shutdowns: usize,
}

#[derive(Clone)]
struct MemoryStream {
    state: Rc<TestMutex<MemoryState>>,
}

impl MemoryStream {
    fn new(read_data: Vec<u8>) -> (Self, Rc<TestMutex<MemoryState>>) {
        let state = Rc::new(TestMutex::new(MemoryState {
            read_data,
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

impl RawTcpStream for MemoryStream {
    fn read(&self, max_bytes: u64) -> BoxFuture<'_, Result<Vec<u8>, NetError>> {
        if max_bytes > MAX_TRANSFER_CHUNK_BYTES as u64 {
            return Box::pin(async { Err(NetError::TooLarge) });
        }
        let mut state = self.state.lock().expect("memory stream state");
        state.reads.push(max_bytes);
        let max = usize::try_from(max_bytes).unwrap_or(0);
        let start = state.read_offset.min(state.read_data.len());
        let end = start.saturating_add(max).min(state.read_data.len());
        let bytes = state.read_data[start..end].to_vec();
        state.read_offset = end;
        Box::pin(async move { Ok(bytes) })
    }

    fn write(&self, bytes: Vec<u8>) -> BoxFuture<'_, Result<u64, NetError>> {
        if bytes.len() > MAX_TRANSFER_CHUNK_BYTES {
            return Box::pin(async { Err(NetError::TooLarge) });
        }
        let mut state = self.state.lock().expect("memory stream state");
        state.writes.push(bytes.len());
        state.written.extend_from_slice(&bytes);
        let count = bytes.len() as u64;
        Box::pin(async move { Ok(count) })
    }

    fn shutdown(&self) -> BoxFuture<'_, Result<(), NetError>> {
        let state = Rc::clone(&self.state);
        Box::pin(async move {
            state.lock().expect("memory stream state").shutdowns += 1;
            Ok(())
        })
    }
}

#[test]
fn async_tcp_stream_implements_futures_io_read_write_and_close() {
    let (raw, state) = MemoryStream::new(b"hello".to_vec());
    let mut stream = AsyncTcpStream::new(raw);
    let mut cx = context();
    let mut buffer = [0_u8; 8];
    match Pin::new(&mut stream).poll_read(&mut cx, &mut buffer) {
        Poll::Ready(Ok(5)) => assert_eq!(&buffer[..5], b"hello"),
        other => panic!("unexpected read result: {other:?}"),
    }
    match Pin::new(&mut stream).poll_write(&mut cx, b"abc") {
        Poll::Ready(Ok(3)) => {}
        other => panic!("unexpected write result: {other:?}"),
    }
    match Pin::new(&mut stream).poll_close(&mut cx) {
        Poll::Ready(Ok(())) => {}
        other => panic!("unexpected close result: {other:?}"),
    }
    let state = state.lock().expect("state");
    assert_eq!(state.written, b"abc");
    assert_eq!(state.shutdowns, 1);
}

#[test]
fn async_tcp_stream_clamps_guest_chunks_for_large_futures_read_and_write() {
    let (raw, state) = MemoryStream::new(vec![b'z'; 200_000]);
    let mut stream = AsyncTcpStream::new(raw);
    let mut out = Vec::new();
    block_on(AsyncReadExt::read_to_end(&mut stream, &mut out)).expect("read_to_end");
    assert_eq!(out.len(), 200_000);
    assert!(out.iter().all(|byte| *byte == b'z'));
    {
        let state = state.lock().expect("state");
        assert!(state.reads.len() >= 4);
        assert!(state.reads.iter().all(|max| *max <= 65_536));
    }

    let (raw, state) = MemoryStream::new(Vec::new());
    let mut stream = AsyncTcpStream::new(raw);
    let payload = vec![b'y'; 200_000];
    block_on(AsyncWriteExt::write_all(&mut stream, &payload)).expect("write_all");
    let state = state.lock().expect("state");
    assert_eq!(state.written, payload);
    assert!(state.writes.len() >= 4);
    assert!(state.writes.iter().all(|len| *len <= 65_536));
    assert_eq!(state.shutdowns, 0);
}

struct StaleState {
    read_polls: usize,
    writes: usize,
    shutdowns: usize,
}

struct StaleReadStream {
    state: Rc<TestMutex<StaleState>>,
}

impl RawTcpStream for StaleReadStream {
    fn read(&self, _max_bytes: u64) -> BoxFuture<'_, Result<Vec<u8>, NetError>> {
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

    fn write(&self, bytes: Vec<u8>) -> BoxFuture<'_, Result<u64, NetError>> {
        let state = Rc::clone(&self.state);
        Box::pin(async move {
            state.lock().expect("stale state").writes += 1;
            Ok(bytes.len() as u64)
        })
    }

    fn shutdown(&self) -> BoxFuture<'_, Result<(), NetError>> {
        let state = Rc::clone(&self.state);
        Box::pin(async move {
            state.lock().expect("stale state").shutdowns += 1;
            Ok(())
        })
    }
}

#[test]
fn async_tcp_stream_discards_stale_pending_read_before_write_and_shutdown() {
    let state = Rc::new(TestMutex::new(StaleState {
        read_polls: 0,
        writes: 0,
        shutdowns: 0,
    }));
    let raw = StaleReadStream {
        state: Rc::clone(&state),
    };
    let mut stream = AsyncTcpStream::new(raw);
    let mut cx = context();
    let mut buffer = [0_u8; 8];
    assert!(matches!(
        Pin::new(&mut stream).poll_read(&mut cx, &mut buffer),
        Poll::Pending
    ));
    match Pin::new(&mut stream).poll_write(&mut cx, b"xy") {
        Poll::Ready(Ok(2)) => {}
        other => panic!("unexpected write result: {other:?}"),
    }
    {
        let state = state.lock().expect("stale state");
        assert_eq!(state.writes, 1);
        assert_eq!(state.read_polls, 1);
        assert_eq!(state.shutdowns, 0);
    }

    let state = Rc::new(TestMutex::new(StaleState {
        read_polls: 0,
        writes: 0,
        shutdowns: 0,
    }));
    let raw = StaleReadStream {
        state: Rc::clone(&state),
    };
    let mut stream = AsyncTcpStream::new(raw);
    assert!(matches!(
        Pin::new(&mut stream).poll_read(&mut cx, &mut buffer),
        Poll::Pending
    ));
    match Pin::new(&mut stream).poll_close(&mut cx) {
        Poll::Ready(Ok(())) => {}
        other => panic!("unexpected close result: {other:?}"),
    }
    let state = state.lock().expect("stale state");
    assert_eq!(state.shutdowns, 1);
    assert_eq!(state.read_polls, 1);
}

#[test]
fn async_tcp_stream_close_waits_for_shutdown_completion() {
    struct DelayedShutdown {
        polls: Rc<TestMutex<usize>>,
    }
    impl RawTcpStream for DelayedShutdown {
        fn read(&self, _max_bytes: u64) -> BoxFuture<'_, Result<Vec<u8>, NetError>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn write(&self, bytes: Vec<u8>) -> BoxFuture<'_, Result<u64, NetError>> {
            Box::pin(async move { Ok(bytes.len() as u64) })
        }
        fn shutdown(&self) -> BoxFuture<'_, Result<(), NetError>> {
            let polls = Rc::clone(&self.polls);
            Box::pin(futures::future::poll_fn(move |cx| {
                let mut polls = polls.lock().expect("shutdown polls");
                *polls += 1;
                if *polls == 1 {
                    cx.waker().wake_by_ref();
                    Poll::Pending
                } else {
                    Poll::Ready(Ok(()))
                }
            }))
        }
    }
    let polls = Rc::new(TestMutex::new(0));
    let mut stream = AsyncTcpStream::new(DelayedShutdown {
        polls: Rc::clone(&polls),
    });
    let mut cx = context();
    assert!(matches!(
        Pin::new(&mut stream).poll_close(&mut cx),
        Poll::Pending
    ));
    assert!(!stream.closed);
    assert_eq!(*polls.lock().expect("polls"), 1);
    assert!(matches!(
        Pin::new(&mut stream).poll_close(&mut cx),
        Poll::Ready(Ok(()))
    ));
    assert!(stream.closed);
    assert_eq!(*polls.lock().expect("polls"), 2);
}
