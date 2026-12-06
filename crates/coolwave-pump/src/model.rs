//! The screens Coolwave drives. Both run the same ASUS screen firmware and speak
//! the same HID protocol; they differ in USB id, size, and what the window calls them.

use crate::layout::Size;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Model {
    /// The 720×720 LCD on the ROG Strix LC IV pump.
    #[default]
    Pump,
    /// The ROG VisionCore case screen, a 1920×462 bar.
    Case,
}

pub const VENDOR: u16 = 0x0b05;

impl Model {
    pub const ALL: [Model; 2] = [Model::Pump, Model::Case];

    pub const fn product(self) -> u16 {
        match self {
            Model::Pump => 0x1de7,
            Model::Case => 0x1daa,
        }
    }

    pub const fn width(self) -> u32 {
        match self {
            Model::Pump => 720,
            Model::Case => 1920,
        }
    }

    pub const fn height(self) -> u32 {
        match self {
            Model::Pump => 720,
            Model::Case => 462,
        }
    }

    pub fn size(self) -> Size {
        Size::new(self.width() as f32, self.height() as f32)
    }

    pub fn usb_id(self) -> &'static str {
        match self {
            Model::Pump => "0B05:1DE7",
            Model::Case => "0B05:1DAA",
        }
    }

    /// The product, as ASUS sells it.
    pub fn device(self) -> &'static str {
        match self {
            Model::Pump => "ROG Strix LC IV",
            Model::Case => "ROG VisionCore",
        }
    }

    /// The screen in a sentence: "Reading the pump…", "Quitting hands the screen back to the case screen."
    pub fn noun(self) -> &'static str {
        match self {
            Model::Pump => "pump",
            Model::Case => "case screen",
        }
    }

    /// The page's name in the window.
    pub fn title(self) -> &'static str {
        match self {
            Model::Pump => "Pump screen",
            Model::Case => "Case screen",
        }
    }

    /// "Cropped to the square screen."
    pub fn shape(self) -> &'static str {
        match self {
            Model::Pump => "square",
            Model::Case => "wide",
        }
    }

    /// What the screen plays on its own when nothing is sent.
    pub fn own_animation(self) -> &'static str {
        match self {
            Model::Pump => "Pump animation",
            Model::Case => "Built-in animation",
        }
    }

    /// The heading over the serial number and firmware.
    pub fn about_title(self) -> &'static str {
        match self {
            Model::Pump => "This pump",
            Model::Case => "This screen",
        }
    }

    pub fn about_note(self) -> &'static str {
        match self {
            Model::Pump => "The pump and fans run from the motherboard. This app only drives the screen.",
            Model::Case => "This app drives what the screen shows.",
        }
    }

    pub fn settings_file(self) -> &'static str {
        match self {
            Model::Pump => "pump.json",
            Model::Case => "case.json",
        }
    }

    /// The ASUS program that holds the screen while it runs.
    pub fn asus_exe(self) -> &'static str {
        match self {
            Model::Pump => "ROG STRIX LC & SLC IV Series.exe",
            Model::Case => "ASUS CyberView Portal.exe",
        }
    }

    pub fn asus_app(self) -> &'static str {
        match self {
            Model::Pump => "the ROG STRIX LC app",
            Model::Case => "ASUS CyberView Portal",
        }
    }

    /// Whether the screen is plugged in. Only looks for the device, does not open it.
    pub fn connected(self) -> bool {
        crate::hid::find(VENDOR, self.product(), crate::session::USAGE_PAGE).is_some()
    }

    /// Whether the window should have a page for this screen: always for the pump,
    /// whose page explains how to connect it; for the case screen once it has been
    /// plugged in at least once (it leaves its settings file behind).
    pub fn wanted(self) -> bool {
        match self {
            Model::Pump => true,
            Model::Case => self.connected() || crate::settings::settings_path(self).is_file(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_case_screen_is_a_320_by_77_bar() {
        let size = Model::Case.size();
        assert_eq!((size.w, size.h), (1920.0, 462.0));
        assert_eq!(1920 * 77, 462 * 320);
    }
}
