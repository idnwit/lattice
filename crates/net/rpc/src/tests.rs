//! Deterministic in-process integration tests.

use crate::call::Incoming;
use crate::codec::{MAX_FRAME_LEN, StreamHeader, encode_header};
use crate::conn::{RpcConn, RpcPeer};
use crate::error::RpcError;
use crate::wire::{read_frame, write_frame};
use lattice_link_contract::NodeId;
use lattice_reliable_contract::{
    CloseReason, ReliableConn, ReliableError, ReliableRecvStream, ReliableSendStream,
    ReliableTransport,
};
use std::future::{self, Future};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, JoinHandle};

const QUEUE_BOUND: usize = 16;

#[derive(Debug)]
enum StreamEvent {
    Data(Vec<u8>),
    Finish,
    Reset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FakeSendState {
    Open,
    Finished,
    Reset,
}

struct FakeSend {
    tx: SyncSender<StreamEvent>,
    state: FakeSendState,
}

impl FakeSend {
    fn write_now(&mut self, bytes: &[u8]) -> Result<(), ReliableError> {
        if self.state != FakeSendState::Open {
            return Err(ReliableError::Closed);
        }
        if bytes.is_empty() {
            return Ok(());
        }
        self.tx
            .send(StreamEvent::Data(bytes.to_vec()))
            .map_err(|_| ReliableError::Closed)
    }
}

impl ReliableSendStream for FakeSend {
    fn write_all(
        &mut self,
        bytes: &[u8],
    ) -> impl Future<Output = Result<(), ReliableError>> + Send {
        let result = self.write_now(bytes);
        future::ready(result)
    }

    fn finish(&mut self) -> Result<(), ReliableError> {
        if self.state != FakeSendState::Open {
            return Err(ReliableError::Closed);
        }
        self.tx
            .send(StreamEvent::Finish)
            .map_err(|_| ReliableError::Closed)?;
        self.state = FakeSendState::Finished;
        Ok(())
    }

    fn reset(&mut self) -> Result<(), ReliableError> {
        if self.state != FakeSendState::Open {
            return Err(ReliableError::Closed);
        }
        self.tx
            .send(StreamEvent::Reset)
            .map_err(|_| ReliableError::Closed)?;
        self.state = FakeSendState::Reset;
        Ok(())
    }
}

struct FakeRecv {
    rx: Receiver<StreamEvent>,
    pending: Vec<u8>,
}

impl FakeRecv {
    fn read_now(&mut self, buf: &mut [u8]) -> Result<Option<usize>, ReliableError> {
        if buf.is_empty() {
            return Ok(Some(0));
        }
        if self.pending.is_empty() {
            match self.rx.recv() {
                Ok(StreamEvent::Data(data)) => self.pending = data,
                Ok(StreamEvent::Finish) => return Ok(None),
                Ok(StreamEvent::Reset) => return Err(ReliableError::Closed),
                Err(_) => return Err(ReliableError::Closed),
            }
        }
        let len = self.pending.len().min(buf.len());
        buf[..len].copy_from_slice(&self.pending[..len]);
        self.pending.drain(..len);
        Ok(Some(len))
    }
}

impl ReliableRecvStream for FakeRecv {
    fn read(
        &mut self,
        buf: &mut [u8],
    ) -> impl Future<Output = Result<Option<usize>, ReliableError>> + Send {
        let result = self.read_now(buf);
        future::ready(result)
    }
}

type FakeStreamPair = (FakeSend, FakeRecv);

struct FakeConn {
    remote: NodeId,
    peer_incoming: SyncSender<FakeStreamPair>,
    incoming_requests: SyncSender<SyncSender<FakeStreamPair>>,
}

impl FakeConn {
    fn open_now(&self) -> Result<FakeStreamPair, ReliableError> {
        let (to_remote_tx, to_remote_rx) = sync_channel(QUEUE_BOUND);
        let (from_remote_tx, from_remote_rx) = sync_channel(QUEUE_BOUND);
        let local = (
            FakeSend {
                tx: to_remote_tx,
                state: FakeSendState::Open,
            },
            FakeRecv {
                rx: from_remote_rx,
                pending: Vec::new(),
            },
        );
        let remote = (
            FakeSend {
                tx: from_remote_tx,
                state: FakeSendState::Open,
            },
            FakeRecv {
                rx: to_remote_rx,
                pending: Vec::new(),
            },
        );
        self.peer_incoming
            .send(remote)
            .map_err(|_| ReliableError::Closed)?;
        Ok(local)
    }

    fn accept_now(&self) -> Result<FakeStreamPair, ReliableError> {
        let (reply_tx, reply_rx) = sync_channel(1);
        self.incoming_requests
            .send(reply_tx)
            .map_err(|_| ReliableError::Closed)?;
        reply_rx.recv().map_err(|_| ReliableError::Closed)
    }
}

impl ReliableConn for FakeConn {
    type Send = FakeSend;
    type Recv = FakeRecv;

    fn open_bi(
        &self,
    ) -> impl Future<Output = Result<(Self::Send, Self::Recv), ReliableError>> + Send {
        future::ready(self.open_now())
    }

    fn accept_bi(
        &self,
    ) -> impl Future<Output = Result<(Self::Send, Self::Recv), ReliableError>> + Send {
        future::ready(self.accept_now())
    }

    fn remote_id(&self) -> NodeId {
        self.remote
    }

