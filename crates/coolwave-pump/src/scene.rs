//! The lighting effect as an animation made for a screen. The LEDs show each effect as colors
//! along a strip; a screen has room for more, so each effect gets a scene of its own: curtains
//! for Aurora, a pulsing core for Reactor, meteors with tails, a starfield for Twinkle. Every
//! scene reads the same clock, speed, colors and brightness as the LEDs, so its beats land with
//! theirs: the strobe flashes when the fans flash, the comet goes round as the strip's comet runs.
//!
//! Scenes are worked out at half the screen's resolution on a few threads, then smoothed up to
//! the screen. They are mostly soft light on dark, which also keeps the JPEGs small.

use crate::layout::Size;
use coolwave_core::effects::{Effect, Params};
use coolwave_core::engine::EffectFrame;
use coolwave_core::Rgb;
use image::RgbaImage;
use std::f32::consts::{PI, TAU};
use std::ops::{Add, Mul};

/// Scenes are drawn on a grid this many times coarser than the screen.
const COARSE: usize = 3;

/// Every scene moves, even for Static and Gradient, whose LEDs hold still: a screen that never
/// changes looks frozen, so those two drift slowly in their own colors.
pub fn moves(effect: Effect) -> bool {
    effect != Effect::Off
}

/// One frame of the effect's scene, at the screen's size.
pub fn render(frame: &EffectFrame, size: Size) -> RgbaImage {
    let (width, height) = (size.w as usize, size.h as usize);
    let (columns, rows) = (width.div_ceil(COARSE).max(1), height.div_ceil(COARSE).max(1));
    let scene = Scene::new(frame.params(), frame.time(), columns, rows);
    let cells: Vec<V> = (0..rows)
        .flat_map(|row| (0..columns).map(move |column| (column, row)))
        .map(|(column, row)| scene.finish(scene.shade(scene.point(column, row))))
        .collect();
    upscale(&cells, columns, rows, width, height)
}

/// A color with room above 1 for light that adds up; `finish` brings it back.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct V(f32, f32, f32);

impl V {
    const ZERO: V = V(0.0, 0.0, 0.0);

    fn of(color: Rgb) -> V {
        V(f32::from(color.r) / 255.0, f32::from(color.g) / 255.0, f32::from(color.b) / 255.0)
    }

    fn max(self) -> f32 {
        self.0.max(self.1).max(self.2)
    }
}

impl Add for V {
    type Output = V;
    fn add(self, other: V) -> V {
        V(self.0 + other.0, self.1 + other.1, self.2 + other.2)
    }
}

impl Mul<f32> for V {
    type Output = V;
    fn mul(self, k: f32) -> V {
        V(self.0 * k, self.1 * k, self.2 * k)
    }
}

fn mix(a: V, b: V, k: f32) -> V {
    let k = k.clamp(0.0, 1.0);
    a * (1.0 - k) + b * k
}

fn hsv(h: f32, s: f32, v: f32) -> V {
    let h = h.rem_euclid(1.0) * 6.0;
    let f = h - floor_i(h) as f32;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    match h as u32 {
        0 => V(v, t, p),
        1 => V(q, v, p),
        2 => V(p, v, t),
        3 => V(p, q, v),
        4 => V(t, p, v),
        _ => V(v, p, q),
    }
}

/// A point of the screen. `x` and `y` are centered, with the shorter side running -1..1, so
/// circles stay round on the wide case screen; `u` and `v` run 0..1 from the top left.
#[derive(Clone, Copy)]
struct P {
    x: f32,
    y: f32,
    u: f32,
    v: f32,
}

impl P {
    fn r(self) -> f32 {
        self.x.hypot(self.y)
    }

    /// 0..1 around the middle, clockwise from the right.
    fn turn(self) -> f32 {
        (self.y.atan2(self.x) / TAU).rem_euclid(1.0)
    }
}

/// Light that falls off slowly, for glows: 1 at the center, 1/2 at `radius`.
fn glow(distance: f32, radius: f32) -> f32 {
    let q = distance / radius;
    1.0 / (1.0 + q * q)
}

/// Light that ends soon, for crisp shapes: 1 at the center, 1/e at `radius`.
fn soft(distance: f32, radius: f32) -> f32 {
    let q = distance / radius;
    (-q * q).exp()
}

fn smooth(edge0: f32, edge1: f32, x: f32) -> f32 {
    let k = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

/// The LEDs' pulse: 1 at whole numbers of `phase`, 0 halfway, sharper with `sharp`.
fn pulse(phase: f32, sharp: i32) -> f32 {
    (0.5 + 0.5 * (phase.rem_euclid(1.0) * TAU).cos()).powi(sharp)
}

/// The LEDs' random numbers, 0..1, so the meteors run at the strip's speeds.
fn hash(a: u32, b: u32) -> f32 {
    let mut x = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFFFF) as f32 / 65535.0
}

/// A random number for a cell of a grid that may run negative.
fn cell_hash(x: f32, y: f32, salt: u32) -> f32 {
    hash((x as i32 as u32).wrapping_add(salt.wrapping_mul(7919)), (y as i32 as u32) ^ salt)
}

/// `x.floor()` as a whole number. `f32::floor` is a call into libm on the x86-64 baseline (its
/// rounding instruction needs SSE4.1), and the noise takes several per pixel.
fn floor_i(x: f32) -> i32 {
    let i = x as i32;
    if (i as f32) > x { i - 1 } else { i }
}

