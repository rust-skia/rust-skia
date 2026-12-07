//! Compares one gallery tile between two views. While the pointer is over a tile in either view,
//! the other tiles fade out, each view shows the tile enlarged over it, and a box between the views
//! shows how the tile's pixels differ, at the same size. Lines connect the enlarged tiles to the
//! difference.
//!
//! The difference is computed on the CPU from the canvases' pixels. The two views draw through
//! separate `wgpu` devices, which cannot share textures, so a GPU would have to receive both frames
//! from the CPU anyway. A canvas keeps its pixels readable only until the browser shows them, so
//! [`Comparison::update`] runs in the same task that drew the frame.

use std::cell::Cell;
use std::rc::Rc;

use wasm_bindgen::prelude::*;
use wasm_bindgen::{Clamped, JsCast};
use web_sys::{CanvasRenderingContext2d, Document, DomRect, Element, HtmlCanvasElement};

use crate::gallery;

/// How much the difference image amplifies a difference, so that one of a few levels shows.
const GAIN: u32 = 8;
/// The difference in any channel above which a pixel counts as differing.
const THRESHOLD: u8 = 8;
/// The space between an enlarged tile and the difference box, in CSS pixels.
const GAP: f64 = 16.0;
const SVG: &str = "http://www.w3.org/2000/svg";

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
    /// The enlarged tile of each view.
    zooms: [Panel; 2],
    /// The difference of the two tiles.
    diff: Panel,
    stats: Element,
    /// The lines from each enlarged tile to the difference.
    connectors: [Element; 2],
    /// A canvas of one tile's size that copies the tile out of a view's canvas, for reading.
    scratch: CanvasRenderingContext2d,
    /// The tile under the pointer, set by the pointer events.
    hovered: Rc<Cell<Option<usize>>>,
    /// The tile that the page shows as compared.
    shown: Option<usize>,
    /// The pixels of the difference image, reused between frames.
    diff_pixels: Vec<u8>,
}

/// A box over the views that shows one tile-sized image under a title.
struct Panel {
    element: Element,
    title: Element,
    canvas: HtmlCanvasElement,
    context: CanvasRenderingContext2d,
}

impl Panel {
    fn new(document: &Document, class: &str, parent: &Element) -> Result<Self, JsValue> {
        let (width, height) = gallery::tile_size();
        let element = document.create_element("div")?;
        element.set_class_name(class);
        let title = document.create_element("div")?;
        title.set_class_name("compare-title");
        let canvas: HtmlCanvasElement = document.create_element("canvas")?.dyn_into()?;
        canvas.set_width(width);
        canvas.set_height(height);
        element.append_child(&title)?;
        element.append_child(&canvas)?;
        parent.append_child(&element)?;
        Ok(Self {
            element,
            title,
            context: context_2d(&canvas, false)?,
            canvas,
        })
    }

    /// How far the panel's image is below the panel's top edge, and how tall it is, in CSS pixels.
    fn image_offset(&self) -> (f64, f64) {
        let image = self.canvas.get_bounding_client_rect();
        (
            image.top() - self.element.get_bounding_client_rect().top(),
            image.height(),
        )
    }

    /// Moves the panel's top-left corner to `(left, top)` in the coordinates of the views.
    fn place(&self, left: f64, top: f64) -> Result<(), JsValue> {
        self.element
            .set_attribute("style", &format!("left: {left}px; top: {top}px"))
    }
}

impl Comparison {
    /// Adds the boxes and lines to `views`, and starts following the pointer over the tile hints,
    /// whose `data-tile` attribute names their tile.
    pub fn new(document: &Document, views: &Element, sides: [Side; 2]) -> Result<Self, JsValue> {
        let svg = document.create_element_ns(Some(SVG), "svg")?;
        svg.set_attribute("class", "connectors")?;
        let connectors = [
            document.create_element_ns(Some(SVG), "path")?,
            document.create_element_ns(Some(SVG), "path")?,
        ];
        for connector in &connectors {
            svg.append_child(connector)?;
        }
        views.append_child(&svg)?;

        let zooms = [
            Panel::new(document, "compare-box", views)?,
            Panel::new(document, "compare-box", views)?,
        ];
        for (zoom, side) in zooms.iter().zip(&sides) {
            zoom.title.set_text_content(Some(side.name));
        }
        let diff = Panel::new(document, "compare-box compare-diff", views)?;
        let stats = document.create_element("div")?;
        stats.set_class_name("compare-stats");
        diff.element.append_child(&stats)?;

        let (width, height) = gallery::tile_size();
        let scratch: HtmlCanvasElement = document.create_element("canvas")?.dyn_into()?;
        scratch.set_width(width);
        scratch.set_height(height);

        let hovered = Rc::new(Cell::new(None));
        follow_pointer(views, &hovered)?;

        Ok(Self {
            views: views.clone(),
            sides,
            zooms,
            diff,
            stats,
            connectors,
            scratch: context_2d(&scratch, true)?,
            hovered,
            shown: None,
            diff_pixels: vec![0; (width * height * 4) as usize],
        })
    }

