//! Word document tools: reading blocks, and edits that become suggestions.
//!
//! Blocks are addressed by the document's own ids, which stay the same while
//! the user edits. Like the spreadsheet tools, one request works on a copy
//! with its own proposals applied, so it can build on them.

use std::collections::{HashMap, HashSet};

use ed_ai_client::{ToolCall, ToolDefinition, ToolExecutor};
use ed_model::doc::{
    Align, Block, BlockId, CharFormat, CharProp, Color, Container, Doc, FontRef, Fragment,
    Highlight, Inline, ParaFormat, ParaProp, Paragraph, Pos, StyleKind, Underline,
};
use ed_model::doc_ops::DocOp;
use ed_model::history::Document;
use ed_model::suggest::{SuggestError, SuggestionId, Suggestions};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::args::{Call, plain};
use crate::cell_format::parse_color;
use crate::content::SMALL_CHARS;
use crate::prompt::FileView;
use crate::rewrite::{
    SHOWN_CHARS, TextEdit, apply_edits, checked_text, format_for, fresh_ids, occurrences,
    replace_found, rewrite, short,
};
use crate::tools::{NoArgs, Proposal, object};

/// Most characters of text in one `read_blocks` answer.
pub const MAX_READ_CHARS: usize = 20_000;
/// Most blocks in one `read_blocks` answer.
pub const MAX_READ_BLOCKS: usize = 200;
/// Most paragraphs one `insert_paragraphs` call makes.
pub const MAX_NEW_PARAGRAPHS: usize = 200;
/// Most blocks one editing call names.
pub const MAX_EDIT_BLOCKS: usize = 500;
/// Most changes one call holds.
pub const MAX_CHANGES: usize = 200;
/// Most matches `find` returns.
pub const MAX_MATCHES: usize = 50;
/// Most characters of the user's selection sent with a request.
const MAX_SELECTED_CHARS: usize = 4_000;
/// A document with more blocks is not sent whole.
const SMALL_BLOCKS: usize = 400;
/// Blocks shown on each side of the selection of a longer document.
const NEAR_BLOCKS: usize = 3;
const MAX_NEAR_BLOCKS: usize = 30;
const MAX_HEADINGS: usize = 200;
const MAX_STYLES: usize = 60;
const PREVIEW_CHARS: usize = 80;

const NOT_ACCEPTED: &str = "Proposed only: the user has not accepted it yet, and the document is unchanged until they do. Later tools in this request see it, marked as proposed.";

/// The tools, in the order they are offered.
pub const WORD_TOOL_NAMES: [&str; 8] = [
    "get_outline",
    "read_blocks",
    "find",
    "replace_text",
    "insert_paragraphs",
    "delete_blocks",
    "set_paragraph_style",
    "format_text",
];

/// What the user has selected, in reading order; equal ends are a caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WordSelection {
    pub from: Pos,
    pub to: Pos,
}

/// The tools of one request: a scratch copy of the document and the list
/// the proposals go into.
pub struct WordTools<'a> {
    scratch: Doc,
    suggestions: &'a mut Suggestions<Doc>,
    author: String,
    touched: HashSet<BlockId>,
    proposals: Vec<Proposal>,
}

impl<'a> WordTools<'a> {
    /// `doc` is the copy to work on; the caller's document is never touched.
    pub fn new(doc: Doc, suggestions: &'a mut Suggestions<Doc>, author: impl Into<String>) -> Self {
        Self {
            scratch: doc,
            suggestions,
            author: author.into(),
            touched: HashSet::new(),
            proposals: Vec::new(),
        }
    }

    /// The copy with this request's proposals applied.
    pub fn scratch(&self) -> &Doc {
        &self.scratch
    }

    /// Suggestions made so far in this request, oldest first.
    pub fn proposals(&self) -> &[Proposal] {
        &self.proposals
    }

    /// Runs one tool. Errors are messages for the model.
    pub fn call(&mut self, name: &str, arguments: &str) -> Result<Value, String> {
        let call = Call::read(name, arguments, &WORD_TOOL_NAMES, word_definitions())?;
        match call.name {
            "get_outline" => {
                let _: NoArgs = call.args()?;
                Ok(self.outline(30))
            }
            "read_blocks" => self.read_blocks(call.args()?),
            "find" => self.find(call.args()?),
            "replace_text" => self.replace_text(call.args()?),
            "insert_paragraphs" => self.insert_paragraphs(call.args()?),
            "delete_blocks" => self.delete_blocks(call.args()?),
            "set_paragraph_style" => self.set_styles(call.args()?),
            "format_text" => self.format_texts(call.args()?),
            _ => Err(call.unknown(&WORD_TOOL_NAMES)),
        }
    }

    // -----------------------------------------------------------------------
    // Reading

    /// What the model is shown first: a small document whole, of a longer one
    /// the outline and the blocks around the selection. And the selection.
    pub(crate) fn first_view(&self, selected: Option<&WordSelection>) -> (FileView, Value) {
        let place = |shown: bool| selected.map_or(Value::Null, |s| self.selection(s, shown));
        if let Some(all) = self.whole() {
            return (FileView::Whole(all), place(true));
        }
        let mut outline = self.outline(12);
        let near = selected.and_then(|s| self.near(s));
        let mut all_shown = false;
        if let Some((blocks, all)) = near {
            outline["blocks_near_selection"] = blocks;
            all_shown = all;
        }
        (FileView::Outline(outline), place(all_shown))
    }

    /// Every block of a document that is small.
    fn whole(&self) -> Option<Value> {
        let doc = &self.scratch;
        let all = doc.blocks_in_order();
        if all.len() > SMALL_BLOCKS {
            return None;
        }
        let mut chars = 0;
        for p in all.iter().filter_map(|id| doc.paragraph(*id)) {
            chars += p.text.text.chars().take(SMALL_CHARS + 1).count();
            if chars > SMALL_CHARS {
                return None;
            }
        }
        let labels = doc.list_labels();
        let mut left = MAX_READ_CHARS;
        let block = |id: &BlockId| self.block_json(*id, &labels, &mut left, 0);
        let blocks: Vec<Value> = doc.body().iter().map(block).collect();
        Some(json!({"blocks": blocks, "paragraph_styles": self.style_names()}))
    }