    fn close(&self, _reason: CloseReason) {}
}

fn direct_stream_pair() -> (FakeStreamPair, FakeStreamPair) {
    let (a_to_b_tx, a_to_b_rx) = sync_channel(QUEUE_BOUND);
    let (b_to_a_tx, b_to_a_rx) = sync_channel(QUEUE_BOUND);
    let a = (
        FakeSend {
            tx: a_to_b_tx,
            state: FakeSendState::Open,
        },
        FakeRecv {
            rx: b_to_a_rx,
            pending: Vec::new(),
        },
    );
    let b = (
        FakeSend {
            tx: b_to_a_tx,
            state: FakeSendState::Open,
        },
        FakeRecv {
            rx: a_to_b_rx,
            pending: Vec::new(),
        },
    );
    (a, b)
}

fn handoff_broker<T: Send + 'static>(incoming: Receiver<T>) -> SyncSender<SyncSender<T>> {
    let (request_tx, request_rx) = sync_channel::<SyncSender<T>>(QUEUE_BOUND);
    thread::spawn(move || {
        while let Ok(reply) = request_rx.recv() {
            let Ok(item) = incoming.recv() else {
                break;
            };
            if reply.send(item).is_err() {
                break;
            }
        }
    });
    request_tx
}

fn raw_conn_pair() -> (FakeConn, FakeConn) {
    let (a_in_tx, a_in_rx) = sync_channel(QUEUE_BOUND);
    let (b_in_tx, b_in_rx) = sync_channel(QUEUE_BOUND);
    let a = FakeConn {
        remote: NodeId::from_bytes([2; 32]),
        peer_incoming: b_in_tx,
        incoming_requests: handoff_broker(a_in_rx),
    };
    let b = FakeConn {
        remote: NodeId::from_bytes([1; 32]),
        peer_incoming: a_in_tx,
        incoming_requests: handoff_broker(b_in_rx),
    };
    (a, b)
}

fn conn_pair() -> (RpcConn<FakeConn>, RpcConn<FakeConn>) {
    let (a, b) = raw_conn_pair();
    (RpcConn::new(a), RpcConn::new(b))
}

struct FakeTransport {
    local: NodeId,
    peer_incoming: SyncSender<FakeConn>,
    incoming_requests: SyncSender<SyncSender<FakeConn>>,
}

impl FakeTransport {
    fn connect_now(&self, peer: NodeId) -> Result<FakeConn, ReliableError> {
        if peer == self.local {
            return Err(ReliableError::Refused);
        }
        let (local_conn, remote_conn) = raw_conn_pair();
        self.peer_incoming
            .send(remote_conn)
            .map_err(|_| ReliableError::Closed)?;
        Ok(local_conn)
    }

    fn accept_now(&self) -> Result<(NodeId, FakeConn), ReliableError> {
        let (reply_tx, reply_rx) = sync_channel(1);
        self.incoming_requests
            .send(reply_tx)
            .map_err(|_| ReliableError::Closed)?;
        let conn = reply_rx.recv().map_err(|_| ReliableError::Closed)?;
        Ok((conn.remote_id(), conn))
    }
}

impl ReliableTransport for FakeTransport {
    type Conn = FakeConn;

    fn connect(
        &self,
        peer: NodeId,
    ) -> impl Future<Output = Result<Self::Conn, ReliableError>> + Send {
        future::ready(self.connect_now(peer))
    }

    fn accept(&self) -> impl Future<Output = Result<(NodeId, Self::Conn), ReliableError>> + Send {
        future::ready(self.accept_now())
    }

    fn local_id(&self) -> NodeId {
        self.local
    }

    fn shutdown(&self) -> impl Future<Output = ()> + Send {
        future::ready(())
    }

    fn network_changed(&self) {}
}

fn transport_pair() -> (RpcPeer<FakeTransport>, RpcPeer<FakeTransport>) {
    let (a_in_tx, a_in_rx) = sync_channel(QUEUE_BOUND);
    let (b_in_tx, b_in_rx) = sync_channel(QUEUE_BOUND);
    let a = FakeTransport {
        local: NodeId::from_bytes([1; 32]),
        peer_incoming: b_in_tx,
        incoming_requests: handoff_broker(a_in_rx),
    };
    let b = FakeTransport {
        local: NodeId::from_bytes([2; 32]),
        peer_incoming: a_in_tx,
        incoming_requests: handoff_broker(b_in_rx),
    };
    (RpcPeer::new(a), RpcPeer::new(b))
}

struct ThreadWaker(thread::Thread);

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        match Pin::as_mut(&mut future).poll(&mut context) {
            Poll::Ready(output) => return output,
            Poll::Pending => thread::park(),
        }
    }
}

fn spawn_server<F>(future: F) -> JoinHandle<Result<(), RpcError>>
where
    F: Future<Output = Result<(), RpcError>> + Send + 'static,
{
    thread::spawn(move || block_on(future))
}

#[cfg(feature = "testkit")]
mod fixtures {
    use super::*;
    use crate::MethodRouter;
    use crate::testkit::{EchoReq, EchoResp, StreamMeta, StreamReq, install_test_methods};

    pub(super) fn test_router() -> MethodRouter<FakeSend> {
        let mut router = MethodRouter::new();
        install_test_methods(&mut router);
        router
    }

    pub(super) fn spawn_call_server(
        server: RpcConn<FakeConn>,
        router: MethodRouter<FakeSend>,
    ) -> JoinHandle<Result<(), RpcError>> {
        spawn_server(async move {
            let incoming = server.accept().await?;
            let Incoming::Call(call) = incoming else {
                panic!("case=expected-call");
            };
            router.dispatch(call).await
        })
    }

