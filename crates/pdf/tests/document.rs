//! Everything a file has besides what it shows: tags, links, bookmarks,
//! properties, page labels, protection, and that it is small. Read back with
//! `ed-pdf-read`; `samples_for_other_readers` writes files for others.

use ed_pdf::{
    Allowed, Bookmark, Content, Element, ElementId, Error, LabelStyle, Link, ListKind, Names,
    Options, PageLabels, PageMarks, PdfExport, Picture, Place, Properties, Protection, Role,
    Target, TextSpan,
};
use ed_pdf_read::{Dict, Document, Limits, Object, text_string};
use ed_render::{Color, DisplayList, FontId, Item, Point, Rect};
use ed_text::{BUNDLED, RunStyle, Shaper, StyledRun, TextShaper};
use proptest::prelude::*;

/// A page being filled from the top, as an app would do it.
struct Sheet {
    shaper: TextShaper,
    list: DisplayList,
    spans: Vec<TextSpan>,
    marks: PageMarks,
    glyphs: usize,
    y: f32,
}

const LEFT: f32 = 96.0;

impl Sheet {
    fn new() -> Self {
        Self {
            shaper: TextShaper::bundled().unwrap(),
            list: DisplayList::default(),
            spans: Vec::new(),
            marks: PageMarks::default(),
            glyphs: 0,
            y: 96.0,
        }
    }

    /// Writes a line of text and gives the box around it.
    fn text(&mut self, x: f32, text: &str, size: f32, bold: bool) -> Rect {
        let mut style = RunStyle::new(size);
        style.bold = bold;
        let run = StyledRun {
            len: text.len(),
            style,
        };
        let shaped = self.shaper.shape_runs(text, &[run]);
        let mut clusters = shaped.clusters.iter().peekable();
        while let Some(cluster) = clusters.next() {
            let mut end = cluster.text.end;
            while let Some(rest) = clusters.next_if(|rest| rest.glyphs.is_empty()) {
                end = rest.text.end;
            }
            let glyphs = self.glyphs + cluster.glyphs.start..self.glyphs + cluster.glyphs.end;
            self.spans
                .push(TextSpan::new(glyphs, &text[cluster.text.start..end]));
        }
        self.glyphs += shaped.glyphs.len();
        self.list.items.push(Item::Glyphs {
            origin: Point::new(x, self.y + size),
            size,
            color: Color(0xFF),
            glyphs: shaped.glyphs,
        });
        Rect::new(x, self.y, shaped.width, size * 1.4)
    }

    fn line(&mut self, element: ElementId, text: &str, size: f32, bold: bool) -> Rect {
        let area = self.text(LEFT, text, size, bold);
        self.marks.content.push((Content::Area(area), element));
        self.y += size * 1.6;
        area
    }

    fn add_to(self, pdf: &mut PdfExport) {
        pdf.add_marked_page(612.0, 792.0, 0.75, &self.list, &self.spans, &self.marks)
            .unwrap();
    }
}

const NEPALI: &str = "नेपाली भाषा र संस्कृति क्षेत्र राष्ट्रिय किताब विद्यार्थी";

const NEPALI_TEXT: [&str; 10] = [
    "सबै व्यक्तिहरू जन्मजात स्वतन्त्र हुन् र तिनीहरूको समान अधिकार र महत्त्व छ।",
    "निजहरूमा विचार शक्ति र सद्विचार भएकोले निजहरूले आपसमा भातृत्वको भावनाबाट",
    "व्यवहार गर्नु पर्छ। प्रत्येक व्यक्तिलाई जीवन, स्वतन्त्रता र सुरक्षाको अधिकार छ।",
    "कृपया कार्यालयमा सम्पर्क गर्नुहोस् ताकि दुर्घटना र ढुङ्गा खसेको सूचना पाइयोस्।",
    "पृथ्वी घुम्छ, सूर्य उदाउँछ, वृक्षहरू बढ्छन् र ऋतुहरू फेरिन्छन् भन्ने कुरा सत्य हो।",
    "हिँड्नु, खाँदै, पुर्‍याउनु, गऱ्यो, ज्ञान, क्षमा, त्रुटि, श्री, द्वन्द्व, उद्घाटन, ब्रह्माण्ड",
    "१२३४५६७८९० रुपैयाँ ५० पैसा, मिति २०८३/०९/०७ गते, प्रतिशत ४५.६%",
    "राष्ट्रपति र प्रधानमन्त्रीले संयुक्त रूपमा कार्यक्रमको शुभारम्भ गर्नुभयो।",
    "English words in between नेपाली शब्दहरू and back again without a problem.",
    "हृदय, रूख, शृङ्गार, दृष्टि, सृष्टि, कृष्ण, मृत्यु, गृह, तृष्णा, पितृ, मातृभूमि",
];

