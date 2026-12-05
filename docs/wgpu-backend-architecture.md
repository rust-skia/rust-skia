# Skia on `wgpu`: architecture

This document shows how Skia runs inside a `wgpu` application. The decisions behind it are recorded
in ADR 0003 (`docs/adr/0003-skia-runs-on-wgpu-through-a-webgpu-shim.md`) and in ADR 0004
(`docs/adr/0004-the-shim-exports-the-webgpu-functions-from-rust.md`), which decides how Skia's
calls reach the shim.

The document shows the design of the ADRs. Two parts of it appear only with the second supported
`wgpu` major version: the per-version `compat` module, and the `compile_error!` that rejects more
than one enabled `wgpu-NN` feature. With a single version, there is nothing for the
`compile_error!` to compare.

Terms used below:

- **Dawn backend**: Skia's Graphite backend for WebGPU. Skia names it after Dawn, Google's C++
  WebGPU implementation, but rust-skia links none of Dawn's implementation.
- **Dawn headers**: the C header `webgpu.h` and the C++ wrapper `webgpu_cpp.h`, together with the
  headers that they include. Dawn's generator produces them once per milestone, and
  `skia-bindings` keeps them in `skia-bindings/dawn` (ADR 0003).
- **Shim**: the `wgpu*` functions of `webgpu.h` that the Dawn backend calls, defined in the crate
  `skia-wgpu` as Rust functions with `#[no_mangle]`. Each of them converts its C arguments and
  calls the `wgpu` crate.

## Crate dependencies

An arrow points from a crate to a crate it depends on. The dotted arrow is not a Cargo dependency.
It shows that the linker resolves the `wgpu*` functions that Skia's library calls to the shim's
definitions. On ELF targets, Skia's Dawn backend declares these functions with hidden visibility,
so a shared library that contains Skia keeps them to itself and binds Skia's calls inside it.

```mermaid
flowchart TD
    app["Application"]
    safe["skia-safe<br/>feature wgpu = wgpu-31"]
    shim["skia-wgpu<br/>feature wgpu-31<br/>(shim)"]
    bindings["skia-bindings<br/>feature wgpu"]
    libskia["libskia-bindings.a<br/>Dawn backend, calls wgpu*<br/>libskia.a: Skia"]
    wgpu["wgpu 31"]

    app --> safe
    app -->|"directly, or through skia_safe::wgpu"| wgpu
    safe --> shim
    safe --> bindings
    shim --> bindings
    shim --> wgpu
    bindings --> libskia
    libskia -. "wgpu* symbols" .-> shim
```

The application and `skia-wgpu` must use the same `wgpu` major version, so that a `wgpu::Device` of
the application is the type that `skia-safe` accepts. An application that takes its `wgpu` crate
from `skia_safe::wgpu` gets that version without naming it.

## Build inputs

The checked-in Dawn headers feed both the compilation of Skia's Dawn backend and bindgen. Struct
layouts, enum values, and function signatures therefore come from one source on both sides of the
`wgpu*` calls. Only the milestone update runs Dawn's generator, so the dotted arrows are not part
of a build.

```mermaid
flowchart LR
    dawn["Dawn archive at the revision<br/>in Skia's upstream DEPS"]
    generator["Dawn generator<br/>(just dawn-headers)"]
    headers["Checked-in Dawn headers<br/>skia-bindings/dawn"]
    cc["cc build of skia-bindings<br/>Dawn backend"]
    bindgen["bindgen run of<br/>skia-bindings"]
    lib["libskia-bindings.a<br/>undefined wgpu* symbols"]
    rs["bindings.rs<br/>WGPU* types,<br/>WGPUProc* function types"]
    shim["skia-wgpu shim<br/>wgpu* definitions"]
    link["Link of the application"]

    dawn -.-> generator -. "milestone update" .-> headers
    headers --> cc --> lib
    headers --> bindgen --> rs --> shim
    lib --> link
    shim --> link
```

Next to each shim function, an assignment to its `WGPUProc*` type makes rustc check the function's
signature against the header. A function that the Dawn backend calls and the shim lacks usually
fails the link with an undefined symbol that names the function. The list of undefined `wgpu*`
symbols of `libskia-bindings.a` is the authoritative check.

## Path of one WebGPU call

When Skia creates a buffer, the call leaves Skia's C++ code through Dawn's inline C++ wrapper and
arrives directly in the shim, which calls `wgpu`. No function table sits in between.

