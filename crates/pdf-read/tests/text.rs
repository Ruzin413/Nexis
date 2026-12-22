//! Text extraction from files with known content.

mod support;

use ed_pdf::PdfExport;
use ed_pdf::file::PdfFile;
use ed_pdf::object::{Object as Out, Stream as OutStream};
use ed_pdf_read::{Document, Limits, Object, PageText, TextRun};
use proptest::prelude::*;
use support::{page_with_fonts, pdf, stream};

const HELVETICA: &str = "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>";

fn read(data: Vec<u8>) -> PageText {
    let document = Document::open(data).unwrap();
    let text = document.page_text(&document.page(0).unwrap()).unwrap();
    assert!(!text.truncated);
    text
}

fn helvetica(content: &str) -> PageText {
    read(page_with_fonts(content, "/F 5 0 R", &[HELVETICA]))
}

fn close(run: &TextRun, glyph: usize, start: [f64; 2], end: [f64; 2]) {
    let glyph = &run.glyphs[glyph];
    for (a, b) in [(glyph.start, start), (glyph.end, end)] {
        assert!(
            (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6,
            "{glyph:?} is not at {start:?} {end:?}"
        );
    }
}

#[test]
fn positions_of_plain_text() {
    // Helvetica: A 667, W 944, space 278.
    let text = helvetica("BT /F 10 Tf 20 50 Td (A W) Tj ET");
    let [run] = text.runs.as_slice() else {
        panic!("one run expected");
    };
    assert_eq!((run.text.as_str(), &*run.font), ("A W", "Helvetica"));
    assert_eq!((run.size, run.invisible), (10.0, false));
    close(run, 0, [20.0, 50.0], [26.67, 50.0]);
    close(run, 1, [26.67, 50.0], [29.45, 50.0]);
    close(run, 2, [29.45, 50.0], [38.89, 50.0]);
}

#[test]
fn text_state() {
    // Spacing is scaled along with the glyphs; rise moves up.
    let text = helvetica(
        "2 0 0 2 100 0 cm BT /F 10 Tf 50 Tz 1 Tc 3 Tw 4 Ts 3 Tr 1 0 0 1 5 6 Tm (A A) Tj ET",
    );
    let run = &text.runs[0];
    assert!(run.invisible);
    assert_eq!(run.size, 20.0);
    close(run, 0, [110.0, 20.0], [116.67, 20.0]);
    close(run, 1, [117.67, 20.0], [120.45, 20.0]);
    close(run, 2, [124.45, 20.0], [131.12, 20.0]);

    // TJ numbers are thousandths, subtracted.
    let text = helvetica("BT /F 10 Tf [(A) -500 (A) 100 (A)] TJ ET");
    close(&text.runs[0], 1, [11.67, 0.0], [18.34, 0.0]);
    close(&text.runs[0], 2, [17.34, 0.0], [24.01, 0.0]);
    assert_eq!(text.text(), "A AA");

    // Rotated by 90 degrees.
    let text = helvetica("BT /F 10 Tf 0 1 -1 0 50 10 Tm (AA) Tj ET");
    close(&text.runs[0], 1, [50.0, 16.67], [50.0, 23.34]);
    assert_eq!(text.text(), "AA");
}

#[test]
fn line_operators() {
    let text = helvetica(
        "BT /F 10 Tf 12 TL 10 90 Td (one) Tj T* (two) Tj (three) ' 1 2 (four) \" \
         5 -15 TD (five) Tj T* (six) Tj ET",
    );
    let starts: Vec<[f64; 2]> = text.runs.iter().map(|run| run.glyphs[0].start).collect();
    assert_eq!(
        starts,
        [
            [10.0, 90.0],
            [10.0, 78.0],
            [10.0, 66.0],
            [10.0, 54.0],
            [15.0, 39.0],
            [15.0, 24.0]
        ]
    );
    assert_eq!(text.text(), "one\ntwo\nthree\nfour\nfive\nsix");
}

#[test]
fn saved_states_and_inline_images() {
    let text = helvetica(
        "/F 10 Tf q 1 0 0 1 50 0 cm BT (a) Tj ET Q BT (b) Tj ET \
         BI /W 4 /H 2 /BPC 8 /CS /G ID EI(x) EI\x01q (no) Tj EI Q BT 0 30 Td (c) Tj ET",
    );
    let places: Vec<(&str, f64)> = text
        .runs
        .iter()
        .map(|run| (run.text.as_str(), run.glyphs[0].start[0]))
        .collect();
    assert_eq!(places, [("a", 50.0), ("b", 0.0), ("c", 0.0)]);
}

#[test]
fn encodings_and_differences() {
    let content = "BT /A 10 Tf (\\344\\200') Tj /B 10 Tf (\\256') Tj /C 10 Tf (abcd\\344) Tj \
                   /D 10 Tf (a\\345) Tj /E 10 Tf (AB) Tj ET";
    let text = read(page_with_fonts(
        content,
        "/A 5 0 R/B 6 0 R/C 7 0 R/D 8 0 R/E 9 0 R",
        &[
            "<</Subtype/TrueType/BaseFont/X/Encoding/WinAnsiEncoding>>",
            "<</Subtype/Type1/BaseFont/Y>>",
            "<</Subtype/Type1/BaseFont/Z/FirstChar 97/Widths[100 200 10 0 R]/Encoding\
             <</BaseEncoding/MacRomanEncoding/Differences[97/kadeva/f_i 100/uni0915094D/g7]>>\
             /FontDescriptor<</MissingWidth 900>>>>",
            "<</Subtype/Type1/BaseFont/Symbol>>",
            "<</Subtype/Type3/FontMatrix[0.01 0 0 0.01 0 0]/FirstChar 65/Widths[50 70]\
             /Encoding<</Differences[65/one/two]>>>>",
            "300",
        ],
    ));
    let texts: Vec<&str> = text.runs.iter().map(|run| run.text.as_str()).collect();
    assert_eq!(texts, ["ä€'", "ﬁ’", "कfic\u{915}\u{94D}‰", "α∑", "12"]);
    let widths = |run: usize| -> Vec<f64> {
        let glyphs = text.runs[run].glyphs.iter();
        glyphs
            .map(|g| ((g.end[0] - g.start[0]) * 100.0).round())
            .collect()
    };
    assert_eq!(widths(2), [100.0, 200.0, 300.0, 900.0, 900.0]);
    assert_eq!(widths(4), [500.0, 700.0]);
}

#[test]
fn composite_fonts() {
    let to_unicode = stream(
        "",
        "1 begincodespacerange <0000> <FFFF> endcodespacerange \
         1 beginbfrange <0001> <0003> <0915> endbfrange 1 beginbfchar <0010> <0915094D0937> endbfchar",
    );
    let encoding = stream(
        "/Type/CMap/CMapName/Own",
        "1 begincodespacerange <00> <FF> endcodespacerange \
         1 begincidrange <41> <42> 7 endcidrange",
    );
    let text = read(page_with_fonts(
        "BT /A 10 Tf 5 Tw <000100030010> Tj <0020> Tj /B 10 Tf (AB ) Tj /C 10 Tf <0915D83D> Tj ET",
        "/A 5 0 R/B 6 0 R/C 10 0 R",
        &[
            "<</Subtype/Type0/BaseFont/Deva/Encoding/Identity-H/ToUnicode 7 0 R\
             /DescendantFonts[8 0 R]>>",
            "<</Subtype/Type0/Encoding 9 0 R/DescendantFonts[8 0 R]>>",
            &to_unicode,
            "<</Subtype/CIDFontType2/DW 400/W[1[500 600]3 5 700 8[250]]>>",
            &encoding,
            "<</Subtype/Type0/Encoding/UniJIS-UCS2-H/DescendantFonts[8 0 R]>>",
        ],
    ));
    let run = &text.runs[0];
    assert_eq!(run.text, "कगक्ष");
    assert_eq!(&run.text[run.glyphs[2].text.clone()], "क्ष");
    // Word spacing does not apply to the two-byte code 0020.
    close(run, 1, [5.0, 0.0], [12.0, 0.0]);
    close(run, 2, [12.0, 0.0], [16.0, 0.0]);
    close(&text.runs[1], 0, [16.0, 0.0], [20.0, 0.0]);
    // One-byte codes of the font's own CMap: A is 7, B is 8, space none.
    let run = &text.runs[2];
    close(run, 1, [24.0, 0.0], [26.5, 0.0]);
    close(run, 2, [26.5, 0.0], [30.5, 0.0]);
    close(&text.runs[3], 0, [35.5, 0.0], [39.5, 0.0]);
    assert_eq!(run.text, "\u{FFFD}\u{FFFD}\u{FFFD}");
    assert_eq!(text.runs[3].text, "क\u{FFFD}");
}

#[test]
fn actual_text() {
    let content = "BT /F 10 Tf (a) Tj /Span <</ActualText<FEFF0915093F>>> BDC (xy) Tj \
                   /P <</ActualText(no)>> BDC (z) Tj EMC (w) Tj EMC (b) Tj \
                   /Span /Q BDC (x) Tj EMC /Span BMC (c) Tj EMC ET";
    let page = "<</Type/Page/Parent 2 0 R/Contents 4 0 R/Resources<</Font<</F 5 0 R>>\
                /Properties<</Q<</ActualText(named)>>>>>>>>";
    let text = read(pdf(
        &[
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Kids[3 0 R]>>",
            page,
            &stream("", content),
            HELVETICA,
        ],
        "/Root 1 0 R",
    ));
    assert_eq!(text.text(), "aकिbnamedc");
    let run = &text.runs[1];
    assert_eq!(run.glyphs.len(), 2);
    assert_eq!(run.glyphs[0].text, 0..run.text.len());
    assert!(run.glyphs[1].text.is_empty());
}

fn forms() -> Vec<u8> {
    let page = "<</Type/Page/Parent 2 0 R/Contents 4 0 R/Resources<</Font<</F 5 0 R>>\
                /XObject<</X 6 0 R/Y 7 0 R/I 8 0 R>>/ExtGState<</G<</Font[5 0 R 20]>>>>>>>>";
    let content = "q 1 0 0 1 10 0 cm /X Do Q /Y Do /I Do BT /G gs 0 50 Td (page) Tj ET";
    pdf(
        &[
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Kids[3 0 R]>>",
            page,
            &stream("", content),
            HELVETICA,
            &stream(
                "/Subtype/Form/Matrix[2 0 0 2 0 0]/Resources<</Font<</F 5 0 R>>>>",
                "Q Q q BT /F 10 Tf 3 4 Td (form) Tj ET",
            ),
            // Draws itself without end, with the resources of the page.
            &stream("/Subtype/Form", "/Y Do /Y Do BT /F 1 Tf (y) Tj ET"),
            &stream("/Subtype/Image/Filter/DCTDecode", "(no) Tj"),
        ],
        "/Root 1 0 R",
    )
}

#[test]
fn form_xobjects() {
    let text = read(forms());
    let form = &text.runs[0];
    assert_eq!((form.text.as_str(), form.size), ("form", 20.0));
    assert_eq!(form.glyphs[0].start, [16.0, 8.0]);
    let page = text.runs.last().unwrap();
    assert_eq!((page.text.as_str(), page.size), ("page", 20.0));
    assert_eq!(page.glyphs[0].start, [0.0, 50.0]);
    // Twelve levels of forms, each drawn twice by the one above.
    let nested = text.runs.iter().filter(|run| run.text == "y").count();
    assert_eq!(nested, (1 << 12) - 1);
}

#[test]
fn limits_cut_the_text() {
    let read = |limits: Limits| {
        let document = Document::open_with(forms(), limits).unwrap();
        document.page_text(&document.page(0).unwrap()).unwrap()
    };
    let text = read(Limits {
        glyphs: 6,
        ..Limits::default()
    });
    assert!(text.truncated);
    assert_eq!(text.runs.iter().map(|r| r.glyphs.len()).sum::<usize>(), 6);
    let text = read(Limits {
        operators: 9,
        ..Limits::default()
    });
    assert!(text.truncated && text.text().is_empty());
}

#[test]
fn file_written_by_ed_pdf() {
    let name = |name: &str| Out::Name(name.into());
    let entry = |key: &str, value: Out| (key.to_string(), value);
    let mut file = PdfFile::new();
    let catalog = file.add_object(Out::Dict(vec![
        entry("Type", name("Catalog")),
        entry("Pages", Out::Reference(2)),
    ]));
    file.add_object(Out::Dict(vec![
        entry("Type", name("Pages")),
        entry("Kids", Out::Array(vec![Out::Reference(3)])),
        entry("Count", Out::Int(1)),
    ]));
    let fonts = Out::Dict(vec![entry("F 1", Out::Reference(5))]);
    file.add_object(Out::Dict(vec![
        entry("Type", name("Page")),
        entry("Contents", Out::Reference(4)),
        entry("Resources", Out::Dict(vec![entry("Font", fonts)])),
    ]));
    file.add_object(Out::Stream(OutStream::new(
        b"BT /F#201 12 Tf 1 0 0 1 30 40 Tm <00010002> Tj ET".to_vec(),
    )));
    file.add_object(Out::Dict(vec![
        entry("Subtype", name("Type0")),
        entry("BaseFont", name("ABCDEF+Noto")),
        entry("Encoding", name("Identity-H")),
        entry("ToUnicode", Out::Reference(6)),
        entry("DescendantFonts", Out::Array(vec![Out::Reference(7)])),
    ]));
    file.add_object(Out::Stream(OutStream::new(
        b"2 beginbfchar <0001> <0928> <0002> <092E> endbfchar".to_vec(),
    )));
    file.add_object(Out::Dict(vec![
        entry("Subtype", name("CIDFontType2")),
        entry(
            "W",
            Out::Array(vec![Out::Int(1), Out::Array(vec![Out::Real(612.5)])]),
        ),
    ]));
    let text = read(file.write(catalog).unwrap());
    assert_eq!(text.text(), "नम");
    close(&text.runs[0], 0, [30.0, 40.0], [37.35, 40.0]);
    close(&text.runs[0], 1, [37.35, 40.0], [49.35, 40.0]);
}

#[test]
fn page_exported_by_ed_pdf() {
    let mut export = PdfExport::new();
    export.set_title("शीर्षक");
    for size in [(300.0, 400.0), (595.0, 842.0)] {
        export
            .add_page(size.0, size.1, 0.75, &Default::default(), &[])
            .unwrap();
    }
    let document = Document::open(export.finish().unwrap()).unwrap();
    assert_eq!(document.page_count(), 2);
    let page = document.page(1).unwrap();
    assert_eq!((page.media_box.x1, page.media_box.y1), (595.0, 842.0));
    assert_eq!(document.page_text(&page).unwrap(), PageText::default());
    let info = document.lookup(document.trailer(), "Info").unwrap();
    let title = info.as_dict().unwrap().get("Title").unwrap();
    let title = title.as_string().map(ed_pdf_read::text_string);
    assert_eq!(title.as_deref(), Some("शीर्षक"));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn odd_content_does_not_panic(
        content in "(BT |ET |q |Q |/F |/X |[0-9]{1,20} |-1\\.5 |Tf |Tj |TJ |Tm |cm |Td |\\(a |\\) |\\[|\\] |<<|>>|<41> |BDC |EMC |BI |ID |EI |' |\" |Do |Tz |[ -~]){0,60}",
        bytes in proptest::collection::vec(any::<u8>(), 0..200),
    ) {
        helvetica(&content).text();
        let bytes: String = bytes.iter().map(|&b| b as char).collect();
        helvetica(&bytes).text();
    }

    #[test]
    fn damaged_files_do_not_panic(
        changes in proptest::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..12),
        composite in any::<bool>(),
    ) {
        let cmap = stream("", "1 beginbfrange <00> <FFFF> <0041> endbfrange");
        let mut data = if composite {
            page_with_fonts(
                "BT /A 10 Tf <000100030010> Tj (abc) ' ET",
                "/A 5 0 R",
                &[
                    "<</Subtype/Type0/Encoding 6 0 R/ToUnicode 6 0 R/DescendantFonts[7 0 R]>>",
                    &cmap,
                    "<</W[1[500 600]3 5 700]/DW 9>>",
                ],
            )
        } else {
            forms()
        };
        for (at, byte) in changes {
            let at = at.index(data.len());
            data[at] = byte;
        }
        let limits = Limits { operators: 20_000, glyphs: 20_000, ..Limits::default() };
        if let Ok(document) = Document::open_with(data, limits) {
            for index in 0..document.page_count() {
                if let Ok(text) = document.page(index).and_then(|page| document.page_text(&page)) {
                    text.text();
                }
            }
            for number in document.numbers() {
                let _: Result<Object, _> = document.object(number);
            }
        }
    }
}
