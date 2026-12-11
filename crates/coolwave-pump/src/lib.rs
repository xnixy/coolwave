//! Screen support for Coolwave: drives the 720x720 LCD on the ROG Strix LC IV pump
//! (USB 0b05:1de7) and the 1920x462 ROG VisionCore case screen (USB 0b05:1daa), which
//! run the same firmware. Merged from strix-lc-screen 0.4.0; its own tray,
//! single-instance lock and autostart are replaced by Coolwave's.

// The widget editor's rules, without a window.
mod edit;
/// Lines and pictures that cover the pump screen, for other programs.
pub mod cover;
mod engine;
mod worker;
mod firmware;
mod frame;
mod gpu;
mod hid;
use coolwave_core::hwinfo;
mod layout;
mod lock;
mod media;
/// Which screen: the pump's or the case's.
pub mod model;
mod msg;
mod panel;
/// The lighting effect as an animation for a screen.
mod scene;
mod sensors;
mod session;
mod settings;
mod stats;
mod tray;
#[cfg(target_os = "linux")]
mod view;
#[cfg(windows)]
mod winui;

#[cfg(target_os = "linux")]
pub use view::{actions, page, Health, PumpCore, PumpTab, PumpUi, With};
#[cfg(windows)]
pub use winui::{PumpCore, PumpHandle, PumpInput, PumpPage};
