//! Lists, tables, headers, notes, styles and replacing everywhere, against
//! known documents.

use ed_ai_tools::WordTools;
use ed_model::doc::{
    Align, Block, BlockId, CharFormat, Color, Container, Doc, FontRef, HeaderKind, LineSpacing,
    NumFormat, ParaFormat, Paragraph, RichText, Style, StyleKind, Table,
};
use ed_model::doc_ops::DocOp;
use ed_model::history::{Document, History};
use ed_model::suggest::Suggestions;
use serde_json::{Value, json};

fn bold() -> CharFormat {
    CharFormat {
        bold: Some(true),
        ..CharFormat::default()
    }
}

/// "Prices", "Ram pays **Ram** Rs 5 in Ramechhap", "राम घर गयो", "The end".
fn document() -> (Doc, Vec<u64>) {
    let mut doc = Doc::new();
    let first = doc.body()[0];
    let mut normal = Style::new("Normal", "Normal", StyleKind::Paragraph);
    normal.is_default = true;
    doc.styles.insert("Normal".into(), normal);
    let mut mixed = RichText::plain("Ram pays ", CharFormat::default());
    mixed.push_str("Ram", bold());
    mixed.push_str(" Rs 5 in Ramechhap", CharFormat::default());
    let plain = |t: &str| RichText::plain(t, CharFormat::default());
    let texts = [
        plain("Prices"),
        mixed,
        plain("राम घर गयो"),
        plain("The end"),
    ];
    let ids = texts.map(|text| {
        let format = ParaFormat::default();
        let block = Block::Paragraph(Paragraph { text, format });
        doc.append(Container::Body, block).unwrap().0
    });
    doc.apply(&DocOp::DeleteBlocks { first, count: 1 }).unwrap();
    (doc, ids.to_vec())
}

/// Makes the calls, accepts what they suggest and checks that one undo
/// brings the document back.
fn accept_in(mut doc: Doc, calls: &[(&str, Value)]) -> (Doc, Vec<String>, Vec<Value>) {
    let before = doc.clone();
    let mut list = Suggestions::new();
    let mut tools = WordTools::new(doc.clone(), &mut list, "AI");
    let answers = calls.iter().map(|(name, args)| {
        let answer = tools.call(name, &args.to_string());
        answer.unwrap_or_else(|e| panic!("{name}: {e}"))
    });
    let answers = answers.collect();
    let labels = tools.proposals().iter().map(|p| p.label.clone()).collect();
    let expected = tools.scratch().clone();
    let mut history = History::new();
    list.accept_all(&mut doc, &mut history).unwrap();
    assert_eq!(doc, expected);
    let after = doc.clone();
    while history.undo(&mut doc).unwrap() {}
    assert_eq!(doc, before);
    (after, labels, answers)
}

fn accept(calls: &[(&str, Value)]) -> (Doc, Vec<String>, Vec<Value>) {
    accept_in(document().0, calls)
}

fn error(name: &str, args: Value) -> String {
    let (doc, _) = document();
    let mut list = Suggestions::new();
    let mut tools = WordTools::new(doc.clone(), &mut list, "AI");
    let e = tools.call(name, &args.to_string()).unwrap_err();
    assert_eq!(tools.scratch(), &doc, "{name} changed the copy");
    e
}

fn texts(doc: &Doc) -> Vec<String> {
    let text = |b: &BlockId| match doc.paragraph(*b) {
        Some(p) => p.text.text.clone(),
        None => "(table)".into(),
    };
    doc.body().iter().map(text).collect()
}

fn table(doc: &Doc) -> &Table {
    doc.body().iter().find_map(|b| doc.table(*b)).unwrap()
}

fn table_texts(doc: &Doc) -> Vec<Vec<String>> {
    let cell = |b: &BlockId| doc.paragraph(*b).unwrap().text.text.clone();
    let row = |r: &ed_model::doc::Row| {
        let cells = r.cells.iter();
        cells
            .map(|c| c.blocks.iter().map(cell).collect::<Vec<_>>().join("|"))
            .collect()
    };
    table(doc).rows.iter().map(row).collect()
}

fn insert_prices() -> (&'static str, Value) {
    let after = document().1[0];
    let rows = json!([["Item", "Price"], ["Tea", 20], ["चिया", "1,250"]]);
    ("insert_table", json!({"rows": rows, "after": after}))
}

