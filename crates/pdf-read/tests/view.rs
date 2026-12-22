//! Pages as display lists, from files with known content.

mod support;

use std::sync::Arc;

use ed_pdf_read::{Document, FontFile, Limits, PageView, Picture, Renderer};
use ed_render::{Color, FontId, Glyph, Item, PathCmd, Point, Rect};
use proptest::prelude::*;
use support::fonts::{cff, page_with_font, true_type, type1};
use support::{pdf, stream};

fn view(data: Vec<u8>) -> PageView {
    let document = Arc::new(Document::open(data).unwrap());
    let view = Renderer::new(document).page(0, 1.0).unwrap();
    assert!(!view.truncated);
    view
}

/// A page of 200 x 100 with this content, page entries and resources.
fn page(content: &str, entries: &str, resources: &str, more: &[&str]) -> Vec<u8> {
    page_in("", content, entries, resources, more)
}

/// The same with entries for the catalog.
fn page_in(catalog: &str, content: &str, entries: &str, resources: &str, more: &[&str]) -> Vec<u8> {
    let catalog = format!("<</Type/Catalog/Pages 2 0 R{catalog}>>");
    let page = format!(
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Contents 4 0 R{entries}\
         /Resources<<{resources}>>>>"
    );
    let content = stream("", content);
    let mut bodies = vec![
        &catalog,
        "<</Type/Pages/Kids[3 0 R]/Count 1>>",
        &page,
        &content,
    ];
    bodies.extend(more);
    pdf(&bodies, "/Root 1 0 R")
}

fn items(content: &str) -> Vec<Item> {
    view(page(content, "", "", &[])).list.items
}

fn rect(x: f32, y: f32, w: f32, h: f32, color: u32) -> Item {
    Item::Rect {
        rect: Rect::new(x, y, w, h),
        color: Color(color),
    }
}

/// The colours of the items, in order.
fn colors(items: &[Item]) -> Vec<u32> {
    let color = |item: &Item| match item {
        Item::Rect { color, .. } | Item::Line { color, .. } | Item::Path { color, .. } => color.0,
        other => panic!("{other:?}"),
    };
    items.iter().map(color).collect()
}

#[test]
fn rectangles_lie_upside_down() {
    assert_eq!(
        items("1 0 0 rg 10 20 30 40 re f"),
        [rect(10.0, 40.0, 30.0, 40.0, 0xff0000ff)]
    );
    // Moved, enlarged and mirrored.
    assert_eq!(
        items("q 2 0 0 -2 100 50 cm 0 0 10 5 re f Q 0 0 1 1 re f"),
        [
            rect(100.0, 50.0, 20.0, 10.0, 0xff),
            rect(0.0, 99.0, 1.0, 1.0, 0xff)
        ]
    );
    // No width at all still shows.
    assert_eq!(items("10 10 0 50 re f"), [rect(9.5, 40.0, 1.0, 50.0, 0xff)]);
    assert_eq!(items("300 10 5 5 re f 10 10 5 5 re n"), []);
}

#[test]
fn rotation_crop_and_scale() {
    // The lower left corner of the visible part, 10 x 5 units.
    let content = "20 10 10 5 re f";
    let crop = "/CropBox[20 10 120 60]";
    for (rotate, size, at) in [
        (0, (100.0, 50.0), (0.0, 45.0, 10.0, 5.0)),
        (90, (50.0, 100.0), (0.0, 0.0, 5.0, 10.0)),
        (180, (100.0, 50.0), (90.0, 0.0, 10.0, 5.0)),
        (270, (50.0, 100.0), (45.0, 90.0, 5.0, 10.0)),
    ] {
        let data = page(content, &format!("{crop}/Rotate {rotate}"), "", &[]);
        let view = view(data);
        assert_eq!((view.width, view.height), size);
        let (x, y, w, h) = at;
        assert_eq!(view.list.items, [rect(x, y, w, h, 0xff)], "{rotate}");
    }
    let data = page("10 20 30 40 re f", "", "", &[]);
    let document = Arc::new(Document::open(data).unwrap());
    let view = Renderer::new(document).page(0, 2.0).unwrap();
    assert_eq!((view.width, view.height), (400.0, 200.0));
    assert_eq!(view.list.items, [rect(20.0, 80.0, 60.0, 80.0, 0xff)]);
}

