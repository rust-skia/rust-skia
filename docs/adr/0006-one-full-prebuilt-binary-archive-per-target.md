# One full prebuilt Skia archive per target

**Solves:** Almost every valid feature combination of `rust-skia` downloads a prebuilt binary instead of compiling Skia locally, while release CI builds roughly ten times fewer archives.

Status: proposed

## Context

`skia-bindings` downloads a prebuilt archive only when an archive was published for the exact set of requested Cargo features. Any other combination falls back to compiling Skia from source, which requires Python, GN, Ninja, and a C++20 toolchain.

Release `0.159.0` published 152 archives totaling 2.0 GB, yet covered only a small fraction of valid feature sets (measured on 2026-12-29, treating `pdf` and `jpeg` as given, `webp` as one feature, and excluding FreeType features and `wgpu`).

| Target | Valid feature sets | Exact archive in `0.159.0` |
| --- | ---: | ---: |
| `aarch64-apple-darwin` | 210 | 16 |
| `x86_64-pc-windows-msvc` | 190 | 15 |
| `x86_64-unknown-linux-gnu` | 310 | 15 |

A manifest review of 17 downstream projects (Slint, Freya, Vizia, skia-canvas, Grida, Neovide, Penpot, fframes, anyrender, rhwp, gosub, gst-plugin-skia, FerroUI, sone, meme-generator-rs, kotlin-desktop-toolkit, and dxpdf) showed that Grida's native build, fframes without a GPU backend, and `vulkan` builds in Slint and anyrender all miss exact archives and compile Skia from source.

## Decision

Each release publishes one full prebuilt archive per target, built with every additive feature supported on that target, plus one extra archive per Linux target for `embed-freetype`. Every compatible feature request downloads that full archive. The requested Cargo features continue to control everything else.

- `skia-safe` exposes only the Rust API enabled by `#[cfg(feature = ...)]`.
- `BinariesConfiguration::from_features` links only the Skia module archives (`skparagraph`, `skshaper`, `skunicode_*`, `svg`, `skresources`, `skottie`, `sksg`, `jsonreader`) required by the request.
- `platform::link_libraries` links only the system libraries required by the request.
- Source builds continue compiling only the requested features.

This works because Skia and `skia-bindings` ship as static libraries. Under Cargo's default `-whole-archive` static linking, the linker extracts only object members referenced by the caller and discards unused code.

### Measured baseline (2026-12-29, `0.159.0` / Skia m159)

Experiments pointing `SKIA_BINARIES_URL` at larger archives established the baseline before any code changes.

- **macOS build, tests, and crate types:** All 27 tested pairs of a feature set against a larger archive built, linked, and rendered the same PNG (including 12 feature sets against one local archive containing Ganesh, Graphite, GL, Metal, Vulkan, Skottie, WebP, and Dawn). `skia-safe` library tests passed equally (153 tests with `pdf`, 157 with `pdf,ganesh,metal`). `cdylib`, `dylib`, and `staticlib` (including `-ObjC` and `-all_load`) all linked, and a program without PDF grew by 17 KB (2689 KB to 2706 KB).
- **Cross-platform symbol links:** Compiling `skia-safe` across all 47 feature sets published for macOS, Linux, and Windows and linking every referenced symbol (1,291 to 2,089 symbols per link) against every larger archive succeeded for 52 of 52 pairs on macOS, 44 of 61 pairs on Linux (Debian 13 libraries), and had zero missing Skia symbols across 50 of 50 pairs on Windows (without Microsoft SDK libraries). All 17 Linux failures came solely from the native GL interface addressed below.

## Download keys, eligibility, and rollout

The full archive uses a dedicated key suffix (`-full`) that cannot collide with any Cargo feature name.

- **Exact key (unchanged, still used for source-build exports):** `{hash}-{target}[-{sorted-features}][-static][-debug]`
- **Full archive key:** `{hash}-{target}[-ftembed]-full[-static][-debug]`

The migration switches GitHub Releases directly to full archives with no overlap release.

