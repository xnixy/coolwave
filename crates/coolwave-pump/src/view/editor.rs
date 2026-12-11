//! The Widgets tab: the screen drawn as it will look, where live readings are dragged into place,
//! resized from a corner and styled from the inspector beside it, with undo. The rules for what a
//! press lands on and how a drag snaps are in `crate::edit`; this draws them and feeds them the
//! pointer, in screen pixels.

use super::show::{bezel, screen_view};
use super::{PumpCore, PumpUi, With, banner, layout_mut};
use crate::edit::{self, Drag, Guide};
use crate::layout::{self, Backdrop, Layout, Style, Widget};
use crate::settings::Source;
use crate::stats::{self, Metric};
use coolwave_gpui::Palette;
use coolwave_gpui::components::{
    BtnKind, button, card, card_title, choices, hint, icon_button, setting_row, toggle_switch, wide_row,
};
use coolwave_gpui::controls::{DragGhost, color_button, select, slider};
use coolwave_gpui::gpui::prelude::FluentBuilder;
use coolwave_gpui::gpui::{
    AnyElement, App, AppContext, Bounds, CursorStyle, Div, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, Pixels, Point, SharedString, StatefulInteractiveElement, Styled, Window,
    canvas, div, px, rgb, rgba,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

const UNDO_LIMIT: usize = 60;
/// How close to the selected widget's corner, in window pixels, grabs the resize handle.
const HANDLE: f32 = 10.0;
/// Slider moves this close together are one step to undo.
const GESTURE: Duration = Duration::from_millis(600);
/// The dashed lines a dragged widget lined up with.
const GUIDE: u32 = 0xff96aa;

/// Which layout is edited: the dashboard's, or the one over the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Canvas {
    #[default]
    Dashboard = 0,
    Picture = 1,
}

/// The editor's state while the window is open.
pub struct Editor {
    canvas: Canvas,
    selected: Option<usize>,
    drag: Option<Drag>,
    guides: Vec<Guide>,
    hover: Option<usize>,
    snap: bool,
    /// Layouts before each change, newest last.
    undo: Vec<(Canvas, Layout)>,
    /// The layout as it was when the drag in progress began.
    gesture: Option<Layout>,
    /// When a slider last changed the layout.
    slide_at: Option<Instant>,
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            canvas: Canvas::default(),
            selected: None,
            drag: None,
            guides: Vec::new(),
            hover: None,
            snap: true,
            undo: Vec::new(),
            gesture: None,
            slide_at: None,
        }
    }
}

impl Editor {
    pub fn switch_canvas(&mut self, canvas: Canvas) {
        if self.canvas != canvas {
            self.selected = None;
        }
        self.canvas = canvas;
        self.drag = None;
        self.gesture = None;
        self.guides.clear();
        self.hover = None;
    }

    fn push_undo(&mut self, canvas: Canvas, before: Layout) {
        self.undo.push((canvas, before));
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
    }
}

type Ui = Rc<RefCell<PumpUi>>;

/// A finished change: one step to undo, saved right away.
fn change(ui: &Ui, with: &With, edit: impl FnOnce(&mut Layout, &mut Editor)) {
    let mut ui = ui.borrow_mut();
    let editor = &mut ui.editor;
    let canvas = editor.canvas;
    let mut edit = Some(edit);
    with(&mut |s| {
        let Some(edit) = edit.take() else {
            return;
        };
        let layout = layout_mut(&mut s.core.settings, canvas);
        let before = layout.clone();
        edit(layout, editor);
        if editor.selected.is_some_and(|index| index >= layout.widgets.len()) {
            editor.selected = None;
        }
        if *layout != before {
            editor.push_undo(canvas, before);
            s.core.persist();
        }
    });
}

