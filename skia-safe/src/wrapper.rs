//! FFI interoperability for skia-safe's wrapper types.
//!
//! This module is only meant to be used by external code. Internal code should continue to use the traits in
//! the `prelude` module.
use crate::prelude::*;

/// This trait supports the conversion of a wrapper into it's wrapped C/C++ pointer and back.
///
/// The wrapped value can be accessed through the functions `inner` and `inner_mut`.
///
/// # Safety
///
/// The native value `N` _should_ be treated as opaque, because its definition may change
/// without adhering to semantic versioning and depends on what the tool bindgen is able to generate.
///
/// Converting from a Rust wrapper to the wrapped value loses the automatic ability to free associated resources.
pub unsafe trait PointerWrapper<N>
where
    Self: Sized,
{
    /// Wraps a native pointer into a wrapper type.
    /// Returns `None` if the pointer is `null`.
    ///
    /// # Safety
    ///
    /// `ptr` must be null or point to a live and fully constructed `N`. The wrapper takes over the
    /// ownership of the object, or of one reference if `N` is reference counted. The caller must
    /// own what it hands over and must not release it again.
    ///
    /// The object and everything it points to must stay valid for as long as the wrapper or one of
    /// its clones exists, because safe functions use them without further checks.
    unsafe fn wrap(ptr: *mut N) -> Option<Self>;
    /// Unwraps the wrapper type into the native pointer.
    fn unwrap(self) -> *mut N;
    /// Access the wrapped pointer.
    fn inner(&self) -> &N;
    /// Access the wrapped pointer.
    ///
    /// Some native types store pointers into their own memory, and C++ writes through them.
    /// Calling C++ functions that modify such a type through the returned reference is undefined
    /// behavior in Rust, because a `&mut N` promises that nothing else writes to the object while
    /// the reference exists. For these calls, use [`PointerWrapper::unwrap`] and
    /// [`PointerWrapper::wrap`] to work with the raw pointer instead.
    ///
    /// # Safety
    ///
    /// Nothing else may read or write the object while the returned reference is in use, including
    /// clones of the wrapper and C++ objects that share it.
    ///
    /// The object must stay a valid `N` that the safe functions of the wrapper can use. It must not
    /// be moved out or exchanged, for example with [`std::mem::swap`], because `N` may be the base
    /// of a larger C++ object, or other objects may point into it.
    unsafe fn inner_mut(&mut self) -> &mut N;
}

/// A trait that supports the conversion from a C/C++ value into its Rust wrapper and back.
///
/// The wrapped value can be accessed through the functions `inner` and `inner_mut`.
///
/// This trait is implemented for all wrapper types that manage C++/C values in Rust without an pointer indirection.
///
/// # Safety
///
/// The native type `N` _should_ be treated as opaque, because its definition may change
/// without adhering to semantic versioning and depends on what the tool bindgen is able to generate.
///
/// Converting from a Rust wrapper to a wrapped value may lose the automatic ability to free associated memory.
pub unsafe trait ValueWrapper<N> {
    /// Wraps a C/C++ value into its Rust wrapper.
    ///
    /// # Safety
    ///
    /// `native` must be a fully constructed `N` that may be moved in memory. The wrapper takes over
    /// its ownership and destructs it, so the caller must not destruct the original or use another
    /// bitwise copy of it.
    ///
    /// Everything `native` points to must stay valid for as long as the wrapper or one of its clones
    /// exists, because safe functions use it without further checks.
    unsafe fn wrap(native: N) -> Self;
    /// Unwraps the wrapper into the C/C++ value, which the caller then has to destruct.
    fn unwrap(self) -> N;
    /// Returns a reference to the wrapped C/C++ value.
    fn inner(&self) -> &N;
    /// Returns a mutable reference to the wrapped C/C++ value.
    ///
    /// # Safety
    ///
    /// The value must stay a valid `N` that the safe functions of the wrapper can use, and
    /// everything the wrapper owns must still be owned by it only.
    unsafe fn inner_mut(&mut self) -> &mut N;
}

/// A trait that supports the conversion from a C/C++ value into its Rust wrapper and back.
///
/// The wrapped value can be accessed through the functions `inner` and `inner_mut`.
///
/// This trait is implemented for for all types that implement `NativeTransmutable<N>`.
///
/// # Safety
///
/// The native type `N` _should_ be treated as opaque, because its definition may change
/// without adhering to semantic versioning and depends on what the tool bindgen is able to generate.
///
/// Converting from a Rust wrapper to a wrapped value may lose the automatic ability to free associated memory.
pub unsafe trait NativeTransmutableWrapper<N> {
    /// Converts a C/C++ value into its Rust representation.
    ///
    /// # Safety
    ///
    /// The bits of `native` must be a valid value of the Rust type. If that type is an enum, for
    /// example, they must be one of its variants. Pointers in `native` must stay valid for as long
    /// as the Rust value or one of its copies exists, because safe functions may use them.
    unsafe fn wrap(native: N) -> Self;
    /// Converts the Rust value into its C/C++ representation.
    fn unwrap(self) -> N;
    /// Returns a reference to the C/C++ representation of the value.
    fn inner(&self) -> &N;
    /// Returns a mutable reference to the C/C++ representation of the value.
    ///
    /// # Safety
    ///
    /// What is written through the returned reference must fulfill the requirements of
    /// [`NativeTransmutableWrapper::wrap`].
    unsafe fn inner_mut(&mut self) -> &mut N;
}