fn properties() -> Properties {
    Properties {
        title: "वार्षिक Report <1>".into(),
        author: "Sita & Ram".into(),
        subject: "Testing".into(),
        keywords: "one, दुई".into(),
        language: "en-US".into(),
        created: Some(1_798_761_599),
        modified: Some(1_798_761_600),
    }
}

/// Three pages with everything there is.
fn report(options: Options) -> Vec<u8> {
    let mut pdf = PdfExport::new();
    pdf.set_options(options).unwrap();
    pdf.set_properties(properties());
    for (index, face) in BUNDLED.iter().enumerate() {
        let slant = if face.slanted { 0.2 } else { 0.0 };
        pdf.add_slanted_font(FontId(index as u32), face.data, slant)
            .unwrap();
    }
    let dots: Vec<u8> = (0..64 * 64u32)
        .flat_map(|i| [(i % 64 * 4) as u8, (i / 64 * 4) as u8, 128, 255])
        .collect();
    pdf.add_picture("dots", Picture::rgba(64, 64, &dots).unwrap());
    pdf.add_picture("same dots", Picture::rgba(64, 64, &dots).unwrap());

    let title = pdf.add_element(None, Element::new(Role::Heading(1)));
    let intro = pdf.add_element(None, Element::new(Role::Paragraph));
    let nepali = pdf.add_element(
        None,
        Element {
            language: "ne-NP".into(),
            ..Element::new(Role::Paragraph)
        },
    );
    let list = pdf.add_element(None, Element::new(Role::List(ListKind::Numbers)));
    let mut sheet = Sheet::new();
    // Not tagged, so a header.
    sheet.text(LEFT, "Header", 10.0, false);
    sheet.y += 30.0;
    sheet.line(title, "Annual report", 28.0, true);
    let line = "Office files, see the website or the last page.";
    let area = sheet.line(intro, line, 16.0, false);
    let before = sheet.shaper.shape("Office files, see the ", 16.0).width;
    let word = sheet.shaper.shape("website", 16.0).width;
    sheet.marks.links.push(Link {
        rect: Rect::new(LEFT + before, area.y, word, area.h),
        target: Target::Address("https://example.org/a b?c=(d)".into()),
        description: "The website".into(),
    });
    let before = sheet
        .shaper
        .shape("Office files, see the website or the ", 16.0);
    let word = sheet.shaper.shape("last page", 16.0).width;
    sheet.marks.links.push(Link {
        rect: Rect::new(LEFT + before.width, area.y, word, area.h),
        target: Target::Named("end".into()),
        description: String::new(),
    });
    sheet.line(nepali, NEPALI, 16.0, false);
    for number in 1..=2 {
        let item = pdf.add_element(Some(list), Element::new(Role::ListItem));
        let label = pdf.add_element(Some(item), Element::new(Role::Label));
        let body = pdf.add_element(Some(item), Element::new(Role::ListBody));
        let area = sheet.text(LEFT, &format!("{number}."), 16.0, false);
        sheet.marks.content.push((Content::Area(area), label));
        let area = sheet.text(LEFT + 30.0, &format!("Point {number}"), 16.0, false);
        sheet.marks.content.push((Content::Area(area), body));
        sheet.y += 26.0;
    }
    sheet.add_to(&mut pdf);

    let heading = pdf.add_element(None, Element::new(Role::Heading(2)));
    let table = pdf.add_element(None, Element::new(Role::Table));
    let mut sheet = Sheet::new();
    sheet.line(heading, "Numbers", 20.0, true);
    for (row, cells) in [["Name", "Count"], ["काठमाडौँ", "12"], ["Total 12", ""]]
        .iter()
        .enumerate()
    {
        let line = pdf.add_element(Some(table), Element::new(Role::Row));
        for (column, text) in cells.iter().enumerate() {
            let columns = if row == 2 { 2 } else { 1 };
            let role = match row {
                0 => Role::HeaderCell {
                    names: Names::Column,
                    columns,
                    rows: 1,
                },
                _ => Role::Cell { columns, rows: 1 },
            };
            if row == 2 && column == 1 {
                continue;
            }
            let cell = pdf.add_element(Some(line), Element::new(role));
            let area = Rect::new(LEFT + 200.0 * column as f32, sheet.y, 200.0, 28.0);
            sheet.text(area.x + 5.0, text, 16.0, row == 0);
            sheet.marks.content.push((Content::Area(area), cell));
        }
        let (from, to) = (Point::new(LEFT, sheet.y), Point::new(LEFT + 400.0, sheet.y));
        sheet.list.items.push(Item::Line {
            from,
            to,
            width: 1.0,
            color: Color(0xFF),
        });
        sheet.y += 28.0;
    }
    let alt = "A square of colours";
    let picture = pdf.add_element(None, Element::with_alt(Role::Figure, alt));
    for media in ["dots", "same dots"] {
        let rect = Rect::new(LEFT, sheet.y + 20.0, 128.0, 128.0);
        sheet.marks.content.push((Content::Area(rect), picture));
        sheet.list.items.push(Item::Image {
            rect,
            media: media.into(),
        });
        sheet.y += 150.0;
    }
    sheet.add_to(&mut pdf);

    let heading = pdf.add_element(None, Element::new(Role::Heading(1)));
    let mut sheet = Sheet::new();
    let end = Place {
        page: 2,
        at: Point::new(0.0, sheet.y),
    };
    pdf.add_place("end", end);
    sheet.line(heading, "The end", 28.0, true);
    sheet.add_to(&mut pdf);

    for (level, title, page, y) in [
        (1, "Annual report", 0, 126.0),
        (2, "Numbers", 1, 96.0),
        (1, "अन्त्य", 2, 96.0),
    ] {
        let at = Point::new(0.0, y);
        pdf.add_bookmark(Bookmark {
            level,
            title: title.into(),
            target: Target::Place(Place { page, at }),
        });
    }
    pdf.add_bookmark(Bookmark {
        level: 1,
        title: "Nowhere".into(),
        target: Target::Named("nowhere".into()),
    });
    pdf.set_page_labels(vec![
        PageLabels {
            first_page: 1,
            style: LabelStyle::Numbers,
            prefix: "A-".into(),
            start: 5,
        },
        PageLabels {
            first_page: 0,
            style: LabelStyle::Roman,
            prefix: String::new(),
            start: 1,
        },
    ]);
    pdf.finish().unwrap()
}