#[test]
fn a_table_is_inserted_with_its_texts() {
    let (doc, labels, _) = accept(&[insert_prices()]);
    assert_eq!(
        labels,
        ["Insert a table of 3 rows and 2 columns after “Prices”"]
    );
    let order = texts(&doc);
    assert_eq!(order[..2], ["Prices", "(table)"]);
    assert!(order[2].starts_with("Ram pays"));
    assert_eq!(
        table_texts(&doc),
        [["Item", "Price"], ["Tea", "20"], ["चिया", "1,250"]]
    );
    let t = table(&doc);
    // As wide as the text of the page.
    let wide: i32 = t.grid.iter().sum();
    assert!((wide - doc.page.text_width()).abs() <= 2, "{wide}");
    let p = |r: usize, c: usize| doc.paragraph(t.rows[r].cells[c].blocks[0]).unwrap();
    assert_eq!(p(0, 0).text.spans[0].format.bold, Some(true));
    assert_eq!(p(1, 0).text.spans[0].format.bold, None);
    // Numbers stand right, words do not.
    assert_eq!(p(2, 1).format.align, Some(Align::Right));
    assert_eq!(p(2, 0).format.align, None);
}

#[test]
fn a_table_at_the_end_is_followed_by_a_paragraph() {
    let (doc, ..) = accept(&[("insert_table", json!({"rows": [["a"], ["b", "c"]]}))]);
    let order = texts(&doc);
    assert_eq!(order[order.len() - 2..], ["(table)", ""]);
    // Short rows are filled up.
    assert_eq!(table_texts(&doc), [["a", ""], ["b", "c"]]);
}

#[test]
fn rows_and_columns_are_added_and_deleted() {
    let (doc, ..) = accept(&[insert_prices()]);
    let id = doc.body()[1].0;
    let change = |args: Value| {
        let mut args = args;
        args["table"] = json!(id);
        accept_in(doc.clone(), &[("change_table", args)])
    };
    // Row 2 (Tea) goes, and what is new stands at the end.
    let (new, labels, _) =
        change(json!({"insert_rows": {"at": 4, "rows": [["Milk", 90]]}, "delete_rows": [2]}));
    assert_eq!(
        table_texts(&new),
        [["Item", "Price"], ["चिया", "1,250"], ["Milk", "90"]]
    );
    assert_eq!(labels, ["Table: add a row and delete a row in “Item”"]);
    // The new row looks like the one above it: plain, numbers at the right.
    let last = &table(&new).rows[2].cells[1];
    let p = new.paragraph(last.blocks[0]).unwrap();
    assert_eq!(
        (p.format.align.clone(), p.text.spans[0].format.bold),
        (Some(Align::Right), None)
    );
    // Rows before the deleted one do not move the wrong row out.
    let (new, ..) =
        change(json!({"insert_rows": {"at": 2, "rows": [["A"], ["B"]]}, "delete_rows": [2]}));
    let expect = [["Item", "Price"], ["A", ""], ["B", ""], ["चिया", "1,250"]];
    assert_eq!(table_texts(&new), expect);

    let width: i32 = table(&doc).grid.iter().sum();
    let columns = json!({"insert_columns": {"at": 2, "columns": [["Size", "small", "ठूलो"]]}, "delete_columns": [2]});
    let (new, ..) = change(columns);
    assert_eq!(
        table_texts(&new),
        [["Item", "Size"], ["Tea", "small"], ["चिया", "ठूलो"]]
    );
    let now: i32 = table(&new).grid.iter().sum();
    assert!((width - now).abs() <= 3, "{width} became {now}");
}

#[test]
fn table_mistakes_are_explained() {
    let id = document().1[0];
    assert!(error("insert_table", json!({"rows": []})).contains("rows"));
    let e = error("change_table", json!({"table": id, "delete_rows": [1]}));
    assert!(e.contains("not a table"), "{e}");
    let (doc, ..) = accept(&[insert_prices()]);
    let id = doc.body()[1].0;
    for (args, expect) in [
        (json!({"table": id}), "replace_text"),
        (json!({"table": id, "delete_rows": [4]}), "from 1 to 3"),
        (json!({"table": id, "delete_rows": [0]}), "from 1 to 3"),
        (
            json!({"table": id, "delete_rows": [1, 2, 3]}),
            "delete_blocks",
        ),
        (
            json!({"table": id, "insert_rows": {"at": 5, "rows": [["x"]]}}),
            "Use 4",
        ),
        (
            json!({"table": id, "insert_rows": {"at": 2, "rows": [["x", "y", "z"]]}}),
            "3 cells",
        ),
        (
            json!({"table": id, "delete_rows": [2], "delete_columns": [1]}),
            "two calls",
        ),
    ] {
        let mut list = Suggestions::new();
        let mut tools = WordTools::new(doc.clone(), &mut list, "AI");
        let e = tools.call("change_table", &args.to_string()).unwrap_err();
        assert!(e.contains(expect), "{args}: {e}");
        assert_eq!(tools.scratch(), &doc);
    }
}