- **Default GitHub Releases URL:** `download.rs` requests the `-full` key directly. Skipping an exact-key probe avoids a guaranteed HTTP 404 on every default download once per-project archives are retired.
- **Custom `SKIA_BINARIES_URL` with `{key}`:** `download.rs` tries the exact key first and falls back to the `-full` key. Mirrors, nixpkgs/Gentoo/Flathub recipes, NativeScript's cached source builds, and the QA workflow's `reuseBinaries` step keep working whether they host exact archives or full archives.
- **Custom `SKIA_BINARIES_URL` without `{key}`:** `download.rs` downloads that single URL and accepts the archive if its `key.txt` matches the exact request or a compatible full archive.

Unpacking stages into a fresh temporary directory, verifies `tag.txt` and `key.txt` compatibility before moving files into `OUT_DIR/skia`, and logs the selected archive key so cache-dependent failures stay reproducible. On a miss or failed validation, staging is discarded and the build falls back to compiling the original request from source (or panics when `no-compile` or `FORCE_SKIA_BINARIES_DOWNLOAD` forbids building). A fallback archive is never re-exported under an exact key.

To distinguish split `-full` archives from monolithic exact archives (such as custom mirrors, NativeScript exports, or QA `reuseBinaries`), `download::try_prepare_download` returns a `DownloadOutcome` (`BuildFromSource`, `ExactArchive`, or `FullArchive`) derived from `key.txt`. `BinariesConfiguration::commit_to_cargo` links the selectable codec, PDF-subset, and standalone HarfBuzz libraries only for `FullArchive`, while `BuildFromSource` and `ExactArchive` link `libskia.a` without those extra archives.

### Non-additive axes and excluded features

Some build options change ABI, linking mode, or compiled behavior in ways a single archive cannot cover.

- **Separate archives:** Linux `embed-freetype` replaces system `libfreetype` with bundled FreeType. Static CRT linkage (`crt-static`) and `SKIA_DEBUG=1` change ABI and debug-only struct layouts. Each keeps its own archive key component and never cross-upgrades.
- **FreeType normalization on Android and WebAssembly:** In `platform.rs`, `FreeTypeBuild::Always` currently groups platforms that choose between system and embedded FreeType (Linux, musl, FreeBSD) together with platforms that always embed FreeType (Android, Emscripten, `wasm32-unknown-unknown`). Splitting `FreeTypeBuild::Always` into `FreeTypeBuild::SystemOrEmbedded` and `FreeTypeBuild::AlwaysEmbedded` lets `redundant_features` strip `embed-freetype` on Android and WebAssembly so `full_key` emits `-ftembed` only on `SystemOrEmbedded` targets (and removes the special-case `.disable("embed-freetype")` rules in `mk-workflows/src/config.rs`).
- **Excluded from `-full` (build from source):** `freetype-alongside-native` and `freetype-woff2` have never been published in prebuilt binaries and stay out of `-full`. Including `freetype-alongside-native` without Rust gating would also switch Freya's font rendering to FreeType, because Freya falls back to the system font manager when `FontMgr::custom_empty()` returns `None`. Requests enabling either feature bypass `-full` and compile from source.
- **Cache bypass:** `use-system-jpeg-turbo`, `SKIA_USE_SYSTEM_LIBRARIES`, and `SKIA_GN_ARGS` always bypass prebuilt downloads. Including `use-system-jpeg-turbo` in this check also closes an existing bug where it was absent from `Features::to_key()` and could silently download a stock archive built with Skia's bundled `libjpeg-turbo`.

## Bindings and header invariance

Each `-full` archive ships a single `bindings.rs` generated from the full feature set. Any eligible subset reuses that file by rule, without maintaining a curated per-request manifest.

`bindgen` assigns positional numeric suffixes to overloaded C++ methods (`SkCanvas_readPixels`, `SkCanvas_readPixels1`, `SkCanvas_readPixels2`) and flattens C++ namespaces. The native linker sees only the C++ mangled symbol in `#[link_name]`, not the Rust suffix. Adding an `#ifdef`-guarded overload inside a class can silently bind the wrong overload when two overloads share the same Rust FFI signature, such as `const int&` and `const int*` (reproduced with bindgen 0.73.2: inserting `#ifdef EXTRA static int pick(const int& x);` before `static int pick(const int* x);` shifted `Example::pick1(&42)` from symbol `EPKi` to `ERKi` with an identical Rust signature).

Auditing Skia m159 shows that no feature-controlled shift occurs today.

