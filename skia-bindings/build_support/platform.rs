//! All the configuration settings that can be resolved statically for a platform target. From the
//! environment, and current build configurations.

use std::path::PathBuf;

use self::prelude::quote;
use super::{
    cargo::{self, Target},
    clang,
    features::Features,
    skia::BuildConfiguration,
};
use crate::build_support::features::feature;

pub mod alpine;
pub mod android;
mod apple;
pub mod emscripten;
pub mod freebsd;
mod generic;
pub mod ios;
pub mod linux;
pub mod macos;
mod ohos;
pub mod tvos;
pub mod visionos;
pub mod wasm32_unknown_unknown;
mod windows;

/// Returns the list of redundant features for the given platform.
///
/// It currently only checks for freetype dependent features.
pub fn redundant_features(features: &Features, target: &Target) -> Features {
    use feature::{EMBED_FREETYPE, FREETYPE_ALONGSIDE_NATIVE, FREETYPE_WOFF2};

    let ignored: &[&'static str] = match details(target).freetype_build() {
        // FreeType is built anyway.
        FreeTypeBuild::Always => &[FREETYPE_ALONGSIDE_NATIVE],
        // FreeType next to a native font backend is always embedded.
        FreeTypeBuild::Optional if builds_freetype_alongside_native(target, features) => {
            &[EMBED_FREETYPE]
        }
        FreeTypeBuild::Optional => feature::FREETYPE_SPECIFIC,
        FreeTypeBuild::Never => &[EMBED_FREETYPE, FREETYPE_WOFF2, FREETYPE_ALONGSIDE_NATIVE],
    };

    let mut redundant = Features::default();
    for &name in ignored {
        if features[name] {
            redundant += name;
        }
    }
    redundant
}

/// Whether Skia is built with FreeType for the target and features.
pub fn uses_freetype(target: &Target, features: &Features) -> bool {
    details(target).freetype_build() == FreeTypeBuild::Always
        || builds_freetype_alongside_native(target, features)
}

/// Whether `freetype-alongside-native` builds FreeType next to the native font backend of the
/// target.
pub fn builds_freetype_alongside_native(target: &Target, features: &Features) -> bool {
    details(target).freetype_build() == FreeTypeBuild::Optional
        && features[feature::FREETYPE_ALONGSIDE_NATIVE]
}

/// Runs the target platform's preparations for the build script. Call it once, before anything
/// loads libclang, because a platform may select the libclang that bindgen uses, and before the
/// build script starts any thread, because a platform may set environment variables.
pub fn prepare_build(target: &Target, features: &Features) {
    // `src/wasm_libc.rs` is compiled under this configuration name. rustc checks the name on
    // every target, so every target declares it.
    println!("cargo:rustc-check-cfg=cfg(skia_wasm_libc)");
    details(target).prepare_build(features);
}

pub fn gn_args(config: &BuildConfiguration, mut builder: GnArgsBuilder) -> Vec<(String, String)> {
    details(&config.target).gn_args(config, &mut builder);
    builder.into_gn_args()
}

#[derive(Clone, Debug)]
pub struct BindgenAndCCArgs {
    pub shared_args: Vec<String>,
    pub bindgen_only_args: Vec<String>,
    pub target_override: Option<String>,
    /// See [`BindgenArgsBuilder::skip_include_path_detection`].
    pub detect_include_paths: bool,
}

pub fn bindgen_and_cc_args(target: &Target, sysroot: Option<&str>) -> BindgenAndCCArgs {
    let mut builder = BindgenArgsBuilder::new(sysroot);
    details(target).bindgen_args(target, &mut builder);
    builder.into_bindgen_and_cc_args()
}

/// Lets the target platform choose the compiler of the bindings, or add flags that only the
/// compiler needs and bindgen does not.
pub fn configure_cc(target: &Target, cc_build: &mut cc::Build) {
    details(target).configure_cc(cc_build);
}

pub fn link_libraries(features: &Features, target: &Target) -> Vec<String> {
    details(target).link_libraries(features)
}

pub fn filter_features(
    target: &Target,
    use_system_libraries: bool,
    features: Features,
) -> Features {
    details(target).filter_platform_features(use_system_libraries, features)
}

/// When a platform's Skia build includes FreeType, the font rasterizer that Linux, Android and
/// WebAssembly use.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum FreeTypeBuild {
    /// Skia renders text with FreeType.
    Always,
    /// The platform renders text natively, for example with CoreText or DirectWrite. The feature
    /// `freetype-alongside-native` builds FreeType next to it, for `FontMgr::custom_empty()`.
    Optional,
    /// Skia is built without FreeType.
    Never,
}

