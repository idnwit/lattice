#![doc = include_str!("../README.md")]

mod describe;
mod detached;
#[cfg(test)]
mod fixtures;
pub mod fonts;
pub mod menus;
mod render;
pub mod shortcuts;
pub mod tokens;
mod view;

#[cfg(test)]
mod tests;

pub use detached::{DetachedWindows, WindowGone};
pub use view::app_settings::{AppSettingRow, AppSettings, AppSettingsSink, SettingEdit};
pub use view::overlays::ClipboardWrite;
pub use view::recorder::ShortcutStore;
pub use view::terminal_scroll::ScrollSpeed;
pub use view::windows::ActivationSink;
pub use view::{DeckView, Delivery, InputSink, SinkReply};