/// Smooth noise, 0..1: `cell_hash` at the four corners of `(x, y)`'s cell, eased between.
fn noise(x: f32, y: f32) -> f32 {
    let (ix, iy) = (floor_i(x), floor_i(y));
    let ease = |f: f32| f * f * (3.0 - 2.0 * f);
    let (fx, fy) = (ease(x - ix as f32), ease(y - iy as f32));
    // cell_hash(x, y, 1), with the cell's whole numbers as they are.
    let corner = |dx: i32, dy: i32| hash((ix.wrapping_add(dx) as u32).wrapping_add(7919), iy.wrapping_add(dy) as u32 ^ 1);
    let (a, b, c, d) = (corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1));
    let top = a + (b - a) * fx;
    let bottom = c + (d - c) * fx;
    top + (bottom - top) * fy
}

/// Three layers of noise, finer and fainter, 0..1.
fn fbm(x: f32, y: f32) -> f32 {
    (noise(x, y) * 0.57 + noise(x * 2.1 + 5.2, y * 2.1 + 1.3) * 0.29 + noise(x * 4.3 + 9.1, y * 4.3 + 7.7) * 0.14)
        .clamp(0.0, 1.0)
}

/// Dots on a jittered grid of `cell`-sized squares, of random sizes around `radius`, in about
/// `density` of the squares so they don't line up. Returns how much the brightest dot lights
/// `(x, y)`, and that dot's random number.
fn dots(x: f32, y: f32, cell: f32, radius: f32, salt: u32, density: f32) -> (f32, f32) {
    let (gx, gy) = (floor_i(x / cell) as f32, floor_i(y / cell) as f32);
    let mut best = (0.0f32, 0.0f32);
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (cx, cy) = (gx + dx as f32, gy + dy as f32);
            if cell_hash(cx, cy, salt + 3) >= density {
                continue;
            }
            let seed = cell_hash(cx, cy, salt);
            let (ox, oy) = (cell_hash(cx, cy, salt + 1), cell_hash(cx, cy, salt + 2));
            let (sx, sy) = ((cx + 0.15 + 0.7 * ox) * cell, (cy + 0.15 + 0.7 * oy) * cell);
            let size = 0.5 + seed;
            let light = soft((x - sx).hypot(y - sy), radius * size);
            if light > best.0 {
                best = (light, seed);
            }
        }
    }
    best
}

/// A still field of faint stars, some twinkling.
fn stars(p: P, t: f32) -> f32 {
    let (light, seed) = dots(p.x, p.y, 0.07, 0.0075, 40, 0.3);
    let twinkle = 0.55 + 0.45 * (t * (0.7 + 2.0 * seed) + seed * 40.0).sin();
    light * (0.25 + 0.75 * seed * seed) * twinkle
}

/// The effect's settings for one frame, and the grid it is drawn on.
struct Scene {
    effect: Effect,
    primary: V,
    secondary: V,
    /// Speed, as the LEDs clamp it.
    s: f32,
    t: f32,
    brightness: f32,
    cpu_temp: f32,
    columns: usize,
    rows: usize,
    /// Half the width and height in `P` units: one of them is 1.
    ax: f32,
    ay: f32,
}

impl Scene {
    fn new(params: &Params, t: f32, columns: usize, rows: usize) -> Self {
        let shorter = columns.min(rows) as f32;
        Self {
            effect: params.effect,
            primary: V::of(params.primary),
            secondary: V::of(params.secondary),
            s: params.speed.clamp(0.05, 10.0),
            t,
            brightness: params.brightness.clamp(0.0, 1.0),
            cpu_temp: params.cpu_temp,
            columns,
            rows,
            ax: columns as f32 / shorter,
            ay: rows as f32 / shorter,
        }
    }

    fn point(&self, column: usize, row: usize) -> P {
        let u = (column as f32 + 0.5) / self.columns as f32;
        let v = (row as f32 + 0.5) / self.rows as f32;
        P { x: (u * 2.0 - 1.0) * self.ax, y: (v * 2.0 - 1.0) * self.ay, u, v }
    }

    /// Light above 1 is scaled back as a whole, so it stays the effect's color at full strength
    /// instead of washing out toward white, as an LED does. Then brightness.
    fn finish(&self, c: V) -> V {
        let c = V(c.0.max(0.0), c.1.max(0.0), c.2.max(0.0));
        let peak = c.max();
        let c = if peak > 1.0 { c * (1.0 / peak) } else { c };
        c * self.brightness
    }

    fn shade(&self, p: P) -> V {
        match self.effect {
            Effect::Off => V::ZERO,
            Effect::Static => self.still(p),
            Effect::Gradient => self.gradient(p),
            Effect::Breathing => self.breathing(p),
            Effect::Strobe => self.strobe(p),
            Effect::Spectrum => self.spectrum(p),
            Effect::RainbowWave => self.rainbow_wave(p),
            Effect::ColorWave => self.color_wave(p),
            Effect::Comet => self.comet(p),
            Effect::Twinkle => self.twinkle(p),
            Effect::Fire => self.fire(p),
            Effect::Temperature => self.temperature(p),
            Effect::Reactor => self.reactor(p),
            Effect::Spin => self.spin(p),
            Effect::Scanner => self.scanner(p),
            Effect::Aurora => self.aurora(p),
            Effect::Meteor => self.meteor(p),
            Effect::DualTone => self.dual_tone(p),
            Effect::Ripple => self.ripple(p),
        }
    }

