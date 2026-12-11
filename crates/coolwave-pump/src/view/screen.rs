//! The Screen tab (brightness, rotation, power, what the screen is, and its firmware) and the
//! Settings tab (how Coolwave treats the screen).

use super::show::choose_file;
use super::{PumpCore, With, banner};
use crate::session::Setting;
use crate::settings;
use coolwave_gpui::Palette;
use coolwave_gpui::components::{
    BtnKind, button, card, card_title, choices, icon_button, setting_row, toggle_switch, wide_row,
};
use coolwave_gpui::controls::slider;
use coolwave_gpui::gpui::prelude::FluentBuilder;
use coolwave_gpui::gpui::{
    AnyElement, App, Div, FontWeight, IntoElement, ParentElement, Styled, Window, div, px,
};
use std::time::Instant;

/// A value on the right of a row, as text.
fn value(text: &str, p: &Palette) -> Div {
    div().text_size(px(12.5)).text_color(p.subtext).child(text.to_string())
}

pub(super) fn tab(pump: &mut PumpCore, with: &With, p: &Palette) -> Div {
    let mut page = div().flex().flex_col().gap(px(16.0)).child(display_card(pump, with, p)).child(about_card(pump, p));
    if pump.core.takes_firmware() {
        page = page.child(firmware_card(pump, with, p));
    }
    page
}

fn display_card(pump: &PumpCore, with: &With, p: &Palette) -> Div {
    let core = &pump.core;
    let noun = core.model.noun();
    let shot = core.snapshot.as_ref();
    let connected = shot.is_some();
    let busy = core.busy;
    let ready = connected && !busy;

    let refresh_with = with.clone();
    let header = div()
        .flex()
        .items_start()
        .justify_between()
        .gap(px(12.0))
        .child(card_title("Display", &format!("The {noun} remembers these."), p))
        .child(icon_button("screen-refresh", "↻", false, p, move |w, _| {
            refresh_with(&mut |s| s.core.refresh());
            w.refresh();
        }));

    let brightness_with = with.clone();
    let brightness = wide_row(
        "Brightness",
        "",
        slider("screen-brightness", core.brightness as f32, 0.0, 100.0, 1.0, format!("{}%", core.brightness), p, move |v, w, _| {
            brightness_with(&mut |s| {
                s.core.brightness = v.round() as u8;
                s.brightness_at = Some(Instant::now());
            });
            w.refresh();
        }),
        p,
    );

    let rotation_with = with.clone();
    let rotation = setting_row(
        "Rotation",
        "",
        choices(
            "screen-rotation",
            &[(0u16, "0°"), (90, "90°"), (180, "180°"), (270, "270°")],
            shot.map(|shot| shot.rotation),
            ready,
            p,
            move |degrees, w: &mut Window, _: &mut App| {
                rotation_with(&mut |s| {
                    if s.core.snapshot.as_ref().is_some_and(|shot| shot.rotation != degrees) {
                        s.core.apply_rotation(degrees);
                    }
                });
                w.refresh();
            },
        ),
        p,
    );

    let on_with = with.clone();
    let screen_on = setting_row(
        "Screen on",
        "Off keeps the panel dark until you turn it back on.",
        toggle_switch("screen-on", shot.is_some_and(|shot| shot.screen_on), ready, p, move |on, w, _| {
            on_with(&mut |s| s.core.apply_setting(Setting::ScreenOn(on)));
            w.refresh();
        }),
        p,
    );

    let standby_with = with.clone();
    let standby = setting_row(
        "Standby clip while the computer sleeps",
        "Off turns the panel off while the computer sleeps.",
        toggle_switch("screen-standby", shot.is_some_and(|shot| shot.display_in_sleep), ready, p, move |on, w, _| {
            standby_with(&mut |s| s.core.apply_setting(Setting::DisplayInSleep(on)));
            w.refresh();
        }),
        p,
    );

    let (wake_with, sleep_with) = (with.clone(), with.clone());
    let power = setting_row(
        "Wake or sleep the screen",
        "Like the computer waking or going to sleep.",
        div()
            .flex()
            .gap(px(8.0))
            .child(button("screen-wake", "Wake", BtnKind::Secondary, !busy, p, move |w, _| {
                wake_with(&mut |s| s.core.apply_power("resume"));
                w.refresh();
            }))
            .child(button("screen-sleep", "Sleep", BtnKind::Secondary, !busy, p, move |w, _| {
                sleep_with(&mut |s| s.core.apply_power("suspend"));
                w.refresh();
            })),
        p,
    );

    card(p).child(header).child(brightness).child(rotation).child(screen_on).child(standby).child(power)
}

fn about_card(pump: &PumpCore, p: &Palette) -> Div {
    let model = pump.core.model;
    let shot = pump.core.snapshot.as_ref();
    let dash = "—";
    card(p)
        .child(card_title(model.about_title(), model.about_note(), p))
        .child(setting_row("Model", "", value(model.device(), p), p))
        .child(setting_row("Serial", "", value(shot.map_or(dash, |shot| shot.serial.as_str()), p), p))
        .child(setting_row("Firmware", "", value(shot.map_or(dash, |shot| shot.firmware.as_str()), p), p))
        .child(setting_row("Free space", "", value(shot.map_or(dash, |shot| shot.free_space.as_str()), p), p))
        .child(setting_row("USB", "", value(model.usb_id(), p), p))
}

