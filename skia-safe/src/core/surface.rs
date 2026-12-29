//! Describes a drawing destination: a [`Surface`] manages the pixels or GPU resources that a
//! [`crate::Canvas`] draws into.

use std::marker::PhantomData;
use std::{error, fmt, ptr};

use skia_bindings::{self as sb, SkRefCntBase, SkSurface};

use crate::gpu;
use crate::image::read_pixels_callback;
use crate::pixel_views;
use crate::prelude::*;
use crate::recorder::{self, recorder_type};
use crate::{
    Bitmap, Canvas, ColorSpace, IPoint, IRect, ISize, Image, ImageInfo, Paint, Pixmap, PixmapView,
    Point, ReadPixelsError, SamplingOptions, SurfaceProps, YUVColorSpace,
};

pub use crate::image::{AsyncReadResult, RescaleGamma, RescaleMode};

pub mod surfaces {
    //! Factory functions for creating [`crate::Surface`]s, e.g. raster, null, and GPU-backed
    //! surfaces.
    use skia_bindings::{self as sb};

    use super::WrappedSurface;
    use crate::prelude::*;
    use crate::{ISize, ImageInfo, Pixmap, Surface, SurfaceProps};

    pub use sb::SkSurfaces_BackendSurfaceAccess as BackendSurfaceAccess;
    variant_name!(BackendSurfaceAccess::Present);

    /// Returns [`Surface`] without backing pixels. Drawing to [`crate::Canvas`] returned from
    /// [`Surface`] has no effect. Calling [`Surface::image_snapshot()`] on returned [`Surface`]
    /// returns `None`.
    ///
    /// * `width` - one or greater
    /// * `height` - one or greater
    ///
    /// Returns: [`Surface`] if width and height are positive; otherwise, `None`
    ///
    /// Example (C++): <https://fiddle.skia.org/c/@Surface_MakeNull>
    pub fn null(size: impl Into<ISize>) -> Option<Surface> {
        let size = size.into();
        Surface::from_ptr(unsafe { sb::C_SkSurfaces_Null(size.width, size.height) })
    }

    /// Allocates raster [`Surface`]. [`crate::Canvas`] returned by [`Surface`] draws directly into
    /// pixels. Allocates and zeroes pixel memory. Pixel memory size is height times width times
    /// four. Pixel memory is deleted when [`Surface`] is deleted.
    ///
    /// Internally, sets [`ImageInfo`] to width, height, native color type, and
    /// [`crate::AlphaType::Premul`].
    ///
    /// [`Surface`] is returned if width and height are greater than zero.
    ///
    /// Use to create [`Surface`] that matches [`crate::PMColor`], the native pixel arrangement on
    /// the platform. [`Surface`] drawn to output device skips converting its pixel format.
    ///
    /// * `width` - pixel column count; must be greater than zero
    /// * `height` - pixel row count; must be greater than zero
    /// * `surface_props` - LCD striping orientation and setting for device independent fonts; may
    ///    be `None`
    ///
    /// Returns: [`Surface`] if all parameters are valid; otherwise, `None`
    pub fn raster_n32_premul(size: impl Into<ISize>) -> Option<Surface> {
        raster(&ImageInfo::new_n32_premul(size, None), None, None)
    }

    /// Allocates raster [`Surface`]. [`crate::Canvas`] returned by [`Surface`] draws directly into
    /// pixels. Allocates and zeroes pixel memory. Pixel memory size is `image_info.height()` times
    /// `row_bytes`, or times `image_info.min_row_bytes()` if `row_bytes` is zero. Pixel memory is
    /// deleted when [`Surface`] is deleted.
    ///
    /// [`Surface`] is returned if all parameters are valid. Valid parameters include: info
    /// dimensions are greater than zero; info contains [`crate::ColorType`] and
    /// [`crate::AlphaType`] supported by raster surface; `row_bytes` is large enough to contain
    /// info width pixels of [`crate::ColorType`], or is zero.
    ///
    /// If `row_bytes` is zero, a suitable value will be chosen internally.
    ///
    /// * `image_info` - width, height, [`crate::ColorType`], [`crate::AlphaType`],
    ///                      [`crate::ColorSpace`], of raster surface; width and height must be
    ///                      greater than zero
    /// * `row_bytes` - interval from one [`Surface`] row to the next; may be zero
    /// * `surface_props` - LCD striping orientation and setting for device independent fonts; may
    ///   be `None`
    ///
    /// Returns: [`Surface`] if all parameters are valid; otherwise, `None`
    pub fn raster(
        image_info: &ImageInfo,
        row_bytes: impl Into<Option<usize>>,
        surface_props: Option<&SurfaceProps>,
    ) -> Option<Surface> {
        Surface::from_ptr(unsafe {
            sb::C_SkSurfaces_Raster(
                image_info.native(),
                row_bytes.into().unwrap_or_default(),
                surface_props.native_ptr_or_null(),
            )
        })
    }

    /// Allocates raster [`Surface`]. [`crate::Canvas`] returned by [`Surface`] draws directly into
    /// pixels.
    ///
    /// [`Surface`] is returned if all parameters are valid. Valid parameters include: info
    /// dimensions are greater than zero; info contains [`crate::ColorType`] and
    /// [`crate::AlphaType`] supported by raster surface; pixels is not `None`; `row_bytes` is large
    /// enough to contain info width pixels of [`crate::ColorType`].
    ///
    /// Pixel buffer size should be info height times computed `row_bytes`. Pixels are not
    /// initialized. To access pixels after drawing, [`Surface::peek_pixels()`] or
    /// [`Surface::read_pixels()`].
    ///
    /// * `image_info` - width, height, [`crate::ColorType`], [`crate::AlphaType`],
    ///                      [`crate::ColorSpace`], of raster surface; width and height must be
    ///                      greater than zero
    /// * `pixels` - pointer to destination pixels buffer
    /// * `row_bytes` - interval from one [`Surface`] row to the next
    /// * `surface_props` - LCD striping orientation and setting for device independent fonts; may
    ///                      be `None`
    ///
    /// Returns: [`WrappedSurface`] if all parameters are valid; otherwise, `None`
    pub fn wrap_pixels<'pixels>(
        image_info: &ImageInfo,
        pixels: &'pixels mut [u8],
        row_bytes: impl Into<Option<usize>>,
        surface_props: Option<&SurfaceProps>,
    ) -> Option<WrappedSurface<'pixels>> {
        let row_bytes = row_bytes
            .into()
            .unwrap_or_else(|| image_info.min_row_bytes());

        wrap_pixmap(Pixmap::new(image_info, pixels, row_bytes)?, surface_props)
    }

    /// Allocates a raster [`Surface`] that draws directly into the pixels of `pixmap`, for example
    /// into a [`crate::Bitmap`] or a part of it. See [`wrap_pixels()`].
    ///
    /// - `pixmap` pixels to draw into, for example from [`crate::Bitmap::peek_pixels_mut()`]
    /// - `surface_props` LCD striping orientation and setting for device independent fonts
    ///
    /// Returns `None` if a raster surface doesn't support the [`ImageInfo`] of `pixmap`.
    // By value, because the surface needs the pixels for `'pixels`.
    pub fn wrap_pixmap<'pixels>(
        pixmap: Pixmap<'pixels>,
        surface_props: Option<&SurfaceProps>,
    ) -> Option<WrappedSurface<'pixels>> {
        Surface::from_ptr(unsafe {
            sb::C_SkSurfaces_WrapPixels(
                pixmap.info().native(),
                pixmap.writable_addr(),
                pixmap.row_bytes(),
                surface_props.native_ptr_or_null(),
            )
        })
        .map(WrappedSurface::new)
    }

    // TODO: WrapPixelsReleaseProc()?
}

