//! Layouts and masters after the slides got another size. The slides
//! themselves are written shape by shape like any other change.

use ed_model::doc::Emu;
use ed_model::slide_ops::Rescale;
use ed_model::slides::SlideSize;

use crate::Error;
use crate::xml::{self, Tree};

/// The `p:sldSz` tag of `size`.
pub(crate) fn size_tag(size: SlideSize) -> String {
    // The other names stand for sizes that the numbers do not match.
    let name = if size == SlideSize::STANDARD {
        r#" type="screen4x3""#
    } else {
        ""
    };
    format!(
        r#"<p:sldSz cx="{}" cy="{}"{name}/>"#,
        size.width, size.height
    )
}

/// A layout's or master's part after these changes of the size.
pub(crate) fn follow(text: &str, all: &[Rescale], part: &str) -> Result<String, Error> {
    let mut text = text.to_string();
    for r in all {
        text = follow_one(&text, r, part)?;
    }
    Ok(text)
}

struct Patch<'a> {
    text: &'a str,
    tree: Tree,
    by: &'a Rescale,
    part: &'a str,
    edits: Vec<(std::ops::Range<usize>, String)>,
}

fn follow_one(text: &str, by: &Rescale, part: &str) -> Result<String, Error> {
    let tree = Tree::parse(text, 0..text.len(), part)?;
    let find = |name: &str| tree.nodes.iter().position(|n| n.local == name);
    let shapes = find("spTree");
    let parts = [shapes, find("titleStyle"), find("bodyStyle")];
    let ranges: Vec<_> = parts
        .iter()
        .flatten()
        .map(|i| tree.nodes[*i].range())
        .collect();
    let mut p = Patch {
        text,
        tree,
        by,
        part,
        edits: Vec::new(),
    };
    for i in 0..p.tree.nodes.len() {
        let start = p.tree.nodes[i].start;
        if ranges.iter().any(|r| r.contains(&start)) {
            p.letters(i)?;
        }
    }
    if let Some(i) = shapes {
        p.boxes(i)?;
    }
    // Boxes and letters never change the same tag.
    Ok(xml::splice(text, p.edits))
}

