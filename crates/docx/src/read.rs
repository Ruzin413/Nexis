//! Reads `word/document.xml` into the model.
//!
//! The body is read element by element; each paragraph is parsed on its own
//! as a small tree. For every block the byte range it came from, the markup
//! in front of it and a snapshot of what was read are kept in [`Origins`],
//! so that saving can copy unchanged blocks verbatim.
//!
//! What the model cannot represent becomes an [`Opaque`] object or block
//! holding the original markup:
//! - Tracked insertions and moves-to show their text; deletions and
//!   moves-from show nothing. Comment anchors, bookmarks and permission
//!   ranges are invisible objects; a comment reference is an object.
//! - A PAGE or NUMPAGES field, simple or complex, is one object (see
//!   [`PageField`]) showing the number that was last saved.
//! - Any other complex field's code (from `begin` to `separate`) and its `end` are
//!   invisible objects; its result is ordinary text. A simple field is one
//!   object showing its result.
//! - Footnote and endnote references are objects showing their number.
//! - Content controls, smart tags, custom XML, equations, text boxes,
//!   floating pictures, charts and shapes are objects showing their text.
//! - Body-level content controls, custom XML and anything else unknown are
//!   opaque blocks; bookmark and comment anchors between blocks stay with
//!   the block that follows them.
//! - In headers and footers a body-level content control around paragraphs
//!   and tables, which is how Word inserts page numbers, is read through:
//!   its blocks are ordinary blocks and its tags are markup between them.
//! - Tables whose rows hold anything but cells, or that nest deeper than 32,
//!   are opaque blocks.
//! - Spelling-state markers (`w:proofErr`) and `w:lastRenderedPageBreak`
//!   are caches Word rebuilds; an edited paragraph leaves them out.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use ed_model::doc::*;
use ed_opc::{Package, Relationship, resolve_target};

use crate::Error;
use crate::props::{self, W};
use crate::xml::{self, Node, Tree};

const MAX_TABLE_DEPTH: usize = 32;

/// Where a block came from.
#[derive(Clone, Debug)]
pub(crate) struct OrigBlock {
    pub range: Range<usize>,
    /// Markup between the previous block and this one.
    pub leading: Range<usize>,
    /// The block as read.
    pub snapshot: Block,
    /// A paragraph's start tag, as an open tag.
    pub start_tag: String,
    /// `w:pPr` children the model leaves to the file: a section break and a
    /// tracked change of formatting, as (local name, markup).
    pub extra: Vec<(String, String)>,
}

impl OrigBlock {
    /// The `w:sectPr` of a paragraph that ends a section.
    pub fn section(&self) -> Option<&str> {
        let s = self.extra.iter().find(|(k, _)| k == "sectPr")?;
        Some(&s.1)
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Origins {
    pub blocks: HashMap<BlockId, OrigBlock>,
    /// Markup after the last block of a cell.
    pub cell_trailing: HashMap<CellId, Range<usize>>,
    /// The blocks of each container as read.
    pub containers: HashMap<Container, Vec<BlockId>>,
    /// Start and end tags of content controls that were read through, in
    /// the markup between blocks.
    pub wrappers: Vec<Range<usize>>,
}

/// An open complex field whose code is being collected.
struct Code {
    depth: u32,
    raw: String,
    instr: String,
}

enum Piece {
    Text(String, CharFormat),
    /// An object with its format, or `None` to take a neighbour's, and the
    /// link it sits in.
    Object(Inline, Option<CharFormat>, Option<Link>),
}

pub(crate) struct Reader<'a> {
    pub xml: &'a str,
    pub w: W,
    pub part: &'a str,
    pub rels: &'a [Relationship],
    pub package: &'a Package,
    pub doc: &'a mut Doc,
    pub origins: Origins,
    code: Option<Code>,
    footnotes: u32,
    depth: usize,
}

/// Body elements that mark places rather than hold content.
const MARKUP: &[&str] = &[
    "bookmarkStart",
    "bookmarkEnd",
    "commentRangeStart",
    "commentRangeEnd",
    "permStart",
    "permEnd",
    "proofErr",
    "moveFromRangeStart",
    "moveFromRangeEnd",
    "moveToRangeStart",
    "moveToRangeEnd",
    "customXmlInsRangeStart",
    "customXmlInsRangeEnd",
    "customXmlDelRangeStart",
    "customXmlDelRangeEnd",
    "customXmlMoveFromRangeStart",
    "customXmlMoveFromRangeEnd",
    "customXmlMoveToRangeStart",
    "customXmlMoveToRangeEnd",
];

fn opaque(kind: &str, text: String, raw: &str) -> Inline {
    Inline::Opaque(Opaque {
        kind: kind.to_string(),
        text,
        raw: Arc::from(raw),
    })
}

/// A readable name for an element the model does not know.
fn kind_of(local: &str) -> &str {
    match local {
        "sdt" => "content control",
        "ins" => "tracked insertion",
        "del" => "tracked deletion",
        "moveTo" => "tracked move",
        "moveFrom" => "tracked move",
        "bookmarkStart" | "bookmarkEnd" => "bookmark",
        "commentRangeStart" | "commentRangeEnd" | "commentReference" => "comment",
        "footnoteReference" => "footnote",
        "endnoteReference" => "endnote",
        "oMath" | "oMathPara" => "equation",
        "smartTag" => "smart tag",
        "customXml" => "custom XML",
        "fldSimple" => "field",
        "drawing" | "pict" | "object" | "AlternateContent" => "drawing",
        other => other,
    }
}

impl<'a> Reader<'a> {
    pub fn new(
        xml: &'a str,
        w: W,
        part: &'a str,
        rels: &'a [Relationship],
        package: &'a Package,
        doc: &'a mut Doc,
    ) -> Self {
        Reader {
            xml,
            w,
            part,
            rels,
            package,
            doc,
            origins: Origins::default(),
            code: None,
            footnotes: 0,
            depth: 0,
        }
    }