    /// The blocks around the selection, and whether they hold all of it.
    fn near(&self, s: &WordSelection) -> Option<(Value, bool)> {
        let (_, list, first) = self.siblings(s.from.block).ok()?;
        let last = list[first..].iter().position(|b| *b == s.to.block);
        let end = first + last.unwrap_or(0) + 1;
        let start = first.saturating_sub(NEAR_BLOCKS);
        let shown = &list[start..list.len().min(end + NEAR_BLOCKS)];
        let labels = self.scratch.list_labels();
        let mut left = MAX_SELECTED_CHARS;
        let mut blocks = Vec::new();
        for id in shown.iter().take(MAX_NEAR_BLOCKS) {
            if left == 0 {
                break;
            }
            blocks.push(self.block_json(*id, &labels, &mut left, 0));
        }
        let all = last.is_some() && left > 0 && start + blocks.len() >= end;
        Some((Value::Array(blocks), all))
    }

    /// Headings, the first `start` blocks in short, the paragraph styles and
    /// counts.
    pub fn outline(&self, start: usize) -> Value {
        let doc = &self.scratch;
        let mut headings = Vec::new();
        let mut more_headings = 0usize;
        let mut words = 0;
        for id in doc.blocks_in_order() {
            let Some(p) = doc.paragraph(id) else { continue };
            words += p.text.text.split_whitespace().count();
            if let Some(level) = heading_level(doc, &p.format) {
                if headings.len() < MAX_HEADINGS {
                    headings.push(
                        json!({"id": id.0, "level": level, "text": short(&p.text.text, PREVIEW_CHARS)}),
                    );
                } else {
                    more_headings += 1;
                }
            }
        }
        let first: Vec<Value> = doc
            .body()
            .iter()
            .take(start)
            .map(|id| self.preview(*id))
            .collect();
        let mut out = Map::new();
        out.insert("blocks".into(), json!(doc.body().len()));
        out.insert("words".into(), json!(words));
        out.insert("headings".into(), json!(headings));
        if more_headings > 0 {
            out.insert("more_headings".into(), json!(more_headings));
        }
        out.insert("first_blocks".into(), json!(first));
        out.insert("paragraph_styles".into(), json!(self.style_names()));
        if !self.proposals.is_empty() {
            let labels: Vec<&str> = self.proposals.iter().map(|p| p.label.as_str()).collect();
            out.insert("proposed_in_this_request".into(), json!(labels));
            out.insert("note".into(), json!("Proposals are shown as if accepted and marked as proposed; the user has not accepted them yet."));
        }
        Value::Object(out)
    }

    fn style_names(&self) -> Vec<&str> {
        let styles = self.scratch.styles.values();
        let styles = styles.filter(|s| s.kind == StyleKind::Paragraph);
        styles.take(MAX_STYLES).map(|s| s.name.as_str()).collect()
    }

    fn preview(&self, id: BlockId) -> Value {
        let mut out = Map::new();
        out.insert("id".into(), json!(id.0));
        match self.scratch.block(id) {
            Some(Block::Paragraph(p)) => {
                out.insert("text".into(), json!(short(&p.text.text, PREVIEW_CHARS)));
            }
            Some(Block::Table(t)) => {
                out.insert(
                    "table".into(),
                    json!({"rows": t.rows.len(), "columns": t.grid.len()}),
                );
            }
            Some(Block::Opaque(o)) => {
                out.insert("object".into(), json!(o.kind));
            }
            None => {}
        }
        Value::Object(out)
    }

    /// The user's selection as data for the model.
    pub fn selection_json(&self, s: &WordSelection) -> Value {
        self.selection(s, false)
    }

    /// Without its text when that is whole paragraphs which are `shown`.
    fn selection(&self, s: &WordSelection, shown: bool) -> Value {
        let doc = &self.scratch;
        if s.from == s.to {
            return if doc.paragraph(s.from.block).is_some() {
                json!({"cursor_in_block": s.from.block.0})
            } else {
                Value::Null
            };
        }
        let order = doc.blocks_in_order();
        let index = |id| order.iter().position(|b| *b == id);
        let (Some(a), Some(b)) = (index(s.from.block), index(s.to.block)) else {
            return Value::Null;
        };
        let mut blocks = Vec::new();
        let mut text = String::new();
        let mut left = MAX_SELECTED_CHARS;
        for id in order.get(a..=b).unwrap_or_default() {
            let Some(p) = doc.paragraph(*id) else {
                continue;
            };
            let t = &p.text.text;
            let from = if *id == s.from.block {
                s.from.offset
            } else {
                0
            };
            let to = if *id == s.to.block {
                s.to.offset
            } else {
                t.len()
            };
            blocks.push(id.0);
            if left == 0 {
                continue;
            }
            if !text.is_empty() {
                text.push('\n');
            }
            for c in t.get(from..to).unwrap_or("").chars().take(left) {
                text.push(c);
                left -= 1;
            }
        }
        let count = blocks.len();
        blocks.truncate(MAX_READ_BLOCKS);
        let mut out = json!({"blocks": blocks});
        let end = doc.paragraph(s.to.block).map_or(0, |p| p.text.len());
        if !shown || s.from.offset > 0 || s.to.offset < end {
            out["text"] = json!(text);
        }
        if count > MAX_READ_BLOCKS {
            out["more_blocks"] = json!(count - MAX_READ_BLOCKS);
        }
        if left == 0 && !out["text"].is_null() {
            out["text_shortened"] = json!(true);
        }
        out
    }

    fn siblings(&self, id: BlockId) -> Result<(Container, &[BlockId], usize), String> {
        let doc = &self.scratch;
        let found = doc
            .parent(id)
            .and_then(|c| Some((c, doc.children(c)?, doc.index_of(id)?)));
        found.ok_or_else(|| no_block(id))
    }

