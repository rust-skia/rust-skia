use super::{DebugAttributes, node_subtype};
use crate::{impl_default_make, prelude::*};
use skia_bindings as sb;

pub type Flood = RCHandle<sb::SkSVGFeFlood>;

node_subtype!(sb::SkSVGFeFlood => sb::SkSVGFe);

impl_default_make!(Flood, sb::C_SkSVGFeFlood_Make);

impl DebugAttributes for Flood {
    const NAME: &'static str = "FeFlood";

    fn _dbg(&self, builder: &mut std::fmt::DebugStruct) {
        self.as_base()._dbg(builder);
    }
}
