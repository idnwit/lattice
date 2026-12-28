//! The windows of the deck (`docs/specs/ui/14-windows.md`): the model says
//! which content is detached, and the host keeps one view and one OS window
//! for each.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use gpui::{AnyWindowHandle, App, AppContext as _, Context, Entity, WeakEntity};
use lattice_deck_gpui::{DeckView, DetachedWindows, InputSink, SinkReply, WindowGone};
use lattice_deck_model::{ShellFrame, WindowKey};
use lattice_reliable_contract::ReliableConn;

use super::DeckHost;

/// Every view by its window.
pub(super) struct HostViews {
    /// The main window and every detached one; `None` until its view exists.
    by_window: BTreeMap<WindowKey, Option<WeakEntity<DeckView>>>,
    /// `None` until the host starts.
    windows: Option<Entity<DetachedWindows<WindowKey>>>,
}

impl HostViews {
    /// Only the main window, which has no view yet.
    pub(super) fn new() -> Self {
        Self {
            by_window: BTreeMap::from([(WindowKey::Main, None)]),
            windows: None,
        }
    }
}

impl<C> DeckHost<C>
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    /// The view of `window`, while it is open.
    pub(super) fn view(&self, window: &WindowKey) -> Option<Entity<DeckView>> {
        self.views.by_window.get(window)?.as_ref()?.upgrade()
    }

    /// Hands every view its current frame.
    pub(super) fn show(&mut self, cx: &mut Context<Self>) {
        self.show_except(None, cx);
    }

    /// [`Self::show`] without the view that is being updated right now.
    pub(super) fn show_except(&mut self, updating: Option<&WindowKey>, cx: &mut Context<Self>) {
        self.sync_windows(cx);
        for (window, view) in &self.views.by_window {
            if Some(window) == updating {
                continue;
            }
            let Some(view) = view.as_ref().and_then(WeakEntity::upgrade) else {
                continue;
            };
            if let Some(frame) = self.model.window_frame(window) {
                view.update(cx, |view, cx| view.set_frame(frame, cx));
            }
        }
    }

    /// Opens and closes OS windows until they match the model.
    fn sync_windows(&mut self, cx: &mut Context<Self>) {
        let Some(windows) = self.views.windows.clone() else {
            return;
        };
        let detached = self.model.detached_windows().cloned();
        let wanted: BTreeSet<_> = detached.chain([WindowKey::Main]).collect();
        self.views.by_window.retain(|window, _| {
            let keep = wanted.contains(window);
            if !keep {
                windows.update(cx, |windows, cx| windows.close(window, cx));
            }
            keep
        });
        for window in wanted {
            if self.views.by_window.contains_key(&window) {
                continue;
            }
            self.views.by_window.insert(window.clone(), None);
            // Building the view updates this host.
            let (host, windows) = (cx.entity(), windows.clone());
            cx.defer(move |cx| open_window(&host, &windows, window, cx));
        }
    }

    /// Brings back the content of a window that the user closed or that did
    /// not open (WN-13).
    fn window_gone(
        &mut self,
        _: Entity<DetachedWindows<WindowKey>>,
        gone: &WindowGone<WindowKey>,
        cx: &mut Context<Self>,
    ) {
        let window = match gone {
            WindowGone::Closed(window) => window,
            WindowGone::Failed { key, detail } => {
                tracing::error!(code = "deck.window", detail, "detached window did not open");
                key
            }
        };
        self.model.bring_back(window);
        self.show(cx);
    }
}

/// Lets `host` open windows from now on.
pub(super) fn follow_windows<C>(host: &Entity<DeckHost<C>>, cx: &mut App)
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    let windows = cx.new(DetachedWindows::new);
    host.update(cx, |host, cx| {
        cx.subscribe(&windows, DeckHost::window_gone).detach();
        host.views.windows = Some(windows);
    });
}

fn open_window<C>(
    host: &Entity<DeckHost<C>>,
    windows: &Entity<DetachedWindows<WindowKey>>,
    window: WindowKey,
    cx: &mut App,
) where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    let frame = host.update(cx, |host, _| {
        // Brought back, or already built for an earlier request.
        let waits = matches!(host.views.by_window.get(&window), Some(None));
        waits.then(|| host.model.window_frame(&window)).flatten()
    });
    let Some(frame) = frame else {
        return;
    };
    let title = frame.window_title().unwrap_or_default();
    let main = host.read(cx).view(&WindowKey::Main);
    let view = cx.new(|cx| {
        let view = window_view(host, window.clone(), frame, cx);
        match main {
            Some(main) => view.following(&main, cx),
            None => view,
        }
    });
    windows.update(cx, |windows, cx| windows.open(window, title, view, cx));
}

/// A view that starts at `frame`, registers as the frame target of `window`,
/// and sends its input and activation to `host`.
pub(super) fn window_view<C>(
    host: &Entity<DeckHost<C>>,
    window: WindowKey,
    frame: ShellFrame,
    cx: &mut Context<DeckView>,
) -> DeckView
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    let weak = cx.weak_entity();
    host.update(cx, |host, _| {
        host.views.by_window.insert(window.clone(), Some(weak))
    });
    let (routed, source) = (host.clone(), window.clone());
    let sink: InputSink = Rc::new(move |input, cx| {
        let (delivery, frame) = routed.update(cx, |host, cx| host.input(&source, input, cx));
        SinkReply { delivery, frame }
    });
    let activated = host.clone();
    DeckView::new(frame, sink).with_activation(Rc::new(move |cx| {
        activated.update(cx, |host, _| host.model.activate_window(&window));
    }))
}

/// Runs `quit` when `main` closes, and for no other window (DK-26).
pub(crate) fn when_closed(main: AnyWindowHandle, quit: impl Fn(&mut App) + 'static, cx: &mut App) {
    // It may have closed before this call.
    if !cx.windows().contains(&main) {
        return quit(cx);
    }
    cx.on_window_closed(move |cx, closed| {
        if closed == main.window_id() {
            quit(cx);
        }
    })
    .detach();
}
