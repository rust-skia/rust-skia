//! A grid of tiles, each of which draws with one group of Skia features, so that one frame makes
//! Graphite create the pipelines and shaders for most of its render steps, paint shaders, color
//! filters, blenders, image filters, mask filters, text, and clips.
//!
//! A tile that renders wrong, or not at all, points to the feature that fails on the current
//! backend. Each tile's `checks` text says what it draws with and what a failure looks like, and
//! the page shows that text when the pointer is over the tile. Shader and pipeline errors also show
//! in the browser console.

use skia_safe::canvas::{PointMode, SaveLayerRec};
use skia_safe::gpu::graphite::Recorder;
use skia_safe::image::RequiredProperties;
use skia_safe::paint::{Cap, Join};
use skia_safe::runtime_effect::ChildPtr;
use skia_safe::utils::shadow_utils::{self, ShadowFlags};
use skia_safe::vertices::VertexMode;
use skia_safe::{
    BlendMode, BlurStyle, Canvas, ClipOp, Color, Color4f, ColorChannel, ColorSpace, CubicResampler,
    Data, FilterMode, Font, FontMgr, Image, ImageFilter, MaskFilter, Matrix, MipmapMode, Paint,
    PaintStyle, PathBuilder, PathEffect, PathFillType, Picture, PictureRecorder, Point, Point3,
    RRect, RSXform, Rect, RuntimeEffect, SamplingOptions, Shader, TileMode, Typeface, Vector,
    Vertices, color_filters, gradient_shader, image_filters, shaders,
};

/// The size of one tile, its label included.
const TILE: (f32, f32) = (240.0, 180.0);
/// The area of a tile that its drawing uses, after a margin of 10.
pub const AREA: (f32, f32) = (220.0, 140.0);
const COLUMNS: usize = 5;

const ROBOTO: &[u8] = include_bytes!("../../skia-bindings/skia/resources/fonts/Roboto-Regular.ttf");
const PNG: &[u8] = include_bytes!("../../skia-bindings/skia/resources/images/color_wheel.png");
const JPEG: &[u8] =
    include_bytes!("../../skia-bindings/skia/resources/images/cropped_mandrill.jpg");
#[cfg(feature = "full")]
const WOFF2: &[u8] = include_bytes!("../../skia-bindings/skia/resources/fonts/SpiderSymbol.woff2");
#[cfg(feature = "full")]
const WEBP: &[u8] = include_bytes!("../../skia-bindings/skia/resources/images/color_wheel.webp");

/// What the tiles draw with: a font for the labels and text, and images. For Graphite, the images
/// are uploaded to the GPU with mipmaps, because Graphite draws no raster image without an image
/// provider. A CPU canvas draws the decoded images as they are.
pub struct Resources {
    typeface: Option<Typeface>,
    png: Option<Image>,
    jpeg: Option<Image>,
    picture: Option<Picture>,
    /// What decoding the damaged images, writing a PDF, and decoding a WOFF2 font returned, one
    /// line each.
    codec_results: Vec<String>,
    damaged_font: Option<Typeface>,
    #[cfg(feature = "full")]
    webp: Option<Image>,
    #[cfg(feature = "full")]
    pub modules: crate::modules::Resources,
}

impl Resources {
    /// Loads the resources for Graphite's `recorder`, or for a CPU canvas if it is `None`.
    pub fn load(mut recorder: Option<&mut Recorder>) -> Self {
        let typeface = FontMgr::new().new_from_data(Data::new_copy(ROBOTO), None);
        if typeface.is_none() {
            web_sys::console::error_1(&"gallery: the font did not load, text is missing".into());
        }
        let png = Image::from_encoded(Data::new_copy(PNG));
        let jpeg = Image::from_encoded(Data::new_copy(JPEG));
        let mut upload = |image: Option<Image>| {
            let Some(recorder) = recorder.as_deref_mut() else {
                return image;
            };
            let texture =
                recorder.texture_from_image(&image?, RequiredProperties { mipmapped: true });
            if texture.is_none() {
                web_sys::console::error_1(&"gallery: an image did not upload".into());
            }
            texture
        };
        let png = upload(png);
        let jpeg = upload(jpeg);
        #[cfg(feature = "full")]
        let webp = upload(Image::from_encoded(Data::new_copy(WEBP)));
        Self {
            #[cfg(feature = "full")]
            modules: crate::modules::Resources::load(typeface.as_ref()),
            typeface,
            png,
            jpeg,
            picture: record_picture(),
            codec_results: codec_results(),
            damaged_font: damaged_font(),
            #[cfg(feature = "full")]
            webp,
        }
    }

    fn font(&self, size: f32) -> Option<Font> {
        self.typeface
            .clone()
            .map(|typeface| Font::from_typeface(typeface, size))
    }
}

type Draw = fn(&Canvas, &Resources, f32);

/// One tile of the gallery.
struct Tile {
    /// The label drawn in the tile.
    name: &'static str,
    /// What the tile shows to work when it renders right: the Skia features it draws with, the
    /// Graphite paths they take, and what a failure looks like. The page shows it on hover.
    checks: &'static str,
    draw: Draw,
}

