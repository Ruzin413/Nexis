//! Font embedding and text extraction data, checked with a small sfnt reader
//! written from the OpenType specification rather than with the writer's code.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use ed_pdf::{Error, PdfExport, TextSpan};
use ed_render::{Color, DisplayList, FontId, Glyph, Item, Point};
use skrifa::Font;
use support::{CheckedPdf, check_pdf, extract_int, extract_ref};

fn load_font(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/fonts")
        .join(name);
    fs::read(path).expect("test font must exist")
}

fn gid(font_data: &[u8], ch: char) -> u32 {
    Font::new(font_data.to_vec(), 0)
        .expect("font parses")
        .charmap()
        .map_unicode(ch as u32)
        .unwrap_or_else(|| panic!("font has no glyph for {ch:?}"))
        .to_u32()
}

fn u16_at(data: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([data[at], data[at + 1]])
}

fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

/// Table tag to (offset, length) for the font whose directory is at `dir`.
fn tables_at(data: &[u8], dir: usize) -> BTreeMap<[u8; 4], (usize, usize)> {
    let count = usize::from(u16_at(data, dir + 4));
    (0..count)
        .map(|index| {
            let record = dir + 12 + index * 16;
            let tag = [
                data[record],
                data[record + 1],
                data[record + 2],
                data[record + 3],
            ];
            (
                tag,
                (
                    u32_at(data, record + 8) as usize,
                    u32_at(data, record + 12) as usize,
                ),
            )
        })
        .collect()
}

fn table<'a>(data: &'a [u8], tag: &[u8; 4]) -> &'a [u8] {
    let (offset, length) = tables_at(data, 0)[tag];
    &data[offset..offset + length]
}

/// The outline bytes of every glyph, from `loca` and `glyf`.
fn glyph_outlines(data: &[u8]) -> Vec<Vec<u8>> {
    let long = u16_at(table(data, b"head"), 50) == 1;
    let count = usize::from(u16_at(table(data, b"maxp"), 4));
    let loca = table(data, b"loca");
    let glyf = table(data, b"glyf");
    let offset = |index: usize| {
        if long {
            u32_at(loca, index * 4) as usize
        } else {
            usize::from(u16_at(loca, index * 2)) * 2
        }
    };
    (0..count)
        .map(|index| glyf[offset(index)..offset(index + 1)].to_vec())
        .collect()
}

/// The glyphs a composite glyph is built from, or none for a simple glyph.
fn components(outline: &[u8]) -> Vec<usize> {
    if outline.len() < 10 || (u16_at(outline, 0) as i16) >= 0 {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut at = 10;
    loop {
        let flags = u16_at(outline, at);
        found.push(usize::from(u16_at(outline, at + 2)));
        at += 4 + if flags & 0x0001 != 0 { 4 } else { 2 };
        at += if flags & 0x0008 != 0 {
            2
        } else if flags & 0x0040 != 0 {
            4
        } else if flags & 0x0080 != 0 {
            8
        } else {
            0
        };
        if flags & 0x0020 == 0 {
            return found;
        }
    }
}

fn with_fs_type(font: &[u8], fs_type: u16) -> Vec<u8> {
    let (offset, _) = tables_at(font, 0)[b"OS/2"];
    let mut patched = font.to_vec();
    patched[offset + 8..offset + 10].copy_from_slice(&fs_type.to_be_bytes());
    patched
}

/// Wraps a single font in a TrueType collection header.
fn as_collection(font: &[u8]) -> Vec<u8> {
    const HEADER: usize = 16;
    let mut out = Vec::new();
    out.extend_from_slice(b"ttcf");
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&1u32.to_be_bytes());
    out.extend_from_slice(&(HEADER as u32).to_be_bytes());
    let mut shifted = font.to_vec();
    let count = usize::from(u16_at(font, 4));
    for index in 0..count {
        let at = 12 + index * 16 + 8;
        let offset = u32_at(font, at) + HEADER as u32;
        shifted[at..at + 4].copy_from_slice(&offset.to_be_bytes());
    }
    out.extend_from_slice(&shifted);
    out
}

fn glyph(font: FontId, id: u32, x: f32) -> Glyph {
    Glyph {
        font,
        id,
        x,
        y: 0.0,
    }
}

fn one_line(glyphs: Vec<Glyph>) -> DisplayList {
    DisplayList {
        items: vec![Item::Glyphs {
            origin: Point { x: 20.0, y: 50.0 },
            size: 12.0,
            color: Color(0x000000FF),
            glyphs,
        }],
    }
}

fn export_one_page(font_data: &[u8], glyphs: Vec<Glyph>, spans: &[TextSpan]) -> CheckedPdf {
    let mut export = PdfExport::new();
    export
        .add_font(FontId(1), font_data)
        .expect("font is accepted");
    export
        .add_page(300.0, 100.0, 1.0, &one_line(glyphs), spans)
        .expect("page");
    check_pdf(&export.finish().expect("finish"))
}

