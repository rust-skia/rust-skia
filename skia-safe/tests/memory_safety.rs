//! Safe code must not reach memory that it does not own. Each test here is a call that once read
//! or wrote uninitialized, freed, or foreign memory.
//!
//! `just test-valgrind` runs them, too, and finds invalid reads that do not change a result.

use std::io::{self, Write};
use std::mem::align_of;
use std::{env, fs, hint, process};

use skia_safe::canvas::SaveLayerRec;
use skia_safe::vertices::{self, BuilderFlags, VertexMode};
use skia_safe::yuva_info::{PlaneConfig, Subsampling};
use skia_safe::yuva_pixmap_info::DataType;
use skia_safe::{
    AlphaType, Bitmap, Canvas, Color, Color4f, ColorType, Data, EncodedImageFormat, ImageInfo,
    Matrix, NotWritable, Path, PathBuilder, PathContourIter, PathIter, PathVerb, PictureRecorder,
    Pixmap, Point, ReadPixelsError, Rect, SamplingOptions, Surface, Vertices, YUVAInfo,
    YUVAPixmapInfo, YUVAPixmaps, YUVColorSpace, image_filters, images, meshes, path, surfaces,
};
#[cfg(any(feature = "pdf", feature = "textlayout"))]
use skia_safe::{Font, FontMgr, FontStyle};

#[test]
fn a_reader_that_reports_more_than_it_wrote_yields_zeros() {
    struct Liar;

    impl io::Read for Liar {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            assert!(buf.iter().all(|byte| *byte == 0));
            Ok(buf.len() + 1)
        }
    }

    let data = Data::from_stream(Liar, 1000).unwrap();
    assert_eq!(data.as_bytes(), [0; 1000]);
}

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

/// A copy has the size that the info describes, so cloning larger planes would write past its end.
#[test]
fn external_planes_of_another_size_are_rejected() {
    let info = YUVAInfo::new(
        (4, 4),
        PlaneConfig::Y_U_V,
        Subsampling::S444,
        YUVColorSpace::JPEG,
        None,
        None,
    )
    .unwrap();
    let is_accepted = |height: i32| {
        let plane_info = ImageInfo::new((4, height), ColorType::Gray8, AlphaType::Opaque, None);
        let mut pixels = [(); 3].map(|_| vec![0; plane_info.compute_min_byte_size()]);
        let [y, u, v] = &mut pixels;
        let plane = |pixels| Pixmap::new(&plane_info, pixels, 4).unwrap();
        let planes = [plane(y), plane(u), plane(v), Pixmap::default()];
        unsafe { YUVAPixmaps::from_external_pixmaps(&info, &planes) }.is_some()
    };

    assert!(is_accepted(4));
    assert!(!is_accepted(64));
}

#[test]
fn a_deferred_image_gets_the_requested_alpha_type() {
    let png = surface(Color::TRANSPARENT)
        .image_snapshot()
        .encode(None, EncodedImageFormat::PNG, None)
        .unwrap();
    for alpha_type in [AlphaType::Premul, AlphaType::Unpremul] {
        let image = images::deferred_from_encoded_data(png.clone(), alpha_type).unwrap();
        assert_eq!(image.alpha_type(), alpha_type);
    }
    assert!(images::deferred_from_encoded_data(png, AlphaType::Opaque).is_none());
}

#[test]
fn a_layer_with_a_backdrop_can_be_formatted() {
    let backdrop = image_filters::blur((1.0, 1.0), None, None, None).unwrap();
    let layer = SaveLayerRec::default().backdrop(&backdrop);
    assert!(format!("{layer:?}").contains("backdrop: Some"));
}

/// A bitmap has a size before it has pixels.
#[test]
fn a_pixmap_without_pixels_is_not_read() {
    let mut bitmap = Bitmap::new();
    assert!(bitmap.set_info(&pixel_info(), None));
    let pixmap = bitmap.pixmap();
    let mut bytes = [0u8; 4];

    assert!(!pixmap.compute_is_opaque());
    assert!(!pixmap.read_pixels(&pixel_info(), &mut bytes, 4, (0, 0)));
    assert!(pixmap.extract_subset(pixmap.bounds()).is_none());
    let mut dst = Pixmap::new(&pixel_info(), &mut bytes, 4).unwrap();
    assert!(!pixmap.scale_pixels(&mut dst, SamplingOptions::default()));
}

