//! One document with the text for everybody.

use std::collections::HashMap;

use super::*;
use crate::doc::Node;
#[cfg(test)]
use crate::history::Document;

/// The text for everybody.
#[derive(Clone, Debug)]
pub struct Merged {
    pub doc: Doc,
    /// How many texts it has, or pages of labels.
    pub written: usize,
    /// How many people are in these texts.
    pub people: usize,
    /// People whom a rule left out.
    pub skipped: usize,
}

struct Copier<'a> {
    from: &'a Doc,
    out: Doc,
    merge: &'a MailMerge,
    data: &'a Recipients,
    /// Rows, each with its number among all who were chosen.
    who: &'a [(usize, usize)],
    /// Whose turn it is.
    at: usize,
    written: usize,
    /// Fields that are open in the text that is being left out.
    inside: usize,
    /// A paragraph whose field goes on in the next one.
    begun: Option<Paragraph>,
    /// New ids of the blocks that end sections, and those of bookmarks.
    ends: HashMap<BlockId, BlockId>,
    names: Vec<String>,
}

/// Leaves out the last line if all that was in it is an empty field.
fn drop_line(text: &mut RichText, line: usize, had_field: bool, last: bool) -> bool {
    let blank = text.text[line..].trim_matches([' ', '\t']).is_empty();
    if !had_field || !blank {
        return false;
    }
    let brk = LINE_BREAK.len_utf8();
    let to = if last && line > 0 { line - brk } else { line };
    *text = text.slice(0..to);
    true
}

