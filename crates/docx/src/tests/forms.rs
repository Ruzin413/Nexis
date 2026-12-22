//! Content controls, watermarks, page borders, the paper's colour and
//! document properties. `forms.docx` was made in Word by `word_check.ps1`.

use super::*;

fn run(doc: &mut Doc, ops: Vec<DocOp>) {
    for op in ops {
        doc.apply(&op).unwrap();
    }
}

fn word_file() -> Vec<u8> {
    data_file("forms.docx")
}

fn control(doc: &Doc, n: usize) -> (Pos, Control) {
    let (at, c) = doc.controls()[n];
    (at, c.clone())
}

fn set(doc: &mut Doc, n: usize, change: impl FnOnce(&mut Control) -> bool) {
    let (at, mut c) = control(doc, n);
    assert!(change(&mut c));
    let ops = doc.set_control(at, c).unwrap();
    assert!(!ops.is_empty());
    run(doc, ops);
}

fn body(bytes: &[u8]) -> String {
    part_text(bytes, "/word/document.xml")
}

#[test]
fn reads_what_word_wrote() {
    let (doc, file) = open(&word_file()).unwrap();
    let all: Vec<Control> = doc.controls().into_iter().map(|(_, c)| c.clone()).collect();
    assert_eq!(all.len(), 6);
    assert_eq!(all[0].kind, ControlKind::Text { lines: false });
    assert_eq!(
        (all[0].title.as_str(), all[0].tag.as_str()),
        ("Full name", "name")
    );
    assert!(all[0].placeholder);
    assert_eq!(all[0].text, "Click or tap here to enter text.");
    let tick = ControlKind::CheckBox {
        checked: true,
        on: '☒',
        off: '☐',
    };
    assert_eq!((&all[1].kind, all[1].text.as_str()), (&tick, "☒"));
    let item = |shown: &str, value: &str| ChoiceItem {
        shown: shown.into(),
        value: value.into(),
    };
    let items = vec![item("Red", "r"), item("Green", "g")];
    assert_eq!(all[2].kind, ControlKind::Choice { items, free: false });
    assert_eq!((all[2].chosen(), all[2].text.as_str()), (Some(1), "Green"));
    let items = vec![item("Small", "s")];
    assert_eq!(all[3].kind, ControlKind::Choice { items, free: true });
    assert_eq!((all[3].chosen(), all[3].text.as_str()), (None, "huge"));
    assert!(all[3].fixed && !all[3].locked);
    let day = ControlKind::Date {
        value: Some("2024-03-05".into()),
        format: "d MMMM yyyy".into(),
    };
    assert_eq!((&all[4].kind, all[4].text.as_str()), (&day, "5 March 2024"));
    assert!(all[5].locked && !all[5].fixed);
    assert_eq!(all[5].text, "alone");
    // The control around a paragraph is in a paragraph now.
    assert_eq!(doc.body().len(), 8);

    let mark = doc.watermark().unwrap();
    let plain = Watermark {
        origin: mark.origin.clone(),
        ..Watermark::new("DRAFT")
    };
    assert_eq!(*mark, plain);
    // Word made it 412 by 247.2 points on this page.
    let (w, h) = mark.extent(&doc.page);
    assert!(
        (w - 412.0).abs() < 2.0 && (h - 247.2).abs() < 2.0,
        "{w} {h}"
    );

    let red = PageBorder {
        line: BorderLine::Double,
        width: 6,
        space: 24,
        color: Some(0xFF0000),
        shadow: false,
    };
    assert_eq!(doc.page.borders, PageBorders::boxed(red));
    // Its colour is in the file, but the settings do not show it.
    assert_eq!(doc.page.background, None);
    let p = &doc.properties;
    let texts = [
        &p.title,
        &p.subject,
        &p.author,
        &p.keywords,
        &p.comments,
        &p.category,
        &p.company,
        &p.manager,
        &p.created,
    ];
    let right = [
        "Form",
        "A subject",
        "A. Writer",
        "one, two",
        "said & done",
        "Forms",
        "Nexis",
        "The boss",
        "2026-12-22T11:06:00Z",
    ];
    assert_eq!(texts, right.each_ref().map(|s| s.to_string()).each_ref());
    assert!(changed_parts(&word_file(), &file.save(&doc).unwrap()).is_empty());
}