#[test]
fn curves_and_lines() {
    let at = |x: f32, y: f32| Point::new(x, 100.0 - y);
    let path = |cmds: Vec<PathCmd>, stroke| Item::Path {
        cmds,
        color: Color(0xff),
        stroke,
    };
    assert_eq!(
        items("10 10 m 20 30 40 30 50 10 c 60 0 70 10 v 80 20 90 10 y f"),
        [path(
            vec![
                PathCmd::MoveTo(at(10.0, 10.0)),
                PathCmd::CubicTo(at(20.0, 30.0), at(40.0, 30.0), at(50.0, 10.0)),
                PathCmd::CubicTo(at(50.0, 10.0), at(60.0, 0.0), at(70.0, 10.0)),
                PathCmd::CubicTo(at(80.0, 20.0), at(90.0, 10.0), at(90.0, 10.0)),
                PathCmd::Close,
            ],
            None
        )]
    );
    assert_eq!(
        items("3 w 10 10 m 50 10 l S 0 w 10 10 m 50 10 l S"),
        [3.0, 1.0].map(|width| Item::Line {
            from: at(10.0, 10.0),
            to: at(50.0, 10.0),
            width,
            color: Color(0xff),
        })
    );
    assert_eq!(
        items("2 w 10 10 m 50 10 l 50 40 l s"),
        [path(
            vec![
                PathCmd::MoveTo(at(10.0, 10.0)),
                PathCmd::LineTo(at(50.0, 10.0)),
                PathCmd::LineTo(at(50.0, 40.0)),
                PathCmd::Close,
            ],
            Some(2.0)
        )]
    );
    // A pen that is not round, and one that is cut off at the page's edge.
    for content in ["q 1 0 0 3 0 0 cm 10 10 m 50 20 l S Q", "0 50 m 50 50 l S"] {
        let items = items(content);
        assert!(
            matches!(
                items.as_slice(),
                [Item::Path { stroke: None, .. } | Item::Rect { .. }]
            ),
            "{items:?}"
        );
    }
}

/// The box around the points of a path.
fn bounds(item: &Item) -> (f32, f32, f32, f32) {
    let Item::Path { cmds, .. } = item else {
        panic!("{item:?}");
    };
    let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for cmd in cmds {
        if let PathCmd::MoveTo(p) | PathCmd::LineTo(p) = cmd {
            b = (b.0.min(p.x), b.1.min(p.y), b.2.max(p.x), b.3.max(p.y));
        }
    }
    b
}

#[test]
fn pens() {
    let area = |content: &str| bounds(&items(content)[0]);
    assert_eq!(area("10 w 2 J 20 50 m 60 50 l S"), (15.0, 45.0, 65.0, 55.0));
    assert_eq!(area("10 w 1 J 20 50 m 60 50 l S").1, 45.0,);
    // Dashes of 4 with gaps of 6, starting inside the first dash.
    let dashes = items("2 w [4 6] 1 d 20 50 m 60 50 l S");
    let Item::Path { cmds, .. } = &dashes[0] else {
        panic!();
    };
    let starts: Vec<f32> = cmds
        .iter()
        .filter_map(|cmd| match cmd {
            PathCmd::MoveTo(p) => Some(p.x),
            _ => None,
        })
        .collect();
    assert_eq!(starts, [20.0, 29.0, 39.0, 49.0, 59.0]);
}

#[test]
fn clips() {
    // Two rectangles in turn, and the state before them after Q.
    assert_eq!(
        items("q 10 10 50 50 re W n 40 0 50 50 re W* n 0 0 200 100 re f Q 0 0 9 9 re f"),
        [
            rect(40.0, 50.0, 20.0, 40.0, 0xff),
            rect(0.0, 91.0, 9.0, 9.0, 0xff)
        ]
    );
    let cut = items("10 10 m 50 10 l 30 40 l h W n 0 0 200 20 re f");
    assert_eq!(bounds(&cut[0]).1, 80.0);
    assert_eq!(items("10 10 5 5 re W n 50 50 5 5 re f"), []);
    // The path itself is painted before it clips.
    assert_eq!(items("10 10 5 5 re W f 10 10 1 1 re f").len(), 2);
}

