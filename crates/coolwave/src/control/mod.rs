//! The control socket: other programs (the desktop shell) steer the lighting and the pump
//! screen of the running app through it. The `coolwave ctl` command is its client.

pub mod client;
pub mod protocol;
pub mod server;

use std::io;
use std::path::PathBuf;

/// The socket lives next to the user's other runtime files, not in a shared directory.
const SOCKET_DIR: &str = "coolwave";
const SOCKET_NAME: &str = "control.sock";

/// `$XDG_RUNTIME_DIR/coolwave/control.sock`
pub fn socket_path() -> io::Result<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "XDG_RUNTIME_DIR is not set"))?;
    Ok(runtime.join(SOCKET_DIR).join(SOCKET_NAME))
}
