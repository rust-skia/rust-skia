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

mod clock;
mod compare;
mod cpu;
mod gallery;
#[cfg(feature = "full")]
mod modules;
mod selector;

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

/// What draws a view: one of the browser's GPU interfaces through `wgpu`, or Skia's raster backend
/// on the CPU.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Backend {
    WebGpu,
    WebGl,
    Cpu,
}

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
    let query = parse_query(&window.location().search()?);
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
    for backend in [Backend::WebGpu, Backend::WebGl] {
        let canvas = append_canvas(&document, &frame, size)?;
        let result = match unavailable(&document, backend).await {
            Some(reason) => Err(JsValue::from_str(&reason)),
            None => View::new(canvas.clone(), backend, query.scene).await,
        };
        match result {
            Ok(view) => renderers.push(Renderer::Gpu(view)),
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
    renderers.push(Renderer::Cpu(cpu::CpuView::new(canvas, resources)?));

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
        let sides = renderers.iter().map(Renderer::side).collect();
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

/// What draws one canvas.
enum Renderer {
    Gpu(View),
    Cpu(cpu::CpuView),
}

impl Renderer {
    fn backend(&self) -> Backend {
        match self {
            Renderer::Gpu(view) => view.backend,
            Renderer::Cpu(_) => Backend::Cpu,
        }
    }

    fn canvas(&self) -> &web_sys::HtmlCanvasElement {
        match self {
            Renderer::Gpu(view) => &view.canvas,
            Renderer::Cpu(view) => &view.canvas,
        }
    }

    /// What the renderer draws with, for the caption.
    fn description(&self) -> String {
        match self {
            Renderer::Gpu(view) => view.description.clone(),
            Renderer::Cpu(_) => "Skia's raster backend on the CPU".to_owned(),
        }
    }

    fn draw(&mut self, content: Content, seconds: f64) -> Result<(), JsValue> {
        match self {
            Renderer::Gpu(view) => view.draw(content, seconds),
            Renderer::Cpu(view) => view.draw(content, seconds),
        }
    }

    /// The renderer as a side of a comparison.
    fn side(&self) -> compare::Side {
        compare::Side {
            canvas: self.canvas().clone(),
            name: self.backend().name(),
        }
    }
}

/// A canvas that one Graphite context draws into through one `wgpu` device.
struct View {
    canvas: web_sys::HtmlCanvasElement,
    backend: Backend,
    /// The backend, adapter, and surface that the view got, for the caption.
    description: String,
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
    /// Sets up the GPU `backend` on `canvas`, which must not have a context yet.
    async fn new(
        canvas: web_sys::HtmlCanvasElement,
        backend: Backend,
        scene: Scene,
    ) -> Result<Self, JsValue> {
        let (width, height) = (canvas.width(), canvas.height());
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
        let description = format!(
            "{:?} backend, adapter {:?}, surface format {:?}, usage {:?}",
            info.backend, info.name, config.format, config.usage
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
        Ok(Self {
            canvas,
            backend,
            description,
            surface,
            queue,
            context,
            color_type,
            resources,
            offscreen,
            recorder,
        })
    }

    /// Draws `content` at `seconds` and presents it.
    fn draw(&mut self, content: Content, seconds: f64) -> Result<(), JsValue> {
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
                draw_content(
                    offscreen.canvas(),
                    self.resources.as_ref(),
                    content,
                    seconds,
                )?;
                let image = offscreen.image_snapshot();
                skia_surface.canvas().draw_image(&image, (0, 0), None);
            }
            None => draw_content(
                skia_surface.canvas(),
                self.resources.as_ref(),
                content,
                seconds,
            )?,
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

/// What the query string selects.
struct Query {
    /// The backend of the visible view at the start, the first available one if `None`.
    backend: Option<Backend>,
    scene: Scene,
    /// How many frames to draw, all if `None`.
    frames: Option<u32>,
}

/// What the query string `search`, such as `?backend=webgl`, selects.
fn parse_query(search: &str) -> Query {
    let mut backend = None;
    let mut scene = Scene::Gallery;
    let mut frames = None;
    for pair in search.trim_start_matches('?').split('&') {
        match pair {
            "backend=webgpu" => backend = Some(Backend::WebGpu),
            "backend=webgl" => backend = Some(Backend::WebGl),
            "backend=cpu" => backend = Some(Backend::Cpu),
            "backend=auto" => backend = None,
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
        backend,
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
        Backend::Cpu => unreachable!("the CPU draws without `wgpu`"),
    }
}

impl Backend {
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
