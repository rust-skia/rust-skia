//! Safe code must not reach memory that it does not own. Each test here is a call that once read
//! or wrote uninitialized, freed, or foreign memory.
//!
//! `just test-valgrind` runs them, too, and finds invalid reads that do not change a result.

use std::hint;

#[cfg(any(feature = "pdf", feature = "textlayout"))]
use skia_safe::FontMgr;
use skia_safe::yuva_info::{PlaneConfig, Subsampling};
use skia_safe::yuva_pixmap_info::DataType;
use skia_safe::{
    Color, Path, Rect, Surface, YUVAInfo, YUVAPixmapInfo, YUVAPixmaps, YUVColorSpace, surfaces,
};

#[test]
fn allocated_yuva_pixmaps_are_zeroed() {
    let info = YUVAInfo::new(
        (64, 64),
        PlaneConfig::Y_U_V,
        Subsampling::S444,
        YUVColorSpace::JPEG,
        None,
        None,
    )
    .unwrap();
    let info = YUVAPixmapInfo::from_data_type(&info, DataType::Unorm8, None).unwrap();

    let pixmaps = YUVAPixmaps::allocate(&info).unwrap();
    for plane in pixmaps.planes() {
        assert!(plane.bytes().unwrap().iter().all(|byte| *byte == 0));
    }
}

/// The rows are longer than the planes are wide, and Skia copies only the pixels.
#[test]
fn copied_yuva_pixmaps_are_zeroed_between_the_rows() {
    let info = YUVAInfo::new(
        (8, 64),
        PlaneConfig::Y_U_V,
        Subsampling::S444,
        YUVColorSpace::JPEG,
        None,
        None,
    )
    .unwrap();
    let info = YUVAPixmapInfo::from_data_type(&info, DataType::Unorm8, Some(&[256; 3])).unwrap();
    let pixmaps = YUVAPixmaps::allocate(&info).unwrap();
    // The copy probably gets this memory.
    drop(hint::black_box(vec![7u8; 3 * 256 * 64]));

    let copy = pixmaps.clone();
    for plane in copy.planes() {
        assert!(plane.bytes().unwrap().iter().all(|byte| *byte == 0));
    }
}

/// These types are not trivial in C++, so passing them by value from Rust breaks the ABI.
#[cfg(feature = "svg")]
#[test]
fn svg_attributes_with_strings_and_paths_can_be_set() {
    use skia_safe::svg::{self, FontFamily, Iri, IriKind, fe};

    let text = svg::TextLiteral::default();
    text.set_text("hello");
    assert_eq!(text.text(), "hello");

    let image = svg::Image::default();
    image.set_href(Iri::new("hello", IriKind::Local));
    assert_eq!(image.href().data(), "hello");

    let group = svg::G::default();
    group.set_font_family(FontFamily::new("hello"));
    assert_eq!(group.font_family().unwrap().family(), Some("hello"));

    let path = svg::Path::default();
    path.set_path(Path::rect(Rect::from_wh(3.0, 4.0), None));
    assert_eq!(*path.path().bounds(), Rect::from_wh(3.0, 4.0));

    let blend = fe::Blend::default();
    blend.set_input(fe::Input::new("hello"));
    assert_eq!(blend.input().id(), Some("hello"));
}

/// Several handles can refer to one SVG node, so what a getter returned must not depend on the node.
#[cfg(feature = "svg")]
#[test]
fn values_read_from_an_svg_node_survive_a_change_through_another_handle() {
    use skia_safe::svg::{self, Iri, IriKind};

    let text = svg::TextLiteral::default();
    text.set_text("the first text");
    let read_text = text.text();
    text.clone().set_text(&"x".repeat(1000));
    assert_eq!(read_text, "the first text");

    let image = svg::Image::default();
    image.set_href(Iri::new("the first image", IriKind::Nonlocal));
    let read_href = image.href();
    image
        .clone()
        .set_href(Iri::new("x".repeat(1000), IriKind::Nonlocal));
    assert_eq!(read_href.data(), "the first image");

    let group = svg::G::default();
    let first_child = svg::Circle::default();
    first_child.set_opacity(0.5);
    group.append_child(first_child.into_node());
    let read_children = group.children();
    let other_group = group.clone();
    for _ in 0..100 {
        other_group.append_child(svg::Circle::default().into_node());
    }
    assert_eq!(read_children.len(), 1);
    assert_eq!(read_children[0].opacity(), Some(0.5));
    assert_eq!(group.children().len(), 101);
}

/// In Skia, a text is not a container, so it must not be used as one.
#[cfg(feature = "svg")]
#[test]
fn an_svg_text_is_no_container() {
    use skia_safe::svg::{Dom, Text, TextLiteral, TypedNode};

    let dom = Dom::from_str(
        r#"<svg xmlns="http://www.w3.org/2000/svg"><text x="50" y="60">hi</text></svg>"#,
        FontMgr::empty(),
    )
    .unwrap();
    assert!(format!("{:?}", dom.root()).contains("50"));

    let Some(TypedNode::Text(text)) = dom.root().children_typed().pop() else {
        panic!("no text");
    };
    text.append_child(TextLiteral::default().into_node());
    text.append_child(Text::default().into_node());
    assert_eq!(text.x()[0].value, 50.0);
    dom.render(surface(Color::WHITE).canvas());
}

#[cfg(feature = "svg")]
#[test]
fn copied_svg_paints_and_references_draw_like_the_original() {
    use skia_safe::svg::{Dom, TypedNode};

    let dom = Dom::from_str(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4">
            <defs>
                <linearGradient id="g"><stop stop-color="#00f"/></linearGradient>
                <clipPath id="c"><rect width="2" height="4"/></clipPath>
            </defs>
            <rect width="4" height="4" fill="url(#g) red" clip-path="url(#c)"/>
            <rect width="1" height="4" fill="var(--unknown, #0f0)"/>
        </svg>"##,
        FontMgr::empty(),
    )
    .unwrap();

    let draw = || {
        let mut surface = surfaces::raster_n32_premul((4, 4)).unwrap();
        surface.canvas().clear(Color::WHITE);
        dom.render(surface.canvas());
        let pixmap = surface.peek_pixels().unwrap();
        [0, 1, 3].map(|x| pixmap.get_color((x, 1)))
    };
    let original = draw();
    assert_eq!(original, [Color::GREEN, Color::BLUE, Color::WHITE]);

    for child in dom.root().children_typed() {
        let TypedNode::Rect(rect) = child else {
            continue;
        };
        rect.set_fill(rect.fill().unwrap());
        if let Some(clip_path) = rect.clip_path() {
            rect.set_clip_path(clip_path);
        }
    }
    assert_eq!(draw(), original);
}

fn surface(color: Color) -> Surface {
    let mut surface = surfaces::raster_n32_premul((1, 1)).unwrap();
    surface.canvas().clear(color);
    surface
}
