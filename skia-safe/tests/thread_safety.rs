//! Uses objects from two threads in the ways that their `Send` and `Sync` implementations allow.
//!
//! The assertions rarely notice a data race. Run these tests with `just test-tsan`, which builds
//! Skia and the tests with ThreadSanitizer and fails when two threads access the same memory
//! without synchronization. ThreadSanitizer sees only the code that a test runs, so each type that
//! is `Send` or `Sync` and changes its state internally, for example a cache, needs its own test.

use std::sync::Barrier;
use std::thread;

use skia_safe::gradient::{Colors, Gradient, Interpolation};
use skia_safe::image::RequiredProperties;
use skia_safe::{
    Bitmap, BlendMode, BlurStyle, Canvas, Color, Color4f, ColorSpace, ConditionallySend,
    ContourMeasureIter, Data, Drawable, EncodedImageFormat, FilterMode, Font, FontMgr, Image,
    ImageInfo, MaskFilter, MipmapMode, Paint, Path, PathBuilder, PathEffect, Picture,
    PictureRecorder, Pixmap, Point, Rect, RuntimeEffect, SamplingOptions, Shader, Surface,
    TextBlob, TileMode, Typeface, Vertices, blenders, color_filters, gradient, image_filters,
    images, surfaces, utils::CustomTypefaceBuilder, vertices::VertexMode,
};

const SIZE: (i32, i32) = (64, 64);

/// How often a test creates a new object. Each new object starts with empty caches, which is when
/// two threads can race to fill them.
const ROUNDS: usize = 20;

#[test]
fn a_raster_surface_is_drawn_while_the_sending_thread_reads_its_snapshot() {
    for _ in 0..ROUNDS {
        let mut surface = raster_surface();
        surface.canvas().clear(Color::RED);
        let snapshot = surface.image_snapshot();
        let sendable = surface.wrap_send().unwrap();
        let snapshot_pixels = snapshot.peek_pixels().unwrap();
        let start = Barrier::new(2);

        let drawn = thread::scope(|scope| {
            let receiver = scope.spawn(|| {
                let mut surface = sendable.into_inner();
                start.wait();
                draw_blue_circle(surface.canvas());
                color_at_origin(&surface.image_snapshot())
            });
            start.wait();
            assert!(is_all_red(&snapshot_pixels));
            receiver.join().unwrap()
        });

        assert_eq!(drawn, Color::BLUE);
    }
}

/// The surface draws into its own pixels again after the last snapshot is gone, so the drop on the
/// other thread must be synchronized with the draw.
#[test]
fn a_raster_surface_is_drawn_while_the_sending_thread_drops_its_snapshot() {
    for _ in 0..ROUNDS {
        let mut surface = raster_surface();
        surface.canvas().clear(Color::RED);
        let snapshot = surface.image_snapshot();
        let sendable = surface.wrap_send().unwrap();
        let start = Barrier::new(2);

        thread::scope(|scope| {
            scope.spawn(|| {
                let mut surface = sendable.into_inner();
                start.wait();
                for _ in 0..10 {
                    draw_blue_circle(surface.canvas());
                }
            });
            start.wait();
            assert!(is_all_red(&snapshot.peek_pixels().unwrap()));
            drop(snapshot);
        });
    }
}

/// Skia decodes an encoded image when it is drawn first, and caches the pixels.
#[test]
fn an_encoded_image_is_decoded_by_two_threads() {
    share(encoded_image, |image| {
        let drawn = draw(|canvas| {
            canvas.draw_image(image, (0, 0), None);
        });
        assert_eq!(color_at_origin(&drawn), Color::RED);
    });
}

/// An encoded image keeps the result of its last color space conversion.
#[test]
fn an_encoded_image_is_converted_by_two_threads() {
    share(encoded_image, |image| {
        let linear = ColorSpace::new_srgb_linear();
        let converted = image
            .make_color_space(None, linear, RequiredProperties::default())
            .unwrap();
        assert_eq!(color_at_origin(&converted), Color::RED);
    });
}

/// Skia computes the mipmaps of an image on demand, and caches them.
#[test]
fn an_image_is_scaled_down_by_two_threads() {
    let sampling = SamplingOptions::new(FilterMode::Linear, MipmapMode::Linear);
    share(red_image, |image| {
        draw(|canvas| {
            canvas.scale((0.2, 0.2));
            canvas.draw_image_with_sampling_options(image, (0, 0), sampling, None);
        });
    });
}

/// Clones of a path share the points, and Skia computes the convexity and the bounds on demand.
#[test]
fn clones_of_a_path_are_drawn_by_two_threads() {
    for _ in 0..ROUNDS {
        let path = triangle();
        let clone = path.clone();

        let draw_path = |path: Path| {
            assert_eq!(*path.bounds(), Rect::from_wh(64.0, 64.0));
            assert!(path.is_convex());
            draw(|canvas| {
                canvas.draw_path(&path, Paint::default().set_anti_alias(true));
            });
        };
        thread::scope(|scope| {
            scope.spawn(move || draw_path(clone));
            draw_path(path);
        });
    }
}

