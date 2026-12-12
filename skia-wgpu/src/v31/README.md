# Deviations of `wgpu` 31

This file lists where `wgpu` 31 deviates from WebGPU in ways that Skia runs into, and how the
module `compat` next to it makes up for each. `wgpu` 31 has no such deviation, so `compat` holds
only the parts of the API that differ between the supported `wgpu` versions. The whole folder goes
when the shim drops `wgpu` 31.

## Known issues

### A lost device may hang the poll while Skia has a buffer mapped

**WebGPU.** `wgpuBufferGetMappedRange` returns a pointer that stays valid until
`wgpuBufferUnmap`. Skia may submit work and poll the device while it holds such a pointer.

**`wgpu` 31.** A `BufferView` or `BufferViewMut` holds a read lock on its buffer's map state
(`BufferMapping` in `wgpu-core/src/resource.rs`), and unmapping the buffer waits for that lock. On
a lost device, a poll destroys every buffer of the device (`release_gpu_resources` in
`wgpu-core/src/device/resource.rs`), and each destruction unmaps its buffer.

**Effect on Skia.** The shim keeps one view over the mapped range until Skia unmaps the buffer, so
that the pointers it returned stay valid (`buffer.rs`). If the device is lost while Skia has a
buffer mapped, the poll that destroys the buffer waits for a view that only Skia's unmap drops, so
the process would hang instead of panicking in the poll (ADR 0003). This follows from the source
of `wgpu` 31. No test covers it, because a test cannot lose a device on demand.

A fix needs a way to get the mapped memory from `wgpu` without holding a view, which `wgpu` 31
does not offer.
