//! The code of a field, with the fields that are in it.

use ed_model::doc::{FIELD_IN, FIELD_OUT, FIELD_SHOWS};

use crate::write::Writer;
use crate::xml;

impl Writer<'_> {
    /// What goes into runs, one each, for a field made here: from its
    /// beginning to its result.
    pub(crate) fn field_code(&self, code: &str) -> Vec<String> {
        let i = self.w.q("instrText");
        let text = |t: &str| {
            let t = xml::escape_text(t);
            format!("<{i} xml:space=\"preserve\">{t}</{i}>")
        };
        let mut out = vec![self.field_mark("begin")];
        let mut open = 0;
        let whole = format!(" {} ", code.trim());
        let mut rest = whole.as_str();
        while let Some(at) = rest.find([FIELD_IN, FIELD_SHOWS, FIELD_OUT]) {
            if at > 0 {
                out.push(text(&rest[..at]));
            }
            // Marks that belong to nothing are left out.
            match rest[at..].chars().next() {
                Some(FIELD_IN) => {
                    open += 1;
                    out.push(self.field_mark("begin"));
                }
                Some(FIELD_OUT) if open > 0 => {
                    open -= 1;
                    out.push(self.field_mark("end"));
                }
                Some(FIELD_SHOWS) if open > 0 => out.push(self.field_mark("separate")),
                _ => {}
            }
            rest = &rest[at + FIELD_IN.len_utf8()..];
        }
        if !rest.is_empty() {
            out.push(text(rest));
        }
        out.extend((0..open).map(|_| self.field_mark("end")));
        out.push(self.field_mark("separate"));
        out
    }
}