    /// Reads the blocks of a container from `nodes`, the elements between
    /// `start` and `end`. Returns the range of markup after the last block.
    pub fn container(
        &mut self,
        parent: Container,
        nodes: &[Node],
        start: usize,
        end: usize,
    ) -> Result<Range<usize>, Error> {
        let mut lead = start;
        let mut ids = Vec::new();
        let flat = match parent {
            Container::Header(_) => self.read_through(nodes, 0)?,
            _ => None,
        };
        let nodes = match &flat {
            Some((nodes, wrappers)) => {
                self.origins.wrappers.extend(wrappers.iter().cloned());
                nodes
            }
            None => nodes,
        };
        for n in nodes {
            if n.prefix == self.w.p() && MARKUP.contains(&n.local.as_str()) {
                continue;
            }
            let id = if n.is(self.w.p(), "p") {
                self.paragraph(parent, n, lead)?
            } else if n.is(self.w.p(), "tbl") {
                self.table(parent, n, lead)?
            } else {
                let text = self.display_text_of(n)?;
                let block = Block::Opaque(Opaque {
                    kind: kind_of(&n.local).to_string(),
                    text,
                    raw: Arc::from(n.text(self.xml)),
                });
                self.add(parent, n, lead, block, String::new(), Vec::new())?
            };
            ids.push(id);
            lead = n.end;
        }
        self.origins.containers.insert(parent, ids);
        Ok(lead..end.max(lead))
    }

    /// `nodes` with content controls replaced by the blocks in them, and
    /// the ranges of their tags; `None` if there is no such control.
    #[allow(clippy::type_complexity)]
    fn read_through(
        &self,
        nodes: &[Node],
        depth: usize,
    ) -> Result<Option<(Vec<Node>, Vec<Range<usize>>)>, Error> {
        let w = self.w.p();
        if depth >= MAX_TABLE_DEPTH || !nodes.iter().any(|n| n.is(w, "sdt")) {
            return Ok(None);
        }
        let mut out = Vec::new();
        let mut wrappers = Vec::new();
        for n in nodes {
            if let Some((inner, tags)) = self.control(n, depth)? {
                out.extend(inner);
                wrappers.extend(tags);
            } else {
                out.push(n.clone());
            }
        }
        Ok((!wrappers.is_empty()).then_some((out, wrappers)))
    }

    /// The blocks in a content control and the ranges of its tags, if it
    /// holds nothing but blocks the model knows. A control bound to other
    /// data or showing a placeholder stays whole: Word would undo an edit.
    #[allow(clippy::type_complexity)]
    fn control(
        &self,
        n: &Node,
        depth: usize,
    ) -> Result<Option<(Vec<Node>, Vec<Range<usize>>)>, Error> {
        let w = self.w.p();
        if !n.is(w, "sdt") {
            return Ok(None);
        }
        let kids = xml::children(self.xml, n, self.part)?;
        if let Some(pr) = kids.iter().find(|k| k.is(w, "sdtPr")) {
            let held = xml::children(self.xml, pr, self.part)?;
            if held
                .iter()
                .any(|k| k.local == "dataBinding" || k.local == "showingPlcHdr")
            {
                return Ok(None);
            }
        }
        let Some(content) = kids.iter().find(|k| k.is(w, "sdtContent")) else {
            return Ok(None);
        };
        let mut blocks = xml::children(self.xml, content, self.part)?;
        let mut tags = vec![n.start..content.tag_end, content.inner_end..n.end];
        if let Some((inner, more)) = self.read_through(&blocks, depth + 1)? {
            blocks = inner;
            tags.extend(more);
        }
        let block = |b: &Node| b.is(w, "p") || b.is(w, "tbl");
        let known = |b: &Node| block(b) || (b.prefix == w && MARKUP.contains(&b.local.as_str()));
        Ok((blocks.iter().any(block) && blocks.iter().all(known)).then_some((blocks, tags)))
    }

