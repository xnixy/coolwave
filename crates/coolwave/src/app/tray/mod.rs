//! The tray icon and its menu: open the window, lighting on or off, the effect, quit. On Linux a
//! StatusNotifierItem (on GNOME shown by the AppIndicator extension), on Windows a notification
//! area icon. Either way it runs on a thread of its own, and `on_command` takes its asks from there.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use self::linux as platform;
#[cfg(windows)]
use self::windows as platform;

use coolwave_core::effects::Effect;
use std::sync::Arc;

/// What the tray's menu asks for.
#[derive(Clone, Copy, Debug)]
pub enum Command {
    Show,
    SetEffect(Effect),
    SetLighting(bool),
    Quit,
}

pub type OnCommand = Arc<dyn Fn(Command) + Send + Sync>;

/// The effects the menu offers: every one but Off, which is "Lighting on" unticked.
fn effects() -> impl Iterator<Item = Effect> {
    Effect::ALL.into_iter().filter(|effect| *effect != Effect::Off)
}

/// The tray icon while it is up.
pub struct Tray(platform::Handle);

impl Tray {
    /// Puts the icon up, or says why it can't be (no tray host).
    pub fn spawn(effect: Effect, lighting_on: bool, on_command: OnCommand) -> Option<Self> {
        match platform::spawn(effect, lighting_on, on_command) {
            Ok(handle) => Some(Self(handle)),
            Err(error) => {
                eprintln!("coolwave: tray unavailable: {error}");
                None
            }
        }
    }

    /// The menu and tooltip follow what the window or the control socket changed. `effect` is the
    /// one chosen, also while the lights are off.
    pub fn update(&self, effect: Effect, lighting_on: bool) {
        platform::update(&self.0, effect, lighting_on);
    }

    /// Takes the icon down.
    pub fn shutdown(self) {
        platform::shutdown(self.0);
    }
}