/// A change from a slider or a color picker: changes close together are one step to undo, saved
/// once they rest.
fn slide(ui: &Ui, with: &With, edit: impl FnOnce(&mut Layout, Option<usize>)) {
    let mut ui = ui.borrow_mut();
    let editor = &mut ui.editor;
    let canvas = editor.canvas;
    let selected = editor.selected;
    let fresh = editor.slide_at.is_none_or(|at| at.elapsed() > GESTURE);
    editor.slide_at = Some(Instant::now());
    let mut edit = Some(edit);
    with(&mut |s| {
        let Some(edit) = edit.take() else {
            return;
        };
        let layout = layout_mut(&mut s.core.settings, canvas);
        let before = layout.clone();
        edit(layout, selected);
        if *layout != before {
            if fresh {
                editor.push_undo(canvas, before);
            }
            s.persist_later();
        }
    });
}

fn undo(ui: &Ui, with: &With) {
    let mut ui = ui.borrow_mut();
    let editor = &mut ui.editor;
    if editor.gesture.is_some() {
        return;
    }
    let canvas = editor.canvas;
    let Some(index) = editor.undo.iter().rposition(|(on, _)| *on == canvas) else {
        return;
    };
    let (_, previous) = editor.undo.remove(index);
    editor.selected = None;
    let mut previous = Some(previous);
    with(&mut |s| {
        if let Some(previous) = previous.take() {
            *layout_mut(&mut s.core.settings, canvas) = previous;
            s.core.persist();
        }
    });
}

/// Readings in the order they first appear, for laying a screen out again.
fn metrics_of(widgets: &[Widget]) -> Vec<Metric> {
    let mut metrics = Vec::new();
    for widget in widgets {
        if !metrics.contains(&widget.metric) {
            metrics.push(widget.metric);
        }
    }
    metrics
}

pub(super) fn tab(
    pump: &mut PumpCore,
    ui: &Ui,
    with: &With,
    p: &Palette,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let focus = ui.borrow_mut().focus.get_or_insert_with(|| cx.focus_handle()).clone();
    let model = pump.core.model;
    let noun = model.noun();
    let size = model.size();
    let which = ui.borrow().editor.canvas;
    {
        // A widget removed elsewhere (undo, another canvas) is no longer selected.
        let count = layout_mut(&mut pump.core.settings, which).widgets.len();
        let mut ui = ui.borrow_mut();
        if ui.editor.selected.is_some_and(|index| index >= count) {
            ui.editor.selected = None;
        }
    }

    let switch = ui.clone();
    let top = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .text_size(px(12.5))
                .text_color(p.subtext)
                .child(format!("Drag live readings anywhere on the screen. The {noun} follows along.")),
        )
        .child(choices(
            "editor-canvas",
            &[(Canvas::Picture, "On your picture"), (Canvas::Dashboard, "Dashboard")],
            Some(which),
            true,
            p,
            move |canvas, w: &mut Window, _: &mut App| {
                switch.borrow_mut().editor.switch_canvas(canvas);
                w.refresh();
            },
        ));

    let settings = &pump.core.settings;
    let note = match which {
        Canvas::Picture if !settings.stats_on_picture => {
            let with = with.clone();
            Some(banner(
                "Widgets on your picture are off.",
                Some(
                    button("widgets-turn-on", "Turn them on", BtnKind::Primary, true, p, move |w, _| {
                        with(&mut |s| {
                            s.core.settings.stats_on_picture = true;
                            s.core.persist();
                        });
                        w.refresh();
                    })
                    .into_any_element(),
                ),
                p,
            ))
        }
        Canvas::Picture if settings.source != Source::Picture => {
            Some(banner(&format!("The {noun} is not showing your picture right now."), None, p))
        }
        Canvas::Dashboard if settings.source != Source::Dashboard => {
            let with = with.clone();
            Some(banner(
                &format!("The {noun} is not showing the dashboard right now."),
                Some(
                    button("widgets-show-dashboard", "Show it", BtnKind::Primary, !pump.core.busy, p, move |w, _| {
                        with(&mut |s| s.core.show_dashboard());
                        w.refresh();
                    })
                    .into_any_element(),
                ),
                p,
            ))
        }
        _ => None,
    };

    // The screen as large as the window leaves room for.
    let room = f32::from(window.viewport_size().width) - 380.0;
    let (w, h) = if size.wide() {
        let w = room.clamp(480.0, 900.0);
        (w, w * size.h / size.w)
    } else {
        let w = (room - 320.0).clamp(300.0, 440.0);
        (w, w * size.h / size.w)
    };
    // The card hugs the screen, so the inspector fits beside a square one.
    let editor_card = card(p)
        .flex_shrink_0()
        .when(!size.wide(), |d| d.w(px(w + 44.0)))
        .child(div().flex().justify_center().child(bezel(editor_screen(pump, ui, with, p, w, h, focus))))
        .child(toolbar(pump, ui, with, p));

    let mut side = div().flex().flex_col().gap(px(16.0)).child(inspector(pump, ui, with, p));
    if which == Canvas::Dashboard {
        side = side.child(background_card(pump, ui, with, p));
    }
    let library = library_card(pump, ui, with, p);

    let body = if size.wide() {
        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(editor_card)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap(px(16.0))
                    .child(side.flex_1().min_w(px(320.0)))
                    .child(div().flex_1().min_w(px(320.0)).child(library)),
            )
    } else {
        div()
            .flex()
            .flex_wrap()
            .items_start()
            .gap(px(16.0))
            .child(editor_card)
            .child(side.flex_1().min_w(px(300.0)).child(library))
    };

    div().flex().flex_col().gap(px(16.0)).child(top).when_some(note, |d, note| d.child(note)).child(body)
}