    fn read_blocks(&self, args: ReadBlocksArgs) -> Result<Value, String> {
        let doc = &self.scratch;
        let list: Vec<BlockId> = match (&args.blocks, args.from) {
            (Some(_), Some(_)) => return Err("Give either blocks or from, not both.".into()),
            (Some(ids), None) => {
                check_count(ids.len(), MAX_READ_BLOCKS)?;
                let ids: Vec<BlockId> = ids.iter().map(|id| BlockId(*id)).collect();
                if let Some(id) = ids.iter().find(|id| doc.block(**id).is_none()) {
                    return Err(no_block(*id));
                }
                ids
            }
            (None, from) => {
                let count = args.count.unwrap_or(40).clamp(1, MAX_READ_BLOCKS);
                let (list, start) = match from {
                    Some(id) => {
                        let (_, list, i) = self.siblings(BlockId(id))?;
                        (list, i)
                    }
                    None => (doc.body(), 0),
                };
                list[start..list.len().min(start + count)].to_vec()
            }
        };
        let labels = doc.list_labels();
        let mut left = MAX_READ_CHARS;
        let mut blocks = Vec::new();
        let mut next = None;
        for id in &list {
            if left == 0 {
                next = Some(*id);
                break;
            }
            blocks.push(self.block_json(*id, &labels, &mut left, 0));
        }
        if next.is_none()
            && args.blocks.is_none()
            && let Some(last) = list.last()
        {
            let (_, all, i) = self.siblings(*last)?;
            next = all.get(i + 1).copied();
        }
        let mut out = json!({"blocks": blocks});
        if let Some(next) = next {
            out["next_block"] = json!(next.0);
            out["note"] = json!("There is more: call read_blocks with from set to next_block.");
        }
        Ok(out)
    }

    fn block_json(
        &self,
        id: BlockId,
        labels: &HashMap<BlockId, String>,
        left: &mut usize,
        depth: usize,
    ) -> Value {
        let doc = &self.scratch;
        let mut out = Map::new();
        out.insert("id".into(), json!(id.0));
        if self.touched.contains(&id) {
            out.insert("proposed".into(), json!(true));
        }
        match doc.block(id) {
            Some(Block::Paragraph(p)) => {
                if let Some(name) = style_name(doc, &p.format) {
                    out.insert("style".into(), json!(name));
                }
                if let Some(label) = labels.get(&id) {
                    out.insert("list_label".into(), json!(label));
                }
                let text = &p.text.text;
                let cut = text.char_indices().nth(*left).map(|(i, _)| i);
                out.insert("text".into(), json!(&text[..cut.unwrap_or(text.len())]));
                *left = left.saturating_sub(text.chars().count().max(1));
                if cut.is_some() {
                    out.insert("shortened".into(), json!("The rest of this paragraph is not shown. Use find in replace_text to change words in it."));
                }
                let formatted = formatted_parts(p);
                if !formatted.is_empty() {
                    out.insert("formatting".into(), json!(formatted));
                }
                if !p.text.objects.is_empty() {
                    let objects: Vec<Value> = p
                        .text
                        .objects
                        .iter()
                        .take(20)
                        .map(|o| match o {
                            Inline::Image(i) => {
                                json!({"picture": short(&i.description, PREVIEW_CHARS)})
                            }
                            Inline::Shape(s) => {
                                json!({"shape": s.form, "text": short(&s.description, PREVIEW_CHARS)})
                            }
                            Inline::Control(c) => {
                                json!({"object": "content control", "text": short(&c.text, PREVIEW_CHARS)})
                            }
                            Inline::Watermark(w) => {
                                json!({"object": "watermark", "text": short(&w.text, PREVIEW_CHARS)})
                            }
                            Inline::Opaque(o) => {
                                json!({"object": o.kind, "text": short(&o.text, PREVIEW_CHARS)})
                            }
                        })
                        .collect();
                    out.insert("objects_at_u_fffc".into(), json!(objects));
                }
            }
            Some(Block::Table(t)) => {
                let mut rows = Vec::new();
                let mut skipped = 0usize;
                for row in &t.rows {
                    if *left == 0 || depth > 3 {
                        skipped += 1;
                        continue;
                    }
                    let cells: Vec<Value> = row
                        .cells
                        .iter()
                        .map(|c| {
                            c.blocks
                                .iter()
                                .map(|b| self.block_json(*b, labels, left, depth + 1))
                                .collect()
                        })
                        .collect();
                    rows.push(Value::Array(cells));
                }
                out.insert("table_rows".into(), json!(rows));
                if skipped > 0 {
                    out.insert("rows_not_shown".into(), json!(skipped));
                }
            }
            Some(Block::Opaque(o)) => {
                out.insert("object".into(), json!(o.kind));
                let text = short(&o.text, (*left).min(500));
                if !text.is_empty() {
                    out.insert("text".into(), json!(text));
                }
            }
            None => {}
        }
        Value::Object(out)
    }

    fn find(&self, args: FindTextArgs) -> Result<Value, String> {
        let query = args.query.trim();
        if query.is_empty() {
            return Err("query is empty. Give the words to look for.".into());
        }
        let lower = query.to_lowercase();
        let mut matches = Vec::new();
        let mut total = 0usize;
        for id in self.scratch.blocks_in_order() {
            let Some(p) = self.scratch.paragraph(id) else {
                continue;
            };
            let text = &p.text.text;
            let count = if args.match_case {
                occurrences(text, query).len()
            } else {
                occurrences(&text.to_lowercase(), &lower).len()
            };
            if count == 0 {
                continue;
            }
            total += 1;
            if matches.len() < MAX_MATCHES {
                let mut m = json!({"id": id.0, "count": count, "text": short(text, 200)});
                if self.touched.contains(&id) {
                    m["proposed"] = json!(true);
                }
                matches.push(m);
            }
        }
        let mut out = json!({"matches": matches, "blocks_with_matches": total});
        if total > MAX_MATCHES {
            out["note"] = json!(format!(
                "Only the first {MAX_MATCHES} are listed. Search for more exact words."
            ));
        }
        Ok(out)
    }

    // -----------------------------------------------------------------------
    // Editing: each call becomes one suggestion

