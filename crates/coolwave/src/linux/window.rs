//! The window: Guesthouse's frame (titlebar, sidebar, page) around Coolwave's pages. It draws from the
//! core, locked for the frame, and a click locks it again to change it. GPUI runs for the app's
//! life, connected to the display only while the window is open.

use super::core::{Shared, lock};
use super::{APP_ID, Ask, cooling, lighting, settings_page};
use coolwave_core::effects::Effect;
use coolwave_core::settings::Appearance;
use coolwave_gpui::components::{BtnKind, OnClick, button, icon_button, on};
use coolwave_gpui::controls::{menu_item, menu_panel};
use coolwave_gpui::gpui::{
    self, App, AppContext, Bounds, Context, FontWeight, GraphicalEnvironment, InteractiveElement,
    IntoElement, ParentElement, QuitMode, Render, ScrollHandle, StatefulInteractiveElement, Styled, Task,
    TitlebarOptions, WeakEntity, Window, WindowAppearance, WindowBackgroundAppearance, WindowBounds,
    WindowDecorations, WindowHandle, WindowId, WindowOptions, WindowingModes, WindowingRequest, div, px, size,
};
use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;
use coolwave_gpui::popover::{self, Align};
use coolwave_gpui::shell::{self, Chrome, NavItem, Sidebar, Tab, Titlebar};
use coolwave_gpui::window_buttons::ButtonLayout;
use coolwave_gpui::{AccentColor, BackdropMode, Palette, ThemeFlavor};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

/// How often the window looks for changes the core made and for asks from the tray.
const POLL: Duration = Duration::from_millis(150);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Lighting,
    Cooling,
    Screen(usize),
    Settings,
}

/// The look chosen in Settings, as the theme names it.
pub fn look(appearance: &Appearance) -> (ThemeFlavor, AccentColor, BackdropMode) {
    let flavor = ThemeFlavor::from_id(&appearance.theme).unwrap_or_default();
    let accent = match appearance.accent.as_str() {
        "mauve" => AccentColor::Mauve,
        "lavender" => AccentColor::Lavender,
        _ => AccentColor::Blue,
    };
    let backdrop = match appearance.backdrop.as_str() {
        "subtle" => BackdropMode::Subtle,
        "solid" => BackdropMode::Solid,
        _ => BackdropMode::FrostedGlass,
    };
    (flavor, accent, backdrop)
}

pub struct CoolwaveView {
    shared: Shared,
    page: Page,
    sidebar_open: bool,
    /// Whether the compositor blurs behind a see-through window. Where it doesn't, Frosted Glass and
    /// Subtle draw as Solid.
    blur_offered: bool,
    background: WindowBackgroundAppearance,
    seen: u64,
    scroll: ScrollHandle,
    lighting: Rc<RefCell<lighting::Ui>>,
    cooling: Rc<RefCell<cooling::Ui>>,
    screens: Vec<Rc<RefCell<coolwave_pump::PumpUi>>>,
    /// The view's own tasks: dropped with it, so none outlives the window.
    tasks: Vec<Task<()>>,
}

impl CoolwaveView {
    fn new(shared: Shared, blur_offered: bool, background: WindowBackgroundAppearance) -> Self {
        let count = lock(&shared).screens.len();
        let page = match std::env::var("COOLWAVE_PAGE").as_deref() {
            Ok("cooling") => Page::Cooling,
            Ok("settings") => Page::Settings,
            Ok("pump") if count > 0 => Page::Screen(0),
            Ok("case") if count > 1 => Page::Screen(1),
            _ => Page::Lighting,
        };
        Self {
            shared,
            page,
            sidebar_open: true,
            blur_offered,
            background,
            seen: u64::MAX,
            scroll: ScrollHandle::new(),
            lighting: Rc::default(),
            cooling: Rc::default(),
            screens: (0..count).map(|_| Rc::new(RefCell::new(start_tab()))).collect(),
            tasks: Vec::new(),
        }
    }