/// ContentChangeMode members are parameters to [`Surface::notify_content_will_change()`].
pub use skia_bindings::SkSurface_ContentChangeMode as ContentChangeMode;
variant_name!(ContentChangeMode::Retain);

pub use skia_bindings::SkSurface_BackendHandleAccess as BackendHandleAccess;
#[cfg(feature = "ganesh")]
variant_name!(BackendHandleAccess::FlushWrite);

/// [`Surface`] is responsible for managing the pixels that a canvas draws into. The pixels can be
/// allocated either in CPU memory (a raster surface) or on the GPU (a `RenderTarget` surface).
/// [`Surface`] takes care of allocating a [`Canvas`] that will draw into the surface. Call
/// [`Surface::canvas()`] to use that canvas (but don't delete it, it is owned by the surface).
/// [`Surface`] always has non-zero dimensions. If there is a request for a new surface, and either
/// of the requested dimensions are zero, then `None` will be returned.
pub type Surface = RCHandle<SkSurface>;
require_type_equality!(sb::SkSurface_INHERITED, sb::SkRefCnt);

impl NativeRefCountedBase for SkSurface {
    type Base = SkRefCntBase;
}

// Surfaces on the GPU share their context with the sending thread. A raster surface shares only its
// pixels, and only with images. Skia copies them before the surface changes while an image exists.
unsafe impl ConditionallySend for Surface {
    fn can_send(&self) -> bool {
        self.is_unique() && self.is_raster()
    }
}

impl Surface {
    /// Returns `true` if the pixels of the surface are in main memory.
    fn is_raster(&self) -> bool {
        let recorder = unsafe { self.native().baseRecorder().as_ref() };
        recorder.is_some_and(|recorder| recorder_type(recorder) == recorder::Type::CPU)
    }
}

impl fmt::Debug for Surface {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Surface")
            // self must be mutable (this goes through Canvas).
            // .field("image_info", &self.image_info())
            // .field("generation_id", &self.generation_id())
            .field("props", &self.props())
            .finish()
    }
}

impl Surface {
    /// Allocates raster [`Surface`]. [`Canvas`] returned by [`Surface`] draws directly into pixels.
    ///
    /// [`Surface`] is returned if all parameters are valid.
    /// Valid parameters include:
    /// info dimensions are greater than zero;
    /// info contains [`crate::ColorType`] and [`crate::AlphaType`] supported by raster surface;
    /// pixels is not `None`;
    /// `row_bytes` is large enough to contain info width pixels of [`crate::ColorType`].
    ///
    /// Pixel buffer size should be info height times computed `row_bytes`.
    /// Pixels are not initialized.
    /// To access pixels after drawing, [`Self::peek_pixels()`] or [`Self::read_pixels()`].
    ///
    /// * `image_info` - width, height, [`crate::ColorType`], [`crate::AlphaType`], [`crate::ColorSpace`],
    ///                      of raster surface; width and height must be greater than zero
    /// * `pixels` - pointer to destination pixels buffer
    /// * `row_bytes` - interval from one [`Surface`] row to the next
    /// * `surface_props` - LCD striping orientation and setting for device independent fonts;
    ///                      may be `None`
    ///
    /// Returns: [`Surface`] if all parameters are valid; otherwise, `None`
    #[deprecated(since = "0.64.0", note = "use surfaces::wrap_pixels()")]
    pub fn new_raster_direct<'pixels>(
        image_info: &ImageInfo,
        pixels: &'pixels mut [u8],
        row_bytes: impl Into<Option<usize>>,
        surface_props: Option<&SurfaceProps>,
    ) -> Option<WrappedSurface<'pixels>> {
        surfaces::wrap_pixels(image_info, pixels, row_bytes, surface_props)
    }

    /// Allocates raster [`Surface`]. [`Canvas`] returned by [`Surface`] draws directly into pixels.
    /// Allocates and zeroes pixel memory. Pixel memory size is `image_info.height()` times
    /// `row_bytes`, or times `image_info.min_row_bytes()` if `row_bytes` is zero.
    /// Pixel memory is deleted when [`Surface`] is deleted.
    ///
    /// [`Surface`] is returned if all parameters are valid.
    /// Valid parameters include:
    /// info dimensions are greater than zero;
    /// info contains [`crate::ColorType`] and [`crate::AlphaType`] supported by raster surface;
    /// `row_bytes` is large enough to contain info width pixels of [`crate::ColorType`], or is zero.
    ///
    /// If `row_bytes` is zero, a suitable value will be chosen internally.
    ///
    /// * `image_info` - width, height, [`crate::ColorType`], [`crate::AlphaType`], [`crate::ColorSpace`],
    ///                      of raster surface; width and height must be greater than zero
    /// * `row_bytes` - interval from one [`Surface`] row to the next; may be zero
    /// * `surface_props` - LCD striping orientation and setting for device independent fonts;
    ///                      may be `None`
    ///
    /// Returns: [`Surface`] if all parameters are valid; otherwise, `None`
    #[deprecated(since = "0.64.0", note = "use surfaces::raster()")]
    pub fn new_raster(
        image_info: &ImageInfo,
        row_bytes: impl Into<Option<usize>>,
        surface_props: Option<&SurfaceProps>,
    ) -> Option<Self> {
        surfaces::raster(image_info, row_bytes, surface_props)
    }

    /// Allocates raster [`Surface`]. [`Canvas`] returned by [`Surface`] draws directly into pixels.
    /// Allocates and zeroes pixel memory. Pixel memory size is height times width times
    /// four. Pixel memory is deleted when [`Surface`] is deleted.
    ///
    /// Internally, sets [`ImageInfo`] to width, height, native color type, and
    /// [`crate::AlphaType::Premul`].
    ///
    /// [`Surface`] is returned if width and height are greater than zero.
    ///
    /// Use to create [`Surface`] that matches [`crate::PMColor`], the native pixel arrangement on
    /// the platform. [`Surface`] drawn to output device skips converting its pixel format.
    ///
    /// * `width` - pixel column count; must be greater than zero
    /// * `height` - pixel row count; must be greater than zero
    /// * `surface_props` - LCD striping orientation and setting for device independent
    ///                      fonts; may be `None`
    ///
    /// Returns: [`Surface`] if all parameters are valid; otherwise, `None`
    #[deprecated(since = "0.64.0", note = "use surfaces::raster_n32_premul()")]
    pub fn new_raster_n32_premul(size: impl Into<ISize>) -> Option<Self> {
        surfaces::raster_n32_premul(size)
    }
}

impl Surface {
    /// Returns [`Surface`] without backing pixels. Drawing to [`Canvas`] returned from [`Surface`]
    /// has no effect. Calling [`Self::image_snapshot()`] on returned [`Surface`] returns `None`.
    ///
    /// * `width` - one or greater
    /// * `height` - one or greater
    ///
    /// Returns: [`Surface`] if width and height are positive; otherwise, `None`
    ///
    #[deprecated(since = "0.64.0", note = "use surfaces::null()")]
    pub fn new_null(size: impl Into<ISize>) -> Option<Self> {
        surfaces::null(size)
    }

