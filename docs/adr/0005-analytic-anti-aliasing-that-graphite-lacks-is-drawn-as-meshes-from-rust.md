---
status: proposed
---

# Analytic anti-aliasing that Graphite lacks is drawn as meshes from a Rust library

Graphite computes the coverage of rectangles, rounded rectangles, lines, circles, and circular arcs
in the fragment shader. This is called analytic anti-aliasing. Graphite treats every other shape as
a path. It draws a path either with 4x MSAA, which gives five coverage levels per pixel, or from a
mask that Skia's CPU rasterizer fills. Ganesh, Skia's older GPU backend, also has analytic renderers
for convex paths, hairlines, stroked ellipses, and dashed lines. Ganesh cannot run on `wgpu` (ADR
0003). Upstream does not plan to port these renderers: Michael Ludwig writes that Ganesh's
convex-path renderer and its triangulating renderer are "not being ported to Graphite"
(skia-discuss, 2026-08-11, <https://groups.google.com/g/skia-discuss/c/7c3G7yJs7Mg>). This ADR
decides where rust-skia adds what Graphite lacks.

Skia paths and line numbers below refer to the Skia fork at tag `m158.6` (`830ef03e7c`), relative
to `skia-bindings/skia`. Two kinds of path are written short. A path without a root directory, such
as `Device.cpp` or `render/MeshRenderStep.cpp`, is relative to `src/gpu/graphite`. A path with the
prefix `ganesh/` is relative to `src/gpu`. Paths that start with `skia-safe` or `skia-bindings` are
relative to the repository root.

The comparison rests on the source and on the shader formulas. Nothing was rendered yet. The first
phase of `docs/graphite-analytic-aa-parity-plan.md` measures it, and this ADR is revised if the
measurement contradicts the table.

## Where the two backends differ

The table compares Ganesh with one sample per pixel (`GrAAType::kCoverage`) to Graphite.

| Draw | Ganesh | Graphite |
|---|---|---|
| Rect, rounded rect, circle, line, circular arc | Several specialised ops | One analytic shader (`render/AnalyticRRectRenderStep.cpp`, `render/CircularArcRenderStep.cpp`), any transform |
| Convex path fill | Analytic (`ganesh/ops/AAConvexPathRenderer.cpp`) | Path |
| Hairline, stroke below one pixel | Analytic, width becomes alpha (`ganesh/ops/AAHairLinePathRenderer.cpp`) | Path |
| Stroked ellipse, stroked rounded rect with elliptical corners | Analytic (`ganesh/ops/GrOvalOpFactory.cpp`) | Path (`Device.cpp:320-325`) |
| Dashed axis-aligned line, dashed circle | Analytic (`ganesh/ops/DashOp.cpp`) | Dashed on the CPU, then path (`Device.cpp:1627-1662`) |
| Concave path up to 10 verbs | Triangulated with a coverage ramp (`ganesh/ops/TriangulatingPathRenderer.cpp`) | Path |
| Other concave paths | 4x MSAA atlas, distance-field atlas, or CPU mask | Path |
| Edge-anti-aliased quad below one pixel | Coverage scaled by width (`ganesh/ops/QuadPerEdgeAA.cpp:451-466`) | Too heavy, see the first fork patch |
| Anti-aliased clip | Up to four analytic clips per draw, including elliptical rounded rects and convex polygons (`ganesh/ClipStack.cpp:1185`) | One analytic clip per draw, which is a rect or a rounded rect whose corners are circular after one scale of the y axis, ovals included (`ClipStack.cpp:1946`, `1755-1836`) |

"Path" means what the path strategy selects (`RendererProvider.cpp:98-107`). With MSAA, Graphite
tessellates the path and the samples give the coverage. With an internal sample count of 1, Graphite
fills an 8-bit mask with the CPU rasterizer at device resolution (`RasterPathUtils.cpp:60-82`), so
the result equals CPU Skia.

## Decision

1. **Quality without MSAA comes from Graphite's CPU mask atlas.** `skia-safe` exposes
   `fInternalMultisampleCount` and `fMinimumPathSizeForMSAA` of `ContextOptions` as safe setters. A
   sample count of 1 selects the raster path atlas for every path and flattens the clips that have
   no analytic form into a CPU mask (`ClipStack.cpp:1963-1988`).
2. **Defects in Graphite's existing analytic shaders are fixed by patches to the Skia fork.** There
   are two, described below. Both are offered upstream.
3. **Analytic renderers that Graphite lacks are written in Rust, in a crate on top of `skia-safe`.**
   The crate turns a draw that qualifies into a triangle mesh with a coverage value and draws it
   with `SkCanvas::drawMesh`. The coverage travels in the alpha of the mesh's colour. This ADR calls
   that the mesh seam.
4. **rust-skia adds no render step to Graphite and no callback from Graphite into Rust** until a
   measurement shows that the limits of the mesh seam matter.

The reasons are the following.

- The fork carries build and portability patches only (`git log` on the fork lists 14, such as "Pin
  third-party dependencies to Chromium m158"). A renderer inside Graphite would be its first
  rendering patch.
- A new render step touches the files that upstream changes most. The commit that added the arc step
  (`4f14f2a894`) changed 15 files, among them `Device.cpp`, `RendererProvider.cpp`, the SkSL
  modules, and their four generated copies.
- The mesh seam uses public API only. `skia-safe` already wraps it (`skia-safe/src/core/mesh.rs`,
  `Canvas::draw_mesh`).
- The Rust geometry code does not depend on the seam. A triangle list with one coverage value per
  vertex is also what a callback inside Graphite would return, so the code can move behind such a
  callback later.

## The two fork patches

### Sub-pixel coverage for edge-anti-aliased quads

`PerEdgeAAQuadRenderStep` draws quads with per-edge anti-aliasing flags, which includes
`drawImageRect` (`Device.cpp:1502-1518`). The vertex shader adds a constant bias of one half to each
edge distance (`src/sksl/sksl_graphite_vert.sksl:964-968`), and the fragment shader returns the
saturated minimum (`src/sksl/sksl_graphite_frag.sksl:1785-1792`). A quad of width `w` below one
pixel therefore peaks at `0.5 + w/2` instead of `w`. A quad 0.2 pixels wide is drawn at 60% instead
of 20%. The step's own comment states the cause: "Any bias is a constant 1/2"
(`render/PerEdgeAAQuadRenderStep.cpp:67-69`).

The rounded-rect step already has the fix. It computes a scale from the device-space size
(`src/sksl/sksl_graphite_vert.sksl:794-802`), carries it in the varying `perPixelControl.y`, and
applies `saturate(scale * (c + coverage_bias(scale)))`
(`src/sksl/sksl_graphite_frag.sksl:1723-1725`).

The patch applies the same scale when all four edges are anti-aliased and the quad is a rectangle.
Quads with mixed flags stay as they are, because they tile into a larger shape
(`src/sksl/sksl_graphite_vert.sksl:790-793`).

- `render/PerEdgeAAQuadRenderStep.cpp:227-230`: add a varying `coverageScale`. The only existing
  varying, `edgeDistances`, has no free component. Pass the new varying in the SkSL call strings at
  lines 252 and 260.
- `src/sksl/sksl_graphite_vert.sksl:889` and between lines 964 and 968: add the output and compute
  the scale before the bias is added.
- `src/sksl/sksl_graphite_frag.sksl:1785-1791`: take the scale and return `saturate(scale * (c + 0.5
  * (1.0 - scale)))`, which equals today's result at scale 1.

The patch has about 20 hand-written lines. The formula is derived and not tested yet.

### L2 gradient norm in the analytic clip

`sk_analytic_clip` divides the clip distance by an L1 gradient length
(`src/sksl/sksl_graphite_frag.sksl:251`, "L1 norm, e.g. fwidth"). The coverage ramp of a clip edge
is therefore `|cos| + |sin|` pixels wide, up to 1.41 pixels at 45 degrees. This affects every
rounded clip corner and every rotated clip edge. A drawn rounded rect uses the L2 norm
(`$inverse_grad_len`, `src/sksl/sksl_graphite_frag.sksl:1620-1627`), so a clip corner is softer than
the same corner drawn.

The patch replaces line 251 with `0.5 * inversesqrt(devGradXs*devGradXs + devGradYs*devGradYs)`. The
function's signature and uniforms stay the same, so no C++ code, pipeline key, or precompile code
changes (`ShaderCodeDictionary.cpp:1699-1719`, `KeyHelpers.cpp:1414-1471`).
`sk_analytic_and_atlas_clip` calls the function and inherits the change.

### Regenerating the generated SkSL

Both patches change a built-in SkSL module. Skia compiles the modules from checked-in generated
copies, `src/sksl/generated/sksl_graphite_{frag,vert}.{minified,unoptimized}.sksl`, which
`src/sksl/SkSLGraphiteModules.cpp:14-20` includes. Release builds use the minified copy and debug
builds the unoptimized one, so all four files are committed with the patch. The GN target
`minify_sksl` writes them (`BUILD.gn:655-668`) when `skia_compile_modules` is true
(`gn/skia.gni:19`):

```
bin/gn gen out/modules --args='skia_compile_modules=true'
ninja -C out/modules minify_sksl
```

This sequence was read from the build files and not run yet. It repeats at every milestone on which
upstream changed the modules.

## The mesh seam

### How a draw becomes a mesh

The library receives a path, a paint, and the canvas. It checks that the draw qualifies, builds
triangles, and calls `Canvas::draw_mesh`. A draw that does not qualify is forwarded unchanged.

The triangles are built in device space, because the one-pixel coverage ramp is a device-space
length. Each vertex carries a position and a coverage value. One mesh specification serves every
renderer whose coverage is linear across a triangle: its fragment program outputs `half4(coverage)`
as the mesh colour and returns the position as the local coordinates of the paint's shader
(`include/core/SkMesh.h:47-55`).

The canvas combines the mesh colour with the paint through the blender argument. The paint is the
source and the mesh colour is the destination (`include/core/SkCanvas.h:2109-2115`,
`Device.cpp:1068-1072`). With `SkBlendMode::kSrcIn` the result is the paint times the coverage.

A mesh fragment program can also compute coverage per pixel, for example for an ellipse or a curved
edge. It must receive the gradient as varyings, because mesh programs compile as strict ES2 SkSL,
which rejects `dFdx` and `fwidth` (`src/sksl/ir/SkSLFunctionCall.cpp:1170-1173`). A specification
has room for it: eight attributes and six varyings, one of which is the position
(`include/core/SkMesh.h:68-72`).

A renderer with linear coverage may use `SkCanvas::drawVertices` instead and put the coverage into
the alpha of the vertex colours. Graphite sends vertex colours through the same primitive blend
(`Device.cpp:946-953`). Raster canvases draw vertices but drop meshes, so tests of the geometry can
run without a GPU. The prototype decides between the two for the first renderer.

### What Graphite does with the mesh

- `Device::drawMesh` copies the CPU buffers and records the mesh as a geometry
  (`Device.cpp:1011-1072`).
- `MeshRenderStep` has the flags `kPerformsShading | kAppendVertices | kEmitsPrimitiveColor |
  kAllowsSelfIntersection` (`render/MeshRenderStep.cpp:53-55`). It emits no coverage and needs no
  MSAA. This is why the coverage travels in alpha.
- Triangles that overlap blend twice: "it *wants* those to produce double blending"
  (`render/MeshRenderStep.cpp:48-49`). The library's triangles must not overlap.
- Graphite adds no anti-aliasing outset to a mesh. The bounds passed to `SkMesh::Make` must contain
  the outset vertices (`include/core/SkMesh.h:248-250`). Graphite also uses these bounds to order
  the draw against others (`geom/Geometry.h:323`).
- A blender other than `kSrc` and `kSrcOver` makes the draw depend on the destination
  (`PaintParams.cpp:347-350`, `549-553`). Graphite then keeps it in painter's order, like every draw
  with coverage (`Device.cpp:1978-1982`).
- The pipeline key contains a content hash of the specification
  (`ShaderCodeDictionary.cpp:1015-1018`). Each specification costs one pipeline per paint key, and
  Graphite never evicts the snippet. The library keeps a small, fixed set of specifications.
- Indices are 16 bits wide (`include/core/SkMesh.h:253-254`), and Graphite expands them to a
  triangle list on the CPU (`render/MeshRenderStep.cpp:159-177`).

### Which draws qualify

The library forwards a draw unchanged in each of these cases.

- The canvas is not a Graphite canvas. `Canvas::recorder()` returns `None` then
  (`skia-safe/src/core/canvas.rs:537-542`). A raster canvas drops a mesh silently
  (`src/core/SkBitmapDevice.cpp:559-561`), and so do the PDF and SVG canvases.
- The paint's blend mode treats coverage differently from alpha. Coverage in alpha is exact only for
  `kSrcOver`, `kDstOver`, `kPlus`, `kDstOut`, `kSrcATop`, `kXor`, and `kDst`
  (`src/core/SkBlendMode.cpp:36-47`). A custom `SkBlender` never qualifies.
- The paint has a mask filter or an image filter. `drawMesh` ignores the mask filter
  (`include/core/SkCanvas.h:2109-2115`), and the image filter path hands the device the unfiltered
  paint (`src/core/SkCanvas.cpp:2616-2622`).
- The paint has a colour filter. Graphite applies it after the coverage multiply
  (`PaintParams.cpp:303-422`), which is only correct for filters that commute with a scale of alpha.
- The matrix has perspective, or the fill is inverse.

`drawMesh` also ignores the paint's style and path effect, so the library applies stroke and dash
itself.

### Edges that two draws share

Graphite blends a draw with coverage as `D' = f * (S * srcCoeff + D * dstCoeff) + (1 - f) * D`,
where `f` is the coverage (`src/gpu/BlendFormula.cpp:43-45`). One value per pixel does not say where
in the pixel the shape lies. The formula therefore treats the coverage of two draws in one pixel as
independent, which is wrong where both draws have the same edge. The errors that follow are called
conflation artifacts. In both cases below the shapes are opaque, and the first shape covers a pixel
on the edge by `a`.

- **Seam.** Two shapes lie side by side and share the edge, so the second shape covers the pixel by
  `1 - a`. Together they fill the pixel, but the background keeps the share `a * (1 - a)`, which is
  a quarter at `a = 0.5`.
- **Fringe.** Two shapes lie on top of each other and have the edge in common, so the second shape
  also covers the pixel by `a`. It hides the first shape, but the colour of the first shape keeps
  the share `a * (1 - a)`.

Coverage in the alpha of a mesh colour is blended in the same way, so the mesh seam shows both
artifacts. So does every render step of Graphite that adds coverage in the fragment shader
(`kEmitsCoverage`, `Renderer.h:304`). These are the analytic steps and the step that draws from the
CPU mask atlas (`render/AnalyticRRectRenderStep.cpp:369`, `render/CircularArcRenderStep.cpp:135`,
`render/PerEdgeAAQuadRenderStep.cpp:201`, `render/CoverageMaskRenderStep.cpp:64-65`). Ganesh with
one sample per pixel uses the same formula (`ganesh/effects/GrPorterDuffXferProcessor.cpp`).

The steps that tessellate a path add no coverage and require MSAA instead
(`render/TessellateWedgesRenderStep.cpp:96`, `render/TessellateCurvesRenderStep.cpp:90`,
`render/TessellateStrokesRenderStep.cpp:99`). A sample is either inside a shape or outside it, and
each sample is blended on its own, so tessellated paths show neither artifact. Christopher Dalton
writes that the gaps are "working as intended" and that "MSAA will treat edges the same way Flash
does" (skia-discuss, 2021-04-25, <https://groups.google.com/g/skia-discuss/c/mU4X9An_844>).

Both parts of the decision that raise the number of coverage levels therefore bring the artifacts to
paths.

- With a sample count of 1, every path comes from the CPU mask atlas
  (`RendererProvider.cpp:101-102`).
- With a sample count of 4, Graphite tessellates every path, because `fMinimumPathSizeForMSAA` is 0
  by default (`include/gpu/graphite/ContextOptions.h:78`, `RendererProvider.cpp:103-107`). A path
  that the library replaces with a mesh gains continuous coverage and loses the blend per sample.

The library does not treat shared edges. "Considered Options" records why, and what a treatment
would need.

### Draws that originate in C++

SVG, Skottie, paragraph decorations, and picture playback draw through a `SkCanvas*` from C++. A
library in front of the canvas does not see them. A forwarding canvas closes this gap: a C++
subclass of `SkNWayCanvas` in `skia-bindings/src`, which is rust-skia's own code and not the fork.

- It overrides the draw hooks `onDrawPath`, `onDrawOval`, `onDrawRRect`, `onDrawDRRect`,
  `onDrawArc`, and `onDrawPoints` (`include/core/SkCanvas.h:2341-2386`) and calls into Rust.
  `drawLine`, `drawCircle`, and `drawRoundRect` funnel into these
  (`src/core/SkCanvas.cpp:2843-2867`).
- It overrides `onDrawPicture` and `onDrawDrawable` so that their content is replayed through the
  hooks, because `SkNWayCanvas` forwards both whole (`src/utils/SkNWayCanvas.cpp:355-368`).
- `SkNWayCanvas` replays saves, matrix changes, clips, and layers on the wrapped canvas
  (`src/utils/SkNWayCanvas.cpp:101-211`).
- It forwards `recorder()` and `baseRecorder()`. `SkPaintFilterCanvas` forwards only
  `recordingContext()` (`include/utils/SkPaintFilterCanvas.h:67-68`), and it can change paints but
  not geometry, so it is not the base class.
- `RustRunHandler` is the pattern for a C++ class whose virtuals call Rust for the length of one
  call (`skia-bindings/src/shaper.cpp:98-158`, `skia-safe/src/modules/shaper.rs:633-656`).

The cost is a second matrix and clip stack, and one virtual call per draw.

## What stays with Graphite

- **Concave fills.** Ganesh's own answers are a 4x MSAA atlas, a distance-field atlas, a
  triangulator that it limits to 10 verbs (`ganesh/ops/TriangulatingPathRenderer.cpp:74-75`), and a
  CPU mask for the rest. Graphite's CPU mask atlas has 256 coverage levels. With MSAA on,
  `fMinimumPathSizeForMSAA` sends paths below that size to the atlas (`Device.cpp:2272-2280`).
- **Clips.** Only Graphite can clip. Clips beyond the one analytic clip become a CPU mask under the
  raster atlas strategy (`AtlasProvider.cpp:31-35`) and depth-only MSAA draws otherwise:
  "Anti-aliased clipping requires the renderer to use MSAA" (`Device.cpp:2084-2085`). rust-skia adds
  no analytic clip shapes. The analytic clip is a block of the paint key
  (`KeyHelpers.cpp:1448-1471`), so every shape multiplies the pipelines.

## What each gallery tile gains

The gallery of `wasm-wgpu-example` draws 32 tiles with its feature `full`, each with one group of
Skia features
(`wasm-wgpu-example/src/gallery.rs`). The table lists every draw in it that this ADR changes, and
the features that change it. It is derived from the gallery's source and from the way Graphite
chooses a renderer (`Device.cpp:312-331`, `2205-2227`, `ClipStack.cpp:1930-1952`). No tile was
rendered for it.

The comparison is against a sample count of 4, which the example has on WebGPU because it passes no
options (`wasm-wgpu-example/src/view.rs:137`). On WebGL2 the sample count is 1 already
(`skia-safe/src/gpu/graphite/wgpu.rs:45`). Every path has 256 coverage levels there, and a renderer
of the mesh seam only saves the rasterization on the CPU.

The features are named as follows.

- **Mask atlas** is decision 1. The path comes from the CPU mask atlas, through a sample count of 1
  or through `fMinimumPathSizeForMSAA`. It raises five coverage levels to 256.
- **Clip patch** is the fork patch "L2 gradient norm in the analytic clip".
- **Convex fills**, **Strokes**, **Ellipse strokes**, and **Dashes** are renderers of the mesh seam.
  They take effect when the tile draws through the library.
- **Forwarding canvas** is named where the draw originates in C++ and reaches the library in no
  other way.
- **Shared edges** is the deferred treatment under "Considered Options".

| Tile | Draw | Features |
|---|---|---|
| rrects, circles, ovals | The inner edge of the ring. `draw_drrect` draws the outer rounded rect under a difference clip of the inner one (`Device.cpp:1320-1332`). | Clip patch |
| rrects, circles, ovals | The oval with a stroke of 1 px, which is a path (`Device.cpp:320-325`). | Ellipse strokes, Mask atlas |
| strokes, caps, joins | The three open polylines with a stroke of 8 px. | Strokes, Mask atlas |
| strokes, caps, joins | The rounded rect with stroke and fill, which is never an analytic shape (`Device.cpp:315`). Its outline is convex. | Convex fills, Mask atlas |
| filled paths | The shape of a cubic and a quad, and the shape of two conics. Both are convex. | Convex fills, Mask atlas |
| filled paths | The star, the pentagram, and the rect with a round hole. | Mask atlas |
| stroked curves | The cubic, the curve of quads and a conic, and the outline of the star, with strokes of 10, 6, and 3 px. | Strokes, Mask atlas |
| dashes, hairlines | The dashed line, the dashed circle, and the dotted line. | Dashes, Mask atlas |
| image filters | The six stars. | Mask atlas |
| shadows | The star. | Mask atlas |
| clips | The clip to a star. | Mask atlas, with a sample count of 1 only |
| clips | The difference clip of an oval, and the rotating rect clip. Both are analytic clips (`ClipStack.cpp:1755-1836`). | Clip patch |
| points, arcs | The stroked wedge and the hairline arc. Both are arcs of an ellipse and therefore paths (`Device.cpp:2222-2227`). | Strokes, Mask atlas |
| perspective | The star. | Mask atlas |
| thin and tiny shapes | The two stars. | Mask atlas |
| paragraph (textlayout) | The wavy underline, which is a stroked path (`modules/skparagraph/src/Decorations.cpp:55-58`). | Strokes, Forwarding canvas, Mask atlas |
| SVG | The dashed circle (`modules/svg/src/SkSVGCircle.cpp:41`). | Dashes, Forwarding canvas, Mask atlas |
| SVG | The outline of the star, with a stroke of 2 px. | Strokes, Forwarding canvas, Mask atlas |
| SVG | The fill of the star. | Mask atlas |
| Skottie | The star. | Mask atlas |
| animated icon | The six fills of the two triangles, which are convex (`skia-icon/src/renderer.rs:327-343`). | Convex fills, Mask atlas, Shared edges |
| animated icon | The outlines of the chain ring and of the two triangles. | Strokes, Mask atlas |
| animated icon | The fill of the chain ring. | Mask atlas |

The other 17 tiles gain nothing. They draw rects, rounded rects, circles, lines, circular arcs,
images, vertices, and text, which Graphite's analytic steps, quads, and glyph atlases draw already.
Three groups of draws look as if they belonged in the table and do not.

- The shapes of "blur mask filters" have no edge left, because the blur replaces it.
- The hairlines of "dashes, hairlines" are lines and a circle, which are analytic shapes at any
  stroke width (`Device.cpp:326-328`).
- The rounded-rect clip of "layers, backdrop" is no analytic clip. Graphite folds it into the quad
  that draws the layer (`ClipStack.cpp:1264-1269`, `138-140`).

The list shows five things about the features.

- **The quad patch shows in no tile.** No tile draws an edge-anti-aliased quad below one pixel. The
  thin rects of "thin and tiny shapes" are shapes (`Device.cpp:934-938`), and the rounded-rect step
  already scales their coverage.
- **Most strokes are wider than one pixel and belong to no ellipse.** The table under "Where the two
  backends differ" has no row for them. The list counts them under Strokes, which assumes that the
  stroke tessellator of the mesh seam takes a stroke of any width.
- **Shared edges occur in one tile, and only once another feature is on.** The three fills of each
  triangle of the icon have the same outline and translucent gradients. With a sample count of 4
  Graphite tessellates them, and they show no fringe. Mask atlas and Convex fills give them one
  coverage value per pixel, and with it the fringe. The alpha of a gradient changes along the edge,
  so the treatment would have to evaluate it per vertex.
- **Two draws ask for no anti-aliasing.** The six triangle fills of the icon use `Paint::default()`
  (`skia-icon/src/renderer.rs:283`), and one star of "thin and tiny shapes" turns anti-aliasing off
  (`wasm-wgpu-example/src/gallery.rs:1408-1410`). Graphite anti-aliases their paths regardless. Its
  comment reads "Graphite assumes everything is anti-aliased" (`Device.cpp:922`), and it reads the
  flag only for rects, rounded rects, and images (`Device.cpp:921`, `1179`, `1513`). "Which draws
  qualify" does not say yet what the library does with such a paint. The table counts the fills of
  the icon under Convex fills.
- **The deferred callback adds no tile.** No draw with a convex or stroked path is forwarded for its
  blend mode, filter, or matrix. The callback would only reach the draws from C++ without the
  forwarding canvas.

## Consequences

- With MSAA on, one scene mixes edge qualities. Mesh draws have continuous coverage. Concave paths,
  path clips, and forwarded draws have five levels. With a sample count of 1, all of them have 256
  levels.
- Draws that share an edge show seams and fringes wherever the coverage is one value per pixel
  ("Edges that two draws share"). That is every mesh draw, and every path with a sample count of 1.
  With a sample count of 4, the paths that Graphite tessellates are free of them, so a path gets
  them when the library replaces it with a mesh.
- Only draws that pass through the library change. Code that calls `Canvas` directly renders as
  before.
- A forwarded draw falls back to Graphite's path strategy, so its quality depends on the sample
  count.
- Every mesh draw costs a tessellation on the CPU and two buffer copies, one in
  `meshes::make_vertex_buffer` (`skia-safe/src/core/mesh.rs:710-764`) and one in `Device::drawMesh`.
- Every mesh draw has its own uniform block (`render/MeshRenderStep.cpp:202-217`). Consecutive
  meshes share one draw call only with storage buffers, which Graphite's Dawn backend turns off on
  OpenGL and Vulkan (`dawn/DawnCaps.cpp:363-367`). The effect on frame time is not measured yet.
- The two fork patches are rebased, and their generated files regenerated, at every milestone until
  upstream takes them.

## Considered Options

- **Deferred: a callback from Graphite into Rust, with one generic render step.** Graphite would ask
  a registered C function for triangles before it sends a path to the atlas or to MSAA. A new step
  would output the interpolated vertex coverage as real coverage. This removes the blend mode,
  filter, and C++ draw limits of the mesh seam. The patch has about 350 to 400 lines and these
  seams.
  - Selection: `Device::chooseRenderer`, after the arc branch and before the strategy switch
    (`Device.cpp:2250-2258`). `chooseRenderer` is `const`, so the geometry is swapped in
    `drawGeometry`, as the atlas does at `Device.cpp:1898-1942`.
  - The callback receives the local-space path, the transform, the `SkStrokeRec`, and the fill type.
    Path effects are applied before (`Device.cpp:1629-1657`), strokes are not.
  - A new `Geometry` variant owns the vertices (`geom/Geometry.h:387-401`), following
    `sk_sp<SkVertices>`. Graphite writes vertices at flush, not at record time
    (`draw/DrawList.cpp:239`).
  - The step: flags `kPerformsShading | kEmitsCoverage | kOutsetBoundsForAA | kAppendVertices |
    kNoSelfIntersections`, with its SkSL inline in the C++ file, as
    `render/CoverageMaskRenderStep.cpp:117-121` has it. Inline SkSL needs no regeneration.
  - Registration: `SKGPU_RENDERSTEP_TYPES` (`Renderer.h:54-85`), `RendererProvider.h:157-158` and
    `RendererProvider.cpp:173-175`, `gn/graphite.gni:253-254`. `DrawTypeFlags` has no free bit
    (`include/gpu/graphite/GraphiteTypes.h:286-349`).
  - The callback travels like `fMinimumPathSizeForMSAA`: `include/gpu/graphite/ContextOptions.h:78`,
    `Caps.cpp:64`, `Caps.h:429`. `fPipelineCachingCallback` is the precedent for a function pointer
    with a context (`include/gpu/graphite/ContextOptions.h:155-188`).
  - Limits: the triangles must not overlap, because the depth test never combines coverage
    (`ShaderInfo.cpp:1122-1143`). Only non-indexed triangle lists work (`draw/DrawWriter.h:50-52`).
    Inverse fills are excluded (`Renderer.cpp:86-111`).

  It is deferred because it patches `Device.cpp`, `Geometry.h`, and `RendererProvider`, and because
  the mesh seam shows first whether the renderers are worth it.
- **Deferred: the library treats shared edges.** The coverage that a shape needs on a shared edge
  depends on the shape that is drawn over it. The library would therefore need an entry point that
  takes several draws at once. Three treatments are candidates, and none is prototyped.
  - The clip is intersected with the shape before the triangles are built, so that two coverages are
    never multiplied. Graphite does this for the shapes that it can intersect exactly
    (`intersect_shape`, `ClipStack.cpp:135-140`).
  - The lower shape gets a coverage on the shared edge that makes the blend formula exact. Let `a`
    be the true coverage of the lower shape and `alpha` the alpha of the upper paint. The coverage
    is `a / (1 - (1 - a) * alpha)` for shapes side by side, and `a * (1 - alpha) / (1 - a * alpha)`
    for shapes on top of each other. Under an opaque upper shape the first is 1, so the lower shape
    runs under the fringe of its neighbour. The second is 0 then, so the lower shape ends before the
    fringe of the shape above it. Blink shrinks a background in this way under a rounded border that
    hides the background's edge (`kBackgroundBleedShrinkBackground`,
    <https://chromium.googlesource.com/chromium/src/+/main/third_party/blink/renderer/core/paint/box_decoration_data.cc>).
    Both formulas are derived from the blend formula and checked with numbers. They are not rendered
    yet, and they need an upper paint whose alpha is constant across the edge.
  - Shapes that do not overlap are drawn with `SkBlendMode::kPlus` into a layer, and the layer is
    drawn once. The layer starts empty, so its alpha adds up the coverages, and the one blend of the
    layer applies their sum to the background. This removes seams but not fringes. Graphite blends
    `kPlus` in fixed function when the target format clamps and reading the destination needs a
    texture copy (`ContextUtils.cpp:57-66`). Reading the destination always needs one on `wgpu`,
    which has no framebuffer fetch (`Caps.cpp:406-413`).

  It is deferred because Ganesh, the target of the parity plan, has the same artifacts, and because
  nothing else in the mesh seam needs an entry point for several draws.
- **Rejected: port Ganesh's renderers as C++ render steps.** Each renderer is a patch of the size of
  the arc step in the files named above, and upstream declined the convex renderer.
- **Rejected: more analytic clip shapes or clip slots.** See "What stays with Graphite".
- **Rejected: a Rust rasterizer that fills Graphite's atlas masks.** Skia's CPU rasterizer already
  fills them and is the reference for quality.
- **Rejected: Graphite's compute and sparse-strip path renderers.** Upstream began to remove the
  Vello compute renderer (CL 1141779, "Begin removal of vello from skia"). The sparse-strip renderer
  emulates 8 samples, is off by default (`gn/skia.gni:35`), and cannot be selected in a release
  build (`RendererProvider.cpp:90-96`).
- **Rejected: Ganesh on Dawn.** Upstream removed it in milestone 118 (`RELEASE_NOTES.md:964-965`),
  as ADR 0003 records.