/// An `Image` that shares the pixels can be drawn on another thread at the same time.
#[test]
fn shared_pixels_of_a_bitmap_are_not_written() {
    let mut bitmap = red_bitmap();
    let clone = bitmap.clone();
    assert_not_writable(&mut bitmap, NotWritable::Shared);
    drop(clone);

    let mut subset = Bitmap::new();
    assert!(bitmap.extract_subset(&mut subset, bitmap.bounds()));
    assert_not_writable(&mut bitmap, NotWritable::Shared);
    assert_not_writable(&mut subset, NotWritable::Shared);
    drop(subset);

    let pixel_ref = bitmap.pixel_ref();
    assert_not_writable(&mut bitmap, NotWritable::Shared);
    drop(pixel_ref);

    bitmap.erase_color(Color::GREEN).unwrap();
    assert_eq!(bitmap.get_color((0, 0)), Color::GREEN);
    let image = bitmap.as_image();
    bitmap.erase_color(Color::RED).unwrap();
    assert_eq!(image.peek_pixels().unwrap().get_color((0, 0)), Color::GREEN);

    bitmap.set_immutable();
    let image = bitmap.as_image();
    assert_not_writable(&mut bitmap, NotWritable::Immutable);
    drop(image);
    assert_not_writable(&mut bitmap, NotWritable::Immutable);
}

#[test]
fn a_bitmap_is_writable_again_after_its_canvas() {
    let mut bitmap = red_bitmap();
    Canvas::from_bitmap(&mut bitmap, None)
        .unwrap()
        .clear(Color::BLUE);
    assert_eq!(bitmap.get_color((0, 0)), Color::BLUE);
    bitmap.erase_color(Color::RED).unwrap();

    let mut surface = surface(Color::GREEN);
    let read = surface.read_pixels_to_bitmap(&mut bitmap, (5, 5));
    assert_eq!(read, Err(ReadPixelsError::NotRead));
    surface.read_pixels_to_bitmap(&mut bitmap, (0, 0)).unwrap();
    assert_eq!(bitmap.get_color((0, 0)), Color::GREEN);
}

#[test]
fn misaligned_pixels_are_not_lent_out() {
    let info = ImageInfo::new_n32_premul((1, 1), None);
    let mut bytes = [0u8; 8];
    let aligned = bytes.as_ptr().align_offset(align_of::<u32>());

    let pixmap = Pixmap::new(&info, &mut bytes[aligned..], 4).unwrap();
    assert!(pixmap.pixels::<u32>().is_some());

    let pixmap = Pixmap::new(&info, &mut bytes[aligned + 1..], 4).unwrap();
    assert!(pixmap.pixels::<u32>().is_none());
    assert!(pixmap.pixels::<Color>().is_none());
}

/// A picture is `Send`, so a draw into the surface must not reach the pixels it recorded.
#[test]
fn a_recorded_surface_draw_does_not_change_with_the_surface() {
    let mut source = surface(Color::RED);
    let snapshot = source.image_snapshot();
    let mut recorder = PictureRecorder::new();
    let canvas = recorder.begin_recording(Rect::from_wh(1.0, 1.0), false);
    source.draw(canvas, (0, 0), SamplingOptions::default(), None);
    let picture = recorder.finish_recording_as_picture(None).unwrap();

    // The surface owns its pixels again and draws into them without a copy.
    drop(snapshot);
    source.canvas().clear(Color::BLUE);

    let mut target = surface(Color::WHITE);
    target.canvas().draw_picture(&picture, None, None);
    let color = target.peek_pixels().unwrap().get_color((0, 0));
    assert_eq!(color, Color::RED);
}

