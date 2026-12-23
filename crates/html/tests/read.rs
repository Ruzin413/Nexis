//! Reading what Word, Excel and web pages put on the clipboard. The files
//! in `data` are what Word and Excel really give for "HTML Format".

use ed_html::{Block, Cell, Content, LineKind, Para, Table, Upright, read, unwrap};
use ed_model::doc::{Align, CharFormat, Color, FontRef, Highlight, Inline, NumFormat, Underline};

fn page(html: &str) -> Content {
    let c = read(html, &mut |_| None);
    for b in &c.blocks {
        check(b);
    }
    c
}

fn check(b: &Block) {
    match b {
        Block::Para(p) => p.text.text.check().unwrap(),
        Block::Table(t) => {
            let cells = t.rows.iter().flat_map(|r| &r.cells);
            cells.flat_map(|c| &c.blocks).for_each(check);
        }
    }
}

fn office(name: &str) -> Content {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name);
    page(&unwrap(&std::fs::read(file).unwrap()).unwrap())
}

fn para(c: &Content, i: usize) -> &Para {
    match &c.blocks[i] {
        Block::Para(p) => p,
        Block::Table(_) => panic!("{i} is a table"),
    }
}

fn texts(c: &Content) -> Vec<&str> {
    let texts = c.blocks.iter().map(|b| match b {
        Block::Para(p) => p.text.text.text.as_str(),
        Block::Table(_) => "[table]",
    });
    texts.collect()
}

/// How `word` looks in the paragraph.
fn look<'c>(p: &'c Para, word: &str) -> &'c CharFormat {
    let at = p.text.text.text.find(word).unwrap_or_else(|| panic!("no {word}"));
    p.text.text.format_at(at).unwrap()
}

fn cell_text(c: &Cell) -> String {
    let texts = c.blocks.iter().map(|b| match b {
        Block::Para(p) => p.text.text.text.clone(),
        Block::Table(_) => "[table]".into(),
    });
    texts.collect::<Vec<_>>().join("|")
}

fn table(c: &Content) -> &Table {
    let found = c.blocks.iter().find_map(|b| match b {
        Block::Table(t) => Some(t),
        _ => None,
    });
    found.expect("a table")
}

fn grid(t: &Table) -> Vec<Vec<String>> {
    t.rows.iter().map(|r| r.cells.iter().map(cell_text).collect()).collect()
}

#[test]
fn text_of_word_comes_with_its_look() {
    let c = office("word.html");
    assert_eq!(
        texts(&c),
        [
            "Heading of the text",
            "Plain bold italic red marked small नेपाली शब्द link",
            "One", "Two", "Inner", "Three", "Dot", "Right side", "End", "[table]",
        ]
    );
    let h = para(&c, 0);
    assert_eq!(h.style.as_deref(), Some("heading 1"));
    assert_eq!(look(h, "Heading").size, Some(40));
    assert_eq!(look(h, "Heading").color, Some(Color::Rgb(0x2F5496)));
    let p = para(&c, 1);
    assert_eq!(p.style, None);
    assert_eq!(p.text.format.space_after, Some(160));
    let font = |name: &str| Some(FontRef::Name(name.into()));
    assert_eq!((look(p, "Plain").size, look(p, "Plain").bold), (Some(24), None));
    assert_eq!(look(p, "Plain").font, font("Calibri"));
    assert_eq!(look(p, "Plain").font_cs, font("Mangal"));
    assert_eq!(look(p, "bold").bold, Some(true));
    assert_eq!(look(p, "italic").italic, Some(true));
    assert_eq!(look(p, "red").color, Some(Color::Rgb(0xFF0000)));
    assert_eq!(look(p, "marked").highlight, Some(Highlight::Yellow));
    let small = look(p, "small");
    assert_eq!((small.size, small.font.clone()), (Some(16), font("Georgia")));
    assert_eq!(small.underline, Some(Underline::Single));
    let link = look(p, "link").link.as_ref().unwrap();
    assert_eq!(link.url.as_deref(), Some("https://example.com/a?b=1&c=2"));
    assert!(look(p, "Plain").link.is_none());
}