/// The editor's screen being dragged on.
struct EditorDrag;

fn to_screen(bounds: Bounds<Pixels>, at: Point<Pixels>, scale: f32) -> (f32, f32) {
    (
        (f32::from(at.x) - f32::from(bounds.origin.x)) / scale,
        (f32::from(at.y) - f32::from(bounds.origin.y)) / scale,
    )
}

/// The screen with the widgets on it, and the outlines, handle and guides of the one being moved.
fn editor_screen(
    pump: &mut PumpCore,
    ui: &Ui,
    with: &With,
    p: &Palette,
    w: f32,
    h: f32,
    focus: FocusHandle,
) -> AnyElement {
    let (which, selected, hover, dragging, guides) = {
        let ui = ui.borrow();
        let e = &ui.editor;
        (e.canvas, e.selected, e.hover, e.drag.is_some(), e.guides.clone())
    };
    let size = pump.core.model.size();
    let scale = w / size.w;
    let screen = screen_view(pump, which, w, h, dragging);
    let layout = Rc::new(layout_mut(&mut pump.core.settings, which).clone());

    // What moves while you drag: guides, the outline under the pointer, the selection and its handle.
    let mut marks = div().absolute().top_0().left_0().size_full();
    for (vertical, at) in &guides {
        let line = div().absolute().bg(rgb(GUIDE));
        marks = marks.child(if *vertical {
            line.left(px(at * scale)).top_0().h_full().w(px(1.0))
        } else {
            line.top(px(at * scale)).left_0().w_full().h(px(1.0))
        });
    }
    let outline = |widget: &Widget, gap: f32| {
        div()
            .absolute()
            .left(px(widget.x * scale - gap))
            .top(px(widget.y * scale - gap))
            .w(px(widget.w * scale + gap * 2.0))
            .h(px(widget.h * scale + gap * 2.0))
            .rounded(px(6.0))
    };
    if let Some(widget) = hover.filter(|index| Some(*index) != selected).and_then(|index| layout.widgets.get(index)) {
        marks = marks.child(outline(widget, 1.0).border_1().border_color(rgba(0xffffff73)));
    }
    if let Some(widget) = selected.and_then(|index| layout.widgets.get(index)) {
        marks = marks.child(outline(widget, 1.0).border_2().border_color(p.accent));
        let (hx, hy) = ((widget.x + widget.w) * scale, (widget.y + widget.h) * scale);
        marks = marks.child(
            div()
                .absolute()
                .left(px(hx - 6.5))
                .top(px(hy - 6.5))
                .size(px(13.0))
                .rounded_full()
                .bg(rgb(0xffffff))
                .border_2()
                .border_color(p.accent),
        );
        if dragging {
            let tag = format!("{:.0}, {:.0}   {:.0} × {:.0}", widget.x, widget.y, widget.w, widget.h);
            marks = marks.child(
                div()
                    .absolute()
                    .left(px(widget.x * scale))
                    .top(px((widget.y * scale - 26.0).max(4.0)))
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(5.0))
                    .bg(rgba(0x000000c7))
                    .text_size(px(11.0))
                    .text_color(rgb(0xffffff))
                    .child(tag),
            );
        }
    }

    let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let seen = bounds.clone();

    let (down_ui, down_with, down_bounds, down_focus) = (ui.clone(), with.clone(), bounds.clone(), focus.clone());
    let on_down = move |event: &coolwave_gpui::gpui::MouseDownEvent, window: &mut Window, cx: &mut App| {
        window.focus(&down_focus, cx);
        let (x, y) = to_screen(down_bounds.get(), event.position, scale);
        let mut ui = down_ui.borrow_mut();
        let editor = &mut ui.editor;
        let canvas = editor.canvas;
        let selected = editor.selected;
        down_with(&mut |s| {
            let layout = layout_mut(&mut s.core.settings, canvas);
            let (picked, drag) = edit::press(layout, selected, x, y, HANDLE / scale);
            editor.selected = picked;
            editor.drag = drag;
            editor.gesture = drag.map(|_| layout.clone());
            editor.guides.clear();
        });
        window.refresh();
    };

    let (move_ui, move_with) = (ui.clone(), with.clone());
    let on_move = move |event: &coolwave_gpui::gpui::DragMoveEvent<EditorDrag>, window: &mut Window, _: &mut App| {
        let mut ui = move_ui.borrow_mut();
        let editor = &mut ui.editor;
        let (Some(drag), Some(index)) = (editor.drag, editor.selected) else {
            return;
        };
        let (x, y) = to_screen(event.bounds, event.event.position, scale);
        let snap = editor.snap && !event.event.modifiers.alt;
        let canvas = editor.canvas;
        move_with(&mut |s| {
            let layout = layout_mut(&mut s.core.settings, canvas);
            editor.guides = edit::drag(layout, index, drag, x, y, snap);
        });
        window.refresh();
    };

    let (end_ui, end_with) = (ui.clone(), with.clone());
    let end = Rc::new(move |window: &mut Window| {
        let mut ui = end_ui.borrow_mut();
        let editor = &mut ui.editor;
        if editor.drag.take().is_none() {
            return;
        }
        editor.guides.clear();
        let canvas = editor.canvas;
        if let Some(before) = editor.gesture.take() {
            end_with(&mut |s| {
                let layout = layout_mut(&mut s.core.settings, canvas);
                if *layout != before {
                    editor.push_undo(canvas, before.clone());
                    s.core.persist();
                }
            });
        }
        window.refresh();
    });
    let end_out = end.clone();

    let (hover_ui, hover_bounds, hover_layout) = (ui.clone(), bounds.clone(), layout.clone());
    let on_hover_move = move |event: &coolwave_gpui::gpui::MouseMoveEvent, window: &mut Window, _: &mut App| {
        let mut ui = hover_ui.borrow_mut();
        if ui.editor.drag.is_some() {
            return;
        }
        let (x, y) = to_screen(hover_bounds.get(), event.position, scale);
        let now = edit::hit(&hover_layout, x, y);
        if now != ui.editor.hover {
            ui.editor.hover = now;
            window.refresh();
        }
    };
    let leave_ui = ui.clone();

    let (key_ui, key_with) = (ui.clone(), with.clone());
    let on_key = move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
        if key(&key_ui, &key_with, event) {
            cx.stop_propagation();
            window.refresh();
        }
    };

    div()
        .id("editor-screen")
        .relative()
        .w(px(w))
        .h(px(h))
        .track_focus(&focus)
        .cursor(if hover.is_some() { CursorStyle::OpenHand } else { CursorStyle::Arrow })
        .child(canvas(move |b, _, _| seen.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
        .child(screen)
        .child(marks)
        .on_mouse_down(MouseButton::Left, on_down)
        .on_mouse_move(on_hover_move)
        .on_hover(move |hovered, window, _| {
            if !*hovered {
                let mut ui = leave_ui.borrow_mut();
                if ui.editor.hover.take().is_some() {
                    window.refresh();
                }
            }
        })
        .on_drag(EditorDrag, |_, _, _, cx| cx.new(|_| DragGhost))
        .on_drag_move::<EditorDrag>(on_move)
        .on_mouse_up(MouseButton::Left, move |_, window, _| end(window))
        .on_mouse_up_out(MouseButton::Left, move |_, window, _| end_out(window))
        .on_key_down(on_key)
        .into_any_element()
}

/// The editor's keys. True when one did something.
fn key(ui: &Ui, with: &With, event: &KeyDownEvent) -> bool {
    let keys = &event.keystroke;
    let ctrl = keys.modifiers.control || keys.modifiers.platform;
    let step = if keys.modifiers.shift { 10.0 } else { 1.0 };
    let selected = ui.borrow().editor.selected;
    match (keys.key.as_str(), selected) {
        ("z", _) if ctrl => undo(ui, with),
        ("escape", Some(_)) => ui.borrow_mut().editor.selected = None,
        ("d", Some(index)) if ctrl => change(ui, with, |layout, editor| {
            if let Some(copy) = edit::duplicate(layout, index) {
                editor.selected = Some(copy);
            }
        }),
        ("delete" | "backspace", Some(index)) => change(ui, with, |layout, editor| {
            layout.widgets.remove(index);
            editor.selected = None;
        }),
        ("left" | "right" | "up" | "down", Some(index)) => {
            let (dx, dy) = match keys.key.as_str() {
                "left" => (-step, 0.0),
                "right" => (step, 0.0),
                "up" => (0.0, -step),
                _ => (0.0, step),
            };
            change(ui, with, |layout, _| edit::nudge(layout, index, dx, dy));
        }
        _ => return false,
    }
    true
}

fn toolbar(pump: &mut PumpCore, ui: &Ui, with: &With, p: &Palette) -> Div {
    let (which, snap, can_undo) = {
        let ui = ui.borrow();
        let e = &ui.editor;
        (e.canvas, e.snap, e.undo.iter().any(|(on, _)| *on == e.canvas))
    };
    let empty = layout_mut(&mut pump.core.settings, which).widgets.is_empty();
    let snap_ui = ui.clone();
    let (undo_ui, undo_with) = (ui.clone(), with.clone());
    let (arrange_ui, arrange_with) = (ui.clone(), with.clone());
    let (clear_ui, clear_with) = (ui.clone(), with.clone());
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .pt(px(12.0))
        .child(toggle_switch("editor-snap", snap, true, p, move |on, w, _| {
            snap_ui.borrow_mut().editor.snap = on;
            w.refresh();
        }))
        .child(div().text_size(px(12.5)).text_color(p.text).mr(px(8.0)).child("Snap"))
        .child(button("editor-undo", "↶ Undo", BtnKind::Secondary, can_undo, p, move |w, _| {
            undo(&undo_ui, &undo_with);
            w.refresh();
        }))
        .child(div().flex_1())
        .child(button("editor-arrange", "Arrange for me", BtnKind::Secondary, !empty, p, move |w, _| {
            change(&arrange_ui, &arrange_with, |layout, editor| {
                let metrics = metrics_of(&layout.widgets);
                *layout = match editor.canvas {
                    Canvas::Dashboard => layout::arrange_dashboard(&metrics, layout.background, layout.size),
                    Canvas::Picture => layout::arrange_band(&metrics, false, layout.size),
                };
                editor.selected = None;
            });
            w.refresh();
        }))
        .child(button("editor-clear", "Remove all", BtnKind::Danger, !empty, p, move |w, _| {
            change(&clear_ui, &clear_with, |layout, editor| {
                layout.widgets.clear();
                editor.selected = None;
            });
            w.refresh();
        }))
}

/// The selected widget's settings, or how the editor works when none is.
fn inspector(pump: &mut PumpCore, ui: &Ui, with: &With, p: &Palette) -> Div {
    let (which, selected) = {
        let ui = ui.borrow();
        (ui.editor.canvas, ui.editor.selected)
    };
    let size = pump.core.model.size();
    let widget = selected.and_then(|index| layout_mut(&mut pump.core.settings, which).widgets.get(index).cloned());
    let (Some(index), Some(widget)) = (selected, widget) else {
        let mut help = card(p).child(card_title("Arrange the screen", "", p));
        for line in [
            "Click a widget to select it, then drag it anywhere.",
            "Drag the white dot in its corner to resize it.",
            "Arrow keys nudge it, Shift moves it further, Delete removes it, Ctrl+Z undoes.",
            "It snaps to the middle, the edges, and other widgets. Hold Alt to place it freely.",
        ] {
            help = help.child(hint(line, p));
        }
        return help;
    };

    let readings = pump.core.stats.readings();
    let value = readings
        .filter(|_| !layout::is_clock(widget.metric))
        .map(|readings| readings.text(widget.metric))
        .unwrap_or_default();
    let header = div()
        .flex()
        .items_start()
        .justify_between()
        .gap(px(12.0))
        .child(card_title(widget.metric.name(), widget.metric.group(), p))
        .child(div().text_size(px(18.0)).font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(value));

    let styles: Vec<(Style, &str)> = Style::ALL.iter().map(|style| (*style, style.name())).collect();
    let (style_ui, style_with) = (ui.clone(), with.clone());
    let style = setting_row(
        "Style",
        "",
        choices("widget-style", &styles, Some(widget.style), true, p, move |style, w: &mut Window, _: &mut App| {
            change(&style_ui, &style_with, |layout, _| {
                let size = layout.size;
                if let Some(widget) = layout.widgets.get_mut(index) {
                    widget.set_style(style, size);
                }
            });
            w.refresh();
        }),
        p,
    );

    let names: Vec<String> =
        stats::ALL.iter().map(|metric| format!("{} · {}", metric.group(), metric.name())).collect();
    let picked = stats::ALL.iter().position(|metric| *metric == widget.metric).unwrap_or(0);
    let (metric_ui, metric_with) = (ui.clone(), with.clone());
    let metric = setting_row(
        "Reading",
        "",
        select("widget-metric", &names, picked, p, move |at, w, _| {
            if let Some(metric) = stats::ALL.get(at).copied() {
                change(&metric_ui, &metric_with, |layout, _| {
                    if let Some(widget) = layout.widgets.get_mut(index) {
                        widget.metric = metric;
                    }
                });
            }
            w.refresh();
        }),
        p,
    );

    let ring = widget.style == Style::Ring;
    let (width_ui, width_with) = (ui.clone(), with.clone());
    let width = wide_row(
        if ring { "Size" } else { "Width" },
        "",
        slider(
            "widget-width",
            widget.w,
            layout::MIN_SIZE,
            size.w,
            1.0,
            format!("{:.0}", widget.w),
            p,
            move |v, w, _| {
                slide(&width_ui, &width_with, |layout, selected| {
                    let size = layout.size;
                    if let Some(widget) = selected.and_then(|index| layout.widgets.get_mut(index)) {
                        edit::set_width(widget, v, size);
                    }
                });
                w.refresh();
            },
        ),
        p,
    );
    let (height_ui, height_with) = (ui.clone(), with.clone());
    let height = wide_row(
        "Height",
        "",
        slider(
            "widget-height",
            widget.h,
            layout::MIN_SIZE,
            size.h,
            1.0,
            format!("{:.0}", widget.h),
            p,
            move |v, w, _| {
                slide(&height_ui, &height_with, |layout, selected| {
                    let size = layout.size;
                    if let Some(widget) = selected.and_then(|index| layout.widgets.get_mut(index)) {
                        edit::set_height(widget, v, size);
                    }
                });
                w.refresh();
            },
        ),
        p,
    );

    let (color_ui, color_with) = (ui.clone(), with.clone());
    let color = setting_row(
        "Color",
        "",
        color_button("widget-color", widget.color, p, move |rgb, w, _| {
            slide(&color_ui, &color_with, |layout, selected| {
                if let Some(widget) = selected.and_then(|index| layout.widgets.get_mut(index)) {
                    widget.color = rgb;
                }
            });
            w.refresh();
        }),
        p,
    );

    let (caption_ui, caption_with) = (ui.clone(), with.clone());
    let caption = setting_row(
        "Show the name",
        "",
        toggle_switch("widget-caption", widget.caption, true, p, move |on, w, _| {
            change(&caption_ui, &caption_with, |layout, _| {
                if let Some(widget) = layout.widgets.get_mut(index) {
                    widget.caption = on;
                }
            });
            w.refresh();
        }),
        p,
    );
    let (backdrop_ui, backdrop_with) = (ui.clone(), with.clone());
    let backdrop = setting_row(
        "Dark backdrop",
        "Keeps it readable over a busy picture.",
        toggle_switch("widget-backdrop", widget.backdrop, true, p, move |on, w, _| {
            change(&backdrop_ui, &backdrop_with, |layout, _| {
                if let Some(widget) = layout.widgets.get_mut(index) {
                    widget.backdrop = on;
                }
            });
            w.refresh();
        }),
        p,
    );

    let act = |id: &'static str, label: &str, kind: BtnKind, edit: fn(&mut Layout, &mut Editor, usize)| {
        let (ui, with) = (ui.clone(), with.clone());
        button(id, label, kind, true, p, move |w, _| {
            change(&ui, &with, |layout, editor| {
                if index < layout.widgets.len() {
                    edit(layout, editor, index);
                }
            });
            w.refresh();
        })
    };
    let buttons = div()
        .flex()
        .flex_wrap()
        .gap(px(6.0))
        .pt(px(10.0))
        .child(act("widget-center", "Center", BtnKind::Secondary, |layout, _, index| {
            let size = layout.size;
            let widget = &mut layout.widgets[index];
            widget.x = (size.w - widget.w) / 2.0;
            widget.y = (size.h - widget.h) / 2.0;
        }))
        .child(act("widget-across", "Center across", BtnKind::Secondary, |layout, _, index| {
            let size = layout.size;
            let widget = &mut layout.widgets[index];
            widget.x = (size.w - widget.w) / 2.0;
        }))
        .child(act("widget-duplicate", "Duplicate", BtnKind::Secondary, |layout, editor, index| {
            if let Some(copy) = edit::duplicate(layout, index) {
                editor.selected = Some(copy);
            }
        }))
        .child(act("widget-front", "Bring to front", BtnKind::Secondary, |layout, editor, index| {
            editor.selected = edit::bring_to_front(layout, index);
        }))
        .child(act("widget-back", "Send to back", BtnKind::Secondary, |layout, editor, index| {
            editor.selected = edit::send_to_back(layout, index);
        }))
        .child(act("widget-remove", "Remove", BtnKind::Danger, |layout, editor, _| {
            if let Some(index) = editor.selected {
                layout.widgets.remove(index);
            }
            editor.selected = None;
        }));

    card(p)
        .child(header)
        .child(style)
        .child(metric)
        .child(width)
        .when(!ring, |d| d.child(height))
        .child(color)
        .child(caption)
        .child(backdrop)
        .child(buttons)
}