    #[test]
    fn unary_echo_end_to_end_over_fake_transport_and_conn() {
        let (client_peer, server_peer) = transport_pair();
        let server = spawn_server(async move {
            let (_peer, server) = server_peer.accept().await?;
            let incoming = server.accept().await?;
            let Incoming::Call(call) = incoming else {
                panic!("case=expected-call");
            };
            test_router().dispatch(call).await
        });
        block_on(async {
            let client = client_peer
                .connect(NodeId::from_bytes([2; 32]))
                .await
                .expect("connect");
            let response: EchoResp = client
                .unary_call("test.echo", &EchoReq::new(b"hello".to_vec()))
                .await
                .expect("echo call");
            assert_eq!(
                response,
                EchoResp::Ok {
                    data: b"hello".to_vec()
                },
                "case=echo"
            );
        });
        server.join().expect("server thread").expect("serve echo");
    }

    #[test]
    fn echo_bounds_error_is_response_not_reset() {
        let (client, server) = conn_pair();
        let server = spawn_call_server(server, test_router());
        block_on(async {
            let request = EchoReq::new(vec![7; 4097]);
            let response: EchoResp = client
                .unary_call("test.echo", &request)
                .await
                .expect("echo bounds response");
            assert!(matches!(response, EchoResp::Err { .. }), "case=echo-err");
        });
        server
            .join()
            .expect("server thread")
            .expect("serve echo error");
    }

    #[test]
    fn streamed_test_stream_metadata_and_exact_payload() {
        let (client, server) = conn_pair();
        let server = spawn_call_server(server, test_router());
        block_on(async {
            let request = StreamReq::new(4, 3);
            let mut response = client
                .streamed_call::<_, StreamMeta>("test.stream", &request)
                .await
                .expect("stream call");
            assert_eq!(
                response.metadata(),
                &StreamMeta::Meta { total_len: 12 },
                "case=meta"
            );
            let mut payload = Vec::new();
            let mut buf = [0_u8; 5];
            while let Some(n) = response.read_payload(&mut buf).await.expect("payload") {
                payload.extend_from_slice(&buf[..n]);
                if n == 0 {
                    panic!("case=zero-payload-read");
                }
            }
            let want = [0, 0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3];
            assert_eq!(payload, want, "case=payload");
        });
        server.join().expect("server thread").expect("serve stream");
    }

    #[test]
    fn streamed_bounds_error_has_metadata_and_no_payload() {
        let (client, server) = conn_pair();
        let server = spawn_call_server(server, test_router());
        block_on(async {
            let request = StreamReq::new(1025, 1);
            let mut response = client
                .streamed_call::<_, StreamMeta>("test.stream", &request)
                .await
                .expect("stream error call");
            assert!(
                matches!(response.metadata(), StreamMeta::Err { .. }),
                "case=meta-err"
            );
            let mut buf = [0_u8; 1];
            assert_eq!(
                response.read_payload(&mut buf).await.expect("eof"),
                None,
                "case=no-payload"
            );
        });
        server
            .join()
            .expect("server thread")
            .expect("serve stream error");
    }

    #[test]
    fn cancellation_is_explicit_reset() {
        let (client, server) = conn_pair();
        let server = spawn_call_server(server, test_router());
        block_on(async {
            let mut call = client.open_call("test.echo").await.expect("open");
            call.write_request(&EchoReq::new(b"x".to_vec()))
                .await
                .expect("request");
            call.cancel().expect("cancel");
        });
        let error = server
            .join()
            .expect("server thread")
            .expect_err("reset request");
        assert!(
            matches!(error, RpcError::Reliable(ReliableError::Closed)),
            "case=reset"
        );
    }

    #[test]
    fn simultaneous_same_id_test_channels_are_independent() {
        let (client, server) = conn_pair();
        let server = spawn_server(async move {
            for want in [b"one".as_slice(), b"two".as_slice()] {
                let incoming = server.accept().await?;
                let Incoming::Channel(channel) = incoming else {
                    panic!("case=expected-channel");
                };
                assert_eq!(channel.channel_id(), 1, "case=test-channel-id");
                let (_writer, mut reader) = channel.split();
                assert_eq!(
                    reader.read_message().await?.as_deref(),
                    Some(want),
                    "case=channel-msg"
                );
            }
            Ok(())
        });
        block_on(async {
            let first = client.open_channel(1).await.expect("first channel");
            let second = client.open_channel(1).await.expect("second channel");
            let (mut first_writer, _) = first.split();
            let (mut second_writer, _) = second.split();
            first_writer.write_message(b"one").await.expect("write one");
            second_writer
                .write_message(b"two")
                .await
                .expect("write two");
        });
        server.join().expect("server thread").expect("channels");
    }
}

#[test]
fn rpc_box_future_boxes_sendable_handler_futures() {
    use crate::RpcBoxFuture;
    fn assert_send<T: Send>(value: T) -> T {
        value
    }
    let future: RpcBoxFuture<'static, u8> = assert_send(Box::pin(async { 7 }));
    assert_eq!(block_on(future), 7, "case=boxed-future");
}

#[test]
fn unknown_method_resets_call_stream() {
    let (client, server) = conn_pair();
    let server = spawn_server(async move {
        let incoming = server.accept().await?;
        let Incoming::Call(call) = incoming else {
            panic!("case=expected-call");
        };
        crate::MethodRouter::<FakeSend>::new().dispatch(call).await
    });
    block_on(async {
        let error = client
            .unary_call::<u8, u8>("missing.method", &1)
            .await
            .expect_err("unknown method");
        assert!(
            matches!(error, RpcError::Reliable(ReliableError::Closed)),
            "case=unknown-reset"
        );
    });
    let error = server.join().expect("server thread").expect_err("unknown");
    assert!(
        matches!(error, RpcError::UnknownMethod(_)),
        "case=server-unknown"
    );
}

