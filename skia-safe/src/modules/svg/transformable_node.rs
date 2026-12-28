use super::{DebugAttributes, NodeSubtype};
use crate::{Matrix, prelude::*};
use skia_bindings as sb;

pub type TransformableNode = RCHandle<sb::SkSVGTransformableNode>;

impl NodeSubtype for sb::SkSVGTransformableNode {
    type Base = sb::SkSVGNode;
}

impl DebugAttributes for TransformableNode {
    const NAME: &'static str = "TransformableNode";

    fn _dbg(&self, builder: &mut std::fmt::DebugStruct) {
        self.as_base()
            ._dbg(builder.field("transform", &self.transform()));
    }
}

impl TransformableNode {
    /// Sets the `transform` attribute.
    ///
    /// The change is visible through all handles to this node.
    ///
    /// Must not be called by a resource provider while this node is rendered. The process aborts if
    /// it is.
    pub fn set_transform(&self, transform: &Matrix) {
        self.assert_not_being_rendered();
        unsafe {
            sb::C_SkSVGTransformableNode_setTransform(self.native_mut_force(), transform.native())
        }
    }

    /// Returns a copy of the `transform` attribute.
    pub fn transform(&self) -> Matrix {
        *Matrix::from_native_ref(&self.native().fTransform)
    }
}
