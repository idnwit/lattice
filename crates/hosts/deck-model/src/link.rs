//! Worker link presentation vocabulary of `docs/specs/ui/03-feedback.md`.

/// Selected path of a connected or stalled link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkPath {
    /// A direct path.
    Direct,
    /// A relay path through `host` (FB-4).
    Relay {
        /// Relay host shown after ` · via `.
        host: String,
    },
}

impl LinkPath {
    fn label(&self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Relay { .. } => "relay",
        }
    }

    /// FB-4 suffix: ` · via <relay host>` on a relay path, empty otherwise.
    fn via(&self) -> String {
        match self {
            Self::Direct => String::new(),
            Self::Relay { host } => format!(" · via {host}"),
        }
    }
}

/// Worker link presentation state: core `connecting | up | stalled | lost`
/// plus the platform-reported asleep worker (FB-16).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkState {
    /// Core `connecting`.
    Connecting,
    /// Core `up` on `path` with a smoothed round-trip time.
    Connected {
        /// Selected path.
        path: LinkPath,
        /// Round-trip time in milliseconds.
        rtt_ms: u32,
    },
    /// Core `stalled` on `path`; it shows no RTT (FB-5).
    Stalled {
        /// Selected path.
        path: LinkPath,
    },
    /// Core `lost`, labelled `offline`.
    Offline {
        /// Stable error code shown in the reconnecting copy.
        code: &'static str,
    },
    /// Platform-reported asleep worker.
    Asleep,
}

/// A link glyph: each mark is one shape with one hue token (FB-6, FB-19).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkMark {
    /// Filled dot in `status/live`: connected, direct.
    FilledDot,
    /// Hollow ring in `status/live`: connected, relay.
    HollowRing,
    /// Bar in `status/wait`: connecting or stalled.
    Bar,
    /// Error square in `status/alert`: offline.
    ErrorSquare,
    /// Hollow dim ring in the `offline` state token: asleep.
    DimRing,
}

/// Pane-level stale treatment derived from the link (WS-32, WS-33, WS-45).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneStaleness {
    /// The link is connected; content is live.
    Live,
    /// The link is stalled: dimmed, stalled border, input keeps flowing.
    Stalled,
    /// The link is connecting, offline, or asleep: dimmed, input refused.
    Offline,
}

impl LinkState {
    /// Whether viewer input may flow over the link: connected, or stalled
    /// with input in flight (WS-44).
    pub(crate) fn usable(&self) -> bool {
        matches!(self, Self::Connected { .. } | Self::Stalled { .. })
    }

    /// The FB connection-state label.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Connecting => "connecting",
            Self::Connected { .. } => "connected",
            Self::Stalled { .. } => "stalled",
            Self::Offline { .. } => "offline",
            Self::Asleep => "asleep",
        }
    }

    /// The FB connection-state glyph.
    pub fn mark(&self) -> LinkMark {
        match self {
            Self::Connecting | Self::Stalled { .. } => LinkMark::Bar,
            Self::Connected {
                path: LinkPath::Direct,
                ..
            } => LinkMark::FilledDot,
            Self::Connected {
                path: LinkPath::Relay { .. },
                ..
            } => LinkMark::HollowRing,
            Self::Offline { .. } => LinkMark::ErrorSquare,
            Self::Asleep => LinkMark::DimRing,
        }
    }

    /// The FB status-bar copy for `peer`.
    ///
    /// TBD: the asleep copy is open in 03-feedback.md; `<peer> · asleep` is interim.
    pub fn status_copy(&self, peer: &str) -> String {
        match self {
            Self::Connecting => format!("{peer} · connecting"),
            Self::Connected { path, rtt_ms } => {
                format!("{peer} · {} · {rtt_ms}ms{}", path.label(), path.via())
            }
            Self::Stalled { path } => format!("{peer} · stalled · {}{}", path.label(), path.via()),
            Self::Offline { code } => format!("{peer} · reconnecting · {code}"),
            Self::Asleep => format!("{peer} · asleep"),
        }
    }

    /// Pane treatment of content behind this link.
    pub(crate) fn staleness(&self) -> PaneStaleness {
        match self {
            Self::Connected { .. } => PaneStaleness::Live,
            Self::Stalled { .. } => PaneStaleness::Stalled,
            Self::Connecting | Self::Offline { .. } | Self::Asleep => PaneStaleness::Offline,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relay() -> LinkPath {
        LinkPath::Relay {
            host: "relay.example".to_owned(),
        }
    }

    fn all() -> [LinkState; 7] {
        [
            LinkState::Connecting,
            LinkState::Connected {
                path: LinkPath::Direct,
                rtt_ms: 18,
            },
            LinkState::Connected {
                path: relay(),
                rtt_ms: 64,
            },
            LinkState::Stalled {
                path: LinkPath::Direct,
            },
            LinkState::Stalled { path: relay() },
            LinkState::Offline {
                code: "reliable.unreachable",
            },
            LinkState::Asleep,
        ]
    }

    #[test]
    fn labels_follow_the_feedback_vocabulary_only() {
        let labels: Vec<_> = all().iter().map(LinkState::label).collect();
        assert_eq!(
            labels,
            [
                "connecting",
                "connected",
                "connected",
                "stalled",
                "stalled",
                "offline",
                "asleep"
            ]
        );
    }

    #[test]
    fn marks_follow_the_feedback_shape_table() {
        let marks: Vec<_> = all().iter().map(LinkState::mark).collect();
        assert_eq!(
            marks,
            [
                LinkMark::Bar,
                LinkMark::FilledDot,
                LinkMark::HollowRing,
                LinkMark::Bar,
                LinkMark::Bar,
                LinkMark::ErrorSquare,
                LinkMark::DimRing,
            ]
        );
    }

    #[test]
    fn status_copy_follows_the_feedback_formats() {
        let copies: Vec<_> = all().iter().map(|link| link.status_copy("b1")).collect();
        assert_eq!(
            copies,
            [
                "b1 · connecting",
                "b1 · direct · 18ms",
                "b1 · relay · 64ms · via relay.example",
                "b1 · stalled · direct",
                "b1 · stalled · relay · via relay.example",
                "b1 · reconnecting · reliable.unreachable",
                "b1 · asleep",
            ]
        );
    }

    #[test]
    fn stalled_input_flows_and_unconfirmed_links_refuse_it() {
        let usable: Vec<_> = all().iter().map(LinkState::usable).collect();
        assert_eq!(usable, [false, true, true, true, true, false, false]);
    }

    #[test]
    fn connecting_and_asleep_panes_take_the_offline_treatment() {
        let stale: Vec<_> = all().iter().map(LinkState::staleness).collect();
        assert_eq!(
            stale,
            [
                PaneStaleness::Offline,
                PaneStaleness::Live,
                PaneStaleness::Live,
                PaneStaleness::Stalled,
                PaneStaleness::Stalled,
                PaneStaleness::Offline,
                PaneStaleness::Offline,
            ]
        );
    }
}