#[test]
fn lists_of_word_have_levels_and_no_typed_numbers() {
    let c = office("word.html");
    let items: Vec<_> = (2..7).map(|i| para(&c, i).list.unwrap()).collect();
    assert_eq!(items[0], items[3]);
    assert_ne!(items[0].list, items[4].list);
    let first = &c.lists[items[0].list][0];
    assert_eq!((&first.format, first.text.as_str()), (&NumFormat::Decimal, "%1."));
    assert_eq!((first.para.indent_left, first.para.indent_first), (Some(720), Some(-360)));
    let dot = &c.lists[items[4].list][0];
    assert_eq!(dot.format, NumFormat::Bullet);
    assert_eq!(dot.text, "\u{f0b7}");
    assert_eq!(dot.chars.font, Some(FontRef::Name("Symbol".into())));
    // Only the one that was moved has an indent of its own.
    assert_eq!(para(&c, 2).text.format.indent_left, None);
    assert_eq!(para(&c, 4).text.format.indent_left, Some(1080));
    let right = &para(&c, 7).text.format;
    assert_eq!(right.align, Some(Align::Right));
    assert_eq!((right.indent_left, right.space_after), (Some(720), Some(360)));
}

#[test]
fn a_table_of_word_has_merged_cells_and_lines() {
    let c = office("word.html");
    let t = table(&c);
    assert_eq!(grid(t)[0], ["r1 c1|r1 c2", "r1 c3"]);
    assert_eq!(grid(t)[1], ["r2 c1", "r2 c2", "r2 c3|r3 c3"]);
    assert_eq!(grid(t)[2], ["r3 c1", "r3 c2"]);
    let wide = &t.rows[0].cells[0];
    assert_eq!((wide.columns, wide.rows, wide.fill), (2, 1, Some(0xFFFF00)));
    assert_eq!(wide.width, Some(6240));
    let line = wide.lines[0].unwrap();
    assert_eq!((line.kind, line.width, line.color), (LineKind::Solid, 4, None));
    assert_eq!(wide.padding, [Some(108), Some(108), Some(0), Some(0)]);
    let tall = &t.rows[1].cells[2];
    assert_eq!((tall.column, tall.rows), (2, 2));
    assert_eq!(t.columns, [Some(3120); 3]);
}

#[test]
fn cells_of_excel_come_with_formats() {
    let c = office("excel.html");
    let t = c.only_table().unwrap();
    assert_eq!(t.rows.len(), 10);
    assert_eq!(grid(t)[1][..3], ["नेपाली", "1,234.50", "2023-03-15"]);
    let at = |r: usize, c: usize| &t.rows[r].cells[c];
    let formats = [at(1, 1), at(1, 2), at(2, 0), at(3, 1)].map(|c| c.number_format.as_deref());
    assert_eq!(formats, [Some("Standard"), Some("yyyy\\-mm\\-dd"), Some("@"), Some("0.0%")]);
    assert_eq!((at(0, 0).fill, at(1, 0).fill), (Some(0xFFFF00), None));
    assert_eq!((at(3, 0).columns, at(3, 1).column), (2, 2));
    assert_eq!(at(3, 0).align, Some(Align::Center));
    assert_eq!(cell_text(at(5, 0)), "two\nlines");
    assert_eq!(at(0, 0).upright, Some(Upright::Bottom));
    // 74 pixels.
    assert_eq!(t.columns[2], Some(1120));
}

#[test]
fn a_page_of_the_web_keeps_words_and_loses_scripts() {
    let c = page(
        "<html><body><!--StartFragment--><h2 onclick='x()'>News</h2><script>alert('no')</script>\
         <p>One  <b>two</b>\n three<br>four</p><p style='display:none'>hidden</p>\
         <div><div>five</div> <div><br></div>six &amp; <a href='javascript:x()'>seven</a></div>\
         <img src='https://x.example/a.png' alt='😀'><img width=1 src='https://count.example'>\
         <iframe>no</iframe><!--EndFragment--></body></html>",
    );
    assert_eq!(texts(&c), ["News", "One two three\nfour", "five", "", "six & seven", "😀"]);
    assert_eq!(para(&c, 0).style.as_deref(), Some("heading 2"));
    assert_eq!(look(para(&c, 1), "two").bold, Some(true));
    assert!(look(para(&c, 4), "seven").link.is_none());
}

