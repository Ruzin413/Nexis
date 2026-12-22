//! Two versions as one document with tracked changes.

use super::*;

fn by() -> Revision {
    Revision::new("Compare", "2026-12-22T10:05:42Z")
}

fn body(texts: &[&str]) -> Doc {
    let mut doc = Doc::default();
    for t in texts {
        doc.append(Container::Body, para(t)).unwrap();
    }
    doc
}

/// Every paragraph of a container with its formats, cells between bars.
fn content(doc: &Doc, c: Container) -> Vec<String> {
    let mut out = Vec::new();
    for id in doc.children(c).unwrap_or_default() {
        match doc.block(*id).unwrap() {
            Block::Paragraph(p) => {
                let mut line = format!("{:?}:", p.format.align);
                let mut at = 0;
                for s in &p.text.spans {
                    let t = &p.text.text[at..at + s.len];
                    let b = if s.format.bold == Some(true) { "*" } else { "" };
                    line += &format!("{b}{t}{b}");
                    at += s.len;
                }
                out.push(line);
            }
            Block::Table(t) => {
                for r in &t.rows {
                    let cells = r.cells.iter();
                    let cells = cells.map(|c| content(doc, Container::Cell(c.id)).join("/"));
                    out.push(format!("| {} |", cells.collect::<Vec<_>>().join(" | ")));
                }
            }
            Block::Opaque(o) => out.push(format!("<{}>", o.kind)),
        }
    }
    out
}

fn settle(doc: &Doc, accept: bool) -> Doc {
    let mut out = doc.clone();
    for op in doc.settle_all_changes(accept) {
        out.apply(&op).unwrap();
    }
    assert!(out.changes().is_empty());
    out
}

/// Every block is in the container it says, once, and is well formed.
fn check(doc: &Doc) {
    let mut seen = 0;
    for story in doc.stories() {
        for b in doc.blocks_within(story) {
            seen += 1;
            assert_eq!(doc.story(b), Some(story));
            assert!(doc.index_of(b).is_some());
            doc.check_block(doc.block(b).unwrap()).unwrap();
        }
    }
    assert_eq!(seen, doc.block_count());
    let cells: Vec<CellId> = doc
        .nodes
        .values()
        .filter_map(|n| match &n.block {
            Block::Table(t) => Some(t),
            _ => None,
        })
        .flat_map(|t| t.rows.iter().flat_map(|r| &r.cells).map(|c| c.id))
        .collect();
    assert_eq!(cells.len(), doc.cells.len());
}

/// Compares, and checks that both versions are still in the result.
fn compare(old: &Doc, new: &Doc) -> Doc {
    let out = new.compared_with(old, &by());
    check(&out);
    for (accept, want) in [(true, new), (false, old)] {
        assert_eq!(
            content(&settle(&out, accept), Container::Body),
            content(want, Container::Body),
            "accept: {accept}"
        );
    }
    out
}

/// What changed, as "+text", "-text" and so on; "¶" for a paragraph's end.
fn changes(doc: &Doc) -> Vec<String> {
    let text = |c: &Change| {
        let s = doc.segments(c.start, c.end).unwrap();
        let s = s
            .iter()
            .map(|s| text_of(doc, s.block)[s.from..s.to].to_string());
        let end = if c.mark { "¶" } else { "" };
        s.collect::<Vec<_>>().join("¶").replace(OBJECT, "#") + end
    };
    let sign = |c: &Change| match (c.kind, c.moved) {
        (ChangeKind::Inserted, false) => "+",
        (ChangeKind::Inserted, true) => ">",
        (ChangeKind::Deleted, false) => "-",
        (ChangeKind::Deleted, true) => "<",
        (ChangeKind::Formatted, _) => "~",
        (ChangeKind::ParagraphFormatted, _) => "~¶",
        (ChangeKind::RowInserted, _) => "+row ",
        (ChangeKind::RowDeleted, _) => "-row ",
        _ => "?",
    };
    let all = doc.changes();
    all.iter().map(|c| sign(c).to_string() + &text(c)).collect()
}

#[test]
fn words_that_changed_are_marked_as_whole_words() {
    let old = body(&[
        "The rent is due on the first day of May.",
        "नमस्ते संसार, कस्तो छ?",
    ]);
    let new = body(&[
        "The rent is due on the last day of May.",
        "नमस्ते नेपाल, कस्तो छ?",
    ]);
    let out = compare(&old, &new);
    assert_eq!(changes(&out), ["-first", "+last", "-संसार", "+नेपाल"]);
    assert_eq!(out.changes()[0].author, "Compare");
    // Equal versions have no changes, and nothing else differs either.
    assert_eq!(new.compared_with(&new.clone(), &by()), new);
}

