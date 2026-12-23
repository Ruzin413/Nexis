//! From HTML to [`Content`].

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use ed_model::doc::{
    CharFormat, Color, FontRef, Image, Inline, LINE_BREAK, LabelEnd, Level, ListPreset, Media,
    NumFormat, PAGE_BREAK, ParaFormat, Paragraph, allowed_char,
};

use crate::content::{
    Block, Cell, Content, ListItem, MAX_CELLS, MAX_DEPTH, Para, Row, Table, Value,
};
use crate::css::{self, Declarations, Sheet, length};
use crate::look::{Look, Own, Side, align, twips};
use crate::tokens::{Tag, Token, Tokens};

/// Elements inside each other; deeper ones say nothing about the look.
const MAX_OPEN: usize = 400;
const MAX_COLUMNS: usize = 16_384;
const MAX_ROWS: usize = 1_048_576;
/// Of text and blocks together, so that no text can fill the memory.
const MAX_PARAS: usize = 1_000_000;

/// Gives the bytes of a picture by its address, or `None`. Whoever calls
/// decides which addresses may be read; `data:` is read here.
pub type Pictures<'p> = &'p mut dyn FnMut(&str) -> Option<Vec<u8>>;

pub fn read(html: &str, pictures: Pictures<'_>) -> Content {
    let mut reader = Reader {
        sheet: Sheet::default(),
        open: Vec::new(),
        flows: vec![Flow::default()],
        tables: Vec::new(),
        lists: Vec::new(),
        named: HashMap::new(),
        out: Content::default(),
        sources: HashMap::new(),
        pictures,
        hidden: None,
        unseen: 0,
        cells: 0,
        paras: 0,
        word: false,
        pre: false,
        open_end: false,
    };
    for token in Tokens::new(html) {
        reader.token(token);
    }
    reader.finish()
}

/// What starts a new line.
const BLOCKS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "body",
    "center",
    "dd",
    "details",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "html",
    "legend",
    "li",
    "listing",
    "main",
    "menu",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "summary",
    "ul",
    "caption",
];
const EMPTY: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];
/// What copied text has no use for, with all in it.
const SKIPPED: &[&str] = &[
    "applet",
    "audio",
    "button",
    "canvas",
    "datalist",
    "head-only",
    "iframe",
    "map",
    "math",
    "noscript",
    "object",
    "select",
    "svg",
    "textarea",
    "video",
];

struct Open {
    name: String,
    look: Look,
    block: Option<Rc<BlockLook>>,
    /// For `ol` and `ul`: whether they opened a level of a list.
    lists: bool,
}

/// What a paragraph gets from the block it is in.
#[derive(Clone, Default)]
struct BlockLook {
    style: Option<String>,
    format: ParaFormat,
    /// The number or bullet for the first paragraph of the block.
    list: Option<ListItem>,
    /// Whether `li` gave its mark to a paragraph already.
    used: std::cell::Cell<bool>,
}

/// The text of the page, or of one cell.
#[derive(Default)]
struct Flow {
    blocks: Vec<Block>,
    para: Option<Para>,
    /// A blank that counts once text follows it, and how it looks.
    space: Option<Rc<CharFormat>>,
    /// How many elements were open where it began.
    floor: usize,
}

struct TableReader {
    table: Table,
    /// For each column how many rows below a cell still covers.
    covered: Vec<u32>,
    column: usize,
    row: Option<Row>,
    cell: Option<Cell>,
    /// How many elements were open outside of it.
    floor: usize,
    padding: Option<f32>,
    /// From `border=1`.
    line: Option<Side>,
    in_head: bool,
}

struct ListLevel {
    list: usize,
    level: u8,
}

struct Reader<'a, 'p> {
    sheet: Sheet<'a>,
    open: Vec<Open>,
    flows: Vec<Flow>,
    tables: Vec<TableReader>,
    /// The `ol` and `ul` around.
    lists: Vec<ListLevel>,
    /// Word's lists by their names, `l0 lfo1`.
    named: HashMap<String, usize>,
    out: Content,
    /// The names of pictures by their addresses.
    sources: HashMap<String, Option<String>>,
    pictures: Pictures<'p>,
    /// Nothing is read until fewer elements than this are open.
    hidden: Option<usize>,
    /// Conditions around that hide what is in them.
    unseen: usize,
    cells: usize,
    paras: usize,
    /// Written by Word.
    word: bool,
    /// `<pre>` was the last thing read.
    pre: bool,
    open_end: bool,
}