const TILES: &[Tile] = &[
    Tile {
        name: "rects, AA and non-AA",
        checks: "Rectangle fills with and without anti-aliasing, on whole and fractional pixel \
            edges, and rotating. Graphite draws them as instanced analytic quads, so this checks \
            per-instance vertex data and the per-edge coverage in the fragment shader. Wrong: \
            missing rectangles, or soft edges on the aliased ones.",
        draw: rects,
    },
    Tile {
        name: "rrects, circles, ovals",
        checks: "Rounded rectangles with equal and different corner radii, a ring between two \
            rrects, circles and ovals, filled and stroked. These take Graphite's analytic rrect \
            render step, whose shader computes the corner coverage. Wrong: square corners, \
            jagged curves, or a filled ring.",
        draw: rrects,
    },
    Tile {
        name: "strokes, caps, joins",
        checks: "Butt, round and square caps, miter, round and bevel joins, a stroked rect, and \
            stroke-and-fill. Lines and polylines go through Graphite's stroke tessellation, which \
            expands the stroke in the vertex shader. Wrong: all caps or joins looking the same, \
            or gaps at the corners.",
        draw: strokes,
    },
    Tile {
        name: "filled paths",
        checks: "Paths with the winding and the even-odd fill rule, cubics, quads, conics, and a \
            path with a hole. Graphite fills larger paths with stencil-then-cover, where tessellated \
            wedges or curves write the stencil buffer and a cover pass fills it, and smaller ones \
            from a coverage mask atlas. This checks the \
            depth-stencil attachment, the stencil state, and the tessellation shaders, which use \
            `ldexp`. Wrong: a filled star center, no hole, or missing shapes.",
        draw: filled_paths,
    },
    Tile {
        name: "stroked curves",
        checks: "A wide animated cubic stroke with round caps, quads and a conic with round joins, \
            and a thin stroked star. Curved strokes are subdivided in the vertex shader by the \
            number of segments that Wang's formula gives. Wrong: polygonal or broken curves.",
        draw: stroked_curves,
    },
    Tile {
        name: "dashes, hairlines",
        checks: "Dash path effects, which Skia applies on the CPU before drawing, a dotted line \
            from zero-length dashes with round caps, and hairlines of width 0. Hairlines are one \
            pixel wide at any scale. Wrong: solid lines, no dots, or thick or missing hairlines.",
        draw: dashes,
    },
    Tile {
        name: "linear gradients",
        checks: "Linear gradients with 2 and 7 colors in each tile mode (clamp, repeat, mirror, \
            decal), hard stops, and 20 colors. Graphite has separate shader code for gradients \
            of up to 4 and 8 stops, and stores more stops in a buffer or texture. Wrong: wrong \
            colors outside the gradient's ends, soft hard stops, or a gray last bar.",
        draw: linear_gradients,
    },
    Tile {
        name: "radial, sweep, conical",
        checks: "A radial, a rotating sweep, and two-point conical gradients, also in repeat and \
            mirror mode. Each kind has its own snippet in Graphite's shader generator. Wrong: \
            missing or flat-colored shapes.",
        draw: other_gradients,
    },
    Tile {
        name: "image sampling",
        checks: "One image enlarged with nearest, linear and cubic sampling, shrunk without and \
            with mipmaps, and a decoded JPEG. This checks texture upload, samplers, and mipmap \
            generation. Wrong: no images, the same look for all three filters, or aliasing on \
            the mipmapped one.",
        draw: image_sampling,
    },
    Tile {
        name: "image shader, nine-patch",
        checks: "A rotating image shader with repeat and mirror tiling, a nine-patch that \
            stretches only the center, and a decal-tiled image. Tiling that the sampler cannot do \
            runs in the shader. Wrong: a smeared edge instead of tiles, or stretched corners.",
        draw: image_shader,
    },
    Tile {
        name: "blend modes",
        checks: "All 29 blend modes, each in a layer of its own. The coefficient modes map to \
            fixed-function blending. The advanced ones (overlay to luminosity) need the \
            destination color in the shader, which Graphite gets by copying the target into a \
            texture. Wrong: the last 15 cells looking like plain src-over, or missing cells.",
        draw: blend_modes,
    },
    Tile {
        name: "color filters",
        checks: "An image unfiltered and with a grayscale matrix, a multiply blend filter, a \
            table that inverts, an HSLA matrix, lighting, linear-to-sRGB gamma, and a composed \
            filter. Each is a fragment shader snippet. Wrong: cells that look like the first.",
        draw: color_filters_tile,
    },
    Tile {
        name: "image filters",
        checks: "Blur, drop shadow, dilate, a color filter over an offset, a displacement map \
            driven by noise, and erode. Graphite renders each into intermediate textures in \
            separate passes. Wrong: plain stars, or stars cut off at their bounds.",
        draw: image_filters_tile,
    },
    Tile {
        name: "blur mask filters",
        checks: "Normal, solid, outer and inner blur on rrects, circles and stars. Rrects and \
            circles use Graphite's analytic blur step, paths a blurred coverage mask. Wrong: \
            sharp shapes, or all four columns alike.",
        draw: mask_filters,
    },
    Tile {
        name: "shadows",
        checks: "Ambient and spot shadows of an opaque and a transparent occluder at animated \
            heights, and of a star. Skia draws them as analytic blurs or as tessellated geometry \
            with the falloff in its vertex colors. Wrong: no shadows, or hard-edged ones.",
        draw: shadows,
    },
    Tile {
        name: "text",
        checks: "Text at 9, 14 and 22 px, glyphs filled with a gradient and stroked, rotated and \
            scaled text, and a 300 px glyph. Small glyphs come from a glyph atlas texture, large \
            ones are drawn as paths or distance fields. Wrong: boxes, garbled glyphs, or missing \
            text.",
        draw: text,
    },
    Tile {
        name: "runtime shader",
        checks: "An SkSL shader with a uniform and a child image shader, compiled at run time. \
            Skia translates it to WGSL, which `wgpu` compiles (to GLSL on WebGL2). Wrong: an \
            empty tile, and an error in the console.",
        draw: runtime_shader,
    },
    Tile {
        name: "runtime blender, filter",
        checks: "An SkSL blender, which needs the destination color like the advanced blend \
            modes, and an SkSL color filter that rotates the channels of an image. Wrong: the \
            orange rectangle drawn plain, or the image in its original colors.",
        draw: runtime_blender,
    },
    Tile {
        name: "noise",
        checks: "Fractal noise and turbulence with stitching. Perlin noise samples permutation \
            and noise textures that Skia creates. Wrong: flat or blocky fills.",
        draw: noise,
    },
    Tile {
        name: "clips",
        checks: "Anti-aliased clips to an rrect and a star, a difference clip, a rotating rect \
            clip intersected with an aliased path clip, and six stacked difference clips. \
            Graphite clips analytically, with depth, or with a coverage mask, depending on the \
            shape. Wrong: unclipped gradients, or jagged clip edges.",
        draw: clips,
    },
    Tile {
        name: "layers, backdrop",
        checks: "A layer at 50 % opacity, a layer blended with multiply, and a backdrop blur over \
            an image. Layers render into textures, and the backdrop filter reads the target, \
            which must allow copying. Wrong: opaque overlapping circles, or no frosted glass.",
        draw: layers,
    },
    Tile {
        name: "vertices, patch, atlas",
        checks: "Triangle strips with vertex colors, indexed triangles textured with an image, \
            a Coons patch, and four atlas sprites. Indexed draws use a base vertex, which the \
            shim emulates on WebGL2 by binding the vertex buffers at an offset. Wrong: missing \
            or scrambled triangles.",
        draw: vertices,
    },
    Tile {
        name: "pictures",
        checks: "A recorded picture played back as is, scaled, with alpha, and as a rotating \
            picture shader. The picture shader renders the picture into a texture first. Wrong: \
            missing copies or an empty rrect.",
        draw: pictures,
    },
    Tile {
        name: "points, arcs",
        checks: "Points, line segments and a polygon from `draw_points`, and filled, stroked and \
            wedge arcs with an animated sweep. Wrong: missing dots, or arcs as full ovals.",
        draw: points_and_arcs,
    },
    Tile {
        name: "perspective",
        checks: "An image, an rrect, a circle, a path and text under an animated perspective \
            matrix. Analytic render steps must fall back to steps that handle perspective. \
            Wrong: shapes without perspective, or missing shapes.",
        draw: perspective,
    },
    Tile {
        name: "thin and tiny shapes",
        checks: "Rects from 0.1 to 1.9 px wide, circles from 0.25 px radius, an aliased and an \
            anti-aliased star, and shapes far larger than the canvas. This checks coverage of \
            subpixel geometry and precision at large coordinates. Wrong: thin rects of equal \
            weight, missing dots, or a broken green bar or blue disc.",
        draw: thin_shapes,
    },
    Tile {
        name: "color spaces, dither",
        checks: "A dark gradient without and with dithering, one color given in sRGB and in \
            linear sRGB, and a gradient interpolated in OKLab. Wrong: visible banding in the \
            dithered bar, equal color squares, or a dull red-to-blue middle.",
        draw: color_spaces,
    },
    Tile {
        name: "codecs, bad input",
        checks: "Damaged copies of the PNG, the JPEG and, with the feature `full`, a WebP, \
            decoded once when the page loads, and a font with damaged tables. It also writes a \
            one-page PDF, and with `full` decodes a WOFF2 font. libpng, libjpeg-turbo \
            and FreeType recover from bad input with `setjmp` and `longjmp`, which unwind with \
            WebAssembly's exception handling. The tile shows what each decoder returned, the \
            damaged font, and the WebP image at the top right. Wrong: no tiles at all, because \
            the module aborted while loading.",
        draw: codecs,
    },
    #[cfg(feature = "full")]
    Tile {
        name: "paragraph (textlayout)",
        checks: "A justified paragraph with colored, wavy-underlined, highlighted and \
            letter-spaced runs, cut off after three lines with an ellipsis, and a right-to-left \
            line that reads \"2. desrever .1\". ICU breaks the lines and resolves the bidi \
            override, HarfBuzz shapes the runs. Wrong: no text, unwrapped text, or the green line \
            in its logical order.",
        draw: crate::modules::paragraph,
    },
    #[cfg(feature = "full")]
    Tile {
        name: "SVG",
        checks: "An SVG document: a rounded rect with a gradient, a dashed circle, a rotated \
            translucent star, and text in the gallery's font. Wrong: a missing shape, or no text, \
            which means the SVG module did not find the font.",
        draw: crate::modules::svg,
    },
    #[cfg(feature = "full")]
    Tile {
        name: "Skottie",
        checks: "A Lottie animation from Skia's resources, played by Skottie: repeated, rotating \
            shapes. Wrong: an empty tile, or a still frame.",
        draw: crate::modules::skottie,
    },
    Tile {
        name: "animated icon",
        checks: "The rust-skia icon, animated: many paths, strokes and gradients transformed \
            every frame, as an app would draw. Wrong: anything that differs from the native \
            icon.",
        draw: icon,
    },
];

/// The canvas size that fits all tiles.
pub fn size() -> (u32, u32) {
    let rows = TILES.len().div_ceil(COLUMNS);
    (
        (TILE.0 * COLUMNS as f32) as u32,
        (TILE.1 * rows as f32) as u32,
    )
}