    /// Returns pixel count in each row; may be zero or greater.
    ///
    /// Returns: number of pixel columns
    pub fn width(&self) -> i32 {
        unsafe { sb::C_SkSurface_width(self.native()) }
    }

    /// Returns pixel row count; may be zero or greater.
    ///
    /// Returns: number of pixel rows
    ///
    pub fn height(&self) -> i32 {
        unsafe { sb::C_SkSurface_height(self.native()) }
    }

    /// Returns an [`ImageInfo`] describing the surface.
    pub fn image_info(&self) -> ImageInfo {
        let mut info = ImageInfo::default();
        unsafe { sb::C_SkSurface_imageInfo(self.native(), info.native_mut()) };
        info
    }

    /// Returns unique value identifying the content of [`Surface`]. Returned value changes
    /// each time the content changes. Content is changed by drawing, or by calling
    /// [`Self::notify_content_will_change()`].
    ///
    /// Returns: unique content identifier
    ///
    /// Example (C++): <https://fiddle.skia.org/c/@Surface_notifyContentWillChange>
    pub fn generation_id(&mut self) -> u32 {
        unsafe { self.native_mut().generationID() }
    }

    /// Notifies that [`Surface`] contents will be changed by code outside of Skia.
    /// Subsequent calls to [`Self::generation_id()`] return a different value.
    ///
    /// Example (C++): <https://fiddle.skia.org/c/@Surface_notifyContentWillChange>
    pub fn notify_content_will_change(&mut self, mode: ContentChangeMode) -> &mut Self {
        unsafe { self.native_mut_for_writing().notifyContentWillChange(mode) }
        self
    }
}

#[cfg(not(feature = "ganesh"))]
impl Surface {
    /// Returns the recording context being used by the [`Surface`].
    pub fn recording_context(&self) -> Option<gpu::RecordingContext> {
        None
    }

    /// Returns the recording context being used by the [`Surface`].
    pub fn direct_context(&self) -> Option<gpu::DirectContext> {
        None
    }
}

#[cfg(feature = "ganesh")]
impl Surface {
    /// Returns the recording context being used by the [`Surface`].
    ///
    /// Returns: the recording context, if available; `None` otherwise
    pub fn recording_context(&self) -> Option<gpu::RecordingContext> {
        gpu::RecordingContext::from_unshared_ptr(unsafe { self.native().recordingContext() })
    }

    /// rust-skia helper, not in Skia
    pub fn direct_context(&self) -> Option<gpu::DirectContext> {
        self.recording_context()
            .and_then(|mut ctx| ctx.as_direct_context())
    }

    // TODO: support variant with TextureReleaseProc and ReleaseContext

    /// If the surface was made via [`crate::gpu::ganesh::surface_ganesh::wrap_backend_texture()`] then it's backing texture may be
    /// substituted with a different texture. The contents of the previous backing texture are
    /// copied into the new texture. [`Canvas`] state is preserved. The original sample count is
    /// used. The [`gpu::BackendFormat`] and dimensions of replacement texture must match that of
    /// the original.
    ///
    /// * `backend_texture` - the new backing texture for the surface
    pub fn replace_backend_texture(
        &mut self,
        backend_texture: &gpu::BackendTexture,
        origin: gpu::SurfaceOrigin,
    ) -> bool {
        self.replace_backend_texture_with_mode(backend_texture, origin, ContentChangeMode::Retain)
    }

    /// If the surface was made via [`crate::gpu::ganesh::surface_ganesh::wrap_backend_texture()`] then it's backing texture may be
    /// substituted with a different texture. The contents of the previous backing texture are
    /// copied into the new texture. [`Canvas`] state is preserved. The original sample count is
    /// used. The [`gpu::BackendFormat`] and dimensions of replacement texture must match that of
    /// the original.
    ///
    /// * `backend_texture` - the new backing texture for the surface
    /// * `mode` - Retain or discard current Content
    pub fn replace_backend_texture_with_mode(
        &mut self,
        backend_texture: &gpu::BackendTexture,
        origin: gpu::SurfaceOrigin,
        mode: impl Into<Option<ContentChangeMode>>,
    ) -> bool {
        unsafe {
            sb::C_SkSurface_replaceBackendTexture(
                self.native_mut_for_writing(),
                backend_texture.native(),
                origin,
                mode.into().unwrap_or(ContentChangeMode::Retain),
            )
        }
    }
}

impl Surface {
    /// Returns [`Canvas`] that draws into [`Surface`]. Subsequent calls return the same [`Canvas`].
    /// [`Canvas`] returned is managed and owned by [`Surface`], and is deleted when [`Surface`]
    /// is deleted.
    ///
    /// Returns: drawing [`Canvas`] for [`Surface`]
    ///
    /// Example (C++): <https://fiddle.skia.org/c/@Surface_getCanvas>
    pub fn canvas(&mut self) -> &Canvas {
        unsafe { Canvas::borrow_from_native(self.native_mut().getCanvas()) }
    }

    // TODO: capabilities()

    // TODO: why is self mutable here?

    /// Returns a compatible [`Surface`], or `None`. Returned [`Surface`] contains
    /// the same raster, GPU, or null properties as the original. Returned [`Surface`]
    /// does not share the same pixels.
    ///
    /// Returns `None` if `image_info` width or height are zero, or if `image_info`
    /// is incompatible with [`Surface`].
    ///
    /// * `image_info` - width, height, [`crate::ColorType`], [`crate::AlphaType`], [`crate::ColorSpace`],
    ///                   of [`Surface`]; width and height must be greater than zero
    ///
    /// Returns: compatible [`Surface`] or `None`
    ///
    /// Example (C++): <https://fiddle.skia.org/c/@Surface_makeSurface>
    pub fn new_surface(&mut self, image_info: &ImageInfo) -> Option<Self> {
        Self::from_ptr(unsafe {
            sb::C_SkSurface_makeSurface(self.native_mut(), image_info.native())
        })
    }

    /// Calls [`Self::new_surface()`] with the same [`ImageInfo`] as this surface, but with the
    /// specified width and height.
    pub fn new_surface_with_dimensions(&mut self, dim: impl Into<ISize>) -> Option<Self> {
        let dim = dim.into();
        Self::from_ptr(unsafe {
            sb::C_SkSurface_makeSurface2(self.native_mut(), dim.width, dim.height)
        })
    }

    /// Returns [`Image`] capturing [`Surface`] contents. Subsequent drawing to [`Surface`] contents
    /// are not captured. [`Image`] allocation is accounted for if [`Surface`] was created with
    /// [`gpu::Budgeted::Yes`].
    ///
    /// Returns: [`Image`] initialized with [`Surface`] contents
    ///
    /// Example (C++): <https://fiddle.skia.org/c/@Surface_makeImageSnapshot>
    pub fn image_snapshot(&mut self) -> Image {
        Image::from_ptr(unsafe {
            sb::C_SkSurface_makeImageSnapshot(self.native_mut_for_reading(), ptr::null())
        })
        .unwrap()
    }