impl<'a> Reader<'a, '_> {
    fn token(&mut self, token: Token<'a>) {
        let after_pre = std::mem::take(&mut self.pre);
        match token {
            Token::Sheet(css) => self.sheet.read(css),
            Token::Condition("") => self.unseen = self.unseen.saturating_sub(1),
            // Rows that only say how wide the columns are.
            Token::Condition(c) if self.unseen > 0 || c.contains("isaligned") => self.unseen += 1,
            Token::Condition(_) | _ if self.unseen > 0 => {}
            Token::Condition(_) => {}
            Token::Fragment(true) => {}
            Token::Fragment(false) => {
                // Copied up to the middle of a line.
                let block = |o: &Open| o.block.is_some() && !is_wrapper(&o.name);
                let flow = self.flow();
                let inline = flow.para.is_some() && !self.open.iter().any(block);
                self.open_end = inline || (self.word && self.open.iter().any(block));
            }
            Token::Text(text) => {
                // A line end that is only there to begin the text below.
                let mut text: &str = &text;
                if after_pre {
                    let rest = text
                        .strip_prefix("\r\n")
                        .or_else(|| text.strip_prefix('\n'));
                    text = rest.unwrap_or(text);
                }
                if self.hidden.is_none() {
                    self.text(text);
                }
            }
            Token::Start(tag) => {
                self.pre = tag.name == "pre";
                self.start(tag);
            }
            Token::End(name) => self.end(&name),
        }
    }

    fn flow(&mut self) -> &mut Flow {
        // The one of the page stays to the end.
        self.flows.last_mut().expect("the page is a flow")
    }

    fn look(&self) -> Look {
        self.open.last().map(|o| o.look.clone()).unwrap_or_default()
    }

    // ---- Text ----

    fn text(&mut self, text: &str) {
        let blank = |c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}');
        if self.flow().para.is_none() && text.chars().all(blank) {
            return;
        }
        let look = match self.open.last() {
            Some(o) => o.look.clone(),
            None => Look::default(),
        };
        let mut run = String::with_capacity(text.len());
        let mut last_return = false;
        for c in text.chars() {
            let after_return = std::mem::replace(&mut last_return, c == '\r');
            let c = match c {
                '\u{a0}' if look.blanks => ' ',
                '\r' | '\n' if look.pre => {
                    if c == '\n' && after_return {
                        continue;
                    }
                    LINE_BREAK
                }
                c if look.pre || look.blanks || !blank(c) => c,
                _ => {
                    if !run.is_empty() {
                        self.push(&std::mem::take(&mut run), &look.chars);
                    }
                    let flow = self.flow();
                    let text = flow.para.as_ref().map(|p| &p.text.text.text);
                    // None at the start of a line, and one of several.
                    if text.is_some_and(|t| !t.is_empty() && !t.ends_with([LINE_BREAK, ' ', '\t']))
                    {
                        flow.space.get_or_insert_with(|| look.chars.clone());
                    }
                    continue;
                }
            };
            // The marks of text direction and of no width do no harm.
            if !allowed_char(c) || c == ed_model::doc::OBJECT {
                continue;
            }
            match look.upper {
                true => run.extend(c.to_uppercase()),
                false => run.push(c),
            }
        }
        if !run.is_empty() {
            self.push(&run, &look.chars);
        }
    }

    fn push(&mut self, text: &str, format: &Rc<CharFormat>) {
        self.begin();
        let flow = self.flow();
        let space = flow.space.take();
        if let Some(p) = &mut flow.para {
            if let Some(f) = space {
                p.text.text.push_str(" ", (*f).clone());
            }
            p.text.text.push_str(text, (**format).clone());
        }
    }

    /// Makes sure that there is a paragraph.
    fn begin(&mut self) {
        if self.flow().para.is_some() {
            return;
        }
        let floor = self.flow().floor;
        let inside = self.open.get(floor..).unwrap_or_default();
        let block = inside.iter().rev().find_map(|o| o.block.clone());
        // The mark of a list belongs to the first paragraph in its element.
        let item = inside.iter().rev().filter_map(|o| o.block.as_ref());
        let item = item.take_while(|b| b.list.is_some() || b.style.is_none());
        let item = item.into_iter().find(|b| b.list.is_some()).cloned();
        let mut para = Para::default();
        if let Some(b) = block {
            para.style = b.style.clone();
            para.text.format = b.format.clone();
        }
        if let Some(b) = item
            && let Some(l) = b.list
        {
            if b.used.replace(true) {
                let level = self
                    .out
                    .lists
                    .get(l.list)
                    .and_then(|d| d.get(l.level as usize));
                let left = level.and_then(|l| l.para.indent_left);
                para.text.format.indent_left = para.text.format.indent_left.or(left);
            } else {
                para.list = Some(l);
            }
        }
        let flow = self.flow();
        flow.space = None;
        flow.para = Some(para);
    }

    fn end_para(&mut self) {
        let flow = self.flow();
        flow.space = None;
        let Some(mut p) = flow.para.take() else {
            return;
        };
        let text = &mut p.text.text;
        // The last break only ends the line that the block ends anyway.
        if text.text.ends_with(LINE_BREAK) {
            *text = text.slice(0..text.len() - 1);
        }
        if text.text.chars().all(|c| c == '\u{a0}') {
            *text = Default::default();
        }
        if self.paras < MAX_PARAS {
            self.paras += 1;
            self.flow().blocks.push(Block::Para(p));
        }
    }

    // ---- Elements ----

    fn start(&mut self, tag: Tag<'a>) {
        let name = tag.name.as_str();
        if self.hidden.is_some() || self.unseen > 0 {
            if !EMPTY.contains(&name) && !tag.closed && self.open.len() < 2 * MAX_OPEN {
                self.open.push(Open {
                    name: tag.name,
                    look: Look::default(),
                    block: None,
                    lists: false,
                });
            }
            return;
        }
        if name == "meta" {
            let content = tag.attr("content").unwrap_or_default();
            self.word |= content.starts_with("Microsoft Word") || content == "Word.Document";
            return;
        }
        let deep = self.tables.len() >= MAX_DEPTH || self.cells >= MAX_CELLS;
        match name {
            "table" if deep => return,
            "table" => {
                self.close("p");
                self.end_para();
            }
            "tr" | "tbody" | "thead" | "tfoot" => {
                if self.tables.is_empty() {
                    return;
                }
                self.end_row();
            }
            "td" | "th" => {
                if self.tables.is_empty() || self.cells >= MAX_CELLS {
                    return;
                }
                self.end_cell();
            }
            "li" => self.close_item(&["li"], &["ol", "ul", "menu", "dir"]),
            "dt" | "dd" => self.close_item(&["dt", "dd"], &["dl"]),
            _ => {}
        }
        let is_block = BLOCKS.contains(&name);
        if is_block {
            self.close("p");
            self.end_para();
        }

        let (look, own) = self.style(&tag);
        let empty = EMPTY.contains(&name) || tag.closed;
        // A bullet or number that Word wrote for programs without lists.
        let ignored = own
            .list
            .as_deref()
            .is_some_and(|l| l.eq_ignore_ascii_case("ignore"));
        if own.hidden || ignored || SKIPPED.contains(&name) {
            if !empty {
                self.hidden = Some(self.open.len());
                self.push_open(tag.name, look, None, false);
            }
            return;
        }
        match name {
            "br" => return self.line_break(&tag, &own, &look),
            "img" => return self.picture(&tag, &own, &look),
            "hr" => return self.rule(),
            "col" => return self.column(&tag, &own),
            "input" => {
                if tag
                    .attr("type")
                    .is_some_and(|t| t.eq_ignore_ascii_case("checkbox"))
                {
                    let on = tag.attr("checked").is_some();
                    self.push(if on { "☑ " } else { "☐ " }, &look.chars);
                }
                return;
            }
            "table" => return self.start_table(tag, look, &own),
            "tr" => self.start_row(&own, &tag),
            "thead" => {
                if let Some(t) = self.tables.last_mut() {
                    t.in_head = true;
                }
            }
            "td" | "th" => return self.start_cell(tag, look, own),
            _ => {}
        }
        if own.tab_count > 0 {
            self.push(&"\t".repeat(own.tab_count as usize), &look.chars);
            self.hidden = Some(self.open.len());
            return self.push_open(tag.name, look, None, false);
        }
        if empty {
            return;
        }
        let mut lists = false;
        let mut block = None;
        if matches!(name, "ol" | "ul" | "menu" | "dir") {
            lists = self.start_list(&tag, &look);
        } else if is_block && !is_wrapper(name) {
            block = Some(Rc::new(self.block_look(&tag, &look, &own)));
        }
        self.push_open(tag.name, look, block, lists);
    }

    fn push_open(&mut self, name: String, look: Look, block: Option<Rc<BlockLook>>, lists: bool) {
        let table = matches!(name.as_str(), "table" | "tr" | "td" | "th");
        if self.open.len() < MAX_OPEN || table || lists {
            self.open.push(Open {
                name,
                look,
                block,
                lists,
            });
        } else if self.hidden == Some(self.open.len()) {
            self.hidden = None;
        }
    }

    fn end(&mut self, name: &str) {
        if self.unseen == 0 && self.hidden.is_none() {
            match name {
                "table" => return self.end_table(),
                "tr" | "tbody" | "thead" | "tfoot" => {
                    self.end_row();
                    if let Some(t) = self.tables.last_mut().filter(|_| name == "thead") {
                        t.in_head = false;
                    }
                    return self.close(name);
                }
                "td" | "th" => return self.end_cell(),
                _ => {}
            }
        }
        self.close(name);
    }

    /// Ends the innermost `name` and all in it, but none outside of the
    /// cell that is read.
    fn close(&mut self, name: &str) {
        let floor = self.flows.last().map_or(0, |f| f.floor);
        let inside = self.open.get(floor..).unwrap_or_default();
        if let Some(i) = inside.iter().rposition(|o| o.name == name) {
            self.close_to(floor + i);
        }
    }

    /// Ends the last item of the list that a new one is in.
    fn close_item(&mut self, items: &[&str], lists: &[&str]) {
        let floor = self.flow().floor;
        let inside = self.open.get(floor..).unwrap_or_default();
        let at = inside
            .iter()
            .rposition(|o| items.contains(&o.name.as_str()) || lists.contains(&o.name.as_str()));
        if let Some(i) = at.filter(|i| items.contains(&inside[*i].name.as_str())) {
            self.close_to(floor + i);
        }
    }

    fn close_to(&mut self, len: usize) {
        while self.open.len() > len {
            let Some(o) = self.open.pop() else { return };
            if o.lists {
                self.lists.pop();
            }
            if o.block.is_some() || BLOCKS.contains(&o.name.as_str()) {
                self.end_para();
            }
        }
        if self.hidden.is_some_and(|h| h >= self.open.len()) {
            self.hidden = None;
        }
    }

    /// The look that the element gives to what is in it, and its own.
    fn style(&self, tag: &Tag<'a>) -> (Look, Own) {
        let mut look = self.look();
        let mut own = Own::default();
        let around = look.size();
        let cell = matches!(tag.name.as_str(), "td" | "th" | "tr" | "table" | "col");
        look.tag(tag);
        let class = tag.attr("class").unwrap_or_default();
        for (name, value) in self.sheet.of(&tag.name, class) {
            look.set(&mut own, name, value, around, cell);
        }
        if let Some(style) = tag.attr("style") {
            for (name, value) in css::declarations(style) {
                look.set(&mut own, &name, value, around, cell);
            }
        }
        if let Some(c) = tag.attr("bgcolor").and_then(css::color) {
            own.background = own.background.or(Some(c));
        }
        let block = cell || BLOCKS.contains(&tag.name.as_str());
        match own.background {
            Some(c) if !block => look.mark(c),
            Some(c) if !cell && !is_wrapper(&tag.name) => look.para().paper = Some(c),
            _ => {}
        }
        // The margins of lists are those of their levels.
        let list = matches!(
            tag.name.as_str(),
            "ol" | "ul" | "li" | "menu" | "dir" | "body"
        );
        if block && !cell && !list {
            let quote = (tag.name == "blockquote").then_some(30.0);
            let left = own.margin[0].or(quote).unwrap_or(0.0);
            let right = own.margin[1].unwrap_or(0.0);
            if left != 0.0 || right != 0.0 {
                let p = look.para();
                p.left = (p.left + left).clamp(-1000.0, 1000.0);
                p.right = (p.right + right).clamp(-1000.0, 1000.0);
            }
        }
        (look, own)
    }

    fn block_look(&mut self, tag: &Tag<'_>, look: &Look, own: &Own) -> BlockLook {
        let class = tag.attr("class").unwrap_or_default();
        let named = own.list.as_deref().and_then(|l| self.word_list(l));
        let item = (tag.name == "li").then(|| self.lists.last()).flatten();
        let item = item.map(|l| ListItem {
            list: l.list,
            level: l.level,
        });
        let list = named.or(item.filter(|_| own.list.is_none()));
        let mut format = own.para_format(look, true);
        if let Some(l) = named.filter(|_| tag.name == "li") {
            // Word's own lists: this margin begins where the list puts it.
            let level = &self.out.lists[l.list][l.level as usize].para;
            let left = own.margin[0].map(twips).filter(|m| *m != 0);
            format.indent_left = left.map(|m| m + level.indent_left.unwrap_or(0));
            format.indent_first = level.indent_first.filter(|_| left.is_some());
        }
        if let Some(l) = named {
            // Only what differs from the level is the paragraph's own.
            let level = &self.out.lists[l.list][l.level as usize].para;
            let same =
                |a: Option<i32>, b: Option<i32>| (a.unwrap_or(0) - b.unwrap_or(0)).abs() <= 1;
            let none = tag.name == "li" && format.indent_left.is_none();
            if none
                || same(format.indent_left, level.indent_left)
                    && same(format.indent_first, level.indent_first)
            {
                (format.indent_left, format.indent_first) = (None, None);
            }
        }
        BlockLook {
            style: style_of(&tag.name, class),
            format,
            list,
            used: Default::default(),
        }
    }

    // ---- Lists ----

    /// Whether the element opened a level.
    fn start_list(&mut self, tag: &Tag<'_>, look: &Look) -> bool {
        let numbered = tag.name == "ol";
        let marker = tag.attr("type").or(look.para.marker.as_deref());
        // A child does not go on with the marks of its parent.
        let own = tag.attr("style").is_some_and(|s| s.contains("list-style"));
        let marker = marker.filter(|_| own || tag.attr("type").is_some());
        if marker.is_some_and(|m| m.split_ascii_whitespace().any(|w| w == "none")) {
            return false;
        }
        let depth = self.lists.last().map_or(0, |l| l.level + 1).min(8);
        let preset = match numbered {
            true => ListPreset::Numbers,
            false => ListPreset::Bullets,
        };
        let mut levels = preset.levels();
        let level = &mut levels[depth as usize];
        if let Some((format, text)) = marker.and_then(|m| marker_of(m, depth)) {
            (level.format, level.text) = (format, text);
        }
        let start = tag.number("start").filter(|s| *s > 0);
        level.start = start.unwrap_or(1).min(32_767);
        let level = level.clone();
        let list = match self.lists.last() {
            // One list has one kind of mark on each of its levels.
            Some(l) if self.fits(l.list, depth, &level) => {
                self.out.lists[l.list][depth as usize] = level;
                l.list
            }
            _ => {
                self.out.lists.push(levels);
                self.out.lists.len() - 1
            }
        };
        self.lists.push(ListLevel { list, level: depth });
        true
    }

    /// Whether nothing in `list` has another mark at this level.
    fn fits(&self, list: usize, depth: u8, level: &Level) -> bool {
        let uses = |b: &Block| {
            let used = Some(ListItem { list, level: depth });
            matches!(b, Block::Para(p) if p.list == used)
        };
        let known = self.out.lists.get(list).and_then(|l| l.get(depth as usize));
        // Those of one list are near; a list of thousands is not looked
        // through for each of its parts.
        let flow = self.flows.last().map_or(&[][..], |f| &f.blocks);
        let near = flow.iter().rev().take(200);
        known.is_some_and(|k| k.format == level.format && k.text == level.text && level.start == 1)
            || !near.into_iter().any(uses)
    }

    /// `l0 level1 lfo1`
    fn word_list(&mut self, text: &str) -> Option<ListItem> {
        let mut words = text.split_ascii_whitespace();
        let (id, level) = (words.next()?, words.next()?);
        let over = words.next().unwrap_or_default();
        let level: u8 = level.strip_prefix("level")?.parse().ok()?;
        let level = level.checked_sub(1).filter(|l| *l < 9)?;
        let name = format!("{id} {over}");
        if let Some(list) = self.named.get(&name) {
            return Some(ListItem { list: *list, level });
        }
        if self.out.lists.len() >= 10_000 {
            return None;
        }
        let mut levels = ListPreset::Numbers.levels();
        for (i, l) in levels.iter_mut().enumerate() {
            let key = format!("{id}:level{}", i + 1);
            let own = self.sheet.lists.get(&format!("{key} {over}"));
            let all = self.sheet.lists.get(&key).into_iter().chain(own);
            for d in all {
                word_level(l, i, d);
            }
        }
        self.out.lists.push(levels);
        let list = self.out.lists.len() - 1;
        self.named.insert(name, list);
        Some(ListItem { list, level })
    }

    // ---- Tables ----

    fn start_table(&mut self, tag: Tag<'a>, look: Look, own: &Own) {
        let place = tag.attr("align").and_then(align);
        let auto = |i: usize| {
            tag.attr("style").is_some_and(|s| {
                let d = css::declarations(s);
                d.iter()
                    .any(|(n, v)| v == &"auto" && *n == format!("margin-{}", ["left", "right"][i]))
            })
        };
        let centered = (auto(0) && auto(1)).then_some(ed_model::doc::Align::Center);
        let border = tag.attr("border").map(|b| b.parse::<f32>().unwrap_or(1.0));
        let border = border.filter(|b| *b > 0.0);
        self.tables.push(TableReader {
            table: Table {
                align: place.or(centered),
                indent: own.margin[0].map_or(0, twips),
                ..Table::default()
            },
            covered: Vec::new(),
            column: 0,
            row: None,
            cell: None,
            floor: self.open.len(),
            padding: tag.attr("cellpadding").and_then(css::width),
            line: border.map(|b| Side::solid(b * 0.75, None)),
            in_head: false,
        });
        // Cells do not go on with the indents and colors outside.
        let mut look = look;
        let p = look.para();
        (p.left, p.right, p.paper, p.align) = (0.0, 0.0, own.background, None);
        p.no_wrap = false;
        self.push_open(tag.name, look, None, false);
    }

    fn column(&mut self, tag: &Tag<'_>, own: &Own) {
        let Some(t) = self.tables.last_mut() else {
            return;
        };
        let width = own.width.or(tag.attr("width").and_then(css::width));
        let span = tag.number("span").unwrap_or(1).max(1) as usize;
        let room = MAX_COLUMNS.saturating_sub(t.table.columns.len());
        let new = std::iter::repeat_n(width.map(twips), span.min(room));
        t.table.columns.extend(new);
    }

    fn start_row(&mut self, own: &Own, tag: &Tag<'_>) {
        let Some(t) = self.tables.last_mut() else {
            return;
        };
        let height = own.height.or(tag.attr("height").and_then(css::width));
        t.column = 0;
        t.row = Some(Row {
            height: height.map(twips).filter(|h| *h > 0),
            header: t.in_head,
            cells: Vec::new(),
        });
    }

    fn start_cell(&mut self, tag: Tag<'a>, look: Look, own: Own) {
        let Some(t) = self.tables.last_mut() else {
            return;
        };
        if t.row.is_none() {
            t.column = 0;
            t.row = Some(Row::default());
        }
        while t.covered.get(t.column).is_some_and(|c| *c > 0) {
            t.column += 1;
        }
        let room = MAX_COLUMNS.saturating_sub(t.column);
        if room == 0 {
            return;
        }
        let span = |name| tag.number(name).unwrap_or(1).max(1) as usize;
        // Up to what a cell above covers.
        let free = |c: &usize| t.covered.get(*c).is_none_or(|n| *n == 0);
        let wide = t.column..t.column + span("colspan").min(room);
        let columns = wide.take_while(free).count();
        let rows = span("rowspan").min(MAX_ROWS);
        self.cells += columns;
        if t.covered.len() < t.column + columns {
            t.covered.resize(t.column + columns, 0);
        }
        // One more for this row; the end of the row takes one from each.
        for c in &mut t.covered[t.column..t.column + columns] {
            *c = rows as u32;
        }
        let mut lines = own.sides;
        if let Some(line) = t.line {
            for (own, side) in own.sides.iter().zip(&mut lines) {
                if !own.is_said() {
                    *side = line;
                }
            }
        }
        let width = own.width.or(tag.attr("width").and_then(css::width));
        let paper = look.para.paper;
        let padding = own.padding.map(|p| p.or(t.padding).map(twips));
        let format = tag.attr("data-sheets-numberformat");
        let format = format.and_then(|f| after(f, "\"2\":\"")?.split('"').next());
        t.cell = Some(Cell {
            column: t.column,
            columns: if own.spills { 1 } else { columns },
            rows,
            width: width.map(twips).filter(|w| *w > 0),
            blocks: Vec::new(),
            fill: own.background.or(paper),
            lines: lines.map(Side::line),
            upright: look.para.upright,
            padding: padding.map(|p| p.filter(|p| *p >= 0)),
            no_wrap: look.para.no_wrap || tag.attr("nowrap").is_some(),
            number_format: own.number_format.or(format.map(Into::into)),
            value: value_of(&tag),
            formula: tag
                .attr("x:fmla")
                .or(tag.attr("data-sheets-formula"))
                .map(|f| f.trim_start_matches('=').to_string()),
            align: look.para.align.clone(),
        });
        t.column += columns;
        let mut look = look;
        let p = look.para();
        (p.paper, p.align, p.upright, p.no_wrap) = (None, None, None, false);
        self.push_open(tag.name, look, None, false);
        self.flows.push(Flow {
            floor: self.open.len(),
            ..Flow::default()
        });
    }

    /// Where the elements of the innermost table begin.
    fn table_floor(&self) -> usize {
        self.tables.last().map_or(0, |t| t.floor)
    }

    fn end_cell(&mut self) {
        let Some(cell) = self.tables.last_mut().and_then(|t| t.cell.take()) else {
            return;
        };
        let floor = self.flow().floor;
        self.close_to(floor);
        self.end_para();
        let blocks = self.flows.pop().map(|f| f.blocks).unwrap_or_default();
        // The cell itself.
        self.close_to(floor.saturating_sub(1).max(self.table_floor()));
        if let Some(row) = self.tables.last_mut().and_then(|t| t.row.as_mut()) {
            row.cells.push(Cell { blocks, ..cell });
        }
    }

    fn end_row(&mut self) {
        self.end_cell();
        let floor = self.table_floor();
        let Some(t) = self.tables.last_mut() else {
            return;
        };
        let Some(row) = t.row.take() else { return };
        for c in &mut t.covered {
            *c = c.saturating_sub(1);
        }
        if t.table.rows.len() < MAX_ROWS {
            t.table.rows.push(row);
        }
        let inside = self.open.get(floor..).unwrap_or_default();
        if let Some(i) = inside.iter().rposition(|o| o.name == "tr") {
            self.close_to(floor + i);
        }
    }

    fn end_table(&mut self) {
        self.end_row();
        let Some(t) = self.tables.pop() else { return };
        self.close_to(t.floor);
        let mut table = t.table;
        let wide = table.rows.iter().flat_map(|r| &r.cells);
        let wide = wide.map(|c| c.column + c.columns).max().unwrap_or(0);
        if wide == 0 {
            return;
        }
        table.columns.truncate(wide.max(1));
        table.columns.resize(wide, None);
        // No cell covers rows that are not there.
        let count = table.rows.len();
        for (i, row) in table.rows.iter_mut().enumerate() {
            for c in &mut row.cells {
                c.rows = c.rows.min(count - i);
                if c.columns == 1 && table.columns[c.column].is_none() {
                    table.columns[c.column] = c.width;
                }
            }
        }
        self.end_para();
        self.flow().blocks.push(Block::Table(table));
    }

    // ---- Single things ----

    fn line_break(&mut self, tag: &Tag<'_>, own: &Own, look: &Look) {
        let class = tag.attr("class").unwrap_or_default();
        if class.contains("Apple-interchange-newline") {
            return;
        }
        let mut c = [0; 4];
        let c = if own.break_before {
            PAGE_BREAK
        } else {
            LINE_BREAK
        }
        .encode_utf8(&mut c);
        self.flow().space = None;
        self.push(c, &look.chars);
    }

    fn rule(&mut self) {
        self.end_para();
        let line = ed_model::doc::PageBorder::default();
        let borders = ed_model::doc::ParaBorders {
            bottom: Some(ed_model::doc::BorderSide::Line(line)),
            ..Default::default()
        };
        let format = ParaFormat {
            borders: Some(Arc::new(borders)),
            ..ParaFormat::default()
        };
        let text = Paragraph {
            format,
            ..Paragraph::default()
        };
        self.flow().blocks.push(Block::Para(Para {
            text,
            ..Para::default()
        }));
    }

    fn picture(&mut self, tag: &Tag<'_>, own: &Own, look: &Look) {
        let size = |own: Option<f32>, name| own.or(tag.attr(name).and_then(css::width));
        let (w, h) = (size(own.width, "width"), size(own.height, "height"));
        // Pages count their readers with pictures of one dot.
        if w.is_some_and(|w| w <= 1.0) || h.is_some_and(|h| h <= 1.0) {
            return;
        }
        let src = tag.attr("src").unwrap_or_default();
        let name = match self.sources.get(src) {
            Some(known) => known.clone(),
            None => {
                let bytes = match src
                    .get(..5)
                    .is_some_and(|s| s.eq_ignore_ascii_case("data:"))
                {
                    true => data_url(src),
                    false => (self.pictures)(src),
                };
                let kind = bytes.as_deref().and_then(picture_kind);
                let name = kind.map(|k| format!("pasted{}.{k}", self.out.media.len() + 1));
                if let (Some(name), Some(bytes), Some(kind)) = (&name, bytes, kind) {
                    let media = Media {
                        content_type: format!("image/{kind}"),
                        bytes: bytes.into(),
                    };
                    self.out.media.insert(name.clone(), media);
                }
                if src.len() < 2000 {
                    self.sources.insert(src.to_string(), name.clone());
                }
                name
            }
        };
        let alt = tag.attr("alt").unwrap_or_default().trim();
        let Some(media) = name else {
            // Such as the one letter that a picture of a smile stands for.
            if !alt.is_empty() && alt.len() < 200 {
                self.push(alt, &look.chars);
            }
            return;
        };
        let emu = |p: Option<f32>| p.map_or(0, |p| (p * 12_700.0).round() as _);
        self.begin();
        let image = Image {
            media,
            width: emu(w),
            height: emu(h),
            description: alt.to_string(),
            ..Image::default()
        };
        let flow = self.flow();
        let space = flow.space.take();
        if let Some(p) = &mut flow.para {
            if let Some(f) = space {
                p.text.text.push_str(" ", (*f).clone());
            }
            let format = (*look.chars).clone();
            p.text.text.push_object(Inline::Image(image), format);
        }
    }

    fn finish(mut self) -> Content {
        let left = self.flow().para.is_some() && self.tables.is_empty();
        let block = self
            .open
            .iter()
            .any(|o| o.block.is_some() && !is_wrapper(&o.name));
        while !self.tables.is_empty() {
            self.end_table();
        }
        self.close_to(0);
        self.end_para();
        let mut out = self.out;
        out.blocks = self.flows.swap_remove(0).blocks;
        let single = matches!(&out.blocks[..], [Block::Para(p)] if p.list.is_none());
        out.open = self.open_end || (left && !block) || (single && !self.word);
        out
    }
}

