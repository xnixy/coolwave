//! The Show tab: what the screen shows (a photo or video, the stats dashboard, or its own
//! animation) and the controls for each, with the crop drawn over the chosen picture.

use super::images;
use super::{Canvas, PumpCore, PumpTab, PumpUi, With, layout_mut};
use crate::engine::Controller;
use crate::model::Model;
use crate::settings::Source;
use coolwave_gpui::Palette;
use coolwave_gpui::components::{BtnKind, button, card, card_title, choices, hint, setting_row, toggle_switch, wide_row};
use coolwave_gpui::controls::{DragGhost, slider};
use coolwave_gpui::gpui::prelude::FluentBuilder;
use coolwave_gpui::gpui::{
    AnyElement, App, AppContext, CursorStyle, Div, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ObjectFit, ParentElement, PathPromptOptions, SharedString, StatefulInteractiveElement, Styled, StyledImage, Window,
    div, img, px, rgb, rgba,
};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

/// Longest side of the crop preview.
const CROP_SIDE: f32 = 360.0;
/// What an empty screen looks like.
const EMPTY_SCREEN: u32 = 0x16121a;
/// The dark edge around a drawn screen, so it reads as one.
const BEZEL: u32 = 0x08060a;

/// The crop preview being dragged.
struct CropDrag;

/// What a source is called on this screen.
pub(super) fn source_name(model: Model, source: Source) -> &'static str {
    match source {
        Source::Picture => "Photo or video",
        Source::Dashboard => "Stats dashboard",
        Source::Animation => model.own_animation(),
    }
}

pub(super) fn tab(pump: &mut PumpCore, ui: &Rc<RefCell<PumpUi>>, with: &With, p: &Palette) -> Div {
    let model = pump.core.model;
    let noun = model.noun();
    let live = pump.core.settings.source;
    let open = *ui.borrow_mut().show.get_or_insert(live);

    let names: Vec<(Source, String)> = [Source::Picture, Source::Dashboard, Source::Animation]
        .into_iter()
        .map(|source| {
            let name = source_name(model, source);
            (source, if source == live { format!("✓ {name}") } else { name.to_string() })
        })
        .collect();
    let options: Vec<(Source, &str)> = names.iter().map(|(source, name)| (*source, name.as_str())).collect();
    let pick = ui.clone();
    let choose = card(p)
        .child(card_title(
            &format!("What the {noun} shows"),
            "It keeps playing while Coolwave runs in the background. The check marks what is on it now.",
            p,
        ))
        .child(choices("show-source", &options, Some(open), true, p, move |source, w: &mut Window, _: &mut App| {
            pick.borrow_mut().show = Some(source);
            w.refresh();
        }));

    let body = match open {
        Source::Picture => picture_card(pump, ui, with, p),
        Source::Dashboard => dashboard_card(pump, ui, with, p),
        Source::Animation => animation_card(pump, with, p),
    };
    div().flex().flex_col().gap(px(16.0)).child(choose).child(body)
}

/// "On the screen now" in green, or a button to put it there.
fn live_or_button(
    pump: &PumpCore,
    source: Source,
    text: &str,
    with: &With,
    act: fn(&mut Controller),
    p: &Palette,
) -> Div {
    let core = &pump.core;
    let on = core.settings.source == source;
    let mut row = div().flex().items_center().gap(px(12.0));
    if !on || source == Source::Picture {
        let enabled = !core.busy && (source != Source::Picture || core.chosen.is_some());
        let with = with.clone();
        row = row.child(button(SharedString::from(format!("live-{text}")), text, BtnKind::Primary, enabled, p, move |w, _| {
            with(&mut |s| act(&mut s.core));
            w.refresh();
        }));
    }
    if on {
        row = row.child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.green)
                .child(format!("On the {} now", core.model.noun())),
        );
    }
    row
}

/// Opens the Widgets tab on a canvas.
fn edit_widgets(id: &str, ui: &Rc<RefCell<PumpUi>>, canvas: Canvas, p: &Palette) -> AnyElement {
    let ui = ui.clone();
    button(SharedString::from(id.to_string()), "Edit widgets", BtnKind::Secondary, true, p, move |w, _| {
        let mut ui = ui.borrow_mut();
        ui.tab = PumpTab::Widgets;
        ui.editor.switch_canvas(canvas);
        w.refresh();
    })
    .into_any_element()
}