    fn palette(&self, appearance: &Appearance, os: WindowAppearance) -> (Palette, BackdropMode) {
        let (flavor, accent, backdrop) = look(appearance);
        let shown = if self.blur_offered { backdrop } else { BackdropMode::Solid };
        (Palette::build(flavor, accent, shown, &Default::default(), os), shown)
    }
}

/// A click that goes to another page.
fn go(view: &WeakEntity<CoolwaveView>, page: Page) -> OnClick {
    let view = view.clone();
    on(move |_, cx| {
        let _ = view.update(cx, |v, cx| {
            if v.page != page {
                v.page = page;
                v.scroll = ScrollHandle::new();
            }
            popover::forget();
            cx.notify();
        });
    })
}

impl Render for CoolwaveView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shared = self.shared.clone();
        let mut core = lock(&shared);
        self.seen = core.revision;
        let (p, backdrop) = self.palette(&core.settings.appearance, window.appearance());
        let background = backdrop.window_background();
        if background != self.background {
            self.background = background;
            window.set_background_appearance(background);
        }
        let me = cx.entity().downgrade();

        // The page, with its tabs and actions for the titlebar.
        let mut tabs = Vec::new();
        let mut actions: Vec<gpui::AnyElement> = Vec::new();
        let content: gpui::AnyElement = match self.page {
            Page::Lighting => {
                let on_now = core.lighting_on();
                let s = shared.clone();
                actions.push(
                    button("tb-lighting", if on_now { "Turn off" } else { "Turn on" }, BtnKind::Secondary, true, &p, move |w, _| {
                        lock(&s).set_lighting(!on_now);
                        w.refresh();
                    })
                    .into_any_element(),
                );
                lighting::page(&mut core, &shared, &self.lighting, &p).into_any_element()
            }
            Page::Cooling => {
                let s = shared.clone();
                actions.push(
                    button("tb-refresh", "Read again", BtnKind::Secondary, true, &p, move |w, _| {
                        lock(&s).read_cooling();
                        w.refresh();
                    })
                    .into_any_element(),
                );
                cooling::page(&mut core, &shared, &self.cooling, &p).into_any_element()
            }
            Page::Settings => settings_page::page(&mut core, &shared, self.blur_offered, &p).into_any_element(),
            Page::Screen(index) => {
                let ui = self.screens[index].clone();
                let tab = ui.borrow().tab;
                for (t, label) in coolwave_pump::PumpTab::ALL {
                    let ui = ui.clone();
                    let view = me.clone();
                    tabs.push(Tab {
                        label,
                        active: tab == t,
                        on_click: on(move |_, cx| {
                            ui.borrow_mut().tab = t;
                            popover::forget();
                            let _ = view.update(cx, |v, cx| {
                                v.scroll = ScrollHandle::new();
                                cx.notify();
                            });
                        }),
                    });
                }
                let s = shared.clone();
                let with: coolwave_pump::With = Rc::new(move |f: &mut dyn FnMut(&mut coolwave_pump::PumpCore)| {
                    let mut core = lock(&s);
                    if let Some(screen) = core.screens.get_mut(index) {
                        f(screen);
                    }
                    core.changed();
                });
                match core.screens.get_mut(index) {
                    Some(screen) => {
                        actions.extend(coolwave_pump::actions(screen, &with, &p));
                        coolwave_pump::page(screen, &ui, with, &p, window, cx)
                    }
                    None => div().into_any_element(),
                }
            }
        };

        // The ··· menu: settings and quitting.
        let menu_id = "app-menu";
        let open = popover::is_open(menu_id);
        actions.push(
            div()
                .relative()
                .child(icon_button("tb-more", "···", open, &p, move |w, _| popover::toggle(menu_id, w)))
                .child(popover::anchor(menu_id))
                .into_any_element(),
        );
        if open {
            let quit_shared = shared.clone();
            let to_settings = go(&me, Page::Settings);
            popover::show(
                menu_id,
                Align::Right,
                menu_panel(&p)
                    .child(menu_item("menu-settings".into(), "Settings", false, &p, move |w, cx| {
                        popover::close(w);
                        to_settings(w, cx);
                    }))
                    .child(menu_item("menu-quit".into(), "Quit Coolwave", false, &p, move |_, cx| {
                        lock(&quit_shared).quitting = true;
                        cx.quit();
                    })),
            );
        }

        let toggle = {
            let view = me.clone();
            on(move |_, cx| {
                let _ = view.update(cx, |v, cx| {
                    v.sidebar_open = !v.sidebar_open;
                    cx.notify();
                });
            })
        };
        let buttons = ButtonLayout::from(cx.button_layout().unwrap_or_else(gpui::WindowButtonLayout::linux_default));
        let chrome = Chrome::of(window, &buttons);
        let r = chrome.corner;
        let titlebar = shell::titlebar(
            Titlebar {
                title: "Coolwave",
                badge: Some(env!("CARGO_PKG_VERSION").to_owned()),
                tabs,
                actions,
                sidebar_open: self.sidebar_open,
                on_toggle_sidebar: toggle,
            },
            &chrome,
            &p,
        );

        let page = div()
            .id("page")
            .track_scroll(&self.scroll)
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .bg(p.main_bg)
            .overflow_y_scroll()
            .overflow_x_hidden()
            .p(px(20.0))
            .child(div().w_full().max_w(px(1100.0)).flex().flex_col().gap(px(14.0)).child(content));
        let page = if r > px(0.) {
            if self.sidebar_open { page.rounded_br(r) } else { page.rounded_b(r) }
        } else {
            page
        };
        let mut body = div().flex_1().min_h_0().w_full().flex().overflow_hidden().relative();
        if self.sidebar_open {
            let side = sidebar(&core, &shared, self.page, &me, &p);
            body = body.child(if r > px(0.) { side.rounded_bl(r) } else { side });
        }
        body = body.child(page);
        if let Some((text, is_error, _)) = core.toast.clone() {
            let s = shared.clone();
            body = body.child(shell::toast(&text, is_error, &p, on(move |w, _| {
                lock(&s).toast = None;
                w.refresh();
            })));
        }
        drop(core);

        let content = div()
            .size_full()
            .flex()
            .flex_col()
            .text_color(p.text)
            .font_weight(FontWeight::NORMAL)
            .child(titlebar)
            .child(body);
        let overlay = shell::popover_layer(window);
        coolwave_gpui::client_frame::framed(content, overlay, &p, window)
    }
}

