//! The Lighting page: the effect every device plays in sync, the devices, the motherboard's headers
//! and the EURUX fans' own colors.

use super::core::{Core, Shared, lock};
use coolwave_core::Rgb;
use coolwave_core::effects::Effect;
use coolwave_core::engine::{DeviceStatus, GpuHardware, Identify, ZoneCfg};
use coolwave_core::ene::HARDWARE_MODES;
use coolwave_core::eurux::FanColors;
use coolwave_gpui::components::{
    BtnKind, button, card, card_title, chips, choices, hint, icon_button, setting_row, stat_tile, stepper,
    toggle_switch, wide_row,
};
use coolwave_gpui::controls::{color_button, select, slider};
use coolwave_gpui::gpui::prelude::FluentBuilder;
use coolwave_gpui::gpui::{
    CursorStyle, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};
use coolwave_gpui::Palette;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

/// What the page keeps between frames: which fan ports are open.
#[derive(Default)]
pub struct Ui {
    open_ports: BTreeSet<usize>,
}

fn rgb_of(c: Rgb) -> [u8; 3] {
    [c.r, c.g, c.b]
}

fn of_rgb([r, g, b]: [u8; 3]) -> Rgb {
    Rgb::new(r, g, b)
}

fn connected(d: &DeviceStatus) -> bool {
    d.state.starts_with("Connected")
}

fn device_line(d: &DeviceStatus) -> String {
    if connected(d) && d.fps > 0.0 { format!("{} · {:.0} fps", d.state, d.fps) } else { d.state.clone() }
}

/// A button that blinks a zone white for 5 seconds.
fn identify(id: &str, shared: &Shared, zone: Identify, p: &Palette) -> impl IntoElement {
    let s = shared.clone();
    icon_button(SharedString::from(format!("identify-{id}")), "◎", false, p, move |_, _| {
        lock(&s).engine.identify(zone, 5);
    })
}

pub fn page(core: &mut Core, shared: &Shared, ui: &Rc<RefCell<Ui>>, p: &Palette) -> Div {
    let cfg = core.engine.config();
    let status = core.engine.status();
    let devices = [&status.eurux, &status.aura, &status.gpu, &status.gjallar];
    let connected_count = devices.iter().filter(|d| connected(d)).count();

    let tiles = div()
        .w_full()
        .flex()
        .gap(px(12.0))
        .child(stat_tile("Effect", cfg.params.effect.name(), p))
        .child(stat_tile("Devices", &format!("{connected_count} of 4 connected"), p))
        .child(stat_tile("Brightness", &format!("{:.0}%", cfg.params.brightness * 100.0), p))
        .child(stat_tile("Speed", &format!("{:.1}×", cfg.params.speed), p));

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(tiles)
        .child(effect_card(core, shared, p))
        .child(devices_card(core, shared, &status, p))
        .child(headers_card(core, shared, &status, p))
        .child(fans_card(core, shared, ui, p))
}

fn effect_card(core: &Core, shared: &Shared, p: &Palette) -> Div {
    let cfg = core.engine.config();
    let effects: Vec<(Effect, String)> = Effect::ALL.iter().map(|e| (*e, e.name().to_string())).collect();
    let s = shared.clone();
    let picker = chips("effect", &effects, Some(cfg.params.effect), p, move |effect, w, _| {
        lock(&s).set_effect(effect);
        w.refresh();
    });

    // Only the colors that do something. The GPU's own animations take both whatever the effect.
    let gpu_hw = cfg.gpu_enabled && cfg.gpu_hardware.is_some();
    let (uses_primary, uses_secondary) = cfg.params.effect.uses_colors();
    let (uses_primary, uses_secondary) = (uses_primary || gpu_hw, uses_secondary || gpu_hw);
    let mut colors = div().flex().items_center().gap(px(8.0));
    if uses_primary {
        let s = shared.clone();
        colors = colors.child(color_button("color-primary", rgb_of(cfg.params.primary), p, move |c, _, _| {
            lock(&s).engine.update(|cfg| cfg.params.primary = of_rgb(c));
        }));
    }
    if uses_secondary {
        let s = shared.clone();
        colors = colors.child(color_button("color-secondary", rgb_of(cfg.params.secondary), p, move |c, _, _| {
            lock(&s).engine.update(|cfg| cfg.params.secondary = of_rgb(c));
        }));
    }
    let colors_title = match (uses_primary, uses_secondary) {
        (true, true) => "Primary · Secondary",
        (true, false) => "Color",
        _ => "Background",
    };

    let s = shared.clone();
    let speed = slider("speed", cfg.params.speed, 0.1, 5.0, 0.1, format!("{:.1}×", cfg.params.speed), p, move |v, _, _| {
        lock(&s).engine.update(|c| c.params.speed = v);
    });
    let s = shared.clone();
    let brightness_pct = (cfg.params.brightness * 100.0).round();
    let brightness = slider("brightness", brightness_pct, 0.0, 100.0, 1.0, format!("{brightness_pct:.0}%"), p, move |v, _, _| {
        lock(&s).engine.update(|c| c.params.brightness = v / 100.0);
    });

    card(p)
        .child(card_title("Effect", "Applied to every enabled device, in sync", p))
        .child(picker)
        .when(uses_primary || uses_secondary, |d| d.child(setting_row("Colors", colors_title, colors, p)))
        .child(wide_row("Speed", "", speed, p))
        .child(wide_row("Brightness", "", brightness, p))
}

