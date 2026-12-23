//! Mail merge in files.

use std::sync::Arc;

use ed_model::doc::{
    MailMerge, MergeKind, MergeRule, MergeSource, MergeTest, Recipients, RuleKind,
};

use super::*;

fn settings(bytes: &[u8]) -> String {
    part_text(bytes, "/word/settings.xml")
}

/// All but the markup it was read from.
fn plain(m: &Option<Arc<MailMerge>>) -> Option<MailMerge> {
    m.as_deref().map(|m| MailMerge {
        origin: None,
        ..m.clone()
    })
}

fn merge(path: &str, table: &str) -> MailMerge {
    let mut m = MailMerge {
        kind: MergeKind::Labels,
        source: Some(MergeSource {
            path: path.into(),
            table: table.into(),
        }),
        at: 4,
        preview: true,
        sort: vec![("थर".into(), true)],
        ..MailMerge::default()
    };
    m.read_query("SELECT * FROM `a` WHERE `City` = 'O''Hara' AND `Age` > 5 ORDER BY `थर` DESC");
    m.left_out.extend([7, u64::MAX]);
    m.parts.insert(2, "पहिलो नाम".into());
    m
}

#[test]
fn a_merge_comes_back_from_its_file() {
    for m in [
        merge("C:\\my lists\\मानिस.xlsx", "People & others"),
        merge("C:\\my lists\\50% #1.csv", ""),
    ] {
        let mut doc = blank();
        doc.mail_merge = Some(Arc::new(m.clone()));
        let bytes = save_new(&doc).unwrap();
        let (back, file) = open(&bytes).unwrap();
        assert_eq!(plain(&back.mail_merge), Some(m.clone()));
        // Without a change nothing is written anew.
        assert!(changed_parts(&bytes, &file.save(&back).unwrap()).is_empty());

        // The next person, and another filter; the links stay.
        let mut next = back.clone();
        let mut now = m.clone();
        (now.at, now.filters) = (0, Vec::new());
        now.origin = back.mail_merge.as_ref().unwrap().origin.clone();
        next.mail_merge = Some(Arc::new(now.clone()));
        let saved = file.save(&next).unwrap();
        assert_eq!(changed_parts(&bytes, &saved), ["/word/settings.xml"]);
        now.origin = None;
        assert_eq!(plain(&open(&saved).unwrap().0.mail_merge), Some(now));

        // Another list; and at last none, with nothing left behind.
        let mut other = back.clone();
        let mut now = m.clone();
        now.left_out.clear();
        now.source = Some(MergeSource {
            path: "D:\\b.xlsx".into(),
            table: "One".into(),
        });
        other.mail_merge = Some(Arc::new(now.clone()));
        let saved = file.save(&other).unwrap();
        assert_eq!(plain(&open(&saved).unwrap().0.mail_merge), Some(now));
        let mut none = back.clone();
        none.mail_merge = None;
        let saved = file.save(&none).unwrap();
        assert!(!settings(&saved).contains("mailMerge"));
        let package = Package::open(&saved).unwrap();
        assert!(package.part("/word/recipientData.xml").is_none());
        let rels = package.relationships(Some("/word/settings.xml")).unwrap();
        assert!(rels.is_empty());
    }
}

#[test]
fn the_columns_of_an_address_are_written_as_word_does() {
    let mut m = merge("C:\\list.csv", "");
    m.columns = ["Title", "First Name", "Last Name", "City"]
        .map(String::from)
        .into();
    m.parts = [(0, "Title".to_string())].into();
    let mut doc = blank();
    doc.mail_merge = Some(Arc::new(m));
    let text = settings(&save_new(&doc).unwrap());
    assert_eq!(text.matches("<w:fieldMapData>").count(), 30);
    // Taken from a file that Word 16 saved with such a list.
    let first = "<w:fieldMapData><w:type w:val=\"dbColumn\"/><w:name w:val=\"First Name\"/>\
                 <w:mappedName w:val=\"First Name\"/><w:column w:val=\"1\"/>\
                 <w:lid w:val=\"en-US\"/></w:fieldMapData>";
    assert!(text.contains(first), "{text}");
    let unused = "<w:fieldMapData><w:lid w:val=\"en-US\"/></w:fieldMapData>";
    assert!(text.contains(unused), "{text}");
}

