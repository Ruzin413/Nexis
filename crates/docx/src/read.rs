//! Reads `word/document.xml` into the model.
//!
//! The body is read element by element; each paragraph is parsed on its own
//! as a small tree. For every block the byte range it came from, the markup
//! in front of it and a snapshot of what was read are kept in [`Origins`],
//! so that saving can copy unchanged blocks verbatim.
//!
//! What the model cannot represent becomes an [`Opaque`] object or block
//! holding the original markup:
//! - Tracked insertions, deletions and moves are ordinary text and objects
//!   whose formatting says who changed them; see `ed_model::doc`.
//! - Comment anchors, bookmarks, permission ranges and the edges of moved
//!   ranges are invisible objects; a comment reference is one too.
//! - A PAGE or NUMPAGES field, simple or complex, is one object (see
//!   [`PageField`]) showing the number that was last saved.
//! - Any other complex field's code (from `begin` to `separate`) and its `end` are
//!   invisible objects; its result is ordinary text. A simple field is one
//!   object showing its result.
//! - Footnote and endnote references are objects showing their number. The
//!   notes and comments themselves are read in `stories.rs`.
//! - A content control that holds one piece of text is a
//!   [`Control`](ed_model::doc::Control), also when it is around a whole
//!   paragraph. A watermark of text is a
//!   [`Watermark`](ed_model::doc::Watermark).
//! - Other content controls, smart tags, custom XML, equations, groups of shapes
//!   and drawings in the old format are objects showing their text. The text
//!   of a simple shape is a story of its own.
//! - Custom XML around blocks and anything else unknown are opaque blocks.
//!   Bookmark and comment anchors between blocks are read into the paragraph
//!   that follows them; before a table they stay markup.
//! - A content control around paragraphs and tables, which is how Word
//!   inserts page numbers and tables of contents, is read through: its
//!   blocks are ordinary blocks and its tags are markup between them. A
//!   locked or bound one that is more than a field is an opaque block.
//! - Tables whose rows hold anything but cells, or that nest deeper than 32,
//!   are opaque blocks.
//! - Spelling-state markers (`w:proofErr`) and `w:lastRenderedPageBreak`
//!   are caches Word rebuilds; an edited paragraph leaves them out.

mod drawing;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use ed_model::doc::*;
use ed_opc::{Package, Relationship, resolve_target};

use crate::props::{self, W};
use crate::xml::{self, Node, Tree};
use crate::{Error, control, watermark};

const MAX_TABLE_DEPTH: usize = 32;

/// Where a block came from.
#[derive(Clone, Debug)]
pub(crate) struct OrigBlock {
    pub range: Range<usize>,
    /// Markup between the previous block and this one.
    pub leading: Range<usize>,
    /// Whether the markers in `leading` were read into the paragraph.
    pub lifted: bool,
    /// The block as read.
    pub snapshot: Block,
    /// A paragraph's start tag, as an open tag.
    pub start_tag: String,
    /// `w:pPr` children the model leaves to the file: a section break, as
    /// (local name, markup).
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
    /// The same for the text of a shape.
    pub box_trailing: HashMap<BoxId, Range<usize>>,
    /// The blocks of each container as read.
    pub containers: HashMap<Container, Vec<BlockId>>,
    /// Start and end tags of content controls that were read through, in
    /// the markup between blocks.
    pub wrappers: Vec<Wrapper>,
}

/// The start tags and the end tags of a content control.
pub(crate) type Wrapper = [Range<usize>; 2];

/// Properties of a content control that Word would not let the user edit
/// like other text, or that the text depends on.
const BOUND: &[&str] = &[
    "lock",
    "dataBinding",
    "showingPlcHdr",
    "checkbox",
    "comboBox",
    "dropDownList",
    "date",
    "picture",
    "equation",
    "citation",
    "group",
    "repeatingSection",
    "repeatingSectionItem",
];

/// An open complex field whose code is being collected.
struct Code {
    depth: u32,
    raw: String,
    instr: String,
    around: Around,
}

/// The elements around runs that are formatting in the model.
#[derive(Clone, Default)]
struct Around {
    link: Option<Link>,
    inserted: Option<Arc<Revision>>,
    deleted: Option<Arc<Revision>>,
}

impl Around {
    fn apply(&self, f: &mut CharFormat) {
        f.link = self.link.clone();
        f.inserted = self.inserted.clone();
        f.deleted = self.deleted.clone();
    }
}

/// They live as long as one paragraph is read.
#[allow(clippy::large_enum_variant)]
enum Piece {
    Text(String, CharFormat),
    Object(Inline, CharFormat),
    /// An object that is not in a run. It takes the format of the nearest
    /// text, apart from what is around it.
    Bare(Inline, Around),
    /// The same with the look of its first letters.
    Equation(Inline, Around, CharFormat),
}

