use lattice_terminal_grid::CursorShape;

/// Active xterm mouse reporting mode; matches the synced `mouse_mode` strings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MouseMode {
    /// Mouse reporting is disabled.
    #[default]
    None,
    /// X10 compatibility press reporting (`DECSET 9`).
    Press,
    /// VT200 press and release reporting (`DECSET 1000`).
    PressRelease,
    /// Press, release, and motion while a button is held (`DECSET 1002`).
    ButtonMotion,
    /// Press, release, and all motion reporting (`DECSET 1003`).
    AnyMotion,
}

impl MouseMode {
    /// Returns the synced state-v1 token, such as `press_release`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Press => "press",
            Self::PressRelease => "press_release",
            Self::ButtonMotion => "button_motion",
            Self::AnyMotion => "any_motion",
        }
    }
}

/// Active xterm mouse coordinate encoding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MouseEncoding {
    /// Default three-byte `ESC [ M` encoding (`DECSET 1005` off).
    #[default]
    Legacy,
    /// UTF-8 encoded coordinates (`DECSET 1005`).
    Utf8,
    /// SGR `ESC [ < Cb ; Cx ; Cy M/m` encoding (`DECSET 1006`).
    Sgr,
}

impl MouseEncoding {
    /// Returns the stable lowercase encoding token.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Legacy => "legacy",
            Self::Utf8 => "utf8",
            Self::Sgr => "sgr",
        }
    }
}

/// Parser-driven terminal modes that affect input encoding and rendering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Modes {
    pub(crate) application_cursor: bool,
    pub(crate) application_keypad: bool,
    pub(crate) bracketed_paste: bool,
    pub(crate) backspace_sends_bs: bool,
    pub(crate) origin_mode: bool,
    pub(crate) auto_wrap: bool,
    pub(crate) cursor_visible: bool,
    pub(crate) cursor_shape: CursorShape,
    pub(crate) cursor_blink: bool,
    pub(crate) mouse_mode: MouseMode,
    pub(crate) mouse_encoding: MouseEncoding,
    /// Last `DECSET`/`DECRST` 1048 request, kept only for mode reports.
    pub(crate) cursor_save_mode: bool,
}

impl Default for Modes {
    fn default() -> Self {
        Self {
            application_cursor: false,
            application_keypad: false,
            bracketed_paste: false,
            backspace_sends_bs: false,
            origin_mode: false,
            auto_wrap: true,
            cursor_visible: true,
            cursor_shape: CursorShape::Default,
            cursor_blink: false,
            mouse_mode: MouseMode::None,
            mouse_encoding: MouseEncoding::Legacy,
            cursor_save_mode: false,
        }
    }
}

impl Modes {
    /// Sets or clears a mouse reporting mode, leaving another active mode alone.
    pub(crate) fn set_mouse_mode(&mut self, mode: MouseMode, active: bool) {
        if active {
            self.mouse_mode = mode;
        } else if self.mouse_mode == mode {
            self.mouse_mode = MouseMode::None;
        }
    }

    /// Sets or clears a mouse coordinate encoding.
    pub(crate) fn set_mouse_encoding(&mut self, encoding: MouseEncoding, active: bool) {
        if active {
            self.mouse_encoding = encoding;
        } else if self.mouse_encoding == encoding {
            self.mouse_encoding = MouseEncoding::Legacy;
        }
    }

    /// Sets the DECSCUSR cursor style and blink flag.
    pub(crate) fn set_cursor_style(&mut self, style: u16) {
        let (shape, blink) = match style {
            1 => (CursorShape::Block, true),
            2 => (CursorShape::Block, false),
            3 => (CursorShape::Underline, true),
            4 => (CursorShape::Underline, false),
            5 => (CursorShape::Bar, true),
            6 => (CursorShape::Bar, false),
            _ => (CursorShape::Default, false),
        };
        self.cursor_shape = shape;
        self.cursor_blink = blink;
    }
}
