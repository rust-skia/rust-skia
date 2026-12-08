//! The 2D canvases that show pixels the module computed on the CPU: the frames of the CPU renderer
//! and the images of the comparison.

use skia_safe::IRect;
use wasm_bindgen::prelude::*;
use wasm_bindgen::{Clamped, JsCast};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, ImageData};

/// The 2D context of `canvas`, which the browser keeps on the CPU if `read_often`.
pub fn context(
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

/// Puts the RGBA `pixels` of an image of the size of `bounds` into `context`, at the top left
/// corner of `bounds`.
pub fn put_pixels(
    context: &CanvasRenderingContext2d,
    pixels: &[u8],
    bounds: IRect,
) -> Result<(), JsValue> {
    let image = ImageData::new_with_u8_clamped_array_and_sh(
        Clamped(pixels),
        bounds.width() as u32,
        bounds.height() as u32,
    )?;
    context.put_image_data(&image, bounds.left.into(), bounds.top.into())
}
