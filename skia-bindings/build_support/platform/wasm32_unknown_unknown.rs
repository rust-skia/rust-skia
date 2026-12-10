//! Builds Skia for `wasm32-unknown-unknown` with the [WASI SDK](https://github.com/WebAssembly/wasi-sdk),
//! a clang distribution with a C and C++ runtime for WebAssembly.
//!
//! Skia, the bindings, and bindgen use clang's target `wasm32-wasip1`, the target that the WASI
//! SDK's headers and libraries are built for. The resulting objects link into the Rust module like
//! any other `wasm32` objects. The functions that the SDK's libc imports from a WASI host are
//! defined in `src/wasm_libc.rs` instead, so the module imports nothing that a browser lacks.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use super::prelude::*;

/// The WASI SDK release that the build is tested with. Other releases get a warning, not an
/// error, because a newer one usually works.
const WASI_SDK_VERSION: &str = "33";

/// Where the WASI SDK's Debian package installs it. Used when `WASI_SDK_PATH` is not set.
const DEFAULT_WASI_SDK_PATH: &str = "/opt/wasi-sdk";

/// The clang target of the WASI SDK's headers and libraries.
const CLANG_TARGET: &str = "wasm32-wasip1";

/// The directory of compiler-rt's libraries for `CLANG_TARGET`.
const COMPILER_RT_TARGET: &str = "wasm32-unknown-wasip1";

/// Flags for every C and C++ compilation: Skia, the bindings, and bindgen.
///
/// - Skia's raster pipeline and skcms chain their stages with `[[clang::musttail]]`, which needs
///   WebAssembly's tail calls.
/// - With tail calls, an optimizing clang 22 also turns ordinary calls in tail position into tail
///   calls. For an argument that is a struct passed by value, it frees the caller's stack frame
///   before the call but passes a pointer to the struct's copy in that frame. The callee then
///   overwrites the copy with its own locals before reading it. Release builds of Graphite's
///   stencil RenderSteps got garbage stencil settings this way, and `DawnGraphicsPipeline::Make`
///   trapped on them. `-fno-optimize-sibling-calls` keeps only the tail calls that `musttail`
///   requires.
/// - libpng and FreeType recover from errors with `setjmp` and `longjmp`, which the WASI SDK
///   implements with WebAssembly's exception handling. Its `setjmp.h` requires
///   `-wasm-enable-sjlj`.
/// - Skia's GN configuration compiles every WebAssembly build with `-pthread`, which turns on the
///   `atomics` feature and makes `errno` and C++'s `thread_local` variables thread-local. The WASI
///   SDK's libc is compiled without the feature, so its `errno` is an ordinary global. wasm-ld
///   resolves a thread-local access to an ordinary global to the global's address plus the start
///   of the thread-local data, which is never 0 since LLVM 23, and isn't 0 before it in a module
///   with thread-local data such as Skia's. `errno = 0` then writes into the heap or out of the
///   module's memory ([llvm-project#244886](https://github.com/llvm/llvm-project/issues/244886)).
///   Turning the feature off again makes every such variable an ordinary global. The module has
///   one thread, so the atomic operations, which then compile to plain ones, lose nothing.
///   `-mno-atomics` is not allowed next to `-pthread`, so the flag goes to clang's frontend
///   directly. `-Xclang` passes one argument on, so `-target-feature` and `-atomics` each need
///   one.
/// - clang emits the legacy exception handling instructions by default. Browsers reject a module
///   that mixes them with the standard ones, which Rust emits for unwinding panics, so Skia uses
///   the standard ones too.
/// - Skia's POSIX file port maps files with `mmap`, which wasi-libc only declares when its
///   emulation, which reads the file into memory, is requested. The browser has no files, so the
///   emulation never runs.
/// - ICU's decimal number code includes `signal.h` and can raise `SIGFPE`, which wasi-libc only
///   declares when its signal emulation is requested.
const COMMON_FLAGS: &[&str] = &[
    "-mtail-call",
    "-fno-optimize-sibling-calls",
    "-D_WASI_EMULATED_MMAN",
    "-D_WASI_EMULATED_SIGNAL",
    "-mllvm",
    "-wasm-enable-sjlj",
    "-mllvm",
    "-wasm-use-legacy-eh=false",
    "-Xclang",
    "-target-feature",
    "-Xclang",
    "-atomics",
];