- **Exhaustive header scan:** Across all 360 Skia headers transitively included by `skia-bindings/src/*.cpp`, only 14 lines reference feature-toggled macros (`SkTypes.h`, `GrGLTypes.h`, `SkiaVulkan.h`, `SkShaper.h`, `SkUnicode.h`), and none alter shared struct layouts, enum values, or overload order across Cargo features.
- **Overload audit:** `skia-safe` uses at most 87 overloaded bindgen calls across 56 groups, of which only 3 groups need a feature (`GrDirectContext::purgeUnlockedResources` and the `GrBackendFormat` copy constructor under `ganesh`, `GrDirectContext::storeVkPipelineCacheData` under `ganesh + vulkan`, and `TextShadow` constructors under `textlayout`). Six overload groups in Skia have Rust-indistinguishable signatures (such as `SkImage::makeShader`), and `skia-safe` uses none of them.
- **Published and local diffs:** Across all 163 subset/superset pairs in the `0.159.0` published archives and in a full `syn`-level diff between `--no-default-features` and an all-features macOS build, every shared `extern "C"` function, `#[link_name]`, `impl` method, and layout assertion matched. Only 9 type declarations differed (`GrSurfaceOrigin`, `GrBackendSemaphore`, `GrBackendTexture`, `GrDirectContext`, `GrRecordingContext`, `SkFontDescriptor`, `SkGPUContext`, `skgpu_graphite_Recorder`, `skgpu_graphite_RecorderOptions`). Each was a forward declaration (`_unused: [u8; 0]` or an empty `#[repr(i32)]` enum) expanding to its full definition without dropping `Debug` or changing `#[repr]`, and `skia-safe` uses them only behind raw pointers when their feature is disabled.
- **Fixed-size GPU wrappers:** Skia's polymorphic GPU types (`GrBackendFormat`, `GrBackendTexture`, `GrBackendRenderTarget`, `GrBackendSemaphore`, `MutableTextureState`, `graphite::BackendTexture`, `graphite::TextureInfo`, `graphite::BackendSemaphore`) use `SkAnySubclass<Base, kMaxSubclassSize>` with fixed, feature-independent sizes.
- **Preventing `<windows.h>` macro leakage:** Today `skia_bindgen.rs` passes `src/d3d.cpp` to bindgen before `shaper.cpp`, `paragraph.cpp`, `svg.cpp`, and `skottie.cpp`. Because `d3d.cpp` pulls in `<windows.h>`, macros such as `LoadImage` leak into later headers and rename `SkSVGImage_LoadImage` to `SkSVGImage_LoadImageA` (unused today, though future leaks could affect used symbols). Moving `src/d3d.cpp` to the end of `binding_sources` and defining `WIN32_LEAN_AND_MEAN` and `NOMINMAX` in `src/d3d.cpp` isolates Windows macros from every other Skia header.

Direct bindgen method calls (~560 in `skia-safe`) therefore stay in place rather than being wrapped in `C_*` forwarding shims, avoiding extra jumps in tight geometry and path loops and real nested calls on `wasm32-unknown-unknown` (which compiles with `-fno-optimize-sibling-calls`). Automated CI checks guard against future Skia milestones introducing a shift.

## Decoupling behavior-changing features and isolating archives

Three couplings prevent an unmodified full build from serving smaller requests safely. Each is resolved explicitly.

### 1. Split multi-feature C++ shims and isolate feature-gated archives

Today `bindings.cpp` bundles core Skia with `pdf`, `jpeg-encode`, `jpeg-decode`, and `webp-decode`, `graphite.cpp` bundles core Graphite with `#ifdef SK_METAL` and `#ifdef SK_VULKAN`, and `vulkan.cpp` bundles shared Vulkan helpers with Ganesh Vulkan. Pulling any core or Graphite symbol loads the whole object file and drags unrequested backends or system frameworks into the link.

- Split `pdf.cpp`, `jpeg-encode.cpp`, `jpeg-decode.cpp`, and `webp-decode.cpp` out of `src/bindings.cpp`.
- Split `graphite-metal.cpp` and `graphite-vulkan.cpp` out of `src/graphite.cpp`.
- Split `ganesh-vulkan.cpp` out of `src/vulkan.cpp`.
- Place `wgpu.cpp` and Skia's Dawn backend (`skia_graphite_dawn_sources`) in a separate archive `libskia-bindings-wgpu.a`, linked only when `wgpu` is enabled. Because the Dawn backend leaves `wgpu*` symbols undefined for `skia-wgpu` to export (ADR 0004), separating the archive guarantees non-`wgpu` builds never encounter those undefined symbols, even under whole-archive linking.

