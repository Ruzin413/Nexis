//! What a spelling checker reads of a paragraph, and putting right what it
//! found.

use std::ops::Range;

use ed_model::doc::script;
use ed_model::doc::{
    BlockId, CharFormat, CharProp, Container, OBJECT, ParaFormat, Pos, RichText, VerticalAlign,
    clean_text,
};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use ed_render::Point;

use super::edit::Plan;
use super::{DocEditor, Selection};

/// The text of a paragraph as people read it: without tracked deletions and
/// the marks that show nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProofText {
    pub text: String,
    /// Its parts and the language each is marked as, such as "en-US";
    /// [`UNCHECKED`] where nothing is to be checked. The others say nothing.
    pub languages: Vec<(Range<usize>, String)>,
    /// Where each piece of it begins, here and in the paragraph.
    pieces: Vec<(usize, usize)>,
}

/// Stands for "no language" in [`ProofText::languages`].
pub const UNCHECKED: &str = "zxx";

/// Text before the caret further away than this is not looked at.
const NEAR: usize = 4_000;

fn devanagari(c: char) -> bool {
    ('\u{900}'..='\u{97F}').contains(&c) || ('\u{A8E0}'..='\u{A8FF}').contains(&c)
}

/// Languages written in Devanagari. A file often has one of another script
/// there, which then says nothing about the text.
fn is_devanagari_language(tag: &str) -> bool {
    let tag = tag.split(['-', '_']).next().unwrap_or_default();
    let all = ["ne", "hi", "mr", "sa", "mai", "bho", "new", "kok", "doi"];
    all.iter().any(|l| tag.eq_ignore_ascii_case(l))
}

/// The language of letters with an effective format of `f`.
fn language(f: &CharFormat, devanagari: bool) -> Option<&str> {
    if f.no_proof == Some(true) {
        return Some(UNCHECKED);
    }
    let own = |tag: &&String| is_devanagari_language(tag) == devanagari;
    let (first, second) = match devanagari {
        true => (&f.language_cs, &f.language),
        false => (&f.language, &f.language_cs),
    };
    let found = first.as_ref().filter(own);
    found.or(second.as_ref().filter(own)).map(String::as_str)
}

impl ProofText {
    /// Adds a part whose letters have the effective format `f`.
    pub fn push_as(&mut self, text: &str, at: usize, f: &CharFormat) {
        let from = self.text.len();
        self.push(text, at);
        // One language where there is only one script, as nearly always.
        let mut start = 0;
        while start < text.len() {
            let rest = &text[start..];
            let deva = rest
                .chars()
                .find(|c| c.is_alphabetic())
                .is_some_and(devanagari);
            let other = |c: &(usize, char)| c.1.is_alphabetic() && devanagari(c.1) != deva;
            let end = rest.char_indices().find(other);
            let end = end.map_or(text.len(), |c| start + c.0);
            if let Some(tag) = language(f, deva) {
                let here = from + start..from + end;
                match self.languages.last_mut() {
                    Some(l) if l.0.end == here.start && l.1 == tag => l.0.end = here.end,
                    _ => self.languages.push((here, tag.to_string())),
                }
            }
            start = end;
        }
    }

    fn push(&mut self, text: &str, at: usize) {
        if text.is_empty() {
            return;
        }
        let here = self.text.len();
        let goes_on = self.pieces.last().is_some_and(|p| p.1 + (here - p.0) == at);
        if !goes_on {
            self.pieces.push((here, at));
        }
        self.text.push_str(text);
    }

    /// Has the first `n` bytes left alone.
    fn leave_out(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        for l in &mut self.languages {
            l.0.start = l.0.start.max(n);
        }
        self.languages.retain(|l| l.0.start < l.0.end);
        self.languages.insert(0, (0..n, UNCHECKED.to_string()));
    }

