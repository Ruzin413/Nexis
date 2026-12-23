//! Fields that show the title, the author and so on of the document.

use super::*;

/// What such fields can show: the name people know, and the code. Not the
/// status: Word shows an error in place of a field with it.
pub const PROPERTY_FIELDS: [(&str, &str); 8] = [
    ("Title", "TITLE"),
    ("Subject", "SUBJECT"),
    ("Author", "AUTHOR"),
    ("Company", "DOCPROPERTY Company"),
    ("Manager", "DOCPROPERTY Manager"),
    ("Keywords", "KEYWORDS"),
    ("Category", "DOCPROPERTY Category"),
    ("Comments", "COMMENTS"),
];

/// The property that a field code shows.
fn property<'a>(p: &'a mut Properties, args: &FieldArgs) -> Option<&'a mut String> {
    // Such as `\* Upper`: only Word knows what it does to the text.
    let plain = |s: &(char, String)| s.0 == '*' && s.1.eq_ignore_ascii_case("MERGEFORMAT");
    if !args.switches.iter().all(plain) {
        return None;
    }
    let named = args.words.first().map(|w| w.to_lowercase());
    let name = match args.name.as_str() {
        "DOCPROPERTY" => named?,
        // With a word after it such a field sets the property.
        _ if named.is_some() => return None,
        name => name.to_lowercase(),
    };
    Some(match name.as_str() {
        "title" => &mut p.title,
        "subject" => &mut p.subject,
        "author" => &mut p.author,
        "company" => &mut p.company,
        "manager" => &mut p.manager,
        "keywords" => &mut p.keywords,
        "category" => &mut p.category,
        "content status" => &mut p.status,
        "comments" => &mut p.comments,
        _ => return None,
    })
}

impl Doc {
    /// What the field with this code shows; empty when nobody wrote it yet.
    pub fn property_text(&self, code: &str) -> Option<String> {
        let mut p = self.properties.clone();
        property(&mut p, &FieldArgs::parse(code)).map(|p| p.clone())
    }

    /// Writes what the field with this code shows into the properties.
    pub fn set_property(&self, code: &str, text: &str) -> Option<DocOp> {
        let mut p = self.properties.clone();
        *property(&mut p, &FieldArgs::parse(code))? = text.to_string();
        Some(DocOp::SetProperties(Box::new(p)))
    }

    /// Lets the fields show the properties as they are now. One that has
    /// nothing to show stays.
    pub fn update_properties(&self) -> Vec<DocOp> {
        let mut p = self.properties.clone();
        let mut out = Vec::new();
        // From the last one on, so that places stay right.
        for f in self.fields().iter().rev() {
            if let Some(text) = property(&mut p, &f.args()).filter(|t| !t.is_empty()) {
                out.extend(self.set_result(f, text));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Document;

    #[test]
    fn fields_follow_the_properties() {
        let mut doc = Doc::default();
        let p = Paragraph::new("On ", ParaFormat::default());
        let id = doc.append(Container::Body, Block::Paragraph(p)).unwrap();
        doc.properties.title = "नदी".into();
        let ops = doc.insert_field(Pos::new(id, 3), "TITLE", "?").unwrap();
        for op in &ops {
            doc.apply(op).unwrap();
        }
        let shown = |d: &Doc| {
            let t = &d.paragraph(id).unwrap().text;
            t.shown(0..t.len())
        };
        assert_eq!(shown(&doc), "On ?");
        for op in doc.update_properties() {
            doc.apply(&op).unwrap();
        }
        assert_eq!(shown(&doc), "On नदी");
        assert!(doc.update_properties().is_empty());
        let op = doc.set_property("DOCPROPERTY \"Content status\" \\* MERGEFORMAT", "Draft");
        doc.apply(&op.unwrap()).unwrap();
        assert_eq!(doc.properties.status, "Draft");
        for (_, code) in PROPERTY_FIELDS {
            assert!(doc.property_text(code).is_some(), "{code}");
        }
        for bad in [
            "TITLE \"New\"",
            "TITLE \\* Upper",
            "DOCPROPERTY Other",
            "",
            "PAGE",
        ] {
            assert_eq!(doc.property_text(bad), None, "{bad}");
        }
    }
}
