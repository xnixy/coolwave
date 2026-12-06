#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// The color as an LED should be driven to look like it does on a screen. Screens follow
    /// the sRGB curve, so a small value like the 27 of green in #e01b24 gives out about 1% of
    /// full light; an LED driven at 27 gives out 11%, and red turns pink. This undoes the curve.
    pub fn to_led(self) -> Self {
        Self::new(led_level(self.r), led_level(self.g), led_level(self.b))
    }

    pub fn from_hex(s: &str) -> Option<Self> {
        let s = s.trim_start_matches('#');
        if s.len() != 6 {
            return None;
        }
        let v = u32::from_str_radix(s, 16).ok()?;
        Some(Self::new((v >> 16) as u8, (v >> 8) as u8, v as u8))
    }
}

/// The light an LED should give out, 0..255, for a screen value 0..255 (the sRGB curve).
fn led_level(value: u8) -> u8 {
    let v = f32::from(value) / 255.0;
    let light = if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    (light * 255.0).round() as u8
}

impl std::fmt::Display for Rgb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }
}

impl serde::Serialize for Rgb {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

impl<'de> serde::Deserialize<'de> for Rgb {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Rgb::from_hex(&s).ok_or_else(|| serde::de::Error::custom(format!("invalid color {s:?}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leds_get_the_light_a_screen_gives_out() {
        // Full and off stay as they are.
        assert_eq!(Rgb::new(255, 0, 255).to_led(), Rgb::new(255, 0, 255));
        // The red the user picked keeps its red and loses the green and blue that turned it pink.
        let red = Rgb::new(224, 27, 36).to_led();
        assert!(red.r > 180 && red.g <= 3 && red.b <= 5, "{red:?}");
        // Half way on a screen is about a fifth of the light.
        assert_eq!(Rgb::new(128, 128, 128).to_led(), Rgb::new(55, 55, 55));
    }
}