fn small() -> Options {
    Options {
        small: true,
        ..Options::default()
    }
}

fn get(document: &Document, dict: &Dict, path: &str) -> Object {
    let mut dict = dict.clone();
    let mut value = Object::Null;
    for key in path.split('/') {
        value = document.lookup(&dict, key).unwrap();
        dict = value.as_dict().cloned().unwrap_or_default();
    }
    value
}

fn string(document: &Document, dict: &Dict, path: &str) -> String {
    let value = get(document, dict, path);
    value.as_string().map(text_string).unwrap_or_default()
}

fn page_text(document: &Document, index: usize) -> String {
    let page = document.page(index).unwrap();
    document.page_text(&page).unwrap().text()
}

/// The structure tree as text: each element with its attributes, and how many
/// marked pieces it has.
fn outline(document: &Document) -> Vec<String> {
    fn walk(
        document: &Document,
        element: &Object,
        parent: &Object,
        depth: usize,
        out: &mut Vec<String>,
    ) {
        let dict = document
            .resolve(element)
            .unwrap()
            .as_dict()
            .unwrap()
            .clone();
        assert_eq!(dict.get("P"), Some(parent));
        let tag = dict.get("S").unwrap().as_name().unwrap().to_vec();
        let mut line = "  ".repeat(depth) + &String::from_utf8(tag).unwrap();
        for key in ["Alt", "Lang"] {
            let text = string(document, &dict, key);
            if !text.is_empty() {
                line += &format!(" {key}={text}");
            }
        }
        for key in ["Scope", "ColSpan", "ListNumbering"] {
            match get(document, &dict, &format!("A/{key}")) {
                Object::Name(name) => line += &format!(" {}", String::from_utf8(name).unwrap()),
                Object::Int(value) => line += &format!(" {key}={value}"),
                _ => {}
            }
        }
        let kids = match dict.get("K") {
            Some(Object::Array(kids)) => kids.clone(),
            Some(kid) => vec![kid.clone()],
            None => Vec::new(),
        };
        let at = out.len();
        out.push(String::new());
        for kid in &kids {
            match kid {
                Object::Int(_) => line += " text",
                Object::Reference(_) => walk(document, kid, element, depth + 1, out),
                Object::Dict(kid) if kid.get("Obj").is_some() => line += " link",
                Object::Dict(_) => line += " other-page",
                other => panic!("{other:?}"),
            }
        }
        out[at] = line;
    }
    let root = document.catalog().unwrap();
    let parent = root.get("StructTreeRoot").unwrap().clone();
    let Object::Array(kids) = get(document, &root, "StructTreeRoot/K") else {
        panic!("no tree");
    };
    let mut out = Vec::new();
    walk(document, &kids[0], &parent, 0, &mut out);
    out
}