/// The dashboard's background style and color.
fn background_card(pump: &mut PumpCore, ui: &Ui, with: &With, p: &Palette) -> Div {
    let background = pump.core.settings.dashboard().background;
    let styles: Vec<(Backdrop, &str)> = Backdrop::ALL.iter().map(|style| (*style, style.name())).collect();
    let (style_ui, style_with) = (ui.clone(), with.clone());
    let (color_ui, color_with) = (ui.clone(), with.clone());
    let (follow_ui, follow_with) = (ui.clone(), with.clone());
    card(p)
        .child(card_title("Background", "", p))
        .child(setting_row(
            "Style",
            "",
            choices("background-style", &styles, Some(background.style), true, p, move |style, w: &mut Window, _: &mut App| {
                change(&style_ui, &style_with, |layout, _| layout.background.style = style);
                w.refresh();
            }),
            p,
        ))
        .when(background.style != Backdrop::Plain, |d| {
            d.child(setting_row(
                "Color",
                "",
                color_button("background-color", background.color, p, move |rgb, w, _| {
                    slide(&color_ui, &color_with, |layout, _| layout.background.color = rgb);
                    w.refresh();
                }),
                p,
            ))
        })
        .child(setting_row(
            "Follow the lighting effect",
            "Plays the effect chosen under Lighting as the background.",
            toggle_switch("background-follow", background.follow_effect, true, p, move |on, w, _| {
                change(&follow_ui, &follow_with, |layout, _| layout.background.follow_effect = on);
                w.refresh();
            }),
            p,
        ))
}