/// The size of one tile in pixels.
pub fn tile_size() -> (u32, u32) {
    (TILE.0 as u32, TILE.1 as u32)
}

/// The bounds of each tile in the canvas, with its name and what it checks.
pub fn tiles() -> impl Iterator<Item = (Rect, &'static str, &'static str)> {
    TILES.iter().enumerate().map(|(i, tile)| {
        (
            Rect::from_point_and_size(origin(i), TILE),
            tile.name,
            tile.checks,
        )
    })
}

/// The top-left corner of tile `i`.
fn origin(i: usize) -> Point {
    Point::new((i % COLUMNS) as f32 * TILE.0, (i / COLUMNS) as f32 * TILE.1)
}

pub fn draw(canvas: &Canvas, resources: &Resources, seconds: f32) {
    canvas.clear(Color::WHITE);
    let label_font = resources.font(13.0);
    for (i, tile) in TILES.iter().enumerate() {
        canvas.save();
        canvas.translate(origin(i));
        draw_framed(canvas, tile, label_font.as_ref(), resources, seconds);
        canvas.restore();
    }
}

/// Draws tile number `tile` alone, in its place in the gallery, as `draw` draws it there. The rest
/// of the canvas keeps what it had.
pub fn draw_tile(canvas: &Canvas, resources: &Resources, tile: usize, seconds: f32) {
    canvas.save();
    canvas.translate(origin(tile));
    canvas.clip_rect(Rect::from_wh(TILE.0, TILE.1), None, None);
    canvas.clear(Color::WHITE);
    draw_framed(
        canvas,
        &TILES[tile],
        resources.font(13.0).as_ref(),
        resources,
        seconds,
    );
    canvas.restore();
}

/// Draws `tile` with its frame and label, clipped to its bounds.
fn draw_framed(
    canvas: &Canvas,
    tile: &Tile,
    label_font: Option<&Font>,
    resources: &Resources,
    seconds: f32,
) {
    let mut frame = Paint::default();
    frame
        .set_style(PaintStyle::Stroke)
        .set_color(Color::LIGHT_GRAY);
    let bounds = Rect::from_wh(TILE.0, TILE.1);
    canvas.draw_rect(bounds.with_inset((0.5, 0.5)), &frame);
    if let Some(font) = label_font {
        canvas.draw_str(tile.name, (10.0, TILE.1 - 12.0), font, &Paint::default());
    }
    canvas.clip_rect(bounds, None, None);
    canvas.translate((10.0, 10.0));
    (tile.draw)(canvas, resources, seconds);
}

fn paint(color: Color) -> Paint {
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(color);
    paint
}

fn stroke(color: Color, width: f32) -> Paint {
    let mut paint = paint(color);
    paint.set_style(PaintStyle::Stroke).set_stroke_width(width);
    paint
}

const BLUE: Color = Color::new(0xff_33_66_cc);
const RED: Color = Color::new(0xff_dd_33_33);
const GREEN: Color = Color::new(0xff_33_aa_55);
const ORANGE: Color = Color::new(0xff_ee_99_22);
const RAINBOW: [Color; 7] = [
    Color::RED,
    Color::new(0xff_ff_99_00),
    Color::YELLOW,
    Color::GREEN,
    Color::CYAN,
    Color::BLUE,
    Color::MAGENTA,
];

fn star(center: Point, outer: f32, inner: f32, points: usize) -> PathBuilder {
    let mut builder = PathBuilder::new();
    for i in 0..points * 2 {
        let radius = if i % 2 == 0 { outer } else { inner };
        let angle = i as f32 * std::f32::consts::PI / points as f32 - std::f32::consts::FRAC_PI_2;
        let point = center + Vector::new(angle.cos() * radius, angle.sin() * radius);
        if i == 0 {
            builder.move_to(point);
        } else {
            builder.line_to(point);
        }
    }
    builder.close();
    builder
}

fn rects(canvas: &Canvas, _: &Resources, seconds: f32) {
    let mut p = paint(BLUE);
    canvas.draw_rect(Rect::from_xywh(0.0, 0.0, 60.0, 40.0), &p);
    canvas.draw_rect(Rect::from_xywh(0.5, 55.25, 60.3, 30.7), &p);
    p.set_anti_alias(false);
    canvas.draw_rect(Rect::from_xywh(70.0, 0.0, 60.0, 40.0), &p);
    canvas.draw_rect(Rect::from_xywh(70.5, 55.25, 60.3, 30.7), &p);
    p.set_anti_alias(true).set_color(RED);
    canvas.save();
    canvas.translate((180.0, 45.0));
    canvas.rotate(seconds * 30.0, None);
    canvas.draw_rect(Rect::from_xywh(-25.0, -25.0, 50.0, 50.0), &p);
    canvas.restore();
    canvas.draw_irect(skia_safe::IRect::from_xywh(0, 100, 220, 30), &paint(GREEN));
}

fn rrects(canvas: &Canvas, _: &Resources, _: f32) {
    let rect = Rect::from_xywh(0.0, 0.0, 70.0, 50.0);
    canvas.draw_rrect(RRect::new_rect_xy(rect, 12.0, 12.0), &paint(BLUE));
    let radii = [
        Vector::new(0.0, 0.0),
        Vector::new(20.0, 10.0),
        Vector::new(5.0, 25.0),
        Vector::new(15.0, 15.0),
    ];
    canvas.draw_rrect(
        RRect::new_rect_radii(rect.with_offset((75.0, 0.0)), &radii),
        &paint(RED),
    );
    canvas.draw_drrect(
        RRect::new_rect_xy(rect.with_offset((150.0, 0.0)), 10.0, 10.0),
        RRect::new_rect_xy(
            rect.with_offset((150.0, 0.0)).with_inset((12.0, 12.0)),
            6.0,
            6.0,
        ),
        &paint(GREEN),
    );
    canvas.draw_circle((30.0, 95.0), 30.0, &paint(ORANGE));
    canvas.draw_circle((95.0, 95.0), 25.0, &stroke(BLUE, 6.0));
    canvas.draw_oval(Rect::from_xywh(130.0, 70.0, 90.0, 50.0), &paint(RED));
    canvas.draw_oval(
        Rect::from_xywh(145.0, 80.0, 60.0, 30.0),
        &stroke(Color::BLACK, 1.0),
    );
}

fn strokes(canvas: &Canvas, _: &Resources, _: f32) {
    for (i, cap) in [Cap::Butt, Cap::Round, Cap::Square].into_iter().enumerate() {
        let mut p = stroke(BLUE, 10.0);
        p.set_stroke_cap(cap);
        let y = 10.0 + i as f32 * 20.0;
        canvas.draw_line((10.0, y), (90.0, y), &p);
    }
    for (i, join) in [Join::Miter, Join::Round, Join::Bevel]
        .into_iter()
        .enumerate()
    {
        let mut p = stroke(RED, 8.0);
        p.set_stroke_join(join);
        let x = 110.0 + i as f32 * 38.0;
        let mut builder = PathBuilder::new();
        builder
            .move_to((x, 50.0))
            .line_to((x + 15.0, 5.0))
            .line_to((x + 30.0, 50.0));
        canvas.draw_path(&builder.detach(), &p);
    }
    canvas.draw_rect(Rect::from_xywh(10.0, 75.0, 80.0, 50.0), &stroke(GREEN, 6.0));
    let mut fill_and_stroke = paint(ORANGE);
    fill_and_stroke
        .set_style(PaintStyle::StrokeAndFill)
        .set_stroke_width(8.0);
    canvas.draw_rrect(
        RRect::new_rect_xy(Rect::from_xywh(110.0, 75.0, 100.0, 50.0), 10.0, 10.0),
        &fill_and_stroke,
    );
}

