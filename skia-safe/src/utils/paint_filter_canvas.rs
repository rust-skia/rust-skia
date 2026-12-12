//! A utility proxy for implementing draw/paint filters.

use std::ffi::{CStr, c_char, c_void};
use std::fmt;
use std::mem::ManuallyDrop;
use std::ops::Deref;
use std::ptr;

use skia_bindings::{self as sb, SkData, SkPaint, SkRect};

use crate::{Canvas, Data, OwnedCanvas, Paint, Rect, prelude::NativeTransmutable};

/// Filters the paint of each draw made through a [`PaintFilterCanvas`], and observes the
/// annotations drawn through it.
///
/// Implemented for every `Fn(&mut Paint) -> bool`, so a closure can be used directly.
pub trait PaintFilter {
    /// Called with the paint that will be used to draw the specified type. The implementation may
    /// modify the paint as they wish.
    ///
    /// The result bool is used to determine whether the draw op is to be executed (`true`) or
    /// skipped (`false`).
    ///
    /// Note: [`PaintFilterCanvas`] calls [`Self::on_filter()`] for top-level/explicit paints only.
    /// To also filter encapsulated paints (e.g. [`crate::Picture`], [`crate::TextBlob`]), C++
    /// clients may need to override the relevant methods (i.e. drawPicture, drawTextBlob). A
    /// [`PaintFilter`] cannot override them, but the paints inside a picture are filtered when it
    /// is played back into the canvas with [`crate::Picture::playback()`].
    ///
    /// A panic aborts the process, because this is called from C++.
    fn on_filter(&self, paint: &mut Paint) -> bool;

    /// Observes an annotation drawn through the canvas with [`Canvas::draw_annotation()`],
    /// including one replayed from a picture. `value` is the annotation's data, if it has any.
    ///
    /// Annotations are not draws and are not filtered. After this call, the annotation is
    /// forwarded to the target unchanged. Because [`Self::on_filter()`] is not told which
    /// annotation came before a draw, a filter can use this to keep track of context set up by the
    /// recording.
    ///
    /// The default does nothing. A panic aborts the process, because this is called from C++.
    fn on_draw_annotation(&self, _rect: &Rect, _key: &str, _value: Option<&[u8]>) {}
}

impl<F: Fn(&mut Paint) -> bool> PaintFilter for F {
    fn on_filter(&self, paint: &mut Paint) -> bool {
        self(paint)
    }
}

/// A [`Canvas`] that forwards every draw to a target canvas, passing its paint through a
/// [`PaintFilter`] first. Wraps `SkPaintFilterCanvas`.
///
/// - The paints of layers created with [`Canvas::save_layer()`] are not filtered.
/// - Draws made without a paint, such as an image drawn without one, a picture, or a
///   [`crate::Drawable`], are filtered with a default paint, so returning `false` skips them.
/// - A picture drawn with [`Canvas::draw_picture()`] reaches the filter only through its own
///   paint, unless it holds a single op. Play it back with [`crate::Picture::playback()`] to
///   filter the paints inside it. Likewise, draw a drawable with [`crate::Drawable::draw()`] to
///   filter its contents.
/// - Shadows drawn with [`crate::utils::shadow_utils::draw_shadow()`] are forwarded without
///   being filtered.
/// - Saves that are still open when the canvas is dropped stay on the target, because the canvas
///   detaches from the target before it restores them.
pub struct PaintFilterCanvas<'a, F: PaintFilter + 'a> {
    canvas: ManuallyDrop<OwnedCanvas<'a>>,
    // The native canvas keeps a pointer to the filter, so the filter lives on the heap, where its
    // address stays the same when the `PaintFilterCanvas` moves. It is held through a raw pointer
    // instead of a `Box`, because moving a `Box` asserts unique access to its contents, which would
    // invalidate the pointer the native canvas holds.
    filter: ptr::NonNull<F>,
}

impl<'a, F: PaintFilter + 'a> PaintFilterCanvas<'a, F> {
    /// The new [`PaintFilterCanvas`] is configured for forwarding to the specified canvas. Also
    /// copies the target canvas matrix and clip bounds.
    pub fn new(target: &'a Canvas, filter: F) -> Self {
        let filter = ptr::NonNull::new(Box::into_raw(Box::new(filter))).unwrap();
        let native = unsafe {
            sb::C_RustPaintFilterCanvas_new(
                target.native_ptr(),
                filter.as_ptr().cast(),
                Some(on_filter_trampoline::<F>),
                Some(on_draw_annotation_trampoline::<F>),
            )
        };
        Self {
            canvas: ManuallyDrop::new(Canvas::own_from_native_ptr(native).unwrap()),
            filter,
        }
    }

    /// Returns the filter that every paint is passed through.
    pub fn filter(&self) -> &F {
        unsafe { self.filter.as_ref() }
    }
}