    fn add(
        &mut self,
        parent: Container,
        n: &Node,
        lead: usize,
        block: Block,
        start_tag: String,
        extra: Vec<(String, String)>,
    ) -> Result<BlockId, Error> {
        let snapshot = block.clone();
        let id = self
            .doc
            .append(parent, block)
            .map_err(|e| self.model_error(e))?;
        self.origins.blocks.insert(
            id,
            OrigBlock {
                range: n.range(),
                leading: lead..n.start,
                snapshot,
                start_tag,
                extra,
            },
        );
        Ok(id)
    }

    fn model_error(&self, e: DocError) -> Error {
        Error::Xml(format!("{}: {e}", self.part))
    }

    fn display_text_of(&self, n: &Node) -> Result<String, Error> {
        let tree = Tree::parse(self.xml, n.range(), self.part)?;
        Ok(self.display_text(&tree, tree.top[0]))
    }

    /// The text an element shows: its `t` elements and tabs, a line per
    /// paragraph, leaving out deleted text, field codes and text boxes.
    fn display_text(&self, tree: &Tree, i: usize) -> String {
        let mut out = String::new();
        let mut stack = vec![i];
        let mut paragraphs = 0;
        while let Some(c) = stack.pop() {
            let n = &tree.nodes[c];
            match n.local.as_str() {
                "del" | "moveFrom" | "delText" | "instrText" | "txbxContent" | "Fallback" => {
                    continue;
                }
                "t" => {
                    out.push_str(&xml::text_in(self.xml, n.inner(), self.part).unwrap_or_default())
                }
                "tab" if n.prefix == self.w.p() => out.push('\t'),
                "p" if n.prefix == self.w.p() => {
                    if paragraphs > 0 {
                        out.push('\n');
                    }
                    paragraphs += 1;
                }
                _ => {}
            }
            stack.extend(n.children.iter().rev());
        }
        out
    }

    // -----------------------------------------------------------------------
    // Paragraphs

    fn paragraph(&mut self, parent: Container, n: &Node, lead: usize) -> Result<BlockId, Error> {
        let xml = self.xml;
        let tree = Tree::parse(xml, n.range(), self.part)?;
        let p = tree.top[0];
        let mut format = ParaFormat::default();
        let mut extra = Vec::new();
        let mut pieces = Vec::new();
        let kids = &tree.nodes[p].children;
        let mut next = 0;
        while let Some(&c) = kids.get(next) {
            if self.code.is_none()
                && let Some((field, count)) = self.complex_page_field(&tree, &kids[next..])?
            {
                pieces.push(field);
                next += count;
                continue;
            }
            next += 1;
            let node = &tree.nodes[c];
            if node.is(self.w.p(), "pPr") {
                let (f, e) = self.ppr(&tree, c)?;
                format = f;
                extra = e;
                continue;
            }
            self.inline(&tree, c, None, &mut pieces)?;
        }
        // A field code that goes on in the next paragraph.
        if let Some(code) = &mut self.code
            && !code.raw.is_empty()
        {
            let raw = std::mem::take(&mut code.raw);
            pieces.push(Piece::Object(
                opaque("field", String::new(), &raw),
                None,
                None,
            ));
        }
        let text = assemble(pieces);
        let block = Block::Paragraph(Paragraph { text, format });
        let start_tag = xml::open_tag(n.tag(xml));
        self.add(parent, n, lead, block, start_tag, extra)
    }

    /// Paragraph properties, and the children the model leaves to the file.
    fn ppr(&self, tree: &Tree, i: usize) -> Result<(ParaFormat, Vec<(String, String)>), Error> {
        let n = &tree.nodes[i];
        let mut extra = Vec::new();
        let mut cut = Vec::new();
        for c in tree.children(i) {
            if c.is(self.w.p(), "sectPr") || c.is(self.w.p(), "pPrChange") {
                extra.push((c.local.clone(), c.text(self.xml).to_string()));
                cut.push((c.start - n.start..c.end - n.start, String::new()));
            }
        }
        let origin = xml::splice(n.text(self.xml), cut);
        let mut f = props::read_ppr(&origin, &self.w, self.part)?;
        f.origin = Some(Arc::from(origin.as_str()));
        Ok((f, extra))
    }

