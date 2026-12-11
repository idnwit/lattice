use crate::block_on::block_on;
use crate::error::NodeError;
use lattice_reliable_contract::{CloseReason, ReliableRecvStream, ReliableSendStream};
use lattice_reliable_quic::{QuicConn, QuicSendStream};
use lattice_rpc::testkit::install_test_methods;
use lattice_rpc::{Channel, Incoming, MethodRouter, RpcConn, RpcError, RpcPeer, TEST_CHANNEL_ID};
use std::sync::Arc;
use std::sync::mpsc::{TrySendError, sync_channel};
use std::thread;

type Router = MethodRouter<QuicSendStream>;
type TestRpc = RpcPeer<lattice_reliable_quic::ReliableQuicHandle>;
type TestConn = RpcConn<QuicConn>;

/// Starts the independent testkit accept thread.
///
/// Connection and stream serving threads are bounded by the reliable
/// transport's connection and stream limits. Their individual failures are
/// contained and never stop the node owner loop.
pub(crate) fn spawn_server(rpc: TestRpc) -> Result<thread::JoinHandle<()>, NodeError> {
    let router = Arc::new(test_router());
    thread::Builder::new()
        .name("lattice-node-testkit-accept".to_owned())
        .spawn(move || accept_connections(rpc, router))
        .map_err(NodeError::Spawn)
}

fn test_router() -> Router {
    let mut router = Router::new();
    install_test_methods(&mut router);
    router
}

fn accept_connections(rpc: TestRpc, router: Arc<Router>) {
    // Any accept failure ends this auxiliary server loop. Retrying a persistent
    // failure would spin because every failed accept command wakes the owner.
    while let Ok((_peer, conn)) = block_on(rpc.accept()) {
        spawn_connection(conn, Arc::clone(&router));
    }
}

/// Starts one bounded serving thread after the work value has been kept outside
/// the spawn closure, so spawn failure can still reset the wire object.
fn spawn_job<T, F>(name: &str, value: T, serve: F) -> Result<(), T>
where
    T: Send + 'static,
    F: FnOnce(T) + Send + 'static,
{
    let (tx, rx) = sync_channel(1);
    let spawned = thread::Builder::new().name(name.to_owned()).spawn(move || {
        if let Ok(value) = rx.recv() {
            serve(value);
        }
    });
    match spawned {
        Ok(_) => match tx.try_send(value) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(value)) | Err(TrySendError::Disconnected(value)) => Err(value),
        },
        Err(_) => Err(value),
    }
}

fn spawn_connection(conn: TestConn, router: Arc<Router>) {
    if let Err(conn) = spawn_job("lattice-node-testkit-conn", conn, move |conn| {
        accept_streams(conn, router);
    }) {
        conn.close(CloseReason::Refused);
    }
}

fn accept_streams(conn: TestConn, router: Arc<Router>) {
    // Any accept failure closes this connection-scoped serving loop rather
    // than retrying instantly and spinning owner activity notifications.
    while let Ok(incoming) = block_on(conn.accept()) {
        match incoming {
            Incoming::Call(call) => spawn_call(Arc::clone(&router), call),
            Incoming::Channel(channel) => spawn_channel(channel),
        }
    }
}

fn spawn_call(
    router: Arc<Router>,
    call: lattice_rpc::IncomingCall<QuicSendStream, lattice_reliable_quic::QuicRecvStream>,
) {
    if let Err(call) = spawn_job(
        "lattice-node-testkit-call",
        call,
        move |call| match block_on(router.dispatch(call)) {
            Ok(()) | Err(_) => {}
        },
    ) {
        match call.reset() {
            Ok(()) | Err(_) => {}
        }
    }
}

fn spawn_channel(channel: Channel<QuicSendStream, lattice_reliable_quic::QuicRecvStream>) {
    if let Err(channel) = spawn_job("lattice-node-testkit-channel", channel, serve_test_channel) {
        let (mut writer, _reader) = channel.split();
        match writer.reset() {
            Ok(()) | Err(_) => {}
        }
    }
}

fn serve_test_channel<S, R>(channel: Channel<S, R>)
where
    S: ReliableSendStream,
    R: ReliableRecvStream,
{
    if channel.channel_id() != TEST_CHANNEL_ID {
        let (mut writer, _reader) = channel.split();
        match writer.reset() {
            Ok(()) | Err(_) => {}
        }
        return;
    }
    match echo_accepted_channel(channel) {
        Ok(()) | Err(_) => {}
    }
}

/// RT-13/RT-14 accept-side echo: echo each accepted message verbatim in
/// order, and finish only after the opener's finish has been observed.
fn echo_accepted_channel<S, R>(channel: Channel<S, R>) -> Result<(), RpcError>
where
    S: ReliableSendStream,
    R: ReliableRecvStream,
{
    let (mut writer, mut reader) = channel.split();
    loop {
        match block_on(reader.read_message()) {
            Ok(Some(message)) => block_on(writer.write_message(&message))?,
            Ok(None) => return writer.finish(),
            Err(error) => {
                match writer.reset() {
                    Ok(()) | Err(_) => {}
                }
                return Err(error);
            }
        }
    }
}
