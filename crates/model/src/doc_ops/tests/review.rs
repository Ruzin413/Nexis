//! Comments, notes and tracked changes.

use super::*;

const DATE: &str = "2026-12-22T10:05:42Z";

fn by(author: &str) -> Revision {
    Revision::new(author, DATE)
}

fn info(author: &str) -> CommentInfo {
    CommentInfo {
        author: author.into(),
        initials: author[..1].into(),
        date: Some(DATE.into()),
        ..CommentInfo::default()
    }
}

/// A body with one paragraph per text.
fn body(texts: &[&str]) -> (Doc, Vec<BlockId>) {
    let mut doc = Doc::default();
    let ids = texts
        .iter()
        .map(|t| doc.append(Container::Body, para(t)).unwrap())
        .collect();
    (doc, ids)
}

/// Applies operations and checks that undoing them gives `doc` back.
fn run(doc: &mut Doc, ops: Vec<DocOp>) {
    let before = doc.clone();
    let mut after = doc.clone();
    let inverses: Vec<DocOp> = ops.iter().map(|op| after.apply(op).unwrap()).collect();
    *doc = after.clone();
    for i in inverses.iter().rev() {
        after.apply(i).unwrap();
    }
    assert_eq!(after, before);
}

fn plain(text: &str) -> RichText {
    RichText::plain(text, CharFormat::default())
}

/// The texts of the body without objects.
fn shown(doc: &Doc) -> Vec<String> {
    doc.paragraphs_within(Container::Body)
        .into_iter()
        .map(|b| text_of(doc, b).replace(OBJECT, ""))
        .collect()
}