#[test]
fn a_rewritten_sentence_is_not_a_patchwork() {
    let old = body(&[
        "one",
        "We like to eat red apples in the old garden every morning now",
        "x",
    ]);
    let new = body(&[
        "one",
        "We like to sell a few blue plums in our new market every morning now",
        "x",
    ]);
    let out = compare(&old, &new);
    // "in" between two changed parts is not worth keeping.
    assert_eq!(
        changes(&out),
        [
            "-eat red apples in the old garden",
            "+sell a few blue plums in our new market"
        ]
    );
}

#[test]
fn paragraphs_come_go_and_move() {
    let old = body(&[
        "Alpha one",
        "Beta two",
        "Zeta six",
        "Gamma three words here",
        "Delta four",
        "End",
    ]);
    let new = body(&[
        "Gamma three words here",
        "Alpha one",
        "Zeta six",
        "Delta four",
        "New text",
        "End",
    ]);
    let out = compare(&old, &new);
    let found = changes(&out);
    assert!(found.contains(&"-Beta two¶".into()), "{found:?}");
    assert!(
        found.contains(&">Gamma three words here¶".into()),
        "{found:?}"
    );
    assert!(
        found.contains(&"<Gamma three words here¶".into()),
        "{found:?}"
    );
    assert!(found.contains(&"+New text¶".into()), "{found:?}");
    assert_eq!(found.len(), 4);
}

#[test]
fn the_end_of_the_document_can_change() {
    compare(&body(&["a b c"]), &body(&["a b c", "d e f", "g"]));
    compare(&body(&["a b c", "d e f", "g"]), &body(&["a b c"]));
    compare(&body(&["a b c", "d e f"]), &body(&["x y", "z", "w v u"]));
    compare(&body(&[""]), &body(&["x y", "z"]));
    compare(&body(&["a", "", "b"]), &body(&["", "b", ""]));
}

#[test]
fn a_split_paragraph_stays_together() {
    let old = body(&["First part of it. Second part of it.", "End"]);
    let new = body(&["First part of it.", "Second part of it.", "End"]);
    let out = compare(&old, &new);
    let found = changes(&out);
    assert!(!found.iter().any(|c| c.contains("Second")), "{found:?}");
    let out = compare(&new, &old);
    let found = changes(&out);
    assert!(!found.iter().any(|c| c.contains("Second")), "{found:?}");
}

#[test]
fn formatting_that_changed_is_tracked_with_what_it_was() {
    let mut old = body(&[""]);
    let id = old.body()[0];
    let mut new = old.clone();
    let mut text = RichText::plain("plain and ", CharFormat::default());
    old.apply(&DocOp::InsertText {
        at: Pos::new(id, 0),
        text: RichText::plain("plain and bold", CharFormat::default()),
    })
    .unwrap();
    text.push_str("bold", bold());
    new.apply(&DocOp::InsertText {
        at: Pos::new(id, 0),
        text,
    })
    .unwrap();
    new.apply(&DocOp::FormatParagraph {
        block: id,
        props: vec![ParaProp::Align(Some(Align::Center))],
    })
    .unwrap();
    let out = compare(&old, &new);
    assert_eq!(changes(&out), ["~¶plain and bold¶", "~bold"]);
}

fn table(doc: &mut Doc, rows: &[&[&str]]) {
    let make = |doc: &mut Doc, n: usize| Row {
        cells: (0..n).map(|_| Cell::new(doc.new_cell_id())).collect(),
        origin: None,
    };
    let rows_made: Vec<Row> = rows.iter().map(|r| make(doc, r.len())).collect();
    let ids: Vec<Vec<CellId>> = rows_made
        .iter()
        .map(|r| r.cells.iter().map(|c| c.id).collect())
        .collect();
    let t = Table {
        grid: vec![1000; rows[0].len()],
        rows: rows_made,
        origin: None,
    };
    doc.append(Container::Body, Block::Table(t)).unwrap();
    for (ids, texts) in ids.iter().zip(rows) {
        for (id, text) in ids.iter().zip(*texts) {
            doc.append(Container::Cell(*id), para(text)).unwrap();
        }
    }
}