#[test]
fn color_spaces() {
    let spaces = "/ColorSpace<</I [/ICCBased 5 0 R]\
                  /X [/Indexed /DeviceRGB 1 <000000 00FF00>]\
                  /S [/Separation /Spot /DeviceCMYK 6 0 R]\
                  /N [/Separation /None /DeviceCMYK 6 0 R]\
                  /P [/Separation /Spot /DeviceRGB 7 0 R]>>";
    let more = [
        "<</N 4/Length 0>>\nstream\n\nendstream".to_owned(),
        "<</FunctionType 2/Domain[0 1]/C0[0 0 0 0]/C1[0 1 1 0]/N 1>>".to_owned(),
        stream(
            "/FunctionType 4/Domain[0 1]/Range[0 1 0 1 0 1]",
            "{dup 0.5 mul exch 1 exch sub 0}",
        ),
    ];
    let more: Vec<&str> = more.iter().map(String::as_str).collect();
    let r = "0 0 5 5 re f ";
    let content = format!(
        "0.2 g {r} 0 0 1 rg {r} 0 0 0 1 k {r} /DeviceRGB cs {r} 1 1 0 sc {r} \
         /I cs 1 0 0 0 scn {r} /X cs 1 sc {r} /S cs {r} 0 scn {r} /N cs {r} /P cs 1 scn {r}"
    );
    let view = view(page(&content, "", spaces, &more));
    assert_eq!(
        colors(&view.list.items),
        [
            0x333333ff, 0x0000ffff, 0x000000ff, 0x000000ff, 0xffff00ff, 0x00ffffff, 0x00ff00ff,
            0xff0000ff, 0xffffffff, 0x800000ff
        ]
    );
}

#[test]
fn forms_alpha_and_layers() {
    let resources = "/ExtGState<</A <</ca 0.5/CA 0.2/LW 4>>>>/XObject<</F 5 0 R/L 5 0 R>>\
                     /Properties<</Off 6 0 R/On 7 0 R>>";
    let form = stream(
        "/Subtype/Form/BBox[0 0 10 10]/Matrix[1 0 0 1 50 0]/Group<</S/Transparency>>",
        "1 0 0 rg 5 5 20 20 re f q q",
    );
    let data = page_in(
        "/OCProperties<</D<</OFF[6 0 R]>>>>",
        "/A gs 0 0 5 5 re f 0 0 m 5 5 l S /F Do 0 0 5 5 re f \
         /OC /Off BDC 0 0 1 1 re f EMC /OC /On BDC 0 0 2 2 re f EMC",
        "",
        resources,
        &[&form, "<</Type/OCG>>", "<</Type/OCG>>"],
    );
    let view = view(data);
    assert_eq!(
        colors(&view.list.items),
        [0x00000080, 0x00000033, 0xff000080, 0x00000080, 0x00000080]
    );
    assert_eq!(view.list.items[2], rect(55.0, 90.0, 5.0, 5.0, 0xff000080));
    assert_eq!(view.list.items[4], rect(0.0, 98.0, 2.0, 2.0, 0x80));
}

/// The boxes around the closed parts of all paths, rounded, in PDF units.
fn boxes(items: &[Item]) -> Vec<[i32; 4]> {
    let mut out = Vec::new();
    for item in items {
        let Item::Path { cmds, .. } = item else {
            panic!("{item:?}");
        };
        for part in cmds.split(|cmd| matches!(cmd, PathCmd::Close)) {
            if part.is_empty() {
                continue;
            }
            let (x0, y0, x1, y1) = bounds(&Item::Path {
                cmds: part.to_vec(),
                color: Color(0),
                stroke: None,
            });
            out.push([x0, 100.0 - y1, x1, 100.0 - y0].map(|v| v.round() as i32));
        }
    }
    out
}

const A: [i32; 4] = [10, 20, 30, 40];
/// `B` after an `A` that is 600 wide, at a size of 40.
const B: [i32; 4] = [38, 20, 46, 48];

/// The boxes of the string `text` in a font.
fn shown(text: &str, font: &str, key: &str, program: &[u8]) -> Vec<[i32; 4]> {
    let content = format!("BT /F 40 Tf 10 20 Td {text} Tj ET");
    let view = view(page_with_font(&content, font, key, program));
    assert_eq!(view.substitutes, []);
    boxes(&view.list.items)
}

const WIDTHS: &str = "/FontDescriptor 7 0 R/FirstChar 0/LastChar 255/Widths";

fn simple(subtype: &str, encoding: &str) -> String {
    let widths = "600 ".repeat(256);
    format!("<</Type/Font/Subtype/{subtype}/BaseFont/Test{WIDTHS}[{widths}]{encoding}>>")
}

