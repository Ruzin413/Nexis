//! Quick parts: pieces of text with their looks, kept as documents of their
//! own and put into other documents.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ed_model::doc::{
    Block, CharFormat, Container, Doc, Inline, OBJECT, ParaFormat, Paragraph, RichText,
};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::DocEditor;
use super::edit::Plan;
use super::format::Clip;

/// Undo merge key: styles and pictures come in one step with the text.
const PARTS: u64 = 6;

/// Takes out what only its own document has: notes, comments and markup that
/// refers to other parts of the file.
fn on_its_own(text: &mut RichText) {
    let gone: Vec<usize> = text
        .objects_at()
        .filter(|(_, o)| match o {
            Inline::Image(_) => false,
            Inline::Opaque(o) => o.raw.contains(" r:") || o.raw.contains("w:id="),
            _ => true,
        })
        .map(|(at, _)| at)
        .collect();
    if !gone.is_empty() {
        let mut left = RichText::default();
        let mut from = 0;
        for at in gone {
            left.append(text.slice(from..at));
            from = at + OBJECT.len_utf8();
        }
        left.append(text.slice(from..text.len()));
        *text = left;
    }
    for o in &mut text.objects {
        if let Inline::Image(i) = o {
            i.origin = None;
        }
    }
    for s in &mut text.spans {
        s.format = CharFormat {
            origin: None,
            ..s.format.untracked()
        };
    }
    text.normalize();
}

/// The styles and lists that paragraphs use, with what these build on.
fn used(doc: &Doc, paras: &[Paragraph]) -> (BTreeSet<String>, BTreeSet<u32>) {
    let mut open: Vec<String> = Vec::new();
    let mut nums = BTreeSet::new();
    let list = |f: &ParaFormat| f.list.filter(|n| *n != 0);
    for p in paras {
        open.extend(p.format.style.clone());
        open.extend(p.text.spans.iter().filter_map(|s| s.format.style.clone()));
        nums.extend(list(&p.format));
    }
    let mut styles = BTreeSet::new();
    while let Some(id) = open.pop() {
        let Some(s) = doc.styles.get(&id).filter(|_| !styles.contains(&id)) else {
            continue;
        };
        styles.insert(id);
        open.extend(s.based_on.clone());
        open.extend(s.next.clone());
        nums.extend(list(&s.para));
    }
    (styles, nums)
}

impl<S: Shaper> DocEditor<S> {
    /// The selection as a document of its own, with the styles, lists and
    /// pictures it needs.
    pub fn copy_part(&self) -> Option<Doc> {
        let mut paras = self.copy()?.paragraphs;
        for p in &mut paras {
            on_its_own(&mut p.text);
        }
        let from = self.doc();
        let (styles, nums) = used(from, &paras);
        let mut out = Doc::default();
        out.defaults = from.defaults.clone();
        out.theme = from.theme.clone();
        out.page = from.page;
        for id in styles {
            let mut style = from.styles[&id].clone();
            style.origin = None;
            out.styles.insert(id, style);
        }
        for id in nums {
            let Some(num) = from.numbering.nums.get(&id) else {
                continue;
            };
            let mut num = num.clone();
            num.origin = None;
            if let Some(list) = from.numbering.abstracts.get(&num.abstract_id) {
                let mut list = list.clone();
                list.origin = None;
                out.numbering.abstracts.insert(num.abstract_id, list);
                out.numbering.nums.insert(id, num);
            }
        }
        for p in &mut paras {
            p.format.change = None;
            p.format.comment = None;
            p.format.mark = None;
            for o in &p.text.objects {
                if let Inline::Image(i) = o
                    && let Some(m) = from.media.get(&i.media)
                {
                    out.media.insert(i.media.clone(), m.clone());
                }
            }
            out.append(Container::Body, Block::Paragraph(p.clone()))
                .ok()?;
        }
        Some(out)
    }

