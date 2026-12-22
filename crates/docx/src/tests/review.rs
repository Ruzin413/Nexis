//! Comments, footnotes, endnotes and tracked changes in files.

use std::collections::BTreeSet;
use std::sync::Arc;

use super::*;
use crate::DocxFile;

const DATE: &str = "2026-12-22T10:05:00Z";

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

fn apply(doc: &mut Doc, ops: Vec<DocOp>) {
    for op in &ops {
        doc.apply(op).unwrap();
    }
}

fn plain(text: &str) -> RichText {
    RichText::plain(text, CharFormat::default())
}

// ---------------------------------------------------------------------------
// Comparing documents without the markup they came from

fn revision(r: &Option<Arc<Revision>>) -> Option<(String, Option<String>, bool)> {
    let r = r.as_ref()?;
    Some((r.author.clone(), r.date.clone(), r.moved))
}

fn bare(f: &CharFormat) -> CharFormat {
    CharFormat {
        origin: None,
        ..f.untracked()
    }
}

/// One character: what it is, its format, who inserted, deleted and
/// formatted it. An object has no format of its own to compare.
fn show_char(c: char, f: &CharFormat) -> String {
    let look = if c == OBJECT {
        CharFormat::default()
    } else {
        bare(f)
    };
    let change = f
        .change
        .as_ref()
        .filter(|_| c != OBJECT)
        .map(|c| (c.revision.author.clone(), bare(&c.old)));
    format!(
        "{c} {} {:?} {:?} {change:?}",
        if look == CharFormat::default() {
            String::new()
        } else {
            format!("{look:?}")
        },
        revision(&f.inserted),
        revision(&f.deleted)
    )
}

/// Everything about the document's text that saving has to keep.
fn state(doc: &Doc) -> Vec<String> {
    let mut out = Vec::new();
    let anchors = doc.comment_ranges();
    let kept: BTreeSet<CommentId> = anchors.iter().map(|r| r.id).collect();
    let noted: BTreeSet<NoteId> = [NoteKind::Footnote, NoteKind::Endnote]
        .into_iter()
        .flat_map(|k| doc.note_refs(k))
        .map(|r| r.id)
        .collect();
    for story in doc.stories() {
        // What an edit left without a reference is not saved.
        match story {
            Container::Comment(c) if !kept.contains(&c) => continue,
            Container::Note(n) if !noted.contains(&n) => continue,
            _ => {}
        }
        out.push(format!("{story:?}"));
        for id in doc.blocks_within(story) {
            let Some(p) = doc.paragraph(id) else {
                out.push("other".into());
                continue;
            };
            let f = &p.format;
            let mark = f.mark.as_deref().cloned().unwrap_or_default();
            let change = f
                .change
                .as_ref()
                .map(|c| (&c.revision.author, &c.old.align));
            out.push(format!(
                "{:?} {change:?} {}",
                f.align,
                show_char('¶', &mark)
            ));
            let mut at = 0;
            let mut objects = p.text.objects.iter();
            for s in &p.text.spans {
                for c in p.text.text[at..at + s.len].chars() {
                    let mut line = show_char(c, &s.format);
                    if c == OBJECT
                        && let Some(Inline::Opaque(o)) = objects.next()
                    {
                        line.push_str(&format!("{} {:?}", o.kind, o.anchor()));
                    }
                    out.push(line);
                }
                at += s.len;
            }
        }
        if let Container::Comment(c) = story {
            out.push(format!("{:?}", doc.comment(c)));
        }
    }
    out
}

fn reopen(file: &DocxFile, doc: &Doc) -> (Vec<u8>, Doc, DocxFile) {
    let bytes = file.save(doc).unwrap();
    let (again, file) = open(&bytes).unwrap();
    // Every XML part parses.
    for (name, text) in parts(&bytes) {
        if name.ends_with(".xml") {
            crate::xml::Tree::parse(std::str::from_utf8(&text).unwrap(), 0..text.len(), &name)
                .unwrap();
        }
    }
    (bytes, again, file)
}

/// The first line where two states differ.
fn difference(a: &Doc, b: &Doc) -> Option<String> {
    let (a, b) = (state(a), state(b));
    let i = (0..a.len().max(b.len())).find(|i| a.get(*i) != b.get(*i))?;
    let around = &a[i.saturating_sub(3)..i];
    Some(format!(
        "line {i}: {:?}\nnot {:?}\nafter {around:#?}",
        a.get(i),
        b.get(i)
    ))
}

fn saves_and_reads_back(file: &DocxFile, doc: &Doc) -> Vec<u8> {
    let (bytes, again, _) = reopen(file, doc);
    assert_eq!(difference(&again, doc), None);
    bytes
}

// ---------------------------------------------------------------------------
// Files with known content