#[test]
fn type1_and_cff_fonts() {
    for (key, program) in [("FontFile", type1()), ("FontFile3", cff(false))] {
        // By the standard encoding, by names, and by names under other codes.
        let font = simple("Type1", "/Encoding/WinAnsiEncoding");
        assert_eq!(shown("(AB)", &font, key, &program), [A, B], "{key}");
        let font = simple("Type1", "/Encoding<</Differences[65/B 7/A/B/C]>>");
        assert_eq!(shown("<0708>", &font, key, &program), [A, B]);
        assert_eq!(shown("<0941>", &font, key, &program), [B]);
    }
    // The encoding inside the font.
    let font = simple("Type1", "");
    assert_eq!(shown("<0102>", &font, "FontFile", &type1()), [A, B]);
}

#[test]
fn true_type_fonts() {
    let win = "/Encoding/WinAnsiEncoding";
    for (tables, encoding, text) in [
        (vec![(3, 1, 65)], win, "(AB)"),
        (vec![(1, 0, 65)], win, "(AB)"),
        // Codes that a symbol font has in the private area.
        (vec![(3, 0, 0xF021)], "", "(!\")"),
        (vec![(1, 0, 33)], "", "(!\")"),
        (
            vec![(3, 1, 65)],
            "/Encoding<</Differences[1/A/B]>>",
            "<0102>",
        ),
        // Without a table codes are glyphs.
        (vec![], "", "<0102>"),
    ] {
        let program = true_type(&tables);
        let font = simple("TrueType", encoding);
        assert_eq!(
            shown(text, &font, "FontFile2", &program),
            [A, B],
            "{tables:?}"
        );
    }
}

#[test]
fn composite_fonts() {
    let composite = |kind: &str, more: &str| {
        format!(
            "<</Type/Font/Subtype/Type0/BaseFont/Test/Encoding/Identity-H/DescendantFonts[<<\
             /Type/Font/Subtype/{kind}/BaseFont/Test/FontDescriptor 7 0 R/DW 600{more}>>]>>"
        )
    };
    let program = true_type(&[]);
    let font = composite("CIDFontType2", "/CIDToGIDMap/Identity");
    assert_eq!(shown("<00010002>", &font, "FontFile2", &program), [A, B]);
    let font = composite("CIDFontType0", "");
    assert_eq!(shown("<02BC012C>", &font, "FontFile3", &cff(true)), [A, B]);
    // Characters are glyphs when the font has no character numbers.
    assert_eq!(shown("<00010002>", &font, "FontFile3", &cff(false)), [A, B]);
}

#[test]
fn text_is_placed_and_painted_as_asked() {
    let program = true_type(&[(3, 1, 65)]);
    let font = simple("TrueType", "/Encoding/WinAnsiEncoding");
    let draw = |content: &str| {
        let data = page_with_font(content, &font, "FontFile2", &program);
        view(data).list.items
    };
    // The curve of the corner stays one.
    let items = draw("BT /F 100 Tf (A) Tj ET");
    let [Item::Path { cmds, .. }] = items.as_slice() else {
        panic!("{items:?}");
    };
    assert_eq!(
        cmds[3],
        PathCmd::QuadTo(Point::new(50.0, 50.0), Point::new(40.0, 50.0))
    );
    // Spacing, scaling, rise, TJ and a new line.
    let items = draw(
        "BT /F 40 Tf 50 Tz 4 Tc 5 Ts 30 TL 10 40 Td [(A) -100 (A)] TJ 0 Tc 100 Tz 0 Ts (A) ' ET",
    );
    assert_eq!(
        boxes(&items),
        [[10, 45, 20, 65], [26, 45, 36, 65], [10, 10, 30, 30]]
    );
    // Turned text and one colour per item.
    let items = draw("BT /F 40 Tf 0 1 -1 0 50 10 Tm (A) Tj 1 0 0 rg (A) Tj ET");
    assert_eq!(boxes(&items), [[30, 10, 50, 30], [30, 34, 50, 54]]);
    assert_eq!(colors(&items), [0xff, 0xff0000ff]);
    // Outlined, invisible, and as a clip.
    let items = draw("BT /F 40 Tf 1 Tr 2 w 10 20 Td (B) Tj 3 Tr (A) Tj ET");
    assert!(matches!(
        items.as_slice(),
        [Item::Path {
            stroke: Some(2.0),
            ..
        }]
    ));
    let items = draw("BT /F 40 Tf 7 Tr 10 20 Td (BB) Tj ET 0 0 200 30 re f");
    assert_eq!(boxes(&items), [[14, 20, 22, 30], [38, 20, 46, 30]]);
}