/// Elements around everything, which say nothing about a paragraph.
fn is_wrapper(name: &str) -> bool {
    matches!(name, "html" | "body" | "ol" | "ul" | "menu" | "dir" | "hr")
}

fn after<'t>(text: &'t str, start: &str) -> Option<&'t str> {
    text.find(start).map(|i| &text[i + start.len()..])
}

/// The style that a tag or a class of Word stands for.
fn style_of(tag: &str, class: &str) -> Option<String> {
    if let Some(n) = tag.strip_prefix('h').and_then(|n| n.parse::<u8>().ok()) {
        return Some(format!("heading {n}"));
    }
    let known = [
        ("MsoTitle", "title"),
        ("MsoSubtitle", "subtitle"),
        ("MsoQuote", "quote"),
        ("MsoCaption", "caption"),
        ("MsoNoSpacing", "no spacing"),
        ("MsoListParagraph", "list paragraph"),
    ];
    let first = class.split_ascii_whitespace().next()?;
    if let Some(n) = first.strip_prefix("MsoToc") {
        return n.parse::<u8>().ok().map(|n| format!("toc {n}"));
    }
    let found = known.iter().find(|(c, _)| first.starts_with(c))?;
    Some(found.1.into())
}

/// `lower-alpha` or `a`, and the text of the mark.
fn marker_of(marker: &str, depth: u8) -> Option<(NumFormat, String)> {
    let number = |f| Some((f, format!("%{}.", depth + 1)));
    let bullet = |t: &str| Some((NumFormat::Bullet, t.to_string()));
    let quoted = marker.trim().strip_prefix(['"', '\'']);
    if let Some(t) = quoted {
        let t = t.trim_end_matches(['"', '\'']).trim();
        return (!t.is_empty() && t.chars().count() <= 5).then(|| (NumFormat::Bullet, t.into()));
    }
    for word in marker.split_ascii_whitespace() {
        // One letter counts as it is written: `a` is not `A`.
        let found = match word {
            "a" => number(NumFormat::LowerLetter),
            "A" => number(NumFormat::UpperLetter),
            "i" => number(NumFormat::LowerRoman),
            "I" => number(NumFormat::UpperRoman),
            "1" => number(NumFormat::Decimal),
            w => match w.to_ascii_lowercase().as_str() {
                "decimal" => number(NumFormat::Decimal),
                "decimal-leading-zero" => number(NumFormat::DecimalZero),
                "lower-alpha" | "lower-latin" => number(NumFormat::LowerLetter),
                "upper-alpha" | "upper-latin" => number(NumFormat::UpperLetter),
                "lower-roman" => number(NumFormat::LowerRoman),
                "upper-roman" => number(NumFormat::UpperRoman),
                "devanagari" => number(NumFormat::Devanagari),
                "disc" => bullet("•"),
                "circle" => bullet("◦"),
                "square" => bullet("▪"),
                _ => None,
            },
        };
        if found.is_some() {
            return found;
        }
    }
    None
}

