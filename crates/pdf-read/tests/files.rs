//! File structure: finding objects, damaged files, pages.

mod support;

use ed_pdf::file::PdfFile;
use ed_pdf::object::{Object as Out, Stream as OutStream};
use ed_pdf_read::{Decoded, Document, Error, Limits, Object, Rect, Reference, text_string};
use proptest::prelude::*;
use support::{page_with_fonts, pdf, stream};

const CATALOG: &str = "<</Type/Catalog/Pages 2 0 R>>";

fn simple() -> Vec<u8> {
    page_with_fonts("BT (hi) Tj ET", "", &["(five)"])
}

fn find(data: &[u8], text: &str) -> usize {
    let found = data.windows(text.len()).rposition(|w| w == text.as_bytes());
    found.expect("the text is in the file")
}

fn replace(data: &[u8], from: &str, to: &str) -> Vec<u8> {
    let at = find(data, from);
    [&data[..at], to.as_bytes(), &data[at + from.len()..]].concat()
}

fn check_simple(data: Vec<u8>) {
    let document = Document::open(data).unwrap();
    assert_eq!(document.page_count(), 1);
    let page = document.page(0).unwrap();
    assert_eq!(document.page_content(&page).unwrap(), b"BT (hi) Tj ET\n");
    assert_eq!(document.object(5), Ok(Object::String(b"five".to_vec())));
}

#[test]
fn classic_table() {
    check_simple(simple());
    let document = Document::open(simple()).unwrap();
    assert_eq!(document.numbers(), [1, 2, 3, 4, 5]);
    assert_eq!(document.object(99), Ok(Object::Null));
    assert_eq!(document.page(1), Err(Error::NoSuchPage(1)));
}

#[test]
fn incremental_updates() {
    let mut data = simple();
    let old_xref = find(&data, "xref\n0 6");
    let object = data.len();
    data.extend(b"5 0 obj (new) endobj 7 0 obj 42 endobj\n");
    let seven = find(&data, "7 0 obj");
    let xref = data.len();
    data.extend(
        format!(
            "xref\n5 1\n{object:010} 00000 n \n7 1\n{seven:010} 00000 n \n\
             trailer <</Size 8/Root 1 0 R/Prev {old_xref}>>\nstartxref\n{xref}\n%%EOF"
        )
        .bytes(),
    );
    let document = Document::open(data.clone()).unwrap();
    assert_eq!(document.object(5), Ok(Object::String(b"new".to_vec())));
    assert_eq!(document.object(7), Ok(Object::Int(42)));
    assert_eq!(document.page_count(), 1);

    // A second update deletes object 7.
    let end = data.len();
    data.extend(
        format!(
            "\nxref\n7 1\n0000000000 00001 f \ntrailer <</Size 8/Root 1 0 R/Prev {xref}>>\n\
             startxref\n{}\n%%EOF",
            end + 1
        )
        .bytes(),
    );
    let document = Document::open(data).unwrap();
    assert_eq!(document.object(7), Ok(Object::Null));
    assert_eq!(document.object(5), Ok(Object::String(b"new".to_vec())));
}