fn picture_card(pump: &mut PumpCore, ui: &Rc<RefCell<PumpUi>>, with: &With, p: &Palette) -> Div {
    let model = pump.core.model;
    let noun = model.noun();
    let show_on = format!("Show on {noun}");
    let core = &pump.core;
    let busy = core.busy;
    let video = core.is_video();
    let has_preview = pump.preview.is_some() && core.source_width > 0;

    let choose_with = with.clone();
    let file = setting_row(
        "File",
        &core.chosen_name().unwrap_or_else(|| "No file chosen".into()),
        button("pick-file", "Choose…", BtnKind::Secondary, !busy, p, move |_, cx| {
            choose_file(&choose_with, cx, "Choose a photo or video", |s, path| {
                if let Some(old) = s.preview.take() {
                    s.painter.retire(old);
                }
                s.core.choose(path);
            })
        }),
        p,
    );

    let zoom_with = with.clone();
    let zoom = wide_row(
        "Zoom",
        "",
        slider("pump-zoom", core.zoom, 1.0, 4.0, 0.05, format!("{:.2}×", core.zoom), p, move |v, w, _| {
            zoom_with(&mut |s| {
                s.core.zoom = v;
                s.persist_later();
            });
            w.refresh();
        }),
        p,
    );

    let speed_with = with.clone();
    let speed = wide_row(
        "Speed",
        "1× matches the video. It changes while the video plays.",
        slider("pump-speed", core.speed, 0.25, 2.0, 0.05, format!("{:.2}×", core.speed), p, move |v, w, _| {
            speed_with(&mut |s| {
                s.core.set_speed(v);
                s.persist_later();
            });
            w.refresh();
        }),
        p,
    );

    let widgets_with = with.clone();
    let on_picture = core.settings.stats_on_picture;
    let widgets = setting_row(
        "Show widgets on the picture",
        "Live readings over it, placed on the Widgets tab.",
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .when(on_picture, |d| d.child(edit_widgets("edit-picture-widgets", ui, Canvas::Picture, p)))
            .child(toggle_switch("stats-on-picture", on_picture, true, p, move |on, w, _| {
                widgets_with(&mut |s| {
                    s.core.settings.stats_on_picture = on;
                    s.core.persist();
                });
                w.refresh();
            })),
        p,
    );

    let mut actions = div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .pt(px(8.0))
        .child(live_or_button(pump, Source::Picture, &show_on, with, |c| c.send_chosen(), p));
    if video {
        let with = with.clone();
        actions = actions.child(button("stop-video", "Stop video", BtnKind::Secondary, true, p, move |w, _| {
            with(&mut |s| s.core.stop_video());
            w.refresh();
        }));
    }
    let reset_with = with.clone();
    actions = actions.child(button("reset-crop", "Reset crop", BtnKind::Secondary, has_preview, p, move |w, _| {
        reset_with(&mut |s| {
            s.core.reset_crop();
            s.core.persist();
        });
        w.refresh();
    }));

    let shape = model.shape();
    card(p)
        .child(card_title("Photo or video", &format!("Any picture, GIF, or short clip, cropped to the {shape} screen."), p))
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .py(px(8.0))
                .child(crop_box(pump, ui, with, p))
                .when(has_preview, |d| d.child(hint("Drag the frame to crop.", p))),
        )
        .child(file)
        .child(zoom)
        .when(video, |d| d.child(speed))
        .child(widgets)
        .child(actions)
        .child(hint(&format!("Crop and zoom apply the next time you press {show_on}."), p))
}