/// One level of a list of Word, from its `@list`.
fn word_level(level: &mut Level, i: usize, all: &Declarations<'_>) {
    let mut text = None;
    level.format = NumFormat::Decimal;
    for (name, value) in all {
        let points = |v: &str| length(v, 12.0).map(twips);
        match name.as_str() {
            "mso-level-number-format" => {
                level.format = match *value {
                    "bullet" => NumFormat::Bullet,
                    "alpha-lower" => NumFormat::LowerLetter,
                    "alpha-upper" => NumFormat::UpperLetter,
                    "roman-lower" => NumFormat::LowerRoman,
                    "roman-upper" => NumFormat::UpperRoman,
                    "arabic-leading-zero" => NumFormat::DecimalZero,
                    "ordinal" => NumFormat::Ordinal,
                    "hindi-numbers" => NumFormat::Devanagari,
                    "hindi-vowels" => NumFormat::Other("hindiVowels".into()),
                    "hindi-consonants" => NumFormat::Other("hindiConsonants".into()),
                    "hindi-counting" => NumFormat::Other("hindiCounting".into()),
                    "none" => NumFormat::None,
                    _ => NumFormat::Decimal,
                };
            }
            "mso-level-text" => text = Some(css::unquoted(value)),
            "mso-level-start-at" => {
                level.start = value.parse().unwrap_or(1).min(32_767);
            }
            "mso-level-legal-format" => level.legal = *value == "yes",
            "mso-level-suffix" => {
                level.end = match *value {
                    "space" => LabelEnd::Space,
                    "none" => LabelEnd::Nothing,
                    _ => LabelEnd::Tab,
                };
            }
            "mso-level-number-position" => {
                if let Some(a) = align(value) {
                    level.align = a;
                }
            }
            "margin-left" => level.para.indent_left = points(value),
            "text-indent" => level.para.indent_first = points(value),
            "font-family" | "mso-ascii-font-family" => {
                let font = css::font(value).map(FontRef::Name);
                level.chars.font = font.or(level.chars.font.take());
            }
            "color" => level.chars.color = css::color(value).map(Color::Rgb),
            "mso-ansi-font-weight" | "font-weight" => {
                level.chars.bold = Some(*value == "bold");
            }
            _ => {}
        }
    }
    let plain = || match level.format {
        NumFormat::Bullet => "•".into(),
        _ => format!("%{}.", i + 1),
    };
    level.text = text.filter(|t| t.len() <= 200).unwrap_or_else(plain);
}

