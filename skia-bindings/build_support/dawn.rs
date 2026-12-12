//! Adds Skia's Dawn backend, which the `wgpu` feature builds, to the `cc` build of `skia-bindings`.
//!
//! Skia's Dawn backend is compiled against Dawn's generated WebGPU headers, and bindgen reads the
//! same headers for the Rust types of the `skia-wgpu` shim (ADR 0003). The headers are checked in
//! at `skia-bindings/dawn`, so builds neither download nor generate them.
//! `just dawn-headers <milestone>` generates them again.

use std::fs;
use std::path::{Path, PathBuf};

use crate::build_support::cargo;

/// Adds Skia's Dawn backend to the `cc` build of `skia-bindings`.
///
/// Skia's GN build compiles the Dawn backend only together with all of Dawn, which it builds with
/// CMake. `skia-bindings` therefore leaves `skia_use_dawn` off and compiles the backend's sources
/// itself, with the same defines as its own bindings. No Skia source outside the backend depends
/// on `SK_DAWN`. The caller adds [`include_dir`] for both `cc` and bindgen.
///
/// The backend's calls of the `wgpu*` functions stay undefined in `libskia-bindings.a`. The crate
/// `skia-wgpu` exports them (ADR 0004).
pub fn add_backend_sources(cc_build: &mut cc::Build, skia_source_dir: &Path) {
    for source in backend_sources(skia_source_dir) {
        cc_build.file(source);
    }
    // Hidden references make the linker hide the shim's `wgpu*` definitions on ELF targets, so a
    // shared library that contains Skia neither exports them nor lets another library take over
    // Skia's calls (ADR 0004). `webgpu.h` appends this macro to every function declaration.
    let target = cargo::target();
    let elf = !target.is_windows() && target.vendor != "apple" && !target.is_emscripten();
    if elf {
        cc_build.define(
            "WGPU_FUNCTION_ATTRIBUTE",
            "__attribute__((visibility(\"hidden\")))",
        );
        // `webgpu.h` also appends the macro to its callback typedefs, where the compiler ignores
        // the attribute and warns once per typedef and source file, thousands of times. GCC names
        // the warning `attributes`, which in Clang is a group that also covers unknown attributes.
        if cc_build.get_compiler().is_like_clang() {
            cc_build.flag("-Wno-ignored-attributes");
        } else {
            cc_build.flag_if_supported("-Wno-attributes");
        }
    }
    // Skia's internal headers leave many parameters unused, and Skia's own build turns this
    // warning off. `cc` enables it with `-Wall -Wextra` (`/W4` on MSVC) for the whole build.
    cc_build.flag_if_supported("-Wno-unused-parameter");
    cc_build.flag_if_supported("/wd4100");
}

/// Returns the include directory of the checked-in Dawn headers (`webgpu/webgpu.h`,
/// `webgpu/webgpu_cpp.h`, ...).
pub fn include_dir() -> PathBuf {
    cargo::package_dir().join("dawn/include")
}

/// The `.cpp` files of `skia_graphite_dawn_sources` in Skia's `gn/graphite.gni`, the list that
/// Skia's GN build compiles when `skia_use_dawn` is on.
fn backend_sources(skia_source_dir: &Path) -> Vec<PathBuf> {
    let gni = fs::read_to_string(skia_source_dir.join("gn/graphite.gni")).unwrap();
    let sources: Vec<PathBuf> = gni
        .lines()
        .skip_while(|line| *line != "skia_graphite_dawn_sources = [")
        .skip(1)
        .take_while(|line| *line != "]")
        .map(|line| line.trim().trim_end_matches(',').trim_matches('"'))
        .filter(|path| path.ends_with(".cpp"))
        .map(|path| {
            let path = path
                .strip_prefix("$_src/")
                .unwrap_or_else(|| panic!("Unexpected Dawn source path in graphite.gni: {path}"));
            skia_source_dir.join("src").join(path)
        })
        .collect();
    assert!(
        !sources.is_empty(),
        "`skia_graphite_dawn_sources` not found in gn/graphite.gni"
    );
    sources
}