    fn place(&self, at: usize) -> usize {
        let k = self.pieces.partition_point(|p| p.0 <= at);
        let piece = k.checked_sub(1).map_or((0, 0), |k| self.pieces[k]);
        piece.1 + (at - piece.0)
    }

    /// Where a part of this text is in the paragraph.
    pub fn range(&self, r: Range<usize>) -> Range<usize> {
        let start = self.place(r.start);
        match r.end.checked_sub(1).filter(|_| r.end > r.start) {
            Some(last) => start..self.place(last) + 1,
            None => start..start,
        }
    }
}

/// How much longer the text gets with `ops`, which change one paragraph.
fn growth(ops: &[DocOp]) -> isize {
    let of = |op: &DocOp| match op {
        DocOp::InsertText { text, .. } => text.len() as isize,
        DocOp::DeleteText { len, .. } => -(*len as isize),
        _ => 0,
    };
    ops.iter().map(of).sum()
}

impl<S: Shaper> DocEditor<S> {
    /// The effective format of letters as far as the language counts.
    fn spoken(&self, para: &ParaFormat, own: &CharFormat) -> CharFormat {
        let doc = &self.core.doc;
        let mut f = doc.resolve_char(para, own);
        // Files say Hindi for all Devanagari from the start, whoever wrote
        // them: only what somebody chose counts.
        if own.language_cs.is_none() && f.language_cs == doc.defaults.chars.language_cs {
            f.language_cs = None;
        }
        f
    }

    /// What to check of a paragraph.
    pub fn proof_text(&self, block: BlockId) -> Option<ProofText> {
        self.proof_part(block, 0, usize::MAX)
    }

    /// The text before the caret, or what of it is near, while nothing is
    /// selected.
    pub fn proof_before_caret(&self) -> Option<ProofText> {
        let Selection { anchor, head } = self.core.sel;
        if anchor != head || self.core.composition.is_some() {
            return None;
        }
        let text = self.core.para_text(head.block);
        let mut from = head.offset.saturating_sub(NEAR);
        while !text.is_char_boundary(from) {
            from += 1;
        }
        self.proof_part(head.block, from, head.offset)
    }

    pub(super) fn proof_part(&self, block: BlockId, from: usize, to: usize) -> Option<ProofText> {
        let doc = &self.core.doc;
        let p = doc.paragraph(block)?;
        let mut out = ProofText::default();
        let mut objects = p.text.objects_at().peekable();
        let mut next = 0;
        for s in &p.text.spans {
            let mut at = next.max(from);
            next += s.len;
            let end = next.min(to);
            if at >= end {
                continue;
            }
            let format = self.spoken(&p.format, &s.format);
            let gone = s.format.deleted.is_some();
            while let Some((i, o)) = objects.next_if(|(i, _)| *i < end) {
                if i < at {
                    continue;
                }
                // What floats is somewhere else on the page.
                let floats = o.placement().is_some();
                if floats || o.is_marker() || o.is_field_edge() || o.anchor().is_some() {
                    if !gone {
                        out.push_as(&p.text.text[at..i], at, &format);
                    }
                    at = i + OBJECT.len_utf8();
                }
            }
            if !gone {
                out.push_as(&p.text.text[at..end], at, &format);
            }
        }
        if from == 0 && self.goes_on_from_cap(block) {
            let end = out.text.find(char::is_whitespace);
            out.leave_out(end.unwrap_or(out.text.len()));
        }
        Some(out)
    }

    /// Whether the first letters of a paragraph's first word are the drop
    /// cap before it.
    fn goes_on_from_cap(&self, block: BlockId) -> bool {
        let core = &self.core;
        let own = core.item_of(block).filter(|i| core.items[*i].id == block);
        let before = own.and_then(|i| i.checked_sub(1));
        before.is_some_and(|i| core.cap_of(core.items[i].id).is_some())
    }

