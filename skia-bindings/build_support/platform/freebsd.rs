use std::path::PathBuf;

use super::{linux, prelude::*};

/// Builds Skia for FreeBSD as a Linux GN target, with the header paths of FreeBSD ports and LLVM's
/// archiver.
pub struct FreeBsd;

impl PlatformDetails for FreeBsd {
    fn freetype_build(&self) -> FreeTypeBuild {
        FreeTypeBuild::Always
    }

    // `bin/fetch-gn` downloads no gn for FreeBSD, so the `gn` of FreeBSD ports runs instead.
    fn host_gn_command(&self) -> Option<PathBuf> {
        Some("gn".into())
    }

    fn gn_args(&self, config: &BuildConfiguration, builder: &mut GnArgsBuilder) {
        // Skia's GN files only define `is_linux` (there is no `is_freebsd`) for Unix desktop
        // components such as `SkLog_stdio.cpp`, GLX, and `SK_R32_SHIFT=16`.
        // `builder.target_str` stays set to the FreeBSD target triple so clang compiles for FreeBSD.
        builder.target_os_and_default_cpu("linux");

        // FreeBSD's base `/usr/bin/ar` (elftoolchain) cannot read the `@file` response files of
        // Skia's ninja rules. The base system also ships `llvm-ar`, which can.
        builder.arg("ar", quote("llvm-ar"));

        // `-idirafter` searches the ports headers after Skia's vendored `-isystem` third-party
        // headers (e.g. zlib/libpng), so they never shadow them.
        builder.cflags(PORTS_INCLUDE_FLAGS.map(String::from));

        // FreeBSD ports install the FreeType headers under `/usr/local/include/freetype2`.
        // Clang resolves `-I=` under `--sysroot` in a cross build but ignores it without one, so the
        // plain `-I` serves a native build. The sysroot path comes first and wins when both exist.
        if !config.features[feature::EMBED_FREETYPE] {
            builder.cflag("-I=/usr/local/include/freetype2");
            builder.cflag("-I/usr/local/include/freetype2");
        }
    }

    fn bindgen_args(&self, _target: &Target, builder: &mut BindgenArgsBuilder) {
        builder.args(PORTS_INCLUDE_FLAGS.map(String::from));
    }

    fn link_libraries(&self, features: &Features) -> Vec<String> {
        linux::link_libraries_with_cpp_stdlib(features, "c++")
    }
}

/// The flags that add the headers of FreeBSD ports (fontconfig, GL, etc.) in
/// `/usr/local/include`. Clang resolves the `=` form under `--sysroot` in a cross build and
/// ignores it without one, where the plain form applies.
const PORTS_INCLUDE_FLAGS: [&str; 2] = [
    "-idirafter=/usr/local/include",
    "-idirafter/usr/local/include",
];
