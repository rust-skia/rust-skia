//! The parts of the `wgpu` 31 API that differ between the supported `wgpu` versions. `wgpu` 31
//! deviates from WebGPU in no way that Skia runs into, so nothing here makes up for a deviation
//! (`README.md`). The shim reaches this module as `compat`, so its source names no `wgpu` version
//! (ADR 0003).

use super::wgpu;

/// Whether `wgpu` accepts the `f16` fragment outputs that Skia writes with `ShaderF16` for `f32`
/// color targets.
pub const ACCEPTS_F16_FRAGMENT_OUTPUTS: bool = true;

/// Builds a `wgpu::TextureDescriptor` from the fields that every supported `wgpu` version has,
/// because a struct expression must name every field of its version.
///
/// Backends without `ARBITRARY_BINDING_VIEW_DIMENSIONS`, such as GL, bind a texture only through
/// views of its binding view dimension. Skia chains no `WGPUTextureBindingViewDimension`, so `wgpu`
/// infers it from the texture's dimension and layer count, which gives `D2` for Skia's textures,
/// whose views are all 2D.
macro_rules! texture_descriptor {
    ($($field:ident: $value:expr),* $(,)?) => {
        $crate::v31::wgpu::TextureDescriptor {
            $($field: $value,)*
            texture_binding_view_dimension: None,
        }
    };
}
pub(crate) use texture_descriptor;

/// The storage buffer and texture limits of the vertex and fragment stages, which WebGPU's
/// compatibility mode reports apart from the limits per shader stage.
pub struct StageStorageLimits {
    pub vertex_buffers: u32,
    pub vertex_textures: u32,
    pub fragment_buffers: u32,
    pub fragment_textures: u32,
}

/// Returns the storage limits of the vertex and fragment stages, which `wgpu` 31 has as limits of
/// their own.
pub fn stage_storage_limits(limits: &wgpu::Limits) -> StageStorageLimits {
    StageStorageLimits {
        vertex_buffers: limits.max_storage_buffers_in_vertex_stage,
        vertex_textures: limits.max_storage_textures_in_vertex_stage,
        fragment_buffers: limits.max_storage_buffers_in_fragment_stage,
        fragment_textures: limits.max_storage_textures_in_fragment_stage,
    }
}

/// A render pass. `wgpu` 31 keeps immediates across pipeline changes, as WebGPU does.
pub type RenderPass = wgpu::RenderPass<'static>;

/// Returns `pass`, which keeps its immediates itself.
pub fn render_pass(pass: wgpu::RenderPass<'static>) -> RenderPass {
    pass
}
