//! ROG Gjallar soundbar (0b05:1cb0) lighting.
//!
//! Protocol from ASUS Gear Link, the web app ASUS ships for this soundbar (device page 7344,
//! version 1.00.39), checked on hardware: 64-byte output reports with ID 0xCC on the 0xFF00
//! interface, `[command, key, 0, 0, data...]`. Command 0x12 reads and 0x51 writes. The
//! soundbar answers each one with the same first four bytes, or `FF AA` for an error.
//! - 0x30 lighting on/off: `[on]`
//! - 0x31 effect setup: `[effect, brightness 0..100, speed 0..100, color type, count,
//!   (position, r, g, b) x count]`; color type 1 is one color, position 100 for it.
//! - 0x34 active effect: `[effect]`
//!
//! Effects: 1 static, 2 breathing, 3 strobing, 4 color cycle, 5 rainbow.
//!
//! The soundbar stores whole effects; it cannot take a new color every frame. So Coolwave
//! picks the soundbar effect nearest its own and writes only when that changes.

use crate::color::Rgb;
use crate::effects::{Effect, Params};
use crate::hid::{self, HidDevice};
use std::io;
use std::time::Duration;

pub const VID: u16 = 0x0B05;
pub const PID: u16 = 0x1CB0;

const REPORT_ID: u8 = 0xCC;
const REPORT_LEN: usize = 64;
const USAGE_PAGE: u16 = 0xFF00;
/// Its lighting collection; collection 3 is on the same page and has no output reports.
const USAGE: u8 = 1;
const GET: u8 = 0x12;
const SET: u8 = 0x51;
const LIGHTING_STATUS: u8 = 0x30;
const LIGHTING_CONFIG: u8 = 0x31;
const LIGHTING_EFFECT: u8 = 0x34;
const DEVICE_INFO: u8 = 0x00;
const ONE_COLOR: u8 = 1;
const COLOR_POSITION: u8 = 100;
/// Gear Link's low, medium and high speed.
pub const SLOW: u8 = 10;
pub const NORMAL: u8 = 20;
pub const FAST: u8 = 30;

/// One of the soundbar's own effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HwEffect {
    Static = 1,
    Breathing = 2,
    Strobing = 3,
    ColorCycle = 4,
    Rainbow = 5,
}

/// What the soundbar should show. `None` where it is used means lights off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub effect: HwEffect,
    pub color: Rgb,
    /// 0..=100.
    pub brightness: u8,
    /// SLOW, NORMAL or FAST: the speeds Gear Link offers.
    pub speed: u8,
}

/// The soundbar look nearest a Coolwave effect: its own breathing, strobe, color cycle and
/// rainbow where it has them, otherwise the primary color held steady.
pub fn look_for(params: &Params) -> Option<Look> {
    let effect = match params.effect {
        Effect::Off => return None,
        Effect::Breathing => HwEffect::Breathing,
        Effect::Strobe => HwEffect::Strobing,
        Effect::Spectrum => HwEffect::ColorCycle,
        Effect::RainbowWave => HwEffect::Rainbow,
        _ => HwEffect::Static,
    };
    let brightness = (params.brightness.clamp(0.0, 1.0) * 100.0).round() as u8;
    if brightness == 0 {
        return None;
    }
    Some(Look {
        effect,
        // Its LEDs need the same correction as the others to show the color as screens do.
        color: params.primary.to_led(),
        brightness,
        speed: match params.speed {
            s if s < 0.75 => SLOW,
            s if s <= 1.5 => NORMAL,
            _ => FAST,
        },
    })
}

pub struct Gjallar {
    dev: HidDevice,
}