    /// The color lit from below, fading to dark at the top corners.
    /// The LEDs hold one color. The screen keeps to that color but lets it live: the glow
    /// wanders slowly, haze drifts through it, a band of light sweeps across every eight seconds
    /// or so, and motes float up.
    fn still(&self, p: P) -> V {
        let t = self.t * self.s;
        let (cx, cy) = (0.3 * self.ax * (t * 0.11).sin(), self.ay * (0.15 + 0.15 * (t * 0.07 + 1.0).sin()));
        let d = ((p.x - cx) / self.ax).hypot((p.y - self.ay - cy + 0.3) / self.ay);
        let haze = fbm(p.x * 0.8 + t * 0.05, p.y * 0.8 - t * 0.03);
        let body = (0.7 + 0.3 * (-d * d * 1.6).exp()) * (0.85 + 0.25 * haze);
        let travel = 2.0 * self.ax + 2.0;
        let sweep = (t * 0.125).rem_euclid(1.0) * travel - travel / 2.0;
        let band = 0.35 * soft(p.x + p.y * 0.45 - sweep, 0.16);
        let (mote, seed) = dots(p.x + 0.05 * (t * 0.4 + p.y * 3.0).sin(), p.y + t * 0.06, 0.13, 0.011, 60, 0.35);
        let shimmer = 0.5 + 0.5 * (t * (0.8 + seed) + seed * 30.0).sin();
        self.primary * (body + band + mote * shimmer * 0.6)
    }

    /// Primary to secondary across the screen, as along the strip, with soft clouds in it.
    fn gradient(&self, p: P) -> V {
        let t = self.t * self.s;
        let along = smooth(0.0, 1.0, p.u * 0.85 + p.v * 0.15 + 0.12 * (t * 0.09).sin());
        let cloud = fbm(p.x * 0.9 + 3.0 + t * 0.07, p.y * 0.9 + t * 0.02);
        mix(self.primary, self.secondary, along + (cloud - 0.5) * 0.35) * (0.45 + 0.55 * cloud)
    }

    /// An orb that swells and dims with the LEDs' breath, with motes drifting up through it.
    fn breathing(&self, p: P) -> V {
        let phase = (self.t * self.s * 0.5).rem_euclid(1.0);
        let k = (0.5 - 0.5 * (phase * TAU).cos()).powi(2);
        let r = p.r();
        let orb = soft(r, 0.35 + 0.4 * k) * (0.2 + 0.95 * k);
        let halo = glow((r - (0.55 + 0.35 * k)).abs(), 0.025) * 0.3 * k;
        let rise = self.t * 0.07 * self.s.sqrt();
        let (mote, seed) = dots(p.x, p.y + rise, 0.2, 0.012, 7, 0.45);
        let motes = mote * (0.25 + 0.75 * k) * (0.4 + 0.6 * seed);
        self.primary * (0.04 + orb + halo + motes + soft(r, 0.1 + 0.08 * k) * k * 0.5)
    }

    /// A burst of rays with each flash, and a ring thrown outward as it fades. Between flashes
    /// the screen goes dark as quickly as the fans do.
    fn strobe(&self, p: P) -> V {
        let beat = self.t * self.s * 4.0;
        let f = beat.rem_euclid(1.0);
        let on = f < 0.15;
        let light = if on { 1.0 } else { (-(f - 0.15) * 40.0).exp() };
        let r = p.r();
        let spin = beat.floor() * 0.37;
        let rays = (0.5 + 0.5 * ((p.turn() + spin) * TAU * 9.0).cos()).powi(10) * soft(r, 1.6);
        let ring_at = f * (self.ax.hypot(self.ay) + 0.3);
        let ring = glow((r - ring_at).abs(), 0.03) * (1.0 - f).powi(4) * 0.6;
        let mut c = self.primary * (light * (0.12 + 0.6 * soft(r, 0.9)) + rays * light * 0.9 + ring);
        if on {
            c = c + self.primary * (soft(r, 0.3) * 0.8);
        }
        c + self.primary * 0.02
    }

    /// A slow plasma in the hue the LEDs cycle through.
    fn spectrum(&self, p: P) -> V {
        let hue = self.t * self.s * 0.1;
        let w = self.t * (0.4 + 0.3 * self.s);
        let field = ((p.x * 2.1 + w).sin()
            + (p.y * 2.7 - w * 1.3).sin()
            + ((p.x + p.y) * 1.7 + w * 0.7).sin()
            + (p.r() * 3.2 - w * 1.1).sin())
            / 4.0;
        let bands = 0.5 + 0.5 * (field * PI * 3.0).sin();
        hsv(hue + 0.07 * field, 0.85, 0.12 + 0.75 * bands * bands)
    }

    /// Glowing lines rolling across the screen, each in the rainbow the strip shows there.
    fn rainbow_wave(&self, p: P) -> V {
        let hue = p.u - self.t * self.s * 0.25;
        let w = self.t * self.s * 1.2;
        let mut c = hsv(hue, 0.9, 0.06 + 0.06 * (1.0 - p.v));
        for i in 0..6 {
            let i = i as f32;
            let base = self.ay * (-0.72 + 1.44 * i / 5.0);
            let line = base + 0.2 * (p.x * 1.6 + w + i * 0.9).sin() + 0.07 * (p.x * 3.7 - w * 0.6 + i * 2.0).sin();
            let d = (p.y - line).abs();
            let light = glow(d, 0.012) * 0.9 + soft(d, 0.1) * 0.3;
            c = c + hsv(hue + i * 0.035, 0.85, 1.0) * light;
        }
        c
    }

