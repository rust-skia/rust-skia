use std::fmt;

use super::Iri;
use crate::{Color as SkColor, prelude::*};
use skia_bindings as sb;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum ColorKind {
    CurrentColor,
    Color,
}

pub type Fill = Handle<sb::SkSVGColor>;

impl NativeDrop for sb::SkSVGColor {
    fn drop(&mut self) {
        unsafe { sb::C_SkSVGColor_destruct(self) }
    }
}

impl NativeClone for sb::SkSVGColor {
    fn clone(&self) -> Self {
        // Only C++ can copy a color, because it counts the references to its variables. The
        // constructor of a paint does that.
        let paint =
            construct(|uninitialized| unsafe { sb::C_SkSVGPaint_Construct1(uninitialized, self) });
        drop(Iri::from_native_c(paint.fIRI));
        paint.fColor
    }
}

impl fmt::Debug for Fill {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SvgColor")
            .field("kind", &self.kind())
            .field("color", &self.color())
            .finish()
    }
}

impl Fill {
    pub fn color(&self) -> Option<SkColor> {
        let color = self.native();

        if matches!(color.fType, sb::SkSVGColor_Type::Color) {
            Some(SkColor::new(color.fColor))
        } else {
            None
        }
    }

    pub fn kind(&self) -> ColorKind {
        match self.native().fType {
            sb::SkSVGColor_Type::Color => ColorKind::Color,
            sb::SkSVGColor_Type::CurrentColor | sb::SkSVGColor_Type::ICCColor => {
                ColorKind::CurrentColor
            }
        }
    }

    pub fn current_color() -> Self {
        Self::construct(|uninitialized| unsafe { sb::C_SkSVGColor_Construct(uninitialized) })
    }

    pub fn from_color(color: SkColor) -> Self {
        Self::construct(|uninitialized| unsafe {
            sb::C_SkSVGColor_Construct1(uninitialized, color.into_native())
        })
    }
}