pub trait PlatformDetails {
    /// The platform's FreeType policy, which decides `skia_use_freetype` and which FreeType
    /// features are redundant.
    fn freetype_build(&self) -> FreeTypeBuild;

    /// Whether the platform supplies its own compiler tools (`cc`/`cxx`/`ar`)
    /// through `gn_args`. When `true`, the default compiler tools derived from
    /// the host environment (`CC`/`CXX`) must not be written, as they would
    /// conflict and cannot build for the target anyway.
    fn provides_tools(&self) -> bool {
        false
    }

    /// The gn command to run when this platform is the build host and `SKIA_GN_COMMAND` is unset.
    /// `None` downloads Skia's gn with `bin/fetch-gn`.
    fn host_gn_command(&self) -> Option<PathBuf> {
        None
    }

    /// Prepares the build script for the platform, for example by checking `features`, linking a
    /// runtime, or setting environment variables that later steps read. Runs once, before Skia is
    /// built or bound, and before the build script starts any thread.
    fn prepare_build(&self, _features: &Features) {}

    fn gn_args(&self, config: &BuildConfiguration, builder: &mut GnArgsBuilder);
    fn bindgen_args(&self, _target: &Target, _builder: &mut BindgenArgsBuilder) {}

    /// Configures the `cc` build of the bindings beyond the arguments that it shares with bindgen.
    fn configure_cc(&self, _cc_build: &mut cc::Build) {}

    fn link_libraries(&self, features: &Features) -> Vec<String>;
    fn filter_platform_features(
        &self,
        _use_system_libraries: bool,
        features: Features,
    ) -> Features {
        features
    }
}

pub fn provides_tools(target: &Target) -> bool {
    details(target).provides_tools()
}

/// The gn command the build host supplies when `SKIA_GN_COMMAND` is unset. gn runs on the build
/// host, so this asks the host's platform, not the target's.
pub fn host_gn_command() -> Option<PathBuf> {
    details(&cargo::host()).host_gn_command()
}

fn details(target: &Target) -> &dyn PlatformDetails {
    let host = cargo::host();
    match target.as_strs() {
        ("wasm32", "unknown", "emscripten", _) => &emscripten::Emscripten,
        ("wasm32", "unknown", "unknown", _) => &wasm32_unknown_unknown::Wasm32UnknownUnknown,
        (_, "linux", "android", _) | (_, "linux", "androideabi", _) => &android::Android,
        (_, "apple", "darwin", _) => &macos::MacOs,
        (_, "apple", "ios", _) => &ios::Ios,
        (_, "apple", "tvos", _) => &tvos::TvOs,
        (_, "apple", "visionos", _) => &visionos::VisionOs,
        (_, _, "windows", Some("msvc")) if host.is_windows() => &windows::Msvc,
        (_, _, "windows", _) => &windows::Generic,
        (_, "unknown", "linux", Some("ohos")) => &ohos::OpenHarmony,
        (_, "unknown", "linux", Some("musl")) => &alpine::Musl,
        (_, _, "linux", _) => &linux::Linux,
        (_, _, "freebsd", _) => &freebsd::FreeBsd,
        _ => &generic::Generic,
    }
}

#[derive(Debug)]
pub struct GnArgsBuilder {
    target_arch: String,
    target_str: Option<String>,
    /// The target's sysroot, `None` when the build uses the compiler's default.
    sysroot: Option<String>,
    gn_args: Vec<(String, String)>,
    skia_cflags: Vec<String>,
}

impl GnArgsBuilder {
    pub fn new(target: &Target, sysroot: Option<&str>) -> Self {
        Self {
            target_arch: target.architecture.clone(),
            target_str: Some(target.to_string()),
            sysroot: sysroot.map(Into::into),
            gn_args: Vec::default(),
            skia_cflags: Vec::default(),
        }
    }

    pub fn sysroot(&self) -> Option<&str> {
        self.sysroot.as_deref()
    }

    /// Overwrite the default target.
    pub fn target(&mut self, target: impl Into<Option<String>>) {
        self.target_str = target.into();
    }

    /// Set a Skia GN arg.
    pub fn arg(&mut self, name: impl Into<String>, value: impl Into<String>) -> &mut Self {
        self.gn_args.push((name.into(), value.into()));
        self
    }

    /// Set a Skia C flag.
    pub fn cflag(&mut self, flag: impl Into<String>) -> &mut Self {
        self.skia_cflags.push(flag.into());
        self
    }

