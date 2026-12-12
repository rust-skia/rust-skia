#![allow(dead_code)]
#[path = "../build_support"]
mod build_support {

    pub mod binaries_config;
    #[cfg(feature = "binary-cache")]
    pub mod binary_cache;
    pub mod bundled_symbols;
    pub mod cargo;
    pub mod clang;
    #[cfg(feature = "wgpu")]
    pub mod dawn;
    pub mod features;
    pub mod platform;
    pub mod skia;
    pub mod skia_bindgen;
}
