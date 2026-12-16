//! Writes `word/document.xml` from the model, copying every unchanged block
//! from the original text.

use std::collections::{HashMap, HashSet};

use ed_model::doc::*;
use ed_opc::{Package, Relationship, resolve_target};

use crate::props::{self, Edit, W};
use crate::read::{read_grid, read_page, read_tcpr};
use crate::xml;
use crate::{DocxFile, Error, REL_BASE, REL_NS};

const TCPR_ORDER: &[&str] = &[
    "cnfStyle",
    "tcW",
    "gridSpan",
    "hMerge",
    "vMerge",
    "tcBorders",
    "shd",
    "noWrap",
    "tcMar",
    "textDirection",
    "tcFitText",
    "vAlign",
    "hideMark",
    "headers",
    "cellIns",
    "cellDel",
    "cellMerge",
    "tcPrChange",
];

const SECT_ORDER: &[&str] = &[
    "headerReference",
    "footerReference",
    "footnotePr",
    "endnotePr",
    "type",
    "pgSz",
    "pgMar",
    "paperSrc",
    "pgBorders",
    "lnNumType",
    "pgNumType",
    "cols",
    "formProt",
    "vAlign",
    "noEndnote",
    "titlePg",
    "textDirection",
    "bidi",
    "rtlGutter",
    "docGrid",
    "printerSettings",
    "sectPrChange",
];

const DRAWING_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const A_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const PIC_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";

pub(crate) struct Writer<'a> {
    file: &'a DocxFile,
    doc: &'a Doc,
    package: &'a mut Package,
    w: W,
    rels: Vec<Relationship>,
    /// Prefix bound to the relationships namespace on the root, if any.
    r: Option<String>,
    next_drawing: u64,
    media_rels: HashMap<String, String>,
}

impl<'a> Writer<'a> {
    pub fn new(file: &'a DocxFile, doc: &'a Doc, package: &'a mut Package) -> Result<Self, Error> {
        let rels = package.relationships(Some(&file.main_part))?;
        let root = xml::root(&file.xml, &file.main_part)?;
        let r = xml::prefix_for(root.tag(&file.xml), REL_NS).filter(|p| !p.is_empty());
        Ok(Writer {
            w: file.w.clone(),
            file,
            doc,
            package,
            rels,
            r,
            next_drawing: max_drawing_id(&file.xml) + 1,
            media_rels: HashMap::new(),
        })
    }