#[test]
fn unknown_channel_resets_stream() {
    let (client, server) = conn_pair();
    let server = spawn_server(async move {
        let error = match server.accept().await {
            Err(error) => error,
            Ok(_) => panic!("case=unknown-channel-accepted"),
        };
        assert!(
            matches!(error, RpcError::UnknownChannel(99)),
            "case=accept-unknown"
        );
        Ok(())
    });
    block_on(async {
        let (mut send, mut recv) = client.conn().open_bi().await.expect("open");
        let header = encode_header(&StreamHeader::Channel { channel_id: 99 }).expect("header");
        write_frame(&mut send, header.as_ref())
            .await
            .expect("write header");
        let mut buf = [0_u8; 1];
        let error = recv.read(&mut buf).await.expect_err("reset observed");
        assert!(matches!(error, ReliableError::Closed), "case=channel-reset");
    });
    server
        .join()
        .expect("server thread")
        .expect("unknown channel");
}

#[test]
fn malformed_header_resets_stream() {
    let (client, server) = conn_pair();
    let server = spawn_server(async move {
        let error = match server.accept().await {
            Err(error) => error,
            Ok(_) => panic!("case=malformed-header-accepted"),
        };
        assert!(
            matches!(error, RpcError::MalformedHeader),
            "case=accept-malformed"
        );
        Ok(())
    });
    block_on(async {
        let (mut send, mut recv) = client.conn().open_bi().await.expect("open");
        write_frame(&mut send, &[0xff])
            .await
            .expect("write malformed");
        let mut buf = [0_u8; 1];
        let error = recv.read(&mut buf).await.expect_err("reset observed");
        assert!(
            matches!(error, ReliableError::Closed),
            "case=malformed-reset"
        );
    });
    server
        .join()
        .expect("server thread")
        .expect("malformed header");
}

#[test]
fn channel_half_close_delivers_frames_then_eof() {
    let (client, server) = conn_pair();
    let server = spawn_server(async move {
        let incoming = server.accept().await?;
        let Incoming::Channel(channel) = incoming else {
            panic!("case=expected-channel");
        };
        let (_writer, mut reader) = channel.split();
        assert_eq!(
            reader.read_message().await?.as_deref(),
            Some(b"ping".as_slice()),
            "case=frame"
        );
        assert_eq!(reader.read_message().await?, None, "case=half-close");
        Ok(())
    });
    block_on(async {
        let channel = client.open_channel(0).await.expect("sync channel");
        let (mut writer, _reader) = channel.split();
        writer.write_message(b"ping").await.expect("write");
        writer.finish().expect("finish");
    });
    server.join().expect("server thread").expect("half close");
}

#[test]
fn frame_reader_rejects_mid_frame_finish() {
    block_on(async {
        let ((mut send, _), (_, mut recv)) = direct_stream_pair();
        send.write_all(&[0, 0]).await.expect("partial prefix");
        send.finish().expect("finish");
        let error = read_frame(&mut recv).await.expect_err("mid-frame fin");
        assert!(
            matches!(error, RpcError::FrameTruncated),
            "case=mid-frame-fin"
        );
    });
}

#[test]
fn frame_reader_rejects_oversize_before_allocating_payload() {
    block_on(async {
        let ((mut send, _), (_, mut recv)) = direct_stream_pair();
        let len = (MAX_FRAME_LEN + 1) as u32;
        send.write_all(&len.to_be_bytes())
            .await
            .expect("oversize prefix");
        let error = read_frame(&mut recv).await.expect_err("oversize");
        assert!(
            matches!(error, RpcError::FrameOversize { .. }),
            "case=oversize"
        );
    });
}

#[cfg(not(feature = "testkit"))]
#[test]
fn test_channel_requires_explicit_testkit_feature() {
    let (client, _server) = conn_pair();
    block_on(async {
        let error = match client.open_channel(1).await {
            Err(error) => error,
            Ok(_) => panic!("case=test-channel-opened"),
        };
        assert!(
            matches!(error, RpcError::UnknownChannel(1)),
            "case=testkit-gate"
        );
    });
}

fn echo_bytes_router() -> crate::MethodRouter<FakeSend> {
    let mut router = crate::MethodRouter::new();
    router.register_unary("test.echo", |request| async move { Ok(request) });
    router
}

async fn write_raw_call(client: &RpcConn<FakeConn>, method: &str, frames: &[&[u8]]) {
    let (mut send, mut recv) = client.conn().open_bi().await.expect("open");
    let header = encode_header(&StreamHeader::Call {
        method: method.to_owned(),
    })
    .expect("header");
    write_frame(&mut send, header.as_ref())
        .await
        .expect("write header");
    for frame in frames {
        write_frame(&mut send, frame).await.expect("write frame");
    }
    send.finish().expect("finish");
    // Keep the stream halves alive until the server reacts.
    let mut buf = [0_u8; 1];
    drop(recv.read(&mut buf).await);
}

#[test]
fn unary_request_with_extra_frame_fails_dispatch() {
    let (client, server) = conn_pair();
    let server = spawn_server(async move {
        let incoming = server.accept().await?;
        let Incoming::Call(call) = incoming else {
            panic!("case=expected-call");
        };
        echo_bytes_router().dispatch(call).await
    });
    block_on(write_raw_call(&client, "test.echo", &[&[1], &[2]]));
    let error = server
        .join()
        .expect("server thread")
        .expect_err("extra request frame");
    assert!(
        matches!(error, RpcError::ExtraFrame { context } if context == "call request"),
        "case=request-extra-frame"
    );
}

#[test]
fn unary_request_missing_fails_dispatch() {
    let (client, server) = conn_pair();
    let server = spawn_server(async move {
        let incoming = server.accept().await?;
        let Incoming::Call(call) = incoming else {
            panic!("case=expected-call");
        };
        echo_bytes_router().dispatch(call).await
    });
    block_on(write_raw_call(&client, "test.echo", &[]));
    let error = server
        .join()
        .expect("server thread")
        .expect_err("missing request frame");
    assert!(
        matches!(error, RpcError::MissingRequest),
        "case=missing-request"
    );
}