### 2. Linux native GL interface via Rust-side dispatch

In Skia's `BUILD.gn`, `skia_use_egl` and `is_linux && skia_use_x11` sit in an `else if` chain that compiles one `GrGLMakeNativeInterface()` implementation. `GrGLGpu::Make` also calls `GrGLMakeNativeInterface()` directly unless `SK_DISABLE_LEGACY_GL_MAKE_NATIVE_INTERFACE` is defined, pulling `libEGL.so` or `libGL.so` even into `gl`-only builds that use `Interface::new_load_with`.

- Define Skia's upstream `SK_DISABLE_LEGACY_GL_MAKE_NATIVE_INTERFACE` flag on Linux for both `-full` and source builds, and leave `skia_use_egl` and `skia_use_x11` off in GN so both build modes stay identical.
- Update `src/gl.cpp`: remove the dead null-interface `else` branch in `C_GrDirectContext_MakeGL` (`skia-safe/src/gpu/ganesh/gl/direct_context.rs` already requires a non-null `gl::Interface`, and removing the `GrDirectContexts::MakeGL(options)` overload call keeps `src/gl.cpp` compiling both with and without `SK_DISABLE_LEGACY_GL_MAKE_NATIVE_INTERFACE`), and guard `C_GrGLInterface_MakeNativeInterface` with `#if !defined(SK_DISABLE_LEGACY_GL_MAKE_NATIVE_INTERFACE)`.
- Compile `src/gpu/ganesh/gl/egl/GrGLMakeEGLInterface.cpp` (34 lines) plus `src/egl.cpp` into `libskia-bindings-egl.a`, and `src/gpu/ganesh/gl/glx/GrGLMakeGLXInterface.cpp` (44 lines) plus a new `src/glx.cpp` (`C_GrGLInterfaces_MakeGLX`) into `libskia-bindings-glx.a`. For system-Skia builds (`SKIA_LIBRARY_SEARCH_PATH`), compile only the thin `src/egl.cpp` and `src/glx.cpp` shims so they link against system Skia's own `GrGLInterfaces::MakeEGL` / `MakeGLX`.
- Link `libskia-bindings-egl.a` only when `egl` is enabled and `libskia-bindings-glx.a` only when `x11` is enabled without `egl`.
- Dispatch `Interface::new_native()` on Linux in Rust (`skia-safe/src/gpu/ganesh/gl/interface.rs`) using `#[cfg(feature = "egl")]` → `make_egl()`, `#[cfg(all(not(feature = "egl"), feature = "x11"))]` → `make_glx()`, and `None` otherwise.

Because EGL and GLX live in separate feature-gated archives and source builds use the same shims, headless Linux hosts without `libEGL.so`, `libGL.so`, `libwayland-egl.so`, or `libGLESv2.so` link cleanly for non-GL and `gl`-only builds, even under `--whole-archive`.

### 3. Selectable `SkCodec` and `SkPDFSubsetFont` static libraries

Two translation units inside `libskia.a` are called unconditionally by core and PDF code, and their behavior is fixed by `#if` directives at compile time.

- **`src/codec/SkCodec.cpp`** registers JPEG and WebP decoders into `SkCodecs::get_decoders()` when `SK_CODEC_DECODES_JPEG` or `SK_CODEC_DECODES_WEBP` is defined. Leaving them compiled in pulls `libjpeg` and `libwebp` (~0.2 MB for WebP) into `Image::from_encoded` and silently decodes those formats when their features are disabled.
- **`src/pdf/SkPDFSubsetFont.cpp`** enables HarfBuzz font subsetting when `SK_PDF_USE_HARFBUZZ_SUBSET` is defined. Compiling it with HarfBuzz pulls Skia's bundled HarfBuzz (~2 MB) into every default (`pdf`, no `textlayout`) build. Linking a program that uses its own HarfBuzz 8 (`harfbuzz-sys` bundled, matching FerroUI's default setup) with HarfBuzz ahead of Skia confirmed the breakage:

