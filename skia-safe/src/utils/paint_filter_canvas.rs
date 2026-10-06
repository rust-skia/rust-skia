use std::{ffi::c_void, fmt, ops::Deref};

use skia_bindings::{self as sb, SkPaint};

use crate::{Canvas, OwnedCanvas, Paint};

/// Decides how each draw made through a [`PaintFilterCanvas`] is painted. This is
/// `SkPaintFilterCanvas::onFilter`.
///
/// Implemented for every `Fn(&mut Paint) -> bool`, so a closure can be used directly.
pub trait PaintFilter {
    /// Called with a copy of the paint of every draw made through the canvas. Change it to change
    /// how the draw is painted, or return `false` to skip the draw.
    ///
    /// A panic aborts the process, because this is called from C++.
    fn on_filter(&self, paint: &mut Paint) -> bool;
}

impl<F: Fn(&mut Paint) -> bool> PaintFilter for F {
    fn on_filter(&self, paint: &mut Paint) -> bool {
        self(paint)
    }
}

/// A [`Canvas`] that draws to another one, passing the paint of every draw through a
/// [`PaintFilter`] first. Wraps `SkPaintFilterCanvas`.
///
/// Access to the [`Canvas`] functions is resolved with the [`Deref`] trait.
///
/// - The target's matrix and clip are copied when the canvas is created, so set them up first. A
///   picture played back into the canvas with [`crate::Picture::playback`] culls to them.
/// - The paints of layers created with [`Canvas::save_layer`] are not filtered.
/// - A picture drawn with [`Canvas::draw_picture`] is forwarded to the target whole, so nothing
///   inside it is filtered. Use [`crate::Picture::playback`] to filter its contents.
/// - Image draws made without a paint are filtered with a default one.
pub struct PaintFilterCanvas<'a, F: PaintFilter + 'a> {
    // Declared first, so the native canvas, which calls the filter, is dropped before it.
    canvas: OwnedCanvas<'a>,
    // Boxed, so its address stays the same when the `PaintFilterCanvas` is moved.
    filter: Box<F>,
}

impl<'a, F: PaintFilter + 'a> PaintFilterCanvas<'a, F> {
    /// Creates a canvas that draws to `target`, filtering every paint with `filter`.
    pub fn new(target: &'a Canvas, filter: F) -> Self {
        let filter = Box::new(filter);
        let native = unsafe {
            sb::C_RustPaintFilterCanvas_new(
                target.native_ptr(),
                &*filter as *const F as *mut c_void,
                Some(on_filter_trampoline::<F>),
            )
        };
        Self {
            canvas: Canvas::own_from_native_ptr(native).unwrap(),
            filter,
        }
    }

    /// The filter every paint is passed through.
    pub fn filter(&self) -> &F {
        &self.filter
    }
}

impl<F: PaintFilter> Deref for PaintFilterCanvas<'_, F> {
    type Target = Canvas;

    fn deref(&self) -> &Canvas {
        &self.canvas
    }
}

impl<F: PaintFilter> fmt::Debug for PaintFilterCanvas<'_, F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PaintFilterCanvas")
            .field("canvas", &self.canvas)
            .finish()
    }
}

unsafe extern "C" fn on_filter_trampoline<F: PaintFilter>(
    filter: *mut c_void,
    paint: *mut SkPaint,
) -> bool {
    let filter = unsafe { &*(filter as *const F) };
    let paint = Paint::from_native_ref_mut(unsafe { &mut *paint });
    filter.on_filter(paint)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::{PaintFilter, PaintFilterCanvas};
    use crate::{Color, Paint, PictureRecorder, Rect, Surface, surfaces};

    fn white_surface() -> Surface {
        let mut surface = surfaces::raster_n32_premul((10, 10)).unwrap();
        surface.canvas().clear(Color::WHITE);
        surface
    }

    fn center(surface: &mut Surface) -> Color {
        surface.canvas().peek_pixels().unwrap().get_color((5, 5))
    }

    fn black_square(canvas: &crate::Canvas) {
        canvas.draw_rect(Rect::from_wh(10.0, 10.0), &Paint::default());
    }

    #[test]
    fn filter_changes_the_paint() {
        let mut surface = white_surface();
        let calls = Cell::new(0);
        {
            let canvas = PaintFilterCanvas::new(surface.canvas(), |paint: &mut Paint| {
                calls.set(calls.get() + 1);
                paint.set_color(Color::RED);
                true
            });
            black_square(&canvas);
        }
        assert_eq!(center(&mut surface), Color::RED);
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn returning_false_skips_the_draw() {
        let mut surface = white_surface();
        {
            let canvas = PaintFilterCanvas::new(surface.canvas(), |_: &mut Paint| false);
            black_square(&canvas);
        }
        assert_eq!(center(&mut surface), Color::WHITE);
    }

    #[test]
    fn picture_playback_is_filtered() {
        let bounds = Rect::from_wh(10.0, 10.0);
        let mut recorder = PictureRecorder::new();
        black_square(recorder.begin_recording(bounds, false));
        let picture = recorder.finish_recording_as_picture(None).unwrap();

        let mut surface = white_surface();
        {
            let canvas = PaintFilterCanvas::new(surface.canvas(), |paint: &mut Paint| {
                paint.set_color(Color::BLUE);
                true
            });
            picture.playback(&canvas);
        }
        assert_eq!(center(&mut surface), Color::BLUE);
    }

    struct Recolor(Color);

    impl PaintFilter for Recolor {
        fn on_filter(&self, paint: &mut Paint) -> bool {
            paint.set_color(self.0);
            true
        }
    }

    #[test]
    fn struct_filter_survives_moving_the_canvas() {
        let mut surface = white_surface();
        {
            let canvas = PaintFilterCanvas::new(surface.canvas(), Recolor(Color::GREEN));
            let moved = [canvas];
            assert_eq!(moved[0].filter().0, Color::GREEN);
            black_square(&moved[0]);
        }
        assert_eq!(center(&mut surface), Color::GREEN);
    }
}