#[test]
fn translated_words_keep_the_look_of_the_old_ones() {
    let (_, ids) = document();
    // "Ram" in the middle is bold.
    let mut change = json!({"block": ids[1], "text": "राम रामेछापमा हरिलाई ५ रुपैयाँ तिर्छ"});
    let call = |change: &Value| ("replace_text", json!({"changes": [change]}));
    let bold_parts = |doc: &Doc| -> Vec<String> {
        let text = &doc.paragraph(BlockId(ids[1])).unwrap().text;
        let mut at = 0;
        let mut out = Vec::new();
        for s in &text.spans {
            if s.format.bold == Some(true) {
                out.push(text.text[at..at + s.len].to_owned());
            }
            at += s.len;
        }
        out
    };
    let (doc, ..) = accept(&[call(&change)]);
    assert!(bold_parts(&doc).is_empty());
    change["formatting"] = json!([{"text": "हरिलाई", "like": "pays Ram"}]);
    // Most of "pays Ram" is plain.
    let (doc, ..) = accept(&[call(&change)]);
    assert!(bold_parts(&doc).is_empty());

    let first = json!({"block": ids[1], "text": "Hari pays Ram Rs 5 in Ramechhap", "find": "Ram pays Ram Rs 5 in Ramechhap"});
    let (doc, ..) = accept(&[call(&first)]);
    assert_eq!(bold_parts(&doc), ["Ram"]);
    let e = error(
        "replace_text",
        json!({"changes": [{"block": ids[1], "text": "x", "formatting": [{"text": "y", "like": "pays"}]}]}),
    );
    assert!(e.contains("“y” is not in the new text"), "{e}");
}

/// Number format, level and list of every paragraph in a list.
fn lists(doc: &Doc) -> Vec<Option<(NumFormat, u8, u32)>> {
    let of = |b: &BlockId| {
        let (num, level) = doc.list_of(*b)?;
        Some((doc.list_level(num, level)?.format.clone(), level, num))
    };
    doc.body().iter().map(of).collect()
}

#[test]
fn new_paragraphs_make_real_lists() {
    let items = json!([
        {"text": "one", "list": "number"},
        {"text": "deeper", "list": "number", "level": 1},
        {"text": "a point", "list": "bullet"},
        "plain",
        {"text": "again", "list": "number"},
        {"text": "एक", "list": "nepali_number"},
    ]);
    let args = json!({"after": document().1[0], "paragraphs": items});
    let (doc, ..) = accept(&[("insert_paragraphs", args)]);
    let all = lists(&doc);
    let at = |i: usize| all[i].clone().unwrap();
    assert_eq!((at(1).0, at(1).1), (NumFormat::Decimal, 0));
    // The same list, one level down.
    assert_eq!((at(2).1, at(2).2), (1, at(1).2));
    assert_eq!(at(3).0, NumFormat::Bullet);
    assert_eq!(all[4], None);
    // After other text the numbers begin again: another list.
    assert_ne!(at(5).2, at(1).2);
    assert_eq!(at(6).0, NumFormat::Devanagari);
    assert_eq!(texts(&doc)[1], "one");
}

#[test]
fn paragraphs_become_a_list_and_leave_it() {
    let (_, ids) = document();
    let blocks = json!([ids[1], ids[2]]);
    let set = |list: &str| {
        (
            "set_paragraph_style",
            json!({"blocks": blocks, "list": list}),
        )
    };
    let (doc, ..) = accept(&[set("bullet")]);
    let all = lists(&doc);
    assert_eq!(all[1], all[2]);
    assert_eq!(all[1].as_ref().unwrap().0, NumFormat::Bullet);
    assert_eq!((&all[0], &all[3]), (&None, &None));
    let (doc, ..) = accept(&[set("bullet"), set("none")]);
    assert_eq!(lists(&doc), [None, None, None, None]);
}

