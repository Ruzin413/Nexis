//! End-to-end tests for PDF export using an independent file checker.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use ed_pdf::{Error, PdfExport, Picture, TextSpan};
use ed_render::{Color, DisplayList, FontId, Glyph, Item, PathCmd, Point, Rect};
use proptest::prelude::*;
use skrifa::{Font, GlyphId};
use support::{
    CheckedPdf, Parsed, check_pdf, decode_literal_string, extract_int, extract_ref, parse_object,
};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn font_path(name: &str) -> PathBuf {
    root().join("assets/fonts").join(name)
}

fn load_font(name: &str) -> Vec<u8> {
    fs::read(font_path(name)).expect("test font must exist")
}

fn gid(font_data: &[u8], ch: char) -> u32 {
    let font = Font::new(font_data.to_vec(), 0).expect("font parses");
    font.charmap()
        .map_unicode(ch as u32)
        .unwrap_or_else(|| panic!("font has no glyph for {ch:?}"))
        .to_u32()
}

fn glyph(font: FontId, id: u32, x: f32, y: f32) -> Glyph {
    Glyph { font, id, x, y }
}

fn content_stream(pdf: &CheckedPdf) -> String {
    let pages = pdf.pages();
    assert_eq!(pages.len(), 1, "expected one page");
    let (content_ref, generation) =
        extract_ref(&support::body_text(pages[0]), "/Contents ").expect("/Contents");
    assert_eq!(generation, 0);
    pdf.inflated_text(content_ref)
}

fn find_cid_font(pdf: &CheckedPdf) -> &support::CheckedObject {
    let found = pdf.objects_with_text("/Subtype /CIDFontType2");
    assert_eq!(found.len(), 1, "expected one CIDFontType2");
    found[0]
}

fn find_type0(pdf: &CheckedPdf) -> &support::CheckedObject {
    let found = pdf.objects_with_text("/Subtype /Type0");
    assert_eq!(found.len(), 1, "expected one Type0 font");
    found[0]
}

#[test]
fn shapes_rectangles_lines_and_glyph_coordinates_in_pdf_space() {
    let font_data = load_font("Carlito-Regular.ttf");
    let a = gid(&font_data, 'A');
    let mut export = PdfExport::new();
    export.add_font(FontId(7), &font_data).unwrap();
    let list = DisplayList {
        items: vec![
            Item::Rect {
                rect: Rect {
                    x: 10.0,
                    y: 20.0,
                    w: 30.0,
                    h: 40.0,
                },
                color: Color(0xFF0000FF),
            },
            Item::Line {
                from: Point { x: 5.0, y: 10.0 },
                to: Point { x: 15.0, y: 30.0 },
                width: 1.5,
                color: Color(0x0000FFFF),
            },
            Item::Glyphs {
                origin: Point { x: 10.0, y: 50.0 },
                size: 12.0,
                color: Color(0x00FF00FF),
                glyphs: vec![glyph(FontId(7), a, 5.0, 2.0)],
            },
        ],
    };
    export.add_page(300.0, 200.0, 2.0, &list, &[]).unwrap();
    let pdf = check_pdf(&export.finish().unwrap());

    assert_eq!(pdf.pages().len(), 1);
    let page = support::body_text(pdf.pages()[0]);
    // MediaBox uses the page size passed to add_page.
    assert!(page.contains("/MediaBox [0 0 300 200]"), "{page}");

    let content = content_stream(&pdf);
    assert!(content.contains("1 0 0 rg\n20 80 60 80 re\nf"), "{content}");
    assert!(
        content.contains("0 0 1 RG\n3 w\n10 180 m\n30 140 l\nS"),
        "{content}"
    );
    assert!(content.contains("0 1 0 rg"), "{content}");
    assert!(content.contains("/F1 24 Tf"), "{content}");
    assert!(
        content.contains(&format!("1 0 0 1 30 96 Tm\n<{a:04X}> Tj")),
        "{content}"
    );
}

#[test]
fn alpha_colors_use_ext_graphics_state() {
    let mut export = PdfExport::new();
    let list = DisplayList {
        items: vec![Item::Rect {
            rect: Rect {
                x: 0.0,
                y: 0.0,
                w: 10.0,
                h: 10.0,
            },
            color: Color(0x11223380),
        }],
    };
    export.add_page(100.0, 100.0, 1.0, &list, &[]).unwrap();
    let pdf = check_pdf(&export.finish().unwrap());

    let content = content_stream(&pdf);
    // 0x11/255=0.0667, 0x22/255=0.1333, 0x33/255=0.2, alpha 128/255=0.501961
    assert!(
        content.contains("0.0667 0.1333 0.2 rg\n/GS128 gs\n"),
        "{content}"
    );
    let page = support::body_text(pdf.pages()[0]);
    assert!(page.contains("/ExtGState"), "{page}");
    let gs = pdf.objects_with_text("/Type /ExtGState");
    assert_eq!(gs.len(), 1);
    let body = support::body_text(gs[0]);
    assert!(body.contains("/ca 0.501961"), "{body}");
    assert!(body.contains("/CA 0.501961"), "{body}");
}

