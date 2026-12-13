//! Settings: how the window looks, whether Coolwave keeps running when it closes and starts at
//! login, and where its files are.

use super::autostart;
use super::core::{Core, Shared, lock};
use super::window::look;
use coolwave_gpui::components::{BtnKind, button, card, card_title, choices, notice_banner, setting_row, toggle_switch};
use coolwave_gpui::gpui::{App, Div, ParentElement, Styled, Window, div, px};
use coolwave_gpui::{AccentColor, BackdropMode, Palette, ThemeFlavor};

pub fn page(core: &mut Core, shared: &Shared, blur_offered: bool, p: &Palette) -> Div {
    let (flavor, accent, backdrop) = look(&core.settings.appearance);
    let set = |shared: &Shared, f: fn(&mut coolwave_core::settings::Appearance, &'static str), word: &'static str| {
        let mut core = lock(shared);
        f(&mut core.settings.appearance, word);
        core.changed();
    };

    let s = shared.clone();
    let theme = choices(
        "theme",
        &[(ThemeFlavor::System, "System"), (ThemeFlavor::Dark, "Dark"), (ThemeFlavor::Light, "Light")],
        Some(flavor),
        true,
        p,
        move |f, w: &mut Window, _: &mut App| {
            let word = match f {
                ThemeFlavor::Dark => "dark",
                ThemeFlavor::Light => "light",
                _ => "system",
            };
            set(&s, |a, w| a.theme = w.into(), word);
            w.refresh();
        },
    );
    let s = shared.clone();
    let accent_pick = choices(
        "accent",
        &[(AccentColor::Blue, "Blue"), (AccentColor::Mauve, "Mauve"), (AccentColor::Lavender, "Lavender")],
        Some(accent),
        true,
        p,
        move |a, w: &mut Window, _: &mut App| {
            let word = match a {
                AccentColor::Mauve => "mauve",
                AccentColor::Lavender => "lavender",
                AccentColor::Blue => "blue",
            };
            set(&s, |ap, w| ap.accent = w.into(), word);
            w.refresh();
        },
    );
    let s = shared.clone();
    let backdrop_pick = choices(
        "backdrop",
        &[(BackdropMode::FrostedGlass, "Frosted Glass"), (BackdropMode::Subtle, "Subtle"), (BackdropMode::Solid, "Solid")],
        Some(backdrop),
        true,
        p,
        move |b, w: &mut Window, _: &mut App| {
            let word = match b {
                BackdropMode::Subtle => "subtle",
                BackdropMode::Solid => "solid",
                BackdropMode::FrostedGlass => "frosted-glass",
            };
            set(&s, |ap, w| ap.backdrop = w.into(), word);
            w.refresh();
        },
    );
    let mut look_card = card(p)
        .child(card_title("Appearance", "The same themes as Guesthouse", p))
        .child(setting_row("Theme", "System follows the desktop's light or dark", theme, p))
        .child(setting_row("Accent", "", accent_pick, p))
        .child(setting_row("Backdrop", "See-through windows show the desktop, blurred, behind the window", backdrop_pick, p));
    if !blur_offered && backdrop != BackdropMode::Solid {
        look_card = look_card.child(notice_banner(
            "This desktop doesn't say it blurs behind windows, so the window is drawn solid.",
            false,
            p,
        ));
    }

    let s = shared.clone();
    let background = toggle_switch("run-in-background", core.settings.run_in_background, true, p, move |on, w, _| {
        let mut core = lock(&s);
        core.settings.run_in_background = on;
        core.save();
        core.changed();
        w.refresh();
    });
    let s = shared.clone();
    let login = toggle_switch("start-at-login", autostart::enabled(), true, p, move |on, w, _| {
        if let Err(e) = autostart::set(on) {
            lock(&s).note(format!("Start at login: {e}"), true);
        }
        w.refresh();
    });
    let running = card(p)
        .child(card_title("Running", "", p))
        .child(setting_row(
            "Keep effects running when closed",
            "The lighting, fan curves and screens go on from the tray icon; closing the window frees what it drew with",
            background,
            p,
        ))
        .child(setting_row("Start at login", "Starts in the tray, without the window", login, p));

    let s = shared.clone();
    let quit = button("quit", "Quit Coolwave", BtnKind::Danger, true, p, move |_, cx| {
        lock(&s).quitting = true;
        cx.quit();
    });
    let mut about = card(p)
        .child(card_title("About", "", p))
        .child(setting_row("Version", env!("CARGO_PKG_VERSION"), div(), p))
        .child(setting_row("Settings file", &coolwave_core::settings::path().display().to_string(), div(), p));
    if cfg!(target_os = "linux") {
        about = about.child(setting_row("Control socket", "coolwave ctl status · state · pump · show", div(), p));
    }
    let about = about.child(setting_row("Quit", "Hands the lights and screens back to the hardware", quit, p));

    div().w_full().flex().flex_col().gap(px(14.0)).child(look_card).child(running).child(about)
}
