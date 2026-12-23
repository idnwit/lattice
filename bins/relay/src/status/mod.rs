//! The status page of RB-24 to RB-31: one HTML page over HTTP.
//!
//! It runs on its own thread and only ever asks the relay loop for a snapshot, so a slow or
//! hostile HTTP client never delays forwarding (RB-28).

mod listener;
mod page;

use crate::bounds::RELAY_STATUS_RELOAD;
use crate::error::RelayError;
use axum::Router;
use axum::extract::State;
use axum::http::{HeaderName, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use lattice_link_contract::NodeId;
use lattice_relay_udp::SnapshotRequests;
use listener::LimitedListener;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

/// Security headers: no script, no foreign content, no copy kept by a cache.
const HEADERS: [(HeaderName, &str); 4] = [
    (
        header::CONTENT_SECURITY_POLICY,
        "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'",
    ),
    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    (header::CACHE_CONTROL, "no-store"),
    (header::CONNECTION, "close"),
];

/// Asks the page task for the current page.
type PageRequests = mpsc::Sender<oneshot::Sender<Arc<str>>>;

/// Binds `address` and serves the page until the process ends. A bind failure is `relay.bind`.
pub(crate) fn start(
    address: SocketAddr,
    requests: SnapshotRequests<NodeId>,
) -> Result<(), RelayError> {
    let bind = |error: std::io::Error| RelayError::bind(format!("{address}: {error}"));
    let listener = std::net::TcpListener::bind(address).map_err(bind)?;
    listener.set_nonblocking(true).map_err(bind)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|error| RelayError::io(format!("status runtime: {error}")))?;
    std::thread::Builder::new()
        .name("relay-status".to_owned())
        .spawn(move || {
            if let Err(error) = runtime.block_on(serve(listener, requests)) {
                tracing::error!(code = "relay.status", detail = %error, "status page stopped");
            }
        })
        .map(drop)
        .map_err(|error| RelayError::io(format!("status thread: {error}")))
}

async fn serve(
    listener: std::net::TcpListener,
    requests: SnapshotRequests<NodeId>,
) -> std::io::Result<()> {
    let (pages, asked) = mpsc::channel(1);
    tokio::spawn(own_page(requests, asked));
    let app = Router::new().route("/", get(index)).with_state(pages);
    let listener = LimitedListener::new(tokio::net::TcpListener::from_std(listener)?);
    axum::serve(listener, app).await
}

async fn index(State(pages): State<PageRequests>) -> Response {
    match current_page(&pages).await {
        Some(page) => (HEADERS, Html(page.to_string())).into_response(),
        None => (StatusCode::SERVICE_UNAVAILABLE, HEADERS).into_response(),
    }
}

async fn current_page(pages: &PageRequests) -> Option<Arc<str>> {
    let (reply, page) = oneshot::channel();
    pages.send(reply).await.ok()?;
    page.await.ok()
}

/// Owns the page and makes it at most once per half reload interval, so the number of viewers
/// does not change the work of the relay. It ends with the relay loop.
async fn own_page(
    requests: SnapshotRequests<NodeId>,
    mut asked: mpsc::Receiver<oneshot::Sender<Arc<str>>>,
) {
    let mut made: Option<(Instant, Arc<str>)> = None;
    while let Some(reply) = asked.recv().await {
        let page = match &made {
            Some((at, page)) if at.elapsed() < RELAY_STATUS_RELOAD / 2 => Arc::clone(page),
            _ => {
                let Some(workers) = requests.snapshot().await else {
                    return;
                };
                let page: Arc<str> = page::render(&workers).into();
                made = Some((Instant::now(), Arc::clone(&page)));
                page
            }
        };
        // Err: the viewer left before its answer.
        let _unused = reply.send(page);
    }
}