/// Objects 1, 2, 3 and 5 lie in object stream 6; 7 is the cross-reference
/// stream.
fn modern(filter: bool) -> Vec<u8> {
    let bodies = [
        (1, CATALOG),
        (2, "<</Type/Pages/Kids[3 0 R]/Count 1>>"),
        (3, "<</Type/Page/Parent 2 0 R/Contents 4 0 R>>"),
        (5, "(five)"),
    ];
    let (mut index, mut inner) = (String::new(), String::new());
    for (number, body) in bodies {
        index += &format!("{number} {} ", inner.len());
        inner += body;
        inner.push(' ');
    }
    let first = index.len();
    let mut out = b"%PDF-1.5\n".to_vec();
    let add = |out: &mut Vec<u8>, number: u32, dict: &str, data: &[u8]| {
        let offset = out.len();
        let packed = miniz_oxide::deflate::compress_to_vec_zlib(data, 6);
        let (data, name) = if filter {
            (packed.as_slice(), "/Filter/FlateDecode")
        } else {
            (data, "")
        };
        let length = data.len();
        out.extend(format!("{number} 0 obj <<{dict}{name}/Length {length}>>stream\r\n").bytes());
        out.extend(data);
        out.extend(b"\nendstream endobj\n");
        offset
    };
    let content = add(&mut out, 4, "", b"BT (hi) Tj ET");
    let objects = format!("/Type/ObjStm/N 4/First {first}");
    let objects = add(&mut out, 6, &objects, (index + &inner).as_bytes());
    let xref = out.len();
    let rows = [
        [0, 0, 255],
        [2, 6, 0],
        [2, 6, 1],
        [2, 6, 2],
        [1, content, 0],
        [2, 6, 3],
        [1, objects, 0],
        [1, xref, 0],
    ];
    let mut table = Vec::new();
    for [kind, first, second] in rows {
        table.extend([kind as u8, (first >> 8) as u8, first as u8, second as u8]);
    }
    let dict = "/Type/XRef/Size 8/W[1 2 1]/Root 1 0 R";
    add(&mut out, 7, dict, &table);
    out.extend(format!("startxref\n{xref}\n%%EOF").bytes());
    out
}

#[test]
fn cross_reference_and_object_streams() {
    check_simple(modern(true));
    check_simple(modern(false));
}

#[test]
fn hybrid_files() {
    // The table marks 5 as free; the stream says where it is.
    let mut data = simple();
    let five = find(&data, "5 0 obj");
    let row = format!("{five:010} 00000 n");
    data = replace(&data, &row, "0000000000 00000 f");
    let position = data.len();
    let table = [1u8, (five >> 8) as u8, five as u8].map(|b| format!("{b:02X}"));
    let hidden = stream(
        "/Type/XRef/Size 6/Index[5 1]/W[1 2 0]/Filter/ASCIIHexDecode",
        &table.concat(),
    );
    data.extend(format!("8 0 obj {hidden} endobj\n").bytes());
    let xref = find(&data, "xref\n0 6");
    data = replace(
        &data,
        "/Root 1 0 R",
        &format!("/Root 1 0 R/XRefStm {position}"),
    );
    // The trailer got longer.
    let grown = format!("/XRefStm {position}").len();
    data = replace(
        &data,
        &format!("/XRefStm {position}"),
        &format!("/XRefStm {}", position + grown),
    );
    data.extend(format!("startxref\n{xref}\n%%EOF").bytes());
    check_simple(data);
}

#[test]
fn damaged_files_are_repaired() {
    let data = simple();
    let xref = find(&data, "xref\n0 6");
    // No table at all, wrong startxref, one wrong offset, table cut off.
    check_simple(replace(
        &data[..xref],
        "endobj\n",
        "endobj\ntrailer<</Root 1 0 R>>",
    ));
    check_simple(data[..xref].to_vec());
    check_simple(replace(&data, "startxref\n", "startxref\n9"));
    let four = find(&data, "4 0 obj");
    check_simple(replace(&data, &format!("{four:010}"), "0000000012"));
    check_simple(replace(&data, "trailer", "trail"));
    // Bytes before the header, with offsets that count from either place.
    check_simple([b"junk\n", data.as_slice()].concat());
    // A table that starts at 1 instead of 0.
    check_simple(replace(&data, "xref\n0 6", "xref\n1 6"));
    // Wrong stream length.
    check_simple(replace(&data, "/Length 13", "/Length 77"));
    check_simple(replace(&data, "/Length 13", "/Length 4"));
    check_simple(replace(&data, "/Length 13", ""));
    // Cross-reference stream lost, objects in an object stream.
    let modern = modern(true);
    let xref = find(&modern, "7 0 obj");
    check_simple(modern[..xref].to_vec());
    check_simple(replace(&modern, "startxref\n", "startxref\n1"));
}