const TRACKED: &str = r#"<w:p w:rsidR="00AA"><w:pPr><w:jc w:val="center"/><w:rPr><w:ins w:id="10" w:author="Sita" w:date="2026-01-02T03:04:00Z"/><w:lang w:val="ne-NP"/></w:rPr><w:pPrChange w:id="11" w:author="Ram" w:date="2026-01-03T00:00:00Z"><w:pPr><w:keepNext/><w:jc w:val="right"/></w:pPr></w:pPrChange></w:pPr><w:r><w:t xml:space="preserve">Keep </w:t></w:r><w:ins w:id="12" w:author="Sita" w:date="2026-01-02T03:04:00Z" w16du:dateUtc="2026-01-01T21:19:00Z"><w:r w:rsidR="00BB"><w:rPr><w:lang w:val="ne-NP"/></w:rPr><w:t xml:space="preserve">नयाँ </w:t></w:r><w:del w:id="13" w:author="Ram"><w:r><w:delText xml:space="preserve">both </w:delText></w:r></w:del></w:ins><w:del w:id="14" w:author="Ram" w:date="2026-01-03T00:00:00Z"><w:r><w:delText xml:space="preserve">पुरानो </w:delText><w:tab/></w:r></w:del><w:r><w:rPr><w:b/><w:rPrChange w:id="15" w:author="Gita &amp; co" w:date="2026-01-04T00:00:00Z"><w:rPr><w:i/><w:kern w:val="28"/></w:rPr></w:rPrChange></w:rPr><w:t>styled</w:t></w:r></w:p>"#;
const MOVED: &str = r#"<w:p><w:moveFromRangeStart w:id="20" w:author="Ram" w:date="2026-01-03T00:00:00Z" w:name="move1"/><w:moveFrom w:id="21" w:author="Ram" w:date="2026-01-03T00:00:00Z"><w:r><w:t>moved</w:t></w:r></w:moveFrom><w:moveFromRangeEnd w:id="20"/><w:r><w:t xml:space="preserve"> stays </w:t></w:r><w:moveToRangeStart w:id="22" w:author="Ram" w:date="2026-01-03T00:00:00Z" w:name="move1"/><w:moveTo w:id="23" w:author="Ram" w:date="2026-01-03T00:00:00Z"><w:r><w:t>moved</w:t></w:r></w:moveTo><w:moveToRangeEnd w:id="22"/></w:p>"#;
const DELETED_FIELD: &str = r#"<w:p><w:hyperlink w:anchor="x"><w:ins w:id="30" w:author="Ram"><w:r><w:t>linked</w:t></w:r></w:ins></w:hyperlink><w:del w:id="31" w:author="Ram"><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:delInstrText xml:space="preserve"> PAGE </w:delInstrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:delText>4</w:delText></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:del></w:p>"#;
const TALK: &str = r#"<w:commentRangeStart w:id="3"/><w:p><w:commentRangeStart w:id="1"/><w:commentRangeStart w:id="2"/><w:r><w:t>Discussed पाठ</w:t></w:r><w:commentRangeEnd w:id="1"/><w:r><w:commentReference w:id="1"/></w:r><w:commentRangeEnd w:id="2"/><w:r><w:commentReference w:id="2"/></w:r><w:r><w:t xml:space="preserve"> and noted</w:t></w:r><w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteReference w:id="2"/></w:r><w:r><w:endnoteReference w:id="2"/></w:r><w:r><w:footnoteReference w:customMarkFollows="1" w:id="5"/><w:t>*</w:t></w:r></w:p><w:p><w:r><w:t>last</w:t></w:r><w:commentRangeEnd w:id="3"/><w:r><w:commentReference w:id="3"/></w:r></w:p>"#;

const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml" xmlns:w16du="http://schemas.microsoft.com/office/word/2023/wordml/word16du" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" mc:Ignorable="w14 w15 w16du""#;

const COMMENT1: &str = r#"<w:comment w:id="1" w:author="Sita" w:date="2026-01-02T03:04:00Z" w:initials="S"><w:p w14:paraId="0A000001"><w:r><w:annotationRef/></w:r><w:r><w:t>Why?</w:t></w:r></w:p><w:p w14:paraId="0A000002"><w:hyperlink r:id="rId1"><w:r><w:t>हेर्नुहोस्</w:t></w:r></w:hyperlink></w:p></w:comment>"#;
const COMMENT2: &str = r#"<w:comment w:id="2" w:author="Ram" w:initials="R"><w:p w14:paraId="0a000003"><w:r><w:t>Because.</w:t></w:r></w:p></w:comment>"#;
const COMMENT3: &str =
    r#"<w:comment w:id="3" w:author="Gita"><w:p><w:r><w:t>old style</w:t></w:r></w:p></w:comment>"#;
const NOTE2: &str = r#"<w:footnote w:id="2"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> टिप्पणी one</w:t></w:r></w:p></w:footnote>"#;

fn sample() -> Vec<u8> {
    let xml = |s: String| format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>{s}"#);
    let sep = |n: &str| {
        format!(
            r#"<w:{n} w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:{n}><w:{n} w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:{n}>"#
        )
    };
    let parts = [
        (
            "document",
            format!(
                "<w:document {NS}><w:body>{TRACKED}{MOVED}{DELETED_FIELD}{TALK}</w:body></w:document>"
            ),
        ),
        (
            "comments",
            format!("<w:comments {NS}>{COMMENT1}{COMMENT2}{COMMENT3}</w:comments>"),
        ),
        (
            "commentsExtended",
            format!(
                r#"<w15:commentsEx {NS}><w15:commentEx w15:paraId="0A000002" w15:done="1"/><w15:commentEx w15:paraId="0A000003" w15:paraIdParent="0A000002" w15:done="1"/></w15:commentsEx>"#
            ),
        ),
        (
            "footnotes",
            format!(
                r#"<w:footnotes {NS}>{}{NOTE2}<w:footnote w:id="5"><w:p><w:r><w:t>star</w:t></w:r></w:p></w:footnote></w:footnotes>"#,
                sep("footnote")
            ),
        ),
        (
            "endnotes",
            format!(
                r#"<w:endnotes {NS}>{}<w:endnote w:id="2"><w:p><w:r><w:t>अन्त्य</w:t></w:r></w:p></w:endnote></w:endnotes>"#,
                sep("endnote")
            ),
        ),
        (
            "settings",
            format!(
                r#"<w:settings {NS}><w:footnotePr><w:footnote w:id="-1"/><w:footnote w:id="0"/></w:footnotePr><w:endnotePr><w:endnote w:id="-1"/><w:endnote w:id="0"/></w:endnotePr></w:settings>"#
            ),
        ),
    ];
    let mut p = Package::new();
    for (name, text) in parts {
        let ct = match name {
            "document" => format!("{CT}document.main+xml"),
            n => format!("{CT}{n}+xml"),
        };
        p.set_part(&format!("/word/{name}.xml"), &ct, xml(text))
            .unwrap();
    }
    p.add_relationship(None, rel("rId1", "officeDocument", "word/document.xml"))
        .unwrap();
    let main = Some("/word/document.xml");
    for (i, n) in ["comments", "footnotes", "endnotes", "settings"]
        .iter()
        .enumerate()
    {
        p.add_relationship(main, rel(&format!("rId{}", i + 1), n, &format!("{n}.xml")))
            .unwrap();
    }
    p.add_relationship(
        main,
        Relationship {
            id: "rId9".into(),
            rel_type: "http://schemas.microsoft.com/office/2011/relationships/commentsExtended"
                .into(),
            target: "commentsExtended.xml".into(),
            external: false,
        },
    )
    .unwrap();
    let link = Relationship {
        external: true,
        ..rel("rId1", "hyperlink", "https://example.com/")
    };
    p.add_relationship(Some("/word/comments.xml"), link)
        .unwrap();
    p.save().unwrap()
}

