# Plan: anti-aliasing on Graphite on par with Ganesh

This plan brings the anti-aliasing of Graphite, as rust-skia runs it on `wgpu`, to the quality of
Ganesh's GPU renderers. ADR 0005
(`docs/adr/0005-analytic-anti-aliasing-that-graphite-lacks-is-drawn-as-meshes-from-rust.md`) records
the decision behind it and the exact seams in the code. This document orders the work. It names Skia
files as the ADR does: relative to `skia-bindings/skia/src/gpu/graphite`, or to
`skia-bindings/skia/src/gpu` with the prefix `ganesh/`, unless the path starts at Skia's root.

Terms used below:

- **Analytic anti-aliasing**: the fragment shader computes how much of a pixel a shape covers, with
  one sample per pixel.
- **Path**: every shape that Graphite has no analytic shader for. Graphite draws it with MSAA or
  from a CPU mask.
- **CPU mask atlas**: Graphite's raster path atlas. Skia's CPU rasterizer fills an 8-bit mask at
  device resolution, and Graphite samples it.
- **Mesh seam**: the Rust library of ADR 0005 that replaces a draw with a triangle mesh whose colour
  alpha carries the coverage.
- **Coverage error**: the difference between a backend's result and the CPU rasterizer's result for
  a white shape on black, per pixel, in 1/255 steps.

## What "on par" means

Parity has two levels, and the plan reaches them one after the other.

1. **Equal pixels.** For every scene of the parity suite, Graphite's coverage error is at most
   Ganesh's coverage error on the same scene, within a tolerance that phase 0 fixes. Graphite may
   use the CPU mask atlas to get there.
2. **Equal GPU shaders.** Every draw that Ganesh anti-aliases in a fragment shader is also
   anti-aliased in a fragment shader on Graphite, so that it does not depend on the sample count and
   costs no CPU rasterization.

Level 1 needs phases 0 to 2. Level 2 needs phases 3 to 6. Phases 5 and 7 are conditional.

## Parity matrix

Each row is one technique of Ganesh with one sample per pixel. "Config" means a sample count of 1,
which selects the CPU mask atlas.

| Ganesh technique | Draws | Graphite at m158.6 | Level 1 by | Level 2 by |
|---|---|---|---|---|
| `FillRectOp`, `AAStrokeRectOp`, `FillRRectOp`, `CircleOp`, `CircularRRectOp` | Rects, rounded rects, circles, lines, arcs | Analytic | Done | Done |
| `QuadPerEdgeAA` sub-pixel scale | Edge-anti-aliased quads below one pixel | Analytic, too heavy | Phase 2 | Phase 2 |
| `GrRRectEffect`, exact ramp | Rounded-rect clip | Analytic, ramp up to 1.41 px | Phase 2 | Phase 2 |
| `AAConvexPathRenderer`, `AALinearizingConvexPathRenderer` | Convex fills, closed convex strokes | Path | Config | Phase 3 |
| `AAHairLinePathRenderer` | Hairlines, strokes below one pixel | Path | Config | Phase 4 |
| `EllipseOp`, `DIEllipseOp`, `EllipticalRRectOp` | Stroked ellipses, strokes with elliptical corners | Path | Config | Phase 4 |
| `DashOp`, `ButtCapDashedCircleOp` | Dashed lines and circles | Path | Config | Phase 4 |
| `TriangulatingPathRenderer` | Concave fills up to 10 verbs | Path | Config | Not planned |
| `SmallPathRenderer` | Small concave fills, from an atlas | Path | Config | Not planned |
| `AtlasPathRenderer` | Concave fills from a 4x MSAA atlas | Path, 4x MSAA | Equal today | Not applicable |
| `SoftwarePathRenderer` | Large or complex fills, CPU mask | Path | Config | Not applicable |
| Analytic clip effects, up to four per draw | Elliptical rounded rects, convex polygons, several clips | One clip, rest as CPU mask or MSAA | Config | Not planned |

## Phase 0: parity suite

**Goal.** Numbers for every row of the matrix, so that the later phases have a criterion. The matrix
and ADR 0005 rest on source reading until this phase is done.

**Work.**