fn sidebar(
    core: &super::core::Core,
    shared: &Shared,
    page: Page,
    me: &WeakEntity<CoolwaveView>,
    p: &Palette,
) -> gpui::Div {
    let status = core.engine.status();
    let connected = [&status.eurux, &status.aura, &status.gpu, &status.gjallar]
        .iter()
        .filter(|d| d.state.starts_with("Connected"))
        .count();
    let effect = core.engine.config().params.effect;
    let mut items = vec![NavItem {
        id: "lighting",
        tag: "Li",
        title: "Lighting".into(),
        status: if effect == Effect::Off { "Off".into() } else { effect.name().into() },
        dot: if effect == Effect::Off { p.muted } else if connected > 0 { p.green } else { p.amber },
        selected: page == Page::Lighting,
        on_click: go(me, Page::Lighting),
    }];
    let cpu = core.cooling.temps.iter().find(|t| t.chip == "k10temp").map(|t| t.celsius);
    items.push(NavItem {
        id: "cooling",
        tag: "Co",
        title: "Cooling".into(),
        status: cpu.map_or_else(|| "Fans and temperatures".into(), |c| format!("CPU {c:.0} °C")),
        dot: if core.cooling.chip.is_some() { p.green } else { p.muted },
        selected: page == Page::Cooling,
        on_click: go(me, Page::Cooling),
    });
    for (index, screen) in core.screens.iter().enumerate() {
        let (words, health) = screen.health();
        items.push(NavItem {
            id: if index == 0 { "screen-0" } else { "screen-1" },
            tag: if index == 0 { "PS" } else { "CS" },
            title: screen.model().title().into(),
            status: words,
            dot: match health {
                coolwave_pump::Health::Good => p.green,
                coolwave_pump::Health::Warn => p.amber,
                coolwave_pump::Health::Off => p.muted,
            },
            selected: page == Page::Screen(index),
            on_click: go(me, Page::Screen(index)),
        });
    }
    let on_now = effect != Effect::Off;
    let s = shared.clone();
    shell::sidebar(
        Sidebar {
            heading: "DEVICES",
            pill: (connected > 0).then(|| (format!("{connected} connected"), p.green, p.green_bg)),
            items,
            button: Some((
                if on_now { "Turn lighting off".into() } else { "Turn lighting on".into() },
                on(move |w, _| {
                    lock(&s).set_lighting(!on_now);
                    w.refresh();
                }),
            )),
            links: vec![("Settings", page == Page::Settings, go(me, Page::Settings))],
            status: Some(if core.settings.run_in_background {
                ("Runs in background".into(), p.green)
            } else {
                ("Quits on close".into(), p.muted)
            }),
        },
        p,
    )
}

