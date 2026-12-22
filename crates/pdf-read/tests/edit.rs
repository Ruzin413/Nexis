//! Changes to files: annotations, form fields, pages, and saving.

mod support;

use std::sync::Arc;

use ed_pdf_read::{
    AnnotationKind, Dict, Document, Error, Field, FieldKind, Limits, Mark, Object, PageView,
    Picture, Rect, Renderer, ShapedLine, Style,
};
use ed_render::{PathCmd, Point};
use proptest::prelude::*;
use support::{pdf, stream};

fn nothing(_: &str) -> Option<ShapedLine> {
    None
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
    Rect { x0, y0, x1, y1 }
}

/// Saves, checks that the original is untouched, and opens the result.
fn reopen(document: &Document, original: &[u8]) -> Document {
    let saved = document.save();
    assert!(saved.starts_with(original));
    assert!(saved.len() > original.len());
    let again = Document::open(saved).unwrap();
    assert_eq!(again.page_count(), document.page_count());
    again
}

fn view(document: &Document, page: usize) -> PageView {
    let view = Renderer::new(Arc::new(document.clone()))
        .page(page, 1.0)
        .unwrap();
    assert!(!view.truncated);
    view
}

/// The colour of a painted pixel, as `rrggbb`.
fn pixel(document: &Document, page: usize, x: usize, y: usize) -> u32 {
    let mut renderer = Renderer::new(Arc::new(document.clone()));
    let view = renderer.page(page, 1.0).unwrap();
    let Picture::Rgba { width, pixels, .. } = renderer.paint(&view) else {
        panic!("not painted");
    };
    let at = (y * width as usize + x) * 4;
    pixels[at..at + 3]
        .iter()
        .fold(0, |all, v| all << 8 | u32::from(*v))
}

/// Four pages with the words "Page 1" to "Page 4" in a tree of two levels.
/// Pages 1 and 2 get their size from the node above, page 3 its rotation.
fn four_pages() -> Vec<u8> {
    let content = |n: u32| stream("", &format!("BT /F 12 Tf 10 50 Td (Page {n}) Tj ET"));
    let contents: Vec<String> = (1..=4).map(content).collect();
    let mut bodies = vec![
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Kids[3 0 R 4 0 R]/Count 4/Resources<</Font<</F 13 0 R>>>>\
         /MediaBox[0 0 200 100]>>",
        "<</Type/Pages/Parent 2 0 R/Kids[5 0 R 6 0 R]/Count 2/MediaBox[0 0 300 100]>>",
        "<</Type/Pages/Parent 2 0 R/Kids[7 0 R 8 0 R]/Count 2/Rotate 90>>",
        "<</Type/Page/Parent 3 0 R/Contents 9 0 R>>",
        "<</Type/Page/Parent 3 0 R/Contents 10 0 R>>",
        "<</Type/Page/Parent 4 0 R/Contents 11 0 R>>",
        "<</Type/Page/Parent 4 0 R/Contents 12 0 R/Rotate 0>>",
    ];
    bodies.extend(contents.iter().map(String::as_str));
    bodies.push("<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>");
    pdf(&bodies, "/Root 1 0 R")
}

/// The number, width and rotation of each page.
fn order(document: &Document) -> Vec<(String, f64, u16)> {
    let read = |index| {
        let page = document.page(index).unwrap();
        let text = document.page_text(&page).unwrap().text();
        let name = text.trim().trim_start_matches("Page ").to_owned();
        (name, page.media_box.width(), page.rotation)
    };
    (0..document.page_count()).map(read).collect()
}

fn page(name: &str, width: f64, rotation: u16) -> (String, f64, u16) {
    (name.to_owned(), width, rotation)
}

/// The counts and parents in the page tree agree with its pages.
fn check_tree(document: &Document) {
    fn count(document: &Document, node: &Object, parent: Option<&Object>) -> i64 {
        let dict = document.resolve(node).unwrap();
        let dict = dict.as_dict().unwrap();
        assert_eq!(dict.get("Parent"), parent);
        let Some(kids) = dict.get("Kids") else {
            return 1;
        };
        let kids = kids.as_array().unwrap().iter();
        let sum: i64 = kids.map(|kid| count(document, kid, Some(node))).sum();
        assert_eq!(dict.get("Count").unwrap().as_int(), Some(sum));
        sum
    }
    let catalog = document.catalog().unwrap();
    let all = count(document, catalog.get("Pages").unwrap(), None);
    assert_eq!(all, document.page_count() as i64);
}

#[test]
fn unchanged_files_are_saved_as_they_are() {
    let data = four_pages();
    let document = Document::open(data.clone()).unwrap();
    assert!(!document.is_changed());
    assert_eq!(document.save(), data);
}