- One scene function per row, of the form `fn(&Canvas)`, each drawing a white shape on black. The
  scenes cover: a 0.2 px wide image rect, a rounded-rect clip unrotated and at 30 degrees, a convex
  polygon with shallow edges, hairlines at several angles, strokes of 0.3 px, stroked ellipses, a
  stroked rounded rect with elliptical corners, dashed lines that are axis-aligned and diagonal, a
  dashed circle, a small and a large concave fill, two nested rounded-rect clips, and a path clip.
- Each scene is rendered by the CPU, by Ganesh with one sample per pixel, and by Graphite with a
  sample count of 4 and of 1.
- For each scene and backend, the suite reports the maximum and the mean coverage error.

`skia-org` already renders one function per driver (`DrawingDriver::draw_image` in
`skia-org/src/drivers.rs:25-35`). Its `cpu` driver is the reference, its `metal`, `gl`, `vulkan`,
and `d3d` drivers are Ganesh, and its `wgpu` driver is Graphite. The compare view of
`wasm-wgpu-example` computes the same difference in the browser (`src/compare.rs:314`).

**Done when** a table of errors exists for all scenes and backends, and the tolerance for level 1 is
fixed from the spread between the Ganesh drivers.

**Open decision.** Where the suite lives. In `skia-org` it reuses every driver, but that crate is
described as ports of the skia.org fiddles. A crate of its own keeps `skia-org` to its purpose and
needs its own driver setup.

## Phase 1: sample count and small-path threshold in `skia-safe`

**Goal.** Level 1 for every row marked "Config".

**Work.** `graphite::ContextOptions` (`skia-safe/src/gpu/graphite/context_options.rs`) gets safe
accessors for `fInternalMultisampleCount` and `fMinimumPathSizeForMSAA`
(`include/gpu/graphite/ContextOptions.h:61`, `78`). Today the first is reachable only through
`native_mut()`, as `skia-safe/src/gpu/graphite/wgpu.rs:45` shows. The default for `wgpu`'s GL
backend stays as it is.

**Done when** the suite, run with a sample count of 1, shows every "Config" row at or below Ganesh's
error.

**Known cost.** With a sample count of 1, every path that changes is rasterized on the CPU and
uploaded. Graphite drops a draw when the atlas cannot take it (`Device.cpp:1911-1934`,
`TODO(b/285195175)`). The suite includes one scene that fills the atlas, to record what happens.

## Phase 2: two shader patches in the fork

**Goal.** Level 1 and level 2 for the two rows with a defect in an existing shader.

**Work.** The two patches of ADR 0005, "Sub-pixel coverage for edge-anti-aliased quads" and "L2
gradient norm in the analytic clip", then the regeneration of the four generated SkSL files. The
fork gets a new tag as ADR 0002 prescribes. Both patches are offered upstream.

**Done when** the scenes "0.2 px wide image rect" and "rounded-rect clip" are at or below Ganesh's
error with both sample counts, and no other scene changes.

**Depends on** phase 0. The first patch is only applied if the suite confirms the defect.

**Level 1 is reached here.**

## Phase 3: mesh seam and convex fills

**Goal.** Level 2 for convex fills, and a proof that the mesh seam works.

**Work.**

- A new crate on top of `skia-safe` with one entry point that takes a canvas, a path, and a paint.
- The check that decides whether a draw qualifies, with the cases of ADR 0005, "Which draws
  qualify". Every case forwards the draw unchanged.
- One mesh specification whose fragment program outputs the vertex coverage.
- A tessellator for convex fills: an inner fan with coverage 1 and a ring of one pixel that falls to
  0, without overlapping triangles. Ganesh's `ganesh/geometry/GrAAConvexTessellator.cpp` (1153
  lines, which depend only on core Skia and `GrPathUtils`) is the model.

**Decisions the prototype settles.**

- `drawMesh` or `drawVertices` as the carrier. ADR 0005 names the difference.
- How device-space vertices reach Graphite, which multiplies positions with the canvas matrix
  (`render/MeshRenderStep.cpp:86-92`). Either the library maps them back with the inverse matrix, or
  it resets the canvas matrix for the draw and passes local coordinates as a varying.

