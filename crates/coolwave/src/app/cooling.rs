//! The Cooling page: the EURUX fans (driven by Coolwave), the motherboard's fan headers (on Linux,
//! curves stored in the fan chip through the fan helper) and every temperature.

// Windows has no fan headers to drive without a kernel driver: what is only for them goes unused.
#![cfg_attr(windows, allow(dead_code, unused_imports))]

use super::core::{Core, Shared, lock};
#[cfg(target_os = "linux")]
use super::core::run_fanctl;
use coolwave_core::engine::FanControl;
use coolwave_gpui::Palette;
use coolwave_gpui::components::{
    BtnKind, button, card, card_title, choices, hint, notice_banner, setting_row, stat_tile, wide_row,
};
use coolwave_gpui::controls::{DragGhost, select, slider};
use coolwave_gpui::gpui::prelude::FluentBuilder;
use coolwave_gpui::gpui::{
    App, AppContext, Bounds, CursorStyle, Div, FontWeight, InteractiveElement, IntoElement, ParentElement,
    PathBuilder, Pixels, SharedString, StatefulInteractiveElement, Styled, Window, canvas, div, fill, point, px,
    relative,
};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

/// The AIO pump's header, which never runs below `PUMP_MIN_PCT`.
const PUMP_HEADER: u32 = 7;
const PUMP_MIN_PCT: f32 = 40.0;
/// A EURUX fan's slowest.
const EURUX_MIN_PCT: f32 = 20.0;
const DEFAULT_CURVE: [(f32, f32); 5] = [(30.0, 30.0), (45.0, 40.0), (60.0, 55.0), (75.0, 80.0), (85.0, 100.0)];

/// Presets as (°C, %) for the 5 hardware curve points.
const PRESETS: &[(&str, [(f32, f32); 5])] = &[
    ("Silent", [(30.0, 20.0), (45.0, 25.0), (60.0, 40.0), (75.0, 65.0), (90.0, 100.0)]),
    ("Balanced", [(30.0, 30.0), (45.0, 40.0), (60.0, 55.0), (75.0, 80.0), (85.0, 100.0)]),
    ("Performance", [(30.0, 45.0), (45.0, 60.0), (60.0, 75.0), (70.0, 90.0), (80.0, 100.0)]),
];

/// What the page keeps between frames.
#[derive(Default)]
pub struct Ui {
    /// Rows that are open: `p0` for a EURUX port, `h7` for a header.
    open: BTreeSet<String>,
    /// A header's curve as edited, before it is written to the chip.
    drafts: HashMap<u32, Vec<(f32, f32)>>,
    /// A header's chosen temperature source, before it is written.
    sources: HashMap<u32, u32>,
}

fn pct(pwm: u8) -> f32 {
    (f32::from(pwm) * 100.0 / 255.0).round()
}

fn to_pwm(pct: f32) -> u32 {
    (pct.clamp(0.0, 100.0) * 255.0 / 100.0).round() as u32
}

fn mode_name(m: u8) -> &'static str {
    match m {
        0 => "full speed",
        1 => "fixed",
        5 => "curve",
        2 => "thermal cruise",
        3 => "fan speed cruise",
        4 => "SmartFan III",
        _ => "other",
    }
}

pub fn page(core: &mut Core, shared: &Shared, ui: &Rc<RefCell<Ui>>, p: &Palette) -> Div {
    if core.cooling.chip.is_none() && core.cooling.temps.is_empty() {
        core.read_cooling();
    }
    let cpu = core.cooling.cpu().map(|t| t.celsius);
    let hottest = core.cooling.temps.iter().map(|t| t.celsius).fold(None, |a: Option<f32>, c| Some(a.map_or(c, |a| a.max(c))));
    let spinning = core.cooling.channels.iter().filter(|c| c.rpm.is_some_and(|r| r > 0)).count();
    let status = core.engine.status();
    let eurux_rpm: u32 = status.eurux_rpm.iter().map(|r| u32::from(*r)).max().unwrap_or(0);
    let tiles = div()
        .w_full()
        .flex()
        .gap(px(12.0))
        .child(stat_tile("CPU", &cpu.map_or("—".into(), |c| format!("{c:.0} °C")), p))
        .child(stat_tile("Hottest sensor", &hottest.map_or("—".into(), |c| format!("{c:.0} °C")), p))
        .child(third_tile(core, spinning, p))
        .child(stat_tile("EURUX", &if eurux_rpm > 0 { format!("{eurux_rpm} RPM") } else { "—".into() }, p));
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(tiles)
        .child(eurux_card(core, shared, ui, p))
        .child(headers_card(core, shared, ui, p))
        .child(temps_card(core, p))
}