| Archive | macOS | Linux |
| --- | --- | --- |
| `pdf` only | works | links |
| Larger archive with `textlayout` | links, then crashes in HarfBuzz | 91 duplicate symbols |
| Larger archive with plain `SkPDFSubsetFont.o` | works | links |

Add a GN argument `skia_split_selectable_units = false` in the `rust-skia/skia` fork. Source builds leave it `false` and build unchanged. Full archive builds set it to `true`, which makes three coordinated GN changes.

- `:skia` omits `SkCodec.cpp` and `SkPDFSubsetFont.cpp`, and `optional("pdf")` drops its `//third_party/harfbuzz` dependency so `libskia.a` embeds zero HarfBuzz objects.
- `:skshaper` sets `complete_static_lib = false` (matching `:skparagraph` and `:svg`) so `libskshaper.a` no longer embeds a duplicate copy of HarfBuzz.
- Ninja builds standalone `libharfbuzz.a` (`//third_party/harfbuzz`) plus six single-object static libraries (`complete_static_lib = false`): `skia-codec-{none,jpeg,webp,jpeg-webp}` and `skia-pdf-subset-{none,harfbuzz}`.

For `FullArchive`, `build.rs` links exactly one codec library matching `(jpeg-decode, webp-decode)`, when `pdf` is enabled exactly one PDF subset library matching `pdf && textlayout`, and when `textlayout` is enabled standalone `libharfbuzz.a`. Archive link order is never relied upon to shadow duplicate symbols.

Because GNU `ld` scans static libraries left-to-right (and `libskia.a` calls `SkCodec` and `SkPDFSubsetFont`, which in turn call `libskia.a` and `libharfbuzz.a`), `commit_to_cargo()` emits `libharfbuzz.a` **after** both `skshaper` and `skia-pdf-subset-harfbuzz`, placing static archives in topological order (`skia-bindings[-wgpu|-egl|-glx]` → modules → `skia` → `skia-codec-*` → `skia-pdf-subset-*` → `harfbuzz` → system libraries). On Unix, Cargo's default `static=` (`+bundle`) packs all native static archives into the single `libskia_bindings.rlib` archive that GNU `ld` rescans to a fixed point, while the explicit order also keeps unbundled links clean.

A local experiment on `aarch64-apple-darwin` (Skia m159) confirmed that substituting selected `SkCodec.o` and `SkPDFSubsetFont.o` objects matched source-built `Codec::from_data` and `Image::from_encoded` results across all 8 combinations (`pdf`, `pdf,textlayout`, `pdf,webp-decode`, `pdf,textlayout,webp-decode`, empty, `webp-decode`) and produced byte-for-byte identical PDFs (22,278 bytes without `textlayout` and 3,888 bytes with `textlayout`).

Shipping `libharfbuzz.a` once instead of embedding it inside both `libskia.a` and `libskshaper.a` (41.7 MB each in debug) also shrinks the `-full` archive substantially.

## Resulting archive layout

```text
skia-binaries-{hash}-{target}[-ftembed]-full[-static][-debug].tar.gz
└── skia-binaries/
    ├── tag.txt, key.txt, LICENSE_SKIA, bindings.rs
    ├── libskia.a, libskia-bindings.a
    ├── libskia-bindings-wgpu.a                            # targets supporting wgpu
    ├── libskia-bindings-egl.a, libskia-bindings-glx.a     # Linux only
    ├── libskia-codec-{none,jpeg,webp,jpeg-webp}.a
    ├── libskia-pdf-subset-{none,harfbuzz}.a
    ├── libharfbuzz.a                                      # linked once when textlayout is enabled
    ├── libskparagraph.a, libskshaper.a, libskunicode_core.a, libskunicode_icu.a [, icudtl.dat]
    └── libsvg.a, libskresources.a, libskottie.a, libsksg.a, libjsonreader.a
```

## CI verification gates

Every release and Skia milestone update must pass four automated checks.