#[test]
fn tables_are_compared_row_by_row() {
    let make = |rows: &[&[&str]]| {
        let mut doc = body(&["Prices"]);
        table(&mut doc, rows);
        doc.append(Container::Body, para("End")).unwrap();
        doc
    };
    let old = make(&[
        &["Name", "Price"],
        &["Apples red", "10"],
        &["Pears green", "20"],
        &["Plums", "30"],
    ]);
    let new = make(&[
        &["Name", "Price"],
        &["Pears green", "25"],
        &["Plums", "30"],
        &["Figs", "40"],
    ]);
    let out = compare(&old, &new);
    assert_eq!(
        changes(&out),
        ["-row Apples red¶10¶", "-20", "+25", "+row Figs¶40¶"]
    );
    // A table of another shape is another table.
    let wide = make(&[&["Name", "Price", "Sum"], &["Apples red", "10", "1"]]);
    compare(&old, &wide);
    // A table that is all new, and one that is gone.
    let none = body(&["Prices", "End"]);
    compare(&none, &old);
    compare(&old, &none);
}

#[test]
fn deleted_pictures_notes_styles_and_lists_come_along() {
    let mut old = sample();
    let id = old.body()[0];
    let (_, ops) = old
        .add_note(NoteKind::Footnote, Pos::new(id, 5), "a note")
        .unwrap();
    for op in ops {
        old.apply(&op).unwrap();
    }
    let new = body(&["last"]);
    let out = new.compared_with(&old, &by());
    check(&out);
    let back = settle(&out, false);
    assert_eq!(back.media.len(), 1);
    let note = back.note_refs(NoteKind::Footnote);
    assert_eq!(back.story_text(Container::Note(note[0].id)), "a note");
    let used = back.nodes.values().filter_map(|n| match &n.block {
        Block::Paragraph(p) => Some(&p.format),
        _ => None,
    });
    for f in used {
        assert!(f.style.iter().all(|s| back.styles.contains_key(s)));
        assert!(f.list.iter().all(|l| back.numbering.nums.contains_key(l)));
    }
}

#[test]
fn notes_are_compared_too() {
    let mut old = body(&["Some text here"]);
    let at = Pos::new(old.body()[0], 4);
    let (_, ops) = old
        .add_note(NoteKind::Footnote, at, "See page ten")
        .unwrap();
    ops.iter().for_each(|op| drop(old.apply(op).unwrap()));
    let mut new = body(&["Some text here"]);
    let at = Pos::new(new.body()[0], 4);
    let (_, ops) = new
        .add_note(NoteKind::Footnote, at, "See page nine")
        .unwrap();
    ops.iter().for_each(|op| drop(new.apply(op).unwrap()));
    let out = new.compared_with(&old, &by());
    check(&out);
    assert_eq!(changes(&out), ["-ten", "+nine"]);
}

#[test]
fn two_reviewed_copies_become_one() {
    let base = body(&[
        "The quick brown fox jumps over the lazy dog",
        "Second line of text",
    ]);
    let ids = base.body().to_vec();
    let edit = |author: &str, word: &str, with: &str, comment: &str| {
        let mut doc = base.clone();
        let who = Revision::new(author, "2026-12-22T10:05:42Z");
        let at = text_of(&doc, ids[0]).find(word).unwrap();
        let (a, b) = (Pos::new(ids[0], at), Pos::new(ids[0], at + word.len()));
        let ops = doc
            .tracked_replace(a, b, RichText::plain(with, CharFormat::default()), &who)
            .unwrap();
        ops.iter().for_each(|op| drop(doc.apply(op).unwrap()));
        let info = CommentInfo {
            author: author.into(),
            ..CommentInfo::default()
        };
        let (a, b) = (Pos::new(ids[1], 0), Pos::new(ids[1], 6));
        let (_, ops) = doc.add_comment(a, b, info, comment).unwrap();
        ops.iter().for_each(|op| drop(doc.apply(op).unwrap()));
        doc
    };
    let sita = edit("Sita", "quick", "slow", "Why?");
    let ram = edit("Ram", "lazy", "awake", "किन?");
    let out = ram.combined_with(&sita, &by());
    check(&out);
    let found: Vec<(String, String)> = out
        .changes()
        .iter()
        .map(|c| c.author.clone())
        .zip(changes(&out))
        .collect();
    let want = [
        ("Sita", "-quick"),
        ("Sita", "+slow"),
        ("Ram", "-lazy"),
        ("Ram", "+awake"),
    ];
    assert_eq!(found, want.map(|(a, b)| (a.to_string(), b.to_string())));
    let mut texts: Vec<String> = out
        .comments()
        .map(|c| out.story_text(Container::Comment(c)))
        .collect();
    texts.sort();
    assert_eq!(texts, ["Why?", "किन?"]);
    assert_eq!(out.comment_ranges().len(), 2);
    assert_eq!(content(&settle(&out, false), Container::Body).len(), 2);
    // Combining a copy with itself changes nothing.
    assert_eq!(ram.combined_with(&ram.clone(), &by()), ram);
}