    fn propose(
        &mut self,
        label: String,
        ops: Vec<DocOp>,
        touched: Vec<BlockId>,
        details: Value,
    ) -> Result<Value, String> {
        let id = self
            .suggestions
            .propose(
                &mut self.scratch,
                label.clone(),
                self.author.clone(),
                ops.clone(),
            )
            .map_err(|error| match error {
                SuggestError::Failed { error, .. } => {
                    format!("The document does not allow this: {error}.")
                }
                other => other.to_string(),
            })?;
        let mut inverses = Vec::with_capacity(ops.len());
        for op in &ops {
            match self.scratch.apply(op) {
                Ok(inverse) => inverses.push(inverse),
                Err(error) => {
                    // Not expected: `propose` just applied the same operations.
                    for inverse in inverses.iter().rev() {
                        let _ = self.scratch.apply(inverse);
                    }
                    self.suggestions.reject(id);
                    return Err(format!("The document does not allow this: {error}."));
                }
            }
        }
        self.touched.extend(touched);
        self.proposals.push(Proposal {
            id,
            label: label.clone(),
        });
        Ok(proposed(id, &label, details))
    }

    fn paragraph(&self, id: u64) -> Result<(BlockId, &Paragraph), String> {
        let id = BlockId(id);
        match self.scratch.block(id) {
            Some(Block::Paragraph(p)) => Ok((id, p)),
            Some(Block::Table(_)) => Err(format!(
                "Block {} is a table. Its cells hold paragraphs with ids of their own: see read_blocks.",
                id.0
            )),
            Some(Block::Opaque(_)) => Err(format!(
                "Block {} is an object that cannot be edited.",
                id.0
            )),
            None => Err(no_block(id)),
        }
    }

    /// Runs `change` for each item of a list. What cannot be done is reported
    /// beside what was proposed; if nothing can, the call failed.
    fn each<T>(
        &mut self,
        list: Vec<T>,
        mut change: impl FnMut(&mut Self, T) -> Result<Value, String>,
    ) -> Result<Value, String> {
        check_count(list.len(), MAX_CHANGES)?;
        let mut done = Vec::new();
        let mut failed = Vec::new();
        for (i, item) in list.into_iter().enumerate() {
            match change(self, item) {
                Ok(v) => done.push(v),
                Err(why) => failed.push((i + 1, why)),
            }
        }
        listed(done, failed)
    }

    fn replace_text(&mut self, args: ReplaceTextArgs) -> Result<Value, String> {
        check_count(args.changes.len(), MAX_CHANGES)?;
        // Changes to the same paragraph are one suggestion.
        let mut groups: Vec<(u64, Vec<(usize, TextChange)>)> = Vec::new();
        for (i, change) in args.changes.into_iter().enumerate() {
            match groups.iter_mut().find(|(block, _)| *block == change.block) {
                Some((_, group)) => group.push((i + 1, change)),
                None => groups.push((change.block, vec![(i + 1, change)])),
            }
        }
        let mut done = Vec::new();
        let mut failed = Vec::new();
        for (block, changes) in groups {
            let first = changes[0].0;
            match self.change_paragraph(block, changes, &mut failed) {
                Ok(Some(v)) => done.push(v),
                Ok(None) => {}
                Err(why) => failed.push((first, why)),
            }
        }
        failed.sort_by_key(|(i, _)| *i);
        listed(done, failed)
    }

    /// Proposes the changes to one paragraph that can be made, and adds the
    /// others to `failed`.
    fn change_paragraph(
        &mut self,
        block: u64,
        changes: Vec<(usize, TextChange)>,
        failed: &mut Vec<(usize, String)>,
    ) -> Result<Option<Value>, String> {
        let (id, p) = self.paragraph(block)?;
        let old = short(&p.text.text, 40);
        let mut new = p.clone();
        let mut ops = Vec::new();
        for (i, change) in &changes {
            match edits_for(&new, change) {
                Ok(edits) => {
                    ops.extend(text_ops(id, &new, &edits));
                    new.text = apply_edits(&new.text, &edits);
                }
                Err(why) => failed.push((*i, why)),
            }
        }
        if ops.is_empty() {
            return Ok(None);
        }
        let label = if old.is_empty() {
            "Write text in an empty paragraph".to_owned()
        } else {
            format!("Change text in \u{201c}{old}\u{201d}")
        };
        let now = short(&new.text.text, SHOWN_CHARS);
        let details = json!({"block": id.0, "reads_now": now});
        self.propose(label, ops, vec![id], details).map(Some)
    }

    /// The paragraph style with this name or id.
    fn style_id(&self, name: &str) -> Result<(String, String), String> {
        let wanted = name.trim();
        let styles = || {
            self.scratch
                .styles
                .values()
                .filter(|s| s.kind == StyleKind::Paragraph)
        };
        let loose = plain(wanted);
        styles()
            .find(|s| s.name.eq_ignore_ascii_case(wanted))
            .or_else(|| styles().find(|s| s.id.eq_ignore_ascii_case(wanted)))
            .or_else(|| styles().find(|s| plain(&s.name) == loose))
            .map(|s| (s.id.clone(), s.name.clone()))
            .ok_or_else(|| {
                let names: Vec<&str> = styles().take(MAX_STYLES).map(|s| s.name.as_str()).collect();
                if names.is_empty() {
                    "This document defines no paragraph styles. Leave style out.".to_owned()
                } else {
                    format!(
                        "There is no paragraph style '{}'. The styles are: {}.",
                        short(wanted, 60),
                        names.join(", ")
                    )
                }
            })
    }

