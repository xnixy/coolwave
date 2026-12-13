//! The app, on Linux and Windows alike. The window is drawn with GPUI (`coolwave-gpui`), in the look
//! of Guesthouse's.
//!
//! The app runs whether or not its window is open: the lighting engine, the screens' controllers
//! and the settings live in [`core::Core`], ticked by a thread of its own, with the tray (and on
//! Linux the control socket) beside it. The main thread runs GPUI for the app's life: windowed while
//! the window is open, headless otherwise, so the app in the tray holds no display connection and
//! no GPU context.

mod autostart;
mod cooling;
mod core;
#[cfg(target_os = "linux")]
mod desktop;
#[cfg(windows)]
mod instance;
mod lighting;
mod settings_page;
mod tray;
mod window;

use coolwave_core::effects::Effect;
use coolwave_core::engine::Engine;
use coolwave_core::settings::Settings;
use core::{Core, Shared, lock};
use futures::StreamExt;
use futures::channel::mpsc::{self, UnboundedSender};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use tray::Tray;

pub const APP_ID: &str = "io.github.xnixy.Coolwave";

/// What the main thread is asked to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Open the window, or bring it to the front.
    Show,
    /// End the app.
    Quit,
}

pub fn run() -> ExitCode {
    let background = std::env::args().skip(1).any(|a| a == "--background" || a == "-b");
    let (asks_tx, mut asks) = mpsc::unbounded::<Ask>();

    // One app at a time: a second start shows the first one's window and ends.
    #[cfg(target_os = "linux")]
    if crate::control::socket_path().is_ok_and(|path| std::os::unix::net::UnixStream::connect(path).is_ok()) {
        return match crate::control::client::ask_show() {
            Ok(_) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("coolwave: already running, but it didn't answer: {error}");
                ExitCode::FAILURE
            }
        };
    }
    #[cfg(windows)]
    {
        let show = asks_tx.clone();
        if !instance::claim(move || {
            let _ = show.unbounded_send(Ask::Show);
        }) {
            return ExitCode::SUCCESS;
        }
    }

    #[cfg(target_os = "linux")]
    if let Err(e) = desktop::install() {
        eprintln!("coolwave: could not install icon/launcher: {e}");
    }
    let window_ok = match coolwave_gpui::check_window() {
        Ok(()) => true,
        Err(why) => {
            eprintln!("coolwave: the window can't open here: {why}");
            false
        }
    };

    let settings = Settings::load();
    let engine = Engine::start(settings.fan_layout.clone(), settings.lighting.clone());
    let screens = coolwave_pump::model::Model::ALL
        .into_iter()
        .filter(|model| model.wanted())
        .map(coolwave_pump::PumpCore::new)
        .collect();
    let run_in_background = settings.run_in_background;
    let shared: Shared = Arc::new(Mutex::new(Core::new(engine, settings, screens)));

    #[cfg(target_os = "linux")]
    let _control = start_control(&shared, &asks_tx, window_ok);

    let tray = start_tray(&shared, asks_tx.clone());
    {
        let tray = tray.clone();
        core::run_ticks(shared.clone(), move |shared| sync_tray(&tray, shared));
    }

    if !background && window_ok {
        let _ = asks_tx.unbounded_send(Ask::Show);
    }
    if !background && !window_ok && !run_in_background {
        return ExitCode::FAILURE;
    }

    if window_ok {
        window::run(shared.clone(), asks);
    } else {
        // No window to show: wait in the tray until asked to end.
        futures::executor::block_on(async { while asks.next().await.is_some_and(|ask| ask != Ask::Quit) {} });
    }

    let mut core = lock(&shared);
    core.quitting = true;
    core.save();
    drop(core);
    if let Some(tray) = tray.lock().ok().and_then(|mut t| t.take()) {
        tray.shutdown();
    }
    ExitCode::SUCCESS
}

/// The control socket (`coolwave ctl`): shows the window and quits on its asks.
#[cfg(target_os = "linux")]
fn start_control(shared: &Shared, asks: &UnboundedSender<Ask>, window_ok: bool) -> Option<crate::control::server::Server> {
    use crate::control;
    let server = {
        let core = lock(shared);
        match control::server::start(core.engine.control()) {
            Ok(server) => Some(server),
            Err(e) => {
                eprintln!("coolwave: control socket is off: {e}");
                None
            }
        }
    };
    if window_ok {
        let show = asks.clone();
        control::server::on_show(move || {
            let _ = show.unbounded_send(Ask::Show);
        });
    }
    let quit = asks.clone();
    let quit_shared = shared.clone();
    control::server::on_quit(move || {
        lock(&quit_shared).quitting = true;
        let _ = quit.unbounded_send(Ask::Quit);
    });
    server
}

type TrayHandle = Arc<Mutex<Option<Tray>>>;

fn start_tray(shared: &Shared, asks: UnboundedSender<Ask>) -> TrayHandle {
    let effect = lock(shared).engine.config().params.effect;
    let chosen = lock(shared).effect_before_off;
    let on_shared = shared.clone();
    let on_command = Arc::new(move |command: tray::Command| {
        let send = |ask: Ask| {
            let _ = asks.unbounded_send(ask);
        };
        match command {
            tray::Command::Show => send(Ask::Show),
            tray::Command::SetEffect(effect) => lock(&on_shared).set_effect(effect),
            tray::Command::SetLighting(on) => lock(&on_shared).set_lighting(on),
            tray::Command::Quit => {
                lock(&on_shared).quitting = true;
                send(Ask::Quit);
            }
        }
    });
    let shown = if effect == Effect::Off { chosen } else { effect };
    Arc::new(Mutex::new(Tray::spawn(shown, effect != Effect::Off, on_command)))
}

/// The tray's menu follows what the window and the socket changed.
fn sync_tray(tray: &TrayHandle, shared: &Shared) {
    let effect = lock(shared).engine.config().params.effect;
    if let Some(tray) = tray.lock().ok().as_ref().and_then(|t| t.as_ref()) {
        tray.update(effect, effect != Effect::Off);
    }
}

/// Says something went wrong: on stderr, and on Windows, where there is no console to read it in,
/// in a message box.
pub fn report(text: &str) {
    eprintln!("coolwave: {text}");
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain(Some(0)).collect() };
        let (text, caption) = (wide(text), wide("Coolwave"));
        // SAFETY: both strings are valid, 0-terminated wide strings that outlive the call.
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), caption.as_ptr(), MB_OK | MB_ICONERROR) };
    }
}
