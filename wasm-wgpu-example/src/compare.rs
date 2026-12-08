//! Compares one gallery tile between two views. A click on a tile in either view selects it, and
//! the next click anywhere, or Esc, ends the comparison. While a tile is selected, the other tiles
//! fade out, and one box between the views shows the tile in two rows of three images. The top row
//! holds each view's tile, enlarged, on either side of how their pixels differ. The bottom row
//! holds the tile as Skia draws it on the CPU, between how each view differs from it. A tile that
//! differs from the CPU's in both views points to Skia itself, one that differs in one view to
//! that view's backend.
//!
//! The differences are computed on the CPU from the canvases' pixels. The two views draw through
//! separate `wgpu` devices, which cannot share textures, so a GPU would have to receive both frames
//! from the CPU anyway. A canvas keeps its pixels readable only until the browser shows them, so
//! [`Comparison::update`] runs in the same task that drew the frame.

use std::cell::Cell;
use std::rc::Rc;

use skia_safe::{AlphaType, ColorType, ImageInfo, Surface, surfaces};
use wasm_bindgen::prelude::*;
use wasm_bindgen::{Clamped, JsCast};
use web_sys::{CanvasRenderingContext2d, Document, DomRect, Element, HtmlCanvasElement};

use crate::gallery;

/// How much the difference image amplifies a difference, so that one of a few levels shows.
const GAIN: u32 = 8;
/// The difference in any channel above which a pixel counts as differing.
const THRESHOLD: u8 = 8;

/// One view to compare: its canvas, and the name that labels its enlarged tile.
pub struct Side {
    pub canvas: HtmlCanvasElement,
    pub name: &'static str,
}

/// The comparison of the two views' gallery tiles. Created by [`Comparison::new`], and updated
/// after every frame by [`Comparison::update`].
pub struct Comparison {
    views: Element,
    sides: [Side; 2],
    /// The box that holds the panels.
    container: Element,
    /// The enlarged tile of each view.
    zooms: [Panel; 2],
    /// How the two views' tiles differ.
    diff: Panel,
    /// The tile drawn on the CPU.
    cpu: Panel,
    /// How each view's tile differs from the CPU's.
    cpu_diffs: [Panel; 2],
    /// A canvas of one tile's size that copies the tile out of a view's canvas, for reading.
    scratch: CanvasRenderingContext2d,
    /// The surface of one tile's size that the CPU draws the tile into.
    cpu_surface: Surface,
    /// What the CPU draws the tiles with.
    cpu_resources: gallery::Resources,
    /// The pixels of the CPU's tile, reused between frames.
    cpu_pixels: Vec<u8>,
    /// The tile that the user selected with a click, set by the click and key events.
    selected: Rc<Cell<Option<usize>>>,
    /// The tile that the page shows as compared.
    shown: Option<usize>,
    /// The pixels of a difference image, reused for each difference.
    diff_pixels: Vec<u8>,
}

/// A part of the comparison's box that shows one tile-sized image under a title.
struct Panel {
    title: Element,
    /// The text below the image, empty unless the panel shows a difference.
    note: Element,
    context: CanvasRenderingContext2d,
}

impl Panel {
    fn new(document: &Document, class: &str, container: &Element) -> Result<Self, JsValue> {
        let (width, height) = gallery::tile_size();
        let element = document.create_element("div")?;
        element.set_class_name(class);
        let title = document.create_element("div")?;
        title.set_class_name("compare-title");
        let canvas: HtmlCanvasElement = document.create_element("canvas")?.dyn_into()?;
        canvas.set_width(width);
        canvas.set_height(height);
        let note = document.create_element("div")?;
        note.set_class_name("compare-stats");
        element.append_child(&title)?;
        element.append_child(&canvas)?;
        element.append_child(&note)?;
        container.append_child(&element)?;
        Ok(Self {
            title,
            note,
            context: context_2d(&canvas, false)?,
        })
    }
}

