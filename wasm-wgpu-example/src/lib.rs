//! Draws with Graphite through `wgpu` in the browser, from a `wasm32-unknown-unknown` module that
//! wasm-bindgen processes.
//!
//! The page's query string selects what runs:
//!
//! - `backend=both`, the default, draws side by side on the browser's WebGPU and on `wgpu`'s WebGL2
//!   backend, each in a canvas of its own. `backend=webgpu` and `backend=webgl` draw on one of
//!   them, and `backend=auto` uses WebGPU where the browser has it and WebGL2 otherwise.
//! - `scene=gallery`, the default, draws a tile for each group of Skia features (see `gallery`),
//!   and `scene=icon` draws the animated rust-skia icon.
//! - `frames=N` stops after N frames, which leaves a still image to inspect. Each canvas then
//!   keeps its last frame as a PNG data URL in its `data-snapshot` attribute, which a script can
//!   read to compare the backends' pixels. The canvas itself cannot be read back after the browser
//!   has shown it.
//!
//! The Space key stops the animation and starts it again (see `clock`).

mod clock;
mod compare;
mod gallery;
#[cfg(feature = "full")]
mod modules;

use skia_safe::gpu::{self, graphite};
use skia_safe::{AlphaType, Color, ColorType, ImageInfo, wgpu};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

/// The frame rate and tempo of the logo animation, as in the `gl-window` example of `skia-safe`.
const LOGO_FPS: usize = 180;
const LOGO_BPM: usize = 60;
/// The number of frames after which the animation repeats seamlessly: one revolution of the
/// chain ring, 360 / (12 · 60/60/180).
const LOGO_FRAMES: usize = 5400;

/// The `wgpu` backends that a view may draw on.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Backend {
    WebGpu,
    WebGl,
    Auto,
}

#[derive(Clone, Copy, PartialEq)]
enum Scene {
    Gallery,
    Icon,
}

#[wasm_bindgen(start)]
pub async fn start() -> Result<(), JsValue> {
    console_error_panic_hook::set_once();
    let window = web_sys::window().ok_or("no window")?;
    let document = window.document().ok_or("no document")?;
    let query = parse_query(&window.location().search()?);
    let views_element = document
        .get_element_by_id("views")
        .ok_or("no element with the id `views`")?;

    let mut views = Vec::new();
    for &backend in &query.backends {
        let caption = append_view_element(&document, &views_element)?;
        // A backend that the browser lacks, or that fails, leaves a notice in its place, and the
        // other views take the room.
        let result = match unavailable(&document, backend).await {
            Some(reason) => Err(JsValue::from_str(&reason)),
            None => View::new(&document, &caption, backend, query.scene).await,
        };
        match result {
            Ok(view) => views.push(view),
            Err(error) => show_unavailable(&caption, backend, &describe(&error))?,
        }
    }

    // Two views of the gallery compare their tiles.
    let mut comparison = match views.as_slice() {
        [first, second] if query.scene == Scene::Gallery => Some(compare::Comparison::new(
            &document,
            &views_element,
            [first.side(), second.side()],
            gallery::Resources::load(None),
        )?),
        _ => None,
    };

    let mut clock = clock::Clock::new(
        &document,
        window.performance().ok_or("no performance clock")?,
    )?;
    let frames = query.frames.unwrap_or(u32::MAX);
    for frame in 0..frames {
        next_animation_frame(&window).await?;
        let seconds = clock.tick();
        for view in &mut views {
            view.draw(seconds)?;
            if query.frames.is_some() && frame + 1 == frames {
                view.keep_snapshot()?;
            }
        }
        if let Some(comparison) = &mut comparison {
            comparison.update(seconds)?;
        }
    }
    // A Graphite context that never yields aborts when it is dropped with GPU work in flight, so
    // the views stay alive after the last frame.
    std::future::pending::<()>().await;
    Ok(())
}

/// A canvas that one Graphite context draws into through one `wgpu` device.
struct View {
    canvas: web_sys::HtmlCanvasElement,
    /// The backend's name for people, such as "WebGL2".
    name: &'static str,
    surface: wgpu::Surface<'static>,
    queue: wgpu::Queue,
    context: graphite::Context,
    color_type: ColorType,
    /// The gallery's images and fonts, uploaded through `recorder`. `None` draws the icon.
    resources: Option<gallery::Resources>,
    /// Where Skia draws when it cannot read or copy the canvas texture, as on WebGL2, whose
    /// canvas is only a render attachment. Skia reads its target for blend modes that need the
    /// destination color, and copies it for backdrop filters. The frame is then drawn onto the
    /// canvas as an image. Declared before `recorder`, because it must be dropped first.
    offscreen: Option<skia_safe::Surface>,
    recorder: graphite::Recorder,
}