#[test]
fn pages_are_turned_deleted_moved_and_inserted() {
    let data = four_pages();
    let mut document = Document::open(data.clone()).unwrap();
    let whole = [
        page("1", 300.0, 0),
        page("2", 300.0, 0),
        page("3", 200.0, 90),
        page("4", 200.0, 0),
    ];
    assert_eq!(order(&document), whole);
    let original = document.clone();

    document.rotate_page(0, -90).unwrap();
    document.rotate_page(2, 90).unwrap();
    // Each page keeps what it had from its old place.
    document.move_page(0, 3).unwrap();
    let expected = [
        page("2", 300.0, 0),
        page("3", 200.0, 180),
        page("4", 200.0, 0),
        page("1", 300.0, 270),
    ];
    assert_eq!(order(&document), expected);
    check_tree(&document);
    document.move_page(2, 0).unwrap();
    document.delete_page(2).unwrap();
    document.insert_blank_page(1, 50.0, 60.0).unwrap();
    document.insert_blank_page(4, 70.0, 60.0).unwrap();
    let expected = [
        page("4", 200.0, 0),
        page("", 50.0, 0),
        page("2", 300.0, 0),
        page("1", 300.0, 270),
        page("", 70.0, 0),
    ];
    assert_eq!(order(&document), expected);
    check_tree(&document);
    let again = reopen(&document, &data);
    assert_eq!(order(&again), expected);
    check_tree(&again);
    // The version before the changes is still there.
    assert_eq!(order(&original), whole);

    assert_eq!(document.delete_page(5), Err(Error::NoSuchPage(5)));
    for _ in 0..4 {
        document.delete_page(0).unwrap();
        check_tree(&document);
    }
    assert_eq!(document.delete_page(0), Err(Error::LastPage));
    // Then a page before and after the last one.
    document.insert_blank_page(0, 10.0, 10.0).unwrap();
    document.insert_blank_page(2, 20.0, 10.0).unwrap();
    let widths: Vec<f64> = order(&document).iter().map(|page| page.1).collect();
    assert_eq!(widths, [10.0, 70.0, 20.0]);
    check_tree(&reopen(&document, &data));
}

#[test]
fn damaged_page_trees_are_repaired_when_needed() {
    // The page names no parent, and is listed twice.
    let data = pdf(
        &[
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Kids[3 0 R 3 0 R <</Type/Page/MediaBox[0 0 7 7]>>]/Count 9>>",
            "<</Type/Page/MediaBox[0 0 5 5]>>",
        ],
        "/Root 1 0 R",
    );
    let mut document = Document::open(data.clone()).unwrap();
    document.move_page(2, 0).unwrap();
    document.rotate_page(1, 90).unwrap();
    let expected = [page("", 7.0, 0), page("", 5.0, 90), page("", 5.0, 0)];
    assert_eq!(order(&document), expected);
    check_tree(&reopen(&document, &data));
}

#[test]
fn files_without_a_cross_reference_table_are_saved_whole() {
    let mut data = four_pages();
    let end = data.windows(4).position(|part| part == b"xref").unwrap();
    data.truncate(end);
    let mut document = Document::open(data.clone()).unwrap();
    document.delete_page(1).unwrap();
    let again = reopen(&document, &data);
    let expected = [
        page("1", 300.0, 0),
        page("3", 200.0, 90),
        page("4", 200.0, 0),
    ];
    assert_eq!(order(&again), expected);
}

#[test]
fn repeated_saving_works() {
    let data = four_pages();
    let mut document = Document::open(data.clone()).unwrap();
    for turn in 1..=3u16 {
        document.rotate_page(0, 90).unwrap();
        document = reopen(&document, &document.save()[..data.len()]);
        assert_eq!(document.page(0).unwrap().rotation, turn * 90);
    }
}

#[test]
fn files_are_merged() {
    let data = four_pages();
    let mut document = Document::open(data.clone()).unwrap();
    // The other file has a link from its first page to its second and third.
    let other = pdf(
        &[
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Kids[3 0 R 4 0 R 5 0 R]/Count 3/MediaBox[0 0 40 40]>>",
            "<</Type/Page/Parent 2 0 R/Contents 8 0 R/Annots 9 0 R\
              /Resources<</XObject<</P 10 0 R>>>>>>",
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 50 40]>>",
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 60 40]>>",
            "<</Type/Annot/Subtype/Link/Rect[0 0 9 9]/Dest[4 0 R/Fit]/StructParent 3>>",
            "<</Type/Annot/Subtype/Link/Rect[0 0 9 9]/Dest[5 0 R/Fit]>>",
            &stream("", "/P Do"),
            "[6 0 R 7 0 R]",
            &stream(
                "/Type/XObject/Subtype/Form/BBox[0 0 40 40]/Resources 11 0 R",
                "1 0 0 rg 0 0 40 40 re f",
            ),
            // Goes around in a circle.
            "<</Self 11 0 R>>",
        ],
        "/Root 1 0 R",
    );
    let other = Document::open(other).unwrap();
    document.insert_pages(1, &other, &[0, 1]).unwrap();
    document.insert_pages(6, &other, &[0]).unwrap();
    let again = reopen(&document, &data);
    check_tree(&again);
    let widths: Vec<f64> = order(&again).iter().map(|page| page.1).collect();
    assert_eq!(widths, [300.0, 40.0, 50.0, 300.0, 200.0, 200.0, 40.0]);
    assert_eq!(pixel(&again, 1, 20, 20), 0xff0000);
    assert_eq!(pixel(&again, 6, 20, 20), 0xff0000);

    let page = again.page(1).unwrap();
    let links = again.lookup(&page.dict, "Annots").unwrap();
    let targets: Vec<Object> = links
        .as_array()
        .unwrap()
        .iter()
        .map(|link| {
            let link = again.resolve(link).unwrap();
            assert_eq!(link.as_dict().unwrap().get("StructParent"), None);
            let target = again.lookup(link.as_dict().unwrap(), "Dest").unwrap();
            again.resolve(&target.as_array().unwrap()[0]).unwrap()
        })
        .collect();
    // One link leads to the copy; the other page stayed behind.
    let second = again.page(2).unwrap().dict;
    assert_eq!(targets, [Object::Dict(second), Object::Null]);

    let error = document.insert_pages(0, &other, &[3]);
    assert_eq!(error, Err(Error::NoSuchPage(3)));
    assert_eq!(document.page_count(), 7);
}

