//! Times for large files. Run with `--ignored --nocapture`.

mod support;

use std::sync::Arc;
use std::time::Instant;

use ed_pdf_read::{Document, Renderer};
use support::fonts::true_type;
use support::pdf;

/// 300 pages of 50 lines of 80 letters, with an embedded font.
#[test]
#[ignore = "a measurement"]
fn pages_of_text() {
    let font = true_type(&[(3, 1, 65)]);
    let hex: String = font.iter().map(|b| format!("{b:02x}")).collect();
    let line = format!("({}) Tj T* ", "AB".repeat(40));
    let content = format!("BT /F 10 Tf 14 TL 50 800 Td {} ET", line.repeat(50));
    let kids: String = (0..300)
        .map(|index| format!("{} 0 R ", index + 7))
        .collect();
    let mut bodies = vec![
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        format!("<</Type/Pages/Kids[{kids}]/Count 300/MediaBox[0 0 595 842]>>"),
        support::stream("", &content),
        support::stream("/Filter/ASCIIHexDecode", &hex),
        "<</Type/FontDescriptor/FontName/Test/Flags 32/FontFile2 4 0 R>>".to_owned(),
        "<</Type/Font/Subtype/TrueType/BaseFont/Test/FontDescriptor 5 0 R\
         /Encoding/WinAnsiEncoding>>"
            .to_owned(),
    ];
    let page = "<</Type/Page/Parent 2 0 R/Contents 3 0 R/Resources<</Font<</F 6 0 R>>>>>>";
    bodies.extend(std::iter::repeat_n(page.to_owned(), 300));
    let bodies: Vec<&str> = bodies.iter().map(String::as_str).collect();
    let data = pdf(&bodies, "/Root 1 0 R");

    let start = Instant::now();
    let document = Arc::new(Document::open(data).unwrap());
    println!("open: {:?}", start.elapsed());
    for glyph_runs in [false, true] {
        let mut renderer = Renderer::new(document.clone());
        if glyph_runs {
            renderer = renderer.with_glyph_runs(ed_render::FontId(100));
        }
        let start = Instant::now();
        for index in 0..300 {
            assert!(!renderer.page(index, 1.0).unwrap().list.items.is_empty());
        }
        println!(
            "page of 4000 glyphs, runs {glyph_runs}: {:?}",
            start.elapsed() / 300
        );
    }
}

/// A page with a picture of 12 megapixels.
#[test]
#[ignore = "a measurement"]
fn page_with_a_large_picture() {
    let picture = support::stream(
        "/Subtype/Image/Width 4000/Height 3000/BitsPerComponent 8/ColorSpace/DeviceRGB",
        &"abc".repeat(12_000_000),
    );
    for matrix in ["500 0 0 400 50 50", "300 300 -300 300 300 50"] {
        let data = pdf(
            &[
                "<</Type/Catalog/Pages 2 0 R>>",
                "<</Type/Pages/Kids[3 0 R]/Count 1>>",
                "<</Type/Page/MediaBox[0 0 595 842]/Contents 4 0 R\
                 /Resources<</XObject<</I 5 0 R>>>>>>",
                &support::stream("", &format!("{matrix} cm /I Do")),
                &picture,
            ],
            "/Root 1 0 R",
        );
        let mut renderer = Renderer::new(Arc::new(Document::open(data).unwrap()));
        for time in ["first", "again"] {
            let start = Instant::now();
            assert_eq!(renderer.page(0, 1.0).unwrap().pictures.len(), 1);
            println!("large picture {matrix}, {time}: {:?}", start.elapsed());
        }
    }
}

/// Every page of the file that `PDF_FILE` names.
#[test]
#[ignore = "a measurement"]
fn pages_of_a_file() {
    let Ok(path) = std::env::var("PDF_FILE") else {
        return;
    };
    let document = Arc::new(Document::open(std::fs::read(path).unwrap()).unwrap());
    let count = document.page_count();
    let mut renderer = Renderer::new(document);
    let start = Instant::now();
    let (mut items, mut pictures) = (0, 0);
    let mut notes = std::collections::BTreeSet::new();
    for index in 0..count {
        let view = renderer.page(index, 1.0).unwrap();
        items += view.list.items.len();
        pictures += view.pictures.len();
        notes.extend(view.unsupported);
        notes.extend(view.truncated.then_some("truncated"));
    }
    println!(
        "{count} pages, {items} items, {pictures} pictures, {:?} a page, {notes:?}",
        start.elapsed() / count.max(1) as u32
    );
}