pub(crate) struct Reader<'a> {
    pub xml: &'a str,
    pub w: W,
    pub part: &'a str,
    pub rels: &'a [Relationship],
    pub package: &'a Package,
    pub doc: &'a mut Doc,
    pub origins: Origins,
    /// For the first paragraph read: whose comment it is.
    pub comment: Option<Arc<CommentInfo>>,
    code: Option<Code>,
    footnotes: u32,
    endnotes: u32,
    depth: usize,
    /// In the text of a shape.
    boxed: bool,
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
        "bookmarkStart" | "bookmarkEnd" => "bookmark",
        "permStart" | "permEnd" => "permission",
        "moveFromRangeStart" | "moveFromRangeEnd" | "moveToRangeStart" | "moveToRangeEnd" => {
            "move range"
        }
        "annotationRef" => COMMENT_MARK,
        "footnoteRef" | "endnoteRef" => NOTE_NUMBER,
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
            comment: None,
            code: None,
            footnotes: 0,
            endnotes: 0,
            depth: 0,
            boxed: false,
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
        let flat = self.read_through(nodes, 0)?;
        let mut tags = Vec::new();
        let nodes = match &flat {
            Some((nodes, wrappers)) => {
                self.origins.wrappers.extend(wrappers.iter().cloned());
                tags = wrappers.concat();
                nodes
            }
            None => nodes,
        };
        let mut marks: Vec<&Node> = Vec::new();
        for n in nodes {
            if n.prefix == self.w.p() && MARKUP.contains(&n.local.as_str()) {
                marks.push(n);
                continue;
            }
            let marks = std::mem::take(&mut marks);
            let id = if n.is(self.w.p(), "p") {
                let tagged = |t: &Range<usize>| lead <= t.start && t.end <= n.start;
                let lift = !marks.is_empty() && !tags.iter().any(tagged);
                self.paragraph(parent, n, lead, if lift { &marks } else { &[] })?
            } else if n.is(self.w.p(), "tbl") {
                self.table(parent, n, lead)?
            } else {
                let field = match n.is(self.w.p(), "sdt") {
                    true => self.block_control(n)?,
                    false => None,
                };
                let (block, start_tag) = match field {
                    Some((p, start_tag)) => (Block::Paragraph(p), start_tag),
                    None => {
                        let text = self.display_text_of(n)?;
                        let opaque = Block::Opaque(Opaque {
                            kind: kind_of(&n.local).to_string(),
                            text,
                            raw: Arc::from(n.text(self.xml)),
                        });
                        (opaque, String::new())
                    }
                };
                self.add(parent, n, lead, block, start_tag, Vec::new())?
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
    ) -> Result<Option<(Vec<Node>, Vec<Wrapper>)>, Error> {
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
    /// holds nothing but blocks the model knows. A control that is locked,
    /// bound to other data or showing a placeholder is a field or stays
    /// whole.
    #[allow(clippy::type_complexity)]
    fn control(&self, n: &Node, depth: usize) -> Result<Option<(Vec<Node>, Vec<Wrapper>)>, Error> {
        let w = self.w.p();
        if !n.is(w, "sdt") {
            return Ok(None);
        }
        let kids = xml::children(self.xml, n, self.part)?;
        if let Some(pr) = kids.iter().find(|k| k.is(w, "sdtPr")) {
            let held = xml::children(self.xml, pr, self.part)?;
            if held.iter().any(|k| BOUND.contains(&k.local.as_str())) {
                return Ok(None);
            }
        }
        let Some(content) = kids.iter().find(|k| k.is(w, "sdtContent")) else {
            return Ok(None);
        };
        let mut blocks = xml::children(self.xml, content, self.part)?;
        let mut tags = vec![[n.start..content.tag_end, content.inner_end..n.end]];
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
                lifted: false,
                snapshot,
                start_tag,
                extra,
            },
        );
        Ok(id)
    }

    /// A content control around one paragraph that holds only text: the
    /// paragraph with the control in it, and the paragraph's start tag.
    fn block_control(&self, n: &Node) -> Result<Option<(Paragraph, String)>, Error> {
        let (xml, w) = (self.xml, self.w.p());
        let kids = xml::children(xml, n, self.part)?;
        let Some(content) = kids.iter().find(|k| k.is(w, "sdtContent")) else {
            return Ok(None);
        };
        let blocks = xml::children(xml, content, self.part)?;
        let [p] = &blocks[..] else { return Ok(None) };
        if !p.is(w, "p") {
            return Ok(None);
        }
        let tree = Tree::parse(xml, p.range(), self.part)?;
        let mut format = ParaFormat::default();
        let mut inner = String::new();
        for k in tree.children(tree.top[0]) {
            if !k.is(w, "pPr") {
                inner.push_str(k.text(xml));
            }
        }
        if let Some(at) = tree.child(tree.top[0], w, "pPr") {
            let extra;
            (format, extra) = self.ppr(&tree, at)?;
            if !extra.is_empty() {
                return Ok(None);
            }
        }
        // The same control inside the paragraph.
        let raw = xml::splice(
            n.text(xml),
            vec![(
                content.tag_end - n.start..content.inner_end - n.start,
                inner,
            )],
        );
        let tree = Tree::parse(&raw, 0..raw.len(), self.part)?;
        let Some((control, look)) = self.field(&raw, &tree, tree.top[0])? else {
            return Ok(None);
        };
        let mut text = RichText::default();
        text.push_object(control, look);
        let p = Paragraph { text, format };
        Ok(Some((p, xml::open_tag(blocks[0].tag(xml)))))
    }

    /// The content control `i` of a tree over `xml` with its format, if it
    /// holds only text.
    fn field(
        &self,
        xml: &str,
        tree: &Tree,
        i: usize,
    ) -> Result<Option<(Inline, CharFormat)>, Error> {
        let found = control::read(xml, tree, i, &self.w, self.part)?;
        let Some((mut control, runs)) = found else {
            return Ok(None);
        };
        let format = match runs.first() {
            Some(r) => self.run_format_in(xml, tree, *r)?,
            None => CharFormat::default(),
        };
        control.origin = Some(Arc::from(tree.nodes[i].text(xml)));
        Ok(Some((Inline::Control(control), format)))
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

    /// `marks` are markers in front of the paragraph that go into it.
    fn paragraph(
        &mut self,
        parent: Container,
        n: &Node,
        lead: usize,
        marks: &[&Node],
    ) -> Result<BlockId, Error> {
        let xml = self.xml;
        let tree = Tree::parse(xml, n.range(), self.part)?;
        let p = tree.top[0];
        let mut format = ParaFormat::default();
        let mut extra = Vec::new();
        let mut pieces = Vec::new();
        let mut kids = tree.nodes[p].children.clone();
        if let Some(at) = tree.child(p, self.w.p(), "pPr") {
            (format, extra) = self.ppr(&tree, at)?;
            kids.retain(|c| !tree.nodes[*c].is(self.w.p(), "pPr"));
        }
        format.comment = self.comment.take();
        for m in marks {
            let tree = Tree::parse(xml, m.range(), self.part)?;
            self.inlines(&tree, &tree.top, &Around::default(), &mut pieces)?;
        }
        self.inlines(&tree, &kids, &Around::default(), &mut pieces)?;
        // A field code that goes on in the next paragraph.
        if let Some(code) = &mut self.code
            && !code.raw.is_empty()
        {
            let raw = std::mem::take(&mut code.raw);
            let around = code.around.clone();
            pieces.push(Piece::Bare(opaque("field", String::new(), &raw), around));
        }
        let text = assemble(pieces);
        let block = Block::Paragraph(Paragraph { text, format });
        let start_tag = xml::open_tag(n.tag(xml));
        let id = self.add(parent, n, lead, block, start_tag, extra)?;
        if let Some(o) = self.origins.blocks.get_mut(&id) {
            o.lifted = !marks.is_empty();
        }
        Ok(id)
    }

    /// Paragraph properties, and the children the model leaves to the file.
    fn ppr(&self, tree: &Tree, i: usize) -> Result<(ParaFormat, Vec<(String, String)>), Error> {
        let (xml, w) = (self.xml, self.w.p());
        let n = &tree.nodes[i];
        let mut extra = Vec::new();
        let mut cut = Vec::new();
        let mut mark = None;
        let mut change = None;
        for c in tree.children(i) {
            if c.is(w, "sectPr") {
                extra.push((c.local.clone(), c.text(xml).to_string()));
            } else if c.is(w, "rPr") {
                mark = Some(Arc::new(self.mark_format(c.text(xml))?));
            } else if c.is(w, "pPrChange") {
                let old = xml::children(xml, c, self.part)?;
                let old = old.iter().find(|k| k.is(w, "pPr"));
                let old = match old {
                    Some(o) => {
                        let mut f = props::read_ppr(o.text(xml), &self.w, self.part)?;
                        f.origin = Some(Arc::from(o.text(xml)));
                        f
                    }
                    None => ParaFormat::default(),
                };
                let revision = self.revision(c.tag(xml), false)?;
                change = Some(Arc::new(ParaChange { revision, old }));
            } else {
                continue;
            }
            cut.push((c.start - n.start..c.end - n.start, String::new()));
        }
        let origin = xml::splice(n.text(xml), cut);
        let mut f = props::read_ppr(&origin, &self.w, self.part)?;
        f.origin = Some(Arc::from(origin.as_str()));
        f.mark = mark;
        f.change = change;
        Ok((f, extra))
    }

    /// Who made a tracked change, from its start tag.
    fn revision(&self, tag: &str, moved: bool) -> Result<Revision, Error> {
        let attrs = xml::tag_attrs(tag, self.part)?;
        Ok(Revision {
            author: xml::get(&attrs, "author").unwrap_or_default().to_string(),
            date: xml::get(&attrs, "date").map(str::to_string),
            moved,
            origin: Some(Arc::from(xml::open_tag(tag).as_str())),
        })
    }

    /// Takes a tracked change out of a `w:rPr`.
    fn split_change(&self, rpr: &str) -> Result<(String, Option<FormatChange>), Error> {
        let root = xml::root(rpr, self.part)?;
        let kids = xml::children(rpr, &root, self.part)?;
        let Some(c) = kids.iter().find(|k| k.is(self.w.p(), "rPrChange")) else {
            return Ok((rpr.to_string(), None));
        };
        let old = xml::children(rpr, c, self.part)?;
        let old = old.iter().find(|k| k.is(self.w.p(), "rPr"));
        let old = match old {
            Some(o) => {
                let mut f = props::read_rpr(o.text(rpr), &self.w, self.part)?;
                f.origin = Some(Arc::from(o.text(rpr)));
                f
            }
            None => CharFormat::default(),
        };
        let revision = self.revision(c.tag(rpr), false)?;
        let rest = xml::splice(rpr, vec![(c.range(), String::new())]);
        Ok((rest, Some(FormatChange { revision, old })))
    }

    /// The format of a paragraph mark, from the `w:rPr` in a `w:pPr`.
    fn mark_format(&self, rpr: &str) -> Result<CharFormat, Error> {
        let (rpr, change) = self.split_change(rpr)?;
        let root = xml::root(&rpr, self.part)?;
        let mut f = CharFormat::default();
        let mut cut = Vec::new();
        for k in xml::children(&rpr, &root, self.part)? {
            if k.prefix != self.w.p() {
                continue;
            }
            let moved = k.local.starts_with("move");
            let slot = match k.local.as_str() {
                "ins" | "moveTo" => &mut f.inserted,
                "del" | "moveFrom" => &mut f.deleted,
                _ => continue,
            };
            *slot = Some(Arc::new(self.revision(k.tag(&rpr), moved)?));
            cut.push((k.range(), String::new()));
        }
        let tracked = change.is_some() || !cut.is_empty();
        let rest = xml::splice(&rpr, cut);
        let mut out = props::read_rpr(&rest, &self.w, self.part)?;
        out.inserted = f.inserted;
        out.deleted = f.deleted;
        out.change = change.map(Arc::new);
        if !(tracked && props::is_bare(&rest)) {
            out.origin = Some(Arc::from(rest.as_str()));
        }
        Ok(out)
    }

    /// Reads neighbouring children of a paragraph, link or tracked change.
    fn inlines(
        &mut self,
        tree: &Tree,
        kids: &[usize],
        around: &Around,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), Error> {
        let mut next = 0;
        while let Some(&c) = kids.get(next) {
            if self.code.is_none()
                && let Some((field, mut format, count)) =
                    self.complex_page_field(tree, &kids[next..])?
            {
                around.apply(&mut format);
                pieces.push(Piece::Object(field, format));
                next += count;
                continue;
            }
            next += 1;
            self.inline(tree, c, around, pieces)?;
        }
        Ok(())
    }

    /// Reads one child of a paragraph, link or tracked change.
    fn inline(
        &mut self,
        tree: &Tree,
        i: usize,
        around: &Around,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), Error> {
        let xml = self.xml;
        let n = &tree.nodes[i];
        let raw = n.text(xml);
        let is_w = n.prefix == self.w.p();
        let change = is_w && matches!(n.local.as_str(), "ins" | "del" | "moveTo" | "moveFrom");
        if self.code.is_some() {
            if is_w && n.local == "r" {
                self.field_run(tree, i, around, pieces)?;
                return Ok(());
            }
            // A change around part of a field code stays inside the code.
            if !(change && tree.find(i, "fldChar").is_some()) {
                if let Some(code) = &mut self.code {
                    code.raw.push_str(raw);
                }
                return Ok(());
            }
        }
        let object =
            |kind: &str, text: String| Piece::Bare(opaque(kind, text, raw), around.clone());
        if !is_w {
            let shown = object(kind_of(&n.local), self.display_text(tree, i));
            pieces.push(match shown {
                Piece::Bare(o, around) if o.equation().is_some() => {
                    let look = crate::equation::own_format(raw, &self.w);
                    Piece::Equation(o, around, look)
                }
                other => other,
            });
            return Ok(());
        }
        if change {
            let moved = n.local.starts_with("move");
            let revision = Some(Arc::new(self.revision(n.tag(xml), moved)?));
            let mut inner = around.clone();
            match n.local.as_str() {
                "ins" | "moveTo" => inner.inserted = revision,
                _ => inner.deleted = revision,
            }
            return self.inlines(tree, &n.children, &inner, pieces);
        }
        match n.local.as_str() {
            "r" => self.run(tree, i, around, pieces)?,
            "hyperlink" => match self.link(n)? {
                Some(l) => {
                    let inner = Around {
                        link: Some(l),
                        ..around.clone()
                    };
                    self.inlines(tree, &n.children, &inner, pieces)?;
                }
                None => pieces.push(object("hyperlink", self.display_text(tree, i))),
            },
            "proofErr" => {}
            // The field in it is the citation; Word knows it by that.
            "sdt" if let Some(content) = crate::sources::citation(tree, i, &self.w) => {
                self.inlines(tree, &tree.nodes[content].children, around, pieces)?;
            }
            "sdt" => {
                if let Some(mut mark) = watermark::in_control(xml, tree, i, &self.w) {
                    mark.origin = Some(Arc::from(raw));
                    pieces.push(Piece::Bare(Inline::Watermark(mark), around.clone()));
                } else if let Some((control, mut format)) = self.field(xml, tree, i)? {
                    around.apply(&mut format);
                    pieces.push(Piece::Object(control, format));
                } else {
                    pieces.push(object("content control", self.display_text(tree, i)));
                }
            }
            "fldSimple"
                if let Some(field) = xml::attr(xml, n, "instr").and_then(|s| page_field(&s))
                    && !n.children.is_empty()
                    && tree
                        .children(i)
                        .all(|c| c.is(self.w.p(), "r") && !c.children.is_empty()) =>
            {
                let mut format =
                    self.run_format(tree, field_format_run(tree, &n.children, &self.w))?;
                around.apply(&mut format);
                let shown = self.display_text(tree, i);
                pieces.push(Piece::Object(field.with_markup(shown, raw), format));
            }
            "commentRangeStart" | "commentRangeEnd" if let Some(id) = id_of(xml, n) => {
                let id = CommentId(id);
                let anchor = if n.local == "commentRangeStart" {
                    Anchor::CommentStart(id)
                } else {
                    Anchor::CommentEnd(id)
                };
                let object = anchor.with_markup(String::new(), raw);
                pieces.push(Piece::Bare(object, around.clone()));
            }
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
        around: &Around,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), Error> {
        let xml = self.xml;
        let w = self.w.clone();
        let n = &tree.nodes[i];
        if tree.children(i).any(|c| c.is(w.p(), "fldChar")) {
            return self.field_run(tree, i, around, pieces);
        }
        let start_tag = xml::open_tag(n.tag(xml));
        let end_tag = format!("</{}>", w.q("r"));
        let rpr = tree.child(i, w.p(), "rPr").map(|r| tree.nodes[r].text(xml));
        let mut format = self.run_format(tree, i)?;
        around.apply(&mut format);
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
                Piece::Object(opaque(kind, shown, &whole(child)), format.clone())
            };
            match local {
                "rPr" | "lastRenderedPageBreak" => {}
                "t" | "delText" if local == "t" || around.deleted.is_some() => {
                    let s = t_text(xml, child, self.part)?;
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
                        Some("column") if !clear => text.push(COLUMN_BREAK),
                        None | Some("textWrapping") if clear => text.push(WRAP_BREAK),
                        None | Some("textWrapping") => text.push(LINE_BREAK),
                        _ => {
                            flush(&mut text, pieces);
                            pieces.push(as_object("break", String::new()));
                        }
                    }
                }
                "drawing" => {
                    flush(&mut text, pieces);
                    match self.drawing(tree, c, &whole(child))? {
                        Some(o) => pieces.push(Piece::Object(o, format.clone())),
                        None => pieces.push(as_object("drawing", String::new())),
                    }
                }
                "pict" if let Some(mut mark) = watermark::read(xml, tree, c) => {
                    flush(&mut text, pieces);
                    mark.origin = Some(Arc::from(whole(child).as_str()));
                    pieces.push(Piece::Object(Inline::Watermark(mark), format.clone()));
                }
                "pict" | "object" if let Some(o) = self.special(tree, c, &whole(child)) => {
                    flush(&mut text, pieces);
                    pieces.push(Piece::Object(o, format.clone()));
                }
                "footnoteReference" | "endnoteReference" => {
                    flush(&mut text, pieces);
                    let (kind, count) = match local {
                        "footnoteReference" => (NoteKind::Footnote, &mut self.footnotes),
                        _ => (NoteKind::Endnote, &mut self.endnotes),
                    };
                    let attrs = xml::tag_attrs(child.tag(xml), self.part)?;
                    let own = xml::get(&attrs, "customMarkFollows");
                    if own.is_some_and(|v| props::toggle(Some(v))) {
                        // The rest of the run is the mark: Word needs both
                        // in one run.
                        let rest = n.children.iter().skip_while(|r| **r != c);
                        let rest: String = rest.map(|r| tree.nodes[*r].text(xml)).collect();
                        let raw = format!("{start_tag}{}{rest}{end_tag}", rpr.unwrap_or(""));
                        let mut mark = String::new();
                        for t in tree.children(i).filter(|t| t.is(w.p(), "t")) {
                            if t.start > child.start {
                                mark.push_str(&t_text(xml, t, self.part)?);
                            }
                        }
                        let anchor = id_of(xml, child).map(|id| Anchor::Note(NoteId { kind, id }));
                        let object = match anchor {
                            Some(a) => a.with_markup(mark, &raw),
                            None => opaque(kind_of(local), mark, &raw),
                        };
                        // Never let an id in the mark pass for the note's.
                        let object = match object.anchor() == anchor {
                            true => object,
                            false => opaque("note", String::new(), &raw),
                        };
                        pieces.push(Piece::Object(object, format.clone()));
                        return Ok(());
                    }
                    *count += 1;
                    let shown = note_label(kind, *count);
                    pieces.push(match id_of(xml, child) {
                        Some(id) => Piece::Object(
                            Anchor::Note(NoteId { kind, id }).with_markup(shown, &whole(child)),
                            format.clone(),
                        ),
                        None => as_object(kind_of(local), shown),
                    });
                }
                "commentReference" if let Some(id) = id_of(xml, child) => {
                    flush(&mut text, pieces);
                    let anchor = Anchor::Comment(CommentId(id));
                    let object = anchor.with_markup(String::new(), &whole(child));
                    pieces.push(Piece::Object(object, format.clone()));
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
                    if child.local == "AlternateContent"
                        && let Some(o) = self.drawing(tree, c, &whole(child))?
                    {
                        pieces.push(Piece::Object(o, format.clone()));
                        continue;
                    }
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

    /// The formatting of a run, without what is around it.
    fn run_format(&self, tree: &Tree, i: usize) -> Result<CharFormat, Error> {
        self.run_format_in(self.xml, tree, i)
    }

    /// The same for a tree over markup of its own.
    fn run_format_in(&self, xml: &str, tree: &Tree, i: usize) -> Result<CharFormat, Error> {
        let w = &self.w;
        let rpr = tree.child(i, w.p(), "rPr").map(|r| tree.nodes[r].text(xml));
        let start_tag = xml::open_tag(tree.nodes[i].tag(xml));
        let run = |rpr: &str| -> Arc<str> {
            Arc::from(format!("{start_tag}{rpr}</{}>", w.q("r")).as_str())
        };
        let Some(rpr) = rpr else {
            return Ok(CharFormat {
                origin: Some(run("")),
                ..CharFormat::default()
            });
        };
        if !rpr.contains("rPrChange") {
            let mut format = props::read_rpr(rpr, w, self.part)?;
            format.origin = Some(run(rpr));
            return Ok(format);
        }
        let (rest, change) = self.split_change(rpr)?;
        let mut format = props::read_rpr(&rest, w, self.part)?;
        format.origin = Some(run(&rest));
        format.change = change.map(|mut c| {
            let old = c.old.origin.as_deref().unwrap_or("");
            c.old.origin = Some(run(old));
            Arc::new(c)
        });
        Ok(format)
    }

    /// A complex PAGE or NUMPAGES field that starts with the first of
    /// `kids` and is made of whole runs: the object, and how many of `kids`
    /// it takes.
    fn complex_page_field(
        &self,
        tree: &Tree,
        kids: &[usize],
    ) -> Result<Option<(Inline, CharFormat, usize)>, Error> {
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
                    (At::Code, "instrText" | "delInstrText", _) => {
                        instr.push_str(&xml::text_in(xml, c.inner(), self.part)?);
                        At::Code
                    }
                    (At::Code, _, Some("separate")) => At::Result,
                    (At::Result, "t" | "delText", _) => {
                        shown.push_str(&t_text(self.xml, c, self.part)?);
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
                    return Ok(Some((object, format, k + 1)));
                }
                _ => {}
            }
        }
        Ok(None)
    }

    /// A run of a complex field: collects the code from `begin` to
    /// `separate` (or `end`) into one invisible object.
    fn field_run(
        &mut self,
        tree: &Tree,
        i: usize,
        around: &Around,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), Error> {
        let xml = self.xml;
        let w = self.w.clone();
        let n = &tree.nodes[i];
        let mut done = false;
        let mut stray = false;
        let mut instr = String::new();
        for c in tree.children(i) {
            if c.is(w.p(), "instrText") || c.is(w.p(), "delInstrText") {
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
                        around: around.clone(),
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
        let mut format = self.run_format(tree, i)?;
        let raw = n.text(xml);
        match &mut self.code {
            Some(code) => {
                code.raw.push_str(raw);
                code.instr.push_str(&instr);
                if done && let Some(code) = self.code.take() {
                    let word = code.instr.split_whitespace().next().unwrap_or("");
                    let kind = format!("field {word}");
                    let kind = kind.trim_end();
                    code.around.apply(&mut format);
                    pieces.push(Piece::Object(
                        opaque(kind, String::new(), &code.raw),
                        format,
                    ));
                }
            }
            None => {
                let kind = if stray { "field end" } else { "field" };
                around.apply(&mut format);
                pieces.push(Piece::Object(opaque(kind, String::new(), raw), format));
            }
        }
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Tables

    /// Takes the tracked changes `names` out of the properties `props` in
    /// the origin of a table, row or cell. Returns what is left and the
    /// changes.
    fn cut_changes(
        &self,
        origin: &str,
        props: &str,
        names: &[&str],
    ) -> Result<(String, Vec<Cut>), Error> {
        // Most tables have no changes.
        if !names.iter().any(|n| origin.contains(n)) {
            return Ok((origin.to_string(), Vec::new()));
        }
        let root = xml::root(origin, self.part)?;
        let kids = xml::children(origin, &root, self.part)?;
        let Some(pr) = kids.iter().find(|k| k.is(self.w.p(), props)) else {
            return Ok((origin.to_string(), Vec::new()));
        };
        let mut kids = xml::children(origin, pr, self.part)?;
        kids.retain(|k| k.prefix == self.w.p() && names.contains(&k.local.as_str()));
        let mut cuts = Vec::new();
        for k in &kids {
            let old = xml::children(origin, k, self.part)?;
            let old = old.iter().find(|o| o.is(self.w.p(), props));
            cuts.push(Cut {
                name: k.local.clone(),
                revision: self.revision(k.tag(origin), false)?,
                before: xml::splice(
                    origin,
                    vec![(pr.range(), old.map_or("", |o| o.text(origin)).to_string())],
                ),
            });
        }
        let out = kids.iter().map(|k| (k.range(), String::new())).collect();
        Ok((xml::splice(origin, out), cuts))
    }

    /// The tracked changes of a table's own properties.
    fn table_change(&self, origin: String) -> Result<(String, Option<TableChange>), Error> {
        let (now, mut cuts) = self.cut_changes(&origin, "tblPr", &["tblPrChange"])?;
        let Some(cut) = cuts.pop() else {
            return Ok((origin, None));
        };
        let (now, grids) = self.cut_changes(&now, "tblGrid", &["tblGridChange"])?;
        let mut before = cut.before;
        let mut grid = None;
        if !grids.is_empty() {
            let (_, mut old) = self.cut_changes(&before, "tblGrid", &["tblGridChange"])?;
            before = old.pop().map_or(before, |c| c.before);
            grid = Some(read_grid(&before, &self.w, self.part)?);
        }
        let change = TableChange {
            level: TableLevel::Table,
            revision: cut.revision,
            origin: Some(Arc::from(before.as_str())),
            grid,
            cell: None,
        };
        Ok((now, Some(change)))
    }

    /// The tracked changes of a row, for its first cell; those of the
    /// whole row are for its other cells too.
    fn row_track(&self, origin: String) -> Result<(String, CellTrack), Error> {
        let names = ["ins", "del", "trPrChange"];
        let (now, cuts) = self.cut_changes(&origin, "trPr", &names)?;
        let mut track = CellTrack::default();
        for c in cuts {
            match c.name.as_str() {
                "ins" => track.row_inserted = Some(Arc::new(c.revision)),
                "del" => track.row_deleted = Some(Arc::new(c.revision)),
                _ => track.changes.push(TableChange {
                    level: TableLevel::Row,
                    revision: c.revision,
                    origin: Some(Arc::from(self.settled(c.before, "trPr", &names)?)),
                    grid: None,
                    cell: None,
                }),
            }
        }
        Ok((now, track))
    }

    /// Adds the tracked changes of a cell to `track`.
    fn cell_track(&self, origin: String, track: &mut CellTrack) -> Result<String, Error> {
        let names = ["cellIns", "cellDel", "tcPrChange"];
        let (now, cuts) = self.cut_changes(&origin, "tcPr", &names)?;
        for c in cuts {
            match c.name.as_str() {
                "cellIns" => track.inserted = Some(Arc::new(c.revision)),
                "cellDel" => track.deleted = Some(Arc::new(c.revision)),
                _ => {
                    let before = self.settled(c.before, "tcPr", &names)?;
                    let root = xml::root(&before, self.part)?;
                    let kids = xml::children(&before, &root, self.part)?;
                    let old = kids.iter().find(|k| k.is(self.w.p(), "tcPr"));
                    let old = old.map(|p| read_tcpr(p.text(&before), &self.w, self.part));
                    let (span, merge, width) = old.transpose()?.unwrap_or((1, None, None));
                    track.changes.push(TableChange {
                        level: TableLevel::Cell,
                        revision: c.revision,
                        origin: Some(Arc::from(before.as_str())),
                        grid: None,
                        cell: Some((span.clamp(1, 63), merge, width)),
                    });
                }
            }
        }
        Ok(now)
    }

    /// An origin without the changes `names`.
    fn settled(&self, origin: String, props: &str, names: &[&str]) -> Result<String, Error> {
        Ok(self.cut_changes(&origin, props, names)?.0)
    }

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
        let (origin, mut table_change) = self.table_change(origin)?;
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
            let has_cells = cells.iter().any(|c| c.is(w.p(), "tc"));
            let (row_origin, mut row_track) = match has_cells {
                true => self.row_track(row_origin)?,
                false => (row_origin, CellTrack::default()),
            };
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
                // Table and row changes are kept on the first cell.
                let mut track = row_track.clone();
                row_track.changes.clear();
                track.changes.splice(0..0, table_change.take());
                let cell_origin = self.cell_track(cell_origin, &mut track)?;
                let id = self.doc.new_cell_id();
                row.cells.push(Cell {
                    id,
                    tracked: (!track.is_empty()).then(|| Arc::new(track)),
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

/// A tracked change taken out of the properties of a table, row or cell.
struct Cut {
    name: String,
    revision: Revision,
    /// The whole origin with the properties from before the change.
    before: String,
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

/// The text of a `w:t`. Without `xml:space="preserve"` surrounding white
/// space is dropped; line breaks inside read as spaces, as in Word.
pub(crate) fn t_text(xml: &str, n: &Node, part: &str) -> Result<String, Error> {
    let s = xml::text_in(xml, n.inner(), part)?;
    let preserve = xml::attr(xml, n, "space").as_deref() == Some("preserve");
    let s = if preserve {
        s.as_str()
    } else {
        s.trim_matches([' ', '\t', '\n', '\r'])
    };
    Ok(s.replace("\r\n", " ").replace(['\r', '\n'], " "))
}

/// The number in the `id` attribute of an element.
pub(crate) fn id_of(xml: &str, n: &Node) -> Option<u32> {
    xml::attr(xml, n, "id")?.trim().parse().ok()
}

/// Builds paragraph text from pieces, giving objects without a format the
/// format of the nearest text.
fn assemble(pieces: Vec<Piece>) -> RichText {
    let own = |p: &Piece| match p {
        Piece::Text(_, f) | Piece::Object(_, f) => Some(f.untracked()),
        Piece::Bare(..) | Piece::Equation(..) => None,
    };
    let mut text = RichText::default();
    // The last format before the current piece, or the first in the text.
    let mut near: Option<CharFormat> = None;
    let bare = pieces
        .iter()
        .any(|p| matches!(p, Piece::Bare(..) | Piece::Equation(..)));
    if bare {
        near = pieces.iter().find_map(own);
    }
    for p in pieces {
        if bare && let Some(f) = own(&p) {
            near = Some(f);
        }
        match p {
            Piece::Text(s, f) => text.push_str(&s, f),
            Piece::Object(o, f) => text.push_object(o, f),
            Piece::Equation(o, around, look) => {
                let mut f = near.clone().unwrap_or_default();
                crate::equation::carry(&look, &mut f);
                around.apply(&mut f);
                text.push_object(o, f);
            }
            Piece::Bare(o, around) => {
                let mut f = near.clone().unwrap_or_default();
                around.apply(&mut f);
                text.push_object(o, f);
            }
        }
    }
    text
}

/// The page setup in a `w:sectPr`.
pub(crate) fn read_page(sect: &str, w: &W, part: &str) -> Result<PageSetup, Error> {
    let mut page = PageSetup {
        columns: Columns::default(),
        ..PageSetup::a4()
    };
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
            "pgBorders" => page.borders = borders(sect, &k, w, part)?,
            "titlePg" => page.first_page = props::toggle(xml::get(&attrs, "val")),
            "type" => page.start = section_start(xml::get(&attrs, "val")),
            // Word counts the first number from 0 here.
            "lnNumType" => {
                let n = LineNumbers {
                    start: props::uint(xml::get(&attrs, "start"))
                        .unwrap_or(0)
                        .saturating_add(1),
                    every: props::uint(xml::get(&attrs, "countBy")).unwrap_or(1),
                    distance: get("distance"),
                    restart: match xml::get(&attrs, "restart") {
                        Some("newSection") => LineRestart::Section,
                        Some("continuous") => LineRestart::Never,
                        _ => LineRestart::Page,
                    },
                };
                page.line_numbers = Some(n).filter(LineNumbers::is_valid);
            }
            "pgNumType" => {
                page.first_number = props::uint(xml::get(&attrs, "start"));
                let name = xml::get(&attrs, "fmt");
                page.number_format = name.map_or(PageNumbers::Decimal, page_numbers);
            }
            "cols" => {
                let mut own = Vec::new();
                if xml::get(&attrs, "equalWidth").is_some_and(|v| !props::toggle(Some(v))) {
                    for c in xml::children(sect, &k, part)? {
                        let of = |a| props::int(xml::attr(sect, &c, a).as_deref()).unwrap_or(0);
                        own.push(Column {
                            width: of("w"),
                            gap: of("space"),
                        });
                    }
                }
                let count = props::uint(xml::get(&attrs, "num")).unwrap_or(1);
                let count = u8::try_from(count).unwrap_or(u8::MAX);
                let gap = get("space").unwrap_or(720);
                let mut columns = Columns::custom(&own).unwrap_or(Columns::equal(count, gap));
                columns.gap = gap;
                columns.separator = xml::get(&attrs, "sep").is_some_and(|v| props::toggle(Some(v)));
                if columns.is_valid() {
                    page.columns = columns;
                }
            }
            _ => {}
        }
    }
    if !page.is_valid() {
        // Sizes no page can have: show A4, and leave the file as it is.
        page = PageSetup {
            first_page: page.first_page,
            start: page.start,
            ..PageSetup::a4()
        };
    }
    Ok(page)
}

/// Lines of borders; the first name of each is the one written.
pub(crate) const BORDER_LINES: &[(&str, BorderLine)] = &[
    ("single", BorderLine::Single),
    ("thick", BorderLine::Thick),
    ("double", BorderLine::Double),
    ("triple", BorderLine::Triple),
    ("dotted", BorderLine::Dotted),
    ("dashed", BorderLine::Dashed),
    ("dashSmallGap", BorderLine::Dashed),
    ("dotDash", BorderLine::DotDash),
    ("dotDotDash", BorderLine::DotDotDash),
    ("wave", BorderLine::Wave),
    ("doubleWave", BorderLine::DoubleWave),
    ("thinThickSmallGap", BorderLine::ThinThick),
    ("thinThickMediumGap", BorderLine::ThinThick),
    ("thinThickLargeGap", BorderLine::ThinThick),
    ("thickThinSmallGap", BorderLine::ThickThin),
    ("thickThinMediumGap", BorderLine::ThickThin),
    ("thickThinLargeGap", BorderLine::ThickThin),
];

const BORDER_PAGES: &[(&str, BorderPages)] = &[
    ("allPages", BorderPages::All),
    ("firstPage", BorderPages::First),
    ("notFirstPage", BorderPages::AllButFirst),
];

pub(crate) const BORDER_SIDES: [&str; 4] = ["top", "left", "bottom", "right"];

pub(crate) fn border_line_name(line: BorderLine) -> &'static str {
    let found = BORDER_LINES.iter().find(|(_, l)| *l == line);
    found.map_or("single", |(n, _)| n)
}

pub(crate) fn border_pages_name(pages: BorderPages) -> &'static str {
    let found = BORDER_PAGES.iter().find(|(_, p)| *p == pages);
    found.map_or("allPages", |(n, _)| n)
}

fn borders(xml: &str, n: &Node, w: &W, part: &str) -> Result<PageBorders, Error> {
    let display = xml::attr(xml, n, "display");
    let pages = BORDER_PAGES
        .iter()
        .find(|(name, _)| Some(*name) == display.as_deref());
    let mut out = PageBorders {
        from_edge: xml::attr(xml, n, "offsetFrom").as_deref() == Some("page"),
        pages: pages.map_or(BorderPages::All, |(_, p)| *p),
        ..PageBorders::default()
    };
    for k in xml::children(xml, n, part)? {
        let side = match k.local.as_str() {
            _ if k.prefix != w.p() => continue,
            "top" => &mut out.top,
            "left" => &mut out.left,
            "bottom" => &mut out.bottom,
            "right" => &mut out.right,
            _ => continue,
        };
        let line = props::read_border(&xml::tag_attrs(k.tag(xml), part)?);
        *side = line.or(*side);
    }
    Ok(out)
}

/// A colour such as `FF0000`; `None` for `auto`.
pub(crate) fn hex_color(s: &str) -> Option<u32> {
    let good = s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit());
    good.then(|| u32::from_str_radix(s, 16).ok())?
}

const SECTION_STARTS: &[(&str, SectionStart)] = &[
    ("nextPage", SectionStart::NextPage),
    ("continuous", SectionStart::Continuous),
    ("evenPage", SectionStart::EvenPage),
    ("oddPage", SectionStart::OddPage),
    ("nextColumn", SectionStart::NextColumn),
];

fn section_start(name: Option<&str>) -> SectionStart {
    let found = SECTION_STARTS.iter().find(|(n, _)| Some(*n) == name);
    found.map_or(SectionStart::NextPage, |(_, s)| *s)
}

pub(crate) fn section_start_name(start: SectionStart) -> &'static str {
    let found = SECTION_STARTS.iter().find(|(_, s)| *s == start);
    found.map_or("nextPage", |(n, _)| n)
}

/// `w:fmt` of page numbers, but for the usual one.
pub(crate) const PAGE_NUMBERS: [(PageNumbers, &str); 11] = [
    (PageNumbers::DecimalZero, "decimalZero"),
    (PageNumbers::Dashes, "numberInDash"),
    (PageNumbers::UpperRoman, "upperRoman"),
    (PageNumbers::LowerRoman, "lowerRoman"),
    (PageNumbers::UpperLetter, "upperLetter"),
    (PageNumbers::LowerLetter, "lowerLetter"),
    (PageNumbers::Ordinal, "ordinal"),
    (PageNumbers::Words, "cardinalText"),
    (PageNumbers::Devanagari, "hindiNumbers"),
    (PageNumbers::DevanagariLetters, "hindiVowels"),
    (PageNumbers::DevanagariWords, "hindiCounting"),
];

fn page_numbers(name: &str) -> PageNumbers {
    let known = PAGE_NUMBERS.iter().find(|n| n.1 == name).map(|n| n.0);
    match name {
        "decimal" => PageNumbers::Decimal,
        _ => known.unwrap_or(PageNumbers::Other),
    }
}