    fn insert_paragraphs(&mut self, args: InsertArgs) -> Result<Value, String> {
        let mut new: Vec<(String, Option<String>)> = Vec::new();
        for item in args.paragraphs {
            let (text, style) = match item {
                NewParagraph::Text(text) => (text, None),
                NewParagraph::Styled(StyledText { text, style }) => (text, style),
            };
            let style = match style {
                Some(name) => Some(self.style_id(&name)?.0),
                None => None,
            };
            let text = checked_text(&text)?;
            if text.contains(ed_model::doc::OBJECT) {
                return Err("New text cannot hold the object character U+FFFC.".into());
            }
            let lines: Vec<&str> = text.split('\n').collect();
            for line in &lines {
                if lines.len() == 1 || !line.trim().is_empty() {
                    new.push(((*line).to_owned(), style.clone()));
                }
            }
        }
        if new.is_empty() {
            return Err("paragraphs is empty. Give the text of at least one.".into());
        }
        check_count(new.len(), MAX_NEW_PARAGRAPHS)?;

        let (parent, after, neighbour) = match (args.after, args.before) {
            (Some(_), Some(_)) => return Err("Give either after or before, not both.".into()),
            (Some(id), None) => {
                let (parent, ..) = self.siblings(BlockId(id))?;
                (parent, Some(BlockId(id)), Some(BlockId(id)))
            }
            (None, Some(id)) => {
                let (parent, list, i) = self.siblings(BlockId(id))?;
                let after = i.checked_sub(1).map(|i| list[i]);
                (parent, after, Some(BlockId(id)))
            }
            (None, None) => {
                let last = self.scratch.body().last().copied();
                (Container::Body, last, last)
            }
        };
        let (para, chars) = self.look_beside(neighbour);
        // Ids of this proposal's own, clear of any the user makes meanwhile.
        let first = fresh_ids(self.scratch.new_block_id().0);
        let mut fragment = Fragment {
            top: Vec::new(),
            blocks: Vec::new(),
        };
        for (i, (text, style)) in new.iter().enumerate() {
            let id = BlockId(first + i as u64);
            let mut p = match style {
                Some(style) => Paragraph::new(
                    text,
                    ParaFormat {
                        style: Some(style.clone()),
                        ..ParaFormat::default()
                    },
                ),
                None => Paragraph::new(text, para.clone()),
            };
            if style.is_none() {
                for s in &mut p.text.spans {
                    s.format = chars.clone();
                }
            }
            fragment.top.push(id);
            fragment.blocks.push((id, Block::Paragraph(p)));
        }
        let ids = fragment.top.clone();
        let mut ops = vec![DocOp::InsertBlocks {
            parent,
            after,
            blocks: fragment,
        }];
        // A new document is one empty paragraph: the text takes its place.
        if let [only] = self.scratch.body()
            && parent == Container::Body
            && self
                .scratch
                .paragraph(*only)
                .is_some_and(|p| p.text.is_empty())
        {
            ops.push(DocOp::DeleteBlocks {
                first: *only,
                count: 1,
            });
        }
        let what = if new.len() == 1 {
            "a paragraph".to_owned()
        } else {
            format!("{} paragraphs", new.len())
        };
        let place = neighbour
            .and_then(|id| self.scratch.paragraph(id))
            .map(|p| short(&p.text.text, 30))
            .filter(|t| !t.is_empty());
        let label = match place {
            Some(t) if args.before.is_some() => format!("Insert {what} before \u{201c}{t}\u{201d}"),
            Some(t) => format!("Insert {what} after \u{201c}{t}\u{201d}"),
            None => format!("Insert {what}"),
        };
        let new_ids: Vec<u64> = ids.iter().map(|id| id.0).collect();
        self.propose(label, ops, ids, json!({"new_blocks": new_ids}))
    }

    /// The formatting a new paragraph beside `id` takes: that of body text
    /// there, or none after a heading.
    fn look_beside(&self, id: Option<BlockId>) -> (ParaFormat, CharFormat) {
        let doc = &self.scratch;
        let Some(p) = id.and_then(|id| doc.paragraph(id)) else {
            return Default::default();
        };
        if heading_level(doc, &p.format).is_some() {
            return Default::default();
        }
        let para = ParaFormat {
            origin: None,
            ..p.format.clone()
        };
        let Some(first) = p.text.spans.first().map(|s| &s.format) else {
            return (para, CharFormat::default());
        };
        // Typeface, size and colour belong to the text as a whole; bold and
        // the like to the words that have them.
        let chars = CharFormat {
            font: first.font.clone(),
            font_east_asia: first.font_east_asia.clone(),
            font_cs: first.font_cs.clone(),
            size: first.size,
            size_cs: first.size_cs,
            color: first.color.clone().filter(|_| first.link.is_none()),
            ..CharFormat::default()
        };
        (para, chars)
    }

    fn delete_blocks(&mut self, args: BlocksArgs) -> Result<Value, String> {
        check_count(args.blocks.len(), MAX_EDIT_BLOCKS)?;
        let mut chosen: Vec<BlockId> = Vec::new();
        for id in &args.blocks {
            let id = BlockId(*id);
            match self.scratch.block(id) {
                None => return Err(no_block(id)),
                Some(Block::Opaque(_)) => {
                    return Err(format!(
                        "Block {} is an object that cannot be deleted here.",
                        id.0
                    ));
                }
                Some(_) if chosen.contains(&id) => {}
                Some(_) => chosen.push(id),
            }
        }
        let set: HashSet<BlockId> = chosen.iter().copied().collect();
        // Neighbours go together, container by container.
        let mut groups: Vec<(Container, usize, BlockId, usize)> = Vec::new();
        let mut placed = Vec::new();
        for id in &chosen {
            let (parent, list, i) = self.siblings(*id)?;
            let keeps_one = list
                .iter()
                .any(|b| !set.contains(b) && self.scratch.paragraph(*b).is_some());
            if !keeps_one {
                let place = match parent {
                    Container::Body => {
                        "The document must keep at least one paragraph outside tables."
                    }
                    _ => "A table cell, header or footer must keep at least one paragraph.",
                };
                return Err(format!(
                    "{place} Leave one, and change its text with replace_text."
                ));
            }
            placed.push((parent, i, *id));
        }
        for (parent, i, id) in placed.iter().copied() {
            let before = placed.iter().any(|(p, j, _)| *p == parent && j + 1 == i);
            if !before {
                let count = (i..)
                    .take_while(|k| placed.iter().any(|(p, j, _)| *p == parent && j == k))
                    .count();
                groups.push((parent, i, id, count));
            }
        }
        let ops = groups
            .iter()
            .map(|(_, _, first, count)| DocOp::DeleteBlocks {
                first: *first,
                count: *count,
            })
            .collect();
        let label = match chosen.as_slice() {
            [one] => match self.scratch.paragraph(*one) {
                Some(p) if !p.text.text.trim().is_empty() => {
                    format!("Delete \u{201c}{}\u{201d}", short(&p.text.text, 40))
                }
                Some(_) => "Delete an empty paragraph".to_owned(),
                None => "Delete a table".to_owned(),
            },
            many => format!("Delete {} blocks", many.len()),
        };
        self.propose(label, ops, Vec::new(), json!({}))
    }