    /// Returns an [`Image`] capturing the current [`Surface`] contents. However, the contents of the
    /// [`Image`] are only valid as long as no other writes to the [`Surface`] occur. If writes to the
    /// original [`Surface`] happen then contents of the [`Image`] are undefined. However, continued use
    /// of the [`Image`] should not cause crashes or similar fatal behavior.
    ///
    /// This API is useful for cases where the client either immediately destroys the [`Surface`]
    /// after the [`Image`] is created or knows they will destroy the [`Image`] before writing to the
    /// [`Surface`] again.
    ///
    /// This API can be more performant than [`Self::image_snapshot()`] as it never does an internal copy
    /// of the data assuming the user frees either the [`Image`] or [`Surface`] as described above.
    pub fn make_temporary_image(&mut self) -> Option<Image> {
        Image::from_ptr(unsafe {
            sb::C_SkSurface_makeTemporaryImage(self.native_mut_for_reading())
        })
    }

    // TODO: combine this function with image_snapshot and make bounds optional()?

    /// Like the no-parameter version, this returns an image of the current surface contents.
    /// This variant takes a rectangle specifying the subset of the surface that is of interest.
    /// These bounds will be sanitized before being used.
    /// - If bounds extends beyond the surface, it will be trimmed to just the intersection of
    ///   it and the surface.
    /// - If bounds does not intersect the surface, then this returns `None`.
    /// - If bounds == the surface, then this is the same as calling the no-parameter variant.
    ///
    /// Example (C++): <https://fiddle.skia.org/c/@Surface_makeImageSnapshot_2>
    pub fn image_snapshot_with_bounds(&mut self, bounds: impl AsRef<IRect>) -> Option<Image> {
        let bounds = bounds.as_ref();
        Image::from_ptr(unsafe {
            sb::C_SkSurface_makeImageSnapshot(self.native_mut_for_reading(), bounds.native())
        })
    }

    /// Draws [`Surface`] contents to canvas, with its top-left corner at `(offset.x, offset.y)`.
    ///
    /// If [`Paint`] paint is not `None`, apply [`crate::ColorFilter`], alpha, [`crate::ImageFilter`], and [`crate::BlendMode`].
    ///
    /// * `canvas` - [`Canvas`] drawn into
    /// * `offset.x` - horizontal offset in [`Canvas`]
    /// * `offset.y` - vertical offset in [`Canvas`]
    /// * `sampling` - what technique to use when sampling the surface pixels
    /// * `paint` - [`Paint`] containing [`crate::BlendMode`], [`crate::ColorFilter`], [`crate::ImageFilter`],
    ///                and so on; or `None`
    ///
    /// Example (C++): <https://fiddle.skia.org/c/@Surface_draw>
    pub fn draw(
        &mut self,
        canvas: &Canvas,
        offset: impl Into<Point>,
        sampling: impl Into<SamplingOptions>,
        paint: Option<&Paint>,
    ) {
        let offset = offset.into();
        let sampling = sampling.into();
        // A picture that records this draw must not change with the surface, so it gets an image
        // that keeps its pixels.
        if self.is_raster() {
            if let Some(image) = self.make_temporary_image() {
                canvas.draw_image_with_sampling_options(image, offset, sampling, paint);
            }
            return;
        }
        unsafe {
            self.native_mut_for_reading().draw(
                canvas.lock().ptr(),
                offset.x,
                offset.y,
                sampling.native(),
                paint.native_ptr_or_null(),
            )
        }
    }