/// Every control filled in, and new borders, colour, watermark and title.
pub(super) fn edited() -> Vec<u8> {
    let (mut doc, file) = open(&word_file()).unwrap();
    set(&mut doc, 0, |c| c.set_text("राम & Sita"));
    set(&mut doc, 1, |c| c.set_checked(false));
    set(&mut doc, 2, |c| c.choose(0));
    set(&mut doc, 3, |c| c.set_text("Small"));
    set(&mut doc, 4, |c| c.set_date("2026-12-22"));
    let mut page = doc.page;
    page.borders.pages = BorderPages::First;
    page.borders.right = None;
    page.background = Some(0xDDEEFF);
    let mut properties = doc.properties.clone();
    properties.title = "शीर्षक <2>".into();
    properties.subject = String::new();
    properties.status = "Final".into();
    let mut ops = vec![
        DocOp::SetPage(page),
        DocOp::SetProperties(Box::new(properties)),
    ];
    let mark = Watermark {
        color: 0xFF0000,
        diagonal: false,
        ..Watermark::new("गोप्य")
    };
    ops.extend(doc.set_watermark(Some(&mark)));
    run(&mut doc, ops);
    file.save(&doc).unwrap()
}

#[test]
fn changes_only_what_was_filled_in() {
    let bytes = edited();
    let xml = body(&bytes);
    // The rest of each control stays: its id, its place for the prompt.
    let name = "<w:alias w:val=\"Full name\"/><w:tag w:val=\"name\"/>\
<w:id w:val=\"-954858146\"/><w:placeholder><w:docPart w:val=\"DefaultPlaceholder_-1854013440\"/>\
</w:placeholder><w:text/></w:sdtPr><w:sdtContent>";
    assert!(xml.contains(name), "{xml}");
    assert!(xml.contains("राम &amp; Sita"));
    assert!(!xml.contains("PlaceholderText"));
    assert!(xml.contains("<w14:checkbox><w14:checked w14:val=\"0\"/>"));
    assert!(xml.contains("w:hint=\"eastAsia\"/></w:rPr><w:t>☐</w:t>"));
    assert!(xml.contains("<w:date w:fullDate=\"2026-12-22T00:00:00Z\"><w:dateFormat"));
    assert!(xml.contains("<w:background w:color=\"DDEEFF\"/><w:body>"));
    assert!(xml.contains("<w:pgBorders w:offsetFrom=\"page\" w:display=\"firstPage\">"));
    // The control nobody touched is as it was, around its paragraph.
    let before = body(&word_file());
    let from = before
        .find("<w:sdt><w:sdtPr><w:id w:val=\"-1499571802\"")
        .unwrap();
    let to = from + before[from..].find("</w:sdt>").unwrap() + 8;
    assert!(xml.contains(&before[from..to]));
    let settings = part_text(&bytes, "/word/settings.xml");
    assert!(settings.contains("<w:zoom w:percent=\"100\"/><w:displayBackgroundShape/>"));

    let (doc, _) = open(&bytes).unwrap();
    let texts: Vec<String> = doc.controls().iter().map(|(_, c)| c.text.clone()).collect();
    let right = [
        "राम & Sita",
        "☐",
        "Red",
        "Small",
        "22 December 2026",
        "alone",
    ];
    assert_eq!(texts, right);
    assert_eq!(control(&doc, 2).1.chosen(), Some(0));
    assert!(!control(&doc, 0).1.placeholder);
    assert_eq!(doc.page.background, Some(0xDDEEFF));
    assert_eq!(doc.page.borders.pages, BorderPages::First);
    assert_eq!(doc.page.borders.right, None);
    assert_eq!(doc.page.borders.top.unwrap().line, BorderLine::Double);
    assert_eq!(doc.watermarks().len(), 1);
    let mark = doc.watermark().unwrap();
    assert_eq!((mark.text.as_str(), mark.color), ("गोप्य", 0xFF0000));
    assert!(!mark.diagonal && mark.faded);
    let p = &doc.properties;
    assert_eq!((p.title.as_str(), p.subject.as_str()), ("शीर्षक <2>", ""));
    assert_eq!(
        (p.status.as_str(), p.author.as_str()),
        ("Final", "A. Writer")
    );
}