fn filled_paths(canvas: &Canvas, _: &Resources, _: f32) {
    let mut winding = star(Point::new(35.0, 40.0), 35.0, 14.0, 5);
    canvas.draw_path(&winding.detach(), &paint(BLUE));

    let mut even_odd = PathBuilder::new();
    for i in 0..5 {
        let angle = i as f32 * 4.0 * std::f32::consts::PI / 5.0 - std::f32::consts::FRAC_PI_2;
        let point = (110.0 + angle.cos() * 35.0, 40.0 + angle.sin() * 35.0);
        if i == 0 {
            even_odd.move_to(point);
        } else {
            even_odd.line_to(point);
        }
    }
    even_odd.close().set_fill_type(PathFillType::EvenOdd);
    canvas.draw_path(&even_odd.detach(), &paint(RED));

    let mut curves = PathBuilder::new();
    curves
        .move_to((150.0, 70.0))
        .cubic_to((150.0, 0.0), (220.0, 0.0), (210.0, 60.0))
        .quad_to((180.0, 90.0), (150.0, 70.0))
        .close();
    canvas.draw_path(&curves.detach(), &paint(GREEN));

    let mut with_hole = PathBuilder::new();
    with_hole
        .add_rect(Rect::from_xywh(0.0, 85.0, 120.0, 50.0), None, None)
        .add_circle((60.0, 110.0), 18.0, None)
        .set_fill_type(PathFillType::EvenOdd);
    canvas.draw_path(&with_hole.detach(), &paint(ORANGE));

    let mut conic = PathBuilder::new();
    conic
        .move_to((140.0, 135.0))
        .conic_to((140.0, 85.0), (190.0, 85.0), 0.707)
        .conic_to((220.0, 85.0), (220.0, 135.0), 3.0)
        .close();
    canvas.draw_path(&conic.detach(), &paint(BLUE));
}

fn stroked_curves(canvas: &Canvas, _: &Resources, seconds: f32) {
    let wave = (seconds * 2.0).sin() * 30.0;
    let mut builder = PathBuilder::new();
    builder.move_to((10.0, 40.0)).cubic_to(
        (60.0, -20.0 + wave),
        (120.0, 100.0 - wave),
        (210.0, 20.0),
    );
    let mut p = stroke(BLUE, 10.0);
    p.set_stroke_cap(Cap::Round);
    canvas.draw_path(&builder.detach(), &p);

    let mut quads = PathBuilder::new();
    quads
        .move_to((10.0, 100.0))
        .quad_to((50.0, 60.0), (90.0, 100.0))
        .quad_to((130.0, 140.0), (170.0, 100.0))
        .conic_to((200.0, 70.0), (215.0, 120.0), 2.0);
    let mut p = stroke(RED, 6.0);
    p.set_stroke_join(Join::Round);
    canvas.draw_path(&quads.detach(), &p);
    canvas.draw_path(
        &star(Point::new(180.0, 85.0), 25.0, 10.0, 7).detach(),
        &stroke(GREEN, 3.0),
    );
}

fn dashes(canvas: &Canvas, _: &Resources, seconds: f32) {
    let mut p = stroke(BLUE, 4.0);
    p.set_path_effect(PathEffect::dash(&[12.0, 6.0], seconds * 20.0));
    canvas.draw_line((10.0, 15.0), (210.0, 15.0), &p);
    canvas.draw_circle((50.0, 75.0), 40.0, &p);
    let mut dotted = stroke(RED, 6.0);
    dotted
        .set_stroke_cap(Cap::Round)
        .set_path_effect(PathEffect::dash(&[0.0, 12.0], 0.0));
    canvas.draw_line((110.0, 40.0), (210.0, 40.0), &dotted);
    let hairline = stroke(Color::BLACK, 0.0);
    for i in 0..8 {
        let x = 110.0 + i as f32 * 13.0;
        canvas.draw_line((x, 55.0), (x + 20.0, 135.0), &hairline);
    }
    canvas.draw_circle((165.0, 95.0), 30.0, &stroke(GREEN, 0.0));
}

fn linear_gradients(canvas: &Canvas, _: &Resources, _: f32) {
    let two = [BLUE, RED];
    let modes = [
        TileMode::Clamp,
        TileMode::Repeat,
        TileMode::Mirror,
        TileMode::Decal,
    ];
    for (i, mode) in modes.into_iter().enumerate() {
        let rect = Rect::from_xywh(i as f32 * 55.0, 0.0, 50.0, 60.0);
        let colors: &[Color] = if i % 2 == 0 { &two } else { &RAINBOW };
        let shader = Shader::linear_gradient(
            (
                Point::new(rect.left + 15.0, 0.0),
                Point::new(rect.right - 15.0, 0.0),
            ),
            colors,
            None,
            mode,
            None,
            None,
        );
        let mut p = paint(Color::BLACK);
        p.set_shader(shader);
        canvas.draw_rect(rect, &p);
    }
    let hard_stops = Shader::linear_gradient(
        ((0.0, 0.0), (220.0, 0.0)),
        &[BLUE, BLUE, ORANGE, ORANGE, GREEN, GREEN][..],
        &[0.0, 0.33, 0.33, 0.66, 0.66, 1.0][..],
        TileMode::Clamp,
        None,
        None,
    );
    let mut p = paint(Color::BLACK);
    p.set_shader(hard_stops);
    canvas.draw_rect(Rect::from_xywh(0.0, 70.0, 220.0, 25.0), &p);
    let many: Vec<Color> = (0..20)
        .map(|i| {
            if i % 2 == 0 {
                Color::BLACK
            } else {
                Color::WHITE
            }
        })
        .collect();
    let mut p = paint(Color::BLACK);
    p.set_shader(Shader::linear_gradient(
        ((0.0, 100.0), (220.0, 130.0)),
        &many[..],
        None,
        TileMode::Clamp,
        None,
        None,
    ));
    canvas.draw_rect(Rect::from_xywh(0.0, 100.0, 220.0, 30.0), &p);
}

fn other_gradients(canvas: &Canvas, _: &Resources, seconds: f32) {
    let mut p = paint(Color::BLACK);
    p.set_shader(Shader::radial_gradient(
        (35.0, 35.0),
        35.0,
        &RAINBOW[..],
        None,
        TileMode::Clamp,
        None,
        None,
    ));
    canvas.draw_circle((35.0, 35.0), 35.0, &p);
    p.set_shader(Shader::sweep_gradient(
        (110.0, 35.0),
        &RAINBOW[..],
        None,
        TileMode::Clamp,
        (seconds * 40.0 % 360.0, seconds * 40.0 % 360.0 + 360.0),
        None,
        None,
    ));
    canvas.draw_circle((110.0, 35.0), 35.0, &p);
    p.set_shader(Shader::two_point_conical_gradient(
        (165.0, 20.0),
        5.0,
        (185.0, 40.0),
        35.0,
        &[Color::WHITE, BLUE, Color::BLACK][..],
        None,
        TileMode::Clamp,
        None,
        None,
    ));
    canvas.draw_rect(Rect::from_xywh(150.0, 0.0, 70.0, 70.0), &p);
    p.set_shader(Shader::radial_gradient(
        (40.0, 105.0),
        12.0,
        &[RED, Color::WHITE][..],
        None,
        TileMode::Repeat,
        None,
        None,
    ));
    canvas.draw_rect(Rect::from_xywh(0.0, 80.0, 100.0, 55.0), &p);
    p.set_shader(Shader::two_point_conical_gradient(
        (130.0, 105.0),
        25.0,
        (190.0, 105.0),
        10.0,
        &[GREEN, ORANGE][..],
        None,
        TileMode::Mirror,
        None,
        None,
    ));
    canvas.draw_rect(Rect::from_xywh(110.0, 80.0, 110.0, 55.0), &p);
}

fn image_sampling(canvas: &Canvas, resources: &Resources, _: f32) {
    let Some(image) = &resources.png else { return };
    let small = Rect::from_xywh(0.0, 0.0, 16.0, 16.0);
    let p = Paint::default();
    let samplings: [SamplingOptions; 3] = [
        SamplingOptions::new(FilterMode::Nearest, MipmapMode::None),
        SamplingOptions::new(FilterMode::Linear, MipmapMode::None),
        CubicResampler::mitchell().into(),
    ];
    for (i, sampling) in samplings.into_iter().enumerate() {
        let dst = Rect::from_xywh(i as f32 * 74.0, 0.0, 70.0, 70.0);
        let src = small.with_offset((image.width() as f32 / 2.0, image.height() as f32 / 2.0));
        canvas.draw_image_rect_with_sampling_options(
            image,
            Some((&src, skia_safe::canvas::SrcRectConstraint::Strict)),
            dst,
            sampling,
            &p,
        );
    }
    for (i, mipmap) in [MipmapMode::None, MipmapMode::Linear]
        .into_iter()
        .enumerate()
    {
        canvas.draw_image_rect_with_sampling_options(
            image,
            None,
            Rect::from_xywh(i as f32 * 60.0, 80.0, 50.0, 50.0),
            SamplingOptions::new(FilterMode::Linear, mipmap),
            &p,
        );
    }
    if let Some(jpeg) = &resources.jpeg {
        canvas.draw_image_rect(jpeg, None, Rect::from_xywh(130.0, 75.0, 90.0, 60.0), &p);
    }
}