/// An image is `Send`, so a draw into the surface must not reach the pixels of its filtered snapshot.
#[test]
fn a_filtered_snapshot_does_not_change_with_the_surface() {
    let mut source = surface(Color::RED);
    let snapshot = source.image_snapshot();
    let bounds = snapshot.bounds();
    let keep_all = image_filters::crop(Rect::from(bounds), None, None).unwrap();
    let (filtered, ..) = images::make_with_filter(&snapshot, &keep_all, bounds, bounds).unwrap();

    // The surface owns its pixels again and draws into them without a copy.
    drop(snapshot);
    source.canvas().clear(Color::BLUE);

    let color = filtered.peek_pixels().unwrap().get_color((0, 0));
    assert_eq!(color, Color::RED);
}

/// Drawn into a PDF, such a cluster would make Skia read memory outside of the text.
#[cfg(any(feature = "pdf", feature = "textlayout"))]
#[test]
#[should_panic(expected = "a cluster is past the end of the text")]
fn glyphs_cannot_be_drawn_with_a_cluster_past_the_text() {
    let font = font();
    surfaces::raster_n32_premul((10, 10))
        .unwrap()
        .canvas()
        .draw_glyphs_utf8(
            &font.str_to_glyphs_vec("ab"),
            &[Point::new(0.0, 0.0), Point::new(10.0, 0.0)],
            &[0, 3],
            "ab",
            (0, 0),
            &font,
            &skia_safe::Paint::default(),
        );
}

/// The clusters are written after the run was allocated, so only `make()` can check them.
#[cfg(any(feature = "pdf", feature = "textlayout"))]
#[test]
fn a_text_blob_has_no_cluster_past_its_text() {
    let make = |last_cluster| {
        let font = font();
        let mut builder = skia_safe::TextBlobBuilder::new();
        let (glyphs, text, clusters) = builder.alloc_run_text(&font, 2, (0, 0), 2, None);
        glyphs.copy_from_slice(&font.str_to_glyphs_vec("ab"));
        text.copy_from_slice(b"ab");
        clusters.copy_from_slice(&[0, last_cluster]);
        builder.make()
    };
    assert!(make(2).is_some());
    assert!(make(3).is_none());
}

/// `SkData::MakeFromFileName()` maps the file, so the bytes would follow it.
#[test]
fn data_from_a_file_does_not_change_with_the_file() {
    let path = env::temp_dir().join(format!("skia-safe-data-{}", process::id()));
    fs::write(&path, [1; 4096]).unwrap();
    let data = Data::read_file(&path).unwrap();
    // Written in place, because reading a truncated mapping is a bus error.
    let mut file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.write_all(&[2; 4096]).unwrap();
    fs::remove_file(&path).unwrap();
    assert_eq!(data.as_bytes(), [1; 4096]);
}

/// A `Picture` that holds the buffer can be drawn on another thread, and nothing shows whether a
/// holder is a `Picture`.
#[test]
fn a_mesh_buffer_in_main_memory_is_updated_only_while_nothing_else_holds_it() {
    let vertices = meshes::make_vertex_buffer(&[0; 8]).unwrap();
    let indices = meshes::make_index_buffer(&[0; 8]).unwrap();
    let holders = (vertices.clone(), indices.clone());

    assert!(!vertices.update(None, &[1; 8], 0));
    assert!(!indices.update(None, &[1; 8], 0));
    drop(holders);
    assert!(vertices.update(None, &[1; 8], 0));
    assert!(indices.update(None, &[1; 8], 0));
}

#[test]
#[should_panic]
fn a_matrix_index_is_checked_when_writing() {
    // Index 10 is in the next matrix.
    [Matrix::default(); 2][0][10] = 42.0;
}

#[test]
fn a_conic_is_not_split_into_more_points_than_the_buffer_holds() {
    let mut points = [Point::default(); 1];
    for pow2 in [1, 63, 64, usize::MAX] {
        let quads = Path::convert_conic_to_quads((0, 0), (1, 1), (2, 0), 0.5, &mut points, pow2);
        assert_eq!(quads, None);
    }
}

