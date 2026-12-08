//! Compares one gallery tile between the renderers: the browser's WebGPU, `wgpu`'s WebGL2, and
//! Skia's CPU raster backend. A click on a tile selects it, and a click on another tile moves the
//! comparison there. A click on the selected tile or outside the tiles and the box, or Esc, ends
//! the comparison. While a tile is selected, the other tiles fade out, and a box next to the tile
//! shows it as each renderer draws it, enlarged, with how their pixels differ. While the mouse is
//! over one of the box's images, every image shows the spot under it, enlarged [`ZOOM`] times.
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
use skia_safe::{IRect, Rect};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{
    CanvasRenderingContext2d, Document, DomRect, Element, Event, HtmlCanvasElement, KeyboardEvent,
    MouseEvent,
};

use crate::{canvas2d, gallery, listen};

/// How much the difference image amplifies a difference, so that one of a few levels shows.
const GAIN: u32 = 8;
/// The difference in any channel above which a pixel counts as differing.
const THRESHOLD: u8 = 8;
/// The space between the compared tile and the box, in CSS pixels.
const GAP: f32 = 16.0;
/// How many times the box's images enlarge the spot under the mouse.
const ZOOM: f32 = 4.0;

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
    /// The spot of the tile that the images enlarge, in tile pixels, set by the mouse events.
    zoom: Rc<Cell<Option<(f32, f32)>>>,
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
    /// A canvas outside the page that holds the whole image.
    image: HtmlCanvasElement,
    image_context: CanvasRenderingContext2d,
    /// The canvas on the page, which shows the image or an enlarged part of it.
    view: CanvasRenderingContext2d,
}

impl Panel {
    fn new(document: &Document, shows: Shows, container: &Element) -> Result<Self, JsValue> {
        let element = document.create_element("div")?;
        element.set_class_name(match shows {
            Shows::Tile(_) => "compare-box",
            Shows::Difference(..) => "compare-box compare-diff",
        });
        let title = document.create_element("div")?;
        title.set_class_name("compare-title");
        let canvas = tile_canvas(document)?;
        let image = tile_canvas(document)?;
        let note = document.create_element("div")?;
        note.set_class_name("compare-stats");
        element.append_child(&title)?;
        element.append_child(&canvas)?;
        element.append_child(&note)?;
        container.append_child(&element)?;
        let view = canvas2d::context(&canvas, false)?;
        // An enlarged image shows each tile pixel as a sharp square.
        view.set_image_smoothing_enabled(false);
        Ok(Self {
            shows,
            title,
            note,
            image_context: canvas2d::context(&image, false)?,
            image,
            view,
        })
    }

    /// Shows the image, or the part of it around `zoom` enlarged [`ZOOM`] times. The part stays
    /// within the image.
    fn show(&self, zoom: Option<(f32, f32)>) -> Result<(), JsValue> {
        let (width, height) = (self.image.width() as f32, self.image.height() as f32);
        let source = match zoom {
            Some((x, y)) => {
                let (w, h) = (width / ZOOM, height / ZOOM);
                Rect::from_xywh(
                    fit(x - w / 2.0, 0.0, width - w),
                    fit(y - h / 2.0, 0.0, height - h),
                    w,
                    h,
                )
            }
            None => Rect::from_wh(width, height),
        };
        let (width, height) = (width.into(), height.into());
        self.view.clear_rect(0.0, 0.0, width, height);
        self.view
            .draw_image_with_html_canvas_element_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
                &self.image,
                source.left.into(),
                source.top.into(),
                source.width().into(),
                source.height().into(),
                0.0,
                0.0,
                width,
                height,
            )
    }
}

/// A canvas of one tile's size.
fn tile_canvas(document: &Document) -> Result<HtmlCanvasElement, JsValue> {
    let (width, height) = gallery::tile_size();
    let canvas: HtmlCanvasElement = document.create_element("canvas")?.dyn_into()?;
    canvas.set_width(width);
    canvas.set_height(height);
    Ok(canvas)
}

impl Comparison {
    /// Adds the comparison's box to `views`, and starts following clicks on the tile hints, whose
    /// `data-tile` attribute names their tile, and the mouse over the box's images. `sides` holds one or two GPU renderers, then the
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

        let scratch = tile_canvas(document)?;
        let selected = Rc::new(Cell::new(None));
        follow_clicks(document, &selected)?;
        let zoom = Rc::new(Cell::new(None));
        follow_mouse(&container, &zoom)?;