const WORDS: [&str; 12] = [
    "the",
    "rent",
    "नमस्ते",
    "is",
    "due",
    "may",
    "संसार",
    "pay",
    "क्षेत्र",
    "day",
    ",",
    "one",
];

/// Paragraphs of words, and a table now and then.
fn doc_of(lines: &[Vec<usize>]) -> Doc {
    let mut doc = Doc::default();
    for (n, l) in lines.iter().enumerate() {
        let words: Vec<&str> = l.iter().map(|w| WORDS[w % WORDS.len()]).collect();
        let text = words.join(" ");
        if l.len() == 7 && n > 0 {
            table(&mut doc, &[&[&text, "x"], &[words[0], words[1]]]);
            doc.append(Container::Body, para("")).unwrap();
        } else {
            let f = CharFormat {
                bold: (l.first() == Some(&3)).then_some(true),
                ..CharFormat::default()
            };
            let p = Paragraph {
                text: RichText::plain(&text, f),
                format: ParaFormat::default(),
            };
            doc.append(Container::Body, Block::Paragraph(p)).unwrap();
        }
    }
    doc.append(Container::Body, para("the end")).unwrap();
    doc
}

proptest! {
    #[test]
    fn both_versions_are_always_in_the_result(
        mut lines in prop::collection::vec(prop::collection::vec(0usize..12, 0..9), 1..12),
        edits in prop::collection::vec((any::<prop::sample::Index>(), 0usize..6, 0usize..12, any::<prop::sample::Index>()), 0..8),
        end in 0usize..3,
    ) {
        let old = doc_of(&lines);
        for (at, what, word, to) in edits {
            if lines.is_empty() {
                break;
            }
            let i = at.index(lines.len());
            match what {
                0 => drop(lines.remove(i)),
                1 => lines.insert(i, vec![word, word + 1, word + 5]),
                2 => {
                    let l = lines.remove(i);
                    lines.insert(to.index(lines.len() + 1), l);
                }
                3 => {
                    let k = to.index(lines[i].len() + 1);
                    let rest = lines[i].split_off(k);
                    lines.insert(i + 1, rest);
                }
                4 => {
                    let k = to.index(lines[i].len() + 1);
                    lines[i].insert(k, word);
                }
                _ if !lines[i].is_empty() => {
                    let k = to.index(lines[i].len());
                    lines[i].remove(k);
                }
                _ => {}
            }
        }
        let mut new = doc_of(&lines);
        for _ in 0..end {
            new.append(Container::Body, para("something more")).unwrap();
        }
        compare(&old, &new);
        compare(&new, &old);
    }
}

/// `test ed-model -- compare_speed --include-ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn compare_speed() {
    let line = |i: usize, k: usize| {
        let words = (0..60).map(|w| format!("{}{}", WORDS[(i * 7 + w * w) % 10], (i * w) % 97));
        let mut words: Vec<String> = words.collect();
        for c in 0..k {
            words[(c * 17 + i) % 60] = format!("changed{c}");
        }
        words.join(" ")
    };
    let doc = |change: &dyn Fn(usize) -> usize| {
        let mut doc = Doc::default();
        for i in 0..10_000 {
            doc.append(Container::Body, para(&line(i, change(i))))
                .unwrap();
        }
        doc
    };
    let old = doc(&|_| 0);
    for (name, new) in [
        ("nothing changed", doc(&|_| 0)),
        (
            "every 20th paragraph",
            doc(&|i| usize::from(i % 20 == 0) * 3),
        ),
        ("every paragraph", doc(&|_| 3)),
        ("another document", doc(&|_| 60)),
    ] {
        let start = std::time::Instant::now();
        let out = new.compared_with(&old, &by());
        println!(
            "{name}: {:?}, {} blocks",
            start.elapsed(),
            out.block_count()
        );
    }
}
