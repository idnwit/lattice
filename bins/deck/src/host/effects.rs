//! Local deck effect dispatch for granted 1.1.0 viewers (EF-1, EF-25, EF-28).
//!
//! Accepted effects enter a bounded queue from the viewer host callback and
//! are applied on the deck owner after the input or pump step. Clipboard
//! writes use GPUI; notifications and system opens spawn detached OS commands
//! without blocking and never surface OS outcomes to the guest (EF-14, EF-18).

use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};

use gpui::Context;
use lattice_deck_bridge::{EffectDispatcher, EffectOrigin};
use lattice_reliable_contract::ReliableConn;
use lattice_wasm_runtime::EffectCall;
use tokio::sync::mpsc;

use super::DeckHost;

/// Bounded effect queue per deck host; a full queue refuses without blocking.
const EFFECT_QUEUE_LEN: usize = 64;

/// One queued effect with the viewer it came from.
type QueuedEffect = (Option<EffectOrigin>, EffectCall);

/// Shared bounded sender implementing the deck effect port.
struct EffectQueue {
    tx: mpsc::Sender<QueuedEffect>,
}

impl EffectDispatcher for EffectQueue {
    fn dispatch(&self, origin: Option<&EffectOrigin>, effect: EffectCall) -> Result<(), String> {
        if let EffectCall::Open(target) = &effect
            && !is_uri_target(target)
        {
            // The effect port has no instance/project binding context, so
            // project-relative targets are refused per EF-24.
            return Err("open-uri-required".to_owned());
        }
        self.tx
            .try_send((origin.cloned(), effect))
            .map_err(|_| "effect queue unavailable".to_owned())
    }
}

/// Whether `target` is an absolute URI with an RFC 3986 scheme (EF-16).
fn is_uri_target(target: &str) -> bool {
    let Some((scheme, rest)) = target.split_once(':') else {
        return false;
    };
    let mut bytes = scheme.bytes();
    bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
        && !rest.is_empty()
}

/// Owner-side receiver end of the effect queue and its child reaper.
pub(super) struct EffectInbox {
    rx: mpsc::Receiver<QueuedEffect>,
    reaper: ChildReaper,
}

/// Bounded background reaper for detached notification/open commands.
struct ChildReaper {
    tx: Option<SyncSender<Child>>,
}

impl ChildReaper {
    fn new() -> Self {
        let (tx, rx) = sync_channel::<Child>(EFFECT_QUEUE_LEN);
        let spawned = std::thread::Builder::new()
            .name("effect-reaper".to_owned())
            .spawn(move || reap_loop(rx));
        match spawned {
            Ok(_handle) => Self { tx: Some(tx) },
            Err(error) => {
                tracing::warn!(
                    code = "effect.reaper_unavailable",
                    kind = ?error.kind(),
                    "effect reaper unavailable"
                );
                Self { tx: None }
            }
        }
    }

    fn reap(&self, child: Child) {
        let fallback = match &self.tx {
            Some(tx) => match tx.try_send(child) {
                Ok(()) => None,
                Err(TrySendError::Full(child) | TrySendError::Disconnected(child)) => Some(child),
            },
            None => Some(child),
        };
        if let Some(child) = fallback {
            spawn_waiter(child);
        }
    }
}

fn reap_loop(rx: std::sync::mpsc::Receiver<Child>) {
    while let Ok(mut child) = rx.recv() {
        // Reaping outcomes are host-local and never returned to the guest.
        drop(child.wait());
    }
}

fn spawn_waiter(mut child: Child) {
    if let Err(error) = std::thread::Builder::new()
        .name("effect-waiter".to_owned())
        .spawn(move || {
            drop(child.wait());
        })
    {
        tracing::warn!(
            code = "effect.reaper_unavailable",
            kind = ?error.kind(),
            "effect waiter unavailable"
        );
    }
}

/// Creates the bounded effect queue shared by every viewer instance.
pub(super) fn channel() -> (Arc<dyn EffectDispatcher>, EffectInbox) {
    let (tx, rx) = mpsc::channel(EFFECT_QUEUE_LEN);
    let reaper = ChildReaper::new();
    (Arc::new(EffectQueue { tx }), EffectInbox { rx, reaper })
}

impl<C> DeckHost<C>
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    /// Applies every queued effect in call order on the deck owner.
    pub(super) fn apply_effects(&mut self, cx: &mut Context<Self>) {
        while let Ok((origin, effect)) = self.effect_inbox.rx.try_recv() {
            match effect {
                EffectCall::WriteClipboard(text) => self.viewer_clipboard(origin, text, cx),
                EffectCall::Notify(notify) => {
                    show_notification(notify.title(), notify.body(), &self.effect_inbox.reaper);
                }
                EffectCall::Open(target) => {
                    open_target(&target, &self.effect_inbox.reaper);
                }
            }
        }
    }
}

