# rust-skia Docs Porting Tracker

Persistent tracker of documentation ported from Skia C++ headers into `skia-safe` Rust rustdoc and **verified for completeness** against the C++ header (rule: C++ doc ported COMPLETELY, no shortening; only allowed drops = fiddle example links, out-param/nullptr→Option, ownership sentences, name translation + intra-doc links).

**Current state:** the dated sections below are ordered newest first. Each `# mXX update` section records the docs ported for one milestone update. The `# m153 doc corpus` section after them is the base they update, verified against the m153 headers on 2026-09-08, and it still applies to every header that no later update changed.

# m160 update (2026-12-12)

Milestone m160: crates `0.160.0`, Skia submodule tag `m160.0`. The docs of the new and changed m160 items:

- `ColorType::BGR888x`, from the comment on `kBGR_888x_SkColorType` in `include/core/SkColorType.h`, with `kRGB_888x` as a link to `ColorType::RGB888x`.
- `ContextOptions::enable_runtime_opts()` and `set_enable_runtime_opts()`, from `fEnableRuntimeOpts` in `include/core/SkContextOptions.h`. The C++ name `SkOpts` is left out, because it names a Skia-internal table. The sentence that `true` is the default is rust-skia's own, as for `thread_safe_shared_resources()`.
- `ganesh::ContextOptions::allow_discardable_msaa_on_imagination`, from `fAllowDiscardableMSAAOnImagination` in `include/gpu/ganesh/GrContextOptions.h`.
- `graphite::Context::oomed()`, from `oomed()` in `include/gpu/graphite/Context.h`.
- `ZeroInitialized`, `codec::Options::prior_frame`, and `Codec::incremental_decode()`, whose docs changed in `include/codec/SkCodec.h`. `incremental_decode()` now returns the row count on `Result::ErrorInInput` as well, because Skia always sets it there.

---

# PaintFilterCanvas (follow-up to PR rust-skia/rust-skia#1404, 2026-12-12, milestone m159)

The PR is rust-skia/rust-skia#1408, a follow-up to rust-skia/rust-skia#1404. `utils/paint_filter_canvas.rs`, ported from `include/utils/SkPaintFilterCanvas.h`, which is the same in Skia submodule tags `m158.6` and `m159.1`:

- Module `//!` from the `\class SkPaintFilterCanvas` overview. "base class" is left out, because the Rust type is not subclassed.
- `PaintFilterCanvas::new()`, from the constructor comment.
- `PaintFilter::on_filter()`, from `onFilter()`. Its Note keeps the C++ advice to override drawPicture and drawTextBlob, and adds that a `PaintFilter` cannot override them but `Picture::playback()` filters a picture's paints.
- `getBaseLayerSize()` and `recordingContext()` carry only `//` comments, and `Type` is undocumented and unused, so nothing is ported for them.
- rust-skia's own docs: the `PaintFilter` trait, `on_draw_annotation()`, `filter()`, and the type's bullet list of which draws reach the filter (checked against `src/utils/SkPaintFilterCanvas.cpp`, `src/utils/SkNWayCanvas.cpp`, and `SkCanvas::drawPicture` in `src/core/SkCanvas.cpp`). Two bullets rest on Skia internals that the header accounting of a milestone update does not cover, so re-check them on each update. The `draw_picture()` bullet depends on `kMaxPictureOpsToUnrollInsteadOfRef` (1) in `src/core/SkCanvasPriv.h`, up to which `SkCanvas::drawPicture` plays a picture back instead of forwarding it. The bullet on open saves depends on `~SkNWayCanvas()` calling `removeAll()` before `~SkCanvas()` restores them.

---

# m159 update (2026-11-24)

Milestone m159: crates `0.159.0`, Skia submodule tag `m159.1`. The PR is rust-skia/rust-skia#1389. The docs of the new and changed m159 items:

- `Context::make_recorder()`, from the comment on `makeRecorder()` in `include/core/SkContext.h`. The sentence that `BackendSelection::GPU` returns `None` without a GPU backend comes from the comment on `kGPU`.
- `BackendSelection`, rust-skia's own summary. Its variants keep the bindgen re-export without docs, because the C++ comments are plain `//` comments that bindgen does not carry.
- The cache methods of `Context` (`font_cache_limit()` through `set_typeface_cache_count_limit()`), from the matching functions of `include/core/SkGraphics.h`, because `include/core/SkContext.h` documents none of them. The C++ parameter lists are left out, because each method has one parameter.
- `OwnedRecorder`, rust-skia's own; it has no C++ counterpart.

---

# m158 update (2026-11-13)

Milestone m158: crates `0.158.0`, Skia submodule tag `m158.2`. The PR is rust-skia/rust-skia#1357. The docs of the new and changed m158 items are ported completely from the m158 headers:

- `ParagraphStyle::soft_hyphen_string()` and `set_soft_hyphen_string()`, from the comment on `getSoftHyphenString()` in `modules/skparagraph/include/ParagraphStyle.h`. The getter carries the first two sentences of that comment. The setter carries its last sentence, that the string has no effect when soft hyphen rendering is disabled.
- `ParagraphStyle::height()` and `set_height()`, whose `#[deprecated]` note comes from the `DEPRECATED` comment in `modules/skparagraph/include/ParagraphStyle.h`. The C++ sentence "Kept until clients stop calling it" is left out, because the attribute itself says that.
- `webp_encoder::Options::method`, from `fMethod` in `include/encode/SkWebpEncoder.h`. The sentence that a value above 6 makes encoding fail is rust-skia's own.
- `make_ganesh()` of the `d3d`, `gl`, `mtl`, and `vk` Ganesh modules and `make_graphite()` of the `mtl` and `vk` Graphite modules, from `SkContexts::MakeGanesh()` and `SkContexts::MakeGraphite()` in the backend headers under `include/gpu/ganesh/` and `include/gpu/graphite/`. The sentence that `None` selects Skia's default options is rust-skia's own.

---

# m157 update (2026-11-03)

Milestone m157: crates `0.157.0`, Skia submodule tag `m157.2`. The PR is rust-skia/rust-skia#1351. The docs of the new and changed m157 items are ported completely from the m157 headers:

- `ContextOptions::thread_safe_shared_resources()`, from `fThreadSafeSharedResources` in `include/core/SkContextOptions.h`. The C++ sentence about setting the flag to false is left out, because rust-skia has no setter for it. Nothing in m157 reads the flag, and turning it off would make the `Send + Sync` wrappers of cached objects unsound.
- `graphite::Context::set_mutable_state()`, from `setMutableState()` in `include/gpu/graphite/Context.h`.
- `Subsampling`, whose doc gained the `PlaneConfig::YUYV` exception in `include/core/SkYUVAInfo.h`.
- `Paragraph::get_rects_for_placeholders()`, from `getRectsForPlaceholders()` in `modules/skparagraph/include/Paragraph.h`.

---

# Async read pixels (PR rust-skia/rust-skia#1346, follow-up to #1343, 2026-10-10, milestone m155)

Wrappers added together with their docs; the PR is open and its branch may still be rebased, so commits are not listed yet.

| C++ header | Rust counterpart | Doc status |
|---|---|---|
| `include/core/SkImage.h` `AsyncReadResult` | `core/image.rs` `AsyncReadResult` | ✅ class doc + `count`/`data`/`rowBytes` ported; class doc names the `Image` methods (the `Surface` ones mirror them) |
| `include/core/SkImage.h` `asyncRescaleAndReadPixels`, `…YUV420`, `…YUVA420` | `core/image.rs` `Image::async_rescale_and_read_pixels*` | ✅ ported in full; `ReadPixelsCallback` + `ReadPixelsContext` collapse into the Rust `callback` parameter, so the `context` parameter doc is dropped |
| `include/core/SkSurface.h` `asyncRescaleAndReadPixels`, `…YUV420`, `…YUVA420` | `core/surface.rs` `Surface::async_rescale_and_read_pixels*` | ✅ ported in full, same adaptation |
| `include/core/SkImage.h` `RescaleGamma`, `RescaleMode` | `core/image.rs` re-exports | C++ has no docs → left undocumented |