impl Comparison {
    /// Adds the comparison's box to `views`, and starts following clicks on the tile hints, whose
    /// `data-tile` attribute names their tile. The CPU draws its tile with `cpu_resources`.
    pub fn new(
        document: &Document,
        views: &Element,
        sides: [Side; 2],
        cpu_resources: gallery::Resources,
    ) -> Result<Self, JsValue> {
        let container = document.create_element("div")?;
        container.set_class_name("compare");
        views.append_child(&container)?;
        // The panels fill the box's two rows from left to right, the views' tiles in the order of
        // the views.
        let panel = |class| Panel::new(document, class, &container);
        let left = panel("compare-box")?;
        let diff = panel("compare-box compare-diff")?;
        let right = panel("compare-box")?;
        let left_cpu_diff = panel("compare-box compare-diff")?;
        let cpu = panel("compare-box")?;
        let right_cpu_diff = panel("compare-box compare-diff")?;
        let zooms = [left, right];
        let cpu_diffs = [left_cpu_diff, right_cpu_diff];
        for ((zoom, cpu_diff), side) in zooms.iter().zip(&cpu_diffs).zip(&sides) {
            zoom.title.set_text_content(Some(side.name));
            cpu_diff
                .title
                .set_text_content(Some(&format!("{} − CPU", side.name)));
        }
        cpu.title.set_text_content(Some("CPU"));

        let (width, height) = gallery::tile_size();
        let scratch: HtmlCanvasElement = document.create_element("canvas")?.dyn_into()?;
        scratch.set_width(width);
        scratch.set_height(height);
        // RGBA, as the browser's image data. The tiles are opaque, so premultiplying changes
        // nothing.
        let cpu_info = ImageInfo::new(
            (width as i32, height as i32),
            ColorType::RGBA8888,
            AlphaType::Premul,
            None,
        );
        let cpu_surface = surfaces::raster(&cpu_info, None, None).ok_or("no CPU surface")?;

        let selected = Rc::new(Cell::new(None));
        follow_clicks(document, &selected)?;

        let pixel_bytes = (width * height * 4) as usize;
        Ok(Self {
            views: views.clone(),
            sides,
            container,
            zooms,
            diff,
            cpu,
            cpu_diffs,
            scratch: context_2d(&scratch, true)?,
            cpu_surface,
            cpu_resources,
            cpu_pixels: vec![0; pixel_bytes],
            selected,
            shown: None,
            diff_pixels: vec![0; pixel_bytes],
        })
    }

    /// Shows the selected tile, compared in the frame that the views just drew at `seconds`.
    pub fn update(&mut self, seconds: f64) -> Result<(), JsValue> {
        let selected = self.selected.get();
        if selected != self.shown {
            self.highlight(self.shown, false)?;
            self.highlight(selected, true)?;
            self.views
                .set_class_name(if selected.is_some() { "comparing" } else { "" });
            self.shown = selected;
        }
        let Some(tile) = selected else {
            return Ok(());
        };
        let Some((bounds, name, _)) = gallery::tiles().nth(tile) else {
            return Ok(());
        };
        let (x, y, w, h) = (
            bounds.left.into(),
            bounds.top.into(),
            bounds.width().into(),
            bounds.height().into(),
        );
        let mut pixels = Vec::with_capacity(2);
        for (side, zoom) in self.sides.iter().zip(&self.zooms) {
            self.scratch
                .draw_image_with_html_canvas_element_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
                    &side.canvas,
                    x,
                    y,
                    w,
                    h,
                    0.0,
                    0.0,
                    w,
                    h,
                )?;
            let image = self.scratch.get_image_data(0.0, 0.0, w, h)?;
            zoom.context.put_image_data(&image, 0.0, 0.0)?;
            pixels.push(image.data().0);
        }