    /// Shows the tile under the pointer, compared in the frame that the views just drew.
    pub fn update(&mut self) -> Result<(), JsValue> {
        let hovered = self.hovered.get();
        if hovered != self.shown {
            self.highlight(self.shown, false)?;
            self.highlight(hovered, true)?;
            self.views
                .set_class_name(if hovered.is_some() { "comparing" } else { "" });
            self.shown = hovered;
        }
        let Some(tile) = hovered else {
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
        let stats = difference(&pixels[0], &pixels[1], &mut self.diff_pixels);
        let image = web_sys::ImageData::new_with_u8_clamped_array_and_sh(
            Clamped(&self.diff_pixels),
            w as u32,
            h as u32,
        )?;
        self.diff.context.put_image_data(&image, 0.0, 0.0)?;
        self.diff
            .title
            .set_text_content(Some(&format!("{name}: difference")));
        self.stats.set_text_content(Some(&format!(
            "{:.2} % of pixels differ by more than {THRESHOLD}, at most by {}. Red shows the \
             difference ×{GAIN}.",
            stats.differing as f64 / stats.pixels as f64 * 100.0,
            stats.max,
        )));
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

    /// Puts the difference in the middle between the views at the height of `tile`, each enlarged
    /// tile over its tile but clear of the difference, and the lines between them. Runs every
    /// frame, so the layout follows the window's size.
    fn place(&self, tile: usize) -> Result<(), JsValue> {
        let hints = self.hints(tile)?;
        let [left_hint, right_hint] = hints.as_slice() else {
            return Ok(());
        };
        let origin = self.views.get_bounding_client_rect();
        // Rectangles relative to the views, as the absolutely placed boxes need them.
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
        let tiles = [
            local(left_hint.get_bounding_client_rect()),
            local(right_hint.get_bounding_client_rect()),
        ];
        let diff_size = local(self.diff.element.get_bounding_client_rect());
        let zoom_size = local(self.zooms[0].element.get_bounding_client_rect());

        // Both enlarged tiles center on their tile's row and stay within their canvas. The views'
        // canvases are equally high, so both end up at the same height.
        let zoom_top = fit(
            tiles[0].center_y() - zoom_size.height / 2.0,
            canvases[0].top,
            canvases[0].bottom() - zoom_size.height,
        );
        // The difference's image lines up with the enlarged tiles' images. Its stats hang below.
        let (zoom_image_offset, image_height) = self.zooms[0].image_offset();
        let (diff_image_offset, _) = self.diff.image_offset();
        let middle = (canvases[0].right() + canvases[1].left) / 2.0;
        let diff = Rect {
            left: middle - diff_size.width / 2.0,
            top: zoom_top + zoom_image_offset - diff_image_offset,
            ..diff_size
        };
        self.diff.place(diff.left, diff.top)?;
        let image_middle = zoom_top + zoom_image_offset + image_height / 2.0;

        // Each enlarged tile centers on its tile, stays within its canvas, and leaves room for
        // the difference, which takes precedence when the window is narrow.
        let ranges = [
            (canvases[0].left, diff.left - GAP - zoom_size.width),
            (diff.right() + GAP, canvases[1].right() - zoom_size.width),
        ];
        for (i, (zoom, (min_left, max_left))) in self.zooms.iter().zip(ranges).enumerate() {
            let left = fit(
                tiles[i].center_x() - zoom_size.width / 2.0,
                min_left,
                max_left,
            );
            zoom.place(left, zoom_top)?;
            let (from, to) = if i == 0 {
                (left + zoom_size.width, diff.left)
            } else {
                (left, diff.right())
            };
            self.connectors[i]
                .set_attribute("d", &curve((from, image_middle), (to, image_middle)))?;
        }
        Ok(())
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

    fn center_x(&self) -> f64 {
        self.left + self.width / 2.0
    }

    fn center_y(&self) -> f64 {
        self.top + self.height / 2.0
    }
}

/// `value` limited to `min..=max`. If the range is empty, `max` wins.
fn fit(value: f64, min: f64, max: f64) -> f64 {
    value.max(min).min(max)
}

/// An SVG path from `from` to `to` that leaves and arrives horizontally.
fn curve(from: (f64, f64), to: (f64, f64)) -> String {
    let middle = (from.0 + to.0) / 2.0;
    format!(
        "M {} {} C {middle} {}, {middle} {}, {} {}",
        from.0, from.1, from.1, to.1, to.0, to.1
    )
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
        let faded = 255 - (255 - gray) / 4;
        let strength = (delta as u32 * GAIN).min(255);
        let mix = |to: u32| ((faded * (255 - strength) + to * strength) / 255) as u8;
        out.copy_from_slice(&[mix(220), mix(20), mix(20), 255]);
    }
    stats
}

/// Sets `hovered` to the tile whose hint the pointer enters, and to `None` when the pointer enters
/// a canvas where it has no tile, or leaves `views`. Between the views, the tile stays. The boxes let the pointer through, so the tile under the pointer is always the one
/// compared.
fn follow_pointer(views: &Element, hovered: &Rc<Cell<Option<usize>>>) -> Result<(), JsValue> {
    let over = {
        let hovered = hovered.clone();
        Closure::<dyn Fn(web_sys::Event)>::new(move |event: web_sys::Event| {
            let Some(element) = event
                .target()
                .and_then(|target| target.dyn_into::<Element>().ok())
            else {
                return;
            };
            if let Some(tile) = element
                .get_attribute("data-tile")
                .and_then(|tile| tile.parse().ok())
            {
                hovered.set(Some(tile));
            } else if element.tag_name() == "CANVAS" {
                // The hints cover every tile, so the canvas shows through only where the last
                // row has no tiles.
                hovered.set(None);
            }
        })
    };
    let leave = {
        let hovered = hovered.clone();
        Closure::<dyn Fn(web_sys::Event)>::new(move |_: web_sys::Event| hovered.set(None))
    };
    views.add_event_listener_with_callback("mouseover", over.as_ref().unchecked_ref())?;
    views.add_event_listener_with_callback("mouseleave", leave.as_ref().unchecked_ref())?;
    // The listeners live as long as the page.
    over.forget();
    leave.forget();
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
