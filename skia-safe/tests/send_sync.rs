use skia_safe::{
    BlendMode, Color, ColorFilter, ConditionallySend, Sendable, color_filters, surfaces,
};

/// Test if RCHandle<> types can be wrapped into a Sendable and unwrapped.
#[test]
fn sendable() {
    let color = Color::CYAN;
    let mode = BlendMode::ColorBurn;
    let cf = color_filters::blend(color, mode).unwrap();
    let sendable = cf.wrap_send().ok().unwrap();
    let _unwrapped = sendable.into_inner();
}

/// Test if Sendable<> is actually sendable for RCHandle types.
#[test]
fn sendable_implements_send() {
    assert::send::<Sendable<ColorFilter>>();
}

#[test]
fn only_a_unique_raster_surface_can_be_sent() {
    let surface = surfaces::raster_n32_premul((16, 16)).unwrap();
    let clone = surface.clone();
    let surface = surface.wrap_send().unwrap_err();
    drop(clone);
    assert!(surface.wrap_send().is_ok());
}

/// Which reference counted types can be sent while they hold the only reference.
mod conditionally_send {
    use skia_safe::*;
    use static_assertions::*;

    assert_impl_all!(Surface: ConditionallySend);

    // These can share mutable objects with the sending thread while their own reference count is 1.
    assert_not_impl_any!(Drawable: ConditionallySend);
    assert_not_impl_any!(FontMgr: ConditionallySend);
    assert_not_impl_any!(mesh::IndexBuffer: ConditionallySend);
    assert_not_impl_any!(mesh::VertexBuffer: ConditionallySend);
    assert_not_impl_any!(utils::OrderedFontMgr: ConditionallySend);

    #[cfg(feature = "ganesh")]
    assert_not_impl_any!(gpu::DirectContext: ConditionallySend);
    #[cfg(feature = "ganesh")]
    assert_not_impl_any!(gpu::RecordingContext: ConditionallySend);

    #[cfg(any(feature = "svg", feature = "skottie"))]
    assert_not_impl_any!(resources::NativeResourceProvider: ConditionallySend);

    #[cfg(feature = "skottie")]
    assert_not_impl_any!(skottie::Animation: ConditionallySend);

    #[cfg(feature = "textlayout")]
    assert_not_impl_any!(textlayout::FontCollection: ConditionallySend);
    #[cfg(feature = "textlayout")]
    assert_not_impl_any!(textlayout::TypefaceFontProvider: ConditionallySend);

    #[cfg(feature = "svg")]
    assert_not_impl_any!(svg::Dom: ConditionallySend);
    #[cfg(feature = "svg")]
    assert_not_impl_any!(svg::Node: ConditionallySend);
    #[cfg(feature = "svg")]
    assert_not_impl_any!(svg::G: ConditionallySend);
}

mod codec {
    use skia_safe::{Codec, codec, codecs};
    use static_assertions::*;

    // Codec seems to call into SkPngChunkReader*
    assert_not_impl_any!(Codec: Send, Sync);

    assert_impl_all!(codec::Result: Send, Sync);
    assert_impl_all!(codec::SelectionPolicy: Send, Sync);
    assert_impl_all!(codec::ZeroInitialized: Send, Sync);
    assert_impl_all!(codec::ScanlineOrder: Send, Sync);

    assert_impl_all!(codecs::Decoder: Send, Sync);
}

#[allow(deprecated)]
mod core {
    use contour_measure::{ForwardVerbIterator, VerbMeasure};
    use skia_safe::{recorder::RecorderRef, *};
    use static_assertions::*;