1. **Exhaustive header and bindings invariance:** Compute the feature-toggled macro closure via `clang++ -dM -E`, scan every transitive Skia header for `#if` branches touching those macros, and compare `bindings.rs` with `syn` to verify identical types, derives, layout assertions, `impl` methods, and `extern "C"` signatures and `#[link_name]`s (allowing only forward-declared stubs expanding without dropping traits or changing `#[repr]`). Also report any used overload with a Rust-indistinguishable sibling, and keep the synthetic `const int&` / `const int*` header as a negative test for the checker.
2. **Per-feature link and run matrix:** For each target, link a test consumer against the `-full` archive with no features, each feature individually, and all features, and run it where the host supports execution. Run Linux links without EGL, GL, or Wayland development packages installed, and link a `cdylib` with `-z defs`.
3. **HarfBuzz coexistence:** Link and run a consumer with default `pdf` (without `textlayout`) alongside bundled `harfbuzz-sys`.
4. **Runtime behavior parity:** Verify that disabled codecs fail to decode, that `FontMgr::custom_empty()` matches source builds, and that PDF output with and without `textlayout` matches source builds.

## Migration steps

1. **Decouple shims, bindgen hygiene, and selectable units:** Split `bindings.cpp`, `graphite.cpp`, and `vulkan.cpp`, isolate `libskia-bindings-wgpu.a`, move `d3d.cpp` last in `skia_bindgen.rs` with `WIN32_LEAN_AND_MEAN`/`NOMINMAX`, switch Linux GL uniformly across source and `-full` builds to `SK_DISABLE_LEGACY_GL_MAKE_NATIVE_INTERFACE` plus `libskia-bindings-{egl,glx}.a` and Rust dispatch (removing the dead null-interface branch in `src/gl.cpp`), split `FreeTypeBuild::Always` into `SystemOrEmbedded` and `AlwaysEmbedded`, and add `skia_split_selectable_units` (with standalone `libharfbuzz.a`) in the Skia fork.
2. **Verify untested targets and add CI gates:** Implement the four CI checks above. Complete link and runtime checks that were not part of the initial baseline: Windows with full Microsoft SDK libraries, Linux runtime execution and GL interface selection (including GNU `ld` link order), Android, iOS, Emscripten, whole-archive linking on Linux and Windows, and GPU rendering against `-full`. Test `graphite` on `aarch64-pc-windows-msvc` and encode per-target supported features in the profile definition if `graphite` must stay excluded on Windows ARM. `wasm32-unknown-unknown` is not yet built in release workflows and stays on source builds until a release job is added for it.
3. **Update binary cache in `skia-bindings`:** Return `DownloadOutcome` (`BuildFromSource` / `ExactArchive` / `FullArchive`) from `try_prepare_download`, separate unpack from `commit_to_cargo()`, link only `F_req`'s modules, system libraries, and (for `FullArchive`) selected codec, PDF-subset, and standalone HarfBuzz libraries in topological order, add `full_key` resolution (direct `-full` on default URL, exact → `-full` on custom `{key}` URL, `-ftembed` only on `SystemOrEmbedded` targets), add staging validation of `tag.txt` and `key.txt`, and bypass downloads for `use-system-jpeg-turbo`, `SKIA_USE_SYSTEM_LIBRARIES`, `SKIA_GN_ARGS`, `freetype-alongside-native`, and `freetype-woff2`.
4. **Switch release workflows:** Replace the per-project matrices in `mk-workflows/src/config.rs` with one `-full` job per target (plus `embed-freetype` on Linux) and publish the release.

## Consequences

- Release CI drops from 152 archives (2.0 GB) to roughly 14 archives (~0.4 GB), and nearly every valid feature combination downloads prebuilt binaries.
- Download size increases for non-`textlayout` builds (notably Slint, the largest downloader, currently 3–10 MB) to an estimated 20–25 MB after HarfBuzz deduplication. Final linked executable size stays effectively unchanged.
- Every feature included in a target's `-full` archive must build together on that target's CI runner. A build failure in one optional feature blocks that target's `-full` archive until fixed or excluded.
- `skia-bindings` exposes the full FFI declarations when using `-full`, while `skia-safe` preserves its feature-gated public API.
- On Linux, whole-archive linking (`--whole-archive`) stays safe without GL/EGL/Wayland packages because EGL, GLX, and Dawn live in separate archives. On Windows and macOS, forcing all members of `libskia.a` (`-all_load`, `/WHOLEARCHIVE`) references standard OS SDK libraries (`Metal`, `Foundation`, `d3dcompiler`, `opengl32`).
- The `rust-skia/skia` fork carries a small (~30-line) GN patch for `skia_split_selectable_units` across milestone updates.
- **Follow-up (out of scope):** Applications that enable `textlayout` alongside their own `harfbuzz-sys` still collide on Skia's vendored HarfBuzz symbols today. Isolating HarfBuzz symbols for that case remains separate work.

