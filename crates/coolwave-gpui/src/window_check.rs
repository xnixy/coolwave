//! Whether there is a display to open the window on, asked before the app connects to it. GPUI
//! answers the rest itself: a GPU it can't draw with fails `open_window` with an error.

use crate::NoWindow;

pub fn check() -> Result<(), NoWindow> {
    match gpui::guess_compositor() {
        "Wayland" => {
            if crate::desktop::wayland_globals().is_none() {
                let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
                return Err(NoWindow::NoCompositor(format!(
                    "the Wayland display \"{display}\" doesn't answer"
                )));
            }
        }
        "X11" => {}
        _ => return Err(NoWindow::NoDisplay),
    }
    Ok(())
}
