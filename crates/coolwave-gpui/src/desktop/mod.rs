//! What the Linux desktop says about how the window should look: whether the compositor blurs what
//! is behind a window. (The titlebar's button layout GPUI reads itself, from the Settings portal.)

mod compositor;

/// The Wayland blur protocols GPUI asks for blur through: the standard `ext-background-effect-v1`
/// (Mutter 51 and later, KWin) and KDE's own.
const BLUR_PROTOCOLS: [&str; 2] = ["ext_background_effect_manager_v1", "org_kde_kwin_blur_manager"];

/// Whether the desktop says it blurs behind a see-through window: on Wayland, when the compositor
/// offers KDE's blur protocol or the standard one, or when Hyprland or SwayFX are set
/// to blur every window (`compositor.rs`). On X11 GPUI asks for no blur, so only those two count.
/// A desktop can blur without saying so; the window is drawn as chosen either way.
pub fn blur_offered() -> bool {
    let protocol = gpui::guess_compositor() == "Wayland"
        && wayland_globals().is_some_and(|names| {
            names.iter().any(|n| BLUR_PROTOCOLS.contains(&n.as_str()))
        });
    protocol || compositor::compositor_blurs()
}

/// The interface names the Wayland compositor offers, or `None` when it can't be reached.
pub(crate) fn wayland_globals() -> Option<Vec<String>> {
    use wayland_client::globals::{GlobalListContents, registry_queue_init};
    use wayland_client::protocol::wl_registry::{self, WlRegistry};
    use wayland_client::{Connection, Dispatch, QueueHandle};

    struct Listen;
    impl Dispatch<WlRegistry, GlobalListContents> for Listen {
        fn event(
            _: &mut Self,
            _: &WlRegistry,
            _: wl_registry::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    let conn = Connection::connect_to_env().ok()?;
    let (globals, _queue) = registry_queue_init::<Listen>(&conn).ok()?;
    Some(globals.contents().clone_list().into_iter().map(|g| g.interface).collect())
}
