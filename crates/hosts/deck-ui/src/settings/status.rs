//! Connectivity Status block, Relay RTT level, Status notice and Test relay
//! (components.md › Relay RTT level, Status notice, Test relay result;
//! specs/02-connectivity.md › Relay status).

use nsh_core::prelude::*;

use crate::components::interact::dim;
use crate::components::reason::disabled_reason;
use crate::components::{ButtonKind, Status, button, link_chip, state_glyph};
use crate::style::{HAIRLINE, RING_STROKE, body, hrow, meta, mono, typed};
use crate::tokens::{color, radius, row, space, state, typo};

/// Label column of the Status block (canvas: 160px). Not a token.
const LABEL_W: f32 = 160.0;
/// Status block header height (canvas: 40px). Not a token.
const HEAD_H: f32 = 40.0;
/// Signal bars: 2px wide, 1px apart, 4, 7 and 10px tall (canvas).
const BAR_W: f32 = 2.0;
/// Gap between two signal bars.
const BAR_GAP: f32 = 1.0;
/// Bar heights, shortest first.
const BARS: [f32; 3] = [4.0, 7.0, 10.0];
/// `Testing…` spinner size (canvas: 10px).
const SPINNER: f32 = 10.0;

/// Relay RTT level (tokens.md › Relay RTT level): filled-bar count + hue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RttLevel {
    /// `rtt/good`: 3 bars.
    Good,
    /// `rtt/fair`: 2 bars.
    Fair,
    /// `rtt/poor`: 1 bar.
    Poor,
    /// `rtt/down`: empty bars with a cross.
    Down,
}

impl RttLevel {
    /// The level's word, for the `aria-label` and the caption.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Good => "good",
            Self::Fair => "fair",
            Self::Poor => "poor",
            Self::Down => "down",
        }
    }

    fn filled(self) -> usize {
        match self {
            Self::Good => 3,
            Self::Fair => 2,
            Self::Poor => 1,
            Self::Down => 0,
        }
    }

    fn hue(self) -> Rgba {
        match self {
            Self::Good => state::RTT_GOOD,
            Self::Fair => state::RTT_FAIR,
            Self::Poor => state::RTT_POOR,
            Self::Down => state::RTT_DOWN,
        }
    }
}

/// `signal-bars` glyph: filled bars in the level's hue, the rest 1px `fg/dim` outlines. Down
/// adds a cross in `rtt/down` before the bars.
pub(crate) fn rtt_glyph(level: RttLevel) -> View {
    let bars = BARS.iter().enumerate().map(move |(i, h)| {
        let bar = view().flex_none().w(px(BAR_W)).h(px(*h));
        if i < level.filled() {
            bar.bg(level.hue())
        } else {
            bar.border(px(HAIRLINE)).border_color(color::FG_DIM)
        }
    });
    view()
        .flex_none()
        .flex_row()
        .items_end()
        .gap(px(BAR_GAP))
        .when(level == RttLevel::Down, |g| {
            g.child(
                typed(text("×"), typo::MONO_META)
                    .text_color(level.hue())
                    .self_start(),
            )
        })
        .children(bars)
}

/// What a row's mark draws: a state glyph or a signal-bars glyph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// State glyph (shape + hue).
    State(Status),
    /// Relay RTT level.
    Rtt(RttLevel),
}

/// Text color of a Status row value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusTone {
    /// `fg`.
    Normal,
    /// `fg/dim`: no value.
    Dim,
    /// `error`, always with the error square.
    Error,
}

/// One Status block row: label, mark, value, and a `fg/dim` suffix (`at 10:14:02`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusLine {
    /// `Registration`, `Relay RTT`, ….
    pub label: String,
    /// Glyph before the value.
    pub mark: Option<Mark>,
    /// The value (`registered`, `relay rtt · 42ms`).
    pub text: String,
    /// Value color.
    pub tone: StatusTone,
    /// Trailing text in `fg/dim`.
    pub suffix: Option<String>,
}