    /// Reads one child of a paragraph or hyperlink.
    fn inline(
        &mut self,
        tree: &Tree,
        i: usize,
        link: Option<&Link>,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), Error> {
        let xml = self.xml;
        let n = &tree.nodes[i];
        let raw = n.text(xml);
        let is_w = n.prefix == self.w.p();
        if self.code.is_some() {
            if is_w && n.local == "r" {
                self.field_run(tree, i, pieces)?;
            } else if let Some(code) = &mut self.code {
                code.raw.push_str(raw);
            }
            return Ok(());
        }
        let object =
            |kind: &str, text: String| Piece::Object(opaque(kind, text, raw), None, link.cloned());
        if !is_w {
            pieces.push(object(kind_of(&n.local), self.display_text(tree, i)));
            return Ok(());
        }
        match n.local.as_str() {
            "r" => self.run(tree, i, link, pieces)?,
            "hyperlink" => match self.link(n)? {
                Some(l) => {
                    for &c in &n.children {
                        self.inline(tree, c, Some(&l), pieces)?;
                    }
                }
                None => pieces.push(object("hyperlink", self.display_text(tree, i))),
            },
            "proofErr" => {}
            "fldSimple"
                if let Some(field) = xml::attr(xml, n, "instr").and_then(|s| page_field(&s))
                    && !n.children.is_empty()
                    && tree
                        .children(i)
                        .all(|c| c.is(self.w.p(), "r") && !c.children.is_empty()) =>
            {
                let format = self.run_format(tree, field_format_run(tree, &n.children, &self.w))?;
                let shown = self.display_text(tree, i);
                let format = CharFormat {
                    link: link.cloned(),
                    ..format
                };
                pieces.push(Piece::Object(
                    field.with_markup(shown, raw),
                    Some(format),
                    None,
                ));
            }
            "del" | "moveFrom" => pieces.push(object(kind_of(&n.local), String::new())),
            local if MARKUP.contains(&local) => pieces.push(object(kind_of(local), String::new())),
            local => pieces.push(object(kind_of(local), self.display_text(tree, i))),
        }
        Ok(())
    }

    /// The target of a `w:hyperlink`, or `None` if it cannot be followed.
    fn link(&self, n: &Node) -> Result<Option<Link>, Error> {
        let attrs = xml::tag_attrs(n.tag(self.xml), self.part)?;
        let mut link = Link {
            url: None,
            anchor: xml::get(&attrs, "anchor").map(str::to_string),
            tooltip: xml::get(&attrs, "tooltip").map(str::to_string),
        };
        if let Some(id) = attrs
            .iter()
            .find(|(k, _)| k.ends_with(":id") && xml::local_of(k) == "id")
            .map(|(_, v)| v)
        {
            match self.rels.iter().find(|r| &r.id == id && r.external) {
                Some(r) => link.url = Some(r.target.clone()),
                None => return Ok(None),
            }
        }
        Ok((link.url.is_some() || link.anchor.is_some()).then_some(link))
    }

    fn run(
        &mut self,
        tree: &Tree,
        i: usize,
        link: Option<&Link>,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), Error> {
        let xml = self.xml;
        let w = self.w.clone();
        let n = &tree.nodes[i];
        if tree.children(i).any(|c| c.is(w.p(), "fldChar")) {
            return self.field_run(tree, i, pieces);
        }
        let start_tag = xml::open_tag(n.tag(xml));
        let end_tag = format!("</{}>", w.q("r"));
        let rpr = tree.child(i, w.p(), "rPr").map(|r| tree.nodes[r].text(xml));
        let origin = format!("{start_tag}{}{end_tag}", rpr.unwrap_or(""));
        let mut format = match rpr {
            Some(r) => props::read_rpr(r, &w, self.part)?,
            None => CharFormat::default(),
        };
        format.origin = Some(Arc::from(origin.as_str()));
        format.link = link.cloned();
        // A piece of the run kept as markup: the run's tag and properties
        // around one child.
        let whole = |child: &Node| {
            format!(
                "{start_tag}{}{}{end_tag}",
                rpr.unwrap_or(""),
                child.text(xml)
            )
        };
        let mut text = String::new();
        let flush = |text: &mut String, pieces: &mut Vec<Piece>| {
            if !text.is_empty() {
                pieces.push(Piece::Text(std::mem::take(text), format.clone()));
            }
        };
        for &c in &n.children {
            let child = &tree.nodes[c];
            let local = if child.prefix == w.p() {
                child.local.as_str()
            } else {
                ""
            };
            let as_object = |kind: &str, shown: String| {
                Piece::Object(
                    opaque(kind, shown, &whole(child)),
                    Some(format.clone()),
                    None,
                )
            };
            match local {
                "rPr" | "lastRenderedPageBreak" => {}
                "t" => {
                    let s = self.t_text(child)?;
                    if s.chars().all(|c| allowed_char(c) && c != OBJECT) {
                        text.push_str(&s);
                    } else {
                        flush(&mut text, pieces);
                        pieces.push(as_object("text", s));
                    }
                }
                "tab" => text.push(TAB),
                "cr" => text.push(LINE_BREAK),
                "noBreakHyphen" => text.push('\u{2011}'),
                "softHyphen" => text.push('\u{AD}'),
                "br" => {
                    let attrs = xml::tag_attrs(child.tag(xml), self.part)?;
                    let clear = xml::get(&attrs, "clear").is_some_and(|c| c != "none");
                    match xml::get(&attrs, "type") {
                        Some("page") if !clear => text.push(PAGE_BREAK),
                        None | Some("textWrapping") if !clear => text.push(LINE_BREAK),
                        _ => {
                            flush(&mut text, pieces);
                            pieces.push(as_object("break", String::new()));
                        }
                    }
                }
                "drawing" => {
                    flush(&mut text, pieces);
                    match self.image(tree, c, &whole(child))? {
                        Some(image) => pieces.push(Piece::Object(
                            Inline::Image(image),
                            Some(format.clone()),
                            None,
                        )),
                        None => pieces.push(as_object("drawing", String::new())),
                    }
                }
                "footnoteReference" | "endnoteReference" => {
                    flush(&mut text, pieces);
                    self.footnotes += 1;
                    let shown = self.footnotes.to_string();
                    pieces.push(as_object(kind_of(local), shown));
                }
                "sym" => {
                    flush(&mut text, pieces);
                    let attrs = xml::tag_attrs(child.tag(xml), self.part)?;
                    let shown = xml::get(&attrs, "char")
                        .and_then(|h| u32::from_str_radix(h, 16).ok())
                        .and_then(char::from_u32)
                        .map(String::from)
                        .unwrap_or_default();
                    pieces.push(as_object("symbol", shown));
                }
                _ => {
                    flush(&mut text, pieces);
                    let kind = if local.is_empty() {
                        &child.local
                    } else {
                        local
                    };
                    pieces.push(as_object(kind_of(kind), self.display_text(tree, c)));
                }
            }
        }
        flush(&mut text, pieces);
        Ok(())
    }

