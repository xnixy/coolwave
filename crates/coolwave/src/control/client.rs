//! `coolwave ctl ...`: sends one command to the running app and prints the answer.

use super::protocol::{self, Command};
use super::socket_path;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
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
    match send(&line, &command) {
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

fn send(line: &str, command: &Command) -> Result<String, String> {
    let path = socket_path().map_err(|e| e.to_string())?;
    let mut stream = connect(&path).map_err(|e| format!("coolwave is not running ({e})"))?;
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
fn connect(path: &std::path::Path) -> Result<UnixStream, String> {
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
