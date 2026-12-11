//! `coolwave ctl ...`: sends one command to the running app and prints the answer.

use super::protocol::{self, Command};
use super::socket_path;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::ExitCode;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

/// A running app answers a connect at once. Waiting longer means nothing is there to talk to.
const CONNECT_TIMEOUT: Duration = Duration::from_millis(300);

const EXIT_FAILED: u8 = 1;
const EXIT_USAGE: u8 = 2;

pub fn run(words: Vec<String>) -> ExitCode {
    let line = words.iter().map(|w| w.replace(['\n', '\r'], " ")).collect::<Vec<_>>().join(" ");
    let command = match protocol::parse(&line) {
        Ok(command) => command,
        Err(error) => {
            eprintln!("coolwave ctl: {error}");
            return ExitCode::from(EXIT_USAGE);
        }
    };
    let path = match socket_path() {
        Ok(path) => path,
        Err(error) => {
            eprintln!("coolwave ctl: {error}");
            return ExitCode::from(EXIT_FAILED);
        }
    };
    match send(&path, &line, &command) {
        Ok(reply) if reply == "ok" || reply.starts_with('{') => {
            println!("{reply}");
            ExitCode::SUCCESS
        }
        Ok(reply) => {
            eprintln!("coolwave ctl: {}", reply.strip_prefix("error: ").unwrap_or(&reply));
            ExitCode::from(EXIT_FAILED)
        }
        Err(error) => {
            eprintln!("coolwave ctl: {error}");
            ExitCode::from(EXIT_FAILED)
        }
    }
}

/// Asks the running app to show its window. `Err` when none answers.
pub fn ask_show() -> Result<String, String> {
    let path = socket_path().map_err(|e| e.to_string())?;
    send(&path, "show", &Command::Show)
}

fn send(path: &Path, line: &str, command: &Command) -> Result<String, String> {
    let mut stream = connect(path).map_err(|e| format!("coolwave is not running ({e})"))?;
    let budget = command.reply_budget();
    let _ = stream.set_write_timeout(Some(budget));
    let _ = stream.set_read_timeout(Some(budget));
    stream.write_all(format!("{line}\n").as_bytes()).map_err(|e| format!("could not send: {e}"))?;
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply).map_err(|e| format!("no answer: {e}"))?;
    let reply = reply.trim_end().to_string();
    if reply.is_empty() {
        return Err("no answer".into());
    }
    Ok(reply)
}

/// Connecting to a socket nobody listens on fails at once. A full queue of a stuck app would
/// make `connect` wait, so it runs on its own thread and the wait is cut off.
fn connect(path: &Path) -> Result<UnixStream, String> {
    let (tx, rx) = mpsc::channel();
    let path = path.to_path_buf();
    thread::spawn(move || {
        let _ = tx.send(UnixStream::connect(path));
    });
    match rx.recv_timeout(CONNECT_TIMEOUT) {
        Ok(Ok(stream)) => Ok(stream),
        Ok(Err(error)) => Err(error.to_string()),
        Err(_) => Err("connect timed out".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use std::time::Instant;

    fn temp_socket(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("coolwave-client-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("control.sock")
    }

    #[test]
    fn nothing_listening_fails_fast() {
        let path = temp_socket("none");
        let began = Instant::now();
        let error = send(&path, "status", &Command::Status).unwrap_err();
        assert!(error.contains("not running"), "{error}");
        assert!(began.elapsed() < Duration::from_millis(300));
    }

    #[test]
    fn a_server_that_never_answers_does_not_hang_the_client() {
        let path = temp_socket("mute");
        let listener = UnixListener::bind(&path).unwrap();
        let began = Instant::now();
        let error = send(&path, "status", &Command::Status).unwrap_err();
        assert!(error.contains("no answer"), "{error}");
        assert!(began.elapsed() < Duration::from_secs(2));
        drop(listener);
    }

    #[test]
    fn the_answer_comes_back() {
        let path = temp_socket("echo");
        let listener = UnixListener::bind(&path).unwrap();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            (&stream).write_all(b"ok\n").unwrap();
            line
        });
        assert_eq!(send(&path, "state swell", &Command::State(None)).unwrap(), "ok");
        assert_eq!(server.join().unwrap(), "state swell\n");
    }
}
