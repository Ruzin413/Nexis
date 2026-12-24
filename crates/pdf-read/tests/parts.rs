//! Pages taken apart, links and bookmarks.

mod support;

use std::sync::Arc;

use ed_pdf_read::{Document, Goal, PageParts, Renderer};
use ed_render::Item;
use support::{page_with_fonts, pdf};

fn parts(data: Vec<u8>) -> PageParts {
    let document = Arc::new(Document::open(data).unwrap());
    Renderer::new(document).parts(0).unwrap()
}

#[test]
fn text_comes_with_its_looks() {
    let content = "BT /F1 10 Tf 1 0 0 rg 1 0 0 1 20 700 Tm (Red) Tj ET \
        /P <</MCID 7>> BDC BT /F2 12 Tf 0 0 1 rg 1 0 0.3 1 20 650 Tm [(Bl) -500 (ue)] TJ ET EMC \
        /Artifact BMC 0 g BT 2 Tr /F1 8 Tf 20 600 Td (Head) Tj ET EMC \
        /Span <</ActualText (fi)>> BDC BT 0 Tr 20 500 Td (x) Tj (y) Tj ET EMC \
        10 10 100 0.5 re f";
    let fonts = "/F1 << /Type /Font /Subtype /TrueType /BaseFont /ABCDEF+BookAntiqua,Italic >> \
        /F2 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>";
    let parts = parts(page_with_fonts(content, fonts, &[]));
    let texts: Vec<&str> = parts.text.iter().map(|t| t.run.text.as_str()).collect();
    assert_eq!(texts, ["Red", "Blue", "Head", "fi", ""]);
    let [red, blue, head, span, _] = parts.text.as_slice() else {
        panic!("{texts:?}");
    };
    assert_eq!((red.color, red.run.size), ([255, 0, 0], 10.0));
    assert_eq!(red.font.family, "Book Antiqua");
    assert!(red.font.italic && !red.font.bold && !red.made_italic);
    // From the top of the page, which is 792 high.
    let height = f64::from(parts.view.height);
    assert_eq!(red.run.glyphs[0].start, [20.0, height - 700.0]);

    assert_eq!((blue.color, blue.mark), ([0, 0, 255], Some(7)));
    assert!(blue.font.bold && blue.made_italic && !blue.made_bold);
    assert_eq!(blue.font.family, "Arial");
    let gap = blue.run.glyphs[2].start[0] - blue.run.glyphs[1].end[0];
    assert!((gap - 6.0).abs() < 1e-6);

    assert!(head.is_artifact && head.made_bold && head.mark.is_none());
    assert!(!span.is_artifact);
    // Only the line is drawn.
    assert!(matches!(parts.view.list.items[..], [Item::Rect { .. }]));
}

#[test]
fn links_and_bookmarks_lead_to_places() {
    let data = pdf(
        &[
            "<< /Type /Catalog /Pages 2 0 R /Outlines 5 0 R \
              /Names << /Dests << /Kids [8 0 R] >> >> /Dests << /old [4 0 R /Fit] >> >>",
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [ \
              << /Subtype /Link /Rect [1 2 30 40] /A << /S /URI /URI (https://example.org) >> >> \
              << /Subtype /Link /Rect [1 2 30 40] /Dest [4 0 R /XYZ 5 150 null] >> \
              << /Subtype /Link /Rect [1 2 30 40] /A << /S /GoTo /D (two) >> >> \
              << /Subtype /Link /Rect [1 2 30 40] /Dest /old >> \
              << /Subtype /Link /Rect [1 2 30 40] /Dest (nowhere) >> \
              << /Subtype /Text /Rect [1 2 30 40] /Dest /old >> ] >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>",
            "<< /First 6 0 R /Last 6 0 R >>",
            "<< /Title (One) /First 7 0 R /Next 6 0 R /Dest [3 0 R /FitH 90] >>",
            "<< /Title <FEFF0915> /Next 7 0 R >>",
            "<< /Limits [(a) (z)] /Names [(one) [3 0 R /Fit] (two) << /D [4 0 R /FitH 77] >>] >>",
        ],
        "/Root 1 0 R",
    );
    let document = Document::open(data).unwrap();
    let to = |index, x, y| Goal::Page { index, at: [x, y] };
    let goals: Vec<Goal> = document
        .links(0)
        .unwrap()
        .into_iter()
        .map(|l| l.goal)
        .collect();
    assert_eq!(
        goals,
        [
            Goal::Address("https://example.org".into()),
            to(1, Some(5.0), Some(150.0)),
            to(1, None, Some(77.0)),
            to(1, None, None),
        ]
    );
    assert!(document.links(1).unwrap().is_empty());
    let marks = document.bookmarks();
    let titles: Vec<(usize, &str)> = marks.iter().map(|m| (m.depth, m.title.as_str())).collect();
    assert_eq!(titles, [(0, "One"), (1, "क")]);
    assert_eq!(marks[0].goal, Some(to(0, None, Some(90.0))));
}

#[test]
fn figures_are_known_by_their_forms() {
    let form = "<</Type/XObject/Subtype/Form/BBox[0 0 50 40]/Length 57>>\nstream\n\
        0 0 10 10 re f 20 0 10 10 re f 0 20 10 10 re f 3 3 1 1 re \nendstream";
    let bodies = [
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Kids[3 0 R]/Count 1>>",
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Contents 4 0 R\
         /Resources<</XObject<</X 5 0 R>>>>>>",
        "<</Length 45>>\nstream\n0 0 5 5 re f q 2 0 0 1 10 20 cm /X Do Q      \nendstream",
        form,
    ];
    let parts = parts(pdf(&bodies, "/Root 1 0 R"));
    assert_eq!(parts.figures.len(), 1);
    // Twice as wide, and counted from the top of the page.
    assert_eq!(parts.figures[0].area, [10.0, 40.0, 110.0, 80.0]);
    assert_eq!(parts.figures[0].drawn, 3);
}

#[test]
fn what_is_shown_counts_more_than_what_is_said() {
    let content = "/Span <</ActualText (mailto:me@home)>> BDC BT /F1 10 Tf 20 700 Td (me@home) Tj ET EMC \
        /Span <</ActualText (Hopeful novelist: 3)>> BDC BT /F1 10 Tf 20 660 Td (Hopeful nov-) Tj \
        0 -12 Td (elist) Tj ET EMC \
        /Span <</ActualText (phone: )>> BDC BT /F1 10 Tf 20 600 Td (x) Tj ET EMC \
        /Span <</ActualText (\\\\faTrophy : )>> BDC BT /F1 10 Tf 20 500 Td (y) Tj ET EMC";
    let fonts = "/F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>";
    let parts = parts(page_with_fonts(content, fonts, &[]));
    let texts: Vec<&str> = parts.text.iter().map(|t| t.run.text.as_str()).collect();
    assert_eq!(texts, ["me@home", "Hopeful nov-", "elist", "phone: ", ""]);
    let first = &parts.text[0].run;
    assert_eq!(first.glyphs[2].text, 2..3);
}

#[test]
fn transparent_text_is_pale() {
    let form = "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Contents 4 0 R\
         /Resources<</ExtGState<</G<</ca 0.5>>>>/Font<</F1<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>>>>>>>";
    let bodies = [
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Kids[3 0 R]/Count 1>>",
        form,
        "<</Length 45>>\nstream\n/G gs BT /F1 10 Tf 20 50 Td 1 0 0 rg (a) Tj ET\nendstream",
    ];
    let parts = parts(pdf(&bodies, "/Root 1 0 R"));
    assert_eq!(parts.text[0].color, [255, 128, 128]);
}
