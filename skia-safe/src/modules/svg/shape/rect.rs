use crate::{
    impl_default_make,
    prelude::*,
    svg::{DebugAttributes, Length, node_subtype},
};
use skia_bindings as sb;

pub type Rect = RCHandle<sb::SkSVGRect>;

node_subtype!(sb::SkSVGRect => sb::SkSVGShape);

impl_default_make!(Rect, sb::C_SkSVGRect_Make);

impl DebugAttributes for Rect {
    const NAME: &'static str = "Rect";

    fn _dbg(&self, builder: &mut std::fmt::DebugStruct) {
        self.as_base()._dbg(
            builder
                .field("x", &self.x())
                .field("y", &self.y())
                .field("width", &self.width())
                .field("height", &self.height())
                .field("rx", &self.rx())
                .field("ry", &self.ry()),
        );
    }
}

impl Rect {
    skia_svg_macros::attrs! {
        SkSVGRect => {
            x: Length [get(value) => Length::from_native_ref(value), set(value) => value.native()],
            y: Length [get(value) => Length::from_native_ref(value), set(value) => value.native()],
            width: Length [get(value) => Length::from_native_ref(value), set(value) => value.native()],
            height: Length [get(value) => Length::from_native_ref(value), set(value) => value.native()],
            rx?: Length [get(value) => value.map(Length::from_native_ref), set(value) => value.native()],
            ry?: Length [get(value) => value.map(Length::from_native_ref), set(value) => value.native()]
        }
    }
}