/// The commented text, a line per paragraph.
fn commented(doc: &Doc, r: &CommentRange) -> String {
    doc.segments(r.start, r.end)
        .unwrap()
        .iter()
        .map(|s| text_of(doc, s.block)[s.from..s.to].replace(OBJECT, ""))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_comment_covers_its_text_through_edits_and_undoes() {
    let (mut doc, ids) = body(&["The नमस्ते संसार text", "second one"]);
    let start = Pos::new(ids[0], "The ".len());
    let end = Pos::new(ids[1], "second".len());
    // Given backwards, as a selection may be.
    let (a, ops) = doc
        .add_comment(end, start, info("Sita"), "यो किन?\nSecond line")
        .unwrap();
    run(&mut doc, ops);
    let r = doc.comment_ranges();
    assert_eq!(r.len(), 1);
    assert_eq!(commented(&doc, &r[0]), "नमस्ते संसार text\nsecond");
    assert_eq!(
        doc.story_text(Container::Comment(a)),
        "यो किन?\nSecond line"
    );
    let c = doc.comment(a).unwrap();
    assert_eq!(
        (c.author.as_str(), c.resolved, c.reply_to),
        ("Sita", false, None)
    );

    // Typing inside the range moves its end along.
    let op = DocOp::insert_text(Pos::new(ids[1], 0), "नयाँ ", CharFormat::default());
    run(&mut doc, vec![op]);
    assert_eq!(
        commented(&doc, &doc.comment_ranges()[0]),
        "नमस्ते संसार text\nनयाँ second"
    );

    // Replies share the range and are answered as one thread.
    let (b, ops) = doc.reply_to_comment(a, info("Ram"), "किनभने").unwrap();
    run(&mut doc, ops);
    let (c, ops) = doc.reply_to_comment(b, info("Gita"), "OK").unwrap();
    run(&mut doc, ops);
    assert_eq!(doc.comment(c).unwrap().reply_to, Some(a));
    assert_eq!(doc.comment_replies(a), [b, c]);
    let ranges = doc.comment_ranges();
    assert_eq!(ranges.iter().map(|r| r.id).collect::<Vec<_>>(), [a, b, c]);
    for r in &ranges {
        assert_eq!(commented(&doc, r), "नमस्ते संसार text\nनयाँ second");
    }

    let ops = doc.resolve_comment(b, true).unwrap();
    run(&mut doc, ops);
    assert!([a, b, c].iter().all(|c| doc.comment(*c).unwrap().resolved));
    assert!(doc.resolve_comment(a, true).unwrap().is_empty());

    let ops = doc.set_comment_text(a, "changed").unwrap();
    run(&mut doc, ops);
    assert_eq!(doc.story_text(Container::Comment(a)), "changed");
    assert_eq!(doc.comment(a).unwrap().author, "Sita");

    let ops = doc.delete_comment(b).unwrap();
    run(&mut doc, ops);
    assert_eq!(doc.comments().collect::<Vec<_>>(), [a, c]);
    let ops = doc.delete_comment(a).unwrap();
    run(&mut doc, ops);
    assert_eq!(doc.comments().count(), 0);
    assert_eq!(text_of(&doc, ids[0]), "The नमस्ते संसार text");
    assert_eq!(text_of(&doc, ids[1]), "नयाँ second one");
    assert_eq!(doc.stories(), [Container::Body]);
}

#[test]
fn comments_only_go_where_files_can_hold_them() {
    let (mut doc, section) = with_headers();
    let c = place(section, HeaderPages::Default);
    let first = doc.children(c).unwrap()[0];
    let at = Pos::new(first, 0);
    assert_eq!(
        doc.add_comment(at, at, info("A"), "x"),
        Err(DocError::NoAnchorHere(first))
    );
    assert_eq!(
        doc.add_note(NoteKind::Footnote, at, "x"),
        Err(DocError::NoAnchorHere(first))
    );
    // A comment on a place, without text.
    let id = doc.body()[0];
    let at = Pos::new(id, 0);
    let (_, ops) = doc.add_comment(at, at, info("A"), "x").unwrap();
    run(&mut doc, ops);
    let r = doc.comment_ranges()[0];
    assert_eq!(r.start, r.end);
}

#[test]
fn a_suggested_resolve_conflicts_with_an_edit_of_the_comment() {
    let (mut doc, ids) = body(&["text"]);
    let at = Pos::new(ids[0], 0);
    let (a, ops) = doc.add_comment(at, at, info("A"), "x").unwrap();
    run(&mut doc, ops);
    let op = doc.resolve_comment(a, true).unwrap().remove(0);
    let targets = doc.targets(&op);
    let head = doc.children(Container::Comment(a)).unwrap()[0];
    assert_eq!(targets, [DocTarget::Block(head)]);
    let was = doc.read(&targets[0]);
    let op = DocOp::insert_text(Pos::new(head, 0), "y", CharFormat::default());
    run(&mut doc, vec![op]);
    assert_ne!(doc.read(&targets[0]), was);
}

#[test]
fn notes_number_themselves_in_reading_order() {
    let (mut doc, ids) = body(&["one two", "तीन चार"]);
    let add = |doc: &mut Doc, kind, at, text| {
        let (id, ops) = doc.add_note(kind, at, text).unwrap();
        run(doc, ops);
        id
    };
    use NoteKind::*;
    let b = add(&mut doc, Footnote, Pos::new(ids[1], "तीन".len()), "पछिल्लो");
    let a = add(
        &mut doc,
        Footnote,
        Pos::new(ids[0], 3),
        "first\nsecond line",
    );
    let e = add(&mut doc, Endnote, Pos::new(ids[0], 0), "end");
    let refs = |doc: &Doc, kind| -> Vec<(NoteId, String)> {
        let refs = doc.note_refs(kind).into_iter();
        refs.map(|r| (r.id, r.label)).collect()
    };
    assert_eq!(refs(&doc, Footnote), [(a, "1".into()), (b, "2".into())]);
    assert_eq!(refs(&doc, Endnote), [(e, "i".into())]);
    assert_eq!(doc.story_text(Container::Note(b)), "पछिल्लो");
    assert_eq!(doc.story_text(Container::Note(a)), "first\nsecond line");

    // Other numbers, and from the start again in the second section.
    let mut numbers = doc.note_numbers.clone();
    numbers.footnotes = NoteNumbers {
        format: NumFormat::Devanagari,
        start: 9,
        restart: NoteRestart::Never,
    };
    numbers.endnotes.format = NumFormat::UpperLetter;
    let op = DocOp::SetNoteNumbers(Box::new(numbers.clone()));
    run(&mut doc, vec![op]);
    assert_eq!(refs(&doc, Footnote), [(a, "९".into()), (b, "१०".into())]);
    assert_eq!(refs(&doc, Endnote), [(e, "A".into())]);
    numbers.footnotes.restart = NoteRestart::Section;
    numbers.endnotes.format = NumFormat::LowerRoman;
    numbers.footnotes.format = NumFormat::Decimal;
    doc.add_section_break(ids[0], doc.page).unwrap();
    let op = DocOp::SetNoteNumbers(Box::new(numbers.clone()));
    run(&mut doc, vec![op]);
    assert_eq!(refs(&doc, Footnote), [(a, "9".into()), (b, "9".into())]);
    numbers.footnotes.start = 0;
    let bad = doc.apply(&DocOp::SetNoteNumbers(Box::new(numbers)));
    assert_eq!(bad, Err(DocError::BadPage));
    let op = DocOp::SetNoteNumbers(Box::default());
    run(&mut doc, vec![op]);

    let ops = doc.delete_note(a).unwrap();
    run(&mut doc, ops);
    assert_eq!(refs(&doc, Footnote), [(b, "1".into())]);
    assert_eq!(doc.delete_note(a), Err(DocError::NoNote(a)));
    // A note can be commented on.
    let block = doc.children(Container::Note(b)).unwrap()[0];
    let at = Pos::new(block, 0);
    let (_, ops) = doc.add_comment(at, at, info("A"), "x").unwrap();
    run(&mut doc, ops);
    assert_eq!(doc.comment_ranges()[0].reference.block, block);
}

type Kind = ChangeKind;

fn summary(doc: &Doc) -> Vec<(ChangeKind, String, String)> {
    let text = |c: &Change| {
        let mut out = String::new();
        let segments = doc.segments(c.start, c.end).unwrap();
        for (i, s) in segments.iter().enumerate() {
            out.push_str(&text_of(doc, s.block)[s.from..s.to]);
            if s.mark || (i + 1 == segments.len() && c.mark) {
                out.push('¶');
            }
        }
        out
    };
    doc.changes()
        .iter()
        .map(|c| (c.kind, c.author.clone(), text(c)))
        .collect()
}

#[test]
fn tracked_text_is_marked_then_accepted_or_rejected() {
    let (mut doc, ids) = body(&["The quick नमस्ते fox"]);
    let id = ids[0];
    let at = |o: usize| Pos::new(id, o);
    // Ram replaces "quick" with "छिटो".
    let ops = doc
        .tracked_replace(at(4), at(9), plain("छिटो"), &by("Ram"))
        .unwrap();
    run(&mut doc, ops);
    assert_eq!(shown(&doc), ["The quickछिटो नमस्ते fox"]);
    let change = |k, a: &str, t: &str| (k, a.to_string(), t.to_string());
    assert_eq!(
        summary(&doc),
        [
            change(Kind::Deleted, "Ram", "quick"),
            change(Kind::Inserted, "Ram", "छिटो")
        ]
    );
    let f = doc.paragraph(id).unwrap().text.format_at(9).unwrap();
    let r = f.inserted.as_ref().unwrap();
    assert_eq!(r.date.as_deref(), Some("2026-12-22T10:05:00Z"));

    // Ram takes back a letter: it is gone. Sita deletes another: marked.
    let e = 9 + "छिटो".len();
    let ops = doc.tracked_delete(at(9), at(9 + "छि".len()), &by("Ram"));
    run(&mut doc, ops.unwrap());
    let ops = doc.tracked_delete(at(e - "छिटो".len()), at(e - "छि".len()), &by("Sita"));
    run(&mut doc, ops.unwrap());
    assert_eq!(shown(&doc), ["The quickटो नमस्ते fox"]);
    let changes = doc.changes();
    assert_eq!(
        summary(&doc)[1..],
        [
            change(Kind::Inserted, "Ram", "टो"),
            change(Kind::Deleted, "Sita", "टो")
        ]
    );

    let settled = |ops: Vec<DocOp>| {
        let mut d = doc.clone();
        run(&mut d, ops);
        d
    };
    assert_eq!(
        shown(&settled(doc.settle_all_changes(true))),
        ["The  नमस्ते fox"]
    );
    let back = settled(doc.settle_all_changes(false));
    assert_eq!(shown(&back), ["The quick नमस्ते fox"]);
    assert!(back.changes().is_empty());
    // One at a time: rejecting Sita's deletion leaves Ram's insertion.
    let one = settled(doc.settle_change(&changes[2], false).unwrap());
    assert_eq!(summary(&one).len(), 2);
    let one = settled(doc.settle_change(&changes[1], false).unwrap());
    assert_eq!(shown(&one), ["The quick नमस्ते fox"]);
    // Only what the range covers.
    let some = settled(doc.settle_changes(at(0), at(6), true).unwrap());
    assert_eq!(shown(&some), ["The ickटो नमस्ते fox"]);
}

#[test]
fn tracked_paragraph_marks_split_and_join() {
    let (mut doc, ids) = body(&["पहिलो दोस्रो", "last"]);
    let heading = ParaFormat {
        align: Some(Align::Center),
        ..ParaFormat::default()
    };
    let set = |block, format: &ParaFormat| DocOp::SetParaFormat {
        block,
        format: format.clone(),
    };
    let ops = vec![set(ids[1], &heading)];
    run(&mut doc, ops);
    let original = doc.clone();
    let new = doc.new_block_id();
    let at = Pos::new(ids[0], "पहिलो".len());
    let ops = doc.tracked_split(at, new, None, &by("Ram")).unwrap();
    run(&mut doc, ops);
    assert_eq!(shown(&doc), ["पहिलो", " दोस्रो", "last"]);
    assert_eq!(
        summary(&doc),
        [(Kind::Inserted, "Ram".to_string(), "¶".to_string())]
    );
    // Sita deletes from the new paragraph into the last one.
    let ops = doc.tracked_delete(Pos::new(new, 1), Pos::new(ids[1], 2), &by("Sita"));
    run(&mut doc, ops.unwrap());
    assert_eq!(summary(&doc)[1].2, "दोस्रो¶la");

    let mut yes = doc.clone();
    run(&mut yes, doc.settle_all_changes(true));
    assert_eq!(shown(&yes), ["पहिलो", " st"]);
    let mut no = doc.clone();
    run(&mut no, doc.settle_all_changes(false));
    assert_eq!(no, original);

    // Ram deletes the mark Ram made: the paragraphs join at once.
    let ops = doc.tracked_delete(at, Pos::new(new, 0), &by("Ram"));
    run(&mut doc, ops.unwrap());
    assert_eq!(shown(&doc), ["पहिलो दोस्रो", "last"]);

    // A whole deleted paragraph goes; the next keeps its look and its id.
    let (mut doc, ids) = body(&["a", "b", "c"]);
    let ops = vec![set(ids[2], &heading)];
    run(&mut doc, ops);
    let ops = doc.tracked_delete(Pos::new(ids[1], 0), Pos::new(ids[2], 0), &by("Ram"));
    run(&mut doc, ops.unwrap());
    let ops = doc.settle_all_changes(true);
    run(&mut doc, ops);
    assert_eq!(doc.body(), [ids[0], ids[2]]);
    assert_eq!(doc.paragraph(ids[2]).unwrap().format, heading);
}

#[test]
fn tracked_formatting_remembers_what_it_was() {
    let (mut doc, ids) = body(&["नमस्ते world"]);
    let original = doc.clone();
    let (a, b) = (Pos::new(ids[0], 0), Pos::new(ids[0], "नमस्ते".len()));
    let bold = |v| [CharProp::Bold(Some(v)), CharProp::BoldCs(Some(v))];
    let ops = doc.tracked_format(a, b, &bold(true), &by("Ram")).unwrap();
    run(&mut doc, ops);
    let center = [ParaProp::Align(Some(Align::Center))];
    let ops = doc.tracked_format_paragraphs(a, b, &center, &by("Ram"));
    run(&mut doc, ops.unwrap());
    let kinds: Vec<_> = doc.changes().iter().map(|c| c.kind).collect();
    assert_eq!(kinds, [Kind::ParagraphFormatted, Kind::Formatted]);

    let mut yes = doc.clone();
    run(&mut yes, doc.settle_all_changes(true));
    let p = yes.paragraph(ids[0]).unwrap();
    assert_eq!(p.format.align, Some(Align::Center));
    assert_eq!(p.text.format_at(0).unwrap().bold_cs, Some(true));
    assert!(yes.changes().is_empty());
    let mut no = doc.clone();
    run(&mut no, doc.settle_all_changes(false));
    assert_eq!(no, original);

    // Formatting it back removes the change.
    let none = [CharProp::Bold(None), CharProp::BoldCs(None)];
    let ops = doc.tracked_format(a, b, &none, &by("Sita")).unwrap();
    run(&mut doc, ops);
    let left = [ParaProp::Align(None)];
    let ops = doc.tracked_format_paragraphs(a, b, &left, &by("Sita"));
    run(&mut doc, ops.unwrap());
    assert_eq!(doc, original);
}

#[test]
fn accepting_a_deletion_keeps_comments_and_tables() {
    let (mut doc, ids) = body(&["before gone after", "x"]);
    let at = |o| Pos::new(ids[0], o);
    let (c, ops) = doc.add_comment(at(7), at(11), info("A"), "why").unwrap();
    run(&mut doc, ops);
    let len = doc.paragraph(ids[0]).unwrap().text.len();
    let ops = doc.tracked_delete(at(7), at(len - 6), &by("B")).unwrap();
    run(&mut doc, ops);
    let ops = doc.settle_all_changes(true);
    run(&mut doc, ops);
    assert_eq!(shown(&doc), ["before  after", "x"]);
    let r = doc.comment_ranges();
    assert_eq!((r[0].id, commented(&doc, &r[0])), (c, String::new()));

    // Deleting across a table takes the table too.
    let mut doc = sample();
    let order = doc.paragraphs_within(Container::Body);
    let (a, b) = (Pos::new(order[0], 0), Pos::new(*order.last().unwrap(), 1));
    let ops = doc.tracked_delete(a, b, &by("B")).unwrap();
    run(&mut doc, ops);
    assert!(doc.body().iter().any(|b| doc.table(*b).is_some()));
    let ops = doc.settle_all_changes(true);
    run(&mut doc, ops);
    assert!(doc.body().iter().all(|b| doc.table(*b).is_none()));
    assert_eq!(shown(&doc).concat(), "ast");
}

#[test]
fn accepting_everything_in_a_long_document_is_fast() {
    let texts: Vec<String> = (0..10_000)
        .map(|i| format!("Paragraph {i} नेपाली"))
        .collect();
    let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
    let (mut doc, ids) = body(&refs);
    let start = std::time::Instant::now();
    for i in (0..10_000).step_by(10) {
        let at = |o| Pos::new(ids[i], o);
        let ops = doc
            .tracked_replace(at(0), at(9), plain("अनुच्छेद"), &by("Ram"))
            .unwrap();
        for op in &ops {
            doc.apply(op).unwrap();
        }
    }
    let edit = start.elapsed() / 1000;
    let start = std::time::Instant::now();
    let changes = doc.changes();
    let list = start.elapsed();
    assert_eq!(changes.len(), 2000);
    let start = std::time::Instant::now();
    let ops = doc.settle_all_changes(true);
    for op in &ops {
        doc.apply(op).unwrap();
    }
    let settle = start.elapsed();
    println!("tracked replace {edit:?} each, list 2,000 {list:?}, accept all {settle:?}");
    // Every paragraph deleted: the worst case for joining.
    let start = std::time::Instant::now();
    let (a, b) = (Pos::new(ids[0], 0), Pos::new(ids[9_999], 0));
    for op in doc.tracked_delete(a, b, &by("Ram")).unwrap() {
        doc.apply(&op).unwrap();
    }
    for op in doc.settle_all_changes(true) {
        doc.apply(&op).unwrap();
    }
    println!("delete 9,999 paragraphs and accept: {:?}", start.elapsed());
    assert_eq!(doc.body().len(), 1);
    assert!(edit < std::time::Duration::from_millis(1));
}

/// Text and formatting of the body, without ids.
fn content(doc: &Doc) -> Vec<Paragraph> {
    let ids = doc.paragraphs_within(Container::Body);
    ids.iter()
        .map(|b| doc.paragraph(*b).unwrap().clone())
        .collect()
}

/// The body's text with `¶` for marks, without what `hide` picks.
fn visible(doc: &Doc, hide: impl Fn(&CharFormat) -> bool) -> String {
    let mut out = String::new();
    for p in content(doc) {
        let mut at = 0;
        for s in &p.text.spans {
            if !hide(&s.format) {
                out.push_str(&p.text.text[at..at + s.len]);
            }
            at += s.len;
        }
        if !p.format.mark.as_deref().is_some_and(&hide) {
            out.push('¶');
        }
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    /// Random tracked edits by two people: rejecting all gives the original
    /// back, accepting all gives what was shown as final, and each edit
    /// undoes exactly.
    #[test]
    fn tracked_edits_settle_to_known_text(
        edits in proptest::collection::vec(
            (0..7u8, (0..64usize, 0..64usize), (0..64usize, 0..64usize), any::<bool>()), 1..25),
    ) {
        let (mut doc, ids) = body(&["पहिलो अनुच्छेद one", "", "😀 क्ष two", "end"]);
        doc.apply(&DocOp::FormatParagraph {
            block: ids[2],
            props: vec![ParaProp::Align(Some(Align::Right))],
        }).unwrap();
        doc.apply(&DocOp::FormatText {
            at: Pos::new(ids[0], 0),
            len: "पहिलो".len(),
            props: vec![CharProp::Bold(Some(true))],
        }).unwrap();
        let original = content(&doc);
        for (what, a, b, who) in edits {
            let ids = doc.paragraphs_within(Container::Body);
            let pos = |(p, o): (usize, usize)| {
                let id = ids[p % ids.len()];
                Pos::new(id, boundary(&doc, id, o))
            };
            let (a, b) = (pos(a), pos(b));
            let place = |p: Pos| (ids.iter().position(|b| *b == p.block), p.offset);
            let earlier = if place(a) <= place(b) { a } else { b };
            let by = by(if who { "Ram" } else { "Sita" });
            let snippet = plain(SNIPPETS[a.offset % SNIPPETS.len()]);
            let ops = match what {
                0 => doc.tracked_insert(a, snippet, &by),
                1 => doc.tracked_delete(a, b, &by).unwrap(),
                2 => {
                    let id = doc.new_block_id();
                    doc.tracked_split(a, id, None, &by).unwrap()
                }
                3 => doc.tracked_replace(a, b, snippet, &by).unwrap(),
                4 => doc.tracked_format(a, b, &[char_prop(a.offset % 7)], &by).unwrap(),
                5 => {
                    let p = [ParaProp::Align(Some(Align::Center))];
                    doc.tracked_format_paragraphs(a, b, &p, &by).unwrap()
                }
                _ => doc.tracked_delete(a, Pos::new(a.block, doc.paragraph(a.block).unwrap().text.len()), &by).unwrap(),
            };
            run(&mut doc, ops);
            prop_assert!(doc.check_pos(earlier).is_ok());
        }
        let last = visible(&doc, |f| f.deleted.is_some());
        let first = visible(&doc, |f| f.inserted.is_some());
        let mut yes = doc.clone();
        run(&mut yes, doc.settle_all_changes(true));
        prop_assert_eq!(visible(&yes, |_| false), last);
        prop_assert!(yes.changes().is_empty());
        let mut no = doc.clone();
        run(&mut no, doc.settle_all_changes(false));
        prop_assert_eq!(visible(&no, |_| false), first);
        prop_assert_eq!(&content(&no), &original);
        // One change at a time, in any order, ends the same.
        let mut one = doc;
        while let Some(c) = one.changes().pop() {
            let ops = one.settle_change(&c, false).unwrap();
            prop_assert!(!ops.is_empty());
            for op in &ops {
                one.apply(op).unwrap();
            }
        }
        prop_assert_eq!(content(&one), original);
    }
}
