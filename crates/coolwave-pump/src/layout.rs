//! Where each reading sits on the screen and how it is drawn. Positions and
//! sizes are in screen pixels: 0 to 720 on both axes on the pump, 0 to 1920
//! across and 0 to 462 down on the case screen.

use crate::stats::Metric;
use serde::{Deserialize, Serialize};

/// A screen's size in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub w: f32,
    pub h: f32,
}

impl Size {
    pub const fn new(w: f32, h: f32) -> Self {
        Self { w, h }
    }

    /// Much wider than tall, like the case screen.
    pub fn wide(self) -> bool {
        self.w >= self.h * 2.0
    }
}

impl Default for Size {
    /// The pump screen, which every layout was made for before the case screen.
    fn default() -> Self {
        Self::new(720.0, 720.0)
    }
}
/// Smallest box a widget can be resized to.
pub const MIN_SIZE: f32 = 48.0;
pub const MAX_WIDGETS: usize = 24;

/// Colors offered in the window. The first is the app's accent.
pub const PALETTE: [[u8; 3]; 10] = [
    [232, 44, 72],
    [255, 106, 61],
    [255, 184, 48],
    [120, 220, 110],
    [46, 214, 190],
    [64, 170, 255],
    [124, 108, 255],
    [214, 92, 255],
    [255, 120, 180],
    [236, 236, 240],
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    /// The name over a large value.
    #[default]
    Text,
    /// A card with a colored edge, and a bar when the reading has a scale.
    Tile,
    /// A round gauge with the value in the middle.
    Ring,
    /// The name and value on one line over a long bar.
    Bar,
}

impl Style {
    pub const ALL: [Style; 4] = [Style::Text, Style::Tile, Style::Ring, Style::Bar];

    pub fn name(self) -> &'static str {
        match self {
            Style::Text => "Text",
            Style::Tile => "Tile",
            Style::Ring => "Gauge",
            Style::Bar => "Bar",
        }
    }

    /// A good starting size for a new widget in this style.
    pub fn default_size(self, metric: Metric) -> (f32, f32) {
        match (self, metric) {
            (Style::Text, Metric::Time) => (420.0, 170.0),
            (Style::Text, Metric::Date) => (360.0, 64.0),
            (Style::Text, _) => (220.0, 120.0),
            (Style::Tile, _) => (310.0, 150.0),
            (Style::Ring, _) => (220.0, 220.0),
            (Style::Bar, _) => (420.0, 96.0),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Widget {
    pub metric: Metric,
    #[serde(default)]
    pub style: Style,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    #[serde(default = "accent")]
    pub color: [u8; 3],
    /// Draw the reading's name, such as "CPU TEMP".
    #[serde(default = "yes")]
    pub caption: bool,
    /// A dark panel behind the widget, so it reads over a busy picture.
    #[serde(default)]
    pub backdrop: bool,
}

fn accent() -> [u8; 3] {
    PALETTE[0]
}

fn yes() -> bool {
    true
}

impl Widget {
    /// A new widget centered on `(cx, cy)`, in the style that suits the reading.
    pub fn new(metric: Metric, style: Style, cx: f32, cy: f32, size: Size) -> Self {
        let (w, h) = style.default_size(metric);
        let mut widget = Self {
            metric,
            style,
            x: cx - w / 2.0,
            y: cy - h / 2.0,
            w,
            h,
            color: accent(),
            caption: !is_clock(metric),
            backdrop: false,
        };
        widget.keep_on_screen(size);
        widget
    }

    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.x + self.w && y >= self.y && y <= self.y + self.h
    }

    /// Change the style, and give a gauge a square box.
    pub fn set_style(&mut self, style: Style, size: Size) {
        self.style = style;
        if style == Style::Ring {
            let side = self.w.min(self.h).max(MIN_SIZE * 2.0);
            let (cx, cy) = self.center();
            self.w = side;
            self.h = side;
            self.x = cx - side / 2.0;
            self.y = cy - side / 2.0;
        }
        self.keep_on_screen(size);
    }

    /// Clamp the size, then slide the box back inside the screen.
    pub fn keep_on_screen(&mut self, size: Size) {
        self.w = self.w.clamp(MIN_SIZE, size.w);
        self.h = self.h.clamp(MIN_SIZE, size.h);
        if self.style == Style::Ring {
            let side = self.w.min(self.h);
            self.w = side;
            self.h = side;
        }
        self.x = self.x.clamp(0.0, size.w - self.w);
        self.y = self.y.clamp(0.0, size.h - self.h);
    }
}

pub fn is_clock(metric: Metric) -> bool {
    matches!(metric, Metric::Time | Metric::Date)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backdrop {
    /// Near-black with a glow in one corner, like the ASUS backgrounds.
    #[default]
    Glow,
    /// A glow in the middle of the screen.
    Spotlight,
    /// Plain near-black.
    Plain,
}

impl Backdrop {
    pub const ALL: [Backdrop; 3] = [Backdrop::Glow, Backdrop::Spotlight, Backdrop::Plain];

    pub fn name(self) -> &'static str {
        match self {
            Backdrop::Glow => "Corner glow",
            Backdrop::Spotlight => "Spotlight",
            Backdrop::Plain => "Plain",
        }
    }
}

/// The dashboard's background. Unused for widgets over a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Background {
    #[serde(default)]
    pub style: Backdrop,
    #[serde(default = "accent")]
    pub color: [u8; 3],
    /// Play the lighting effect as the background while the lights are on.
    #[serde(default)]
    pub follow_effect: bool,
}

