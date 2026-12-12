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
//! and then draws with a base vertex of 0. Per-instance buffers stay at Skia's binding, because the
//! base vertex does not apply to them. A buffer is bound again only when its shift changes, so
//! consecutive draws with the same base vertex cost nothing extra.

use std::sync::Arc;

use super::wgpu;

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

/// Whether render passes on a device of `backend` need the emulation. Only `wgpu`'s GL backend
/// may lack a base vertex. `wgpu::Device` does not report the downlevel flags, so the emulation
/// runs on every GL device, also on one that supports a base vertex. It then only costs the extra
/// bindings.
pub fn is_needed(backend: wgpu::Backend) -> bool {
    backend == wgpu::Backend::Gl
}

/// A vertex buffer as Skia bound it to a slot, and how far the emulation shifted it.
#[derive(Debug)]
struct Binding {
    buffer: wgpu::Buffer,
    offset: u64,
    /// The bound size, resolved from "the rest of the buffer" if Skia gave none.
    size: u64,
    /// How many bytes past `offset` the slot is currently bound at.
    shift: u64,
}

impl Binding {
    /// The part of the buffer that the slot is bound to with the current shift.
    fn slice(&self) -> wgpu::BufferSlice<'_> {
        self.buffer
            .slice(self.offset + self.shift..self.offset + self.size)
    }
}

/// The state of the emulation in one render pass.
#[derive(Debug, Default)]
pub struct BaseVertexEmulation {
    /// The vertex buffer bound to each slot, `None` for a slot without one.
    bindings: Vec<Option<Binding>>,
    /// The strides of the current pipeline, `None` before the pass sets one.
    strides: Option<VertexStrides>,
}

impl BaseVertexEmulation {
    /// Records the strides of the pipeline that the following draws use. The bindings stay as they
    /// are until the next draw, which shifts or restores each of them for this pipeline.
    pub fn set_pipeline(&mut self, strides: VertexStrides) {
        self.strides = Some(strides);
    }

    /// Records Skia's binding and passes it on unchanged.
    pub fn set_vertex_buffer(
        &mut self,
        pass: &mut wgpu::RenderPass<'static>,
        slot: u32,
        buffer: Option<(&wgpu::Buffer, u64, Option<u64>)>,
    ) {
        let slot = slot as usize;
        if self.bindings.len() <= slot {
            self.bindings.resize_with(slot + 1, || None);
        }
        let binding = buffer.map(|(buffer, offset, size)| Binding {
            buffer: buffer.clone(),
            offset,
            size: bound_size(buffer.size(), offset, size),
            shift: 0,
        });
        pass.set_vertex_buffer(slot as u32, binding.as_ref().map(Binding::slice));
        self.bindings[slot] = binding;
    }

    /// Binds every per-vertex buffer of the current pipeline `base_vertex` vertices further, and
    /// returns the base vertex to draw with.
    ///
    /// Every other bound slot returns to Skia's binding, because Graphite binds a buffer again
    /// only when it changes, and a slot that a former pipeline shifted may advance per instance
    /// now. A negative base vertex cannot be emulated, because a buffer cannot be bound before its
    /// start. It is returned unchanged, with all slots at Skia's bindings. Draws without indices
    /// pass 0, which also restores Skia's bindings.
    pub fn apply(&mut self, pass: &mut wgpu::RenderPass<'static>, base_vertex: i32) -> i32 {
        let (base, draw_base_vertex) = match u64::try_from(base_vertex) {
            Ok(base) => (base, 0),
            Err(_) => (0, base_vertex),
        };
        let strides = self.strides.as_deref().unwrap_or_default();
        for (slot, binding) in self.bindings.iter_mut().enumerate() {
            let Some(binding) = binding else {
                continue;
            };
            let stride = strides.get(slot).copied().flatten();
            let shift = slot_shift(stride, binding.size, binding.shift, base);
            if shift != binding.shift {
                binding.shift = shift;
                pass.set_vertex_buffer(slot as u32, Some(binding.slice()));
            }
        }
        draw_base_vertex
    }
}

/// The shift in bytes that a bound slot needs for a draw with the base vertex `base`, given the
/// slot's per-vertex `stride` under the current pipeline (`None` if its data does not advance
/// per vertex), its bound `size`, and its `current_shift`.
///
/// A shift that reaches the end of the bound range keeps the current shift, because `wgpu`
/// panics on a slice beyond its buffer. Such a draw reads past its data with any base vertex.
fn slot_shift(stride: Option<u64>, size: u64, current_shift: u64, base: u64) -> u64 {
    let Some(stride) = stride else {
        return 0;
    };
    let shift = base * stride;
    if shift >= size { current_shift } else { shift }
}

/// The size of a binding at `offset` into a buffer of `buffer_size` bytes. A `size` of `None`
/// binds the rest of the buffer.
fn bound_size(buffer_size: u64, offset: u64, size: Option<u64>) -> u64 {
    size.unwrap_or(buffer_size - offset)
}

#[cfg(test)]
mod tests {
    use super::{bound_size, slot_shift};

    /// Graphite binds a vertex buffer again only when it changes. A slot that a per-vertex
    /// pipeline shifted must return to Skia's binding under a pipeline whose data in that slot
    /// advances per instance, or the instanced draw reads from the shifted offset.
    #[test]
    fn slot_without_stride_returns_to_skias_binding() {
        let shifted = slot_shift(Some(16), 1024, 0, 4);
        assert_eq!(shifted, 64);
        assert_eq!(slot_shift(None, 1024, shifted, 4), 0);
    }

    #[test]
    fn draw_without_base_vertex_returns_to_skias_binding() {
        assert_eq!(slot_shift(Some(16), 1024, 64, 0), 0);
    }

    /// A shift past the end keeps the slot's binding, whether Skia gave the size or bound the rest
    /// of the buffer.
    #[test]
    fn shift_past_the_end_is_skipped() {
        let given = bound_size(1024, 256, Some(64));
        let rest = bound_size(1024, 256, None);
        assert_eq!(rest, 768);
        assert_eq!(slot_shift(Some(16), given, 32, 4), 32);
        assert_eq!(slot_shift(Some(16), rest, 32, 48), 32);
        assert_eq!(slot_shift(Some(16), rest, 32, 47), 752);
    }
}