    /// Layers of waves in the two colors, the farther ones darker, with bright crests.
    fn color_wave(&self, p: P) -> V {
        let w = self.t * self.s;
        let tone = |at: f32| {
            let k = 0.5 + 0.5 * ((at * 2.0 - w * 0.5) * TAU).sin();
            mix(self.primary, self.secondary, k)
        };
        // Front first: the first surface above the point is the water it is in.
        for layer in (0..5).rev() {
            let j = layer as f32;
            let base = self.ay * (-0.55 + 0.32 * j);
            let surface = base
                + 0.09 * (p.x * (1.1 + 0.25 * j) + w * (0.6 + 0.15 * j) + j * 1.7).sin()
                + 0.04 * (p.x * (2.9 - 0.2 * j) - w * 0.9 + j).sin();
            if p.y >= surface {
                let depth = ((p.y - surface) / 0.7).clamp(0.0, 1.0);
                let color = tone(p.u + j * 0.07);
                let body = color * ((0.18 + 0.12 * j) * (1.0 - 0.6 * depth));
                let crest = color * (glow(p.y - surface, 0.012) * 1.2);
                return body + crest;
            }
        }
        tone(p.u) * (0.04 + 0.05 * p.v)
    }

    /// A comet going round the screen on the strip's beat, its tail widening as it fades.
    fn comet(&self, p: P) -> V {
        let (rx, ry) = (self.ax - 0.22, self.ay - 0.28);
        let head = (self.t * self.s * 0.4).rem_euclid(1.0);
        let (ex, ey) = (p.x / rx, p.y / ry);
        let rho = ex.hypot(ey).max(1e-4);
        let on_orbit = (p.x - rx * ex / rho).hypot(p.y - ry * ey / rho);
        let behind = (head - (ey.atan2(ex) / TAU).rem_euclid(1.0)).rem_euclid(1.0);
        let tail = 0.25;
        let mut light = 0.0;
        if behind < tail {
            let f = 1.0 - behind / tail;
            light = f.powf(1.5) * soft(on_orbit, 0.02 + 0.09 * (1.0 - f)) + f.powi(3) * glow(on_orbit, 0.01) * 0.5;
            let (spark, _) = dots(p.x, p.y, 0.05, 0.006, 3, 0.5);
            light += spark * f * soft(on_orbit, 0.12) * 0.8;
        }
        let angle = head * TAU;
        let at = (p.x - rx * angle.cos()).hypot(p.y - ry * angle.sin());
        let path = soft(on_orbit, 0.006) * 0.06;
        self.secondary * (0.05 + path + stars(p, self.t) * 0.3)
            + self.primary * (light + glow(at, 0.035) * 1.1)
            + self.primary * soft(at, 0.014)
    }

    /// Stars that flare and fade at the strip's rhythm, over a drifting haze.
    fn twinkle(&self, p: P) -> V {
        let cell = 0.17;
        let (gx, gy) = (floor_i(p.x / cell) as f32, floor_i(p.y / cell) as f32);
        let mut c = self.secondary * (0.03 + 0.07 * fbm(p.x * 0.8 + self.t * 0.03, p.y * 0.8));
        for dy in -1..=1 {
            for dx in -1..=1 {
                let (cx, cy) = (gx + dx as f32, gy + dy as f32);
                let seed = cell_hash(cx, cy, 11);
                let (sx, sy) = (
                    (cx + 0.2 + 0.6 * cell_hash(cx, cy, 12)) * cell,
                    (cy + 0.2 + 0.6 * cell_hash(cx, cy, 13)) * cell,
                );
                // Like an LED: each star decides in each slot whether it flares.
                let clock = self.t * self.s * 2.0 + seed * 7.0;
                let flares = hash((seed * 65535.0) as u32, clock as u32) > 0.85;
                let k = if flares { 1.0 - ((clock.rem_euclid(1.0)) * 2.0 - 1.0).abs() } else { 0.0 };
                let (ddx, ddy) = (p.x - sx, p.y - sy);
                let d = ddx.hypot(ddy);
                let core = soft(d, 0.006 + 0.004 * seed) * (0.3 + 0.7 * k);
                let flare = (glow(ddx.abs(), 0.0035) * soft(ddy, 0.09 * k + 1e-3)
                    + glow(ddy.abs(), 0.0035) * soft(ddx, 0.09 * k + 1e-3))
                    * k
                    * 0.6;
                let color = mix(self.secondary * 0.6, self.primary, k);
                c = c + color * (core + flare + soft(d, 0.004) * k * 0.7);
            }
        }
        c
    }

    /// Flames rising from the bottom edge, with embers drifting up out of them.
    fn fire(&self, p: P) -> V {
        let rise = self.t * self.s;
        let flames = 0.65 * noise(p.x * 2.4, p.v * 4.0 + rise * 1.6) + 0.35 * noise(p.x * 5.3 + 7.0, p.v * 9.0 + rise * 2.7);
        let heat = (p.v * 1.25 - 0.45 + flames * 0.75).clamp(0.0, 1.0);
        let c = if heat < 0.5 {
            mix(V::ZERO, V(1.0, 0.12, 0.0), heat * 2.0)
        } else if heat < 0.85 {
            mix(V(1.0, 0.12, 0.0), V(1.0, 0.62, 0.12), (heat - 0.5) / 0.35)
        } else {
            V(1.0, 0.62, 0.12) * (1.0 + 0.3 * (heat - 0.85) / 0.15)
        };
        let up = rise * 0.45;
        let sway = 0.05 * (p.y * 3.0 + rise).sin();
        let (ember, seed) = dots(p.x + sway, p.y + up, 0.12, 0.008, 21, 0.3);
        let fade = smooth(-0.9, 0.6, p.y / self.ay) * (0.4 + 0.6 * seed);
        c + V(1.0, 0.45, 0.08) * (ember * fade * 1.4) + V(1.0, 0.2, 0.0) * (0.12 * soft(self.ay - p.y, 0.4))
    }

