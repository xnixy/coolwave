//! The window's frame of pages, as Guesthouse lays its own out: a 44px titlebar (the sidebar toggle,
//! the app's name, the page's tabs, its actions and the window's buttons) over a 244px sidebar of
//! pages and the page itself.

use crate::components::OnClick;
use crate::popover;
use crate::theme::Palette;
use crate::window_buttons::{ButtonLayout, WindowButton, window_buttons};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, CursorStyle, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, Rgba,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

pub const SIDEBAR_WIDTH: f32 = 244.0;
pub const TITLEBAR_HEIGHT: f32 = 44.0;

/// The window's buttons and corners.
pub struct Chrome<'a> {
    pub buttons: &'a ButtonLayout,
    pub maximized: bool,
    /// The window's corner radius; 0 where the window is square (maximized, tiled).
    pub corner: Pixels,
}

impl<'a> Chrome<'a> {
    pub fn of(window: &Window, buttons: &'a ButtonLayout) -> Self {
        Self { buttons, maximized: window.is_maximized(), corner: crate::client_frame::corner_radius(window) }
    }
}

/// One of the page's tabs in the titlebar.
pub struct Tab {
    pub label: &'static str,
    pub active: bool,
    pub on_click: OnClick,
}

/// What the titlebar shows besides the window's buttons.
pub struct Titlebar {
    pub title: &'static str,
    pub badge: Option<String>,
    pub tabs: Vec<Tab>,
    pub actions: Vec<AnyElement>,
    pub sidebar_open: bool,
    pub on_toggle_sidebar: OnClick,
}

fn side_buttons(side: &[WindowButton], chrome: &Chrome, p: &Palette) -> Option<Div> {
    if side.is_empty() {
        return None;
    }
    // Linux: the buttons act on a click. Windows: they are the window's own caption buttons to its
    // hit test, so Windows presses them, and maximize opens Snap Layouts on hover.
    #[cfg(not(windows))]
    let hook = |button: WindowButton, el: gpui::Stateful<Div>| {
        el.on_click(move |_, window, _| match button {
            WindowButton::Minimize => window.minimize_window(),
            WindowButton::Maximize => window.zoom_window(),
            WindowButton::Close => window.remove_window(),
        })
    };
    #[cfg(windows)]
    let hook = |button: WindowButton, el: gpui::Stateful<Div>| {
        el.window_control_area(match button {
            WindowButton::Minimize => gpui::WindowControlArea::Min,
            WindowButton::Maximize => gpui::WindowControlArea::Max,
            WindowButton::Close => gpui::WindowControlArea::Close,
        })
    };
    Some(window_buttons(side, chrome.maximized, p, &hook))
}