    /// Set multiple Skia C flags.
    pub fn cflags(&mut self, flags: impl IntoIterator<Item = String>) {
        flags.into_iter().for_each(|s| {
            self.cflag(s);
        });
    }

    /// Explicitly set `target_os` to the value and `target_cpu` to clang's default. By default,
    /// none of them are set.
    pub fn target_os_and_default_cpu(&mut self, os: impl Into<String>) {
        self.arg("target_os", quote(&os.into()));
        self.arg("target_cpu", quote(clang::target_arch(&self.target_arch)));
    }

    pub fn into_gn_args(mut self) -> Vec<(String, String)> {
        let mut asmflags = Vec::new();

        if let Some(target) = &self.target_str {
            let target = format!("--target={target}");
            self.cflag(&target);
            asmflags.push(target);
        }

        if !self.skia_cflags.is_empty() {
            let cflags = format!(
                "[{}]",
                self.skia_cflags
                    .iter()
                    .map(|s| quote(s))
                    .collect::<Vec<_>>()
                    .join(",")
            );

            self.arg("extra_cflags", cflags.clone());
        }

        if !asmflags.is_empty() {
            let asmflags = format!(
                "[{}]",
                asmflags
                    .iter()
                    .map(|s| quote(s))
                    .collect::<Vec<_>>()
                    .join(",")
            );
            self.arg("extra_asmflags", asmflags);
        }

        self.gn_args.into_iter().collect()
    }
}

#[derive(Debug)]
pub struct BindgenArgsBuilder {
    /// sysroot if set explicitly.
    sysroot: Option<String>,
    sysroot_prefix: String,
    shared_args: Vec<String>,
    bindgen_only_args: Vec<String>,
    target_override: Option<String>,
    detect_include_paths: bool,
}

impl BindgenArgsBuilder {
    pub fn new(sysroot: Option<&str>) -> Self {
        Self {
            sysroot: sysroot.map(|s| s.into()),
            sysroot_prefix: "--sysroot=".into(),
            shared_args: Vec::new(),
            bindgen_only_args: Vec::new(),
            target_override: None,
            detect_include_paths: true,
        }
    }

    pub fn sysroot(&self) -> Option<&str> {
        self.sysroot.as_deref()
    }

    /// Set the sysroot.
    pub fn set_sysroot(&mut self, sysroot: impl Into<String>) {
        self.sysroot = Some(sysroot.into())
    }

    /// If a sysroot is set, we use the default prefix `--sysroot=` for setting it, but some
    /// platforms may object.
    pub fn sysroot_prefix(&mut self, prefix: impl Into<String>) {
        self.sysroot_prefix = prefix.into();
    }

    /// Set a Bindgen Clang arg.
    pub fn arg(&mut self, arg: impl Into<String>) -> &mut Self {
        self.shared_args.push(arg.into());
        self
    }

    /// Set multiple Bindgen Clang arguments.
    pub fn args(&mut self, arguments: impl IntoIterator<Item = String>) {
        arguments.into_iter().for_each(|s| {
            self.arg(s);
        });
    }

    /// Set an argument used only by Bindgen's Clang invocation.
    pub fn bindgen_only_arg(&mut self, arg: impl Into<String>) -> &mut Self {
        self.bindgen_only_args.push(arg.into());
        self
    }

    pub fn into_bindgen_and_cc_args(mut self) -> BindgenAndCCArgs {
        if let Some(sysroot) = &self.sysroot {
            let sysroot_arg = format!("{}{}", self.sysroot_prefix, sysroot);
            self.arg(&sysroot_arg);
        }

        BindgenAndCCArgs {
            shared_args: self.shared_args,
            bindgen_only_args: self.bindgen_only_args,
            target_override: self.target_override,
            detect_include_paths: self.detect_include_paths,
        }
    }

    pub fn override_target(&mut self, target: &str) {
        self.target_override = Some(target.to_owned());
    }

    /// Keeps bindgen from adding the include directories of the `clang` executable it finds.
    pub fn skip_include_path_detection(&mut self) {
        self.detect_include_paths = false;
    }
}

pub mod prelude {
    pub use self::{cargo::Target, skia::BuildConfiguration};
    pub use super::{BindgenArgsBuilder, FreeTypeBuild, GnArgsBuilder, PlatformDetails};
    pub use crate::build_support::{cargo, clang, features::Features, features::feature, skia};

    pub fn quote(s: &str) -> String {
        format!("\"{s}\"")
    }

    pub fn yes() -> String {
        "true".into()
    }

    pub fn no() -> String {
        "false".into()
    }

    pub fn yes_if(y: bool) -> String {
        if y { yes() } else { no() }
    }
}