#[test]
fn the_last_version_wins_when_rebuilding() {
    let mut data = simple();
    data.truncate(find(&data, "xref\n0 6"));
    data.extend(b"5 0 obj (newest) endobj");
    let document = Document::open(data).unwrap();
    assert_eq!(document.object(5), Ok(Object::String(b"newest".to_vec())));
}

#[test]
fn unusable_files_say_why() {
    let open = |data: &[u8]| Document::open(data.to_vec()).err();
    assert_eq!(open(b""), Some(Error::NotPdf));
    assert_eq!(open(b"PK\x03\x04"), Some(Error::NotPdf));
    assert!(matches!(open(b"%PDF-1.4\n"), Some(Error::Damaged(_))));
    let encrypted = |dict| {
        let pages = "<</Type/Pages/Kids[]/Count 0>>";
        pdf(&[CATALOG, pages, dict], "/Root 1 0 R/Encrypt 3 0 R")
    };
    let other = encrypted("<</Filter/Adobe.PubSec>>");
    assert_eq!(open(&other), Some(Error::UnknownEncryption));
    assert_eq!(
        open(&replace(&other, "startxref\n", "startxref\n9")),
        Some(Error::UnknownEncryption)
    );
    let damaged = encrypted("<</Filter/Standard/V 1/R 2/P 0/O()/U()>>");
    assert!(matches!(open(&damaged), Some(Error::Damaged(_))));
    assert!(Error::Encrypted.to_string().contains("password"));
}

#[test]
fn circles_end() {
    let document = Document::open(pdf(
        &[
            CATALOG,
            "<</Type/Pages/Kids[2 0 R 3 0 R 4 0 R 3 0 R]/Count 9>>",
            "<</Type/Pages/Kids[2 0 R 4 0 R]>>",
            "<</Type/Page>>",
            "6 0 R",
            "5 0 R",
            "<</Length 7 0 R>>stream\nabc\nendstream",
        ],
        "/Root 1 0 R/Prev 15",
    ))
    .unwrap();
    assert_eq!(document.page_count(), 2);
    assert!(matches!(document.object(5), Ok(Object::Reference(_))));
    let five = Object::Reference(Reference {
        number: 5,
        generation: 0,
    });
    assert!(document.resolve(&five).is_err());
    let Ok(Object::Stream(stream)) = document.object(7) else {
        panic!("7 is a stream");
    };
    assert_eq!(document.decode(&stream), Ok(Decoded::Data(b"abc".to_vec())));
}

#[test]
fn page_tree() {
    let (one, two) = (stream("", "1 0 m"), stream("", "2 0 l"));
    let document = Document::open(pdf(
        &[
            CATALOG,
            "<</Type/Pages/Kids[3 0 R 6 0 R 99 0 R]/Count 3/MediaBox[0 0 300 400]/Rotate 90\
             /Resources<</A 1>>>>",
            "<</Type/Pages/Parent 2 0 R/Kids[4 0 R 5 0 R]/Count 2/CropBox[10 20 200 5000]>>",
            "<</Type/Page/Parent 3 0 R/Contents[7 0 R 8 0 R]>>",
            "<</Type/Page/Parent 3 0 R/MediaBox[100 9 0 0]/Rotate -90/Resources 9 0 R>>",
            "<</Type/Page/Parent 2 0 R/Rotate 45/CropBox[900 900 999 999]>>",
            &one,
            &two,
            "<</B 2>>",
        ],
        "/Root 1 0 R",
    ))
    .unwrap();
    let rect = |x0, y0, x1, y1| Rect { x0, y0, x1, y1 };
    assert_eq!(document.page_count(), 3);
    let page = document.page(0).unwrap();
    assert_eq!(page.media_box, rect(0.0, 0.0, 300.0, 400.0));
    assert_eq!(page.crop_box, rect(10.0, 20.0, 200.0, 400.0));
    assert_eq!(page.rotation, 90);
    assert_eq!(page.resources.get("A"), Some(&Object::Int(1)));
    assert_eq!(document.page_content(&page).unwrap(), b"1 0 m\n2 0 l\n");
    let page = document.page(1).unwrap();
    assert_eq!(page.media_box, rect(0.0, 0.0, 100.0, 9.0));
    assert_eq!(page.rotation, 270);
    assert_eq!(page.resources.get("B"), Some(&Object::Int(2)));
    assert_eq!(page.resources.get("A"), None);
    let page = document.page(2).unwrap();
    assert_eq!(page.crop_box, page.media_box);
    assert_eq!(page.rotation, 0);
    assert_eq!(document.page_content(&page).unwrap(), b"");
}