#[test]
fn unary_response_with_extra_frame_fails_caller() {
    use crate::wire::read_one_frame_then_fin;
    let (client, server) = conn_pair();
    let server = spawn_server(async move {
        let incoming = server.accept().await?;
        let Incoming::Call(call) = incoming else {
            panic!("case=expected-call");
        };
        let (mut send, mut recv) = (call.send, call.recv);
        read_one_frame_then_fin(&mut recv, RpcError::MissingRequest, "call request").await?;
        write_frame(&mut send, &[1]).await?;
        write_frame(&mut send, &[2]).await?;
        send.finish()?;
        Ok(())
    });
    block_on(async {
        let error = client
            .unary_call::<u8, u8>("test.echo", &1)
            .await
            .expect_err("extra response frame");
        assert!(
            matches!(error, RpcError::ExtraFrame { context } if context == "unary response"),
            "case=response-extra-frame"
        );
    });
    server.join().expect("server thread").expect("serve");
}

#[test]
fn unary_response_missing_fails_caller() {
    use crate::wire::read_one_frame_then_fin;
    let (client, server) = conn_pair();
    let server = spawn_server(async move {
        let incoming = server.accept().await?;
        let Incoming::Call(call) = incoming else {
            panic!("case=expected-call");
        };
        let (mut send, mut recv) = (call.send, call.recv);
        read_one_frame_then_fin(&mut recv, RpcError::MissingRequest, "call request").await?;
        send.finish()?;
        Ok(())
    });
    block_on(async {
        let error = client
            .unary_call::<u8, u8>("test.echo", &1)
            .await
            .expect_err("missing response");
        assert!(
            matches!(error, RpcError::MissingResponse),
            "case=missing-response"
        );
    });
    server.join().expect("server thread").expect("serve");
}

#[test]
fn malformed_streamed_metadata_is_decode_error_not_payload() {
    use crate::wire::read_one_frame_then_fin;
    let (client, server) = conn_pair();
    let server = spawn_server(async move {
        let incoming = server.accept().await?;
        let Incoming::Call(call) = incoming else {
            panic!("case=expected-call");
        };
        let (mut send, mut recv) = (call.send, call.recv);
        read_one_frame_then_fin(&mut recv, RpcError::MissingRequest, "call request").await?;
        write_frame(&mut send, &[0xff]).await?;
        // The caller may reset or drop the stream immediately after rejecting
        // the malformed metadata. The frame is already queued once the write
        // succeeds, so that legitimate teardown is not a serving failure.
        match send.finish() {
            Ok(()) | Err(ReliableError::Closed) => Ok(()),
            Err(error) => Err(error.into()),
        }
    });
    block_on(async {
        let error = match client.streamed_call::<u8, String>("test.echo", &1).await {
            Err(error) => error,
            Ok(_) => panic!("case=malformed-metadata-accepted"),
        };
        assert!(
            matches!(error, RpcError::Decode(_) | RpcError::TrailingBytes { .. }),
            "case=metadata-decode"
        );
    });
    server.join().expect("server thread").expect("serve");
}

#[cfg(not(feature = "testkit"))]
#[test]
fn accept_rejects_test_channel_without_testkit() {
    let (client, server) = conn_pair();
    let server = spawn_server(async move {
        let error = match server.accept().await {
            Err(error) => error,
            Ok(_) => panic!("case=test-channel-accepted"),
        };
        assert!(
            matches!(error, RpcError::UnknownChannel(1)),
            "case=accept-test-channel"
        );
        Ok(())
    });
    block_on(async {
        let (mut send, mut recv) = client.conn().open_bi().await.expect("open");
        let header = encode_header(&StreamHeader::Channel { channel_id: 1 }).expect("header");
        write_frame(&mut send, header.as_ref())
            .await
            .expect("write header");
        let mut buf = [0_u8; 1];
        let error = recv.read(&mut buf).await.expect_err("reset observed");
        assert!(
            matches!(error, ReliableError::Closed),
            "case=test-channel-reset"
        );
    });
    server
        .join()
        .expect("server thread")
        .expect("test channel rejected");
}

#[cfg(feature = "testkit")]
#[test]
fn accept_accepts_test_channel_with_testkit() {
    let (client, server) = conn_pair();
    let server = spawn_server(async move {
        let incoming = server.accept().await?;
        let Incoming::Channel(channel) = incoming else {
            panic!("case=expected-channel");
        };
        assert_eq!(channel.channel_id(), 1, "case=accept-test-channel");
        Ok(())
    });
    block_on(async {
        let _channel = client.open_channel(1).await.expect("open test channel");
    });
    server
        .join()
        .expect("server thread")
        .expect("test channel accepted");
}

#[test]
fn outgoing_call_rejects_response_before_finish_request() {
    let (client, _server) = conn_pair();
    block_on(async {
        let mut call = client.open_call("test.echo").await.expect("open");
        let error = call.response::<u8>().await.expect_err("response early");
        assert!(
            matches!(error, RpcError::InvalidState { .. }),
            "case=response-before-finish"
        );
        call.cancel().expect("cancel");
    });
}

#[test]
fn outgoing_call_rejects_write_and_finish_after_finish() {
    let (client, _server) = conn_pair();
    block_on(async {
        let mut call = client.open_call("test.echo").await.expect("open");
        call.write_request(&1_u8).await.expect("write");
        call.finish_request().expect("finish");
        let error = call.write_request(&1_u8).await.expect_err("write after");
        assert!(
            matches!(error, RpcError::InvalidState { .. }),
            "case=write-after-finish"
        );
        let error = call.finish_request().expect_err("finish twice");
        assert!(
            matches!(error, RpcError::InvalidState { .. }),
            "case=finish-twice"
        );

        let mut call = client.open_call("test.echo").await.expect("open");
        call.cancel().expect("cancel");
        let error = call.cancel().expect_err("cancel twice");
        assert!(
            matches!(error, RpcError::InvalidState { .. }),
            "case=cancel-twice"
        );
        let error = call
            .write_request(&1_u8)
            .await
            .expect_err("write after cancel");
        assert!(
            matches!(error, RpcError::InvalidState { .. }),
            "case=write-after-cancel"
        );
    });
}