fn firmware_card(pump: &PumpCore, with: &With, p: &Palette) -> Div {
    let core = &pump.core;
    let connected = core.snapshot.is_some();
    let ready = connected && !core.busy && !core.asus_running;
    let with = with.clone();
    card(p)
        .child(card_title(
            "Firmware",
            "Install a firmware package downloaded from ASUS. It is checked first, then sent the same way the ASUS app sends it.",
            p,
        ))
        .child(setting_row(
            "Update firmware",
            if connected { "A .zip package for the ROG Strix LC IV." } else { "Connect the pump first." },
            button("pick-firmware", "Choose package…", BtnKind::Secondary, ready, p, move |_, cx| {
                choose_file(&with, cx, "Choose a firmware package", |s, path| s.core.offer_firmware(&path));
            }),
            p,
        ))
}

/// Ask before sending a checked package. Shown over every tab while one waits.
pub(super) fn confirm_firmware(pump: &PumpCore, with: &With, p: &Palette) -> AnyElement {
    let core = &pump.core;
    let Some(package) = &core.firmware_offer else {
        return div().into_any_element();
    };
    let installed = core.snapshot.as_ref().map_or("unknown".to_string(), |shot| shot.firmware.clone());
    let same = crate::firmware::parse_version(&installed) == crate::firmware::parse_version(&package.version);
    let first = if same {
        format!("The pump already has {installed}. This installs it again.")
    } else {
        format!("The pump's firmware is {installed} now.")
    };
    let body = format!(
        "{first} The screen goes dark while the pump installs it and restarts. That takes about half a minute, and \
         Coolwave reconnects on its own. Keep the computer awake and the cooler plugged in until the screen is back. \
         Cooling is not affected: the pump runs from the motherboard."
    );
    let (cancel_with, install_with) = (with.clone(), with.clone());
    let buttons = div()
        .flex()
        .gap(px(8.0))
        .child(button("firmware-cancel", "Cancel", BtnKind::Secondary, true, p, move |w, _| {
            cancel_with(&mut |s| s.core.cancel_firmware());
            w.refresh();
        }))
        .child(button("firmware-install", "Install", BtnKind::Primary, !core.busy, p, move |w, _| {
            install_with(&mut |s| s.core.install_firmware());
            w.refresh();
        }));
    card(p)
        .border_color(p.amber)
        .child(
            div()
                .text_size(px(14.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child(format!("Install firmware {}?", package.version)),
        )
        .child(div().text_size(px(12.5)).text_color(p.subtext).child(body))
        .child(buttons)
        .into_any_element()
}

pub(super) fn prefs(pump: &PumpCore, with: &With, p: &Palette) -> Div {
    let core = &pump.core;
    let settings = &core.settings;

    let resume_with = with.clone();
    let startup = card(p)
        .child(card_title("Startup", "Running in the background and starting at login are in Coolwave's Settings.", p))
        .child(setting_row(
            "Play the last picture when Coolwave starts",
            "Sends the last photo or video again on its own.",
            toggle_switch("resume-last", settings.resume_last, true, p, move |on, w, _| {
                resume_with(&mut |s| {
                    s.core.settings.resume_last = on;
                    s.core.persist();
                });
                w.refresh();
            }),
            p,
        ));

    let lock_with = with.clone();
    let locking = card(p).child(card_title("Locking", "", p)).child(setting_row(
        "Sleep the screen while locked",
        "Wakes it again when you unlock.",
        toggle_switch("sleep-locked", settings.sleep_when_locked, true, p, move |on, w, _| {
            lock_with(&mut |s| s.core.set_sleep_when_locked(on));
            w.refresh();
        }),
        p,
    ));

    let units_with = with.clone();
    let path = settings::settings_path(core.model).display().to_string();
    let readings = card(p)
        .child(card_title(
            "Readings",
            "CPU temperature comes from the kernel. GPU readings need an NVIDIA card.",
            p,
        ))
        .child(setting_row(
            "Temperature",
            "",
            choices(
                "temperature-units",
                &[(false, "°C"), (true, "°F")],
                Some(settings.fahrenheit),
                true,
                p,
                move |fahrenheit, w: &mut Window, _: &mut App| {
                    units_with(&mut |s| {
                        s.core.settings.fahrenheit = fahrenheit;
                        s.core.persist();
                    });
                    w.refresh();
                },
            ),
            p,
        ))
        .child(setting_row("Settings file", "", value(&path, p).max_w(px(420.0)).truncate(), p));

    let asus = core.asus_running.then(|| {
        banner(&format!("{} is open. Quit it so Coolwave can drive the screen.", core.model.asus_app()), None, p)
    });
    div().flex().flex_col().gap(px(16.0)).when_some(asus, |d, b| d.child(b)).child(startup).child(locking).child(readings)
}