    /// All paragraphs to check: those of the text, then of headers, notes
    /// and boxes.
    pub fn proof_order(&self) -> Vec<BlockId> {
        let doc = &self.core.doc;
        let stories = doc.stories().into_iter();
        let stories = stories.filter(|s| !matches!(s, Container::Comment(_)));
        stories.flat_map(|s| doc.paragraphs_of(s)).collect()
    }

    /// Selects a part of a paragraph, also in a header, note or box.
    pub fn show_part(&mut self, block: BlockId, range: Range<usize>) -> bool {
        if self.core.para_text(block).get(range.clone()).is_none() {
            return false;
        }
        self.core.go_to_story_of(block);
        self.core.sync();
        self.select(Selection {
            anchor: Pos::new(block, range.start),
            head: Pos::new(block, range.end),
        });
        true
    }

    /// The place in the text a point of the page is nearest to.
    pub fn place_at(&mut self, at: Point) -> Pos {
        let p = self.seen(|e| {
            e.core.settle();
            let at = e.point_in_text(at, true);
            let y = e.core.view_top() + f64::from(at.y);
            e.core.hit(at.x, y).0
        });
        self.place_behind(p)
    }

    /// Whether a place is inside of what is selected.
    pub fn is_selected(&self, at: Pos) -> bool {
        let (a, b) = self.core.ordered();
        let paras = self.core.selected_paras();
        a != b
            && paras.contains(&at.block)
            && (at.block != a.block || at.offset >= a.offset)
            && (at.block != b.block || at.offset <= b.offset)
    }

    /// The word the caret is in or behind, or the words selected in one
    /// paragraph, with the place.
    pub fn words_here(&self) -> Option<(BlockId, Range<usize>, String)> {
        let (a, b) = self.core.ordered();
        if a.block != b.block {
            return None;
        }
        let text = self.core.para_text(a.block);
        let range = if a != b {
            a.offset..b.offset
        } else {
            let letter = |c: Option<char>| c.is_some_and(|c| !c.is_whitespace() && c != OBJECT);
            let (before, after) = text.split_at_checked(a.offset)?;
            let at = match letter(after.chars().next()) {
                true => a.offset,
                false => {
                    let c = before.chars().next_back().filter(|c| letter(Some(*c)))?;
                    a.offset - c.len_utf8()
                }
            };
            self.core.shaper.word_at(text, at)
        };
        let part = text.get(range.clone())?;
        let start = range.start + part.len() - part.trim_start().len();
        let words = part.trim().to_string();
        (!words.is_empty()).then(|| (a.block, start..start + words.len(), words))
    }

    /// The language the text at the caret is marked as.
    pub fn language_here(&self) -> Option<String> {
        let (a, b) = self.core.ordered();
        let p = self.core.doc.paragraph(a.block)?;
        let own = match a == b {
            true => self.core.typing_format(a),
            false => p.text.format_at(a.offset).cloned().unwrap_or_default(),
        };
        let format = self.spoken(&p.format, &own);
        let text = &p.text.text;
        let near = text
            .get(a.offset..)
            .and_then(|t| t.chars().find(|c| c.is_alphabetic()));
        let near = near.or_else(|| text.chars().rev().find(|c| c.is_alphabetic()));
        language(&format, near.is_some_and(devanagari)).map(str::to_string)
    }

    /// Marks the selected text, or what is typed next, as one of a language;
    /// [`UNCHECKED`] has it left alone.
    pub fn set_language(&mut self, tag: &str) {
        let some = Some(tag.to_string());
        let props = match tag {
            UNCHECKED => vec![CharProp::NoProof(Some(true))],
            _ if is_devanagari_language(tag) => {
                vec![CharProp::LanguageCs(some), CharProp::NoProof(None)]
            }
            _ => vec![CharProp::Language(some), CharProp::NoProof(None)],
        };
        self.history.end_merge();
        self.format_chars("Language", &props);
        self.history.end_merge();
    }

