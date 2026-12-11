//! The screen pages of Coolwave's window on Linux, drawn with GPUI: what a screen shows (Show),
//! the widget editor (Widgets), the screen's own settings and firmware (Screen), and how the app
//! treats it (Settings). The window owns the sidebar and titlebar; this draws the page under them.
//!
//! `PumpCore` lives in the app's core, which a thread ticks whether or not the window is open.
//! `PumpUi` lives with the window and is gone once it closes. What a click does goes through
//! `With`, which locks the core and hands over the screen's `PumpCore`.

mod editor;
mod images;
mod screen;
mod show;

use crate::engine::Controller;
use crate::layout::Layout;
use crate::model::Model;
use crate::session::Setting;
use crate::settings::{Settings, Source};
use coolwave_gpui::Palette;
use coolwave_gpui::components::{BtnKind, button, card, notice_banner};
use coolwave_gpui::gpui::{
    AnyElement, App, FocusHandle, FontWeight, IntoElement, ParentElement, RenderImage, Styled, Window, div, px,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub use editor::Canvas;

/// What a click does to the screen: run the closure on its `PumpCore`, with the core locked.
pub type With = Rc<dyn Fn(&mut dyn FnMut(&mut PumpCore))>;

/// How the screen is doing, for the dot beside it in the sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    Good,
    Warn,
    Off,
}

/// The page's tabs, in the titlebar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PumpTab {
    #[default]
    Show,
    Widgets,
    Screen,
    Settings,
}

impl PumpTab {
    pub const ALL: [(PumpTab, &'static str); 4] = [
        (PumpTab::Show, "Show"),
        (PumpTab::Widgets, "Widgets"),
        (PumpTab::Screen, "Screen"),
        (PumpTab::Settings, "Settings"),
    ];
}

/// A slider is saved, or sent to the screen, once it rests this long.
const SETTLE: Duration = Duration::from_millis(450);

/// One screen while the app runs: its controller, and the pictures the page draws it with.
pub struct PumpCore {
    core: Controller,
    /// The chosen photo's or video's preview, as the window draws it.
    preview: Option<Arc<RenderImage>>,
    painter: images::Painter,
    /// When a slider last moved the crop, zoom, speed or a widget: saved once it rests.
    persist_at: Option<Instant>,
    /// When the brightness slider last moved: sent once it rests.
    brightness_at: Option<Instant>,
}

impl PumpCore {
    /// Loads the screen's settings and starts talking to it.
    pub fn new(model: Model) -> Self {
        Self {
            core: Controller::new(model, Arc::new(|| {})),
            preview: None,
            painter: images::Painter::default(),
            persist_at: None,
            brightness_at: None,
        }
    }

    pub fn model(&self) -> Model {
        self.core.model
    }

    /// Finished jobs, a new preview, and sliders that came to rest. True when the page changed.
    pub fn tick(&mut self, window_open: bool) -> bool {
        self.core.window_open = window_open;
        let mut changed = self.core.tick();
        // Coolwave owns the tray; drain anything queued for the screen's own.
        while self.core.tray_rx.try_recv().is_ok() {}
        if let Some(preview) = self.core.take_preview() {
            let image = images::decode(&preview.jpeg);
            if let Some(old) = std::mem::replace(&mut self.preview, image) {
                self.painter.retire(old);
            }
            changed = true;
        }
        if self.persist_at.is_some_and(|at| at.elapsed() >= SETTLE) {
            self.persist_at = None;
            self.core.persist();
            changed = true;
        }
        if self.brightness_at.is_some_and(|at| at.elapsed() >= SETTLE) && !self.core.busy {
            self.brightness_at = None;
            self.core.apply_brightness();
            changed = true;
        }
        if !window_open {
            // What the window drew is gone with it.
            self.painter.clear();
        }
        changed
    }

    /// Save once the slider moving now rests.
    fn persist_later(&mut self) {
        self.persist_at = Some(Instant::now());
    }

    /// A few words on how the screen is, and its dot's color.
    pub fn health(&self) -> (String, Health) {
        let core = &self.core;
        let off = core.snapshot.as_ref().is_some_and(|shot| !shot.screen_on);
        if core.asus_running {
            ("ASUS app is open".into(), Health::Warn)
        } else if off {
            ("Screen is off".into(), Health::Warn)
        } else if core.snapshot.is_some() {
            let what = match core.settings.source {
                Source::Picture => core.chosen_name().unwrap_or_else(|| "Connected".into()),
                Source::Dashboard => "Stats dashboard".into(),
                Source::Animation => core.model.own_animation().into(),
            };
            (what, Health::Good)
        } else if core.busy {
            ("Connecting…".into(), Health::Warn)
        } else {
            ("Not connected".into(), Health::Off)
        }
    }

