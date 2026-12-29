pub mod backend_formats {
    //! Vulkan-specific helpers for constructing and querying [`crate::gpu::BackendFormat`].
    use skia_bindings as sb;

    use crate::{
        gpu::{
            BackendFormat,
            vk::{Format, YcbcrConversionInfo},
        },
        prelude::*,
    };

    pub fn make_vk(
        format: Format,
        will_use_drm_format_modifiers: impl Into<Option<bool>>,
    ) -> BackendFormat {
        let will_use_drm_format_modifiers = will_use_drm_format_modifiers.into().unwrap_or(false);
        BackendFormat::construct(|bf| unsafe {
            sb::C_GrBackendFormat_ConstructVk(bf, format, will_use_drm_format_modifiers)
        })
        .assert_valid()
    }

    pub fn make_vk_ycbcr(
        conversion_info: &YcbcrConversionInfo,
        will_use_drm_format_modifiers: impl Into<Option<bool>>,
    ) -> BackendFormat {
        let will_use_drm_format_modifiers = will_use_drm_format_modifiers.into().unwrap_or(false);
        BackendFormat::construct(|bf| unsafe {
            sb::C_GrBackendFormat_ConstructVk2(
                bf,
                conversion_info.native(),
                will_use_drm_format_modifiers,
            )
        })
        .assert_valid()
    }

    pub fn as_vk_format(backend_format: &BackendFormat) -> Option<Format> {
        let mut r = Format::UNDEFINED;
        unsafe { sb::C_GrBackendFormats_AsVkFormat(backend_format.native(), &mut r) }.then_some(r)
    }

    pub fn get_vk_ycbcr_conversion_info(
        backend_format: &BackendFormat,
    ) -> Option<&YcbcrConversionInfo> {
        unsafe {
            YcbcrConversionInfo::from_native_ptr(sb::C_GrBackendFormats_GetVkYcbcrConversionInfo(
                backend_format.native(),
            ))
            .into_non_null()
            .map(|r| r.as_ref())
        }
    }
}

pub mod backend_textures {
    //! Vulkan-specific helpers for constructing and querying [`crate::gpu::BackendTexture`].
    use skia_bindings as sb;

    use crate::{
        gpu::{
            BackendTexture,
            vk::{ImageInfo, ImageLayout},
        },
        prelude::*,
    };

    /// Creates a [`BackendTexture`] for the Vulkan image that `vk_info` describes.
    ///
    /// # Safety
    ///
    /// The Vulkan image and its memory must stay alive until the returned handle, its clones, and the
    /// surfaces and images that wrap them are dropped, and until the GPU finished the work that uses
    /// them. The handle does not keep the image alive.
    ///
    /// `vk_info` must describe the image as it was created, except for its current layout. If
    /// `image_usage_flags` is 0, the image must allow sampling, transfers from and to it, and the use
    /// as a color attachment.
    pub unsafe fn make_vk(
        (width, height): (i32, i32),
        vk_info: &ImageInfo,
        label: impl AsRef<str>,
    ) -> BackendTexture {
        let label = label.as_ref().as_bytes();
        unsafe {
            BackendTexture::from_native_if_valid(sb::C_GrBackendTexture_newVk(
                width,
                height,
                vk_info.native(),
                label.as_ptr() as _,
                label.len(),
            ))
        }
        .unwrap()
    }

    pub fn get_vk_image_info(texture: &BackendTexture) -> Option<ImageInfo> {
        unsafe {
            // constructor not available.
            let mut image_info = ImageInfo::default();

            sb::C_GrBackendTextures_GetVkImageInfo(texture.native(), image_info.native_mut())
                .then_some(image_info)
        }
    }

    pub fn set_vk_image_layout(
        texture: &mut BackendTexture,
        layout: ImageLayout,
    ) -> &mut BackendTexture {
        unsafe { sb::C_GrBackendTextures_SetVkImageLayout(texture.native_ptr(), layout) }
        texture
    }
}

pub mod backend_render_targets {
    //! Vulkan-specific helpers for constructing and querying [`crate::gpu::BackendRenderTarget`].
    use skia_bindings as sb;

    use crate::{
        gpu::{
            BackendRenderTarget,
            vk::{ImageInfo, ImageLayout},
        },
        prelude::*,
    };

    /// Creates a [`BackendRenderTarget`] for the Vulkan image that `info` describes.
    ///
    /// # Safety
    ///
    /// The Vulkan image and its memory must stay alive until the returned handle, its clones, and the
    /// surfaces that wrap them are dropped, and until the GPU finished the work that uses them. The
    /// handle does not keep the image alive.
    ///
    /// `info` must describe the image as it was created, except for its current layout. If
    /// `image_usage_flags` is 0, the image must allow transfers from and to it and the use as a color
    /// attachment.
    pub unsafe fn make_vk((width, height): (i32, i32), info: &ImageInfo) -> BackendRenderTarget {
        BackendRenderTarget::construct(|target| unsafe {
            sb::C_GrBackendRenderTargets_ConstructVk(target, width, height, info.native())
        })
    }

    pub fn get_vk_image_info(target: &BackendRenderTarget) -> Option<ImageInfo> {
        let mut info = ImageInfo::default();
        unsafe { sb::C_GrBackendRenderTargets_GetVkImageInfo(target.native(), info.native_mut()) }
            .then_some(info)
    }

    pub fn set_vk_image_layout(
        target: &mut BackendRenderTarget,
        layout: ImageLayout,
    ) -> &mut BackendRenderTarget {
        unsafe { sb::C_GrBackendRenderTargets_SetVkImageLayout(target.native_mut(), layout) }
        target
    }
}
