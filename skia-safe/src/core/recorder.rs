//! The [`Recorder`] trait for recording drawing commands, implemented by the borrowed
//! [`RecorderRef`] and by the [`OwnedRecorder`] that [`Context::make_recorder`] creates.

use std::fmt;
use std::marker::PhantomData;
use std::ptr::{self, NonNull};

use crate::{Context, prelude::*};
use skia_bindings::{self as sb, SkRecorder};

pub type Type = skia_bindings::SkRecorder_Type;
variant_name!(Type::CPU);

/// Records drawing commands for a backend.
///
/// Functions that can draw with several backends, such as [`crate::Image::make_subset`], take the
/// recorder of the backend to use. The trait can't be implemented outside of this crate.
pub trait Recorder: sealed::NativeRecorder + fmt::Debug {
    /// Returns the backend that this recorder records for.
    fn ty(&self) -> Type;
    // TODO: Wrap `cpuRecorder()`. Its type `skcpu::Recorder` is private since m159.
}

/// A recorder that belongs to another object, such as a GPU context, and borrows it.
///
/// Pass it to functions that take a [`Recorder`], such as [`crate::Image::make_subset`].
pub struct RecorderRef<'a> {
    // A pointer, because safe code could swap two native recorders behind mutable references.
    recorder: NonNull<SkRecorder>,
    owner: PhantomData<&'a mut SkRecorder>,
}

impl fmt::Debug for RecorderRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Recorder")
            .field("type", &self.ty())
            .finish()
    }
}

#[cfg(feature = "ganesh")]
impl RecorderRef<'_> {
    /// Creates a borrow of the native recorder at `recorder`.
    ///
    /// # Safety
    ///
    /// `recorder` must be null or point to a live recorder that stays valid for the lifetime of the
    /// returned value.
    ///
    /// # Panics
    ///
    /// Panics if `recorder` is null.
    pub(crate) unsafe fn from_ptr(recorder: *mut SkRecorder) -> Self {
        Self {
            recorder: NonNull::new(recorder).expect("the owner has a recorder"),
            owner: PhantomData,
        }
    }
}

impl Recorder for RecorderRef<'_> {
    fn ty(&self) -> Type {
        recorder_type(unsafe { self.recorder.as_ref() })
    }
}

impl sealed::NativeRecorder for RecorderRef<'_> {
    fn native_recorder(&mut self, _: sealed::Token) -> *mut SkRecorder {
        self.recorder.as_ptr()
    }
}

/// A recorder that [`Context::make_recorder`] created, deleted when this value drops.
///
/// It borrows the [`Context`], because a GPU recorder records into the context's GPU backend.
pub struct OwnedRecorder<'a> {
    recorder: RefHandle<SkRecorder>,
    context: PhantomData<&'a Context>,
}

impl NativeDelete for SkRecorder {
    unsafe fn delete(ptr: *mut Self) {
        unsafe { sb::C_SkRecorder_delete(ptr) }
    }
}

/// Makes dropping the recorder a use of the [`Context`] borrow, so the borrow checker rejects
/// dropping the context first. Without a `Drop` impl of its own, the recorder's borrow ends at its
/// last use, and the `SkRecorder` could be deleted after the `SkContext` that created it.
impl Drop for OwnedRecorder<'_> {
    fn drop(&mut self) {}
}

impl fmt::Debug for OwnedRecorder<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OwnedRecorder")
            .field("type", &self.ty())
            .finish()
    }
}

impl<'a> OwnedRecorder<'a> {
    /// Takes ownership of a recorder that `_context` created and borrows `_context` for as long as
    /// the recorder lives, or returns `None` when `ptr` is null.
    pub(crate) fn from_ptr(ptr: *mut SkRecorder, _context: &'a Context) -> Option<Self> {
        RefHandle::from_ptr(ptr).map(|recorder| Self {
            recorder,
            context: PhantomData,
        })
    }
}

impl Recorder for OwnedRecorder<'_> {
    fn ty(&self) -> Type {
        recorder_type(self.recorder.native())
    }
}

impl sealed::NativeRecorder for OwnedRecorder<'_> {
    fn native_recorder(&mut self, _: sealed::Token) -> *mut SkRecorder {
        self.recorder.native_ptr()
    }
}

/// Returns the native recorder of `recorder`, or null when `recorder` is `None`.
///
/// C++ functions that take an optional recorder need this pointer. It is valid for as long as the
/// borrow of the recorder.
pub(crate) fn native_recorder_or_null(recorder: Option<&mut dyn Recorder>) -> *mut SkRecorder {
    recorder.map_or(ptr::null_mut(), |recorder| {
        recorder.native_recorder(sealed::Token(()))
    })
}

pub(crate) fn recorder_type(recorder: &SkRecorder) -> Type {
    let mut ty = Type::CPU;
    unsafe {
        sb::C_SkRecorder_type(recorder, &mut ty);
    }
    ty
}

mod sealed {
    use skia_bindings::SkRecorder;

    /// Gives this crate access to the native recorder and keeps other crates from implementing
    /// [`super::Recorder`].
    pub trait NativeRecorder {
        /// Returns the native recorder, which is valid for as long as the borrow of `self`.
        fn native_recorder(&mut self, _: Token) -> *mut SkRecorder;
    }

    /// Proves that this module makes the call, because a `dyn Recorder` offers the functions of its
    /// supertraits to every crate.
    pub struct Token(pub(super) ());
}
