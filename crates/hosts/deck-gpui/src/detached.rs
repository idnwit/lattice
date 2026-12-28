//! Regions of a view shown in OS windows of their own.
//!
//! The host names each region by a key, builds its view, and draws a
//! placeholder where the region used to be. Nothing here knows what a region
//! shows, so another one needs only its key and its view.

use std::collections::BTreeMap;

use gpui::{
    AnyWindowHandle, App, Context, Entity, EventEmitter, Render, Subscription, TitlebarOptions,
    WeakEntity, WindowId, WindowOptions,
};

/// The open windows, one per key.
pub struct DetachedWindows<K> {
    windows: BTreeMap<K, Place>,
    /// Tells a window that was closed and asked for again while it still
    /// opened from the one asked for now.
    tickets: u64,
    _closed: Subscription,
}

enum Place {
    /// The platform opens the window for this ticket.
    Opening(u64),
    Open(AnyWindowHandle),
}

/// A window that is gone without [`DetachedWindows::close`]; its content has
/// no place now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowGone<K> {
    /// The user closed it.
    Closed(K),
    /// The platform did not open it.
    Failed {
        /// The key it was asked for with.
        key: K,
        /// What the platform said.
        detail: String,
    },
}

impl<K: Ord + Clone + 'static> EventEmitter<WindowGone<K>> for DetachedWindows<K> {}

impl<K: Ord + Clone + 'static> DetachedWindows<K> {
    /// No window yet; follows every window of the app that closes.
    pub fn new(cx: &mut Context<Self>) -> Self {
        let this = cx.weak_entity();
        let closed = cx.on_window_closed(move |cx, id| {
            let this = this.clone();
            // GPUI calls this inside the update of whatever closed the window.
            cx.defer(move |cx| {
                // A dropped entity has no window left to forget.
                this.update(cx, |windows, cx| windows.forget(id, cx)).ok();
            });
        });
        Self {
            windows: BTreeMap::new(),
            tickets: 0,
            _closed: closed,
        }
    }

    /// Opens a window titled `title` that shows `content`; a `key` that has
    /// one already keeps it.
    pub fn open<V: Render>(
        &mut self,
        key: K,
        title: String,
        content: Entity<V>,
        cx: &mut Context<Self>,
    ) {
        if self.windows.contains_key(&key) {
            return;
        }
        self.tickets += 1;
        let ticket = self.tickets;
        self.windows.insert(key.clone(), Place::Opening(ticket));
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                ..TitlebarOptions::default()
            }),
            ..WindowOptions::default()
        };
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            let opening = cx.update(|cx| cx.open_window(options, |_, _| content));
            let opened = opening.await.map(AnyWindowHandle::from);
            let window = opened.as_ref().ok().copied();
            let owned = this.update(cx, |windows, cx| {
                windows.settle(key, ticket, opened.map_err(|error| error.to_string()), cx);
            });
            if let (Err(_), Some(window)) = (owned, window) {
                cx.update(|cx| remove(window, cx));
            }
        })
        .detach();
    }

    /// Closes the window of `key` without an event.
    pub fn close(&mut self, key: &K, cx: &mut Context<Self>) {
        if let Some(Place::Open(window)) = self.windows.remove(key) {
            remove(window, cx);
        }
    }

    /// Applies what the platform answered to the request with `ticket`.
    fn settle(
        &mut self,
        key: K,
        ticket: u64,
        opened: Result<AnyWindowHandle, String>,
        cx: &mut Context<Self>,
    ) {
        let wanted = matches!(self.windows.get(&key), Some(Place::Opening(now)) if *now == ticket);
        match opened {
            Ok(window) if !wanted => remove(window, cx),
            Ok(window) if cx.windows().contains(&window) => {
                self.windows.insert(key, Place::Open(window));
            }
            // The user closed it before this answer came.
            Ok(_) => {
                self.windows.remove(&key);
                cx.emit(WindowGone::Closed(key));
            }
            Err(detail) if wanted => {
                self.windows.remove(&key);
                cx.emit(WindowGone::Failed { key, detail });
            }
            Err(_) => {}
        }
    }

    fn forget(&mut self, id: WindowId, cx: &mut Context<Self>) {
        let closed = self.windows.iter().find_map(|(key, place)| match place {
            Place::Open(window) if window.window_id() == id => Some(key.clone()),
            _ => None,
        });
        if let Some(key) = closed {
            self.windows.remove(&key);
            cx.emit(WindowGone::Closed(key));
        }
    }
}

/// Removes `window` once nothing is updating it.
fn remove(window: AnyWindowHandle, cx: &mut App) {
    cx.defer(move |cx| {
        // Err: the window is already gone.
        window
            .update(cx, |_, window, _| window.remove_window())
            .ok();
    });
}
