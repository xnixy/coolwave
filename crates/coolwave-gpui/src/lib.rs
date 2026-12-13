//! Coolwave's window on Linux and Windows, drawn with GPUI in the look of Guesthouse's window: the
//! same theme, frame, titlebar, sidebar, cards and controls (taken from Guesthouse's `shared/ui`,
//! `guesthouse-ui`). The app builds its pages from these; this crate knows nothing of fans or screens.

#![cfg(any(target_os = "linux", windows))]

pub mod client_frame;
pub mod components;
pub mod controls;
#[cfg(target_os = "linux")]
mod desktop;
pub mod popover;
pub mod shell;
pub mod theme;
pub mod window_buttons;
#[cfg(target_os = "linux")]
mod window_check;

#[cfg(target_os = "linux")]
pub use desktop::blur_offered;
pub use gpui;
pub use gpui_platform;
pub use theme::{AccentColor, BackdropMode, Palette, ThemeFlavor};

/// Windows blurs behind a see-through window (acrylic) itself.
#[cfg(windows)]
pub fn blur_offered() -> bool {
    true
}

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

/// Whether there is a display to open a window on. Whether the GPU can draw it, `open_window`
/// answers. On Windows there always is one; GPUI says when the session can't show windows.
pub fn check_window() -> Result<(), NoWindow> {
    #[cfg(target_os = "linux")]
    return window_check::check();
    #[cfg(windows)]
    Ok(())
}

/// Which buttons the titlebar has, and on which side: the desktop's layout where GPUI reads one
/// (Linux, from the Settings portal), otherwise minimize, maximize and close on the right.
pub fn button_layout(cx: &gpui::App) -> window_buttons::ButtonLayout {
    cx.button_layout().map(window_buttons::ButtonLayout::from).unwrap_or_default()
}