#[test]
fn glyph_runs() {
    let program = true_type(&[(3, 1, 65)]);
    let font = simple("TrueType", "/Encoding/WinAnsiEncoding");
    let content = "BT /F 40 Tf 10 20 Td (AB) Tj 0 1 -1 0 50 10 Tm (A) Tj ET";
    let data = page_with_font(content, &font, "FontFile2", &program);
    let document = Arc::new(Document::open(data).unwrap());
    let mut renderer = Renderer::new(document).with_glyph_runs(FontId(100));
    let view = renderer.page(0, 1.0).unwrap();
    let glyph = |id, x| Glyph {
        font: FontId(100),
        id,
        x,
        y: 0.0,
    };
    assert_eq!(
        view.list.items[0],
        Item::Glyphs {
            origin: Point::new(10.0, 80.0),
            size: 40.0,
            color: Color(0xff),
            glyphs: vec![glyph(65, 0.0), glyph(66, 24.0)],
        }
    );
    // Turned text stays a path.
    assert!(matches!(view.list.items[1..], [Item::Path { .. }]));
    let at = |x, y| PathCmd::LineTo(Point::new(x, y));
    let outline = renderer.outline(FontId(100), 66, 10.0);
    assert_eq!(
        outline,
        [
            PathCmd::MoveTo(Point::new(1.0, 0.0)),
            at(3.0, 0.0),
            at(3.0, -7.0),
            at(1.0, -7.0),
            PathCmd::Close
        ]
    );
    assert_eq!(renderer.outline(FontId(7), 66, 10.0), []);
}

#[test]
fn type3_fonts() {
    // The first glyph takes the colour of the text, the second has its own.
    let square = stream("", "600 0 0 0 500 500 d1 1 0 0 rg 0 0 500 500 re f");
    let own = stream("", "600 0 d0 0 0 1 rg 100 0 200 700 re f");
    let font = "<</Type/Font/Subtype/Type3/FontBBox[0 0 0 0]/FontMatrix[.001 0 0 .001 0 0]\
                /CharProcs<</a 6 0 R/b 7 0 R>>/Encoding<</Differences[65/a/b]>>\
                /FirstChar 65/LastChar 66/Widths[600 600]>>";
    let content = "0 1 0 rg BT /F 40 Tf 10 20 Td (AB) Tj ET 0 0 1 1 re f";
    let data = page(content, "", "/Font<</F 5 0 R>>", &[font, &square, &own]);
    assert_eq!(
        view(data).list.items,
        [
            rect(10.0, 60.0, 20.0, 20.0, 0x00ff00ff),
            rect(38.0, 52.0, 8.0, 28.0, 0x0000ffff),
            rect(0.0, 99.0, 1.0, 1.0, 0x00ff00ff)
        ]
    );
}

#[test]
fn fonts_that_are_not_embedded() {
    let font = "<</Type/Font/Subtype/Type1/BaseFont/Times-Bold>>";
    let data = page(
        "BT /F 40 Tf 10 20 Td (AB) Tj ET",
        "",
        "/Font<</F 5 0 R>>",
        &[font],
    );
    let missing = view(data.clone());
    assert_eq!(missing.list.items, []);
    let [request] = missing.substitutes.as_slice() else {
        panic!("{:?}", missing.substitutes);
    };
    assert_eq!(request.family, "Times New Roman");
    assert!(request.bold && request.serif && !request.italic && !request.monospace);

    let document = Arc::new(Document::open(data).unwrap());
    let mut renderer = Renderer::new(document).with_fonts(Box::new(|request| {
        assert_eq!(request.family, "Times New Roman");
        Some(FontFile {
            data: true_type(&[(3, 1, 65)]).into(),
            index: 0,
        })
    }));
    let view = renderer.page(0, 1.0).unwrap();
    // Times Bold has an A that is 722 wide, so the stand-in keeps its shape
    // and the B starts at 10 + 28.88.
    assert_eq!(boxes(&view.list.items), [A, [43, 20, 51, 48]]);
}

/// The only picture of a page: its size and its pixels.
fn pixels(view: &PageView) -> (u32, u32, Vec<u32>) {
    let mut pictures = view.pictures.values();
    let (Some(picture), None) = (pictures.next(), pictures.next()) else {
        panic!("{:?} {:?}", view.pictures.keys(), view.unsupported);
    };
    let Picture::Rgba {
        width,
        height,
        pixels,
    } = picture
    else {
        panic!("a JPEG file");
    };
    let pixels = pixels.as_chunks().0.iter();
    (
        *width,
        *height,
        pixels.map(|p| u32::from_be_bytes(*p)).collect(),
    )
}