fn image_shader(canvas: &Canvas, resources: &Resources, seconds: f32) {
    let Some(image) = &resources.jpeg else { return };
    let matrix = Matrix::scale((0.2, 0.2));
    let mut p = paint(Color::BLACK);
    p.set_shader(image.to_shader(
        (TileMode::Repeat, TileMode::Mirror),
        SamplingOptions::new(FilterMode::Linear, MipmapMode::None),
        &matrix,
    ));
    canvas.save();
    canvas.translate((50.0, 50.0));
    canvas.rotate(seconds * 10.0, None);
    canvas.draw_circle((0.0, 0.0), 50.0, &p);
    canvas.restore();
    if let Some(png) = &resources.png {
        let (w, h) = (png.width(), png.height());
        canvas.draw_image_nine(
            png,
            skia_safe::IRect::from_xywh(w / 3, h / 3, w / 3, h / 3),
            Rect::from_xywh(110.0, 0.0, 110.0, 135.0),
            FilterMode::Linear,
            None,
        );
        let mut decal = paint(Color::BLACK);
        decal.set_shader(png.to_shader(
            (TileMode::Decal, TileMode::Clamp),
            SamplingOptions::default(),
            &Matrix::scale((0.15, 0.15)),
        ));
        canvas.draw_rect(Rect::from_xywh(0.0, 105.0, 100.0, 30.0), &decal);
    }
}

const BLEND_MODES: [BlendMode; 29] = [
    BlendMode::Clear,
    BlendMode::Src,
    BlendMode::Dst,
    BlendMode::SrcOver,
    BlendMode::DstOver,
    BlendMode::SrcIn,
    BlendMode::DstIn,
    BlendMode::SrcOut,
    BlendMode::DstOut,
    BlendMode::SrcATop,
    BlendMode::DstATop,
    BlendMode::Xor,
    BlendMode::Plus,
    BlendMode::Modulate,
    BlendMode::Screen,
    BlendMode::Overlay,
    BlendMode::Darken,
    BlendMode::Lighten,
    BlendMode::ColorDodge,
    BlendMode::ColorBurn,
    BlendMode::HardLight,
    BlendMode::SoftLight,
    BlendMode::Difference,
    BlendMode::Exclusion,
    BlendMode::Multiply,
    BlendMode::Hue,
    BlendMode::Saturation,
    BlendMode::Color,
    BlendMode::Luminosity,
];

fn blend_modes(canvas: &Canvas, _: &Resources, _: f32) {
    for (i, mode) in BLEND_MODES.into_iter().enumerate() {
        let cell = Rect::from_xywh((i % 8) as f32 * 27.5, (i / 8) as f32 * 35.0, 26.0, 33.0);
        canvas.save_layer(&SaveLayerRec::default().bounds(&cell));
        canvas.draw_circle(
            (cell.left + 10.0, cell.top + 12.0),
            10.0,
            &paint(Color::new(0xff_22_88_ee)),
        );
        let mut src = paint(Color::new(0xcc_ee_55_22));
        src.set_blend_mode(mode);
        canvas.draw_rect(
            Rect::from_xywh(cell.left + 8.0, cell.top + 10.0, 18.0, 22.0),
            &src,
        );
        canvas.restore();
    }
}

fn color_filters_tile(canvas: &Canvas, resources: &Resources, _: f32) {
    let Some(image) = &resources.png else { return };
    #[rustfmt::skip]
    let grayscale = [
        0.21, 0.72, 0.07, 0.0, 0.0,
        0.21, 0.72, 0.07, 0.0, 0.0,
        0.21, 0.72, 0.07, 0.0, 0.0,
        0.0,  0.0,  0.0,  1.0, 0.0,
    ];
    #[rustfmt::skip]
    let hue_shift = [
        1.0, 0.0, 0.0, 0.0, 0.3,
        0.0, 1.0, 0.0, 0.0, 0.0,
        0.0, 0.0, 1.0, 0.0, 0.0,
        0.0, 0.0, 0.0, 1.0, 0.0,
    ];
    let mut invert = [0u8; 256];
    for (i, v) in invert.iter_mut().enumerate() {
        *v = 255 - i as u8;
    }
    let filters = [
        None,
        Some(color_filters::matrix_row_major(&grayscale, None)),
        color_filters::blend(ORANGE, BlendMode::Multiply),
        color_filters::table(&invert),
        Some(color_filters::hsla_matrix(&hue_shift)),
        color_filters::lighting(Color::new(0xff_80_ff_80), Color::new(0xff_40_00_00)),
        Some(color_filters::linear_to_srgb_gamma()),
        color_filters::compose(
            color_filters::matrix_row_major(&grayscale, None),
            color_filters::blend(BLUE, BlendMode::Screen).unwrap(),
        ),
    ];
    for (i, filter) in filters.into_iter().enumerate() {
        let mut p = Paint::default();
        p.set_color_filter(filter);
        let dst = Rect::from_xywh((i % 4) as f32 * 55.0, (i / 4) as f32 * 70.0, 50.0, 50.0);
        canvas.draw_image_rect(image, None, dst, &p);
    }
}

fn image_filters_tile(canvas: &Canvas, _: &Resources, seconds: f32) {
    let filters: [Option<ImageFilter>; 6] = [
        image_filters::blur((3.0, 3.0), None, None, None),
        image_filters::drop_shadow(
            (4.0, 4.0),
            (2.0, 2.0),
            Color4f::from(Color::BLACK),
            None,
            None,
            None,
        ),
        image_filters::dilate((3.0, 3.0), None, None),
        image_filters::color_filter(
            color_filters::blend(GREEN, BlendMode::SrcIn).unwrap(),
            image_filters::offset((5.0, 5.0), None, None),
            None,
        ),
        image_filters::displacement_map(
            (ColorChannel::R, ColorChannel::G),
            10.0 + 5.0 * seconds.sin(),
            image_filters::shader(
                shaders::fractal_noise((0.05, 0.05), 2, 0.0, None).unwrap(),
                None,
            ),
            None,
            None,
        ),
        image_filters::erode((2.0, 2.0), None, None),
    ];
    for (i, filter) in filters.into_iter().enumerate() {
        let mut p = paint(if i % 2 == 0 { BLUE } else { RED });
        p.set_image_filter(filter);
        let x = (i % 3) as f32 * 75.0 + 10.0;
        let y = (i / 3) as f32 * 70.0 + 10.0;
        canvas.draw_path(
            &star(Point::new(x + 25.0, y + 25.0), 25.0, 10.0, 5).detach(),
            &p,
        );
    }
}

fn mask_filters(canvas: &Canvas, _: &Resources, _: f32) {
    let styles = [
        BlurStyle::Normal,
        BlurStyle::Solid,
        BlurStyle::Outer,
        BlurStyle::Inner,
    ];
    for (i, style) in styles.into_iter().enumerate() {
        let mut p = paint(BLUE);
        p.set_mask_filter(MaskFilter::blur(style, 4.0, None));
        let x = i as f32 * 55.0 + 5.0;
        canvas.draw_rrect(
            RRect::new_rect_xy(Rect::from_xywh(x, 5.0, 40.0, 40.0), 8.0, 8.0),
            &p,
        );
        p.set_color(RED);
        canvas.draw_circle((x + 20.0, 80.0), 18.0, &p);
        p.set_color(GREEN);
        canvas.draw_path(
            &star(Point::new(x + 20.0, 120.0), 18.0, 7.0, 5).detach(),
            &p,
        );
    }
}