#[test]
fn pages_of_a_protected_file_can_be_merged() {
    let secret = include_bytes!("data/aes-256.pdf").to_vec();
    let secret = Document::open_protected(secret, Limits::default(), "user-pw").unwrap();
    let data = four_pages();
    let mut document = Document::open(data.clone()).unwrap();
    document.insert_pages(0, &secret, &[0]).unwrap();
    assert_eq!(order(&reopen(&document, &data))[0].0, "Hidden words");
}

#[test]
fn protected_files_stay_protected() {
    for data in [
        &include_bytes!("data/rc4-40.pdf")[..],
        include_bytes!("data/rc4-128.pdf"),
        include_bytes!("data/aes-128.pdf"),
        include_bytes!("data/aes-256-r5.pdf"),
        include_bytes!("data/aes-256.pdf"),
    ] {
        let open = |data: &[u8], password| {
            Document::open_protected(data.to_vec(), Limits::default(), password)
        };
        let mut document = open(data, "user-pw").unwrap();
        let style = Style {
            text: "A secret remark".into(),
            ..Style::default()
        };
        document.add_note(0, [20.0, 80.0], &style).unwrap();
        let saved = document.save();
        assert!(saved.starts_with(data));
        assert!(!saved.windows(6).any(|part| part == b"remark"));
        assert_eq!(open(&saved, "").err(), Some(Error::Encrypted));
        let again = open(&saved, "user-pw").unwrap();
        assert_eq!(again.annotations(0).unwrap()[0].text, "A secret remark");
        assert_eq!(order(&again)[0].0, "Hidden words");
        // The look of the note was encrypted and is read again.
        assert_ne!(
            view(&again, 0).list.items.len(),
            view(&open(data, "user-pw").unwrap(), 0).list.items.len()
        );
    }
}

/// One page of 200 x 100: green below, with nothing above.
fn green() -> Vec<u8> {
    let content = stream("", "0 1 0 rg 0 0 200 50 re f");
    pdf(
        &[
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Kids[3 0 R]/Count 1>>",
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Contents 4 0 R>>",
            &content,
        ],
        "/Root 1 0 R",
    )
}

#[test]
fn annotations_are_added_changed_and_removed() {
    let data = green();
    let mut document = Document::open(data.clone()).unwrap();
    let style = Style {
        color: [1.0, 1.0, 0.0],
        opacity: 1.0,
        author: "राम".into(),
        text: "Look (here)".into(),
    };
    let lines = [rect(10.0, 40.0, 50.0, 60.0), rect(10.0, 70.0, 90.0, 80.0)];
    let mark = document
        .add_mark(0, Mark::Highlight, &lines, &style)
        .unwrap();
    let blue = Style {
        color: [0.0, 0.0, 1.0],
        ..Style::default()
    };
    let ink = [vec![[100.0, 80.0], [140.0, 80.0]], vec![[150.0, 80.0]]];
    let ink = document.add_ink(0, &ink, 6.0, &blue).unwrap();
    let note = document.add_note(0, [170.0, 90.0], &blue).unwrap();
    let under = document
        .add_mark(0, Mark::Underline, &[rect(100.0, 20.0, 140.0, 48.0)], &blue)
        .unwrap();
    document.set_annotation_text(note, "क्षेत्र").unwrap();

    let again = reopen(&document, &data);
    let found = again.annotations(0).unwrap();
    let kinds: Vec<(u32, AnnotationKind)> = found.iter().map(|a| (a.id, a.kind.clone())).collect();
    assert_eq!(
        kinds,
        [
            (mark, AnnotationKind::Mark(Mark::Highlight)),
            (ink, AnnotationKind::Ink),
            (note, AnnotationKind::Note),
            (under, AnnotationKind::Mark(Mark::Underline)),
        ]
    );
    assert_eq!(found[0].author, "राम");
    assert_eq!(found[0].text, "Look (here)");
    assert_eq!(found[0].color, Some([1.0, 1.0, 0.0]));
    assert_eq!(found[0].rect, rect(9.0, 39.0, 91.0, 81.0));
    assert_eq!(found[2].text, "क्षेत्र");

    // Yellow on white and through green, not beside the lines.
    assert_eq!(pixel(&again, 0, 20, 45), 0xffff00);
    assert_eq!(pixel(&again, 0, 20, 55), 0x00ff00);
    assert_eq!(pixel(&again, 0, 80, 25), 0xffff00);
    assert_eq!(pixel(&again, 0, 80, 45), 0xffffff);
    // The line and the dot, 6 wide.
    for (x, y) in [(120, 18), (120, 21), (150, 20)] {
        assert_eq!(pixel(&again, 0, x, y), 0x0000ff, "{x} {y}");
    }
    assert_eq!(pixel(&again, 0, 120, 25), 0xffffff);
    // The underline is 2 wide at a tenth of the height.
    assert_eq!(pixel(&again, 0, 120, 77), 0x0000ff);
    assert_eq!(pixel(&again, 0, 120, 70), 0x00ff00);
    // The paper of the note, and its first line of text, which covers 0.8 of
    // the pixel: 0.8 * 0x33, and 0.2 * 0xff more of blue. The painter counts
    // coverage in steps of a fifth.
    assert_eq!(pixel(&again, 0, 180, 22), 0x0000ff);
    let line = pixel(&again, 0, 180, 15);
    for (shift, expected) in [(16, 41), (8, 41), (0, 92)] {
        assert!((line >> shift & 255).abs_diff(expected) <= 51, "{line:06x}");
    }

    let mut again = again;
    again.set_annotation_color(mark, [1.0, 0.0, 0.0]).unwrap();
    assert_eq!(pixel(&again, 0, 20, 45), 0xff0000);
    again.remove_annotation(0, mark).unwrap();
    assert_eq!(pixel(&again, 0, 20, 45), 0xffffff);
    assert_eq!(
        again.remove_annotation(0, mark),
        Err(Error::NoSuchAnnotation)
    );
    assert_eq!(again.annotations(0).unwrap().len(), 3);
    let error = document.add_ink(0, &[], 1.0, &blue);
    assert_eq!(error, Err(Error::EmptyAnnotation));
}