fn image(entries: &str, hex: &str) -> String {
    stream(
        &format!("/Subtype/Image/Filter/ASCIIHexDecode{entries}"),
        hex,
    )
}

fn drawn(matrix: &str, objects: &[&str]) -> PageView {
    let content = format!("1 0 0 rg q {matrix} cm /I Do Q");
    view(page(&content, "", "/XObject<</I 5 0 R>>", objects))
}

const RED: u32 = 0xff0000ff;
const GREEN: u32 = 0x00ff00ff;
const BLUE: u32 = 0x0000ffff;
const WHITE: u32 = 0xffffffff;

#[test]
fn pictures_of_all_kinds() {
    let two = "/Width 2/Height 2/BitsPerComponent";
    for (entries, hex, expected) in [
        (
            format!("{two} 8/ColorSpace/DeviceRGB"),
            "FF0000 00FF00 0000FF FFFFFF",
            [RED, GREEN, BLUE, WHITE],
        ),
        (
            format!("{two} 8/ColorSpace/DeviceCMYK"),
            "00FFFF00 FF00FF00 FFFF0000 00000000",
            [RED, GREEN, BLUE, WHITE],
        ),
        (
            format!("{two} 4/ColorSpace[/Indexed/DeviceRGB 2 <FF000000FF000000FF>]"),
            "01 21",
            [RED, GREEN, BLUE, GREEN],
        ),
        (
            format!("{two} 1/ColorSpace/DeviceGray"),
            "40 80",
            [0xff, WHITE, WHITE, 0xff],
        ),
        (
            format!("{two} 1/ColorSpace/DeviceGray/Decode[1 0]"),
            "40 80",
            [WHITE, 0xff, 0xff, WHITE],
        ),
        (
            format!("{two} 16/ColorSpace/DeviceGray"),
            "0000 80FF FFFF 0000",
            [0xff, 0x808080ff, WHITE, 0xff],
        ),
        // The current colour, where samples are 0.
        (
            "/Width 2/Height 2/ImageMask true".into(),
            "40 80",
            [RED, 0xff000000, 0xff000000, RED],
        ),
        // The colour key hides green.
        (
            format!("{two} 8/ColorSpace/DeviceRGB/Mask[0 0 200 255 0 0]"),
            "FF0000 00FF00 0000FF FFFFFF",
            [RED, 0x00ff0000, BLUE, WHITE],
        ),
        // The data ends after the first row.
        (
            format!("{two} 8/ColorSpace/DeviceGray"),
            "FFFF",
            [WHITE, WHITE, 0, 0],
        ),
    ] {
        let view = drawn("40 0 0 20 10 30", &[&image(&entries, hex)]);
        assert_eq!(pixels(&view), (2, 2, expected.to_vec()), "{entries}");
        let [Item::Image { rect, media }] = view.list.items.as_slice() else {
            panic!("{:?}", view.list.items);
        };
        assert_eq!(*rect, Rect::new(10.0, 50.0, 40.0, 20.0));
        assert!(view.pictures.contains_key(media));
    }
}

#[test]
fn masks() {
    let rgb = "/Width 1/Height 1/BitsPerComponent 8/ColorSpace/DeviceRGB";
    let soft = image(
        "/Width 2/Height 1/BitsPerComponent 8/ColorSpace/DeviceGray",
        "00 80",
    );
    let view = drawn(
        "9 0 0 9 0 0",
        &[&image(&format!("{rgb}/SMask 6 0 R"), "00FF00"), &soft],
    );
    assert_eq!(pixels(&view), (2, 1, vec![0x00ff0000, 0x00ff0080]));
    // Ones in a stencil mask hide.
    let hard = image("/Width 2/Height 1/ImageMask true", "40");
    let view = drawn(
        "9 0 0 9 0 0",
        &[&image(&format!("{rgb}/Mask 6 0 R"), "00FF00"), &hard],
    );
    assert_eq!(pixels(&view), (2, 1, vec![GREEN, 0x00ff0000]));
}

