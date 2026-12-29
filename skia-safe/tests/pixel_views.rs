//! Views lend out the pixels of a canvas. These tests check that nothing can change or free the
//! pixels while a view is open, also in ways that the borrow checker does not see: a
//! [`Canvas`] draws through `&self`, and the clones of a [`Surface`] share one [`Canvas`].
//!
//! `just test-valgrind` runs them, too, and finds a view that reads freed memory.

use std::cell::{Cell, OnceCell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::{io, mem};

use skia_safe::canvas::SaveLayerRec;
use skia_safe::codec::{codecs, png_decoder};
use skia_safe::surface::ContentChangeMode;
use skia_safe::utils::PaintFilterCanvas;
use skia_safe::{
    AutoCanvasRestore, Canvas, Color, EncodedImageFormat, IRect, ImageInfo, Paint, PixmapView,
    Rect, Surface, surfaces,
};

#[test]
fn a_writable_view_locks_the_canvas() {
    let mut surface = red_surface();
    let mut clone = surface.clone();
    let canvas = surface.canvas();
    let view = canvas.access_top_layer_pixels().unwrap();

    assert_panics(|| canvas.clear(Color::BLUE));
    assert_panics(|| canvas.save());
    assert_panics(|| canvas.restore());
    assert_panics(|| canvas.peek_pixels());
    assert_panics(|| canvas.access_top_layer_pixels());
    assert_panics(|| canvas.read_pixels(&pixel_info(), &mut [0u8; 4], 4, (0, 0)));
    assert_panics(|| clone.image_snapshot());
    assert_panics(|| clone.image_snapshot_with_bounds(IRect::from_wh(1, 1)));
    assert_panics(|| clone.read_pixels(&pixel_info(), &mut [0u8; 4], 4, (0, 0)));

    drop(view);
    canvas.clear(Color::BLUE);
    assert_eq!(color(&mut surface), Color::BLUE);
}

#[test]
fn a_read_view_locks_the_canvas_for_writing_only() {
    let mut surface = red_surface();
    let canvas = surface.canvas();
    let view = canvas.peek_pixels().unwrap();
    let second_view = canvas.peek_pixels().unwrap();

    assert_panics(|| canvas.clear(Color::BLUE));
    assert_panics(|| canvas.access_top_layer_pixels());
    assert!(canvas.read_pixels(&pixel_info(), &mut [0u8; 4], 4, (0, 0)));

    drop(view);
    assert_panics(|| canvas.clear(Color::BLUE));
    assert_eq!(second_view.get_color((0, 0)), Color::RED);
    drop(second_view);
    canvas.clear(Color::BLUE);
}

/// Each of these calls changes the viewed pixels, or moves the surface to other ones. The viewed
/// pixels are then freed with the snapshot.
#[test]
fn a_view_locks_the_clones_of_its_surface() {
    let mut surface = red_surface();
    let mut clone = surface.clone();
    let snapshot = surface.image_snapshot();
    let view = surface.peek_pixels().unwrap();
    let bytes = view.bytes().unwrap();

    assert_panics(|| clone.canvas().clear(Color::BLUE));
    assert_panics(|| {
        clone.notify_content_will_change(ContentChangeMode::Discard);
    });
    assert_panics(|| clone.write_pixels_from_pixmap(&red_surface().peek_pixels().unwrap(), (0, 0)));
    drop(clone.image_snapshot());

    drop(snapshot);
    assert_eq!(bytes, red_surface().peek_pixels().unwrap().bytes().unwrap());
}

#[test]
fn a_view_locks_the_filter_canvases_of_its_canvas() {
    let mut surface = red_surface();
    let target = surface.canvas();
    let inner = PaintFilterCanvas::new(target, |_: &mut Paint| true);
    let outer = PaintFilterCanvas::new(&inner, |_: &mut Paint| true);

    let view = target.peek_pixels().unwrap();
    assert_panics(|| draw(&outer));
    drop(view);

    let view = outer.access_top_layer_pixels().unwrap();
    assert_panics(|| draw(&inner));
    assert_panics(|| draw(target));
    drop(view);

    draw(&outer);
}

/// A filter runs in the middle of a draw, and the pixels are not locked for that.
#[test]
fn a_filter_can_view_the_pixels_of_its_target() {
    let mut surface = red_surface();
    let target = surface.canvas();
    let seen = Cell::new(Color::TRANSPARENT);
    let canvas = PaintFilterCanvas::new(target, |_: &mut Paint| {
        seen.set(target.peek_pixels().unwrap().get_color((0, 0)));
        true
    });
    draw(&canvas);
    assert_eq!(seen.get(), Color::RED);
}

/// Drawing converts its arguments, which runs code of the caller.
#[test]
fn an_argument_of_a_draw_cannot_view_the_pixels() {
    struct ViewingRect<'a> {
        canvas: &'a Canvas,
        rect: Rect,
        view: OnceCell<Option<PixmapView<'a>>>,
    }

    impl AsRef<Rect> for ViewingRect<'_> {
        fn as_ref(&self) -> &Rect {
            self.view.get_or_init(|| self.canvas.peek_pixels());
            &self.rect
        }
    }

    let mut surface = red_surface();
    let canvas = surface.canvas();
    let rect = ViewingRect {
        canvas,
        rect: Rect::from_wh(1.0, 1.0),
        view: OnceCell::new(),
    };
    assert_panics(|| canvas.draw_rect(&rect, &Paint::default()));
    assert!(rect.view.get().is_none());
    drop(rect);
    // The panic has released the lock of the draw.
    canvas.clear(Color::BLUE);
    assert_eq!(color(&mut surface), Color::BLUE);
}