#[test]
fn embeds_truetype_font_and_matches_spec_objects() {
    let font_data = load_font("Carlito-Regular.ttf");
    let a = gid(&font_data, 'A');
    let b = gid(&font_data, 'B');
    let mut export = PdfExport::new();
    export.add_font(FontId(1), &font_data).unwrap();
    let list = DisplayList {
        items: vec![Item::Glyphs {
            origin: Point { x: 50.0, y: 700.0 },
            size: 12.0,
            color: Color(0x000000FF),
            glyphs: vec![glyph(FontId(1), a, 0.0, 0.0), glyph(FontId(1), b, 8.0, 0.0)],
        }],
    };
    export
        .add_page(
            612.0,
            792.0,
            1.0,
            &list,
            &[TextSpan::new(0..1, "A"), TextSpan::new(1..2, "B")],
        )
        .unwrap();
    let pdf = check_pdf(&export.finish().unwrap());

    let type0 = support::body_text(find_type0(&pdf));
    assert!(type0.contains("/Subtype /Type0"), "{type0}");
    assert!(type0.contains("/Encoding /Identity-H"), "{type0}");
    assert!(type0.contains("+Carlito-Regular"), "{type0}");
    let descendant_start =
        type0.find("/DescendantFonts ").expect("descendant font") + "/DescendantFonts ".len();
    let (descendants, _) = parse_object(&type0.as_bytes()[descendant_start..]);
    let Parsed::Array(descendants) = descendants else {
        panic!("DescendantFonts must be an array");
    };
    assert_eq!(descendants.len(), 1);
    let Parsed::Reference(descendant_font) = descendants[0] else {
        panic!("descendant font must be an indirect reference");
    };
    assert!(support::body_text(pdf.object(descendant_font)).contains("/Subtype /CIDFontType2"));

    let cid = find_cid_font(&pdf);
    let cid_body = support::body_text(cid);
    assert!(cid_body.contains("/Subtype /CIDFontType2"), "{cid_body}");
    assert!(cid_body.contains("/CIDToGIDMap /Identity"), "{cid_body}");
    assert!(!cid_body.contains("/DW 2000"), "{cid_body}");
    assert!(cid_body.contains("/DW 1000"), "{cid_body}");
    assert!(
        cid_body.contains("/Registry (Adobe) /Ordering (Identity)"),
        "{cid_body}"
    );

    // Check the descriptor values against skrifa-derived metrics.
    let (descriptor_ref, _) = extract_ref(&cid_body, "/FontDescriptor ").expect("descriptor");
    let descriptor = support::body_text(pdf.object(descriptor_ref));
    assert!(descriptor.contains("/Type /FontDescriptor"), "{descriptor}");
    assert!(descriptor.contains("+Carlito-Regular"), "{descriptor}");
    let parsed_font = Font::new(font_data.clone(), 0).unwrap();
    let metrics = parsed_font.metrics();
    let upem = f64::from(metrics.units_per_em);
    let expected_ascent =
        (metrics.h_line().unwrap().ascender.to_f64() * 1000.0 / upem).round() as i64;
    let expected_descent =
        (metrics.h_line().unwrap().descender.to_f64() * 1000.0 / upem).round() as i64;
    assert_eq!(
        extract_int(&descriptor, "/Ascent ").unwrap(),
        expected_ascent
    );
    assert_eq!(
        extract_int(&descriptor, "/Descent ").unwrap(),
        expected_descent
    );
    assert_eq!(extract_int(&descriptor, "/ItalicAngle ").unwrap(), 0);

    // The FontFile2 stream is one TrueType font, smaller than the original
    // because it is a subset (tests/fonts.rs checks its contents).
    let (font_file_ref, _) = extract_ref(&descriptor, "/FontFile2 ").expect("FontFile2");
    let font_file = pdf.stream(font_file_ref);
    assert_eq!(&font_file.inflated[..4], &[0, 1, 0, 0]);
    assert!(font_file.inflated.len() < font_data.len());
    assert_eq!(
        extract_int(&font_file.dict, "/Length1 ").unwrap() as usize,
        font_file.inflated.len()
    );

    // Check W widths for the glyphs we used.
    let w_start = cid_body.find("/W ").expect("W array");
    let (parsed_w, _) = parse_object(&cid_body.as_bytes()[w_start + 3..]);
    let Parsed::Array(entries) = parsed_w else {
        panic!("W must be an array")
    };
    let mut widths = std::collections::BTreeMap::new();
    let mut i = 0;
    while i < entries.len() {
        let Parsed::Int(start) = entries[i] else {
            panic!("expected cid")
        };
        let Parsed::Array(values) = &entries[i + 1] else {
            panic!("expected widths")
        };
        for (offset, value) in values.iter().enumerate() {
            let Parsed::Int(width) = value else {
                panic!("expected integer width")
            };
            widths.insert((start as u32) + offset as u32, *width);
        }
        i += 2;
    }
    for glyph_id in [a, b] {
        let advance = parsed_font
            .glyph_metrics()
            .h_advance_exact(GlyphId::new(glyph_id))
            .to_f64();
        let expected = (advance * 1000.0 / upem).round() as i64;
        assert_eq!(
            widths.get(&glyph_id).copied(),
            Some(expected),
            "width for gid {glyph_id}"
        );
    }
    assert_eq!(widths.len(), 2, "W should list exactly the used glyphs");

    // Check ToUnicode mappings for single-glyph spans.
    let (to_unicode_ref, _) = extract_ref(&type0, "/ToUnicode ").expect("ToUnicode");
    let cmap = pdf.inflated_text(to_unicode_ref);
    assert!(cmap.contains("begincmap"), "{cmap}");
    assert!(cmap.contains(&format!("<{a:04X}> <0041>")), "{cmap}");
    assert!(cmap.contains(&format!("<{b:04X}> <0042>")), "{cmap}");
    assert!(cmap.contains("2 beginbfchar"), "{cmap}");
}