        gallery::draw_tile(
            self.cpu_surface.canvas(),
            &self.cpu_resources,
            tile,
            seconds as f32,
        );
        let info = self.cpu_surface.image_info();
        let row_bytes = info.min_row_bytes();
        if !self
            .cpu_surface
            .read_pixels(&info, &mut self.cpu_pixels, row_bytes, (0, 0))
        {
            return Err("the CPU's tile could not be read".into());
        }
        put_pixels(&self.cpu.context, &self.cpu_pixels, w, h)?;

        self.diff.title.set_text_content(Some(&format!(
            "{name}: {} − {}",
            self.sides[0].name, self.sides[1].name
        )));
        let comparisons = [
            (&self.diff, &pixels[0], &pixels[1]),
            (&self.cpu_diffs[0], &pixels[0], &self.cpu_pixels),
            (&self.cpu_diffs[1], &pixels[1], &self.cpu_pixels),
        ];
        for (panel, a, b) in comparisons {
            let stats = difference(a, b, &mut self.diff_pixels);
            put_pixels(&panel.context, &self.diff_pixels, w, h)?;
            panel.note.set_text_content(Some(&format!(
                "{:.2} % of pixels differ by more than {THRESHOLD}, at most by {}. Red shows \
                 the difference ×{GAIN}.",
                stats.differing as f64 / stats.pixels as f64 * 100.0,
                stats.max,
            )));
        }
        self.place(tile)
    }

    /// Marks the hints of `tile` in both views as compared, or unmarks them.
    fn highlight(&self, tile: Option<usize>, active: bool) -> Result<(), JsValue> {
        let Some(tile) = tile else {
            return Ok(());
        };
        for hint in self.hints(tile)? {
            hint.set_class_name(if active { "hint active" } else { "hint" });
        }
        Ok(())
    }

    /// The hint elements of `tile`, one in each view.
    fn hints(&self, tile: usize) -> Result<Vec<Element>, JsValue> {
        let nodes = self
            .views
            .query_selector_all(&format!(".hint[data-tile=\"{tile}\"]"))?;
        Ok((0..nodes.length())
            .filter_map(|i| nodes.item(i)?.dyn_into::<Element>().ok())
            .collect())
    }

    /// Puts the box in the middle between the views at the height of `tile`, within the views'
    /// canvases. Runs every frame, so the layout follows the window's size.
    fn place(&self, tile: usize) -> Result<(), JsValue> {
        let hints = self.hints(tile)?;
        let [left_hint, _] = hints.as_slice() else {
            return Ok(());
        };
        let origin = self.views.get_bounding_client_rect();
        // Rectangles relative to the views, as the absolutely placed box needs them.
        let local = |rect: DomRect| Rect {
            left: rect.left() - origin.left(),
            top: rect.top() - origin.top(),
            width: rect.width(),
            height: rect.height(),
        };
        let canvases = [
            local(self.sides[0].canvas.get_bounding_client_rect()),
            local(self.sides[1].canvas.get_bounding_client_rect()),
        ];
        let tile = local(left_hint.get_bounding_client_rect());
        let size = local(self.container.get_bounding_client_rect());
        // The views' canvases are equally high, so the first one bounds the box for both.
        let top = fit(
            tile.center_y() - size.height / 2.0,
            canvases[0].top,
            canvases[0].bottom() - size.height,
        );
        // The panels are equally wide, so the box's middle is the difference's middle.
        let middle = (canvases[0].right() + canvases[1].left) / 2.0;
        let left = middle - size.width / 2.0;
        self.container
            .set_attribute("style", &format!("left: {left}px; top: {top}px"))
    }
}

/// A rectangle in CSS pixels, relative to the views.
#[derive(Clone, Copy)]
struct Rect {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
}

impl Rect {
    fn right(&self) -> f64 {
        self.left + self.width
    }

    fn bottom(&self) -> f64 {
        self.top + self.height
    }