fn type0_body(pdf: &CheckedPdf) -> String {
    let found = pdf.objects_with_text("/Subtype /Type0");
    assert_eq!(found.len(), 1);
    support::body_text(found[0])
}

fn to_unicode(pdf: &CheckedPdf) -> String {
    let (number, _) = extract_ref(&type0_body(pdf), "/ToUnicode ").expect("ToUnicode");
    pdf.inflated_text(number)
}

fn descriptor(pdf: &CheckedPdf) -> String {
    let found = pdf.objects_with_text("/Type /FontDescriptor");
    assert_eq!(found.len(), 1);
    support::body_text(found[0])
}

fn embedded_program(pdf: &CheckedPdf) -> Vec<u8> {
    let (number, _) = extract_ref(&descriptor(pdf), "/FontFile2 ").expect("FontFile2");
    pdf.stream(number).inflated.clone()
}

fn content(pdf: &CheckedPdf) -> String {
    let (number, _) =
        extract_ref(&support::body_text(pdf.pages()[0]), "/Contents ").expect("Contents");
    pdf.inflated_text(number)
}

#[test]
fn the_trailer_carries_a_file_identifier() {
    let mut first = PdfExport::new();
    first
        .add_page(100.0, 100.0, 1.0, &DisplayList::default(), &[])
        .unwrap();
    let mut second = PdfExport::new();
    second
        .add_page(200.0, 100.0, 1.0, &DisplayList::default(), &[])
        .unwrap();

    let ids: Vec<String> = [first.finish().unwrap(), second.finish().unwrap()]
        .iter()
        .map(|bytes| {
            check_pdf(bytes);
            let text = String::from_utf8_lossy(bytes).into_owned();
            let trailer = &text[text.rfind("trailer").expect("trailer")..];
            let start = trailer.find("/ID [<").expect("trailer has /ID") + "/ID [<".len();
            let first_end = start + trailer[start..].find('>').unwrap();
            let id = &trailer[start..first_end];
            assert_eq!(id.len(), 32, "16 bytes as hex: {id}");
            assert!(id.chars().all(|c| c.is_ascii_hexdigit()));
            assert!(
                trailer[first_end..].starts_with(&format!("> <{id}>]")),
                "a new file has two equal parts: {trailer}"
            );
            id.to_string()
        })
        .collect();
    assert_ne!(ids[0], ids[1], "different files get different identifiers");
}

#[test]
fn fonts_whose_licence_forbids_embedding_are_refused() {
    let latin = load_font("Carlito-Regular.ttf");
    for refused in [0x0002u16, 0x0200, 0x0204] {
        let mut export = PdfExport::new();
        match export.add_font(FontId(1), &with_fs_type(&latin, refused)) {
            Err(Error::EmbeddingNotAllowed(message)) => {
                assert!(!message.is_empty());
            }
            other => panic!("fsType {refused:#06x} gave {other:?}"),
        }
    }
    // Preview & print, editable, and restricted combined with a less
    // restrictive bit all allow embedding.
    for allowed in [0x0000u16, 0x0004, 0x0008, 0x000A, 0x0100] {
        let mut export = PdfExport::new();
        export
            .add_font(FontId(1), &with_fs_type(&latin, allowed))
            .unwrap_or_else(|error| panic!("fsType {allowed:#06x} gave {error}"));
    }
}

#[test]
fn text_without_a_span_still_extracts() {
    let latin = load_font("Carlito-Regular.ttf");
    let h = gid(&latin, 'H');
    let i = gid(&latin, 'i');
    let space = gid(&latin, ' ');
    let pdf = export_one_page(
        &latin,
        vec![
            glyph(FontId(1), h, 0.0),
            glyph(FontId(1), i, 8.0),
            glyph(FontId(1), space, 12.0),
        ],
        &[],
    );
    let cmap = to_unicode(&pdf);
    assert!(cmap.contains(&format!("<{h:04X}> <0048>")), "{cmap}");
    assert!(cmap.contains(&format!("<{i:04X}> <0069>")), "{cmap}");
    assert!(cmap.contains(&format!("<{space:04X}> <0020>")), "{cmap}");
}