impl Copier<'_> {
    fn row(&self) -> MergeRow<'_> {
        let who = self.who.get(self.at);
        MergeRow {
            merge: self.merge,
            data: self.data,
            row: who.map(|w| w.0),
            record: who.map_or(0, |w| w.1),
            sequence: self.written + 1,
        }
    }

    fn put(&mut self, to: Container, block: Block) -> BlockId {
        let id = self.out.new_block_id();
        if let Block::Table(t) = &block {
            for c in t.rows.iter().flat_map(|r| &r.cells) {
                self.out.cells.insert(c.id, id);
            }
        }
        self.out.nodes.insert(id, Node { parent: to, block });
        id
    }

    fn story(&mut self, from: Container, to: Container) {
        let ids = self.from.children(from).unwrap_or_default();
        let at = self.at;
        let ids = self.blocks(ids, to);
        // Only the body goes on to the next person.
        self.at = at;
        if let Some(kids) = self.out.children_mut(to) {
            *kids = ids;
        }
        self.out.drop_empty_story(to);
    }

    fn blocks(&mut self, ids: &[BlockId], to: Container) -> Vec<BlockId> {
        let from = self.from;
        let mut out = Vec::with_capacity(ids.len());
        for (i, id) in ids.iter().enumerate() {
            let last = i + 1 == ids.len();
            match from.block(*id) {
                Some(Block::Paragraph(p)) => {
                    let (text, blank) = self.text(p);
                    let mut p = Paragraph {
                        text,
                        format: p.format.clone(),
                    };
                    if let Some(mut first) = self.begun.take() {
                        first.text.append(p.text);
                        p = first;
                    }
                    if self.inside > 0 && !last {
                        self.begun = Some(p);
                        continue;
                    }
                    self.inside = 0;
                    let ends = from.section_break(*id).is_some();
                    if blank && !ends && !(last && out.is_empty()) {
                        continue;
                    }
                    let new = self.put(to, Block::Paragraph(p));
                    if ends {
                        self.ends.insert(*id, new);
                    }
                    out.push(new);
                }
                Some(Block::Table(t)) => {
                    let mut t = t.clone();
                    for cell in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                        cell.id = self.out.new_cell_id();
                        cell.blocks = self.cell(&cell.blocks, Container::Cell(cell.id));
                    }
                    out.push(self.put(to, Block::Table(t)));
                }
                Some(Block::Opaque(o)) => out.push(self.put(to, Block::Opaque(o.clone()))),
                None => {}
            }
        }
        out
    }

    fn cell(&mut self, ids: &[BlockId], to: Container) -> Vec<BlockId> {
        let new = self.blocks(ids, to);
        // Labels that nobody is left for are empty.
        if self.merge.kind != MergeKind::Labels || self.at < self.who.len() {
            return new;
        }
        let first = ids.first().and_then(|b| self.from.paragraph(*b));
        let format = first.map(|p| p.format.clone()).unwrap_or_default();
        for id in new {
            self.out.nodes.remove(&id);
        }
        let blank = Paragraph {
            format,
            ..Paragraph::default()
        };
        vec![self.put(to, Block::Paragraph(blank))]
    }

    /// The text of a paragraph for the person whose turn it is, and whether
    /// all it had were fields without anything.
    fn text(&mut self, p: &Paragraph) -> (RichText, bool) {
        let mut out = RichText::default();
        if p.text.objects.is_empty() && self.inside == 0 {
            return (p.text.clone(), false);
        }
        let mut objects = p.text.objects.iter();
        let mut at = 0;
        // Where the line begins, whether a field was in it, and whether one
        // was in the paragraph.
        let (mut line, mut had_field, mut any) = (0, false, false);
        // Another field, whose line stays when it is empty.
        let (mut other, mut kept) = (false, false);
        for span in &p.text.spans {
            let piece = &p.text.text[at..at + span.len];
            let mut from = 0;
            for (i, c) in piece.char_indices() {
                if c != OBJECT && c != LINE_BREAK {
                    continue;
                }
                if self.inside == 0 {
                    out.push_str(&piece[from..i], span.format.clone());
                }
                from = i + c.len_utf8();
                if c == LINE_BREAK {
                    if self.inside == 0 {
                        if !drop_line(&mut out, line, had_field && !other, false) {
                            out.push_str("\n", span.format.clone());
                        }
                        kept |= other;
                        (line, had_field, other) = (out.len(), false, false);
                    }
                    continue;
                }
                let Some(o) = objects.next() else { continue };
                if self.inside > 0 {
                    if let Inline::Opaque(o) = o {
                        match o.kind == FIELD_END {
                            true => self.inside -= 1,
                            false if o.is_field_start() => self.inside += 1,
                            false => {}
                        }
                    }
                    continue;
                }
                if let Inline::Opaque(o) = o
                    && let Some(code) = o.nested_code()
                    && is_merge_field(&code)
                    && let Some(step) = self.row().step(&code)
                {
                    if may_vanish(&code) {
                        (had_field, any) = (true, true);
                    } else {
                        other = true;
                    }
                    if !o.is_whole_field() {
                        self.inside = 1;
                    }
                    match step {
                        MergeStep::Text(text) => {
                            // The look is that of the result.
                            let result = p.text.format_at(at + from);
                            let look = result.filter(|_| at + from < p.text.len());
                            let look = look.unwrap_or(&span.format).clone();
                            out.push_str(&text, look);
                        }
                        MergeStep::Next => self.at += 1,
                        MergeStep::Skip => {}
                    }
                    continue;
                }
                if let Some(o) = self.object(o) {
                    out.push_object(o, span.format.clone());
                }
            }
            if self.inside == 0 {
                out.push_str(&piece[from..], span.format.clone());
            }
            at += span.len;
        }
        if self.inside == 0 {
            drop_line(&mut out, line, had_field && !other, true);
        }
        let blank = any && !kept && !other && out.text.trim_matches([' ', '\t']).is_empty();
        (out, blank)
    }

    fn object(&mut self, o: &Inline) -> Option<Inline> {
        Some(match o {
            Inline::Shape(s) => {
                let mut s = s.clone();
                self.shape(&mut s);
                Inline::Shape(s)
            }
            Inline::Opaque(x) => {
                if let Some(edge) = x.bookmark_edge() {
                    return self.bookmark(edge);
                }
                match x.anchor() {
                    Some(Anchor::Note(id)) => {
                        let used = self.out.notes.keys().filter(|n| n.kind == id.kind);
                        let free = used.map(|n| n.id).max().unwrap_or(0) + 1;
                        let new = NoteId { id: free, ..id };
                        self.story(Container::Note(id), Container::Note(new));
                        if !self.out.notes.contains_key(&new) {
                            return None;
                        }
                        Anchor::Note(new).inline()
                    }
                    // Remarks are for those who write the text.
                    Some(_) => return None,
                    None => match self.renamed_target(x) {
                        Some(code) => Inline::field_start(&code),
                        None => o.clone(),
                    },
                }
            }
            _ => o.clone(),
        })
    }

    fn shape(&mut self, s: &mut Shape) {
        if let Some(id) = s.text {
            let new = self.out.new_box_id();
            self.story(Container::Box(id), Container::Box(new));
            s.text = self.out.boxes.contains_key(&new).then_some(new);
        }
        for p in s.group.iter_mut().flat_map(|g| &mut g.parts) {
            if let Inline::Shape(s) = &mut p.object {
                self.shape(s);
            }
        }
    }

    /// Every text after the first has names of its own for its places.
    fn new_name(&self, name: &str) -> String {
        if self.written == 0 {
            return name.to_string();
        }
        let end = format!("_{}", self.written + 1);
        let mut short = name.to_string();
        while short.encode_utf16().count() + end.len() > 40 {
            short.pop();
        }
        short + &end
    }

    fn bookmark(&self, edge: BookmarkEdge) -> Option<Inline> {
        // Ids of one text are far below this.
        let own = |id: u32| (id % 100_000).wrapping_add(100_000 * self.written as u32);
        Some(match edge {
            BookmarkEdge::Start(id, name) => BookmarkEdge::Start(own(id), self.new_name(&name)),
            BookmarkEdge::End(id) => BookmarkEdge::End(own(id)),
        })
        .map(|e| e.inline())
    }

    /// The code of a reference to a bookmark, with its new name.
    fn renamed_target(&self, o: &Opaque) -> Option<String> {
        if self.names.is_empty() || self.written == 0 || o.is_whole_field() {
            return None;
        }
        let code = o.field_code()?;
        let word = code.split_whitespace().nth(1)?;
        let name = code.split_whitespace().next()?.to_uppercase();
        let refers = matches!(name.as_str(), "REF" | "PAGEREF" | "NOTEREF");
        let known = self.names.iter().any(|n| n.eq_ignore_ascii_case(word));
        (refers && known).then(|| code.replacen(word, &self.new_name(word), 1))
    }

    /// Whether a rule gives up the text of the person whose turn it is.
    /// Returns the last person it would have reached: as in Word, the next
    /// text is for the one after.
    fn skips(&self, body: &[Field]) -> Option<usize> {
        let mut row = self.row();
        let mut at = self.at;
        for f in body {
            match row.step(&f.code) {
                Some(MergeStep::Skip) => return Some(at),
                Some(MergeStep::Next) => {
                    at += 1;
                    // With nobody left there is nobody to leave out.
                    row.row = Some(self.who.get(at)?.0);
                }
                _ => {}
            }
        }
        None
    }
}