    fn center_y(&self) -> f64 {
        self.top + self.height / 2.0
    }
}

/// `value` limited to `min..=max`. If the range is empty, `max` wins.
fn fit(value: f64, min: f64, max: f64) -> f64 {
    value.max(min).min(max)
}

/// How two images differ.
struct Stats {
    pixels: usize,
    /// The pixels that differ by more than [`THRESHOLD`] in a channel.
    differing: usize,
    /// The largest difference in any channel.
    max: u8,
}

/// Writes into `out` an image of how the RGBA pixels `a` and `b` differ: `a` faded to light gray,
/// with red over it as strong as the difference times [`GAIN`].
fn difference(a: &[u8], b: &[u8], out: &mut [u8]) -> Stats {
    let mut stats = Stats {
        pixels: a.len() / 4,
        differing: 0,
        max: 0,
    };
    for ((a, b), out) in a
        .chunks_exact(4)
        .zip(b.chunks_exact(4))
        .zip(out.chunks_exact_mut(4))
    {
        let delta = (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0);
        stats.max = stats.max.max(delta);
        if delta > THRESHOLD {
            stats.differing += 1;
        }
        let gray = (a[0] as u32 * 54 + a[1] as u32 * 183 + a[2] as u32 * 19) >> 8;
        let faded = 255 - (255 - gray) / 8;
        let strength = (delta as u32 * GAIN).min(255);
        let mix = |to: u32| ((faded * (255 - strength) + to * strength) / 255) as u8;
        out.copy_from_slice(&[mix(220), mix(20), mix(20), 255]);
    }
    stats
}

/// Puts the RGBA `pixels` of a `width` × `height` image into `context`.
fn put_pixels(
    context: &CanvasRenderingContext2d,
    pixels: &[u8],
    width: f64,
    height: f64,
) -> Result<(), JsValue> {
    let image = web_sys::ImageData::new_with_u8_clamped_array_and_sh(
        Clamped(pixels),
        width as u32,
        height as u32,
    )?;
    context.put_image_data(&image, 0.0, 0.0)
}

/// Sets `selected` to the tile whose hint a click lands on, when no tile is selected. Otherwise a
/// click anywhere, or Esc, sets it to `None`. The boxes let clicks through to the hints below them.
fn follow_clicks(document: &Document, selected: &Rc<Cell<Option<usize>>>) -> Result<(), JsValue> {
    let click = {
        let selected = selected.clone();
        Closure::<dyn Fn(web_sys::Event)>::new(move |event: web_sys::Event| {
            if selected.get().is_some() {
                selected.set(None);
                return;
            }
            let tile = event
                .target()
                .and_then(|target| target.dyn_into::<Element>().ok())
                .and_then(|element| element.get_attribute("data-tile"))
                .and_then(|tile| tile.parse().ok());
            selected.set(tile);
        })
    };
    let key = {
        let selected = selected.clone();
        Closure::<dyn Fn(web_sys::KeyboardEvent)>::new(move |event: web_sys::KeyboardEvent| {
            if event.key() == "Escape" {
                selected.set(None);
            }
        })
    };
    document.add_event_listener_with_callback("click", click.as_ref().unchecked_ref())?;
    document.add_event_listener_with_callback("keydown", key.as_ref().unchecked_ref())?;
    // The listeners live as long as the page.
    click.forget();
    key.forget();
    Ok(())
}

/// The 2D context of `canvas`, which the browser keeps on the CPU if `read_often`.
fn context_2d(
    canvas: &HtmlCanvasElement,
    read_often: bool,
) -> Result<CanvasRenderingContext2d, JsValue> {
    let options = js_sys::Object::new();
    js_sys::Reflect::set(&options, &"willReadFrequently".into(), &read_often.into())?;
    canvas
        .get_context_with_context_options("2d", &options)?
        .ok_or("no 2D context")?
        .dyn_into()
        .map_err(Into::into)
}
