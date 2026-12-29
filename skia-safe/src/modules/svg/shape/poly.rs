use crate::{
    Point,
    prelude::*,
    svg::{DebugAttributes, node_subtype},
};
use skia_bindings as sb;

pub type Poly = RCHandle<sb::SkSVGPoly>;

node_subtype!(sb::SkSVGPoly => sb::SkSVGShape);

impl DebugAttributes for Poly {
    const NAME: &'static str = "Poly";

    fn _dbg(&self, builder: &mut std::fmt::DebugStruct) {
        self.as_base()._dbg(builder.field("points", &self.points()));
    }
}

impl Poly {
    pub fn polygon() -> Self {
        Self::from_ptr(unsafe { sb::C_SkSVGPoly_MakePolygon() }).unwrap()
    }

    pub fn polyline() -> Self {
        Self::from_ptr(unsafe { sb::C_SkSVGPoly_MakePolyline() }).unwrap()
    }

    /// Returns a copy of the vertices.
    pub fn points(&self) -> Vec<Point> {
        unsafe {
            safer::from_raw_parts(
                Point::from_native_ptr(sb::C_SkSVGPoly_getPoints(self.native())),
                sb::C_SkSVGPoly_getPointsCount(self.native()),
            )
            .to_vec()
        }
    }
}