#[test]
fn spacing_and_page_breaks() {
    let (_, ids) = document();
    let args = json!({
        "blocks": [ids[1]], "space_before": 12, "space_after": 6, "line_spacing": 1.5,
        "indent": 36, "page_break_before": true,
    });
    let (doc, ..) = accept(&[("set_paragraph_style", args)]);
    let p = doc.paragraph(BlockId(ids[1])).unwrap();
    // Twentieths of a point, and 240ths of a line.
    assert_eq!(
        (p.format.space_before, p.format.space_after),
        (Some(240), Some(120))
    );
    assert_eq!(p.format.line_spacing, Some(LineSpacing::Auto(360)));
    assert_eq!(p.format.indent_left, Some(720));
    assert_eq!(p.format.page_break_before, Some(true));
    let args =
        json!({"after": ids[2], "paragraphs": [{"text": "New page", "page_break_before": true}]});
    let (doc, ..) = accept(&[("insert_paragraphs", args)]);
    assert_eq!(texts(&doc)[3], "New page");
    let new = doc.paragraph(doc.body()[3]).unwrap();
    assert_eq!(new.format.page_break_before, Some(true));
}

#[test]
fn a_style_word_has_built_in_is_added_when_it_is_used() {
    let (doc, ids) = document();
    assert!(!doc.styles.contains_key("Heading1"));
    let args = json!({"blocks": [ids[0]], "style": "Heading 1"});
    let (doc, ..) = accept(&[("set_paragraph_style", args)]);
    let id = doc
        .paragraph(BlockId(ids[0]))
        .unwrap()
        .format
        .style
        .clone()
        .unwrap();
    assert_eq!(doc.styles[&id].name.to_lowercase(), "heading 1");
    let e = error(
        "set_paragraph_style",
        json!({"blocks": [ids[0]], "style": "Fancy"}),
    );
    assert!(e.contains("Fancy") && e.contains("Normal"), "{e}");
}

#[test]
fn header_and_footer_with_page_numbers() {
    let footer = |text: &str| json!({"place": "footer", "text": text, "align": "center"});
    let set = ("set_header_footer", footer("Page {page} of {pages}"));
    let (doc, labels, _) = accept(std::slice::from_ref(&set));
    assert_eq!(labels, ["Add a footer: Page {page} of {pages}"]);
    let places = doc.headers();
    assert_eq!(places.len(), 1);
    assert_eq!(places[0].kind, HeaderKind::Footer);
    let block = doc.blocks_within(Container::Header(places[0]))[0];
    let p = doc.paragraph(block).unwrap();
    assert_eq!(
        (p.format.align.clone(), p.text.objects.len()),
        (Some(Align::Center), 2)
    );

    // The model reads it back as it was written, and can change or remove it.
    let mut list = Suggestions::new();
    let mut tools = WordTools::new(doc.clone(), &mut list, "AI");
    let outline = tools.call("get_outline", "{}").unwrap();
    assert_eq!(outline["footer"], "Page {page} of {pages}");
    let (new, ..) = accept_in(doc.clone(), &[("set_header_footer", footer("नेपाल"))]);
    assert_eq!(new.headers().len(), 1);
    assert_eq!(
        new.story_text(Container::Header(new.headers()[0])).trim(),
        "नेपाल"
    );
    let (none, ..) = accept_in(doc, &[("set_header_footer", footer(""))]);
    assert!(none.headers().is_empty());
    let e = error("set_header_footer", footer(""));
    assert!(e.contains("no footer"), "{e}");
}

#[test]
fn words_are_replaced_in_the_whole_document() {
    let replace = |find: &str, text: &str| json!({"find": find, "text": text});
    let (doc, labels, answers) = accept(&[("replace_everywhere", replace("Ram", "Hari"))]);
    // The place Ramechhap is another word; the bold name stays bold.
    assert_eq!(texts(&doc)[1], "Hari pays Hari Rs 5 in Ramechhap");
    let p = doc.paragraph(doc.body()[1]).unwrap();
    assert_eq!(
        p.text.format_at("Hari pays ".len()).unwrap().bold,
        Some(true)
    );
    assert_eq!(p.text.format_at(0).unwrap().bold, None);
    assert_eq!(labels, ["Replace “Ram” with “Hari” in 2 places"]);
    assert_eq!(answers[0]["places"], 2);
    assert!(
        answers[0]["not_changed"]
            .as_str()
            .unwrap()
            .starts_with("1 more")
    );

    let mut args = replace("ram", "Hari");
    args["match_case"] = json!(false);
    args["whole_words"] = json!(false);
    let (doc, ..) = accept(&[("replace_everywhere", args)]);
    assert_eq!(texts(&doc)[1], "Hari pays Hari Rs 5 in Hariechhap");
    let (doc, ..) = accept(&[("replace_everywhere", replace("राम", "हरि"))]);
    assert_eq!(texts(&doc)[2], "हरि घर गयो");

    let e = error("replace_everywhere", replace("Sita", "Gita"));
    assert!(e.contains("does not occur"), "{e}");
    let e = error("replace_everywhere", replace("echhap", "x"));
    assert!(e.contains("inside longer words"), "{e}");
    assert!(error("replace_everywhere", replace(" ", "")).contains("empty"));
}