    fn correction(&self, block: BlockId, range: &Range<usize>, with: &str) -> Vec<DocOp> {
        let Some(p) = self.core.doc.paragraph(block) else {
            return Vec::new();
        };
        if p.text.text.get(range.clone()).is_none() {
            return Vec::new();
        }
        let format = p.text.format_at(range.start).cloned().unwrap_or_default();
        let with = clean_text(with).replace('\n', " ");
        let (a, b) = (Pos::new(block, range.start), Pos::new(block, range.end));
        // A word of a file without a mark stays as its neighbours are.
        let is_bare = format.complex != Some(true) && script::goes_on(&p.text, a.offset).is_none();
        let with = script::plain(&with, &format.untracked(), (!is_bare).then_some(false));
        self.replace_text_ops(a, b, with)
    }

    /// Puts `with` in place of a part of a paragraph, in the format of its
    /// first letter, as one undo step. The caret goes behind it.
    pub fn correct(&mut self, block: BlockId, range: Range<usize>, with: &str) -> bool {
        let ops = self.correction(block, &range, with);
        if ops.is_empty() {
            return false;
        }
        let end = range.end.saturating_add_signed(growth(&ops));
        self.put_step("Correct", Plan::at(ops, Pos::new(block, end)))
    }

    /// The same at many places as one step. `places` are in any order and
    /// apart from each other. Says how many were changed.
    pub fn correct_all(&mut self, mut places: Vec<(BlockId, Range<usize>)>, with: &str) -> usize {
        // From the last one on, so that the places before it stay right.
        places.sort_by_key(|p| std::cmp::Reverse(p.1.start));
        let each = places.iter().map(|(b, r)| self.correction(*b, r, with));
        let each: Vec<Vec<DocOp>> = each.filter(|ops| !ops.is_empty()).collect();
        let count = each.len();
        let ops: Vec<DocOp> = each.into_iter().flatten().collect();
        let plan = Plan {
            then: ops,
            ..Plan::new(Vec::new(), self.core.sel)
        };
        match count > 0 && self.put_step("Correct all", plan) {
            true => count,
            false => 0,
        }
    }

    /// Corrects what was just typed: `range` is before the caret, which stays
    /// where it is in the text. A step of its own, so that undo gives back
    /// what was typed. `raised` is the part of `with` that is superscript.
    pub fn auto_correct(
        &mut self,
        range: Range<usize>,
        with: &str,
        raised: Option<Range<usize>>,
    ) -> bool {
        let head = self.core.sel.head;
        if range.end > head.offset {
            return false;
        }
        let mut ops = self.correction(head.block, &range, with);
        if ops.is_empty() {
            return false;
        }
        let after = head.offset.saturating_add_signed(growth(&ops));
        // While changes are tracked the new text follows the old.
        let end = range.end.saturating_add_signed(growth(&ops));
        if let Some(r) = raised.filter(|r| with.get(r.clone()).is_some()) {
            ops.push(DocOp::FormatText {
                at: Pos::new(head.block, end - with.len() + r.start),
                len: r.len(),
                props: vec![CharProp::Vertical(Some(VerticalAlign::Superscript))],
            });
        }
        self.put_step("AutoCorrect", Plan::at(ops, Pos::new(head.block, after)))
    }
}

#[cfg(test)]
mod tests {
    use super::super::header_tests::{doc, editor};
    use super::*;

    type Ed = DocEditor<ed_text::FakeShaper>;

    fn with(text: &str) -> (Ed, BlockId) {
        let mut e = editor(doc(1));
        let b = e.doc().body()[0];
        let end = e.doc().paragraph(b).unwrap().text.len();
        e.select_range(Pos::new(b, 0), Pos::new(b, end));
        e.type_text(text);
        (e, b)
    }

    fn text(e: &Ed, b: BlockId) -> String {
        e.doc().paragraph(b).unwrap().text.text.clone()
    }

