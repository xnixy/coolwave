//! Controls GPUI doesn't have: a slider, a dropdown, a color picker. Each is drawn in the window's
//! look and answers through a closure.

use crate::popover::{self, Align};
use crate::theme::Palette;
use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Bounds, Context, CursorStyle, Div, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Pixels, Render, Rgba, SharedString, Stateful, StatefulInteractiveElement, Styled, Window, canvas, div,
    linear_color_stop, linear_gradient, px, relative, rgb,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// What a slider's drag carries: which slider.
#[derive(Clone)]
pub struct SliderDrag(pub SharedString);

/// The nothing drawn under the pointer while a slider is dragged.
pub struct DragGhost;

impl Render for DragGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// Where along `bounds` the pointer is, 0 to 1.
fn along(bounds: Bounds<Pixels>, x: Pixels) -> f32 {
    let width = f32::from(bounds.size.width).max(1.0);
    ((f32::from(x) - f32::from(bounds.origin.x)) / width).clamp(0.0, 1.0)
}

/// A slider from `min` to `max`, rounded to `step`. `on_change` hears each new value while it is
/// dragged or clicked. `label` is shown on its right.
#[allow(clippy::too_many_arguments)]
pub fn slider(
    id: &str,
    value: f32,
    min: f32,
    max: f32,
    step: f32,
    label: String,
    p: &Palette,
    on_change: impl Fn(f32, &mut Window, &mut App) + 'static,
) -> Div {
    let frac = if max > min { ((value - min) / (max - min)).clamp(0.0, 1.0) } else { 0.0 };
    let pick = Rc::new(move |at: f32| {
        let v = min + at * (max - min);
        if step > 0.0 { ((v / step).round() * step).clamp(min, max) } else { v }
    });
    let on_change = Rc::new(on_change);
    track(id, frac, p.accent, None, p, move |at, window, cx| on_change(pick(at), window, cx))
        .w_full()
        .flex_1()
        .into_row(label, p)
}

trait IntoRow {
    fn into_row(self, label: String, p: &Palette) -> Div;
}

impl IntoRow for Stateful<Div> {
    fn into_row(self, label: String, p: &Palette) -> Div {
        div().w_full().flex().items_center().gap(px(12.0)).child(self).when(!label.is_empty(), |d| {
            d.child(
                div()
                    .flex_shrink_0()
                    .min_w(px(52.0))
                    .text_right()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.subtext)
                    .child(label),
            )
        })
    }
}

/// The bare track of a slider: a rail filled up to `frac`, a knob, and `on_at` with where along it
/// (0 to 1) a click or a drag is. `rail` is drawn in place of the plain rail when given.
fn track(
    id: &str,
    frac: f32,
    fill: Rgba,
    rail: Option<Div>,
    p: &Palette,
    on_at: impl Fn(f32, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let id = SharedString::from(id.to_owned());
    let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let on_at = Rc::new(on_at);
    let plain = rail.is_none();
    let rail = rail.unwrap_or_else(|| div().bg(p.surface1));
    let knob = if p.is_dark { rgb(0xf2f4f8) } else { rgb(0xffffff) };
    let seen = bounds.clone();
    let (down_at, down_bounds) = (on_at.clone(), bounds.clone());
    let drag_id = id.clone();
    div()
        .id(id.clone())
        .relative()
        .h(px(22.0))
        .min_w(px(80.0))
        .cursor(CursorStyle::PointingHand)
        .child(
            canvas(move |b, _, _| seen.set(b), |_, _, _, _| {})
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
        )
        .child(rail.absolute().left_0().right_0().top(px(8.0)).h(px(6.0)).rounded_full())
        .when(plain, |d| {
            d.child(div().absolute().left_0().top(px(8.0)).h(px(6.0)).w(relative(frac)).rounded_full().bg(fill))
        })
        .child(
            div().absolute().top_0().left(relative(frac)).w(px(0.0)).h_full().child(
                div()
                    .absolute()
                    .top(px(2.0))
                    .left(px(-9.0))
                    .size(px(18.0))
                    .rounded_full()
                    .bg(knob)
                    .border_1()
                    .border_color(p.border_strong)
                    .shadow_sm(),
            ),
        )
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            down_at(along(down_bounds.get(), event.position.x), window, cx);
            window.refresh();
        })
        .on_drag(SliderDrag(id), |_, _, _, cx| cx.new(|_| DragGhost))
        .on_drag_move::<SliderDrag>(move |event, window, cx| {
            if event.drag(cx).0 == drag_id {
                on_at(along(event.bounds, event.event.position.x), window, cx);
                window.refresh();
            }
        })
}