#[test]
fn decoded_size_is_limited() {
    let zeros = miniz_oxide::deflate::compress_to_vec_zlib(&vec![b' '; 1 << 20], 9);
    let hex: String = zeros.iter().map(|b| format!("{b:02x}")).collect();
    let bomb = stream("/Filter[/ASCIIHexDecode/FlateDecode]", &hex);
    let page = "<</Type/Page/Contents[4 0 R 4 0 R 4 0 R]>>";
    let data = pdf(
        &[CATALOG, "<</Type/Pages/Kids[3 0 R]>>", page, &bomb],
        "/Root 1 0 R",
    );
    let limits = Limits {
        decoded_bytes: 5 << 19,
        ..Limits::default()
    };
    let document = Document::open_with(data.clone(), limits).unwrap();
    let page = document.page(0).unwrap();
    let content = document.page_content(&page);
    assert!(matches!(content, Err(Error::LimitExceeded(_))));
    let document = Document::open(data).unwrap();
    assert_eq!(document.page_content(&page).unwrap().len(), (3 << 20) + 3);
}

#[test]
fn text_strings() {
    assert_eq!(text_string(b"abc\x80\xA0\xE9"), "abc•€é");
    assert_eq!(
        text_string(b"\xFE\xFF\x09\x15\x09\x3F\xD8\x3D\xDE\x00"),
        "कि😀"
    );
    assert_eq!(text_string("\u{FEFF}कि".as_bytes()), "कि");
}

fn out_object() -> impl Strategy<Value = Out> {
    let leaf = prop_oneof![
        Just(Out::Null),
        any::<bool>().prop_map(Out::Bool),
        any::<i32>().prop_map(|n| Out::Int(n.into())),
        (-1_000_000..1_000_000i32).prop_map(|n| Out::Real(f64::from(n) / 64.0)),
        "[ -~क-ह]{0,8}".prop_map(Out::Name),
        proptest::collection::vec(any::<u8>(), 0..20).prop_map(Out::String),
        proptest::collection::vec(any::<u8>(), 0..20).prop_map(Out::HexString),
        (1..9u32).prop_map(Out::Reference),
    ];
    leaf.prop_recursive(3, 20, 5, |inner| {
        prop_oneof![
            proptest::collection::vec(inner.clone(), 0..5).prop_map(Out::Array),
            proptest::collection::btree_map("[A-Za-z#]{1,5}", inner, 0..5)
                .prop_map(|map| Out::Dict(map.into_iter().collect())),
        ]
    })
}

fn same(out: &Out, read: &Object) -> bool {
    match (out, read) {
        (Out::Null, Object::Null) => true,
        (Out::Bool(a), Object::Bool(b)) => a == b,
        (Out::Int(a), Object::Int(b)) => a == b,
        (Out::Real(a), b) => b.as_number().is_some_and(|b| (a - b).abs() < 1e-4),
        (Out::Name(a), Object::Name(b)) => a.as_bytes() == b,
        (Out::String(a) | Out::HexString(a), Object::String(b)) => a == b,
        (Out::Array(a), Object::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
        }
        (Out::Dict(a), Object::Dict(b)) => {
            a.len() == b.entries.len()
                && a.iter()
                    .zip(&b.entries)
                    .all(|((k, a), (l, b))| k.as_bytes() == l && same(a, b))
        }
        (Out::Reference(a), Object::Reference(b)) => *a == b.number && b.generation == 0,
        _ => false,
    }
}