    /// Returns the pixels of [`Surface`] for reading, or `None` if the pixel address is not
    /// available.
    ///
    /// Every call that may change the pixels panics until the returned [`PixmapView`] is dropped,
    /// also one through a clone of this [`Surface`].
    ///
    /// Use [`Self::peek_pixels_mut()`] to write to the pixels.
    ///
    /// Example (C++): <https://fiddle.skia.org/c/@Surface_peekPixels>
    // `&self`, so that one expression can compare the pixels of two views. The count of the open
    // views in the canvas prevents changes through a clone.
    pub fn peek_pixels(&self) -> Option<PixmapView<'_>> {
        unsafe { Canvas::borrow_from_native((*self.native_mut_force()).getCanvas()) }.peek_pixels()
    }

    /// Returns the pixels of [`Surface`] for reading and writing. This is a rust-skia specific
    /// function.
    ///
    /// Copies the pixels first if a snapshot shares them, so that the snapshot does not change.
    ///
    /// # Errors
    ///
    /// Returns [`SurfaceNotWritable`] with the reason why the pixels can't be written.
    pub fn peek_pixels_mut(&mut self) -> Result<Pixmap<'_>, SurfaceNotWritable> {
        use SurfaceNotWritable::{Cloned, LayerActive, NoPixels};

        if !unsafe { NativeRefCounted::unique(self.native()) } {
            return Err(Cloned);
        }
        let canvas = self.canvas();
        if canvas.peek_pixels().is_none() {
            return Err(NoPixels);
        }
        // Writing must not change earlier snapshots. `accessTopLayerPixels()` separates them from
        // the surface, which moves its pixels, so the address is read afterwards.
        canvas.access_top_layer_pixels().ok_or(LayerActive)?;
        let base_addr = canvas.peek_pixels().ok_or(NoPixels)?.addr();
        let mut top_layer = canvas.access_top_layer_pixels().ok_or(LayerActive)?;
        if top_layer.pixels_mut().as_ptr().cast() != base_addr {
            return Err(LayerActive);
        }
        // Nothing else can draw into the borrowed pixels, because the surface has no other handle.
        unsafe { top_layer.into_unlocked_pixmap() }.ok_or(NoPixels)
    }

    // TODO: why is self mut?

    /// Copies [`crate::Rect`] of pixels to dst.
    ///
    /// Source [`crate::Rect`] corners are (`src.x`, `src.y`) and [`Surface`] `(width(), height())`.
    /// Destination [`crate::Rect`] corners are `(0, 0)` and `(dst.width(), dst.
    /// height())`.
    /// Copies each readable pixel intersecting both rectangles, without scaling,
    /// converting to [`Pixmap::color_type()`] and [`Pixmap::alpha_type()`] if required.
    ///
    /// Pixels are readable when [`Surface`] is raster, or backed by a Ganesh GPU backend. Graphite
    /// has deprecated this API in favor of the equivalent asynchronous API on
    /// `skgpu::graphite::Context` (with an optional explicit synchonization).
    ///
    /// The destination pixel storage must be allocated by the caller.
    ///
    /// Pixel values are converted only if [`crate::ColorType`] and [`crate::AlphaType`]
    /// do not match. Only pixels within both source and destination rectangles
    /// are copied. dst contents outside [`crate::Rect`] intersection are unchanged.
    ///
    /// Pass negative values for `src.x` or `src.y` to offset pixels across or down destination.
    ///
    /// Does not copy, and returns `false` if:
    /// - Source and destination rectangles do not intersect.
    /// - [`Pixmap`] pixels could not be allocated.
    /// - `dst.row_bytes()` is too small to contain one row of pixels.
    ///
    /// * `dst` - storage for pixels copied from [`Surface`]
    /// * `src_x` - offset into readable pixels on x-axis; may be negative
    /// * `src_y` - offset into readable pixels on y-axis; may be negative
    ///
    /// Returns: `true` if pixels were copied
    ///
    /// Example (C++): <https://fiddle.skia.org/c/@Surface_readPixels>
    pub fn read_pixels_to_pixmap(&mut self, dst: &mut Pixmap, src: impl Into<IPoint>) -> bool {
        let src = src.into();
        unsafe {
            self.native_mut_for_reading()
                .readPixels(dst.native(), src.x, src.y)
        }
    }

    /// Copies [`crate::Rect`] of pixels from [`Canvas`] into `dst_pixels`.
    ///
    /// Source [`crate::Rect`] corners are (`src.x`, `src.y`) and [`Surface`] (width(), height()).
    /// Destination [`crate::Rect`] corners are (0, 0) and (`dst_info`.width(), `dst_info`.height()).
    /// Copies each readable pixel intersecting both rectangles, without scaling,
    /// converting to `dst_info_color_type()` and `dst_info_alpha_type()` if required.
    ///
    /// Pixels are readable when [`Surface`] is raster, or backed by a Ganesh GPU backend. Graphite
    /// has deprecated this API in favor of the equivalent asynchronous API on
    /// `skgpu::graphite::Context` (with an optional explicit synchonization).
    ///
    /// The destination pixel storage must be allocated by the caller.
    ///
    /// Pixel values are converted only if [`crate::ColorType`] and [`crate::AlphaType`]
    /// do not match. Only pixels within both source and destination rectangles
    /// are copied. `dst_pixels` contents outside [`crate::Rect`] intersection are unchanged.
    ///
    /// Pass negative values for `src.x` or `src.y` to offset pixels across or down destination.
    ///
    /// Does not copy, and returns `false` if:
    /// - Source and destination rectangles do not intersect.
    /// - [`Surface`] pixels could not be converted to `dst_info.color_type()` or `dst_info.alpha_type()`.
    /// - `dst_row_bytes` is too small to contain one row of pixels.
    ///
    /// * `dst_info` - width, height, [`crate::ColorType`], and [`crate::AlphaType`] of `dst_pixels`
    /// * `dst_pixels` - storage for pixels; `dst_info.height()` times `dst_row_bytes`, or larger
    /// * `dst_row_bytes` - size of one destination row; `dst_info.width()` times pixel size, or larger
    /// * `src.x` - offset into readable pixels on x-axis; may be negative
    /// * `src.y` - offset into readable pixels on y-axis; may be negative
    ///
    /// Returns: `true` if pixels were copied
    pub fn read_pixels(
        &mut self,
        dst_info: &ImageInfo,
        dst_pixels: &mut [u8],
        dst_row_bytes: usize,
        src: impl Into<IPoint>,
    ) -> bool {
        if !dst_info.valid_pixels(dst_row_bytes, dst_pixels) {
            return false;
        }
        let src = src.into();
        unsafe {
            self.native_mut_for_reading().readPixels1(
                dst_info.native(),
                dst_pixels.as_mut_ptr() as _,
                dst_row_bytes,
                src.x,
                src.y,
            )
        }
    }

    // TODO: why is self mut?

    /// Copies [`crate::Rect`] of pixels from [`Surface`] into bitmap.
    ///
    /// Source [`crate::Rect`] corners are (`src.x`, `src.y`) and [`Surface`] (width(), height()).
    /// Destination [`crate::Rect`] corners are `(0, 0)` and `(bitmap.width(), bitmap.height())`.
    /// Copies each readable pixel intersecting both rectangles, without scaling,
    /// converting to `bitmap.color_type()` and `bitmap.alpha_type()` if required.
    ///
    /// Pixels are readable when [`Surface`] is raster, or backed by a Ganesh GPU backend. Graphite
    /// has deprecated this API in favor of the equivalent asynchronous API on
    /// `skgpu::graphite::Context` (with an optional explicit synchonization).
    ///
    /// The destination pixel storage must be allocated by the caller.
    ///
    /// Pixel values are converted only if [`crate::ColorType`] and [`crate::AlphaType`]
    /// do not match. Only pixels within both source and destination rectangles
    /// are copied. dst contents outside [`crate::Rect`] intersection are unchanged.
    ///
    /// Pass negative values for `src.x` or `src.y` to offset pixels across or down destination.
    ///
    /// * `bitmap` - storage for pixels copied from [`Surface`]
    /// * `src.x` - offset into readable pixels on x-axis; may be negative
    /// * `src.y` - offset into readable pixels on y-axis; may be negative
    ///
    /// Example (C++): <https://fiddle.skia.org/c/@Surface_readPixels_3>
    ///
    /// # Errors
    ///
    /// Does not copy, and returns [`ReadPixelsError::NotWritable`] if the pixels of `bitmap` can't
    /// be written, or [`ReadPixelsError::NotRead`] if:
    /// - Source and destination rectangles do not intersect.
    /// - [`Surface`] pixels are not readable.
    /// - [`Surface`] pixels could not be converted to `bitmap.color_type()` or
    ///   `bitmap.alpha_type()`.
    /// - `bitmap.row_bytes()` is too small to contain one row of pixels.
    pub fn read_pixels_to_bitmap(
        &mut self,
        bitmap: &mut Bitmap,
        src: impl Into<IPoint>,
    ) -> Result<(), ReadPixelsError> {
        bitmap.check_writable()?;
        let src = src.into();
        let read = unsafe {
            self.native_mut_for_reading()
                .readPixels2(bitmap.native(), src.x, src.y)
        };
        read.then_some(()).ok_or(ReadPixelsError::NotRead)
    }

    /// Makes surface pixel data available to caller, possibly asynchronously. It can also rescale
    /// the surface pixels.
    ///
    /// Currently asynchronous reads are only supported in the Ganesh GPU backend and only when the
    /// underlying 3D API supports transfer buffers and CPU/GPU synchronization primitives. In all
    /// other cases this operates synchronously.
    ///
    /// For the Graphite backend this API has been deprecated in favor of the equivalent API
    /// on `skgpu::graphite::Context`.
    ///
    /// Data is read from the source sub-rectangle, is optionally converted to a linear gamma, is
    /// rescaled to the size indicated by `info`, is then converted to the color space, color type,
    /// and alpha type of `info`. A `src_rect` that is not contained by the bounds of the surface
    /// causes failure.
    ///
    /// When the pixel data is ready the caller's `callback` is called with a
    /// [`AsyncReadResult`] containing pixel data in the requested color type, alpha type, and color
    /// space. The [`AsyncReadResult`] will have [`AsyncReadResult::count()`] == 1. Upon failure the
    /// callback is called with `None` for [`AsyncReadResult`]. For a GPU surface this flushes work
    /// but a submit must occur to guarantee a finite time before the callback is called.
    ///
    /// The data is valid for the lifetime of [`AsyncReadResult`] with the exception that if the
    /// [`Surface`] is GPU-backed the data is immediately invalidated if the context is abandoned
    /// or destroyed.
    ///
    /// `callback` is called exactly once: before this function returns, from
    /// [`crate::gpu::DirectContext::check_async_work_completion()`], or when the context is
    /// dropped. A panic in `callback` aborts the process. `callback` must be [`Send`] because a
    /// GPU-backed [`Image`] can drop the context on another thread.
    ///
    /// - `info` info of the requested pixels
    /// - `src_rect` subrectangle of surface to read
    /// - `rescale_gamma` controls whether rescaling is done in the surface's gamma or whether
    ///   the source data is transformed to a linear gamma before rescaling.
    /// - `rescale_mode` controls the technique of the rescaling
    /// - `callback` function to call with result of the read
    pub fn async_rescale_and_read_pixels(
        &mut self,
        info: &ImageInfo,
        src_rect: impl AsRef<IRect>,
        rescale_gamma: RescaleGamma,
        rescale_mode: RescaleMode,
        callback: impl FnOnce(Option<AsyncReadResult>) + Send + 'static,
    ) {
        let src_rect = src_rect.as_ref();
        let (callback, context) = read_pixels_callback(callback);
        unsafe {
            sb::C_SkSurface_asyncRescaleAndReadPixels(
                self.native_mut_for_reading(),
                info.native(),
                src_rect.native(),
                rescale_gamma,
                rescale_mode,
                callback,
                context,
            )
        }
    }

    /// Similar to [`Self::async_rescale_and_read_pixels()`] but performs an additional conversion
    /// to YUV. The RGB->YUV conversion is controlled by `yuv_color_space`. The YUV data is returned
    /// as three planes ordered y, u, v. The u and v planes are half the width and height of the
    /// resized rectangle. The y, u, and v values are single bytes. Currently this fails if
    /// `dst_size` width and height are not even. A `src_rect` that is not contained by the bounds
    /// of the surface causes failure.
    ///
    /// When the pixel data is ready the caller's `callback` is called with a
    /// [`AsyncReadResult`] containing the planar data. The [`AsyncReadResult`] will have
    /// [`AsyncReadResult::count()`] == 3. Upon failure the callback is called with `None` for
    /// [`AsyncReadResult`]. For a GPU surface this flushes work but a submit must occur to
    /// guarantee a finite time before the callback is called.
    ///
    /// The data is valid for the lifetime of [`AsyncReadResult`] with the exception that if the
    /// [`Surface`] is GPU-backed the data is immediately invalidated if the context is abandoned
    /// or destroyed.
    ///
    /// `callback` is called exactly once: before this function returns, from
    /// [`crate::gpu::DirectContext::check_async_work_completion()`], or when the context is
    /// dropped. A panic in `callback` aborts the process. `callback` must be [`Send`] because a
    /// GPU-backed [`Image`] can drop the context on another thread. Raster and Graphite surfaces do
    /// not support this read and call back with `None`.
    ///
    /// - `yuv_color_space` The transformation from RGB to YUV. Applied to the resized image
    ///   after it is converted to `dst_color_space`.
    /// - `dst_color_space` The color space to convert the resized image to, after rescaling.
    /// - `src_rect` The portion of the surface to rescale and convert to YUV planes.
    /// - `dst_size` The size to rescale `src_rect` to
    /// - `rescale_gamma` controls whether rescaling is done in the surface's gamma or whether
    ///   the source data is transformed to a linear gamma before rescaling.
    /// - `rescale_mode` controls the sampling technique of the rescaling
    /// - `callback` function to call with the planar read result
    #[allow(clippy::too_many_arguments)]
    pub fn async_rescale_and_read_pixels_yuv420(
        &mut self,
        yuv_color_space: YUVColorSpace,
        dst_color_space: impl Into<Option<ColorSpace>>,
        src_rect: impl AsRef<IRect>,
        dst_size: impl Into<ISize>,
        rescale_gamma: RescaleGamma,
        rescale_mode: RescaleMode,
        callback: impl FnOnce(Option<AsyncReadResult>) + Send + 'static,
    ) {
        let dst_color_space = dst_color_space.into();
        let src_rect = src_rect.as_ref();
        let dst_size = dst_size.into();
        let (callback, context) = read_pixels_callback(callback);
        unsafe {
            sb::C_SkSurface_asyncRescaleAndReadPixelsYUV420(
                self.native_mut_for_reading(),
                yuv_color_space,
                dst_color_space.into_ptr_or_null(),
                src_rect.native(),
                dst_size.native(),
                rescale_gamma,
                rescale_mode,
                callback,
                context,
            )
        }
    }

    /// Identical to [`Self::async_rescale_and_read_pixels_yuv420()`] but a fourth plane is returned
    /// in the [`AsyncReadResult`] passed to `callback`. The fourth plane contains the alpha chanel
    /// at the same full resolution as the Y plane.
    #[allow(clippy::too_many_arguments)]
    pub fn async_rescale_and_read_pixels_yuva420(
        &mut self,
        yuv_color_space: YUVColorSpace,
        dst_color_space: impl Into<Option<ColorSpace>>,
        src_rect: impl AsRef<IRect>,
        dst_size: impl Into<ISize>,
        rescale_gamma: RescaleGamma,
        rescale_mode: RescaleMode,
        callback: impl FnOnce(Option<AsyncReadResult>) + Send + 'static,
    ) {
        let dst_color_space = dst_color_space.into();
        let src_rect = src_rect.as_ref();
        let dst_size = dst_size.into();
        let (callback, context) = read_pixels_callback(callback);
        unsafe {
            sb::C_SkSurface_asyncRescaleAndReadPixelsYUVA420(
                self.native_mut_for_reading(),
                yuv_color_space,
                dst_color_space.into_ptr_or_null(),
                src_rect.native(),
                dst_size.native(),
                rescale_gamma,
                rescale_mode,
                callback,
                context,
            )
        }
    }

    /// Copies [`crate::Rect`] of pixels from the src [`Pixmap`] to the [`Surface`].
    ///
    /// Source [`crate::Rect`] corners are `(0, 0)` and `(src.width(), src.height())`.
    /// Destination [`crate::Rect`] corners are `(`dst.x`, `dst.y`)` and
    /// (`dst.x` + Surface width(), `dst.y` + Surface height()).
    ///
    /// Copies each readable pixel intersecting both rectangles, without scaling,
    /// converting to [`Surface`] `color_type()` and [`Surface`] `alpha_type()` if required.
    ///
    /// * `src` - storage for pixels to copy to [`Surface`]
    /// * `dst.x` - x-axis position relative to [`Surface`] to begin copy; may be negative
    /// * `dst.y` - y-axis position relative to [`Surface`] to begin copy; may be negative
    ///
    /// Example (C++): <https://fiddle.skia.org/c/@Surface_writePixels>
    pub fn write_pixels_from_pixmap(&mut self, src: &Pixmap, dst: impl Into<IPoint>) {
        let dst = dst.into();
        unsafe {
            self.native_mut_for_writing()
                .writePixels(src.native(), dst.x, dst.y)
        }
    }

    /// Copies [`crate::Rect`] of pixels from the src [`Bitmap`] to the [`Surface`].
    ///
    /// Source [`crate::Rect`] corners are `(0, 0)` and `(src.width(), src.height())`.
    /// Destination [`crate::Rect`] corners are `(`dst.x`, `dst.y`)` and
    /// `(`dst.x` + Surface width(), `dst.y` + Surface height())`.
    ///
    /// Copies each readable pixel intersecting both rectangles, without scaling,
    /// converting to [`Surface`] `color_type()` and [`Surface`] `alpha_type()` if required.
    ///
    /// * `src` - storage for pixels to copy to [`Surface`]
    /// * `dst.x` - x-axis position relative to [`Surface`] to begin copy; may be negative
    /// * `dst.y` - y-axis position relative to [`Surface`] to begin copy; may be negative
    ///
    /// Example (C++): <https://fiddle.skia.org/c/@Surface_writePixels_2>
    pub fn write_pixels_from_bitmap(&mut self, bitmap: &Bitmap, dst: impl Into<IPoint>) {
        let dst = dst.into();
        unsafe {
            self.native_mut_for_writing()
                .writePixels1(bitmap.native(), dst.x, dst.y)
        }
    }

    /// Returns [`SurfaceProps`] for surface.
    ///
    /// Returns: LCD striping orientation and setting for device independent fonts
    pub fn props(&self) -> &SurfaceProps {
        SurfaceProps::from_native_ref(unsafe { &*sb::C_SkSurface_props(self.native()) })
    }

    /// Inserts a list of GPU semaphores that the current GPU-backed API
    /// must wait on before executing any more commands on the GPU for
    /// this surface. If this call returns `false`, then the GPU back-end
    /// will not wait on any passed-in semaphores, and the client will
    /// still own the semaphores, regardless of the value of
    /// `delete_semaphores_after_wait`.
    ///
    /// If `delete_semaphores_after_wait` is `false` then Skia will not
    /// delete the semaphores. In this case it is the client's
    /// responsibility to not destroy or attempt to reuse the semaphores
    /// until it knows that Skia has finished waiting on them. This can
    /// be done by using `finished_proc`s on flush calls.
    ///
    /// Returns: `true` if the GPU is waiting on the semaphores
    #[cfg(feature = "ganesh")]
    pub fn wait(
        &mut self,
        wait_semaphores: &[crate::gpu::BackendSemaphore],
        delete_semaphores_after_wait: impl Into<Option<bool>>,
    ) -> bool {
        let delete_after_wait = delete_semaphores_after_wait.into().unwrap_or(true);
        unsafe {
            sb::SkSurface_wait(
                self.native_mut(),
                wait_semaphores
                    .len()
                    .try_into()
                    .expect("wait_semaphores length exceeds c_int"),
                wait_semaphores.native().as_ptr(),
                delete_after_wait,
            )
        }
    }
}

