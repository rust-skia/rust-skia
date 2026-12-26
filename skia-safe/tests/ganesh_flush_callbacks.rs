//! The callbacks set on a Ganesh `FlushInfo` are called when the flushed work is submitted to
//! and finished on the GPU.

#![cfg(all(
    feature = "ganesh",
    any(all(target_os = "macos", feature = "metal"), feature = "vulkan"),
    not(target_os = "android"),
    not(target_os = "emscripten"),
    not(target_os = "ios")
))]

mod common;

use std::cell::Cell;
use std::ffi::c_void;
use std::ptr;

use skia_safe::gpu::{self, DirectContext, FlushInfo, GpuStats, SyncCpu};
use skia_safe::{AlphaType, Color, ColorType, ISize, ImageInfo};

#[derive(Default)]
struct Calls {
    finished: Cell<usize>,
    finished_with_stats: Cell<usize>,
    submitted: Cell<usize>,
    submitted_success: Cell<Option<bool>>,
}

unsafe extern "C" fn finished(context: *mut c_void) {
    let calls = unsafe { &*context.cast::<Calls>() };
    calls.finished.set(calls.finished.get() + 1);
}

unsafe extern "C" fn finished_with_stats(context: *mut c_void, _stats: &GpuStats) {
    let calls = unsafe { &*context.cast::<Calls>() };
    calls
        .finished_with_stats
        .set(calls.finished_with_stats.get() + 1);
}

unsafe extern "C" fn submitted(context: *mut c_void, success: bool) {
    let calls = unsafe { &*context.cast::<Calls>() };
    calls.submitted.set(calls.submitted.get() + 1);
    calls.submitted_success.set(Some(success));
}

fn flush_info(calls: &Calls) -> FlushInfo {
    let context = ptr::from_ref(calls).cast_mut().cast::<c_void>();
    let mut info = FlushInfo::default();
    unsafe {
        info.set_finished_proc(Some(finished), context)
            .set_submitted_proc(Some(submitted), context);
    }
    info
}

#[test]
fn calls_back_after_flush_and_submit() {
    let calls = Calls::default();
    with_direct_context(|mut context| {
        draw(&mut context);
        let info = flush_info(&calls);

        context.flush(&info).unwrap();
        assert!(context.submit(SyncCpu::Yes));

        assert_eq!(calls.submitted.get(), 1);
        assert_eq!(calls.submitted_success.get(), Some(true));
        assert_eq!(calls.finished.get(), 1);
    });
}

#[test]
fn prefers_the_finished_proc_with_stats() {
    let calls = Calls::default();
    with_direct_context(|mut context| {
        draw(&mut context);
        let mut info = flush_info(&calls);
        info.set_gpu_stats_flags(context.supported_gpu_stats());
        unsafe {
            info.set_finished_with_stats_proc(
                Some(finished_with_stats),
                ptr::from_ref(&calls).cast_mut().cast(),
            );
        }
        assert_eq!(info.gpu_stats_flags(), context.supported_gpu_stats());

        context.flush(&info).unwrap();
        assert!(context.submit(SyncCpu::Yes));

        assert_eq!(calls.finished_with_stats.get(), 1);
        assert_eq!(calls.finished.get(), 0);
    });
}

#[test]
fn calls_back_when_the_context_is_dropped_before_submitting() {
    let calls = Calls::default();
    with_direct_context(|mut context| {
        draw(&mut context);
        context.flush(&flush_info(&calls)).unwrap();
        drop(context);

        assert_eq!(calls.submitted.get(), 1);
        assert_eq!(calls.finished.get(), 1);
    });
}

#[test]
fn calls_back_immediately_when_the_context_is_abandoned() {
    let calls = Calls::default();
    with_direct_context(|mut context| {
        context.abandon();
        let info = flush_info(&calls);

        assert!(context.flush(&info).is_err());

        assert_eq!(calls.submitted.get(), 1);
        assert_eq!(calls.submitted_success.get(), Some(false));
        assert_eq!(calls.finished.get(), 1);
    });
}

fn draw(context: &mut DirectContext) {
    let image_info = ImageInfo::new(
        ISize::new(16, 16),
        ColorType::RGBA8888,
        AlphaType::Premul,
        None,
    );
    let mut surface = gpu::surfaces::render_target(
        context,
        gpu::Budgeted::Yes,
        &image_info,
        None,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    surface.canvas().clear(Color::RED);
}

#[cfg(all(target_os = "macos", feature = "metal"))]
fn with_direct_context(test: impl FnOnce(DirectContext)) {
    use objc2::rc::Retained;
    use objc2_metal::{MTLCreateSystemDefaultDevice, MTLDevice};

    let Some(device) = MTLCreateSystemDefaultDevice() else {
        eprintln!("skipped: no Metal device available");
        return;
    };
    let Some(queue) = device.newCommandQueue() else {
        eprintln!("skipped: no Metal command queue available");
        return;
    };
    let backend = unsafe {
        gpu::mtl::BackendContext::new(
            Retained::as_ptr(&device) as gpu::mtl::Handle,
            Retained::as_ptr(&queue) as gpu::mtl::Handle,
        )
    };
    let Some(context) = gpu::direct_contexts::make_metal(&backend, None) else {
        eprintln!("skipped: no Metal context available");
        return;
    };
    test(context);
}

#[cfg(not(all(target_os = "macos", feature = "metal")))]
fn with_direct_context(test: impl FnOnce(DirectContext)) {
    let Some(vulkan) = common::vulkan::Vulkan::new() else {
        eprintln!("skipped: no Vulkan device available");
        return;
    };
    let Some(context) = vulkan.direct_context() else {
        eprintln!("skipped: no Vulkan context available");
        return;
    };
    test(context);
}
