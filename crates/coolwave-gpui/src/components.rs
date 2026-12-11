//! The window's pieces, as Guesthouse's window draws them: cards, setting rows, buttons, switches,
//! steppers, pills, banners, and rows of choices. Each takes its colors from a `Palette` and what a
//! click does as a closure, so a page is a function of what it shows.

use crate::theme::Palette;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ClickEvent, CursorStyle, Div, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Rgba, SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div, px,
};

/// What a click does.
pub type OnClick = std::rc::Rc<dyn Fn(&mut Window, &mut App)>;

/// Wraps a closure as an [`OnClick`].
pub fn on(f: impl Fn(&mut Window, &mut App) + 'static) -> OnClick {
    std::rc::Rc::new(f)
}

/// Visual tone for a button.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BtnKind {
    Primary,
    Secondary,
    Danger,
    Ghost,
}

/// A padded surface card.
pub fn card(p: &Palette) -> Div {
    div()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .rounded(px(12.0))
        .bg(p.card_bg)
        .border_1()
        .border_color(p.border)
        .p(px(16.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
}

/// A card's title, with a muted note on the right.
pub fn card_header(title: &str, right: Option<&str>, p: &Palette) -> Div {
    let mut row = div().w_full().flex().items_center().justify_between().gap(px(12.0));
    row = row.child(
        div().text_size(px(13.0)).font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(title.to_string()),
    );
    if let Some(hint) = right {
        row = row.child(div().text_size(px(11.0)).text_color(p.muted).child(hint.to_string()));
    }
    row
}

/// A card's title with an explanation under it.
pub fn card_title(title: &str, description: &str, p: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(div().text_size(px(13.0)).font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(title.to_string()))
        .when(!description.is_empty(), |d| {
            d.child(div().text_size(px(11.5)).text_color(p.subtext).child(description.to_string()))
        })
}

/// A small label over a value, as the overview tiles have them.
pub fn stat_tile(label: &str, value: &str, p: &Palette) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .rounded(px(12.0))
        .bg(p.card_bg)
        .border_1()
        .border_color(p.border)
        .px(px(16.0))
        .py(px(14.0))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(div().text_size(px(11.5)).text_color(p.muted).child(label.to_string()))
        .child(
            div()
                .text_size(px(15.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text)
                .truncate()
                .child(value.to_string()),
        )
}

/// A rounded status pill, with a colored dot.
pub fn pill_badge(label: &str, fg: Rgba, bg: Rgba, with_dot: bool) -> Div {
    let mut row = div().px(px(9.0)).py(px(3.0)).rounded_full().bg(bg).flex().items_center().gap(px(6.0));
    if with_dot {
        row = row.child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(fg));
    }
    row.child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(label.to_string()))
}

/// A dot and a word, for a device's state.
pub fn status_dot(label: &str, color: Rgba, p: &Palette) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .min_w_0()
        .child(div().flex_shrink_0().w(px(6.0)).h(px(6.0)).rounded_full().bg(color))
        .child(div().min_w_0().truncate().text_size(px(11.5)).text_color(p.subtext).child(label.to_string()))
}

/// A setting's row: its title and explanation on the left, its control on the right.
pub fn setting_row(title: &str, subtitle: &str, right: impl IntoElement, p: &Palette) -> Div {
    div()
        .w_full()
        .py(px(8.0))
        .border_t_1()
        .border_color(p.border)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div().text_size(px(13.0)).font_weight(FontWeight::MEDIUM).text_color(p.text).child(title.to_string()),
                )
                .when(!subtitle.is_empty(), |d| {
                    d.child(div().text_size(px(11.5)).text_color(p.subtext).child(subtitle.to_string()))
                }),
        )
        .child(div().flex_shrink_0().flex().items_center().gap(px(8.0)).child(right))
}

/// A row whose control takes the width: a slider, a strip of choices.
pub fn wide_row(title: &str, subtitle: &str, control: impl IntoElement, p: &Palette) -> Div {
    div()
        .w_full()
        .py(px(8.0))
        .border_t_1()
        .border_color(p.border)
        .flex()
        .items_center()
        .gap(px(16.0))
        .child(
            div()
                .w(px(190.0))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div().text_size(px(13.0)).font_weight(FontWeight::MEDIUM).text_color(p.text).child(title.to_string()),
                )
                .when(!subtitle.is_empty(), |d| {
                    d.child(div().text_size(px(11.5)).text_color(p.subtext).child(subtitle.to_string()))
                }),
        )
        .child(div().flex_1().min_w_0().child(control))
}

