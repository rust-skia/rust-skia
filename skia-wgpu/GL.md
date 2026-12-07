# Skia on `wgpu`'s GL backend

`wgpu` runs on OpenGL ES and on WebGL2 through its GL backend. In the browser, this backend is the
fallback for browsers without WebGPU. Skia's Dawn backend expects WebGPU, and the GL backend lacks
some of what WebGPU guarantees. This file lists each gap that Skia runs into, what Skia would do
without help, and what the shim, `skia-safe`, or the application does about it.

The gaps were found with the gallery of
[`wasm-wgpu-example`](../wasm-wgpu-example/README.md), which draws the same frame on WebGPU and on
WebGL2 and compares them tile by tile. With the workarounds below, all tiles render on WebGL2. They
differ from WebGPU only along anti-aliased edges, because WebGL2 draws without multisampling (see
"Multisampled textures").

Skia learns from the adapter that it runs on OpenGL ES (`WGPUBackendType_OpenGLES`). Its Dawn
backend then uses no storage buffers, which WebGL2 does not have (`fStorageBufferSupport` in
`DawnCaps.cpp`). That needs no workaround.

## Base vertex

**WebGPU.** An indexed draw adds a base vertex to every index. Skia's Graphite uses this on every
indexed draw. It binds each vertex buffer at offset 0 and passes the offset of its data as the base
vertex (`DrawWriter.cpp`).

**GL backend.** OpenGL ES 3.0 and WebGL2 have no base vertex. `wgpu` rejects an indexed draw with a
base vertex other than 0 on a device without `DownlevelFlags::BASE_VERTEX`. It emulates the first
instance itself, so only the base vertex needs help.

**Effect on Skia.** Every indexed draw after the first one in a buffer fails validation.

**Workaround.** The shim moves the data instead of the indices
([`src/shim/base_vertex.rs`](src/shim/base_vertex.rs)). Before an indexed draw, it binds each
vertex buffer whose data advances per vertex again, `base_vertex * stride` bytes further, and
draws with a base vertex of 0. A buffer is bound again only when its shift changes. `wgpu::Device`
does not report the downlevel flags, so the emulation runs on every GL device, also on one that
has a base vertex. A negative base vertex passes through unchanged, because a buffer cannot be
bound before its start. Skia does not use one.

**Upstream fix.** None needed: the GL versions lack the feature.

**Test.** The gallery's tiles with vertices, patches, and atlases, and every tile with paths or
text. No automated test covers it yet.

## `ldexp` in shaders

**WebGPU.** WGSL has the built-in `ldexp`. Skia's tessellating render steps call it with a scalar
(`sksl_graphite_vert.sksl`).

**GL backend.** `wgpu` translates WGSL to GLSL with naga. naga writes WGSL's `ldexp` as GLSL's
`ldexp`, which GLSL ES only has from version 3.10, and WebGL2 uses GLSL ES 3.00. naga's GLSL writer
already replaces `fma` and `frexp` on versions without them, but not `ldexp`. This holds
for naga 30 and 31, and no upstream issue exists.

**Effect on Skia.** The GLSL compiler rejects the vertex shader of every tessellating render step,
so Skia cannot fill or stroke paths with tessellation.

**Workaround.** The shim replaces every call of `ldexp` in the WGSL of a GL device with a call of a
function that it appends to the module, `x * exp2(f32(e))`
([`src/shim/gles_polyfill.rs`](src/shim/gles_polyfill.rs)). That is exact while the result is a
normal float. The replacement is textual. WGSL has no strings, so the only false match possible is
in a comment, where it does no harm. The appended function takes a scalar, so a vector call would
fail as a reported shader error, but Skia makes none. Parsing the shader with naga would add a
second parse per shader and a naga dependency, and rewriting naga's IR would have to rebuild each
function's expression arena, so neither is worth it for the one scalar call.

**Upstream fix.** naga's GLSL writer should write `(x * exp2(T(e)))` below GLSL ES 3.10, as it
does for `fma`. Remove the polyfill once the minimum `wgpu` release that the shim requires
contains the fix.

**Test.** The unit tests in `gles_polyfill.rs`, and the gallery's path tiles.

## Multisampled textures

**WebGPU.** A multisampled texture can be sampled in a shader. Skia's Dawn backend relies on that
when the device supports neither partial resolves nor transient attachments. The shim reports
neither (see [FEATURES.md](FEATURES.md)), so this holds for every `wgpu` device. It then emulates loading and resolving multisampled attachments with separate
render passes, which sample the multisampled color texture (`fEmulateLoadStoreResolve` in
`DawnCaps.cpp`). Graphite uses multisampling internally to draw paths.

**GL backend.** OpenGL ES 3.0 and WebGL2 have no multisampled textures, only multisampled
renderbuffers. `wgpu` creates a renderbuffer only for a texture that is used as nothing but a
render attachment. Skia's multisampled color textures are also sampled, so `wgpu` creates a
multisampled texture, which panics on WebGL2 ("Tex storage 2D multisample is not supported").

**Effect on Skia.** The first path that Skia draws with multisampling aborts the module.

**Workaround.** `skia_safe::gpu::graphite::wgpu::context_factory::make_wgpu` turns off
Graphite's internal multisampling on a GL device: without `options`, it sets
`ContextOptions::fInternalMultisampleCount` to 1. Graphite then draws paths from a coverage mask
atlas, so their anti-aliased edges differ slightly from those on WebGPU. This also turns off
multisampling on OpenGL ES 3.1 and desktop GL devices, which might support it.

**Gap.** An application that passes its own `options` for a GL device must set
`fInternalMultisampleCount` to 1 itself, and `ContextOptions` has no setter for it yet.

## The canvas texture

**WebGPU.** Skia reads its render target for blend modes that need the destination color, such as
`Overlay` and the runtime blenders, and copies it for backdrop filters. It needs the target texture
to allow `COPY_SRC` and `TEXTURE_BINDING`.

**GL backend.** The surface of a WebGL2 canvas is only a render attachment.

**Effect on Skia.** Skia drops the draws that read the destination, with the warning
"DrawContext::flush Image::Copy failed, draw pass dropped".

**Workaround.** None in the shim, because the application owns the surface. The application draws
into an offscreen Graphite surface, which has the usages that Skia needs, and then draws that
surface's image onto the canvas, as `wasm-wgpu-example` does. That costs one extra draw of the
whole frame.

## Errors in pipeline creation

**Gap.** The shim captures errors when it creates a shader module or creates a render pipeline
asynchronously, and reports them to Skia. It does not capture them when Skia creates a render
pipeline synchronously, which Graphite does when it compiles a pipeline inline. `wgpu` then passes
the error to its default handler, which panics. On the GL backend, where a shader that naga
translates can still fail in the GLSL compiler, one failing pipeline aborts the module instead of
dropping one draw.