    /// Puts a part, such as [`DocEditor::copy_part`] makes, in place of the
    /// selection. Its styles are used where this document has none of the
    /// same name; its lists and pictures come along.
    pub fn insert_part(&mut self, part: &Doc) -> bool {
        let body = part.body().iter();
        let mut paras: Vec<Paragraph> = body.filter_map(|b| part.paragraph(*b).cloned()).collect();
        if paras.is_empty() {
            return false;
        }
        let (styles, nums) = used(part, &paras);
        let doc = &self.core.doc;
        let mut ops = Vec::new();
        for id in styles.iter().filter(|s| !doc.styles.contains_key(*s)) {
            let mut style = part.styles[id].clone();
            style.origin = None;
            style.is_default = false;
            ops.push(DocOp::SetStyle {
                id: id.clone(),
                style: Some(style),
            });
        }
        // Lists count on their own, whatever numbers this document has.
        let mut new_nums = BTreeMap::new();
        let mut new_lists = BTreeMap::new();
        let mut next_num = doc.numbering.nums.keys().next_back().map_or(1, |n| n + 1);
        let last = doc.numbering.abstracts.keys().next_back();
        let mut next_list = last.map_or(0, |n| n + 1);
        for id in nums {
            let Some(num) = part.numbering.nums.get(&id) else {
                continue;
            };
            let Some(list) = part.numbering.abstracts.get(&num.abstract_id) else {
                continue;
            };
            let abstract_id = *new_lists.entry(num.abstract_id).or_insert_with(|| {
                let mut list = list.clone();
                list.origin = None;
                ops.push(DocOp::SetAbstractNum {
                    id: next_list,
                    def: Some(list),
                });
                next_list += 1;
                next_list - 1
            });
            let mut num = num.clone();
            num.origin = None;
            num.abstract_id = abstract_id;
            ops.push(DocOp::SetNum {
                id: next_num,
                def: Some(num),
            });
            new_nums.insert(id, next_num);
            next_num += 1;
        }
        for op in &mut ops {
            if let DocOp::SetStyle { style: Some(s), .. } = op
                && let Some(n) = s.para.list.filter(|n| *n != 0)
            {
                s.para.list = new_nums.get(&n).copied();
            }
        }
        // Lists before the styles that use them.
        ops.sort_by_key(|op| matches!(op, DocOp::SetStyle { .. }));

        let mut keys: BTreeMap<String, String> = BTreeMap::new();
        for p in &mut paras {
            on_its_own(&mut p.text);
            p.format.origin = None;
            if let Some(n) = p.format.list.filter(|n| *n != 0) {
                p.format.list = new_nums.get(&n).copied();
            }
            for o in &mut p.text.objects {
                let Inline::Image(i) = o else { continue };
                let Some(media) = part.media.get(&i.media) else {
                    continue;
                };
                let key = keys.entry(i.media.clone()).or_insert_with(|| {
                    let same = doc.media.iter().find(|(_, m)| *m == media);
                    if let Some((key, _)) = same {
                        return key.clone();
                    }
                    let taken = |k: &String| doc.media.contains_key(k);
                    let mut names = (2..).map(|n| format!("part{n}-{}", i.media));
                    let first = Some(i.media.clone()).filter(|k| !taken(k));
                    let key = first.or_else(|| names.find(|k| !taken(k)));
                    let key = key.unwrap_or_default();
                    ops.push(DocOp::SetMedia {
                        key: key.clone(),
                        media: Some(media.clone()),
                    });
                    key
                });
                i.media = key.clone();
            }
        }
        let clip = Clip {
            text: String::new(),
            paragraphs: paras,
            blocks: None,
            own_notes: false,
        };
        self.core.composition = None;
        self.history.end_merge();
        let sel = self.core.sel;
        let bring = Plan {
            then: ops,
            ..Plan::new(Vec::new(), sel)
        };
        let ready = bring.then.is_empty() || self.run("Quick part", Some(PARTS), bring).is_ok();
        let plan = self.core.plan_paste(&clip);
        let done = ready && self.run("Quick part", Some(PARTS), plan).is_ok();
        self.history.end_merge();
        done
    }