    #[test]
    fn what_does_not_show_is_not_checked_and_places_stay_right() {
        let (mut e, b) = with("The quick नयाँ fox runs");
        // A comment inside "quick", and a tracked change of "fox".
        e.select_range(Pos::new(b, 6), Pos::new(b, 6));
        assert!(e.add_bookmark("here"));
        e.set_tracking(true);
        let at = text(&e, b).find("fox").unwrap();
        e.select_range(Pos::new(b, at), Pos::new(b, at + 3));
        e.type_text("wolff");
        let p = e.proof_text(b).unwrap();
        assert_eq!(p.text, "The quick नयाँ wolff runs");
        let all = text(&e, b);
        assert!(all.len() > p.text.len());
        for word in ["The", "नयाँ", "wolff", "runs"] {
            let i = p.text.find(word).unwrap();
            assert_eq!(&all[p.range(i..i + word.len())], word);
        }
        let quick = all[p.range(4..9)].replace(OBJECT, "");
        assert_eq!(quick, "quick");
    }

    #[test]
    fn words_go_on_over_floating_things_and_from_a_drop_cap() {
        use ed_model::doc::{DropCap, Inline, Placement, Shape};
        let (mut e, b) = with("Words of gold");
        let shape = |placement| {
            let shape = Shape {
                width: 100,
                height: 100,
                placement,
                ..Shape::default()
            };
            let mut text = RichText::default();
            text.push_object(Inline::Shape(shape), CharFormat::default());
            text
        };
        for (placement, expected) in [
            (Some(Placement::default()), "Words of gold"),
            (None, "Words of go\u{FFFC}ld"),
        ] {
            let at = Pos::new(b, "Words of go".len());
            let plan = e.core.plan_put(at, at, shape(placement));
            e.run("Shape", None, plan).unwrap();
            assert_eq!(e.proof_text(b).unwrap().text, expected);
            assert!(e.undo());
        }
        e.select_range(Pos::new(b, 0), Pos::new(b, 0));
        let cap = DropCap {
            in_margin: false,
            lines: 3,
            gap: 0,
        };
        assert!(e.set_drop_cap(Some(cap)));
        let rest = e.doc().body()[1];
        let p = e.proof_text(rest).unwrap();
        assert_eq!(p.text, "ords of gold");
        let expected = [
            (0..4, UNCHECKED.to_string()),
            (4..p.text.len(), "en-US".to_string()),
        ];
        assert_eq!(p.languages, expected);
    }

    #[test]
    fn each_part_has_its_language() {
        let (mut e, b) = with("My आफ्नो Haus is here");
        let us = |r| (r, "en-US".to_string());
        let whole = text(&e, b);
        let nepali = whole.find("आ").unwrap();
        let at = whole.find("Haus").unwrap();
        // The new document says English, and what is typed in Devanagari is
        // Nepali, with the space behind it.
        let middle = (nepali..at, "ne-NP".to_string());
        let expected = [us(0..nepali), middle, us(at..whole.len())];
        assert_eq!(e.proof_text(b).unwrap().languages, expected);
        e.select_range(Pos::new(b, at), Pos::new(b, at + 4));
        e.set_language("de-DE");
        assert_eq!(e.language_here().as_deref(), Some("de-DE"));
        e.select_range(Pos::new(b, 0), Pos::new(b, at));
        e.set_language("hi-IN");
        // "My" is no Hindi, whatever was said.
        let expected = [
            us(0..nepali),
            (nepali..at, "hi-IN".to_string()),
            (at..at + 4, "de-DE".to_string()),
            us(at + 4..whole.len()),
        ];
        assert_eq!(e.proof_text(b).unwrap().languages, expected);
        e.select_range(Pos::new(b, 0), Pos::new(b, whole.len()));
        e.set_language(UNCHECKED);
        let p = e.proof_text(b).unwrap();
        assert_eq!(p.languages, [(0..whole.len(), UNCHECKED.to_string())]);
        e.undo();
        assert_eq!(e.proof_text(b).unwrap().languages, expected);
    }