/// Where the app's one window is.
enum Shown {
    /// No window, and no display connection: the GPU context went with it.
    Closed,
    /// Connecting to the display, then opening the window.
    Opening,
    Open(WindowHandle<CoolwaveView>),
    /// The window closed; the display connection is being let go.
    Closing,
}

struct Windows {
    shared: Shared,
    shown: Shown,
    /// Asked to show while the last window was still closing.
    show_after: bool,
}

type State = Rc<RefCell<Windows>>;

/// Runs GPUI until the app ends: one app for the process's life, headless (no display connection,
/// no GPU context) while no window is open, so the app in the tray holds nothing of the window's.
pub fn run(shared: Shared, mut asks: UnboundedReceiver<Ask>) {
    let app = coolwave_gpui::gpui_platform::linux(WindowingModes::all()).with_windowing(WindowingRequest::Headless);
    app.run(move |cx: &mut App| {
        cx.set_quit_mode(QuitMode::Explicit);
        let state: State = Rc::new(RefCell::new(Windows { shared, shown: Shown::Closed, show_after: false }));
        let closed = state.clone();
        cx.on_window_closed(move |cx, id| window_closed(&closed, id, cx)).detach();
        cx.spawn(async move |cx| {
            while let Some(ask) = asks.next().await {
                match ask {
                    Ask::Show => cx.update(|cx| show(&state, cx)),
                    Ask::Quit => {
                        cx.update(|cx| cx.quit());
                        break;
                    }
                }
            }
        })
        .detach();
    });
}

/// Opens the window, or brings it to the front.
fn show(state: &State, cx: &mut App) {
    let mut windows = state.borrow_mut();
    match &windows.shown {
        Shown::Open(handle) => {
            let handle = *handle;
            drop(windows);
            let _ = handle.update(cx, |_, window, _| window.activate_window());
        }
        Shown::Opening => {}
        Shown::Closing => windows.show_after = true,
        Shown::Closed => {
            windows.shown = Shown::Opening;
            let shared = windows.shared.clone();
            drop(windows);
            let connect = cx.request_windowing(WindowingRequest::Windowed(GraphicalEnvironment::detect()));
            let state = state.clone();
            cx.spawn(async move |cx| {
                let connected = connect.await;
                let was_connected = connected.is_ok();
                let opened = match connected {
                    Ok(()) => cx.update(|cx| open(shared.clone(), cx)).await,
                    Err(error) => Err(error),
                };
                cx.update(|cx| match opened {
                    Ok(handle) => {
                        state.borrow_mut().shown = Shown::Open(handle);
                        lock(&shared).window_open = true;
                        cx.activate(true);
                    }
                    Err(error) => {
                        eprintln!("coolwave: the window can't open: {error:#}");
                        state.borrow_mut().shown = Shown::Closing;
                        gone(&state, was_connected, cx);
                    }
                });
            })
            .detach();
        }
    }
}

fn window_closed(state: &State, id: WindowId, cx: &mut App) {
    let ours = matches!(&state.borrow().shown, Shown::Open(handle) if handle.window_id() == id);
    if !ours {
        return;
    }
    state.borrow_mut().shown = Shown::Closing;
    gone(state, true, cx);
}