fn shadows(canvas: &Canvas, _: &Resources, seconds: f32) {
    let light = Point3::new(110.0, -100.0, 600.0);
    for (i, flags) in [ShadowFlags::empty(), ShadowFlags::TRANSPARENT_OCCLUDER]
        .into_iter()
        .enumerate()
    {
        let x = 10.0 + i as f32 * 110.0;
        let rect = Rect::from_xywh(x, 20.0, 80.0, 60.0);
        let mut builder = PathBuilder::new();
        builder.add_rrect(RRect::new_rect_xy(rect, 10.0, 10.0), None, None);
        let path = builder.detach();
        let z = 8.0 + 6.0 * (seconds + i as f32).sin();
        shadow_utils::draw_shadow(
            canvas,
            &path,
            Point3::new(0.0, 0.0, z),
            light,
            40.0,
            Color::from_argb(0x40, 0, 0, 0),
            Color::from_argb(0x60, 0, 0, 0),
            flags,
        );
        canvas.draw_path(&path, &paint(Color::new(0xff_ee_ee_ff)));
    }
    let mut builder = star(Point::new(110.0, 115.0), 22.0, 10.0, 6);
    let path = builder.detach();
    shadow_utils::draw_shadow(
        canvas,
        &path,
        Point3::new(0.0, 0.0, 10.0),
        light,
        30.0,
        Color::from_argb(0x40, 0, 0, 0),
        Color::from_argb(0x80, 0, 0, 0),
        None,
    );
    canvas.draw_path(&path, &paint(ORANGE));
}

fn text(canvas: &Canvas, resources: &Resources, seconds: f32) {
    let Some(typeface) = &resources.typeface else {
        return;
    };
    let p = paint(Color::BLACK);
    for (i, size) in [9.0, 14.0, 22.0].into_iter().enumerate() {
        let font = Font::from_typeface(typeface.clone(), size);
        canvas.draw_str("Graphite text", (0.0, 12.0 + i as f32 * 22.0), &font, &p);
    }
    let big = Font::from_typeface(typeface.clone(), 64.0);
    let mut gradient = paint(Color::BLACK);
    gradient.set_shader(Shader::linear_gradient(
        ((0.0, 80.0), (110.0, 130.0)),
        &RAINBOW[..],
        None,
        TileMode::Clamp,
        None,
        None,
    ));
    canvas.draw_str("Ag", (0.0, 128.0), &big, &gradient);
    canvas.draw_str("Ag", (90.0, 128.0), &big, &stroke(BLUE, 1.5));
    canvas.save();
    canvas.translate((180.0, 70.0));
    canvas.rotate(seconds * 25.0, None);
    canvas.scale((1.0 + 0.5 * seconds.sin(), 1.0));
    let medium = Font::from_typeface(typeface.clone(), 20.0);
    canvas.draw_str("Spin", (-20.0, 6.0), &medium, &paint(RED));
    canvas.restore();
    let huge = Font::from_typeface(typeface.clone(), 300.0);
    canvas.save();
    canvas.clip_rect(Rect::from_xywh(160.0, 95.0, 60.0, 45.0), None, None);
    canvas.draw_str("e", (150.0, 300.0), &huge, &paint(GREEN));
    canvas.restore();
}

const RUNTIME_SHADER: &str = r#"
uniform float time;
uniform shader image;
half4 main(float2 p) {
    float2 uv = p / float2(220, 140);
    half4 tint = half4(half(uv.x), half(uv.y), half(0.5 + 0.5 * sin(time)), 1);
    half4 sampled = image.eval(p * 0.5 + float2(20 * sin(time + p.y * 0.05), 0));
    return mix(tint, sampled, 0.5);
}
"#;

fn runtime_shader(canvas: &Canvas, resources: &Resources, seconds: f32) {
    let effect = match RuntimeEffect::make_for_shader(RUNTIME_SHADER, None) {
        Ok(effect) => effect,
        Err(error) => {
            web_sys::console::error_1(&format!("runtime shader: {error}").into());
            return;
        }
    };
    let child = match &resources.jpeg {
        Some(image) => image.to_shader(None, SamplingOptions::default(), None),
        None => Some(shaders::color(GREEN)),
    };
    let Some(child) = child else { return };
    let shader = effect.make_shader(
        Data::new_copy(&seconds.to_ne_bytes()),
        &[ChildPtr::from(child)],
        None,
    );
    let mut p = paint(Color::BLACK);
    p.set_shader(shader);
    canvas.draw_rrect(
        RRect::new_rect_xy(Rect::from_wh(AREA.0, AREA.1), 20.0, 20.0),
        &p,
    );
}

const RUNTIME_BLENDER: &str = r#"
half4 main(half4 src, half4 dst) {
    return half4(abs(src.rgb - dst.rgb), max(src.a, dst.a));
}
"#;

const RUNTIME_COLOR_FILTER: &str = r#"
half4 main(half4 color) {
    return half4(color.b, color.r, color.g, color.a);
}
"#;

fn runtime_blender(canvas: &Canvas, resources: &Resources, _: f32) {
    let blender = RuntimeEffect::make_for_blender(RUNTIME_BLENDER, None)
        .map_err(|e| web_sys::console::error_1(&format!("runtime blender: {e}").into()))
        .ok()
        .and_then(|effect| effect.make_blender(Data::new_empty(), None));
    canvas.save_layer(&SaveLayerRec::default());
    canvas.draw_circle((40.0, 40.0), 35.0, &paint(BLUE));
    let mut p = paint(ORANGE);
    p.set_blender(blender);
    canvas.draw_rect(Rect::from_xywh(30.0, 25.0, 70.0, 50.0), &p);
    canvas.restore();

    let filter = RuntimeEffect::make_for_color_filter(RUNTIME_COLOR_FILTER, None)
        .map_err(|e| web_sys::console::error_1(&format!("runtime color filter: {e}").into()))
        .ok()
        .and_then(|effect| effect.make_color_filter(Data::new_empty(), None));
    if let Some(image) = &resources.png {
        let mut p = Paint::default();
        p.set_color_filter(filter);
        canvas.draw_image_rect(image, None, Rect::from_xywh(120.0, 0.0, 100.0, 100.0), &p);
    }
}

fn noise(canvas: &Canvas, _: &Resources, _: f32) {
    let mut p = paint(Color::BLACK);
    p.set_shader(shaders::fractal_noise((0.05, 0.05), 4, 0.0, None));
    canvas.draw_rect(Rect::from_xywh(0.0, 0.0, 105.0, 140.0), &p);
    p.set_shader(shaders::turbulence(
        (0.03, 0.08),
        3,
        2.0,
        skia_safe::ISize::new(64, 64),
    ));
    canvas.draw_rect(Rect::from_xywh(115.0, 0.0, 105.0, 140.0), &p);
}

fn clips(canvas: &Canvas, _: &Resources, seconds: f32) {
    let mut p = paint(Color::BLACK);
    p.set_shader(Shader::linear_gradient(
        ((0.0, 0.0), (220.0, 140.0)),
        &RAINBOW[..],
        None,
        TileMode::Clamp,
        None,
        None,
    ));
    canvas.save();
    canvas.clip_rrect(
        RRect::new_rect_xy(Rect::from_xywh(0.0, 0.0, 65.0, 65.0), 15.0, 15.0),
        ClipOp::Intersect,
        true,
    );
    canvas.draw_paint(&p);
    canvas.restore();

    canvas.save();
    let star_path = star(Point::new(110.0, 35.0), 35.0, 15.0, 5).detach();
    canvas.clip_path(&star_path, ClipOp::Intersect, true);
    canvas.draw_paint(&p);
    canvas.restore();

    canvas.save();
    canvas.clip_rect(Rect::from_xywh(150.0, 0.0, 70.0, 65.0), None, None);
    canvas.clip_rrect(
        RRect::new_oval(Rect::from_xywh(165.0, 15.0, 40.0, 35.0)),
        ClipOp::Difference,
        true,
    );
    canvas.draw_paint(&p);
    canvas.restore();

    canvas.save();
    canvas.translate((60.0, 105.0));
    canvas.rotate(seconds * 20.0, None);
    canvas.clip_rect(Rect::from_xywh(-50.0, -25.0, 100.0, 50.0), None, true);
    canvas.rotate(-seconds * 40.0, None);
    canvas.clip_path(
        &star(Point::new(0.0, 0.0), 40.0, 20.0, 8).detach(),
        ClipOp::Intersect,
        false,
    );
    canvas.draw_paint(&p);
    canvas.restore();

    canvas.save();
    canvas.clip_rect(Rect::from_xywh(130.0, 75.0, 90.0, 60.0), None, None);
    for i in 0..6 {
        canvas.clip_rect(
            Rect::from_xywh(130.0 + i as f32 * 14.0, 75.0, 8.0, 60.0),
            ClipOp::Difference,
            true,
        );
    }
    canvas.draw_paint(&p);
    canvas.restore();
}