    /// The text of a `w:t`. Without `xml:space="preserve"` surrounding white
    /// space is dropped; line breaks inside read as spaces, as in Word.
    fn t_text(&self, n: &Node) -> Result<String, Error> {
        let s = xml::text_in(self.xml, n.inner(), self.part)?;
        let preserve = xml::attr(self.xml, n, "space").as_deref() == Some("preserve");
        let s = if preserve {
            s.as_str()
        } else {
            s.trim_matches([' ', '\t', '\n', '\r'])
        };
        Ok(s.replace("\r\n", " ").replace(['\r', '\n'], " "))
    }

    /// The formatting of a run, without a link.
    fn run_format(&self, tree: &Tree, i: usize) -> Result<CharFormat, Error> {
        let (xml, w) = (self.xml, &self.w);
        let rpr = tree.child(i, w.p(), "rPr").map(|r| tree.nodes[r].text(xml));
        let mut format = match rpr {
            Some(r) => props::read_rpr(r, w, self.part)?,
            None => CharFormat::default(),
        };
        let start_tag = xml::open_tag(tree.nodes[i].tag(xml));
        format.origin = Some(Arc::from(
            format!("{start_tag}{}</{}>", rpr.unwrap_or(""), w.q("r")).as_str(),
        ));
        Ok(format)
    }

    /// A complex PAGE or NUMPAGES field that starts with the first of
    /// `kids` and is made of whole runs: the object, and how many of `kids`
    /// it takes.
    fn complex_page_field(
        &self,
        tree: &Tree,
        kids: &[usize],
    ) -> Result<Option<(Piece, usize)>, Error> {
        #[derive(PartialEq)]
        enum At {
            Start,
            Code,
            Result,
            End,
        }
        let (xml, w) = (self.xml, self.w.p());
        let mut at = At::Start;
        let mut instr = String::new();
        let mut shown = String::new();
        for (k, &i) in kids.iter().enumerate() {
            let n = &tree.nodes[i];
            if at != At::Start && n.is(w, "proofErr") {
                continue;
            }
            if !n.is(w, "r") {
                return Ok(None);
            }
            for c in tree.children(i) {
                if c.prefix != w {
                    return Ok(None);
                }
                let mark = match c.local.as_str() {
                    "fldChar" => xml::attr(xml, c, "fldCharType"),
                    _ => None,
                };
                at = match (at, c.local.as_str(), mark.as_deref()) {
                    (at, "rPr" | "lastRenderedPageBreak", _) => at,
                    (At::Start, _, Some("begin")) => At::Code,
                    (At::Code, "instrText", _) => {
                        instr.push_str(&xml::text_in(xml, c.inner(), self.part)?);
                        At::Code
                    }
                    (At::Code, _, Some("separate")) => At::Result,
                    (At::Result, "t", _) => {
                        shown.push_str(&self.t_text(c)?);
                        At::Result
                    }
                    (At::Code | At::Result, _, Some("end")) => At::End,
                    _ => return Ok(None),
                };
            }
            match at {
                At::Start => return Ok(None),
                At::End => {
                    let Some(field) = page_field(&instr) else {
                        return Ok(None);
                    };
                    let runs: Vec<usize> = kids[..=k]
                        .iter()
                        .copied()
                        .filter(|i| tree.nodes[*i].is(w, "r"))
                        .collect();
                    let format = self.run_format(tree, field_format_run(tree, &runs, &self.w))?;
                    let raw = &xml[tree.nodes[kids[0]].start..n.end];
                    let object = field.with_markup(shown, raw);
                    return Ok(Some((Piece::Object(object, Some(format), None), k + 1)));
                }
                _ => {}
            }
        }
        Ok(None)
    }