/// The chosen picture with the crop drawn over it. Dragging moves the crop.
fn crop_box(pump: &PumpCore, ui: &Rc<RefCell<PumpUi>>, with: &With, p: &Palette) -> AnyElement {
    let core = &pump.core;
    let (sw, sh) = (core.source_width, core.source_height);
    let Some(preview) = pump.preview.clone().filter(|_| sw > 0 && sh > 0) else {
        let text = if core.loading_preview() { "Loading…" } else { "Choose a photo or video" };
        let busy = core.busy;
        let with = with.clone();
        let hover = p.hover_bg;
        return div()
            .id("crop-empty")
            .w(px(CROP_SIDE))
            .h(px(CROP_SIDE * 0.6))
            .rounded(px(12.0))
            .bg(p.well_bg)
            .border_1()
            .border_color(p.border)
            .cursor(CursorStyle::PointingHand)
            .hover(move |s| s.bg(hover))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(14.0))
            .text_color(p.subtext)
            .child(text)
            .on_click(move |_, _, cx| {
                if !busy {
                    choose_file(&with, cx, "Choose a photo or video", |s, path| s.core.choose(path));
                }
            })
            .into_any_element();
    };
    let aspect = sw as f32 / sh as f32;
    let (w, h) = if aspect >= 1.0 { (CROP_SIDE, CROP_SIDE / aspect) } else { (CROP_SIDE * aspect, CROP_SIDE) };
    let (scale_x, scale_y) = (w / sw as f32, h / sh as f32);
    let (rw, rh, x, y) = core.crop().region(sw, sh);
    let (cx, cy, cw, ch) = (x as f32 * scale_x, y as f32 * scale_y, rw as f32 * scale_x, rh as f32 * scale_y);
    let shade = |left: f32, top: f32, width: f32, height: f32| {
        div()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width.max(0.0)))
            .h(px(height.max(0.0)))
            .bg(rgba(0x0000008c))
    };
    let (pan_x, pan_y) = (core.pan_x, core.pan_y);
    let start = ui.clone();
    let moving = ui.clone();
    let with = with.clone();
    div()
        .id("crop-box")
        .relative()
        .w(px(w))
        .h(px(h))
        .rounded(px(8.0))
        .overflow_hidden()
        .cursor(CursorStyle::OpenHand)
        .child(img(preview).absolute().top_0().left_0().size_full().object_fit(ObjectFit::Fill))
        .child(shade(0.0, 0.0, w, cy))
        .child(shade(0.0, cy + ch, w, h - cy - ch))
        .child(shade(0.0, cy, cx, ch))
        .child(shade(cx + cw, cy, w - cx - cw, ch))
        .child(div().absolute().left(px(cx)).top(px(cy)).w(px(cw)).h(px(ch)).border_2().border_color(rgb(0xffffff)))
        .on_mouse_down(MouseButton::Left, move |event, _, _| {
            start.borrow_mut().crop_start =
                Some((f32::from(event.position.x), f32::from(event.position.y), pan_x, pan_y));
        })
        .on_drag(CropDrag, |_, _, _, cx| cx.new(|_| DragGhost))
        .on_drag_move::<CropDrag>(move |event, window, _| {
            let Some((x0, y0, pan_x0, pan_y0)) = moving.borrow().crop_start else {
                return;
            };
            let dx = f32::from(event.event.position.x) - x0;
            let dy = f32::from(event.event.position.y) - y0;
            with(&mut |s| {
                let (sw, sh) = (s.core.source_width.max(1), s.core.source_height.max(1));
                let (rw, rh, _, _) = s.core.crop().region(sw, sh);
                let max_x = (sw as f32 - rw as f32).max(1.0);
                let max_y = (sh as f32 - rh as f32).max(1.0);
                s.core.pan_x = (pan_x0 + dx / (max_x * scale_x) * 2.0).clamp(-1.0, 1.0);
                s.core.pan_y = (pan_y0 + dy / (max_y * scale_y) * 2.0).clamp(-1.0, 1.0);
                s.persist_later();
            });
            window.refresh();
        })
        .into_any_element()
}

/// Ask for a file, then hand it to `then` with the core locked.
pub(super) fn choose_file(with: &With, cx: &mut App, prompt: &str, then: fn(&mut PumpCore, PathBuf)) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(SharedString::from(prompt.to_string())),
    });
    let with = with.clone();
    cx.spawn(async move |_| {
        if let Ok(Ok(Some(paths))) = paths.await {
            if let Some(path) = paths.into_iter().next() {
                with(&mut |s| then(s, path.clone()));
            }
        }
    })
    .detach();
}