/// A form made from nothing, with every kind of control.
pub(super) fn made_here() -> Doc {
    let mut doc = blank();
    let first = doc.body()[0];
    let mut name = Control::text_field();
    name.title = "नाम".into();
    name.tag = "name & \"more\"".into();
    let mut note = Control::text_field();
    note.kind = ControlKind::Text { lines: true };
    assert!(note.set_text("two\nlines"));
    let mut size = Control::choice(&["Small", "Large", "ठूलो"], false);
    assert!(size.choose(2));
    let mut day = Control::date("dddd, d MMMM yyyy");
    assert!(day.set_date("2026-12-22"));
    let mut fixed = Control::check_box(false);
    fixed.fixed = true;
    let all = [
        name,
        note,
        Control::check_box(true),
        fixed,
        size,
        Control::choice(&["One", "Two"], true),
        day,
        Control::date("yyyy-MM-dd"),
    ];
    for c in all.into_iter().rev() {
        let ops = doc.insert_control(Pos::new(first, 0), c).unwrap();
        run(&mut doc, ops);
    }
    let green = PageBorder {
        line: BorderLine::Wave,
        width: 12,
        color: Some(0x00AA00),
        ..PageBorder::default()
    };
    let mut page = doc.page;
    page.borders = PageBorders::boxed(green);
    page.background = Some(0xFFF8E0);
    let mut ops = vec![
        DocOp::SetPage(page),
        DocOp::SetProperties(Box::new(Properties {
            title: "A form".into(),
            author: "Nexis".into(),
            keywords: "form, फारम".into(),
            comments: "made here".into(),
            company: "Nexis & co".into(),
            created: "2026-12-22T08:30:00Z".into(),
            modified: "not a time".into(),
            ..Properties::default()
        })),
    ];
    ops.extend(doc.set_watermark(Some(&Watermark::new("CONFIDENTIAL"))));
    run(&mut doc, ops);
    doc
}

#[test]
fn a_form_made_here_reads_back() {
    let doc = made_here();
    let (back, _) = open(&save_new(&doc).unwrap()).unwrap();
    let bare = |d: &Doc| -> Vec<Control> {
        let all = d.controls().into_iter().map(|(_, c)| c.clone());
        all.map(|c| Control { origin: None, ..c }).collect()
    };
    assert_eq!(bare(&back).len(), 8);
    assert_eq!(bare(&back), bare(&doc));
    assert_eq!(control(&back, 6).1.text, "Tuesday, 22 December 2026");
    assert_eq!(back.page.borders, doc.page.borders);
    assert_eq!(back.page.background, Some(0xFFF8E0));
    let mark = back.watermark().unwrap();
    let made = Watermark {
        origin: mark.origin.clone(),
        ..Watermark::new("CONFIDENTIAL")
    };
    assert_eq!(*mark, made);
    let written = Properties {
        modified: String::new(),
        ..doc.properties.clone()
    };
    assert_eq!(back.properties, written);
}

#[test]
fn background_and_borders_go_again() {
    let bytes = save_new(&made_here()).unwrap();
    let (mut doc, file) = open(&bytes).unwrap();
    let mut page = doc.page;
    page.borders = PageBorders::default();
    page.background = None;
    let mut ops = vec![DocOp::SetPage(page)];
    ops.extend(doc.set_watermark(None));
    run(&mut doc, ops);
    let saved = file.save(&doc).unwrap();
    let xml = body(&saved);
    assert!(!xml.contains("pgBorders") && !xml.contains("w:background"));
    let (back, _) = open(&saved).unwrap();
    assert_eq!(back.watermark(), None);
    assert_eq!(back.controls().len(), 8);
}