Rust-specific additions (no C++ counterpart; they document the wrapper's contract):
- every method: *"`callback` is called exactly once: before this function returns, from `DirectContext::check_async_work_completion()`, or when the context is dropped. A panic in `callback` aborts the process."* (exactly-once verified against Skia's `SkSurface.cpp`/`SkImage.cpp` early returns, Ganesh `SurfaceContext::AsyncReadPixelContext`, `GrGpu::~GrGpu` and `AutoCallback`).
- `Image::async_rescale_and_read_pixels()` and `…_yuv420()`: *"`callback` must be [`Send`] because a GPU-backed [`Image`] calls back on the thread of its context."* (`Image` is `Send + Sync`, `Surface` is not, so only the `Image` methods carry the bound).
- `Image::async_rescale_and_read_pixels_yuv420()`: *"Raster and Graphite images do not support this read and call back with `None`."* (`SkImage_Raster` and Graphite `Image_Base` fall back to a `nullptr` callback).
- `Surface::async_rescale_and_read_pixels_yuv420()`: *"Raster and Graphite surfaces do not support this read and call back with `None`."* (`SkSurface_Base` and `Surface_Graphite` call back with `nullptr`).
- `AsyncReadResult` and `AsyncReadResult::data()`: the data/pointer is invalidated when the GPU context is abandoned or dropped (from the method docs in `SkSurface.h`/`SkImage.h`).

Open: `skgpu::graphite::Context` stays plain text, as in the neighbouring `read_pixels` docs, because the CI doc feature set does not enable `graphite` and a link would not resolve.

---

# m154 update (2026-09-20)

Milestone m154: crates `0.154.0`, skia-bindings metadata `skia = "m154.5"`, Skia submodule tag `m154.5`, `core/milestone.rs` `MILESTONE = 154`. Work in progress on branch `m154` (PR rust-skia/rust-skia#1338); individual commits are not listed here because the branch is amended and rebased while the PR is open.

## Header accounting (m153-0.101.2 → m154.5)

Method: `git -C skia-bindings/skia diff m153-0.101.2 m154.5` — 115 changed `.h` files in total. Only the 13 listed below live under `include/` or `modules/` (11 Skia headers, 2 third-party skcms internals). The remaining 102 are `src/`, `bench/`, `tests/` and `tools/` internals (Skia rewrote `SkPicture`'s internals — `SkBigPicture` deleted, `SkCachedData`, `SkPicturePriv` —, reworked `GrRenderTask`/`GrResourceAllocator` in Ganesh and the graphite `DrawList*`/`Renderer`/`Geometry` code, and added `sparse_strips/` and `src/gpu/graphite/geom/`). None of those are reachable through `skia-bindings`/`skia-safe`, so the m153 doc corpus stays valid for every header that did not change.

| Changed header | Rust counterpart | Doc status |
|---|---|---|
| `include/core/SkMilestone.h` (`153`→`154`) | `core/milestone.rs` | ✅ `MILESTONE = 154` (no prose) |
| `include/core/SkPicture.h` | `core/picture.rs` | ✅ empty-picture note and `nested` parameter doc ported |
| `include/gpu/ganesh/GrDirectContext.h` | `gpu/ganesh/direct_context.rs`, `gpu/ganesh/types.rs` | ✅ prose ported; the flush methods return `Result<SemaphoresSubmitted, FlushError>` |
| `include/gpu/graphite/ContextOptions.h` | `gpu/graphite/context_options.rs` | ✅ field prose ported |
| `modules/skshaper/include/SkShaper.h` | `modules/shaper.rs` | ✅ Rust wrapper documented (new `Options` API) |
| `include/gpu/ganesh/SkSurfaceGanesh.h` | `gpu/ganesh/surface_ganesh.rs` | Flush/FlushAndSubmit not wrapped (pre-existing) |
| `include/gpu/graphite/GraphiteTypes.h` | — | not wrapped (`DrawTypeFlags`, `Precompile`) |
| `include/private/chromium/GrVkSecondaryCBDrawContext.h` | — | not wrapped (private/chromium) |
| `include/core/SkSerialProcs.h` | — | not wrapped (TODO in `picture.rs`, `flattenable.rs`) |
| `modules/skottie/include/SkottieProperty.h`, `TextShaper.h` | — | not wrapped (`TextPropertyValue`, `ShapingProps`) |
| `modules/skcms/src/*.h` | — | third-party internals; upstream added `modules/skcms/LICENSE` |

Upstream added **no** public header and removed none (the only `--diff-filter=ADR` hit under `include/`+`modules/` is the skcms `LICENSE`).

## Resolved in the m154 update

- `core/picture.rs`: `approximateOpCount()`'s *"If 0 is returned, we say the SkPicture is "empty" meaning its cullRect is the result of an SkRect::MakeEmpty()."* is ported to `approximate_op_count()`, and `approximate_op_count_nested()` now carries the `nested` parameter doc it was missing entirely.
- `gpu/graphite/context_options.rs`: the `fUseDrawListLayer` prose is ported to both accessors.
- `gpu/ganesh`: `flush_and_submit()` and `flush_submit_and_sync_cpu()` reach `FlushResult` through one `C_GrDirectContext_flushAndSubmit` shim that takes a `GrSyncCpu`, matching upstream's `flushAndSubmit(sync)`; `FlushResult` is `#[must_use]` and crate-internal (only the flush methods consume it, and they report a failure as a `FlushError`).
- `gpu/ganesh`: all ten flush methods return `Result<SemaphoresSubmitted, FlushError>`. `FlushError` is a rust-skia type with no C++ counterpart (rationale under the `FlushResult` bullet in *m154 header docs already correctly ported*).
- The temporary `From<FlushResult> for SemaphoresSubmitted` conversion and `Default for FlushResult` were dropped before the m154 release: nothing in the tree used them, and the conversion silently dropped `submitted`.

## Open follow-ups

- The `GrDirectContext.h` prose for `flushAndSubmit(SkSurface*, GrSyncCpu)` — *"Call to ensure all reads/writes of the surface have been issued to the underlying 3D API. Skia will correctly order its own draws and pixel operations. This must be used to ensure correct ordering when the surface backing store is accessed outside Skia (e.g. direct use of the 3D API or a windowing system). This is equivalent to calling ::flush with a default GrFlushInfo followed by ::submit(syncCpu). Has no effect on a CPU-backed surface."* — is not ported to `flush_and_submit_surface()` (which carries only a shorter paraphrase).
- `SkSurfaces::Flush` / `SkSurfaces::FlushAndSubmit` (`gpu/ganesh/SkSurfaceGanesh.h`, now returning `GrDirectContext::FlushResult`) have no C wrapper and no Rust API at all; their C++ prose (*"Clients should strive to call GrDirectContext::flush directly. However, there exist some places where the GrDirectContext is hard to find, these helpers allow for the flushing of the provided surface. This is a no-op if the surface is nullptr or not GPU backed."*) has no Rust counterpart.
- `GrDirectContext::flush(SkSurface*)` (default-info overload, documented *"Flushes the given surface with the default GrFlushInfo. Has no effect on a CPU-backed surface."*) is not wrapped; Rust exposes only `flush_surface()` via `flushSurfaceWithAccess(NoAccess, default)`.
- Doc-convention note: upstream folded the *"If the return is GrSemaphoresSubmitted::kYes …"* blocks into *"If FlushResult.fSubmitted is …"*. The Rust flush docs follow that convention, adapted to what the methods return: `Ok` carries the `SemaphoresSubmitted` value, `Err` carries a `FlushError` whose `submitted` field carries the same information.

## m154 header docs already correctly ported (verified against the m154 headers)

- `gpu/ganesh/types.rs`: `FlushResult` struct overview *"Result of a Ganesh flush call. A flush can be successful with or without any semaphores being flushed. In some circumstances an unsuccessful flush can still have flushed the semaphores, but the rendering results should be discarded."* ✅ plus both field docs (`success`, `submitted`) ✅. The type is `#[must_use]` and crate-internal (`pub(crate)`, deliberately *not* re-exported through `gpu.rs`), so its ported docs do not appear in the public API; it stays the native mirror, and the flush methods map it to `Result<SemaphoresSubmitted, FlushError>` so that a failed flush cannot be overlooked. `FlushError` is not a Skia type — upstream reports success and semaphore submission as two independent fields, which makes a failure read like an ordinary status check. `Result<SemaphoresSubmitted, ()>` was rejected because it drops `submitted` in exactly the case where the rendering results must be discarded (and it does not pass `clippy::result_unit_err` under CI's `-D warnings`).
- `gpu/graphite/context_options.rs`: contributor docs plus the new `use_draw_list_layer` accessor pair; the `fUseDrawListLayer` field prose is ported to both accessors.
- `modules/shaper.rs`: new `SkShaper::Options` (upstream comment: width = *"Width available for horizontal layout, before wrapping kicks in."*; tracking = *"Extra advance added after each glyph, expressed as a fraction of the font size (i.e. em units, thus it scales with the text). It applies on top of font kerning and participates in line breaking."*) is covered by `shape_with_iterators_and_features_and_options(…, width, tracking, …)`; the doc explains tracking as "glyph tracking (letter spacing) in addition to the width available for horizontal layout" without quoting the em-unit comment. The underlying `SkShaper_Options` struct is bindgen-generated but never re-exported: the wrapper passes `width`/`tracking` as separate scalars, so there are no Rust fields to document.
- `core/picture.rs`: unchanged m153 docs are still correct against m154 for `playback`, `cull_rect`, `from_data`/`from_bytes`, `serialize`, `new_placeholder`, `approximate_bytes_used`, `to_shader` (upstream only reflowed parameters, made `playback`/`cullRect`/`approximateOpCount`/`approximateBytesUsed` non-virtual, and replaced the `SkBigPicture` subclass hooks with an `SkRecord`-based private constructor — none of that changes the documented prose).

## m154: nothing to port (verified)

- `SkPicture` class overview (`\class SkPicture …`) and `SkPicture::AbortCallback` have no Rust counterpart at all (the AbortCallback API is a standing TODO in `picture.rs`), so their C++ prose remains unported by design, not by omission.
- `SkSerialProcs.h` / `SkDeserialProcs`: still unwrapped (`MakeFromData`/`serialize` take no procs); the m154 change only dropped the `SK_LEGACY_DESERIAL_IMAGE_PROC` guard and added a `std::optional<SkAlphaType>` parameter. Nothing to port until the procs API is wrapped.
- `GraphiteTypes.h`: `DrawTypeFlags` is not wrapped (`Precompile` has no binding either), so `kDrawMesh`'s new pipeline-label comments and the `Tris*`→`Pos*` `VerticesRenderStep` renames are out of scope.
- `GrVkSecondaryCBDrawContext.h`: private/chromium, not wrapped — its `flush()` → `GrDirectContext::FlushResult` change needs no Rust work.
- `SkottieProperty::TextPropertyValue::fTextTracking` and `TextShaper::ShapingProps::fTextTracking`: none of `TextPropertyValue`/`ShapingProps`/`SkottieProperty` is wrapped by `skia-safe`, so the new field comments have no Rust surface.

---

# m153 doc corpus (2026-09-08)

## Verification method
- Independent subagent audit comparing EVERY public item doc in each Rust file vs its C++ header.
- Header read directly during review (per user requirement: "actually read the C++ header").
- `cargo fmt -p skia-safe` after edits; `cargo doc` run ONCE at end of batch (user rule).

## Status: ALL items in the 34-core-file audit FIXED (2026-09-08)

Committed on branch `docs` (in order):
- `c3865966` skia-safe: complete M44 documentation
- `0c610c9f` skia-safe: document remaining Pixmap methods
- `d21a7e25` skia-safe: document StrokeRec methods
- `80afd23f` skia-safe: complete ImageInfo and ColorInfo documentation
- `6401ed60` skia-safe: document TextBlob::from_str
- `8502a0fb` skia-safe: document Color4f, PMColor, and HSV methods
- `bff0c211` skia-safe: document RRect accessors and transforms
- `571b0532` skia-safe: document Region iterators
- `a64e56f0` skia-safe: document Matrix methods (largest, 824 lines)

## Units ported + completeness-verified (chronological)

### Core — 34-file audit (all confirmed complete or C++ had no docs)
- **region.rs** (SkRegion.h): impl Region + Iterator/Cliperator/Spanerator (type + all methods: new/new_empty/rewind/reset/is_done/next/rect/rgn).
- **text_blob.rs** (SkTextBlob.h): from_str + builder alloc_* (RunBuffer pos/utf8text/clusters "should be ignored" sentences dropped as Rust returns only relevant slices — legit adaptation).
- **pixmap.rs** (SkPixmap.h): scale_pixels, erase, erase_4f, read_pixels_to_pixmap + all accessors/converters.
- **image_generator.rs** (SkImageGenerator.h): all methods (unique_id/is_texture_generator have no C++ doc → OK).
- **drawable.rs** (SkDrawable.h): all methods + GpuDrawHandler class doc.
- **vertices.rs** (SkVertices.h): all (new_copy omits "texs/colors may be nullptr" — Rust API can't pass None, adaptation).
- **image_info.rs** (SkImageInfo.h): ColorInfo + ImageInfo type overviews, all factories/accessors, reset, is_opaque, is_gamma_close_to_srgb.
- **color_space.rs** (SkColorSpace.h): new_srgb/linear/new_icc/new_cicp/new_rgb/to_xyzd50_hash/with_*_gamma/with_color_spin/is_srgb/serialize (deserialize/transfer_fn/etc. have no C++ doc → OK) named_gamut: only plain `//` comments in C++ (kSRGB, kAdobeRGB) → kept as `//` comments, DISPLAY_P3/REC2020/XYZ undocumented.
- **graphics.rs** (SkGraphics.h): all functions.
- **m44.rs** (SkM44.h): new, rect_to_rect, to_m33 (asM33 diagram) + previously ported methods.
- **matrix.rs** (SkMatrix.h): ~60 methods — factories (scale/translate/rotate_deg/skew/new_all), getters/setters (rc/scale_x/y/skew_x/y/translate_x/y/persp_x/y + set_*), set_all/get_9/set_9/reset/set_identity/set_translate/set_scale/set_rotate/set_sin_cos/set_rsxform/set_skew/set_concat, all pre_*/post_* matrix-multiply diagrams, rect_2_rect/rect_to_rect_or_identity/poly_to_poly/invert/affine family/normalize_perspective, all map_* methods, min_scale/max_scale/min_max_scales/decompose_scale/i/invalid_matrix/concat/dirty_matrix_type_cache/set_scale_translate/is_finite/dump.
- **path_effect.rs** (SkPathEffect.h): all documented.
- **data_table.rs** (SkDataTable.h): documented (at_t/iter are rust helpers, excluded).
- **path_measure.rs** (SkPathMeasure.h): all documented (current_measure rust-specific; deprecated skipped).
- **picture_recorder.rs** (SkPictureRecorder.h): all documented (new() has no C++ ctor doc → OK).
- **pixel_ref.rs** (SkPixelRef.h): module doc + all documented methods (accessors have no C++ docs → OK).
- **point3.rs** (SkPoint3.h): all methods.
- **cubic_map.rs** (SkCubicMap.h): class doc only in C++ (methods have no C++ docs → OK).
- **rsxform.rs** (SkRSXform.h): from_radians + others (no C++ docs → OK).
- **size.rs** (SkSize.h): is_zero/is_empty/set_empty (others no C++ docs → OK).
- **color.rs** (SkColor.h): Color + Color4f (is_opaque/fits_in_bytes/to_color/to_opaque/pin_alpha/as_array/as_array_mut) + pre_multiply_argb/pre_multiply_color + RGB::to_hsv + HSV::to_color + constants.
- **font_metrics.rs** (SkFontMetrics.h): Flags/fields/methods all documented.
- **font_parameters.rs** (SkFontParameters.h): Axis fields + is_hidden/set_hidden (new has no C++ doc → OK).
- **font_types.rs** (SkFontTypes.h): TextEncoding variants (all 4 match C++ //!< verbatim).
- **blend_mode.rs** (SkBlendMode.h): module doc matches overview verbatim.
- **stroke_rec.rs** (SkStrokeRec.h): apply_to_paint, inflation_radius(+from_paint_and_style), has_equal_effect; set_stroke_style/need_to_apply/apply_to_path documented; getters/setters/new/from_paint no C++ docs → OK; inflation_radius_from_params no C++ prose → OK.
- **surface_props.rs** (SkSurfaceProps.h): new/new_with_text_properties (accessors no C++ docs → OK; misleading new() default-ctor doc removed).
- **annotation.rs** (SkAnnotation.h): rect_with_url/named_destination/link_to_destination + Canvas annotate_*.
- **swizzle.rs** (SkSwizzle.h): swap_rb/swap_rb_inplace.
- **coverage_mode.rs / alpha_type.rs / tile_mode.rs**: module docs match C++ enum/class overviews.
- **rrect.rs** (SkRRect.h): rect/radii/bounds/inset/outset/offset/with_* + contains_point/contains/is_valid/write_to_memory/read_from_memory/transform/dump; get_type/is_empty/is_rect/etc. no C++ docs → OK.
- **point.rs** (SkPoint.h + SkIPoint): all IPoint + Point public methods fully documented (Ops trait impls not counted).

### Earlier verified units (from doc-porting-plan.md)
- **paint.rs + font.rs** (SkPaint.h/SkFont.h): commit 313b826a (+434 lines), 1c795118 skill alignment. rustdoc clean for both (13 links via crate:: paths). SKIPPED (not in milestone header): SkPaint setFill/getFillStyle/getStrokeStyle, SkFont countStreamFonts.
- **gpu/ganesh** (commit a7a8fb9a, +460/−2, 7 files): GrDirectContext.h (~25 methods), GrRecordingContext.h (7), GrTypes.h (BackendApi/GrSurfaceOrigin/GrFlushInfo/GrSubmitInfo/SemaphoresSubmitted), GrYUVABackendTextures accessors, ContextOptions struct, BackendSurface (sparse C++ // one-liners), `//!` on ganesh.rs. SKIPPED: driver_bug_workarounds.rs (C++ zero docs), gl/vk/d3d/mtl subdirs, TODO-commented gr_context wrappers.
- **effects/** (commit 52a639c8, +257, 13 files): runtime_effect.rs (39 items), image_filters.rs (10 leftovers), 5 path-effect files (corner/dash/discrete/trim/_1d), color-filter batch (high_contrast/overdraw/luma), perlin noise, blenders::Blender::arithmetic. SKIPPED (C++ zero docs): _2d_path_effect.rs, color_matrix.rs; skipped deprecated: color_matrix_filter/shader_mask_filter/table_color_filter/table_mask_filter/gradient_shader; gradient.rs leftovers (3 accessors, no C++ docs).
- **Doc-convention normalization** (commit b2af801d, +188/−309, 16 files): 122 fiddle links removed, 167 colon-bullets fixed, nullptr→None. DEFERRED (judgment call): Class 3b SkRefCnt wording (18 lines paint/font).

## Backlog progress (survey 2026-09-08 → continuing, milestone m153)
Working the survey top-to-bottom (priority list removed per user request). Committed on `docs`:
- `110103b1` skia-safe: document SkCodec (`codec/_codec.rs` — full SkCodec.h: Result/SelectionPolicy/ZeroInitialized/ScanlineOrder/IsAnimated enum docs, Options + FrameInfo field docs, all methods incl. from_stream/from_data/get_pixels*/start_*_decode/scanlines/frames/is_animated; codecs::Decoder + deferred_image).
- `698fc77c` skia-safe: document codec animation, decoders, and encoded formats (`codec_animation.rs` Blend/DisposalMethod variant docs; `decoders.rs` all 8 decoder modules; `encoded_origin.rs` to_matrix_inverse; `encoded_image_format.rs` enum overview — C++ has NO per-variant comments, so no Variants list).
- `0ddc3258` skia-safe: document FontMgr match and fallback APIs (`core/font_mgr.rs` — module doc, Request.bcp_47 field, CMapEntry.variation, match_family/match_family_style/match_family_style_character/match_request/fallback/new_from_data/new_from_bytes/empty).
- `a2119ba5` skia-safe: document image encoders (`encode_.rs` module + Pixmap/Bitmap/Image::encode + Comment; `png_encoder.rs` Options fields + encode/encode_pixmap/encode_image; `jpeg_encoder.rs` AlphaOption/Downsample + Options fields + encode*/encode_image; `webp_encoder.rs` Compression + Options fields; `png_rust_encoder.rs` CompressionLevel + Options.comments).
- `f21a3f3a` skia-safe: document path operations (`pathops.rs` — module doc, PathOp variant docs, op/simplify/tight_bounds/as_winding, OpBuilder class + add/resolve).
- `f353638d` skia-safe: document gpu type enums (`gpu/types.rs` — BackendApi/Budgeted/Mipmapped/Protected/Origin; all have C++ doc comments). GpuStats/GpuStatsFlags have NO C++ docs → left undocumented.
- `8e4edaf2` → REVERTED as `b905bb54`: had invented rustdoc for `paragraph.rs` accessors/state getters that have NO C++ doc comments in `Paragraph.h`. Correction: **never invent docs when C++ has none** — port only existing C++ docs (rule reinforced by user).
- `8e8a8da0` skia-safe: normalize png_rust_encoder import order (pre-existing pending cleanup).
- `037a64f3` skia-safe: document shadow utils (`utils/shadow_utils.rs` / `SkShadowUtils.h` — module `//!`, ShadowFlags variant docs, draw_shadow/local_bounds/compute_tonal_colors; `None`/`Some` for out-param bounds).
- `60222c0f` skia-safe: document tiled image utils (`core/tiled_image_utils.rs` / `SkTiledImageUtils.h` — namespace `//!` + get_image_key_values; draw_image_rect/draw_image/NUM_IMAGE_KEY_VALUES have no C++ doc → left undoc).
- `84bc1dc3` skia-safe: document shaper run handler and drop invented current_font doc (`modules/shaper.rs` / `SkShaper.h` — ported `SkTextBlobBuilderRunHandler` class doc; removed invented `current_font` doc since C++ `currentFont()` has none; all other documented items already ported).

> **CORRECTION (2026-09-08):** The graphite comments I removed in `391d20f7`, `58e6e82a`, and `536a020f` were **added by a contributor**, not invented. They are legitimate and were reverted (`def6f267`, `39722653`, `4a945dcd`) to restore the contributor's comments intact. `gpu/graphite/context_options.rs`, `context.rs`, and `recorder.rs` are back to their contributor-documented state — do NOT remove those comments.
- `1f1e64d2` skia-safe: document SVG DOM root and set_container_size (`modules/svg/dom.rs` / `SkSVGDOM.h` — ported `getRoot` "Returns the root (outermost) SVG element." and `setContainerSize` full prose; read/from_str/from_bytes/render C++-undoc → left undoc; fe.rs SkSVGFe.h doc'd methods are virtual/unwrapped → nothing to port).
- `03a8aa1e` skia-safe: document Vk DrawableInfo (`gpu/ganesh/vk/vk_types.rs` / `GrVkTypes.h` — ported GrVkDrawableInfo struct overview).
- `ec3169ca` skia-safe: document GL Standard, Format, and TextureInfo (`gpu/ganesh/gl/types.rs` / `GrGLTypes.h` — GrGLStandard + GrGLFormat enum overviews + GrGLTextureInfo struct doc).
- `e740935b` skia-safe: document MutableTextureState (`gpu/mutable_texture_state.rs` / `MutableTextureState.h` — class overview; methods C++-undoc → left undoc).
- `09f64c1f` skia-safe: fix intra-doc links in ported gpu/utils docs and complete set_font_arguments (added missed links in vk_types DrawableInfo, tiled_image_utils module/key-values docs, gl Format doc; completed `TextStyle::set_font_arguments` missing sentence).
- `356b4749` skia-safe: port remaining gpu and utils documentation (graphite `TextureInfo` module overview; ganesh GL `Interface` class docs + `new_native()`; GL `Extensions` class + `has`/`remove`/`add`; GL `BackendState` enum overview + TEXTURE_BINDING/VIEW flag docs from `GrTypes.h`; Vulkan `ImageInfo` wrapping constraints from `GrVkTypes.h`; `VulkanAlloc` struct doc; null canvas fn docs; `OrderedFontMgr` module overview).
- `cb542106` skia-safe: port backend direct-context and typeface documentation (gl/vk/mtl/d3d `make_ganesh` one-liners from `SkContexts`; gl `make_gl` + vk `make_vulkan` docs from `GrDirectContexts`; `Typeface::unique_id`).
- `84d6d6a1` skia-safe: close remaining backlog — d3d `TextureResourceInfo` note + `FenceInfo.value` field comment (`GrD3DTypes.h`); graphite `Context::delete_backend_texture` + `is_device_lost` full C++ docs (`Context.h`); mtl `TextureInfo` struct doc (`GrMtlTypes.h`); gl `new_load_with`/`new_load_with_cstr` docs (`GrGLAssembleInterface.h`); svg `use.rs` module doc (`SkSVGUse.h` class overview).

## Final verification sweep (2026-09-08, closes the survey)
Confirmed NOTHING to port (C++ has no docs on wrapped items, or API not wrapped):
- `core/recorder.rs` / `core/cpu_recorder.rs`: SkRecorder.h documents only a PRIVATE `makeCaptureCanvas`; SkCPURecorder.h documents `TODO()` and `makeBitmapSurface` — neither wrapped in Rust.
- `modules/resources.rs`: all wrapped C++-documented items already ported (ImageAsset, ImageDecodeStrategy, ResourceProvider + load/loadImageAsset/loadTypeface); `font_mgr()` is rust-specific (no C++ counterpart); FileResourceProvider/CachingResourceProvider/DataURIResourceProviderProxy/ExternalTrackAsset not wrapped.
- `modules/svg/dom.rs`: complete — Builder setters/containerSize/findNodeById/renderNode are NOT wrapped in Rust at all; read/from_str/from_bytes/render are C++-undocumented.
- `gpu/graphite/image.rs`, `surface.rs`: fully documented (0 undocumented pub items).
- `gpu/graphite/backend_texture.rs`, `recording.rs`: C++ headers have 0 doc blocks.
- `gpu/graphite/graphite_types.rs`: contributor-authored docs — do not touch.
- `gpu/ganesh/surface_ganesh.rs` (all 6 fns), `image_ganesh.rs`, `yuva_backend_textures.rs` (incl. `YUVABackendTextures` class doc), `types.rs` (FlushInfo/SubmitInfo documented): complete.
- `gpu/ganesh/gl/interface.rs`+`extensions.rs`+`types.rs`, `vk/vk_types.rs`, `d3d/*`: closed by 356b4749; remaining d3d/mtl/vk backend headers (GrD3DBackendContext.h, GrMtlBackendContext.h, GrVkBackendSurface.h, GrGLBackendSurface.h, Gr*BackendSemaphore.h) have 0 doc blocks.
- `core/contour_measure.rs`: complete (MatrixFlags docs are contributor-added; C++ enum has no docs; pos_tan/get_matrix/get_segment/length/is_closed all ported; ContourMeasure/ContourMeasureIter have no C++ class overviews).
- `core/font_arguments.rs`: complete (FontArguments class doc + Palette doc + all setters ported).
- `core.rs` facade: only 2 undocumented trait methods (contains/quick_reject) — rust-specific, no C++ counterpart.
- `core/typeface.rs`: closed by cb542106 (unique_id was the only genuine miss; equal/serialize/table_tags flags were false positives).
- `core/font_mgr.rs`: complete (count_families/family_name/family_names/new_style_set/legacy_make_typeface have NO C++ docs; empty/match_* ported in 0ddc3258).
- `839633a6` skia-safe: fix unresolved doc links from gpu/utils porting (final `cargo doc` sweep closed the last porting-introduced warnings: `Interface::new_native` make_gl links → `crate::gpu::direct_contexts::make_gl()`; GL `BackendState` doc comment moved inside `bitflags!` (was `unused doc comment`); `_codec.rs` subset doc `EncodedImageFormat::Webp` → `WEBP`; `coverage_mode.rs` module doc `crate::RegionOp` → `crate::region::RegionOp`).
- `e0a0021b` skia-safe: fix unresolved from_backend_texture doc links — the last 2 PRE-EXISTING doc warnings in `core/surface.rs` are now resolved. The C++ `SkSurface.h` `replaceBackendTexture` doc refers to `MakeFromBackendTexture`; the Rust ganesh equivalent is `surface_ganesh::wrap_backend_texture()`, so `[`Self::from_backend_texture`]` → `[`crate::gpu::ganesh::surface_ganesh::wrap_backend_texture()`]` (both occurrences). `cargo doc --no-deps --features gl,vulkan,metal,textlayout,svg,skottie,ureq,webp` now completes with **ZERO warnings**.

## Rule reinforced (2026-09-08)
Do NOT add rustdoc for items that have no C++ doc comment. Only port docs that exist in the C++ header. Items without C++ docs are left undocumented (matches the established "C++ NO DOCS → low value, leave undocumented" rule). `modules/paragraph/paragraph.rs` was already complete (all C++-documented methods ported); it needs no further work.

## PR finalized (2026-09-08)
- Branch `docs` (98 commits ahead of `master`, 0 behind — no rebase needed) opened as **PR #1328** → https://github.com/rust-skia/rust-skia/pull/1328 (`master` ← `pragmatrix:docs`).
- Review (quick depth): no Critical/High/Medium findings. [Low] pre-existing `Self::from_backend_texture` doc links in `core/surface.rs` — user chose "fix issues first"; fixed in `e0a0021b` (→ `crate::gpu::ganesh::surface_ganesh::wrap_backend_texture()`), making `cargo doc` fully warning-free.
- Gates: `cargo fmt -- --check` clean; `just test-macos` (lib + integration + examples) all pass; `cargo clippy -p skia-safe --features "all-macos,ureq" --all-targets -- -D warnings` clean; `cargo doc --no-deps --features gl,vulkan,metal,textlayout,svg,skottie,ureq,webp` zero warnings.
- Note: `just test-macos` requires network (Skia `git-sync-deps` fetches GN); the sandbox's SSL interception blocks it — run unsandboxed.
- Only behavioral changes in the branch: `BackendAPI` → `BackendApi` in Ganesh `backend()` methods (deprecated alias retained) + `variant_name!(LineBreakMode::Strict)`.

## Known remaining doc warnings (PRE-EXISTING, not from porting)
- NONE. All doc warnings resolved as of `e0a0021b` (2026-09-08): `core/surface.rs:344,359` (`Self::from_backend_texture` → `crate::gpu::ganesh::surface_ganesh::wrap_backend_texture()`) fixed; `modules/svg/dom.rs:48` was a stale tracker note (no current warning); UReqResourceProvider no longer warns. `cargo doc --no-deps --features gl,vulkan,metal,textlayout,svg,skottie,ureq,webp` is fully clean.

## Gotchas / rules (from porting)
- Intra-doc links: prefer fully-qualified [`crate::X`] when type not in immediate scope; from inside a module use [`self::item`]; NEVER downgrade a link to plain backticked text (user rule, commit 506b6a68) — find the resolving path.
- BackendApi trap: ganesh::BackendApi (GrBackendApi) ≠ gpu::BackendApi (skgpu/Graphite). Link [`crate::gpu::ganesh::BackendApi`] explicitly.
- Don't run cargo doc after each edit — run once at end of batch.

---

# MISSING / UNCHECKED YET (survey 2026-09-08, milestone m153)

> **Stale relative to m154:** the surveys and tables in this section were taken against the **m153** headers and were not re-verified for m154. Re-verification found no *new* gaps in these areas (the m154 header diff touched none of them), but the per-file counts below are the m153 numbers with the m153 commit history.

File-by-file audit of the remaining `skia-safe` crate. "Rust doc" = doc-comment coverage (none/partial/mostly/complete). "C++ richness" = whether the matching C++ header carries substantive doc comments (rich/sparse/no docs). Items where C++ has NO docs are LOW porting value and are candidates to leave undocumented per the established rule. This section is the unchecked backlog, NOT yet verified against headers.

## codec/ — ✅ DONE (committed above)
| File | C++ header | Rust doc | C++ richness |
|---|---|---|---|
| `codec/_codec.rs` | `SkCodec.h` | **complete** ✅ | **rich** ⭐ |
| `codec/decoders.rs` | `SkPngDecoder.h`, `SkJpegDecoder.h`, `SkWebpDecoder.h`, `SkGifDecoder.h`, `SkBmpDecoder.h`, `SkWbmpDecoder.h`, `SkIcoDecoder.h`, `SkAvifDecoder.h`, `SkRawDecoder.h`, `SkJpegxlDecoder.h` | **complete** ✅ | rich |
| `codec/codec_animation.rs` | `SkCodecAnimation.h` | complete ✅ | rich |
| `codec/encoded_origin.rs` | `SkEncodedOrigin.h` | complete ✅ | rich |
| `codec/encoded_image_format.rs` | `SkEncodedImageFormat.h` | complete ✅ (C++ no per-variant comments) | some |
| `codec/pixmap_utils.rs` | `SkPixmapUtils.h` | complete | rich |

Note: `SkAndroidCodec.h` (rich) not wrapped at all (TODO in codec.rs).

## encode_/ — ✅ DONE (committed above; all C++ rich)
| File | C++ header | Rust doc | C++ richness |
|---|---|---|---|
| `encode_.rs` | `SkEncoder.h` | complete ✅ | rich |
| `encode_/png_encoder.rs` | `SkPngEncoder.h` | complete ✅ | rich |
| `encode_/jpeg_encoder.rs` | `SkJpegEncoder.h` | complete ✅ | rich |
| `encode_/webp_encoder.rs` | `SkWebpEncoder.h` | complete ✅ | rich |
| `encode_/png_rust_encoder.rs` | `SkPngRustEncoder.h` | complete ✅ | rich |

## core/font_mgr.rs — ✅ DONE (committed `0ddc3258`; SkFontMgr.h rich)
| File | C++ header | Rust doc | C++ richness |
|---|---|---|---|
| `core/font_mgr.rs` | `SkFontMgr.h` | **complete** ✅ | **rich** ⭐ |

## pathops/ — ✅ DONE (committed `f21a3f3a`; SkPathOps.h rich)
| File | C++ header | Rust doc | C++ richness |
|---|---|---|---|
| `pathops.rs` | `SkPathOps.h` | **complete** ✅ | **rich** |

## utils/ — mostly LOW (C++ undocumented), one high-value item
| File | C++ header | Rust doc | C++ richness |
|---|---|---|---|
| `utils/shadow_utils.rs` | `SkShadowUtils.h` | **none — 5 undoc** | **rich** ⭐ |
| `utils/null_canvas.rs` | `SkNullCanvas.h` | none — 2 undoc | some |
| `utils/ordered_font_mgr.rs` | `SkOrderedFontMgr.h` | none — 3 undoc | some |
| `utils/custom_typeface.rs` | `SkCustomTypeface.h` | none — 9 undoc | **NO DOCS** (low) |
| `utils/parse_path.rs` | `SkParsePath.h` | none — 6 undoc | **NO DOCS** (low) |
| `utils/text_utils.rs` | `SkTextUtils.h` | none — 6 undoc | **NO DOCS** (low) |

## interop/ — LOW (private module, internal glue, skip)
| File | C++ counterpart | Rust doc | C++ richness |
|---|---|---|---|
| `interop.rs` | internal bindings glue | none | — |
| `interop/cpp.rs` | bindings.h glue | sparse — 4 undoc | internal |
| `interop/stream.rs` | `SkStream.h` + glue | sparse — 19 undoc | SkStream.h rich, glue internal |
| `interop/string.rs` | SkString glue | none — 6 undoc | internal |
| `interop/strings.rs` | SkStrings glue | sparse — 4 undoc | internal |

## gpu/ — graphite good shape; ganesh subdirs mostly low; a few rich items
| File | C++ header | Rust doc | C++ richness |
|---|---|---|---|
| `gpu/types.rs` | `GpuTypes.h` | **none — 5 undoc** | **rich** ⭐ |
| `gpu/mutable_texture_state.rs` | `MutableTextureState.h` | none — 6 undoc | some |
| `gpu/vk.rs` + `gpu/vk/vulkan_*.rs` | `VulkanTypes.h`, `VulkanBackendContext.h`, `VulkanMutableTextureState.h`, etc. | none/sparse — ~34 undoc | mostly NO DOCS (low) |
| `gpu/graphite/context_options.rs` | `ContextOptions.h` | **sparse — 1 undoc** | **rich** ⭐ |
| `gpu/graphite/context.rs` | `Context.h` | **complete** ✅ (delete_backend_texture + is_device_lost full C++ docs) | rich |
| `gpu/graphite/recorder.rs` | `Recorder.h` | mostly (1 undoc) | rich |
| `gpu/graphite/texture_info.rs` | `TextureInfo.h` | partial (1 undoc) | sparse |
| `gpu/graphite/backend_texture.rs` | `BackendTexture.h` | partial (1 undoc) | NO DOCS |
| `gpu/graphite/recording.rs` | `Recording.h` | none — 1 undoc | NO DOCS |
| graphite surface/image/graphite_types/mtl/vk | various | mostly/complete | mostly rich or NO DOCS |
| `gpu/ganesh/gl/types.rs`, `gl/interface.rs`, `gl/extensions.rs` | `GrGLTypes.h`, `GrGLInterface.h`, `GrGLExtensions.h` | **complete** ✅ (incl. new_load_with/new_load_with_cstr from `GrGLAssembleInterface.h`) | some/rich |
| `gpu/ganesh/vk/vk_types.rs` | `GrVkTypes.h` | sparse — 5 undoc | rich |
| `gpu/ganesh/d3d/types.rs` | `GrD3DTypes.h` | **complete** ✅ (TextureResourceInfo note + FenceInfo.value) | rich ⭐ |
| `gpu/ganesh/mtl/types.rs` | `GrMtlTypes.h` | **complete** ✅ (TextureInfo struct doc) | some |
| ganesh gl/vk/mtl/d3d other files | GrGL*/GrVk*/GrMtl*/GrD3D* headers | none/sparse | mostly NO DOCS (low) |

## modules/shaper/ — MODERATE
| File | C++ header | Rust doc | C++ richness |
|---|---|---|---|
| `modules/shaper.rs` | `SkShaper.h` | **sparse — ~45 undoc** | sparse-but-meaningful |
| `modules/shaper/core_text.rs` | `SkShaper_coretext.h` | none — 1 undoc | NO DOCS |
| `modules/shaper/harfbuzz.rs` | `SkShaper_harfbuzz.h` | none — 4 undoc | NO DOCS |
| `modules/shaper/unicode.rs` | `SkShaper_skunicode.h` | none — 1 undoc | NO DOCS |

## modules/paragraph/ — ✅ DONE already (C++ rich; all documented methods ported; do NOT invent docs for undocumented accessors)
| File | C++ header | Rust doc | C++ richness |
|---|---|---|---|
| `modules/paragraph/paragraph.rs` | `Paragraph.h` | complete (all C++-documented methods) | **rich** ⭐ |
| `modules/paragraph/text_style.rs` | `TextStyle.h` | sparse — ~92 undoc | sparse |
| `modules/paragraph/paragraph_style.rs` | `ParagraphStyle.h` | none — 53 undoc | NO DOCS |
| `modules/paragraph/font_collection.rs` | `FontCollection.h` | none — 21 undoc | NO DOCS |
| paragraph_builder/cache/dart_types/font_arguments/typeface_font_provider/text_shadow/metrics | `ParagraphBuilder.h` etc. | none | NO DOCS (all) |

## modules/svg/ — LOW value (C++ almost all NO DOCS)
| File | C++ header | Rust doc | C++ richness |
|---|---|---|---|
| `modules/svg/dom.rs` | `SkSVGDOM.h` | partial — 26 doc | **rich** (has pre-existing warning line 48) |
| `modules/svg/fe.rs` | `SkSVGFe.h` | none | some |
| `modules/svg/use.rs` | `SkSVGUse.h` | **complete** ✅ (module doc from class overview) | some |
| all other svg/* (node, shape, types, gradient, container, etc.) | `SkSVG*` headers | none — ~180 total undoc | **almost all NO DOCS** (low) |

## modules/ — 
| File | C++ header | Rust doc | C++ richness |
|---|---|---|---|
| `modules/resources.rs` | `SkResources.h` | **partial — 9 undoc** | **rich** ⭐ |
| `modules/skottie.rs` | `Skottie.h`, `ExternalLayer.h`, `SkottieProperty.h`, `SlotManager.h` | **complete** ✅ | rich |
| `modules.rs` / `skottie.rs` / `svg.rs` | re-export facades | none | — |

## Core — verify done vs gap (corrected from earlier belief)
| File | C++ header | Status |
|---|---|---|
| `core/strike_ref.rs` | `SkStrikeRef.h` (rich) | **complete** ✅ |
| `core/typeface.rs` | `SkTypeface.h` (rich 206) | **mostly** ✅ (only ~6–10 aliases/unique_id undoc) |
| `core/font_mgr.rs` | `SkFontMgr.h` (rich 64) | **GAP — ~27 undoc** ⭐ (only new_from_data/new_from_bytes documented) |
| `core/tiled_image_utils.rs` | `SkTiledImageUtils.h` (rich 21) | **GAP — 4 undoc** |
| `core/recorder.rs` | `SkRecorder.h` (some 7) | **GAP — 4 undoc** |
| `core/cpu_recorder.rs` | `SkCPURecorder.h` (rich 20) | **GAP — 1 undoc** |
| `core/mesh.rs`, `gpu/ganesh/mesh_ganesh.rs` | `SkMesh.h` (rich 138), `SkMeshGanesh.h` | **complete** ✅ |
| `core/promise_image_texture.rs` | `GrPromiseImageTexture.h` (private) | **EMPTY file** (nothing to port) |
| `core/font_scanner.rs` | `SkFontScanner.h` (NO DOCS) | **stub** (nothing to port) |