/// The changes as (kind, moved, author, text).
fn changes(doc: &Doc) -> Vec<(ChangeKind, bool, String, String)> {
    let text = |c: &Change| {
        let t = &doc.paragraph(c.start.block).unwrap().text.text;
        let end = if c.end.block == c.start.block {
            c.end.offset
        } else {
            t.len()
        };
        t[c.start.offset..end].to_string()
    };
    let all = doc.changes().into_iter();
    all.map(|c| (c.kind, c.moved, c.author.clone(), text(&c)))
        .collect()
}

const COMMENT: fn(u32) -> CommentId = CommentId;

fn note(kind: NoteKind, id: u32) -> NoteId {
    NoteId { kind, id }
}

#[test]
fn reads_changes_comments_and_notes() {
    let bytes = sample();
    let (doc, file) = open(&bytes).unwrap();
    use ChangeKind::*;
    let c = |k, moved, who: &str, t: &str| (k, moved, who.to_string(), t.to_string());
    let o = OBJECT;
    assert_eq!(
        changes(&doc),
        [
            c(
                ParagraphFormatted,
                false,
                "Ram",
                "Keep नयाँ both पुरानो \tstyled"
            ),
            c(Inserted, false, "Sita", "नयाँ both "),
            c(Deleted, false, "Ram", "both पुरानो \t"),
            c(Formatted, false, "Gita & co", "styled"),
            c(Inserted, false, "Sita", ""),
            c(Deleted, true, "Ram", "moved"),
            c(Inserted, true, "Ram", "moved"),
            c(Inserted, false, "Ram", "linked"),
            c(Deleted, false, "Ram", &o.to_string()),
        ]
    );
    let p = doc.paragraph(doc.body()[0]).unwrap();
    assert_eq!(p.format.align, Some(Align::Center));
    assert_eq!(
        p.format.change.as_ref().unwrap().old.align,
        Some(Align::Right)
    );
    let last = p.text.spans.last().unwrap();
    assert_eq!(last.format.bold, Some(true));
    let old = &last.format.change.as_ref().unwrap().old;
    assert_eq!((old.bold, old.italic), (None, Some(true)));

    // Comments: a resolved thread, and one without the newer parts, whose
    // range starts between two paragraphs.
    let all: Vec<CommentId> = doc.comments().collect();
    assert_eq!(all, [COMMENT(1), COMMENT(2), COMMENT(3)]);
    let a = doc.comment(COMMENT(1)).unwrap();
    assert_eq!((a.author.as_str(), a.initials.as_str()), ("Sita", "S"));
    assert_eq!(a.date.as_deref(), Some("2026-01-02T03:04:00Z"));
    assert!(a.resolved && a.reply_to.is_none());
    let b = doc.comment(COMMENT(2)).unwrap();
    assert!(b.resolved && b.reply_to == Some(COMMENT(1)));
    assert!(!doc.comment(COMMENT(3)).unwrap().resolved);
    assert_eq!(
        doc.story_text(Container::Comment(COMMENT(1))),
        "Why?\nहेर्नुहोस्"
    );
    let r = doc.comment_ranges();
    let t = &doc.paragraph(r[0].start.block).unwrap().text.text;
    assert_eq!(
        t[r[0].start.offset..r[0].end.offset].replace(o, ""),
        "Discussed पाठ"
    );

    // Notes: one has a mark of its own and does not count.
    let refs = doc.note_refs(NoteKind::Footnote);
    let labels: Vec<_> = refs.iter().map(|r| (r.id.id, r.label.as_str())).collect();
    assert_eq!(labels, [(2, "1"), (5, "*")]);
    assert_eq!(doc.note_refs(NoteKind::Endnote)[0].label, "i");
    let story = Container::Note(note(NoteKind::Footnote, 2));
    assert_eq!(doc.story_text(story), "टिप्पणी one");
    assert_eq!(
        doc.children(Container::Note(note(NoteKind::Footnote, 0))),
        None
    );

    assert!(changed_parts(&bytes, &file.save(&doc).unwrap()).is_empty());
}

