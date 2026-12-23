//! Equations: their markup stays as it is, but their size and colour are in
//! the format of the text, where the font buttons change them.

use ed_model::doc::{CharFormat, OBJECT, stands_alone};

use crate::Error;
use crate::props::{self, W};
use crate::write::Writer;
use crate::xml;

const MATH: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";
const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

/// What of the format of a run counts for an equation.
pub(crate) fn carry(from: &CharFormat, to: &mut CharFormat) {
    to.size = from.size;
    to.size_cs = from.size_cs;
    to.color = from.color.clone();
    to.highlight = from.highlight;
}

/// The look of the first letters of an equation.
pub(crate) fn own_format(raw: &str, w: &W) -> CharFormat {
    let Ok(tree) = xml::Tree::parse(raw, 0..raw.len(), "equation") else {
        return CharFormat::default();
    };
    let runs = (0..tree.nodes.len()).filter(|i| tree.nodes[*i].local == "r");
    let first = runs.filter_map(|i| tree.child(i, w.p(), "rPr")).next();
    first
        .and_then(|i| props::read_rpr(tree.nodes[i].text(raw), w, "equation").ok())
        .unwrap_or_default()
}

impl Writer<'_> {
    /// The markup of an equation in the format `f`; `alone` if it has its
    /// line for itself.
    pub(crate) fn equation(&self, raw: &str, f: &CharFormat, alone: bool) -> Result<String, Error> {
        let Ok(tree) = xml::Tree::parse(raw, 0..raw.len(), "equation") else {
            return Ok(raw.to_string());
        };
        let root = xml::root(raw, "equation")?;
        // Word has only equations in the line beside other text.
        let inside = xml::children(raw, &root, "equation")?;
        let inside = inside.iter().filter(|n| n.local == "oMath");
        let parts: Vec<&str> = inside.map(|n| n.text(raw)).collect();
        if !alone && root.local == "oMathPara" && !parts.is_empty() {
            let parts = parts.into_iter().map(|p| self.equation(p, f, true));
            return parts.collect();
        }
        let (was, mut now) = (own_format(raw, &self.w), CharFormat::default());
        carry(f, &mut now);
        let mut before = CharFormat::default();
        carry(&was, &mut before);
        if now == before {
            return Ok(self.declared(raw));
        }
        let mut edits = Vec::new();
        for (i, n) in tree.nodes.iter().enumerate() {
            let is_control = n.local == "ctrlPr";
            if n.prefix == self.w.p() || !(is_control || n.local == "r") {
                continue;
            }
            let old = tree.child(i, self.w.p(), "rPr").map(|r| &tree.nodes[r]);
            let mut format = match old {
                Some(old) => props::read_rpr(old.text(raw), &self.w, "equation")?,
                None => CharFormat::default(),
            };
            // Letters that were coloured by themselves stay so.
            let own = (format.color != was.color).then(|| format.color.clone());
            carry(&now, &mut format);
            if let Some(own) = own {
                format.color = own;
            }
            format.origin = old.map(|o| o.text(raw).into());
            let new = props::write_rpr(&format, &self.w, self.doc)?;
            let edit = match old {
                Some(old) => (old.range(), new),
                None if is_control => {
                    let tag = xml::open_tag(n.tag(raw));
                    let name = xml::tag_name(&tag).to_string();
                    (n.range(), format!("{tag}{new}</{name}>"))
                }
                None => {
                    // The look as mathematics comes first.
                    let math = tree.child(i, &n.prefix, "rPr");
                    let at = math.map_or(n.tag_end, |m| tree.nodes[m].end);
                    (at..at, new)
                }
            };
            edits.push(edit);
        }
        Ok(self.declared(&xml::splice(raw, edits)))
    }

    /// `raw` with the namespaces named that the part does not know.
    fn declared(&self, raw: &str) -> String {
        let end = raw.find(|c: char| c == '>' || c.is_whitespace() || c == '/');
        let end = end.unwrap_or(raw.len());
        let math = raw[1..end].split_once(':').map_or("", |(p, _)| p);
        let first = &raw[..raw.find('>').unwrap_or(raw.len())];
        let mut add = String::new();
        for (prefix, uri) in [(math, MATH), ("w", WORD)] {
            let known = xml::prefix_for(self.source.root_tag(), uri);
            let used = raw.contains(&format!("<{prefix}:"));
            let named = first.contains(&format!("xmlns:{prefix}="));
            if used && !named && known.as_deref() != Some(prefix) {
                add.push_str(&format!(r#" xmlns:{prefix}="{uri}""#));
            }
        }
        match add.is_empty() {
            true => raw.to_string(),
            false => format!("{}{add}{}", &raw[..end], &raw[end..]),
        }
    }
}

/// Whether the object with this number has its line for itself.
pub(crate) fn is_alone(text: &str, object: usize) -> bool {
    let mut at = text.match_indices(OBJECT).map(|m| m.0);
    at.nth(object).is_some_and(|at| stands_alone(text, at))
}