fn button_colors(kind: BtnKind, enabled: bool, p: &Palette) -> (Rgba, Rgba, Rgba) {
    match (kind, enabled) {
        (_, false) => (p.surface0, p.muted, p.border),
        (BtnKind::Primary, true) => (p.accent, p.on_accent, p.accent),
        (BtnKind::Secondary, true) => (p.surface0, p.text, p.border_strong),
        (BtnKind::Danger, true) => (p.red_bg, p.red, p.red),
        (BtnKind::Ghost, true) => (gpui::rgba(0x00000000), p.subtext, gpui::rgba(0x00000000)),
    }
}

/// A button.
pub fn button(
    id: impl Into<SharedString>,
    label: &str,
    kind: BtnKind,
    enabled: bool,
    p: &Palette,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (bg, fg, border) = button_colors(kind, enabled, p);
    let mut btn = div()
        .id(id.into())
        .flex_shrink_0()
        .h(px(30.0))
        .px(px(11.0))
        .rounded(px(7.0))
        .bg(bg)
        .border_1()
        .border_color(border)
        .flex()
        .items_center()
        .justify_center()
        .whitespace_nowrap()
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(label.to_string());
    if enabled {
        btn = btn
            .cursor(CursorStyle::PointingHand)
            .hover(move |s| s.opacity(0.88))
            .on_click(move |_: &ClickEvent, window, cx| on_click(window, cx));
    }
    btn
}

/// A square button with one glyph in it.
pub fn icon_button(
    id: impl Into<SharedString>,
    glyph: &str,
    active: bool,
    p: &Palette,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let hover = p.hover_bg;
    div()
        .id(id.into())
        .flex_shrink_0()
        .w(px(28.0))
        .h(px(28.0))
        .rounded(px(7.0))
        .bg(if active { p.surface1 } else { p.surface0 })
        .border_1()
        .border_color(p.border)
        .cursor(CursorStyle::PointingHand)
        .hover(move |s| s.bg(hover))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(13.0))
        .text_color(p.text)
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(glyph.to_string())
}

/// An on/off switch.
pub fn toggle_switch(
    id: impl Into<SharedString>,
    checked: bool,
    enabled: bool,
    p: &Palette,
    on_click: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    // A disabled switch keeps its on and off colours, dimmed, so on still reads as on.
    let track_bg = if checked { p.accent } else { p.surface1 };
    let knob_bg = if checked { p.on_accent } else { p.text };
    let mut track = div()
        .id(id.into())
        .flex_shrink_0()
        .w(px(38.0))
        .h(px(22.0))
        .rounded_full()
        .bg(track_bg)
        .p(px(3.0))
        .flex()
        .items_center()
        .when(checked, |d| d.justify_end())
        .child(div().w(px(16.0)).h(px(16.0)).rounded_full().bg(knob_bg))
        .when(!enabled, |d| d.opacity(0.45));
    if enabled {
        track = track.cursor(CursorStyle::PointingHand).on_click(move |_, window, cx| on_click(!checked, window, cx));
    }
    track
}

fn step_button(id: SharedString, glyph: &str, enabled: bool, p: &Palette, on_click: OnClick) -> Stateful<Div> {
    let mut b = div()
        .id(id)
        .w(px(28.0))
        .h(px(28.0))
        .rounded(px(6.0))
        .bg(p.surface0)
        .border_1()
        .border_color(p.border)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(14.0))
        .text_color(if enabled { p.text } else { p.muted })
        .child(glyph.to_string());
    if enabled {
        b = b.cursor(CursorStyle::PointingHand).hover(|s| s.opacity(0.85)).on_click(move |_, window, cx| on_click(window, cx));
    }
    b
}

/// A number with `-` and `+` beside it. Shift steps by `big`.
#[allow(clippy::too_many_arguments)]
pub fn stepper(
    id: &str,
    value: i64,
    min: i64,
    max: i64,
    big: i64,
    unit: &str,
    p: &Palette,
    on_change: impl Fn(i64, &mut Window, &mut App) + 'static,
) -> Div {
    let on_change = std::rc::Rc::new(on_change);
    let step = |sign: i64| {
        let on_change = on_change.clone();
        on(move |window: &mut Window, cx: &mut App| {
            let by = if window.modifiers().shift { big } else { 1 };
            on_change((value + sign * by).clamp(min, max), window, cx);
        })
    };
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(step_button(format!("{id}-dec").into(), "−", value > min, p, step(-1)))
        .child(
            div()
                .min_w(px(52.0))
                .text_center()
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child(format!("{value}{unit}")),
        )
        .child(step_button(format!("{id}-inc").into(), "+", value < max, p, step(1)))
}