/// The titlebar: over the sidebar the toggle and the name, over the page its tabs and actions.
pub fn titlebar(t: Titlebar, chrome: &Chrome, p: &Palette) -> Div {
    let left_buttons = side_buttons(&chrome.buttons.left, chrome, p);
    let toggle = t.on_toggle_sidebar.clone();
    let hover = p.hover_bg;
    let text = p.text;
    let mut brand = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(
            div().min_w_0().truncate().text_size(px(13.0)).font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(t.title),
        );
    if let Some(badge) = &t.badge {
        brand = brand.child(
            div()
                .px(px(6.0))
                .py(px(1.5))
                .rounded(px(5.0))
                .bg(p.surface0)
                .text_size(px(10.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.subtext)
                .child(badge.clone()),
        );
    }
    let brand = crate::client_frame::drag_to_move(brand);
    let left_row = div()
        .h(px(TITLEBAR_HEIGHT - 1.0))
        .px(px(12.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .children(left_buttons)
        .child(
            div()
                .id("toggle-sidebar")
                .w(px(26.0))
                .h(px(26.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor(CursorStyle::PointingHand)
                .text_size(px(13.0))
                .text_color(p.subtext)
                .hover(move |s| s.bg(hover).text_color(text))
                .on_click(move |_, window, cx| toggle(window, cx))
                .child("◧"),
        )
        .child(brand);
    let left_pane = div()
        .h_full()
        .bg(if t.sidebar_open { p.sidebar_bg } else { p.main_bg })
        .border_b_1()
        .border_color(p.border)
        .flex()
        .flex_col()
        .when(t.sidebar_open, |d| d.w(px(SIDEBAR_WIDTH)).flex_shrink_0().border_r_1())
        .when(chrome.corner > px(0.), |d| d.rounded_tl(chrome.corner))
        .child(left_row);

    let mut top_row = div().w_full().h(px(TITLEBAR_HEIGHT - 1.0)).flex().items_center().pl(px(14.0));
    if !t.tabs.is_empty() {
        let mut strip = div()
            .id("tabs-strip")
            .min_w_0()
            .overflow_x_scroll()
            .h(px(30.0))
            .p(px(3.0))
            .rounded(px(8.0))
            .bg(p.surface0)
            .border_1()
            .border_color(p.border)
            .flex()
            .items_center()
            .gap(px(2.0));
        for tab in t.tabs {
            let on_click = tab.on_click.clone();
            strip = strip.child(
                div()
                    .id(SharedString::from(format!("tab-{}", tab.label)))
                    .flex_shrink_0()
                    .h(px(22.0))
                    .px(px(12.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .cursor(CursorStyle::PointingHand)
                    .text_size(px(12.0))
                    .font_weight(if tab.active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                    .when(tab.active, |d| d.bg(p.card_bg).text_color(p.text))
                    .when(!tab.active, |d| d.text_color(p.subtext).hover(move |s| s.bg(hover).text_color(text)))
                    .on_click(move |_, window, cx| on_click(window, cx))
                    .child(tab.label),
            );
        }
        top_row = top_row.child(strip);
    }
    let mid_drag = crate::client_frame::drag_to_move(div().flex_1().min_w(px(24.0)).h_full());
    let caption = side_buttons(&chrome.buttons.right, chrome, p).map(|d| d.ml(px(10.0)).mr(px(6.0)));
    let right_edge = if caption.is_none() { px(12.0) } else { px(0.0) };
    let actions = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .pr(right_edge)
        .child(div().flex().items_center().gap(px(8.0)).children(t.actions))
        .children(caption);
    top_row = top_row.child(mid_drag).child(actions);

    let main_pane = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .when(chrome.corner > px(0.), |d| d.rounded_tr(chrome.corner))
        .bg(p.main_bg)
        .border_b_1()
        .border_color(p.border)
        .flex()
        .flex_col()
        .child(top_row);
    div().w_full().h(px(TITLEBAR_HEIGHT)).flex_shrink_0().flex().child(left_pane).child(main_pane)
}

/// One page in the sidebar.
pub struct NavItem {
    pub id: &'static str,
    /// Two letters in the square on its left.
    pub tag: &'static str,
    pub title: String,
    pub status: String,
    pub dot: Rgba,
    pub selected: bool,
    pub on_click: OnClick,
}

/// What the sidebar shows.
pub struct Sidebar {
    pub heading: &'static str,
    pub pill: Option<(String, Rgba, Rgba)>,
    pub items: Vec<NavItem>,
    pub button: Option<(String, OnClick)>,
    pub links: Vec<(&'static str, bool, OnClick)>,
    pub status: Option<(String, Rgba)>,
}

/// The sidebar: the pages, and a footer with a button, links and a status.
pub fn sidebar(s: Sidebar, p: &Palette) -> Div {
    let header = div()
        .w_full()
        .px(px(14.0))
        .pt(px(12.0))
        .pb(px(8.0))
        .flex()
        .items_center()
        .justify_between()
        .child(div().text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD).text_color(p.muted).child(s.heading))
        .children(s.pill.map(|(label, fg, bg)| crate::components::pill_badge(&label, fg, bg, false)));

    let mut list = div()
        .id("sidebar-list")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .px(px(10.0))
        .py(px(4.0))
        .flex()
        .flex_col()
        .gap(px(4.0));
    for item in s.items {
        let hover = p.hover_bg;
        let on_click = item.on_click.clone();
        list = list.child(
            div()
                .id(SharedString::from(format!("nav-{}", item.id)))
                .flex_shrink_0()
                .w_full()
                .px(px(10.0))
                .py(px(8.0))
                .rounded(px(9.0))
                .bg(if item.selected { p.accent_bg } else { gpui::rgba(0x00000000) })
                .border_1()
                .border_color(if item.selected { p.accent } else { gpui::rgba(0x00000000) })
                .cursor(CursorStyle::PointingHand)
                .when(!item.selected, |d| d.hover(move |s| s.bg(hover)))
                .on_click(move |_, window, cx| on_click(window, cx))
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_shrink_0()
                        .w(px(30.0))
                        .h(px(30.0))
                        .rounded(px(8.0))
                        .bg(p.surface0)
                        .border_1()
                        .border_color(p.border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(item.tag),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .truncate()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text)
                                .child(item.title),
                        )
                        .child(crate::components::status_dot(&item.status, item.dot, p)),
                ),
        );
    }

    let mut footer = div().w_full().p(px(10.0)).border_t_1().border_color(p.border).flex().flex_col().gap(px(8.0));
    if let Some((label, on_click)) = s.button {
        footer = footer.child(
            div()
                .id("sidebar-button")
                .w_full()
                .h(px(34.0))
                .px(px(12.0))
                .rounded(px(8.0))
                .bg(p.surface0)
                .border_1()
                .border_color(p.border_strong)
                .cursor(CursorStyle::PointingHand)
                .hover(|s| s.opacity(0.9))
                .flex()
                .items_center()
                .gap(px(8.0))
                .on_click(move |_, window, cx| on_click(window, cx))
                .child(div().text_size(px(13.0)).font_weight(FontWeight::MEDIUM).text_color(p.text).child(label)),
        );
    }
    let mut links = div().flex().items_center().gap(px(10.0));
    for (label, active, on_click) in s.links {
        let text = p.text;
        links = links.child(
            div()
                .id(SharedString::from(format!("sidebar-link-{label}")))
                .cursor(CursorStyle::PointingHand)
                .text_size(px(11.5))
                .text_color(if active { p.text } else { p.subtext })
                .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
                .hover(move |s| s.text_color(text))
                .on_click(move |_, window, cx| on_click(window, cx))
                .child(label),
        );
    }
    footer = footer.child(
        div()
            .w_full()
            .px(px(4.0))
            .flex()
            .items_center()
            .justify_between()
            .child(links)
            .children(s.status.map(|(label, color)| crate::components::status_dot(&label, color, p))),
    );

    div()
        .w(px(SIDEBAR_WIDTH))
        .flex_shrink_0()
        .h_full()
        .bg(p.sidebar_bg)
        .border_r_1()
        .border_color(p.border)
        .flex()
        .flex_col()
        .child(header)
        .child(list)
        .child(footer)
}

/// A note in the page's bottom right corner, gone on a click.
pub fn toast(text: &str, is_error: bool, p: &Palette, on_click: OnClick) -> impl IntoElement {
    div()
        .id("toast")
        .absolute()
        .bottom(px(18.0))
        .right(px(18.0))
        .max_w(px(420.0))
        .rounded(px(10.0))
        .bg(if is_error { p.red_bg } else { p.modal_bg })
        .border_1()
        .border_color(if is_error { p.red } else { p.border_strong })
        .shadow_lg()
        .px(px(14.0))
        .py(px(10.0))
        .text_size(px(12.5))
        .text_color(p.text)
        .cursor(CursorStyle::PointingHand)
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(text.to_owned())
}

/// The open popover, over everything: a clear layer the size of the window that closes it on a
/// click, and the popover under its control.
pub fn popover_layer(window: &Window) -> Option<AnyElement> {
    let layer = popover::take()?;
    let size = window.viewport_size();
    let below = layer.under.origin.y + layer.under.size.height + px(6.0);
    let mut place = div().absolute().top(below);
    place = match layer.align {
        popover::Align::Left => place.left(layer.under.origin.x),
        popover::Align::Right => place.right(size.width - (layer.under.origin.x + layer.under.size.width)),
    };
    Some(
        div()
            .id("popover-scrim")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_click(|_, window, _| popover::close(window))
            .child(place.child(div().id("popover").occlude().child(layer.content)))
            .into_any_element(),
    )
}