#[test]
fn glyphs_of_one_span_share_its_text() {
    let latin = load_font("Carlito-Regular.ttf");
    let deva = load_font("NotoSansDevanagari-Regular.ttf");
    let word: Vec<char> = "नमस्ते".chars().collect();
    assert_eq!(word.len(), 6);
    let glyphs: Vec<Glyph> = word
        .iter()
        .enumerate()
        .map(|(index, &ch)| glyph(FontId(2), gid(&deva, ch), index as f32 * 10.0, 0.0))
        .collect();
    let space = glyph(FontId(1), gid(&latin, 'X'), 0.0, 0.0);

    let mut export = PdfExport::new();
    export.add_font(FontId(1), &latin).unwrap();
    export.add_font(FontId(2), &deva).unwrap();
    let list = DisplayList {
        items: vec![
            Item::Glyphs {
                origin: Point { x: 20.0, y: 100.0 },
                size: 24.0,
                color: Color(0x000000FF),
                glyphs: vec![space],
            },
            Item::Glyphs {
                origin: Point { x: 20.0, y: 140.0 },
                size: 24.0,
                color: Color(0x000000FF),
                glyphs,
            },
        ],
    };
    let spans = [TextSpan::new(0..1, "X"), TextSpan::new(1..7, "नमस्ते")];
    export.add_page(300.0, 200.0, 1.0, &list, &spans).unwrap();
    let pdf = check_pdf(&export.finish().unwrap());
    let content = content_stream(&pdf);
    // No reader has to know about /ActualText.
    assert!(!content.contains("ActualText"), "{content}");

    // Both fonts embedded, with identity encoding and the right resource names.
    let type0s = pdf.objects_with_text("/Subtype /Type0");
    assert_eq!(type0s.len(), 2);
    let page = support::body_text(pdf.pages()[0]);
    assert!(page.contains("/F1 "), "{page}");
    assert!(page.contains("/F2 "), "{page}");

    let latin_x = gid(&latin, 'X');
    let latex_type0 = type0s
        .iter()
        .find(|object| support::body_text(object).contains("+Carlito-Regular"))
        .unwrap();
    let (cmap_ref, _) = extract_ref(&support::body_text(latex_type0), "/ToUnicode ").unwrap();
    let cmap = pdf.inflated_text(cmap_ref);
    assert!(cmap.contains(&format!("<{latin_x:04X}> <0058>")), "{cmap}");
    let deva_type0 = type0s
        .iter()
        .find(|object| support::body_text(object).contains("+NotoSansDevanagari"))
        .unwrap();
    let (cmap_ref, _) = extract_ref(&support::body_text(deva_type0), "/ToUnicode ").unwrap();
    let cmap = pdf.inflated_text(cmap_ref);
    // The signs lie on the letters, so the word became one glyph, which has a
    // number after those of the font.
    let hex: String = word.iter().map(|&c| format!("{:04X}", c as u32)).collect();
    assert!(cmap.contains(&format!("> <{hex}>")), "{cmap}");
    assert_eq!(cmap.matches(&hex[..4]).count(), 1, "{cmap}");
}