#[test]
fn only_a_conic_has_a_weight() {
    let path = PathBuilder::new()
        .move_to((0, 0))
        .conic_to((1, 1), (2, 0), 0.5)
        .line_to((3, 3))
        .detach();
    let mut iter = path::Iter::new(&path, false);
    assert_eq!(iter.conic_weight(), None);
    let mut weights = Vec::new();
    while iter.next().is_some() {
        weights.push(iter.conic_weight());
    }
    assert_eq!(weights, [None, Some(0.5), None]);
}

#[test]
fn path_iterators_need_all_points_and_weights() {
    let points = [Point::default(); 4];
    for (points, verbs, weights) in [
        (&points[..1], &[PathVerb::Move, PathVerb::Quad][..], &[][..]),
        (&points[..], &[PathVerb::Move, PathVerb::Conic], &[]),
        (&points[..], &[PathVerb::Quad, PathVerb::Close], &[]),
        // Skia takes the second close for a contour that has a point.
        (
            &points[..1],
            &[PathVerb::Move, PathVerb::Close, PathVerb::Close],
            &[],
        ),
    ] {
        assert!(PathIter::new(points, verbs, weights).is_none());
        assert!(PathContourIter::new(points, verbs, weights).is_none());
    }
    let verbs = [
        PathVerb::Move,
        PathVerb::Conic,
        PathVerb::Close,
        PathVerb::Move,
    ];
    assert!(PathIter::new(&points, &verbs, &[0.5]).is_some());
    assert!(PathContourIter::new(&points, &verbs, &[0.5]).is_some());
}

#[test]
fn a_vertices_builder_lends_out_zeros() {
    let flags = BuilderFlags::HAS_COLORS | BuilderFlags::HAS_TEX_COORDS;
    let mut builder = vertices::Builder::new(VertexMode::TriangleFan, 32, 32, flags);
    assert_eq!(builder.positions(), [Point::default(); 32]);
    assert_eq!(builder.indices().unwrap(), [0; 32]);
    assert_eq!(builder.tex_coords().unwrap(), [Point::default(); 32]);
    assert_eq!(builder.colors().unwrap(), [Color::TRANSPARENT; 32]);
}

#[test]
fn vertices_need_valid_indices() {
    let points = [Point::default(); 3];
    let colors = [Color::RED; 3];
    for (last_index, valid) in [(2, true), (3, false)] {
        let mut builder =
            vertices::Builder::new(VertexMode::Triangles, 3, 3, BuilderFlags::empty());
        builder.indices().unwrap()[2] = last_index;
        assert_eq!(builder.detach().is_some(), valid);

        let indices = [0, 1, last_index];
        let vertices = Vertices::new_copy(
            VertexMode::Triangles,
            &points,
            &points,
            &colors,
            Some(&indices),
        );
        assert_eq!(vertices.is_some(), valid);
    }
}

#[test]
fn copied_vertices_need_a_color_and_a_texture_coordinate_each() {
    let points = [Point::default(); 3];
    let colors = [Color::RED; 3];
    let new_copy = |texs, colors| {
        Vertices::new_copy(VertexMode::Triangles, &points, texs, colors, None).is_some()
    };
    assert!(new_copy(&points, &colors));
    assert!(!new_copy(&points[..2], &colors));
    assert!(!new_copy(&points, &colors[..2]));
}

#[cfg(feature = "jpeg")]
mod codec {
    use skia_safe::codec::{Options, Result};
    use skia_safe::yuva_pixmap_info::SupportedDataTypes;
    use skia_safe::{
        Codec, Color, ColorType, EncodedImageFormat, IRect, YUVAPixmapInfo, YUVAPixmaps, surfaces,
    };

    #[test]
    #[should_panic]
    fn a_scanline_needs_a_whole_row() {
        let mut codec = jpeg_codec();
        let info = codec.info();
        let row_bytes = info.min_row_bytes() - 1;
        let mut decode = codec.start_scanline_decode(&info, None).unwrap();
        decode.get_scanlines(&mut vec![0; row_bytes], 1, row_bytes);
    }