#[test]
fn a_report_has_all_its_parts() {
    for options in [Options::default(), small()] {
        let document = Document::open(report(options)).unwrap();
        assert_eq!(document.page_count(), 3);
        let root = document.catalog().unwrap();

        assert_eq!(
            outline(&document),
            [
                "Document",
                "  H1 text",
                "  P text text text",
                "    Link text link",
                "    Link text link",
                "  P Lang=ne-NP text",
                "  L Decimal",
                "    LI",
                "      Lbl text",
                "      LBody text",
                "    LI",
                "      Lbl text",
                "      LBody text",
                "  H2 text",
                "  Table",
                "    TR",
                "      TH Column text",
                "      TH Column text",
                "    TR",
                "      TD text",
                "      TD text",
                "    TR",
                "      TD ColSpan=2 text",
                "  Figure Alt=A square of colours text",
                "  H1 text",
            ]
        );
        assert_eq!(get(&document, &root, "MarkInfo/Marked"), Object::Bool(true));
        assert_eq!(string(&document, &root, "Lang"), "en-US");

        let info = document.trailer().clone();
        for (key, text) in [
            ("Title", "वार्षिक Report <1>"),
            ("Author", "Sita & Ram"),
            ("Subject", "Testing"),
            ("Keywords", "one, दुई"),
            ("CreationDate", "D:20261231235959Z"),
            ("ModDate", "D:20270101000000Z"),
        ] {
            assert_eq!(string(&document, &info, &format!("Info/{key}")), text);
        }

        // Bookmarks: two at the top, one below the first, none to nowhere.
        let top = get(&document, &root, "Outlines");
        let top = top.as_dict().unwrap();
        assert_eq!(top.get("Count"), Some(&Object::Int(3)));
        assert_eq!(string(&document, top, "First/Title"), "Annual report");
        assert_eq!(string(&document, top, "First/First/Title"), "Numbers");
        assert_eq!(get(&document, top, "First/First/Next"), Object::Null);
        assert_eq!(string(&document, top, "First/Next/Title"), "अन्त्य");
        assert_eq!(string(&document, top, "Last/Title"), "अन्त्य");
        let Object::Array(goal) = get(&document, top, "Last/Dest") else {
            panic!("no goal");
        };
        let last = document.page(2).unwrap().dict;
        assert_eq!(document.resolve(&goal[0]).unwrap(), Object::Dict(last));
        // 96 pixels from the top are 72 points: 792 - 72.
        assert_eq!(goal[3], Object::Int(720));

        let labels = get(&document, &root, "PageLabels/Nums");
        let labels = labels.as_array().unwrap();
        assert_eq!((&labels[0], &labels[2]), (&Object::Int(0), &Object::Int(1)));
        let second = labels[3].as_dict().unwrap();
        assert_eq!(string(&document, second, "P"), "A-");
        assert_eq!(second.get("St"), Some(&Object::Int(5)));

        // Links.
        let page = document.page(0).unwrap().dict;
        let links = document.lookup(&page, "Annots").unwrap();
        let links: Vec<Dict> = links
            .as_array()
            .unwrap()
            .iter()
            .map(|link| document.resolve(link).unwrap().as_dict().unwrap().clone())
            .collect();
        let address = string(&document, &links[0], "A/URI");
        assert_eq!(address, "https://example.org/a%20b?c=(d)");
        assert_eq!(string(&document, &links[0], "Contents"), "The website");
        assert_eq!(string(&document, &links[1], "Contents"), "last page");
        assert_eq!(
            document.lookup(&links[1], "Dest").unwrap(),
            Object::Array(goal)
        );

        // Text as it was typed, in the order of reading.
        let text = page_text(&document, 0);
        assert!(text.contains("Office files, see the website or the last page."));
        assert!(text.contains(NEPALI), "{text}");
        assert!(page_text(&document, 1).contains("काठमाडौँ"));
    }
}

