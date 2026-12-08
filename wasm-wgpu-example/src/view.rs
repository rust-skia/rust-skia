//! The renderers of the page's canvases. [`View`] draws a canvas with Graphite through `wgpu`, on
//! the browser's WebGPU or on WebGL2. [`Renderer`] holds a view or the CPU renderer, so that the
//! page drives all of them alike.

use skia_safe::gpu::{self, graphite};
use skia_safe::{AlphaType, ColorType, ImageInfo, wgpu};
use wasm_bindgen::prelude::*;

use crate::{Backend, Content, Scene, compare, cpu, draw_content, gallery};

/// What draws one canvas.
pub enum Renderer {
    Gpu(View),
    Cpu(cpu::CpuView),
}

impl Renderer {
    pub fn backend(&self) -> Backend {
        match self {
            Renderer::Gpu(view) => view.backend,
            Renderer::Cpu(_) => Backend::Cpu,
        }
    }

    pub fn canvas(&self) -> &web_sys::HtmlCanvasElement {
        match self {
            Renderer::Gpu(view) => &view.canvas,
            Renderer::Cpu(view) => &view.canvas,
        }
    }

    /// What the renderer draws with, for the caption.
    pub fn description(&self) -> String {
        match self {
            Renderer::Gpu(view) => view.description.clone(),
            Renderer::Cpu(_) => "Skia's raster backend on the CPU".to_owned(),
        }
    }

    pub fn draw(&mut self, content: Content, seconds: f64) -> Result<(), JsValue> {
        match self {
            Renderer::Gpu(view) => view.draw(content, seconds),
            Renderer::Cpu(view) => view.draw(content, seconds),
        }
    }

    /// The renderer as a side of a comparison.
    pub fn side(&self) -> compare::Side {
        compare::Side {
            canvas: self.canvas().clone(),
            name: self.backend().name(),
        }
    }
}

/// A canvas that one Graphite context draws into through one `wgpu` device.
pub struct View {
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
    /// Sets up the GPU `backend` on `canvas`, which must not have a context yet. `wgpu_backends`
    /// are the `wgpu` backends that draw for `backend`.
    pub async fn new(
        canvas: web_sys::HtmlCanvasElement,
        backend: Backend,
        wgpu_backends: wgpu::Backends,
        scene: Scene,
    ) -> Result<Self, JsValue> {
        let (width, height) = (canvas.width(), canvas.height());
        let instance = create_instance(wgpu_backends);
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

/// A `wgpu` instance that draws only with `backends`, so that the adapter it offers is the one the
/// view asked for.
fn create_instance(backends: wgpu::Backends) -> wgpu::Instance {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = backends;
    wgpu::Instance::new(descriptor)
}

/// Converts a `wgpu` error into a JavaScript string, the error type of the functions that the page
/// calls, so that `?` can return it.
fn to_js(error: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&error.to_string())
}
