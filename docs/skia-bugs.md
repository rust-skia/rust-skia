# Skia bugs to report

This document lists the bugs in Skia that rust-skia works around or patches in its fork. It is meant for
the maintainers who report them to the [Skia issue tracker](https://issues.skia.org), and who remove a
workaround once Skia has a fix.

None of them has been reported from this list yet, and nobody has searched the tracker for existing
reports. "On main" refers to Skia's commit `6ccae59c9d` of December 28, 2026. "Reproduced" means that the
bug was triggered on macOS with the published skia-safe 0.159.0, unless the entry says otherwise. That
release contains the older fork patches of the entries 7 to 9, but no workaround for the others.

| # | Bug | Effect | On main | What we do |
| --- | --- | --- | --- | --- |
| [1](#1-an-svg-pattern-that-refers-to-itself-never-finishes) | An SVG pattern that refers to itself | Endless loop | Yes | Nothing yet |
| [2](#2-extendedvisit-passes-wrong-clusters-and-counts) | `Paragraph::extendedVisit()` passes wrong clusters and counts | Read past the end | Yes | Fork patch |
| [3](#3-shapers-crash-without-a-fallback-font-manager) | Shapers without a fallback font manager | Crash | Yes | Fork patches |
| [4](#4-sklrucache-returns-a-deleted-entry) | `SkLRUCache` with a limit of 0 | Use after free | Yes | Check in the bindings |
| [5](#5-paragraphgetpath-reads-positions-that-dont-exist) | `Paragraph::GetPath()` with some text blobs | Wrong path, read past the end | Yes | Check in the bindings |
| [6](#6-a-recorded-surface-draw-changes-later) | `SkSurface::draw()` into a picture | The picture changes later | Yes | Different call in Rust |
| [7](#7-makedeferredcanvas-crashes-for-an-invalid-target) | `Recorder::makeDeferredCanvas()` with an invalid target | Crash | Yes | Fork patch |
| [8](#8-numbers-in-svg-files-depend-on-the-locale) | Numbers in SVG files depend on the locale | Wrong drawing | Yes | Fork patch |
| [9](#9-colrv1-glyphs-corrupt-the-stack-with-another-freetype) | COLRv1 glyphs with a different FreeType at run time | Stack corruption | Yes | Fork patch |
| [10](#10-deeply-nested-svg-files-overflow-the-stack) | Deeply nested SVG files | Stack overflow | Not checked | Nothing |

[Missing checks](#missing-checks) lists rules that Skia documents or assumes but doesn't check in release
builds. [Fixed in Skia](#fixed-in-skia) lists workarounds that can go with a later milestone.

## 1. An SVG pattern that refers to itself never finishes

`SkSVGPattern::resolveHref()` follows the `href` from pattern to pattern until there is none. If a pattern
that is reached this way refers to itself, the loop never ends. The code has the comment "TODO: reference
loop mitigation." This matters most to programs that open SVG files from others.

- **File:** `modules/svg/src/SkSVGPattern.cpp`
- **Reproduced:** yes. Rendering this file did not finish within 10 seconds:

  ```xml
  <svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="10" height="10">
    <pattern id="a" width="2" height="2" xlink:href="#b"/>
    <pattern id="b" xlink:href="#b"/>
    <rect width="9" height="9" fill="url(#a)"/>
  </svg>
  ```

- **Possible fix:** remember the visited patterns, or limit the number of steps.
- **What we do:** nothing yet. The same file with `linearGradient` instead of `pattern` renders.

## 2. `extendedVisit()` passes wrong clusters and counts

`ParagraphImpl::extendedVisit()` has three bugs. `ParagraphImpl::visit()` handles the first two cases
correctly, so its code can serve as the fix.

1. `ExtendedVisitorInfo::utf8Starts` is documented to have `count + 1` values. For every run but the first
   of a paragraph, the function copies only `count` values, and the visitor reads past the end of the copy.
2. On a line that starts in the middle of a run, `utf8Starts` points to the clusters of the start of the
   run, because `context.pos` is not added. The visitor gets wrong values, but doesn't read past the end.
3. `count` is an `int`, but the value is cut to 16 bits with `SkToS16()`. A run with 40,000 glyphs gets a
   negative count.

- **File:** `modules/skparagraph/src/ParagraphImpl.cpp`
- **Reproduced:** all three.
  - The runs "b" and "aaa" in different sizes give `[0, 1]` and `[1, 2, 3, 1]`. The last value should be 4.
  - "aaa bbb", wrapped after "aaa", gives `[0, 1, 2, 3]` for both lines. The second line should give
    `[4, 5, 6, 7]`.
  - 40,000 times "a" on one line ends the process, because Rust builds a slice from the negative count.
- **Possible fix:** our patch.
- **What we do:** a fork patch, because the bindings see neither the run nor the real count. The tests are
  `an_extended_visit_gets_the_starts_of_every_run` and `an_extended_visit_gets_all_glyphs_of_a_long_run`.

## 3. Shapers crash without a fallback font manager

`FontMgrRunIterator::consume()` calls `fFallbackMgr->matchFamilyStyleCharacter()` for a character that the
font has no glyph for. Only an `SkASSERT` checks that there is a fallback font manager, so release builds
call a method on a null pointer. Skia does this itself: `SkShaper_CoreText::shape()` and
`SkShaperPrimitive::shape()` pass `nullptr` as the fallback.

- **Files:** `modules/skshaper/src/SkShaper.cpp`, `SkShaper_coretext.cpp`, `SkShaper_primitive.cpp`
- **Reproduced:** yes, for the CoreText shaper and for `SkShaper::MakeFontMgrRunIterator()`. Both crash:

  ```rust
  let shaper = Shaper::new_core_text(shapers::ct::LineBreakMode::Default);
  shaper.shape_text_blob("\u{10FFFD}", &font, true, 100.0, (0, 0));
  ```

- **Possible fix:** use `SkFontMgr::RefEmpty()` if there is no fallback, as the HarfBuzz shaper, SVG, and
  Skottie already do.
- **What we do:** two fork patches. One uses `SkFontMgr::RefEmpty()` in `FontMgrRunIterator`. An older one
  uses `TrivialFontRunIterator` in the primitive shaper. The first covers both cases, so the older one may
  no longer be needed. The tests are `the_core_text_shaper_needs_no_fallback` and
  `a_font_run_iterator_needs_no_fallback`.

## 4. `SkLRUCache` returns a deleted entry

`SkLRUCache::insert()` adds an entry and then removes the oldest ones until the count is within the limit.
With a limit of 0 or less, it also deletes the entry it just added, and returns a pointer to it. The limit
of the GPU program caches of Ganesh comes from the public option
`GrContextOptions::fRuntimeProgramCacheSize`, so a client that sets it to 0 to turn the cache off gets a use
after free on the first draw.

- **File:** `src/core/SkLRUCache.h`
- **Reproduced:** yes, with a build of m159 without the workaround, in an OpenGL context. The first draw
  crashes. Vulkan, Metal, and Direct3D use the same cache, but were not tried.
- **Possible fix:** don't remove the new entry, with
  `while (fMap.count() > fMaxCount && fLRU.tail() != entry)`. Alternatively, reject the option.
- **What we do:** the bindings raise the option to at least 1 (`usableOptions()` in
  `skia-bindings/src/ganesh.h`). The test is in `skia-safe/tests/program_cache.rs`.

## 5. `Paragraph::GetPath()` reads positions that don't exist

The static function `Paragraph::GetPath(SkTextBlob*)` reads one `SkPoint` per glyph from `iter.points()`.
Only runs with full positioning store points. Runs from `SkTextBlobBuilder::allocRun()` store no positions,
and runs from `allocRunPosH()` store only the x coordinates, so the function interprets other memory as
points.

- **File:** `modules/skparagraph/src/ParagraphImpl.cpp`
- **Reproduced:** yes. A blob from `allocRun()` at (10, 20) returned a path with the bounds
  (-8.7, -18.3, -6.9, -4.0).
- **Possible fix:** handle each kind of positioning, or document the requirement and check it.
- **What we do:** the bindings return an empty path if a run has another positioning
  (`C_Paragraph_GetPath` in `skia-bindings/src/paragraph.cpp`). The test is
  `only_a_blob_with_points_has_a_path`.

## 6. A recorded surface draw changes later

If a raster `SkSurface` is drawn into a picture while a snapshot of the surface exists, later draws into the
surface can change the picture. The snapshot marks the pixels as temporarily immutable, so
`SkSurface_Raster::onDraw()` gets an image that shares them instead of a copy. Once the snapshot is gone, the
pixels are mutable again, but the picture still holds the image. If the picture is played back on another
thread, this is also a data race.

- **File:** `src/image/SkSurface_Raster.cpp`
- **Reproduced:** yes. A picture that recorded a red surface plays back blue:
  1. Clear the surface to red, and call `makeImageSnapshot()`.
  2. Call `surface->draw()` with the canvas of an `SkPictureRecorder`, and finish the picture.
  3. Release the snapshot, clear the surface to blue, and draw the picture.
- **Same cause:** `SkImages::MakeWithFilter()`. With a filter that passes its source on, such as a crop, the
  filtered image shares the pixels of the snapshot, too.
- **Possible fix:** draw an image that keeps its pixels, such as the one from `makeTemporaryImage()`. In
  `MakeWithFilter()`, copy pixels that are temporarily immutable.
- **What we do:** `Surface::draw()` in Rust draws the result of `makeTemporaryImage()` for raster surfaces.
  `C_SkImages_MakeWithFilter` copies the pixels if they can change. The tests are
  `a_recorded_surface_draw_does_not_change_with_the_surface` and
  `a_filtered_snapshot_does_not_change_with_the_surface`.

## 7. `makeDeferredCanvas()` crashes for an invalid target

`skgpu::graphite::Recorder::makeDeferredCanvas()` creates a device and passes it to `SkCanvas` without a
check. `Device::Make()` returns null if the target can't be drawn to, for example for an invalid
`TextureInfo` or one that isn't renderable.

- **File:** `src/gpu/graphite/Recorder.cpp`
- **Reproduced:** not again for this list. The bug is visible in the code on main.
- **Possible fix:** return null, as our patch does.
- **What we do:** a fork patch, "Return null from Recorder::makeDeferredCanvas when its device cannot be
  made".

## 8. Numbers in SVG files depend on the locale

`SkParse::FindScalar()` uses `strtod()`, which follows the locale of the process. If a program calls
`setlocale()` with a locale that has a decimal comma, "1.5" is read as 1. This affects SVG files and
`SkParsePath`.

- **File:** `src/utils/SkParse.cpp`
- **Reproduced:** not again for this list. The bug is visible in the code on main.
- **Possible fix:** `std::from_chars()`, as in our patch, which contains a test for Skia.
- **What we do:** a fork patch, "fix(svg): Locale-agnostic SVG parsing", by Marc Espin. Ask them first
  whether they already sent it to Skia.

## 9. COLRv1 glyphs corrupt the stack with another FreeType

FreeType 2.13.0 changed the layout of the COLRv1 structures without changing the soname. If Skia is
compiled with the headers of 2.11 or 2.12 and loads a newer system library, drawing a COLRv1 glyph writes
past the end of a structure on the stack. The cause is in FreeType, but only Skia can protect its users.

- **File:** `src/ports/SkFontHost_FreeType.cpp`
- **Reproduced:** not again for this list, see
  [issue 1345](https://github.com/rust-skia/rust-skia/issues/1345).
- **Possible fix:** compare the version of the headers with `FT_Library_Version()`, and don't use COLRv1 if
  the layouts differ.
- **What we do:** a fork patch, "Use COLRv1 only when the FreeType runtime matches the header ABI".

## 10. Deeply nested SVG files overflow the stack

An SVG file with 10,000 nested `<g>` elements ends the process with a stack overflow. 5,000 were fine on
the main thread of macOS, which has a stack of 8 MB. Threads with smaller stacks fail earlier.

- **Reproduced:** yes. Which function overflows was not determined.
- **Possible fix:** limit the depth when the file is parsed.
- **What we do:** nothing. [SOUNDNESS.md](../SOUNDNESS.md) recommends a separate process for files from
  untrusted sources.

## Missing checks

In these cases, the caller breaks a rule. Skia could still report the error, because the result is undefined
behavior on some GPU backends. They were found by reading the code and have not been reproduced. A single
request for checks in release builds may fit better than one report each.

| What Skia doesn't check | What we do |
| --- | --- |
| Graphite: `Context::insertRecording()` accepts a recording or a target surface of another context | The bindings compare the devices and return `kInvalidRecording` |
| Graphite: `Context::asyncRescaleAndReadPixels()` accepts a surface of another context | The bindings compare the devices and report a failure |
| Graphite: an image of one context can be drawn on a surface of another context | Nothing, see [open issues](../SOUNDNESS.md#open-issues) |
| Graphite: the texture of `InsertRecordingInfo::fTargetSurface` has to match the `TextureInfo` of the deferred canvas | The Rust functions that set it are `unsafe` |
| Ganesh: a mesh with GPU buffers of one `GrDirectContext` can be drawn on a surface of another one | Nothing, see [open issues](../SOUNDNESS.md#open-issues) |
| Reference counts can overflow after about 2³² references that are never released | A fork patch that ends the process |

## Fixed in Skia

**PDF: clusters past the end of the text.** `SkClusterator` used the clusters of a text blob as offsets into
its text without a check, and read past the end of the text. The code on main limits them to the length of
the text. The branch `chrome/m161` has this fix, and `chrome/m160` doesn't.

- **What we do:** `C_SkTextBlobBuilder_make` in `skia-bindings/src/bindings.cpp` and
  `Canvas::draw_glyphs_utf8()` reject such clusters.
- **With m161:** both checks can go, and with them the include of the private header `SkTextBlobPriv.h` in
  `bindings.cpp`. The entries for this header in `skia_bindgen.rs` are needed as long as `paragraph.cpp`
  includes it, too.

## Not in this list

- Fork patches for the build, such as pinned dependencies and toolchain fixes. The link "our changes" in
  the [README](../README.md) shows all patches of the fork.
- The fork patch that counts the open pixel views of a canvas. It protects Rust's rules, which C++ doesn't
  have.
- Rules that Skia documents and leaves to its users, such as the threads of GPU images.
  [SOUNDNESS.md](../SOUNDNESS.md) explains how skia-safe handles them.