fn written(objects: &[Out], data: &[u8]) -> Vec<u8> {
    let name = |name: &str| Out::Name(name.into());
    let mut file = PdfFile::new();
    file.add_object(Out::Dict(vec![
        ("Type".into(), name("Catalog")),
        ("Pages".into(), Out::Reference(2)),
    ]));
    file.add_object(Out::Dict(vec![
        ("Type".into(), name("Pages")),
        ("Kids".into(), Out::Array(vec![Out::Reference(3)])),
        ("Count".into(), Out::Int(1)),
    ]));
    file.add_object(Out::Dict(vec![
        ("Type".into(), name("Page")),
        ("Contents".into(), Out::Reference(4)),
    ]));
    file.add_object(Out::Stream(OutStream::new(data.to_vec())));
    for object in objects {
        file.add_object(object.clone());
    }
    file.write(1).unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn files_from_ed_pdf_come_back(
        objects in proptest::collection::vec(out_object(), 0..6),
        data in proptest::collection::vec(any::<u8>(), 0..300),
        lose_table in any::<bool>(),
    ) {
        let mut bytes = written(&objects, &data);
        if lose_table {
            bytes = replace(&bytes, "startxref\n", "startxref\n9");
        }
        let document = Document::open(bytes).unwrap();
        prop_assert_eq!(document.page_count(), 1);
        let content = document.page_content(&document.page(0).unwrap()).unwrap();
        prop_assert_eq!(&content[..content.len() - 1], &data[..]);
        for (index, object) in objects.iter().enumerate() {
            let read = document.object(index as u32 + 5).unwrap();
            prop_assert!(same(object, &read), "{:?} became {:?}", object, read);
        }
    }

    #[test]
    fn random_bytes_do_not_panic(tail in proptest::collection::vec(any::<u8>(), 0..500)) {
        let _ = Document::open(tail.clone());
        let _ = Document::open([b"%PDF-1.4\n", tail.as_slice()].concat());
    }

    #[test]
    fn damaged_files_do_not_panic(
        which in 0..3usize,
        changes in proptest::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..12),
        cut in proptest::option::of(any::<prop::sample::Index>()),
    ) {
        let mut data = [simple, || modern(true), || modern(false)][which]();
        for (at, byte) in changes {
            let at = at.index(data.len());
            data[at] = byte;
        }
        if let Some(cut) = cut {
            data.truncate(cut.index(data.len()));
        }
        if let Ok(document) = Document::open(data) {
            for index in 0..document.page_count() {
                if let Ok(page) = document.page(index) {
                    let _ = document.page_content(&page);
                }
            }
            for number in document.numbers() {
                if let Ok(Object::Stream(stream)) = document.object(number) {
                    let _ = document.decode(&stream);
                }
            }
        }
    }
}

/// Input that takes minutes when any step reads it over and over.
#[test]
fn repeated_input_takes_little_time() {
    let start = std::time::Instant::now();
    for part in [
        "1 0 obj (",
        "1 0 obj <<",
        "1 0 obj [ ",
        "obj ",
        "stream\n",
        "1 0 obj <<>> stream\n",
        "trailer <<",
        "trailer (",
        "startxref 9 ",
        "xref 0 1 ",
        "<<",
        "%",
        " ",
        "1 0 obj <</Type/Page/Contents[1 0 R 1 0 R]>> ",
    ] {
        let data = format!("%PDF-1.4\n{}", part.repeat(400_000 / part.len()));
        let _ = Document::open(data.into_bytes());
    }
    // One page listed by many trees and as many times as fits.
    let kids = "3 0 R ".repeat(50_000);
    let data = pdf(
        &[
            CATALOG,
            &format!("<</Type/Pages/Kids[{kids}]>>"),
            &format!("<</Type/Page/X({})>>", "x".repeat(400_000)),
        ],
        "/Root 1 0 R",
    );
    assert_eq!(Document::open(data).unwrap().page_count(), 50_000);
    assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
}