impl View {
    /// Creates the canvas before `caption`, sets up `backend` on it, and writes what it got into
    /// `caption`.
    async fn new(
        document: &web_sys::Document,
        caption: &web_sys::Element,
        backend: Backend,
        scene: Scene,
    ) -> Result<Self, JsValue> {
        let canvas: web_sys::HtmlCanvasElement = document.create_element("canvas")?.dyn_into()?;
        let (width, height) = match scene {
            Scene::Gallery => gallery::size(),
            Scene::Icon => (512, 512),
        };
        canvas.set_width(width);
        canvas.set_height(height);
        let frame = document.create_element("div")?;
        frame.set_class_name("frame");
        frame.append_child(&canvas)?;
        if scene == Scene::Gallery {
            add_tile_hints(document, &frame, (width, height))?;
        }
        caption.before_with_node_1(&frame)?;

        let instance = create_instance(backend).await;
        let surface = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))
            .map_err(to_js)?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .map_err(to_js)?;
        let info = adapter.get_info();
        // WebGL2 cannot meet WebGPU's default limits.
        let required_limits = match info.backend {
            wgpu::Backend::Gl => {
                wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits())
            }
            _ => wgpu::Limits::default(),
        };
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits,
                ..Default::default()
            })
            .await
            .map_err(to_js)?;

        let mut config = surface
            .get_default_config(&adapter, width, height)
            .ok_or("the canvas does not support the adapter")?;
        // Skia renders into a texture without an sRGB view, as it does on the native backends.
        let capabilities = surface.get_capabilities(&adapter);
        if let Some(format) = capabilities.formats.iter().find(|format| !format.is_srgb()) {
            config.format = *format;
        }
        // Skia copies the target for blend modes that read the destination. `wgpu` reports only
        // `RENDER_ATTACHMENT` for a WebGPU canvas, which also accepts these.
        let copyable = wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING;
        config.usage |= match info.backend {
            wgpu::Backend::BrowserWebGpu => copyable,
            _ => capabilities.usages & copyable,
        };
        surface.configure(&device, &config);
        let color_type = match config.format {
            wgpu::TextureFormat::Bgra8Unorm => ColorType::BGRA8888,
            _ => ColorType::RGBA8888,
        };
        show(
            caption,
            &format!(
                "{:?} backend, adapter {:?}, surface format {:?}, usage {:?}",
                info.backend, info.name, config.format, config.usage
            ),
        );

        let mut context = graphite::wgpu::context_factory::make_wgpu(&device, &queue, None)
            .ok_or("no Graphite context for the wgpu device")?;
        let mut recorder = context.make_recorder(None).ok_or("no recorder")?;
        let resources =
            (scene == Scene::Gallery).then(|| gallery::Resources::load(Some(&mut recorder)));
        let offscreen = if config.usage.contains(copyable) {
            None
        } else {
            let info = ImageInfo::new(
                (width as i32, height as i32),
                color_type,
                AlphaType::Premul,
                None,
            );
            let surface = graphite::surfaces::render_target(
                &mut recorder,
                &info,
                gpu::Mipmapped::No,
                None,
                Some("offscreen frame"),
            );
            Some(surface.ok_or("no offscreen surface")?)
        };
        let name = match info.backend {
            wgpu::Backend::BrowserWebGpu => "WebGPU",
            wgpu::Backend::Gl => "WebGL2",
            _ => "wgpu",
        };
        Ok(Self {
            canvas,
            name,
            surface,
            queue,
            context,
            color_type,
            resources,
            offscreen,
            recorder,
        })
    }

    /// The view as a side of a comparison.
    fn side(&self) -> compare::Side {
        compare::Side {
            canvas: self.canvas.clone(),
            name: self.name,
        }
    }

    /// Stores the frame that `draw` just rendered in the canvas's `data-snapshot` attribute. The
    /// browser keeps the frame readable only until the current task ends.
    fn keep_snapshot(&self) -> Result<(), JsValue> {
        let url = self.canvas.to_data_url()?;
        self.canvas.set_attribute("data-snapshot", &url)
    }

    /// Draws the frame at `seconds` and presents it.
    fn draw(&mut self, seconds: f64) -> Result<(), JsValue> {
        // A page can't wait for the GPU, so the context only learns here which work has finished.
        self.context.check_async_work_completion();

        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            _ => return Ok(()),
        };
        let mut skia_surface = graphite::wgpu::surfaces::wrap_texture(
            &mut self.recorder,
            &frame.texture,
            self.color_type,
            None,
            None,
        )
        .ok_or("no Skia surface for the canvas texture")?;

        match &mut self.offscreen {
            Some(offscreen) => {
                draw_scene(offscreen.canvas(), self.resources.as_ref(), seconds);
                let image = offscreen.image_snapshot();
                skia_surface.canvas().draw_image(&image, (0, 0), None);
            }
            None => draw_scene(skia_surface.canvas(), self.resources.as_ref(), seconds),
        }

        let mut recording = self.recorder.snap().ok_or("no recording")?;
        self.context
            .insert_recording(&graphite::InsertRecordingInfo::new(&mut recording));
        self.context.submit(None);
        drop(skia_surface);
        self.queue.present(frame);
        Ok(())
    }
}