#[test]
fn info_title_handles_ascii_and_unicode() {
    let mut export = PdfExport::new();
    export.set_title("Exam नमस्ते");
    export
        .add_page(100.0, 100.0, 1.0, &DisplayList::default(), &[])
        .unwrap();
    let pdf = check_pdf(&export.finish().unwrap());
    let info = pdf.info.expect("/Info must be present");
    let body = support::body_text(pdf.object(info));
    assert!(body.contains("/Producer (Nexis)"), "{body}");
    // UTF-16BE with BOM: "Exam " + U+0928 U+092E U+0938 U+094D U+0924 U+0947.
    assert!(
        body.contains("/Title <FEFF004500780061006D00200928092E0938094D09240947>"),
        "{body}"
    );

    let mut ascii = PdfExport::new();
    ascii.set_title("Plain title");
    ascii
        .add_page(100.0, 100.0, 1.0, &DisplayList::default(), &[])
        .unwrap();
    let pdf = check_pdf(&ascii.finish().unwrap());
    let info = pdf.info.unwrap();
    let body = pdf.object(info).body.clone();
    // ASCII title is a literal string; decode it independently.
    let start = body.windows(7).position(|w| w == b"/Title ").unwrap() + 7;
    let end = start + body[start..].iter().position(|&b| b == b')').unwrap() + 1;
    assert_eq!(decode_literal_string(&body[start..end]), b"Plain title");
}

#[test]
fn rejects_bad_inputs_without_panicking() {
    let latin = load_font("Carlito-Regular.ttf");
    let valid_glyph = gid(&latin, 'A');

    for bad in [b"".as_slice(), b"not a font", b"\x00\x01\x02\x03"] {
        let mut export = PdfExport::new();
        assert!(matches!(
            export.add_font(FontId(1), bad),
            Err(Error::InvalidFont(_))
        ));
    }

    let mut export = PdfExport::new();
    export.add_font(FontId(1), &latin).unwrap();
    assert_eq!(
        export.add_font(FontId(1), &latin),
        Err(Error::DuplicateFont(FontId(1)))
    );

    let list = |item| DisplayList { items: vec![item] };
    let glyph_item = |font: FontId, id: u32, x: f32, y: f32| {
        list(Item::Glyphs {
            origin: Point { x: 0.0, y: 0.0 },
            size: 12.0,
            color: Color(0xFF000000),
            glyphs: vec![glyph(font, id, x, y)],
        })
    };

    // Unknown font.
    assert_eq!(
        export.add_page(100.0, 100.0, 1.0, &glyph_item(FontId(9), 0, 0.0, 0.0), &[]),
        Err(Error::UnknownFont(FontId(9)))
    );
    // Glyph past the font's glyph count.
    let too_big = glyph_item(FontId(1), u32::MAX, 0.0, 0.0);
    assert!(matches!(
        export.add_page(100.0, 100.0, 1.0, &too_big, &[]),
        Err(Error::GlyphOutOfRange { .. })
    ));
    // Glyph id larger than 0xFFFF even if cmap-like counts say otherwise.
    let above_u16 = glyph_item(FontId(1), 70_000, 0.0, 0.0);
    assert!(matches!(
        export.add_page(100.0, 100.0, 1.0, &above_u16, &[]),
        Err(Error::GlyphOutOfRange { .. })
    ));
    // Non-finite coordinates and sizes.
    let nan_rect = list(Item::Rect {
        rect: Rect {
            x: f32::NAN,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        },
        color: Color(0xFF000000),
    });
    assert_eq!(
        export.add_page(100.0, 100.0, 1.0, &nan_rect, &[]),
        Err(Error::NonFiniteCoordinate("rectangle x"))
    );
    let inf_line = list(Item::Line {
        from: Point { x: 0.0, y: 0.0 },
        to: Point {
            x: f32::INFINITY,
            y: 0.0,
        },
        width: 1.0,
        color: Color(0xFF000000),
    });
    assert_eq!(
        export.add_page(100.0, 100.0, 1.0, &inf_line, &[]),
        Err(Error::NonFiniteCoordinate("line end x"))
    );
    let bad_glyph = glyph_item(FontId(1), valid_glyph, f32::NEG_INFINITY, 0.0);
    assert_eq!(
        export.add_page(100.0, 100.0, 1.0, &bad_glyph, &[]),
        Err(Error::NonFiniteCoordinate("glyph x"))
    );
    let bad_size = list(Item::Glyphs {
        origin: Point { x: 0.0, y: 0.0 },
        size: f32::NAN,
        color: Color(0xFF000000),
        glyphs: vec![glyph(FontId(1), valid_glyph, 0.0, 0.0)],
    });
    assert!(matches!(
        export.add_page(100.0, 100.0, 1.0, &bad_size, &[]),
        Err(Error::NonFiniteCoordinate(_))
    ));
    // Negative geometry and zero size.
    let negative = list(Item::Rect {
        rect: Rect {
            x: 0.0,
            y: 0.0,
            w: -1.0,
            h: 1.0,
        },
        color: Color(0xFF000000),
    });
    assert!(matches!(
        export.add_page(100.0, 100.0, 1.0, &negative, &[]),
        Err(Error::InvalidGeometry(_))
    ));
    let zero_size = list(Item::Glyphs {
        origin: Point { x: 0.0, y: 0.0 },
        size: 0.0,
        color: Color(0xFF000000),
        glyphs: vec![],
    });
    assert!(matches!(
        export.add_page(100.0, 100.0, 1.0, &zero_size, &[]),
        Err(Error::InvalidGeometry(_))
    ));
    // Page size and scale validation.
    let empty = DisplayList::default();
    assert_eq!(
        export.add_page(0.0, 100.0, 1.0, &empty, &[]),
        Err(Error::InvalidPageSize)
    );
    assert_eq!(
        export.add_page(100.0, 100.0, 0.0, &empty, &[]),
        Err(Error::InvalidScale)
    );
    assert_eq!(
        export.add_page(f32::NAN, 100.0, 1.0, &empty, &[]),
        Err(Error::NonFiniteCoordinate("page width"))
    );
    // Text span validation.
    let two = list(Item::Glyphs {
        origin: Point { x: 0.0, y: 0.0 },
        size: 12.0,
        color: Color(0xFF000000),
        glyphs: vec![
            glyph(FontId(1), valid_glyph, 0.0, 0.0),
            glyph(FontId(1), valid_glyph, 8.0, 0.0),
        ],
    });
    assert!(matches!(
        export.add_page(100.0, 100.0, 1.0, &two, &[TextSpan::new(0..3, "ab")]),
        Err(Error::InvalidTextSpan(_))
    ));
    assert!(matches!(
        export.add_page(
            100.0,
            100.0,
            1.0,
            &two,
            &[TextSpan::new(support::range(1, 0), "ab")]
        ),
        Err(Error::InvalidTextSpan(_))
    ));
    assert!(matches!(
        export.add_page(
            100.0,
            100.0,
            1.0,
            &two,
            &[TextSpan::new(0..2, "ab"), TextSpan::new(1..2, "b")]
        ),
        Err(Error::InvalidTextSpan(_))
    ));

    // Failed add_page calls must not leave a partial page behind.
    let pdf = check_pdf(&export.finish().unwrap());
    assert!(pdf.pages().is_empty());
}

