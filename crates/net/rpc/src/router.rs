use crate::call::{IncomingCall, StreamedResponseWriter};
use crate::codec::{decode_postcard, encode_postcard};
use crate::error::RpcError;
use crate::wire::{read_one_frame_then_fin, reset_best_effort, write_frame};
use bytes::Bytes;
use lattice_reliable_contract::{ReliableRecvStream, ReliableSendStream};
use serde::{Serialize, de::DeserializeOwned};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;

/// Boxed sendable future type used by streamed method handlers.
pub type RpcBoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
type UnaryHandler =
    Box<dyn Fn(Bytes) -> RpcBoxFuture<'static, Result<Bytes, RpcError>> + Send + Sync>;
type StreamedHandler<S> = Box<
    dyn for<'a> Fn(
            Bytes,
            &'a mut StreamedResponseWriter<S>,
        ) -> RpcBoxFuture<'a, Result<(), RpcError>>
        + Send
        + Sync,
>;

enum MethodHandler<S: ReliableSendStream> {
    Unary(UnaryHandler),
    Streamed(StreamedHandler<S>),
}

/// Method registry and one-stream dispatcher.
///
/// Registration is explicit; there is no connection-level routing or envelope.
/// Dispatching one call owns that call's stream halves. The router itself owns
/// no tasks, locks, or buffers, so callers can dispatch concurrent streams on
/// independent tasks.
pub struct MethodRouter<S: ReliableSendStream> {
    handlers: HashMap<String, MethodHandler<S>>,
}

impl<S: ReliableSendStream + 'static> Default for MethodRouter<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: ReliableSendStream + 'static> MethodRouter<S> {
    /// Creates an empty router.
    #[must_use]
    pub fn new() -> Self {
        Self {
            handlers: HashMap::new(),
        }
    }

    /// Registers a raw one-shot method handler.
    ///
    /// The handler receives the exact postcard request payload and returns the
    /// exact postcard response payload. Application errors belong inside the
    /// method-defined response value, not in `RpcError`.
    pub fn register_unary<F, Fut>(&mut self, method: &str, handler: F)
    where
        F: Fn(Bytes) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Bytes, RpcError>> + Send + 'static,
    {
        let erased = Box::new(move |request: Bytes| {
            let future = handler(request);
            Box::pin(future) as RpcBoxFuture<'static, Result<Bytes, RpcError>>
        });
        self.handlers
            .insert(method.to_owned(), MethodHandler::Unary(erased));
    }

    /// Registers a typed one-shot method handler.
    pub fn register_unary_typed<Req, Resp, F, Fut>(&mut self, method: &str, handler: F)
    where
        Req: DeserializeOwned,
        Resp: Serialize,
        F: Fn(Req) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Resp, RpcError>> + Send + 'static,
    {
        self.register_unary(method, move |request| {
            let decoded = decode_postcard::<Req>(request.as_ref());
            let future = decoded.map(&handler);
            async move {
                let response = future?.await?;
                encode_postcard(&response)
            }
        });
    }

    /// Registers a raw streamed-response method handler.
    ///
    /// The handler borrows the writer across its boxed future. It must write
    /// one metadata frame, then raw payload bytes, then finish. Boxing lets the
    /// dispatcher keep ownership and reset the stream after a handler error.
    pub fn register_streamed<F>(&mut self, method: &str, handler: F)
    where
        F: for<'a> Fn(
                Bytes,
                &'a mut StreamedResponseWriter<S>,
            ) -> RpcBoxFuture<'a, Result<(), RpcError>>
            + Send
            + Sync
            + 'static,
    {
        self.handlers.insert(
            method.to_owned(),
            MethodHandler::Streamed(Box::new(handler)),
        );
    }

    /// Registers a typed streamed-response method handler.
    ///
    /// The closure returns `Box::pin(async move { ... })` so the future may
    /// borrow the writer for exactly the call duration.
    pub fn register_streamed_typed<Req, F>(&mut self, method: &str, handler: F)
    where
        Req: DeserializeOwned,
        F: for<'a> Fn(
                Req,
                &'a mut StreamedResponseWriter<S>,
            ) -> RpcBoxFuture<'a, Result<(), RpcError>>
            + Send
            + Sync
            + 'static,
    {
        self.register_streamed(method, move |request, writer| {
            match decode_postcard::<Req>(request.as_ref()) {
                Ok(request) => handler(request, writer),
                Err(error) => Box::pin(async move { Err(error) }),
            }
        });
    }

    /// Dispatches one inbound call to its registered method.
    ///
    /// Unknown methods and malformed request sequences reset the stream. A
    /// well-formed method-level error must be encoded by the method in its own
    /// response type (RPC-21), not surfaced as a protocol error.
    pub async fn dispatch<R>(&self, call: IncomingCall<S, R>) -> Result<(), RpcError>
    where
        R: ReliableRecvStream,
    {
        let IncomingCall {
            method,
            mut send,
            mut recv,
        } = call;
        let Some(handler) = self.handlers.get(method.as_str()) else {
            reset_best_effort(&mut send);
            return Err(RpcError::UnknownMethod(method));
        };
        let request = match read_one_frame_then_fin(
            &mut recv,
            RpcError::MissingRequest,
            "call request",
        )
        .await
        {
            Ok(request) => request,
            Err(error) => {
                reset_best_effort(&mut send);
                return Err(error);
            }
        };
        match handler {
            MethodHandler::Unary(handler) => dispatch_unary(send, request, handler).await,
            MethodHandler::Streamed(handler) => dispatch_streamed(send, request, handler).await,
        }
    }
}

async fn dispatch_unary<S: ReliableSendStream>(
    mut send: S,
    request: Bytes,
    handler: &UnaryHandler,
) -> Result<(), RpcError> {
    let response = match handler(request).await {
        Ok(response) => response,
        Err(error) => {
            reset_best_effort(&mut send);
            return Err(error);
        }
    };
    if let Err(error) = write_frame(&mut send, response.as_ref()).await {
        reset_best_effort(&mut send);
        return Err(error);
    }
    if let Err(error) = send.finish() {
        reset_best_effort(&mut send);
        return Err(error.into());
    }
    Ok(())
}

async fn dispatch_streamed<S: ReliableSendStream>(
    send: S,
    request: Bytes,
    handler: &StreamedHandler<S>,
) -> Result<(), RpcError> {
    let mut writer = StreamedResponseWriter::new(send);
    if let Err(error) = handler(request, &mut writer).await {
        writer.reset_best_effort();
        return Err(error);
    }
    if writer.is_open() {
        writer.reset_best_effort();
        return Err(RpcError::InvalidState {
            operation: "finish streamed response",
        });
    }
    Ok(())
}
