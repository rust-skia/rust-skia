//! The page's query string, parsed into what it selects. The crate documentation lists the
//! parameters.

use crate::{Backend, Scene};

/// What the query string selects.
pub struct Query {
    /// The backend of the visible view at the start, the first available one if `None`.
    pub backend: Option<Backend>,
    pub scene: Scene,
    /// How many frames to draw, all if `None`.
    pub frames: Option<u32>,
}

/// What the query string `search`, such as `?backend=webgl`, selects.
pub fn parse(search: &str) -> Query {
    let mut backend = None;
    let mut scene = Scene::Gallery;
    let mut frames = None;
    for pair in search.trim_start_matches('?').split('&') {
        match pair {
            "backend=webgpu" => backend = Some(Backend::WebGpu),
            "backend=webgl" => backend = Some(Backend::WebGl),
            "backend=cpu" => backend = Some(Backend::Cpu),
            "backend=auto" => backend = None,
            "scene=gallery" => scene = Scene::Gallery,
            "scene=icon" => scene = Scene::Icon,
            "" => {}
            other if other.starts_with("frames=") => frames = other[7..].parse().ok(),
            // `index.html` handles `without=`, which hides backends from the module.
            other if other.starts_with("without=") => {}
            other => web_sys::console::warn_1(&format!("unknown query parameter {other:?}").into()),
        }
    }
    Query {
        backend,
        scene,
        frames,
    }
}
