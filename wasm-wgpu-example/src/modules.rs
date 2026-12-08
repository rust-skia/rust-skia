//! The tiles for Skia's modules, which the example draws only with its feature `full`: text
//! layout, SVG, and Skottie. Each module parses its input once, when the gallery loads.

use skia_safe::skottie::Animation;
use skia_safe::textlayout::{
    Decoration, FontCollection, ParagraphBuilder, ParagraphStyle, TextAlign, TextDecoration,
    TextDecorationStyle, TextDirection, TextStyle, TypefaceFontProvider,
};
use skia_safe::{Canvas, Color, FontMgr, Paint, Point, Rect, Typeface, svg};

use crate::gallery::AREA;

/// The family name under which the gallery's typeface is registered for text layout and SVG.
const FAMILY: &str = "Roboto";

/// What the module tiles draw: parsed once, because parsing is what the modules do on the CPU.
pub struct Resources {
    /// `None` when the gallery's typeface did not load.
    fonts: Option<FontCollection>,
    /// `None` when the SVG did not parse.
    svg: Option<svg::Dom>,
    /// `None` when the Lottie animation did not parse.
    animation: Option<Animation>,
}

impl Resources {
    pub fn load(typeface: Option<&Typeface>) -> Self {
        let provider = typeface.map(|typeface| {
            let mut provider = TypefaceFontProvider::new();
            provider.register_typeface(typeface.clone(), Some(FAMILY));
            FontMgr::from(provider)
        });
        let fonts = provider.clone().map(|font_mgr| {
            let mut fonts = FontCollection::new();
            fonts.set_default_font_manager(Some(font_mgr), None);
            fonts
        });
        let svg = svg::Dom::from_str(SVG, provider.unwrap_or_else(FontMgr::new))
            .inspect_err(|_| web_sys::console::error_1(&"gallery: the SVG did not parse".into()))
            .ok();
        let animation = Animation::from_str(include_str!(
            "../../skia-bindings/skia/resources/skottie/skottie-repeater.json"
        ));
        if animation.is_none() {
            web_sys::console::error_1(&"gallery: the Lottie animation did not parse".into());
        }
        Self {
            fonts,
            svg,
            animation,
        }
    }
}

/// The SVG tile's document: a gradient, a dashed stroke, a group with a transform and opacity, and
/// text in the gallery's typeface.
const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="220" height="140">
  <defs>
    <linearGradient id="sky" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#3366cc"/>
      <stop offset="1" stop-color="#ee9922"/>
    </linearGradient>
  </defs>
  <rect x="4" y="4" width="100" height="70" rx="12" fill="url(#sky)"/>
  <circle cx="160" cy="40" r="30" fill="none" stroke="#dd3333" stroke-width="6"
          stroke-dasharray="12 6"/>
  <g transform="translate(55 105) rotate(20)" opacity="0.6">
    <path d="M0,-30 L9,-9 L30,-9 L13,5 L20,28 L0,14 L-20,28 L-13,5 L-30,-9 L-9,-9 Z"
          fill="#33aa55" stroke="#000" stroke-width="2"/>
  </g>
  <text x="120" y="125" font-family="Roboto" font-size="28" fill="#000">SVG</text>
</svg>"##;

pub fn paragraph(canvas: &Canvas, resources: &crate::gallery::Resources, _: f32) {
    let Some(fonts) = &resources.modules.fonts else {
        return;
    };
    let style = |size: f32, color: Color| {
        let mut style = TextStyle::new();
        style
            .set_font_families(&[FAMILY])
            .set_font_size(size)
            .set_foreground_paint(&Paint::default().set_color(color).clone());
        style
    };
    let base = style(14.0, Color::BLACK);

    // Wrapped text with styled runs, cut off after three lines with an ellipsis.
    let mut paragraph_style = ParagraphStyle::new();
    paragraph_style
        .set_text_style(&base)
        .set_max_lines(3)
        .set_ellipsis("…")
        .set_text_align(TextAlign::Justify);
    let mut builder = ParagraphBuilder::new(&paragraph_style, fonts.clone());
    builder.push_style(&base);
    builder.add_text("Text layout wraps and justifies ");
    builder.push_style(&style(14.0, Color::new(0xff_dd_33_33)));
    builder.add_text("colored, ");
    builder.pop();
    let mut underlined = base.clone();
    underlined.set_decoration(&Decoration {
        ty: TextDecoration::UNDERLINE,
        style: TextDecorationStyle::Wavy,
        color: Color::new(0xff_33_66_cc),
        ..Default::default()
    });
    builder.push_style(&underlined);
    builder.add_text("underlined,");
    builder.pop();
    builder.add_text(" ");
    let mut highlighted = base.clone();
    highlighted.set_background_paint(&Paint::default().set_color(Color::YELLOW).clone());
    builder.push_style(&highlighted);
    builder.add_text("highlighted");
    builder.pop();
    builder.add_text(" and ");
    let mut spaced = base.clone();
    spaced.set_letter_spacing(3.0);
    builder.push_style(&spaced);
    builder.add_text("spaced");
    builder.pop();
    builder.add_text(" runs, and cuts the paragraph off after three lines of text.");
    let mut wrapped = builder.build();
    wrapped.layout(AREA.0);
    wrapped.paint(canvas, Point::new(0.0, 0.0));

    // A right-to-left paragraph whose middle run is reversed by a bidi override, which ICU's bidi
    // algorithm resolves.
    let mut rtl_style = ParagraphStyle::new();
    rtl_style
        .set_text_style(&base)
        .set_text_direction(TextDirection::RTL);
    let mut builder = ParagraphBuilder::new(&rtl_style, fonts.clone());
    builder.push_style(&style(16.0, Color::new(0xff_33_aa_55)));
    builder.add_text("1. \u{202E}reversed\u{202C} 2.");
    let mut rtl = builder.build();
    rtl.layout(AREA.0);
    rtl.paint(canvas, Point::new(0.0, 80.0));
}

pub fn svg(canvas: &Canvas, resources: &crate::gallery::Resources, _: f32) {
    if let Some(dom) = &resources.modules.svg {
        dom.render(canvas);
    }
}

pub fn skottie(canvas: &Canvas, resources: &crate::gallery::Resources, seconds: f32) {
    let Some(animation) = &resources.modules.animation else {
        return;
    };
    animation.seek_frame_time(f64::from(seconds % animation.duration()));
    let side = AREA.1;
    let bounds = Rect::from_xywh((AREA.0 - side) / 2.0, 0.0, side, side);
    animation.render(canvas, bounds);
}