impl Surface {
    /// Returns the native surface for calls that may change, replace, or free its pixels.
    ///
    /// Convert the arguments of the call first, because a conversion such as `as_ref()` can run code
    /// of the caller that opens a view.
    ///
    /// Panics if a view of the pixels is open.
    fn native_mut_for_writing(&mut self) -> &mut SkSurface {
        let native = self.native_mut();
        // The canvas counts the views of the surface, too.
        unsafe { pixel_views::assert_none_open(native.getCanvas()) };
        native
    }

    /// Returns the native surface for calls that read its pixels.
    ///
    /// Convert the arguments of the call first, because a conversion such as `as_ref()` can run code
    /// of the caller that opens a view.
    ///
    /// Panics if a writable view of the pixels is open.
    fn native_mut_for_reading(&mut self) -> &mut SkSurface {
        let native = self.native_mut();
        unsafe { pixel_views::assert_readable(native.getCanvas()) };
        native
    }
}

/// Why the pixels of a [`Surface`] can't be written directly.
///
/// Returned by [`Surface::peek_pixels_mut()`].
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub enum SurfaceNotWritable {
    /// The pixels are not in main memory, for example because this is a GPU surface.
    NoPixels,
    /// A clone of the [`Surface`] exists, which could draw into the pixels.
    Cloned,
    /// A layer of [`Canvas::save_layer()`] is not restored yet.
    ///
    /// Also returned if there is not enough memory to copy the pixels that a snapshot shares.
    LayerActive,
}

