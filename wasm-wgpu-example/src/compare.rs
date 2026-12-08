//! Compares one gallery tile between the renderers: the browser's WebGPU, `wgpu`'s WebGL2, and
//! Skia's CPU raster backend. A click on a tile selects it, and the next click anywhere, or Esc,
//! ends the comparison. While a tile is selected, the other tiles fade out, and a box next to the
//! tile shows it as each renderer draws it, enlarged, with how their pixels differ.
//!
//! With all three renderers, the box has two rows. The top row holds the two GPU renderers' tiles
//! on either side of how they differ. The bottom row holds the CPU's tile between how each GPU
//! renderer differs from it. A tile that differs from the CPU's on both GPU renderers points to
//! Skia itself, one that differs on one of them to that backend. With one GPU renderer, the box
//! has the top row only, with the GPU renderer's tile, the difference, and the CPU's tile.
//!
//! The differences are computed on the CPU from the canvases' pixels. The renderers draw through
//! separate `wgpu` devices, which cannot share textures, so a GPU would have to receive all frames
//! from the CPU anyway. A canvas keeps its pixels readable only until the browser shows them, so
//! [`Comparison::update`] runs in the same task that drew the frame.

use std::cell::Cell;
use std::rc::Rc;

use js_sys::Uint8ClampedArray;
use wasm_bindgen::prelude::*;
use wasm_bindgen::{Clamped, JsCast};
use web_sys::{CanvasRenderingContext2d, Document, DomRect, Element, HtmlCanvasElement};

use crate::gallery;

/// How much the difference image amplifies a difference, so that one of a few levels shows.
const GAIN: u32 = 8;
/// The difference in any channel above which a pixel counts as differing.
const THRESHOLD: u8 = 8;
/// The space between the compared tile and the box, in CSS pixels.
const GAP: f64 = 16.0;

/// One renderer to compare: the canvas it draws the gallery into, and its name, which labels its
/// tile.
pub struct Side {
    pub canvas: HtmlCanvasElement,
    pub name: &'static str,
}

/// The comparison of the renderers' gallery tiles. Created by [`Comparison::new`], and updated
/// after every frame by [`Comparison::update`].
pub struct Comparison {
    views: Element,
    /// The GPU renderers, then the CPU, the reference.
    sides: Vec<Side>,
    /// The box that holds the heading and the panels.
    container: Element,
    /// The line above the panels that names the compared tile.
    heading: Element,
    /// The panels, in the order in which they fill the box's rows from left to right.
    panels: Vec<Panel>,
    /// A canvas of one tile's size that copies the tile out of a renderer's canvas, for reading.
    scratch: CanvasRenderingContext2d,
    /// The tile that the user selected with a click, set by the click and key events.
    selected: Rc<Cell<Option<usize>>>,
    /// The tile that the page shows as compared.
    shown: Option<usize>,
    /// The pixels of each side's tile, reused between frames.
    pixels: Vec<Vec<u8>>,
    /// The pixels of a difference image, reused for each difference.
    diff_pixels: Vec<u8>,
}

/// What a panel shows.
#[derive(Clone, Copy)]
enum Shows {
    /// The tile of the side with this index.
    Tile(usize),
    /// How the tiles of the sides with these indices differ.
    Difference(usize, usize),
}

/// A part of the comparison's box that shows one tile-sized image under a title.
struct Panel {
    shows: Shows,
    title: Element,
    /// The text below the image, empty unless the panel shows a difference.
    note: Element,
    context: CanvasRenderingContext2d,
}

impl Panel {
    fn new(document: &Document, shows: Shows, container: &Element) -> Result<Self, JsValue> {
        let (width, height) = gallery::tile_size();
        let element = document.create_element("div")?;
        element.set_class_name(match shows {
            Shows::Tile(_) => "compare-box",
            Shows::Difference(..) => "compare-box compare-diff",
        });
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
            shows,
            title,
            note,
            context: context_2d(&canvas, false)?,
        })
    }
}

