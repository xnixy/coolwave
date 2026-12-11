//! The listening side. It runs on its own threads and never touches the window: a lighting
//! command is a short write into the engine's shared state, and a pump command is handed
//! to the screen worker, so neither can hold up the interface or a lighting frame.

use super::protocol::{self, Command, MAX_LINE};
use super::socket_path;
use coolwave_core::engine::{Control, DeviceStatus};
use serde_json::json;
use std::fs::{self, DirBuilder, Permissions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// More clients than this at once are told to come back, so a flood cannot pile up threads.
const MAX_CLIENTS: usize = 8;
/// A client that says nothing for this long is dropped.
const IDLE_TIMEOUT: Duration = Duration::from_secs(2);
const WRITE_TIMEOUT: Duration = Duration::from_secs(1);

/// What `show` does: set by the app once its window can open.
static SHOW: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();

/// Has `show` run `f`.
pub fn on_show(f: impl Fn() + Send + Sync + 'static) {
    let _ = SHOW.set(Box::new(f));
}

/// What `quit` does: set by the app.
static QUIT: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();

/// Has `quit` run `f`.
pub fn on_quit(f: impl Fn() + Send + Sync + 'static) {
    let _ = QUIT.set(Box::new(f));
}

/// Owns the socket file; dropping it removes the file.
pub struct Server {
    path: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub fn start(control: Control) -> io::Result<Server> {
    start_at(socket_path()?, control)
}

pub fn start_at(path: PathBuf, control: Control) -> io::Result<Server> {
    let listener = bind(&path)?;
    thread::Builder::new().name("cw-control".into()).spawn(move || accept_loop(listener, control))?;
    Ok(Server { path })
}

fn bind(path: &Path) -> io::Result<UnixListener> {
    if let Some(dir) = path.parent() {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    if path.exists() {
        if UnixStream::connect(path).is_ok() {
            return Err(io::Error::new(io::ErrorKind::AddrInUse, "another coolwave is already listening"));
        }
        // Left behind by a run that did not clean up.
        fs::remove_file(path)?;
    }
    let listener = UnixListener::bind(path)?;
    fs::set_permissions(path, Permissions::from_mode(0o600))?;
    Ok(listener)
}

fn accept_loop(listener: UnixListener, control: Control) {
    let clients = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        if clients.fetch_add(1, Ordering::SeqCst) >= MAX_CLIENTS {
            clients.fetch_sub(1, Ordering::SeqCst);
            let _ = reply(&stream, "error: busy");
            continue;
        }
        let (control, clients) = (control.clone(), clients.clone());
        let spawned = thread::Builder::new().name("cw-control-client".into()).spawn({
            let clients = clients.clone();
            move || {
                serve(stream, &control);
                clients.fetch_sub(1, Ordering::SeqCst);
            }
        });
        if spawned.is_err() {
            clients.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

fn reply(mut stream: &UnixStream, text: &str) -> io::Result<()> {
    stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
    stream.write_all(text.as_bytes())?;
    stream.write_all(b"\n")
}

/// Answers every line the client sends, until it hangs up or goes quiet.
fn serve(stream: UnixStream, control: &Control) {
    let _ = stream.set_read_timeout(Some(IDLE_TIMEOUT));
    let Ok(read_side) = stream.try_clone() else { return };
    let mut lines = BufReader::new(read_side);
    loop {
        let mut raw = Vec::new();
        let read = lines.by_ref().take(MAX_LINE as u64 + 1).read_until(b'\n', &mut raw);
        if !matches!(read, Ok(n) if n > 0) {
            return;
        }
        let answer = match String::from_utf8(raw) {
            Ok(line) => answer_line(&line, control),
            Err(_) => "error: command is not text".to_string(),
        };
        if reply(&stream, &answer).is_err() {
            return;
        }
    }
}

/// The answer to one line: `ok`, a JSON line, or `error: ...`.
pub fn answer_line(line: &str, control: &Control) -> String {
    match protocol::parse(line) {
        Ok(command) => execute(&command, control),
        Err(error) => format!("error: {error}"),
    }
}

fn execute(command: &Command, control: &Control) -> String {
    let outcome = match command {
        Command::State(attention) => {
            control.set_attention(*attention);
            Ok(())
        }
        Command::PumpText(line) => coolwave_pump::cover::show_text(line),
        Command::PumpImage(path) => coolwave_pump::cover::show_image(path),
        Command::PumpClear => coolwave_pump::cover::clear(),
        Command::Status => return status_line(control),
        Command::Show => match SHOW.get() {
            Some(show) => {
                show();
                Ok(())
            }
            None => return "error: the window can't open".into(),
        },
        Command::Quit => match QUIT.get() {
            Some(quit) => {
                quit();
                Ok(())
            }
            None => return "error: this app can't be quit from here".into(),
        },
    };
    match outcome {
        Ok(()) => "ok".into(),
        Err(error) => format!("error: {error:#}").replace('\n', " "),
    }
}

fn connected(device: &DeviceStatus) -> bool {
    device.state.starts_with("Connected")
}

fn status_line(control: &Control) -> String {
    let status = control.status();
    let device = |d: &DeviceStatus| json!({ "connected": connected(d), "state": d.state });
    json!({
        "state": control.attention().map_or("off", |a| a.name()),
        "connected": connected(&status.eurux) || connected(&status.aura) || connected(&status.gpu) || connected(&status.gjallar),
        "devices": {
            "eurux": device(&status.eurux),
            "aura": device(&status.aura),
            "gpu": device(&status.gpu),
            "gjallar": device(&status.gjallar),
        },
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use coolwave_core::attention::Attention;
    use coolwave_core::engine::{Config, Engine};
    use std::io::BufRead;

    /// An engine that drives no hardware.
    fn quiet_engine() -> Engine {
        Engine::start(Vec::new(), Config { eurux_enabled: false, aura_enabled: false, gpu_enabled: false, gjallar_enabled: false, ..Config::default() })
    }

    fn temp_socket(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("coolwave-ctl-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir.join("control.sock")
    }

    fn ask(path: &Path, line: &str) -> String {
        let mut stream = UnixStream::connect(path).expect("connect");
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        stream.write_all(format!("{line}\n").as_bytes()).unwrap();
        let mut answer = String::new();
        BufReader::new(stream).read_line(&mut answer).unwrap();
        answer.trim_end().to_string()
    }

    #[test]
    fn states_reach_the_engine_and_status_reports_them() {
        let engine = quiet_engine();
        let path = temp_socket("states");
        let _server = start_at(path.clone(), engine.control()).unwrap();

        assert_eq!(ask(&path, "state swell"), "ok");
        assert_eq!(engine.control().attention(), Some(Attention::Swell));
        let status: serde_json::Value = serde_json::from_str(&ask(&path, "status")).unwrap();
        assert_eq!(status["state"], "swell");
        assert_eq!(status["connected"], false);

        assert_eq!(ask(&path, "state off"), "ok");
        assert_eq!(engine.control().attention(), None);
        assert_eq!(serde_json::from_str::<serde_json::Value>(&ask(&path, "status")).unwrap()["state"], "off");
    }

    #[test]
    fn bad_lines_get_an_error_and_the_connection_keeps_working() {
        let engine = quiet_engine();
        let path = temp_socket("errors");
        let _server = start_at(path.clone(), engine.control()).unwrap();

        let mut stream = UnixStream::connect(&path).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        stream.write_all(b"dance\nstate stir\nstate loud\n").unwrap();
        let mut lines = BufReader::new(stream).lines();
        assert_eq!(lines.next().unwrap().unwrap(), "error: unknown command: dance");
        assert_eq!(lines.next().unwrap().unwrap(), "ok");
        assert!(lines.next().unwrap().unwrap().starts_with("error: usage: state"));
        assert_eq!(engine.control().attention(), Some(Attention::Stir));
    }

    #[test]
    fn pump_commands_fail_cleanly_without_a_pump_worker() {
        let engine = quiet_engine();
        let path = temp_socket("pump");
        let _server = start_at(path.clone(), engine.control()).unwrap();
        assert_eq!(ask(&path, "pump clear"), "error: the pump screen is not running");
        assert!(ask(&path, "pump image /nonexistent/x.png").starts_with("error: "));
    }

    #[test]
    fn an_oversized_line_is_refused() {
        let engine = quiet_engine();
        let path = temp_socket("long");
        let _server = start_at(path.clone(), engine.control()).unwrap();
        let line = format!("pump text {}", "x".repeat(MAX_LINE * 2));
        assert!(ask(&path, &line).starts_with("error: "));
    }

    #[test]
    fn a_left_over_socket_file_is_replaced_and_a_live_one_is_not() {
        let engine = quiet_engine();
        let path = temp_socket("stale");
        let first = start_at(path.clone(), engine.control()).unwrap();
        let second = start_at(path.clone(), engine.control());
        assert_eq!(second.err().map(|e| e.kind()), Some(io::ErrorKind::AddrInUse));
        // A crash leaves the file but nobody listening.
        std::mem::forget(first);
        let dead = temp_socket("dead");
        fs::create_dir_all(dead.parent().unwrap()).unwrap();
        drop(UnixListener::bind(&dead).unwrap());
        let revived = start_at(dead.clone(), engine.control());
        assert!(revived.is_ok());
        assert_eq!(ask(&dead, "state still"), "ok");
    }

    #[test]
    fn the_socket_is_private_to_the_user() {
        let engine = quiet_engine();
        let path = temp_socket("mode");
        let _server = start_at(path.clone(), engine.control()).unwrap();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
    }

    #[test]
    fn dropping_the_server_removes_the_socket_file() {
        let engine = quiet_engine();
        let path = temp_socket("drop");
        let server = start_at(path.clone(), engine.control()).unwrap();
        assert!(path.exists());
        drop(server);
        assert!(!path.exists());
    }
}