fn dashboard_card(pump: &mut PumpCore, ui: &Rc<RefCell<PumpUi>>, with: &With, p: &Palette) -> Div {
    let model = pump.core.model;
    let size = model.size();
    let w = if size.wide() { 640.0 } else { 300.0 };
    let h = w * size.h / size.w;
    let screen = bezel(screen_view(pump, Canvas::Dashboard, w, h, false));
    let follows = pump.core.settings.dashboard().background.follow_effect;
    card(p)
        .child(card_title(
            "Stats dashboard",
            "Live readings on a dark background. Coolwave redraws it once a second, so it stops updating when Coolwave quits.",
            p,
        ))
        .child(div().flex().py(px(8.0)).child(screen))
        .when(follows, |d| {
            d.child(hint("On the screen, the background plays the lighting effect; it is drawn still here.", p))
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .pt(px(4.0))
                .child(live_or_button(
                    pump,
                    Source::Dashboard,
                    &format!("Show dashboard on {}", model.noun()),
                    with,
                    |c| c.show_dashboard(),
                    p,
                ))
                .child(edit_widgets("edit-dashboard-widgets", ui, Canvas::Dashboard, p)),
        )
}

fn animation_card(pump: &mut PumpCore, with: &With, p: &Palette) -> Div {
    let model = pump.core.model;
    let own = model.own_animation();
    card(p)
        .child(card_title(
            own,
            &format!(
                "The animation stored in the {}. Nothing is sent from this computer, so it keeps playing after Coolwave quits.",
                model.noun()
            ),
            p,
        ))
        .child(live_or_button(pump, Source::Animation, &format!("Show {}", own.to_lowercase()), with, |c| c.show_animation(), p))
}

/// A drawn screen in its dark edge.
pub(super) fn bezel(screen: impl IntoElement) -> Div {
    div().flex_shrink_0().p(px(5.0)).rounded(px(13.0)).bg(rgb(BEZEL)).child(screen)
}

/// What the screen shows for a canvas, `w` by `h`: the background or the cropped picture, and the
/// widgets over it.
pub(super) fn screen_view(pump: &mut PumpCore, canvas: Canvas, w: f32, h: f32, dragging: bool) -> Div {
    let layout = layout_mut(&mut pump.core.settings, canvas).clone();
    let readings = pump.core.stats.readings();
    let mut screen = div().relative().w(px(w)).h(px(h)).rounded(px(8.0)).overflow_hidden().bg(rgb(EMPTY_SCREEN));
    match canvas {
        Canvas::Dashboard => {
            let background = pump.painter.background(layout.background, layout.size);
            screen = screen.child(img(background).absolute().top_0().left_0().size_full().object_fit(ObjectFit::Fill));
        }
        Canvas::Picture => match picture_layer(pump, w, h) {
            Some(picture) => screen = screen.child(picture),
            None => {
                screen = screen.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(14.0))
                        .text_color(rgba(0xffffff73))
                        .child("Your photo or video goes here"),
                )
            }
        },
    }
    let slot = canvas as usize;
    let overlay = pump.painter.overlay(slot, &layout.widgets, readings.as_ref(), layout.size, dragging);
    screen.child(img(overlay).absolute().top_0().left_0().size_full().object_fit(ObjectFit::Fill))
}

/// The chosen picture, cropped the way the screen gets it, filling `w` by `h`.
fn picture_layer(pump: &PumpCore, w: f32, h: f32) -> Option<AnyElement> {
    let preview = pump.preview.clone()?;
    let (sw, sh) = (pump.core.source_width, pump.core.source_height);
    if sw == 0 || sh == 0 {
        return None;
    }
    let (pw, ph) = images::size_of(&preview);
    let (rw, rh, x, y) = pump.core.crop().region(sw, sh);
    // Preview pixels per source pixel, then window pixels per preview pixel.
    let (kx, ky) = (pw / sw as f32, ph / sh as f32);
    let (cx, cy, cw, ch) = (x as f32 * kx, y as f32 * ky, rw as f32 * kx, rh as f32 * ky);
    let (zx, zy) = (w / cw.max(1.0), h / ch.max(1.0));
    Some(
        img(preview)
            .absolute()
            .left(px(-cx * zx))
            .top(px(-cy * zy))
            .w(px(pw * zx))
            .h(px(ph * zy))
            .object_fit(ObjectFit::Fill)
            .into_any_element(),
    )
}