    /// The screen fills with liquid as high as the CPU is hot, in the LEDs' color for it.
    fn temperature(&self, p: P) -> V {
        let k = ((self.cpu_temp - 35.0) / 50.0).clamp(0.0, 1.0);
        let color = hsv(0.66 * (1.0 - k), 1.0, 1.0);
        let w = self.t * (0.5 + 0.5 * self.s);
        let level = self.ay - (0.15 + 0.7 * k) * 2.0 * self.ay;
        let surface = level + 0.035 * (p.x * 3.0 + w * 1.5).sin() + 0.02 * (p.x * 7.0 - w * 2.3).sin();
        if p.y < surface {
            let above = surface - p.y;
            return color * (0.03 + 0.12 * soft(above, 0.25) + glow(above, 0.008));
        }
        let below = p.y - surface;
        let swirl = fbm(p.x * 1.6, p.y * 1.6 - w * 0.25);
        let (ring, seed) = dots(p.x, p.y + w * 0.3, 0.2, 0.018, 31, 0.3);
        let bubble = (ring * (1.0 - ring) * 4.0) * (0.3 + 0.7 * seed) * smooth(0.0, 0.08, below);
        color * (0.22 + 0.35 * swirl + 0.45 * soft(below, 0.12) + bubble * 0.5 + glow(below, 0.008))
    }

    /// A core that beats with the LEDs, throwing shockwaves through rings of dashes.
    fn reactor(&self, p: P) -> V {
        let beat = self.t * self.s * 0.8;
        let kc = pulse(beat, 3);
        let r = p.r();
        let f = beat.rem_euclid(1.0);
        let reach = self.ax.hypot(self.ay) + 0.2;
        let wave_at = f * reach;
        let fade = (1.0 - f).powi(2);
        let wave = glow((r - wave_at).abs(), 0.018) * fade + soft(r - wave_at, 0.15) * fade * 0.3;
        let lit = |radius: f32| 0.35 + 1.4 * soft(wave_at - radius, 0.12) * fade;
        let turn = p.turn();
        let dash1 = if (turn * 12.0 + self.t * self.s * 0.25).rem_euclid(1.0) < 0.6 { 1.0 } else { 0.0 };
        let dash2 = if (turn * 28.0 - self.t * self.s * 0.4).rem_euclid(1.0) < 0.45 { 1.0 } else { 0.0 };
        let rings = glow((r - 0.42).abs(), 0.01) * dash1 * lit(0.42) + glow((r - 0.58).abs(), 0.007) * dash2 * lit(0.58);
        let (dot, _) = dots(p.x, p.y, 0.14, 0.006, 51, 1.0);
        let grid = dot * (0.06 + 0.9 * soft(r - wave_at, 0.2) * fade);
        let core = soft(r, 0.17 + 0.05 * kc) * (0.45 + 0.9 * kc) + glow(r, 0.08) * 0.25;
        self.secondary * (0.04 * (1.0 - r / reach).max(0.0) + wave * 0.9 + grid)
            + self.primary * (core + rings * 0.8)
            + self.primary * (soft(r, 0.06) * kc * 0.8)
    }

    /// Three spiral arms turning, one arm's place per beat of the fans' three zones.
    fn spin(&self, p: P) -> V {
        let r = p.r();
        let rotation = self.t * self.s * 0.4;
        let spiral = p.turn() * 3.0 - (r + 0.05).ln() * 1.1 - rotation * 3.0;
        let arm = (0.5 + 0.5 * (spiral * TAU).cos()).powi(6);
        let reach = smooth(0.06, 0.3, r) * (-(r / self.ay) * 0.55).exp();
        self.primary * (arm * reach * 1.3 + glow((r - 0.1).abs(), 0.012) * 0.8)
            + self.secondary * ((1.0 - arm) * reach * 0.22 + 0.02)
    }

    /// A beam sweeping side to side on the strip's beat, over a grid floor it lights up.
    fn scanner(&self, p: P) -> V {
        let phase = (self.t * self.s * 0.35).rem_euclid(1.0);
        let head = 1.0 - (2.0 * phase - 1.0).abs();
        let direction = if phase < 0.5 { 1.0 } else { -1.0 };
        let at = (head * 1.76 - 0.88) * self.ax;
        let d = (p.x - at).abs();
        let behind = (at - p.x) * direction;
        let trail = if behind > 0.0 { (-behind / 0.45).exp() * 0.35 } else { 0.0 };
        let beam = glow(d, 0.012) * 1.1 + soft(d, 0.09) * 0.55 + trail;
        let horizon = 0.1 * self.ay;
        let mut floor = 0.0;
        if p.y > horizon {
            let depth = 1.0 / (p.y - horizon + 0.04);
            let across = (p.x * depth * 0.35).rem_euclid(1.0);
            let ahead = (depth * 0.5 + self.t * self.s * 0.6).rem_euclid(1.0);
            let line = |f: f32, width: f32| glow(f.min(1.0 - f), width);
            let fog = (1.0 - (depth * 0.04)).clamp(0.0, 1.0);
            floor = (line(across, 0.03) + line(ahead, 0.04)) * fog * (0.12 + 0.9 * soft(d, 0.6));
        }
        let horizon_glow = soft(p.y - horizon, 0.03) * 0.3;
        self.secondary * (floor * 0.6 + horizon_glow + 0.02) + self.primary * (beam + glow(d, 0.004) * 0.6)
    }