/// All text of a process shares one glyph cache, and a typeface computes its bounds on demand.
#[test]
fn a_text_blob_is_drawn_by_two_threads() {
    let typeface_and_text = || {
        let typeface = typeface();
        let text = TextBlob::from_str("Skia", &Font::new(typeface.clone(), 20.0)).unwrap();
        (typeface, text)
    };
    share(typeface_and_text, |(typeface, text)| {
        assert!(!typeface.bounds().is_empty());
        assert!(
            Font::new(typeface.clone(), 17.0)
                .measure_str("Skia", None)
                .0
                > 0.0
        );
        draw(|canvas| {
            canvas.draw_text_blob(text, (4, 40), &Paint::default());
        });
    });
}

/// A typeface shares the drawables of its glyphs with the thread that created them.
#[test]
fn a_typeface_with_drawable_glyphs_is_drawn_while_its_drawable_changes() {
    for _ in 0..ROUNDS {
        let mut drawable = red_square_drawable();
        let mut builder = CustomTypefaceBuilder::new();
        builder.set_glyph(1, 1.0, (drawable.clone(), Rect::from_wh(1.0, 1.0)));
        let typeface = builder.detach().unwrap();
        let start = Barrier::new(2);

        thread::scope(|scope| {
            scope.spawn(|| {
                let font = Font::new(typeface.clone(), 16.0);
                let glyph = TextBlob::from_pos_text(&[1u16][..], &[Point::default()], &font);
                start.wait();
                let drawn = draw(|canvas| {
                    canvas.draw_text_blob(glyph.unwrap(), (0, 0), &Paint::default());
                });
                assert_eq!(color_at_origin(&drawn), Color::RED);
            });
            start.wait();
            drawable.notify_drawing_changed();
            drawable.generation_id();
            drawable.make_picture_snapshot();
        });
    }
}

/// A color space computes the conversion from other color spaces on demand.
#[test]
fn a_color_space_is_the_destination_of_two_threads() {
    let linear = || ColorSpace::new_srgb_linear().with_color_spin();
    share(linear, |color_space| {
        let info = ImageInfo::new_n32_premul(SIZE, color_space.clone());
        let mut surface = surfaces::raster(&info, None, None).unwrap();
        surface
            .canvas()
            .draw_color(Color4f::new(1.0, 0.5, 0.2, 1.0), BlendMode::Src);
    });
}

/// Skia compiles a runtime effect when it is drawn first.
#[test]
fn a_runtime_effect_shader_is_drawn_by_two_threads() {
    let shader = || {
        let sksl = "half4 main(float2 p) { return half4(half2(p / 64), 0, 1); }";
        let effect = RuntimeEffect::make_for_shader(sksl, None).unwrap();
        effect.make_shader(Data::new_empty(), &[], None).unwrap()
    };
    share(shader, draw_shader);
}

/// Skia renders the picture of a picture shader into an image, and caches the image.
#[test]
fn a_picture_shader_is_drawn_by_two_threads() {
    let shader = || {
        picture_with_effects().to_shader(
            (TileMode::Repeat, TileMode::Repeat),
            FilterMode::Linear,
            None,
            None,
        )
    };
    share(shader, draw_shader);
}

#[test]
fn a_picture_with_effects_is_played_back_by_two_threads() {
    share(picture_with_effects, |picture| {
        draw(|canvas| {
            canvas.draw_picture(picture, None, None);
        });
    });
}

/// Skia caches blurred masks and the results of image filters for the whole process.
#[test]
fn a_paint_with_all_effects_is_drawn_by_two_threads() {
    let paint = || {
        let mut paint = Paint::default();
        paint
            .set_anti_alias(true)
            .set_shader(gradient_shader())
            .set_color_filter(color_filters::blend(Color::GREEN, BlendMode::Modulate))
            .set_mask_filter(MaskFilter::blur(BlurStyle::Normal, 2.0, None))
            .set_path_effect(PathEffect::corner_path(4.0))
            .set_image_filter(image_filters::blur((2.0, 2.0), None, None, None))
            .set_blender(blenders::arithmetic(0.5, 0.5, 0.5, 0.0, true));
        paint
    };
    share(paint, |paint| {
        draw(|canvas| {
            canvas.draw_rect(Rect::from_xywh(8.0, 8.0, 40.0, 40.0), paint);
            canvas.draw_path(&triangle(), paint);
        });
    });
}