#[test]
fn writes_sample_pdf_with_english_and_devanagari() {
    let latin = load_font("Carlito-Regular.ttf");
    let deva = load_font("NotoSansDevanagari-Regular.ttf");

    let hello = "Hello";
    let latin_glyphs: Vec<Glyph> = hello
        .chars()
        .enumerate()
        .map(|(index, ch)| {
            let advance = 16.0 + index as f32 * 16.0;
            glyph(FontId(1), gid(&latin, ch), advance, 0.0)
        })
        .collect();
    let latin_spans: Vec<TextSpan> = hello
        .chars()
        .enumerate()
        .map(|(index, ch)| TextSpan::new(index..index + 1, ch.to_string()))
        .collect();

    let word = "नमस्ते";
    let deva_glyphs: Vec<Glyph> = word
        .chars()
        .enumerate()
        .map(|(index, ch)| glyph(FontId(2), gid(&deva, ch), index as f32 * 24.0, 0.0))
        .collect();
    let mut spans = latin_spans;
    spans.push(TextSpan::new(
        hello.chars().count()..hello.chars().count() + word.chars().count(),
        word,
    ));

    let list = DisplayList {
        items: vec![
            Item::Rect {
                rect: Rect {
                    x: 36.0,
                    y: 36.0,
                    w: 540.0,
                    h: 70.0,
                },
                color: Color(0xF2F2F2FF),
            },
            Item::Line {
                from: Point { x: 36.0, y: 106.0 },
                to: Point { x: 576.0, y: 106.0 },
                width: 0.75,
                color: Color(0x336699FF),
            },
            Item::Glyphs {
                origin: Point { x: 48.0, y: 78.0 },
                size: 28.0,
                color: Color(0x1A1A1AFF),
                glyphs: latin_glyphs,
            },
            Item::Glyphs {
                origin: Point { x: 48.0, y: 170.0 },
                size: 28.0,
                color: Color(0x1A1A1AFF),
                glyphs: deva_glyphs,
            },
            Item::Rect {
                rect: Rect {
                    x: 48.0,
                    y: 210.0,
                    w: 120.0,
                    h: 24.0,
                },
                color: Color(0xCC333380),
            },
        ],
    };

    let mut export = PdfExport::new();
    export.add_font(FontId(1), &latin).unwrap();
    export.add_font(FontId(2), &deva).unwrap();
    export.set_title("Sample — नमस्ते");
    export.add_page(612.0, 792.0, 1.0, &list, &spans).unwrap();
    let bytes = export.finish().unwrap();
    check_pdf(&bytes);

    let out = root().join("target/pdf-sample/sample.pdf");
    fs::create_dir_all(out.parent().unwrap()).unwrap();
    fs::write(&out, &bytes).unwrap();
    let written = fs::read(&out).unwrap();
    assert_eq!(written, bytes);
    assert!(out.exists());
}

