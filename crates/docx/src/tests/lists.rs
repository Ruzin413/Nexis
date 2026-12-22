//! Lists in files.

use super::*;

fn run(doc: &mut Doc, ops: Vec<DocOp>) {
    for op in ops {
        doc.apply(&op).unwrap();
    }
}

fn item(doc: &mut Doc, num: u32, level: u8) -> BlockId {
    let format = ParaFormat {
        list: Some(num),
        list_level: Some(level),
        ..ParaFormat::default()
    };
    let p = Block::Paragraph(Paragraph::new("", format));
    doc.append(Container::Body, p).unwrap()
}

fn labels(doc: &Doc) -> Vec<String> {
    let all = doc.list_labels();
    let ids = doc.body().iter();
    ids.map(|b| all.get(b).cloned().unwrap_or_default())
        .collect()
}

/// Every kind of list, restarts and levels of its own. The text of each
/// paragraph is its label, which `word_check.ps1` compares with Word's.
pub(super) fn made_here() -> Doc {
    let mut doc = blank();
    use ListPreset::*;
    for preset in [
        Bullets,
        Numbers,
        Devanagari,
        Multilevel,
        DevanagariMultilevel,
        Outline,
    ] {
        let (num, ops) = doc.add_list(preset.levels());
        run(&mut doc, ops);
        for level in [0, 1, 1, 2, 0, 1, 3, 0] {
            item(&mut doc, num, level);
        }
    }
    // Two paragraphs before the end: start at 5, and at 3 on level two.
    let ids = doc.body().to_vec();
    let ops = doc.restart_list(ids[ids.len() - 2], 3).unwrap();
    run(&mut doc, ops);
    let ops = doc.restart_list(ids[ids.len() - 4], 5).unwrap();
    run(&mut doc, ops);
    for name in [
        "hindiVowels",
        "hindiConsonants",
        "hindiCounting",
        "ordinalText",
    ] {
        let level = Level {
            start: 17,
            end: LabelEnd::Space,
            align: Align::Right,
            ..Level::new(NumFormat::Other(name.into()), "(%1)")
        };
        let (num, ops) = doc.add_list(vec![level]);
        run(&mut doc, ops);
        item(&mut doc, num, 0);
        item(&mut doc, num, 0);
        // An instance with a level of its own.
        let own = Num {
            abstract_id: doc.numbering.nums[&num].abstract_id,
            levels: [(0, Level::new(NumFormat::DecimalZero, "%1!"))].into(),
            ..Num::default()
        };
        let id = num + 1;
        run(&mut doc, vec![DocOp::SetNum { id, def: Some(own) }]);
        item(&mut doc, id, 0);
    }
    let ops = doc.number_headings(Headings.levels());
    run(&mut doc, ops);
    for level in [1, 2, 2, 3, 1, 2] {
        let id = doc.style_named(&format!("heading {level}")).unwrap();
        let format = ParaFormat {
            style: Some(id.id.clone()),
            ..ParaFormat::default()
        };
        let p = Block::Paragraph(Paragraph::new("", format));
        doc.append(Container::Body, p).unwrap();
    }
    for (id, label) in doc.list_labels() {
        let at = Pos::new(id, 0);
        let text = RichText::plain(&label, CharFormat::default());
        doc.apply(&DocOp::InsertText { at, text }).unwrap();
    }
    doc
}

fn bare(l: &Level) -> Level {
    let mut l = l.clone();
    l.origin = None;
    l.para.origin = None;
    l.chars.origin = None;
    l
}

#[test]
fn new_lists_are_read_back() {
    let doc = made_here();
    let saved = save_new(&doc).unwrap();
    let (again, file) = open(&saved).unwrap();
    assert_eq!(labels(&again), labels(&doc));
    for (id, num) in &doc.numbering.nums {
        let read = &again.numbering.nums[id];
        assert_eq!(read.start_overrides, num.start_overrides);
        for level in 0..9 {
            let was = doc.list_level(*id, level).map(bare);
            assert_eq!(again.list_level(*id, level).map(bare), was);
        }
    }
    assert!(changed_parts(&saved, &file.save(&again).unwrap()).is_empty());
}

const LINKED: &str = r#"<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:abstractNum w:abstractNumId="3"><w:nsid w:val="00000003"/><w:multiLevelType w:val="multilevel"/><w:numStyleLink w:val="Heading1"/></w:abstractNum><w:abstractNum w:abstractNumId="4"><w:nsid w:val="00000004"/><w:multiLevelType w:val="multilevel"/><w:lvl w:ilvl="0" w:tplc="1"><w:start w:val="2"/><w:numFmt w:val="hindiNumbers"/><w:pStyle w:val="Heading1"/><w:suff w:val="space"/><w:lvlText w:val="भाग %1"/><w:lvlPicBulletId w:val="0"/><w:lvlJc w:val="right"/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="3"/></w:num><w:num w:numId="2" w16cid:durableId="5" xmlns:w16cid="http://schemas.microsoft.com/office/word/2016/wordml/cid"><w:abstractNumId w:val="4"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="6"/><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="hindiCounting"/><w:lvlText w:val="%1"/><w:lvlJc w:val="left"/></w:lvl></w:lvlOverride></w:num></w:numbering>"#;

#[test]
fn linked_and_overridden_levels_are_understood() {
    let mut p = Package::open(&fixture()).unwrap();
    let name = "/word/numbering.xml";
    let kind = p.content_type(name).unwrap().to_string();
    p.set_part(name, &kind, LINKED.as_bytes().to_vec()).unwrap();
    let bytes = p.save().unwrap();
    let (mut doc, file) = open(&bytes).unwrap();
    let level = doc.list_level(2, 0).unwrap();
    assert_eq!(level.format, NumFormat::Other("hindiCounting".into()));
    let level = &doc.numbering.abstracts[&4].levels[0];
    assert_eq!(level.format, NumFormat::Devanagari);
    assert_eq!((level.end, &level.align), (LabelEnd::Space, &Align::Right));
    assert_eq!(level.style.as_deref(), Some("Heading1"));
    let link = &doc.numbering.abstracts[&3];
    assert_eq!(link.style_link.as_deref(), Some("Heading1"));
    // The list style's list.
    let mut style = doc.styles["Heading1"].clone();
    style.para.list = Some(2);
    let id = style.id.clone();
    let style = Some(style);
    run(&mut doc, vec![DocOp::SetStyle { id, style }]);
    assert_eq!(doc.list_level(1, 0).unwrap().text, "भाग %1");

    // A change of one level leaves the rest of the markup.
    let new = Level {
        text: "Part %1".into(),
        end: LabelEnd::Tab,
        ..doc.numbering.abstracts[&4].levels[0].clone()
    };
    let ops = doc.set_list_level(1, 0, new).unwrap();
    run(&mut doc, ops);
    let saved = part_text(&file.save(&doc).unwrap(), name);
    assert_eq!(
        saved,
        LINKED
            .replace(r#"<w:suff w:val="space"/>"#, "")
            .replace("भाग %1", "Part %1")
    );
}