impl Patch<'_> {
    fn local(&self, i: usize) -> &str {
        &self.tree.nodes[i].local
    }

    /// Changes number attributes of a tag.
    fn numbers(
        &mut self,
        i: usize,
        names: &[&str],
        new: impl Fn(&str, i64) -> i64,
    ) -> Result<(), Error> {
        let n = &self.tree.nodes[i];
        let tag = n.tag(self.text);
        let attrs = xml::tag_attrs(tag, self.part)?;
        let mut changes = Vec::new();
        for (name, value) in &attrs {
            if let (true, Ok(v)) = (names.contains(&name.as_str()), value.parse::<i64>()) {
                let to = new(name, v);
                if to != v {
                    changes.push((name.clone(), Some(to.to_string())));
                }
            }
        }
        if !changes.is_empty() {
            let new = xml::set_attrs(tag, &changes, self.part)?;
            self.edits.push((n.start..n.tag_end, new));
        }
        Ok(())
    }

    /// Letters, and the room around them.
    fn letters(&mut self, i: usize) -> Result<(), Error> {
        let by = self.by;
        let length = |_: &str, v: i64| by.length(v);
        let name = self.local(i).to_string();
        match name.as_str() {
            "rPr" | "defRPr" | "endParaRPr" => self.numbers(i, &["sz"], |_, v| {
                i64::from(by.letters(((v.clamp(0, 400_000) + 25) / 50) as u32)) * 50
            }),
            "spcPts" => self.numbers(i, &["val"], |_, v| (v as f64 * by.scale()).round() as i64),
            "bodyPr" => self.numbers(i, &["lIns", "tIns", "rIns", "bIns"], |name, v| {
                let usual = if matches!(name, "lIns" | "rIns") {
                    91_440
                } else {
                    45_720
                };
                by.inset(v, usual)
            }),
            "gridCol" => self.numbers(i, &["w"], length),
            "tr" => self.numbers(i, &["h"], length),
            n if n == "pPr" || n.starts_with("lvl") => self.numbers(i, &["marL", "indent"], length),
            _ => Ok(()),
        }
    }

    /// The boxes of the shapes in `i`; what is in a group moves with it.
    fn boxes(&mut self, i: usize) -> Result<(), Error> {
        for c in self.tree.nodes[i].children.clone() {
            match self.local(c) {
                "sp" | "pic" | "cxnSp" | "grpSp" | "graphicFrame" | "contentPart" => {
                    self.place(c)?
                }
                "AlternateContent" | "Choice" | "Fallback" => self.boxes(c)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn below(&self, i: usize, name: &str) -> Option<usize> {
        let kids = &self.tree.nodes[i].children;
        kids.iter().copied().find(|k| self.local(*k) == name)
    }

    fn place(&mut self, shape: usize) -> Result<(), Error> {
        let kids = self.tree.nodes[shape].children.clone();
        let placeholder = kids.iter().any(|k| {
            let own = self.below(*k, "nvPr");
            own.is_some_and(|n| self.below(n, "ph").is_some())
        });
        let within = |p: &Self, name: &str| p.below(shape, name).and_then(|x| p.below(x, "xfrm"));
        let Some(frame) = self
            .below(shape, "xfrm")
            .or_else(|| within(self, "spPr"))
            .or_else(|| within(self, "grpSpPr"))
        else {
            return Ok(());
        };
        let (Some(off), Some(ext)) = (self.below(frame, "off"), self.below(frame, "ext")) else {
            return Ok(());
        };
        let read = |i: usize, name: &str| -> Option<Emu> {
            xml::attr(self.text, &self.tree.nodes[i], name)?
                .parse()
                .ok()
        };
        let (Some(x), Some(y), Some(w), Some(h)) = (
            read(off, "x"),
            read(off, "y"),
            read(ext, "cx"),
            read(ext, "cy"),
        ) else {
            return Ok(());
        };
        let new = self.by.place([x, y, w, h], placeholder);
        self.numbers(
            off,
            &["x", "y"],
            |n, _| if n == "x" { new[0] } else { new[1] },
        )?;
        self.numbers(
            ext,
            &["cx", "cy"],
            |n, _| {
                if n == "cx" { new[2] } else { new[3] }
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE_TO_STANDARD: Rescale = Rescale {
        from: SlideSize::WIDESCREEN,
        to: SlideSize::STANDARD,
        fill: false,
    };

    /// The numbers are PowerPoint's for the same shapes.
    #[test]
    fn a_layout_follows_as_in_powerpoint() {
        let text = r#"<p:sldLayout xmlns:p="p" xmlns:a="a"><p:cSld><p:spTree><p:nvGrpSpPr/><p:grpSpPr/><p:sp><p:nvSpPr><p:nvPr><p:ph sz="half"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="685800" y="2130425"/><a:ext cx="7772400" cy="1470025"/></a:xfrm></p:spPr><p:txBody><a:bodyPr lIns="91440"/><a:lstStyle><a:lvl1pPr marL="342900"><a:defRPr sz="4400"/></a:lvl1pPr></a:lstStyle></p:txBody></p:sp><p:sp><p:nvSpPr><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="914400" y="2743200"/><a:ext cx="1828800" cy="1828800"/></a:xfrm></p:spPr></p:sp></p:spTree></p:cSld></p:sldLayout>"#;
        let new = follow(text, &[WIDE_TO_STANDARD], "").unwrap();
        for part in [
            r#"<a:off x="514350" y="2130425"/><a:ext cx="5829300" cy="1470025"/>"#,
            r#"<a:off x="685800" y="2914650"/><a:ext cx="1371600" cy="1371600"/>"#,
            r#"<p:ph sz="half"/>"#,
            r#"<a:bodyPr lIns="91440"/>"#,
            r#"<a:lvl1pPr marL="257175"><a:defRPr sz="3300"/>"#,
        ] {
            assert!(new.contains(part), "{part} in {new}");
        }
    }

    #[test]
    fn broken_markup_is_an_error_or_stays() {
        for text in ["", "<a", "<p:spTree><p:sp></p:spTree>", "<p:spTree/>"] {
            let _ = follow(text, &[WIDE_TO_STANDARD], "");
        }
    }

    #[test]
    fn a_resized_file_reads_back_as_it_was_shown() {
        use ed_model::history::Document;
        let plain = |s: &mut ed_model::slides::ListStyle| {
            let levels = s.levels.iter_mut().flatten();
            levels.for_each(|l| (l.para.origin, l.chars.origin) = (None, None));
        };
        let (mut pres, file) = crate::blank().unwrap();
        for (to, fill) in [
            (SlideSize::STANDARD, false),
            (
                SlideSize {
                    width: 7_560_000,
                    height: 10_692_000,
                },
                true,
            ),
        ] {
            let op = pres.resize_op(to, fill).unwrap();
            pres.apply(&op).unwrap();
            let (back, _) = crate::open(&file.save(&pres).unwrap()).unwrap();
            assert_eq!(back.size, to);
            let boxes = |p: &ed_model::slides::Presentation| {
                let shapes = p.layouts.values().flat_map(|l| &l.shapes);
                let masters = p.masters.values().flat_map(|m| &m.shapes);
                let of = |s: &ed_model::slides::Shape| {
                    let mut text = s.text().cloned();
                    // The markup it was read from: the old one or the new.
                    if let Some(t) = &mut text {
                        plain(&mut t.list_style);
                        t.paragraphs.iter_mut().for_each(|p| p.format.origin = None);
                    }
                    (s.transform, text)
                };
                shapes.chain(masters).map(of).collect::<Vec<_>>()
            };
            assert_eq!(boxes(&back), boxes(&pres));
            let styles = |p: &ed_model::slides::Presentation| {
                let m = p.masters.values().next().unwrap();
                let mut both = (m.title_style.clone(), m.body_style.clone());
                plain(&mut both.0);
                plain(&mut both.1);
                both
            };
            assert_eq!(styles(&back), styles(&pres));
        }
        // Undone, the file is as it was.
        let (first, file) = crate::blank().unwrap();
        let mut pres = first.clone();
        let op = pres.resize_op(SlideSize::STANDARD, false).unwrap();
        let back = pres.apply(&op).unwrap();
        pres.apply(&back).unwrap();
        assert_eq!(file.save(&pres).unwrap(), file.save(&first).unwrap());
    }
}
