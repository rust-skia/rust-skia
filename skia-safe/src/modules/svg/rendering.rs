//! Tells whether Skia is rendering an SVG.
//!
//! Rendering calls the resource provider, and Rust code there can hold handles to the nodes. A
//! change through such a handle would free memory that Skia is reading.

use std::cell::Cell;

thread_local! {
    /// The number of SVGs that this thread is rendering. There are several if a resource provider
    /// renders one itself.
    ///
    /// Nodes never leave their thread, so another thread can't change one of them.
    static RENDERINGS: Cell<usize> = const { Cell::new(0) };
}

/// Marks this thread as rendering an SVG until it is dropped.
#[must_use]
pub struct RenderingScope(());

impl RenderingScope {
    pub fn enter() -> Self {
        RENDERINGS.set(RENDERINGS.get() + 1);
        Self(())
    }
}

impl Drop for RenderingScope {
    fn drop(&mut self) {
        RENDERINGS.set(RENDERINGS.get() - 1);
    }
}

pub fn is_rendering() -> bool {
    RENDERINGS.get() > 0
}