fn layers(canvas: &Canvas, resources: &Resources, _: f32) {
    canvas.save_layer_alpha_f(Rect::from_xywh(0.0, 0.0, 100.0, 70.0), 0.5);
    canvas.draw_circle((30.0, 35.0), 30.0, &paint(BLUE));
    canvas.draw_circle((65.0, 35.0), 30.0, &paint(RED));
    canvas.restore();

    let mut multiply = Paint::default();
    multiply.set_blend_mode(BlendMode::Multiply);
    canvas.draw_rect(Rect::from_xywh(120.0, 0.0, 100.0, 70.0), &paint(ORANGE));
    canvas.save_layer(&SaveLayerRec::default().paint(&multiply));
    canvas.draw_circle((150.0, 35.0), 30.0, &paint(BLUE));
    canvas.draw_circle((190.0, 35.0), 30.0, &paint(GREEN));
    canvas.restore();

    if let Some(image) = &resources.jpeg {
        canvas.draw_image_rect(
            image,
            None,
            Rect::from_xywh(0.0, 80.0, 220.0, 60.0),
            &Paint::default(),
        );
    }
    let blur = image_filters::blur((6.0, 6.0), None, None, None);
    if let Some(blur) = &blur {
        let bounds = Rect::from_xywh(60.0, 90.0, 100.0, 40.0);
        canvas.save();
        canvas.clip_rrect(RRect::new_rect_xy(bounds, 10.0, 10.0), None, true);
        canvas.save_layer(&SaveLayerRec::default().bounds(&bounds).backdrop(blur));
        canvas.draw_color(Color::from_argb(0x40, 0xff, 0xff, 0xff), None);
        canvas.restore();
        canvas.restore();
    }
}

fn vertices(canvas: &Canvas, resources: &Resources, _: f32) {
    let positions = [
        Point::new(0.0, 0.0),
        Point::new(70.0, 10.0),
        Point::new(20.0, 65.0),
        Point::new(80.0, 60.0),
    ];
    let colors = [RED, GREEN, BLUE, ORANGE];
    let vertices = Vertices::new_copy(
        VertexMode::TriangleStrip,
        &positions,
        &positions,
        &colors,
        None,
    );
    canvas.draw_vertices(&vertices, BlendMode::Dst, &paint(Color::BLACK));

    if let Some(image) = &resources.png {
        let positions: Vec<Point> = positions
            .iter()
            .map(|p| *p + Vector::new(0.0, 70.0))
            .collect();
        let texs: Vec<Point> = positions
            .iter()
            .map(|p| Point::new(p.x * 4.0, (p.y - 70.0) * 4.0))
            .collect();
        let vertices = Vertices::new_copy(
            VertexMode::Triangles,
            &positions,
            &texs,
            &colors,
            Some(&[0, 1, 2, 1, 3, 2]),
        );
        let mut p = paint(Color::BLACK);
        p.set_shader(image.to_shader(None, SamplingOptions::default(), None));
        canvas.draw_vertices(&vertices, BlendMode::Modulate, &p);

        let xforms: Vec<RSXform> = (0..4)
            .map(|i| {
                let angle = i as f32 * 0.4;
                RSXform::new(
                    angle.cos() * 0.15,
                    angle.sin() * 0.15,
                    (150.0 + (i % 2) as f32 * 40.0, 80.0 + (i / 2) as f32 * 30.0),
                )
            })
            .collect();
        let tex = vec![Rect::from_wh(image.width() as f32, image.height() as f32); 4];
        canvas.draw_atlas(
            image,
            &xforms,
            &tex,
            None::<&[Color]>,
            BlendMode::Modulate,
            SamplingOptions::default(),
            None,
            None,
        );
    }

    #[rustfmt::skip]
    let cubics = [
        Point::new(110.0, 0.0), Point::new(135.0, -10.0), Point::new(165.0, 15.0),
        Point::new(200.0, 0.0), Point::new(215.0, 20.0), Point::new(195.0, 45.0),
        Point::new(210.0, 65.0), Point::new(180.0, 75.0), Point::new(140.0, 55.0),
        Point::new(110.0, 70.0), Point::new(120.0, 45.0), Point::new(100.0, 25.0),
    ];
    canvas.draw_patch(&cubics, &colors, None, BlendMode::Dst, &paint(Color::BLACK));
}

fn record_picture() -> Option<Picture> {
    let mut recorder = PictureRecorder::new();
    let canvas = recorder.begin_recording(Rect::from_wh(40.0, 40.0), false);
    canvas.draw_circle((20.0, 20.0), 15.0, &paint(BLUE));
    canvas.draw_rect(Rect::from_xywh(5.0, 5.0, 12.0, 12.0), &paint(RED));
    canvas.draw_line((0.0, 40.0), (40.0, 0.0), &stroke(GREEN, 3.0));
    recorder.finish_recording_as_picture(None)
}

fn pictures(canvas: &Canvas, resources: &Resources, seconds: f32) {
    let Some(picture) = &resources.picture else {
        return;
    };
    canvas.draw_picture(picture, None, None);
    let matrix = Matrix::scale((1.5, 1.5))
        .post_translate((50.0, 0.0))
        .to_owned();
    canvas.draw_picture(picture, Some(&matrix), None);
    let mut p = paint(Color::BLACK);
    p.set_shader(picture.to_shader(
        (TileMode::Repeat, TileMode::Mirror),
        FilterMode::Linear,
        &Matrix::rotate_deg(seconds * 10.0),
        None,
    ));
    canvas.draw_rrect(
        RRect::new_rect_xy(Rect::from_xywh(120.0, 0.0, 100.0, 135.0), 15.0, 15.0),
        &p,
    );
    let mut alpha = Paint::default();
    alpha.set_alpha_f(0.4);
    canvas.draw_picture(
        picture,
        Some(&Matrix::translate((10.0, 80.0))),
        Some(&alpha),
    );
}

fn points_and_arcs(canvas: &Canvas, _: &Resources, seconds: f32) {
    let points: Vec<Point> = (0..10)
        .map(|i| Point::new(10.0 + i as f32 * 10.0, 10.0 + (i as f32 * 0.9).sin() * 8.0))
        .collect();
    let mut round = stroke(BLUE, 6.0);
    round.set_stroke_cap(Cap::Round);
    canvas.draw_points(PointMode::Points, &points, &round);
    let shifted: Vec<Point> = points.iter().map(|p| *p + Vector::new(0.0, 25.0)).collect();
    canvas.draw_points(PointMode::Lines, &shifted, &stroke(RED, 2.0));
    let shifted: Vec<Point> = points.iter().map(|p| *p + Vector::new(0.0, 50.0)).collect();
    canvas.draw_points(PointMode::Polygon, &shifted, &stroke(GREEN, 2.0));

    let sweep = 30.0 + (seconds * 60.0) % 300.0;
    let oval = Rect::from_xywh(120.0, 0.0, 45.0, 45.0);
    canvas.draw_arc(oval, -90.0, sweep, true, &paint(ORANGE));
    canvas.draw_arc(
        oval.with_offset((55.0, 0.0)),
        -90.0,
        sweep,
        false,
        &paint(BLUE),
    );
    let mut arc_stroke = stroke(RED, 8.0);
    arc_stroke.set_stroke_cap(Cap::Round);
    canvas.draw_arc(
        oval.with_offset((0.0, 65.0)),
        0.0,
        sweep,
        false,
        &arc_stroke,
    );
    canvas.draw_arc(
        Rect::from_xywh(175.0, 65.0, 45.0, 70.0),
        45.0,
        sweep,
        true,
        &stroke(GREEN, 3.0),
    );
    canvas.draw_arc(
        Rect::from_xywh(10.0, 85.0, 90.0, 50.0),
        180.0,
        180.0,
        false,
        &stroke(BLUE, 0.0),
    );
}