    /// A run of a complex field: collects the code from `begin` to
    /// `separate` (or `end`) into one invisible object.
    fn field_run(&mut self, tree: &Tree, i: usize, pieces: &mut Vec<Piece>) -> Result<(), Error> {
        let xml = self.xml;
        let w = self.w.clone();
        let n = &tree.nodes[i];
        let mut done = false;
        let mut stray = false;
        let mut instr = String::new();
        for c in tree.children(i) {
            if c.is(w.p(), "instrText") {
                instr.push_str(&xml::text_in(xml, c.inner(), self.part)?);
            }
            if !c.is(w.p(), "fldChar") {
                continue;
            }
            let kind = xml::attr(xml, c, "fldCharType");
            match (&mut self.code, kind.as_deref()) {
                (None, Some("begin")) => {
                    self.code = Some(Code {
                        depth: 1,
                        raw: String::new(),
                        instr: String::new(),
                    })
                }
                (Some(code), Some("begin")) => code.depth += 1,
                (Some(code), Some("separate")) => done |= code.depth == 1,
                (Some(code), Some("end")) => {
                    code.depth = code.depth.saturating_sub(1);
                    done |= code.depth == 0;
                }
                _ => stray = true,
            }
        }
        let format = self.run_format(tree, i)?;
        let raw = n.text(xml);
        match &mut self.code {
            Some(code) => {
                code.raw.push_str(raw);
                code.instr.push_str(&instr);
                if done && let Some(code) = self.code.take() {
                    let word = code.instr.split_whitespace().next().unwrap_or("");
                    let kind = format!("field {word}");
                    let kind = kind.trim_end();
                    pieces.push(Piece::Object(
                        opaque(kind, String::new(), &code.raw),
                        Some(format),
                        None,
                    ));
                }
            }
            None => {
                let kind = if stray { "field end" } else { "field" };
                pieces.push(Piece::Object(
                    opaque(kind, String::new(), raw),
                    Some(format),
                    None,
                ));
            }
        }
        Ok(())
    }

    /// An inline picture from a `w:drawing`, or `None` for anything else.
    fn image(&mut self, tree: &Tree, drawing: usize, raw: &str) -> Result<Option<Image>, Error> {
        let xml = self.xml;
        let Some(inline) = tree.children(drawing).position(|c| c.local == "inline") else {
            return Ok(None);
        };
        let inline = tree.nodes[drawing].children[inline];
        let Some(data) = tree.find(inline, "graphicData") else {
            return Ok(None);
        };
        let uri = xml::attr(xml, &tree.nodes[data], "uri").unwrap_or_default();
        if !uri.ends_with("/picture") {
            return Ok(None);
        }
        let Some(blip) = tree.find(data, "blip") else {
            return Ok(None);
        };
        let attrs = xml::tag_attrs(tree.nodes[blip].tag(xml), self.part)?;
        if xml::get(&attrs, "link").is_some() {
            return Ok(None);
        }
        let Some(embed) = xml::get(&attrs, "embed") else {
            return Ok(None);
        };
        let Some(rel) = self.rels.iter().find(|r| r.id == embed && !r.external) else {
            return Ok(None);
        };
        let Ok(name) = resolve_target(Some(self.part), &rel.target) else {
            return Ok(None);
        };
        let Some(bytes) = self.package.part(&name) else {
            return Ok(None);
        };
        let key = media_key(&name);
        if !self.doc.media.contains_key(&key) {
            let content_type = self
                .package
                .content_type(&name)
                .unwrap_or("application/octet-stream")
                .to_string();
            self.doc.media.insert(
                key.clone(),
                Media {
                    content_type,
                    bytes: Arc::from(bytes),
                },
            );
        }
        let extent = tree.find(inline, "extent");
        let size = |a: &str| {
            extent
                .and_then(|e| xml::attr(xml, &tree.nodes[e], a))
                .and_then(|v| v.parse::<Emu>().ok())
                .unwrap_or(0)
                .clamp(0, 27_273_042_316_900)
        };
        let description = tree
            .find(inline, "docPr")
            .and_then(|d| xml::attr(xml, &tree.nodes[d], "descr"))
            .unwrap_or_default();
        Ok(Some(Image {
            media: key,
            width: size("cx"),
            height: size("cy"),
            description,
            origin: Some(Arc::from(raw)),
        }))
    }