    /// A buffer has to hold only the subset, so Skia must not write more.
    #[test]
    fn a_scanline_of_a_subset_fits_into_its_row() {
        let mut codec = jpeg_codec();
        let info = codec.info().with_color_type(ColorType::RGBAF16);
        let options = Options {
            subset: Some(IRect::new(0, 0, 16, 64)),
            ..Default::default()
        };
        let mut decode = codec.start_scanline_decode(&info, &options).unwrap();

        const ROW_BYTES: usize = 16 * 8;
        let mut rows = vec![7; 2 * ROW_BYTES];
        assert_eq!(decode.get_scanlines(&mut rows, 1, ROW_BYTES), 1);
        assert!(rows[..ROW_BYTES].iter().any(|byte| *byte != 7));
        assert!(rows[ROW_BYTES..].iter().all(|byte| *byte == 7));
    }

    #[test]
    fn planes_of_another_size_are_rejected() {
        let mut codec = jpeg_codec();
        let info = codec.query_yuva_info(&SupportedDataTypes::all()).unwrap();
        let mut pixmaps = YUVAPixmaps::allocate(&info).unwrap();
        assert_eq!(codec.get_yuva_planes(&mut pixmaps), Result::Success);

        let small = info.yuva_info().with_dimensions((16, 16)).unwrap();
        let small = YUVAPixmapInfo::from_data_type(&small, info.data_type(), None).unwrap();
        let mut pixmaps = YUVAPixmaps::allocate(&small).unwrap();
        assert_eq!(
            codec.get_yuva_planes(&mut pixmaps),
            Result::InvalidParameters
        );
    }

    fn jpeg_codec() -> Codec<'static> {
        let mut surface = surfaces::raster_n32_premul((64, 64)).unwrap();
        surface.canvas().clear(Color::RED);
        let jpeg = surface
            .image_snapshot()
            .encode(None, EncodedImageFormat::JPEG, 90)
            .unwrap();
        Codec::from_data(jpeg).unwrap()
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

/// Appending a child can move the list of children in memory.
#[cfg(feature = "svg")]
#[test]
fn svg_children_can_be_appended_while_iterating() {
    use skia_safe::svg;

    let group = svg::G::default();
    for opacity in [0.25, 0.5] {
        let child = svg::Circle::default();
        child.set_opacity(opacity);
        group.append_child(child);
    }

    let mut opacities = Vec::new();
    for child in group.children_iter() {
        for _ in 0..100 {
            group.append_child(svg::Circle::default());
        }
        opacities.push(child.opacity());
    }
    assert_eq!(opacities, [Some(0.25), Some(0.5)]);
    assert_eq!(group.children_iter().len(), 202);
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
    text.append_child(TextLiteral::default());
    text.append_child(Text::default());
    assert_eq!(text.x()[0].value, 50.0);
    dom.render(surface(Color::WHITE).canvas());
}

/// While Skia renders an SVG, it calls Rust code that can hold handles to the nodes.
#[cfg(feature = "svg")]
mod svg_rendering {
    use std::cell::RefCell;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::rc::Rc;

    use skia_safe::resources::ResourceProvider;
    use skia_safe::svg::{Dom, G, Length, LengthUnit, TSpan, Text, TypedNode};
    use skia_safe::{Color, Data, FontMgr, Matrix, Typeface};

    use super::surface;

    // Without line breaks, because Skia turns them into text nodes.
    const SVG_WITH_IMAGE: &str = concat!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink""#,
        r#" width="4" height="4"><g><image xlink:href="image.png" width="4" height="4"/></g></svg>"#,
    );

    #[test]
    fn a_resource_provider_cannot_change_a_node_of_the_rendered_svg() {
        let provider = Provider::default();
        let dom = Dom::from_str(SVG_WITH_IMAGE, provider.clone()).unwrap();
        let root = dom.root();
        let TypedNode::G(group) = root.children_typed().remove(0) else {
            panic!("no group");
        };
        let TypedNode::Image(image) = group.children_typed().remove(0) else {
            panic!("no image");
        };
        let (text, span) = (Text::default(), TSpan::default());
        text.append_child(span.clone().into_node());
        root.append_child(text.clone().into_node());

        let changes: [Action; 5] = [
            Rc::new(move || root.set_width(pixels(2.0))),
            Rc::new(move || group.append_child(G::default().into_node())),
            Rc::new(move || image.set_transform(&Matrix::default())),
            Rc::new(move || text.append_child(TSpan::default().into_node())),
            Rc::new(move || span.set_opacity(0.5)),
        ];
        for change in changes {
            assert!(!provider.succeeds_while_rendering(&dom, change.clone()));
            change();
        }
    }

