//! The CPU renderer: Skia's raster backend draws into memory, and the page copies the drawn pixels
//! into a 2D canvas.

use skia_safe::{AlphaType, ColorType, IRect, ImageInfo, Surface, surfaces};
use wasm_bindgen::prelude::*;
use wasm_bindgen::{Clamped, JsCast};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, ImageData};

use crate::{Content, gallery};

/// A canvas that Skia's raster backend draws into.
pub struct CpuView {
    pub canvas: HtmlCanvasElement,
    context: CanvasRenderingContext2d,
    /// The surface in memory of the canvas's size, in RGBA as the browser's image data. The scenes
    /// are opaque, so premultiplying changes nothing.
    surface: Surface,
    /// The gallery's images and fonts. `None` draws the icon.
    resources: Option<gallery::Resources>,
    /// The pixels copied from `surface` into the canvas, reused between frames.
    pixels: Vec<u8>,
}

impl CpuView {
    /// Draws into `canvas`, which must not have a context yet.
    pub fn new(
        canvas: HtmlCanvasElement,
        resources: Option<gallery::Resources>,
    ) -> Result<Self, JsValue> {
        let info = ImageInfo::new(
            (canvas.width() as i32, canvas.height() as i32),
            ColorType::RGBA8888,
            AlphaType::Premul,
            None,
        );
        let surface = surfaces::raster(&info, None, None).ok_or("no CPU surface")?;
        let context = canvas
            .get_context("2d")?
            .ok_or("no 2D context")?
            .dyn_into()?;
        Ok(Self {
            canvas,
            context,
            surface,
            resources,
            pixels: Vec::new(),
        })
    }

    /// Draws `content` at `seconds`, and copies the pixels it drew into the canvas.
    pub fn draw(&mut self, content: Content, seconds: f64) -> Result<(), JsValue> {
        crate::draw_content(
            self.surface.canvas(),
            self.resources.as_ref(),
            content,
            seconds,
        )?;
        // Only what `content` drew is copied.
        let bounds = match content {
            Content::Scene => IRect::from_wh(self.surface.width(), self.surface.height()),
            Content::Tile(tile) => {
                let (bounds, ..) = gallery::tiles().nth(tile).ok_or("no such tile")?;
                bounds.round()
            }
        };
        let info = self.surface.image_info().with_dimensions(bounds.size());
        let row_bytes = info.min_row_bytes();
        self.pixels.resize(row_bytes * bounds.height() as usize, 0);
        if !self.surface.read_pixels(
            &info,
            &mut self.pixels,
            row_bytes,
            (bounds.left, bounds.top),
        ) {
            return Err("the CPU's pixels could not be read".into());
        }
        let image = ImageData::new_with_u8_clamped_array_and_sh(
            Clamped(&self.pixels),
            bounds.width() as u32,
            bounds.height() as u32,
        )?;
        self.context
            .put_image_data(&image, bounds.left.into(), bounds.top.into())
    }
}
