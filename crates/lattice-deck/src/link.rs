//! The link to the active worker (specs/01-pairing.md, UI; specs/02-connectivity.md, Link).
//!
//! The active worker is the most recently paired one in `<data dir>/deck/workers` (M1). One
//! task on the NSH engine thread owns the QUIC link and the instances ([`Instances`]). It
//! dials from the deck transport the pairing endpoint bound ([`crate::net::DeckNet`]), by the
//! dial rule (specs/02-connectivity.md, rule 19a), and shows its state in the `link` signal
//! ([`LinkState`]). `Cmd::Worker` switches it to a newly paired worker.
//!
//! [`Link`] from `lattice-deck-core` is the only reconnect supervisor (10-netcore.md › Link):
//! connecting → up → stalled ↔ up → lost → connecting after its wait. The task feeds it the
//! dial results, each `Conn::status_changed` value (polled on a clone of the connection while
//! up or stalled; `Err` ends it), the waits' ends, and each OS change (`Cmd::Os`), which also
//! goes to `Transport::network_changed` (rule 10a). Each dial is bounded by [`CONNECT_TIMEOUT`] on
//! the NSH timer. The viewers stay; a new link resubscribes each at the version it holds
//! ([`Instances::linked`]).

use std::collections::BTreeMap;

use lattice_app::view::ViewTree;
use lattice_deck_core::{
    CONNECT_TIMEOUT, Link, LinkAction, LinkEvent, LinkPhase, Notice, PairedWorker, RECONNECT_FIRST,
    WorkerLink,
};
use lattice_quic::QuicConn;
use lattice_transport::{Conn, PathInfo, Transport};
use nsh_core::prelude::*;
use tokio::sync::{mpsc, watch};

use crate::instances::{InstanceCmd, Instances};
use crate::os::Seen;
use crate::pairing::Ready;
use crate::status::LinkState;
use crate::workspace::Workspace;

/// What the views ask the link task to do.
#[derive(Debug)]
pub(crate) enum Cmd {
    /// A pane's instance command.
    Instance(InstanceCmd),
    /// Link to this newly paired worker instead.
    Worker(PairedWorker),
    /// What the OS reports now: its network and wake count (`crate::os`). The link task
    /// keeps the last value; a change is a network change or a wake.
    #[cfg_attr(
        not(target_os = "macos"),
        expect(
            dead_code,
            reason = "only the macOS OS effect sends it (os.rs); iOS: M2.7"
        )
    )]
    Os(Seen),
    /// `Dismiss` on the input notice of instance `iid`.
    Dismiss(u64),
}

/// The link task's command queue, as the views hold it.
#[expect(
    clippy::disallowed_types,
    reason = "TBD: removed by M2.15 step 5 (architecture.md, Lock exceptions)"
)]
pub(crate) type CmdTx = mpsc::UnboundedSender<Cmd>;

/// Signals the link writes and the views read. `Copy`.
#[derive(Clone, Copy)]
pub(crate) struct Shared {
    pub(crate) ws: Signal<Workspace>,
    pub(crate) trees: Signal<BTreeMap<u64, ViewTree>>,
    /// The active worker's link.
    pub(crate) link: Signal<LinkState>,
    /// Each pane's input notice, by instance id.
    pub(crate) notices: Signal<BTreeMap<u64, Notice>>,
}

/// Starts the link task toward `worker` (none: wait for a pairing). Commands sent after
/// the task ended are dropped.
#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "TBD: removed by M2.15 step 5 (architecture.md, Lock exceptions)"
)]
pub(crate) fn start(
    shared: Shared,
    endpoint: watch::Receiver<Ready>,
    worker: Option<PairedWorker>,
) -> mpsc::UnboundedSender<Cmd> {
    let (tx, rx) = mpsc::unbounded_channel();
    spawn(async move {
        match lattice_wasm::engine() {
            Ok(engine) => run(Instances::new(shared, engine), endpoint, worker, rx).await,
            Err(e) => {
                tracing::warn!(
                    code = e.code(),
                    "no wasm engine: the deck runs without a link"
                );
            }
        }
    });
    tx
}

/// Why the link task leaves one worker.
enum Exit {
    /// Link to this worker instead.
    Switch(PairedWorker),
    /// The views are gone.
    Quit,
}