    fn set_styles(&mut self, args: StylesArgs) -> Result<Value, String> {
        self.each(args.changes, Self::set_style)
    }

    fn set_style(&mut self, args: StyleArgs) -> Result<Value, String> {
        let mut props = Vec::new();
        let mut what = Vec::new();
        if let Some(name) = &args.style {
            let (id, name) = self.style_id(name)?;
            props.push(ParaProp::Style(Some(id)));
            what.push(name);
        }
        if let Some(align) = args.align {
            props.push(ParaProp::Align(Some(match align {
                AlignArg::Left => Align::Left,
                AlignArg::Center => Align::Center,
                AlignArg::Right => Align::Right,
                AlignArg::Justify => Align::Justify,
            })));
            what.push(format!("{align:?}").to_lowercase());
        }
        if props.is_empty() {
            return Err("Give a style, an align, or both.".into());
        }
        let ids = self.paragraph_ids(&args.blocks)?;
        let ops: Vec<DocOp> = ids
            .iter()
            .filter(|id| {
                self.scratch.paragraph(**id).is_some_and(|p| {
                    let mut new = p.format.clone();
                    props.iter().for_each(|prop| new.apply(prop));
                    new != p.format
                })
            })
            .map(|id| DocOp::FormatParagraph {
                block: *id,
                props: props.clone(),
            })
            .collect();
        if ops.is_empty() {
            return Err("These paragraphs already look so. Nothing was proposed.".into());
        }
        let label = format!("Set {} to {}", self.which(&ids), what.join(", "));
        self.propose(label, ops, ids, json!({}))
    }

    fn paragraph_ids(&self, blocks: &[u64]) -> Result<Vec<BlockId>, String> {
        check_count(blocks.len(), MAX_EDIT_BLOCKS)?;
        let mut ids: Vec<BlockId> = Vec::new();
        for id in blocks {
            let (id, _) = self.paragraph(*id)?;
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        Ok(ids)
    }

    fn which(&self, ids: &[BlockId]) -> String {
        match ids {
            [one] => match self.scratch.paragraph(*one) {
                Some(p) if !p.text.text.trim().is_empty() => {
                    format!("\u{201c}{}\u{201d}", short(&p.text.text, 40))
                }
                _ => "a paragraph".to_owned(),
            },
            many => format!("{} paragraphs", many.len()),
        }
    }

    fn format_texts(&mut self, args: FormatTextsArgs) -> Result<Value, String> {
        self.each(args.changes, Self::format_text)
    }

    fn format_text(&mut self, args: FormatTextArgs) -> Result<Value, String> {
        let (props, what) = args.props()?;
        let ids = self.paragraph_ids(&args.blocks)?;
        let mut ops = Vec::new();
        let mut found = 0;
        for id in &ids {
            let Some(p) = self.scratch.paragraph(*id) else {
                continue;
            };
            let ranges = match &args.find {
                Some(find) => occurrences(&p.text.text, find),
                None if p.text.is_empty() => Vec::new(),
                None => std::iter::once(0..p.text.len()).collect(),
            };
            found += ranges.len();
            ops.extend(ranges.into_iter().map(|r| DocOp::FormatText {
                at: Pos::new(*id, r.start),
                len: r.len(),
                props: props.clone(),
            }));
        }
        if found == 0 {
            return Err(match &args.find {
                Some(find) => format!(
                    "\u{201c}{}\u{201d} was not found in these paragraphs. Copy the words exactly.",
                    short(find, 60)
                ),
                None => "These paragraphs have no text to format.".to_owned(),
            });
        }
        let on = match &args.find {
            Some(find) => format!("\u{201c}{}\u{201d}", short(find, 40)),
            None => self.which(&ids),
        };
        let label = format!("Format {on}: {}", what.join(", "));
        self.propose(label, ops, ids, json!({"places": found}))
    }
}

impl ToolExecutor for WordTools<'_> {
    fn execute(&mut self, call: &ToolCall) -> Result<String, String> {
        self.call(&call.function.name, &call.function.arguments)
            .map(|v| v.to_string())
    }
}

fn proposed(id: SuggestionId, label: &str, details: Value) -> Value {
    let mut out = json!({
        "proposed": label,
        "suggestion": id.0,
        "status": NOT_ACCEPTED,
    });
    if let (Value::Object(out), Value::Object(details)) = (&mut out, details) {
        out.extend(details);
    }
    out
}

/// The answer of a call with a list of changes: `done` as single changes
/// answer, and what failed with its place in the list, from 1.
pub(crate) fn listed(mut done: Vec<Value>, failed: Vec<(usize, String)>) -> Result<Value, String> {
    let why = |(i, why): &(usize, String)| format!("Change {i}: {why}");
    match (done.len(), failed.as_slice()) {
        (0, [(_, only)]) => return Err(only.clone()),
        (0, all) => return Err(all.iter().map(why).collect::<Vec<_>>().join("\n")),
        (1, []) => return Ok(done.remove(0)),
        _ => {}
    }
    let mut out = json!({});
    for one in done.iter_mut().filter_map(Value::as_object_mut) {
        // Said once for all.
        if let Some(status) = one.remove("status") {
            out["status"] = status;
        }
    }
    out["suggestions"] = Value::Array(done);
    if !failed.is_empty() {
        out["not_done"] = failed.iter().map(why).collect();
        out["note"] = json!("The other changes were proposed. Send only those not done again.");
    }
    Ok(out)
}

/// The edits one change makes to a paragraph; at least one.
fn edits_for(p: &Paragraph, change: &TextChange) -> Result<Vec<TextEdit>, String> {
    let new = checked_text(&change.text)?;
    let old = &p.text.text;
    let edits = match &change.find {
        Some(find) => replace_found(old, find, &new, change.all)?,
        None => {
            if old.chars().nth(MAX_READ_CHARS).is_some() {
                return Err("This paragraph is too long to replace whole. Use find to change some words in it.".into());
            }
            rewrite(old, &new)?
        }
    };
    let breaks = |t: &str| t.matches('\n').count();
    let found = change.find.as_deref().unwrap_or(old);
    if breaks(&new) > breaks(found) {
        return Err("text is one paragraph and cannot hold new line breaks. Add paragraphs with insert_paragraphs.".into());
    }
    if edits.is_empty() {
        return Err("The paragraph already reads so. Nothing was proposed.".into());
    }
    Ok(edits)
}

