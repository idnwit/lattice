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

type UnaryPrefixHandler =
    Box<dyn Fn(String, Bytes) -> RpcBoxFuture<'static, Result<Bytes, RpcError>> + Send + Sync>;
type StreamedPrefixHandler<S> = Box<
    dyn for<'a> Fn(
            String,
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

enum PrefixHandler<S: ReliableSendStream> {
    Unary(UnaryPrefixHandler),
    Streamed(StreamedPrefixHandler<S>),
}

/// Returns true when `prefix` matches `method` at a dot boundary.
///
/// A prefix matches when the method starts with it and the match ends at a
/// namespace boundary: the method equals the prefix, the prefix itself ends
/// with `.`, or the next method character is `.`. This keeps `app` and `app.`
/// from matching `apple.x` while both match `app.1.open`.
fn prefix_matches(prefix: &str, method: &str) -> bool {
    if !method.starts_with(prefix) {
        return false;
    }
    method.len() == prefix.len() || prefix.ends_with('.') || method.as_bytes()[prefix.len()] == b'.'
}

/// Method registry and one-stream dispatcher.
///
/// Registration is explicit; there is no connection-level routing or envelope.
/// Exact registrations take priority; otherwise the longest registered
/// dot-boundary namespace prefix handles the call and receives the full method
/// string. Dispatching one call owns that call's stream halves. The router
/// itself owns no tasks, locks, or buffers, so callers can dispatch concurrent
/// streams on independent tasks.
pub struct MethodRouter<S: ReliableSendStream> {
    handlers: HashMap<String, MethodHandler<S>>,
    prefixes: Vec<(String, PrefixHandler<S>)>,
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
            prefixes: Vec::new(),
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

    /// Registers a raw one-shot handler for a dot-boundary method prefix.
    ///
    /// Open-ended namespaces such as `app.<app-id>.<iid>.<action>` register one
    /// prefix (for example `app.`) instead of every concrete method. The
    /// handler receives the full method string plus the exact postcard request
    /// payload. Exact registrations take priority over prefixes; among matching
    /// prefixes the longest wins. Matching is dot-boundary aware: `app` and
    /// `app.` match `app.1.open` but never `apple.x`. Re-registering the same
    /// prefix replaces its handler.
    pub fn register_unary_prefix<F, Fut>(&mut self, prefix: &str, handler: F)
    where
        F: Fn(String, Bytes) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Bytes, RpcError>> + Send + 'static,
    {
        let erased = Box::new(move |method: String, request: Bytes| {
            let future = handler(method, request);
            Box::pin(future) as RpcBoxFuture<'static, Result<Bytes, RpcError>>
        });
        self.insert_prefix(prefix.to_owned(), PrefixHandler::Unary(erased));
    }

    /// Registers a typed one-shot handler for a dot-boundary method prefix.
    ///
    /// The handler receives the full method string plus the decoded request.
    pub fn register_unary_typed_prefix<Req, Resp, F, Fut>(&mut self, prefix: &str, handler: F)
    where
        Req: DeserializeOwned,
        Resp: Serialize,
        F: Fn(String, Req) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Resp, RpcError>> + Send + 'static,
    {
        self.register_unary_prefix(prefix, move |method, request| {
            let decoded = decode_postcard::<Req>(request.as_ref());
            let future = decoded.map(|request| handler(method, request));
            async move {
                let response = future?.await?;
                encode_postcard(&response)
            }
        });
    }