/// The parent tree leads from each marked piece and link back to its element.
#[test]
fn the_parent_tree_is_right() {
    let document = Document::open(report(small())).unwrap();
    let root = document.catalog().unwrap();
    let entries = get(&document, &root, "StructTreeRoot/ParentTree/Nums");
    let entries: Vec<(i64, Object)> = entries
        .as_array()
        .unwrap()
        .chunks(2)
        .map(|pair| {
            (
                pair[0].as_int().unwrap(),
                document.resolve(&pair[1]).unwrap(),
            )
        })
        .collect();
    let keys: Vec<i64> = entries.iter().map(|entry| entry.0).collect();
    assert_eq!(keys, [0, 1, 2, 3, 4]);
    for (index, entry) in entries.iter().enumerate().take(3) {
        let page = document.page(index).unwrap();
        assert_eq!(
            page.dict.get("StructParents"),
            Some(&Object::Int(index as i64))
        );
        let content = String::from_utf8(document.page_content(&page).unwrap()).unwrap();
        let owners = entry.1.as_array().unwrap();
        assert_eq!(content.matches("/MCID ").count(), owners.len());
        for (number, owner) in owners.iter().enumerate() {
            let element = document.resolve(owner).unwrap();
            let element = element.as_dict().unwrap();
            let tag = element.get("S").unwrap().as_name().unwrap();
            let tag = String::from_utf8_lossy(tag);
            assert!(content.contains(&format!("/{tag} << /MCID {number} >> BDC")));
        }
        assert_eq!(
            content.matches("BDC").count() + content.matches("BMC").count(),
            content.matches("EMC").count()
        );
    }
    let page = document.page(0).unwrap().dict;
    let links = document.lookup(&page, "Annots").unwrap();
    for (index, link) in links.as_array().unwrap().iter().enumerate() {
        let dict = document.resolve(link).unwrap();
        let key = dict.as_dict().unwrap().get("StructParent").cloned();
        assert_eq!(key, Some(Object::Int(3 + index as i64)));
        let owner = entries[3 + index].1.as_dict().unwrap().clone();
        assert!(owner.get("S").unwrap().as_name() == Some(b"Link"));
    }
}

#[test]
fn small_files_are_smaller_and_say_the_same() {
    let plain = report(Options::default());
    let small = report(small());
    assert!(
        small.len() * 2 < plain.len(),
        "{} {}",
        small.len(),
        plain.len()
    );
    let count = |data: &[u8], what: &[u8]| data.windows(what.len()).filter(|w| *w == what).count();
    assert_eq!(count(&plain, b"/Subtype /Image"), 2);
    assert_eq!(count(&small, b"/Subtype /Image"), 1);
    let (plain, small) = (
        Document::open(plain).unwrap(),
        Document::open(small).unwrap(),
    );
    for page in 0..3 {
        assert_eq!(page_text(&plain, page), page_text(&small, page));
    }
}

/// Pictures come out as they went in, whatever way they are stored.
#[test]
fn small_pictures_keep_every_pixel() {
    let size = 37u32;
    let photo: Vec<u8> = (0..size * size)
        .flat_map(|i| {
            let (x, y) = ((i % size) as f32, (i / size) as f32);
            let wave = |f: f32| (127.0 + 120.0 * (x * f + y * 0.1).sin()) as u8;
            [wave(0.1), wave(0.2), wave(0.05), 255]
        })
        .collect();
    let gray: Vec<u8> = photo
        .chunks(4)
        .flat_map(|p| [p[0], p[0], p[0], p[1]])
        .collect();
    let drawing: Vec<u8> = (0..size * size)
        .flat_map(|i| {
            if i % 7 < 3 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 90, 255]
            }
        })
        .collect();
    for (pixels, space, channels) in [
        (&photo, "DeviceRGB", 3),
        (&gray, "DeviceGray", 1),
        (&drawing, "DeviceRGB", 3),
    ] {
        let mut pdf = PdfExport::new();
        pdf.set_options(small()).unwrap();
        pdf.add_picture("a", Picture::rgba(size, size, pixels).unwrap());
        let list = DisplayList {
            items: vec![Item::Image {
                rect: Rect::new(0.0, 0.0, 100.0, 100.0),
                media: "a".into(),
            }],
        };
        pdf.add_page(100.0, 100.0, 1.0, &list, &[]).unwrap();
        let document = Document::open(pdf.finish().unwrap()).unwrap();
        let page = document.page(0).unwrap();
        let image = get(&document, &page.resources, "XObject/Im0");
        let image = image.as_stream().unwrap();
        assert_eq!(
            image.dict.get("ColorSpace").unwrap().as_name(),
            Some(space.as_bytes())
        );
        let expected: Vec<u8> = pixels
            .chunks(4)
            .flat_map(|p| &p[..channels])
            .copied()
            .collect();
        let decoded = document.decode(image).unwrap();
        assert!(matches!(decoded, ed_pdf_read::Decoded::Data(data) if data == expected));
        if let Object::Stream(mask) = get(&document, &image.dict, "SMask") {
            let expected: Vec<u8> = pixels.chunks(4).map(|p| p[3]).collect();
            let decoded = document.decode(&mask).unwrap();
            assert!(matches!(decoded, ed_pdf_read::Decoded::Data(data) if data == expected));
        }
    }
}