/// One 100 by 100 point page holding `items`, a pixel being a point.
fn page_of(export: &mut PdfExport, items: Vec<Item>) -> CheckedPdf {
    let list = DisplayList { items };
    export.add_page(100.0, 100.0, 1.0, &list, &[]).unwrap();
    check_pdf(&export.finish().unwrap())
}

#[test]
fn paths_become_path_operators() {
    let p = Point::new;
    let cmds = vec![
        PathCmd::MoveTo(p(0.0, 0.0)),
        PathCmd::LineTo(p(10.0, 0.0)),
        PathCmd::QuadTo(p(13.0, 3.0), p(10.0, 6.0)),
        PathCmd::CubicTo(p(1.0, 2.0), p(3.0, 4.0), p(5.0, 6.0)),
        PathCmd::Close,
    ];
    let shape = "0 100 m\n10 100 l\n12 98 12 96 10 94 c\n1 98 3 96 5 94 c\nh\n";
    let path = |stroke| Item::Path {
        cmds: cmds.clone(),
        color: Color(0xFF00_00FF),
        stroke,
    };
    let content = content_stream(&page_of(
        &mut PdfExport::new(),
        vec![path(None), path(Some(2.0))],
    ));
    assert_eq!(
        content,
        format!("q\n1 0 0 rg\n{shape}f\nQ\nq\n2 w\n1 0 0 RG\n{shape}S\nQ\n")
    );
}

#[test]
fn turned_items_get_a_matrix() {
    // A quarter turn clockwise about (50, 20) from the top left, which is
    // (50, 80) in the page's own space.
    let items = vec![Item::Rotated {
        center: Point::new(50.0, 20.0),
        degrees: 90.0,
        flip_h: false,
        flip_v: false,
        items: vec![Item::Rect {
            rect: Rect::new(50.0, 10.0, 10.0, 10.0),
            color: Color(0x0000_00FF),
        }],
    }];
    let content = content_stream(&page_of(&mut PdfExport::new(), items));
    // (x, y) goes to (50 + (y - 80), 80 - (x - 50)).
    assert_eq!(
        content,
        "q\n0 -1 1 0 -30 130 cm\nq\n0 0 0 rg\n50 80 10 10 re\nf\nQ\nQ\n"
    );
}

#[test]
fn text_inside_turned_items_counts_for_spans() {
    let data = load_font("Carlito-Regular.ttf");
    let run = |ch: char| Item::Glyphs {
        origin: Point::new(0.0, 0.0),
        size: 10.0,
        color: Color(0xFF),
        glyphs: vec![glyph(FontId(0), gid(&data, ch), 0.0, 0.0)],
    };
    let list = DisplayList {
        items: vec![
            Item::Rotated {
                center: Point::new(0.0, 0.0),
                degrees: 10.0,
                flip_h: true,
                flip_v: false,
                items: vec![run('A')],
            },
            run('B'),
        ],
    };
    let mut export = PdfExport::new();
    export.add_font(FontId(0), &data).unwrap();
    let spans = [TextSpan::new(0..1, "x"), TextSpan::new(1..2, "y")];
    export.add_page(100.0, 100.0, 1.0, &list, &spans).unwrap();
    let pdf = check_pdf(&export.finish().unwrap());
    let type0 = support::body_text(find_type0(&pdf));
    let map = pdf.inflated_text(extract_ref(&type0, "/ToUnicode ").unwrap().0);
    assert!(map.contains(&format!("<{:04X}> <0078>", gid(&data, 'A'))));
    assert!(map.contains(&format!("<{:04X}> <0079>", gid(&data, 'B'))));
}

#[test]
fn slanted_fonts_lean_in_the_text_matrix() {
    let data = load_font("Carlito-Regular.ttf");
    let mut export = PdfExport::new();
    export.add_slanted_font(FontId(0), &data, 0.25).unwrap();
    let items = vec![Item::Glyphs {
        origin: Point::new(10.0, 40.0),
        size: 12.0,
        color: Color(0xFF),
        glyphs: vec![glyph(FontId(0), gid(&data, 'A'), 0.0, 0.0)],
    }];
    let content = content_stream(&page_of(&mut export, items));
    assert!(content.contains("1 0 0.25 1 10 60 Tm"), "{content}");
}