/// After the window: the app ends, or lets the display go and waits in the tray.
fn gone(state: &State, connected: bool, cx: &mut App) {
    let shared = state.borrow().shared.clone();
    let quit = {
        let mut core = lock(&shared);
        core.window_open = false;
        core.quitting || !core.settings.run_in_background
    };
    popover::forget();
    if quit {
        cx.quit();
        return;
    }
    let headless = connected.then(|| cx.request_windowing(WindowingRequest::Headless));
    let state = state.clone();
    cx.spawn(async move |cx| {
        if let Some(Err(error)) = match headless {
            Some(task) => Some(task.await),
            None => None,
        } {
            eprintln!("coolwave: couldn't let the display go: {error:#}");
        }
        // What the window used (its pages, the GPU driver's buffers) is free now, but the allocator
        // keeps it for the process; hand it back, so the app in the tray is as small as it started.
        #[cfg(target_env = "gnu")]
        // SAFETY: malloc_trim only releases free memory; it can be called at any time.
        unsafe {
            libc::malloc_trim(0);
        }
        let again = {
            let mut windows = state.borrow_mut();
            windows.shown = Shown::Closed;
            std::mem::take(&mut windows.show_after)
        };
        if again {
            cx.update(|cx| show(&state, cx));
        }
    })
    .detach();
}

/// Opens the window, with a task that draws it again when the core changes.
fn open(shared: Shared, cx: &mut App) -> Task<gpui::Result<WindowHandle<CoolwaveView>>> {
    let blur_offered = coolwave_gpui::blur_offered();
    let (_, _, backdrop) = look(&lock(&shared).settings.appearance);
    let background = if blur_offered { backdrop.window_background() } else { WindowBackgroundAppearance::Opaque };
    let bounds = Bounds::centered(None, size(px(1180.0), px(800.0)), cx);
    let opening = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Coolwave".into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            window_background: background,
            window_min_size: Some(size(px(920.0), px(600.0))),
            // The compositor draws no frame: the window draws its own (client_frame.rs).
            window_decorations: Some(WindowDecorations::Client),
            app_id: Some(APP_ID.into()),
            ..Default::default()
        },
        move |window, cx| {
            window.set_window_title("Coolwave");
            let view = cx.new(|_| CoolwaveView::new(shared, blur_offered, background));
            // The titlebar's buttons follow the desktop's layout, which GPUI reads and keeps.
            window.observe_button_layout_changed(|window, _| window.refresh()).detach();
            view.update(cx, |view, cx| {
                // The desktop's light or dark comes from the settings portal after the first
                // frame, and again whenever it changes: the System theme has to draw again then.
                cx.observe_window_appearance(window, |_, window, _| window.refresh()).detach();
                // Changes the core made: the window draws again when its revision moves on. The
                // task is the view's, so it ends with the window.
                let poll = cx.spawn_in(window, async move |this, cx| {
                    loop {
                        cx.background_executor().timer(POLL).await;
                        let alive = this.update_in(cx, |view, window, _| {
                            let revision = lock(&view.shared).revision;
                            if revision != view.seen {
                                window.refresh();
                            }
                        });
                        if alive.is_err() {
                            break;
                        }
                    }
                });
                view.tasks.push(poll);
            });
            view
        },
    );
    cx.spawn(async move |_| opening.await)
}

/// A screen page's first tab: Show, or the one `COOLWAVE_TAB` names (with `COOLWAVE_PAGE`, for
/// looking at a page without clicking to it).
fn start_tab() -> coolwave_pump::PumpUi {
    let mut ui = coolwave_pump::PumpUi::default();
    let wanted = std::env::var("COOLWAVE_TAB").unwrap_or_default();
    if let Some((tab, _)) = coolwave_pump::PumpTab::ALL.into_iter().find(|(_, name)| name.eq_ignore_ascii_case(&wanted)) {
        ui.tab = tab;
    }
    ui
}