fn protected(user: &str, owner: &str) -> Vec<u8> {
    let allowed = Allowed {
        copy: false,
        change: false,
        assemble: false,
        annotate: false,
        ..Allowed::default()
    };
    report(Options {
        protection: Some(Protection {
            user_password: user.into(),
            owner_password: owner.into(),
            allowed,
        }),
        ..Options::default()
    })
}

#[test]
fn passwords_protect_the_file() {
    let data = protected("पासवर्ड 1", "owner");
    let open = |password: &str| Document::open_protected(data.clone(), Limits::default(), password);
    assert!(matches!(open(""), Err(ed_pdf_read::Error::Encrypted)));
    assert!(matches!(open("Owner"), Err(ed_pdf_read::Error::Encrypted)));
    for (password, is_owner) in [("पासवर्ड 1", false), ("owner", true)] {
        let document = open(password).unwrap();
        assert!(page_text(&document, 0).contains(NEPALI));
        let info = document.trailer().clone();
        assert_eq!(string(&document, &info, "Info/Author"), "Sita & Ram");
        let allowed = document.permissions();
        assert!(allowed.print && allowed.fill_forms);
        for right in [
            allowed.copy,
            allowed.change,
            allowed.assemble,
            allowed.annotate,
        ] {
            assert_eq!(right, is_owner);
        }
    }
    // Nothing is readable, and no two files are alike.
    for word in [&b"Sita"[..], b"Annual", b"example.org"] {
        assert!(!data.windows(word.len()).any(|part| part == word));
    }
    assert_ne!(data, protected("पासवर्ड 1", "owner"));

    // Without a password for opening it only asks to keep to the rights.
    let document = Document::open(protected("", "")).unwrap();
    assert!(!document.permissions().copy);
}

#[test]
fn archives_have_what_pdf_a_asks_for() {
    let options = Options {
        small: true,
        pdf_a: true,
        protection: None,
    };
    let document = Document::open(report(options.clone())).unwrap();
    let root = document.catalog().unwrap();
    let Object::Stream(xmp) = get(&document, &root, "Metadata") else {
        panic!("no metadata");
    };
    assert_eq!(xmp.dict.get("Filter"), None);
    let ed_pdf_read::Decoded::Data(xmp) = document.decode(&xmp).unwrap() else {
        panic!("a picture");
    };
    let xmp = String::from_utf8(xmp).unwrap();
    for part in [
        "<pdfaid:part>2</pdfaid:part>",
        "<pdfaid:conformance>B</pdfaid:conformance>",
        "वार्षिक Report &lt;1&gt;",
        "Sita &amp; Ram",
        "<xmp:CreateDate>2026-12-31T23:59:59Z</xmp:CreateDate>",
    ] {
        assert!(xmp.contains(part), "{part}");
    }
    let intents = get(&document, &root, "OutputIntents");
    let intent = intents.as_array().unwrap()[0].as_dict().unwrap().clone();
    assert!(matches!(
        get(&document, &intent, "DestOutputProfile"),
        Object::Stream(_)
    ));

    let mut pdf = PdfExport::new();
    let both = Options {
        protection: Some(Protection::default()),
        ..options.clone()
    };
    assert!(matches!(
        pdf.set_options(both),
        Err(Error::InvalidOptions(_))
    ));
    pdf.add_page(10.0, 10.0, 1.0, &DisplayList::default(), &[])
        .unwrap();
    assert!(matches!(
        pdf.set_options(options),
        Err(Error::InvalidOptions(_))
    ));
}