        let (width, height) = gallery::tile_size();
        let pixel_bytes = (width * height * 4) as usize;
        Ok(Self {
            views: views.clone(),
            pixels: vec![vec![0; pixel_bytes]; sides.len()],
            sides,
            container,
            heading,
            panels,
            scratch: canvas2d::context(&scratch, true)?,
            selected,
            shown: None,
            zoom,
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
        let image_bounds = IRect::from_wh(bounds.width() as i32, bounds.height() as i32);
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
        let zoom = self.zoom.get();
        for panel in &self.panels {
            match panel.shows {
                Shows::Tile(side) => {
                    canvas2d::put_pixels(&panel.image_context, &self.pixels[side], image_bounds)?
                }
                Shows::Difference(a, b) => {
                    let stats = difference(&self.pixels[a], &self.pixels[b], &mut self.diff_pixels);
                    canvas2d::put_pixels(&panel.image_context, &self.diff_pixels, image_bounds)?;
                    panel.note.set_text_content(Some(&format!(
                        "{:.2} % of pixels differ by more than {THRESHOLD}, at most by {}. Red \
                         shows the difference ×{GAIN}.",
                        stats.differing as f64 / stats.pixels as f64 * 100.0,
                        stats.max,
                    )));
                }
            }
            panel.show(zoom)?;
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
        let local = |rect: DomRect| {
            Rect::from_xywh(
                (rect.left() - origin.left()) as f32,
                (rect.top() - origin.top()) as f32,
                rect.width() as f32,
                rect.height() as f32,
            )
        };
        let view = local(
            hint.parent_element()
                .ok_or("a tile hint without a frame")?
                .get_bounding_client_rect(),
        );
        let tile = local(hint.get_bounding_client_rect());
        let size = local(self.container.get_bounding_client_rect());
        let left = if tile.center_x() < view.center_x() {
            tile.right + GAP
        } else {
            tile.left - GAP - size.width()
        };
        let left = fit(left, view.left, view.right - size.width());
        let top = fit(
            tile.center_y() - size.height() / 2.0,
            view.top,
            view.bottom - size.height(),
        );
        self.container
            .set_attribute("style", &format!("left: {left}px; top: {top}px"))
    }
}

/// `value` limited to `min..=max`. If the range is empty, `max` wins. A box larger than the view
/// gives an empty range, on which `f32::clamp` would panic.
fn fit(value: f32, min: f32, max: f32) -> f32 {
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

/// Sets `selected` to the tile whose hint a click lands on, which also moves an open comparison to
/// another tile. A click on the selected tile or outside the tiles, or Esc, sets it to `None`. A
/// click inside the comparison's box changes nothing.
fn follow_clicks(document: &Document, selected: &Rc<Cell<Option<usize>>>) -> Result<(), JsValue> {
    listen(document, "click", {
        let selected = selected.clone();
        move |event: Event| {
            let target = event
                .target()
                .and_then(|target| target.dyn_into::<Element>().ok());
            if let Some(target) = &target
                && target.closest(".compare").ok().flatten().is_some()
            {
                return;
            }
            let tile: Option<usize> = target
                .and_then(|element| element.get_attribute("data-tile"))
                .and_then(|tile| tile.parse().ok());
            selected.set(tile.filter(|&tile| Some(tile) != selected.get()));
        }
    })?;
    let selected = selected.clone();
    listen(document, "keydown", move |event: KeyboardEvent| {
        if event.key() == "Escape" {
            selected.set(None);
        }
    })
}

/// Sets `zoom` to the spot of the tile under the mouse while the mouse is over one of the images in
/// `container`, and to `None` otherwise.
fn follow_mouse(container: &Element, zoom: &Rc<Cell<Option<(f32, f32)>>>) -> Result<(), JsValue> {
    listen(container, "mousemove", {
        let zoom = zoom.clone();
        move |event: MouseEvent| {
            let canvas = event
                .target()
                .and_then(|target| target.dyn_into::<HtmlCanvasElement>().ok());
            zoom.set(canvas.map(|canvas| {
                // The image's size on the page may differ from its size in tile pixels.
                let scale = |pixels: u32, css: i32| pixels as f32 / css.max(1) as f32;
                (
                    event.offset_x() as f32 * scale(canvas.width(), canvas.client_width()),
                    event.offset_y() as f32 * scale(canvas.height(), canvas.client_height()),
                )
            }));
        }
    })?;
    let zoom = zoom.clone();
    listen(container, "mouseleave", move |_: MouseEvent| zoom.set(None))
}