#[test]
fn turned_and_cut_pictures() {
    let entries = "/Width 2/Height 2/BitsPerComponent 8/ColorSpace/DeviceRGB";
    let image = image(entries, "FF0000 00FF00 0000FF FFFFFF");
    for (matrix, expected) in [
        // Upside down, mirrored, and turned to the left.
        ("20 0 0 -20 10 30", [BLUE, WHITE, RED, GREEN]),
        ("-20 0 0 20 30 10", [GREEN, RED, WHITE, BLUE]),
        ("0 20 -20 0 30 10", [GREEN, WHITE, RED, BLUE]),
    ] {
        let view = drawn(matrix, &[&image]);
        assert_eq!(pixels(&view).2, expected, "{matrix}");
        assert!(matches!(
            view.list.items.as_slice(),
            [Item::Image { rect, .. }] if *rect == Rect::new(10.0, 70.0, 20.0, 20.0)
        ));
    }
    // Cut off at the edge of the page.
    let view = drawn("20 0 0 20 -10 0", &[&image]);
    assert!(matches!(
        view.list.items.as_slice(),
        [Item::ClippedImage { clip, image, .. }]
            if *clip == Rect::new(0.0, 80.0, 10.0, 20.0)
                && *image == Rect::new(-10.0, 80.0, 20.0, 20.0)
    ));
    // Turned by 45 degrees: a diamond, green on the right, clear corners.
    let view = drawn("20 20 -20 20 50 10", &[&image]);
    let (width, height, pixels) = pixels(&view);
    assert_eq!((width, height), (80, 80));
    let at = |x: u32, y: u32| pixels[(y * width + x) as usize];
    assert_eq!((at(1, 1), at(78, 1), at(1, 78), at(78, 78)), (0, 0, 0, 0));
    assert_eq!((at(40, 5), at(5, 40)), (GREEN, RED));
    assert_eq!((at(75, 40), at(40, 75)), (WHITE, BLUE));
}

#[test]
fn inline_pictures() {
    let view = view(page(
        "q 10 0 0 10 0 0 cm BI /W 2 /H 1 /BPC 8 /CS /RGB /F /AHx ID FF000000FF00> EI Q 0 0 1 1 re f",
        "",
        "",
        &[],
    ));
    assert_eq!(pixels(&view), (2, 1, vec![RED, GREEN]));
    assert_eq!(view.list.items.len(), 2);
}

/// Files that use most of what the drawing code knows.
fn samples() -> Vec<Vec<u8>> {
    let win = simple("TrueType", "/Encoding/WinAnsiEncoding");
    let text = "BT /F 40 Tf 10 20 Td (AB) Tj 5 Tr (A) ' ET 0 0 200 100 re f";
    let table = true_type(&[(3, 1, 65), (1, 0, 65)]);
    let picture = "/Width 2/Height 2/BitsPerComponent 8/ColorSpace/DeviceRGB/SMask 6 0 R";
    vec![
        page_with_font(text, &win, "FontFile2", &table),
        page_with_font(text, &simple("Type1", ""), "FontFile", &type1()),
        page_with_font(text, &simple("Type1", ""), "FontFile3", &cff(true)),
        page(
            "q 3 w [3 1] 0 d 1 J 1 j 10 10 m 50 90 90 90 99 9 c 20 30 l b* Q \
             10 10 m 90 20 l 50 50 l 20 90 l h W* n q 20 20 -20 20 50 10 cm /I Do Q \
             0 0 90 90 re 20 20 90 90 re f*",
            "",
            "/XObject<</I 5 0 R>>",
            &[
                &image(picture, "FF0000 00FF00 0000FF FFFFFF"),
                &image("/Width 2/Height 1/ImageMask true", "40"),
            ],
        ),
    ]
}

fn draw_within_limits(data: Vec<u8>) {
    let limits = Limits {
        decoded_bytes: 4 << 20,
        operators: 2000,
        glyphs: 2000,
        path_points: 100_000,
        picture_pixels: 100_000,
        ..Limits::default()
    };
    let Ok(document) = Document::open_with(data, limits) else {
        return;
    };
    let pages = document.page_count().min(3);
    let mut renderer = Renderer::new(Arc::new(document));
    for index in 0..pages {
        if let Ok(view) = renderer.page(index, 1.5) {
            for picture in view.pictures.values() {
                if let Picture::Rgba {
                    width,
                    height,
                    pixels,
                } = picture
                {
                    assert_eq!(pixels.len(), (width * height * 4) as usize);
                }
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(150))]

    #[test]
    fn damaged_files_do_not_panic(
        which in 0..4usize,
        changes in proptest::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..12),
    ) {
        let mut data = samples().swap_remove(which);
        for (at, byte) in changes {
            let at = at.index(data.len());
            data[at] = byte;
        }
        draw_within_limits(data);
    }

    #[test]
    fn random_content_does_not_panic(
        words in proptest::collection::vec(prop::sample::select(vec![
            "q", "Q", "cm", "w", "J", "j", "M", "d", "m", "l", "c", "v", "y", "h", "re", "W", "W*",
            "n", "f", "f*", "S", "s", "B", "b*", "g", "rg", "k", "sc", "/I Do", "[3 1] 0 d", "1 J",
            "1 j", "0", "1", "10 20", "50 60", "-7", "0.001", "1e30", "99999999999", "30 40 50 60",
            "10 10 80 70 re", "2 0 0 2 0 0 cm", "1 1 -1 1 0 0 cm", "BT", "ET", "5 Tr", "(AB) Tj",
        ]), 0..80),
    ) {
        let picture = image("/Width 1/Height 1/BitsPerComponent 8/ColorSpace/DeviceGray", "80");
        let data = page(&words.join(" "), "", "/XObject<</I 5 0 R>>", &[&picture]);
        draw_within_limits(data);
    }
}

