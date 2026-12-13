// A windowed program on Windows: no console opens behind it.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
#[cfg(target_os = "linux")]
mod control;

fn main() -> std::process::ExitCode {
    // `coolwave ctl ...` talks to the running app and never starts a window.
    #[cfg(target_os = "linux")]
    {
        let mut args = std::env::args().skip(1);
        if args.next().as_deref() == Some("ctl") {
            return control::client::run(args.collect());
        }
    }
    // `--background` (or `-b`) starts in the tray, as the autostart entry does.
    app::run()
}
