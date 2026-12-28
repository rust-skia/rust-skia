use super::{DebugAttributes, Node, NodeSubtype, TypedNode};
use crate::prelude::*;
use skia_bindings as sb;

pub type Container = RCHandle<sb::SkSVGContainer>;

impl NodeSubtype for sb::SkSVGContainer {
    type Base = sb::SkSVGTransformableNode;
}

impl DebugAttributes for Container {
    const NAME: &'static str = "Container";

    fn _dbg(&self, builder: &mut std::fmt::DebugStruct) {
        self.as_base()
            ._dbg(builder.field("children", &self.children_typed()));
    }
}

impl Container {
    /// Adds `node` behind the last child.
    ///
    /// The change is visible through all handles to this container.
    ///
    /// Don't add a node to itself or to one of its descendants, because rendering them would never
    /// end.
    ///
    /// Must not be called by a resource provider while this container is rendered. The process aborts if
    /// it is.
    pub fn append_child(&self, node: impl Into<Node>) {
        let node = node.into();
        self.assert_not_being_rendered();
        unsafe { sb::C_SkSVGContainer_appendChild(self.native_mut_force(), node.into_ptr()) }
    }

    /// Returns handles to the current children.
    ///
    /// The list is a copy, so a child that is appended later is not in it.
    pub fn children(&self) -> Vec<Node> {
        unsafe {
            let sp_slice = safer::from_raw_parts(
                sb::C_SkSVGContainer_children(self.native()),
                self.children_count(),
            );

            RCHandle::from_non_null_sp_slice(sp_slice).to_vec()
        }
    }

    /// Returns handles to the current children, each as the type of its element.
    ///
    /// The list is a copy, so a child that is appended later is not in it.
    pub fn children_typed(&self) -> Vec<TypedNode> {
        self.children().into_iter().map(Node::typed).collect()
    }

    pub(crate) fn children_count(&self) -> usize {
        unsafe {
            usize::try_from(sb::C_SkSVGContainer_childrenCount(self.native())).unwrap_or_default()
        }
    }
}
