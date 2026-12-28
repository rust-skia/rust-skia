//! Tells whether a node belongs to an SVG that Skia is rendering.
//!
//! Rendering calls the resource provider, and Rust code there can hold handles to the nodes. A
//! change through such a handle would free memory that Skia is reading.

use std::cell::RefCell;
use std::collections::HashSet;
use std::ffi;

use skia_bindings::{self as sb, SkSVGNode};

thread_local! {
    /// The SVGs that this thread is rendering. There are several if a resource provider renders one
    /// itself.
    ///
    /// Nodes never leave their thread, so another thread can't change one of them.
    static RENDERINGS: RefCell<Vec<Rendering>> = const { RefCell::new(Vec::new()) };
}

struct Rendering {
    root: *const SkSVGNode,
    /// The root and all its descendants. They are collected when the first node is changed, because
    /// most renderings change none, and an SVG can have many.
    nodes: Option<HashSet<*const SkSVGNode>>,
}

/// Marks an SVG as being rendered until it is dropped.
#[must_use]
pub struct RenderingScope(());

impl RenderingScope {
    /// Marks the SVG with the root node `root`.
    ///
    /// # Safety
    ///
    /// The nodes of the SVG must stay alive and unchanged until the scope is dropped.
    pub unsafe fn enter(root: *const SkSVGNode) -> Self {
        RENDERINGS.with_borrow_mut(|renderings| renderings.push(Rendering { root, nodes: None }));
        Self(())
    }
}

impl Drop for RenderingScope {
    fn drop(&mut self) {
        RENDERINGS.with_borrow_mut(|renderings| renderings.pop());
    }
}

/// Returns whether `node` belongs to an SVG that is being rendered.
pub fn is_rendered(node: *const SkSVGNode) -> bool {
    RENDERINGS.with_borrow_mut(|renderings| {
        renderings.iter_mut().any(|rendering| {
            let root = rendering.root;
            rendering
                .nodes
                .get_or_insert_with(|| unsafe { subtree(root) })
                .contains(&node)
        })
    })
}

/// Returns `root` and all its descendants.
unsafe fn subtree(root: *const SkSVGNode) -> HashSet<*const SkSVGNode> {
    let mut nodes = HashSet::new();
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        // A node can have several parents.
        if nodes.insert(node) {
            unsafe { sb::C_SkSVGNode_visitChildren(node, (&raw mut pending).cast(), Some(push)) };
        }
    }
    return nodes;

    unsafe extern "C" fn push(pending: *mut ffi::c_void, child: *const SkSVGNode) {
        unsafe { &mut *pending.cast::<Vec<*const SkSVGNode>>() }.push(child);
    }
}
