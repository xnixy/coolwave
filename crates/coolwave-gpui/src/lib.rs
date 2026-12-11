//! Coolwave's Linux window, drawn with GPUI in the look of Guesthouse's window: the same theme,
//! frame, titlebar, sidebar, cards and controls (taken from Guesthouse's `shared/ui`, `guesthouse-ui`).
//! The app builds its pages from these; this crate knows nothing of fans or screens.

#![cfg(target_os = "linux")]

pub mod client_frame;
pub mod components;
pub mod controls;
mod desktop;
pub mod popover;
pub mod shell;
pub mod theme;
pub mod window_buttons;
mod window_check;

pub use desktop::blur_offered;
pub use gpui;
pub use gpui_platform;
pub use theme::{AccentColor, BackdropMode, Palette, ThemeFlavor};

/// Why the window can't open here.
#[derive(Debug)]
pub enum NoWindow {
    /// Neither `WAYLAND_DISPLAY` nor `DISPLAY` is set.
    NoDisplay,
    /// The display named doesn't answer.
    NoCompositor(String),
}

impl std::fmt::Display for NoWindow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoDisplay => write!(f, "no display to open the window on (neither WAYLAND_DISPLAY nor DISPLAY is set)"),
            Self::NoCompositor(why) => write!(f, "can't reach the display: {why}"),
        }
    }
}

impl std::error::Error for NoWindow {}

/// Whether there is a display to open a window on. Whether the GPU can draw it, `open_window` answers.
pub fn check_window() -> Result<(), NoWindow> {
    window_check::check()
}