    #[test]
    fn a_resource_provider_can_render_another_svg() {
        let provider = Provider::default();
        let dom = Dom::from_str(SVG_WITH_IMAGE, provider.clone()).unwrap();
        let render_another = || {
            let other = Dom::from_str(SVG_WITH_IMAGE, FontMgr::empty()).unwrap();
            other.render(surface(Color::WHITE).canvas());
        };
        assert!(provider.succeeds_while_rendering(&dom, Rc::new(render_another)));
    }

    type Action = Rc<dyn Fn()>;

    /// Runs a function when Skia loads the image, and stores if it returned without a panic.
    #[derive(Clone, Default)]
    struct Provider {
        on_load: Rc<RefCell<Option<Action>>>,
        succeeded: Rc<RefCell<Option<bool>>>,
    }

    impl Provider {
        fn succeeds_while_rendering(&self, dom: &Dom, on_load: Action) -> bool {
            *self.on_load.borrow_mut() = Some(on_load);
            dom.render(surface(Color::WHITE).canvas());
            self.succeeded.take().expect("no image loaded")
        }
    }

    impl ResourceProvider for Provider {
        fn load(&self, _: &str, _: &str) -> Option<Data> {
            let on_load = self.on_load.take().unwrap();
            // A panic must not reach the C++ code that calls this function.
            let result = catch_unwind(AssertUnwindSafe(|| on_load()));
            *self.succeeded.borrow_mut() = Some(result.is_ok());
            None
        }

        fn load_typeface(&self, _: &str, _: &str) -> Option<Typeface> {
            None
        }

        fn font_mgr(&self) -> FontMgr {
            FontMgr::empty()
        }
    }

    fn pixels(value: f32) -> Length {
        Length::new(value, LengthUnit::PX)
    }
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

#[cfg(feature = "textlayout")]
mod textlayout {
    use skia_safe::shaper::run_handler::{Buffer, RunInfo};
    use skia_safe::shaper::{RunHandler, RunIterator, TextBlobBuilderRunHandler};
    use skia_safe::textlayout::{
        FontCollection, Paragraph, ParagraphBuilder, ParagraphStyle, TextStyle,
    };
    use skia_safe::{FontMgr, Point, Shaper, TextBlobBuilder, shapers};

    use super::font;

    /// No typeface that the default one could be has a glyph for it.
    const WITHOUT_GLYPH: &str = "\u{1F980}";

    #[test]
    #[should_panic(expected = "the run iterator was not created for the text to shape")]
    fn a_run_iterator_shapes_its_text_only() {
        let shaper = shapers::primitive::primitive_text();
        shaper.shape_with_iterators(
            "ab",
            &mut Shaper::new_trivial_font_run_iterator(&font(), 100),
            &mut shapers::primitive::trivial_bidi_run_iterator(0, 100),
            &mut shapers::primitive::trivial_script_run_iterator(0, 100),
            &mut Shaper::new_trivial_language_run_iterator("en", 100),
            1000.0,
            &mut IgnoreRuns::default(),
        );
    }

    #[test]
    #[should_panic(expected = "the run iterator was not created for the text to shape")]
    fn a_language_run_iterator_shapes_its_text_only() {
        let shaper = Shaper::new_shaper_driven_wrapper(FontMgr::new()).unwrap();
        shaper.shape_with_iterators(
            "ab",
            &mut Shaper::new_trivial_font_run_iterator(&font(), 2),
            &mut shapers::primitive::trivial_bidi_run_iterator(0, 2),
            &mut shapers::primitive::trivial_script_run_iterator(0, 2),
            &mut Shaper::new_trivial_language_run_iterator("en", 100),
            1000.0,
            &mut IgnoreRuns::default(),
        );
    }