/// How one phase of the link task ended.
enum Step {
    /// An event for [`Link`].
    Event(LinkEvent),
    /// The link opened and resubscribed; a handle to poll its status.
    Opened(QuicConn, PathInfo),
    /// The dial failed; the code says why.
    Failed(String),
    /// The link ended; the code says why.
    Ended(String),
    /// Leave this worker.
    Exit(Exit),
}

#[expect(
    clippy::disallowed_types,
    reason = "TBD: removed by M2.15 step 5 (architecture.md, Lock exceptions)"
)]
type Cmds = mpsc::UnboundedReceiver<Cmd>;

/// What the link task keeps besides the instances: the endpoint, and what the OS said last.
struct Ctx {
    endpoint: watch::Receiver<Ready>,
    os: Option<Seen>,
}

async fn run(
    mut inst: Instances,
    endpoint: watch::Receiver<Ready>,
    mut worker: Option<PairedWorker>,
    mut cmds: Cmds,
) {
    let mut ctx = Ctx { endpoint, os: None };
    loop {
        let exit = match &worker {
            None => {
                inst.set_link(LinkState::NoWorker);
                idle(&mut inst, &mut ctx, &mut cmds).await
            }
            Some(target) => supervise(&mut inst, &mut ctx, target, &mut cmds).await,
        };
        match exit {
            Exit::Switch(w) => {
                inst.forget();
                worker = Some(w);
            }
            Exit::Quit => return,
        }
    }
}

/// No paired worker: serve commands offline until one pairs.
async fn idle(inst: &mut Instances, ctx: &mut Ctx, cmds: &mut Cmds) -> Exit {
    loop {
        if let Some(Step::Exit(exit)) = command(inst, ctx, cmds.recv().await).await {
            return exit;
        }
    }
}

/// Runs [`Link`] for `target` until the task leaves it.
async fn supervise(
    inst: &mut Instances,
    ctx: &mut Ctx,
    target: &PairedWorker,
    cmds: &mut Cmds,
) -> Exit {
    let (mut link, _dial) = Link::start();
    let mut status: Option<QuicConn> = None;
    let (mut code, mut wait) = (String::new(), RECONNECT_FIRST);
    loop {
        inst.set_phase(link.phase());
        inst.set_link(LinkState::of(link.phase(), &target.name, &code));
        let step = match (link.phase(), status.as_mut()) {
            (LinkPhase::Connecting, _) => dial(inst, ctx, target, cmds).await,
            (LinkPhase::Lost, _) => pause(inst, ctx, cmds, wait).await,
            (_, Some(conn)) => serve(inst, ctx, conn, cmds).await,
            (_, None) => Step::Ended("deck.no_connection".to_owned()),
        };
        let event = match step {
            Step::Exit(exit) => return exit,
            Step::Event(event) => event,
            Step::Opened(conn, path) => {
                status = Some(conn);
                LinkEvent::Opened(path)
            }
            Step::Failed(why) | Step::Ended(why) => {
                tracing::info!(code = why, "worker link lost; dialing again");
                // `Err` from `status_changed`: the connection is over; poll it no more.
                status = None;
                inst.unlinked();
                code = why;
                if link.polls_status() {
                    LinkEvent::Ended
                } else {
                    LinkEvent::DialFailed
                }
            }
        };
        if let Some(LinkAction::Wait(d)) = link.on(event) {
            wait = d;
        }
    }
}

/// A command in any phase. `Some` when the supervisor must act on it.
async fn command(inst: &mut Instances, ctx: &mut Ctx, cmd: Option<Cmd>) -> Option<Step> {
    match cmd {
        None => Some(Step::Exit(Exit::Quit)),
        Some(Cmd::Worker(w)) => Some(Step::Exit(Exit::Switch(w))),
        Some(Cmd::Os(now)) => crate::os::seen(&mut ctx.os, now).then(|| {
            network_changed(&ctx.endpoint);
            Step::Event(LinkEvent::NetworkChanged)
        }),
        Some(Cmd::Dismiss(iid)) => {
            inst.dismiss(iid);
            None
        }
        // Offline (no link) this cannot fail; linked, an error ends the link.
        Some(Cmd::Instance(cmd)) => inst.on_cmd(cmd).await.err().map(Step::Ended),
    }
}

/// Tells the deck transport, once bound, about an OS network change or wake (FR2).
fn network_changed(endpoint: &watch::Receiver<Ready>) {
    let ready = endpoint.borrow().clone();
    if let Some(Ok(endpoint)) = ready {
        endpoint.net.transport().network_changed();
    }
}