#[test]
fn an_edit_next_to_changes_keeps_them() {
    let bytes = sample();
    let (mut doc, file) = open(&bytes).unwrap();
    for b in doc.body().to_vec() {
        apply(
            &mut doc,
            vec![DocOp::insert_text(
                Pos::new(b, 0),
                "x",
                CharFormat::default(),
            )],
        );
    }
    let saved = saves_and_reads_back(&file, &doc);
    assert_eq!(changed_parts(&bytes, &saved), ["/word/document.xml"]);
    let xml = part_text(&saved, "/word/document.xml");
    for kept in [
        r#"w:author="Sita" w:date="2026-01-02T03:04:00Z" w16du:dateUtc="2026-01-01T21:19:00Z"><w:r w:rsidR="00BB"><w:rPr><w:lang w:val="ne-NP"/></w:rPr><w:t xml:space="preserve">नयाँ </w:t></w:r><w:del "#,
        r#"<w:r><w:delText xml:space="preserve">पुरानो </w:delText><w:tab/></w:r></w:del>"#,
        r#"w:author="Gita &amp; co" w:date="2026-01-04T00:00:00Z"><w:rPr><w:i/><w:kern w:val="28"/></w:rPr></w:rPrChange></w:rPr><w:t>styled</w:t>"#,
        r#"<w:pPr><w:keepNext/><w:jc w:val="right"/></w:pPr></w:pPrChange></w:pPr>"#,
        r#"w:date="2026-01-02T03:04:00Z"/><w:lang w:val="ne-NP"/></w:rPr>"#,
        r#"w:date="2026-01-03T00:00:00Z"><w:r><w:t>moved</w:t></w:r></w:moveTo>"#,
        r#"<w:delInstrText xml:space="preserve"> PAGE </w:delInstrText>"#,
        r#"<w:hyperlink w:anchor="x" w:history="1"><w:ins "#,
        r#"<w:commentRangeStart w:id="3"/><w:commentRangeStart w:id="1"/>"#,
        // Word calls the file corrupted if either of these changes.
        r#"<w:r><w:footnoteReference w:customMarkFollows="1" w:id="5"/><w:t>*</w:t></w:r>"#,
        r#"<w:r><w:t>moved</w:t></w:r></w:moveFrom>"#,
    ] {
        assert!(xml.contains(kept), "{kept} lost in\n{xml}");
    }
    // Every change has an id of its own.
    let tags = [
        "<w:ins ",
        "<w:del ",
        "<w:moveFrom ",
        "<w:moveTo ",
        "<w:rPrChange ",
        "<w:pPrChange ",
    ];
    let ids: Vec<&str> = tags
        .iter()
        .flat_map(|t| xml.split(t).skip(1))
        .map(|s| {
            s.split("w:id=\"")
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap()
        })
        .collect();
    assert_eq!(ids.len(), 10);
    assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), 10);
}

#[test]
fn accepted_and_rejected_files_have_no_changes_left() {
    let (doc, file) = open(&sample()).unwrap();
    let mut yes = doc.clone();
    let ops = yes.settle_all_changes(true);
    apply(&mut yes, ops);
    let xml = part_text(&saves_and_reads_back(&file, &yes), "/word/document.xml");
    let visible =
        |d: &Doc| -> Vec<String> { texts(d).iter().map(|t| t.replace(OBJECT, "")).collect() };
    assert_eq!(
        visible(&yes)[..3],
        ["Keep नयाँ styled", " stays moved", "linked"]
    );
    for tag in [
        "w:ins ",
        "w:del ",
        "delText",
        "Change ",
        "w:moveFrom ",
        "w:moveTo ",
    ] {
        assert!(!xml.contains(tag), "{tag} left in {xml}");
    }
    let mut no = doc.clone();
    let ops = no.settle_all_changes(false);
    apply(&mut no, ops);
    let xml = part_text(&saves_and_reads_back(&file, &no), "/word/document.xml");
    // Rejecting the first paragraph's mark joins it with the second.
    assert_eq!(visible(&no)[0], "Keep पुरानो \tstyledmoved stays ");
    assert!(
        xml.contains("<w:r><w:rPr><w:i/><w:kern w:val=\"28\"/></w:rPr><w:t>styled</w:t>"),
        "{xml}"
    );
    assert!(xml.contains("<w:keepNext/><w:jc w:val=\"right\"/>"));
    // The field is there again, with the names of text that shows.
    assert!(xml.contains("<w:instrText xml:space=\"preserve\"> PAGE </w:instrText>"));
    assert!(!xml.contains("delText") && !xml.contains("delInstrText"));
}