/// Flags for ICU, which Skia compiles for text layout. ICU reads the time zone from `tzset`,
/// `timezone`, and `tzname` unless one of these macros is defined. wasi-libc has none of the
/// three, so ICU falls back to comparing local time with UTC. GN passes the flags to all of Skia,
/// and only ICU reads these macros.
const ICU_FLAGS: &[&str] = &[
    "-DU_HAVE_TZSET=0",
    "-DU_HAVE_TIMEZONE=0",
    "-DU_HAVE_TZNAME=0",
];

/// The platform of `wasm32-unknown-unknown`, built with the WASI SDK.
pub struct Wasm32UnknownUnknown;

impl PlatformDetails for Wasm32UnknownUnknown {
    fn freetype_build(&self) -> FreeTypeBuild {
        FreeTypeBuild::Always
    }

    fn provides_tools(&self) -> bool {
        // Only the WASI SDK's clang has the C++ runtime for the target.
        true
    }

    fn prepare_build(&self, features: &Features) {
        // Skia's WebGL interface calls Emscripten's GL functions, and the WASI SDK has no GL
        // headers. Checked here, because a build against a prebuilt Skia never asks for GN's
        // arguments.
        assert!(
            !features[feature::GL],
            "The feature `gl` is not supported on `wasm32-unknown-unknown`. Use the feature \
             `wgpu`, which draws on WebGPU and on WebGL2, or build for \
             `wasm32-unknown-emscripten`."
        );
        link_runtime();
        use_sdk_libclang();
    }

    fn gn_args(&self, _config: &BuildConfiguration, builder: &mut GnArgsBuilder) {
        let sdk = WasiSdk::get();

        builder.target(CLANG_TARGET.to_string());
        builder.cflags(COMMON_FLAGS.iter().map(|flag| flag.to_string()));
        builder.cflags(ICU_FLAGS.iter().map(|flag| flag.to_string()));
        builder.cflag(format!("--sysroot={}", sdk.sysroot().display()));
        // Skia turns WebGL on for every WebAssembly build by default.
        builder
            .arg("skia_use_webgl", no())
            .arg("target_cpu", quote("wasm"))
            .arg("cc", quote(&sdk.bin("clang").display().to_string()))
            .arg("cxx", quote(&sdk.bin("clang++").display().to_string()))
            .arg("ar", quote(&sdk.bin("llvm-ar").display().to_string()));

        // The custom embedded font manager is enabled by default on WASM, but depends on the
        // undefined symbol `SK_EMBEDDED_FONTS`. Enable the custom empty font manager instead so
        // typeface creation still works. See <https://github.com/rust-skia/rust-skia/issues/648>
        //
        // The custom directory font manager, which the system font manager of the bindings
        // prefers, scans a directory for fonts. The module has no files, so it is turned off.
        builder
            .arg("skia_enable_fontmgr_custom_embedded", no())
            .arg("skia_enable_fontmgr_custom_directory", no())
            .arg("skia_enable_fontmgr_custom_empty", yes());
    }

