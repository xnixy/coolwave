//! A line of text or a picture shown over the pump screen for a while, put there by
//! other programs through the control socket. The user's own picture, clip or
//! dashboard keeps playing underneath and is back when the cover is cleared.

use crate::model::Model;
use crate::panel::encode;
use crate::worker::{send_live, Request};
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use anyhow::{bail, Context, Result};
use image::imageops::{self, FilterType};
use image::{Rgb, RgbImage};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

/// Covers are for the pump screen, the one `coolwave ctl pump` talks to.
const SIZE: u32 = Model::Pump.width();
const BACKGROUND: Rgb<u8> = Rgb([8, 6, 12]);
const INK: [u8; 3] = [236, 236, 240];
/// Text stays this far from the screen edge, which is round on the pump.
const MARGIN: f32 = 90.0;
const LARGEST_TEXT: f32 = 150.0;
const SMALLEST_TEXT: f32 = 32.0;
const TEXT_STEP: f32 = 4.0;
const LINE_HEIGHT: f32 = 1.05;
/// Pictures bigger than this are refused instead of decoded.
const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;

/// Each request takes a number. A picture that took long to make is dropped if a newer
/// request came in meanwhile, so the screen always ends on the last thing asked for.
static LATEST: AtomicU64 = AtomicU64::new(0);

fn font() -> &'static FontRef<'static> {
    static FONT: OnceLock<FontRef<'static>> = OnceLock::new();
    FONT.get_or_init(|| {
        FontRef::try_from_slice(include_bytes!("../assets/fonts/Rajdhani-Bold.ttf")).expect("bundled bold font")
    })
}

/// Cover the screen with `line`, centered, as large as fits.
pub fn show_text(line: &str) -> Result<()> {
    let ticket = LATEST.fetch_add(1, Ordering::SeqCst) + 1;
    let jpeg = render_text(line)?;
    cover(ticket, Some(jpeg))
}

/// Cover the screen with the picture at `path`, cropped to the square screen.
pub fn show_image(path: &Path) -> Result<()> {
    let ticket = LATEST.fetch_add(1, Ordering::SeqCst) + 1;
    let jpeg = render_image(path)?;
    cover(ticket, Some(jpeg))
}

/// Take the cover away.
pub fn clear() -> Result<()> {
    let ticket = LATEST.fetch_add(1, Ordering::SeqCst) + 1;
    cover(ticket, None)
}

fn cover(ticket: u64, jpeg: Option<Vec<u8>>) -> Result<()> {
    if LATEST.load(Ordering::SeqCst) != ticket {
        // A newer request is on its way and wins.
        return Ok(());
    }
    if !send_live(Request::Cover(jpeg.map(Arc::new))) {
        bail!("the pump screen is not running");
    }
    Ok(())
}

fn render_image(path: &Path) -> Result<Vec<u8>> {
    let size = std::fs::metadata(path).with_context(|| format!("cannot read {}", path.display()))?.len();
    if size > MAX_IMAGE_BYTES {
        bail!("{} is too large", path.display());
    }
    let picture = image::open(path).with_context(|| format!("cannot open {} as a picture", path.display()))?;
    let mut picture = picture.to_rgb8();
    let side = picture.width().min(picture.height());
    let (x, y) = ((picture.width() - side) / 2, (picture.height() - side) / 2);
    let square = imageops::crop(&mut picture, x, y, side, side).to_image();
    let fitted = imageops::resize(&square, SIZE, SIZE, FilterType::CatmullRom);
    encode(&fitted).context("cannot encode the picture")
}

fn render_text(line: &str) -> Result<Vec<u8>> {
    let line = line.trim();
    if line.is_empty() {
        bail!("there is no text to show");
    }
    let mut canvas = RgbImage::from_pixel(SIZE, SIZE, BACKGROUND);
    let (size, rows) = fit(font(), line, SIZE as f32 - 2.0 * MARGIN);
    let step = size * LINE_HEIGHT;
    let top = (SIZE as f32 - step * rows.len() as f32) / 2.0;
    let scaled = font().as_scaled(PxScale::from(size));
    for (i, row) in rows.iter().enumerate() {
        let baseline = top + step * i as f32 + scaled.ascent();
        let left = (SIZE as f32 - measure(font(), size, row)) / 2.0;
        draw(&mut canvas, font(), size, left, baseline, row);
    }
    encode(&canvas).context("cannot encode the text")
}

/// The largest size at which `line` wraps into rows that fit the screen, and those rows.
fn fit(font: &FontRef<'static>, line: &str, width: f32) -> (f32, Vec<String>) {
    let height = SIZE as f32 - 2.0 * MARGIN;
    let mut size = LARGEST_TEXT;
    loop {
        let rows = wrap(font, size, line, width);
        if size <= SMALLEST_TEXT || rows.len() as f32 * size * LINE_HEIGHT <= height {
            return (size, rows);
        }
        size -= TEXT_STEP;
    }
}