#[test]
fn a_page_that_fails_leaves_no_trace() {
    let mut pdf = PdfExport::new();
    let element = pdf.add_element(None, Element::new(Role::Figure));
    let marks = PageMarks {
        content: vec![(Content::Items(0..9), element)],
        ..PageMarks::default()
    };
    let rect = |w| Item::Rect {
        rect: Rect::new(1.0, 1.0, w, 5.0),
        color: Color(0xFF),
    };
    let bad = DisplayList {
        items: vec![rect(5.0), rect(f32::NAN)],
    };
    assert!(
        pdf.add_marked_page(9.0, 9.0, 1.0, &bad, &[], &marks)
            .is_err()
    );
    let good = DisplayList {
        items: vec![rect(5.0)],
    };
    pdf.add_marked_page(9.0, 9.0, 1.0, &good, &[], &marks)
        .unwrap();
    let document = Document::open(pdf.finish().unwrap()).unwrap();
    assert_eq!(outline(&document), ["Document", "  Figure text"]);

    let mut other = PdfExport::new();
    let error = other.add_marked_page(9.0, 9.0, 1.0, &good, &[], &marks);
    assert_eq!(error, Err(Error::UnknownElement));
}

/// An element over two pages, and one inside a line.
#[test]
fn elements_may_go_on_and_lie_in_one_another() {
    let mut pdf = PdfExport::new();
    for (index, face) in BUNDLED.iter().enumerate() {
        pdf.add_font(FontId(index as u32), face.data).unwrap();
    }
    let text = pdf.add_element(None, Element::new(Role::Paragraph));
    let word = pdf.add_element(Some(text), Element::new(Role::Span));
    for _ in 0..2 {
        let mut sheet = Sheet::new();
        sheet.text(LEFT, "one two", 16.0, false);
        sheet.marks.content = vec![(Content::Glyphs(0..7), text), (Content::Glyphs(3..5), word)];
        sheet.add_to(&mut pdf);
    }
    let document = Document::open(pdf.finish().unwrap()).unwrap();
    let lines = outline(&document);
    assert_eq!(
        lines,
        [
            "Document",
            "  P text text other-page other-page",
            "    Span text other-page",
        ]
    );
    // The word comes after the first piece of the line, not before it.
    let root = document.catalog().unwrap();
    let Object::Array(kids) = get(&document, &root, "StructTreeRoot/K") else {
        panic!("no tree");
    };
    let top = document.resolve(&kids[0]).unwrap();
    let kids = get(&document, top.as_dict().unwrap(), "K/K");
    assert_eq!(kids.as_array().unwrap()[0], Object::Int(0));
    assert!(matches!(kids.as_array().unwrap()[1], Object::Reference(_)));
}

fn nepali_lines() -> Vec<u8> {
    let mut pdf = PdfExport::new();
    for (index, face) in BUNDLED.iter().enumerate() {
        pdf.add_font(FontId(index as u32), face.data).unwrap();
    }
    let mut sheet = Sheet::new();
    for line in NEPALI_TEXT {
        sheet.text(LEFT, line, 14.0, false);
        sheet.y += 24.0;
    }
    sheet.add_to(&mut pdf);
    pdf.finish().unwrap()
}

#[test]
fn devanagari_reads_back_letter_for_letter() {
    let document = Document::open(nepali_lines()).unwrap();
    assert_eq!(page_text(&document, 0).trim_end(), NEPALI_TEXT.join("\n"));
}

/// Writes the report in every way to `NX_PDF_SAMPLES`, to look at it with
/// other programs.
#[test]
#[ignore = "writes files for other readers"]
fn samples_for_other_readers() {
    let Some(folder) = std::env::var_os("NX_PDF_SAMPLES") else {
        return;
    };
    let write = |name: &str, data: Vec<u8>| {
        std::fs::write(std::path::Path::new(&folder).join(name), data).unwrap();
    };
    write("plain.pdf", report(Options::default()));
    write("small.pdf", report(small()));
    write(
        "archive.pdf",
        report(Options {
            small: true,
            pdf_a: true,
            protection: None,
        }),
    );
    write("nepali.pdf", nepali_lines());
    write("nepali.txt", NEPALI_TEXT.join("\n").into_bytes());
    write("protected.pdf", protected("user-pw", "owner-pw"));
    write("rights.pdf", protected("", "owner-pw"));
}