impl<F: PaintFilter> Drop for PaintFilterCanvas<'_, F> {
    /// Drops the native canvas before the filter, because the native canvas calls the filter
    /// until it is gone.
    fn drop(&mut self) {
        unsafe {
            ManuallyDrop::drop(&mut self.canvas);
            drop(Box::from_raw(self.filter.as_ptr()));
        }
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
            .field("canvas", &*self.canvas)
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

unsafe extern "C" fn on_draw_annotation_trampoline<F: PaintFilter>(
    filter: *mut c_void,
    rect: *const SkRect,
    key: *const c_char,
    value: *mut SkData,
) {
    let filter = unsafe { &*(filter as *const F) };
    let rect = Rect::from_native_ref(unsafe { &*rect });
    let key = unsafe { CStr::from_ptr(key) }.to_string_lossy();
    // Borrows the data, which the caller keeps alive for the call.
    let value = Data::from_unshared_ptr_ref(&value);
    filter.on_draw_annotation(rect, &key, value.as_ref().map(|data| data.as_bytes()));
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::{PaintFilter, PaintFilterCanvas};
    use crate::{Color, Data, Paint, PictureRecorder, Rect, Surface, surfaces};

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

    /// Records every annotation it is told about, and draws everything as is.
    #[derive(Default)]
    struct AnnotationLog(RefCell<Vec<(String, Option<Vec<u8>>)>>);

    impl PaintFilter for AnnotationLog {
        fn on_filter(&self, _: &mut Paint) -> bool {
            true
        }

        fn on_draw_annotation(&self, _rect: &Rect, key: &str, value: Option<&[u8]>) {
            self.0
                .borrow_mut()
                .push((key.to_owned(), value.map(<[u8]>::to_vec)));
        }
    }

    #[test]
    fn annotations_drawn_directly_reach_the_filter() {
        let mut surface = white_surface();
        let canvas = PaintFilterCanvas::new(surface.canvas(), AnnotationLog::default());
        canvas.draw_annotation(
            Rect::from_wh(10.0, 10.0),
            "object",
            &Data::new_copy(&[1, 2, 3, 4]),
        );
        assert_eq!(
            *canvas.filter().0.borrow(),
            vec![("object".to_owned(), Some(vec![1, 2, 3, 4]))]
        );
    }

    #[test]
    fn annotations_recorded_in_a_picture_reach_the_filter_in_order_with_the_draws() {
        let bounds = Rect::from_wh(10.0, 10.0);
        let mut recorder = PictureRecorder::new();
        {
            let canvas = recorder.begin_recording(bounds, true);
            canvas.draw_annotation(bounds, "first", &Data::new_copy(&[1]));
            black_square(canvas);
            canvas.draw_annotation(bounds, "second", &Data::new_copy(&[2]));
        }
        let picture = recorder.finish_recording_as_picture(None).unwrap();

        /// Remembers the last annotation seen when each draw was filtered.
        #[derive(Default)]
        struct Tracking {
            current: RefCell<Vec<u8>>,
            seen_by_draws: RefCell<Vec<Vec<u8>>>,
        }

        impl PaintFilter for Tracking {
            fn on_filter(&self, _: &mut Paint) -> bool {
                self.seen_by_draws
                    .borrow_mut()
                    .push(self.current.borrow().clone());
                true
            }

            fn on_draw_annotation(&self, _: &Rect, _: &str, value: Option<&[u8]>) {
                *self.current.borrow_mut() = value.unwrap_or_default().to_vec();
            }
        }

        let mut surface = white_surface();
        let canvas = PaintFilterCanvas::new(surface.canvas(), Tracking::default());
        picture.playback(&canvas);

        // The one draw happened after "first" and before "second".
        assert_eq!(*canvas.filter().seen_by_draws.borrow(), vec![vec![1u8]]);
        assert_eq!(*canvas.filter().current.borrow(), vec![2u8]);
    }

    #[test]
    fn annotations_are_still_forwarded_to_the_target() {
        let mut surface = white_surface();
        let inner = PaintFilterCanvas::new(surface.canvas(), AnnotationLog::default());
        {
            // The outer filter ignores annotations, so the inner filter sees one only if the outer
            // canvas forwards it.
            let outer = PaintFilterCanvas::new(&inner, |_: &mut Paint| true);
            outer.draw_annotation(Rect::from_wh(1.0, 1.0), "forwarded", &Data::new_copy(&[9]));
        }
        assert_eq!(
            *inner.filter().0.borrow(),
            vec![("forwarded".to_owned(), Some(vec![9]))]
        );
    }
}
