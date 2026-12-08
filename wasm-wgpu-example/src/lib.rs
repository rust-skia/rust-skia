//! Draws with Graphite through `wgpu` in the browser, from a `wasm32-unknown-unknown` module that
//! wasm-bindgen processes.
//!
//! The page shows one view, which the buttons in its menu bar let the browser's WebGPU, `wgpu`'s
//! WebGL2 backend, or Skia's raster backend on the CPU draw (see `selector`). Each of them draws
//! into a canvas of its own, and the page hides the others. They draw only the tile that the
//! comparison shows (see `compare`).
//!
//! The page's query string selects what runs:
//!
//! - `backend=webgpu`, `backend=webgl`, or `backend=cpu` selects what draws the view at the start.
//!   `backend=auto`, the default, selects WebGPU where the browser has it, and WebGL2 otherwise.
//! - `scene=gallery`, the default, draws a tile for each group of Skia features (see `gallery`),
//!   and `scene=icon` draws the animated rust-skia icon.
//! - `frames=N` stops after N frames, which leaves a still image to inspect. The view's canvas
//!   then keeps its last frame as a PNG data URL in its `data-snapshot` attribute, which a script
//!   can read. A GPU canvas itself cannot be read back after the browser has shown it.
//!
//! The Space key stops the animation and starts it again (see `clock`).

mod canvas2d;
mod clock;
mod compare;
mod cpu;
mod gallery;
#[cfg(feature = "full")]
mod modules;
mod query;
mod selector;
mod view;

use skia_safe::{Color, wgpu};
use wasm_bindgen::JsCast;
use wasm_bindgen::convert::FromWasmAbi;
use wasm_bindgen::prelude::*;

/// The frame rate and tempo of the logo animation, as in the `gl-window` example of `skia-safe`.
const LOGO_FPS: usize = 180;
const LOGO_BPM: usize = 60;
/// The number of frames after which the animation repeats seamlessly: one revolution of the
/// chain ring, 360 / (12 · 60/60/180).
const LOGO_FRAMES: usize = 5400;

/// What draws a view: one of the browser's GPU interfaces through `wgpu`, or Skia's raster backend
/// on the CPU.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Backend {
    WebGpu,
    WebGl,
    Cpu,
}

/// What the page draws, which the query parameter `scene` selects.
#[derive(Clone, Copy, PartialEq)]
enum Scene {
    Gallery,
    Icon,
}

/// What a renderer draws in a frame.
#[derive(Clone, Copy)]
enum Content {
    /// The whole scene, for the visible view.
    Scene,
    /// One gallery tile in its place, for the comparison.
    Tile(usize),
}