/// Every reading, grouped, with its live value. The + adds it.
fn library_card(pump: &mut PumpCore, ui: &Ui, with: &With, p: &Palette) -> Div {
    let which = ui.borrow().editor.canvas;
    let readings = pump.core.stats.readings();
    let widgets = layout_mut(&mut pump.core.settings, which).widgets.clone();
    let full = widgets.len() >= layout::MAX_WIDGETS;
    let mut list = card(p).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(card_title("Add a reading", "", p))
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(p.subtext)
                    .child(format!("{} of {}", widgets.len(), layout::MAX_WIDGETS)),
            ),
    );
    let mut group = "";
    for metric in stats::ALL {
        if metric.group() != group {
            group = metric.group();
            list = list.child(
                div()
                    .pt(px(10.0))
                    .pb(px(2.0))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.muted)
                    .child(group.to_uppercase()),
            );
        }
        let clock = layout::is_clock(metric);
        let available = clock || readings.as_ref().is_none_or(|readings| readings.has(metric));
        let value = readings
            .as_ref()
            .filter(|_| available && !clock)
            .map(|readings| readings.text(metric))
            .unwrap_or_default();
        let placed = widgets.iter().any(|widget| widget.metric == metric);
        let right: AnyElement = if !available {
            hint(
                match metric.source() {
                    stats::Source::Nvidia => "Needs an NVIDIA card",
                    _ => "Not reported here",
                },
                p,
            )
            .into_any_element()
        } else if full {
            hint("Screen is full", p).into_any_element()
        } else {
            let (ui, with) = (ui.clone(), with.clone());
            icon_button(SharedString::from(format!("add-{}", metric.name())), "+", false, p, move |w, _| {
                change(&ui, &with, |layout, editor| {
                    if layout.widgets.len() >= layout::MAX_WIDGETS {
                        return;
                    }
                    let (cx, cy) = layout.next_spot();
                    let style = match (editor.canvas, layout::is_clock(metric)) {
                        (_, true) | (Canvas::Picture, false) => Style::Text,
                        (Canvas::Dashboard, false) => Style::Tile,
                    };
                    let mut widget = Widget::new(metric, style, cx, cy, layout.size);
                    widget.backdrop = editor.canvas == Canvas::Picture;
                    layout.widgets.push(widget);
                    editor.selected = Some(layout.widgets.len() - 1);
                });
                w.refresh();
            })
            .into_any_element()
        };
        list = list.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .py(px(5.0))
                .border_t_1()
                .border_color(p.border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.5))
                        .text_color(if available { p.text } else { p.muted })
                        .child(metric.name()),
                )
                .child(div().text_size(px(12.0)).text_color(p.subtext).child(value))
                .when(placed, |d| d.child(div().text_size(px(9.0)).text_color(p.accent).child("●")))
                .child(right),
        );
    }
    list
}
