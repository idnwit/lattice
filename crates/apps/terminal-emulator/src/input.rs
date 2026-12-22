use lattice_input_events::{KeyName, MouseAction, MouseButton};

/// Key action of one `TermKeyRequest`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAction {
    /// Initial key down.
    Press,
    /// Host auto-repeat while the key is held.
    Repeat,
    /// Key release; accepted and encodes zero bytes.
    Release,
}

/// Independent boolean modifier flags carried by key and mouse requests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    shift: bool,
    ctrl: bool,
    alt: bool,
    meta: bool,
}

impl Modifiers {
    /// Constructs modifier flags in `shift, ctrl, alt, meta` order.
    pub const fn new(shift: bool, ctrl: bool, alt: bool, meta: bool) -> Self {
        Self {
            shift,
            ctrl,
            alt,
            meta,
        }
    }

    /// Whether shift was active.
    pub const fn shift(self) -> bool {
        self.shift
    }

    /// Whether control was active.
    pub const fn ctrl(self) -> bool {
        self.ctrl
    }

    /// Whether alt or option was active.
    pub const fn alt(self) -> bool {
        self.alt
    }

    /// Whether meta or command was active.
    pub const fn meta(self) -> bool {
        self.meta
    }

    pub(crate) fn alt_or_meta(self) -> bool {
        self.alt || self.meta
    }

    pub(crate) fn xterm_extra(self) -> u8 {
        let mut extra = 0_u8;
        if self.shift {
            extra |= 1;
        }
        if self.alt_or_meta() {
            extra |= 2;
        }
        if self.ctrl {
            extra |= 4;
        }
        extra
    }

    /// Keyboard protocol modifier bits: meta is the protocol's `super` bit.
    pub(crate) fn kitty_extra(self) -> u8 {
        u8::from(self.shift)
            | u8::from(self.alt) << 1
            | u8::from(self.ctrl) << 2
            | u8::from(self.meta) << 3
    }

    pub(crate) fn mouse_bits(self) -> u32 {
        let mut bits = 0_u32;
        if self.shift {
            bits |= 4;
        }
        if self.alt_or_meta() {
            bits |= 8;
        }
        if self.ctrl {
            bits |= 16;
        }
        bits
    }
}

/// One semantic key event: key identity, action, and modifiers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRequest {
    name: KeyName,
    action: KeyAction,
    modifiers: Modifiers,
}

impl KeyRequest {
    /// Constructs a key request from its identity, action, and modifiers.
    pub fn new(name: KeyName, action: KeyAction, modifiers: Modifiers) -> Self {
        Self {
            name,
            action,
            modifiers,
        }
    }

    /// Constructs a plain press request with no modifiers.
    pub fn press(name: KeyName) -> Self {
        Self::new(name, KeyAction::Press, Modifiers::default())
    }

    /// Key identity.
    pub fn name(&self) -> &KeyName {
        &self.name
    }

    /// Key action.
    pub const fn action(&self) -> KeyAction {
        self.action
    }

    /// Independent modifier flags.
    pub const fn modifiers(&self) -> Modifiers {
        self.modifiers
    }
}

/// One semantic mouse event at zero-based cell coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MouseRequest {
    action: MouseAction,
    button: MouseButton,
    col: u32,
    row: u32,
    modifiers: Modifiers,
}

impl MouseRequest {
    /// Constructs a mouse request from its action, button, cell, and modifiers.
    pub const fn new(
        action: MouseAction,
        button: MouseButton,
        col: u32,
        row: u32,
        modifiers: Modifiers,
    ) -> Self {
        Self {
            action,
            button,
            col,
            row,
            modifiers,
        }
    }

    /// Pointer action.
    pub const fn action(&self) -> MouseAction {
        self.action
    }

    /// Button associated with the action.
    pub const fn button(&self) -> MouseButton {
        self.button
    }

    /// Zero-based cell column.
    pub const fn col(&self) -> u32 {
        self.col
    }

    /// Zero-based cell row.
    pub const fn row(&self) -> u32 {
        self.row
    }

    /// Independent modifier flags.
    pub const fn modifiers(&self) -> Modifiers {
        self.modifiers
    }
}