    /// Curtains of light hanging over a starry sky, in the LEDs' green, teal and violet.
    fn aurora(&self, p: P) -> V {
        let w = self.t * self.s * 0.15;
        let n = (p.u * 5.0 + w).sin() * 0.5 + (p.u * 2.3 - w * 1.7).sin() * 0.35 + (p.u * 9.0 + w * 2.9).sin() * 0.15;
        let mut c = V(0.005, 0.012, 0.035) * (1.0 + 1.5 * p.v) + hsv(0.45, 0.6, 1.0) * (stars(p, self.t) * 0.4);
        for curtain in 0..3 {
            let j = curtain as f32;
            let edge = self.ay * (0.05 + 0.22 * j - 0.25)
                + 0.32 * (noise(p.x * 0.55 + w * 1.4 + j * 3.1, j * 1.7) - 0.5) * 2.0
                + 0.06 * (p.x * 2.1 - w * 3.0 + j).sin();
            let dy = p.y - edge;
            let height = 0.55 + 0.25 * j;
            let shape = if dy < 0.0 { (dy / height).exp() } else { soft(dy, 0.035) };
            let rays = 0.45 + 0.55 * noise(p.x * 14.0 + j * 5.0, w * 3.0 + j);
            let fold = 0.4 + 0.6 * (0.5 + 0.5 * (p.x * 1.3 + w * 2.2 + j * 2.0).sin());
            let lift = (-dy / height).clamp(0.0, 1.0);
            let hue = 0.42 + 0.18 * n + 0.1 * lift + 0.03 * j;
            c = c + hsv(hue, 0.85, 1.0) * (shape * rays * fold * (0.75 - 0.15 * j));
        }
        c
    }

    /// Meteors crossing the sky at the strip's speeds, each lane chosen afresh every pass.
    fn meteor(&self, p: P) -> V {
        let direction = (-1.0f32, 0.42f32);
        let length = direction.0.hypot(direction.1);
        let (dx, dy) = (direction.0 / length, direction.1 / length);
        let (nx, ny) = (-dy, dx);
        let path = 2.0 * self.ax / dx.abs() + 0.6;
        let tail = 0.22 * path * 0.6;
        let mut light = 0.0f32;
        let mut heads = 0.0f32;
        for m in 0..3u32 {
            let speed = 0.25 + 0.2 * hash(m, 7);
            let cycle = self.t * self.s * speed + hash(m, 13);
            let head = cycle.rem_euclid(1.0) * 1.4 - 0.2;
            let lane = (hash(m, cycle.floor() as u32 + 21) - 0.5) * 1.6 * self.ay;
            let (hx, hy) = (dx * (head - 0.5) * path + nx * lane, dy * (head - 0.5) * path + ny * lane);
            let (rx, ry) = (p.x - hx, p.y - hy);
            let along = -(rx * dx + ry * dy);
            let across = rx * nx + ry * ny;
            if along > 0.0 && along < tail {
                let f = 1.0 - along / tail;
                light += f * f * soft(across, 0.008 + 0.025 * (1.0 - f));
            }
            let d = rx.hypot(ry);
            light += glow(d, 0.02) * 0.8;
            heads += soft(d, 0.009);
        }
        self.secondary * (0.04 + stars(p, self.t) * 0.35) + self.primary * (light + heads)
    }

    /// The two colors as liquids, their border turning slowly and breathing like the LEDs.
    fn dual_tone(&self, p: P) -> V {
        let k = 0.75 + 0.25 * pulse(self.t * self.s * 0.3, 1);
        let w = self.t * self.s;
        let angle = w * 0.05 * TAU;
        let side = p.x * angle.cos() + p.y * angle.sin() + 0.45 * (fbm(p.x * 1.1 + w * 0.08, p.y * 1.1 - w * 0.05) - 0.5);
        let color = mix(self.primary, self.secondary, smooth(-0.12, 0.12, side));
        let texture = 0.35 + 0.45 * fbm(p.x * 1.6 - w * 0.06, p.y * 1.6 + 4.0);
        let seam = mix(self.primary, self.secondary, 0.5);
        (color * texture + seam * (glow(side, 0.02) * 0.9)) * k
    }

