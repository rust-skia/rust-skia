//! Counts the open views of a canvas's pixels.
//!
//! A view is a value that lends out the memory a [`Canvas`] draws into. All methods of [`Canvas`]
//! take `&self`, and the clones of a [`Surface`] share one canvas, so the borrow checker can't stop
//! a draw while a view is open. The count lives in the native canvas (`SkCanvas::fPixelViews`), and
//! each call that reaches the pixels checks it, like a [`std::cell::RefCell`] does. Without that
//! check, a draw would change a borrowed slice, and `restore()` or a copy-on-write would free it.
//!
//! A draw counts as a writable view while it runs, because it can call back into Rust, for example
//! to read an image. That code can then neither view the pixels nor draw into them.
//!
//! [`Canvas`]: crate::Canvas
//! [`Surface`]: crate::Surface

use std::marker::PhantomData;
use std::ptr;

use skia_bindings::{self as sb, SkCanvas};

/// The value of `fPixelViews` while a writable view is open. A positive value counts read views.
const WRITABLE_VIEW: i32 = -1;

/// The value of `fPixelViews` that marks a canvas which forwards to a target, whose count applies.
const FORWARDS_TO_TARGET: i32 = i32::MIN;

/// Panics if a view of the canvas's pixels is open.
///
/// A call that may draw, or that may free or replace pixels, needs this check, or a [`CanvasLock`]
/// if it can call back into Rust.
///
/// # Safety
///
/// `canvas` must point to a live canvas.
#[inline]
pub unsafe fn assert_none_open(canvas: *mut SkCanvas) {
    let views = unsafe { open_views(canvas) };
    if views != 0 {
        panic_view_open(views);
    }
}

/// Panics if a writable view of the canvas's pixels is open.
///
/// Every call that only reads pixels needs this check.
///
/// # Safety
///
/// `canvas` must point to a live canvas.
#[inline]
pub unsafe fn assert_readable(canvas: *mut SkCanvas) {
    let views = unsafe { open_views(canvas) };
    if views < 0 {
        panic_view_open(views);
    }
}

/// Panics with the name of the value that has to be dropped before the canvas can be used.
#[cold]
fn panic_view_open(views: i32) -> ! {
    if views == WRITABLE_VIEW {
        panic!(
            "the canvas is in use: drop the `TopLayerPixels` first, or, inside of a callback that \
             Skia runs while it draws, use another canvas"
        );
    }
    panic!(
        "the canvas can't change while a `PixmapView` of its pixels exists ({views} open): drop \
         the view first"
    );
}

/// Returns the number of open read views of the canvas's pixels, or -1 for a writable one.
///
/// # Safety
///
/// `canvas` must point to a live canvas.
#[inline]
pub unsafe fn open_views(canvas: *mut SkCanvas) -> i32 {
    // Every draw comes through here, so the common case is a single comparison.
    if unsafe { (*canvas).fPixelViews } == 0 {
        return 0;
    }
    unsafe { (*counting_canvas(canvas)).fPixelViews }
}

/// Makes `canvas` use the count of the canvas it forwards to.
///
/// # Safety
///
/// `canvas` must point to a live canvas that `C_RustPaintFilterCanvas_new` created.
pub unsafe fn count_in_target(canvas: *mut SkCanvas) {
    unsafe { (*canvas).fPixelViews = FORWARDS_TO_TARGET };
}

/// Returns the canvas whose count applies to `canvas`.
#[cold]
unsafe fn counting_canvas(mut canvas: *mut SkCanvas) -> *mut SkCanvas {
    // A loop, because the target can forward, too.
    while unsafe { (*canvas).fPixelViews } == FORWARDS_TO_TARGET {
        canvas = unsafe { sb::C_RustPaintFilterCanvas_target(canvas) };
    }
    canvas
}

/// Keeps a view of a canvas's pixels counted as open until it is dropped.
///
/// It is neither `Send` nor `Sync`, because dropping it on another thread would change the count
/// while the canvas draws. If it is leaked, the canvas stays locked.
#[derive(Debug)]
pub struct OpenView<'canvas> {
    canvas: ptr::NonNull<SkCanvas>,
    pd: PhantomData<&'canvas SkCanvas>,
}

impl OpenView<'_> {
    /// Counts a read view. Panics if a writable view is open.
    ///
    /// # Safety
    ///
    /// `canvas` must point to a canvas that lives for the lifetime of the returned value.
    pub unsafe fn reading(canvas: *mut SkCanvas) -> Self {
        unsafe {
            assert_readable(canvas);
            let canvas = counting_canvas(canvas);
            let views = &raw mut (*canvas).fPixelViews;
            *views = (*views).checked_add(1).expect("too many leaked views");
            Self::new(canvas)
        }
    }

    /// Counts a writable view. Panics if any view is open.
    ///
    /// # Safety
    ///
    /// `canvas` must point to a canvas that lives for the lifetime of the returned value.
    #[inline]
    pub unsafe fn writing(mut canvas: *mut SkCanvas) -> Self {
        unsafe {
            assert_none_open(canvas);
            // Every draw comes through here, so the common case doesn't search the counting canvas.
            if (*canvas).fPixelViews != 0 {
                canvas = counting_canvas(canvas);
            }
            (*canvas).fPixelViews = WRITABLE_VIEW;
            Self::new(canvas)
        }
    }

    unsafe fn new(canvas: *mut SkCanvas) -> Self {
        Self {
            canvas: unsafe { ptr::NonNull::new_unchecked(canvas) },
            pd: PhantomData,
        }
    }
}

impl Drop for OpenView<'_> {
    #[inline]
    fn drop(&mut self) {
        let views = unsafe { &raw mut (*self.canvas.as_ptr()).fPixelViews };
        unsafe {
            if *views == WRITABLE_VIEW {
                *views = 0;
            } else {
                *views -= 1;
            }
        }
    }
}

/// Locks a canvas while a native call draws into it, or frees or replaces its pixels.
///
/// The lock is released when the value is dropped, so it has to live until the call returns.
#[derive(Debug)]
pub struct CanvasLock<'canvas> {
    canvas: *mut SkCanvas,
    _view: OpenView<'canvas>,
}

impl CanvasLock<'_> {
    /// Locks `canvas`. Panics if a view of its pixels is open or if it is locked.
    ///
    /// # Safety
    ///
    /// `canvas` must point to a canvas that lives for the lifetime of the returned value.
    #[inline]
    pub unsafe fn new(canvas: *mut SkCanvas) -> Self {
        Self {
            canvas,
            _view: unsafe { OpenView::writing(canvas) },
        }
    }

    /// Returns the locked canvas, to pass it to the native call.
    #[inline]
    pub fn ptr(&self) -> *mut SkCanvas {
        self.canvas
    }
}

/// Runs `callback` while `canvas` is unlocked, and locks it again if it was locked before.
///
/// A callback that Skia runs before it draws needs this to view the pixels of the canvas. Panics if
/// the callback leaves a view open, because Skia would draw while the view exists.
///
/// # Safety
///
/// `canvas` must point to a live canvas, and Skia must not be using its pixels.
pub unsafe fn unlocked<R>(canvas: *mut SkCanvas, callback: impl FnOnce() -> R) -> R {
    let views = unsafe { &raw mut (*counting_canvas(canvas)).fPixelViews };
    let views_before = unsafe { views.replace(0) };
    let result = callback();
    assert_eq!(
        unsafe { views.replace(views_before) },
        0,
        "a callback left a view of the canvas's pixels open"
    );
    result
}
