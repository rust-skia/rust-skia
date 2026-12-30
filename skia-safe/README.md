# <img alt="" width="48" align="top"  src="https://raw.githubusercontent.com/rust-skia/rust-skia/master/artwork/rust-skia-icon_512x512.png"/> Safe Rust bindings to the [Skia Graphics Library](https://skia.org/).

This packages contains safe Rust wrappers for Skia and uses [skia-bindings](https://crates.io/crates/skia-bindings) to build and interface with the Skia C++ library.

For information about the supported build targets and how to run the examples, please visit the [github page of the rust-skia project](https://github.com/rust-skia/rust-skia).

## Documentation

Function level documentation, ported from the Skia C++ headers, is available for a large part of the API. To get started, take a look at the [Rust examples](https://github.com/rust-skia/rust-skia/tree/master/skia-org/src/) or the [Skia documentation](https://skia.org). 

[SOUNDNESS.md](https://github.com/rust-skia/rust-skia/blob/master/SOUNDNESS.md) lists the known ways to cause undefined behavior from safe code, and explains why some functions are harder to use than their C++ counterparts.

## Bindings & Wrappers

Skia-safe wraps most parts of the public Skia C++ APIs:

- [x] Vector Geometry: Matrix, Rect, Point, Size, etc.
- [x] Most drawing related classes and functions: Surface, Canvas, Paint, Path
- [x] Effects and Shaders
- [x] Utility classes we think are useful
- [x] PDF & SVG rendering
- [x] Skia Modules
  - [x] Text shaping with [Harfbuzz](https://www.freedesktop.org/wiki/Software/HarfBuzz/) and [ICU](http://site.icu-project.org/home).
  - [x] Text layout (skparagraph)
  - [x] Animation via [Skottie](https://skia.org/docs/user/modules/skottie/)
- [ ] GPU Backends
  - [ ] Ganesh
    - [x] Vulkan
    - [x] OpenGL
    - [x] Metal
    - [x] Direct3D
  - [x] Graphite
    - [x] Context creation (Metal, Vulkan)
    - [x] `wgpu` devices, through Skia's Dawn backend (see the `wgpu` feature)
    - [ ] Backend type wrappers (Metal and Vulkan `TextureInfo`, precompile, `ImageProvider`)

Most wrappers don't require callbacks: Skia objects are created and manipulated directly. Where Skia needs to call back into Rust, skia-safe provides Rust traits and closures that Skia invokes through generated trampolines — for example the `RunHandler` trait for shaping, `ResourceProvider` for Skottie resources, `RustStream` for Rust I/O streams, and the Vulkan `GetProc` resolver. Classes that would require subclassing in C++ (such as `Drawable` and `RuntimeEffect`) are exposed as handles without a Rust subclassing interface yet; the cases where that matters are rather special, so we postponed them for now.

## Codecs

By default, full builds and prebuilt binaries of all platforms support the following image formats[^1]:

| Decoding                       | Encoding  |
| ------------------------------ | --------- |
| BMP, GIF, ICO, JPEG, PNG, WBMP | JPEG, PNG |

[^1]: skia-safe versions before 0.34.1 had no support for decoding GIF images.

In addition to that, support for the WEBP image format can be enabled through the features `webp-encode`, `webp-decode`, and `webp` explained below.

## Features

Skia-safe supports the following features that can be configured [via cargo](https://doc.rust-lang.org/cargo/reference/manifest.html#the-features-section):

Skia provides the `ganesh` and `graphite` GPU rendering engines. Vulkan and Metal require one of these engine features to be selected explicitly. OpenGL and Direct3D use Ganesh and enable it implicitly.

### `gl`

Platform support for OpenGL or OpenGL ES can be enabled by adding the feature `gl`. Since version `0.25.0`, rust-skia is configured by default to enable CPU rendering only. Before that, OpenGL support was included in every feature configuration. To render the examples with OpenGL, use

```bash
(cd skia-org && cargo run --features gl -- [OUTPUT_DIR] --driver gl)
```

#### `egl`, `x11`, `wayland`

These features are configure the Window manager integration. They are supported on Linux based platforms and enable the `gl` feature implicitly:

`egl` uses EGL instead of GLX to set up OpenGL contexts, a prerequisite for enabling `wayland`.

`x11` enables support for setting up X11 OpenGL contexts.

`wayland` enables support for the [Wayland display server protocol](https://en.wikipedia.org/wiki/Wayland_(display_server_protocol)) and implicitly enables `egl`.

### `vulkan`

Vulkan support can be enabled by adding `vulkan` and either `ganesh` or `graphite`. To render the Ganesh examples with Vulkan, use

```bash
(cd skia-org && cargo run --features vulkan -- [OUTPUT_DIR] --driver vulkan)
```

Note that Vulkan drivers need to be available. On Windows, they are most likely available already, on Linux [this article on linuxconfig.org](<https://linuxconfig.org/install-and-test-vulkan-on-linux>) might get you started, and on macOS with Metal support, [install the Vulkan SDK](<https://vulkan.lunarg.com/sdk/home>) for Mac and configure MoltenVK by setting the `DYLD_LIBRARY_PATH`, `VK_LAYER_PATH`, and `VK_ICD_FILENAMES` environment variables as described in `Documentation/getting_started_macos.html`.

### `metal`

Support for Metal on macOS and iOS targets can be enabled by adding `metal` and either `ganesh` or `graphite`.

### `d3d`

The Direct3D backend can be enabled for Windows targets by adding the feature `d3d`.

### `wgpu`

The `wgpu` backend is experimental.

Skia renders with Graphite on the device and queue of a [`wgpu`](https://wgpu.rs) application, and into its textures. The module `skia_safe::gpu::graphite::wgpu` takes the application's `wgpu::Device`, `wgpu::Queue`, and `wgpu::Texture`.

The feature `wgpu` selects the `wgpu` major version that this release recommends, which `skia_safe::wgpu` re-exports. An application that depends on `wgpu` itself enables the feature of its version instead, for example `wgpu-31`. A build enables exactly one of them.

Skia uses its Dawn backend, and the [skia-wgpu](https://github.com/rust-skia/rust-skia/tree/master/skia-wgpu) crate implements the WebGPU functions that the backend calls on `wgpu`, so neither Dawn nor any other WebGPU implementation is linked. There are no prebuilt binaries with this feature yet: Skia is built from source.

To render the examples with Graphite on `wgpu`, use

```bash
(cd skia-org && cargo run --features wgpu -- [OUTPUT_DIR] --driver wgpu)
```

### `textlayout`

The Cargo feature `textlayout` enables text shaping with Harfbuzz and ICU by providing bindings to the Skia modules skshaper and skparagraph. 

The skshaper module can be accessed through `skia_safe::Shaper` and the Rust bindings for skparagraph are in the `skia_safe::textlayout` module. 

On desktop targets, the ICU data (`icudtl.dat`) that the build includes holds only the items that Skia loads: the break rules and dictionaries, the emoji properties, and the data that resolves `-u-` keywords in locale tags. This saves about 7.5 MB per binary. To include the complete ICU data there, build Skia from source with `FORCE_SKIA_BUILD=1` and `SKIA_GN_ARGS="skia_icu_filter_data=false"`. Setting `SKIA_GN_ARGS` alone does not stop the download of the prebuilt binaries, which include the filtered data. Android, iOS, and WebAssembly builds embed the ICU data that Skia ships for those platforms, which this option does not change.

### `svg`

This feature enables support for rendering SVG files (`svg::Dom`).

### `skottie`

The Cargo feature `skottie` enables support for rendering Lottie animations through Skia's Skottie module. Skottie provides an API to load, parse, and render animations exported in the [Lottie JSON format](https://lottiefiles.github.io/lottie-docs/). The bindings are available in the `skia_safe::skottie` module.

### `webp-encode`, `webp-decode`, `webp`

`webp-encode` enables support for encoding Skia bitmaps and images to the [WEBP](https://en.wikipedia.org/wiki/WebP) image format, and `webp-decode` enables support for decoding WEBP to Skia bitmaps and images. The `webp` feature can be used as a shorthand to enable the `webp-encode` and `webp-decode` features.

### `binary-cache` (enabled by default)

`binary-cache` enables download pre-built skia binaries instead of building them locally.

### `embed-icudtl` (enabled by default)

Usually when Skia is used on **Windows**, the file `icudtl.dat` must be available in your executable's directory. But if this default feature is enabled, the `icudtl.dat` file is directly embedded in Rust and is automatically initialized before any of the `textlayout` features are used.

If this feature is disabled, the `icudtl.dat` file needs to be copied from the build's output directory to the executable's directory. If your executable directory is writable, this can be done by calling the function `skia_safe::icu::init()` before the `skia_safe::textlayout` module is used.

The output directory is displayed when skia-bindings is compiled with `cargo build -vv | grep "ninja: Entering directory"`, 

Simple examples of how to use the `skshaper` and `skparagraph` module bindings can be found [in the skia-org example command line application](https://github.com/rust-skia/rust-skia/blob/master/skia-org/src/).

### `embed-freetype`

On most platforms, Skia builds and runs well with the [FreeType](https://freetype.org/) version that is already installed. If you encounter FreeType related build errors on older platforms (like with for example Debian 9 "stretch"), `embed-freetype` makes sure that FreeType is built and embedded alongside with Skia.

On the Apple platforms and Windows, Skia does not use FreeType: it renders text with CoreText and DirectWrite. There, `embed-freetype` and `freetype-woff2` are ignored with a warning.

### `freetype-alongside-native`

On macOS and Windows, this feature builds and embeds FreeType next to CoreText and DirectWrite. `FontMgr::new()` stays CoreText or DirectWrite, and `FontMgr::custom_empty()` returns a FreeType font manager instead of `None`. Fonts loaded through it are measured and rasterized by FreeType, like on Linux, Android, and WebAssembly, so text can be laid out identically on every platform. With `freetype-woff2`, it also loads WOFF2 fonts.

No prebuilt binaries include FreeType for these platforms, so Skia is built from source. On the other platforms, this feature is ignored with a warning: either they use FreeType anyway, or they are not supported yet. To get FreeType everywhere, enable `embed-freetype` and `freetype-alongside-native` together: `embed-freetype` is then ignored where FreeType is built next to a native backend.

### `rename-bundled-symbols`

On Linux and the other targets that link ELF objects, Skia's archives contain the HarfBuzz and libwebp that Skia builds, under their public names: `hb_*`, `WebP*`, `VP8*`, and `SharpYuv*`. If an application also links the system HarfBuzz or libwebp, for example through GTK or Pango, the linker binds some of these calls to Skia's copy and others to the system's, and the application can crash. `rename-bundled-symbols` renames these symbols in all of Skia's archives after they are downloaded or built: `hb_` becomes `hk_`, `WebP` becomes `SkWP`, `VP8` becomes `SV8`, and `SharpYuv` becomes `SkShpYuv`. Skia keeps calling its own copies, and the system libraries keep their names.

With this feature, code outside Skia can no longer call the HarfBuzz and libwebp functions that Skia contains, for example a crate that relies on Skia to provide HarfBuzz. On macOS, iOS, Windows, and WebAssembly, and with `SKIA_USE_SYSTEM_LIBRARIES`, this feature has no effect and prints a warning.

## Multithreading

Conflicting with Rust philosophy, we've decided to fully support Skia's reference counting semantics, which means that all reference counted types can be cloned and modified from within the same thread. Immutable types, such as `Image`, `Picture`, and `Typeface`, are `Send` and `Sync`.

A raster `Surface` is not `Send`, but can be sent to another thread while its reference count is 1. It must be wrapped with the `Sendable` type and then unwrapped in the receiving thread. The trait `ConditionallySend` supports this with the following two functions:

`can_send(&self) -> bool` 

returns `true` if the handle can be sent to another thread right now.

`wrap_send(self) -> Result<Sendable<Self>, Self>` 

wraps the handle into a `Sendable` type that implements `Send`.

And the `Sendable` type implements:

`into_inner(self)`

which unwraps the original handle.

All other types that are not `Send`, such as GPU surfaces, `DirectContext`, `FontMgr`, `Shaper`, `textlayout::ParagraphBuilder`, and `svg::Dom`, can share objects with the sending thread even when their own reference count is 1. Create them on the thread that uses them. To move a GPU context together with its surfaces anyway, put all handles that share the context into one type and implement `Send` for it:

```rust
struct Gpu {
    surface: Surface,
    context: DirectContext,
}

// All handles that share the context are in this struct, and Metal contexts are not bound to a thread.
// A handle that stays behind would cause a data race.
unsafe impl Send for Gpu {}

impl Gpu {
    fn run(mut self) { /* draws on the receiving thread */ }
}

// Calling a method moves the whole struct into the closure, and not only the fields it uses.
thread::spawn(move || gpu.run());
```

To find out whether a handle holds the only reference to its object, use `is_unique()`.

For more information about the various wrapper types, take a look [at the rust-skia wiki](https://github.com/rust-skia/rust-skia/wiki/Wrapper-Types).