#[wasm_bindgen(start)]
pub async fn start() -> Result<(), JsValue> {
    console_error_panic_hook::set_once();
    let window = web_sys::window().ok_or("no window")?;
    let document = window.document().ok_or("no document")?;
    let query = query::parse(&window.location().search()?);
    let views_element = document
        .get_element_by_id("views")
        .ok_or("no element with the id `views`")?;
    let (frame, caption) = append_view_element(&document, &views_element)?;
    let size = match query.scene {
        Scene::Gallery => gallery::size(),
        Scene::Icon => (512, 512),
    };
    match query.scene {
        Scene::Gallery => add_tile_hints(&document, &frame, size)?,
        Scene::Icon => frame.set_class_name("frame icon"),
    }

    // Every renderer draws into a canvas of its own, and the selector shows one of them. A
    // backend that the browser lacks, or that fails, is disabled in the selector.
    let mut renderers = Vec::new();
    let mut unavailable_backends = Vec::new();
    for (backend, wgpu_backends) in [
        (Backend::WebGpu, wgpu::Backends::BROWSER_WEBGPU),
        (Backend::WebGl, wgpu::Backends::GL),
    ] {
        let canvas = append_canvas(&document, &frame, size)?;
        let result = match unavailable(&document, backend).await {
            Some(reason) => Err(JsValue::from_str(&reason)),
            None => view::View::new(canvas.clone(), backend, wgpu_backends, query.scene).await,
        };
        match result {
            Ok(view) => renderers.push(view::Renderer::Gpu(view)),
            Err(error) => {
                canvas.remove();
                let reason = format!("No {} view. {}", backend.name(), describe(&error));
                web_sys::console::warn_1(&reason.as_str().into());
                unavailable_backends.push((backend, reason));
            }
        }
    }
    let resources = (query.scene == Scene::Gallery).then(|| gallery::Resources::load(None));
    let canvas = append_canvas(&document, &frame, size)?;
    renderers.push(view::Renderer::Cpu(cpu::CpuView::new(canvas, resources)?));

    let available = |backend| {
        renderers
            .iter()
            .any(|renderer| renderer.backend() == backend)
    };
    let initial = match query.backend {
        Some(backend) if available(backend) => backend,
        requested => {
            if let Some(backend) = requested {
                web_sys::console::warn_1(&format!("No {} view.", backend.name()).into());
            }
            renderers[0].backend()
        }
    };
    let selector = selector::Selector::new(&document, initial, &unavailable_backends)?;

    // The comparison needs a GPU renderer next to the CPU.
    let mut comparison = if query.scene == Scene::Gallery && renderers.len() > 1 {
        let sides = renderers.iter().map(view::Renderer::side).collect();
        Some(compare::Comparison::new(&document, &views_element, sides)?)
    } else {
        None
    };

    let mut clock = clock::Clock::new(
        &document,
        window.performance().ok_or("no performance clock")?,
    )?;
    let mut shown = None;
    let frames = query.frames.unwrap_or(u32::MAX);
    for frame in 0..frames {
        next_animation_frame(&window).await?;
        let seconds = clock.tick();
        let chosen = selector.chosen();
        if shown != Some(chosen) {
            for renderer in &renderers {
                renderer.canvas().set_hidden(renderer.backend() != chosen);
                if renderer.backend() == chosen {
                    show(&caption, &renderer.description());
                }
            }
            shown = Some(chosen);
        }
        // The other renderers draw only the compared tile.
        let compared = comparison.as_ref().and_then(compare::Comparison::selected);
        for renderer in &mut renderers {
            let content = if renderer.backend() == chosen {
                Some(Content::Scene)
            } else {
                compared.map(Content::Tile)
            };
            if let Some(content) = content {
                renderer.draw(content, seconds)?;
            }
            if renderer.backend() == chosen && query.frames.is_some() && frame + 1 == frames {
                keep_snapshot(renderer.canvas())?;
            }
        }
        if let Some(comparison) = &mut comparison {
            comparison.update()?;
        }
    }
    // A Graphite context that never yields aborts when it is dropped with GPU work in flight, so
    // the views stay alive after the last frame.
    std::future::pending::<()>().await;
    Ok(())
}

/// Draws `content` of the gallery, or the icon if there are no gallery `resources`.
fn draw_content(
    canvas: &skia_safe::Canvas,
    resources: Option<&gallery::Resources>,
    content: Content,
    seconds: f64,
) -> Result<(), JsValue> {
    match (content, resources) {
        (Content::Scene, Some(resources)) => gallery::draw(canvas, resources, seconds as f32),
        (Content::Scene, None) => {
            canvas.clear(Color::WHITE);
            let logo_frame = (seconds * LOGO_FPS as f64) as usize % LOGO_FRAMES;
            skia_icon::render_frame(logo_frame, LOGO_FPS, LOGO_BPM, canvas);
        }
        (Content::Tile(tile), Some(resources)) => {
            gallery::draw_tile(canvas, resources, tile, seconds as f32)
        }
        (Content::Tile(_), None) => return Err("the icon has no tiles".into()),
    }
    Ok(())
}

/// Stores the frame that a renderer just drew into `canvas` in the canvas's `data-snapshot`
/// attribute. The browser keeps a GPU canvas's frame readable only until the current task ends.
fn keep_snapshot(canvas: &web_sys::HtmlCanvasElement) -> Result<(), JsValue> {
    let url = canvas.to_data_url()?;
    canvas.set_attribute("data-snapshot", &url)
}

impl Backend {
    /// Every backend, in the order of the selector's buttons.
    const ALL: [Backend; 3] = [Backend::WebGpu, Backend::WebGl, Backend::Cpu];

    /// The backend's name for people.
    fn name(self) -> &'static str {
        match self {
            Backend::WebGpu => "WebGPU",
            Backend::WebGl => "WebGL2",
            Backend::Cpu => "CPU",
        }
    }

    /// The backend's name in the query string and in the selector's buttons.
    fn value(self) -> &'static str {
        match self {
            Backend::WebGpu => "webgpu",
            Backend::WebGl => "webgl",
            Backend::Cpu => "cpu",
        }
    }
}