#[test]
fn comments_and_footnotes() {
    let (_, ids) = document();
    let notes = json!({"changes": [
        {"kind": "comment", "block": ids[1], "on": "Rs 5", "text": "Is this right?"},
        {"kind": "footnote", "block": ids[2], "text": "घर = home"},
    ]});
    let (doc, labels, _) = accept(&[("add_notes", notes)]);
    assert_eq!(labels[0], "Comment on “Rs 5”: Is this right?");
    let comment = doc.comments().next().unwrap();
    assert_eq!(
        doc.story_text(Container::Comment(comment)).trim(),
        "Is this right?"
    );
    assert_eq!(doc.comment(comment).unwrap().author, "AI");
    let notes = doc.stories().into_iter();
    let notes = notes.filter(|s| matches!(s, Container::Note(_)));
    let notes: Vec<String> = notes.map(|s| doc.story_text(s)).collect();
    assert!(notes.iter().any(|t| t.contains("घर = home")), "{notes:?}");
    // The text itself stays.
    assert!(texts(&doc)[1].replace('\u{FFFC}', "").contains("Rs 5 in"));
    let args = json!({"kind": "comment", "block": ids[1], "on": "Ram", "text": "x"});
    let e = error("add_notes", args);
    assert!(e.contains("Ram"), "{e}");
}

#[test]
fn a_style_changes_its_look() {
    let looks = json!({"changes": [
        {"style": "Normal", "font": "Mangal", "size": 11.5, "color": "#1F3864", "line_spacing": 1.15},
        {"style": "heading 1", "bold": true, "space_after": 6},
    ]});
    let (doc, labels, _) = accept(&[("change_styles", looks)]);
    let normal = &doc.styles["Normal"];
    assert_eq!(normal.chars.font, Some(FontRef::Name("Mangal".into())));
    // Half points.
    assert_eq!(
        (normal.chars.size, normal.chars.size_cs),
        (Some(23), Some(23))
    );
    assert_eq!(normal.chars.color, Some(Color::Rgb(0x1F_3864)));
    assert_eq!(normal.para.line_spacing, Some(LineSpacing::Auto(276)));
    let heading = doc
        .styles
        .values()
        .find(|s| s.name.eq_ignore_ascii_case("heading 1"));
    assert_eq!(heading.unwrap().para.space_after, Some(120));
    assert_eq!(labels.len(), 1);
    let e = error("change_styles", json!({"changes": [{"style": "Normal"}]}));
    assert!(e.contains("Normal"), "{e}");
}

#[test]
fn the_theme_and_the_numbers_of_headings_change() {
    let looks = json!({
        "theme_colors": "grayscale", "theme_fonts": "Georgia", "number_headings": true,
        "changes": [{"style": "heading 1", "size": 20}],
    });
    let (doc, labels, _) = accept(&[("change_styles", looks)]);
    assert_eq!(labels.len(), 1);
    assert_eq!(doc.theme.color_name, "Grayscale");
    assert_eq!(
        (
            doc.theme.major.latin.as_str(),
            doc.theme.minor.latin.as_str()
        ),
        ("Georgia", "Georgia")
    );
    let heading = |n: usize| doc.style_named(&format!("heading {n}")).unwrap();
    // The size and the number are both there.
    assert_eq!(heading(1).chars.size, Some(40));
    let list = heading(1).para.list.unwrap();
    assert_eq!(
        (heading(2).para.list, heading(2).para.list_level),
        (Some(list), Some(1))
    );

    let stop = json!({"number_headings": false});
    let (doc, ..) = accept_in(doc.clone(), &[("change_styles", stop)]);
    assert!(doc.styles.values().all(|s| s.para.list.is_none()));
    let e = error("change_styles", json!({"theme_colors": "Pink"}));
    assert!(e.contains("Grayscale"), "{e}");
    assert!(error("change_styles", json!({})).contains("theme_fonts"));
}