    fn bindgen_args(&self, _target: &Target, builder: &mut BindgenArgsBuilder) {
        let sdk = WasiSdk::get();
        sdk.warn_on_bindgen_clang_mismatch();
        // The SDK's libclang does not find its own builtin headers, such as `stddef.h`, when
        // bindgen loads it from `LIBCLANG_PATH`. Its install directory comes out empty, so it
        // looks for them relative to the working directory.
        if bindgen::clang_version().full.contains("wasi-sdk") {
            builder.bindgen_only_arg(format!(
                "-resource-dir={}",
                sdk.clang_resource_dir.display()
            ));
        }

        // Another clang would report include directories without the SDK's libc++.
        builder.skip_include_path_detection();
        builder.override_target(CLANG_TARGET);
        builder.set_sysroot(sdk.sysroot().display().to_string());
        builder.args(COMMON_FLAGS.iter().map(|flag| flag.to_string()));
        // visibility=default, otherwise some types may be missing:
        // <https://github.com/rust-lang/rust-bindgen/issues/751#issuecomment-555735577>
        builder.bindgen_only_arg("-fvisibility=default");
    }

    /// Compiles the bindings with the WASI SDK's clang. `cc` knows no compiler for
    /// `wasm32-unknown-unknown` that has a C++ standard library.
    fn configure_cc(&self, cc_build: &mut cc::Build) {
        let sdk = WasiSdk::get();
        cc_build
            .compiler(sdk.bin("clang++"))
            .archiver(sdk.bin("llvm-ar"))
            .flag("-fno-exceptions");
    }

    fn link_libraries(&self, _features: &Features) -> Vec<String> {
        // The target has no system libraries. `link_runtime` links the WASI SDK's.
        Vec::new()
    }

    fn filter_platform_features(
        &self,
        _use_system_libraries: bool,
        mut features: Features,
    ) -> Features {
        features += feature::EMBED_FREETYPE;
        features
    }
}

/// Links the WASI SDK's libc, libc++, `setjmp`, the emulations of `mmap` and of signals, and
/// compiler-rt, which Skia is compiled against, and enables `src/wasm_libc.rs`, which supplies what
/// they import from a WASI host. An application that supplies all of it sets `SKIA_WASM_NO_LIBC`.
fn link_runtime() {
    if cargo::env_var("SKIA_WASM_NO_LIBC").is_some() {
        return;
    }
    println!("cargo:rustc-cfg=skia_wasm_libc");
    let sdk = WasiSdk::get();
    let libs = sdk.sysroot().join("lib").join(CLANG_TARGET);
    // `noeh` holds libc++ without exception support, which matches `-fno-exceptions`.
    for dir in [libs.join("noeh"), libs, sdk.compiler_rt_dir()] {
        println!("cargo:rustc-link-search=native={}", dir.display());
    }
    for lib in [
        "c++",
        "c++abi",
        "c",
        "setjmp",
        "wasi-emulated-mman",
        "wasi-emulated-signal",
        "clang_rt.builtins",
    ] {
        cargo::add_link_lib(format!("static={lib}"));
    }
}

/// Points bindgen at the WASI SDK's libclang, unless `LIBCLANG_PATH` is already set. bindgen then
/// parses the SDK's headers with the clang that compiles them.
///
/// It must run before anything loads libclang, because clang-sys reads the variable when it loads
/// the library.
fn use_sdk_libclang() {
    if cargo::env_var("LIBCLANG_PATH").is_some() {
        return;
    }
    let lib = WasiSdk::get().root.join("lib");
    // SAFETY: `prepare_build` runs before the build script starts any other thread, so nothing
    // reads the environment concurrently.
    unsafe { env::set_var("LIBCLANG_PATH", lib) };
}

/// An installation of the WASI SDK.
struct WasiSdk {
    root: PathBuf,
    /// The SDK's `VERSION` file, whose first line is the release, such as `33.0+m`, followed by
    /// lines such as `llvm-version: 22.1.0`. `None` if the SDK has none.
    version_file: Option<String>,
    /// Clang's resource directory, with its builtin headers and compiler-rt.
    clang_resource_dir: PathBuf,
    /// The major version of the SDK's clang, which names its resource directory.
    clang_major: u32,
}