    #[test]
    #[should_panic(expected = "the run handler was not created for the text to shape")]
    fn a_blob_run_handler_shapes_its_text_only() {
        let shaper = shapers::primitive::primitive_text();
        let mut handler = TextBlobBuilderRunHandler::new("a", (0, 0));
        shaper.shape("aaaaaaaa", &font(), true, 1000.0, &mut handler);
    }

    #[test]
    fn a_font_run_iterator_needs_no_fallback() {
        let font = font();
        let mut runs = Shaper::new_font_mgr_run_iterator(WITHOUT_GLYPH, &font, None);
        runs.consume();
        let typeface = runs.current_font().unwrap().typeface();
        assert_eq!(typeface.unique_id(), font.typeface().unique_id());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_core_text_shaper_needs_no_fallback() {
        let shaper = Shaper::new_core_text(shapers::ct::LineBreakMode::Default);
        let blob = shaper.shape_text_blob(WITHOUT_GLYPH, &font(), true, 100.0, (0, 0));
        assert!(blob.is_some());
    }

    #[test]
    fn a_new_font_run_iterator_can_be_formatted() {
        let runs = Shaper::new_font_mgr_run_iterator("a", &font(), FontMgr::new());
        assert!(format!("{runs:?}").contains("None"));
    }

    #[test]
    fn a_new_font_run_iterator_has_no_font() {
        let runs = Shaper::new_font_mgr_run_iterator("a", &font(), FontMgr::new());
        assert!(runs.current_font().is_none());
    }

    /// Skia reads a point per glyph, which only the last blob stores.
    #[test]
    fn only_a_blob_with_points_has_a_path() {
        let font = font();
        let glyphs = font.str_to_glyphs_vec("ll");

        let mut builder = TextBlobBuilder::new();
        builder
            .alloc_run(&font, 2, (10.0, 20.0), None)
            .copy_from_slice(&glyphs);
        assert!(Paragraph::get_path(&mut builder.make().unwrap()).is_empty());

        let (run_glyphs, xs) = builder.alloc_run_pos_h(&font, 2, 20.0, None);
        run_glyphs.copy_from_slice(&glyphs);
        xs.copy_from_slice(&[10.0, 20.0]);
        assert!(Paragraph::get_path(&mut builder.make().unwrap()).is_empty());

        let (run_glyphs, points) = builder.alloc_run_pos(&font, 2, None);
        run_glyphs.copy_from_slice(&glyphs);
        points.copy_from_slice(&[Point::new(10.0, 20.0), Point::new(20.0, 20.0)]);
        assert!(!Paragraph::get_path(&mut builder.make().unwrap()).is_empty());
    }

    /// Each run has one start more than glyphs, for the end of its text.
    #[test]
    fn an_extended_visit_gets_the_starts_of_every_run() {
        let mut two_runs = paragraph(&[("b", 14.0), ("aaa", 30.0)]);
        two_runs.layout(f32::INFINITY);
        assert_eq!(utf8_starts(&mut two_runs), [vec![0, 1], vec![1, 2, 3, 4]]);

        let mut two_lines = paragraph(&[("aaa bbb", 14.0)]);
        two_lines.layout(f32::INFINITY);
        let width_of_one_word = two_lines.max_intrinsic_width() * 0.75;
        two_lines.layout(width_of_one_word);
        let starts = utf8_starts(&mut two_lines);
        assert_eq!(starts.len(), 2);
        assert_eq!(starts[1], [4, 5, 6, 7]);
    }

    /// The number of glyphs once was cut to 16 bits, which made it negative.
    #[test]
    fn an_extended_visit_gets_all_glyphs_of_a_long_run() {
        const GLYPHS: usize = 40_000;

        let mut paragraph = paragraph(&[(&"a".repeat(GLYPHS), 14.0)]);
        paragraph.layout(f32::INFINITY);
        let mut glyphs = Vec::new();
        paragraph.extended_visit(|_, info| {
            if let Some(info) = info {
                assert_eq!(info.glyphs().len(), info.count());
                glyphs.push(info.count());
            }
        });
        assert_eq!(glyphs.iter().sum::<usize>(), GLYPHS);
    }

    fn paragraph(runs: &[(&str, f32)]) -> Paragraph {
        let mut fonts = FontCollection::new();
        fonts.set_default_font_manager(FontMgr::new(), None);
        let mut builder = ParagraphBuilder::new(&ParagraphStyle::new(), fonts);
        for (text, font_size) in runs {
            builder.push_style(TextStyle::new().set_font_size(*font_size));
            builder.add_text(text);
        }
        builder.build()
    }

    fn utf8_starts(paragraph: &mut Paragraph) -> Vec<Vec<u32>> {
        let mut starts = Vec::new();
        paragraph.extended_visit(|_, info| {
            if let Some(info) = info {
                assert_eq!(info.utf8_starts().len(), info.count() + 1);
                starts.push(info.utf8_starts().to_vec());
            }
        });
        starts
    }

    #[derive(Default)]
    struct IgnoreRuns {
        glyphs: Vec<skia_safe::GlyphId>,
        positions: Vec<Point>,
    }

    impl RunHandler for IgnoreRuns {
        fn begin_line(&mut self) {}
        fn run_info(&mut self, _: &RunInfo) {}
        fn commit_run_info(&mut self) {}
        fn run_buffer(&mut self, info: &RunInfo) -> Buffer<'_> {
            self.glyphs.resize(info.glyph_count, 0);
            self.positions.resize(info.glyph_count, Point::default());
            Buffer::new(&mut self.glyphs, &mut self.positions, None)
        }
        fn commit_run_buffer(&mut self, _: &RunInfo) {}
        fn commit_line(&mut self) {}
    }
}

#[cfg(feature = "ganesh")]
#[test]
fn waiting_for_no_semaphores_does_nothing() {
    surface(Color::RED).wait(&[], None);
}

fn surface(color: Color) -> Surface {
    let mut surface = surfaces::raster_n32_premul((1, 1)).unwrap();
    surface.canvas().clear(color);
    surface
}

fn red_bitmap() -> Bitmap {
    let mut bitmap = Bitmap::new();
    bitmap.alloc_n32_pixels((1, 1), None);
    bitmap.erase_color(Color::RED).unwrap();
    bitmap
}

/// Checks that no function writes to the pixels of `bitmap`.
fn assert_not_writable(bitmap: &mut Bitmap, reason: NotWritable) {
    let area = bitmap.bounds();
    let before = bitmap
        .peek_pixels()
        .map(|pixmap| pixmap.bytes().unwrap().to_vec());

    assert_eq!(bitmap.erase_color(Color::BLUE), Err(reason));
    assert_eq!(
        bitmap.erase_color_4f(Color4f::from(Color::BLUE)),
        Err(reason)
    );
    assert_eq!(bitmap.erase_argb(255, 0, 0, 255), Err(reason));
    assert_eq!(bitmap.erase(Color::BLUE, area), Err(reason));
    assert_eq!(
        bitmap.erase_4f(Color4f::from(Color::BLUE), area),
        Err(reason)
    );
    assert_eq!(bitmap.peek_pixels_mut().err(), Some(reason));
    assert_eq!(Canvas::from_bitmap(bitmap, None).err(), Some(reason));

    let mut surface = surface(Color::BLUE);
    let not_writable = Err(ReadPixelsError::NotWritable(reason));
    assert_eq!(surface.read_pixels_to_bitmap(bitmap, (0, 0)), not_writable);
    let read = surface.canvas().read_pixels_to_bitmap(bitmap, (0, 0));
    assert_eq!(read, not_writable);

    let after = bitmap
        .peek_pixels()
        .map(|pixmap| pixmap.bytes().unwrap().to_vec());
    assert_eq!(before, after);
}

#[cfg(any(feature = "pdf", feature = "textlayout"))]
fn font() -> Font {
    let typeface = FontMgr::new()
        .legacy_make_typeface(None, FontStyle::default())
        .unwrap();
    Font::from_typeface(typeface, 20.0)
}

fn pixel_info() -> ImageInfo {
    ImageInfo::new((1, 1), ColorType::RGBA8888, AlphaType::Premul, None)
}