#[test]
fn a_rule_of_word_has_a_simple_field_in_its_code() {
    let run = |inner: &str| format!("<w:r>{inner}</w:r>");
    let mark = |kind: &str| run(&format!("<w:fldChar w:fldCharType=\"{kind}\"/>"));
    let code = |text: &str| {
        run(&format!(
            "<w:instrText xml:space=\"preserve\">{text}</w:instrText>"
        ))
    };
    let rule = [
        mark("begin"),
        code(" IF "),
        "<w:fldSimple w:instr=\" MERGEFIELD City \"><w:r><w:instrText>Pokhara</w:instrText>\
         </w:r></w:fldSimple>"
            .to_string(),
        code(" = \"Pokhara\" \"near the lake\" \"far\" "),
        mark("separate"),
        run("<w:t>near the lake</w:t>"),
        mark("end"),
    ];
    let bytes = save_new(&blank()).unwrap();
    let mut package = Package::open(&bytes).unwrap();
    let ct = "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";
    let old = part_text(&bytes, "/word/document.xml");
    let at = old.find("<w:sectPr").unwrap();
    let new = format!("{}<w:p>{}</w:p>{}", &old[..at], rule.concat(), &old[at..]);
    package.set_part("/word/document.xml", ct, new).unwrap();
    let bytes = package.save().unwrap();
    let (back, file) = open(&bytes).unwrap();
    let fields = back.merge_fields();
    assert_eq!(fields.len(), 1);
    let rule = MergeRule::read(&fields[0].code).unwrap();
    assert_eq!(
        (rule.column.as_str(), rule.value.as_str()),
        ("City", "Pokhara")
    );
    assert_eq!(
        (rule.yes.as_str(), rule.no.as_str()),
        ("near the lake", "far")
    );
    let data = Recipients::new(vec!["City".into()], vec![vec!["Palpa".into()]]);
    let out = back.merged(&MailMerge::default(), &data, &[(0, 1)]).doc;
    let last = out.paragraph(*out.body().last().unwrap()).unwrap();
    assert_eq!(last.text.text, "far");
    assert!(changed_parts(&bytes, &file.save(&back).unwrap()).is_empty());
}

#[test]
fn a_rule_has_its_field_inside_it() {
    let rule = MergeRule {
        kind: RuleKind::If,
        column: "City".into(),
        test: MergeTest::Is,
        value: "काठमाडौँ".into(),
        yes: "a < b & \"c\"".into(),
        no: "no".into(),
    };
    let mut doc = blank();
    let at = ed_model::doc::Pos::new(doc.body()[0], 0);
    for op in doc.insert_field(at, &rule.code(), "no").unwrap() {
        doc.apply(&op).unwrap();
    }
    let bytes = save_new(&doc).unwrap();
    let text = part_text(&bytes, "/word/document.xml");
    let marks = |kind: &str| text.matches(&format!("fldCharType=\"{kind}\"")).count();
    assert_eq!((marks("begin"), marks("separate"), marks("end")), (2, 1, 2));
    let (back, file) = open(&bytes).unwrap();
    let fields = back.merge_fields();
    assert_eq!(fields.len(), 1);
    assert_eq!(MergeRule::read(&fields[0].code), Some(rule));
    assert!(changed_parts(&bytes, &file.save(&back).unwrap()).is_empty());
}

#[test]
fn a_damaged_merge_is_no_merge() {
    let mut doc = blank();
    doc.mail_merge = Some(Arc::new(merge("C:\\a.xlsx", "S")));
    let bytes = save_new(&doc).unwrap();
    let mut package = Package::open(&bytes).unwrap();
    let ct = "application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml";
    let good = settings(&bytes);
    for (from, to) in [
        ("w:val=\"5\"", "w:val=\"99999999999999\""),
        ("r:id=", "r:no="),
        ("<w:odso>", "<w:odso><w:fieldMapData/><w:recipientData/>"),
        ("SELECT", "SELEC"),
    ] {
        assert!(good.contains(from), "{from}: {good}");
        package
            .set_part("/word/settings.xml", ct, good.replace(from, to))
            .unwrap();
        let (back, file) = open(&package.save().unwrap()).unwrap();
        assert!(back.mail_merge.is_some());
        file.save(&back).unwrap();
    }
}