/// Status notice (components.md › Status notice): glyph + an optional bold lead + text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusNote {
    /// `Waiting` for a warning, `Error` for a stop.
    pub status: Status,
    /// Bold first words (`No path to this deck.`).
    pub lead: Option<String>,
    /// The text.
    pub text: String,
}

/// The `Test relay` button state (specs/02-connectivity.md, rule 28).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestState {
    /// Enabled.
    Ready,
    /// Disabled, spinner + `Testing…`.
    Running,
    /// Disabled: relay `none`.
    NoRelay,
    /// Disabled: the deck transport is not bound.
    NoNet,
}

/// One Link chip per peer: glyph + `build-01 · direct · 18ms`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerChip {
    /// Link glyph: `Online` direct, `Relay` relay, `Waiting` stalled.
    pub status: Status,
    /// Chip text.
    pub text: String,
}

/// Everything the Status block shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusView {
    /// Rows in order.
    pub rows: Vec<StatusLine>,
    /// Peers, after the rows.
    pub peers: Vec<PeerChip>,
    /// The notice under the peers.
    pub notice: Option<StatusNote>,
    /// `Test relay` button.
    pub test: TestState,
}

/// Status block: `Status · read-only · live` with `Test relay`, the rows, the peers, the
/// notice, then the RTT level legend.
pub(crate) fn status_block(status: &StatusView, on_test: impl Fn() + 'static) -> View {
    let mut rows = view()
        .py(px(space::SP_2))
        .px(px(space::SP_3))
        .gap(px(HAIRLINE));
    for line in &status.rows {
        rows = rows.child(status_row(line));
    }
    if !status.peers.is_empty() {
        let chips = hrow(space::SP_1)
            .flex_1()
            .flex_wrap()
            .children(status.peers.iter().map(|p| link_chip(p.status, &p.text)));
        rows = rows.child(labelled("Peers", chips));
    }
    view()
        .flex_none()
        .border(px(HAIRLINE))
        .border_color(color::LINE_STRONG)
        .rounded(px(radius::R_6))
        .bg(color::BG_1)
        .label("Connection status".to_owned())
        .child(head(status.test, on_test))
        .child(rows)
        .when_some(status.notice.as_ref(), |b, n| b.child(status_notice(n)))
        .child(legend())
}

fn head(test: TestState, on_test: impl Fn() + 'static) -> View {
    let running = test == TestState::Running;
    let enabled = test == TestState::Ready;
    let label = if running { "Testing…" } else { "Test relay" };
    let chord = (!running).then_some("⌘⇧T");
    let mut action = button(ButtonKind::Secondary, label, chord, row::ROW_SM)
        .flex_none()
        .accessibility_state(AccessibilityState {
            disabled: !enabled,
            busy: running,
            ..AccessibilityState::default()
        })
        .opacity(dim(!enabled));
    if running {
        action = action.child(spinner());
    }
    match test {
        TestState::NoRelay => action = action.tooltip(text("No home relay: nothing to test")),
        TestState::NoNet => action = action.tooltip(text("No deck transport: nothing to test")),
        TestState::Ready | TestState::Running => {}
    }
    if enabled {
        action = action.on_press(move |_: &PressEvent| on_test());
    }
    let reason = match test {
        TestState::NoRelay => Some("Relay is none. Set a home relay."),
        TestState::NoNet => Some("No deck transport: nothing to test"),
        TestState::Ready | TestState::Running => None,
    };
    hrow(space::SP_2)
        .h(px(HEAD_H))
        .px(px(space::SP_3))
        .border_b(px(HAIRLINE))
        .border_color(color::LINE)
        .child(typed(text("Status"), typo::HEADING).text_color(color::FG))
        .child(meta("read-only · live"))
        .child(view().flex_1())
        .child(action)
        .when_some(reason, |h, r| h.child(disabled_reason("Test relay", r)))
}

