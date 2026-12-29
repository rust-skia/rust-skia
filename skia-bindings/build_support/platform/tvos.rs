use std::{
    path::PathBuf,
    process::{Command, Stdio},
};

use super::{apple, prelude::*};

pub struct TvOs;

// Same as `MIN_IOS_VERSION`: Graphite's `PipelineManager` waits on a `std::atomic`, which requires
// tvOS 14.
const MIN_TVOS_VERSION: &str = "14.0";

impl PlatformDetails for TvOs {
    fn freetype_build(&self) -> FreeTypeBuild {
        FreeTypeBuild::Never
    }

    fn gn_args(&self, config: &BuildConfiguration, builder: &mut GnArgsBuilder) {
        let platform = TvOsPlatform::new(&config.target);

        // Skia's GN build supports `target_os = "tvos"`: it takes the iOS code paths and selects
        // the tvOS SDK (`appletvos` or `appletvsimulator`).
        builder.target_os_and_default_cpu("tvos");

        if platform.is_simulator() {
            builder.arg("ios_use_simulator", yes());
        }

        // The triple sets the platform and the deployment target.
        builder.target(platform.clang_target(&config.target));
    }

    fn bindgen_args(&self, target: &Target, builder: &mut BindgenArgsBuilder) {
        let platform = TvOsPlatform::new(target);
        let sdk = platform.sdk_path();

        builder.arg("-isysroot");
        builder.arg(sdk.to_str().unwrap().to_string());
        apple::use_sdk_libcxx(builder, &sdk);

        builder.override_target(&platform.clang_target(target));
    }

    fn link_libraries(&self, features: &Features) -> Vec<String> {
        let target = cargo::target();
        let mut libs = vec![
            "c++",
            "framework=CoreFoundation",
            "framework=CoreGraphics",
            "framework=CoreText",
            "framework=ImageIO",
            "framework=MobileCoreServices",
            "framework=UIKit",
        ];

        if features[feature::METAL] {
            libs.push("framework=Metal");
        }

        let mut libs: Vec<String> = libs.iter().map(|s| s.to_string()).collect();
        libs.extend(apple::clang_runtime_library(
            TvOsPlatform::new(&target).clang_runtime(),
        ));
        libs
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum TvOsPlatform {
    Device,
    Simulator,
}

impl TvOsPlatform {
    fn new(target: &Target) -> Self {
        // `aarch64-apple-tvos-sim` (abi `sim`) and `x86_64-apple-tvos` are simulator targets.
        match target.arch_abi() {
            (_, Some("sim")) | ("x86_64", _) => TvOsPlatform::Simulator,
            _ => TvOsPlatform::Device,
        }
    }

    fn is_simulator(self) -> bool {
        self == TvOsPlatform::Simulator
    }

    fn clang_target(self, target: &Target) -> String {
        let arch = clang::target_arch(&target.architecture);
        if self.is_simulator() {
            format!("{arch}-apple-tvos{MIN_TVOS_VERSION}-simulator")
        } else {
            format!("{arch}-apple-tvos{MIN_TVOS_VERSION}")
        }
    }

    /// The platform name of the clang runtime library, see [`apple::clang_runtime_library`].
    fn clang_runtime(self) -> &'static str {
        if self.is_simulator() {
            "tvossim"
        } else {
            "tvos"
        }
    }

    fn sdk_name(self) -> &'static str {
        if self.is_simulator() {
            "appletvsimulator"
        } else {
            "appletvos"
        }
    }

    /// Resolve the tvOS SDK path by starting `xcrun`.
    fn sdk_path(self) -> PathBuf {
        let sdk_path = Command::new("xcrun")
            .arg("--show-sdk-path")
            .arg("--sdk")
            .arg(self.sdk_name())
            .stderr(Stdio::inherit())
            .output()
            .expect("Failed to invoke xcrun")
            .stdout;

        let string = String::from_utf8(sdk_path).expect("failed to resolve tvOS SDK path");
        PathBuf::from(string.trim())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tvos_target(arch: &str, abi: Option<&str>) -> Target {
        Target {
            architecture: arch.to_string(),
            vendor: "apple".to_string(),
            system: "tvos".to_string(),
            abi: abi.map(str::to_string),
        }
    }

    #[test]
    fn tvos_device_target() {
        let target = tvos_target("aarch64", None);
        let platform = TvOsPlatform::new(&target);
        assert!(!platform.is_simulator());
        assert_eq!(platform.clang_target(&target), "arm64-apple-tvos14.0");
        assert_eq!(platform.clang_runtime(), "tvos");
        assert_eq!(platform.sdk_name(), "appletvos");
    }

    #[test]
    fn tvos_arm64_simulator_target() {
        let target = tvos_target("aarch64", Some("sim"));
        let platform = TvOsPlatform::new(&target);
        assert!(platform.is_simulator());
        assert_eq!(
            platform.clang_target(&target),
            "arm64-apple-tvos14.0-simulator"
        );
        assert_eq!(platform.clang_runtime(), "tvossim");
        assert_eq!(platform.sdk_name(), "appletvsimulator");
    }

    #[test]
    fn tvos_x86_64_simulator_target() {
        let target = tvos_target("x86_64", None);
        let platform = TvOsPlatform::new(&target);
        assert!(platform.is_simulator());
        assert_eq!(
            platform.clang_target(&target),
            "x86_64-apple-tvos14.0-simulator"
        );
        assert_eq!(platform.clang_runtime(), "tvossim");
        assert_eq!(platform.sdk_name(), "appletvsimulator");
    }
}
