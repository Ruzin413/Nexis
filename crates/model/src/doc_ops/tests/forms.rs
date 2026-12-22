//! Content controls, watermarks, page borders and document properties.

use super::*;

/// Applies operations, and checks that undoing them brings all back.
fn run(doc: &mut Doc, ops: &[DocOp]) {
    let before = doc.clone();
    let mut after = doc.clone();
    let inverses: Vec<DocOp> = ops.iter().map(|op| after.apply(op).unwrap()).collect();
    *doc = after.clone();
    for i in inverses.iter().rev() {
        after.apply(i).unwrap();
    }
    assert_eq!(after, before);
}

#[test]
fn dates_look_as_in_word() {
    let day = |d: &str, f: &str| format_date(d, f);
    let is = |d: &str, f: &str, s: &str| assert_eq!(day(d, f).as_deref(), Some(s), "{d} {f}");
    is(
        "2026-12-22",
        "dddd, d MMMM yyyy",
        "Tuesday, 22 December 2026",
    );
    is("2024-02-29", "ddd dd-MMM-yy", "Thu 29-Feb-24");
    is("2000-01-01", "M/d/yyyy", "1/1/2000");
    is("1999-12-31", "dddd", "Friday");
    is("2026-03-05", "d 'of' MMMM", "5 of March");
    is("2026-03-05", "yyyy.MM.dd को", "2026.03.05 को");
    for bad in [
        "2026-02-29",
        "2026-13-01",
        "2026-1-1",
        "",
        "0000-01-01",
        "2026-01-01x",
    ] {
        assert_eq!(day(bad, "d"), None, "{bad}");
    }
    assert!(is_utc_time("2026-12-22T08:30:00Z") && is_utc_time("2026-12-22T08:30:00.5Z"));
    for bad in [
        "2026-12-22",
        "2026-12-22T24:00:00Z",
        "2026-12-22T08:30Z",
        "2026-12-22T8:30:00Z",
    ] {
        assert!(!is_utc_time(bad), "{bad}");
    }
}

#[test]
fn a_form_is_filled_in_and_emptied() {
    let mut doc = Doc::new();
    let prompt = "Prompt";
    let style = Style::new("Grey", "Placeholder Text", StyleKind::Character);
    doc.styles.insert("Grey".into(), style);
    let at = Pos::new(doc.body()[0], 0);
    let mut c = Control::text_field();
    c.text = prompt.into();
    let ops = doc.insert_control(at, c).unwrap();
    run(&mut doc, &ops);
    let grey = DocOp::FormatText {
        at,
        len: OBJECT.len_utf8(),
        props: vec![
            CharProp::Style(Some("Grey".into())),
            CharProp::Bold(Some(true)),
        ],
    };
    run(&mut doc, &[grey]);

    let mut c = doc.control_at(at).unwrap().clone();
    assert!(!c.set_checked(true) && !c.choose(0) && !c.set_date("2026-01-01"));
    assert!(c.set_text("राम\r\nSita"));
    let ops = doc.set_control(at, c).unwrap();
    run(&mut doc, &ops);
    let c = doc.control_at(at).unwrap();
    assert_eq!((c.text.as_str(), c.placeholder), ("राम Sita", false));
    let f = doc.paragraph(at.block).unwrap().text.format_at(0).unwrap();
    assert_eq!((&f.style, f.bold), (&None, Some(true)));
    assert_eq!(doc.controls().len(), 1);

    let mut c = c.clone();
    assert!(c.set_text(""));
    assert!(c.placeholder);
    // A locked one keeps what it holds, but can be unlocked.
    c.locked = true;
    let ops = doc.set_control(at, c.clone()).unwrap();
    run(&mut doc, &ops);
    let mut other = c.clone();
    other.set_text("no");
    assert_eq!(doc.set_control(at, other.clone()), Ok(vec![]));
    other.locked = false;
    let ops = doc.set_control(at, other).unwrap();
    run(&mut doc, &ops);
    assert_eq!(doc.control_at(at).unwrap().text, "no");
    let none = Pos::new(at.block, OBJECT.len_utf8());
    assert_eq!(doc.set_control(none, c), Err(DocError::NoObject(none)));
}

