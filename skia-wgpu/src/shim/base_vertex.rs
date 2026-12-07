//! Emulates the base vertex of indexed draws on `wgpu`'s GL backend.
//!
//! WebGPU lets an indexed draw add a base vertex to every index. Skia's Graphite uses it on every
//! indexed draw: it binds each vertex buffer at offset 0 and passes the offset of its data as the
//! base vertex (`DrawWriter.cpp`). OpenGL ES 3.0 and WebGL2 have no base vertex, and `wgpu`'s GL
//! backend rejects an indexed draw with a base vertex other than 0 there
//! (`DownlevelFlags::BASE_VERTEX`).
//!
//! The emulation moves the data instead of the indices. Before an indexed draw, it binds each
//! per-vertex buffer again at `base_vertex * stride` bytes past the offset that Skia bound it at,
//! and then draws with a base vertex of 0. Per-instance buffers stay as they are, because the base
//! vertex does not apply to them. A buffer is bound again only when its shift changes, so
//! consecutive draws with the same base vertex cost nothing extra.

use std::sync::Arc;

use super::{compat, wgpu};

/// The byte stride of each vertex buffer slot of a render pipeline whose data advances per vertex.
/// A slot whose data advances per instance, or that the pipeline does not use, is `None`.
pub type VertexStrides = Arc<[Option<u64>]>;

/// The [`VertexStrides`] of a pipeline with these vertex buffer layouts.
pub fn vertex_strides(buffers: &[Option<wgpu::VertexBufferLayout>]) -> VertexStrides {
    buffers
        .iter()
        .map(|layout| {
            layout
                .as_ref()
                .filter(|layout| layout.step_mode == wgpu::VertexStepMode::Vertex)
                .map(|layout| layout.array_stride)
        })
        .collect()
}

/// Whether render passes on `device` need the emulation. Only `wgpu`'s GL backend may lack a base
/// vertex. `wgpu::Device` does not report the downlevel flags, so the emulation runs on every GL
/// device, also on one that supports a base vertex. It then only costs the extra bindings.
pub fn is_needed(device: &wgpu::Device) -> bool {
    device.adapter_info().backend == wgpu::Backend::Gl
}

/// A vertex buffer as Skia bound it to a slot.
#[derive(Debug)]
struct Binding {
    buffer: wgpu::Buffer,
    offset: u64,
    /// `None` binds the rest of the buffer.
    size: Option<u64>,
}

/// The state of the emulation in one render pass.
#[derive(Debug, Default)]
pub struct BaseVertexEmulation {
    /// The vertex buffer that Skia bound to each slot.
    bindings: Vec<Option<Binding>>,
    /// How many bytes past Skia's offset each slot is currently bound at.
    shifts: Vec<u64>,
    /// The strides of the current pipeline.
    strides: Option<VertexStrides>,
}

impl BaseVertexEmulation {
    pub fn set_pipeline(&mut self, strides: VertexStrides) {
        self.strides = Some(strides);
    }

    /// Records Skia's binding and passes it on unchanged.
    pub fn set_vertex_buffer(
        &mut self,
        pass: &mut compat::RenderPass,
        slot: u32,
        buffer: Option<(&wgpu::Buffer, u64, Option<u64>)>,
    ) {
        let slot = slot as usize;
        if self.bindings.len() <= slot {
            self.bindings.resize_with(slot + 1, || None);
            self.shifts.resize(slot + 1, 0);
        }
        self.bindings[slot] = buffer.map(|(buffer, offset, size)| Binding {
            buffer: buffer.clone(),
            offset,
            size,
        });
        self.shifts[slot] = 0;
        pass.set_vertex_buffer(slot as u32, buffer.map(|(b, o, s)| slice(b, o, s, 0)));
    }

    /// Binds every per-vertex buffer of the current pipeline `base_vertex` vertices further, and
    /// returns the base vertex to draw with, which is 0 unless `base_vertex` is negative. A
    /// negative base vertex is passed on unchanged, because a buffer cannot be bound before its
    /// start. Draws without indices pass 0 here, which restores the bindings that Skia made.
    pub fn apply(&mut self, pass: &mut compat::RenderPass, base_vertex: i32) -> i32 {
        let Ok(base) = u64::try_from(base_vertex) else {
            return base_vertex;
        };
        let Some(strides) = &self.strides else {
            return base_vertex;
        };
        for (slot, stride) in strides.iter().enumerate() {
            let (Some(stride), Some(Some(binding))) = (stride, self.bindings.get(slot)) else {
                continue;
            };
            let shift = base * stride;
            // A shift past the end leaves the binding to `wgpu`'s validation of the draw.
            if binding.size.is_some_and(|size| shift >= size) {
                continue;
            }
            if self.shifts[slot] != shift {
                self.shifts[slot] = shift;
                let data = slice(&binding.buffer, binding.offset, binding.size, shift);
                pass.set_vertex_buffer(slot as u32, Some(data));
            }
        }
        0
    }
}

/// The part of `buffer` that starts `shift` bytes past `offset`.
fn slice(
    buffer: &wgpu::Buffer,
    offset: u64,
    size: Option<u64>,
    shift: u64,
) -> wgpu::BufferSlice<'_> {
    match size {
        Some(size) => buffer.slice(offset + shift..offset + size),
        None => buffer.slice(offset + shift..),
    }
}