    /// Rings spreading from the middle on the LEDs' beat, in the hue the LEDs slowly shift
    /// through, over water lit in the second color. Faint drops land around them in that hue.
    fn ripple(&self, p: P) -> V {
        let w = self.t * self.s;
        let caustic = ((p.x * 5.0 + w * 0.8).sin() + (p.y * 6.0 - w).sin() + ((p.x + p.y) * 4.0 + w * 0.6).sin()).abs() / 3.0;
        let mut c = self.secondary * (0.05 + 0.06 * caustic);
        // As along a strip from its middle: 0 in the middle of the screen, 1 in the corners.
        let reach = self.ax.hypot(self.ay);
        let r = p.r() / reach;
        let phase = w * 0.6 - r * 0.6;
        let hue = hsv(phase * 0.05, 0.9, 1.0);
        let band = pulse(phase, 4);
        let mut rings = 0.0;
        for echo in 0..3 {
            let behind = phase - echo as f32 * 0.08;
            let off = (behind - behind.round()).abs() / 0.6 * reach;
            rings += glow(off, 0.01) * (1.0 - echo as f32 * 0.35);
        }
        let fade = 1.0 - 0.6 * r;
        c = c + hue * ((rings * 0.7 + band * 0.2) * fade) + hue * (soft(p.r(), 0.05) * band * 0.15);
        let drops = 4;
        for i in 0..drops {
            let clock = w * 0.45 + i as f32 / drops as f32;
            let n = clock.floor() as u32;
            let age = clock.rem_euclid(1.0);
            let (cx, cy) = (
                (hash(i, n) * 2.0 - 1.0) * (self.ax - 0.15),
                (hash(i, n.wrapping_add(99)) * 2.0 - 1.0) * (self.ay - 0.15),
            );
            let d = (p.x - cx).hypot(p.y - cy);
            let spread = age * 0.8;
            let ring = glow((d - spread).abs(), 0.007) + glow((d - spread + 0.1).abs(), 0.007) * 0.5;
            c = c + hue * (ring * (1.0 - age).powi(2) * 0.35);
        }
        c
    }
}

/// Smooths the coarse grid up to the screen.
fn upscale(cells: &[V], columns: usize, rows: usize, width: usize, height: usize) -> RgbaImage {
    // For each screen row or column: the two cells it lies between, and how far along, out of 256.
    let spots = |pixels: usize, count: usize| -> Vec<(usize, usize, u32)> {
        (0..pixels)
            .map(|pixel| {
                let at = ((pixel as f32 + 0.5) * count as f32 / pixels as f32 - 0.5).clamp(0.0, count as f32 - 1.0);
                let low = at.floor() as usize;
                (low, (low + 1).min(count - 1), ((at - low as f32) * 256.0).round() as u32)
            })
            .collect()
    };
    let (across_spots, down_spots) = (spots(width, columns), spots(height, rows));
    let bytes: Vec<[u32; 3]> = cells.iter().map(|c| [to_byte(c.0).into(), to_byte(c.1).into(), to_byte(c.2).into()]).collect();
    // Each row of cells stretched across the screen once, in 256ths; then each screen row is
    // two of those mixed. Whole numbers: this runs for every pixel of every frame.
    let wide: Vec<Vec<[u32; 3]>> = bytes
        .chunks_exact(columns)
        .map(|line| {
            across_spots
                .iter()
                .map(|&(left, right, across)| {
                    let (a, b) = (line[left], line[right]);
                    [0, 1, 2].map(|i| a[i] * (256 - across) + b[i] * across)
                })
                .collect()
        })
        .collect();
    let mut image = RgbaImage::new(width as u32, height as u32);
    for (row, line) in image.chunks_exact_mut(width * 4).enumerate() {
        let (top, bottom, down) = down_spots[row];
        let (upper, lower) = (&wide[top], &wide[bottom]);
        for ((pixel, u), l) in line.as_chunks_mut::<4>().0.iter_mut().zip(upper).zip(lower) {
            let mix = |i: usize| ((u[i] * (256 - down) + l[i] * down + 32768) >> 16) as u8;
            *pixel = [mix(0), mix(1), mix(2), 255];
        }
    }
    image
}