#[test]
fn removing_an_annotation_takes_its_answers_along() {
    let data = pdf(
        &[
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Kids[3 0 R]/Count 1>>",
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Annots 4 0 R>>",
            "[7 0 R 5 0 R 6 0 R 8 0 R 9 0 R]",
            "<</Subtype/Text/Rect[0 0 9 9]/Popup 6 0 R/Contents(first)>>",
            "<</Subtype/Popup/Rect[0 0 9 9]/Parent 5 0 R>>",
            "<</Subtype/Text/Rect[0 0 9 9]/IRT 8 0 R/Contents(answer to the answer)>>",
            "<</Subtype/Text/Rect[0 0 9 9]/IRT 5 0 R/Contents(answer)>>",
            "<</Subtype/Text/Rect[0 0 9 9]/Contents(other)>>",
        ],
        "/Root 1 0 R",
    );
    let mut document = Document::open(data.clone()).unwrap();
    document.remove_annotation(0, 5).unwrap();
    let again = reopen(&document, &data);
    let page = again.page(0).unwrap();
    let left = again.lookup(&page.dict, "Annots").unwrap();
    assert_eq!(left.as_array().unwrap().len(), 1);
    assert_eq!(again.annotations(0).unwrap()[0].text, "other");
}

#[test]
fn appearances_are_fitted_into_their_place() {
    // A form of 10 x 10, turned by a quarter, in a place of 40 x 20. Its left
    // half is red and goes to the bottom.
    let look = stream(
        "/Subtype/Form/BBox[0 0 10 10]/Matrix[0 1 -1 0 0 0]",
        "0 0 1 rg 0 0 10 10 re f 1 0 0 rg 0 0 5 10 re f",
    );
    let page = "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Annots[\
        <</Subtype/Stamp/Rect[100 50 140 70]/AP<</N 4 0 R>>>>\
        <</Subtype/Stamp/Rect[0 0 40 20]/F 2/AP<</N 4 0 R>>>>\
        <</Subtype/Stamp/Rect[0 0 40 20]/F 32/AP<</N 4 0 R>>>>\
        <</Subtype/Widget/Rect[0 80 40 100]/AS/On/AP<</N<</On 4 0 R>>>>>>\
        <</Subtype/Widget/Rect[60 80 80 100]/AS/Off/AP<</N<</On 4 0 R>>>>>>\
        <</Subtype/Square/Rect[150 10 190 30]/C[0 0 1]/IC[1 1 0]/BS<</W 4>>>>\
        ]>>";
    let data = pdf(
        &[
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Kids[3 0 R]/Count 1>>",
            page,
            &look,
        ],
        "/Root 1 0 R",
    );
    let document = Document::open(data).unwrap();
    for (x, y, color) in [
        (101, 48, 0xff0000),
        (138, 48, 0xff0000),
        (101, 32, 0x0000ff),
        (138, 32, 0x0000ff),
        (99, 48, 0xffffff),
        (141, 32, 0xffffff),
        (120, 51, 0xffffff),
        (10, 90, 0xffffff),
        (10, 18, 0xff0000),
        (70, 18, 0xffffff),
        (152, 80, 0x0000ff),
        (170, 80, 0xffff00),
    ] {
        assert_eq!(pixel(&document, 0, x, y), color, "{x} {y}");
    }
}

/// A form with a text field, a check box, two radio buttons, a combo box, a
/// list and a comb.
fn form() -> Vec<u8> {
    let on = stream("/Subtype/Form/BBox[0 0 10 10]", "1 0 0 rg 0 0 10 10 re f");
    let off = stream("/Subtype/Form/BBox[0 0 10 10]", "0 1 0 rg 0 0 10 10 re f");
    pdf(
        &[
            "<</Type/Catalog/Pages 2 0 R/AcroForm 4 0 R>>",
            "<</Type/Pages/Kids[3 0 R]/Count 1>>",
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]\
              /Annots[6 0 R 7 0 R 9 0 R 10 0 R 11 0 R 12 0 R 13 0 R]>>",
            "<</Fields[5 0 R 7 0 R 8 0 R 11 0 R 12 0 R 13 0 R]/DA(/Helv 0 Tf 0 g)/XFA(old)\
              /DR<</Font<</Helv 14 0 R>>>>>>",
            "<</T(person)/Kids[6 0 R]/FT/Tx>>",
            "<</T(name)/TU(Your name)/Parent 5 0 R/Subtype/Widget/Rect[10 170 110 190]\
              /DA(/Helv 10 Tf 1 0 0 rg)/V(old)/RV(old)/Ff 2/MaxLen 30>>",
            "<</T(agree)/FT/Btn/Subtype/Widget/Rect[10 140 20 150]/AS/Off/V/Off\
              /AP<</N<</Ja 15 0 R/Off 16 0 R>>>>>>",
            "<</T(color)/FT/Btn/Ff 49152/Kids[9 0 R 10 0 R]/V/a>>",
            "<</Parent 8 0 R/Subtype/Widget/Rect[10 110 20 120]/AS/a\
              /AP<</N<</a 15 0 R/Off 16 0 R>>>>>>",
            "<</Parent 8 0 R/Subtype/Widget/Rect[30 110 40 120]/AS/Off\
              /AP<</N<</b 15 0 R/Off 16 0 R>>>>>>",
            "<</T(city)/FT/Ch/Ff 393216/Subtype/Widget/Rect[10 80 110 100]\
              /Opt[[(ktm)(Kathmandu)][(pkr)(Pokhara)]]/V(ktm)>>",
            "<</T(list)/FT/Ch/Ff 2097152/Subtype/Widget/Rect[10 20 110 70]/DA(/Helv 8 Tf 0 g)\
              /Opt[(one)(two)(three)(four)(five)(six)(seven)]>>",
            "<</T(comb)/FT/Tx/Ff 16777216/MaxLen 4/Subtype/Widget/Rect[120 170 160 190]>>",
            "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
            &on,
            &off,
        ],
        "/Root 1 0 R",
    )
}