#[test]
fn glyphs_on_a_baseline_are_one_text_object() {
    let data = load_font("Carlito-Regular.ttf");
    let a = gid(&data, 'A');
    let font = Font::new(data.clone(), 0).unwrap();
    let width = font
        .glyph_metrics()
        .h_advance_exact(GlyphId::new(a))
        .to_f64();
    let em = f64::from(font.metrics().units_per_em);
    let mut export = PdfExport::new();
    export.add_font(FontId(0), &data).unwrap();
    // At size 10 a hundredth of the size is a tenth of a point.
    let advance = (width / em * 10.0) as f32;
    let items = vec![Item::Glyphs {
        origin: Point::new(10.0, 40.0),
        size: 10.0,
        color: Color(0xFF),
        glyphs: vec![
            glyph(FontId(0), a, 0.0, 0.0),
            glyph(FontId(0), a, advance, 0.0),
            glyph(FontId(0), a, 2.0 * advance + 1.0, 0.0),
            glyph(FontId(0), a, 2.0 * advance, -2.0),
            glyph(FontId(0), a, 0.0, -6.0),
        ],
    }];
    let content = content_stream(&page_of(&mut export, items));
    let (start, shown) = (content.find('[').unwrap(), content.find("] TJ").unwrap());
    let gaps: Vec<f64> = content[start + 1..shown]
        .split(&format!("{a:04X}"))
        .map(|n| n.trim_matches(['<', '>']))
        .map(|n| n.parse().unwrap_or(0.0))
        .collect();
    assert_eq!(gaps[..2], [0.0, 0.0]);
    assert!((gaps[2] + 100.0).abs() <= 1.0, "{content}");
    // A sign a little above the line stays in it, what is higher does not.
    let raised = &content[content.find("\n2 Ts\n").expect("no rise")..];
    assert!(
        raised.contains(&format!("<{a:04X}>] TJ\n0 Ts\n")),
        "{content}"
    );
    assert!(content.contains(&format!("1 0 0 1 10 66 Tm\n<{a:04X}> Tj")));
}

#[test]
fn pictures_are_embedded_once_with_their_alpha() {
    let mut export = PdfExport::new();
    let pixels = [255, 0, 0, b'A', 0, 255, 0, b'B'];
    export.add_picture("a", Picture::rgba(2, 1, &pixels).unwrap());
    export.add_picture("unused", Picture::rgba(2, 1, &pixels).unwrap());
    let image = |media: &str| Item::Image {
        rect: Rect::new(10.0, 10.0, 20.0, 30.0),
        media: media.into(),
    };
    let items = vec![
        image("a"),
        Item::ClippedImage {
            clip: Rect::new(10.0, 10.0, 5.0, 5.0),
            image: Rect::new(0.0, 0.0, 40.0, 40.0),
            media: "a".into(),
        },
        image("missing"),
    ];
    let pdf = page_of(&mut export, items);
    assert_eq!(
        content_stream(&pdf),
        "q\n20 0 0 30 10 60 cm\n/Im0 Do\nQ\n\
         q\n10 85 5 5 re\nW n\n40 0 0 40 0 60 cm\n/Im0 Do\nQ\n\
         q\n0.8471 0.8471 0.8471 rg\n10 60 20 30 re\nf\nQ\n"
    );
    // The picture and its mask, nothing for the unused one.
    assert_eq!(pdf.objects_with_text("/Subtype /Image").len(), 2);
    let masked = pdf.objects_with_text("/SMask ");
    assert_eq!(masked.len(), 1);
    let text = support::body_text(masked[0]);
    let mask = extract_ref(&text, "/SMask ").unwrap().0;
    assert_eq!(pdf.inflated_text(mask), "AB");
}

/// A name that comes later and sorts earlier must not move the others.
#[test]
fn each_page_shows_its_own_picture() {
    let mut export = PdfExport::new();
    for (media, width) in [("b", 3), ("a", 5), ("c", 7), ("b", 3)] {
        let pixels = vec![255; width as usize * 4];
        export.add_picture(media, Picture::rgba(width, 1, &pixels).unwrap());
        let items = vec![Item::Image {
            rect: Rect::new(0.0, 0.0, 10.0, 10.0),
            media: media.into(),
        }];
        let list = DisplayList { items };
        export.add_page(100.0, 100.0, 1.0, &list, &[]).unwrap();
    }
    let pdf = check_pdf(&export.finish().unwrap());
    let widths = pdf.pages().into_iter().map(|page| {
        let page = support::body_text(page);
        let content = pdf.inflated_text(extract_ref(&page, "/Contents ").unwrap().0);
        let start = content.find("/Im").unwrap();
        let name = content[start..].split_whitespace().next().unwrap();
        let picture = extract_ref(&page, &format!("{name} ")).unwrap().0;
        extract_int(&support::body_text(pdf.object(picture)), "/Width ").unwrap()
    });
    assert_eq!(widths.collect::<Vec<_>>(), [3, 5, 7, 3]);
}

