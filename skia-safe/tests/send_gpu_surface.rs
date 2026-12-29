//! A GPU surface can not be sent to another thread, even when its handle is the only reference to
//! it, because the surface shares its context or recorder with the sending thread.

#![cfg(all(
    any(feature = "ganesh", feature = "graphite"),
    any(all(target_os = "macos", feature = "metal"), feature = "vulkan"),
    not(target_os = "android"),
    not(target_os = "emscripten"),
    not(target_os = "ios")
))]

mod common;

use skia_safe::{ConditionallySend, ImageInfo, gpu};

#[cfg(feature = "ganesh")]
#[test]
fn a_ganesh_surface_can_not_be_sent() {
    let Some(mut ganesh) = common::ganesh::Ganesh::new() else {
        eprintln!("skipped: no Ganesh context available");
        return;
    };
    let surface = gpu::surfaces::render_target(
        &mut ganesh.context,
        gpu::Budgeted::Yes,
        &image_info(),
        None,
        None,
        None,
        None,
        None,
    )
    .unwrap();

    assert!(surface.is_unique());
    assert!(!surface.can_send());
}

#[cfg(feature = "graphite")]
#[test]
fn a_graphite_surface_can_not_be_sent() {
    let Some(mut graphite) = common::graphite::Graphite::new() else {
        eprintln!("skipped: no Graphite context available");
        return;
    };
    let mut recorder = graphite.context.make_recorder(None).unwrap();
    let surface = gpu::graphite::surfaces::render_target(
        &mut recorder,
        &image_info(),
        gpu::Mipmapped::No,
        None,
        None,
    )
    .unwrap();

    assert!(surface.is_unique());
    assert!(!surface.can_send());
}

fn image_info() -> ImageInfo {
    ImageInfo::new_n32_premul((16, 16), None)
}