#[test]
fn choices_and_ticks() {
    let mut c = Control::choice(&["A", "B"], false);
    assert_eq!((c.chosen(), c.placeholder), (None, true));
    assert!(c.choose(1) && !c.choose(2) && !c.set_text("C"));
    assert_eq!((c.chosen(), c.text.as_str()), (Some(1), "B"));
    c.clear();
    assert_eq!((c.chosen(), c.placeholder), (None, true));
    let mut c = Control::check_box(true);
    assert_eq!((c.text.as_str(), c.placeholder), ("\u{2612}", false));
    c.clear();
    assert_eq!(c.text, "\u{2610}");
}

#[test]
fn a_watermark_is_on_every_page() {
    let (mut doc, _) = with_headers();
    let ends = doc.sections().len();
    let mut page = doc.page;
    page.first_page = true;
    page.even_and_odd = true;
    run(&mut doc, &[DocOp::SetPage(page)]);
    let ops = doc.set_watermark(Some(&Watermark::new("DRAFT")));
    run(&mut doc, &ops);
    for section in doc.sections() {
        for (first, number) in [(true, 1), (false, 2), (false, 3)] {
            let place = doc.header_on_page(section, HeaderKind::Header, first, number);
            let place = place.expect("a header to hold it");
            let marks = doc.watermarks().into_iter();
            let there =
                marks.filter(|(at, _)| doc.story(at.block) == Some(Container::Header(place)));
            assert_eq!(there.count(), 1, "{ends} {section:?} {number}");
        }
    }
    // Another one takes its place; then it goes.
    let count = doc.watermarks().len();
    let ops = doc.set_watermark(Some(&Watermark::new("गोप्य")));
    run(&mut doc, &ops);
    assert_eq!(doc.watermarks().len(), count);
    assert_eq!(doc.watermark().unwrap().text, "गोप्य");
    let ops = doc.set_watermark(None);
    run(&mut doc, &ops);
    assert_eq!(doc.watermark(), None);
}

#[test]
fn watermarks_are_as_large_as_words() {
    // What Word itself writes on US letter with one-inch margins.
    let page = PageSetup {
        width: 12240,
        height: 15840,
        ..PageSetup::a4()
    };
    for (text, w, h) in [("DRAFT", 412.4, 247.45), ("CONFIDENTIAL", 527.85, 131.95)] {
        let got = Watermark::new(text).extent(&page);
        assert!(
            (got.0 - w).abs() < 2.0 && (got.1 - h).abs() < 2.0,
            "{text}: {got:?}"
        );
    }
    let mut flat = Watermark::new("DRAFT");
    flat.diagonal = false;
    assert!((flat.extent(&page).0 - 468.0).abs() < 1e-9);
    // Signs do not make a word longer: गो-प-य.
    let (w, h) = Watermark::new("गोप्य").extent(&page);
    assert!((w - h).abs() < 0.01);
}

#[test]
fn page_borders_and_properties() {
    let mut doc = Doc::new();
    let mut page = doc.page;
    page.borders = PageBorders::boxed(PageBorder::default());
    page.background = Some(0xFFFF00);
    let properties = Properties {
        title: "शीर्षक".into(),
        ..Properties::default()
    };
    let ops = [
        DocOp::SetPage(page),
        DocOp::SetProperties(Box::new(properties)),
    ];
    assert_eq!(doc.targets(&ops[1]), [DocTarget::Properties]);
    run(&mut doc, &ops);
    assert_eq!(doc.properties.title, "शीर्षक");
    let mut bad = page;
    bad.borders.top = Some(PageBorder {
        width: 200,
        ..PageBorder::default()
    });
    assert_eq!(doc.apply(&DocOp::SetPage(bad)), Err(DocError::BadPage));
    bad = page;
    bad.background = Some(0x100_0000);
    assert_eq!(doc.apply(&DocOp::SetPage(bad)), Err(DocError::BadPage));
}