/// A pixel ref assigns its generation ID when it is requested first.
#[test]
fn the_generation_id_of_a_pixel_ref_is_requested_by_two_threads() {
    let pixel_ref = || {
        let mut bitmap = Bitmap::new();
        bitmap.alloc_n32_pixels(SIZE, None);
        bitmap.pixel_ref().unwrap()
    };
    share(pixel_ref, |pixel_ref| {
        assert_eq!(pixel_ref.generation_id(), pixel_ref.generation_id());
    });
}

#[test]
fn vertices_are_drawn_by_two_threads() {
    let vertices = || {
        let positions = [(0, 0), (64, 0), (0, 64)].map(Point::from);
        let colors = [Color::RED, Color::GREEN, Color::BLUE];
        Vertices::new_copy(VertexMode::Triangles, &positions, &positions, &colors, None)
    };
    share(vertices, |vertices| {
        draw(|canvas| {
            canvas.draw_vertices(vertices, BlendMode::Src, &Paint::default());
        });
    });
}

#[test]
fn a_contour_is_measured_by_two_threads() {
    let contour = || {
        ContourMeasureIter::new(&triangle(), true, None)
            .next()
            .unwrap()
    };
    share(contour, |contour| {
        assert!(contour.pos_tan(contour.length() / 2.0).is_some());
        assert!(contour.get_segment(1.0, 20.0, &mut PathBuilder::new(), true));
    });
}

/// Creates an object with `create` and calls `use_object` with it on two threads that start at the
/// same time. Does this [`ROUNDS`] times, each time with a new object.
fn share<T: Send + Sync>(create: impl Fn() -> T, use_object: impl Fn(&T) + Sync) {
    for _ in 0..ROUNDS {
        let object = create();
        let start = Barrier::new(2);
        let run = || {
            start.wait();
            use_object(&object);
        };
        thread::scope(|scope| {
            scope.spawn(run);
            run();
        });
    }
}

/// Covers the origin with blue.
///
/// On macOS, ThreadSanitizer misses Skia's vectorized pixel writes, such as all of
/// [`Canvas::clear()`]. The curved edge leads to other writes, which it notices.
fn draw_blue_circle(canvas: &Canvas) {
    let mut paint = Paint::new(Color4f::from(Color::BLUE), None);
    paint.set_anti_alias(true);
    canvas.draw_circle((0, 0), 40.0, &paint);
}

fn is_all_red(pixels: &Pixmap) -> bool {
    (0..SIZE.1).all(|y| (0..SIZE.0).all(|x| pixels.get_color((x, y)) == Color::RED))
}

fn draw_shader(shader: &Shader) {
    draw(|canvas| {
        canvas.draw_paint(Paint::default().set_shader(shader.clone()));
    });
}

fn draw(f: impl FnOnce(&Canvas)) -> Image {
    let mut surface = raster_surface();
    f(surface.canvas());
    surface.image_snapshot()
}

fn encoded_image() -> Image {
    let png = red_image()
        .encode(None, EncodedImageFormat::PNG, None)
        .unwrap();
    images::deferred_from_encoded_data(png, None).unwrap()
}

fn red_image() -> Image {
    draw(|canvas| {
        canvas.clear(Color::RED);
    })
}

fn picture_with_effects() -> Picture {
    let mut recorder = PictureRecorder::new();
    let canvas = recorder.begin_recording(Rect::from_iwh(SIZE.0, SIZE.1), false);
    let mut paint = Paint::default();
    paint
        .set_shader(gradient_shader())
        .set_image_filter(image_filters::blur((2.0, 2.0), None, None, None));
    canvas.draw_circle((32, 32), 16.0, &paint);
    recorder.finish_recording_as_picture(None).unwrap()
}

fn red_square_drawable() -> Drawable {
    let mut recorder = PictureRecorder::new();
    let canvas = recorder.begin_recording(Rect::from_wh(1.0, 1.0), false);
    canvas.clear(Color::RED);
    recorder.finish_recording_as_drawable().unwrap()
}

fn gradient_shader() -> Shader {
    let colors = [Color::RED.into(), Color::BLUE.into()];
    let gradient = Gradient::new(
        Colors::new(&colors, None, TileMode::Clamp, None),
        Interpolation::default(),
    );
    gradient::shaders::linear_gradient(((0, 0), SIZE), &gradient, None).unwrap()
}

fn triangle() -> Path {
    let mut builder = PathBuilder::new();
    builder.move_to((0, 0)).line_to((64, 0)).line_to((0, 64));
    builder.close();
    builder.detach()
}

fn typeface() -> Typeface {
    let font = include_bytes!("../../skia-bindings/skia/resources/fonts/Roboto-Regular.ttf");
    FontMgr::default()
        .new_from_data(Data::new_copy(font), None)
        .unwrap()
}

fn raster_surface() -> Surface {
    surfaces::raster_n32_premul(SIZE).unwrap()
}

fn color_at_origin(image: &Image) -> Color {
    let image = image.make_raster_image(None, None).unwrap();
    image.peek_pixels().unwrap().get_color((0, 0))
}