    // -----------------------------------------------------------------------
    // Tables

    fn table(&mut self, parent: Container, n: &Node, lead: usize) -> Result<BlockId, Error> {
        let xml = self.xml;
        let w = self.w.clone();
        let kids = xml::children(xml, n, self.part)?;
        let as_opaque = |this: &mut Self| -> Result<BlockId, Error> {
            let text = this.display_text_of(n)?;
            let block = Block::Opaque(Opaque {
                kind: "table".into(),
                text,
                raw: Arc::from(n.text(xml)),
            });
            this.add(parent, n, lead, block, String::new(), Vec::new())
        };
        if self.depth >= MAX_TABLE_DEPTH {
            return as_opaque(self);
        }
        // Check the shape before anything is added to the document.
        let mut rows = Vec::new();
        for k in &kids {
            if k.is(w.p(), "tr") {
                let cells = xml::children(xml, k, self.part)?;
                if cells
                    .iter()
                    .any(|c| !(c.is(w.p(), "tc") || c.is(w.p(), "trPr") || c.is(w.p(), "tblPrEx")))
                {
                    return as_opaque(self);
                }
                rows.push((k.clone(), cells));
            } else if !(k.is(w.p(), "tblPr") || k.is(w.p(), "tblGrid")) {
                return as_opaque(self);
            }
        }
        let first_row = kids
            .iter()
            .find(|k| k.is(w.p(), "tr"))
            .map_or(n.inner_end, |k| k.start);
        let end_tbl = format!("</{}>", w.q("tbl"));
        let origin = format!(
            "{}{}{end_tbl}",
            xml::open_tag(n.tag(xml)),
            &xml[n.tag_end.max(n.start)..first_row.max(n.tag_end)]
        );
        let grid = read_grid(&origin, &w, self.part)?;
        let mut table = Table {
            grid,
            rows: Vec::new(),
            origin: Some(Arc::from(origin.as_str())),
        };
        // (cell id, content nodes, content start, content end)
        let mut contents = Vec::new();
        for (tr, cells) in &rows {
            let first_cell = cells
                .iter()
                .find(|c| c.is(w.p(), "tc"))
                .map_or(tr.inner_end, |c| c.start);
            let row_origin = format!(
                "{}{}</{}>",
                xml::open_tag(tr.tag(xml)),
                &xml[tr.tag_end.min(first_cell)..first_cell],
                w.q("tr")
            );
            let mut row = Row {
                cells: Vec::new(),
                origin: Some(Arc::from(row_origin.as_str())),
            };
            for tc in cells.iter().filter(|c| c.is(w.p(), "tc")) {
                let inner = xml::children(xml, tc, self.part)?;
                let tcpr = inner.iter().find(|c| c.is(w.p(), "tcPr"));
                let content_start = tcpr.map_or(tc.tag_end, |p| p.end);
                let cell_origin = format!(
                    "{}{}</{}>",
                    xml::open_tag(tc.tag(xml)),
                    tcpr.map_or("", |p| p.text(xml)),
                    w.q("tc")
                );
                let (span, v_merge, width) = match tcpr {
                    Some(p) => read_tcpr(p.text(xml), &w, self.part)?,
                    None => (1, None, None),
                };
                if span == 0 || span > 63 {
                    return as_opaque(self);
                }
                let id = self.doc.new_cell_id();
                row.cells.push(Cell {
                    id,
                    blocks: Vec::new(),
                    span,
                    v_merge,
                    width,
                    origin: Some(Arc::from(cell_origin.as_str())),
                });
                let nodes: Vec<Node> = inner.into_iter().filter(|c| !c.is(w.p(), "tcPr")).collect();
                contents.push((id, nodes, content_start, tc.inner_end.max(content_start)));
            }
            table.rows.push(row);
        }
        let id = self.add(
            parent,
            n,
            lead,
            Block::Table(table),
            String::new(),
            Vec::new(),
        )?;
        self.depth += 1;
        for (cell, nodes, start, end) in contents {
            let trailing = self.container(Container::Cell(cell), &nodes, start, end)?;
            self.origins.cell_trailing.insert(cell, trailing);
        }
        self.depth -= 1;
        // The snapshot includes the cells' blocks.
        let filled = self.doc.block(id).cloned().expect("just added");
        self.origins
            .blocks
            .get_mut(&id)
            .expect("just added")
            .snapshot = filled;
        Ok(id)
    }
}

/// The page field a field code stands for.
fn page_field(instr: &str) -> Option<PageField> {
    let word = instr.split_whitespace().next()?;
    if word.eq_ignore_ascii_case("PAGE") {
        Some(PageField::Page)
    } else if word.eq_ignore_ascii_case("NUMPAGES") {
        Some(PageField::PageCount)
    } else {
        None
    }
}

/// Which of a field's runs gives its result the look: the first with text.
pub(crate) fn field_format_run(tree: &Tree, runs: &[usize], w: &W) -> usize {
    let shows = |i: &&usize| tree.child(**i, w.p(), "t").is_some();
    *runs.iter().find(shows).unwrap_or(&runs[0])
}

/// The key under which a part's bytes are kept in [`Doc::media`].
pub(crate) fn media_key(part: &str) -> String {
    part.to_string()
}

/// Column widths from the `w:tblGrid` in a table origin.
pub(crate) fn read_grid(origin: &str, w: &W, part: &str) -> Result<Vec<Twips>, Error> {
    let root = xml::root(origin, part)?;
    let mut grid = Vec::new();
    for k in xml::children(origin, &root, part)? {
        if k.is(w.p(), "tblGrid") {
            for col in xml::children(origin, &k, part)? {
                if col.is(w.p(), "gridCol") {
                    grid.push(props::int(xml::attr(origin, &col, "w").as_deref()).unwrap_or(0));
                }
            }
        }
    }
    Ok(grid)
}

/// Span, vertical merge and width from a `w:tcPr`.
pub(crate) fn read_tcpr(
    tcpr: &str,
    w: &W,
    part: &str,
) -> Result<(u32, Option<VMerge>, Option<Twips>), Error> {
    let root = xml::root(tcpr, part)?;
    let (mut span, mut merge, mut width) = (1, None, None);
    for k in xml::children(tcpr, &root, part)? {
        if k.prefix != w.p() {
            continue;
        }
        let attrs = xml::tag_attrs(k.tag(tcpr), part)?;
        match k.local.as_str() {
            "gridSpan" => span = props::uint(xml::get(&attrs, "val")).unwrap_or(1),
            "vMerge" => {
                merge = Some(match xml::get(&attrs, "val") {
                    Some("restart") => VMerge::Restart,
                    _ => VMerge::Continue,
                })
            }
            "tcW" => {
                if matches!(xml::get(&attrs, "type"), None | Some("dxa")) {
                    width = props::int(xml::get(&attrs, "w"));
                }
            }
            _ => {}
        }
    }
    Ok((span, merge, width))
}

/// Builds paragraph text from pieces, giving objects without a format the
/// format of the nearest text.
fn assemble(mut pieces: Vec<Piece>) -> RichText {
    let formats: Vec<Option<CharFormat>> = pieces
        .iter()
        .map(|p| match p {
            Piece::Text(_, f) => Some(f.clone()),
            Piece::Object(_, f, _) => f.clone(),
        })
        .collect();
    for (i, p) in pieces.iter_mut().enumerate() {
        if let Piece::Object(_, f @ None, link) = p {
            let near = formats[..i]
                .iter()
                .rev()
                .chain(formats[i + 1..].iter())
                .flatten()
                .next()
                .cloned()
                .unwrap_or_default();
            *f = Some(CharFormat {
                link: link.clone(),
                ..near
            });
        }
    }
    let mut text = RichText::default();
    for p in pieces {
        match p {
            Piece::Text(s, f) => text.push_str(&s, f),
            Piece::Object(o, f, _) => text.push_object(o, f.unwrap_or_default()),
        }
    }
    text
}

/// The page setup in a `w:sectPr`.
pub(crate) fn read_page(sect: &str, w: &W, part: &str) -> Result<PageSetup, Error> {
    let mut page = PageSetup::a4();
    let root = xml::root(sect, part)?;
    for k in xml::children(sect, &root, part)? {
        if k.prefix != w.p() {
            continue;
        }
        let attrs = xml::tag_attrs(k.tag(sect), part)?;
        let get = |a: &str| props::int(xml::get(&attrs, a));
        match k.local.as_str() {
            "pgSz" => {
                page.width = get("w").unwrap_or(page.width);
                page.height = get("h").unwrap_or(page.height);
                page.landscape = xml::get(&attrs, "orient") == Some("landscape");
            }
            "pgMar" => {
                page.top = get("top").unwrap_or(page.top);
                page.right = get("right").unwrap_or(page.right);
                page.bottom = get("bottom").unwrap_or(page.bottom);
                page.left = get("left").unwrap_or(page.left);
                page.header = get("header").unwrap_or(page.header);
                page.footer = get("footer").unwrap_or(page.footer);
                page.gutter = get("gutter").unwrap_or(page.gutter);
            }
            "titlePg" => page.first_page = props::toggle(xml::get(&attrs, "val")),
            _ => {}
        }
    }
    Ok(page)
}