**Done when** the convex scenes are at or below Ganesh's error with a sample count of 4, each
forwarding case has a test, and the frame time of a scene with 500 convex paths is recorded against
the same scene on the CPU mask atlas.

## Phase 4: strokes, ellipses, and dashes

**Goal.** Level 2 for hairlines, strokes below one pixel, stroked ellipses, strokes with elliptical
corners, and dashes.

**Work.**

- A stroke tessellator that puts a coverage ramp on both sides of the stroke, with joins and caps.
- Hairlines and strokes below one pixel are drawn one pixel wide with the coverage scaled by the
  width, as `ganesh/ops/AAHairLinePathRenderer.cpp:829-833` does.
- Stroked ellipses and rounded rects with elliptical corners go through the same tessellator.
- Dashes are applied on the CPU first, and each dash is then a stroke.

**Decision the phase settles.** What happens where a stroke overlaps itself. A mesh blends
overlapping triangles twice (`render/MeshRenderStep.cpp:48-49`). Ganesh's hairline renderer does the
same at joins, so translucent hairlines show darker joins there too. The alternative is a
tessellator that never overlaps, which is more work.

**Done when** the stroke, ellipse, and dash scenes are at or below Ganesh's error with a sample
count of 4.

## Phase 5, conditional: coverage per pixel in the mesh shader

**Condition.** Phase 3 or 4 leaves a scene with curves above Ganesh's error, because curves are
flattened to line segments.

**Work.** Further mesh specifications whose fragment programs evaluate an ellipse or a quadratic
edge per pixel, with the gradient passed as varyings. `ganesh/ops/GrOvalOpFactory.cpp:862-892` and
`ganesh/ops/AAConvexPathRenderer.cpp:692-706` are the models.

**Done when** the scenes that triggered the phase are at or below Ganesh's error.

## Phase 6: draws that originate in C++

**Goal.** SVG, Skottie, paragraph decorations, and pictures reach the mesh seam.

**Work.** The forwarding canvas of ADR 0005, "Draws that originate in C++": a subclass of
`SkNWayCanvas` in `skia-bindings/src` and its wrapper in `skia-safe`.

**Done when** an SVG scene and a Skottie scene, drawn through the forwarding canvas with a sample
count of 4, show the same errors as the same shapes drawn from Rust.

**Level 2 is reached here** for every row that the matrix assigns to a phase.

## Phase 7, conditional: callback inside Graphite

**Condition.** Draws that the mesh seam forwards matter in practice. The cases are blend modes
outside the seven that treat coverage as alpha, paints with colour, mask, or image filters, and
applications that cannot wrap their canvas.

**Work.** The deferred option of ADR 0005: one render step that outputs real coverage and a callback
that returns the triangles. The tessellators of phases 3 and 4 are reused unchanged.

**Done when** the suite's scenes pass with every blend mode and without the forwarding canvas.

## What the plan leaves different from Ganesh

- **Concave fills are not anti-aliased in a shader.** Ganesh triangulates them only up to 10 verbs
  and otherwise uses an atlas or a CPU mask. Graphite's CPU mask atlas matches the CPU rasterizer.
- **Clips keep one analytic slot.** Further clips become a CPU mask with a sample count of 1 and
  MSAA draws otherwise. More analytic clip shapes would multiply Graphite's pipelines (ADR 0005).
- **With MSAA on, concave paths and path clips keep five coverage levels.** Ganesh's MSAA atlas has
  the same five levels for concave paths, but its clips are analytic or CPU masks.

## Risks

- **The defects are derived, not rendered.** The 60% figure for thin quads and the 1.41 px ramp for
  clips follow from the formulas. Phase 0 confirms or refutes them.
- **Draw calls.** Every mesh has its own uniform block, and Graphite's Dawn backend has no storage
  buffers on OpenGL and Vulkan (`dawn/DawnCaps.cpp:363-367`), so many small meshes may not batch.
  Phase 3 measures it.
- **Pipelines.** Each mesh specification adds one pipeline per paint key, compiled at first use.
- **Regeneration.** The command sequence for the generated SkSL was read from `BUILD.gn` and not
  run.
- **Upstream changes.** Graphite's mesh path and the files of the two patches can change at any
  milestone. The suite of phase 0 is the check after each milestone update.