#[test]
fn comment_edits_change_only_their_parts() {
    let bytes = sample();
    let (doc, file) = open(&bytes).unwrap();
    let extended = "/word/commentsExtended.xml";

    // Open a resolved thread again: only its state changes.
    let mut d = doc.clone();
    let ops = d.resolve_comment(COMMENT(2), false).unwrap();
    apply(&mut d, ops);
    let saved = saves_and_reads_back(&file, &d);
    assert_eq!(changed_parts(&bytes, &saved), [extended]);
    assert!(part_text(&saved, extended).contains(
        r#"<w15:commentEx w15:paraId="0A000002" w15:done="0"/><w15:commentEx w15:paraId="0A000003" w15:paraIdParent="0A000002" w15:done="0"/>"#
    ));

    // Resolve one that has no paragraph id: it gets one.
    let mut d = doc.clone();
    let ops = d.resolve_comment(COMMENT(3), true).unwrap();
    apply(&mut d, ops);
    let saved = saves_and_reads_back(&file, &d);
    assert_eq!(
        changed_parts(&bytes, &saved),
        ["/word/comments.xml", extended]
    );
    let xml = part_text(&saved, "/word/comments.xml");
    assert!(xml.contains(COMMENT1) && xml.contains(COMMENT2));

    // Edit the text of one: the others keep their bytes.
    let mut d = doc.clone();
    let block = d.children(Container::Comment(COMMENT(2))).unwrap()[0];
    apply(
        &mut d,
        vec![DocOp::insert_text(
            Pos::new(block, 0),
            "ठीक ",
            CharFormat::default(),
        )],
    );
    let saved = saves_and_reads_back(&file, &d);
    assert_eq!(changed_parts(&bytes, &saved), ["/word/comments.xml"]);
    let xml = part_text(&saved, "/word/comments.xml");
    assert!(xml.contains(COMMENT1) && xml.contains(COMMENT3));

    // Reply to the plain one; delete the thread.
    let mut d = doc.clone();
    let (id, ops) = d
        .reply_to_comment(COMMENT(3), info("Hari"), "उत्तर")
        .unwrap();
    apply(&mut d, ops);
    let ops = d.delete_comment(COMMENT(1)).unwrap();
    apply(&mut d, ops);
    let saved = saves_and_reads_back(&file, &d);
    let (again, _) = open(&saved).unwrap();
    assert_eq!(again.comments().collect::<Vec<_>>(), [COMMENT(3), id]);
    assert_eq!(again.comment(id).unwrap().reply_to, Some(COMMENT(3)));
    assert!(!part_text(&saved, extended).contains("0A00000"));

    // Without the third comment nothing of it stays, not even the anchor
    // that stood between two paragraphs.
    let mut d = doc.clone();
    let ops = d.delete_comment(COMMENT(3)).unwrap();
    apply(&mut d, ops);
    let xml = part_text(&saves_and_reads_back(&file, &d), "/word/document.xml");
    assert!(!xml.contains("w:commentRangeStart w:id=\"3\""));
    assert!(xml.contains("w:commentRangeStart w:id=\"1\""));
}

#[test]
fn note_edits_change_only_their_parts() {
    let bytes = sample();
    let (doc, file) = open(&bytes).unwrap();
    let mut d = doc.clone();
    let block = d
        .children(Container::Note(note(NoteKind::Endnote, 2)))
        .unwrap()[0];
    apply(
        &mut d,
        vec![DocOp::insert_text(
            Pos::new(block, 0),
            "x",
            CharFormat::default(),
        )],
    );
    let saved = saves_and_reads_back(&file, &d);
    assert_eq!(changed_parts(&bytes, &saved), ["/word/endnotes.xml"]);

    let mut d = doc.clone();
    let ops = d.delete_note(note(NoteKind::Footnote, 2)).unwrap();
    apply(&mut d, ops);
    let saved = saves_and_reads_back(&file, &d);
    assert_eq!(
        changed_parts(&bytes, &saved),
        ["/word/document.xml", "/word/footnotes.xml"]
    );
    let xml = part_text(&saved, "/word/footnotes.xml");
    assert!(!xml.contains("टिप्पणी") && xml.contains("star") && xml.contains("separator"));

    // Deleting text with the reference in it takes the note along when
    // saving; undo has it back.
    let mut d = doc.clone();
    let at = d.note_refs(NoteKind::Footnote)[0].at;
    let undo = d
        .apply(&DocOp::DeleteText {
            at,
            len: OBJECT.len_utf8(),
        })
        .unwrap();
    let xml = part_text(&file.save(&d).unwrap(), "/word/footnotes.xml");
    assert!(!xml.contains("टिप्पणी"));
    d.apply(&undo).unwrap();
    assert!(changed_parts(&bytes, &file.save(&d).unwrap()).is_empty());
}

/// A document made here with every feature. Used for Word too.
fn made() -> Doc {
    let mut doc = blank();
    let first = doc.body()[0];
    let mut ids = vec![first];
    apply(
        &mut doc,
        vec![DocOp::insert_text(
            Pos::new(first, 0),
            "The quick fox जम्प्यो here",
            CharFormat::default(),
        )],
    );
    for t in ["दोस्रो अनुच्छेद second", "third to delete", "fourth stays"]
    {
        let id = doc.new_block_id();
        let p = Paragraph::new(t, ParaFormat::default());
        apply(
            &mut doc,
            vec![DocOp::insert_paragraph(
                Container::Body,
                ids.last().copied(),
                id,
                p,
            )],
        );
        ids.push(id);
    }
    let at = |i: usize, o: usize| Pos::new(ids[i], o);
    let steps: Vec<Vec<DocOp>> = vec![
        // From the end, so that the offsets hold.
        doc.tracked_delete(at(2, 0), at(3, 0), &by("Sita")).unwrap(),
        doc.tracked_format_paragraphs(
            at(1, 0),
            at(1, 0),
            &[ParaProp::Align(Some(Align::Center))],
            &by("Ram"),
        )
        .unwrap(),
        doc.tracked_format(
            at(0, 10),
            at(0, 13),
            &[CharProp::Bold(Some(true))],
            &by("Ram"),
        )
        .unwrap(),
        doc.tracked_replace(at(0, 4), at(0, 9), plain("छिटो"), &by("Ram"))
            .unwrap(),
    ];
    for ops in steps {
        apply(&mut doc, ops);
    }
    let split = doc.new_block_id();
    let ops = doc
        .tracked_split(at(1, "दोस्रो".len()), split, None, &by("Sita"))
        .unwrap();
    apply(&mut doc, ops);
    let end = doc.paragraph(ids[3]).unwrap().text.len();
    let (a, ops) = doc
        .add_comment(at(3, 0), at(3, 6), info("Sita"), "किन यहाँ?\nSecond line")
        .unwrap();
    apply(&mut doc, ops);
    let (_, ops) = doc
        .reply_to_comment(a, info("Ram"), "Because उत्तर")
        .unwrap();
    apply(&mut doc, ops);
    let ops = doc.resolve_comment(a, true).unwrap();
    apply(&mut doc, ops);
    let (_, ops) = doc
        .add_comment(at(0, 0), at(0, 3), info("Gita"), "open one")
        .unwrap();
    apply(&mut doc, ops);
    let end = Pos::new(ids[3], end + 6 * OBJECT.len_utf8());
    let (_, ops) = doc.add_note(NoteKind::Endnote, end, "अन्त्य टिप्पणी").unwrap();
    apply(&mut doc, ops);
    let (_, ops) = doc
        .add_note(NoteKind::Footnote, end, "पाद टिप्पणी\nmore")
        .unwrap();
    apply(&mut doc, ops);
    let (_, ops) = doc
        .add_note(NoteKind::Footnote, Pos::new(ids[0], 0), "very first")
        .unwrap();
    apply(&mut doc, ops);
    doc
}

