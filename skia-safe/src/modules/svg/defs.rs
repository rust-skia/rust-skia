use super::{DebugAttributes, node_subtype};
use crate::{impl_default_make, prelude::*};
use skia_bindings as sb;

pub type Defs = RCHandle<sb::SkSVGDefs>;

node_subtype!(sb::SkSVGDefs => sb::SkSVGContainer, _base._base);

impl_default_make!(Defs, sb::C_SkSVGDefs_Make);

impl DebugAttributes for Defs {
    const NAME: &'static str = "Defs";

    fn _dbg(&self, builder: &mut std::fmt::DebugStruct) {
        self.as_base()._dbg(builder);
    }
}