/// Skia reads a deferred image when it is drawn, and holds pointers into the canvas meanwhile.
#[test]
fn a_reader_of_a_drawn_image_cannot_change_the_canvas() {
    thread_local! {
        // A reader must be `Send`, so it can't own the surface.
        static DRAWN_SURFACE: RefCell<Option<Surface>> = const { RefCell::new(None) };
        static CHECKS: Cell<usize> = const { Cell::new(0) };
    }

    struct Reader(io::Cursor<Vec<u8>>);

    impl io::Read for Reader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if let Some(mut surface) = DRAWN_SURFACE.take() {
                assert_panics(|| surface.image_snapshot());
                assert_panics(|| surface.canvas().restore_to_count(1));
                assert_panics(|| surface.peek_pixels().map(drop));
                CHECKS.set(CHECKS.get() + 1);
            }
            self.0.read(buf)
        }
    }

    impl io::Seek for Reader {
        fn seek(&mut self, position: io::SeekFrom) -> io::Result<u64> {
            self.0.seek(position)
        }
    }

    let mut surface = red_surface();
    let png = surface
        .image_snapshot()
        .encode(None, EncodedImageFormat::PNG, None)
        .unwrap();
    // The image needs a reader that lives forever.
    let reader = Box::leak(Box::new(Reader(io::Cursor::new(png.as_bytes().to_vec()))));
    let image = codecs::deferred_image(reader, &[png_decoder::decoder()], None, None).unwrap();

    DRAWN_SURFACE.set(Some(surface.clone()));
    let canvas = surface.canvas();
    canvas.save_layer(&SaveLayerRec::default());
    canvas.draw_image(&image, (0, 0), None);
    assert_eq!(CHECKS.get(), 1);
    assert_eq!(canvas.save_count(), 2);
}

/// `restore()` frees the pixels of the top layer.
#[test]
fn a_restore_guard_does_not_free_a_viewed_layer() {
    let mut surface = red_surface();
    let canvas = surface.canvas();
    let mut guard = AutoCanvasRestore::guard(canvas, true);
    canvas.save_layer(&SaveLayerRec::default());
    let mut view = canvas.access_top_layer_pixels().unwrap();

    assert_panics(|| guard.restore());
    // Unwinding drops the guard while the view is open. It must not panic again.
    assert_panics(move || {
        let _guard = guard;
        panic!();
    });
    view.pixels_mut().fill(0xff);
    drop(view);

    canvas.restore_to_count(1);
    assert_eq!(color(&mut surface), Color::WHITE);
}

#[test]
fn a_guard_that_has_restored_ignores_open_views() {
    let mut surface = red_surface();
    let canvas = surface.canvas();
    let mut guard = AutoCanvasRestore::guard(canvas, true);
    guard.restore();
    let _view = canvas.peek_pixels().unwrap();
    drop(guard);
}

#[test]
fn a_leaked_view_keeps_the_canvas_locked() {
    let mut surface = red_surface();
    mem::forget(surface.peek_pixels().unwrap());
    assert_panics(|| surface.canvas().clear(Color::BLUE));
    assert_eq!(color(&mut surface), Color::RED);
}

fn red_surface() -> Surface {
    let mut surface = surfaces::raster_n32_premul((1, 1)).unwrap();
    surface.canvas().clear(Color::RED);
    surface
}

fn pixel_info() -> ImageInfo {
    ImageInfo::new_n32_premul((1, 1), None)
}

fn color(surface: &mut Surface) -> Color {
    surface.peek_pixels().unwrap().get_color((0, 0))
}

fn draw(canvas: &Canvas) {
    canvas.draw_rect(Rect::from_wh(1.0, 1.0), &Paint::default());
}

fn assert_panics<R>(f: impl FnOnce() -> R) {
    assert!(catch_unwind(AssertUnwindSafe(|| drop(f()))).is_err());
}