/// The fixture with this markup in place of its body.
fn with_body(inner: &str) -> Vec<u8> {
    let mut p = Package::open(&fixture()).unwrap();
    let xml = document();
    let from = xml.find("<w:body>").unwrap() + 8;
    let to = xml.rfind("<w:sectPr").unwrap();
    let new = format!("{}{inner}{}", &xml[..from], &xml[to..]);
    let ct = p.content_type("/word/document.xml").unwrap().to_string();
    p.set_part("/word/document.xml", &ct, new).unwrap();
    p.save().unwrap()
}

#[test]
fn controls_the_model_cannot_hold_stay_whole() {
    let run_of = |t: &str| format!("<w:r><w:t>{t}</w:t></w:r>");
    let bold = "<w:r><w:rPr><w:b/></w:rPr><w:t>bold</w:t></w:r>";
    let sdt = |pr: &str, inner: &str| {
        format!("<w:sdt><w:sdtPr>{pr}</w:sdtPr><w:sdtContent>{inner}</w:sdtContent></w:sdt>")
    };
    let bound = sdt("<w:dataBinding w:xpath=\"a\"/><w:text/>", &run_of("bound"));
    let mixed = sdt("", &format!("{}{bold}", run_of("mixed ")));
    let nested = sdt("<w:text/>", &sdt("<w:text/>", &run_of("in")));
    let two = sdt("<w:date/>", "<w:p/><w:p/>");
    let rich = sdt("<w:alias w:val=\"r\"/>", &run_of("rich"));
    let inner = format!(
        "<w:p>{bound}{mixed}{nested}{rich}</w:p>{two}<w:p>{}</w:p>",
        run_of("end")
    );
    let bytes = with_body(&inner);
    let (mut doc, file) = open(&bytes).unwrap();
    let p = doc.paragraph(doc.body()[0]).unwrap();
    let opaque = "content control";
    assert_eq!(kinds(p), [opaque, opaque, opaque, "control"]);
    assert!(matches!(doc.block(doc.body()[1]), Some(Block::Opaque(_))));
    let at = Pos::new(doc.body()[0], 0);
    let f = CharFormat::default();
    doc.apply(&DocOp::insert_text(at, "x", f)).unwrap();
    let xml = body(&file.save(&doc).unwrap());
    for whole in [&bound, &mixed, &nested, &rich, &two] {
        assert!(xml.contains(whole.as_str()), "{whole}\n{xml}");
    }
}

#[test]
fn a_control_can_be_tracked_and_formatted() {
    let bytes = with_body(
        "<w:p><w:del w:id=\"5\" w:author=\"A\"><w:sdt><w:sdtPr><w:text/></w:sdtPr><w:sdtContent>\
<w:r><w:delText>gone</w:delText></w:r></w:sdtContent></w:sdt></w:del></w:p><w:p><w:sdt><w:sdtPr>\
<w:id w:val=\"7\"/><w:text/></w:sdtPr><w:sdtContent><w:r><w:t>here</w:t></w:r></w:sdtContent></w:sdt></w:p>",
    );
    let (mut doc, file) = open(&bytes).unwrap();
    let (gone, c) = control(&doc, 0);
    assert_eq!(c.text, "gone");
    let mut f = doc
        .paragraph(gone.block)
        .unwrap()
        .text
        .format_at(0)
        .unwrap()
        .clone();
    assert!(f.deleted.is_some());
    // Taken back, its text is ordinary text again.
    f.deleted = None;
    let len = OBJECT.len_utf8();
    let back = DocOp::SetSpans {
        at: gone,
        spans: vec![Span { len, format: f }],
    };
    let (here, _) = control(&doc, 1);
    let bold = DocOp::FormatText {
        at: here,
        len,
        props: vec![CharProp::Bold(Some(true))],
    };
    run(&mut doc, vec![back, bold]);
    let xml = body(&file.save(&doc).unwrap());
    assert!(
        xml.contains("<w:t>gone</w:t>") && !xml.contains("delText"),
        "{xml}"
    );
    assert!(xml.contains("<w:id w:val=\"7\"/><w:text/></w:sdtPr>"));
    assert!(
        xml.contains("<w:rPr><w:b/></w:rPr><w:t>here</w:t>"),
        "{xml}"
    );
}