impl WasiSdk {
    /// The SDK, found on first use.
    fn get() -> &'static Self {
        static SDK: OnceLock<WasiSdk> = OnceLock::new();
        SDK.get_or_init(Self::find)
    }

    /// Finds the SDK at `WASI_SDK_PATH`, or at `/opt/wasi-sdk`, and warns if it is not the release
    /// that the build is tested with.
    fn find() -> Self {
        // `cargo::env_var` also makes cargo re-run the build script when the variable changes.
        let root = cargo::env_var("WASI_SDK_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(DEFAULT_WASI_SDK_PATH));
        let clang = bin(&root, "clang");
        if !clang.exists() {
            panic!(
                "The WASI SDK is not at `{}`. Install release {WASI_SDK_VERSION} from \
                 https://github.com/WebAssembly/wasi-sdk/releases and set `WASI_SDK_PATH` to it.",
                root.display()
            );
        }
        let output = Command::new(&clang)
            .arg("-print-resource-dir")
            .output()
            .unwrap_or_else(|error| panic!("Cannot run `{}`: {error}", clang.display()));
        if !output.status.success() {
            panic!(
                "`{} -print-resource-dir` failed with {}:\n{}",
                clang.display(),
                output.status,
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let clang_resource_dir = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
        let clang_major = clang_resource_dir
            .file_name()
            .and_then(|name| name.to_str()?.parse().ok())
            .unwrap_or_else(|| {
                panic!(
                    "The resource directory `{}` of the WASI SDK's clang is not named after its \
                     major version.",
                    clang_resource_dir.display()
                )
            });
        let sdk = Self {
            version_file: fs::read_to_string(root.join("VERSION")).ok(),
            root,
            clang_resource_dir,
            clang_major,
        };
        sdk.warn_on_version_mismatch();
        sdk
    }

    fn bin(&self, tool: &str) -> PathBuf {
        bin(&self.root, tool)
    }

    fn sysroot(&self) -> PathBuf {
        self.root.join("share").join("wasi-sysroot")
    }

    /// The directory of compiler-rt's builtins.
    fn compiler_rt_dir(&self) -> PathBuf {
        self.clang_resource_dir.join("lib").join(COMPILER_RT_TARGET)
    }

    fn warn_on_version_mismatch(&self) {
        let Some(version_file) = &self.version_file else {
            cargo::warning(format!(
                "The WASI SDK at `{}` has no `VERSION` file, so its release is not checked. The \
                 build is tested with release {WASI_SDK_VERSION}.",
                self.root.display()
            ));
            return;
        };
        let release = version_file.lines().next().unwrap_or_default().trim();
        let major = release.split('.').next().unwrap_or_default();
        if major != WASI_SDK_VERSION {
            cargo::warning(format!(
                "The WASI SDK at `{}` is release {release}, but the build is tested with release \
                 {WASI_SDK_VERSION}.",
                self.root.display()
            ));
        }
    }

    /// Warns if the libclang that bindgen uses is older than the SDK's clang, which may parse the
    /// SDK's libc++ headers differently or not at all. The SDK ships a libclang in its `lib`
    /// directory, which `LIBCLANG_PATH` can point to.
    fn warn_on_bindgen_clang_mismatch(&self) {
        if let Some((bindgen_major, _)) = bindgen::clang_version().parsed {
            if bindgen_major < self.clang_major {
                cargo::warning(format!(
                    "The libclang used by bindgen has version {bindgen_major}, the WASI SDK's \
                     clang version {}. Set `LIBCLANG_PATH` to `{}`, or leave it unset.",
                    self.clang_major,
                    self.root.join("lib").display()
                ));
            }
        }
    }
}

/// The path of the SDK's `tool` under its `root`.
fn bin(root: &Path, tool: &str) -> PathBuf {
    let exe = if cfg!(windows) {
        format!("{tool}.exe")
    } else {
        tool.to_string()
    };
    root.join("bin").join(exe)
}
