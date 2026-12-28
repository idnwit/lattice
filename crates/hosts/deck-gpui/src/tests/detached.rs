//! Windows of detached regions: open, close, and every way one goes away.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, sync_channel};

use gpui::{
    App, AppContext as _, Context, Entity, HeadlessAppContext, IntoElement, NoopTextSystem, Render,
    TestAppContext, Window, div,
};

use crate::{DetachedWindows, WindowGone};

type Windows = DetachedWindows<&'static str>;

struct Content;

impl Render for Content {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// An empty set and the events it emits.
fn windows(cx: &mut App) -> (Entity<Windows>, Receiver<WindowGone<&'static str>>) {
    let (sender, gone) = sync_channel(8);
    let windows = cx.new(DetachedWindows::new);
    cx.subscribe(&windows, move |_, event, _| {
        sender.try_send(event.clone()).expect("room");
    })
    .detach();
    (windows, gone)
}

fn open(windows: &Entity<Windows>, key: &'static str, cx: &mut App) {
    let content = cx.new(|_| Content);
    windows.update(cx, |windows, cx| {
        windows.open(key, format!("title of {key}"), content, cx);
    });
}

#[test]
fn a_key_opens_one_window_and_close_is_silent() {
    let app = TestAppContext::single();
    let (windows, gone) = app.update(windows);
    app.update(|cx| {
        open(&windows, "a", cx);
        open(&windows, "a", cx);
        open(&windows, "b", cx);
    });
    app.run_until_parked();
    assert_eq!(app.windows().len(), 2);
    app.update(|cx| {
        open(&windows, "a", cx);
        windows.update(cx, |windows, cx| windows.close(&"a", cx));
    });
    app.run_until_parked();
    assert_eq!(app.windows().len(), 1);
    assert_eq!(gone.try_iter().count(), 0);
}

#[test]
fn a_window_the_user_closes_is_reported_once() {
    let app = TestAppContext::single();
    let (windows, gone) = app.update(windows);
    app.update(|cx| open(&windows, "a", cx));
    app.run_until_parked();
    let window = app.windows()[0];
    app.update(|cx| {
        window
            .update(cx, |_, window, _| window.remove_window())
            .expect("window is open");
    });
    app.run_until_parked();
    assert_eq!(
        gone.try_iter().collect::<Vec<_>>(),
        [WindowGone::Closed("a")]
    );
    app.update(|cx| open(&windows, "a", cx));
    app.run_until_parked();
    assert_eq!(app.windows().len(), 1, "case=opens again");
}

#[test]
fn closing_before_the_platform_answers_leaves_no_window() {
    for reopened in [false, true] {
        let app = TestAppContext::single();
        let (windows, gone) = app.update(windows);
        app.update(|cx| {
            open(&windows, "a", cx);
            windows.update(cx, |windows, cx| windows.close(&"a", cx));
            if reopened {
                open(&windows, "a", cx);
            }
        });
        app.run_until_parked();
        let left = usize::from(reopened);
        assert_eq!(app.windows().len(), left, "case=reopened {reopened}");
        assert_eq!(gone.try_iter().count(), 0, "case=reopened {reopened}");
    }
}

#[test]
fn a_dropped_owner_leaves_no_window() {
    let app = TestAppContext::single();
    let (windows, _gone) = app.update(windows);
    app.update(|cx| open(&windows, "a", cx));
    drop(windows);
    app.run_until_parked();
    assert_eq!(app.windows().len(), 0);
}

#[test]
fn a_window_that_cannot_open_is_reported() {
    let refuse = || Err(std::io::Error::other("no display").into());
    let mut cx =
        HeadlessAppContext::with_platform(Arc::new(NoopTextSystem::new()), Arc::new(()), refuse);
    let (windows, gone) = cx.update(windows);
    cx.update(|cx| open(&windows, "a", cx));
    cx.run_until_parked();
    let gone: Vec<_> = gone.try_iter().collect();
    let [WindowGone::Failed { key: "a", detail }] = gone.as_slice() else {
        panic!("one failure is reported: {gone:?}");
    };
    assert!(detail.contains("no display"), "{detail}");
    drop(windows);
}