    assert_impl_all!(Arc: Send, Sync);
    // SkBitmap is not thread safe. Each thread must have its own copy of SkBitmap fields,
    // although threads may share the underlying pixel array.
    assert_not_impl_any!(Bitmap: Send, Sync);
    assert_impl_all!(Blender: Send, Sync);
    assert_not_impl_any!(Canvas: Send, Sync);
    // Both unlock their canvas when they are dropped, which would be a data race on another thread.
    assert_not_impl_any!(canvas::TopLayerPixels: Send, Sync);
    assert_not_impl_any!(PixmapView: Send, Sync);
    assert_impl_all!(canvas::GlyphPositions: Send, Sync);
    assert_not_impl_any!(OwnedCanvas: Send, Sync);
    assert_impl_all!(Color: Send, Sync);
    assert_impl_all!(ColorFilter: Send, Sync);
    assert_impl_all!(ColorSpacePrimaries: Send, Sync);
    assert_impl_all!(named_primaries::CicpId: Send, Sync);
    assert_impl_all!(ColorSpaceTransferFn: Send, Sync);
    assert_impl_all!(named_transfer_fn::CicpId: Send, Sync);
    assert_impl_all!(ColorSpace: Send, Sync);
    assert_impl_all!(ColorTable: Send, Sync);
    assert_impl_all!(ContourMeasure: Send, Sync);
    assert_impl_all!(ContourMeasureIter: Send, Sync);
    assert_not_impl_any!(Context: Send, Sync);
    assert_impl_all!(ContextOptions: Send, Sync);
    assert_impl_all!(ForwardVerbIterator: Send, Sync);
    assert_impl_all!(VerbMeasure: Send, Sync);
    assert_impl_all!(CubicMap: Send, Sync);
    assert_impl_all!(CubicResampler: Send, Sync);
    assert_impl_all!(Data: Send, Sync);
    assert_impl_all!(DataTable: Send, Sync);
    assert_not_impl_any!(Document: Send, Sync);
    assert_not_impl_any!(Drawable: Send, Sync);
    assert_impl_all!(Font: Send, Sync);
    assert_not_impl_any!(FontArguments: Send, Sync);
    assert_impl_all!(FontMetrics: Send, Sync);
    assert_not_impl_any!(FontStyleSet: Send, Sync);
    assert_not_impl_any!(FontMgr: Send, Sync);
    assert_impl_all!(font_parameters::variation::Axis: Send, Sync);
    assert_impl_all!(FontStyle: Send, Sync);
    // core/image.rs
    // SkImage cannot be modified after it is created. SkImage may allocate additional storage as
    // needed; for instance, an encoded SkImage may decode when drawn.
    // > So far the implementation seems to handle the "allocate additional storage as needed" in a
    // > thread safe way.
    assert_impl_all!(Image: Send, Sync);
    assert_impl_all!(image::CubicResampler: Send, Sync);
    assert_impl_all!(image::BitDepth: Send, Sync);
    assert_impl_all!(image::AsyncReadResult: Send, Sync);
    assert_impl_all!(image::RequiredProperties: Send, Sync);

    assert_impl_all!(ImageFilter: Send, Sync);
    assert_impl_all!(ImageGenerator: Send, Sync);
    assert_impl_all!(ColorInfo: Send, Sync);
    assert_impl_all!(ImageInfo: Send, Sync);
    assert_impl_all!(M44: Send, Sync);
    assert_impl_all!(MaskFilter: Send, Sync);

    assert_impl_all!(Matrix: Send, Sync);
    assert_impl_all!(matrix::ScaleToFit: Send, Sync);
    assert_impl_all!(matrix::TypeMask: Send, Sync);

    assert_not_impl_any!(Mesh: Send, Sync);
    assert_impl_all!(MeshSpecification: Send, Sync);
    assert_impl_all!(mesh::Attribute: Send, Sync);
    assert_impl_all!(mesh::attribute::Type: Send, Sync);
    assert_impl_all!(mesh::Varying: Send, Sync);
    assert_impl_all!(mesh::varying::Type: Send, Sync);
    assert_impl_all!(mesh::Mode: Send, Sync);
    assert_not_impl_any!(mesh::VertexBuffer: Send, Sync);
    assert_not_impl_any!(mesh::IndexBuffer: Send, Sync);

    assert_impl_all!(Paint: Send, Sync);

    assert_impl_all!(Path: Send);
    assert_not_impl_any!(Path: Sync);
    assert_not_impl_any!(path::Iter: Send, Sync);
    assert_not_impl_any!(path::RawIter: Send, Sync);
    assert_impl_all!(path::SegmentMask: Send, Sync);
    assert_impl_all!(path::Verb: Send, Sync);