/// A row that opens and closes what is under it.
fn expander(key: String, title: String, subtitle: String, ui: &Rc<RefCell<Ui>>, p: &Palette) -> (bool, impl IntoElement) {
    let open = ui.borrow().open.contains(&key);
    let toggle = ui.clone();
    let hover = p.hover_bg;
    let row = div()
        .id(SharedString::from(format!("row-{key}")))
        .w_full()
        .py(px(9.0))
        .border_t_1()
        .border_color(p.border)
        .flex()
        .items_center()
        .gap(px(12.0))
        .cursor(CursorStyle::PointingHand)
        .hover(move |s| s.bg(hover))
        .on_click(move |_, w, _| {
            let mut ui = toggle.borrow_mut();
            if !ui.open.remove(&key) {
                ui.open.insert(key.clone());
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
                .child(div().text_size(px(13.0)).font_weight(FontWeight::MEDIUM).text_color(p.text).child(title))
                .child(div().text_size(px(11.5)).text_color(p.subtext).child(subtitle)),
        );
    (open, row)
}

fn eurux_card(core: &Core, shared: &Shared, ui: &Rc<RefCell<Ui>>, p: &Palette) -> Div {
    let cfg = core.engine.config();
    let status = core.engine.status();
    let sensors = &core.cooling.temps;
    let sensor_names: Vec<String> = sensors.iter().map(|t| format!("{} · {}", t.chip, t.label)).collect();
    let mut card = card(p).child(card_title(
        "ROG EURUX fans",
        "Controlled by Coolwave (needs EURUX lighting on; keeps running in the background)",
        p,
    ));
    for port in &core.settings.fan_layout {
        let pidx = port.port;
        let rpm = status.eurux_rpm.get(pidx).copied().unwrap_or(0);
        let duty = status.eurux_duty.get(pidx).copied().flatten().map(|d| format!(" · {d}%")).unwrap_or_default();
        let subtitle =
            if status.eurux.state.starts_with("Connected") { format!("{rpm} RPM{duty}") } else { status.eurux.state.clone() };
        let (open, row) = expander(
            format!("p{pidx}"),
            format!("{} ({} fan{})", port.name, port.fans, if port.fans == 1 { "" } else { "s" }),
            subtitle,
            ui,
            p,
        );
        card = card.child(row);
        if !open {
            continue;
        }
        let control = cfg.eurux_fans.get(pidx).cloned().unwrap_or_default();
        let set = {
            let s = shared.clone();
            Rc::new(move |fc: FanControl| {
                lock(&s).engine.update(|c| {
                    if c.eurux_fans.len() <= pidx {
                        c.eurux_fans.resize(pidx + 1, FanControl::Default);
                    }
                    c.eurux_fans[pidx] = fc;
                });
            })
        };
        let mode = match control {
            FanControl::Default => 0u8,
            FanControl::Fixed { .. } => 1,
            FanControl::Curve { .. } => 2,
        };
        let k10 = core.cooling.cpu().or(sensors.first()).map(|t| (t.chip.clone(), t.label.clone()));
        let set_mode = set.clone();
        let mode_pick = choices(
            &format!("eurux-mode-{pidx}"),
            &[(0u8, "Controller default"), (1, "Fixed speed"), (2, "Curve")],
            Some(mode),
            true,
            p,
            move |m, w, _| {
                set_mode(match m {
                    1 => FanControl::Fixed { percent: 60 },
                    2 => {
                        let (chip, label) = k10.clone().unwrap_or_default();
                        FanControl::Curve { chip, label, points: DEFAULT_CURVE.iter().map(|(t, p)| (*t, *p as u8)).collect() }
                    }
                    _ => FanControl::Default,
                });
                w.refresh();
            },
        );
        let mut body = div().pl(px(26.0)).flex().flex_col().child(setting_row("Mode", "", mode_pick, p));
        match control {
            FanControl::Fixed { percent } => {
                let set = set.clone();
                body = body.child(wide_row(
                    "Speed",
                    "",
                    slider(&format!("eurux-fixed-{pidx}"), f32::from(percent), EURUX_MIN_PCT, 100.0, 1.0, format!("{percent}%"), p, move |v, _, _| {
                        set(FanControl::Fixed { percent: v as u8 });
                    }),
                    p,
                ));
            }
            FanControl::Curve { chip, label, points } => {
                let picked = sensors.iter().position(|t| t.chip == chip && t.label == label).unwrap_or(0);
                let live_temp = sensors.get(picked).map(|t| t.celsius);
                let (set_src, src_points, src_list) = (set.clone(), points.clone(), sensors.clone());
                let source = select(&format!("eurux-src-{pidx}"), &sensor_names, picked, p, move |i, w, _| {
                    if let Some(t) = src_list.get(i) {
                        set_src(FanControl::Curve { chip: t.chip.clone(), label: t.label.clone(), points: src_points.clone() });
                    }
                    w.refresh();
                });
                body = body.child(setting_row("Follows temperature", "", source, p));
                let shown: Vec<(f32, f32)> = points.iter().map(|(t, p)| (*t, f32::from(*p))).collect();
                let live = live_temp.map(|t| (t, curve_at(&shown, t)));
                let (set_curve, chip2, label2) = (set.clone(), chip.clone(), label.clone());
                let edit = Rc::new(move |pts: Vec<(f32, f32)>| {
                    set_curve(FanControl::Curve {
                        chip: chip2.clone(),
                        label: label2.clone(),
                        points: pts.iter().map(|(t, p)| (*t, p.round() as u8)).collect(),
                    });
                });
                body = body.child(div().py(px(8.0)).child(curve_graph(
                    &format!("eurux-curve-{pidx}"),
                    &shown,
                    live,
                    EURUX_MIN_PCT,
                    false,
                    p,
                    edit,
                )));
            }
            FanControl::Default => {}
        }
        card = card.child(body);
    }
    card
}

/// The duty a curve gives at `temp`, as the chip works it out: flat before the first point, a line
/// between points, 100% after the last.
fn curve_at(points: &[(f32, f32)], temp: f32) -> f32 {
    let Some(first) = points.first() else { return 0.0 };
    if temp <= first.0 {
        return first.1;
    }
    for pair in points.windows(2) {
        let ((t0, p0), (t1, p1)) = (pair[0], pair[1]);
        if temp <= t1 {
            return if t1 > t0 { p0 + (p1 - p0) * (temp - t0) / (t1 - t0) } else { p1 };
        }
    }
    100.0
}

/// The third tile: how many header fans spin on Linux; on Windows, where the headers can't be
/// read, the graphics card's temperature.
fn third_tile(core: &Core, spinning: usize, p: &Palette) -> Div {
    if cfg!(windows) {
        let gpu = core.cooling.temps.iter().find(|t| t.chip == "nvidia").map(|t| t.celsius);
        return stat_tile("GPU", &gpu.map_or("—".into(), |c| format!("{c:.0} °C")), p);
    }
    stat_tile("Header fans spinning", &spinning.to_string(), p)
}

/// Windows can't drive the motherboard's fan headers without a kernel driver.
#[cfg(windows)]
fn headers_card(_core: &Core, _shared: &Shared, _ui: &Rc<RefCell<Ui>>, p: &Palette) -> Div {
    card(p).child(card_title("Motherboard fan headers", "", p)).child(notice_banner(
        "Motherboard fan headers and the AIO pump follow the fan curves set in the BIOS.",
        false,
        p,
    ))
}

#[cfg(target_os = "linux")]
fn headers_card(core: &Core, shared: &Shared, ui: &Rc<RefCell<Ui>>, p: &Palette) -> Div {
    let mut card = card(p).child(card_title("Motherboard fan headers", "Curves stored in the fan chip", p));
    let Some(chip) = core.cooling.chip.clone() else {
        return card.child(notice_banner("Fan controller driver not loaded (modprobe nct6775)", false, p));
    };
    if !core.cooling.fanctl {
        card = card.child(notice_banner("Read-only until the fan helper is installed (run install.sh)", false, p));
    }
    let _ = chip;
    let temps = &core.cooling.chip_temps;
    let source_names: Vec<String> = temps.iter().map(|(i, l, _)| format!("{l} (temp{i})")).collect();
    for ch in core.cooling.channels.iter().filter(|ch| !ch.curve.is_empty()) {
        let idx = ch.index;
        let rpm = ch.rpm.filter(|r| *r > 0).map(|r| format!("{r} RPM")).unwrap_or_else(|| "not connected".into());
        let title = if idx == PUMP_HEADER { format!("Header {idx} · AIO pump") } else { format!("Header {idx}") };
        let (open, row) =
            expander(format!("h{idx}"), title, format!("{rpm} · {:.0}% · {}", pct(ch.pwm), mode_name(ch.mode)), ui, p);
        card = card.child(row);
        if !open {
            continue;
        }
        let floor = if idx == PUMP_HEADER { PUMP_MIN_PCT } else { 0.0 };
        let saved: Vec<(f32, f32)> = ch.curve.iter().map(|c| (c.temp_c, pct(c.pwm).max(floor))).collect();
        let draft = ui.borrow().drafts.get(&idx).cloned().unwrap_or_else(|| {
            let mut d = saved.clone();
            if let Some(last) = d.last_mut() {
                last.1 = 100.0;
            }
            d
        });
        let source = ui.borrow().sources.get(&idx).copied().or(ch.temp_source);
        let picked = temps.iter().position(|(i, _, _)| Some(*i) == source).unwrap_or(0);
        let live_temp = temps.iter().find(|(i, _, _)| Some(*i) == ch.temp_source).map_or(0.0, |t| t.2);

        let edit_ui = ui.clone();
        let edit = Rc::new(move |pts: Vec<(f32, f32)>| {
            edit_ui.borrow_mut().drafts.insert(idx, pts);
        });
        let graph_id = format!("header-{idx}");
        let graph = curve_graph(&graph_id, &draft, Some((live_temp, pct(ch.pwm))), floor, true, p, edit);

        let mut presets = div().flex().items_center().gap(px(6.0));
        for (name, pts) in PRESETS {
            let preset_ui = ui.clone();
            let pts: Vec<(f32, f32)> = pts.iter().map(|(t, v)| (*t, v.max(floor))).collect();
            presets = presets.child(button(
                SharedString::from(format!("preset-{idx}-{name}")),
                name,
                BtnKind::Secondary,
                true,
                p,
                move |w, _| {
                    preset_ui.borrow_mut().drafts.insert(idx, pts.clone());
                    w.refresh();
                },
            ));
        }
        let src_ui = ui.clone();
        let src_list: Vec<u32> = temps.iter().map(|(i, _, _)| *i).collect();
        let source_pick = select(&format!("header-src-{idx}"), &source_names, picked, p, move |i, w, _| {
            if let Some(src) = src_list.get(i) {
                src_ui.borrow_mut().sources.insert(idx, *src);
            }
            w.refresh();
        });
        let (s, apply_points, apply_src) = (shared.clone(), draft.clone(), temps.get(picked).map(|t| t.0));
        let apply = button(SharedString::from(format!("apply-{idx}")), "Apply curve", BtnKind::Primary, core.cooling.fanctl, p, move |_, _| {
            let mut args = vec!["curve".to_string(), idx.to_string()];
            args.extend(apply_points.iter().map(|(t, p)| format!("{}:{}", t.round() as u32, to_pwm(*p))));
            run_fanctl(&s, args, format!("Header {idx}: curve applied"));
            if let Some(src) = apply_src {
                run_fanctl(&s, vec!["source".into(), idx.to_string(), src.to_string()], format!("Header {idx}: temperature source set"));
            }
        });
        let s = shared.clone();
        let full = button(SharedString::from(format!("full-{idx}")), "Full speed", BtnKind::Secondary, core.cooling.fanctl, p, move |_, _| {
            run_fanctl(&s, vec!["full".into(), idx.to_string()], format!("Header {idx}: full speed"));
        });
        let reset_ui = ui.clone();
        let changed = draft != saved;
        let reset = button(SharedString::from(format!("reset-{idx}")), "Undo changes", BtnKind::Ghost, changed, p, move |w, _| {
            reset_ui.borrow_mut().drafts.remove(&idx);
            w.refresh();
        });
        card = card.child(
            div()
                .pl(px(26.0))
                .flex()
                .flex_col()
                .child(div().py(px(8.0)).child(graph))
                .child(setting_row("Presets", "", presets, p))
                .child(setting_row("Follows temperature", "", source_pick, p))
                .child(setting_row(
                    "Write to fan controller",
                    "Stored in the chip — keeps working without Coolwave until reboot",
                    div().flex().items_center().gap(px(8.0)).child(reset).child(full).child(apply),
                    p,
                )),
        );
    }
    card
}

fn temps_card(core: &Core, p: &Palette) -> Div {
    let mut card = card(p).child(card_title("Temperatures", "Every sensor the system reports", p));
    // Windows reads only the graphics card's temperature itself; the rest comes from HWiNFO.
    if cfg!(windows) && !core.cooling.temps.iter().any(|t| t.chip == "hwinfo") {
        card = card.child(notice_banner(
            "CPU, coolant and motherboard temperatures need HWiNFO running with Shared Memory Support turned on.",
            false,
            p,
        ));
    }
    if core.cooling.temps.is_empty() {
        return card.child(hint("No temperature sensors found.", p));
    }
    let mut grid = div().w_full().flex().flex_wrap().gap(px(8.0));
    for t in &core.cooling.temps {
        let color = if t.celsius >= 85.0 {
            p.red
        } else if t.celsius >= 70.0 {
            p.amber
        } else {
            p.text
        };
        grid = grid.child(
            div()
                .w(px(200.0))
                .px(px(12.0))
                .py(px(9.0))
                .rounded(px(9.0))
                .bg(p.surface0)
                .border_1()
                .border_color(p.border)
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(div().truncate().text_size(px(11.0)).text_color(p.muted).child(format!("{} · {}", t.chip, t.label)))
                .child(div().text_size(px(15.0)).font_weight(FontWeight::MEDIUM).text_color(color).child(format!("{:.1} °C", t.celsius))),
        );
    }
    card.child(grid)
}

/// What a curve point's drag carries: whose graph and which point.
#[derive(Clone)]
struct PointDrag(SharedString, usize);

/// A fan curve on a 0–100 °C by 0–100% grid, its points dragged to change it. `live` is where the
/// fan is now. `last_full` keeps the last point at 100% (the chip's rule); `floor` is the lowest duty.
fn curve_graph(
    id: &str,
    points: &[(f32, f32)],
    live: Option<(f32, f32)>,
    floor: f32,
    last_full: bool,
    p: &Palette,
    on_edit: Rc<dyn Fn(Vec<(f32, f32)>)>,
) -> impl IntoElement {
    const LEFT: f32 = 40.0;
    const BOTTOM: f32 = 24.0;
    const TOP: f32 = 10.0;
    const RIGHT: f32 = 14.0;
    let id = SharedString::from(id.to_owned());
    let pts = points.to_vec();
    let (grid_color, line, accent, live_color) = (p.border, p.accent, p.accent, p.amber);
    let drawn = pts.clone();
    let plot = canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window: &mut Window, _| {
            let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let x = |c: f32| x0 + c.clamp(0.0, 100.0) / 100.0 * w;
            let y = |v: f32| y0 + h - v.clamp(0.0, 100.0) / 100.0 * h;
            for i in 0..=4 {
                let v = i as f32 * 25.0;
                window.paint_quad(fill(Bounds::new(point(px(x0), px(y(v))), gpui_size(w, 1.0)), grid_color));
                window.paint_quad(fill(Bounds::new(point(px(x(v)), px(y0)), gpui_size(1.0, h)), grid_color));
            }
            if let Some(first) = drawn.first() {
                let mut path = PathBuilder::stroke(px(2.5));
                path.move_to(point(px(x(0.0)), px(y(first.1))));
                for &(c, v) in &drawn {
                    path.line_to(point(px(x(c)), px(y(v))));
                }
                path.line_to(point(px(x(100.0)), px(y(100.0))));
                if let Ok(path) = path.build() {
                    window.paint_path(path, line);
                }
            }
            if let Some((c, v)) = live {
                let r = 5.0;
                window.paint_quad(
                    fill(Bounds::new(point(px(x(c) - r), px(y(v) - r)), gpui_size(2.0 * r, 2.0 * r)), live_color)
                        .corner_radii(px(r)),
                );
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();

    let count = pts.len();
    let mut area = div()
        .id(id.clone())
        .absolute()
        .top(px(TOP))
        .left(px(LEFT))
        .right(px(RIGHT))
        .bottom(px(BOTTOM))
        .child(plot);
    for (index, &(c, v)) in pts.iter().enumerate() {
        let fixed = last_full && index + 1 == count;
        area = area.child(
            div().absolute().left(relative(c / 100.0)).top(relative(1.0 - v / 100.0)).w(px(0.0)).h(px(0.0)).child(
                div()
                    .id(SharedString::from(format!("{id}-pt-{index}")))
                    .absolute()
                    .left(px(-7.0))
                    .top(px(-7.0))
                    .size(px(14.0))
                    .rounded_full()
                    .bg(accent)
                    .border_2()
                    .border_color(p.card_bg)
                    .cursor(CursorStyle::PointingHand)
                    .on_drag(PointDrag(id.clone(), index), |_, _, _, cx: &mut App| cx.new(|_| DragGhost))
                    .when(fixed, |d| d.opacity(0.8)),
            ),
        );
    }
    let drag_id = id.clone();
    let edit = on_edit.clone();
    area = area.on_drag_move::<PointDrag>(move |event, window, cx| {
        let PointDrag(owner, index) = event.drag(cx).clone();
        if owner != drag_id {
            return;
        }
        let b = event.bounds;
        let fx = (f32::from(event.event.position.x - b.origin.x) / f32::from(b.size.width).max(1.0)).clamp(0.0, 1.0);
        let fy = (f32::from(event.event.position.y - b.origin.y) / f32::from(b.size.height).max(1.0)).clamp(0.0, 1.0);
        let mut next = pts.clone();
        // A point stays between its neighbours, one degree apart.
        let low = if index == 0 { 0.0 } else { next[index - 1].0 + 1.0 };
        let high = if index + 1 == next.len() { 100.0 } else { next[index + 1].0 - 1.0 };
        let temp = (fx * 100.0).round().clamp(low, high.max(low));
        let mut duty = ((1.0 - fy) * 100.0).round().clamp(floor, 100.0);
        if last_full && index + 1 == next.len() {
            duty = 100.0;
        }
        next[index] = (temp, duty);
        edit(next);
        window.refresh();
    });

    // Axis words around the plot.
    let mut graph = div().relative().w_full().h(px(210.0)).rounded(px(9.0)).bg(p.well_bg).border_1().border_color(p.border);
    for i in 0..=4 {
        let v = i as f32 * 25.0;
        graph = graph.child(
            div()
                .absolute()
                .left(px(4.0))
                .top(px(TOP - 7.0 + (1.0 - v / 100.0) * (210.0 - TOP - BOTTOM)))
                .text_size(px(10.0))
                .text_color(p.muted)
                .child(format!("{v:.0}%")),
        );
    }
    let mut labels = div().absolute().left(px(LEFT)).right(px(RIGHT)).bottom(px(4.0)).h(px(14.0));
    for i in 0..=4 {
        let v = i as f32 * 25.0;
        labels = labels.child(
            div().absolute().left(relative(v / 100.0)).child(
                div().absolute().left(px(-12.0)).text_size(px(10.0)).text_color(p.muted).child(format!("{v:.0}°C")),
            ),
        );
    }
    let readout = div()
        .absolute()
        .top(px(8.0))
        .right(px(16.0))
        .flex()
        .gap(px(10.0))
        .text_size(px(10.5))
        .text_color(p.subtext)
        .children(points.iter().map(|(t, v)| div().child(format!("{t:.0}° {v:.0}%"))));
    graph.child(area).child(labels).child(readout)
}

fn gpui_size(w: f32, h: f32) -> coolwave_gpui::gpui::Size<Pixels> {
    coolwave_gpui::gpui::size(px(w), px(h))
}
