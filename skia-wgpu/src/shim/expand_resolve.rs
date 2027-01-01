//! Emulation of Dawn's `ExpandResolveTexture` load op, which initializes a multisampled color
//! attachment with the contents of its resolve target.
//!
//! wgpu doesn't have this load op, and a texture can't be sampled in the same pass that resolves
//! into it. So before the pass begins, we copy the resolve target into a temporary texture. The
//! pass then starts with a cleared MSAA attachment, and its first draw is a full-screen triangle
//! that reads from the copy. The resolve at the end of the pass is unchanged. The MSAA contents
//! never leave the pass, so the attachment can be transient.
//!
//! See `FEATURES.md` for why this always covers the whole target.

use std::collections::HashMap;
use std::sync::Mutex;

use super::wgpu;

const SHADER: &str = "
@group(0) @binding(0) var source: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let uv = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4f(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) position: vec4f) -> @location(0) vec4f {
    return textureLoad(source, vec2i(position.xy), 0);
}
";

/// The render pass properties that a copy pipeline must match.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct PipelineKey {
    format: wgpu::TextureFormat,
    sample_count: u32,
    depth_stencil_format: Option<wgpu::TextureFormat>,
}

/// Per-device state, with pipelines and copy textures created on demand.
#[derive(Debug)]
pub struct ExpandResolve {
    device: wgpu::Device,
    shader: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    bind_group_layout: wgpu::BindGroupLayout,
    cache: Mutex<Cache>,
}

/// How many copy textures the cache keeps. Graphite loads a few targets per frame at most, such as
/// the surface and some layers.
const MAX_COPIES: usize = 4;

#[derive(Debug, Default)]
struct Cache {
    pipelines: HashMap<PipelineKey, wgpu::RenderPipeline>,
    /// Copy textures by format and size, most recently used first. Passes can share one, because
    /// each copy is done before its pass begins.
    copies: Vec<Copy>,
}

#[derive(Debug)]
struct Copy {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
}

/// The draw that fills the MSAA attachment at the start of a pass.
pub struct Expansion {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    size: wgpu::Extent3d,
}

impl ExpandResolve {
    /// Returns `None` on GL and in the browser. wgpu's GL backend multisamples with renderbuffers
    /// and resolves them itself, and the browser's WebGPU may not support transient attachments.
    pub fn new(device: &wgpu::Device, backend: wgpu::Backend) -> Option<Self> {
        if !matches!(
            backend,
            wgpu::Backend::Vulkan | wgpu::Backend::Metal | wgpu::Backend::Dx12
        ) {
            return None;
        }
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("skia-wgpu expand resolve"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("skia-wgpu expand resolve"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    // `textureLoad` doesn't filter, so this works for every float format.
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        // On wgpu 30, Skia's immediates reach wgpu while this pipeline is still set, so its layout
        // has to accept them.
        let immediate_size = if device.features().contains(wgpu::Features::IMMEDIATES) {
            device.limits().max_immediate_size
        } else {
            0
        };
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("skia-wgpu expand resolve"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size,
        });
        Some(Self {
            device: device.clone(),
            shader,
            layout,
            bind_group_layout,
            cache: Mutex::default(),
        })
    }

    /// Records a copy of the resolve target `target` into `encoder`, and returns the draw that
    /// fills the pass's MSAA attachment from it.
    ///
    /// `target` needs `COPY_SRC` or `TEXTURE_BINDING` usage. Without `COPY_SRC`, the copy takes an
    /// extra render pass, which wgpu rejects with a validation error if `target` lacks
    /// `TEXTURE_BINDING` too.
    pub fn prepare(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        sample_count: u32,
        depth_stencil_format: Option<wgpu::TextureFormat>,
    ) -> Expansion {
        let texture = target.texture();
        let format = texture.format();
        let size = wgpu::Extent3d {
            depth_or_array_layers: 1,
            ..texture.size()
        };
        let mut cache = self.cache.lock().unwrap();
        let cached = cache
            .copies
            .iter()
            .position(|copy| copy.texture.format() == format && copy.texture.size() == size);
        let copy = match cached {
            Some(index) => cache.copies.remove(index),
            None => self.create_copy(format, size),
        };

        if texture.usage().contains(wgpu::TextureUsages::COPY_SRC) {
            encoder.copy_texture_to_texture(
                texture.as_image_copy(),
                copy.texture.as_image_copy(),
                size,
            );
        } else {
            let key = PipelineKey {
                format,
                sample_count: 1,
                depth_stencil_format: None,
            };
            let pipeline = self.pipeline(&mut cache, key);
            let bind_group = self.bind_group(target);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("skia-wgpu expand resolve copy"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &copy.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }

        let key = PipelineKey {
            format,
            sample_count,
            depth_stencil_format,
        };
        let expansion = Expansion {
            pipeline: self.pipeline(&mut cache, key),
            bind_group: copy.bind_group.clone(),
            size,
        };
        cache.copies.insert(0, copy);
        cache.copies.truncate(MAX_COPIES);
        expansion
    }

    fn create_copy(&self, format: wgpu::TextureFormat, size: wgpu::Extent3d) -> Copy {
        let texture = self
            .device
            .create_texture(&super::compat::texture_descriptor! {
                label: Some("skia-wgpu expand resolve copy"),
                size: size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: format,
                usage: wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = self.bind_group(&view);
        Copy {
            texture,
            view,
            bind_group,
        }
    }

    fn bind_group(&self, view: &wgpu::TextureView) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("skia-wgpu expand resolve"),
            layout: &self.bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            }],
        })
    }

    fn pipeline(&self, cache: &mut Cache, key: PipelineKey) -> wgpu::RenderPipeline {
        cache
            .pipelines
            .entry(key)
            .or_insert_with(|| {
                self.device
                    .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some("skia-wgpu expand resolve"),
                        layout: Some(&self.layout),
                        vertex: wgpu::VertexState {
                            module: &self.shader,
                            entry_point: Some("vs"),
                            compilation_options: Default::default(),
                            buffers: &[],
                        },
                        primitive: wgpu::PrimitiveState::default(),
                        // Leave the cleared depth and stencil untouched.
                        depth_stencil: key.depth_stencil_format.map(|format| {
                            wgpu::DepthStencilState {
                                format,
                                depth_write_enabled: Some(false),
                                depth_compare: Some(wgpu::CompareFunction::Always),
                                stencil: wgpu::StencilState {
                                    read_mask: 0,
                                    write_mask: 0,
                                    ..Default::default()
                                },
                                bias: Default::default(),
                            }
                        }),
                        multisample: wgpu::MultisampleState {
                            count: key.sample_count,
                            ..Default::default()
                        },
                        fragment: Some(wgpu::FragmentState {
                            module: &self.shader,
                            entry_point: Some("fs"),
                            compilation_options: Default::default(),
                            targets: &[Some(key.format.into())],
                        }),
                        multiview_mask: None,
                        cache: None,
                    })
            })
            .clone()
    }
}

impl Expansion {
    /// Records the draw as the first one in `pass`. Viewport and scissor are left covering the
    /// whole attachment, which is the default for a new pass.
    pub fn draw(&self, pass: &mut super::compat::RenderPass) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, Some(&self.bind_group), &[]);
        pass.set_viewport(
            0.0,
            0.0,
            self.size.width as f32,
            self.size.height as f32,
            0.0,
            1.0,
        );
        pass.set_scissor_rect(0, 0, self.size.width, self.size.height);
        pass.draw(0..3, 0..1);
    }
}