    /// Registers a raw streamed-response handler for a dot-boundary method prefix.
    ///
    /// The handler receives the full method string, the exact postcard request
    /// payload, and the writer, under the same writer-borrowing rules as
    /// [`Self::register_streamed`].
    pub fn register_streamed_prefix<F>(&mut self, prefix: &str, handler: F)
    where
        F: for<'a> Fn(
                String,
                Bytes,
                &'a mut StreamedResponseWriter<S>,
            ) -> RpcBoxFuture<'a, Result<(), RpcError>>
            + Send
            + Sync
            + 'static,
    {
        self.insert_prefix(
            prefix.to_owned(),
            PrefixHandler::Streamed(Box::new(handler)),
        );
    }

    /// Registers a typed streamed-response handler for a dot-boundary method prefix.
    ///
    /// The handler receives the full method string plus the decoded request.
    pub fn register_streamed_typed_prefix<Req, F>(&mut self, prefix: &str, handler: F)
    where
        Req: DeserializeOwned,
        F: for<'a> Fn(
                String,
                Req,
                &'a mut StreamedResponseWriter<S>,
            ) -> RpcBoxFuture<'a, Result<(), RpcError>>
            + Send
            + Sync
            + 'static,
    {
        self.register_streamed_prefix(
            prefix,
            move |method, request, writer| match decode_postcard::<Req>(request.as_ref()) {
                Ok(request) => handler(method, request, writer),
                Err(error) => Box::pin(async move { Err(error) }),
            },
        );
    }

    fn insert_prefix(&mut self, prefix: String, handler: PrefixHandler<S>) {
        if let Some(entry) = self.prefixes.iter_mut().find(|(key, _)| *key == prefix) {
            entry.1 = handler;
        } else {
            self.prefixes.push((prefix, handler));
        }
    }

    fn resolve(&self, method: &str) -> Option<Resolved<'_, S>> {
        if let Some(handler) = self.handlers.get(method) {
            return Some(Resolved::Exact(handler));
        }
        let mut best: Option<&(String, PrefixHandler<S>)> = None;
        for entry in &self.prefixes {
            if !prefix_matches(entry.0.as_str(), method) {
                continue;
            }
            if best.is_none_or(|current| entry.0.len() > current.0.len()) {
                best = Some(entry);
            }
        }
        best.map(|(_, handler)| Resolved::Prefix(handler))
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
        let Some(resolved) = self.resolve(method.as_str()) else {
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
        match resolved {
            Resolved::Exact(MethodHandler::Unary(handler)) => {
                dispatch_unary(send, request, handler).await
            }
            Resolved::Exact(MethodHandler::Streamed(handler)) => {
                dispatch_streamed(send, request, handler).await
            }
            Resolved::Prefix(PrefixHandler::Unary(handler)) => {
                dispatch_unary_prefix(send, method, request, handler).await
            }
            Resolved::Prefix(PrefixHandler::Streamed(handler)) => {
                dispatch_streamed_prefix(send, method, request, handler).await
            }
        }
    }
}

enum Resolved<'a, S: ReliableSendStream> {
    Exact(&'a MethodHandler<S>),
    Prefix(&'a PrefixHandler<S>),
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

async fn dispatch_unary_prefix<S: ReliableSendStream>(
    mut send: S,
    method: String,
    request: Bytes,
    handler: &UnaryPrefixHandler,
) -> Result<(), RpcError> {
    let response = match handler(method, request).await {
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

async fn dispatch_streamed_prefix<S: ReliableSendStream>(
    send: S,
    method: String,
    request: Bytes,
    handler: &StreamedPrefixHandler<S>,
) -> Result<(), RpcError> {
    let mut writer = StreamedResponseWriter::new(send);
    if let Err(error) = handler(method, request, &mut writer).await {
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

#[cfg(test)]
mod tests {
    use super::prefix_matches;

    #[test]
    fn prefix_match_requires_dot_boundary() {
        for (prefix, method, want) in [
            ("app.", "app.1.open", true),
            ("app.", "app.", true),
            ("app.", "apple.1.open", false),
            ("app.", "appx", false),
            ("app.", "other", false),
            ("app", "app.1.open", true),
            ("app", "app", true),
            ("app", "apple.1.open", false),
            ("app", "appx.y", false),
            ("app.1.", "app.1.open", true),
            ("app.1.", "app.2.open", false),
            ("app.1.", "app.1", false),
            ("app.1.", "app.10.open", false),
        ] {
            assert_eq!(
                prefix_matches(prefix, method),
                want,
                "case={prefix}|{method}"
            );
        }
    }
}
