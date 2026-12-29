use super::{DebugAttributes, node_subtype};
use crate::{impl_default_make, prelude::*};
use skia_bindings as sb;

pub type G = RCHandle<sb::SkSVGG>;

node_subtype!(sb::SkSVGG => sb::SkSVGContainer);

impl_default_make!(G, sb::C_SkSVGG_Make);

impl DebugAttributes for G {
    const NAME: &'static str = "G";

    fn _dbg(&self, builder: &mut std::fmt::DebugStruct) {
        self.as_base()._dbg(builder);
    }
}