## Considered Options

- **Rejected: split each target's build into composable module archives (`core`, `textlayout`, `svg`, `skottie`, `wgpu`).** Cuts non-`textlayout` downloads roughly in half at the same CI build count, because `textlayout`, `skottie`, and `wgpu` account for most of the archive size. Breaks the single-file `SKIA_BINARIES_URL` contract used by offline builds, nixpkgs, Gentoo, and Flathub, and complicates multi-archive download and caching.
- **Rejected: split `libskia.a` per GPU engine or backend.** Individual GPU backends (`gl`, `vulkan`, `metal`) are only ~1–1.3 MB each in debug (~200–300 KB gzipped in release), while splitting them requires invasive `BUILD.gn` fork patches that conflict on every Skia milestone update.
- **Rejected: two tiers per target (`-base` without `textlayout`/`svg`/`skottie`/`wgpu`, plus `-full`).** Keeps a single file per build and smaller non-`textlayout` downloads, at the cost of doubling CI build time and maintaining two tested profiles per target.
- **Rejected: pick the smallest suitable archive from today's published set.** Requires a list of published archives in `build.rs` and helps little without the behavior fixes (covered feature sets rise only from 16 to 28 of 210 on macOS, 15 to 32 of 190 on Windows, and 15 to 69 of 310 on Linux, because no archive combines Metal with Vulkan or Ganesh with Graphite).
- **Rejected: enable the extra Cargo features automatically.** A build script cannot enable Cargo features, and doing so would change `skia-safe`'s public API and linked system libraries.
- **Rejected: per-request `bindings.rs` with an explicit tested manifest.** Preserves identical `skia-bindings` public items and overload suffixes to a source build (measured at 109 KB and 236 KB gzipped per file), but covers only enumerated requests and adds CI `gn gen` + `bindgen` loops and manifest deduplication when Skia's headers are already feature-invariant and exhaustively verifiable.
- **Rejected: wrap all ~560 direct C++ method calls in `C_*` shims with `.ignore_methods()`.** Eliminates bindgen overload numbering at the generator level, but creates a large maintenance surface, adds a tail jump on hot geometry and path loops, and adds a real nested call frame on `wasm32-unknown-unknown` because `-fno-optimize-sibling-calls` disables automatic tail calls.
- **Rejected: `SK_DISABLE_LEGACY_INIT_DECODERS` with Rust-side `SkCodecs::Register`.** Avoids splitting `SkCodec.cpp`, but requires a lazy `Once` to run before every indirect Skia decode path (`SkPicture`, `Skottie`, `SVG`) and still requires splitting `SkPDFSubsetFont.cpp`.
- **Rejected: post-build archive stripping (`ar d` / `lib.exe /REMOVE`) instead of a GN patch.** Keeps the Skia fork untouched, but relies on toolchain-specific archive surgery across `ar`, `llvm-ar`, `lib.exe`, and `emar` and duplicates Skia's internal HarfBuzz and codec compiler flags in `skia-bindings`.
- **Rejected: rename Skia's vendored HarfBuzz symbols instead of splitting `SkPDFSubsetFont.cpp`.** HarfBuzz has no prefix macro (579 C `hb_*` functions, 37 `_hb_*` globals, and thousands of C++ mangled internal symbols), binary symbol rewriting across ELF, Mach-O, COFF, and WASM is fragile, `SkCodec.cpp` still needs splitting, and `pdf`-only binaries would still gain ~2 MB of HarfBuzz code.
- **Rejected: publish exact and `-full` archives together for one overlap release with exact-first lookup on the default URL.** Adds temporary transition logic and doubles release CI work when CI verification gates, `FORCE_SKIA_BUILD=1`, and patch releases provide sufficient rollback safety.
- **Rejected: include `freetype-alongside-native` or `freetype-woff2` in `-full`.** `freetype-woff2` alters FreeType decoding globally inside `SkFontHost_FreeType.o`, and neither feature has previously shipped in prebuilt binaries.
