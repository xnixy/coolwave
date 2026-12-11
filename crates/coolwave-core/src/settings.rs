//! Persistent settings in `config.toml` under the user's config folder.

use crate::engine::{default_layout, Config, FanPort};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub lighting: Config,
    /// EURUX fan layout (port, name, fan count).
    pub fan_layout: Vec<FanPort>,
    /// Keep effects running after the window is closed.
    pub run_in_background: bool,
    /// How the Linux window looks.
    pub appearance: Appearance,
}

/// How the Linux window looks, by the names its theme gives them. Empty is the default of each.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    /// "system", "dark" or "light".
    pub theme: String,
    /// "blue", "mauve" or "lavender".
    pub accent: String,
    /// "frosted-glass", "subtle" or "solid".
    pub backdrop: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self { lighting: Config::default(), fan_layout: default_layout(), run_in_background: true, appearance: Appearance::default() }
    }
}

/// `$XDG_CONFIG_HOME/coolwave` on Linux, `%APPDATA%\\coolwave` on Windows.
pub fn config_dir() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    };
    base.unwrap_or_else(|| PathBuf::from(".")).join("coolwave")
}

pub fn path() -> PathBuf {
    config_dir().join("config.toml")
}

impl Settings {
    /// Load settings; missing or unreadable files fall back to defaults.
    pub fn load() -> Self {
        std::fs::read_to_string(path()).ok().and_then(|s| toml::from_str(&s).ok()).unwrap_or_default()
    }

    /// Write atomically (temp file + rename).
    ///
    /// The apps never change `fan_layout`; it is only edited by hand and read at startup.
    /// So the layout already in the file is kept, and a hand edit made while the app runs
    /// isn't overwritten by the copy it loaded at startup. Without a readable layout on
    /// disk, our own is written.
    pub fn save(&self) -> io::Result<()> {
        self.save_in(&config_dir())
    }

    fn save_in(&self, dir: &Path) -> io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let file = dir.join("config.toml");
        let mut out = self.clone();
        if let Some(layout) = layout_on_disk(&file) {
            out.fan_layout = layout;
        }
        let text = toml::to_string_pretty(&out).map_err(io::Error::other)?;
        let tmp = dir.join("config.toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, file)
    }
}

/// The `fan_layout` in an existing config file, if it can be read.
fn layout_on_disk(file: &Path) -> Option<Vec<FanPort>> {
    #[derive(Deserialize)]
    struct OnDisk {
        fan_layout: Option<Vec<FanPort>>,
    }
    let text = std::fs::read_to_string(file).ok()?;
    toml::from_str::<OnDisk>(&text).ok()?.fan_layout
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut s = Settings::default();
        s.lighting.aura_zones.insert(3, crate::engine::ZoneCfg { enabled: false, leds: Some(42) });
        s.lighting.params.primary = crate::Rgb::new(1, 2, 3);
        let text = toml::to_string_pretty(&s).unwrap();
        let back: Settings = toml::from_str(&text).unwrap();
        assert_eq!(back.lighting.aura_zones.get(&3).unwrap().leds, Some(42));
        assert_eq!(back.lighting.params.primary, crate::Rgb::new(1, 2, 3));
        assert!(text.contains("#010203"));
    }

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("coolwave-settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn ports(layout: &[FanPort]) -> Vec<(usize, String, usize)> {
        layout.iter().map(|p| (p.port, p.name.clone(), p.fans)).collect()
    }

    fn read(dir: &Path) -> Settings {
        toml::from_str(&std::fs::read_to_string(dir.join("config.toml")).unwrap()).unwrap()
    }

    #[test]
    fn save_keeps_hand_edited_layout() {
        let dir = scratch_dir("keep");
        let running = Settings::default();
        running.save_in(&dir).unwrap();

        // Hand edit while the app is running.
        let mut edited = read(&dir);
        edited.fan_layout = vec![
            FanPort { port: 1, name: "Side".into(), fans: 2 },
            FanPort { port: 2, name: "Bottom".into(), fans: 3 },
        ];
        std::fs::write(dir.join("config.toml"), toml::to_string_pretty(&edited).unwrap()).unwrap();

        // The app changes a colour and saves its stale copy.
        let mut changed = running.clone();
        changed.lighting.params.primary = crate::Rgb::new(9, 8, 7);
        changed.save_in(&dir).unwrap();

        let saved = read(&dir);
        assert_eq!(ports(&saved.fan_layout), ports(&edited.fan_layout));
        assert_eq!(saved.lighting.params.primary, crate::Rgb::new(9, 8, 7));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_writes_own_layout_without_a_readable_file() {
        let mut s = Settings::default();
        s.fan_layout = vec![FanPort { port: 4, name: "Only".into(), fans: 1 }];

        let missing = scratch_dir("missing");
        s.save_in(&missing).unwrap();
        assert_eq!(ports(&read(&missing).fan_layout), ports(&s.fan_layout));

        let broken = scratch_dir("broken");
        std::fs::create_dir_all(&broken).unwrap();
        std::fs::write(broken.join("config.toml"), "not = [valid toml").unwrap();
        s.save_in(&broken).unwrap();
        assert_eq!(ports(&read(&broken).fan_layout), ports(&s.fan_layout));

        let _ = std::fs::remove_dir_all(&missing);
        let _ = std::fs::remove_dir_all(&broken);
    }
}
