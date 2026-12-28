//! GPUI entity startup: the pump loop, per-worker followers, quit shutdown,
//! and the view sink.

use std::future::poll_fn;
use std::rc::Rc;
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::task::Poll;
use std::thread;
use std::time::Duration;

use gpui::{App, AppContext as _, Context, Entity};
use lattice_deck_gpui::{AppSettingsSink, DeckView, InputSink, SinkReply};
use lattice_deck_session::DeckTask;
use lattice_reliable_contract::ReliableConn;
use tokio::sync::{mpsc, oneshot};

use super::{DeckHost, KICK_QUEUE_LEN};
use crate::uplink;

/// A viewer fetch deadline (PP-68) on its own thread: session tasks run on
/// GPUI's executor, which has no timer reachable before the app starts.
///
/// Dropping the future, as a finished fetch does, ends the thread at once.
pub(super) fn sleep(duration: Duration) -> DeckTask {
    let (done, fired) = oneshot::channel::<()>();
    let (cancel, cancelled) = sync_channel::<()>(0);
    let spawned = thread::Builder::new()
        .name("fetch-deadline".to_owned())
        .spawn(move || {
            if cancelled.recv_timeout(duration) == Err(RecvTimeoutError::Timeout) {
                // A dropped receiver means the fetch already finished.
                done.send(()).ok();
            }
        });
    Box::pin(async move {
        // Held until the deadline fires or the fetch drops this future.
        let _cancel = cancel;
        // Without a timer thread the deadline never fires; the fetch then
        // ends only with its call.
        if spawned.is_err() || fired.await.is_err() {
            std::future::pending::<()>().await;
        }
    })
}

/// Moves `host` into an entity and starts its pump loop, one connection and
/// status follower per pinned worker, and the quit shutdown.
pub(crate) fn start<C>(host: DeckHost<C>, cx: &mut App) -> Entity<DeckHost<C>>
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    let (kick, mut kicked) = mpsc::channel(KICK_QUEUE_LEN);
    let host = cx.new(|_| DeckHost {
        kick: Some(kick),
        ..host
    });
    let pumped = host.clone();
    cx.spawn(async move |cx| {
        loop {
            poll_fn(|task| {
                if kicked.poll_recv(task).is_ready() {
                    return Poll::Ready(());
                }
                // `ready` is cancel-safe, so a fresh future per poll loses nothing.
                pumped.update(cx, |host, _| host.poll_ready(task))
            })
            .await;
            pumped.update(cx, DeckHost::step);
        }
    })
    .detach();
    let uplinks = host.update(cx, |host, _| host.initial_uplinks());
    for uplink in uplinks {
        let peer = uplink.peer;
        let followers = uplink::follow(&host, uplink, cx);
        host.update(cx, |host, _| host.keep_followers(peer, followers));
    }
    follow_pins(&host, cx);
    let quitting = host.clone();
    cx.on_app_quit(move |cx| {
        tracing::info!("deck stopping");
        quitting.update(cx, |host, _| host.shut_down());
        async {}
    })
    .detach();
    host
}

/// Applies every change of the pending pins until the node stops.
fn follow_pins<C>(host: &Entity<DeckHost<C>>, cx: &mut App)
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    let Some(mut states) = host.update(cx, |host, _| host.io.pin_states()) else {
        return;
    };
    let host = host.clone();
    cx.spawn(async move |cx| {
        loop {
            let current = states.borrow_and_update().clone();
            host.update(cx, |host, cx| host.set_pin_states(&current, cx));
            if states.changed().await.is_err() {
                return;
            }
        }
    })
    .detach();
}

/// Builds the `DeckView` over `host` and registers it as the frame target.
pub(crate) fn deck_view<C>(host: &Entity<DeckHost<C>>, cx: &mut Context<DeckView>) -> DeckView
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    let weak = cx.weak_entity();
    let frame = host.update(cx, |host, _| {
        host.view = Some(weak);
        host.shown = host.frame();
        host.shown.clone()
    });
    let routed = host.clone();
    let sink: InputSink = Rc::new(move |input, cx| {
        let (delivery, frame) = routed.update(cx, |host, cx| host.input(input, cx));
        SinkReply {
            delivery,
            frame: Some(frame),
        }
    });
    let settings = host.read(cx).settings_page();
    let edited = host.clone();
    let settings_sink: AppSettingsSink =
        Rc::new(move |key, edit, cx| edited.update(cx, |host, _| host.edit_setting(key, edit)));
    DeckView::new(frame, sink).with_app_settings(settings, settings_sink)
}