impl Default for Background {
    fn default() -> Self {
        Self {
            style: Backdrop::Glow,
            color: accent(),
            follow_effect: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    #[serde(default)]
    pub widgets: Vec<Widget>,
    #[serde(default)]
    pub background: Background,
    /// The screen this layout is for. Not saved: each screen has its own settings file,
    /// and loading it sets this.
    #[serde(skip)]
    pub size: Size,
}

impl Layout {
    /// A free spot near the middle for one more widget, stepped so new ones do not stack exactly.
    pub fn next_spot(&self) -> (f32, f32) {
        let step = (self.widgets.len() % 6) as f32 * 28.0 - 70.0;
        (self.size.w / 2.0 + step, self.size.h / 2.0 + step.min(self.size.h / 6.0))
    }

    /// Move every widget back inside the screen, for a layout loaded for a screen of another size.
    pub fn fit(&mut self, size: Size) {
        self.size = size;
        for widget in &mut self.widgets {
            widget.keep_on_screen(size);
        }
    }
}

/// The dashboard. On the pump, the way earlier versions drew it: the time and
/// date on top, then tiles two to a row, an odd last tile taking the whole row.
/// On a wide screen, the clock on the left and the tiles in rows beside it.
pub fn arrange_dashboard(items: &[Metric], background: Background, size: Size) -> Layout {
    if size.wide() {
        return arrange_wide_dashboard(items, background, size);
    }
    let (screen_w, screen_h) = (size.w, size.h);
    let show_time = items.contains(&Metric::Time);
    let show_date = items.contains(&Metric::Date);
    let tiles: Vec<Metric> = items
        .iter()
        .copied()
        .filter(|metric| !is_clock(*metric))
        .take(8)
        .collect();
    let mut widgets = Vec::new();
    // With both processors' load shown and room to spare, they become two large dials.
    let dials: Vec<Metric> = [Metric::CpuUsage, Metric::GpuUsage]
        .into_iter()
        .filter(|metric| tiles.len() <= 6 && tiles.contains(metric))
        .collect();
    let dials = if dials.len() == 2 { dials } else { Vec::new() };
    let tiles: Vec<Metric> = tiles.into_iter().filter(|metric| !dials.contains(metric)).collect();
    let (time_h, date_h) = if tiles.is_empty() && dials.is_empty() {
        (220.0, 70.0)
    } else if dials.is_empty() {
        (130.0, 50.0)
    } else {
        (104.0, 40.0)
    };
    let clock_h = if show_time { time_h } else { 0.0 } + if show_date { date_h } else { 0.0 };
    let mut y = if tiles.is_empty() && dials.is_empty() {
        (screen_h - clock_h) / 2.0
    } else if dials.is_empty() {
        40.0
    } else {
        28.0
    };
    if show_time {
        widgets.push(clock_widget(Metric::Time, 60.0, y, screen_w - 120.0, time_h, size));
        y += time_h;
    }
    if show_date {
        widgets.push(clock_widget(Metric::Date, 60.0, y, screen_w - 120.0, date_h, size));
        y += date_h;
    }
    y = if clock_h > 0.0 { y + 16.0 } else { 40.0 };
    if !dials.is_empty() {
        let (left, right, bottom, gap) = (40.0, screen_w - 40.0, screen_h - 40.0, 16.0);
        // The tiles under the dials keep at least 100 pixels a row.
        let rows = tiles.len().div_ceil(2) as f32;
        let side = (bottom - y - rows * (100.0 + gap)).min(300.0);
        let column = (right - left - gap) / 2.0;
        for (index, metric) in dials.iter().enumerate() {
            let center = left + column / 2.0 + index as f32 * (column + gap);
            let mut widget = Widget::new(*metric, Style::Ring, center, y + side / 2.0, size);
            (widget.x, widget.y, widget.w, widget.h) = (center - side / 2.0, y, side, side);
            widget.color = group_color(*metric);
            widgets.push(widget);
        }
        y += side + gap;
    }
    if !tiles.is_empty() {
        let (left, right, bottom, gap) = (40.0, screen_w - 40.0, screen_h - 40.0, 16.0);
        let rows = tiles.len().div_ceil(2);
        let tile_h = ((bottom - y - gap * (rows as f32 - 1.0)) / rows as f32).min(170.0);
        let used = tile_h * rows as f32 + gap * (rows as f32 - 1.0);
        let top = y + ((bottom - y) - used) / 2.0;
        for (index, metric) in tiles.iter().enumerate() {
            let (row, column) = (index / 2, index % 2);
            let wide = tiles.len() % 2 == 1 && index == tiles.len() - 1;
            let w = if wide {
                right - left
            } else {
                (right - left - gap) / 2.0
            };
            let mut widget = Widget::new(*metric, Style::Tile, 0.0, 0.0, size);
            widget.x = left + column as f32 * (w + gap);
            widget.y = top + row as f32 * (tile_h + gap);
            widget.w = w;
            widget.h = tile_h.max(MIN_SIZE);
            widget.color = group_color(*metric);
            widget.keep_on_screen(size);
            widgets.push(widget);
        }
    }
    Layout {
        widgets,
        background,
        size,
    }
}

/// A color per part of the computer, so its readings can be found at a glance.
fn group_color(metric: Metric) -> [u8; 3] {
    use Metric::*;
    match metric {
        CpuUsage | CpuClock | CpuTemp | CpuPower => PALETTE[0],
        GpuUsage | GpuClock | GpuTemp | GpuPower | GpuFan | GpuMemory => PALETTE[5],
        MemoryUsage | MemoryUsed | DiskUsage => PALETTE[2],
        DiskRead | DiskWrite | NetDown | NetUp => PALETTE[3],
        PumpSpeed | CoolantTemp | FanSpeed => PALETTE[4],
        Time | Date => PALETTE[0],
    }
}

fn clock_widget(metric: Metric, x: f32, y: f32, w: f32, h: f32, size: Size) -> Widget {
    let mut widget = Widget::new(metric, Style::Text, x + w / 2.0, y + h / 2.0, size);
    (widget.x, widget.y, widget.w, widget.h) = (x, y, w, h);
    widget.caption = false;
    widget.keep_on_screen(size);
    widget
}

/// The dashboard on a wide screen: the time and date in a column on the left,
/// both loads as two dials when there is room, then the tiles in up to two rows.
fn arrange_wide_dashboard(items: &[Metric], background: Background, size: Size) -> Layout {
    let (margin, gap) = (40.0, 20.0);
    let inner_h = size.h - margin * 2.0;
    let right = size.w - margin;
    let show_time = items.contains(&Metric::Time);
    let show_date = items.contains(&Metric::Date);
    let tiles: Vec<Metric> = items
        .iter()
        .copied()
        .filter(|metric| !is_clock(*metric))
        .take(10)
        .collect();
    let mut widgets = Vec::new();
    let mut x = margin;
    if show_time || show_date {
        // With nothing else on the screen the clock takes all of it.
        let column = if tiles.is_empty() { right - margin } else { 560.0 };
        let date_h = if show_time { 80.0 } else { 120.0 };
        let time_h = if show_date { 200.0 } else { 240.0 };
        let total = if show_time { time_h } else { 0.0 } + if show_date { date_h } else { 0.0 };
        let mut y = margin + (inner_h - total) / 2.0;
        if show_time {
            widgets.push(clock_widget(Metric::Time, x, y, column, time_h, size));
            y += time_h;
        }
        if show_date {
            widgets.push(clock_widget(Metric::Date, x, y, column, date_h, size));
        }
        x += column + gap * 2.0;
    }
    let dials: Vec<Metric> = [Metric::CpuUsage, Metric::GpuUsage]
        .into_iter()
        .filter(|metric| tiles.len() <= 6 && tiles.contains(metric))
        .collect();
    let dials = if dials.len() == 2 { dials } else { Vec::new() };
    let tiles: Vec<Metric> = tiles.into_iter().filter(|metric| !dials.contains(metric)).collect();
    for metric in &dials {
        let mut widget = Widget::new(*metric, Style::Ring, 0.0, 0.0, size);
        (widget.x, widget.y, widget.w, widget.h) = (x, margin, inner_h, inner_h);
        widget.color = group_color(*metric);
        widgets.push(widget);
        x += inner_h + gap;
    }
    if !tiles.is_empty() {
        let rows = if tiles.len() > 3 { 2 } else { 1 };
        let per_row = tiles.len().div_ceil(rows);
        let tile_h = ((inner_h - gap * (rows as f32 - 1.0)) / rows as f32).min(200.0);
        let used = tile_h * rows as f32 + gap * (rows as f32 - 1.0);
        let top = margin + (inner_h - used) / 2.0;
        for (row, chunk) in tiles.chunks(per_row).enumerate() {
            // A short last row stretches across, the way the pump's odd tile takes the whole row.
            let w = (right - x - gap * (chunk.len() as f32 - 1.0)) / chunk.len() as f32;
            for (column, metric) in chunk.iter().enumerate() {
                let mut widget = Widget::new(*metric, Style::Tile, 0.0, 0.0, size);
                widget.x = x + column as f32 * (w + gap);
                widget.y = top + row as f32 * (tile_h + gap);
                widget.w = w.max(MIN_SIZE);
                widget.h = tile_h.max(MIN_SIZE);
                widget.color = group_color(*metric);
                widget.keep_on_screen(size);
                widgets.push(widget);
            }
        }
    }
    Layout {
        widgets,
        background,
        size,
    }
}

/// Readings over a picture, the way earlier versions drew the band: three to
/// a row along the top or bottom edge, with the time and date on their own line.
/// On a wide screen it is one row: the time and date first, then the readings.
pub fn arrange_band(items: &[Metric], at_top: bool, size: Size) -> Layout {
    if size.wide() {
        return arrange_wide_band(items, at_top, size);
    }
    let clock: Vec<Metric> = items
        .iter()
        .copied()
        .filter(|metric| is_clock(*metric))
        .collect();
    let readings: Vec<Metric> = items
        .iter()
        .copied()
        .filter(|metric| !is_clock(*metric))
        .take(6)
        .collect();
    let (margin, gap, row_h, clock_h) = (22.0, 10.0, 118.0, 64.0);
    let rows = readings.len().div_ceil(3);
    let height = if clock.is_empty() { 0.0 } else { clock_h + gap }
        + rows as f32 * row_h
        + rows.saturating_sub(1) as f32 * gap;
    let mut y = if at_top {
        margin
    } else {
        size.h - margin - height
    };
    let mut widgets = Vec::new();
    if !clock.is_empty() {
        let w = if clock.len() == 2 { 300.0 } else { 220.0 };
        let total = w * clock.len() as f32 + gap * (clock.len() as f32 - 1.0);
        let mut x = (size.w - total) / 2.0;
        for metric in clock {
            let mut widget = Widget::new(metric, Style::Text, 0.0, 0.0, size);
            (widget.x, widget.y, widget.w, widget.h) = (x, y, w, clock_h);
            widget.backdrop = true;
            widget.keep_on_screen(size);
            widgets.push(widget);
            x += w + gap;
        }
        y += clock_h + gap;
    }
    let cell_w = (size.w - margin * 2.0 - gap * 2.0) / 3.0;
    for (index, metric) in readings.iter().enumerate() {
        let (row, column) = (index / 3, index % 3);
        let in_row = (readings.len() - row * 3).min(3);
        let offset = (3 - in_row) as f32 * (cell_w + gap) / 2.0;
        let mut widget = Widget::new(*metric, Style::Text, 0.0, 0.0, size);
        widget.x = margin + offset + column as f32 * (cell_w + gap);
        widget.y = y + row as f32 * (row_h + gap);
        widget.w = cell_w;
        widget.h = row_h;
        widget.backdrop = true;
        widget.keep_on_screen(size);
        widgets.push(widget);
    }
    Layout {
        widgets,
        background: Background::default(),
        size,
    }
}

fn arrange_wide_band(items: &[Metric], at_top: bool, size: Size) -> Layout {
    let (margin, gap, row_h) = (22.0, 12.0, 118.0);
    let cells: Vec<Metric> = items
        .iter()
        .copied()
        .filter(|metric| is_clock(*metric))
        .chain(items.iter().copied().filter(|metric| !is_clock(*metric)).take(6))
        .collect();
    let count = cells.len().max(1) as f32;
    let cell_w = ((size.w - margin * 2.0 - gap * (count - 1.0)) / count).min(300.0);
    let total = cell_w * count + gap * (count - 1.0);
    let y = if at_top { margin } else { size.h - margin - row_h };
    let mut x = (size.w - total) / 2.0;
    let mut widgets = Vec::new();
    for metric in cells {
        let mut widget = Widget::new(metric, Style::Text, 0.0, 0.0, size);
        (widget.x, widget.y, widget.w, widget.h) = (x, y, cell_w, row_h);
        widget.backdrop = true;
        widget.keep_on_screen(size);
        widgets.push(widget);
        x += cell_w + gap;
    }
    Layout {
        widgets,
        background: Background::default(),
        size,
    }
}

/// Snap distance, in screen pixels.
const SNAP: f32 = 9.0;

/// Lines worth lining up with on one axis: the screen's edges, a margin inside
/// them, and its middle, then other widgets' edges and middles. `vertical` lines
/// are at an x.
pub fn stops(others: &[Widget], vertical: bool, size: Size) -> Vec<f32> {
    let length = if vertical { size.w } else { size.h };
    let mut lines = vec![0.0, 24.0, length / 2.0, length - 24.0, length];
    for widget in others {
        let (start, length) = if vertical {
            (widget.x, widget.w)
        } else {
            (widget.y, widget.h)
        };
        lines.extend([start, start + length / 2.0, start + length]);
    }
    lines
}

/// The shift that lines one of `edges` up with the nearest stop, and that stop.
pub fn snap_axis<const N: usize>(edges: [f32; N], stops: &[f32]) -> (f32, Option<f32>) {
    let mut best: Option<(f32, f32)> = None;
    for edge in edges {
        for stop in stops {
            let shift = stop - edge;
            if shift.abs() <= SNAP && best.is_none_or(|(current, _)| shift.abs() < current.abs()) {
                best = Some((shift, *stop));
            }
        }
    }
    match best {
        Some((shift, stop)) => (shift, Some(stop)),
        None => (0.0, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PUMP: Size = Size::new(720.0, 720.0);
    const CASE: Size = Size::new(1920.0, 462.0);

    #[test]
    fn arranged_widgets_stay_on_screen_and_do_not_overlap() {
        let items = crate::stats::ALL;
        for size in [PUMP, CASE] {
        for count in 0..=items.len() {
            for layout in [
                arrange_dashboard(&items[..count], Background::default(), size),
                arrange_band(&items[..count], false, size),
                arrange_band(&items[..count], true, size),
            ] {
                assert_eq!(layout.size, size);
                for (index, a) in layout.widgets.iter().enumerate() {
                    assert!(a.x >= 0.0 && a.y >= 0.0, "{a:?}");
                    assert!(a.x + a.w <= size.w + 0.01 && a.y + a.h <= size.h + 0.01, "{size:?} {a:?}");
                    for b in &layout.widgets[index + 1..] {
                        let apart = a.x + a.w <= b.x + 0.5
                            || b.x + b.w <= a.x + 0.5
                            || a.y + a.h <= b.y + 0.5
                            || b.y + b.h <= a.y + 0.5;
                        assert!(apart, "{a:?} overlaps {b:?}");
                    }
                }
            }
        }
        }
    }

    #[test]
    fn the_wide_dashboard_puts_the_clock_left_and_keeps_tiles_readable() {
        let layout = arrange_dashboard(&crate::stats::ALL, Background::default(), CASE);
        let time = layout.widgets.iter().find(|widget| widget.metric == Metric::Time).unwrap();
        assert!(time.x < 100.0 && time.w >= 400.0);
        for widget in layout.widgets.iter().filter(|widget| widget.style == Style::Tile) {
            assert!(widget.w >= 150.0 && widget.h >= 150.0, "{widget:?}");
        }
    }

    #[test]
    fn both_loads_become_dials_over_the_tiles() {
        let items = [Metric::Time, Metric::Date, Metric::CpuUsage, Metric::CpuClock, Metric::GpuUsage, Metric::GpuTemp, Metric::MemoryUsage, Metric::NetDown];
        let layout = arrange_dashboard(&items, Background::default(), PUMP);
        let dials: Vec<&Widget> = layout.widgets.iter().filter(|widget| widget.style == Style::Ring).collect();
        assert_eq!(dials.len(), 2);
        assert!(dials.iter().all(|dial| dial.w == dial.h && dial.w >= 200.0));
        assert_ne!(dials[0].color, dials[1].color, "each processor has its own color");
        assert_eq!(layout.widgets.len(), items.len());
        if let Some(path) = std::env::var_os("COOLWAVE_PRINT_LAYOUT") {
            std::fs::write(path, serde_json::to_vec(&layout.widgets).unwrap()).unwrap();
        }
    }

    #[test]
    fn a_gauge_keeps_a_square_box() {
        let mut widget = Widget::new(Metric::CpuUsage, Style::Tile, 360.0, 360.0, PUMP);
        widget.set_style(Style::Ring, PUMP);
        assert_eq!(widget.w, widget.h);
        widget.w = 500.0;
        widget.h = 200.0;
        widget.keep_on_screen(PUMP);
        assert_eq!(widget.w, widget.h);
    }

    #[test]
    fn widgets_dragged_off_the_edge_come_back() {
        for size in [PUMP, CASE] {
            let mut widget = Widget::new(Metric::NetDown, Style::Text, 360.0, 360.0, size);
            widget.x = -80.0;
            widget.y = 900.0;
            widget.keep_on_screen(size);
            assert_eq!(widget.x, 0.0);
            assert_eq!(widget.y, size.h - widget.h);
        }
    }

    #[test]
    fn older_widget_entries_fill_in_defaults() {
        let saved = r#"{"metric":"cpu_temp","x":10,"y":20,"w":200,"h":100}"#;
        let widget: Widget = serde_json::from_str(saved).unwrap();
        assert_eq!(widget.style, Style::Text);
        assert!(widget.caption);
        assert_eq!(widget.color, PALETTE[0]);
    }

    #[test]
    fn snapping_picks_the_closest_line() {
        let (shift, line) = snap_axis([352.0, 400.0], &[0.0, 360.0, 404.0]);
        assert_eq!((shift, line), (4.0, Some(404.0)));
        let (shift, line) = snap_axis([100.0], &[0.0, 360.0]);
        assert_eq!((shift, line), (0.0, None));
    }

    #[test]
    fn the_wide_screen_offers_its_own_middle() {
        assert!(stops(&[], true, CASE).contains(&960.0));
        assert!(stops(&[], false, CASE).contains(&231.0));
    }

    #[test]
    fn other_widgets_offer_their_edges_and_middle() {
        let widget = Widget::new(Metric::CpuUsage, Style::Text, 360.0, 360.0, PUMP);
        let lines = stops(std::slice::from_ref(&widget), true, PUMP);
        assert!(lines.contains(&widget.x));
        assert!(lines.contains(&(widget.x + widget.w / 2.0)));
        assert!(lines.contains(&(widget.x + widget.w)));
    }
}
