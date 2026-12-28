//! Ganesh has to keep the GPU program that it draws with, whatever size the program cache has.
//!
//! macOS provides an OpenGL software renderer, so this test needs no GPU.

#![cfg(all(target_os = "macos", feature = "gl"))]

use std::ffi::c_void;
use std::ptr;

use skia_safe::{AlphaType, Color, ColorType, ImageInfo, Paint, gpu};

#[test]
fn a_program_cache_without_room_keeps_the_program_in_use() {
    make_software_gl_context_current();

    for cache_size in [0, -1] {
        let mut options = gpu::ContextOptions::default();
        options.runtime_program_cache_size = cache_size;
        let interface = gpu::gl::Interface::new_native().unwrap();
        let mut context = gpu::direct_contexts::make_gl(interface, &options).unwrap();

        let info = ImageInfo::new((16, 16), ColorType::RGBA8888, AlphaType::Premul, None);
        let mut surface = gpu::surfaces::render_target(
            &mut context,
            gpu::Budgeted::Yes,
            &info,
            None,
            gpu::SurfaceOrigin::TopLeft,
            None,
            false,
            None,
        )
        .unwrap();

        let mut paint = Paint::default();
        paint.set_color(Color::RED).set_anti_alias(true);
        surface.canvas().draw_circle((8, 8), 6.0, &paint);

        let mut pixel = [0; 4];
        let info = info.with_dimensions((1, 1));
        assert!(surface.read_pixels(&info, &mut pixel, 4, (8, 8)));
        assert_eq!(pixel, [255, 0, 0, 255]);
    }
}

fn make_software_gl_context_current() {
    // Values of `CGLPixelFormatAttribute` and `CGLOpenGLProfile` in `OpenGL/CGLTypes.h`, and of
    // `kCGLRendererGenericFloatID` in `OpenGL/CGLRenderers.h`.
    const OPENGL_PROFILE: u32 = 99;
    const PROFILE_3_2_CORE: u32 = 0x3200;
    const RENDERER_ID: u32 = 70;
    const GENERIC_FLOAT_RENDERER: u32 = 0x00020400;

    let attributes = [
        OPENGL_PROFILE,
        PROFILE_3_2_CORE,
        RENDERER_ID,
        GENERIC_FLOAT_RENDERER,
        0,
    ];
    let mut pixel_format = ptr::null_mut();
    let mut context = ptr::null_mut();
    unsafe {
        let error = CGLChoosePixelFormat(attributes.as_ptr(), &mut pixel_format, &mut 0);
        assert_eq!(error, 0);
        let error = CGLCreateContext(pixel_format, ptr::null_mut(), &mut context);
        assert_eq!(error, 0);
        assert_eq!(CGLSetCurrentContext(context), 0);
    }
}

#[link(name = "OpenGL", kind = "framework")]
unsafe extern "C" {
    fn CGLChoosePixelFormat(
        attributes: *const u32,
        pixel_format: *mut *mut c_void,
        format_count: *mut i32,
    ) -> i32;
    fn CGLCreateContext(
        pixel_format: *mut c_void,
        shared: *mut c_void,
        context: *mut *mut c_void,
    ) -> i32;
    fn CGLSetCurrentContext(context: *mut c_void) -> i32;
}