impl Gjallar {
    pub fn open() -> io::Result<Self> {
        let path = hid::find_usage(VID, PID, USAGE_PAGE, USAGE)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "ROG Gjallar soundbar not found"))?;
        let mut bar = Self { dev: HidDevice::open(path)? };
        // Its answer shows this really is the soundbar's lighting interface.
        bar.call(GET, DEVICE_INFO, &[])?;
        Ok(bar)
    }

    /// Show `look`, or turn the lights off for `None`.
    pub fn show(&mut self, look: Option<Look>) -> io::Result<()> {
        let Some(look) = look else {
            self.call(SET, LIGHTING_STATUS, &[0])?;
            return Ok(());
        };
        self.call(SET, LIGHTING_STATUS, &[1])?;
        self.call(SET, LIGHTING_EFFECT, &[look.effect as u8])?;
        let Rgb { r, g, b } = look.color;
        self.call(
            SET,
            LIGHTING_CONFIG,
            &[look.effect as u8, look.brightness, look.speed, ONE_COLOR, 1, COLOR_POSITION, r, g, b],
        )?;
        Ok(())
    }

    /// Send one command and wait for the soundbar's answer to it.
    fn call(&mut self, command: u8, key: u8, data: &[u8]) -> io::Result<()> {
        self.dev.write_report(&packet(command, key, data))?;
        let mut buf = [0u8; REPORT_LEN];
        for _ in 0..10 {
            let Some(n) = self.dev.read_report(&mut buf, Duration::from_millis(500))? else {
                break;
            };
            // hidraw puts the report ID first.
            let reply = if buf[0] == REPORT_ID { &buf[1..n] } else { &buf[..n] };
            if reply.starts_with(&[0xFF, 0xAA]) {
                return Err(io::Error::other(format!("the soundbar refused command {command:#04x} {key:#04x}")));
            }
            if reply.starts_with(&[command, key, 0, 0]) {
                return Ok(());
            }
        }
        Err(io::Error::new(io::ErrorKind::TimedOut, format!("no answer to soundbar command {command:#04x} {key:#04x}")))
    }
}

fn packet(command: u8, key: u8, data: &[u8]) -> [u8; REPORT_LEN] {
    let mut p = [0u8; REPORT_LEN];
    p[0] = REPORT_ID;
    p[1] = command;
    p[2] = key;
    p[5..5 + data.len()].copy_from_slice(data);
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effect_setup_packet_matches_gear_link() {
        // Static red at full brightness, as sent and read back on the soundbar.
        let p = packet(SET, LIGHTING_CONFIG, &[1, 100, 50, ONE_COLOR, 1, COLOR_POSITION, 190, 3, 4]);
        assert_eq!(&p[..14], &[0xCC, 0x51, 0x31, 0, 0, 1, 100, 50, 1, 1, 100, 190, 3, 4]);
        assert!(p[14..].iter().all(|&b| b == 0));
    }

    #[test]
    fn coolwave_effects_map_to_the_nearest_soundbar_effect() {
        let mut p = Params { effect: Effect::Static, primary: Rgb::new(224, 27, 36), ..Params::default() };
        let look = look_for(&p).expect("on");
        assert_eq!((look.effect, look.brightness, look.speed), (HwEffect::Static, 100, NORMAL));
        assert_eq!(look.color, Rgb::new(224, 27, 36).to_led());
        p.effect = Effect::Breathing;
        assert_eq!(look_for(&p).expect("on").effect, HwEffect::Breathing);
        p.speed = 3.0;
        assert_eq!(look_for(&p).expect("on").speed, FAST);
        p.speed = 0.3;
        assert_eq!(look_for(&p).expect("on").speed, SLOW);
        p.effect = Effect::RainbowWave;
        assert_eq!(look_for(&p).expect("on").effect, HwEffect::Rainbow);
        p.effect = Effect::Comet;
        assert_eq!(look_for(&p).expect("on").effect, HwEffect::Static);
        p.effect = Effect::Off;
        assert_eq!(look_for(&p), None);
        p.effect = Effect::Static;
        p.brightness = 0.0;
        assert_eq!(look_for(&p), None);
    }
}