#[test]
fn one_glyph_used_for_different_text_keeps_both_texts() {
    let latin = load_font("Carlito-Regular.ttf");
    let a = gid(&latin, 'A');
    // The same glyph stands for "A" once and for "ffi" once.
    let pdf = export_one_page(
        &latin,
        vec![glyph(FontId(1), a, 0.0), glyph(FontId(1), a, 10.0)],
        &[TextSpan::new(0..1, "A"), TextSpan::new(1..2, "ffi")],
    );
    let cmap = to_unicode(&pdf);
    assert!(cmap.contains(&format!("<{a:04X}> <0041>")), "{cmap}");
    // The second text has a code of its own after the last glyph, which a map
    // leads back to the glyph.
    let code = Font::new(latin.clone(), 0).unwrap().metrics().num_glyphs;
    assert!(
        cmap.contains(&format!("<{code:04X}> <006600660069>")),
        "{cmap}"
    );
    let shown = content(&pdf);
    assert!(shown.contains(&format!("<{a:04X}")), "{shown}");
    assert!(shown.contains(&format!("<{code:04X}>")), "{shown}");
    let cid_font = pdf.objects_with_text("/CIDToGIDMap ")[0];
    let map = extract_ref(&support::body_text(cid_font), "/CIDToGIDMap ").unwrap();
    let map = &pdf.stream(map.0).inflated;
    let glyph_of = |code: u32| u32::from(u16_at(map, code as usize * 2));
    assert_eq!((glyph_of(a), glyph_of(code)), (a, a));
}

#[test]
fn one_glyph_for_several_characters_maps_to_all_of_them() {
    let latin = load_font("Carlito-Regular.ttf");
    let a = gid(&latin, 'A');
    let pdf = export_one_page(
        &latin,
        vec![glyph(FontId(1), a, 0.0)],
        &[TextSpan::new(0..1, "ffi\u{1F600}")],
    );
    let cmap = to_unicode(&pdf);
    assert!(
        cmap.contains(&format!("<{a:04X}> <006600660069D83DDE00>")),
        "characters beyond the BMP are surrogate pairs: {cmap}"
    );
}

#[test]
fn text_too_long_for_a_cmap_entry_uses_actual_text() {
    let latin = load_font("Carlito-Regular.ttf");
    let a = gid(&latin, 'A');
    let long = "w".repeat(300);
    let pdf = export_one_page(
        &latin,
        vec![glyph(FontId(1), a, 0.0)],
        &[TextSpan::new(0..1, long.clone())],
    );
    let cmap = to_unicode(&pdf);
    assert!(!cmap.contains("0077007700770077"), "{cmap}");
    let expected = format!("/ActualText <FEFF{}>", "0077".repeat(300));
    assert!(content(&pdf).contains(&expected));
}

#[test]
fn to_unicode_blocks_hold_at_most_one_hundred_entries() {
    let latin = load_font("Carlito-Regular.ttf");
    let glyphs: Vec<Glyph> = (1..=150)
        .map(|index| glyph(FontId(1), index, index as f32))
        .collect();
    let spans: Vec<TextSpan> = (0..150)
        .map(|index| {
            TextSpan::new(
                index..index + 1,
                char::from_u32(0x4E00 + index as u32).unwrap().to_string(),
            )
        })
        .collect();
    let cmap = to_unicode(&export_one_page(&latin, glyphs, &spans));
    let blocks: Vec<&str> = cmap
        .lines()
        .filter(|line| line.ends_with("beginbfchar"))
        .collect();
    assert_eq!(blocks, ["100 beginbfchar", "50 beginbfchar"]);
    assert_eq!(cmap.matches("endbfchar").count(), 2);
    assert!(cmap.contains("<0001> <4E00>"), "{cmap}");
    assert!(cmap.contains("<0096> <4E95>"), "{cmap}");
}

#[test]
fn the_descriptor_marks_the_font_symbolic() {
    let deva = load_font("NotoSansDevanagari-Regular.ttf");
    let na = gid(&deva, 'न');
    let pdf = export_one_page(&deva, vec![glyph(FontId(1), na, 0.0)], &[]);
    let flags = extract_int(&descriptor(&pdf), "/Flags ").expect("Flags");
    assert_eq!(flags & 4, 4, "glyphs outside the standard Latin set");
    assert_eq!(flags & 32, 0, "Symbolic and Nonsymbolic are exclusive");
}