/// A document as large as a thick book: 10,000 paragraphs, a fifth of them
/// in a list, with 1,000 fields of a form and 1,000 text boxes.
#[test]
#[ignore = "a measurement"]
fn speed_of_a_large_form() {
    let time = |what: &str, f: &mut dyn FnMut()| {
        let start = std::time::Instant::now();
        f();
        println!("{what}: {:.1} ms", start.elapsed().as_secs_f64() * 1000.0);
    };
    let mut doc = blank();
    let mut last = doc.body()[0];
    let (num, ops) = doc.add_list(ListPreset::Devanagari.levels());
    run(&mut doc, ops);
    for i in 0..10_000 {
        let id = doc.new_block_id();
        let mut p = Paragraph::new(&format!("Paragraph {i} नेपाली text "), ParaFormat::default());
        if i % 5 == 0 {
            p.format.list = Some(num);
        }
        if i % 10 == 3 {
            let mut c = Control::text_field();
            c.set_text("filled in");
            p.text
                .push_object(Inline::Control(c), CharFormat::default());
        }
        let op = DocOp::insert_paragraph(Container::Body, Some(last), id, p);
        doc.apply(&op).unwrap();
        last = id;
        if i % 10 == 7 {
            let shape = Shape::default();
            let (_, ops) = doc
                .insert_shape(Pos::new(id, 0), shape, Some("boxed"))
                .unwrap();
            for op in &ops {
                doc.apply(op).unwrap();
            }
        }
    }
    let mut bytes = Vec::new();
    time("save new", &mut || bytes = save_new(&doc).unwrap());
    let mut read = None;
    time("open", &mut || read = Some(open(&bytes).unwrap()));
    let (mut doc, file) = read.unwrap();
    time("list labels", &mut || {
        assert_eq!(doc.list_labels().len(), 2_000)
    });
    time("controls", &mut || assert_eq!(doc.controls().len(), 1_000));
    time("box shapes", &mut || {
        assert_eq!(doc.box_shapes().len(), 1_000)
    });
    time("fill in one field", &mut || {
        let at = Pos::new(
            doc.body()[5_004],
            doc.paragraph(doc.body()[5_004]).unwrap().text.len() - 3,
        );
        let mut c = doc.control_at(at).unwrap().clone();
        c.set_text("other");
        for op in doc.set_control(at, c).unwrap() {
            doc.apply(&op).unwrap();
        }
    });
    time("save one edit", &mut || drop(file.save(&doc).unwrap()));
    time("set a watermark", &mut || {
        for op in doc.set_watermark(Some(&Watermark::new("DRAFT"))) {
            doc.apply(&op).unwrap();
        }
    });
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn damaged_forms_never_panic(
        part in 0..5usize,
        offset in any::<usize>(),
        junk in proptest::collection::vec(any::<u8>(), 0..12),
    ) {
        let names = [
            "/word/document.xml", "/word/header2.xml", "/word/settings.xml", "/docProps/core.xml",
            "/docProps/app.xml",
        ];
        let mut p = Package::open(&word_file()).unwrap();
        let mut bytes = p.part(names[part]).unwrap().to_vec();
        let at = offset % bytes.len();
        let end = (at + junk.len()).min(bytes.len());
        bytes.splice(at..end, junk);
        let ct = p.content_type(names[part]).unwrap().to_string();
        p.set_part(names[part], &ct, bytes).unwrap();
        if let Ok((mut doc, file)) = open(&p.save().unwrap()) {
            touch_all(&mut doc);
            doc.properties.title.push('x');
            let ops = doc.set_watermark(Some(&Watermark::new("x")));
            for op in &ops {
                doc.apply(op).unwrap();
            }
            let _ = file.save(&doc);
        }
    }
}