/// The operations for `edits`, last first so earlier positions stay valid.
fn text_ops(id: BlockId, p: &Paragraph, edits: &[TextEdit]) -> Vec<DocOp> {
    let mut ops = Vec::new();
    for e in edits.iter().rev() {
        let at = Pos::new(id, e.range.start);
        if !e.range.is_empty() {
            ops.push(DocOp::DeleteText {
                at,
                len: e.range.len(),
            });
        }
        if !e.text.is_empty() {
            ops.push(DocOp::insert_text(
                at,
                &e.text,
                format_for(&p.text, &e.range),
            ));
        }
    }
    ops
}

fn no_block(id: BlockId) -> String {
    format!(
        "There is no block with id {}. Use ids from get_outline, find or read_blocks.",
        id.0
    )
}

fn check_count(n: usize, max: usize) -> Result<(), String> {
    match n {
        0 => Err("The list is empty. Give at least one.".into()),
        n if n > max => Err(format!("{n} is too many for one call. Give at most {max}.")),
        _ => Ok(()),
    }
}

/// 0 for a title, 1 to 9 for headings, from the style and those it is
/// based on.
fn heading_level(doc: &Doc, format: &ParaFormat) -> Option<u8> {
    let chain = doc.style_chain(format.style.as_deref()?);
    chain.iter().rev().find_map(|s| {
        let name = s.name.trim().to_ascii_lowercase();
        if name == "title" {
            return Some(0);
        }
        let level: u8 = name.strip_prefix("heading ")?.trim().parse().ok()?;
        (1..=9).contains(&level).then_some(level)
    })
}

/// The paragraph's style name, unless it is the default one.
fn style_name<'d>(doc: &'d Doc, format: &ParaFormat) -> Option<&'d str> {
    let style = doc.styles.get(format.style.as_deref()?)?;
    (!style.is_default).then_some(style.name.as_str())
}

