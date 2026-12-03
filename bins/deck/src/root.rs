//! The deck's root: the M1 PoC shell (D40, D41; specs/03-sessions.md, M1 PoC deck).
//!
//! Workspace only: tabs, splits, the `+` menu of built-in apps, the empty-pane app picker,
//! the close confirmation, and a status line for the local worker link. Each live pane draws
//! its instance's view tree ([`crate::interp`]). `⌘,` and the rail's gear open the Settings
//! tab ([`crate::settings`]; specs/10-settings.md, rules 16–18). On a phone-width window the workspace shows
//! the focused pane only, with a pager over it (`pane n/m`).

use std::collections::BTreeMap;
use std::rc::Rc;

use lattice_builtin_apps::Builtin;
use lattice_deck_core::{ActiveWorker, PaneId};
use lattice_deck_ui::components::{Status, link_indicator, pane_switcher, status_bar};
use lattice_deck_ui::layout::{Layout, Panels, Region, Regions, Shell, responsive_layout};
use lattice_deck_ui::settings::EditScope;
use lattice_deck_ui::style::{meta, spacer};
use lattice_deck_ui::tokens::row;
use lattice_deck_ui::workspace::{
    AppChoice, Axis, SplitNode, TabBar, TabItem, app_picker, bind_pane_keys, split_view,
};
use nsh_core::element::desktop::{current_window, window as app_window};
use nsh_core::prelude::*;

use crate::connectivity::ConnShared;
use crate::instances::InstanceCmd;
use crate::invite::InviteDialog;
use crate::link::Shared;
use crate::pairing::Pairing;
use crate::queue::{Cmd, CmdTx};
use crate::settings::SettingsUi;
use crate::status::LinkState;
use crate::workspace::{App, CloseAsk, Pane, Workspace};

mod pane;

use pane::{pane_status, pane_view, title};

/// Desktop canvas size (artboard "Desktop / Web — Advanced workspace").
const DESKTOP_SIZE: (f32, f32) = (1440.0, 900.0);
/// Mobile canvas size (artboards "Mobile — …").
const MOBILE_SIZE: (f32, f32) = (390.0, 844.0);
/// Opens the `+` menu (specs/09-keyboard.md: `⌘T`).
const NEW_TAB_KEY: &str = "mod+t";
/// Opens or focuses the Settings tab (specs/09-keyboard.md: `⌘,`).
const SETTINGS_KEY: &str = "mod+,";

/// Size of the window when it opens on a desktop.
///
/// `LATTICE_DECK_LAYOUT=mobile` opens a phone-sized window, so the mobile
/// layout can be shown on macOS. On iOS the window fills the screen.
fn opening_size() -> Size<Points> {
    let mobile = std::env::var("LATTICE_DECK_LAYOUT").is_ok_and(|v| v == "mobile");
    let (w, h) = if mobile { MOBILE_SIZE } else { DESKTOP_SIZE };
    size(px(w), px(h))
}

/// The apps this deck ships: every built-in package (D44), in app id order.
fn apps() -> Vec<AppChoice> {
    lattice_builtin_apps::PACKAGES
        .iter()
        .map(|p| AppChoice::new(p.id, p.name))
        .collect()
}

/// Handles the views share. `Copy`.
#[derive(Clone, Copy)]
pub(crate) struct Deck {
    pub(crate) shared: Shared,
    /// The link task's command queue.
    cmds: Stored<CmdTx>,
    /// The Add worker dialog and its pairing task.
    pub(crate) pairing: Pairing,
    /// The Settings tab and the connectivity owner.
    settings: SettingsUi,
}

impl Deck {
    fn ws(self, f: impl FnOnce(&mut Workspace)) {
        self.shared.ws.update(f);
    }

    /// A UI event for the viewer of `iid` (`crate::queue`: never blocks).
    fn event(self, iid: u64, event: lattice_app::view::UiEvent) {
        self.cmds.with(|tx| tx.event(iid, event));
    }

    /// `Dismiss` on the input notice of instance `iid`.
    fn dismiss(self, iid: u64) {
        self.cmds.with(|tx| tx.dismiss(iid));
    }