fn field(document: &Document, name: &str) -> Field {
    let fields = document.fields();
    let field = fields.into_iter().find(|field| field.name == name);
    field.unwrap_or_else(|| panic!("no field {name}"))
}

fn dict(document: &Document, number: u32) -> Dict {
    let object = document.object(number).unwrap();
    object.as_dict().unwrap().clone()
}

/// The content of the normal look of a widget.
fn look(document: &Document, number: u32) -> String {
    let looks = document.lookup(&dict(document, number), "AP").unwrap();
    let look = document.lookup(looks.as_dict().unwrap(), "N").unwrap();
    match document.decode(look.as_stream().unwrap()).unwrap() {
        ed_pdf_read::Decoded::Data(data) => String::from_utf8(data).unwrap(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn fields_are_read() {
    let document = Document::open(form()).unwrap();
    let fields = document.fields();
    let names: Vec<&str> = fields.iter().map(|field| &*field.name).collect();
    assert_eq!(
        names,
        ["person.name", "agree", "color", "city", "list", "comb"]
    );
    let name = &fields[0];
    assert_eq!(name.label, "Your name");
    assert_eq!(name.values, ["old"]);
    assert!(name.required && !name.read_only);
    let text = FieldKind::Text {
        multiline: false,
        max_length: Some(30),
    };
    assert_eq!(name.kind, text);
    assert_eq!(name.widgets[0].page, Some(0));
    assert_eq!(name.widgets[0].rect, rect(10.0, 170.0, 110.0, 190.0));
    assert_eq!(fields[1].kind, FieldKind::CheckBox);
    assert_eq!(fields[2].kind, FieldKind::Radio);
    let checked: Vec<bool> = fields[2].widgets.iter().map(|w| w.checked).collect();
    assert_eq!(checked, [true, false]);
    let city = FieldKind::Choice {
        options: vec!["Kathmandu".into(), "Pokhara".into()],
        editable: true,
        multiple: false,
    };
    assert_eq!(fields[3].kind, city);
    assert_eq!(fields[3].values, ["Kathmandu"]);
}

#[test]
fn fields_are_filled() {
    let data = form();
    let mut document = Document::open(data.clone()).unwrap();
    let id = |name| field(&document, name).id;
    let (name, agree, color) = (id("person.name"), id("agree"), id("color"));
    let (city, list, comb) = (id("city"), id("list"), id("comb"));
    document.set_field_text(name, "Zoë (A)", &nothing).unwrap();
    document.set_field_checked(agree, 0, true).unwrap();
    document.set_field_checked(color, 1, true).unwrap();
    document.set_field_choice(city, &[1], &nothing).unwrap();
    document.set_field_choice(list, &[5, 6], &nothing).unwrap();
    document.set_field_text(comb, "AB", &nothing).unwrap();

    let again = reopen(&document, &data);
    assert_eq!(field(&again, "person.name").values, ["Zoë (A)"]);
    assert_eq!(field(&again, "city").values, ["Pokhara"]);
    assert_eq!(field(&again, "list").values, ["six", "seven"]);
    assert_eq!(
        dict(&again, city).get("V"),
        Some(&Object::String(b"pkr".to_vec()))
    );
    let ja = Object::Name(b"Ja".to_vec());
    assert_eq!(dict(&again, agree).get("V"), Some(&ja));
    assert_eq!(dict(&again, agree).get("AS"), Some(&ja));
    let b = Object::Name(b"b".to_vec());
    assert_eq!(dict(&again, color).get("V"), Some(&b));
    let checked: Vec<bool> = field(&again, "color")
        .widgets
        .iter()
        .map(|w| w.checked)
        .collect();
    assert_eq!(checked, [false, true]);
    assert_eq!(pixel(&again, 0, 15, 85), 0x00ff00);
    assert_eq!(pixel(&again, 0, 35, 85), 0xff0000);
    assert_eq!(pixel(&again, 0, 15, 55), 0xff0000);

    // The old copies are gone.
    assert_eq!(dict(&again, 4).get("XFA"), None);
    assert_eq!(dict(&again, name).get("RV"), None);

    // In the colour and size of the field, in WinAnsi codes, centred: the
    // field is 20 high, so the baseline is at 10 - 3.5.
    let text = look(&again, name);
    assert!(text.contains("1.0000 0.0000 0.0000 rg"), "{text}");
    assert!(
        text.contains("BT /Helv 10.000 Tf 2.000 6.500 Td <5A6FEB20284129> Tj ET"),
        "{text}"
    );
    // Cells of 10, the letters (0.667 wide both) in their middle; the size
    // is the height without a border, 20, divided by 1.35.
    let text = look(&again, comb);
    let size = 40.0f64 - 4.0;
    let size = (size / (2.0 * 0.667)).min(20.0 / 1.35);
    let x = 5.0 - 0.667 * size / 2.0;
    assert!(text.contains(&format!("Tf {x:.3} ")), "{text}");
    assert!(
        text.contains("<41> Tj") && text.contains("<42> Tj"),
        "{text}"
    );
    // Five rows of 10 fit; the list is scrolled to its end.
    let text = look(&again, list);
    assert!(
        !text.contains("<74776F>") && text.contains("<7468726565>"),
        "{text}"
    );
    assert_eq!(text.matches("re f Q").count(), 2);
    let items = view(&again, 0).list.items;
    assert!(items.len() > view(&Document::open(data).unwrap(), 0).list.items.len());

    // Radio buttons stay on when clicked again, check boxes do not.
    document.set_field_checked(color, 1, false).unwrap();
    assert!(field(&document, "color").widgets[1].checked);
    document.set_field_checked(agree, 0, false).unwrap();
    assert!(!field(&document, "agree").widgets[0].checked);

    let too_long = "x".repeat(31);
    for result in [
        document.set_field_text(name, &too_long, &nothing),
        document.set_field_text(agree, "x", &nothing),
        document.set_field_choice(city, &[0, 1], &nothing),
        document.set_field_choice(city, &[2], &nothing),
        document.set_field_checked(name, 0, true),
    ] {
        assert!(matches!(result, Err(Error::WrongValue(_))), "{result:?}");
    }
    assert_eq!(
        document.set_field_text(2, "x", &nothing),
        Err(Error::NoSuchField)
    );
}

#[test]
fn devanagari_is_written_as_outlines() {
    let data = form();
    let mut document = Document::open(data.clone()).unwrap();
    let id = field(&document, "person.name").id;
    // Stands for a shaper: a box for each line.
    let shape = |text: &str| {
        assert_eq!(text, "नेपाल Nepal");
        let corner = |x, y| Point { x, y };
        Some(ShapedLine {
            width: 4.0,
            path: vec![
                PathCmd::MoveTo(corner(0.0, 0.0)),
                PathCmd::LineTo(corner(4.0, 0.0)),
                PathCmd::LineTo(corner(4.0, -0.7)),
                PathCmd::LineTo(corner(0.0, -0.7)),
                PathCmd::Close,
            ],
        })
    };
    document.set_field_text(id, "नेपाल Nepal", &shape).unwrap();
    let again = reopen(&document, &data);
    assert_eq!(field(&again, "person.name").values, ["नेपाल Nepal"]);
    // From (12, 176.5) to (52, 183.5), so from 16.5 to 23.5 from the top.
    assert_eq!(pixel(&again, 0, 30, 20), 0xff0000);
    assert_eq!(pixel(&again, 0, 51, 17), 0xff0000);
    assert_eq!(pixel(&again, 0, 53, 20), 0xffffff);
    assert_eq!(pixel(&again, 0, 30, 25), 0xffffff);

    // Without a shaper other programs have to draw the field.
    document.set_field_text(id, "नेपाल", &nothing).unwrap();
    assert_eq!(dict(&document, id).get("AP"), None);
    assert_eq!(
        dict(&document, 4).get("NeedAppearances"),
        Some(&Object::Bool(true))
    );
    assert_eq!(field(&document, "person.name").values, ["नेपाल"]);
}

#[test]
fn long_text_is_broken_into_lines() {
    let data = pdf(
        &[
            "<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[4 0 R]>>>>",
            "<</Type/Pages/Kids[3 0 R]/Count 1>>",
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]/Annots[4 0 R]>>",
            "<</T(a)/FT/Tx/Ff 4096/Subtype/Widget/Rect[0 0 104 100]/DA(/Cour 10 Tf 0 g)/Q 2>>",
        ],
        "/Root 1 0 R",
    );
    let mut document = Document::open(data).unwrap();
    // "m" is 0.833 wide in Helvetica: 12 in a line of 100. A space is 0.278.
    let text = "mmmmmm mmmmm mmm\nmmmmmmmmmmmmmm";
    document.set_field_text(4, text, &nothing).unwrap();
    let look = look(&document, 4);
    let lines: Vec<usize> = look
        .lines()
        .filter_map(|line| Some(line.split_once('<')?.1.split_once('>')?.0.len() / 2))
        .collect();
    assert_eq!(lines, [12, 3, 12, 2], "{look}");
    // To the right: three letters end at 102.
    let x = 102.0 - 3.0 * 8.33;
    assert!(
        look.contains(&format!("{x:.3} 75.500 Td <6D6D6D>")),
        "{look}"
    );
}

#[test]
fn forms_are_merged() {
    let data = form();
    let mut document = Document::open(data.clone()).unwrap();
    let name = field(&document, "person.name").id;
    document.set_field_text(name, "first", &nothing).unwrap();
    let other = document.clone();
    document.insert_pages(1, &other, &[0]).unwrap();
    // The copy has fields of its own, also when it comes from this file.
    let copy = field(&document, "person_2.name");
    assert_eq!(copy.values, ["first"]);
    assert_eq!(copy.widgets[0].page, Some(1));
    document
        .set_field_text(copy.id, "second", &nothing)
        .unwrap();
    let again = reopen(&document, &data);
    assert_eq!(again.fields().len(), 12);
    assert_eq!(field(&again, "person.name").values, ["first"]);
    assert_eq!(field(&again, "person_2.name").values, ["second"]);
    assert_eq!(field(&again, "color_2").widgets.len(), 2);

    // Into a file without a form.
    let data = four_pages();
    let mut document = Document::open(data.clone()).unwrap();
    document.insert_pages(4, &other, &[0, 0]).unwrap();
    let mut again = reopen(&document, &data);
    assert_eq!(again.fields().len(), 12);
    let name = field(&again, "person.name");
    assert_eq!(name.widgets[0].page, Some(4));
    again.set_field_text(name.id, "third", &nothing).unwrap();
    assert!(look(&again, name.id).contains("/Helv 10.000 Tf"));
}

#[test]
fn signatures_are_recognised() {
    let signed = |tail: &str| {
        let make = |length: usize| {
            let signature = format!(
                "<</Type/Sig/Name(Sita)/Reason(I agree)/M(D:20260101)/Contents<00>\
                 /ByteRange[0 10 20 {length:06}]/Reference[<</TransformMethod/DocMDP\
                 /TransformParams<</P 2>>>>]>>"
            );
            pdf(
                &[
                    "<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[4 0 R 6 0 R]/SigFlags 3>>>>",
                    "<</Type/Pages/Kids[3 0 R]/Count 1>>",
                    "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]/Annots[4 0 R]>>",
                    "<</T(sign)/FT/Sig/Subtype/Widget/Rect[0 0 9 9]/V 5 0 R>>",
                    &signature,
                    "<</T(empty)/FT/Sig/Subtype/Widget/Rect[0 0 9 9]>>",
                ],
                "/Root 1 0 R",
            )
        };
        let mut data = make(make(0).len() - 20);
        data.extend(tail.bytes());
        data
    };
    let mut document = Document::open(signed("")).unwrap();
    assert!(document.is_signed());
    let found = document.signatures();
    assert_eq!(found.len(), 1);
    assert_eq!((&*found[0].field, &*found[0].signer), ("sign", "Sita"));
    assert_eq!(
        (&*found[0].reason, &*found[0].date),
        ("I agree", "D:20260101")
    );
    assert!(found[0].covers_file);
    assert_eq!(found[0].allows, Some(2));
    // Something came after it.
    let longer = Document::open(signed("% more")).unwrap();
    assert!(!longer.signatures()[0].covers_file);
    let original = document.save();
    document.add_note(0, [9.0, 9.0], &Style::default()).unwrap();
    assert!(!reopen(&document, &original).signatures()[0].covers_file);

    assert!(!Document::open(form()).unwrap().is_signed());
    // A copy of the page is not signed.
    let mut other = Document::open(four_pages()).unwrap();
    other.insert_pages(0, &longer, &[0]).unwrap();
    assert_eq!(field(&other, "sign").kind, FieldKind::Signature);
    assert!(!other.is_signed());
}

#[test]
fn renderers_follow_changes() {
    let data = green();
    let mut document = Document::open(data).unwrap();
    let mut renderer = Renderer::new(Arc::new(document.clone()));
    let before = renderer.page(0, 2.0).unwrap().list.items.len();
    document.rotate_page(0, 90).unwrap();
    document
        .add_note(0, [0.0, 100.0], &Style::default())
        .unwrap();
    renderer.set_document(Arc::new(document));
    let view = renderer.page(0, 2.0).unwrap();
    assert_eq!((view.width, view.height), (200.0, 400.0));
    assert!(view.list.items.len() > before);
    // The top left corner of the page is now at the top right.
    let near = |a: [f64; 2], b: [f64; 2]| (0..2).all(|i| (a[i] - b[i]).abs() < 1e-9);
    assert!(near(
        renderer.to_view(0, 2.0, [0.0, 100.0]).unwrap(),
        [200.0, 0.0]
    ));
    assert!(near(
        renderer.to_page(0, 2.0, [200.0, 0.0]).unwrap(),
        [0.0, 100.0]
    ));
}

/// Writes changed files to `NX_PDF_FOLDER`, where the test in `compare.rs` shows
/// them to Windows. `NX_PDF_SOURCE` names a file of several pages to change too.
#[test]
#[ignore = "writes files for another reader"]
fn samples_for_other_readers() {
    let Ok(folder) = std::env::var("NX_PDF_FOLDER").map(std::path::PathBuf::from) else {
        return;
    };
    let write = |name: &str, document: &Document| {
        std::fs::write(folder.join(name), document.save()).unwrap();
    };
    let mark = |document: &mut Document, page| {
        let style = Style {
            text: "नेपाल".into(),
            ..Style::default()
        };
        let blue = Style {
            color: [0.0, 0.0, 1.0],
            opacity: 0.5,
            ..Style::default()
        };
        let lines = [rect(10.0, 40.0, 50.0, 60.0), rect(10.0, 70.0, 90.0, 80.0)];
        document
            .add_mark(page, Mark::Highlight, &lines, &style)
            .unwrap();
        document
            .add_mark(page, Mark::StrikeOut, &lines, &blue)
            .unwrap();
        let ink = [vec![[100.0, 80.0], [140.0, 60.0], [150.0, 90.0]]];
        document.add_ink(page, &ink, 6.0, &blue).unwrap();
        document.add_note(page, [170.0, 90.0], &style).unwrap();
        let line = [rect(100.0, 20.0, 140.0, 48.0)];
        document
            .add_mark(page, Mark::Underline, &line, &blue)
            .unwrap();
    };

    let mut document = Document::open(green()).unwrap();
    mark(&mut document, 0);
    write("marks.pdf", &document);

    let mut document = Document::open(form()).unwrap();
    let id = |document: &Document, name| field(document, name).id;
    for (name, text) in [("person.name", "Zoë (A)"), ("comb", "ABC")] {
        let id = id(&document, name);
        document.set_field_text(id, text, &nothing).unwrap();
    }
    for (name, widget) in [("agree", 0), ("color", 1)] {
        let id = id(&document, name);
        document.set_field_checked(id, widget, true).unwrap();
    }
    for (name, chosen) in [("city", &[1][..]), ("list", &[1, 3])] {
        let id = id(&document, name);
        document.set_field_choice(id, chosen, &nothing).unwrap();
    }
    write("form.pdf", &document);
    let filled = document;

    // Boxes without looks of their own, and text as outlines.
    let data = pdf(
        &[
            "<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[4 0 R 5 0 R 6 0 R]>>>>",
            "<</Type/Pages/Kids[3 0 R]/Count 1>>",
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Annots[4 0 R 5 0 R 7 0 R 8 0 R]>>",
            "<</T(a)/FT/Tx/Ff 4096/Subtype/Widget/Rect[5 5 95 95]/F 4\
              /MK<</BC[0 0 1]/BG[1 1 0.8]>>>>",
            "<</T(b)/FT/Btn/Subtype/Widget/Rect[100 60 130 90]/F 4/MK<</BC[0]>>>>",
            "<</T(c)/FT/Btn/Ff 32768/Kids[7 0 R 8 0 R]>>",
            "<</Parent 6 0 R/Subtype/Widget/Rect[100 10 130 40]/F 4/MK<</BC[0]>>>>",
            "<</Parent 6 0 R/Subtype/Widget/Rect[150 10 180 40]/F 4/MK<</BC[0]>>>>",
        ],
        "/Root 1 0 R",
    );
    let mut document = Document::open(data).unwrap();
    let shape = |text: &str| {
        let width = text.chars().count() as f32 * 0.5;
        let corner = |x, y| Point { x, y };
        Some(ShapedLine {
            width: width.into(),
            path: vec![
                PathCmd::MoveTo(corner(0.0, 0.0)),
                PathCmd::QuadTo(corner(width / 2.0, -1.4), corner(width, 0.0)),
                PathCmd::Close,
            ],
        })
    };
    document
        .set_field_text(4, "नेपाल नेपाल नेपाल नेपाल", &shape)
        .unwrap();
    document.set_field_checked(5, 0, true).unwrap();
    document.set_field_checked(6, 1, true).unwrap();
    write("looks.pdf", &document);

    let mut document = Document::open(four_pages()).unwrap();
    document.move_page(0, 2).unwrap();
    document.rotate_page(1, 90).unwrap();
    document.delete_page(3).unwrap();
    document.insert_blank_page(1, 100.0, 50.0).unwrap();
    document.insert_pages(4, &filled, &[0, 0]).unwrap();
    write("pages.pdf", &document);

    let mut data = four_pages();
    let end = data.windows(4).position(|part| part == b"xref").unwrap();
    data.truncate(end);
    let mut document = Document::open(data).unwrap();
    mark(&mut document, 1);
    write("rebuilt.pdf", &document);

    // These open with "user-pw".
    for name in ["rc4-40", "rc4-128", "aes-128", "aes-256-r5", "aes-256"] {
        let data = std::fs::read(format!("tests/data/{name}.pdf")).unwrap();
        let limits = Limits::default();
        let mut document = Document::open_protected(data, limits, "user-pw").unwrap();
        mark(&mut document, 0);
        write(&format!("{name}.pdf"), &document);
    }

    if let Ok(source) = std::env::var("NX_PDF_SOURCE") {
        let mut document = Document::open(std::fs::read(source).unwrap()).unwrap();
        mark(&mut document, 0);
        document.rotate_page(0, 90).unwrap();
        document.insert_pages(1, &filled, &[0]).unwrap();
        write("source.pdf", &document);
        let mut document = Document::open(form()).unwrap();
        let other = Document::open(std::fs::read(folder.join("source.pdf")).unwrap()).unwrap();
        document.insert_pages(0, &other, &[0]).unwrap();
        write("merged.pdf", &document);
    }
}

/// Does everything there is to do; only panics and endless loops are wrong.
fn edit_all(data: Vec<u8>) {
    let limits = Limits {
        decoded_bytes: 1 << 20,
        ..Limits::default()
    };
    let Ok(mut document) = Document::open_with(data, limits) else {
        return;
    };
    let _ = document.signatures();
    for field in document.fields().into_iter().take(20) {
        let _ = document.set_field_text(field.id, "some नेपाल text", &nothing);
        let _ = document.set_field_text(field.id, "some text", &nothing);
        let _ = document.set_field_choice(field.id, &[0, 2], &nothing);
        let _ = document.set_field_checked(field.id, 0, true);
    }
    let copy = document.clone();
    let _ = document.annotations(0);
    let _ = document.add_note(0, [5.0, 5.0], &Style::default());
    let _ = document.rotate_page(0, 90);
    let _ = document.insert_pages(0, &copy, &[0, 0]);
    let _ = document.move_page(1, 0);
    let _ = document.delete_page(0);
    if let Ok(again) = Document::open_with(document.save(), limits) {
        let _ = Renderer::new(Arc::new(again)).page(0, 1.0);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(150))]

    #[test]
    fn damaged_files_do_not_panic(
        which in 0usize..3,
        changes in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..12),
    ) {
        let mut data = [form, four_pages, green][which]();
        for (at, byte) in changes {
            let at = at.index(data.len());
            data[at] = byte;
        }
        edit_all(data);
    }

    #[test]
    fn swapped_references_do_not_panic(
        changes in prop::collection::vec((0usize..60, 1u32..17), 1..6),
    ) {
        // Every number before " 0 R" may become another one.
        let text = String::from_utf8(form()).unwrap();
        let mut parts: Vec<String> = text.split(" 0 R").map(str::to_owned).collect();
        let last = parts.len() - 1;
        for (at, number) in changes {
            let part = &mut parts[at % last];
            let digits = part.trim_end_matches(|c: char| c.is_ascii_digit()).len();
            part.truncate(digits);
            part.push_str(&number.to_string());
        }
        edit_all(parts.join(" 0 R").into_bytes());
    }
}