impl fmt::Display for SurfaceNotWritable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoPixels => "the surface has no pixels in main memory",
            Self::Cloned => "a clone of the surface exists, drop it first",
            Self::LayerActive => "a layer of the surface is active, restore it first",
        })
    }
}

impl error::Error for SurfaceNotWritable {}

/// A [`Surface`] that draws into borrowed pixels.
///
/// It has the methods of [`Surface`], but it can neither be cloned nor passed as a [`Surface`],
/// because a [`Surface`] can outlive the pixels.
///
/// Write a function that draws into any surface with a [`Canvas`] parameter. To keep the pixels in a
/// struct, store the buffer, and wrap it each time you draw.
///
/// Returned by [`surfaces::wrap_pixels()`] and [`surfaces::wrap_pixmap()`].
pub struct WrappedSurface<'pixels> {
    surface: Surface,
    pd: PhantomData<&'pixels mut [u8]>,
}

impl fmt::Debug for WrappedSurface<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.surface.fmt(f)
    }
}

impl WrappedSurface<'_> {
    fn new(surface: Surface) -> Self {
        Self {
            surface,
            pd: PhantomData,
        }
    }

    /// Returns the [`Surface`] without the borrow of the pixels.
    ///
    /// # Safety
    ///
    /// The pixels must stay valid, and nothing else may access them, until the returned [`Surface`]
    /// and all its clones are dropped.
    pub unsafe fn release(self) -> Surface {
        self.surface
    }
}

/// Implements methods of [`Surface`] on [`WrappedSurface`].
///
/// `Deref` can't replace this, because it would hand out the [`Surface`]. Safe code could then clone
/// it or swap it out, and keep it longer than the pixels.
macro_rules! forward_to_surface {
    ($(fn $name:ident($receiver:ty $(, $arg:ident: $ty:ty)*) $(-> $ret:ty)?;)*) => {
        impl WrappedSurface<'_> {
            $(
                #[doc = concat!("See [`Surface::", stringify!($name), "()`].")]
                #[allow(clippy::too_many_arguments)]
                pub fn $name(self: $receiver $(, $arg: $ty)*) $(-> $ret)? {
                    self.surface.$name($($arg),*)
                }
            )*
        }
    };
}

// Without the methods for GPU surfaces, because a wrapped surface is always a raster surface.
forward_to_surface! {
    fn width(&Self) -> i32;
    fn height(&Self) -> i32;
    fn image_info(&Self) -> ImageInfo;
    fn generation_id(&mut Self) -> u32;
    fn canvas(&mut Self) -> &Canvas;
    fn new_surface(&mut Self, image_info: &ImageInfo) -> Option<Surface>;
    fn new_surface_with_dimensions(&mut Self, dim: impl Into<ISize>) -> Option<Surface>;
    fn image_snapshot(&mut Self) -> Image;
    fn make_temporary_image(&mut Self) -> Option<Image>;
    fn image_snapshot_with_bounds(&mut Self, bounds: impl AsRef<IRect>) -> Option<Image>;
    fn draw(
        &mut Self,
        canvas: &Canvas,
        offset: impl Into<Point>,
        sampling: impl Into<SamplingOptions>,
        paint: Option<&Paint>
    );
    fn peek_pixels(&Self) -> Option<PixmapView<'_>>;
    fn peek_pixels_mut(&mut Self) -> Result<Pixmap<'_>, SurfaceNotWritable>;
    fn read_pixels_to_pixmap(&mut Self, dst: &mut Pixmap, src: impl Into<IPoint>) -> bool;
    fn read_pixels(
        &mut Self,
        dst_info: &ImageInfo,
        dst_pixels: &mut [u8],
        dst_row_bytes: usize,
        src: impl Into<IPoint>
    ) -> bool;
    fn read_pixels_to_bitmap(
        &mut Self,
        bitmap: &mut Bitmap,
        src: impl Into<IPoint>
    ) -> Result<(), ReadPixelsError>;
    fn async_rescale_and_read_pixels(
        &mut Self,
        info: &ImageInfo,
        src_rect: impl AsRef<IRect>,
        rescale_gamma: RescaleGamma,
        rescale_mode: RescaleMode,
        callback: impl FnOnce(Option<AsyncReadResult>) + Send + 'static
    );
    fn write_pixels_from_pixmap(&mut Self, src: &Pixmap, dst: impl Into<IPoint>);
    fn write_pixels_from_bitmap(&mut Self, bitmap: &Bitmap, dst: impl Into<IPoint>);
    fn props(&Self) -> &SurfaceProps;
}