/// 20 x 12 pixels with colours that change evenly, written by GDI+ with
/// chrominance at half the size.
const JPEG: &str = "ffd8ffe000104a46494600010101006000600000ffdb0043000402030303020403030304040404050906050505050b080806090d0b0d0d0d0b0c0c0e1014110e0f130f0c0c1218121315161717170e11191b19161a14161716ffdb0043010404040505050a06060a160f0c0f1616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616ffc0001108000c001403012200021101031101ffc4001f0000010501010101010100000000000000000102030405060708090a0bffc400b5100002010303020403050504040000017d01020300041105122131410613516107227114328191a1082342b1c11552d1f02433627282090a161718191a25262728292a3435363738393a434445464748494a535455565758595a636465666768696a737475767778797a838485868788898a92939495969798999aa2a3a4a5a6a7a8a9aab2b3b4b5b6b7b8b9bac2c3c4c5c6c7c8c9cad2d3d4d5d6d7d8d9dae1e2e3e4e5e6e7e8e9eaf1f2f3f4f5f6f7f8f9faffc4001f0100030101010101010101010000000000000102030405060708090a0bffc400b51100020102040403040705040400010277000102031104052131061241510761711322328108144291a1b1c109233352f0156272d10a162434e125f11718191a262728292a35363738393a434445464748494a535455565758595a636465666768696a737475767778797a82838485868788898a92939495969798999aa2a3a4a5a6a7a8a9aab2b3b4b5b6b7b8b9bac2c3c4c5c6c7c8c9cad2d3d4d5d6d7d8d9dae2e3e4e5e6e7e8e9eaf2f3f4f5f6f7f8f9faffda000c03010002110311003f00afa1f8a3eefef3f5aec343f147ddfde7eb5f3b687a85d7cbfbcaec343d42ebe5f9eb2ff5530fe472f0c70ed1f74fa0ad3c51fb91fbcfd68af26b4d42ebc81f3d14bfd55a1e47ebf4f8768f223fffd9";

#[test]
fn jpeg_files() {
    let file = stream(
        "/Subtype/Image/Width 20/Height 12/BitsPerComponent 8/ColorSpace/DeviceRGB\
         /Filter[/ASCIIHexDecode/DCTDecode]",
        JPEG,
    );
    let view = drawn("40 0 0 20 10 30", &[&file]);
    let Some(Picture::Jpeg(data)) = view.pictures.values().next() else {
        panic!("{:?}", view.pictures);
    };
    assert_eq!((data.len(), &data[..2]), (702, &[0xFF, 0xD8][..]));

    // Upside down it has to be decoded. These are the pixels GDI+ reads.
    let view = drawn("40 0 0 -20 10 30", &[&file]);
    let (width, height, pixels) = pixels(&view);
    assert_eq!((width, height), (20, 12));
    for (x, y, expected) in [
        (0, 0, [48, 195, 62]),
        (19, 0, [208, 199, 120]),
        (0, 11, [36, 71, 99]),
        (19, 11, [199, 76, 156]),
        (10, 6, [131, 129, 116]),
        (5, 3, [84, 165, 88]),
    ] {
        let [r, g, b, a] = pixels[(11 - y) * 20 + x].to_be_bytes();
        assert_eq!(a, 255);
        for (value, expected) in [r, g, b].into_iter().zip(expected) {
            // GDI+ smooths the chrominance, which is not done here.
            assert!(value.abs_diff(expected) <= 14, "{r} {g} {b} at {x} {y}");
        }
    }
}
