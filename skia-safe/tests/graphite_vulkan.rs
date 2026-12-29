//! Render into an application-owned image across two submissions synchronized by a VkSemaphore.

#![cfg(all(
    feature = "graphite",
    feature = "vulkan",
    not(target_os = "android"),
    not(target_os = "emscripten"),
    not(target_os = "ios")
))]

mod common;

use ash::vk::{self, Handle};
use common::vulkan::Vulkan;
use skia_safe::gpu::graphite::{self, InsertRecordingInfo, InsertStatus, vk as gvk};
use skia_safe::gpu::vk as sk_vk;
use skia_safe::{AlphaType, Color, Color4f, ColorType, ImageInfo, Paint, Rect};

#[test]
fn render_to_a_borrowed_image_with_a_vulkan_semaphore() {
    let Some(vulkan) = Vulkan::new() else {
        eprintln!("skipped: no Vulkan device available");
        return;
    };
    let Some(mut context) = vulkan.graphite_context() else {
        eprintln!("skipped: no Graphite Vulkan context available");
        return;
    };

    let device = &vulkan.device;
    let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT
        | vk::ImageUsageFlags::INPUT_ATTACHMENT
        | vk::ImageUsageFlags::SAMPLED
        | vk::ImageUsageFlags::TRANSFER_SRC
        | vk::ImageUsageFlags::TRANSFER_DST;
    let image_info = vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(vk::Format::R8G8B8A8_UNORM)
        .extent(vk::Extent3D {
            width: 2,
            height: 1,
            depth: 1,
        })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .usage(usage);
    let image = unsafe { device.create_image(&image_info, None) }.unwrap();
    let requirements = unsafe { device.get_image_memory_requirements(image) };
    let allocate = vk::MemoryAllocateInfo::default()
        .allocation_size(requirements.size)
        .memory_type_index(requirements.memory_type_bits.trailing_zeros());
    let memory = unsafe { device.allocate_memory(&allocate, None) }.unwrap();
    unsafe { device.bind_image_memory(image, memory, 0) }.unwrap();
    let semaphore =
        unsafe { device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None) }.unwrap();

    let info = gvk::TextureInfo {
        format: sk_vk::Format::R8G8B8A8_UNORM,
        image_usage_flags: usage.as_raw(),
        ..Default::default()
    };
    let texture = unsafe {
        gvk::backend_textures::make_vulkan(
            (2, 1),
            &info,
            sk_vk::ImageLayout::UNDEFINED,
            sk_vk::QUEUE_FAMILY_IGNORED,
            image.as_raw() as _,
            &sk_vk::Alloc::default(),
        )
    };
    let mut recorder = context.make_recorder(None).unwrap();
    let mut surface = graphite::surfaces::wrap_backend_texture(
        &mut recorder,
        &texture,
        ColorType::RGBA8888,
        None,
        None,
    )
    .unwrap();

    // Only the VkSemaphore needs to survive the insert calls, not the temporary wrappers.
    let wrap = || unsafe { gvk::backend_semaphores::make_vulkan(semaphore.as_raw() as _) };
    assert_eq!(
        gvk::backend_semaphores::get_vk_semaphore(&wrap()),
        Some(semaphore.as_raw() as _)
    );
    surface.canvas().clear(Color::RED);
    let mut clear = recorder.snap().unwrap();
    assert_eq!(
        context
            .insert_recording(&InsertRecordingInfo::new(&mut clear).signal_semaphores(&[wrap()])),
        InsertStatus::Success
    );
    assert!(context.submit(None));

    surface.canvas().draw_rect(
        Rect::from_xywh(1.0, 0.0, 1.0, 1.0),
        &Paint::new(Color4f::from(Color::GREEN), None),
    );
    let mut draw = recorder.snap().unwrap();
    assert_eq!(
        context.insert_recording(&InsertRecordingInfo::new(&mut draw).wait_semaphores(&[wrap()])),
        InsertStatus::Success
    );
    assert!(context.submit_and_wait());

    let info = ImageInfo::new((2, 1), ColorType::RGBA8888, AlphaType::Premul, None);
    let mut pixels = [0; 8];
    assert!(context.read_pixels(&mut surface, &info, &mut pixels, 8, (0, 0)));
    assert_eq!(pixels, [255, 0, 0, 255, 0, 255, 0, 255]);

    drop((draw, clear, surface, recorder, texture, context));
    unsafe {
        device.destroy_semaphore(semaphore, None);
        device.destroy_image(image, None);
        device.free_memory(memory, None);
    }
}