    /// Puts a field that shows the title or another property. With `text`
    /// this becomes the property first, in the same step.
    pub fn insert_property(&mut self, code: &str, text: Option<&str>) -> bool {
        let doc = &self.core.doc;
        let old = doc.property_text(code);
        let Some(shown) = text.map(str::to_string).or(old) else {
            return false;
        };
        let set = text.and_then(|t| doc.set_property(code, t));
        let (a, b) = self.core.ordered();
        let format = CharFormat {
            origin: None,
            link: None,
            ..self.core.typing_format(a)
        };
        let mut field = RichText::default();
        field.push_object(Inline::field_start(code), format.clone());
        field.push_str(&shown, format.clone());
        field.push_object(Inline::field_end(), format);
        let mut plan = self.core.plan_put(a, b, field);
        plan.ops.extend(set);
        self.put_step("Document property", plan)
    }

    /// What a part made of the selection could be called: its first words.
    pub fn part_name_here(&self) -> String {
        let text = self.copy().map(|c| c.text).unwrap_or_default();
        let mut name = String::new();
        for word in text.split_whitespace() {
            if name.chars().count() + word.chars().count() > 32 {
                break;
            }
            if !name.is_empty() {
                name.push(' ');
            }
            name.push_str(word);
        }
        name.trim_end_matches(|c: char| c.is_ascii_punctuation() || c == '।')
            .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::super::header_tests::{doc, editor};
    use super::super::{Counting, ListChoice, StyleChoice};
    use super::*;
    use ed_model::doc::Pos;

    type Ed = DocEditor<ed_text::FakeShaper>;

    fn write(e: &mut Ed, para: usize, text: &str) {
        let b = e.doc().body()[para];
        let end = e.doc().paragraph(b).unwrap().text.len();
        e.select_range(Pos::new(b, 0), Pos::new(b, end));
        e.type_text(text);
    }

    fn select(e: &mut Ed, from: usize, to: usize) {
        let b = e.doc().body().to_vec();
        let end = e.doc().paragraph(b[to]).unwrap().text.len();
        e.select_range(Pos::new(b[from], 0), Pos::new(b[to], end));
    }

    #[test]
    fn a_part_brings_its_styles_and_lists() {
        let mut e = editor(doc(4));
        write(&mut e, 0, "हाम्रो ठेगाना");
        select(&mut e, 0, 0);
        e.apply_style(StyleChoice::Heading1);
        write(&mut e, 1, "One");
        write(&mut e, 2, "Two");
        select(&mut e, 1, 2);
        e.set_list(ListChoice::Number(Counting::Digits, "."));
        select(&mut e, 0, 3);
        assert_eq!(e.part_name_here().split(' ').next(), Some("हाम्रो"));
        let part = e.copy_part().unwrap();
        assert_eq!(part.body().len(), 4);
        // Only what it needs.
        assert!(part.styles.len() <= e.doc().styles.len());
        assert_eq!(part.numbering.nums.len(), 1);

        let mut other = editor(doc(2));
        let before = other.doc().clone();
        let b = other.doc().body()[1];
        other.select_range(Pos::new(b, 0), Pos::new(b, 0));
        assert!(other.insert_part(&part));
        assert!(other.insert_part(&part));
        let d = other.doc();
        let of = |k: usize| d.paragraph(d.body()[k]).unwrap();
        assert_eq!(of(1).text.text, "हाम्रो ठेगाना");
        let style = of(1).format.style.clone().unwrap();
        assert!(d.styles.contains_key(&style));
        // Each time it counts from the beginning.
        let lists: Vec<_> = d
            .body()
            .iter()
            .filter_map(|b| d.paragraph(*b)?.format.list)
            .collect();
        assert_eq!(lists.len(), 4);
        assert_eq!(lists[0], lists[1]);
        assert_ne!(lists[1], lists[2]);
        assert!(d.numbering.nums.contains_key(&lists[3]));
        other.undo();
        other.undo();
        assert_eq!(other.doc(), &before);
        assert!(!other.insert_part(&Doc::default()));
    }
}