    fn x(&self) -> &'a str {
        &self.file.xml
    }

    /// Whether a block and everything in it is as read.
    fn unchanged(&self, id: BlockId) -> bool {
        let Some(o) = self.file.origins.blocks.get(&id) else {
            return false;
        };
        match (self.doc.block(id), &o.snapshot) {
            (Some(Block::Paragraph(a)), Block::Paragraph(b)) => a == b,
            (Some(Block::Opaque(a)), Block::Opaque(b)) => a == b,
            (Some(Block::Table(a)), Block::Table(b)) => {
                a == b
                    && a.rows
                        .iter()
                        .flat_map(|r| &r.cells)
                        .flat_map(|c| &c.blocks)
                        .all(|b| self.unchanged(*b))
            }
            _ => false,
        }
    }

    pub fn body_unchanged(&self) -> bool {
        let orig = self.file.origins.containers.get(&Container::Body);
        orig.map_or(&[][..], Vec::as_slice) == self.doc.body()
            && self.doc.page == self.file.page
            && self.doc.body().iter().all(|id| self.unchanged(*id))
    }

    /// The new text of the main part.
    pub fn document(&mut self) -> Result<String, Error> {
        let x = self.x();
        let f = self.file;
        let mut out = String::with_capacity(x.len() + 1024);
        let open = &x[..f.body.start];
        let empty_body = open.ends_with("/>");
        match open.strip_suffix("/>") {
            Some(o) => {
                out.push_str(o.trim_end());
                out.push('>');
            }
            None => out.push_str(open),
        }
        let trailing = &x[f.trailing.clone()];
        let body: Vec<BlockId> = self.doc.body().to_vec();
        self.container(Container::Body, &body, trailing, &mut out)?;
        let page_changed = self.doc.page != f.page;
        match &f.sect_pr {
            Some(r) => {
                let sect = &x[r.clone()];
                if page_changed {
                    out.push_str(&self.sect_pr(Some(sect))?);
                } else {
                    out.push_str(sect);
                }
                out.push_str(&x[r.end..f.tail.end]);
            }
            None => {
                if page_changed {
                    out.push_str(&self.sect_pr(None)?);
                }
                out.push_str(&x[f.tail.clone()]);
            }
        }
        if empty_body {
            out.push_str(&format!("</{}>", self.w.q("body")));
        }
        out.push_str(&x[f.tail.end..]);
        Ok(out)
    }

    fn sect_pr(&self, base: Option<&str>) -> Result<String, Error> {
        let w = &self.w;
        let p = &self.doc.page;
        let was = match base {
            Some(b) => read_page(b, w, "sectPr")?,
            None => PageSetup::a4(),
        };
        let set = |v: i32| Some(v.to_string());
        let mut size = Vec::new();
        let mut margins = Vec::new();
        for (name, now, then, list) in [
            ("w", p.width, was.width, 0),
            ("h", p.height, was.height, 0),
            ("top", p.top, was.top, 1),
            ("right", p.right, was.right, 1),
            ("bottom", p.bottom, was.bottom, 1),
            ("left", p.left, was.left, 1),
            ("header", p.header, was.header, 1),
            ("footer", p.footer, was.footer, 1),
            ("gutter", p.gutter, was.gutter, 1),
        ] {
            if now != then || base.is_none() {
                let target = if list == 0 { &mut size } else { &mut margins };
                target.push((w.q(name), set(now)));
            }
        }
        if p.landscape != was.landscape || (base.is_none() && p.landscape) {
            size.push((w.q("orient"), p.landscape.then(|| "landscape".to_string())));
        }
        let mut edits = Vec::new();
        if !size.is_empty() {
            edits.push(("pgSz", Edit::Attrs(size, false)));
        }
        if !margins.is_empty() {
            edits.push(("pgMar", Edit::Attrs(margins, false)));
        }
        props::patch(base, &w.q("sectPr"), w, SECT_ORDER, edits, "sectPr")
    }

    /// Writes the blocks of a container. Markup that stood in front of a
    /// deleted block goes in front of the next surviving block, or at the
    /// end, so bookmarks and comment anchors are never lost.
    fn container(
        &mut self,
        c: Container,
        ids: &[BlockId],
        trailing: &str,
        out: &mut String,
    ) -> Result<(), Error> {
        let x = self.x();
        let origins = &self.file.origins;
        let present: HashSet<BlockId> = ids.iter().copied().collect();
        let mut before: HashMap<BlockId, String> = HashMap::new();
        let mut at_end = String::new();
        if let Some(orig) = origins.containers.get(&c) {
            for (k, id) in orig.iter().enumerate() {
                if self.doc.block(*id).is_some() {
                    continue;
                }
                let lead = &x[origins.blocks[id].leading.clone()];
                if lead.trim().is_empty() {
                    continue;
                }
                match orig[k + 1..].iter().find(|s| present.contains(s)) {
                    Some(s) => before.entry(*s).or_default().push_str(lead),
                    None => at_end.push_str(lead),
                }
            }
        }
        for id in ids {
            if let Some(extra) = before.get(id) {
                out.push_str(extra);
            }
            let o = origins.blocks.get(id);
            if let Some(o) = o {
                out.push_str(&x[o.leading.clone()]);
            }
            match o {
                Some(o) if self.unchanged(*id) => out.push_str(&x[o.range.clone()]),
                _ => self.block(*id, out)?,
            }
        }
        out.push_str(&at_end);
        out.push_str(trailing);
        Ok(())
    }

    fn block(&mut self, id: BlockId, out: &mut String) -> Result<(), Error> {
        let doc = self.doc;
        match doc.block(id) {
            Some(Block::Paragraph(p)) => self.paragraph(id, p, out),
            Some(Block::Table(t)) => self.table(t, out),
            Some(Block::Opaque(o)) => {
                out.push_str(&o.raw);
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn paragraph(&mut self, id: BlockId, p: &Paragraph, out: &mut String) -> Result<(), Error> {
        let w = self.w.clone();
        let o = self
            .file
            .origins
            .blocks
            .get(&id)
            .filter(|o| matches!(o.snapshot, Block::Paragraph(_)));
        match o {
            Some(o) => out.push_str(&o.start_tag),
            None => out.push_str(&format!("<{}>", w.q("p"))),
        }
        let extra = o.map_or(&[][..], |o| o.extra.as_slice());
        out.push_str(&props::write_ppr(&p.format, &w, extra)?);
        self.runs(&p.text, out)?;
        out.push_str(&format!("</{}>", w.q("p")));
        Ok(())
    }

    fn runs(&mut self, text: &RichText, out: &mut String) -> Result<(), Error> {
        let mut link: Option<&Link> = None;
        let mut at = 0;
        let mut object = 0;
        for span in &text.spans {
            let s = &text.text[at..at + span.len];
            at += span.len;
            let want = span.format.link.as_ref();
            if want != link {
                if link.is_some() {
                    out.push_str(&format!("</{}>", self.w.q("hyperlink")));
                }
                if let Some(l) = want {
                    out.push_str(&self.hyperlink_tag(l)?);
                }
                link = want;
            }
            for (k, piece) in s.split(OBJECT).enumerate() {
                if k > 0 {
                    match text.objects.get(object) {
                        Some(Inline::Opaque(o)) => out.push_str(&o.raw),
                        Some(Inline::Image(i)) => self.image(i, &span.format, out)?,
                        None => {}
                    }
                    object += 1;
                }
                if !piece.is_empty() {
                    self.text_run(piece, &span.format, out)?;
                }
            }
        }
        if link.is_some() {
            out.push_str(&format!("</{}>", self.w.q("hyperlink")));
        }
        Ok(())
    }

    fn text_run(&self, s: &str, f: &CharFormat, out: &mut String) -> Result<(), Error> {
        let w = &self.w;
        out.push_str(&props::run_tag(f, w));
        out.push_str(&props::write_rpr(f, w, self.doc)?);
        let mut buf = String::new();
        let flush = |buf: &mut String, out: &mut String| {
            if buf.is_empty() {
                return;
            }
            let t = w.q("t");
            let preserve = buf.starts_with(' ') || buf.ends_with(' ') || buf.contains("  ");
            let space = if preserve {
                " xml:space=\"preserve\""
            } else {
                ""
            };
            out.push_str(&format!("<{t}{space}>{}</{t}>", xml::escape_text(buf)));
            buf.clear();
        };
        for c in s.chars() {
            let element = match c {
                TAB => format!("<{}/>", w.q("tab")),
                LINE_BREAK => format!("<{}/>", w.q("br")),
                PAGE_BREAK => format!("<{} {}=\"page\"/>", w.q("br"), w.q("type")),
                '\u{2011}' => format!("<{}/>", w.q("noBreakHyphen")),
                '\u{AD}' => format!("<{}/>", w.q("softHyphen")),
                c => {
                    buf.push(c);
                    continue;
                }
            };
            flush(&mut buf, out);
            out.push_str(&element);
        }
        flush(&mut buf, out);
        out.push_str(&format!("</{}>", w.q("r")));
        Ok(())
    }

    /// The prefix for `r:id` attributes, and a declaration if the root
    /// does not bind one.
    fn r_attr(&self) -> (String, String) {
        match &self.r {
            Some(p) => (p.clone(), String::new()),
            None => ("r".into(), format!(" xmlns:r=\"{REL_NS}\"")),
        }
    }

    fn hyperlink_tag(&mut self, l: &Link) -> Result<String, Error> {
        let w = self.w.clone();
        let mut s = format!("<{}", w.q("hyperlink"));
        if let Some(url) = &l.url {
            let id = self.link_rel(url)?;
            let (r, decl) = self.r_attr();
            s.push_str(&format!("{decl} {r}:id=\"{}\"", xml::escape_attr(&id)));
        }
        if let Some(a) = &l.anchor {
            s.push_str(&format!(" {}=\"{}\"", w.q("anchor"), xml::escape_attr(a)));
        }
        if let Some(t) = &l.tooltip {
            s.push_str(&format!(" {}=\"{}\"", w.q("tooltip"), xml::escape_attr(t)));
        }
        s.push_str(&format!(" {}=\"1\">", w.q("history")));
        Ok(s)
    }

    fn add_rel(&mut self, rel_type: &str, target: &str, external: bool) -> Result<String, Error> {
        let part = self.file.main_part.clone();
        let id = self.package.unused_relationship_id(Some(&part))?;
        let rel = Relationship {
            id: id.clone(),
            rel_type: format!("{REL_BASE}{rel_type}"),
            target: target.to_string(),
            external,
        };
        self.package.add_relationship(Some(&part), rel.clone())?;
        self.rels.push(rel);
        Ok(id)
    }

    fn link_rel(&mut self, url: &str) -> Result<String, Error> {
        if let Some(r) = self
            .rels
            .iter()
            .find(|r| r.external && r.rel_type.ends_with("/hyperlink") && r.target == url)
        {
            return Ok(r.id.clone());
        }
        self.add_rel("hyperlink", url, true)
    }

    /// The part an image relationship id points at.
    fn rel_part(&self, id: &str) -> Option<String> {
        let r = self.rels.iter().find(|r| r.id == id && !r.external)?;
        resolve_target(Some(&self.file.main_part), &r.target).ok()
    }

    /// The relationship id for a picture, adding the part when needed.
    fn media_rel(&mut self, key: &str) -> Result<String, Error> {
        if let Some(id) = self.media_rels.get(key) {
            return Ok(id.clone());
        }
        let media = self
            .doc
            .media
            .get(key)
            .ok_or(Error::Missing("picture bytes"))?;
        let part = if self.package.part(key) == Some(&media.bytes[..]) {
            key.to_string()
        } else {
            let ext = extension(&media.content_type);
            let dir = self.file.main_part.rsplit_once('/').map_or("", |(d, _)| d);
            let name = (1..)
                .map(|n| format!("{dir}/media/image{n}.{ext}"))
                .find(|n| self.package.part(n).is_none())
                .expect("an unused name exists");
            self.package
                .set_part(&name, &media.content_type, media.bytes.to_vec())?;
            name
        };
        let existing = self.rels.iter().find(|r| {
            !r.external
                && r.rel_type.ends_with("/image")
                && resolve_target(Some(&self.file.main_part), &r.target)
                    .ok()
                    .as_deref()
                    == Some(part.as_str())
        });
        let id = match existing {
            Some(r) => r.id.clone(),
            None => {
                let dir = self.file.main_part.rsplit_once('/').map_or("", |(d, _)| d);
                let target = part
                    .strip_prefix(dir)
                    .and_then(|t| t.strip_prefix('/'))
                    .map_or(part.clone(), str::to_string);
                self.add_rel("image", &target, false)?
            }
        };
        self.media_rels.insert(key.to_string(), id.clone());
        Ok(id)
    }

    fn image(&mut self, i: &Image, f: &CharFormat, out: &mut String) -> Result<(), Error> {
        if let Some(origin) = &i.origin
            && let Some(kept) = self.kept_image(origin, i)?
        {
            out.push_str(&kept);
            return Ok(());
        }
        let id = self.media_rel(&i.media)?;
        let n = self.next_drawing;
        self.next_drawing += 1;
        let w = &self.w;
        let (r, decl) = self.r_attr();
        let descr = xml::escape_attr(&i.description);
        let (cx, cy) = (i.width, i.height);
        out.push_str(&props::run_tag(f, w));
        out.push_str(&props::write_rpr(f, w, self.doc)?);
        out.push_str(&format!(
            "<{d}><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\" xmlns:wp=\"{DRAWING_NS}\">\
<wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{n}\" name=\"Picture {n}\" descr=\"{descr}\"/>\
<wp:cNvGraphicFramePr><a:graphicFrameLocks xmlns:a=\"{A_NS}\" noChangeAspect=\"1\"/></wp:cNvGraphicFramePr>\
<a:graphic xmlns:a=\"{A_NS}\"><a:graphicData uri=\"{PIC_NS}\"><pic:pic xmlns:pic=\"{PIC_NS}\">\
<pic:nvPicPr><pic:cNvPr id=\"0\" name=\"Picture {n}\" descr=\"{descr}\"/><pic:cNvPicPr/></pic:nvPicPr>\
<pic:blipFill><a:blip{decl} {r}:embed=\"{id}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
<pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>\
<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>\
</wp:inline></{d}></{run}>",
            d = w.q("drawing"),
            run = w.q("r"),
        ));
        Ok(())
    }

    /// The original markup of a picture, with its size and description
    /// updated, if it still shows the same bytes in this file.
    fn kept_image(&self, origin: &str, i: &Image) -> Result<Option<String>, Error> {
        let Ok(tree) = xml::Tree::parse(origin, 0..origin.len(), "picture") else {
            return Ok(None);
        };
        let Some(&root) = tree.top.first() else {
            return Ok(None);
        };
        let Some(blip) = tree.find(root, "blip") else {
            return Ok(None);
        };
        let Some(embed) = xml::attr(origin, &tree.nodes[blip], "embed") else {
            return Ok(None);
        };
        let Some(part) = self.rel_part(&embed) else {
            return Ok(None);
        };
        let same = self
            .doc
            .media
            .get(&i.media)
            .is_some_and(|m| part == i.media && self.package.part(&part) == Some(&m.bytes[..]));
        if !same {
            return Ok(None);
        }
        let mut edits = Vec::new();
        let size = [
            ("cx".to_string(), Some(i.width.to_string())),
            ("cy".to_string(), Some(i.height.to_string())),
        ];
        let mut extents = Vec::new();
        if let Some(e) = tree.find(root, "extent") {
            extents.push(e);
        }
        if let Some(xfrm) = tree.find(root, "xfrm")
            && let Some(e) = tree.nodes[xfrm]
                .children
                .iter()
                .find(|c| tree.nodes[**c].local == "ext")
        {
            extents.push(*e);
        }
        for e in extents {
            let n = &tree.nodes[e];
            let tag = n.tag(origin);
            let new = xml::set_attrs(tag, &size, "picture")?;
            if new != tag {
                edits.push((n.start..n.tag_end, new));
            }
        }
        if let Some(d) = tree.find(root, "docPr") {
            let n = &tree.nodes[d];
            if xml::attr(origin, n, "descr").unwrap_or_default() != i.description {
                let value = (!i.description.is_empty()).then(|| i.description.clone());
                let new =
                    xml::set_attrs(n.tag(origin), &[("descr".to_string(), value)], "picture")?;
                edits.push((n.start..n.tag_end, new));
            }
        }
        Ok(Some(xml::splice(origin, edits)))
    }

    fn table(&mut self, t: &Table, out: &mut String) -> Result<(), Error> {
        let w = self.w.clone();
        let grid_xml = |grid: &[Twips]| {
            let mut s = format!("<{}>", w.q("tblGrid"));
            for g in grid {
                s.push_str(&format!("<{} {}=\"{g}\"/>", w.q("gridCol"), w.q("w")));
            }
            s.push_str(&format!("</{}>", w.q("tblGrid")));
            s
        };
        match &t.origin {
            Some(o) => {
                let root = xml::root(o, "table")?;
                let mut inner = o[root.inner()].to_string();
                if read_grid(o, &w, "table")? != t.grid {
                    let kids = xml::children(o, &root, "table")?;
                    let shift = root.tag_end;
                    let new = grid_xml(&t.grid);
                    inner = match kids.iter().find(|k| k.is(w.p(), "tblGrid")) {
                        Some(g) => xml::splice(&inner, vec![(g.start - shift..g.end - shift, new)]),
                        None => {
                            let at = kids
                                .iter()
                                .find(|k| k.is(w.p(), "tblPr"))
                                .map_or(0, |k| k.end - shift);
                            xml::splice(&inner, vec![(at..at, new)])
                        }
                    };
                }
                out.push_str(&xml::open_tag(root.tag(o)));
                out.push_str(&inner);
            }
            None => {
                let border = |side: &str| {
                    format!(
                        "<{} {}=\"single\" {}=\"4\" {}=\"0\" {}=\"auto\"/>",
                        w.q(side),
                        w.q("val"),
                        w.q("sz"),
                        w.q("space"),
                        w.q("color")
                    )
                };
                let borders: String = ["top", "left", "bottom", "right", "insideH", "insideV"]
                    .iter()
                    .map(|s| border(s))
                    .collect();
                out.push_str(&format!(
                    "<{tbl}><{pr}><{tw} {ww}=\"0\" {wt}=\"auto\"/><{b}>{borders}</{b}><{look} {val}=\"04A0\"/></{pr}>{grid}",
                    tbl = w.q("tbl"),
                    pr = w.q("tblPr"),
                    tw = w.q("tblW"),
                    ww = w.q("w"),
                    wt = w.q("type"),
                    b = w.q("tblBorders"),
                    look = w.q("tblLook"),
                    val = w.q("val"),
                    grid = grid_xml(&t.grid),
                ));
            }
        }
        for row in &t.rows {
            match &row.origin {
                Some(o) => {
                    let root = xml::root(o, "row")?;
                    out.push_str(&xml::open_tag(root.tag(o)));
                    out.push_str(&o[root.inner()]);
                }
                None => out.push_str(&format!("<{}>", w.q("tr"))),
            }
            let mut column = 0usize;
            for cell in &row.cells {
                let width: Twips = t.grid.iter().skip(column).take(cell.span as usize).sum();
                column += cell.span as usize;
                self.cell(cell, width, out)?;
            }
            out.push_str(&format!("</{}>", w.q("tr")));
        }
        out.push_str(&format!("</{}>", w.q("tbl")));
        Ok(())
    }

    fn cell(&mut self, cell: &Cell, grid_width: Twips, out: &mut String) -> Result<(), Error> {
        let w = self.w.clone();
        let (open, tcpr_base) = match &cell.origin {
            Some(o) => {
                let root = xml::root(o, "cell")?;
                let tcpr = xml::children(o, &root, "cell")?
                    .into_iter()
                    .find(|k| k.is(w.p(), "tcPr"))
                    .map(|k| k.text(o).to_string());
                (xml::open_tag(root.tag(o)), tcpr)
            }
            None => (format!("<{}>", w.q("tc")), None),
        };
        let (span, merge, width) = match &tcpr_base {
            Some(t) => read_tcpr(t, &w, "cell")?,
            None => (1, None, None),
        };
        let mut edits = Vec::new();
        let new_width = cell.width.or(tcpr_base.is_none().then_some(grid_width));
        if new_width != width {
            edits.push((
                "tcW",
                match new_width {
                    Some(v) => Edit::Attrs(
                        vec![
                            (w.q("w"), Some(v.to_string())),
                            (w.q("type"), Some("dxa".into())),
                        ],
                        false,
                    ),
                    None => Edit::Remove,
                },
            ));
        }
        if cell.span != span {
            edits.push((
                "gridSpan",
                match cell.span {
                    1 => Edit::Remove,
                    s => Edit::Attrs(vec![(w.q("val"), Some(s.to_string()))], false),
                },
            ));
        }
        if cell.v_merge != merge {
            edits.push((
                "vMerge",
                match cell.v_merge {
                    None => Edit::Remove,
                    Some(VMerge::Restart) => {
                        Edit::Element(format!("<{} {}=\"restart\"/>", w.q("vMerge"), w.q("val")))
                    }
                    Some(VMerge::Continue) => Edit::Element(format!("<{}/>", w.q("vMerge"))),
                },
            ));
        }
        out.push_str(&open);
        if tcpr_base.is_some() || !edits.is_empty() {
            let tcpr = props::patch(
                tcpr_base.as_deref(),
                &w.q("tcPr"),
                &w,
                TCPR_ORDER,
                edits,
                "tcPr",
            )?;
            out.push_str(&tcpr);
        }
        let trailing = self
            .file
            .origins
            .cell_trailing
            .get(&cell.id)
            .map_or("", |r| &self.x()[r.clone()]);
        self.container(Container::Cell(cell.id), &cell.blocks, trailing, out)?;
        // Word wants every cell to end with a paragraph.
        let last = cell.blocks.last().and_then(|b| self.doc.block(*b));
        if matches!(last, None | Some(Block::Table(_))) {
            out.push_str(&format!("<{}/>", w.q("p")));
        }
        out.push_str(&format!("</{}>", w.q("tc")));
        Ok(())
    }
}

/// The highest `wp:docPr` id in a document, so new pictures get unique ids.
fn max_drawing_id(xml: &str) -> u64 {
    let mut max = 0;
    for (i, _) in xml.match_indices("docPr ") {
        let rest = &xml[i..];
        let tag = &rest[..rest.find('>').unwrap_or(rest.len())];
        if let Some(at) = tag.find(" id=\"") {
            let digits: String = tag[at + 5..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            max = max.max(digits.parse().unwrap_or(0));
        }
    }
    max
}

fn extension(content_type: &str) -> &str {
    match content_type {
        "image/png" => "png",
        "image/jpeg" => "jpeg",
        "image/gif" => "gif",
        "image/bmp" => "bmp",
        "image/tiff" => "tiff",
        "image/svg+xml" => "svg",
        "image/x-emf" => "emf",
        "image/x-wmf" => "wmf",
        _ => "bin",
    }
}
