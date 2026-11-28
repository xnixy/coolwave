//! Attention states: a short-lived look for the lights that sits on top of the
//! user's saved lighting. It is built from the normal effects, never written to
//! the settings, and taking it away puts the saved lighting back untouched.

use crate::color::Rgb;
use crate::effects::{Effect, Params};

/// What the lights say. `Still` is the quietest, `Spill` the loudest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attention {
    /// Cool white at a low level.
    Still,
    /// Slow teal breathing.
    Stir,
    /// Steady amber.
    Swell,
    /// One red ripple from the fan cores, then dim red.
    Spill,
}

impl Attention {
    pub const ALL: [Attention; 4] = [Attention::Still, Attention::Stir, Attention::Swell, Attention::Spill];

    pub fn name(self) -> &'static str {
        match self {
            Attention::Still => "still",
            Attention::Stir => "stir",
            Attention::Swell => "swell",
            Attention::Spill => "spill",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.name() == name)
    }
}

const COOL_WHITE: Rgb = Rgb::new(200, 220, 255);
const TEAL: Rgb = Rgb::new(0, 190, 170);
const AMBER: Rgb = Rgb::new(255, 150, 20);
const RED: Rgb = Rgb::new(255, 20, 20);

const STILL_BRIGHTNESS: f32 = 0.10;
const STIR_BRIGHTNESS: f32 = 0.70;
/// Breathing runs at `speed * 0.5` cycles per second, so this is one breath every five seconds.
const STIR_SPEED: f32 = 0.4;
const SWELL_BRIGHTNESS: f32 = 0.80;
const SPILL_DIM_BRIGHTNESS: f32 = 0.15;

/// The reactor pulse runs at `speed * 0.8` cycles per second. At this speed
/// the cores are at the bottom of the pulse after `SPILL_RIPPLE_SECS`, and the
/// strips, which lag behind, are there too, so the switch to dim red is smooth.
const SPILL_SPEED: f32 = 0.5;
const SPILL_RIPPLE_SECS: f32 = 1.9;
/// Frames keep going out this long after the ripple, so the dim red is the last thing sent.
const SPILL_SETTLE_SECS: f32 = 0.5;

/// An attention state and the moment it began, in seconds on the engine clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Override {
    pub attention: Attention,
    pub since: f32,
}

impl Override {
    /// The effect to draw at engine time `t`, and the time to draw it at.
    /// `base` supplies the live readings (`cpu_temp`) the effect may use.
    pub fn resolve(&self, base: &Params, t: f32) -> (Params, f32) {
        let mut p = Params { cpu_temp: base.cpu_temp, ..Params::default() };
        let mut draw_t = t;
        match self.attention {
            Attention::Still => {
                p.effect = Effect::Static;
                p.primary = COOL_WHITE;
                p.brightness = STILL_BRIGHTNESS;
            }
            Attention::Stir => {
                p.effect = Effect::Breathing;
                p.primary = TEAL;
                p.speed = STIR_SPEED;
                p.brightness = STIR_BRIGHTNESS;
            }
            Attention::Swell => {
                p.effect = Effect::Static;
                p.primary = AMBER;
                p.brightness = SWELL_BRIGHTNESS;
            }
            Attention::Spill => {
                p.primary = RED;
                p.secondary = RED;
                let elapsed = t - self.since;
                if elapsed < SPILL_RIPPLE_SECS {
                    p.effect = Effect::Reactor;
                    p.speed = SPILL_SPEED;
                    // The ripple starts at its peak, however long the engine has been running.
                    draw_t = elapsed.max(0.0);
                } else {
                    p.effect = Effect::Static;
                    p.brightness = SPILL_DIM_BRIGHTNESS;
                }
            }
        }
        (p, draw_t)
    }

    /// True while the look is still changing by itself, so every frame must go out.
    pub fn changing(&self, t: f32) -> bool {
        self.attention == Attention::Spill && t - self.since < SPILL_RIPPLE_SECS + SPILL_SETTLE_SECS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(attention: Attention, elapsed: f32) -> (Params, f32) {
        Override { attention, since: 100.0 }.resolve(&Params::default(), 100.0 + elapsed)
    }

    #[test]
    fn names_round_trip() {
        for a in Attention::ALL {
            assert_eq!(Attention::from_name(a.name()), Some(a));
        }
        assert_eq!(Attention::from_name("off"), None);
        assert_eq!(Attention::from_name("Still"), None);
    }

    #[test]
    fn still_is_dim_cool_white() {
        let (p, _) = at(Attention::Still, 5.0);
        assert_eq!(p.effect, Effect::Static);
        assert_eq!(p.primary, COOL_WHITE);
        assert!((p.brightness - 0.10).abs() < 1e-6);
    }

    #[test]
    fn stir_breathes_teal_and_swell_holds_amber() {
        let (stir, _) = at(Attention::Stir, 1.0);
        assert_eq!((stir.effect, stir.primary), (Effect::Breathing, TEAL));
        let (swell, _) = at(Attention::Swell, 1.0);
        assert_eq!((swell.effect, swell.primary), (Effect::Static, AMBER));
    }

    #[test]
    fn spill_ripples_once_then_stays_dim_red() {
        let (first, start) = at(Attention::Spill, 0.0);
        assert_eq!(first.effect, Effect::Reactor);
        assert_eq!(start, 0.0);
        let (_, mid) = at(Attention::Spill, 1.0);
        assert!((mid - 1.0).abs() < 1e-6);
        let (later, _) = at(Attention::Spill, SPILL_RIPPLE_SECS + 0.1);
        assert_eq!((later.effect, later.primary), (Effect::Static, RED));
        assert!(later.brightness < 0.2);
    }

    #[test]
    fn only_spill_changes_by_itself_and_only_for_a_while() {
        let spill = Override { attention: Attention::Spill, since: 10.0 };
        assert!(spill.changing(10.5));
        assert!(!spill.changing(10.0 + SPILL_RIPPLE_SECS + SPILL_SETTLE_SECS + 0.1));
        assert!(!Override { attention: Attention::Stir, since: 10.0 }.changing(10.5));
    }
}
