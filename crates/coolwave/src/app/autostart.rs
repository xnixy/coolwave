//! "Start at login": an XDG autostart entry on Linux, an entry in the user's Run key on Windows.
//! Either way Coolwave starts in the tray (`--background`).

use std::io;

#[cfg(target_os = "linux")]
fn path() -> std::path::PathBuf {
    use std::path::PathBuf;
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("autostart/io.github.xnixy.Coolwave.desktop")
}

#[cfg(target_os = "linux")]
pub fn enabled() -> bool {
    path().exists()
}

#[cfg(target_os = "linux")]
pub fn set(on: bool) -> io::Result<()> {
    let p = path();
    if !on {
        return match std::fs::remove_file(&p) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            r => r,
        };
    }
    let exe = std::env::current_exe()?;
    std::fs::create_dir_all(p.parent().expect("has parent"))?;
    std::fs::write(
        &p,
        format!(
            "[Desktop Entry]\nType=Application\nName=Coolwave\nComment=Lighting and cooling control\nExec=\"{}\" --background\nIcon=io.github.xnixy.Coolwave\nX-GNOME-Autostart-enabled=true\n",
            exe.display()
        ),
    )
}

#[cfg(windows)]
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
#[cfg(windows)]
const RUN_VALUE: &str = "Coolwave";

#[cfg(windows)]
pub fn enabled() -> bool {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(RUN_KEY, KEY_READ)
        .and_then(|run| run.get_value::<String, _>(RUN_VALUE))
        .is_ok()
}

#[cfg(windows)]
pub fn set(on: bool) -> io::Result<()> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
    let (run, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey_with_flags(RUN_KEY, KEY_SET_VALUE)?;
    if on {
        let exe = std::env::current_exe()?;
        run.set_value(RUN_VALUE, &format!("\"{}\" --background", exe.display()))
    } else {
        match run.delete_value(RUN_VALUE) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}
