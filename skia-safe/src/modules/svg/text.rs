use super::{DebugAttributes, Iri, Length, Node, NodeSubtype, XmlSpace};
use crate::{impl_default_make, interop, prelude::*, scalar};
use skia_bindings as sb;

type TextContainer = RCHandle<sb::SkSVGTextContainer>;

impl NodeSubtype for sb::SkSVGTextContainer {
    type Base = sb::SkSVGTransformableNode;
}

impl DebugAttributes for TextContainer {
    const NAME: &'static str = "TextContainer";

    fn _dbg(&self, builder: &mut std::fmt::DebugStruct) {
        self.as_base()._dbg(
            builder
                .field("x", &self.x())
                .field("y", &self.y())
                .field("dx", &self.dx())
                .field("dy", &self.dy())
                .field("rotate", &self.rotate())
                .field("xml_space", &self.xml_space()),
        );
    }
}

impl TextContainer {
    /// Adds `node` behind the last child. Does nothing if `node` is neither a [`TextLiteral`], a
    /// [`TSpan`], nor a [`TextPath`].
    ///
    /// The change is visible through all handles to this container. Skia gives no access to the
    /// children of a text.
    ///
    /// Don't add a node to itself or to one of its descendants, because rendering them would never
    /// end.
    ///
    /// Must not be called by a resource provider while this container is rendered. The process aborts if
    /// it is.
    pub fn append_child(&self, node: impl Into<Node>) {
        let node = node.into();
        self.assert_not_being_rendered();
        unsafe { sb::C_SkSVGTextContainer_appendChild(self.native_mut_force(), node.into_ptr()) }
    }

    /// Returns a copy of the `x` attribute.
    pub fn x(&self) -> Vec<Length> {
        unsafe {
            safer::from_raw_parts(
                Length::from_native_ptr(sb::C_SkSVGTextContainer_getX(self.native())),
                sb::C_SkSVGTextContainer_getXCount(self.native()),
            )
            .to_vec()
        }
    }

    /// Returns a copy of the `y` attribute.
    pub fn y(&self) -> Vec<Length> {
        unsafe {
            safer::from_raw_parts(
                Length::from_native_ptr(sb::C_SkSVGTextContainer_getY(self.native())),
                sb::C_SkSVGTextContainer_getYCount(self.native()),
            )
            .to_vec()
        }
    }

    /// Returns a copy of the `dx` attribute.
    pub fn dx(&self) -> Vec<Length> {
        unsafe {
            safer::from_raw_parts(
                Length::from_native_ptr(sb::C_SkSVGTextContainer_getDx(self.native())),
                sb::C_SkSVGTextContainer_getDxCount(self.native()),
            )
            .to_vec()
        }
    }

    /// Returns a copy of the `dy` attribute.
    pub fn dy(&self) -> Vec<Length> {
        unsafe {
            safer::from_raw_parts(
                Length::from_native_ptr(sb::C_SkSVGTextContainer_getDy(self.native())),
                sb::C_SkSVGTextContainer_getDyCount(self.native()),
            )
            .to_vec()
        }
    }

    /// Returns a copy of the `rotate` attribute.
    pub fn rotate(&self) -> Vec<scalar> {
        unsafe {
            safer::from_raw_parts(
                sb::C_SkSVGTextContainer_getRotate(self.native()),
                sb::C_SkSVGTextContainer_getRotateCount(self.native()),
            )
            .to_vec()
        }
    }

    skia_svg_macros::attrs! {
        SkSVGTextContainer => {
            xml_space: XmlSpace [get(value) => value, set(value) => &value]
        }
    }
}

pub type Text = RCHandle<sb::SkSVGText>;

impl NodeSubtype for sb::SkSVGText {
    type Base = sb::SkSVGTextContainer;
}

impl_default_make!(Text, sb::C_SkSVGText_Make);

impl DebugAttributes for Text {
    const NAME: &'static str = "Text";

    fn _dbg(&self, builder: &mut std::fmt::DebugStruct) {
        self.as_base()._dbg(builder);
    }
}

pub type TSpan = RCHandle<sb::SkSVGTSpan>;

impl NodeSubtype for sb::SkSVGTSpan {
    type Base = sb::SkSVGTextContainer;
}

impl_default_make!(TSpan, sb::C_SkSVGTSpan_Make);

impl DebugAttributes for TSpan {
    const NAME: &'static str = "TSpan";

    fn _dbg(&self, builder: &mut std::fmt::DebugStruct) {
        self.as_base()._dbg(builder);
    }
}

pub type TextLiteral = RCHandle<sb::SkSVGTextLiteral>;

impl NodeSubtype for sb::SkSVGTextLiteral {
    type Base = sb::SkSVGTransformableNode;
}

impl_default_make!(TextLiteral, sb::C_SkSVGTextLiteral_Make);

impl DebugAttributes for TextLiteral {
    const NAME: &'static str = "TextLiteral";

    fn _dbg(&self, builder: &mut std::fmt::DebugStruct) {
        self.as_base()._dbg(builder.field("text", &self.text()));
    }
}

impl TextLiteral {
    skia_svg_macros::attrs! {
        SkSVGTextLiteral => {
            text: String [
                get(value) => interop::String::from_native_ref(value).as_str(),
                set(value: &str) => interop::String::from_str(value).native()
            ]
        }
    }
}

pub type TextPath = RCHandle<sb::SkSVGTextPath>;

impl NodeSubtype for sb::SkSVGTextPath {
    type Base = sb::SkSVGTextContainer;
}

impl_default_make!(TextPath, sb::C_SkSVGTextPath_Make);

impl DebugAttributes for TextPath {
    const NAME: &'static str = "TextPath";

    fn _dbg(&self, builder: &mut std::fmt::DebugStruct) {
        self.as_base()._dbg(
            builder
                .field("href", &self.href())
                .field("start_offset", &self.start_offset()),
        );
    }
}

impl TextPath {
    skia_svg_macros::attrs! {
        SkSVGTextPath => {
            href: Iri [get(value) => Iri::from_native_ref(value), set(value) => value.native()],
            start_offset: Length [get(value) => Length::from_native_ref(value), set(value) => value.native()]
        }
    }
}