fn to_byte(channel: f32) -> u8 {
    (channel * 255.0).round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The noise as it was, with `f32::floor` and float corners.
    fn noise_with_floats(x: f32, y: f32) -> f32 {
        let (cx, cy) = (x.floor(), y.floor());
        let ease = |f: f32| f * f * (3.0 - 2.0 * f);
        let (fx, fy) = (ease(x - cx), ease(y - cy));
        let corner = |dx: f32, dy: f32| cell_hash(cx + dx, cy + dy, 1);
        let top = corner(0.0, 0.0) + (corner(1.0, 0.0) - corner(0.0, 0.0)) * fx;
        let bottom = corner(0.0, 1.0) + (corner(1.0, 1.0) - corner(0.0, 1.0)) * fx;
        top + (bottom - top) * fy
    }

    #[test]
    fn the_whole_number_floor_is_floor() {
        for k in -40_000..40_000 {
            let x = k as f32 * 0.013_7;
            assert_eq!(floor_i(x) as f32, x.floor(), "{x}");
        }
        for x in [-1.0, -0.0, 0.0, 1.0, -2.5, 2.5, 1e6, -1e6, f32::EPSILON, -f32::EPSILON] {
            assert_eq!(floor_i(x) as f32, x.floor(), "{x}");
        }
    }

    #[test]
    fn the_noise_is_unchanged() {
        for i in -300..300 {
            for j in -40..40 {
                let (x, y) = (i as f32 * 0.071 + 0.003, j as f32 * 0.53 - 0.2);
                assert_eq!(noise(x, y).to_bits(), noise_with_floats(x, y).to_bits(), "({x}, {y})");
            }
        }
    }

    const PUMP: Size = Size::new(720.0, 720.0);
    const CASE: Size = Size::new(1920.0, 462.0);

    fn frame(effect: Effect, t: f32) -> EffectFrame {
        EffectFrame::at(
            Params {
                effect,
                primary: Rgb::new(0, 120, 255),
                secondary: Rgb::new(255, 0, 140),
                cpu_temp: 62.0,
                ..Params::default()
            },
            t,
        )
    }

    fn mean(image: &RgbaImage) -> f32 {
        let sum: u64 = image.pixels().map(|p| u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2])).sum();
        sum as f32 / (image.width() * image.height() * 3) as f32
    }

    #[test]
    fn every_effect_fills_both_screens_and_moves() {
        for size in [PUMP, CASE] {
            for effect in Effect::ALL {
                if effect == Effect::Off {
                    continue;
                }
                let a = render(&frame(effect, 3.0), size);
                assert_eq!(a.dimensions(), (size.w as u32, size.h as u32));
                assert!(mean(&a) > 2.0, "{effect:?} on {size:?} is black");
                let b = render(&frame(effect, 3.37), size);
                assert!(moves(effect));
                assert_ne!(a, b, "{effect:?} on {size:?} holds still");
            }
        }
    }

    #[test]
    fn one_color_effects_show_only_shades_of_that_color() {
        // The LEDs show Static, Breathing and Strobe as the primary color, dimmer or brighter,
        // never whiter. So must the screens.
        let primary = Rgb::new(224, 27, 36);
        for effect in [Effect::Static, Effect::Breathing, Effect::Strobe] {
            for t in [0.0, 0.3, 1.1, 2.6] {
                let mut params = *frame(effect, t).params();
                params.primary = primary;
                let image = render(&EffectFrame::at(params, t), CASE);
                if effect == Effect::Static {
                    let brightest = image.pixels().map(|p| p[0]).max().unwrap_or(0);
                    assert!(brightest > 200, "Static at {t} is dim");
                }
                for p in image.pixels().filter(|p| p[0] > 40) {
                    let (r, g, b) = (f32::from(p[0]), f32::from(p[1]), f32::from(p[2]));
                    let (gr, br) = (g / r, b / r);
                    assert!((gr - 27.0 / 224.0).abs() < 0.03 && (br - 36.0 / 224.0).abs() < 0.03, "{effect:?} at {t}: {p:?}");
                }
            }
        }
    }

    #[test]
    fn the_screen_keeps_the_leds_beat() {
        // The strobe flashes at the start of each beat, and is dark most of the rest.
        let speed = Params::default().speed;
        let beat = 1.0 / (speed * 4.0);
        let flash = render(&frame(Effect::Strobe, 10.0 * beat + 0.01), PUMP);
        let gap = render(&frame(Effect::Strobe, 10.0 * beat + 0.8 * beat), PUMP);
        assert!(mean(&flash) > 2.0 * mean(&gap));
        // Breathing is brightest halfway through its breath, as the LEDs are.
        let breath = 1.0 / (speed * 0.5);
        let full = render(&frame(Effect::Breathing, 4.0 * breath + breath / 2.0), PUMP);
        let empty = render(&frame(Effect::Breathing, 4.0 * breath), PUMP);
        assert!(mean(&full) > 2.0 * mean(&empty));
        // Between flashes the strobe is as dark as the fans are.
        let between = render(&frame(Effect::Strobe, 10.0 * beat + 0.6 * beat), PUMP);
        assert!(mean(&between) * 8.0 < mean(&flash));
        // Ripple's ring leaves the middle when the LEDs pulse there, in the hue they show.
        let ring = 1.0 / (speed * 0.6);
        let middle = |t: f32| *render(&frame(Effect::Ripple, t), PUMP).get_pixel(360, 360);
        let (on, off) = (middle(5.0 * ring), middle(5.5 * ring));
        let sum = |p: image::Rgba<u8>| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]);
        assert!(sum(on) > 2 * sum(off), "{on:?} {off:?}");
        let led = coolwave_core::effects::color_at(&frame(Effect::Ripple, 5.0 * ring).params().clone(), 5.0 * ring, 0.5, 0);
        assert!(led.g > led.b && on[1] > on[2], "{led:?} {on:?}");
    }

    /// COOLWAVE_SCENE_CLIP=folder saves three seconds of every effect at the screen's frame
    /// rate, on both screens, as numbered PNGs to turn into clips.
    #[test]
    fn saves_clips_when_asked() {
        let Some(folder) = std::env::var_os("COOLWAVE_SCENE_CLIP").map(std::path::PathBuf::from) else {
            return;
        };
        let step = crate::panel::EFFECT_FRAME.as_secs_f32();
        for (name, size) in [("pump", PUMP), ("case", CASE)] {
            for effect in Effect::ALL.into_iter().filter(|effect| moves(*effect)) {
                for index in 0..30 {
                    let image = render(&frame(effect, 5.0 + index as f32 * step), size);
                    let file = format!("{name}-{}-{index:03}.png", effect.name().replace(' ', "_"));
                    image.save(folder.join(file)).expect("saves");
                }
            }
        }
    }

    #[test]
    fn brightness_dims_the_scene() {
        let bright = render(&frame(Effect::Aurora, 2.0), PUMP);
        let mut dim = *frame(Effect::Aurora, 2.0).params();
        dim.brightness = 0.25;
        let dim = render(&EffectFrame::at(dim, 2.0), PUMP);
        assert!(mean(&dim) < mean(&bright) * 0.35);
    }

    #[test]
    fn a_hotter_cpu_fills_more_of_the_screen() {
        // A row a third of the way down: under the liquid when hot, above it when cool.
        let row = |temp: f32| {
            let params = Params { effect: Effect::Temperature, cpu_temp: temp, ..Params::default() };
            let image = render(&EffectFrame::at(params, 1.0), PUMP);
            (0..720).map(|x| image.get_pixel(x, 240).0[..3].iter().map(|&c| f32::from(c)).sum::<f32>()).sum::<f32>() / 720.0
        };
        assert!(row(80.0) > 3.0 * row(45.0));
    }
}
