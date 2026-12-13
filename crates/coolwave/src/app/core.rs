//! What the app is while it runs, window or not: the lighting engine, the screens' controllers, the
//! settings, and what the cooling page reads. One thread ticks it (`run_ticks`); the window locks it
//! to draw and to act on a click, and so do the tray and the control socket.

use coolwave_core::effects::Effect;
use coolwave_core::engine::Engine;
use coolwave_core::hwmon::{self, PwmChannel, TempSensor};
use coolwave_core::settings::Settings;
use coolwave_pump::PumpCore;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

/// How often the screens' controllers are ticked.
const TICK: Duration = Duration::from_millis(200);
/// How often lighting changes are saved and the tray brought up to date.
const SAVE_EVERY: Duration = Duration::from_secs(2);
/// How often the readings an open window shows are read again.
const READ_EVERY: Duration = Duration::from_secs(1);
/// How long a note stays in the window's corner.
const TOAST_FOR: Duration = Duration::from_secs(6);

pub type Shared = Arc<Mutex<Core>>;

/// Locks the core, also after a thread that held it panicked.
pub fn lock(shared: &Shared) -> MutexGuard<'_, Core> {
    shared.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// The motherboard's fan headers and temperatures, as last read.
#[derive(Default)]
pub struct Cooling {
    pub chip: Option<PathBuf>,
    pub channels: Vec<PwmChannel>,
    /// The chip's own temperature inputs: (index, label, °C).
    pub chip_temps: Vec<(u32, String, f32)>,
    /// Every chip's temperatures, for the EURUX fan curves and the list.
    pub temps: Vec<TempSensor>,
    pub fanctl: bool,
}

/// CPU temperature chips on Linux, best first.
const CPU_CHIPS: [&str; 2] = ["k10temp", "coretemp"];
/// Words in a HWiNFO label (Windows) that mark the CPU temperature.
const CPU_WORDS: [&str; 2] = ["cpu", "tctl"];

impl Cooling {
    #[cfg(target_os = "linux")]
    fn read() -> Self {
        let chip = hwmon::find_fan_chip();
        let channels = chip.as_deref().map(hwmon::pwm_channels).unwrap_or_default();
        let chip_temps = chip.as_deref().map(hwmon::chip_temps).unwrap_or_default();
        Self { chip, channels, chip_temps, temps: hwmon::temperatures(), fanctl: hwmon::fanctl_installed() }
    }

    /// Windows has no fan headers to read without a kernel driver: only the temperatures (NVIDIA's
    /// driver, and HWiNFO while it runs).
    #[cfg(windows)]
    fn read() -> Self {
        Self { temps: hwmon::temperatures(), ..Self::default() }
    }

    /// The CPU's temperature: k10temp or coretemp on Linux, HWiNFO's CPU reading on Windows.
    pub fn cpu(&self) -> Option<&TempSensor> {
        CPU_CHIPS.iter().find_map(|chip| self.temps.iter().find(|t| t.chip == *chip)).or_else(|| {
            self.temps.iter().find(|t| {
                let label = t.label.to_lowercase();
                t.chip == "hwinfo" && CPU_WORDS.iter().any(|word| label.contains(word))
            })
        })
    }

    /// Whether there is anything to show: the fan chip on Linux, a temperature on Windows.
    pub fn found(&self) -> bool {
        self.chip.is_some() || (cfg!(windows) && !self.temps.is_empty())
    }
}

pub struct Core {
    pub engine: Engine,
    pub settings: Settings,
    /// The settings file as last written, so an unchanged one isn't written again.
    last_saved: String,
    /// One per screen: the pump's, and the case screen's if there is one.
    pub screens: Vec<PumpCore>,
    /// The effect lighting goes back to when it is turned on again.
    pub effect_before_off: Effect,
    pub cooling: Cooling,
    /// Changes whenever the window should draw again.
    pub revision: u64,
    pub window_open: bool,
    pub toast: Option<(String, bool, Instant)>,
    /// Asked to end (the tray's Quit, the window's menu).
    pub quitting: bool,
}

