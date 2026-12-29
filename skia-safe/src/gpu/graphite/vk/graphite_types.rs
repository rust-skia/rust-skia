//! Vulkan images and semaphores supplied by the application to Graphite.

use skia_bindings as sb;

use super::super::{BackendSemaphore, BackendTexture, SampleCount};
use crate::ISize;
use crate::gpu::{BackendApi, Mipmapped, vk};
use crate::prelude::*;

/// Creation and sampling properties of a Vulkan image, independent of its dimensions and layout.
#[derive(Debug, Copy, Clone)]
pub struct TextureInfo {
    pub sample_count: SampleCount,
    pub mipmapped: Mipmapped,
    /// Only `VK_IMAGE_CREATE_PROTECTED_BIT` and, when `VK_EXT_multisampled_render_to_single_sampled`
    /// is enabled, `VK_IMAGE_CREATE_MULTISAMPLED_RENDER_TO_SINGLE_SAMPLED_BIT_EXT` are supported.
    pub flags: vk::Flags,
    pub format: vk::Format,
    pub image_tiling: vk::ImageTiling,
    /// Graphite requires both `VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT` and
    /// `VK_IMAGE_USAGE_INPUT_ATTACHMENT_BIT` to render into a color image. For swapchain
    /// images, check `VkSurfaceCapabilitiesKHR::supportedUsageFlags` before requesting them.
    pub image_usage_flags: vk::ImageUsageFlags,
    pub sharing_mode: vk::SharingMode,
    /// Aspect of the image view, by default `VK_IMAGE_ASPECT_COLOR_BIT`. For a YCbCr image,
    /// select a plane to sample it directly and supply a format compatible with that plane.
    pub aspect_mask: vk::Flags,
    pub ycbcr_conversion_info: vk::YcbcrConversionInfo,
}

impl Default for TextureInfo {
    fn default() -> Self {
        Self {
            sample_count: SampleCount::k1,
            mipmapped: Mipmapped::No,
            flags: 0,
            format: vk::Format::UNDEFINED,
            image_tiling: vk::ImageTiling::OPTIMAL,
            image_usage_flags: 0,
            sharing_mode: vk::SharingMode::EXCLUSIVE,
            aspect_mask: 1, // VK_IMAGE_ASPECT_COLOR_BIT
            ycbcr_conversion_info: vk::YcbcrConversionInfo::default(),
        }
    }
}

pub mod backend_textures {
    //! Wrapping Vulkan images as Graphite backend textures.

    use super::*;

    /// Wraps an existing Vulkan image without taking ownership. For a borrowed render target
    /// such as a swapchain image, `alloc` can be [`vk::Alloc::default()`].
    ///
    /// # Safety
    ///
    /// `image` must belong to the device used by Graphite. Its dimensions, creation properties,
    /// current layout, queue family and allocation must match the supplied values. The caller must
    /// keep the image and its memory alive until all uses, including submitted GPU work, complete.
    pub unsafe fn make_vulkan(
        dimensions: impl Into<ISize>,
        info: &TextureInfo,
        layout: vk::ImageLayout,
        queue_family_index: u32,
        image: vk::Image,
        alloc: &vk::Alloc,
    ) -> BackendTexture {
        let dimensions = dimensions.into();
        BackendTexture::construct(|out| unsafe {
            sb::C_BackendTextures_MakeVulkan(
                out,
                dimensions.native(),
                info.sample_count,
                info.mipmapped,
                info.flags,
                info.format,
                info.image_tiling,
                info.image_usage_flags,
                info.sharing_mode,
                info.aspect_mask,
                info.ycbcr_conversion_info.native(),
                layout,
                queue_family_index,
                image,
                alloc.native(),
            )
        })
    }
}

pub mod backend_semaphores {
    //! Wrapping Vulkan semaphores for Graphite submissions.

    use super::*;

    /// Wraps a Vulkan semaphore without taking ownership.
    ///
    /// # Safety
    ///
    /// `semaphore` must be a valid binary semaphore on the device used by Graphite. The caller
    /// must ensure its waits and signals obey Vulkan's synchronization rules and keep it alive
    /// until all submissions using it complete.
    pub unsafe fn make_vulkan(semaphore: vk::Semaphore) -> BackendSemaphore {
        BackendSemaphore::construct(|out| unsafe {
            sb::C_BackendSemaphores_MakeVulkan(out, semaphore)
        })
    }

    /// Returns the underlying `VkSemaphore` if this is a valid Vulkan semaphore.
    pub fn get_vk_semaphore(semaphore: &BackendSemaphore) -> Option<vk::Semaphore> {
        if !semaphore.is_valid() || semaphore.backend() != BackendApi::Vulkan {
            return None;
        }
        Some(unsafe { sb::C_BackendSemaphores_GetVkSemaphore(semaphore.native()) })
    }
}