/// Spinner of a running test: a `line/strong` ring with an `accent` top.
///
/// TBD: the canvas shows it still; no motion token names its turn.
fn spinner() -> View {
    view()
        .flex_none()
        .size(px(SPINNER))
        .rounded_full()
        .border(px(RING_STROKE))
        .border_color(color::LINE_STRONG)
        .border_t_color(color::ACCENT)
}

fn labelled(label: &str, value: View) -> View {
    view()
        .flex_row()
        .items_start()
        .py(px(space::SP_1))
        .child(
            view()
                .flex_none()
                .w(px(LABEL_W))
                .child(body(label.to_owned(), color::FG_MUTED)),
        )
        .child(value)
}

fn status_row(line: &StatusLine) -> View {
    let fg = match line.tone {
        StatusTone::Normal => color::FG,
        StatusTone::Dim => color::FG_DIM,
        StatusTone::Error => state::ERROR,
    };
    let name = match line.mark {
        Some(Mark::Rtt(level)) => format!("{}: {}, {}", line.label, level.name(), line.text),
        _ => format!("{}: {}", line.label, line.text),
    };
    // The canvas names a live level after the value (`relay rtt · 42ms good`); a timed
    // result carries its time instead.
    let word = match line.mark {
        Some(Mark::Rtt(level)) if level != RttLevel::Down && line.suffix.is_none() => {
            Some(level.name())
        }
        _ => None,
    };
    let value = hrow(space::SP_2)
        .flex_1()
        .min_w(px(0.0))
        .label(name)
        .when_some(line.mark, |v, m| v.child(mark(m)))
        .child(mono(line.text.clone(), fg))
        .when_some(line.suffix.as_ref(), |v, s| {
            v.child(mono(s.clone(), color::FG_DIM))
        })
        .when_some(word, |v, w| v.child(meta(w)));
    labelled(&line.label, value)
}

fn mark(m: Mark) -> View {
    match m {
        Mark::State(s) => state_glyph(s),
        Mark::Rtt(level) => rtt_glyph(level),
    }
}

/// Status notice: on `bg/0` so it stands off the block.
pub(crate) fn status_notice(note: &StatusNote) -> View {
    let alert = note.status == Status::Error;
    let all = match &note.lead {
        Some(lead) => format!("{lead} {}", note.text),
        None => note.text.clone(),
    };
    hrow(space::SP_2)
        .items_start()
        .mx(px(space::SP_3))
        .mb(px(space::SP_2))
        .py(px(space::SP_2))
        .px(px(space::SP_3))
        .rounded(px(radius::R_3))
        .border(px(HAIRLINE))
        .border_color(color::LINE_STRONG)
        .bg(color::BG_0)
        .when(alert, |v| v.role(AccessibilityRole::Alert))
        .label(all)
        .child(view().pt(px(space::SP_1)).child(state_glyph(note.status)))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .when_some(note.lead.as_ref(), |v, lead| {
                    v.child(body(lead.clone(), color::FG).font_weight(FontWeight(600)))
                })
                .child(body(note.text.clone(), color::FG)),
        )
}

/// `RTT levels` legend under the block (canvas).
fn legend() -> View {
    let item = |level: RttLevel, caption: &str| {
        hrow(space::SP_1)
            .child(rtt_glyph(level))
            .child(meta(caption.to_owned()))
    };
    hrow(space::SP_3)
        .flex_wrap()
        .py(px(space::SP_2))
        .px(px(space::SP_3))
        .border_t(px(HAIRLINE))
        .border_color(color::LINE)
        .child(meta("RTT levels"))
        .child(item(RttLevel::Good, "< 50ms"))
        .child(item(RttLevel::Fair, "50–150ms"))
        .child(item(RttLevel::Poor, "> 150ms"))
        .child(item(RttLevel::Down, "relay · down"))
}