pub(super) fn write_samples(dir: &std::path::Path) {
    let write = |name: &str, bytes: Vec<u8>| std::fs::write(dir.join(name), bytes).unwrap();
    let doc = made();
    write("review.docx", save_new(&doc).unwrap());
    for (name, accept) in [
        ("review-accepted.docx", true),
        ("review-rejected.docx", false),
    ] {
        let mut d = doc.clone();
        let ops = d.settle_all_changes(accept);
        apply(&mut d, ops);
        write(name, save_new(&d).unwrap());
    }
    write("review-sample.docx", sample());
    let (mut d, file) = open(&sample()).unwrap();
    for b in d.body().to_vec() {
        apply(
            &mut d,
            vec![DocOp::insert_text(
                Pos::new(b, 0),
                "x",
                CharFormat::default(),
            )],
        );
    }
    write("review-sample-edited.docx", file.save(&d).unwrap());
    let ops = d.settle_all_changes(true);
    apply(&mut d, ops);
    write("review-sample-accepted.docx", file.save(&d).unwrap());
    // A comment Word wrote: replied to, and in another file deleted.
    let (word, file) = open(&data_file("word.docx")).unwrap();
    let id = word.comments().next().unwrap();
    let mut d = word.clone();
    let (_, ops) = d.reply_to_comment(id, info("Ram"), "जवाफ").unwrap();
    apply(&mut d, ops);
    write("review-word-replied.docx", file.save(&d).unwrap());
    let mut d = word.clone();
    let ops = d.delete_comment(id).unwrap();
    apply(&mut d, ops);
    let ops = d
        .delete_note(d.note_refs(NoteKind::Footnote)[0].id)
        .unwrap();
    apply(&mut d, ops);
    write("review-word-deleted.docx", file.save(&d).unwrap());
}