    assert_impl_all!(PathBuilder: Send, Sync);
    assert_impl_all!(path_builder::ArcSize: Send, Sync);
    assert_impl_all!(path_builder::DumpFormat: Send, Sync);

    assert_impl_all!(PathDirection: Send, Sync);
    assert_impl_all!(PathEffect: Send, Sync);
    assert_impl_all!(PathFillType: Send, Sync);

    assert_not_impl_all!(PathIter: Send, Sync);
    assert_impl_all!(PathIterRec: Send, Sync);
    assert_not_impl_all!(PathContourIter: Send, Sync);
    assert_not_impl_all!(PathContourIterRec: Send, Sync);

    assert_not_impl_any!(PathMeasure: Send, Sync);
    assert_impl_all!(PathVerb: Send, Sync);

    assert_impl_all!(Picture: Send, Sync);
    assert_not_impl_any!(PictureRecorder: Send, Sync);
    assert_not_impl_any!(PixelRef: Send, Sync);
    assert_not_impl_any!(Pixmap: Send, Sync);
    assert_not_impl_any!(PixmapRef: Send, Sync);
    // Only shared access to the pixels is allowed.
    assert_not_impl_any!(PixmapRef: std::ops::DerefMut);
    assert_not_impl_any!(PixmapView: std::ops::DerefMut);