/// Waits `delay` before the next dial while serving commands offline.
async fn pause(
    inst: &mut Instances,
    ctx: &mut Ctx,
    cmds: &mut Cmds,
    delay: std::time::Duration,
) -> Step {
    let over = timer(delay);
    tokio::pin!(over);
    loop {
        tokio::select! {
            () = &mut over => return Step::Event(LinkEvent::WaitOver),
            cmd = cmds.recv() => if let Some(step) = command(inst, ctx, cmd).await {
                return step;
            },
        }
    }
}

/// Dials `worker` and resubscribes, both under one [`CONNECT_TIMEOUT`], serving commands
/// offline meanwhile (10-netcore.md › Link, rule 6).
async fn dial(inst: &mut Instances, ctx: &mut Ctx, worker: &PairedWorker, cmds: &mut Cmds) -> Step {
    let open = connect(ctx.endpoint.clone(), worker);
    tokio::pin!(open);
    let deadline = timer(CONNECT_TIMEOUT);
    tokio::pin!(deadline);
    let link = loop {
        tokio::select! {
            opened = &mut open => match opened {
                Ok(link) => break link,
                Err(code) => return Step::Failed(code),
            },
            () = &mut deadline => return Step::Failed(TIMEOUT.to_owned()),
            cmd = cmds.recv() => if let Some(step) = command(inst, ctx, cmd).await {
                return step;
            },
        }
    };
    opened(inst, ctx, link, cmds, deadline).await
}

/// Code of a dial that did not open and resubscribe within [`CONNECT_TIMEOUT`].
const TIMEOUT: &str = "deck.connect_timeout";

/// A dial opened: resubscribe before the same deadline (rule 11). It counts as opened only
/// then. Commands meanwhile take the offline path; closes asked meanwhile follow at once.
async fn opened(
    inst: &mut Instances,
    ctx: &mut Ctx,
    mut link: WorkerLink<QuicConn>,
    cmds: &mut Cmds,
    mut deadline: std::pin::Pin<&mut impl Future<Output = ()>>,
) -> Step {
    let (held, closes) = (inst.held(), inst.take_closes());
    let done = {
        let sub = crate::resubscribe::resubscribe(&mut link, &held, &closes);
        tokio::pin!(sub);
        loop {
            tokio::select! {
                done = &mut sub => break done,
                () = &mut deadline => break Err(TIMEOUT.to_owned()),
                cmd = cmds.recv() => if let Some(step) = command(inst, ctx, cmd).await {
                    inst.requeue(&closes);
                    return step;
                },
            }
        }
    };
    let late = inst.take_closes();
    let done = match done {
        Ok(()) => crate::resubscribe::resubscribe(&mut link, &[], &late).await,
        Err(code) => Err(code),
    };
    if let Err(code) = done {
        inst.requeue(&[closes, late].concat());
        return Step::Failed(code);
    }
    let (conn, path) = (link.conn().clone(), link.path());
    inst.attach(link);
    Step::Opened(conn, path)
}

/// While up or stalled: messages from the worker, the link's status, commands from the views.
/// Input while stalled goes on the connection (FR8).
async fn serve(
    inst: &mut Instances,
    ctx: &mut Ctx,
    status: &mut QuicConn,
    cmds: &mut Cmds,
) -> Step {
    loop {
        let step = tokio::select! {
            msg = inst.next_message() => match msg {
                Ok(msg) => inst.on_message(msg).await.err().map(Step::Ended),
                Err(code) => Some(Step::Ended(code)),
            },
            changed = status.status_changed() => Some(match changed {
                Ok(s) => Step::Event(LinkEvent::Status(s)),
                Err(e) => Step::Ended(e.code().to_owned()),
            }),
            cmd = cmds.recv() => command(inst, ctx, cmd).await,
        };
        if let Some(step) = step {
            return step;
        }
    }
}

/// Opens a link to `worker` at its saved contact from the deck transport, once bound
/// (specs/02-connectivity.md, rules 19 and 19a).
async fn connect(
    mut endpoint: watch::Receiver<Ready>,
    worker: &PairedWorker,
) -> Result<WorkerLink<QuicConn>, String> {
    let ready = endpoint
        .wait_for(Option::is_some)
        .await
        .map_err(|_| "deck.pairing_endpoint".to_owned())?
        .clone();
    let endpoint = ready.unwrap_or_else(|| Err("deck.pairing_endpoint".to_owned()))?;
    endpoint.net.dial(worker).await
}