/// Parts of a paragraph with formatting of their own, for the model.
fn formatted_parts(p: &Paragraph) -> Vec<Value> {
    let mut out = Vec::new();
    let mut at = 0;
    for s in &p.text.spans {
        let text = &p.text.text[at..at + s.len];
        at += s.len;
        let f = &s.format;
        let mut v = Map::new();
        let mut flag = |name: &str, on: bool| {
            if on {
                v.insert(name.into(), json!(true));
            }
        };
        flag("bold", f.bold == Some(true) || f.bold_cs == Some(true));
        flag(
            "italic",
            f.italic == Some(true) || f.italic_cs == Some(true),
        );
        flag(
            "underline",
            f.underline.as_ref().is_some_and(|u| *u != Underline::None),
        );
        flag("strike", f.strike == Some(true));
        if let Some(url) = f.link.as_ref().and_then(|l| l.url.as_deref()) {
            v.insert("link".into(), json!(short(url, 200)));
        }
        if !v.is_empty() && !text.trim().is_empty() && out.len() < 20 {
            v.insert("text".into(), json!(short(text, PREVIEW_CHARS)));
            out.push(Value::Object(v));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Arguments and schemas

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadBlocksArgs {
    from: Option<u64>,
    count: Option<usize>,
    blocks: Option<Vec<u64>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FindTextArgs {
    pub query: String,
    #[serde(default)]
    pub match_case: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplaceTextArgs {
    changes: Vec<TextChange>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TextChange {
    block: u64,
    text: String,
    find: Option<String>,
    #[serde(default)]
    all: bool,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum NewParagraph {
    Text(String),
    Styled(StyledText),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StyledText {
    text: String,
    style: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InsertArgs {
    paragraphs: Vec<NewParagraph>,
    after: Option<u64>,
    before: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BlocksArgs {
    blocks: Vec<u64>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum AlignArg {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StylesArgs {
    changes: Vec<StyleArgs>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FormatTextsArgs {
    changes: Vec<FormatTextArgs>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StyleArgs {
    blocks: Vec<u64>,
    style: Option<String>,
    align: Option<AlignArg>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FormatTextArgs {
    blocks: Vec<u64>,
    find: Option<String>,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
    size: Option<f64>,
    font: Option<String>,
    color: Option<String>,
    highlight: Option<String>,
}

impl FormatTextArgs {
    /// The properties to set and what they are in words.
    fn props(&self) -> Result<(Vec<CharProp>, Vec<String>), String> {
        let mut props = Vec::new();
        let mut what = Vec::new();
        let mut say = |on: bool, name: &str| {
            what.push(if on {
                name.to_owned()
            } else {
                format!("not {name}")
            });
        };
        if let Some(v) = self.bold {
            // The second of each pair is for scripts such as Devanagari.
            props.extend([CharProp::Bold(Some(v)), CharProp::BoldCs(Some(v))]);
            say(v, "bold");
        }
        if let Some(v) = self.italic {
            props.extend([CharProp::Italic(Some(v)), CharProp::ItalicCs(Some(v))]);
            say(v, "italic");
        }
        if let Some(v) = self.underline {
            let line = if v {
                Underline::Single
            } else {
                Underline::None
            };
            props.push(CharProp::Underline(Some(line)));
            say(v, "underlined");
        }
        if let Some(v) = self.strike {
            props.push(CharProp::Strike(Some(v)));
            say(v, "struck through");
        }
        if let Some(points) = self.size {
            if !(1.0..=1638.0).contains(&points) {
                return Err("size is in points, from 1 to 1638.".into());
            }
            let half = (points * 2.0).round() as u32;
            props.extend([CharProp::Size(Some(half)), CharProp::SizeCs(Some(half))]);
            what.push(format!("{} pt", f64::from(half) / 2.0));
        }
        if let Some(name) = &self.font {
            let name = name.trim();
            if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
                return Err("font must be a font name, such as Calibri.".into());
            }
            let font = Some(FontRef::Name(name.to_owned()));
            props.push(CharProp::Font(font));
            what.push(name.to_owned());
        }
        if let Some(text) = &self.color {
            let rgb = parse_color(text)?;
            props.push(CharProp::Color(Some(rgb.map_or(Color::Auto, Color::Rgb))));
            what.push(rgb.map_or("automatic colour".into(), |c| format!("colour #{c:06X}")));
        }
        if let Some(name) = &self.highlight {
            let h = highlight(name)?;
            props.push(CharProp::Highlight(Some(h)));
            what.push(if h == Highlight::None {
                "no highlight".into()
            } else {
                format!("{} highlight", name.trim().to_lowercase())
            });
        }
        if props.is_empty() {
            return Err("Give at least one property to change, such as bold.".into());
        }
        Ok((props, what))
    }
}

const HIGHLIGHTS: [(&str, Highlight); 8] = [
    ("none", Highlight::None),
    ("yellow", Highlight::Yellow),
    ("green", Highlight::Green),
    ("cyan", Highlight::Cyan),
    ("magenta", Highlight::Magenta),
    ("red", Highlight::Red),
    ("blue", Highlight::Blue),
    ("gray", Highlight::LightGray),
];

fn highlight(name: &str) -> Result<Highlight, String> {
    HIGHLIGHTS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name.trim()))
        .map(|(_, h)| *h)
        .ok_or_else(|| {
            let names: Vec<&str> = HIGHLIGHTS.iter().map(|(n, _)| *n).collect();
            format!("highlight must be one of {}.", names.join(", "))
        })
}

/// The tool definitions sent with every request about a document.
pub fn word_definitions() -> Vec<ToolDefinition> {
    let edit = " Only proposes the change: the user reviews it and accepts or rejects it.";
    let id = |what: &str| json!({"type": "integer", "description": what});
    let ids = json!({"type": "array", "items": {"type": "integer"}, "minItems": 1, "maxItems": MAX_EDIT_BLOCKS, "description": "Block ids."});
    let flag = json!({"type": "boolean"});
    let highlights: Vec<&str> = HIGHLIGHTS.iter().map(|(n, _)| *n).collect();
    vec![
        ToolDefinition::function(
            "get_outline",
            "Outline of the document: headings with their block ids, the first blocks in short, paragraph styles and counts.",
            object(json!({}), &[]),
        ),
        ToolDefinition::function(
            "read_blocks",
            format!(
                "Read paragraphs and tables with their ids, styles and full text, at most {MAX_READ_CHARS} characters at a time. Paragraphs in table cells have ids too."
            ),
            object(
                json!({
                    "from": id("Id of the first block to read. Default: the start of the document."),
                    "count": {"type": "integer", "minimum": 1, "maximum": MAX_READ_BLOCKS, "description": "How many blocks. Default 40."},
                    "blocks": {"type": "array", "items": {"type": "integer"}, "description": "Read exactly these blocks instead."},
                }),
                &[],
            ),
        ),
        ToolDefinition::function(
            "find",
            format!(
                "Find paragraphs that contain some text. Lists at most {MAX_MATCHES}, with their ids."
            ),
            object(
                json!({
                    "query": {"type": "string", "description": "Text to look for."},
                    "match_case": {"type": "boolean", "description": "Default false."},
                }),
                &["query"],
            ),
        ),
        ToolDefinition::function(
            "replace_text",
            format!(
                "Change the text of paragraphs: all changes in one call. Without find, text becomes the whole paragraph; with find, only those words are replaced. Words that stay the same keep their formatting.{edit}"
            ),
            changes(
                json!({
                    "block": id("Id of the paragraph."),
                    "text": {"type": "string", "description": "The new text, on one line. Plain text, no Markdown."},
                    "find": {"type": "string", "description": "The exact words to replace. They must occur once, unless all is true."},
                    "all": {"type": "boolean", "description": "Replace every occurrence of find. Default false."},
                }),
                &["block", "text"],
            ),
        ),
        ToolDefinition::function(
            "insert_paragraphs",
            format!(
                "Insert new paragraphs, each with its style, after or before a block, or at the end of the document. All that go to one place in one call. Without a style they look like the text beside them. For lists use a list style such as List Bullet, if the document has one.{edit}"
            ),
            object(
                json!({
                    "paragraphs": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": MAX_NEW_PARAGRAPHS,
                        "items": {
                            "type": "object",
                            "properties": {
                                "text": {"type": "string", "description": "Plain text, no Markdown."},
                                "style": {"type": "string", "description": "Name of a paragraph style from the outline, such as heading 1."},
                            },
                            "required": ["text"],
                            "additionalProperties": false,
                        },
                    },
                    "after": id("Insert after this block."),
                    "before": id("Insert before this block instead."),
                }),
                &["paragraphs"],
            ),
        ),
        ToolDefinition::function(
            "delete_blocks",
            format!("Delete paragraphs or tables.{edit}"),
            object(json!({"blocks": ids}), &["blocks"]),
        ),
        ToolDefinition::function(
            "set_paragraph_style",
            format!(
                "Give paragraphs a style, such as heading 1, an alignment, or both. One entry for each look, all in one call.{edit}"
            ),
            changes(
                json!({
                    "blocks": ids,
                    "style": {"type": "string", "description": "Name of a paragraph style from the outline."},
                    "align": {"type": "string", "enum": ["left", "center", "right", "justify"]},
                }),
                &["blocks"],
            ),
        ),
        ToolDefinition::function(
            "format_text",
            format!(
                "Format the characters of whole paragraphs, or only of some words in them, all in one call. Prefer set_paragraph_style for headings.{edit}"
            ),
            changes(
                json!({
                    "blocks": ids,
                    "find": {"type": "string", "description": "Format only these exact words, wherever they occur in the blocks. Default: all text."},
                    "bold": flag,
                    "italic": flag,
                    "underline": flag,
                    "strike": flag,
                    "size": {"type": "number", "description": "In points."},
                    "font": {"type": "string"},
                    "color": {"type": "string", "description": "#RRGGBB, or none for automatic."},
                    "highlight": {"type": "string", "enum": highlights},
                }),
                &["blocks"],
            ),
        ),
    ]
}

/// The schema of a call that takes a list of changes with these fields.
pub(crate) fn changes(fields: Value, required: &[&str]) -> Value {
    let list = json!({
        "type": "array",
        "minItems": 1,
        "maxItems": MAX_CHANGES,
        "items": object(fields, required),
    });
    object(json!({"changes": list}), &["changes"])
}