    assert_not_impl_any!(dyn Recorder: Send, Sync);
    assert_not_impl_any!(RecorderRef<'static>: Send, Sync);
    assert_not_impl_any!(OwnedRecorder<'static>: Send, Sync);

    assert_impl_all!(Region: Send, Sync);
    assert_not_impl_any!(region::Iterator: Send, Sync);
    assert_not_impl_any!(region::Cliperator: Send, Sync);
    assert_not_impl_any!(region::Spanerator: Send, Sync);
    assert_impl_all!(RRect: Send, Sync);
    assert_impl_all!(RSXform: Send, Sync);
    assert_impl_all!(Shader: Send, Sync);
    assert_impl_all!(StrikeRef: Send, Sync);
    assert_not_impl_any!(Surface: Send, Sync);
    assert_not_impl_any!(WrappedSurface: Send, Sync);
    assert_impl_all!(SurfaceProps: Send, Sync);
    assert_impl_all!(TextBlob: Send, Sync);
    assert_impl_all!(TextBlobBuilder: Send, Sync);
    assert_not_impl_any!(TextBlobIter: Send, Sync);
    assert_not_impl_any!(TextBlobRun: Send, Sync);
    assert_impl_all!(typeface::LocalizedString: Send, Sync);
    assert_impl_all!(Typeface: Send, Sync);
    assert_not_impl_any!(typeface::LocalizedStringsIter: Send, Sync);
    assert_impl_all!(Vertices: Send, Sync);
    assert_impl_all!(vertices::Builder: Send, Sync);
    // core/sampling_options.rs
    assert_impl_all!(CubicResampler: Send, Sync);
    assert_impl_all!(FilterMode: Send, Sync);
    assert_impl_all!(SamplingOptions: Send, Sync);
    // core/yuva_info.rs
    assert_impl_all!(YUVAInfo: Send, Sync);
    assert_impl_all!(yuva_info::PlaneConfig: Send, Sync);
    assert_impl_all!(yuva_info::Subsampling: Send, Sync);
    assert_impl_all!(yuva_info::Siting: Send, Sync);
    // core/yuva_pixmaps.rs
    assert_impl_all!(YUVAPixmapInfo: Send, Sync);
    assert_impl_all!(yuva_pixmap_info::PlaneConfig: Send, Sync);
    assert_impl_all!(yuva_pixmap_info::Subsampling: Send, Sync);
    assert_impl_all!(yuva_pixmap_info::DataType: Send, Sync);
    assert_impl_all!(yuva_pixmap_info::SupportedDataTypes: Send, Sync);
    assert_impl_all!(YUVAPixmaps: Send, Sync);
    assert_impl_all!(yuva_pixmaps::DataType: Send, Sync);
    assert_impl_all!(runtime_effect::ChildPtr: Send, Sync);
}

#[cfg(feature = "pdf")]
mod docs {
    use skia_safe::pdf;
    use static_assertions::*;

    assert_impl_all!(pdf::AttributeList: Send, Sync);
    assert_not_impl_any!(pdf::StructureElementNode: Send, Sync);
    assert_impl_all!(pdf::DateTime: Send, Sync);
    assert_not_impl_any!(pdf::Metadata: Send, Sync);
    assert_impl_all!(pdf::Outline: Send, Sync);
    assert_impl_all!(pdf::CompressionLevel: Send, Sync);
}

mod effects {
    use skia_safe::{RuntimeEffect, gradient, image_filters, runtime_effect};
    use static_assertions::*;

    assert_impl_all!(gradient::Interpolation: Send, Sync);
    assert_impl_all!(gradient::interpolation::InPremul: Send, Sync);
    assert_impl_all!(gradient::interpolation::ColorSpace: Send, Sync);
    assert_impl_all!(gradient::interpolation::HueMethod: Send, Sync);
    assert_impl_all!(gradient::Colors: Send, Sync);
    assert_impl_all!(gradient::Gradient: Send, Sync);

    assert_impl_all!(image_filters::CropRect: Send, Sync);
    assert_impl_all!(image_filters::Dither: Send, Sync);

    assert_not_impl_any!(RuntimeEffect: Send, Sync);
    assert_impl_all!(runtime_effect::Uniform: Send, Sync);
    assert_impl_all!(runtime_effect::Child: Send, Sync);
    assert_impl_all!(runtime_effect::ChildType: Send, Sync);
    assert_impl_all!(runtime_effect::Options: Send, Sync);
}

#[cfg(any(feature = "ganesh", feature = "graphite"))]
mod gpu {
    use skia_safe::gpu::*;
    use static_assertions::*;

    assert_impl_all!(MutableTextureState: Send, Sync);
    assert_impl_all!(BackendApi: Send, Sync);

    // gpu/types.rs
    assert_impl_all!(Budgeted: Send, Sync);
    assert_impl_all!(Mipmapped: Send, Sync);
    assert_impl_all!(Protected: Send, Sync);
    assert_impl_all!(Origin: Send, Sync);
    assert_impl_all!(GpuStatsFlags: Send, Sync);
    assert_impl_all!(GpuStats: Send, Sync);

    #[cfg(feature = "ganesh")]
    mod ganesh {
        use skia_safe::gpu::{self, ganesh::MarkFrameBoundary};
        use static_assertions::*;

        assert_impl_all!(gpu::BackendFormat: Send, Sync);
        assert_impl_all!(gpu::BackendSemaphore: Send, Sync);
        assert_impl_all!(gpu::BackendTexture: Send, Sync);
        assert_impl_all!(gpu::BackendRenderTarget: Send, Sync);
        assert_impl_all!(gpu::ContextOptions: Send, Sync);
        assert_impl_all!(gpu::DriverBugWorkarounds: Send, Sync);
        // The Context* implementations check for single ownership before mutation, so no Send and
        // Sync can be supported.
        assert_not_impl_any!(gpu::DirectContext: Send, Sync);
        assert_impl_all!(gpu::DirectContextId: Send, Sync);
        assert_not_impl_any!(gpu::RecordingContext: Send, Sync);
        assert_impl_all!(gpu::YUVABackendTextureInfo: Send, Sync);
        assert_impl_all!(gpu::YUVABackendTextures: Send, Sync);

        assert_impl_all!(gpu::BackendAPI: Send, Sync);
        assert_impl_all!(gpu::Renderable: Send, Sync);
        assert_impl_all!(gpu::SurfaceOrigin: Send, Sync);
        assert_not_impl_any!(gpu::FlushInfo: Send, Sync);
        assert_impl_all!(gpu::FlushError: Send, Sync);
        assert_impl_all!(gpu::SemaphoresSubmitted: Send, Sync);
        assert_impl_all!(gpu::PurgeResourceOptions: Send, Sync);
        assert_impl_all!(gpu::SyncCpu: Send, Sync);
        assert_impl_all!(MarkFrameBoundary: Send, Sync);
        assert_impl_all!(gpu::SubmitInfo: Send, Sync);
    }

    #[cfg(feature = "graphite")]
    mod graphite {
        use skia_safe::gpu::graphite::*;
        use static_assertions::*;

        assert_not_impl_any!(Context: Send, Sync);
        assert_not_impl_any!(Recorder: Send, Sync);
        assert_not_impl_any!(BorrowedRecorder<'static>: Send, Sync);
        assert_impl_all!(Recording: Send);
        assert_not_impl_any!(Recording: Sync);

        assert_not_impl_any!(ContextOptions: Send, Sync);
        assert_not_impl_any!(RecorderOptions: Send, Sync);
        assert_not_impl_any!(BackendTexture: Send, Sync);
        assert_not_impl_any!(TextureInfo: Send, Sync);
        assert_not_impl_any!(InsertRecordingInfo<'static>: Send, Sync);
        assert_not_impl_any!(SubmitInfo: Send, Sync);
        assert_impl_all!(InsertStatus: Send, Sync);
        assert_impl_all!(SyncToCpu: Send, Sync);

        #[cfg(feature = "metal")]
        mod metal {
            use skia_safe::gpu::graphite::mtl::{BackendContext, Handle};
            use static_assertions::*;

            assert_impl_all!(BackendContext: Send, Sync);
            assert_not_impl_any!(Handle: Send, Sync);
        }
    }

    #[cfg(all(feature = "ganesh", feature = "gl"))]
    mod gl {
        use skia_safe::gpu::gl::*;
        use static_assertions::*;
        assert_impl_all!(Extensions: Send, Sync);
        // RC & mutable (extensions_mut() ... we could make this function unsafe)
        assert_not_impl_any!(Interface: Send, Sync);
        assert_impl_all!(TextureInfo: Send, Sync);
        assert_impl_all!(FramebufferInfo: Send, Sync);
        assert_impl_all!(SurfaceInfo: Send, Sync);
    }

    #[cfg(all(feature = "ganesh", feature = "metal"))]
    mod mtl {
        use skia_safe::gpu::mtl::*;
        use static_assertions::*;
        assert_impl_all!(TextureInfo: Send, Sync);
        assert_impl_all!(SurfaceInfo: Send, Sync);
        assert_impl_all!(BackendContext: Send, Sync);
    }

    #[cfg(feature = "vulkan")]
    mod vulkan {
        use skia_safe::gpu::vk::*;
        use static_assertions::*;
        // Graphite reuses this BackendContext through gpu::graphite::vk.
        // TODO: BackendContext is referencing get_proc and is used only temporarily for building
        //       the context.
        assert_not_impl_any!(BackendContext: Send, Sync);
        // already Copy & Clone, and highly unsafe.
        assert_impl_all!(Alloc: Send, Sync);
        assert_impl_all!(YcbcrConversionInfo: Send, Sync);
        // GetProc could be Send & Sync , but does it make sense (it's already Copy & Clone)
        assert_not_impl_any!(GetProcOf: Send, Sync);

        #[cfg(feature = "ganesh")]
        mod ganesh {
            use skia_safe::gpu::vk::{BackendDrawableInfo, DrawableInfo, ImageInfo, SurfaceInfo};
            use static_assertions::*;

            assert_impl_all!(ImageInfo: Send, Sync);
            assert_impl_all!(DrawableInfo: Send, Sync);
            assert_impl_all!(SurfaceInfo: Send, Sync);
            assert_impl_all!(BackendDrawableInfo: Send, Sync);
        }
        // Note that we can't make most of vk.rs re-export of native Vulkan types Send nor Sync,
        // because they are just re-exports of simple pointers, which already implement
        // !Send & !Sync that can not be overridden...
    }

    #[cfg(all(feature = "ganesh", feature = "d3d"))]
    mod d3d {
        use skia_safe::gpu::d3d::*;
        use static_assertions::*;
        assert_impl_all!(BackendContext: Send, Sync);
        assert_impl_all!(TextureResourceInfo: Send, Sync);
        assert_impl_all!(FenceInfo: Send, Sync);
        assert_impl_all!(SurfaceInfo: Send, Sync);
        assert_impl_all!(Alloc: Send, Sync);
        assert_impl_all!(MemoryAllocator: Send, Sync);
    }
}

#[cfg(feature = "textlayout")]
mod textlayout {
    use skia_safe::textlayout::*;
    use static_assertions::*;

    // RC _and_ mutable, forbid shared mutability.
    assert_not_impl_any!(FontCollection: Send, Sync);
    // It borrows from a FontCollection, and its functions `turn_on` and `count` don't lock the cache.
    assert_not_impl_any!(ParagraphCache<'static>: Send, Sync);
    assert_not_impl_any!(Paragraph: Send, Sync);
    assert_impl_all!(paragraph::GlyphInfo: Send, Sync);
    assert_impl_all!(paragraph::FontInfo: Send, Sync);
    assert_not_impl_any!(paragraph::VisitorInfo: Send, Sync);
    assert_not_impl_any!(paragraph::ExtendedVisitorInfo: Send, Sync);
    assert_impl_all!(paragraph::VisitorFlags: Send, Sync);
    assert_impl_all!(paragraph::GlyphClusterInfo: Send, Sync);

    // It shares its font collection, and through it the font managers and caches.
    assert_not_impl_any!(ParagraphBuilder: Send, Sync);
    assert_impl_all!(StrutStyle: Send, Sync);
    assert_impl_all!(TextShadow: Send, Sync);
    assert_impl_all!(Decoration: Send, Sync);
    assert_impl_all!(FontFeature: Send, Sync);
    assert_impl_all!(PlaceholderStyle: Send, Sync);
    assert_impl_all!(TextStyle: Send, Sync);
    assert_impl_all!(Block: Send, Sync);
    assert_impl_all!(Placeholder: Send, Sync);
    assert_impl_all!(FontArguments: Send, Sync);
    assert_not_impl_any!(TypefaceFontStyleSet: Send, Sync);
    assert_not_impl_any!(TypefaceFontProvider: Send, Sync);
    // Mutable access to the base handle would allow to swap in an object of another class.
    assert_not_impl_any!(TypefaceFontStyleSet: std::ops::DerefMut);
    assert_not_impl_any!(TypefaceFontProvider: std::ops::DerefMut);
    assert_not_impl_any!(FontFamilies: Send, Sync);
}

#[cfg(feature = "textlayout")]
mod shaper {
    use skia_safe::shaper::*;
    use static_assertions::*;

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    assert_impl_all!(skia_safe::shapers::ct::LineBreakMode: Send, Sync);

    // It shares its font manager.
    assert_not_impl_any!(Shaper: Send, Sync);
    assert_not_impl_any!(FontRunIterator: Send, Sync);
    assert_not_impl_any!(BiDiRunIterator: Send, Sync);
    assert_not_impl_any!(ScriptRunIterator: Send, Sync);
    assert_not_impl_any!(LanguageRunIterator: Send, Sync);
    assert_not_impl_any!(TextBlobBuilderRunHandler: Send, Sync);
}

#[cfg(feature = "skottie")]
mod skottie {
    use skia_safe::skottie::*;
    use static_assertions::*;

    // RC, and seeking changes the animation through a shared reference.
    assert_not_impl_any!(Animation: Send, Sync);
}

mod pathops {
    use skia_safe::OpBuilder;
    use static_assertions::*;
    assert_impl_all!(OpBuilder: Send, Sync);
}

mod svg {
    use skia_safe::svg::*;
    use static_assertions::*;
    assert_not_impl_any!(Canvas: Send, Sync);
}

#[cfg(feature = "svg")]
mod render_svg {
    use skia_safe::svg::*;
    use static_assertions::*;

    assert_not_impl_any!(Dom: Send, Sync);
    assert_impl_all!(LoadError: Send, Sync);
}

mod utils {
    use skia_safe::utils::*;
    use static_assertions::*;
    assert_impl_all!(CustomTypefaceBuilder: Send, Sync);
    assert_not_impl_any!(OrderedFontMgr: Send, Sync);
    assert_not_impl_any!(PaintFilterCanvas<'static, fn(&mut skia_safe::Paint) -> bool>: Send, Sync);
    assert_impl_all!(parse_path::PathEncoding: Send, Sync);
}

pub mod assert {
    pub fn send<T: Send>() {}
    pub fn sync<T: Sync>() {}
}