#[test]
fn lists_of_the_web_go_into_each_other() {
    let c = page(
        "<ul><li>a<ol type=a start=3><li>b</li><li>c</ol><li><p>d</p><p>e</p></ul>\
         <ol><li>f</ol><ul style='list-style-type:none'><li>g</li></ul>",
    );
    assert_eq!(texts(&c), ["a", "b", "c", "d", "e", "f", "g"]);
    let item = |i: usize| para(&c, i).list.map(|l| (l.list, l.level));
    assert_eq!(
        [item(0), item(1), item(2), item(3), item(4), item(5), item(6)],
        [Some((0, 0)), Some((0, 1)), Some((0, 1)), Some((0, 0)), None, Some((1, 0)), None]
    );
    assert_eq!(c.lists[0][0].text, "•");
    let inner = &c.lists[0][1];
    assert_eq!((&inner.format, inner.start), (&NumFormat::LowerLetter, 3));
    assert_eq!(c.lists[1][0].format, NumFormat::Decimal);
    // The second paragraph of an item stands under the first.
    assert_eq!(para(&c, 4).text.format.indent_left, Some(720));
}

#[test]
fn tables_may_be_written_badly() {
    let c = page(
        "<table border=1><tr><td rowspan=2>a<td colspan=2>b<tr><td>c<td>d\
         <table><tr><td>in</table><tr><td colspan=0 rowspan=900>e</table>after",
    );
    let t = table(&c);
    assert_eq!(grid(t), [vec!["a", "b"], vec!["c", "d|[table]"], vec!["e"]]);
    assert_eq!((t.rows[1].cells[0].column, t.rows[2].cells[0].rows), (1, 1));
    assert_eq!(t.rows[0].cells[0].lines[3].unwrap().width, 6);
    assert_eq!(texts(&c), ["[table]", "after"]);
}

#[test]
fn a_word_goes_into_the_line() {
    assert!(page("<body><!--StartFragment--><b>word</b><!--EndFragment--></body>").open);
    assert!(page("<p>one line of a page</p>").open);
    assert!(!page("<p>two</p><p>lines</p>").open);
    assert!(!office("word.html").open);
}

#[test]
fn pictures_come_only_from_where_it_is_allowed() {
    let png = b"\x89PNG\r\n\x1a\nrest".to_vec();
    let mut asked = Vec::new();
    let html = "<p>a <img src='file:///C:/x.png' width=40 height=20> <img src=b.png>\
                <img src='data:image/png;base64,iVBORw0KGgo='></p>";
    let c = read(html, &mut |src| {
        asked.push(src.to_string());
        src.starts_with("file").then(|| png.clone())
    });
    assert_eq!(asked, ["file:///C:/x.png", "b.png"]);
    assert_eq!(c.media.len(), 2);
    let Inline::Image(i) = &para(&c, 0).text.text.objects[0] else { panic!() };
    assert_eq!((i.width, i.height), (381_000, 190_500));
    assert_eq!(c.media[&i.media].bytes[..], png[..]);
    assert_eq!(c.media[&i.media].content_type, "image/png");
}

#[test]
fn blanks_and_code_stay_as_they_are_meant() {
    let c = page(
        "<pre>\nfn a() {\n    b\n}</pre><p style='white-space:pre-wrap'>a  b</p>\
         <p>x<span style='mso-spacerun:yes'>&nbsp;&nbsp; </span>y<span style='mso-tab-count:2'>      </span>z</p>",
    );
    assert_eq!(texts(&c), ["fn a() {\n    b\n}", "a  b", "x   y\t\tz"]);
}

proptest::proptest! {
    #[test]
    fn nothing_breaks_it(bytes in proptest::collection::vec(proptest::num::u8::ANY, 0..2000)) {
        if let Some(t) = unwrap(&bytes) {
            page(&t);
        }
    }

    #[test]
    fn no_mix_of_tags_breaks_it(parts in proptest::collection::vec(
        proptest::sample::select(vec![
            "<table>", "</table>", "<tr>", "</tr>", "<td colspan=3>", "<td rowspan=2>", "</td>", "<p>",
            "</p>", "<ul>", "</ul>", "<ol start=4>", "</ol>", "<li>", "</li>", "<b>", "</b>", "a", " ",
            "<div style='display:none'>", "</div>", "<script>", "</script>", "<br>", "<hr>", "<pre>",
            "</pre>", "<![if !supportLists]>", "<![endif]>", "<p style='mso-list:l0 level3 lfo1'>",
            "<span style='mso-list:Ignore'>", "</span>", "<!--EndFragment-->", "<col span=9>", "&nbsp;",
            "<span style='mso-tab-count:1'>", "<img src='data:image/png;base64,iVBORw0KGgo='>", "<caption>",
        ]), 0..80)) {
        page(&parts.concat());
    }
}
