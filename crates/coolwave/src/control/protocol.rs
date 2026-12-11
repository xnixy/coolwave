//! The words of the control socket. One command per line, one line back.
//!
//! ```text
//! state still|stir|swell|spill|off
//! pump text <line>
//! pump image <absolute path>
//! pump clear
//! status
//! show
//! quit
//! ```

use coolwave_core::attention::Attention;
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

/// A command line longer than this is refused, so a stray client cannot make the app buffer much.
pub const MAX_LINE: usize = 4096;

/// How long a client waits for the answer to a quick command.
const QUICK_REPLY: Duration = Duration::from_millis(500);
/// Making a picture for the pump screen can take a moment.
const PUMP_REPLY: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// `None` hands the lights back to the saved lighting.
    State(Option<Attention>),
    PumpText(String),
    PumpImage(PathBuf),
    PumpClear,
    Status,
    /// Open the window, or bring it to the front. A second `coolwave` sends it.
    Show,
    /// End the app, handing the lights and screens back. The installer sends it before replacing it.
    Quit,
}

impl Command {
    /// How long a client should wait for the answer.
    pub fn reply_budget(&self) -> Duration {
        match self {
            Command::PumpText(_) | Command::PumpImage(_) => PUMP_REPLY,
            _ => QUICK_REPLY,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParseError {
    Empty,
    TooLong,
    Unknown(String),
    Usage(&'static str),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::Empty => write!(f, "no command"),
            ParseError::TooLong => write!(f, "command is longer than {MAX_LINE} bytes"),
            ParseError::Unknown(word) => write!(f, "unknown command: {word}"),
            ParseError::Usage(usage) => write!(f, "usage: {usage}"),
        }
    }
}

const STATE_USAGE: &str = "state still|stir|swell|spill|off";
const PUMP_USAGE: &str = "pump text <line> | pump image <absolute path> | pump clear";

/// Reads one command line. A trailing newline is ignored; the text of `pump text` and the
/// path of `pump image` are taken as they are, spaces and all.
pub fn parse(line: &str) -> Result<Command, ParseError> {
    if line.len() > MAX_LINE {
        return Err(ParseError::TooLong);
    }
    let line = line.trim_end_matches(['\n', '\r']).trim_start();
    let (verb, rest) = split_word(line);
    match verb {
        "" => Err(ParseError::Empty),
        "status" if rest.trim().is_empty() => Ok(Command::Status),
        "status" => Err(ParseError::Usage("status")),
        "show" if rest.trim().is_empty() => Ok(Command::Show),
        "show" => Err(ParseError::Usage("show")),
        "quit" if rest.trim().is_empty() => Ok(Command::Quit),
        "quit" => Err(ParseError::Usage("quit")),
        "state" => parse_state(rest.trim()),
        "pump" => parse_pump(rest),
        other => Err(ParseError::Unknown(other.to_string())),
    }
}

fn parse_state(name: &str) -> Result<Command, ParseError> {
    if name == "off" {
        return Ok(Command::State(None));
    }
    Attention::from_name(name).map(|a| Command::State(Some(a))).ok_or(ParseError::Usage(STATE_USAGE))
}

fn parse_pump(rest: &str) -> Result<Command, ParseError> {
    let (what, argument) = split_word(rest);
    match what {
        "clear" if argument.trim().is_empty() => Ok(Command::PumpClear),
        "text" if !argument.trim().is_empty() => Ok(Command::PumpText(argument.to_string())),
        "image" if argument.starts_with('/') => Ok(Command::PumpImage(PathBuf::from(argument))),
        "image" if !argument.is_empty() => Err(ParseError::Usage("pump image needs an absolute path")),
        _ => Err(ParseError::Usage(PUMP_USAGE)),
    }
}

/// The first word and what follows it, without the single space between them.
fn split_word(text: &str) -> (&str, &str) {
    match text.split_once(' ') {
        Some((word, rest)) => (word, rest),
        None => (text, ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_parse_by_name() {
        assert_eq!(parse("state swell"), Ok(Command::State(Some(Attention::Swell))));
        assert_eq!(parse("state still\n"), Ok(Command::State(Some(Attention::Still))));
        assert_eq!(parse("state off\r\n"), Ok(Command::State(None)));
    }

    #[test]
    fn bad_states_say_what_is_allowed() {
        assert_eq!(parse("state"), Err(ParseError::Usage(STATE_USAGE)));
        assert_eq!(parse("state loud"), Err(ParseError::Usage(STATE_USAGE)));
        assert_eq!(parse("state Swell"), Err(ParseError::Usage(STATE_USAGE)));
    }

    #[test]
    fn pump_text_keeps_the_rest_of_the_line() {
        assert_eq!(parse("pump text coolwave · pump IPC"), Ok(Command::PumpText("coolwave · pump IPC".into())));
        assert_eq!(parse("pump text  two  spaces "), Ok(Command::PumpText(" two  spaces ".into())));
        assert_eq!(parse("pump text a\n"), Ok(Command::PumpText("a".into())));
    }

    #[test]
    fn pump_text_needs_text() {
        assert!(parse("pump text").is_err());
        assert!(parse("pump text   ").is_err());
    }

    #[test]
    fn pump_image_needs_an_absolute_path() {
        assert_eq!(parse("pump image /home/me/a b.png"), Ok(Command::PumpImage("/home/me/a b.png".into())));
        assert!(matches!(parse("pump image pic.png"), Err(ParseError::Usage(_))));
        assert!(matches!(parse("pump image"), Err(ParseError::Usage(_))));
    }

    #[test]
    fn pump_clear_and_status() {
        assert_eq!(parse("pump clear"), Ok(Command::PumpClear));
        assert_eq!(parse("status"), Ok(Command::Status));
        assert!(parse("pump clear now").is_err());
        assert!(parse("status now").is_err());
        assert!(parse("pump").is_err());
        assert!(parse("pump dance").is_err());
    }

    #[test]
    fn empty_unknown_and_long_lines_are_refused() {
        assert_eq!(parse(""), Err(ParseError::Empty));
        assert_eq!(parse("\n"), Err(ParseError::Empty));
        assert_eq!(parse("reboot"), Err(ParseError::Unknown("reboot".into())));
        let long = format!("pump text {}", "x".repeat(MAX_LINE));
        assert_eq!(parse(&long), Err(ParseError::TooLong));
    }

    #[test]
    fn pump_commands_get_longer_to_answer() {
        assert!(Command::PumpText("a".into()).reply_budget() > Command::Status.reply_budget());
        assert_eq!(Command::PumpClear.reply_budget(), Command::State(None).reply_budget());
    }
}