/// Draws the gallery, or the icon if there are no gallery `resources`.
fn draw_scene(canvas: &skia_safe::Canvas, resources: Option<&gallery::Resources>, seconds: f64) {
    match resources {
        Some(resources) => gallery::draw(canvas, resources, seconds as f32),
        None => {
            canvas.clear(Color::WHITE);
            let logo_frame = (seconds * LOGO_FPS as f64) as usize % LOGO_FRAMES;
            skia_icon::render_frame(logo_frame, LOGO_FPS, LOGO_BPM, canvas);
        }
    }
}

/// The backends of `backend=both`, the default: WebGL2 only in a build with it.
const BOTH: &[Backend] = if cfg!(feature = "webgl") {
    &[Backend::WebGpu, Backend::WebGl]
} else {
    &[Backend::WebGpu]
};

/// What the query string selects.
struct Query {
    /// The backend of each view, in page order.
    backends: Vec<Backend>,
    scene: Scene,
    /// How many frames to draw, all if `None`.
    frames: Option<u32>,
}

/// What the query string `search`, such as `?backend=webgl`, selects.
fn parse_query(search: &str) -> Query {
    let mut backends = BOTH.to_vec();
    let mut scene = Scene::Gallery;
    let mut frames = None;
    for pair in search.trim_start_matches('?').split('&') {
        match pair {
            "backend=both" => backends = BOTH.to_vec(),
            "backend=webgpu" => backends = vec![Backend::WebGpu],
            "backend=webgl" => backends = vec![Backend::WebGl],
            "backend=auto" => backends = vec![Backend::Auto],
            "scene=gallery" => scene = Scene::Gallery,
            "scene=icon" => scene = Scene::Icon,
            "" => {}
            other if other.starts_with("frames=") => frames = other[7..].parse().ok(),
            // `index.html` handles `without=`, which hides backends from the module.
            other if other.starts_with("without=") => {}
            other => web_sys::console::warn_1(&format!("unknown query parameter {other:?}").into()),
        }
    }
    Query {
        backends,
        scene,
        frames,
    }
}

async fn create_instance(backend: Backend) -> wgpu::Instance {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    match backend {
        Backend::WebGpu => {
            descriptor.backends = wgpu::Backends::BROWSER_WEBGPU;
            wgpu::Instance::new(descriptor)
        }
        Backend::WebGl => {
            descriptor.backends = wgpu::Backends::GL;
            wgpu::Instance::new(descriptor)
        }
        Backend::Auto => {
            descriptor.backends = wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL;
            wgpu::util::new_instance_with_webgpu_detection(descriptor).await
        }
    }
}

impl Backend {
    /// The backend's name for people.
    fn name(self) -> &'static str {
        match self {
            Backend::WebGpu => "WebGPU",
            Backend::WebGl => "WebGL2",
            Backend::Auto => "WebGPU or WebGL2",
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
        Backend::Auto => (built_with_webgl && has_webgl2()) || webgpu().await,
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

/// Turns the figure of `caption` into a notice that `backend` is unavailable for `reason`, and
/// removes the canvas that the view may have created before it failed.
fn show_unavailable(
    caption: &web_sys::Element,
    backend: Backend,
    reason: &str,
) -> Result<(), JsValue> {
    if let Some(frame) = caption.previous_element_sibling() {
        frame.remove();
    }
    if let Some(figure) = caption.parent_element() {
        figure.set_class_name("unavailable");
    }
    show(caption, &format!("No {} view. {reason}", backend.name()));
    Ok(())
}

/// Appends a view's figure to `parent` and returns its caption. The view puts its canvas before
/// the caption.
fn append_view_element(
    document: &web_sys::Document,
    parent: &web_sys::Element,
) -> Result<web_sys::Element, JsValue> {
    let figure = document.create_element("figure")?;
    let caption = document.create_element("figcaption")?;
    caption.set_text_content(Some("starting…"));
    figure.append_child(&caption)?;
    parent.append_child(&figure)?;
    Ok(caption)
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

fn describe(error: &JsValue) -> String {
    error.as_string().unwrap_or_else(|| format!("{error:?}"))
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

fn to_js(error: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&error.to_string())
}