#[test]
fn streamed_writer_rejects_operations_after_finish_or_reset() {
    use crate::call::StreamedResponseWriter;
    block_on(async {
        let ((send, _), _peer) = direct_stream_pair();
        let mut writer = StreamedResponseWriter::new(send);
        writer.write_metadata(&1_u8).await.expect("metadata");
        writer.finish().expect("finish");
        for result in [
            writer.write_metadata(&1_u8).await,
            writer.write_payload(b"x").await,
        ] {
            assert!(
                matches!(result, Err(RpcError::InvalidState { .. })),
                "case=write-after-finish"
            );
        }
        let error = writer.finish().expect_err("finish twice");
        assert!(
            matches!(error, RpcError::InvalidState { .. }),
            "case=finish-twice"
        );
        let error = writer.reset().expect_err("reset after finish");
        assert!(
            matches!(error, RpcError::InvalidState { .. }),
            "case=reset-after-finish"
        );

        let ((send, _), _peer) = direct_stream_pair();
        let mut writer = StreamedResponseWriter::new(send);
        writer.reset().expect("reset");
        let error = writer
            .write_payload(b"x")
            .await
            .expect_err("write after reset");
        assert!(
            matches!(error, RpcError::InvalidState { .. }),
            "case=write-after-reset"
        );
    });
}

#[test]
fn channel_writer_rejects_operations_after_finish_or_reset() {
    block_on(async {
        let ((send, _), _peer) = direct_stream_pair();
        let mut writer = crate::ChannelWriter::new(send);
        writer.write_message(b"x").await.expect("write");
        writer.finish().expect("finish");
        let error = writer.write_message(b"x").await.expect_err("write after");
        assert!(
            matches!(error, RpcError::InvalidState { .. }),
            "case=write-after-finish"
        );
        let error = writer.finish().expect_err("finish twice");
        assert!(
            matches!(error, RpcError::InvalidState { .. }),
            "case=finish-twice"
        );
        let error = writer.reset().expect_err("reset after finish");
        assert!(
            matches!(error, RpcError::InvalidState { .. }),
            "case=reset-after-finish"
        );

        let ((send, _), _peer) = direct_stream_pair();
        let mut writer = crate::ChannelWriter::new(send);
        writer.reset().expect("reset");
        let error = writer
            .write_message(b"x")
            .await
            .expect_err("write after reset");
        assert!(
            matches!(error, RpcError::InvalidState { .. }),
            "case=write-after-reset"
        );
    });
}

#[cfg(feature = "testkit")]
mod pm10_bounds {
    use super::fixtures::*;
    use super::*;
    use crate::testkit::{StreamMeta, StreamReq, stream_total_len};

    #[test]
    fn stream_total_len_boundary_values() {
        assert_eq!(
            stream_total_len(StreamReq::new(1024, 1)).ok(),
            Some(1024),
            "case=count-boundary"
        );
        assert_eq!(
            stream_total_len(StreamReq::new(1, 4096)).ok(),
            Some(4096),
            "case=chunk-len-boundary"
        );
        assert_eq!(
            stream_total_len(StreamReq::new(1024, 4096)).ok(),
            Some(4_194_304),
            "case=combined-boundary"
        );
        assert!(
            stream_total_len(StreamReq::new(1025, 1)).is_err(),
            "case=count-over"
        );
        assert!(
            stream_total_len(StreamReq::new(1, 4097)).is_err(),
            "case=chunk-len-over"
        );
    }

    #[test]
    fn streamed_boundary_count_is_accepted_end_to_end() {
        let (client, server) = conn_pair();
        let server = spawn_call_server(server, test_router());
        block_on(async {
            let mut response = client
                .streamed_call::<_, StreamMeta>("test.stream", &StreamReq::new(1024, 1))
                .await
                .expect("stream call");
            assert_eq!(
                response.metadata(),
                &StreamMeta::Meta { total_len: 1024 },
                "case=count-boundary-meta"
            );
            let mut total = 0_usize;
            let mut buf = [0_u8; 64];
            while let Some(n) = response.read_payload(&mut buf).await.expect("payload") {
                total += n;
            }
            assert_eq!(total, 1024, "case=count-boundary-payload");
        });
        server.join().expect("server thread").expect("serve");
    }

    #[test]
    fn streamed_boundary_chunk_len_is_accepted_end_to_end() {
        let (client, server) = conn_pair();
        let server = spawn_call_server(server, test_router());
        block_on(async {
            let mut response = client
                .streamed_call::<_, StreamMeta>("test.stream", &StreamReq::new(1, 4096))
                .await
                .expect("stream call");
            assert_eq!(
                response.metadata(),
                &StreamMeta::Meta { total_len: 4096 },
                "case=chunk-boundary-meta"
            );
            let mut total = 0_usize;
            let mut buf = [0_u8; 512];
            while let Some(n) = response.read_payload(&mut buf).await.expect("payload") {
                total += n;
            }
            assert_eq!(total, 4096, "case=chunk-boundary-payload");
        });
        server.join().expect("server thread").expect("serve");
    }