/// A dropdown: the picked option's name, and the list under it when clicked.
pub fn select(
    id: &str,
    options: &[String],
    picked: usize,
    p: &Palette,
    on_pick: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> Div {
    let open = popover::is_open(id);
    let name = options.get(picked).cloned().unwrap_or_default();
    let toggle_id = id.to_owned();
    let hover = p.hover_bg;
    let trigger = div()
        .id(SharedString::from(format!("{id}-trigger")))
        .relative()
        .h(px(30.0))
        .min_w(px(180.0))
        .max_w(px(320.0))
        .px(px(10.0))
        .rounded(px(7.0))
        .bg(if open { p.surface1 } else { p.surface0 })
        .border_1()
        .border_color(if open { p.accent } else { p.border_strong })
        .cursor(CursorStyle::PointingHand)
        .hover(move |s| s.bg(hover))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .on_click(move |_, window, _| popover::toggle(&toggle_id, window))
        .child(div().min_w_0().truncate().text_size(px(12.5)).text_color(p.text).child(name))
        .child(div().flex_shrink_0().text_size(px(10.0)).text_color(p.subtext).child("▼"))
        .child(popover::anchor(id));
    if open {
        let on_pick = Rc::new(on_pick);
        let mut list = menu_panel(p).id(SharedString::from(format!("{id}-list"))).max_h(px(340.0)).overflow_y_scroll();
        for (index, option) in options.iter().enumerate() {
            let on_pick = on_pick.clone();
            list = list.child(menu_item(
                SharedString::from(format!("{id}-opt-{index}")),
                option,
                index == picked,
                p,
                move |window, cx| {
                    on_pick(index, window, cx);
                    popover::close(window);
                },
            ));
        }
        popover::show(id, Align::Left, list);
    }
    div().child(trigger)
}

/// The panel a popover's list sits in.
pub fn menu_panel(p: &Palette) -> Div {
    div()
        .min_w(px(200.0))
        .p(px(4.0))
        .rounded(px(9.0))
        .bg(p.modal_bg)
        .border_1()
        .border_color(p.border_strong)
        .shadow_lg()
        .flex()
        .flex_col()
        .gap(px(1.0))
}

/// One line of a popover's list. `checked` marks the current one.
pub fn menu_item(
    id: SharedString,
    label: &str,
    checked: bool,
    p: &Palette,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let hover = p.hover_bg;
    div()
        .id(id)
        .flex_shrink_0()
        .h(px(28.0))
        .px(px(10.0))
        .rounded(px(6.0))
        .cursor(CursorStyle::PointingHand)
        .hover(move |s| s.bg(hover))
        .when(checked, |d| d.bg(p.accent_bg))
        .flex()
        .items_center()
        .gap(px(8.0))
        .text_size(px(12.5))
        .text_color(p.text)
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(div().w(px(12.0)).text_color(p.accent).child(if checked { "✓" } else { "" }))
        .child(label.to_owned())
}

// ------------------------------------------------------------------ color

/// Colors offered at the top of the picker.
const PRESETS: [u32; 14] = [
    0xffffff, 0xff0000, 0xff4d00, 0xff9900, 0xffe600, 0x7dff00, 0x00ff40, 0x00ffc8, 0x00c8ff, 0x0050ff, 0x5a00ff,
    0xb400ff, 0xff00c8, 0xff0064,
];

thread_local! {
    /// The hue each picker had last, kept while its color has none (white, grey, black).
    static HUES: RefCell<HashMap<String, f32>> = RefCell::new(HashMap::new());
}

/// Hue (0..360), saturation and value (0..1) of an RGB color.
pub fn to_hsv([r, g, b]: [u8; 3]) -> (f32, f32, f32) {
    let (r, g, b) = (f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, if max == 0.0 { 0.0 } else { d / max }, max)
}

/// The RGB color of a hue (0..360), saturation and value (0..1).
pub fn from_hsv(h: f32, s: f32, v: f32) -> [u8; 3] {
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h.rem_euclid(360.0) / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let byte = |f: f32| ((f + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    [byte(r), byte(g), byte(b)]
}

fn rgba_of([r, g, b]: [u8; 3]) -> Rgba {
    rgb((u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b))
}

/// A swatch of `color`; clicked, a picker under it with preset colors and hue, saturation and
/// brightness sliders.
pub fn color_button(
    id: &str,
    color: [u8; 3],
    p: &Palette,
    on_change: impl Fn([u8; 3], &mut Window, &mut App) + 'static,
) -> Div {
    let open = popover::is_open(id);
    let toggle_id = id.to_owned();
    let swatch = div()
        .id(SharedString::from(format!("{id}-swatch")))
        .relative()
        .flex_shrink_0()
        .w(px(40.0))
        .h(px(26.0))
        .p(px(3.0))
        .rounded(px(7.0))
        .bg(p.surface0)
        .border_1()
        .border_color(if open { p.accent } else { p.border_strong })
        .cursor(CursorStyle::PointingHand)
        .on_click(move |_, window, _| popover::toggle(&toggle_id, window))
        .child(div().size_full().rounded(px(4.0)).bg(rgba_of(color)))
        .child(popover::anchor(id));
    if open {
        popover::show(id, Align::Right, picker(id, color, p, Rc::new(on_change)));
    }
    div().child(swatch)
}

fn picker(id: &str, color: [u8; 3], p: &Palette, on_change: Rc<dyn Fn([u8; 3], &mut Window, &mut App)>) -> Stateful<Div> {
    let (h, s, v) = to_hsv(color);
    let key = id.to_owned();
    let hue = if s > 0.0 && v > 0.0 {
        HUES.with(|hues| hues.borrow_mut().insert(key.clone(), h));
        h
    } else {
        HUES.with(|hues| hues.borrow().get(&key).copied()).unwrap_or(0.0)
    };

    let mut presets = div().flex().flex_wrap().gap(px(6.0));
    for (index, preset) in PRESETS.iter().enumerate() {
        let c = [(preset >> 16) as u8, (preset >> 8) as u8, *preset as u8];
        let on_change = on_change.clone();
        let picked = c == color;
        presets = presets.child(
            div()
                .id(SharedString::from(format!("{id}-preset-{index}")))
                .size(px(22.0))
                .rounded_full()
                .bg(rgba_of(c))
                .border_2()
                .border_color(if picked { p.accent } else { p.border_strong })
                .cursor(CursorStyle::PointingHand)
                .on_click(move |_, window, cx| {
                    on_change(c, window, cx);
                    window.refresh();
                }),
        );
    }

    // The hue rail: the six sides of the color wheel, each a gradient.
    let mut hues = div().flex();
    for k in 0..6 {
        let from = rgba_of(from_hsv(k as f32 * 60.0, 1.0, 1.0));
        let to = rgba_of(from_hsv((k + 1) as f32 * 60.0, 1.0, 1.0));
        hues = hues.child(
            div().flex_1().h_full().bg(linear_gradient(90.0, linear_color_stop(from, 0.0), linear_color_stop(to, 1.0))),
        );
    }
    let gradient = |a: [u8; 3], b: [u8; 3]| {
        div().bg(linear_gradient(90.0, linear_color_stop(rgba_of(a), 0.0), linear_color_stop(rgba_of(b), 1.0)))
    };
    let (ch, cs, cv) = (on_change.clone(), on_change.clone(), on_change.clone());
    let key_h = key.clone();
    let hue_track = track(&format!("{id}-hue"), hue / 360.0, p.accent, Some(hues.overflow_hidden()), p, move |at, w, cx| {
        let h = at * 359.0;
        HUES.with(|hues| hues.borrow_mut().insert(key_h.clone(), h));
        ch(from_hsv(h, s.max(if s == 0.0 { 1.0 } else { 0.0 }), v.max(if v == 0.0 { 1.0 } else { 0.0 })), w, cx)
    });
    let sat_track = track(
        &format!("{id}-sat"),
        s,
        p.accent,
        Some(gradient(from_hsv(hue, 0.0, v.max(0.2)), from_hsv(hue, 1.0, v.max(0.2)))),
        p,
        move |at, w, cx| cs(from_hsv(hue, at, v), w, cx),
    );
    let val_track = track(
        &format!("{id}-val"),
        v,
        p.accent,
        Some(gradient([0, 0, 0], from_hsv(hue, s, 1.0))),
        p,
        move |at, w, cx| cv(from_hsv(hue, s, at), w, cx),
    );
    let line = |label: &str, control: Stateful<Div>| {
        div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(div().w(px(66.0)).flex_shrink_0().text_size(px(11.5)).text_color(p.subtext).child(label.to_owned()))
            .child(control.flex_1())
    };
    let [r, g, b] = color;
    div()
        .id(SharedString::from(format!("{id}-picker")))
        .w(px(280.0))
        .p(px(12.0))
        .rounded(px(10.0))
        .bg(p.modal_bg)
        .border_1()
        .border_color(p.border_strong)
        .shadow_lg()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(div().size(px(30.0)).rounded(px(7.0)).bg(rgba_of(color)).border_1().border_color(p.border_strong))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text)
                        .child(format!("#{r:02X}{g:02X}{b:02X}")),
                ),
        )
        .child(presets)
        .child(line("Hue", hue_track))
        .child(line("Saturation", sat_track))
        .child(line("Brightness", val_track))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsv_round_trips() {
        for c in [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 255], [0, 0, 0], [232, 44, 72], [10, 200, 90]] {
            let (h, s, v) = to_hsv(c);
            let back = from_hsv(h, s, v);
            for i in 0..3 {
                assert!(back[i].abs_diff(c[i]) <= 1, "{c:?} -> {back:?}");
            }
        }
    }
}