impl Core {
    pub fn new(engine: Engine, settings: Settings, screens: Vec<PumpCore>) -> Self {
        let effect_before_off = match settings.lighting.params.effect {
            Effect::Off => Effect::Aurora,
            e => e,
        };
        Self {
            engine,
            // Empty when no file exists yet, so the first save writes one.
            last_saved: if coolwave_core::settings::path().exists() { toml_of(&settings) } else { String::new() },
            settings,
            screens,
            effect_before_off,
            cooling: Cooling::default(),
            revision: 0,
            window_open: false,
            toast: None,
            quitting: false,
        }
    }

    /// Something the window shows changed.
    pub fn changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn note(&mut self, text: impl Into<String>, is_error: bool) {
        self.toast = Some((text.into(), is_error, Instant::now()));
        self.changed();
    }

    /// Writes the settings if they changed since the last write.
    pub fn save(&mut self) {
        self.settings.lighting = self.engine.config();
        let text = toml_of(&self.settings);
        if text == self.last_saved {
            return;
        }
        match self.settings.save() {
            Ok(()) => self.last_saved = text,
            Err(e) => eprintln!("coolwave: failed to save settings: {e}"),
        }
    }

    pub fn lighting_on(&self) -> bool {
        self.engine.config().params.effect != Effect::Off
    }

    /// Turns lighting off, or back on with the effect it had.
    pub fn set_lighting(&mut self, on: bool) {
        let current = self.engine.config().params.effect;
        if !on && current != Effect::Off {
            self.effect_before_off = current;
        }
        let restore = self.effect_before_off;
        self.engine.update(|c| c.params.effect = if on { restore } else { Effect::Off });
        self.changed();
    }

    pub fn set_effect(&mut self, effect: Effect) {
        if effect != Effect::Off {
            self.effect_before_off = effect;
        }
        self.engine.update(|c| c.params.effect = effect);
        self.changed();
    }

    /// Reads the fan headers and temperatures again.
    pub fn read_cooling(&mut self) {
        self.cooling = Cooling::read();
    }
}

fn toml_of(s: &Settings) -> String {
    toml::to_string(s).unwrap_or_default()
}

/// Ticks the core until the app ends: the screens every `TICK`, saving every `SAVE_EVERY`, and,
/// while the window is open, the readings it shows every `READ_EVERY`. `after_save` runs after each
/// save with the core unlocked (the tray's update).
pub fn run_ticks(shared: Shared, after_save: impl Fn(&Shared) + Send + 'static) {
    thread::Builder::new()
        .name("cw-core".into())
        .spawn(move || {
            let mut saved = Instant::now();
            let mut read = Instant::now() - READ_EVERY;
            loop {
                thread::sleep(TICK);
                let mut core = lock(&shared);
                if core.quitting {
                    return;
                }
                let open = core.window_open;
                let mut changed = false;
                for screen in &mut core.screens {
                    changed |= screen.tick(open);
                }
                if open && read.elapsed() >= READ_EVERY {
                    read = Instant::now();
                    core.read_cooling();
                    changed = true;
                }
                if core.toast.as_ref().is_some_and(|(_, _, at)| at.elapsed() >= TOAST_FOR) {
                    core.toast = None;
                    changed = true;
                }
                if changed {
                    core.changed();
                }
                let save = saved.elapsed() >= SAVE_EVERY;
                if save {
                    saved = Instant::now();
                    core.save();
                }
                drop(core);
                if save {
                    after_save(&shared);
                }
            }
        })
        .expect("spawn the core thread");
}

/// Runs the fan helper with `args` through pkexec on a thread of its own, and notes how it went.
#[cfg(target_os = "linux")]
pub fn run_fanctl(shared: &Shared, args: Vec<String>, done: String) {
    if !hwmon::fanctl_installed() {
        lock(shared).note("Fan helper not installed — run the Coolwave installer again (install.sh)", true);
        return;
    }
    let shared = shared.clone();
    thread::spawn(move || {
        let out = std::process::Command::new("pkexec").arg(hwmon::FANCTL).args(&args).output();
        let (text, is_error) = match out {
            Ok(out) if out.status.success() => (done, false),
            Ok(out) => (format!("Failed: {}", String::from_utf8_lossy(&out.stderr).trim()), true),
            Err(e) => (format!("Failed to start the fan helper: {e}"), true),
        };
        let mut core = lock(&shared);
        core.read_cooling();
        core.note(text, is_error);
    });
}