/// Breaks `line` at spaces so no row is wider than `width`. A word wider than that is broken anywhere.
fn wrap(font: &FontRef<'static>, size: f32, line: &str, width: f32) -> Vec<String> {
    let mut rows: Vec<String> = Vec::new();
    let mut row = String::new();
    for word in line.split_whitespace() {
        let joined = if row.is_empty() { word.to_string() } else { format!("{row} {word}") };
        if measure(font, size, &joined) <= width {
            row = joined;
            continue;
        }
        if !row.is_empty() {
            rows.push(std::mem::take(&mut row));
        }
        for c in word.chars() {
            let mut longer = row.clone();
            longer.push(c);
            if measure(font, size, &longer) > width && !row.is_empty() {
                rows.push(std::mem::take(&mut row));
            }
            row.push(c);
        }
    }
    if !row.is_empty() {
        rows.push(row);
    }
    rows
}

fn measure(font: &FontRef<'static>, size: f32, line: &str) -> f32 {
    let scaled = font.as_scaled(PxScale::from(size));
    let mut width = 0.0;
    let mut previous = None;
    for c in line.chars() {
        let id = scaled.glyph_id(c);
        if let Some(previous) = previous {
            width += scaled.kern(previous, id);
        }
        width += scaled.h_advance(id);
        previous = Some(id);
    }
    width
}

fn draw(canvas: &mut RgbImage, font: &FontRef<'static>, size: f32, left: f32, baseline: f32, line: &str) {
    let scaled = font.as_scaled(PxScale::from(size));
    let mut pen = left;
    let mut previous = None;
    for c in line.chars() {
        let id = scaled.glyph_id(c);
        if let Some(previous) = previous {
            pen += scaled.kern(previous, id);
        }
        let glyph = id.with_scale_and_position(size, ab_glyph::point(pen, baseline));
        pen += scaled.h_advance(id);
        previous = Some(id);
        let Some(outline) = font.outline_glyph(glyph) else { continue };
        let bounds = outline.px_bounds();
        outline.draw(|gx, gy, coverage| {
            let (x, y) = (bounds.min.x as i32 + gx as i32, bounds.min.y as i32 + gy as i32);
            if x < 0 || y < 0 || x >= SIZE as i32 || y >= SIZE as i32 {
                return;
            }
            let pixel = canvas.get_pixel_mut(x as u32, y as u32);
            for channel in 0..3 {
                let mixed = f32::from(INK[channel]) * coverage + f32::from(pixel[channel]) * (1.0 - coverage);
                pixel[channel] = mixed.round() as u8;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decoded(jpeg: &[u8]) -> RgbImage {
        image::load_from_memory(jpeg).expect("a jpeg").to_rgb8()
    }

    #[test]
    fn text_makes_a_square_picture_with_ink_on_it() {
        let picture = decoded(&render_text("coolwave · pump IPC").unwrap());
        assert_eq!(picture.dimensions(), (SIZE, SIZE));
        assert!(picture.pixels().any(|p| p[0] > 150), "no text was drawn");
    }

    #[test]
    fn long_text_wraps_and_stays_inside_the_margins() {
        let line = "build finished with warnings in three crates and one test needs a look";
        let (size, rows) = fit(font(), line, SIZE as f32 - 2.0 * MARGIN);
        assert!(rows.len() > 1);
        assert!(size >= SMALLEST_TEXT);
        for row in &rows {
            assert!(measure(font(), size, row) <= SIZE as f32 - 2.0 * MARGIN + 1.0);
        }
        assert_eq!(rows.join(" "), line);
    }

    #[test]
    fn a_word_wider_than_the_screen_is_broken() {
        let word = "x".repeat(300);
        let rows = wrap(font(), 60.0, &word, 540.0);
        assert!(rows.len() > 1);
        assert_eq!(rows.concat(), word);
    }

    #[test]
    fn empty_text_is_refused() {
        assert!(render_text("   ").is_err());
    }

    #[test]
    fn a_wide_picture_is_cropped_to_the_square() {
        let dir = std::env::temp_dir().join(format!("coolwave-cover-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("wide.png");
        RgbImage::from_pixel(1600, 900, Rgb([200, 30, 30])).save(&path).unwrap();
        let picture = decoded(&render_image(&path).unwrap());
        assert_eq!(picture.dimensions(), (SIZE, SIZE));
        assert!(picture.get_pixel(360, 360)[0] > 150);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missing_picture_is_an_error() {
        assert!(render_image(Path::new("/nonexistent/none.png")).is_err());
    }
}