/// Why the browser cannot draw with `backend`, or `None` if it has what the backend needs.
async fn unavailable(document: &web_sys::Document, backend: Backend) -> Option<String> {
    let webgpu = || wgpu::util::is_browser_webgpu_supported();
    let has_webgl2 = || has_webgl2(document);
    let built_with_webgl = cfg!(feature = "webgl");
    if backend == Backend::WebGl && !built_with_webgl {
        return Some("The module was built without the feature `webgl`.".to_owned());
    }
    let available = match backend {
        Backend::WebGpu => webgpu().await,
        Backend::WebGl => has_webgl2(),
        Backend::Cpu => true,
    };
    (!available).then(|| format!("This browser has no {}.", backend.name()))
}

/// Whether a canvas of `document` can have a WebGL2 context. The test canvas is discarded, because
/// a canvas keeps the first kind of context it gets.
fn has_webgl2(document: &web_sys::Document) -> bool {
    document
        .create_element("canvas")
        .ok()
        .and_then(|canvas| canvas.dyn_into::<web_sys::HtmlCanvasElement>().ok())
        .and_then(|canvas| canvas.get_context("webgl2").ok().flatten())
        .is_some()
}

/// Appends the view's figure to `parent`, and returns the frame that holds the canvases and the
/// tile hints, and the caption below it.
fn append_view_element(
    document: &web_sys::Document,
    parent: &web_sys::Element,
) -> Result<(web_sys::Element, web_sys::Element), JsValue> {
    let figure = document.create_element("figure")?;
    let frame = document.create_element("div")?;
    frame.set_class_name("frame");
    let caption = document.create_element("figcaption")?;
    caption.set_text_content(Some("starting…"));
    figure.append_child(&frame)?;
    figure.append_child(&caption)?;
    parent.append_child(&figure)?;
    Ok((frame, caption))
}

/// Appends a hidden canvas of `size` to `frame`, before the tile hints, which stay on top.
fn append_canvas(
    document: &web_sys::Document,
    frame: &web_sys::Element,
    size: (u32, u32),
) -> Result<web_sys::HtmlCanvasElement, JsValue> {
    let canvas: web_sys::HtmlCanvasElement = document.create_element("canvas")?.dyn_into()?;
    canvas.set_width(size.0);
    canvas.set_height(size.1);
    canvas.set_hidden(true);
    frame.prepend_with_node_1(&canvas)?;
    Ok(canvas)
}

/// Lays a transparent element over each gallery tile in `frame`, whose title the browser shows
/// when the pointer rests on the tile. The positions are percentages of the canvas `size`, so they
/// follow the canvas when the page scales it.
fn add_tile_hints(
    document: &web_sys::Document,
    frame: &web_sys::Element,
    size: (u32, u32),
) -> Result<(), JsValue> {
    let (width, height) = (size.0 as f32, size.1 as f32);
    for (tile, (bounds, name, checks)) in gallery::tiles().enumerate() {
        let hint = document.create_element("div")?;
        hint.set_class_name("hint");
        hint.set_attribute("data-tile", &tile.to_string())?;
        hint.set_attribute("title", &format!("{name}\n\n{checks}"))?;
        hint.set_attribute(
            "style",
            &format!(
                "left: {}%; top: {}%; width: {}%; height: {}%",
                bounds.left / width * 100.0,
                bounds.top / height * 100.0,
                bounds.width() / width * 100.0,
                bounds.height() / height * 100.0,
            ),
        )?;
        frame.append_child(&hint)?;
    }
    Ok(())
}

/// Logs `text` and writes it into `element`.
fn show(element: &web_sys::Element, text: &str) {
    web_sys::console::info_1(&text.into());
    element.set_text_content(Some(text));
}

/// The message of `error`, or its debug form if it is no string, for the console and the
/// selector's tooltips.
fn describe(error: &JsValue) -> String {
    error.as_string().unwrap_or_else(|| format!("{error:?}"))
}

/// Calls `handler` with each `event` that `target` dispatches.
fn listen<E: FromWasmAbi + 'static>(
    target: &web_sys::EventTarget,
    event: &str,
    handler: impl Fn(E) + 'static,
) -> Result<(), JsValue> {
    let closure = Closure::<dyn Fn(E)>::new(handler);
    target.add_event_listener_with_callback(event, closure.as_ref().unchecked_ref())?;
    // The listener lives as long as the page, so its closure is never freed.
    closure.forget();
    Ok(())
}

/// Resolves at the browser's next animation frame.
async fn next_animation_frame(window: &web_sys::Window) -> Result<(), JsValue> {
    let mut request = Ok(0);
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        request = window.request_animation_frame(&resolve);
    });
    request?;
    wasm_bindgen_futures::JsFuture::from(promise).await?;
    Ok(())
}