    #[test]
    fn streamed_over_bound_chunk_len_is_error_metadata() {
        let (client, server) = conn_pair();
        let server = spawn_call_server(server, test_router());
        block_on(async {
            let mut response = client
                .streamed_call::<_, StreamMeta>("test.stream", &StreamReq::new(1, 4097))
                .await
                .expect("stream call");
            assert!(
                matches!(response.metadata(), StreamMeta::Err { .. }),
                "case=chunk-over-meta"
            );
            let mut buf = [0_u8; 1];
            assert_eq!(
                response.read_payload(&mut buf).await.expect("eof"),
                None,
                "case=chunk-over-no-payload"
            );
        });
        server.join().expect("server thread").expect("serve");
    }
}

mod prefix_routing {
    use super::*;
    use crate::MethodRouter;
    use crate::call::StreamedResponseWriter;

    fn spawn_router_server(
        server: RpcConn<FakeConn>,
        router: MethodRouter<FakeSend>,
    ) -> JoinHandle<Result<(), RpcError>> {
        spawn_server(async move {
            let incoming = server.accept().await?;
            let Incoming::Call(call) = incoming else {
                panic!("case=expected-call");
            };
            router.dispatch(call).await
        })
    }

    fn method_echo_router() -> MethodRouter<FakeSend> {
        let mut router = MethodRouter::new();
        router
            .register_unary_typed_prefix("app.", |method, _request: u8| async move { Ok(method) });
        router
    }

    #[test]
    fn unary_prefix_handler_receives_full_method_string() {
        let (client, server) = conn_pair();
        let server = spawn_router_server(server, method_echo_router());
        block_on(async {
            let response: String = client
                .unary_call("app.7.3.open", &1_u8)
                .await
                .expect("prefix call");
            assert_eq!(response, "app.7.3.open", "case=full-method");
        });
        server.join().expect("server thread").expect("serve prefix");
    }

    #[test]
    fn exact_registration_wins_over_prefix() {
        let (client, server) = conn_pair();
        let mut router = method_echo_router();
        router.register_unary_typed("app.1.open", |_request: u8| async move {
            Ok("exact".to_owned())
        });
        let server = spawn_router_server(server, router);
        block_on(async {
            let exact: String = client
                .unary_call("app.1.open", &1_u8)
                .await
                .expect("exact call");
            assert_eq!(exact, "exact", "case=exact-priority");
        });
        server.join().expect("server thread").expect("serve exact");

        let (client, server) = conn_pair();
        let mut router = method_echo_router();
        router.register_unary_typed("app.1.open", |_request: u8| async move {
            Ok("exact".to_owned())
        });
        let server = spawn_router_server(server, router);
        block_on(async {
            let prefixed: String = client
                .unary_call("app.2.open", &1_u8)
                .await
                .expect("prefix call");
            assert_eq!(prefixed, "app.2.open", "case=prefix-fallback");
        });
        server
            .join()
            .expect("server thread")
            .expect("serve fallback");
    }

    #[test]
    fn longest_matching_prefix_wins() {
        let (client, server) = conn_pair();
        let mut router = MethodRouter::new();
        router.register_unary_typed_prefix("app.", |_method, _request: u8| async move {
            Ok("short".to_owned())
        });
        router.register_unary_typed_prefix("app.special.", |_method, _request: u8| async move {
            Ok("long".to_owned())
        });
        let server = spawn_router_server(server, router);
        block_on(async {
            let response: String = client
                .unary_call("app.special.1.open", &1_u8)
                .await
                .expect("long prefix call");
            assert_eq!(response, "long", "case=longest-prefix");
        });
        server.join().expect("server thread").expect("serve long");

        let (client, server) = conn_pair();
        let mut router = MethodRouter::new();
        router.register_unary_typed_prefix("app.special.", |_method, _request: u8| async move {
            Ok("long".to_owned())
        });
        router.register_unary_typed_prefix("app.", |_method, _request: u8| async move {
            Ok("short".to_owned())
        });
        let server = spawn_server(async move {
            for _ in 0..2 {
                let incoming = server.accept().await?;
                let Incoming::Call(call) = incoming else {
                    panic!("case=expected-call");
                };
                router.dispatch(call).await?;
            }
            Ok(())
        });
        block_on(async {
            let longest: String = client
                .unary_call("app.special.1.open", &1_u8)
                .await
                .expect("long prefix call");
            assert_eq!(longest, "long", "case=longest-order-independent");
            let short: String = client
                .unary_call("app.other.open", &1_u8)
                .await
                .expect("short prefix call");
            assert_eq!(short, "short", "case=shorter-prefix");
        });
        server.join().expect("server thread").expect("serve both");
    }

    #[test]
    fn dot_boundary_rejects_arbitrary_string_prefix() {
        let (client, server) = conn_pair();
        let server = spawn_router_server(server, method_echo_router());
        block_on(async {
            let error = client
                .unary_call::<u8, u8>("apple.1.open", &1)
                .await
                .expect_err("boundary violation must not match");
            assert!(
                matches!(error, RpcError::Reliable(ReliableError::Closed)),
                "case=boundary-reset"
            );
        });
        let error = server
            .join()
            .expect("server thread")
            .expect_err("apple must not match app.");
        assert!(
            matches!(error, RpcError::UnknownMethod(ref method) if method == "apple.1.open"),
            "case=boundary-unknown"
        );
    }