/// What the cell has where the text only shows it.
fn value_of(tag: &Tag<'_>) -> Option<Value> {
    let number = |t: &str| t.trim().parse().ok().filter(|n: &f64| n.is_finite());
    if let Some(n) = tag.attr("x:num").and_then(number) {
        return Some(Value::Number(n));
    }
    if tag.attr("x:str").is_some() {
        return Some(Value::Text);
    }
    if let Some(b) = tag.attr("x:bool") {
        return Some(Value::Bool(b.eq_ignore_ascii_case("true")));
    }
    if tag.attr("x:err").is_some() {
        return Some(Value::Error);
    }
    // Google writes `{"1":3,"3":1234.5}`.
    let google = tag.attr("data-sheets-value")?;
    let rest = |key: &str| after(google, key);
    let end = |t: &str| t.find([',', '}']).unwrap_or(t.len());
    match rest("\"1\":")?.chars().next()? {
        '2' => Some(Value::Text),
        '3' => rest("\"3\":")
            .and_then(|t| number(&t[..end(t)]))
            .map(Value::Number),
        '4' => rest("\"4\":").map(|t| Value::Bool(t.starts_with('1'))),
        _ => None,
    }
}

/// `text` as a paragraph may have it.
pub(crate) fn clean(text: &str) -> String {
    let fine = |c: &char| allowed_char(*c) && *c != ed_model::doc::OBJECT && *c != '\r';
    text.chars().filter(fine).collect()
}

/// `png`, by the first bytes.
fn picture_kind(bytes: &[u8]) -> Option<&'static str> {
    let starts = |s: &[u8]| bytes.starts_with(s);
    Some(match () {
        _ if starts(b"\x89PNG\r\n\x1a\n") => "png",
        _ if starts(b"\xff\xd8\xff") => "jpeg",
        _ if starts(b"GIF8") => "gif",
        _ if starts(b"BM") => "bmp",
        _ => return None,
    })
}

/// The bytes in `data:image/png;base64,…`.
fn data_url(url: &str) -> Option<Vec<u8>> {
    let (head, data) = url.split_once(',')?;
    if !head.to_ascii_lowercase().ends_with(";base64") {
        return None;
    }
    let mut out = Vec::with_capacity(data.len() / 4 * 3);
    let (mut bits, mut count) = (0u32, 0);
    for c in data.bytes() {
        let six = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            c if c.is_ascii_whitespace() => continue,
            _ => return None,
        };
        bits = bits << 6 | u32::from(six);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    Some(out)
}