fn perspective(canvas: &Canvas, resources: &Resources, seconds: f32) {
    let tilt = 0.002 * seconds.sin();
    let matrix = Matrix::new_all(1.0, 0.2, 10.0, 0.0, 1.0, 0.0, tilt, 0.003, 1.0);
    canvas.save();
    canvas.concat(&matrix);
    if let Some(image) = &resources.jpeg {
        canvas.draw_image_rect(
            image,
            None,
            Rect::from_xywh(0.0, 0.0, 90.0, 70.0),
            &Paint::default(),
        );
    }
    canvas.draw_rrect(
        RRect::new_rect_xy(Rect::from_xywh(100.0, 0.0, 90.0, 60.0), 12.0, 12.0),
        &paint(BLUE),
    );
    canvas.draw_circle((40.0, 105.0), 25.0, &paint(RED));
    canvas.draw_path(
        &star(Point::new(140.0, 100.0), 30.0, 12.0, 5).detach(),
        &paint(GREEN),
    );
    if let Some(font) = resources.font(20.0) {
        canvas.draw_str("Tilted", (80.0, 135.0), &font, &paint(Color::BLACK));
    }
    canvas.restore();
}

fn thin_shapes(canvas: &Canvas, _: &Resources, _: f32) {
    for i in 0..10 {
        let width = 0.1 + i as f32 * 0.2;
        canvas.draw_rect(
            Rect::from_xywh(5.0 + i as f32 * 8.0, 0.0, width, 60.0),
            &paint(Color::BLACK),
        );
    }
    for i in 0..10 {
        let radius = 0.25 + i as f32 * 0.5;
        canvas.draw_circle((100.0 + i as f32 * 12.0, 10.0), radius, &paint(BLUE));
    }
    let mut no_aa = paint(RED);
    no_aa.set_anti_alias(false);
    canvas.draw_path(
        &star(Point::new(130.0, 70.0), 25.0, 10.0, 5).detach(),
        &no_aa,
    );
    canvas.draw_path(
        &star(Point::new(190.0, 70.0), 25.0, 10.0, 5).detach(),
        &paint(RED),
    );
    canvas.draw_rect(Rect::from_xywh(-1000.0, 110.0, 5000.0, 10.0), &paint(GREEN));
    canvas.draw_circle((50.0, 10000.0), 9900.0, &paint(Color::new(0x40_00_00_ff)));
}

fn color_spaces(canvas: &Canvas, _: &Resources, _: f32) {
    let colors = [
        Color4f::new(0.1, 0.1, 0.1, 1.0),
        Color4f::new(0.2, 0.2, 0.25, 1.0),
    ];
    for (i, dither) in [false, true].into_iter().enumerate() {
        let mut p = Paint::default();
        p.set_dither(dither).set_shader(Shader::linear_gradient(
            ((0.0, 0.0), (220.0, 0.0)),
            (&colors[..], None),
            None,
            TileMode::Clamp,
            None,
            None,
        ));
        canvas.draw_rect(Rect::from_xywh(0.0, i as f32 * 35.0, 220.0, 30.0), &p);
    }
    let spaces = [ColorSpace::new_srgb(), ColorSpace::new_srgb_linear()];
    for (i, space) in spaces.into_iter().enumerate() {
        let p = Paint::new(Color4f::new(0.5, 0.2, 0.8, 1.0), Some(&space));
        canvas.draw_rect(Rect::from_xywh(i as f32 * 75.0, 75.0, 65.0, 60.0), &p);
    }
    let mut p = paint(Color::BLACK);
    p.set_shader(gradient_shader::linear_with_interpolation(
        ((150.0, 0.0), (220.0, 0.0)),
        (
            &[Color4f::from(Color::RED), Color4f::from(Color::BLUE)][..],
            None,
        ),
        None,
        TileMode::Clamp,
        gradient_shader::Interpolation {
            color_space: gradient_shader::interpolation::ColorSpace::OKLab,
            ..Default::default()
        },
        None,
    ));
    canvas.draw_rect(Rect::from_xywh(150.0, 75.0, 70.0, 60.0), &p);
}

/// Decodes damaged copies of the embedded images and describes what each decode returned, one
/// line each.
fn codec_results() -> Vec<String> {
    let images: &[(&str, &[u8])] = &[
        ("PNG", PNG),
        ("JPEG", JPEG),
        #[cfg(feature = "full")]
        ("WebP", WEBP),
    ];
    let mut lines = Vec::new();
    for (name, bytes) in images {
        // The middle of the file is compressed image data, which only decoding reaches.
        let middle = bytes.len() / 2;
        lines.push(format!(
            "{name} data: {}",
            decode(&damage(bytes, middle..middle + 64))
        ));
        lines.push(format!("{name} header: {}", decode(&damage(bytes, 8..40))));
    }
    lines.push(pdf());
    #[cfg(feature = "full")]
    {
        let woff2 = FontMgr::new().new_from_data(Data::new_copy(WOFF2), None);
        lines.push(format!(
            "WOFF2 font: {}",
            if woff2.is_some() {
                "loaded"
            } else {
                "not loaded"
            }
        ));
    }
    lines
}

/// Writes a one-page PDF, which reads the wall clock for its creation date, and describes the
/// result.
fn pdf() -> String {
    let mut out = Vec::new();
    let document = skia_safe::pdf::new_document(&mut out, None);
    let mut page = document.begin_page((100, 100), None);
    page.canvas().draw_circle((50, 50), 40.0, &paint(BLUE));
    page.end_page().close();
    if out.starts_with(b"%PDF") {
        format!("PDF: {} bytes", out.len())
    } else {
        "PDF: no header".into()
    }
}

/// A copy of `bytes` with the bytes in `range` inverted.
fn damage(bytes: &[u8], range: std::ops::Range<usize>) -> Vec<u8> {
    let mut damaged = bytes.to_vec();
    for byte in &mut damaged[range] {
        *byte = !*byte;
    }
    damaged
}

/// Decodes all pixels of `encoded`, and returns the codec's result.
fn decode(encoded: &[u8]) -> String {
    let Some(mut codec) = skia_safe::Codec::from_data(Data::new_copy(encoded)) else {
        return "no codec".into();
    };
    let info = codec.info();
    let row_bytes = info.min_row_bytes();
    let mut pixels = vec![0u8; info.compute_byte_size(row_bytes)];
    format!(
        "{:?}",
        codec.get_pixels_with_options(&info, &mut pixels, row_bytes, None)
    )
}

/// A copy of the gallery's font whose tables after the table directory are damaged.
fn damaged_font() -> Option<Typeface> {
    let mut damaged = ROBOTO.to_vec();
    for byte in damaged.iter_mut().skip(400).step_by(3) {
        *byte ^= 0xa5;
    }
    FontMgr::new().new_from_data(Data::new_copy(&damaged), None)
}

fn codecs(canvas: &Canvas, resources: &Resources, _: f32) {
    let Some(font) = resources.font(11.0) else {
        return;
    };
    let p = paint(Color::BLACK);
    for (i, line) in resources.codec_results.iter().enumerate() {
        canvas.draw_str(line, (0.0, 11.0 + i as f32 * 14.0), &font, &p);
    }
    let y = 11.0 + resources.codec_results.len() as f32 * 14.0 + 6.0;
    match &resources.damaged_font {
        Some(typeface) => {
            canvas.draw_str("damaged font:", (0.0, y), &font, &p);
            let damaged = Font::from_typeface(typeface.clone(), 18.0);
            canvas.draw_str("Ag", (80.0, y), &damaged, &paint(RED));
        }
        None => {
            canvas.draw_str("damaged font: not loaded", (0.0, y), &font, &p);
        }
    }
    #[cfg(feature = "full")]
    if let Some(webp) = &resources.webp {
        canvas.draw_image_rect(webp, None, Rect::from_xywh(170.0, 0.0, 50.0, 50.0), &p);
    }
}

fn icon(canvas: &Canvas, _: &Resources, seconds: f32) {
    const FPS: usize = 180;
    canvas.save();
    canvas.translate(((AREA.0 - AREA.1) / 2.0, 0.0));
    canvas.scale((AREA.1 / 512.0, AREA.1 / 512.0));
    let frame = (seconds * FPS as f32) as usize % 5400;
    skia_icon::render_frame(frame, FPS, 60, canvas);
    canvas.restore();
}