impl Comparison {
    /// Adds the comparison's box to `views`, and starts following clicks on the tile hints, whose
    /// `data-tile` attribute names their tile. `sides` holds one or two GPU renderers, then the
    /// CPU.
    pub fn new(document: &Document, views: &Element, sides: Vec<Side>) -> Result<Self, JsValue> {
        let layout: &[Shows] = match sides.len() {
            2 => &[Shows::Tile(0), Shows::Difference(0, 1), Shows::Tile(1)],
            3 => &[
                Shows::Tile(0),
                Shows::Difference(0, 1),
                Shows::Tile(1),
                Shows::Difference(0, 2),
                Shows::Tile(2),
                Shows::Difference(1, 2),
            ],
            count => return Err(format!("cannot compare {count} renderers").into()),
        };
        let container = document.create_element("div")?;
        container.set_class_name("compare");
        views.append_child(&container)?;
        let heading = document.create_element("div")?;
        heading.set_class_name("compare-heading");
        container.append_child(&heading)?;
        let panels = layout
            .iter()
            .map(|&shows| Panel::new(document, shows, &container))
            .collect::<Result<Vec<_>, _>>()?;
        for panel in &panels {
            let title = match panel.shows {
                Shows::Tile(side) => sides[side].name.to_owned(),
                Shows::Difference(a, b) => format!("{} − {}", sides[a].name, sides[b].name),
            };
            panel.title.set_text_content(Some(&title));
        }

        let (width, height) = gallery::tile_size();
        let scratch: HtmlCanvasElement = document.create_element("canvas")?.dyn_into()?;
        scratch.set_width(width);
        scratch.set_height(height);

        let selected = Rc::new(Cell::new(None));
        follow_clicks(document, &selected)?;

        let pixel_bytes = (width * height * 4) as usize;
        Ok(Self {
            views: views.clone(),
            pixels: vec![vec![0; pixel_bytes]; sides.len()],
            sides,
            container,
            heading,
            panels,
            scratch: context_2d(&scratch, true)?,
            selected,
            shown: None,
            diff_pixels: vec![0; pixel_bytes],
        })
    }

    /// The tile that the user selected, which every renderer draws before [`Comparison::update`].
    pub fn selected(&self) -> Option<usize> {
        self.selected.get()
    }

    /// Shows the selected tile, compared in the frame that the renderers just drew.
    pub fn update(&mut self) -> Result<(), JsValue> {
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
        self.heading.set_text_content(Some(name));
        let (x, y, w, h) = (
            bounds.left.into(),
            bounds.top.into(),
            bounds.width().into(),
            bounds.height().into(),
        );
        for (side, pixels) in self.sides.iter().zip(&mut self.pixels) {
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
            // `ImageData::data` would copy the pixels into a new `Vec`, so the JavaScript array
            // is copied into `pixels` directly.
            js_sys::Reflect::get(&image, &"data".into())?
                .unchecked_into::<Uint8ClampedArray>()
                .copy_to(pixels);
        }
        for panel in &self.panels {
            match panel.shows {
                Shows::Tile(side) => put_pixels(&panel.context, &self.pixels[side], w, h)?,
                Shows::Difference(a, b) => {
                    let stats = difference(&self.pixels[a], &self.pixels[b], &mut self.diff_pixels);
                    put_pixels(&panel.context, &self.diff_pixels, w, h)?;
                    panel.note.set_text_content(Some(&format!(
                        "{:.2} % of pixels differ by more than {THRESHOLD}, at most by {}. Red \
                         shows the difference ×{GAIN}.",
                        stats.differing as f64 / stats.pixels as f64 * 100.0,
                        stats.max,
                    )));
                }
            }
        }
        self.place(tile)
    }

    /// Marks the hint of `tile` as compared, or unmarks it.
    fn highlight(&self, tile: Option<usize>, active: bool) -> Result<(), JsValue> {
        let Some(tile) = tile else {
            return Ok(());
        };
        if let Some(hint) = self.hint(tile)? {
            hint.set_class_name(if active { "hint active" } else { "hint" });
        }
        Ok(())
    }

    /// The hint element of `tile`.
    fn hint(&self, tile: usize) -> Result<Option<Element>, JsValue> {
        self.views
            .query_selector(&format!(".hint[data-tile=\"{tile}\"]"))
    }

    /// Puts the box next to `tile`, on the side of the view with more room, centered on the tile's
    /// row and within the view. Runs every frame, so the layout follows the window's size.
    fn place(&self, tile: usize) -> Result<(), JsValue> {
        let Some(hint) = self.hint(tile)? else {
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
        let view = local(
            hint.parent_element()
                .ok_or("a tile hint without a frame")?
                .get_bounding_client_rect(),
        );
        let tile = local(hint.get_bounding_client_rect());
        let size = local(self.container.get_bounding_client_rect());
        let left = if tile.center_x() < view.center_x() {
            tile.right() + GAP
        } else {
            tile.left - GAP - size.width
        };
        let left = fit(left, view.left, view.right() - size.width);
        let top = fit(
            tile.center_y() - size.height / 2.0,
            view.top,
            view.bottom() - size.height,
        );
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