fn devices_card(core: &Core, shared: &Shared, status: &coolwave_core::engine::Status, p: &Palette) -> Div {
    let cfg = core.engine.config();
    type Flag = fn(&mut coolwave_core::engine::Config, bool);
    let rows: [(&str, &str, &DeviceStatus, bool, Flag, Option<Identify>); 4] = [
        ("eurux", "ROG EURUX fans", &status.eurux, cfg.eurux_enabled, |c, on| c.eurux_enabled = on, None),
        ("aura", "Motherboard, AIO and Polymo panel", &status.aura, cfg.aura_enabled, |c, on| c.aura_enabled = on, None),
        ("gpu", "ROG Astral RTX 5090", &status.gpu, cfg.gpu_enabled, |c, on| c.gpu_enabled = on, Some(Identify::Gpu)),
        ("gjallar", "ROG Gjallar soundbar", &status.gjallar, cfg.gjallar_enabled, |c, on| c.gjallar_enabled = on, Some(Identify::Gjallar)),
    ];
    let mut card = card(p).child(card_title("Devices", "Each one plays the effect while it is on", p));
    for (id, title, device, on_now, set, zone) in rows {
        let s = shared.clone();
        let switch = toggle_switch(SharedString::from(format!("dev-{id}")), on_now, true, p, move |on, w, _| {
            lock(&s).engine.update(|c| set(c, on));
            w.refresh();
        });
        let dot = if !on_now {
            p.muted
        } else if connected(device) {
            p.green
        } else {
            p.amber
        };
        let mut right = div().flex().items_center().gap(px(8.0));
        if let Some(zone) = zone {
            right = right.child(identify(id, shared, zone, p));
        }
        card = card.child(
            div()
                .w_full()
                .py(px(8.0))
                .border_t_1()
                .border_color(p.border)
                .flex()
                .items_center()
                .gap(px(12.0))
                .child(div().flex_shrink_0().w(px(8.0)).h(px(8.0)).rounded_full().bg(dot))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(div().text_size(px(13.0)).font_weight(FontWeight::MEDIUM).text_color(p.text).child(title))
                        .child(div().truncate().text_size(px(11.5)).text_color(p.subtext).child(device_line(device))),
                )
                .child(right.child(switch)),
        );
    }

    // The GPU: the synced effect, or one of the card's own animations.
    let mut names = vec!["Synced with Coolwave effect".to_string()];
    names.extend(HARDWARE_MODES.iter().map(|(_, n)| n.to_string()));
    let picked = cfg
        .gpu_hardware
        .and_then(|hw| HARDWARE_MODES.iter().position(|(m, _)| *m == hw.mode).map(|i| i + 1))
        .unwrap_or(0);
    let s = shared.clone();
    let speed_now = cfg.gpu_hardware.map_or(2, |hw| hw.speed.min(4));
    let mode = select("gpu-mode", &names, picked, p, move |index, w, _| {
        let hw = (index > 0).then(|| GpuHardware { mode: HARDWARE_MODES[index - 1].0, speed: speed_now, direction: 0 });
        lock(&s).engine.update(|c| c.gpu_hardware = hw);
        w.refresh();
    });
    card = card.child(setting_row("GPU animation", "Built-in animations run on the card itself (smoothest)", mode, p));
    if let Some(hw) = cfg.gpu_hardware {
        let s = shared.clone();
        let speeds = [(0u8, "Fastest"), (1, "Fast"), (2, "Normal"), (3, "Slow"), (4, "Slowest")];
        let pick = choices("gpu-speed", &speeds, Some(hw.speed.min(4)), true, p, move |speed, w, _| {
            lock(&s).engine.update(|c| {
                if let Some(hw) = c.gpu_hardware.as_mut() {
                    hw.speed = speed;
                }
            });
            w.refresh();
        });
        card = card.child(setting_row("GPU animation speed", "", pick, p));
    }
    card
}

fn headers_card(core: &Core, shared: &Shared, status: &coolwave_core::engine::Status, p: &Palette) -> Div {
    let cfg = core.engine.config();
    let mut card = card(p).child(card_title(
        "Motherboard headers",
        "Turn off headers with nothing connected and set real LED counts — fewer LEDs means smoother effects",
        p,
    ));
    if status.aura_zones.is_empty() {
        return card.child(hint(
            if cfg.aura_enabled { "Waiting for the motherboard's controller to list its headers…" } else { "Turn on the motherboard's lighting to set its headers." },
            p,
        ));
    }
    for zone in &status.aura_zones {
        let saved = cfg.aura_zones.get(&zone.index).copied().unwrap_or_default();
        let leds = saved.leds.unwrap_or(zone.reported_leds);
        let index = zone.index;
        let s = shared.clone();
        let count = stepper(&format!("leds-{index}"), i64::from(leds), 1, 500, 10, " LEDs", p, move |n, w, _| {
            lock(&s).engine.update(|c| {
                let z = c.aura_zones.entry(index).or_insert(ZoneCfg { enabled: saved.enabled, leds: None });
                z.leds = Some(n as u16);
            });
            w.refresh();
        });
        let s = shared.clone();
        let switch = toggle_switch(SharedString::from(format!("zone-{index}")), saved.enabled, true, p, move |on, w, _| {
            lock(&s).engine.update(|c| {
                c.aura_zones.insert(index, ZoneCfg { enabled: on, leds: Some(leds) });
            });
            w.refresh();
        });
        card = card.child(setting_row(
            &zone.name,
            &format!("Header {} · controller reports {} LEDs", zone.index + 1, zone.reported_leds),
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(identify(&format!("aura-{index}"), shared, Identify::Aura(index), p))
                .child(count)
                .child(switch),
            p,
        ));
    }
    card
}

