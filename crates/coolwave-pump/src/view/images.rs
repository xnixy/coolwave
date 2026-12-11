//! The pictures the page draws a screen with: the chosen file's preview, the dashboard's
//! background, and the widgets over either, drawn by the same code that draws them for the screen,
//! so the window shows what the screen will.
//!
//! GPUI keeps each picture it has drawn on the GPU until it is told to let it go, so a picture that
//! is replaced is retired here and handed back to the window (`take_retired`).

use crate::layout::{Background, Size, Widget};
use crate::panel;
use crate::stats::Readings;
use coolwave_gpui::gpui::RenderImage;
use image::{Frame, RgbaImage};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Readings are drawn again this often while nothing moves.
const REFRESH: Duration = Duration::from_secs(1);
/// While a widget is dragged, its picture is drawn again at most this often.
const DRAG_FRAME: Duration = Duration::from_millis(40);

/// An RGBA image as GPUI draws it, in BGRA.
pub fn render_image(mut image: RgbaImage) -> Arc<RenderImage> {
    for pixel in image.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![Frame::new(image)]))
}

/// A JPEG preview, decoded.
pub fn decode(jpeg: &[u8]) -> Option<Arc<RenderImage>> {
    let image = image::load_from_memory(jpeg).ok()?.into_rgba8();
    Some(render_image(image))
}

/// An image's size in pixels.
pub fn size_of(image: &RenderImage) -> (f32, f32) {
    let size = image.size(0);
    (size.width.0 as f32, size.height.0 as f32)
}

struct Drawn {
    widgets: Vec<Widget>,
    at: Instant,
    image: Arc<RenderImage>,
}

/// The drawn widgets and background, kept between frames.
#[derive(Default)]
pub struct Painter {
    overlay: [Option<Drawn>; 2],
    background: Option<((Background, (u32, u32)), Arc<RenderImage>)>,
    retired: Vec<Arc<RenderImage>>,
}

impl Painter {
    /// The widgets on a canvas (0 the dashboard, 1 the picture), drawn again when they changed
    /// or the readings are a second old. `dragging` draws a moving widget less often.
    pub fn overlay(
        &mut self,
        slot: usize,
        widgets: &[Widget],
        readings: Option<&Readings>,
        size: Size,
        dragging: bool,
    ) -> Arc<RenderImage> {
        let stale = self.overlay[slot].as_ref().is_none_or(|drawn| {
            let age = drawn.at.elapsed();
            age >= REFRESH || (drawn.widgets != widgets && (!dragging || age >= DRAG_FRAME))
        });
        if stale {
            let fallback = Readings::default();
            let image = render_image(panel::overlay(readings.unwrap_or(&fallback), widgets, size));
            let old = self.overlay[slot].replace(Drawn { widgets: widgets.to_vec(), at: Instant::now(), image });
            if let Some(old) = old {
                self.retired.push(old.image);
            }
        }
        self.overlay[slot].as_ref().expect("drawn above").image.clone()
    }

    /// The dashboard's background.
    pub fn background(&mut self, background: Background, size: Size) -> Arc<RenderImage> {
        let key = (background, (size.w as u32, size.h as u32));
        if self.background.as_ref().is_none_or(|(drawn, _)| *drawn != key) {
            let image = render_image(panel::backdrop(background, size));
            if let Some((_, old)) = self.background.replace((key, image)) {
                self.retired.push(old);
            }
        }
        self.background.as_ref().expect("drawn above").1.clone()
    }

    /// A picture the window drew and no longer will.
    pub fn retire(&mut self, image: Arc<RenderImage>) {
        self.retired.push(image);
    }

    pub fn take_retired(&mut self) -> Vec<Arc<RenderImage>> {
        std::mem::take(&mut self.retired)
    }

    /// Forget everything: the window that drew it closed, and its GPU memory with it.
    pub fn clear(&mut self) {
        self.overlay = [None, None];
        self.background = None;
        self.retired.clear();
    }
}
