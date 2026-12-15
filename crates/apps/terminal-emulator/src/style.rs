use lattice_terminal_grid::{
    ATTR_BOLD, ATTR_DIM, ATTR_INVERSE, ATTR_ITALIC, ATTR_UNDERLINE, Color,
};

/// Current SGR style and stored style of one cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Style {
    pub(crate) fg: Color,
    pub(crate) bg: Color,
    pub(crate) attrs: u8,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            fg: Color::Default,
            bg: Color::Default,
            attrs: 0,
        }
    }
}

impl Style {
    /// Clears colors and attributes to the terminal default.
    pub(crate) fn reset(&mut self) {
        self.fg = Color::Default;
        self.bg = Color::Default;
        self.attrs = 0;
    }
}

/// Applies one SGR parameter list to `style`.
pub(crate) fn apply_sgr(style: &mut Style, params: &vte::Params) {
    if params.is_empty() {
        style.reset();
        return;
    }
    let items: Vec<&[u16]> = params.iter().collect();
    let mut index = 0_usize;
    while let Some(param) = items.get(index).copied() {
        let consumed = apply_sgr_param(style, param, items.get(index + 1..).unwrap_or(&[]));
        index = index.saturating_add(1).saturating_add(consumed);
    }
}

fn apply_sgr_param(style: &mut Style, param: &[u16], rest: &[&[u16]]) -> usize {
    match param {
        [] | [0] => style.reset(),
        [1] => style.attrs |= ATTR_BOLD,
        [2] => style.attrs |= ATTR_DIM,
        [3] => style.attrs |= ATTR_ITALIC,
        [4] => style.attrs |= ATTR_UNDERLINE,
        [4, sub] if *sub == 0 => style.attrs &= !ATTR_UNDERLINE,
        [4, ..] => style.attrs |= ATTR_UNDERLINE,
        [21] => style.attrs |= ATTR_UNDERLINE,
        [7] => style.attrs |= ATTR_INVERSE,
        [22] => style.attrs &= !(ATTR_BOLD | ATTR_DIM),
        [23] => style.attrs &= !ATTR_ITALIC,
        [24] => style.attrs &= !ATTR_UNDERLINE,
        [27] => style.attrs &= !ATTR_INVERSE,
        [n @ 30..=37] => style.fg = Color::Palette(byte(*n).unwrap_or(0).saturating_sub(30)),
        [n @ 90..=97] => style.fg = Color::Palette(byte(*n).unwrap_or(90).saturating_sub(82)),
        [n @ 40..=47] => style.bg = Color::Palette(byte(*n).unwrap_or(40).saturating_sub(40)),
        [n @ 100..=107] => style.bg = Color::Palette(byte(*n).unwrap_or(100).saturating_sub(92)),
        [39] => style.fg = Color::Default,
        [49] => style.bg = Color::Default,
        [code @ (38 | 48), ..] => return apply_extended(style, *code, param, rest),
        _ => {}
    }
    0
}

fn apply_extended(style: &mut Style, code: u16, param: &[u16], rest: &[&[u16]]) -> usize {
    let foreground = code == 38;
    let colon = colon_color(param);
    let (color, consumed) = match colon {
        Some(color) => (Some(color), 0),
        None => semicolon_color(rest),
    };
    if let Some(color) = color {
        if foreground {
            style.fg = color;
        } else {
            style.bg = color;
        }
    }
    consumed
}

fn colon_color(param: &[u16]) -> Option<Color> {
    match param {
        [_, 5, index] => Some(Color::Palette(byte(*index)?)),
        [_, 2, red, green, blue] => Some(rgb(*red, *green, *blue)?),
        [_, 2, _colorspace, red, green, blue] => Some(rgb(*red, *green, *blue)?),
        _ => None,
    }
}

fn semicolon_color(rest: &[&[u16]]) -> (Option<Color>, usize) {
    match rest.first().copied() {
        Some([5]) => {
            let color = rest
                .get(1)
                .and_then(|item| single(item))
                .and_then(byte)
                .map(Color::Palette);
            (color, rest.len().min(2))
        }
        Some([2]) => {
            let red = rest.get(1).and_then(|item| single(item));
            let green = rest.get(2).and_then(|item| single(item));
            let blue = rest.get(3).and_then(|item| single(item));
            let color = match (red, green, blue) {
                (Some(r), Some(g), Some(b)) => rgb(r, g, b),
                _ => None,
            };
            (color, rest.len().min(4))
        }
        _ => (None, 0),
    }
}

fn single(param: &[u16]) -> Option<u16> {
    match param {
        [value] => Some(*value),
        _ => None,
    }
}

fn byte(value: u16) -> Option<u8> {
    u8::try_from(value).ok()
}

fn rgb(red: u16, green: u16, blue: u16) -> Option<Color> {
    Some(Color::Rgb {
        r: byte(red)?,
        g: byte(green)?,
        b: byte(blue)?,
    })
}
