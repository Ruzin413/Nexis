//! Content controls and watermarks.

use super::*;
use crate::xml::Tree;
use crate::{control, watermark};

impl Writer<'_> {
    pub(super) fn control(&mut self, c: &Control, f: &CharFormat) -> Result<String, Error> {
        let part = "content control";
        let w = self.w.clone();
        let same_kind =
            |a: &Control| std::mem::discriminant(&a.kind) == std::mem::discriminant(&c.kind);
        if let Some(origin) = &c.origin {
            let raw = self.kept(origin)?;
            if let Ok(tree) = Tree::parse(&raw, 0..raw.len(), part)
                && let Some(top) = tree.top.first()
                && let Some((was, runs)) = control::read(&raw, &tree, *top, &w, part)?
                && same_kind(&was)
            {
                let was = Control {
                    origin: c.origin.clone(),
                    ..was
                };
                let looks = self.looks_as(&raw, &tree, runs.first().copied(), f)?;
                if was == *c && looks {
                    return Ok(self.deleted_names(raw, struck(f)));
                }
                let mut edits = Vec::new();
                let old = tree.child(*top, w.p(), "sdtPr");
                let base = old.map(|p| (tree.nodes[p].text(&raw), &was));
                let new = control::properties(base, c, &w)?;
                match old {
                    Some(p) => edits.push((tree.nodes[p].range(), new)),
                    None => {
                        let at = tree.nodes[*top].tag_end;
                        edits.push((at..at, new));
                    }
                }
                let kept = was.text == c.text && looks;
                if let Some(content) = tree.child(*top, w.p(), "sdtContent").filter(|_| !kept) {
                    let name = w.q("sdtContent");
                    let runs = self.control_runs(c, f)?;
                    let range = tree.nodes[content].range();
                    edits.push((range, format!("<{name}>{runs}</{name}>")));
                }
                let new = xml::splice(&raw, edits);
                return Ok(self.deleted_names(new, struck(f)));
            }
        }
        let (sdt, content) = (w.q("sdt"), w.q("sdtContent"));
        Ok(format!(
            "<{sdt}>{}<{content}>{}</{content}></{sdt}>",
            control::properties(None, c, &w)?,
            self.control_runs(c, f)?,
        ))
    }

    fn control_runs(&mut self, c: &Control, f: &CharFormat) -> Result<String, Error> {
        let text = clean_text(&c.text);
        let mut out = String::new();
        if !text.is_empty() {
            self.text_run(&text, f, &mut out)?;
        }
        Ok(out)
    }

    /// Whether a run kept from the file has this format.
    fn looks_as(
        &self,
        raw: &str,
        tree: &Tree,
        run: Option<usize>,
        f: &CharFormat,
    ) -> Result<bool, Error> {
        let rpr = run.and_then(|r| tree.child(r, self.w.p(), "rPr"));
        let was = match rpr {
            Some(r) => props::read_rpr(tree.nodes[r].text(raw), &self.w, "run")?,
            None => CharFormat::default(),
        };
        let now = CharFormat {
            link: None,
            origin: None,
            ..f.untracked()
        };
        Ok(run.is_none() || was == now && raw.contains("rPrChange") == f.change.is_some())
    }

    pub(super) fn watermark(&mut self, m: &Watermark, f: &CharFormat) -> Result<String, Error> {
        if let Some(origin) = &m.origin {
            let raw = self.kept(origin)?;
            if let Ok(tree) = Tree::parse(&raw, 0..raw.len(), "watermark")
                && let Some(was) = tree
                    .top
                    .first()
                    .and_then(|t| watermark::read(&raw, &tree, *t))
                && *m
                    == (Watermark {
                        origin: m.origin.clone(),
                        ..was
                    })
            {
                return Ok(raw);
            }
        }
        let page = match self.story {
            Container::Header(place) => self.doc.section_page(place.section),
            _ => None,
        };
        let page = page.unwrap_or(&self.doc.page);
        let n = self.next_drawing;
        self.next_drawing += 1;
        self.run_around(&watermark::new(m, page, n, &self.w), f)
    }
}