    #[test]
    fn dotless_prefix_still_respects_dot_boundary() {
        let (client, server) = conn_pair();
        let mut router = MethodRouter::new();
        router.register_unary_typed_prefix("app", |method, _request: u8| async move { Ok(method) });
        let server = spawn_router_server(server, router);
        block_on(async {
            let matched: String = client
                .unary_call("app.1.open", &1_u8)
                .await
                .expect("dot boundary match");
            assert_eq!(matched, "app.1.open", "case=dotless-match");
        });
        server
            .join()
            .expect("server thread")
            .expect("serve dotless");

        let (client, server) = conn_pair();
        let mut router = MethodRouter::new();
        router.register_unary_typed_prefix("app", |method, _request: u8| async move { Ok(method) });
        let server = spawn_router_server(server, router);
        block_on(async {
            let error = client
                .unary_call::<u8, u8>("apple.1.open", &1)
                .await
                .expect_err("apple must not match app");
            assert!(
                matches!(error, RpcError::Reliable(ReliableError::Closed)),
                "case=dotless-boundary-reset"
            );
        });
        let error = server
            .join()
            .expect("server thread")
            .expect_err("apple must not match app");
        assert!(
            matches!(error, RpcError::UnknownMethod(_)),
            "case=dotless-unknown"
        );
    }

    #[test]
    fn no_matching_prefix_unknowns_and_resets() {
        let (client, server) = conn_pair();
        let server = spawn_router_server(server, method_echo_router());
        block_on(async {
            let error = client
                .unary_call::<u8, u8>("sync.peek", &1)
                .await
                .expect_err("unmatched method");
            assert!(
                matches!(error, RpcError::Reliable(ReliableError::Closed)),
                "case=no-match-reset"
            );
        });
        let error = server
            .join()
            .expect("server thread")
            .expect_err("unknown method");
        assert!(
            matches!(error, RpcError::UnknownMethod(ref method) if method == "sync.peek"),
            "case=no-match-unknown"
        );
    }

    #[test]
    fn prefix_handler_error_resets_stream_and_propagates() {
        let (client, server) = conn_pair();
        let mut router = MethodRouter::new();
        router.register_unary_prefix("app.", |_method, _request| async move {
            Err(RpcError::InvalidState {
                operation: "fixture failure",
            })
        });
        let server = spawn_router_server(server, router);
        block_on(async {
            let error = client
                .unary_call::<u8, u8>("app.1.open", &1)
                .await
                .expect_err("handler error call");
            assert!(
                matches!(error, RpcError::Reliable(ReliableError::Closed)),
                "case=error-reset"
            );
        });
        let error = server
            .join()
            .expect("server thread")
            .expect_err("handler error propagates");
        assert!(
            matches!(error, RpcError::InvalidState { operation } if operation == "fixture failure"),
            "case=error-propagation"
        );
    }

    #[test]
    fn streamed_prefix_handler_serves_full_method_and_payload() {
        let (client, server) = conn_pair();
        let mut router = MethodRouter::new();
        router.register_streamed_typed_prefix(
            "app.",
            |method, _request: u8, writer: &mut StreamedResponseWriter<FakeSend>| {
                Box::pin(async move {
                    writer.write_metadata(&method).await?;
                    writer.write_payload(b"payload").await?;
                    writer.finish()?;
                    Ok(())
                })
            },
        );
        let server = spawn_router_server(server, router);
        block_on(async {
            let mut response = client
                .streamed_call::<_, String>("app.9.2.tail", &1_u8)
                .await
                .expect("streamed prefix call");
            assert_eq!(
                response.metadata(),
                "app.9.2.tail",
                "case=streamed-full-method"
            );
            let mut payload = Vec::new();
            let mut buf = [0_u8; 4];
            while let Some(n) = response.read_payload(&mut buf).await.expect("payload") {
                payload.extend_from_slice(&buf[..n]);
            }
            assert_eq!(payload, b"payload", "case=streamed-payload");
        });
        server
            .join()
            .expect("server thread")
            .expect("serve streamed prefix");
    }

    #[test]
    fn streamed_prefix_handler_error_resets_and_propagates() {
        let (client, server) = conn_pair();
        let mut router = MethodRouter::new();
        router.register_streamed_prefix(
            "app.",
            |_method, _request, _writer: &mut StreamedResponseWriter<FakeSend>| {
                Box::pin(async move {
                    Err(RpcError::InvalidState {
                        operation: "streamed fixture failure",
                    })
                })
            },
        );
        let server = spawn_router_server(server, router);
        block_on(async {
            let error = match client.streamed_call::<u8, u8>("app.1.tail", &1).await {
                Err(error) => error,
                Ok(_) => panic!("case=streamed-error-accepted"),
            };
            assert!(
                matches!(error, RpcError::Reliable(ReliableError::Closed)),
                "case=streamed-error-reset"
            );
        });
        let error = server
            .join()
            .expect("server thread")
            .expect_err("streamed error propagates");
        assert!(
            matches!(error, RpcError::InvalidState { operation } if operation == "streamed fixture failure"),
            "case=streamed-error-propagation"
        );
    }

    #[test]
    fn re_registering_prefix_replaces_handler() {
        let (client, server) = conn_pair();
        let mut router = MethodRouter::new();
        router.register_unary_typed_prefix("app.", |_method, _request: u8| async move {
            Ok("first".to_owned())
        });
        router.register_unary_typed_prefix("app.", |_method, _request: u8| async move {
            Ok("second".to_owned())
        });
        let server = spawn_router_server(server, router);
        block_on(async {
            let response: String = client
                .unary_call("app.1.open", &1_u8)
                .await
                .expect("re-registered call");
            assert_eq!(response, "second", "case=prefix-replace");
        });
        server
            .join()
            .expect("server thread")
            .expect("serve replace");
    }

    #[test]
    fn missing_request_on_prefix_method_fails_dispatch() {
        let (client, server) = conn_pair();
        let server = spawn_router_server(server, method_echo_router());
        block_on(write_raw_call(&client, "app.1.open", &[]));
        let error = server
            .join()
            .expect("server thread")
            .expect_err("missing prefix request frame");
        assert!(
            matches!(error, RpcError::MissingRequest),
            "case=prefix-missing-request"
        );
    }
}
