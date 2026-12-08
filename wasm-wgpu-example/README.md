# WebAssembly Sample with Graphite on WebGPU and WebGL2

Draws with Graphite in the browser through `wgpu`, on the browser's WebGPU or on `wgpu`'s WebGL2
backend, and compares both with Skia's raster backend on the CPU.
The module is built for `wasm32-unknown-unknown` and processed by [wasm-bindgen](https://wasm-bindgen.github.io/wasm-bindgen/), so it needs no Emscripten runtime in the browser.
This target is experimental.

## Build and Run the Example

Skia is compiled by the [WASI SDK](https://github.com/WebAssembly/wasi-sdk), a clang with a C and C++ runtime for WebAssembly.
Download release 33 from its [releases page](https://github.com/WebAssembly/wasi-sdk/releases), unpack it, and set `WASI_SDK_PATH` to its directory.
Without the variable, the build looks for the SDK in `/opt/wasi-sdk`.
Release 34 makes the released bindgen panic on libc++'s headers ([rust-bindgen#3397](https://github.com/rust-lang/rust-bindgen/issues/3397)).
The fix is merged into bindgen but not released yet.
Bindgen uses the SDK's libclang, unless `LIBCLANG_PATH` is set.

Install the target and the wasm-bindgen CLI, in the version of the `wasm-bindgen` crate in `Cargo.lock`:

```shell
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli
```

Then build the example:

```shell
export WASI_SDK_PATH=<path-to-wasi-sdk>
cargo build --release --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir web/pkg target/wasm32-unknown-unknown/release/wasm_wgpu_example.wasm
```

From the repository's root, `just wasm-example` does both, with the feature `full`, and
`just wasm-example debug` builds in debug.
A debug build draws several times slower, most of all on WebGL2 and the CPU.

The WebGL2 fallback is the default feature `webgl`.
It adds `wgpu`'s GL backend and the shader translator naga to the module.
Build with `--no-default-features` for a module that draws only on WebGPU.

The feature `full` turns on every optional `skia-safe` feature that the target supports: text
layout, SVG, Skottie, WebP, and WOFF2 fonts. It adds gallery tiles for them, and CI builds the
example with it.

Start a web server, with `just wasm-example-serve` from the repository's root (requires Node), or
with Python 3:

```shell
python3 -m http.server --directory web
```

Then open http://localhost:8000 in a browser with WebGPU.

## Checking the Page

`just wasm-example-check` loads the page in headless Chrome once for each backend, with
`?backend=<backend>&frames=5`.
It fails when the page throws or logs an error, when the backend is unavailable, or when the last
frame is nearly a single color, as a black frame is.
It prints each error in one line, and needs Node 22 and Chrome, Chromium, or Brave, which `CHROME`
can name.
Name backends to check only these, as in `just wasm-example-check webgl cpu`.

A script that drives the page in a browser, such as a test or an agent, reads its state from the
page instead of from screenshots and the console:

- The body's `data-error` attribute holds the first error in one line: a panic's message, or an
  exception's message with the first frame of its stack.
  The console holds the full stack traces, which run to thousands of characters, and after a trap
  every later call into the module logs another error.
- With `frames=N`, the visible canvas keeps its last frame in its `data-snapshot` attribute, as a
  PNG data URL.
- The comparison's canvases can be read with `getImageData`.

Browser automation often fails to take screenshots of the page while it animates.

## What the Page Shows

The page draws a gallery of tiles, each of which uses one group of Skia features, such as
gradients, blend modes, image filters, or text.
`src/gallery.rs` documents what each tile checks and what a failure looks like, and the page shows
that text when the pointer rests on a tile.

The buttons in the page's menu bar select what draws the gallery: the browser's WebGPU, `wgpu`'s
WebGL2 backend, or Skia's raster backend on the CPU.
A backend that the browser lacks is crossed out, and its tooltip says why.

A click on a tile compares it between all three, and a click on another tile moves the comparison there. A click on the compared tile or outside the tiles, or Esc, ends the comparison. The mouse over one of the comparison's images zooms in 4× on the same spot in all of them.
A box next to the tile shows how the tile's pixels differ between WebGPU and WebGL2, amplified
eight times, with the share of pixels that differ, and the tile from each of them enlarged on
either side.
Below them it shows the tile as Skia draws it on the CPU, between how each GPU backend differs from
it.
A tile that differs from the CPU's on both GPU backends points to Skia itself, one that differs on
one of them to that backend.
Without one of the GPU backends, the box compares the other one with the CPU.
The renderers that don't draw the gallery draw only the compared tile, so they cost little.

Space stops the animation and starts it again.
The page keeps drawing the still frame, so a comparison stays open on it.

The query string selects what runs:

- `backend=webgpu`, `backend=webgl`, or `backend=cpu` selects what draws the gallery at the start.
  `backend=auto`, the default, selects WebGPU where the browser has it, and WebGL2 otherwise.
- `without=webgpu`, `without=webgl2`, or `without=webgpu,webgl2` hides these from the module, to
  show the page as a browser without them sees it.
- `frames=N` stops after N frames.
  The visible canvas then keeps its last frame in its `data-snapshot` attribute, for scripts.

## Status

- On WebGPU, all tiles render, without warnings in the console.
- On WebGL2, all tiles render as well, thanks to workarounds in the shim and in `skia-safe`.
  [skia-wgpu/GL.md](../skia-wgpu/GL.md) describes each of them and what is still missing.
  The tiles differ from WebGPU only along anti-aliased edges, because Skia draws without
  multisampling on WebGL2.
- Skia reads and copies its render target for some blend modes and for backdrop filters, which
  needs the usages `COPY_SRC` and `TEXTURE_BINDING`.
  `wgpu` reports only `RENDER_ATTACHMENT` for a WebGPU canvas, although the browser accepts the
  others, so the example adds them.
  A WebGL2 canvas has only `RENDER_ATTACHMENT`, so on WebGL2 the example draws into an offscreen
  surface and then draws that onto the canvas.
- The left shadow of the shadows tile flickers while it moves, on every backend.
  Without Ganesh, Skia's shadow tessellator adds a curve's control points to the outline instead
  of points on the curve (`src/utils/SkShadowTessellator.cpp`, `handleQuad` and `handleCubic`).
  After the tessellator snaps the points to 1/16 pixel, the outline of a rounded rectangle turns
  concave at some heights, and the shadow of an opaque occluder then takes a different shape.
  Upstream Skia has the same code.
- The comparison reads the canvases right after each frame, because the browser keeps their pixels
  readable only until it shows them.
  After the last frame of `frames=N`, the comparison no longer changes.

## Notes

- A page can't wait for the GPU, so the Graphite context never does.
  `Context::submit_and_wait` isn't available, and the example calls `Context::check_async_work_completion` every frame.
  Before you drop a context, wait until `Context::has_unfinished_gpu_work` returns `false`.
  A context dropped with work in flight aborts the module, so the example keeps its contexts alive after the last frame.
- `skia-bindings` links the WASI SDK's libc and libc++, and supplies the allocator, the clock, and an empty file system for them.
  Set `SKIA_WASM_NO_LIBC` when you build to supply these yourself.
- The module uses WebAssembly's tail calls and exception handling.
  Skia chains the stages of its raster pipeline with tail calls, and libpng and FreeType recover from errors in their input with `setjmp` and `longjmp`, which the WASI SDK builds on exceptions.
  The module uses the standard exception handling instructions, not the legacy ones, which sets the minimum browser versions: Chrome 137, Firefox 131, and Safari 18.4.
- The browser reports the errors of a shader after Skia has used it, so they only show in the console.