/// A strip of choices, one of them picked, as the titlebar's tabs.
pub fn choices<T: Copy + PartialEq + 'static>(
    id: &str,
    options: &[(T, &str)],
    picked: Option<T>,
    enabled: bool,
    p: &Palette,
    on_pick: impl Fn(T, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let on_pick = std::rc::Rc::new(on_pick);
    let mut strip = div()
        .id(SharedString::from(format!("{id}-strip")))
        .flex_shrink_0()
        .h(px(30.0))
        .p(px(3.0))
        .rounded(px(8.0))
        .bg(p.surface0)
        .border_1()
        .border_color(p.border)
        .flex()
        .items_center()
        .gap(px(2.0))
        .when(!enabled, |d| d.opacity(0.5));
    for (index, (value, label)) in options.iter().enumerate() {
        let active = picked == Some(*value);
        let hover = p.hover_bg;
        let text = p.text;
        let mut item = div()
            .id(SharedString::from(format!("{id}-{index}")))
            .flex_shrink_0()
            .h(px(22.0))
            .px(px(10.0))
            .rounded(px(6.0))
            .flex()
            .items_center()
            .text_size(px(12.0))
            .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
            .when(active, |d| d.bg(p.card_bg).text_color(p.text))
            .when(!active, |d| d.text_color(p.subtext))
            .child(label.to_string());
        if enabled && !active {
            let on_pick = on_pick.clone();
            let value = *value;
            item = item
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| s.bg(hover).text_color(text))
                .on_click(move |_, window, cx| on_pick(value, window, cx));
        }
        strip = strip.child(item);
    }
    strip
}

/// Choices that wrap onto more lines: chips, the picked one in the accent.
pub fn chips<T: Copy + PartialEq + 'static>(
    id: &str,
    options: &[(T, String)],
    picked: Option<T>,
    p: &Palette,
    on_pick: impl Fn(T, &mut Window, &mut App) + 'static,
) -> Div {
    let on_pick = std::rc::Rc::new(on_pick);
    let mut grid = div().w_full().flex().flex_wrap().gap(px(6.0));
    for (index, (value, label)) in options.iter().enumerate() {
        let active = picked == Some(*value);
        let hover = p.hover_bg;
        let on_pick = on_pick.clone();
        let value = *value;
        grid = grid.child(
            div()
                .id(SharedString::from(format!("{id}-{index}")))
                .h(px(28.0))
                .px(px(11.0))
                .rounded(px(7.0))
                .border_1()
                .flex()
                .items_center()
                .text_size(px(12.5))
                .cursor(CursorStyle::PointingHand)
                .when(active, |d| {
                    d.bg(p.accent_bg).border_color(p.accent).text_color(p.text).font_weight(FontWeight::SEMIBOLD)
                })
                .when(!active, |d| {
                    d.bg(p.surface0).border_color(p.border).text_color(p.subtext).hover(move |s| s.bg(hover))
                })
                .on_click(move |_, window, cx| on_pick(value, window, cx))
                .child(label.clone()),
        );
    }
    grid
}

/// An inline note: amber for a warning, red for an error.
pub fn notice_banner(message: &str, is_error: bool, p: &Palette) -> Div {
    let (fg, bg) = if is_error { (p.red, p.red_bg) } else { (p.amber, p.amber_bg) };
    div()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .rounded(px(9.0))
        .bg(bg)
        .border_1()
        .border_color(fg)
        .px(px(12.0))
        .py(px(9.0))
        .text_size(px(12.5))
        .text_color(p.text)
        .child(message.to_string())
}

/// Muted small text.
pub fn hint(text: &str, p: &Palette) -> Div {
    div().text_size(px(11.5)).text_color(p.muted).child(text.to_string())
}

/// A page's heading: a title and a line under it.
pub fn page_heading(title: &str, subtitle: &str, right: Option<AnyElement>, p: &Palette) -> Div {
    div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .min_w_0()
                .child(div().text_size(px(18.0)).font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(title.to_string()))
                .when(!subtitle.is_empty(), |d| {
                    d.child(div().text_size(px(12.5)).text_color(p.subtext).child(subtitle.to_string()))
                }),
        )
        .children(right)
}