/// How long 300 pages take, and how large they are.
#[test]
#[ignore = "a measurement"]
fn speed_of_300_tagged_pages() {
    for (name, options) in [("plain", Options::default()), ("small", small())] {
        let mut pdf = PdfExport::new();
        pdf.set_options(options).unwrap();
        for (index, face) in BUNDLED.iter().enumerate() {
            pdf.add_font(FontId(index as u32), face.data).unwrap();
        }
        let mut spent = std::time::Duration::ZERO;
        for page in 0..300 {
            let mut sheet = Sheet::new();
            for line in 0..40 {
                let element = pdf.add_element(None, Element::new(Role::Paragraph));
                let text = if line % 2 == 0 {
                    format!("{page} {line} The quick brown fox jumps over the lazy dog again")
                } else {
                    format!("{page} {line} {NEPALI}")
                };
                sheet.line(element, &text, 14.0, false);
            }
            let start = std::time::Instant::now();
            sheet.add_to(&mut pdf);
            spent += start.elapsed();
        }
        let start = std::time::Instant::now();
        let data = pdf.finish().unwrap();
        println!(
            "{name}: pages {spent:?}, file {:?}, {} KB",
            start.elapsed(),
            data.len() / 1024
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn any_structure_gives_a_file_that_opens(
        parents in prop::collection::vec((any::<prop::sample::Index>(), 0usize..12), 1..20),
        areas in prop::collection::vec((0.0f32..500.0, 0.0f32..200.0, 0.0f32..300.0, any::<prop::sample::Index>()), 0..12),
        links in prop::collection::vec((0.0f32..500.0, 0.0f32..200.0, 0usize..4), 0..5),
        levels in prop::collection::vec(any::<u8>(), 0..60),
        is_small: bool,
    ) {
        let mut pdf = PdfExport::new();
        pdf.set_options(Options { small: is_small, ..Options::default() }).unwrap();
        for (index, face) in BUNDLED.iter().enumerate().take(2) {
            pdf.add_font(FontId(index as u32), face.data).unwrap();
        }
        let cell = Role::Cell { columns: 2, rows: 3 };
        let roles = [
            Role::Section, Role::Heading(9), Role::Paragraph, Role::Quote, Role::Figure,
            Role::Formula, Role::Note, Role::Span, cell, Role::Row, Role::Table, Role::Link,
        ];
        let mut ids: Vec<ElementId> = Vec::new();
        for (parent, role) in parents {
            let parent = parent.index(ids.len() + 1).checked_sub(1).map(|index| ids[index]);
            ids.push(pdf.add_element(parent, Element::with_alt(roles[role], "x")));
        }
        for page in 0..2 {
            let mut sheet = Sheet::new();
            sheet.text(LEFT, "Some words कि", 16.0, false);
            sheet.list.items.push(Item::Rect { rect: Rect::new(5.0, 5.0, 90.0, 9.0), color: Color(0xFF) });
            for (x, y, w, id) in &areas {
                let area = Rect::new(*x, *y, *w, 60.0);
                sheet.marks.content.push((Content::Area(area), ids[id.index(ids.len())]));
            }
            for (x, y, target) in &links {
                sheet.marks.links.push(Link {
                    rect: Rect::new(*x, *y, 50.0, 60.0),
                    target: Target::Place(Place { page: page + target, at: Point::new(0.0, 0.0) }),
                    description: String::new(),
                });
            }
            sheet.add_to(&mut pdf);
        }
        for level in &levels {
            let target = Target::Place(Place { page: 1, at: Point::new(0.0, 0.0) });
            pdf.add_bookmark(Bookmark { level: *level, title: "b".into(), target });
        }
        let document = Document::open(pdf.finish().unwrap()).unwrap();
        let text = page_text(&document, 1);
        prop_assert_eq!(text.trim(), "Some words कि");
        outline(&document);
        // Every bookmark is reached once.
        let root = document.catalog().unwrap();
        let mut waiting = vec![get(&document, &root, "Outlines/First")];
        let mut count = 0;
        while let Some(bookmark) = waiting.pop() {
            if let Object::Dict(bookmark) = bookmark {
                count += 1;
                waiting.push(document.lookup(&bookmark, "First").unwrap());
                waiting.push(document.lookup(&bookmark, "Next").unwrap());
            }
        }
        prop_assert_eq!(count, levels.len());
    }
}