#[test]
fn a_new_document_saves_all_of_it() {
    let doc = made();
    let bytes = saves_and_reads_back(&DocxFile::new().unwrap(), &doc);
    let (again, file) = open(&bytes).unwrap();
    assert!(changed_parts(&bytes, &file.save(&again).unwrap()).is_empty());
    let labels = |k| -> Vec<String> { again.note_refs(k).into_iter().map(|r| r.label).collect() };
    assert_eq!(labels(NoteKind::Footnote), ["1", "2"]);
    assert_eq!(labels(NoteKind::Endnote), ["i"]);
    let thread = again.comments().next().unwrap();
    assert_eq!(again.comment_replies(thread).len(), 1);
    let text = |name: &str| part_text(&bytes, name);
    assert!(text("/word/footnotes.xml").contains(r#"<w:footnote w:type="separator" w:id="-1">"#));
    assert!(text("/word/footnotes.xml").contains("<w:footnoteRef/>"));
    assert!(text("/word/endnotes.xml").contains("<w:endnoteRef/>"));
    let settings = text("/word/settings.xml");
    assert!(settings.contains(r#"<w:characterSpacingControl w:val="doNotCompress"/><w:footnotePr><w:footnote w:id="-1"/><w:footnote w:id="0"/></w:footnotePr><w:endnotePr>"#), "{settings}");
    let comments = text("/word/comments.xml");
    assert!(
        comments.contains(r#"w:author="Sita" w:date="2026-12-22T10:05:00Z" w:initials="S">"#),
        "{comments}"
    );
    assert!(comments.contains("mc:Ignorable=\"w14\""));
}

#[test]
fn copied_and_misplaced_anchors_are_left_out() {
    let (mut doc, file) = open(&sample()).unwrap();
    // The commented text pasted a second time, before the first.
    let talk = doc.body()[3];
    let text = doc.paragraph(talk).unwrap().text.clone();
    let copy = doc.new_block_id();
    let p = Paragraph {
        text: text.clone(),
        format: ParaFormat::default(),
    };
    apply(
        &mut doc,
        vec![DocOp::insert_paragraph(
            Container::Body,
            None,
            copy,
            p.clone(),
        )],
    );
    // And in a header, where neither comments nor notes can be.
    let header = Container::Header(HeaderPlace::new(
        Section::Last,
        HeaderKind::Header,
        HeaderPages::Default,
    ));
    let id = doc.new_block_id();
    apply(&mut doc, vec![DocOp::insert_paragraph(header, None, id, p)]);
    let (bytes, again, _) = reopen(&file, &doc);
    let xml = part_text(&bytes, "/word/document.xml");
    for one in [
        "commentRangeStart w:id=\"1\"",
        "commentReference w:id=\"1\"",
    ] {
        assert_eq!(xml.matches(one).count(), 1);
    }
    assert!(xml.contains(&TALK[TALK.find("<w:p>").unwrap()..TALK.find("</w:p>").unwrap()]));
    let head = part_text(&bytes, "/word/header1.xml");
    assert!(head.contains("Discussed") && !head.contains("omment") && !head.contains("noteRef"));
    assert_eq!(again.comments().count(), 3);
}

#[test]
fn broken_parts_do_not_stop_the_document() {
    let bytes = sample();
    for (part, text) in [
        ("comments", "<w:comments"),
        ("footnotes", ""),
        ("commentsExtended", "<x>"),
        (
            "comments",
            r#"<w:comments xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#,
        ),
    ] {
        let name = format!("/word/{part}.xml");
        let mut p = Package::open(&bytes).unwrap();
        p.set_part(&name, &format!("{CT}{part}+xml"), text).unwrap();
        let bytes = p.save().unwrap();
        let (mut doc, file) = open(&bytes).unwrap();
        assert!(changed_parts(&bytes, &file.save(&doc).unwrap()).is_empty());
        // Anchors of comments that could not be read stay.
        let talk = doc.body()[3];
        apply(
            &mut doc,
            vec![DocOp::insert_text(
                Pos::new(talk, 0),
                "x",
                CharFormat::default(),
            )],
        );
        let xml = part_text(&file.save(&doc).unwrap(), "/word/document.xml");
        assert!(
            xml.contains("commentReference w:id=\"1\"")
                && xml.contains("footnoteReference w:id=\"2\"")
        );
        // New ones can still be made.
        let (_, ops) = doc
            .add_comment(Pos::new(talk, 0), Pos::new(talk, 1), info("A"), "x")
            .unwrap();
        apply(&mut doc, ops);
        file.save(&doc).unwrap();
    }
}

#[test]
fn ten_thousand_paragraphs_with_a_thousand_changes() {
    let mut doc = blank();
    let mut ids = doc.body().to_vec();
    let mut fragment = Fragment::default();
    for i in 0..10_000 {
        let id = doc.new_block_id();
        let p = Paragraph::new(
            &format!("Paragraph {i} with some text and नेपाली"),
            ParaFormat::default(),
        );
        fragment.top.push(id);
        fragment.blocks.push((id, Block::Paragraph(p)));
    }
    ids.extend(&fragment.top);
    apply(
        &mut doc,
        vec![DocOp::InsertBlocks {
            parent: Container::Body,
            after: Some(ids[0]),
            blocks: fragment,
        }],
    );
    for (k, i) in (1..10_000).step_by(20).enumerate() {
        let ops = doc
            .tracked_replace(
                Pos::new(ids[i], 0),
                Pos::new(ids[i], 9),
                plain("अनुच्छेद"),
                &by("Ram"),
            )
            .unwrap();
        apply(&mut doc, ops);
        if k % 5 == 0 {
            let (_, ops) = doc
                .add_comment(
                    Pos::new(ids[i + 1], 0),
                    Pos::new(ids[i + 1], 9),
                    info("Sita"),
                    "टिप्पणी",
                )
                .unwrap();
            apply(&mut doc, ops);
            let (_, ops) = doc
                .add_note(NoteKind::Footnote, Pos::new(ids[i + 2], 9), "note")
                .unwrap();
            apply(&mut doc, ops);
        }
    }
    let time = std::time::Instant::now;
    let start = time();
    let bytes = save_new(&doc).unwrap();
    let new = start.elapsed();
    let start = time();
    let (mut read, file) = open(&bytes).unwrap();
    let opened = start.elapsed();
    let start = time();
    let list = read.changes();
    let listed = start.elapsed();
    assert_eq!(list.len(), 1000);
    assert_eq!(read.comments().count(), 100);
    let id = read.body()[5_000];
    apply(
        &mut read,
        vec![DocOp::insert_text(
            Pos::new(id, 0),
            "x",
            CharFormat::default(),
        )],
    );
    let start = time();
    let saved = file.save(&read).unwrap();
    let edited = start.elapsed();
    assert_eq!(changed_parts(&bytes, &saved), ["/word/document.xml"]);
    let start = time();
    let ops = read.settle_all_changes(true);
    apply(&mut read, ops);
    let accepted = start.elapsed();
    let start = time();
    file.save(&read).unwrap();
    println!(
        "10,000 paragraphs, 1,000 changes, 100 comments, 100 notes: save new {new:?}, open {opened:?}, \
list changes {listed:?}, save one edit {edited:?}, accept all {accepted:?}, save that {:?}",
        start.elapsed()
    );
}

// ---------------------------------------------------------------------------
// Random edits and broken files

const PARTS: &[&str] = &[
    "document",
    "comments",
    "commentsExtended",
    "footnotes",
    "endnotes",
    "settings",
];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(150))]

    #[test]
    fn corrupted_review_parts_never_panic(
        which in 0..PARTS.len(),
        offset in any::<usize>(),
        junk in proptest::collection::vec(any::<u8>(), 1..12),
    ) {
        let name = format!("/word/{}.xml", PARTS[which]);
        let mut p = Package::open(&sample()).unwrap();
        let mut data = p.part(&name).unwrap().to_vec();
        let start = offset % data.len();
        for (i, b) in junk.iter().enumerate() {
            if let Some(d) = data.get_mut(start + i) {
                *d = *b;
            }
        }
        let ct = p.content_type(&name).unwrap().to_string();
        if p.set_part(&name, &ct, data).is_err() {
            return Ok(());
        }
        if let Ok((mut doc, file)) = p.save().map_err(crate::Error::from).and_then(|b| open(&b)) {
            let _ = file.save(&doc);
            for id in doc.comments().collect::<Vec<_>>() {
                if let Ok((_, ops)) = doc.reply_to_comment(id, info("A"), "x") {
                    apply(&mut doc, ops);
                }
                let ops = doc.resolve_comment(id, true).unwrap();
                apply(&mut doc, ops);
            }
            let _ = file.save(&doc);
            let ops = doc.settle_all_changes(offset % 2 == 0);
            apply(&mut doc, ops);
            let _ = file.save(&doc);
        }
    }

    /// Random edits of every kind read back as the edited model.
    #[test]
    fn edited_reviews_read_back(
        edits in proptest::collection::vec((0..11u8, (0..64usize, 0..64usize), (0..64usize, 0..64usize), any::<bool>()), 1..14),
    ) {
        let bytes = sample();
        let (mut doc, file) = open(&bytes).unwrap();
        for (what, a, b, flag) in edits {
            let ids = paragraphs(&doc);
            let pos = |(p, o): (usize, usize)| {
                let id = ids[p % ids.len()];
                let t = &doc.paragraph(id).unwrap().text.text;
                let stops: Vec<usize> = t.char_indices().map(|(i, _)| i).chain([t.len()]).collect();
                Pos::new(id, stops[o % stops.len()])
            };
            let (a, b) = (pos(a), pos(b));
            let by = by(if flag { "Ram" } else { "Hari" });
            let text = plain(if flag { "नयाँ" } else { " new " });
            let comments: Vec<CommentId> = doc.comments().collect();
            let comment = comments.get(a.offset % comments.len().max(1)).copied();
            let ops = match what {
                0 => doc.tracked_replace(a, b, text, &by).unwrap(),
                1 => doc.tracked_delete(a, b, &by).unwrap(),
                2 => { let id = doc.new_block_id(); doc.tracked_split(a, id, None, &by).unwrap() }
                3 => doc.tracked_format(a, b, &[CharProp::Bold(Some(flag))], &by).unwrap(),
                4 => doc.tracked_format_paragraphs(a, b, &[ParaProp::Align(Some(Align::Justify))], &by).unwrap(),
                5 => doc.settle_changes(a, b, flag).unwrap(),
                6 => doc.add_comment(a, b, info("Hari"), "नयाँ\ntwo").unwrap().1,
                7 => doc.add_note(if flag { NoteKind::Footnote } else { NoteKind::Endnote }, a, "क").unwrap().1,
                8 => comment.and_then(|c| doc.reply_to_comment(c, info("Ram"), "r").ok()).map(|r| r.1).unwrap_or_default(),
                9 => comment.map(|c| doc.resolve_comment(c, flag).unwrap()).unwrap_or_default(),
                _ => comment.filter(|_| flag).map(|c| doc.delete_comment(c).unwrap()).unwrap_or_default(),
            };
            apply(&mut doc, ops);
        }
        let (_, again, file) = reopen(&file, &doc);
        prop_assert_eq!(difference(&again, &doc), None);
        // And once more, from the file that was written.
        let (_, twice, _) = reopen(&file, &again);
        prop_assert_eq!(difference(&twice, &doc), None);
    }
}

#[test]
fn notes_are_numbered_as_word_says() {
    // Made and saved by Word.
    let bytes = data_file("note-numbers.docx");
    let (doc, file) = open(&bytes).unwrap();
    let expected = NoteSetup {
        footnotes: NoteNumbers {
            format: NumFormat::UpperRoman,
            start: 1,
            restart: NoteRestart::Section,
        },
        endnotes: NoteNumbers {
            format: NumFormat::Decimal,
            start: 3,
            restart: NoteRestart::Never,
        },
    };
    assert_eq!(doc.note_numbers, expected);
    assert_eq!(doc.note_refs(NoteKind::Footnote)[0].label, "I");
    assert_eq!(doc.note_refs(NoteKind::Endnote)[0].label, "3");
    assert!(changed_parts(&bytes, &file.save(&doc).unwrap()).is_empty());

    let mut d = doc.clone();
    let mut new = expected;
    new.footnotes.format = NumFormat::Devanagari;
    new.footnotes.restart = NoteRestart::Never;
    new.endnotes.start = 1;
    let op = DocOp::SetNoteNumbers(Box::new(new.clone()));
    apply(&mut d, vec![op]);
    let saved = file.save(&d).unwrap();
    let numbers = r#"<w:numFmt w:val="hindiNumbers"/><w:numRestart w:val="continuous"/>"#;
    let end = r#"<w:endnotePr><w:numFmt w:val="decimal"/><w:numStart w:val="1"/>"#;
    let main = part_text(&saved, "/word/document.xml");
    let section = format!("<w:footnotePr>{numbers}</w:footnotePr>{end}</w:endnotePr><w:pgSz");
    // In both sections.
    assert_eq!(main.matches(&section).count(), 2, "{main}");
    let settings = part_text(&saved, "/word/settings.xml");
    let all = format!(r#"<w:footnotePr>{numbers}<w:footnote w:id="-1"/>"#);
    assert!(
        settings.contains(&all) && settings.contains(end),
        "{settings}"
    );
    assert_eq!(open(&saved).unwrap().0.note_numbers, new);
}

#[test]
fn a_new_document_says_how_notes_are_numbered() {
    let mut doc = made();
    doc.note_numbers.endnotes.format = NumFormat::UpperLetter;
    let bytes = saves_and_reads_back(&DocxFile::new().unwrap(), &doc);
    let settings = part_text(&bytes, "/word/settings.xml");
    let end = r#"<w:endnotePr><w:numFmt w:val="upperLetter"/><w:endnote w:id="-1"/>"#;
    assert!(settings.contains(end), "{settings}");
    let again = open(&bytes).unwrap().0;
    assert_eq!(again.note_numbers, doc.note_numbers);
    assert_eq!(again.note_refs(NoteKind::Endnote)[0].label, "A");
}