impl WrappedSurface<'_> {
    /// See [`Surface::notify_content_will_change()`].
    pub fn notify_content_will_change(&mut self, mode: ContentChangeMode) -> &mut Self {
        self.surface.notify_content_will_change(mode);
        self
    }
}

pub use surfaces::BackendSurfaceAccess;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create() {
        assert!(surfaces::raster_n32_premul((0, 0)).is_none());
        let surface = surfaces::raster_n32_premul((1, 1)).unwrap();
        assert_eq!(1, surface.native().ref_counted_base()._ref_cnt())
    }

    #[test]
    fn test_raster_direct() {
        let image_info = ImageInfo::new(
            (20, 20),
            crate::ColorType::RGBA8888,
            crate::AlphaType::Unpremul,
            None,
        );
        let min_row_bytes = image_info.min_row_bytes();
        let mut pixels = vec![0u8; image_info.compute_byte_size(min_row_bytes)];
        let mut surface = surfaces::wrap_pixels(
            &image_info,
            pixels.as_mut_slice(),
            Some(min_row_bytes),
            None,
        )
        .unwrap();
        let paint = Paint::default();
        surface.canvas().draw_circle((10, 10), 10.0, &paint);
    }

    #[test]
    fn a_wrapped_pixmap_draws_only_into_its_part_of_a_bitmap() {
        use crate::{Bitmap, Color};

        let mut bitmap = Bitmap::new();
        bitmap.alloc_n32_pixels((4, 4), None);
        bitmap.erase_color(Color::RED).unwrap();
        {
            let mut pixels = bitmap.peek_pixels_mut().unwrap();
            let right = pixels
                .extract_subset_mut(IRect::from_ltrb(2, 0, 4, 4))
                .unwrap();
            let mut surface = surfaces::wrap_pixmap(right, None).unwrap();
            surface.canvas().clear(Color::GREEN);
        }

        assert_eq!(bitmap.get_color((1, 3)), Color::RED);
        assert_eq!(bitmap.get_color((2, 3)), Color::GREEN);
    }

    #[test]
    fn async_rescale_and_read_pixels_hands_the_result_to_the_callback() {
        use crate::{AlphaType, Color, ColorType};
        use std::sync::{Arc, Mutex};

        let mut surface = surfaces::raster_n32_premul((4, 4)).unwrap();
        surface.canvas().clear(Color::RED);
        let info = ImageInfo::new((2, 2), ColorType::RGBA8888, AlphaType::Premul, None);
        let read = Arc::new(Mutex::new(None));

        surface.async_rescale_and_read_pixels(
            &info,
            IRect::from_wh(4, 4),
            RescaleGamma::Src,
            RescaleMode::Nearest,
            {
                let read = read.clone();
                move |result| {
                    *read.lock().unwrap() = result.map(|result| {
                        let pixel = unsafe { *(result.data(0) as *const [u8; 4]) };
                        (result.count(), pixel)
                    })
                }
            },
        );

        assert_eq!(*read.lock().unwrap(), Some((1, [255, 0, 0, 255])));
        assert_eq!(Arc::strong_count(&read), 1);
    }

    #[test]
    fn async_rescale_and_read_pixels_yuv420_fails_on_raster_surface() {
        use std::sync::{Arc, Mutex};

        let mut surface = surfaces::raster_n32_premul((16, 16)).unwrap();
        let results = Arc::new(Mutex::new(Vec::new()));

        surface.async_rescale_and_read_pixels_yuv420(
            YUVColorSpace::Rec709_Limited,
            ColorSpace::new_srgb(),
            IRect::from_wh(16, 16),
            (16, 16),
            RescaleGamma::Src,
            RescaleMode::RepeatedCubic,
            {
                let results = results.clone();
                move |result| results.lock().unwrap().push(result.is_some())
            },
        );

        assert_eq!(*results.lock().unwrap(), [false]);
        assert_eq!(Arc::strong_count(&results), 1);
    }

    #[test]
    fn test_drawing_owned_as_exclusive_ref_ergonomics() {
        let mut surface = surfaces::raster_n32_premul((16, 16)).unwrap();

        // option1:
        // - An &canvas can be drawn to.
        {
            let canvas = Canvas::new(ISize::new(16, 16), None).unwrap();
            surface.draw(&canvas, (5.0, 5.0), SamplingOptions::default(), None);
            surface.draw(&canvas, (10.0, 10.0), SamplingOptions::default(), None);
        }

        // option2:
        // - A canvas from another surface can be drawn to.
        {
            let mut surface2 = surfaces::raster_n32_premul((16, 16)).unwrap();
            let canvas = surface2.canvas();
            surface.draw(canvas, (5.0, 5.0), SamplingOptions::default(), None);
            surface.draw(canvas, (10.0, 10.0), SamplingOptions::default(), None);
        }
    }

    #[test]
    fn two_views_can_be_open_in_one_expression() {
        fn is_symmetric(surface: &Surface) -> bool {
            surface.peek_pixels().unwrap().get_color((0, 0))
                == surface.peek_pixels().unwrap().get_color((1, 0))
        }

        let mut surface = surfaces::raster_n32_premul((2, 1)).unwrap();
        surface.canvas().clear(crate::Color::RED);
        assert!(is_symmetric(&surface));
    }

    #[test]
    fn writing_to_the_pixels_does_not_change_a_snapshot() {
        use crate::Color;

        let mut surface = surfaces::raster_n32_premul((1, 1)).unwrap();
        surface.canvas().clear(Color::RED);
        let snapshot = surface.image_snapshot();

        let mut pixmap = surface.peek_pixels_mut().unwrap();
        assert!(pixmap.erase(Color::BLUE, None));

        let color_of = |pixmap: &crate::Pixmap| pixmap.get_color((0, 0));
        assert_eq!(color_of(&snapshot.peek_pixels().unwrap()), Color::RED);
        assert_eq!(color_of(&surface.peek_pixels().unwrap()), Color::BLUE);
    }

    #[test]
    fn pixels_of_a_surface_with_a_clone_or_a_layer_are_not_writable() {
        use crate::canvas::SaveLayerRec;
        use crate::image_filters;

        let mut surface = surfaces::raster_n32_premul((1, 1)).unwrap();
        assert!(surface.peek_pixels_mut().is_ok());

        let clone = surface.clone();
        assert_eq!(
            surface.peek_pixels_mut().err(),
            Some(SurfaceNotWritable::Cloned)
        );
        drop(clone);

        surface.canvas().save_layer(&Default::default());
        assert_eq!(
            surface.peek_pixels_mut().err(),
            Some(SurfaceNotWritable::LayerActive)
        );
        surface.canvas().restore();
        assert!(surface.peek_pixels_mut().is_ok());

        // Skia gives no access to the pixels of a layer that is rotated against the canvas.
        let blur = image_filters::blur((1.0, 1.0), None, None, None).unwrap();
        let paint = Paint::default().set_image_filter(blur).clone();
        surface.canvas().rotate(30.0, None);
        surface
            .canvas()
            .save_layer(&SaveLayerRec::default().paint(&paint));
        assert_eq!(
            surface.peek_pixels_mut().err(),
            Some(SurfaceNotWritable::LayerActive)
        );
    }
}