    /// `create`, `close`: never lost; on a full queue a task waits for room (`crate::queue`).
    fn send(self, cmd: InstanceCmd) {
        let owner = self.pairing.owner;
        self.cmds
            .with(|tx| tx.send_or_later(owner, Cmd::Instance(cmd), move |cmd| self.unsent(&cmd)));
    }

    /// The link task ended: nothing will ever answer `cmd`.
    fn unsent(self, cmd: &Cmd) {
        match cmd {
            Cmd::Instance(InstanceCmd::Create { pane, .. }) => {
                let pane = *pane;
                self.ws(|w| w.failed(pane, "deck.no_worker".to_owned()));
            }
            // The pane goes now.
            Cmd::Instance(InstanceCmd::Close { .. }) => self.ws(|w| w.instances(&[])),
            _ => {}
        }
    }

    /// `⌘,` or the gear: the Settings tab, opened or focused (specs/10-settings.md, rule 16).
    fn open_settings(self) {
        let mut opened = None;
        self.ws(|w| opened = w.open_settings());
        if opened.is_none() {
            tracing::warn!("no tab number left for Settings");
        }
    }

    fn create(self, pane: PaneId, app: &'static Builtin) {
        self.send(InstanceCmd::Create { pane, app });
    }

    /// `+` menu: a new tab creating `app_id`.
    fn open(self, app_id: &str) {
        let Some(app) = lattice_builtin_apps::by_id(app_id) else {
            return;
        };
        let mut pane = None;
        self.ws(|w| pane = w.new_tab(App::of(app)));
        if let Some(pane) = pane {
            self.create(pane, app);
        }
    }

    /// App picker: pane `pane` creates `app_id`.
    fn pick(self, pane: PaneId, app_id: &str) {
        let Some(app) = lattice_builtin_apps::by_id(app_id) else {
            return;
        };
        let mut picked = false;
        self.ws(|w| picked = w.pick(pane, App::of(app)));
        if picked {
            self.create(pane, app);
        }
    }

    /// `⌘D` / `⌘⇧D`: a picker pane after the focused one.
    fn split(self, axis: Axis) {
        let mut added = None;
        self.ws(|w| added = w.split(axis));
        if added.is_none() {
            tracing::debug!("nothing to split");
        }
    }

    /// `⌘W`: close the focused pane, asking first when it holds an instance.
    fn close(self) {
        let mut ask = CloseAsk::Nothing;
        self.ws(|w| ask = w.ask_close());
        if ask == CloseAsk::Nothing {
            tracing::debug!("nothing to close");
        }
    }

    fn confirm(self) {
        let mut iid = None;
        self.ws(|w| iid = w.confirm_close());
        if let Some(iid) = iid {
            self.send(InstanceCmd::Close { iid });
        }
    }
}

/// Root component: one window; the layout follows its width.
///
/// NSH window model v2: the app host never shows; the app declares its own
/// window. Off the desktops (iOS) the window's content fills the app surface.
#[component]
pub fn DeckApp() -> impl IntoElement {
    lattice_deck_ui::fonts::register();
    let files = crate::data::deck_files();
    let list = crate::data::paired_workers(files.as_ref());
    let shared = Shared {
        ws: signal(Workspace::default()),
        trees: signal(BTreeMap::new()),
        link: signal(LinkState::NoWorker),
        notices: signal(BTreeMap::new()),
    };
    let active = ActiveWorker::latest(&list);
    let (ready, endpoint) = tokio::sync::watch::channel(None);
    let target = active.worker(&list).cloned();
    let cmds = stored(crate::link::start(shared, endpoint.clone(), target));
    crate::os::follow(cmds);
    let conn = ConnShared::new(files.as_ref());
    let conn_tx = crate::connectivity::start(conn, files.clone(), endpoint.clone());
    let settings = SettingsUi {
        scope: signal(EditScope::User),
        conn,
        link: shared.link,
        tx: stored(conn_tx),
    };
    let deck = Deck {
        shared,
        cmds,
        pairing: Pairing {
            dialog: signal(InviteDialog::default()),
            workers: signal(list),
            active: signal(active),
            files: stored(files),
            cmds,
            endpoint: stored(endpoint),
            task: stored(None),
            owner: Owner::current(),
        },
        settings,
    };
    deck.pairing.start(ready);
    app_window()
        .id("main")
        .title("Lattice")
        .default_size(opening_size())
        .content(move || screen(deck))
}