fn fans_card(core: &Core, shared: &Shared, ui: &Rc<RefCell<Ui>>, p: &Palette) -> Div {
    let cfg = core.engine.config();
    let layout = &core.settings.fan_layout;
    let custom_on = cfg.eurux_custom.is_some();
    // What the window shows: the saved colors, or the primary color where none is saved.
    let current: Vec<Vec<FanColors>> = layout
        .iter()
        .enumerate()
        .map(|(pi, port)| {
            (0..port.fans)
                .map(|f| {
                    cfg.eurux_custom.as_ref().and_then(|c| c.get(pi)?.get(f).copied()).unwrap_or(FanColors::uniform(cfg.params.primary))
                })
                .collect()
        })
        .collect();

    let s = shared.clone();
    let start = current.clone();
    let switch = toggle_switch("custom-fans", custom_on, true, p, move |on, w, _| {
        let value = on.then(|| start.clone());
        lock(&s).engine.update(|c| c.eurux_custom = value);
        w.refresh();
    });
    let mut card = card(p)
        .child(card_title("Per-fan colors", "Used instead of the effect when the effect is Static", p))
        .child(setting_row("Use per-fan colors", "Left, middle and right of each fan", switch, p));

    for (pi, port) in layout.iter().enumerate() {
        let open = ui.borrow().open_ports.contains(&pi);
        let toggle_ui = ui.clone();
        let hover = p.hover_bg;
        let header = div()
            .id(SharedString::from(format!("port-{pi}")))
            .w_full()
            .py(px(8.0))
            .border_t_1()
            .border_color(p.border)
            .flex()
            .items_center()
            .gap(px(12.0))
            .cursor(CursorStyle::PointingHand)
            .hover(move |s| s.bg(hover))
            .on_click(move |_, w, _| {
                let mut ui = toggle_ui.borrow_mut();
                if !ui.open_ports.remove(&pi) {
                    ui.open_ports.insert(pi);
                }
                w.refresh();
            })
            .child(div().w(px(14.0)).text_size(px(10.0)).text_color(p.subtext).child(if open { "▼" } else { "▶" }))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(div().text_size(px(13.0)).font_weight(FontWeight::MEDIUM).text_color(p.text).child(port.name.clone()))
                    .child(div().text_size(px(11.5)).text_color(p.subtext).child(format!(
                        "Port {} · {} fan{}",
                        port.port + 1,
                        port.fans,
                        if port.fans == 1 { "" } else { "s" }
                    ))),
            )
            .child(identify(&format!("port-{pi}"), shared, Identify::EuruxPort(port.port), p));
        card = card.child(header);
        if !open {
            continue;
        }
        for f in 0..port.fans {
            let fan = current[pi][f];
            let mut row = div().flex().items_center().gap(px(8.0));
            for (side, color) in [(0usize, fan.left), (1, fan.middle), (2, fan.right)] {
                let s = shared.clone();
                let base = current.clone();
                row = row.child(color_button(&format!("fan-{pi}-{f}-{side}"), rgb_of(color), p, move |c, _, _| {
                    let mut all = base.clone();
                    let target = &mut all[pi][f];
                    match side {
                        0 => target.left = of_rgb(c),
                        1 => target.middle = of_rgb(c),
                        _ => target.right = of_rgb(c),
                    }
                    lock(&s).engine.update(|cfg| cfg.eurux_custom = Some(all));
                }));
            }
            card = card.child(
                div().pl(px(26.0)).child(setting_row(&format!("Fan {}", f + 1), "Left · Middle · Right", row.when(!custom_on, |d| d.opacity(0.5)), p)),
            );
        }
        let s = shared.clone();
        let base = current.clone();
        let primary = cfg.params.primary;
        card = card.child(div().pl(px(26.0)).pb(px(4.0)).child(button(
            SharedString::from(format!("port-{pi}-same")),
            "All fans in this port: the effect's color",
            BtnKind::Ghost,
            custom_on,
            p,
            move |w, _| {
                let mut all = base.clone();
                for fan in &mut all[pi] {
                    *fan = FanColors::uniform(primary);
                }
                lock(&s).engine.update(|cfg| cfg.eurux_custom = Some(all));
                w.refresh();
            },
        )));
    }
    card
}