/// Spawns one system notification without waiting for its outcome (EF-14).
fn show_notification(title: &str, body: &str, reaper: &ChildReaper) {
    #[cfg(target_os = "linux")]
    {
        let mut command = Command::new("notify-send");
        command.arg(title).arg(body);
        spawn_detached(&mut command, reaper);
    }
    #[cfg(target_os = "macos")]
    {
        let mut command = Command::new("osascript");
        command
            .args([
                "-e",
                "on run argv",
                "-e",
                "display notification (item 2 of argv) with title (item 1 of argv)",
                "-e",
                "end run",
            ])
            .arg(title)
            .arg(body);
        spawn_detached(&mut command, reaper);
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (title, body);
    }
}

/// Spawns the system handler for one URI or path target (EF-16, EF-17).
fn open_target(target: &str, reaper: &ChildReaper) {
    #[cfg(target_os = "linux")]
    {
        let mut command = Command::new("xdg-open");
        command.arg(target);
        spawn_detached(&mut command, reaper);
    }
    #[cfg(target_os = "macos")]
    {
        let mut command = Command::new("open");
        command.arg(target);
        spawn_detached(&mut command, reaper);
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = target;
    }
}

/// Starts a detached OS command; failures are host-local and never returned
/// to the guest (EF-14, EF-18).
fn spawn_detached(command: &mut Command, reaper: &ChildReaper) {
    match command.spawn() {
        Ok(child) => reaper.reap(child),
        Err(error) => tracing::warn!(
            code = "effect.handler_unavailable",
            kind = ?error.kind(),
            "effect handler unavailable"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effect_queue_is_bounded_and_preserves_order() {
        let (dispatcher, mut inbox) = channel();
        dispatcher
            .dispatch(
                None,
                EffectCall::Open("https://example.com/first".to_owned()),
            )
            .expect("first effect queues");
        dispatcher
            .dispatch(None, EffectCall::WriteClipboard("second".to_owned()))
            .expect("second effect queues");
        assert_eq!(
            inbox.rx.try_recv().expect("first queued").1,
            EffectCall::Open("https://example.com/first".to_owned()),
            "case=order-first"
        );
        assert_eq!(
            inbox.rx.try_recv().expect("second queued").1,
            EffectCall::WriteClipboard("second".to_owned()),
            "case=order-second"
        );
        for index in 0..EFFECT_QUEUE_LEN {
            dispatcher
                .dispatch(
                    None,
                    EffectCall::Open(format!("https://example.com/{index}")),
                )
                .expect("queue has room");
        }
        assert_eq!(
            dispatcher.dispatch(
                None,
                EffectCall::Open("https://example.com/overflow".to_owned())
            ),
            Err("effect queue unavailable".to_owned()),
            "case=bounded-refusal"
        );
    }

    #[test]
    fn open_effect_accepts_uris_and_rejects_unbound_paths() {
        let (dispatcher, mut inbox) = channel();
        assert_eq!(
            dispatcher.dispatch(None, EffectCall::Open("https://example.com/a".to_owned())),
            Ok(()),
            "case=uri-allowed"
        );
        assert_eq!(
            dispatcher.dispatch(None, EffectCall::Open("mailto:user@example.com".to_owned())),
            Ok(()),
            "case=mailto-allowed"
        );
        assert!(inbox.rx.try_recv().is_ok(), "case=uri-queued");
        assert!(inbox.rx.try_recv().is_ok(), "case=mailto-queued");
        let cases = [
            ("relative/path", "case=relative"),
            ("/absolute/path", "case=absolute"),
            ("", "case=empty"),
            ("1bad:scheme", "case=bad-scheme"),
        ];
        for (target, case) in cases {
            assert_eq!(
                dispatcher.dispatch(None, EffectCall::Open(target.to_owned())),
                Err("open-uri-required".to_owned()),
                "{case}"
            );
        }
        assert!(inbox.rx.try_recv().is_err(), "case=rejected-not-queued");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn detached_children_are_reaped_without_zombies() {
        use std::path::Path;
        use std::time::{Duration, Instant};

        let (_dispatcher, inbox) = channel();
        let mut command = Command::new("sh");
        command.args(["-c", "exit 0"]);
        let child = command.spawn().expect("spawn short child");
        let pid = child.id();
        inbox.reaper.reap(child);
        let proc_path = format!("/proc/{pid}");
        let deadline = Instant::now() + Duration::from_secs(5);
        while Path::new(&proc_path).exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            !Path::new(&proc_path).exists(),
            "case=child-reaped not-zombie"
        );
    }
}