    #[test]
    fn the_word_at_the_caret() {
        let (mut e, b) = with("One नेपाली  two");
        let end = 4 + "नेपाली".len();
        let mut here = |at| {
            e.select_range(Pos::new(b, at), Pos::new(b, at));
            e.words_here().map(|w| w.2)
        };
        assert_eq!(here(1).as_deref(), Some("One"));
        assert_eq!(here(3).as_deref(), Some("One"));
        assert_eq!(here(end).as_deref(), Some("नेपाली"));
        assert_eq!(here(end + 1), None);
        e.select_range(Pos::new(b, 3), Pos::new(b, end + 1));
        assert_eq!(e.words_here(), Some((b, 4..end, "नेपाली".to_string())));
        assert!(e.is_selected(Pos::new(b, 4)));
        assert!(!e.is_selected(Pos::new(b, 2)));
        // A long paragraph is read from near the caret on, whole letters.
        e.type_text(&"नेपाल ".repeat(1_000));
        let near = e.proof_before_caret().unwrap();
        assert!(near.text.len() <= NEAR && near.text.ends_with("ल "));
        let n = near.text.len();
        let all = text(&e, b);
        assert_eq!(&all[near.range(n - 4..n)], "ल ");
    }

    #[test]
    fn a_correction_keeps_the_format_and_is_one_step() {
        let (mut e, b) = with("I recieve it");
        e.select_range(Pos::new(b, 2), Pos::new(b, 9));
        e.toggle_bold();
        let before = e.doc().clone();
        assert!(e.correct(b, 2..9, "receive"));
        assert_eq!(text(&e, b), "I receive it");
        let bold = |e: &Ed, at| {
            e.doc()
                .paragraph(b)
                .unwrap()
                .text
                .format_at(at)
                .unwrap()
                .bold
        };
        assert_eq!((bold(&e, 2), bold(&e, 8)), (Some(true), Some(true)));
        assert_eq!(e.selection().head, Pos::new(b, 9));
        e.undo();
        assert_eq!(*e.doc(), before);
        // Nothing beyond the text.
        assert!(!e.correct(b, 5..500, "x"));
    }

    #[test]
    fn all_of_them_at_once() {
        let (mut e, b) = with("teh cat, teh dog, teh");
        let before = e.doc().clone();
        let places = [0..3, 9..12, 18..21].map(|r| (b, r)).to_vec();
        assert_eq!(e.correct_all(places, "थियो"), 3);
        assert_eq!(text(&e, b), "थियो cat, थियो dog, थियो");
        e.undo();
        assert_eq!(*e.doc(), before);
    }

    #[test]
    fn undo_gives_back_what_was_typed() {
        let (mut e, b) = with("on the 1st ");
        assert_eq!(e.proof_before_caret().unwrap().text, "on the 1st ");
        assert!(e.auto_correct(7..10, "1st", Some(1..3)));
        let raised = |e: &Ed, at| {
            let p = e.doc().paragraph(b).unwrap();
            p.text.format_at(at).unwrap().vertical.is_some()
        };
        assert_eq!(
            [7, 8, 9, 10].map(|i| raised(&e, i)),
            [false, true, true, false]
        );
        assert_eq!(e.selection().head, Pos::new(b, 11));
        e.type_text("of May");
        assert_eq!(text(&e, b), "on the 1st of May");
        e.undo();
        e.undo();
        assert!(!raised(&e, 8));
        assert_eq!(text(&e, b), "on the 1st ");
    }

    #[test]
    fn tracked_corrections_keep_the_old_word() {
        let (mut e, b) = with("teh");
        e.set_tracking(true);
        e.type_text(" ");
        assert!(e.auto_correct(0..3, "the", None));
        assert_eq!(e.proof_text(b).unwrap().text, "the ");
        assert_eq!(text(&e, b), "tehthe ");
        assert_eq!(e.selection().head, Pos::new(b, 7));
    }
}