```mermaid
sequenceDiagram
    participant Skia as Skia Dawn backend (C++)
    participant Cpp as webgpu_cpp.h (inline)
    participant Shim as skia-wgpu
    participant Wgpu as wgpu 31

    Skia->>Cpp: device.CreateBuffer(&desc)
    Cpp->>Shim: wgpuDeviceCreateBuffer(device, &desc)
    Shim->>Shim: convert WGPUBufferDescriptor
    Shim->>Wgpu: Device::create_buffer(&descriptor)
    Wgpu-->>Shim: wgpu::Buffer
    Shim-->>Skia: WGPUBuffer (shared wgpu::Buffer)
```

`wgpu` then runs the work on whichever native API it uses: Metal, Vulkan, Direct3D 12, or
OpenGL ES. On OpenGL ES and WebGL2, the shim makes up for features that Skia expects from WebGPU,
as [skia-wgpu/GL.md](../skia-wgpu/GL.md) describes.

## Creating a Graphite context and a surface

The application passes its own `wgpu` objects to `skia-safe`'s module `gpu::graphite::wgpu`.
`skia-wgpu` wraps clones of them in WebGPU handles, so Skia and the application share one device,
its queue, and its textures.

```mermaid
sequenceDiagram
    participant App as Application
    participant Safe as skia-safe
    participant Shim as skia-wgpu
    participant Skia as Skia (libskia-bindings.a)

    App->>Safe: context_factory::make_wgpu(&device, &queue)
    Safe->>Shim: BackendHandles::new(&device, &queue)
    Shim-->>Safe: WGPUInstance, WGPUDevice, WGPUQueue
    Safe->>Skia: ContextFactory::MakeDawn(DawnBackendContext)
    Skia-->>App: graphite::Context

    App->>Safe: surfaces::wrap_texture(&mut recorder, &texture)
    Safe->>Shim: TextureHandle::new(&texture)
    Shim-->>Safe: WGPUTexture, or an error for a format without a WebGPU equivalent
    Safe->>Skia: BackendTextures::MakeDawn, then WrapBackendTexture
    Skia-->>App: Surface that renders into the texture
```

`images::wrap_texture` wraps a texture as an image in the same way, with
`BackendTextures::MakeDawn` and `SkImages::WrapTexture`, so that Skia samples the application's
texture when it draws the image.

## Several `wgpu` major versions

`skia-wgpu` offers a feature `wgpu-NN` for each supported `wgpu` major version. Each feature
enables the module `vNN`, which binds the name `wgpu` to that version's crate and compiles the one
shared shim source. Where that version's API differs from the others, or where it deviates from
WebGPU in a way that Skia runs into, its `compat` module holds the difference. A version that needs
none, such as `wgpu` 31, has no `compat` module. All modules convert from the same generated C
types.

```mermaid
flowchart TD
    types["Generated C types<br/>(skia-bindings)"]
    src["Shared shim source<br/>shim/mod.rs"]
    subgraph v31 ["module v31 (feature wgpu-31)"]
        w31["wgpu = wgpu31"]
    end
    subgraph vNN ["module vNN (feature wgpu-NN)"]
        cNN["compat"]
        wNN["wgpu = wgpuNN"]
    end
    root["skia-wgpu crate root<br/>re-exports the enabled module"]
    exports["wgpu* exports<br/>(one set per build)"]

    types --> src
    src --> v31
    src --> vNN
    v31 --> root
    vNN --> root
    v31 -. "exports, when enabled" .-> exports
    vNN -. "exports, when enabled" .-> exports
```

A build enables exactly one `wgpu-NN` feature, because each version would export the same `wgpu*`
symbols. With the second supported version, `skia-wgpu` stops the build with a `compile_error!`
when more than one is enabled. Its `links` key keeps a second version of `skia-wgpu` out of the
dependency graph. `skia-safe` forwards
each `wgpu-NN` feature, and its feature `wgpu` enables the version that the release recommends.
Every `wgpu-NN` feature of `skia-safe` also enables its hidden feature `_wgpu`, on which all of
`skia-safe`'s `wgpu` code depends, so that code never names a version.

A new Skia milestone changes the generated C types, and the shared source is updated once. A new
`wgpu` major version adds a feature, a renamed dependency, and, where it needs one, a `compat`
module. `skia-bindings` does not depend on the `wgpu` version, so one prebuilt binary per feature
set serves every version.