    /// Hand the pictures the window no longer draws back to it, so its GPU memory is freed.
    fn drop_retired(&mut self, window: &mut Window) {
        for image in self.painter.take_retired() {
            let _ = window.drop_image(image);
        }
    }
}

/// The layout a canvas edits.
fn layout_mut(settings: &mut Settings, canvas: Canvas) -> &mut Layout {
    match canvas {
        Canvas::Dashboard => settings.dashboard(),
        Canvas::Picture => settings.picture(),
    }
}

/// What the page remembers while the window is open: the tab, the Show page's open source and the
/// widget editor.
pub struct PumpUi {
    pub tab: PumpTab,
    /// The source whose controls the Show page has open. What the screen shows is `settings.source`.
    show: Option<Source>,
    editor: editor::Editor,
    /// Where a drag on the crop preview began: the pointer, and the pan then.
    crop_start: Option<(f32, f32, f32, f32)>,
    focus: Option<FocusHandle>,
}

impl Default for PumpUi {
    fn default() -> Self {
        Self { tab: PumpTab::Show, show: None, editor: editor::Editor::default(), crop_start: None, focus: None }
    }
}

/// The titlebar's buttons for a screen page.
pub fn actions(screen: &mut PumpCore, with: &With, p: &Palette) -> Vec<AnyElement> {
    let core = &screen.core;
    let mut out = Vec::new();
    if core.snapshot.as_ref().is_some_and(|shot| !shot.screen_on) {
        let with = with.clone();
        out.push(
            button("pump-turn-on", "Turn screen on", BtnKind::Primary, !core.busy, p, move |w, _| {
                with(&mut |s| s.core.apply_setting(Setting::ScreenOn(true)));
                w.refresh();
            })
            .into_any_element(),
        );
    }
    let with = with.clone();
    out.push(
        button("pump-read", "Read again", BtnKind::Secondary, !core.busy, p, move |w, _| {
            with(&mut |s| s.core.refresh());
            w.refresh();
        })
        .into_any_element(),
    );
    out
}

/// The page under the titlebar for one screen, on the tab `ui` has open.
pub fn page(
    screen: &mut PumpCore,
    ui: &Rc<RefCell<PumpUi>>,
    with: With,
    p: &Palette,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    screen.drop_retired(window);
    let tab = ui.borrow().tab;
    let mut page = div().w_full().flex().flex_col().gap(px(16.0)).child(status_line(screen, p));
    if screen.core.firmware_offer.is_some() {
        page = page.child(screen::confirm_firmware(screen, &with, p));
    }
    let body: AnyElement = match tab {
        PumpTab::Show => show::tab(screen, ui, &with, p).into_any_element(),
        PumpTab::Widgets => editor::tab(screen, ui, &with, p, window, cx).into_any_element(),
        PumpTab::Screen => screen::tab(screen, &with, p).into_any_element(),
        PumpTab::Settings => screen::prefs(screen, &with, p).into_any_element(),
    };
    page.child(body).into_any_element()
}

/// The screen's name, and the last thing the app did with it.
fn status_line(screen: &PumpCore, p: &Palette) -> impl IntoElement {
    let core = &screen.core;
    let (words, health) = screen.health();
    let color = match health {
        Health::Good => p.green,
        Health::Warn => p.amber,
        Health::Off => p.muted,
    };
    let mut line = div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .child(div().text_size(px(20.0)).font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(core.model.title()))
        .child(coolwave_gpui::components::pill_badge(&words, color, p.surface0, true));
    if let Some(shot) = &core.snapshot {
        line = line.child(div().text_size(px(11.5)).text_color(p.muted).child(format!("Firmware {}", shot.firmware)));
    }
    let status = if core.status.is_empty() { String::new() } else { core.status.clone() };
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(line)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_size(px(12.0))
                .text_color(p.subtext)
                .when_some(core.busy.then_some(()), |d, _| d.child(div().text_color(p.accent).child("●")))
                .child(div().min_w_0().truncate().child(status)),
        )
}

/// A card for a message with a button, like a banner.
fn banner(text: &str, action: Option<AnyElement>, p: &Palette) -> AnyElement {
    match action {
        None => notice_banner(text, false, p).into_any_element(),
        Some(action) => card(p)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(div().flex_1().text_size(px(12.5)).text_color(p.text).child(text.to_string()))
            .child(action)
            .into_any_element(),
    }
}

use coolwave_gpui::gpui::prelude::FluentBuilder;