/// A trait that supports the conversion from a C/C++ reference into its Rust wrapper and back.
///
/// The wrapped value can be accessed through the functions `inner` and `inner_mut`.
///
/// This trait is implemented for all wrapper types that wrap C/C++ references.
///
/// # Safety
///
/// The native type `N` _should_ be treated as opaque, because its definition may change
/// without adhering to semantic versioning and depends on what the tool bindgen is able to generate.
///
/// Converting from a Rust wrapper to a wrapped value may lose the automatic ability to free associated memory.
pub unsafe trait RefWrapper<N> {
    /// Wraps a reference to a C/C++ value into a reference to its Rust wrapper.
    ///
    /// # Safety
    ///
    /// `native` must be a fully constructed `N`. It and everything it points to must stay valid for
    /// as long as the returned reference or a clone of the wrapper exists, because safe functions use
    /// them without further checks.
    unsafe fn wrap_ref(native: &N) -> &Self;
    /// Wraps a mutable reference to a C/C++ value into a mutable reference to its Rust wrapper.
    ///
    /// # Safety
    ///
    /// The requirements of [`RefWrapper::wrap_ref`] apply. `native` must also be a value that may be
    /// moved in memory and must not be the base of a larger C++ object, because safe code can
    /// exchange it with another one, for example with [`std::mem::swap`].
    unsafe fn wrap_mut(native: &mut N) -> &mut Self;
    /// Returns a reference to the wrapped C/C++ value.
    fn inner(&self) -> &N;
    /// Returns a mutable reference to the wrapped C/C++ value.
    ///
    /// # Safety
    ///
    /// The value must stay a valid `N` that the safe functions of the wrapper can use, and
    /// everything the wrapper owns must still be owned by it only.
    unsafe fn inner_mut(&mut self) -> &mut N;
}

//
// Handle<N>
//

unsafe impl<N> ValueWrapper<N> for Handle<N>
where
    N: NativeDrop,
{
    unsafe fn wrap(native: N) -> Self
    where
        N: NativeDrop,
    {
        Self::from_native_c(native)
    }

    fn unwrap(self) -> N {
        self.into_native()
    }

    fn inner(&self) -> &N {
        self.native()
    }

    unsafe fn inner_mut(&mut self) -> &mut N {
        self.native_mut()
    }
}

unsafe impl<N> RefWrapper<N> for Handle<N>
where
    N: NativeDrop,
{
    unsafe fn wrap_ref(native: &N) -> &Self {
        Self::from_native_ref(native)
    }

    unsafe fn wrap_mut(native: &mut N) -> &mut Self {
        Self::from_native_ref_mut(native)
    }

    fn inner(&self) -> &N {
        self.native()
    }

    unsafe fn inner_mut(&mut self) -> &mut N {
        self.native_mut()
    }
}

//
// RefHandle<N>
//

unsafe impl<N> PointerWrapper<N> for RefHandle<N>
where
    N: NativeDelete,
{
    unsafe fn wrap(ptr: *mut N) -> Option<Self> {
        Self::from_ptr(ptr)
    }

    fn unwrap(self) -> *mut N {
        self.into_ptr()
    }

    fn inner(&self) -> &N {
        self.native()
    }

    unsafe fn inner_mut(&mut self) -> &mut N {
        unsafe { &mut *self.native_ptr() }
    }
}

//
// RCHandle<N>
//

unsafe impl<N> PointerWrapper<N> for RCHandle<N>
where
    N: NativeRefCounted,
{
    unsafe fn wrap(ptr: *mut N) -> Option<Self> {
        Self::from_ptr(ptr)
    }

    fn unwrap(self) -> *mut N {
        self.into_ptr()
    }

    fn inner(&self) -> &N {
        self.native()
    }

    unsafe fn inner_mut(&mut self) -> &mut N {
        self.native_mut()
    }
}

//
// NativeTransmutable<N>
//

unsafe impl<N, T> NativeTransmutableWrapper<N> for T
where
    N: Sized,
    T: Sized,
    T: NativeTransmutable<N>,
{
    unsafe fn wrap(native: N) -> Self {
        Self::from_native_c(native)
    }

    fn unwrap(self) -> N {
        Self::into_native(self)
    }

    fn inner(&self) -> &N {
        self.native()
    }

    unsafe fn inner_mut(&mut self) -> &mut N {
        self.native_mut()
    }
}
