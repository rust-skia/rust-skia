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
        // Skia's GN files have no `is_freebsd` and enable Unix desktop parts such as
        // `SkLog_stdio.cpp`, GLX, and `SK_R32_SHIFT=16` only under `is_linux`, so FreeBSD builds as
        // `linux`. `builder.target_str` stays the FreeBSD target triple, so clang compiles for
        // FreeBSD.
        builder.target_os_and_default_cpu("linux");

        // FreeBSD's base `/usr/bin/ar` (elftoolchain) cannot read the `@file` response files of
        // Skia's ninja rules. The base system also ships `llvm-ar`, which can.
        builder.arg("ar", quote("llvm-ar"));

        let in_sysroot = builder.sysroot().is_some();
        // `-idirafter` searches the ports headers (fontconfig, GL, etc.) after Skia's vendored
        // `-isystem` third-party headers (e.g. zlib/libpng), so they never shadow them.
        builder.cflag(ports_include(
            "-idirafter",
            "/usr/local/include",
            in_sysroot,
        ));

        if !config.features[feature::EMBED_FREETYPE] {
            builder.cflag(ports_include(
                "-I",
                "/usr/local/include/freetype2",
                in_sysroot,
            ));
        }
    }

    fn bindgen_args(&self, _target: &Target, builder: &mut BindgenArgsBuilder) {
        let in_sysroot = builder.sysroot().is_some();
        builder.arg(ports_include(
            "-idirafter",
            "/usr/local/include",
            in_sysroot,
        ));
    }

    fn link_libraries(&self, features: &Features) -> Vec<String> {
        linux::link_libraries_with_cpp_stdlib(features, "c++")
    }
}

/// The include flag `option` for a directory that FreeBSD ports install into. A cross build gets
/// the `=` form, which clang resolves under `--sysroot`, so the build host's directory never takes
/// part. A native build gets the plain form, because clang ignores the `=` form without a sysroot.
fn ports_include(option: &str, directory: &str, in_sysroot: bool) -> String {
    if in_sysroot {
        format!("{option}={directory}")
    } else {
        format!("{option}{directory}")
    }
}