impl Doc {
    /// The text for each of `who`: rows of the list, each with its number
    /// among all who are chosen. Every letter begins on a new page.
    pub fn merged(&self, merge: &MailMerge, data: &Recipients, who: &[(usize, usize)]) -> Merged {
        let mut out = self.clone();
        for s in self.sections() {
            if let Section::EndedBy(b) = s {
                let _ = out.set_section_break(b, None);
            }
        }
        out.nodes.clear();
        out.body.clear();
        out.cells.clear();
        out.headers.clear();
        out.notes.clear();
        out.comments.clear();
        out.boxes.clear();
        out.mail_merge = None;
        let fields = self.merge_fields_of(Container::Body);
        let sections = self.sections();
        let places = self.headers();
        let vary = places
            .iter()
            .any(|p| !self.merge_fields_of(Container::Header(*p)).is_empty());
        let own_headers = vary || sections.len() > 1;
        let mut c = Copier {
            from: self,
            out,
            merge,
            data,
            who,
            at: 0,
            written: 0,
            inside: 0,
            begun: None,
            ends: HashMap::new(),
            names: self.bookmarks().into_iter().map(|b| b.name).collect(),
        };
        let (mut skipped, mut people) = (0, 0);
        let mut last = None;
        let one_text = merge.kind == MergeKind::Directory;
        // In Word the last paragraph has no line of its own in a list: those
        // who want lines there leave an empty one below.
        let body = match self.body() {
            [all @ .., last] if one_text && !all.is_empty() => {
                let empty = |p: &Paragraph| p.text.text.is_empty();
                match self.paragraph(*last).is_some_and(empty) {
                    true => all,
                    false => self.body(),
                }
            }
            all => all,
        };
        while c.at < who.len() {
            if let Some(reached) = c.skips(&fields) {
                skipped += 1;
                c.at = reached + 1;
                continue;
            }
            let start = c.at;
            c.ends.clear();
            let ids = c.blocks(body, Container::Body);
            // The headers are for the person the page begins with.
            let next = std::mem::replace(&mut c.at, start);
            people += (next + 1).min(who.len()) - start;
            c.out.body.extend(&ids);
            if one_text && c.written > 0 {
                (c.at, c.written) = (next + 1, c.written + 1);
                continue;
            }
            let end = match ids.last() {
                Some(b) if c.out.paragraph(*b).is_some() => *b,
                _ => {
                    let id = c.put(Container::Body, Block::Paragraph(Paragraph::default()));
                    c.out.body.push(id);
                    id
                }
            };
            let new_section = |s: &Section, ends: &HashMap<BlockId, BlockId>| match s {
                Section::EndedBy(b) => ends.get(b).copied().map(Section::EndedBy),
                Section::Last if one_text => Some(Section::Last),
                Section::Last => Some(Section::EndedBy(end)),
            };
            for (i, s) in sections.iter().enumerate() {
                let Some(new) = new_section(s, &c.ends) else {
                    continue;
                };
                let (mut page, origin) = match s {
                    Section::EndedBy(b) => match self.section_break(*b) {
                        Some(b) => (b.page, b.origin.clone()),
                        None => continue,
                    },
                    Section::Last => (self.page, self.page_origin.clone()),
                };
                if i == 0 && !one_text {
                    if page.start == SectionStart::Continuous {
                        page.start = SectionStart::NextPage;
                    }
                    page.first_number = page.first_number.or(Some(1));
                }
                if let Section::EndedBy(b) = new {
                    let _ = c
                        .out
                        .set_section_break(b, Some(SectionBreak { page, origin }));
                } else {
                    c.out.page = page;
                }
                if c.written > 0 && !own_headers {
                    continue;
                }
                for place in &places {
                    let to = HeaderPlace {
                        section: new,
                        ..*place
                    };
                    if place.section == *s {
                        c.story(Container::Header(*place), Container::Header(to));
                    } else if i == 0 && c.written > 0 && !c.out.headers.contains_key(&to) {
                        // Without one of its own it would show that of the
                        // letter before.
                        let to = Container::Header(to);
                        let id = c.put(to, Block::Paragraph(Paragraph::default()));
                        if let Some(kids) = c.out.children_mut(to) {
                            *kids = vec![id];
                        }
                    }
                }
            }
            last = Some(end);
            (c.at, c.written) = (next + 1, c.written + 1);
        }
        let (mut doc, written) = (c.out, c.written);
        // The last text ends with the document, not with a break.
        if let Some(end) = last.filter(|_| !one_text) {
            if let Ok(Some(b)) = doc.set_section_break(end, None) {
                doc.page = b.page;
            }
            let section = Section::EndedBy(end);
            let kept = std::mem::take(&mut doc.headers);
            for (place, blocks) in kept {
                let to = match place.section == section {
                    true => HeaderPlace {
                        section: Section::Last,
                        ..place
                    },
                    false => place,
                };
                for b in &blocks {
                    if let Some(node) = doc.nodes.get_mut(b) {
                        node.parent = Container::Header(to);
                    }
                }
                doc.headers.insert(to, blocks);
            }
        }
        if doc.body.is_empty() {
            let blank = Block::Paragraph(Paragraph::default());
            let _ = doc.append(Container::Body, blank);
        }
        Merged {
            doc,
            written,
            people,
            skipped,
        }
    }

    /// Applies steps that were planned for this document.
    #[cfg(test)]
    pub(crate) fn applied(&self, ops: &[DocOp]) -> Doc {
        let mut out = self.clone();
        for op in ops {
            out.apply(op).unwrap();
        }
        out
    }
}