#[test]
fn the_embedded_font_is_a_subset_that_keeps_glyph_numbers() {
    let latin = load_font("Carlito-Regular.ttf");
    let original = glyph_outlines(&latin);
    let composite = "ÄÖÜÅÉÑçé"
        .chars()
        .map(|ch| gid(&latin, ch) as usize)
        .find(|&index| !components(&original[index]).is_empty())
        .expect("Carlito has composite accented letters");
    let parts = components(&original[composite]);
    let a = gid(&latin, 'A') as usize;
    let z = gid(&latin, 'Z') as usize;
    assert!(!parts.contains(&z));

    let pdf = export_one_page(
        &latin,
        vec![
            glyph(FontId(1), a as u32, 0.0),
            glyph(FontId(1), composite as u32, 10.0),
        ],
        &[],
    );
    let program = embedded_program(&pdf);
    assert_eq!(u32_at(&program, 0), 0x0001_0000);
    assert!(
        program.len() < latin.len() / 4,
        "{} bytes of {}",
        program.len(),
        latin.len()
    );

    let subset = glyph_outlines(&program);
    assert_eq!(subset.len(), original.len(), "glyph numbers are kept");
    for kept in [0, a, composite].into_iter().chain(parts.iter().copied()) {
        assert_eq!(subset[kept], original[kept], "glyph {kept} is intact");
    }
    assert!(!original[z].is_empty());
    assert!(subset[z].is_empty(), "unused glyph Z is dropped");
    assert_eq!(table(&program, b"hmtx"), table(&latin, b"hmtx"));
    assert!(!tables_at(&program, 0).contains_key(b"GPOS"));

    // Every table checksum and the whole-font checksum hold.
    for (tag, (offset, length)) in tables_at(&program, 0) {
        let padded = (length + 3) & !3;
        let mut bytes = program[offset..offset + padded.min(program.len() - offset)].to_vec();
        bytes.resize(padded, 0);
        if &tag == b"head" {
            bytes[8..12].fill(0);
        }
        let sum = bytes
            .chunks(4)
            .fold(0u32, |sum, word| sum.wrapping_add(u32_at(word, 0)));
        let record = (0..usize::from(u16_at(&program, 4)))
            .map(|index| 12 + index * 16)
            .find(|&at| program[at..at + 4] == tag)
            .unwrap();
        assert_eq!(u32_at(&program, record + 4), sum, "checksum of {tag:?}");
    }
    let mut padded = program.clone();
    padded.resize((program.len() + 3) & !3, 0);
    let total = padded
        .chunks(4)
        .fold(0u32, |sum, word| sum.wrapping_add(u32_at(word, 0)));
    assert_eq!(total, 0xB1B0_AFBA);

    // A subset font's name starts with a six-letter tag.
    let type0 = type0_body(&pdf);
    let start = type0.find("/BaseFont /").unwrap() + "/BaseFont /".len();
    let name = &type0[start..start + 7 + "Carlito-Regular".len()];
    assert!(name[..6].chars().all(|c| c.is_ascii_uppercase()), "{name}");
    assert_eq!(&name[6..], "+Carlito-Regular");
    assert!(descriptor(&pdf).contains(&format!("/FontName /{name}")));
}

#[test]
fn a_font_that_forbids_subsetting_is_embedded_whole() {
    let latin = with_fs_type(&load_font("Carlito-Regular.ttf"), 0x0100);
    let a = gid(&latin, 'A');
    let z = gid(&latin, 'Z') as usize;
    let pdf = export_one_page(&latin, vec![glyph(FontId(1), a, 0.0)], &[]);
    let program = embedded_program(&pdf);
    assert_eq!(glyph_outlines(&program), glyph_outlines(&latin));
    assert!(!glyph_outlines(&program)[z].is_empty());
    assert!(type0_body(&pdf).contains("/BaseFont /Carlito-Regular"));
}

#[test]
fn a_font_collection_embeds_one_font_program() {
    let latin = load_font("Carlito-Regular.ttf");
    let collection = as_collection(&latin);
    let a = gid(&latin, 'A');
    let pdf = export_one_page(&collection, vec![glyph(FontId(1), a, 0.0)], &[]);
    let program = embedded_program(&pdf);
    assert_eq!(
        u32_at(&program, 0),
        0x0001_0000,
        "FontFile2 must hold one TrueType font, not a collection"
    );
    assert_eq!(
        glyph_outlines(&program)[a as usize],
        glyph_outlines(&latin)[a as usize]
    );
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig {
        cases: 64,
        ..proptest::prelude::ProptestConfig::default()
    })]

    /// Font files are untrusted: random bytes and damaged real fonts must give
    /// an error or a valid PDF, never a panic.
    #[test]
    fn damaged_fonts_never_panic(
        random in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..512),
        damage in proptest::collection::vec(
            (0usize..40_000, proptest::prelude::any::<u8>()),
            1..16,
        ),
    ) {
        let _ = PdfExport::new().add_font(FontId(1), &random);

        let mut font = load_font("Carlito-Regular.ttf");
        for (at, byte) in damage {
            font[at] = byte;
        }
        let mut export = PdfExport::new();
        if export.add_font(FontId(1), &font).is_ok() {
            let glyphs = vec![glyph(FontId(1), 0, 0.0), glyph(FontId(1), 36, 8.0)];
            if export.add_page(100.0, 100.0, 1.0, &one_line(glyphs), &[]).is_ok() {
                check_pdf(&export.finish().expect("finish"));
            }
        }
    }
}