fn screen(deck: Deck) -> View {
    // A binary started from a terminal is not activated by macOS: bring the window front.
    let win = current_window();
    effect(move || win.focus());
    bind_pane_keys(move |axis| deck.split(axis), move || deck.close());
    on_key(SETTINGS_KEY, move |_| deck.open_settings());
    let link = deck.shared.link;
    let ws = deck.shared.ws;
    let gear = crate::rail::Gear {
        active: computed(move || ws.with(Workspace::settings_active)),
        on_open: Rc::new(move || deck.open_settings()),
    };
    let shell = Shell::new(move || workspace(deck))
        .rail(move || crate::rail::rail(link, deck.pairing, gear.clone()))
        .status(move || {
            status_bar()
                .child(dynamic(move || {
                    link.with(|l| link_indicator(l.status(), &l.text()))
                }))
                .child(spacer())
                .child(meta("⌘T new tab · ⌘D split · ⌘W close"))
        });
    responsive_layout(
        shell,
        Panels::new(false, false),
        Regions::new(Region::Workspace),
    )
}

fn workspace(deck: Deck) -> View {
    let ws = deck.shared.ws;
    let bar = TabBar::new(move || ws.with(tab_items), move || ws.with(|w| w.active))
        .apps(apps())
        .menu_key(NEW_TAB_KEY)
        .on_select(move |i| deck.ws(|w| w.select(i)))
        .on_pick(move |id| deck.open(&id))
        .on_split(move |axis| deck.split(axis));
    let mobile = computed(|| Layout::for_width(window().width.0) == Layout::Mobile);
    let unpaired = deck.pairing.workers;
    // Settings is built once while it shows, not on every workspace change: a draft and
    // focus in it survive.
    let settings = computed(move || ws.with(Workspace::settings_active));
    view()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .relative()
        .child(bar.render())
        .child(
            when(settings, move || {
                crate::settings::settings_view(deck.settings)
            })
            .otherwise(move || {
                dynamic(move || {
                    let mobile = mobile.get();
                    ws.with(|w| match w.tab() {
                        None if unpaired.with(|l| l.workers().is_empty()) => {
                            crate::rail::no_worker(deck.pairing)
                        }
                        None => {
                            let height = if mobile { row::ROW_TOUCH } else { row::ROW_MD };
                            app_picker(&apps(), height, move |id| deck.open(&id))
                        }
                        Some(tab) if mobile => focused_page(deck, w, &tab.root, tab.focused),
                        Some(tab) => {
                            let focused = tab.focused;
                            let confirming = w.confirming;
                            split_view(&tab.root, &|p: &Pane| {
                                pane_view(deck, p, p.id == focused, confirming == Some(p.id), false)
                            })
                        }
                    })
                })
            }),
        )
        .child(crate::rail::dialog(deck.pairing))
}

fn tab_items(w: &Workspace) -> Vec<TabItem> {
    w.tabs
        .iter()
        .map(|t| {
            let leaves = t.root.leaves();
            let status = if leaves
                .iter()
                .any(|p| pane_status(&p.content) == Status::Error)
            {
                Status::Error
            } else {
                Status::Online
            };
            TabItem {
                name: t.name.to_lowercase(),
                status,
                panes: leaves.len(),
            }
        })
        .collect()
}

/// Mobile: the focused pane only; a pager over it when the tab has more than one.
fn focused_page(deck: Deck, w: &Workspace, root: &SplitNode<Pane>, focused: PaneId) -> View {
    let leaves = root.leaves();
    let at = leaves.iter().position(|p| p.id == focused).unwrap_or(0);
    let Some(pane) = leaves.get(at) else {
        return view();
    };
    let pages: Vec<Status> = leaves.iter().map(|p| pane_status(&p.content)).collect();
    view()
        .flex_1()
        .min_h(px(0.0))
        .when(pages.len() > 1, |v| {
            v.child(pane_switcher(
                &pages,
                at,
                &title(&pane.content),
                move || {
                    deck.ws(Workspace::next_pane);
                },
            ))
        })
        .child(pane_view(
            deck,
            pane,
            true,
            w.confirming == Some(pane.id),
            true,
        ))
}

#[cfg(test)]
mod tests;
