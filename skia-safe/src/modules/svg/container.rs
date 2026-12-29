use std::fmt;
use std::marker::PhantomData;
use std::mem::ManuallyDrop;
use std::ops::Deref;

use super::{DebugAttributes, Node, TypedNode, node_subtype};
use crate::prelude::*;
use skia_bindings as sb;

pub type Container = RCHandle<sb::SkSVGContainer>;

node_subtype!(sb::SkSVGContainer => sb::SkSVGTransformableNode);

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
    ///
    /// To loop over the children, [`Self::children_iter()`] is faster.
    pub fn children(&self) -> Vec<Node> {
        unsafe {
            let sp_slice = safer::from_raw_parts(
                sb::C_SkSVGContainer_children(self.native()),
                self.children_count(),
            );

            RCHandle::from_non_null_sp_slice(sp_slice).to_vec()
        }
    }

    /// Returns an iterator that lends out the current children.
    ///
    /// It is faster than [`Self::children()`], because it allocates no list and creates no handles. A
    /// child that is appended during the iteration is not visited.
    pub fn children_iter(&self) -> impl ExactSizeIterator<Item = ChildRef<'_>> {
        (0..self.children_count()).map(|index| {
            // Appending a child can move the list, so its address is valid for this one read only.
            let child = unsafe { (*sb::C_SkSVGContainer_children(self.native()).add(index)).fPtr };
            ChildRef {
                // A container never removes a child, so the child lives as long as the container. A
                // function that removes or replaces children would make this unsound.
                node: ManuallyDrop::new(Node::from_ptr(child).unwrap()),
                pd: PhantomData,
            }
        })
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

/// A child of a [`Container`], borrowed from it.
///
/// It can be used like a `&Node`. To keep a child for longer than the borrow of the container, call
/// `clone()`, which returns a [`Node`].
pub struct ChildRef<'a> {
    // Never dropped, because the container owns the reference to the child.
    node: ManuallyDrop<Node>,
    pd: PhantomData<&'a Container>,
}

impl fmt::Debug for ChildRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}

impl Deref for ChildRef<'_> {
    type Target = Node;

    fn deref(&self) -> &Self::Target {
        &self.node
    }
}
