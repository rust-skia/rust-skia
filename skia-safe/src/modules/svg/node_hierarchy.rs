use crate::prelude::*;
use std::fmt::{Debug, DebugStruct, Formatter, Result};
use std::ops::Deref;

use super::{Node, TypedNode};

pub trait NodeSubtype {
    type Base: NativeRefCounted;
}

/// Declares the C++ base class of a node class.
///
/// The compiler checks the declaration, because the fields of a base class are the field `_base` of
/// the class in Rust. A class with other classes in between adds a `_base` for each, such as
/// `_base._base`.
macro_rules! node_subtype {
    ($node:ty => $base:ty) => {
        node_subtype!($node => $base, _base);
    };
    ($node:ty => $base:ty, $($path:ident).+) => {
        impl $crate::svg::NodeSubtype for $node {
            type Base = $base;
        }
        const _: fn(&$node) -> &$base = |node| &node.$($path).+;
    };
}
pub(crate) use node_subtype;

/// All [`NodeSubType`] are defined to be a [`RcHandle<N>`] with `N` deriving from
/// [`sb::SkRefCntBase`]
impl<T: NodeSubtype> NativeRefCountedBase for T {
    type Base = skia_bindings::SkRefCntBase;
}

impl<T: NativeRefCounted + NodeSubtype> RCHandle<T> {
    /// Returns this handle as one of its supertype.
    ///
    /// There is no mutable variant, because it would allow to replace the handle with one of a node
    /// that has the supertype but not the type `T`.
    pub fn as_base(&self) -> &RCHandle<T::Base> {
        // `node_subtype!` checks that the C++ class begins with its base class.
        unsafe { transmute_ref(self) }
    }

    /// All concrete node types can be converted to the supertype [`Node`].
    pub fn into_node(self) -> Node {
        unsafe { std::mem::transmute(self) }
    }

    /// All concrete node types can be converted to a [`TypedNode`]
    pub fn typed(self) -> TypedNode {
        self.into_node().typed()
    }
}

impl<T: NativeRefCounted + NodeSubtype> From<RCHandle<T>> for Node {
    fn from(node: RCHandle<T>) -> Self {
        node.into_node()
    }
}

impl<T: NativeRefCounted + NodeSubtype> Deref for RCHandle<T> {
    type Target = RCHandle<T::Base>;

    fn deref(&self) -> &Self::Target {
        self.as_base()
    }
}

impl<N: NativeRefCounted> Debug for RCHandle<N>
where
    Self: DebugAttributes,
{
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        let mut builder = f.debug_struct(Self::NAME);

        self._dbg(&mut builder);

        builder.finish()
    }
}

pub trait DebugAttributes {
    const NAME: &'static str;

    fn _dbg(&self, builder: &mut DebugStruct);
}

#[cfg(test)]
mod tests {
    use crate::svg::{Circle, Shape, TypedNode};

    #[test]
    fn subtype_can_access_supertype_attributes() {
        let circle = Circle::default();
        _ = circle.opacity();
    }

    #[test]
    fn subtype_can_set_supertype_attributes() {
        let circle = Circle::default();
        circle.set_opacity(0.1);
    }

    #[test]
    fn supertype_can_be_retrieved_and_contains_the_same_attributes() {
        let circle = Circle::default();
        circle.set_opacity(0.1);
        let base: &Shape = circle.as_base();
        assert_eq!(base.opacity(), Some(0.1));
    }

    #[test]
    fn supertype_can_be_modified_and_affects_subtype() {
        let circle = Circle::default();
        let base: &Shape = circle.as_base();
        base.set_opacity(0.1);
        assert_eq!(circle.opacity(), Some(0.1));
    }

    #[test]
    fn concrete_node_can_be_converted_to_a_node() {
        Circle::default().into_node();
    }

    #[test]
    fn concrete_node_can_be_typed() {
        let circle = Circle::default().typed();
        assert!(matches!(circle, TypedNode::Circle(_)));
    }
}