#[test]
fn jpegs_are_stored_as_they_are() {
    let jpeg = |marker: u8, components: u8| {
        let mut b = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 1, 2, 0xFF, 0xFF, marker];
        b.extend_from_slice(&[0, 8, 8, 0, 5, 0, 7, components, 0xFF, 0xD9]);
        b
    };
    let mut export = PdfExport::new();
    let bytes = jpeg(0xC2, 3);
    export.add_picture("j", Picture::jpeg(&bytes).unwrap());
    let list = DisplayList {
        items: vec![Item::Image {
            rect: Rect::new(0.0, 0.0, 7.0, 5.0),
            media: "j".into(),
        }],
    };
    export.add_page(10.0, 10.0, 1.0, &list, &[]).unwrap();
    let file = export.finish().unwrap();
    assert!(support::find(&file, &bytes).is_some());
    let head = b"/Filter /DCTDecode";
    assert!(support::find(&file, head).is_some());
    assert!(support::find(&file, b"/Width 7 /Height 5 ").is_some());
    // CMYK, lossless, cut short, not a JPEG.
    assert_eq!(Picture::jpeg(&jpeg(0xC0, 4)), None);
    assert_eq!(Picture::jpeg(&jpeg(0xC3, 3)), None);
    assert_eq!(Picture::jpeg(&bytes[..14]), None);
    assert_eq!(Picture::jpeg(b"\x89PNG"), None);
    assert_eq!(Picture::rgba(2, 2, &[0; 15]), None);
    assert_eq!(Picture::rgba(0, 0, &[]), None);
}

fn glyph_item_strategy() -> impl Strategy<Value = Item> {
    (
        -100.0f32..800.0,
        -100.0f32..800.0,
        1.0f32..72.0,
        any::<u32>(),
        prop::collection::vec((0u8..2, 0u32..40, -50.0f32..50.0, -50.0f32..50.0), 0..6),
    )
        .prop_map(|(ox, oy, size, color, glyphs)| Item::Glyphs {
            origin: Point { x: ox, y: oy },
            size,
            color: Color(color),
            glyphs: glyphs
                .into_iter()
                .map(|(font, id, x, y)| glyph(FontId(u32::from(font)), id, x, y))
                .collect(),
        })
}

fn item_strategy() -> impl Strategy<Value = Item> {
    prop_oneof![
        (
            -100.0f32..800.0,
            -100.0f32..800.0,
            0.0f32..400.0,
            0.0f32..400.0,
            any::<u32>()
        )
            .prop_map(|(x, y, w, h, color)| Item::Rect {
                rect: Rect { x, y, w, h },
                color: Color(color),
            }),
        (
            -100.0f32..800.0,
            -100.0f32..800.0,
            -100.0f32..800.0,
            -100.0f32..800.0,
            0.0f32..20.0,
            any::<u32>()
        )
            .prop_map(|(x1, y1, x2, y2, width, color)| Item::Line {
                from: Point { x: x1, y: y1 },
                to: Point { x: x2, y: y2 },
                width,
                color: Color(color),
            }),
        glyph_item_strategy(),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn random_bytes_never_break_the_jpeg_reader(
        tail in proptest::collection::vec(any::<u8>(), 0..200)
    ) {
        let _ = Picture::jpeg(&tail);
        let mut bytes = vec![0xFF, 0xD8, 0xFF];
        bytes.extend(tail);
        let _ = Picture::jpeg(&bytes);
    }

    #[test]
    fn random_display_lists_produce_valid_pdfs(items in prop::collection::vec(item_strategy(), 0..6)) {
        let latin = load_font("Carlito-Regular.ttf");
        let deva = load_font("NotoSansDevanagari-Regular.ttf");
        let total_glyphs: usize = items.iter().map(|item| match item {
            Item::Glyphs { glyphs, .. } => glyphs.len(),
            _ => 0,
        }).sum();
        let mut export = PdfExport::new();
        export.add_font(FontId(0), &latin).unwrap();
        export.add_font(FontId(1), &deva).unwrap();
        let list = DisplayList { items };
        // One optional span over a random slice, plus a second disjoint span.
        let span_len = (1 + (total_glyphs % 3)).min(total_glyphs);
        let spans: Vec<TextSpan> = if total_glyphs > 0 {
            let text: String = "abc".chars().take(span_len).collect();
            vec![TextSpan::new(0..span_len, text)]
        } else {
            vec![]
        };
        export.add_page(595.0, 842.0, 1.0, &list, &spans).unwrap();
        let bytes = export.finish().unwrap();
        let pdf = check_pdf(&bytes);
        prop_assert_eq!(pdf.pages().len(), 1);

        // q/Q, BT/ET and BDC/EMC nest properly and close.
        let mut open: Vec<&str> = Vec::new();
        let content = content_stream(&pdf);
        for line in content.lines() {
            let operator = line.rsplit(' ').next().unwrap_or("");
            match operator {
                "q" | "BT" | "BDC" => open.push(operator),
                "Q" | "ET" | "EMC" => {
                    let expected = match operator { "Q" => "q", "ET" => "BT", _ => "BDC" };
                    prop_assert_eq!(open.pop(), Some(expected), "unbalanced {}", operator);
                }
                _ => {}
            }
        }
        prop_assert!(open.is_empty(), "left open: {:?}", open);
    }
}
