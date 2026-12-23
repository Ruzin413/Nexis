//! Writes the content of one page.

use std::collections::{BTreeMap, BTreeSet};

use ed_render::{Affine, Color, FontId, Item, PathCmd, Point, Rect};

use crate::Error;
use crate::export::{PageMarks, TextSpan};
use crate::font::FontEntry;
use crate::layer::Extras;
use crate::object::format_real_places;
use crate::picture::Picture;
use crate::structure::{Content, Element, Kid, Node, Role};

/// Drawn where a picture is missing, as on screen.
pub(crate) const MISSING_PICTURE: Color = Color(0xD8D8_D8FF);

/// The glyphs an item holds, at any depth.
pub(crate) fn glyph_count(item: &Item) -> usize {
    match item {
        Item::Glyphs { glyphs, .. } => glyphs.len(),
        Item::Rotated { items, .. } => items.iter().map(glyph_count).sum(),
        Item::Layer(layer) => layer.items.iter().map(glyph_count).sum(),
        _ => 0,
    }
}

/// What a piece of the page is for a screen reader.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Element(usize),
    /// Nothing: a line, a page number, a background.
    Artifact,
}

/// Text that stands for several glyphs, or for one whose code says something
/// else.
type Whole<'a> = Option<(usize, &'a str)>;

struct RunGlyph<'a> {
    font: FontId,
    gid: u16,
    code: u16,
    x: f64,
    y: f64,
    mark: Mark,
    whole: Whole<'a>,
}

#[derive(Clone, Copy)]
struct TextStyle {
    color: Color,
    size_pt: f64,
}

pub(crate) struct PageWriter<'a> {
    pub fonts: &'a mut BTreeMap<FontId, FontEntry>,
    pub pictures: &'a BTreeMap<String, (usize, Picture)>,
    /// Empty when the file has no structure.
    pub nodes: &'a mut Vec<Node>,
    pub marks: &'a PageMarks,
    /// The index of this page.
    pub page: usize,
    pub scale: f64,
    pub height: f64,
    /// Draw the glyph for missing characters as an outline: PDF/A forbids it
    /// as text.
    pub missing_as_path: bool,
    /// The text of glyphs: the first glyph of each span, its end and text.
    pub spans: BTreeMap<usize, (usize, &'a str)>,
    pub content: Vec<u8>,
    pub used_fonts: BTreeSet<FontId>,
    pub used_alphas: BTreeSet<u8>,
    pub used_pictures: BTreeSet<String>,
    pub extras: Extras,
    /// Glyphs written so far.
    pub flat: usize,
    /// How many pieces the page has that belong to elements.
    pub pieces: usize,
    /// The elements made for links, by link and the element around it.
    pub link_nodes: BTreeMap<(usize, usize), usize>,
    /// The text that each link of a tagged page lies on.
    pub link_texts: BTreeMap<usize, String>,
    /// The item of the display list being drawn.
    item: usize,
    open: Option<Mark>,
    /// From the units of the items to those of the page's display list.
    turn: Affine,
}

impl<'a> PageWriter<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        fonts: &'a mut BTreeMap<FontId, FontEntry>,
        pictures: &'a BTreeMap<String, (usize, Picture)>,
        nodes: &'a mut Vec<Node>,
        marks: &'a PageMarks,
        page: usize,
        scale: f64,
        height: f64,
        missing_as_path: bool,
        spans: &[&'a TextSpan],
    ) -> Self {
        let spans = spans
            .iter()
            .map(|span| (span.glyphs.start, (span.glyphs.end, span.text.as_str())));
        Self {
            fonts,
            pictures,
            nodes,
            marks,
            page,
            scale,
            height,
            missing_as_path,
            spans: spans.collect(),
            content: Vec::new(),
            used_fonts: BTreeSet::new(),
            used_alphas: BTreeSet::new(),
            used_pictures: BTreeSet::new(),
            extras: Extras::default(),
            flat: 0,
            pieces: 0,
            link_nodes: BTreeMap::new(),
            link_texts: BTreeMap::new(),
            item: 0,
            open: None,
            turn: Affine::IDENTITY,
        }
    }

    pub fn write(&mut self, items: &[Item]) -> Result<(), Error> {
        for (index, item) in items.iter().enumerate() {
            self.item = index;
            self.item(item)?;
        }
        self.end_mark();
        Ok(())
    }

    pub(crate) fn end_mark(&mut self) {
        if self.open.take().is_some() {
            self.content.extend_from_slice(b"EMC\n");
        }
    }

    /// Says what the following content belongs to.
    fn mark(&mut self, mark: Mark) {
        if self.nodes.is_empty() || self.open == Some(mark) {
            return;
        }
        self.end_mark();
        self.open = Some(mark);
        match mark {
            Mark::Artifact => self.content.extend_from_slice(b"/Artifact BMC\n"),
            Mark::Element(node) => {
                let number = self.pieces;
                self.pieces += 1;
                let node = &mut self.nodes[node];
                let page = self.page;
                node.kids.push(Kid::Marked { page, number });
                let tag = node.element.role.tag();
                self.content
                    .extend_from_slice(format!("/{tag} << /MCID {number} >> BDC\n").as_bytes());
            }
        }
    }

    /// The element that a glyph belongs to.
    fn mark_of_glyph(&mut self, at: Point) -> Mark {
        if self.nodes.is_empty() {
            return Mark::Artifact;
        }
        let at = self.turn.apply(at);
        // Later entries are for smaller parts.
        let mut content = self.marks.content.iter().rev();
        let found = content.find(|(content, _)| match content {
            Content::Glyphs(range) => range.contains(&self.flat),
            Content::Items(range) => range.contains(&self.item),
            Content::Area(area) => area.contains(at),
        });
        let Some(&(_, element)) = found else {
            return Mark::Artifact;
        };
        let link = self
            .marks
            .links
            .iter()
            // A glyph that starts where the link ends is behind it.
            .position(|link| link.rect.contains(at) && at.x < link.rect.x + link.rect.w);
        if let (Some(link), Some((_, text))) = (link, self.spans.get(&self.flat)) {
            self.link_texts.entry(link).or_default().push_str(text);
        }
        match link {
            Some(link) if self.nodes[element.0].element.role != Role::Link => {
                Mark::Element(self.link_node(link, element.0))
            }
            _ => Mark::Element(element.0),
        }
    }

    /// The element of a link inside another.
    pub fn link_node(&mut self, link: usize, around: usize) -> usize {
        if let Some(&node) = self.link_nodes.get(&(link, around)) {
            return node;
        }
        let node = self.nodes.len();
        self.nodes.push(Node::new(Element::new(Role::Link)));
        self.nodes[around].kids.push(Kid::Element(node));
        self.link_nodes.insert((link, around), node);
        node
    }

    /// The element that a picture, line or shape belongs to.
    fn mark_of_item(&mut self, item: &Item) -> Mark {
        if self.nodes.is_empty() {
            return Mark::Artifact;
        }
        let Some(bounds) = item.bounds() else {
            return Mark::Artifact;
        };
        let corners = [
            Point::new(bounds.x, bounds.y),
            Point::new(bounds.x + bounds.w, bounds.y),
            Point::new(bounds.x, bounds.y + bounds.h),
            Point::new(bounds.x + bounds.w, bounds.y + bounds.h),
        ]
        .map(|corner| self.turn.apply(corner));
        let middle = Point::new(
            (corners[0].x + corners[3].x) / 2.0,
            (corners[0].y + corners[3].y) / 2.0,
        );
        let mut content = self.marks.content.iter().rev();
        let found = content.find(|(content, element)| {
            self.nodes[element.0].element.role.takes_drawings()
                && match content {
                    Content::Glyphs(_) => false,
                    Content::Items(range) => range.contains(&self.item),
                    Content::Area(area) => area.contains(middle),
                }
        });
        let Some(&(_, element)) = found else {
            return Mark::Artifact;
        };
        let place = |p: Point| {
            [
                f64::from(p.x) * self.scale,
                self.height - f64::from(p.y) * self.scale,
            ]
            .map(|v| (v * 100.0).round() / 100.0)
        };
        let bounds = &mut self.nodes[element.0].bounds;
        for [x, y] in corners.map(place) {
            if x.is_finite() && y.is_finite() {
                let [x0, y0, x1, y1] = bounds.unwrap_or([x, y, x, y]);
                *bounds = Some([x0.min(x), y0.min(y), x1.max(x), y1.max(y)]);
            }
        }
        Mark::Element(element.0)
    }

    pub(crate) fn items(&mut self, items: &[Item]) -> Result<(), Error> {
        items.iter().try_for_each(|item| self.item(item))
    }

    fn item(&mut self, item: &Item) -> Result<(), Error> {
        let (scale, height) = (self.scale, self.height);
        match item {
            Item::Rotated { .. } | Item::Glyphs { .. } | Item::Layer(_) => {}
            _ => {
                let mark = self.mark_of_item(item);
                self.mark(mark);
            }
        }
        match item {
            Item::Image { rect, media } => self.image(*rect, None, media)?,
            Item::ClippedImage { clip, image, media } => self.image(*image, Some(*clip), media)?,
            Item::Path {
                cmds,
                color,
                stroke,
            } => self.path(cmds, *color, *stroke)?,
            Item::Rotated {
                center,
                degrees,
                flip_h,
                flip_v,
                items,
            } => {
                let turn = Affine::rotation(*center, *degrees, *flip_h, *flip_v);
                for value in turn.0 {
                    finite(value, "rotation")?;
                }
                // The same map with the page's y axis pointing up.
                let [a, b, c, d, e, f] = turn.0.map(f64::from);
                let (s, h) = (scale, height);
                self.end_mark();
                self.content.extend_from_slice(
                    format!(
                        "q\n{} {} {} {} {} {} cm\n",
                        format_real_places(a, 7)?,
                        format_real_places(-b, 7)?,
                        format_real_places(-c, 7)?,
                        format_real_places(d, 7)?,
                        num(c * h + s * e)?,
                        num(h - d * h - s * f)?
                    )
                    .as_bytes(),
                );
                let before = self.turn;
                self.turn = before.then(&turn);
                self.items(items)?;
                self.turn = before;
                self.end_mark();
                self.content.extend_from_slice(b"Q\n");
            }
            Item::Rect { rect, color } => {
                let rect = self.rect(*rect)?.join(" ");
                self.content.extend_from_slice(b"q\n");
                write_color(&mut self.content, *color, "rg", &mut self.used_alphas)?;
                self.content
                    .extend_from_slice(format!("{rect} re\nf\nQ\n").as_bytes());
            }
            Item::Line {
                from,
                to,
                width,
                color,
            } => {
                let x1 = finite(from.x, "line start x")?;
                let y1 = finite(from.y, "line start y")?;
                let x2 = finite(to.x, "line end x")?;
                let y2 = finite(to.y, "line end y")?;
                let line_width = finite(*width, "line width")?;
                if line_width < 0.0 {
                    return Err(Error::InvalidGeometry("line width is negative"));
                }
                self.content.extend_from_slice(b"q\n");
                write_color(&mut self.content, *color, "RG", &mut self.used_alphas)?;
                self.content.extend_from_slice(
                    format!(
                        "{} w\n{} {} m\n{} {} l\nS\nQ\n",
                        num(line_width * scale)?,
                        num(x1 * scale)?,
                        num(height - y1 * scale)?,
                        num(x2 * scale)?,
                        num(height - y2 * scale)?
                    )
                    .as_bytes(),
                );
            }
            Item::Glyphs {
                origin,
                size,
                color,
                glyphs,
            } => self.glyphs(*origin, *size, *color, glyphs)?,
            Item::Gradient { cmds, gradient } => self.gradient(cmds, gradient)?,
            Item::Picture { media, map } => self.placed_picture(media, map)?,
            Item::Layer(layer) => self.layer(layer, item.bounds())?,
        }
        Ok(())
    }

    fn glyphs(
        &mut self,
        origin: Point,
        size: f32,
        color: Color,
        glyphs: &[ed_render::Glyph],
    ) -> Result<(), Error> {
        let origin_x = finite(origin.x, "glyph origin x")?;
        let origin_y = finite(origin.y, "glyph origin y")?;
        let font_size = finite(size, "glyph size")?;
        if font_size <= 0.0 {
            return Err(Error::InvalidGeometry("glyph size must be positive"));
        }
        let style = TextStyle {
            color,
            size_pt: font_size * self.scale,
        };
        let mut run: Vec<RunGlyph> = Vec::with_capacity(glyphs.len());
        let mut skipped = 0;
        for (index, glyph) in glyphs.iter().enumerate() {
            if skipped > 0 {
                skipped -= 1;
                continue;
            }
            if let Some((glyph, count)) = self.combine(origin, font_size, &glyphs[index..]) {
                run.push(glyph);
                self.flat += count;
                skipped = count - 1;
                continue;
            }
            let glyph_x = finite(glyph.x, "glyph x")?;
            let glyph_y = finite(glyph.y, "glyph y")?;
            let at = Point::new(origin.x + glyph.x, origin.y + glyph.y);
            let mark = self.mark_of_glyph(at);
            let Some(entry) = self.fonts.get_mut(&glyph.font) else {
                return Err(Error::UnknownFont(glyph.font));
            };
            if glyph.id > 0xFFFF || glyph.id >= entry.glyph_count {
                return Err(Error::GlyphOutOfRange {
                    gid: glyph.id,
                    count: entry.glyph_count.min(0x1_0000),
                });
            }
            let gid = glyph.id as u16;
            let span = self.spans.range(..=self.flat).next_back();
            let span = span.filter(|(_, (end, _))| self.flat < *end);
            let mut whole = None;
            let code = match span {
                Some((&start, &(end, text))) => match share(text, end - start, self.flat - start) {
                    Some(part) => {
                        let (code, is_right) = entry.code(gid, part);
                        if !is_right {
                            whole = Some((self.flat, part));
                        }
                        code
                    }
                    None => {
                        whole = Some((start, text));
                        entry.code(gid, "").0
                    }
                },
                None => {
                    let own = entry.cmap_text.get(&gid).map(char::to_string);
                    entry.code(gid, &own.unwrap_or_default()).0
                }
            };
            self.used_fonts.insert(glyph.font);
            self.flat += 1;
            let (x, y) = (
                (origin_x + glyph_x) * self.scale,
                self.height - (origin_y + glyph_y) * self.scale,
            );
            if gid == 0 && self.missing_as_path {
                self.text(&run, style)?;
                run.clear();
                let outline = self.fonts[&glyph.font].outline(0);
                self.mark(mark);
                self.missing(&outline, [x, y], style)?;
                continue;
            }
            run.push(RunGlyph {
                font: glyph.font,
                gid,
                code,
                x,
                y,
                mark,
                whole,
            });
        }
        self.text(&run, style)
    }

    /// The glyphs of one letter as one glyph, when they lie on each other or
    /// there are more than characters. Gives how many they are too.
    fn combine(
        &mut self,
        origin: Point,
        size: f64,
        glyphs: &[ed_render::Glyph],
    ) -> Option<(RunGlyph<'a>, usize)> {
        let (&start, &(end, text)) = self.spans.range(self.flat..=self.flat).next()?;
        let count = end - start;
        let glyphs = glyphs.get(..count).filter(|_| (2..=16).contains(&count))?;
        let first = glyphs[0];
        let is_plain = |glyph: &ed_render::Glyph| {
            let is_finite = glyph.x.is_finite() && glyph.y.is_finite();
            glyph.font == first.font && glyph.id != 0 && is_finite
        };
        let entry = self.fonts.get(&first.font)?;
        let count_of_font = entry.glyph_count.min(0x1_0000);
        if text.is_empty()
            || !glyphs.iter().all(is_plain)
            || glyphs.iter().any(|glyph| glyph.id >= count_of_font)
        {
            return None;
        }
        let widths: Vec<f64> = glyphs
            .iter()
            .map(|glyph| entry.width(glyph.id as u16) as f64 / 1000.0)
            .collect();
        let is_simple = widths.iter().all(|width| *width > 0.0)
            && glyphs.iter().all(|glyph| glyph.y == first.y)
            && count <= text.chars().count();
        if is_simple {
            return None;
        }
        // An element may be for only one of the glyphs.
        let inside = start + 1..end;
        let is_split = self.marks.content.iter().any(|(content, _)| match content {
            Content::Glyphs(range) => inside.contains(&range.start) || inside.contains(&range.end),
            _ => false,
        });
        if is_split {
            return None;
        }
        let mark = self.mark_of_glyph(Point::new(origin.x + first.x, origin.y + first.y));

        // The pen starts where the first glyph with a width does.
        let wide = || {
            glyphs
                .iter()
                .zip(&widths)
                .filter(|(_, width)| **width > 0.0)
        };
        let base = wide().map(|(glyph, _)| glyph);
        let base = *base.min_by(|a, b| a.x.total_cmp(&b.x)).unwrap_or(&first);
        let from_base = |value: f32, base: f32| (f64::from(value) - f64::from(base)) / size;
        let ends = wide().map(|(glyph, width)| from_base(glyph.x, base.x) + width);
        let width = ends.fold(0.0, f64::max);
        let parts: Vec<(u16, f64, f64)> = glyphs
            .iter()
            .map(|glyph| {
                let (x, y) = (from_base(glyph.x, base.x), from_base(base.y, glyph.y));
                (glyph.id as u16, x, y)
            })
            .collect();
        let code = self.fonts.get_mut(&first.font)?;
        let code = code.combined(&parts, width, text)?;
        self.used_fonts.insert(first.font);
        let glyph = RunGlyph {
            font: first.font,
            gid: code.gid,
            code: code.code,
            x: (f64::from(origin.x) + f64::from(base.x)) * self.scale,
            y: self.height - (f64::from(origin.y) + f64::from(base.y)) * self.scale,
            mark,
            whole: None,
        };
        Some((glyph, count))
    }

    /// Draws the box of a missing character.
    fn missing(
        &mut self,
        outline: &[PathCmd],
        at: [f64; 2],
        style: TextStyle,
    ) -> Result<(), Error> {
        let (scale, height) = (self.scale, self.height);
        let place = |p: Point| {
            let size = style.size_pt;
            let (x, y) = (at[0] + f64::from(p.x) * size, at[1] + f64::from(p.y) * size);
            Point::new((x / scale) as f32, ((height - y) / scale) as f32)
        };
        let cmds: Vec<PathCmd> = outline
            .iter()
            .map(|cmd| match *cmd {
                PathCmd::MoveTo(p) => PathCmd::MoveTo(place(p)),
                PathCmd::LineTo(p) => PathCmd::LineTo(place(p)),
                PathCmd::QuadTo(a, p) => PathCmd::QuadTo(place(a), place(p)),
                PathCmd::CubicTo(a, b, p) => PathCmd::CubicTo(place(a), place(b), place(p)),
                PathCmd::Close => PathCmd::Close,
            })
            .collect();
        self.path(&cmds, style.color, None)
    }

    /// Writes glyphs of one size and colour.
    fn text(&mut self, run: &[RunGlyph], style: TextStyle) -> Result<(), Error> {
        for piece in run.chunk_by(|a, b| a.mark == b.mark) {
            self.mark(piece[0].mark);
            let content = &mut self.content;
            content.extend_from_slice(b"q\n");
            write_color(content, style.color, "rg", &mut self.used_alphas)?;
            let thicker = |glyph: &RunGlyph| self.fonts[&glyph.font].thicker;
            if piece.iter().any(|glyph| thicker(glyph) > 0.0) {
                write_color(content, style.color, "RG", &mut self.used_alphas)?;
            }
            content.extend_from_slice(b"BT\n");
            let mut font = None;
            let mut is_thick = false;
            for group in piece.chunk_by(|a, b| a.whole.map(|w| w.0) == b.whole.map(|w| w.0)) {
                if let Some((_, text)) = group[0].whole {
                    let text = actual_text_hex(text);
                    content.extend_from_slice(
                        format!("/Span << /ActualText {text} >> BDC\n").as_bytes(),
                    );
                }
                for run in group.chunk_by(|a, b| a.font == b.font) {
                    let entry = &self.fonts[&run[0].font];
                    if font != Some(run[0].font) {
                        font = Some(run[0].font);
                        let size = num(style.size_pt)?;
                        content.extend_from_slice(
                            format!("/{} {size} Tf\n", entry.resource).as_bytes(),
                        );
                        // Filled, with a line around it.
                        if entry.thicker > 0.0 {
                            let width = num(entry.thicker * style.size_pt)?;
                            content.extend_from_slice(format!("2 Tr {width} w\n").as_bytes());
                        } else if is_thick {
                            content.extend_from_slice(b"0 Tr\n");
                        }
                        is_thick = entry.thicker > 0.0;
                    }
                    write_lines(content, entry, run, style.size_pt)?;
                }
                if group[0].whole.is_some() {
                    content.extend_from_slice(b"EMC\n");
                }
            }
            content.extend_from_slice(b"ET\nQ\n");
        }
        Ok(())
    }

    /// `x y w h` of a rectangle on the page, in points, y up.
    fn rect(&self, r: Rect) -> Result<[String; 4], Error> {
        let (s, x, y) = (
            self.scale,
            finite(r.x, "rectangle x")?,
            finite(r.y, "rectangle y")?,
        );
        let (w, h) = (
            finite(r.w, "rectangle width")?,
            finite(r.h, "rectangle height")?,
        );
        if w < 0.0 || h < 0.0 {
            return Err(Error::InvalidGeometry("rectangle size is negative"));
        }
        Ok([
            num(x * s)?,
            num(self.height - (y + h) * s)?,
            num(w * s)?,
            num(h * s)?,
        ])
    }

    fn image(&mut self, rect: Rect, clip: Option<Rect>, media: &str) -> Result<(), Error> {
        let shown = self.rect(clip.unwrap_or(rect))?.join(" ");
        let [x, y, w, h] = self.rect(rect)?;
        self.content.extend_from_slice(b"q\n");
        let pictures = self.pictures;
        match pictures.get(media) {
            Some((number, _)) => {
                if clip.is_some() {
                    self.content
                        .extend_from_slice(format!("{shown} re\nW n\n").as_bytes());
                }
                self.content.extend_from_slice(
                    format!("{w} 0 0 {h} {x} {y} cm\n/Im{number} Do\n").as_bytes(),
                );
                self.used_pictures.insert(media.to_string());
            }
            None => {
                write_color(
                    &mut self.content,
                    MISSING_PICTURE,
                    "rg",
                    &mut self.used_alphas,
                )?;
                self.content
                    .extend_from_slice(format!("{shown} re\nf\n").as_bytes());
            }
        }
        self.content.extend_from_slice(b"Q\n");
        Ok(())
    }

    /// The path operators of an outline; empty when it has no lines.
    pub(crate) fn outline(&self, cmds: &[PathCmd]) -> Result<String, Error> {
        let (s, page) = (self.scale, self.height);
        let at = |p: Point| -> Result<[f64; 2], Error> {
            Ok([
                finite(p.x, "path x")? * s,
                page - finite(p.y, "path y")? * s,
            ])
        };
        let mut out = String::new();
        // The current point; without one only a move is allowed.
        let mut pen: Option<[f64; 2]> = None;
        let mut start = [0.0; 2];
        for cmd in cmds {
            let to = match *cmd {
                PathCmd::MoveTo(p)
                | PathCmd::LineTo(p)
                | PathCmd::QuadTo(_, p)
                | PathCmd::CubicTo(_, _, p) => at(p)?,
                PathCmd::Close => {
                    if pen.is_some() {
                        out.push_str("h\n");
                        pen = Some(start);
                    }
                    continue;
                }
            };
            let end = format!("{} {}", num(to[0])?, num(to[1])?);
            match (*cmd, pen) {
                (PathCmd::MoveTo(_), _) | (_, None) => {
                    out.push_str(&format!("{end} m\n"));
                    start = to;
                }
                (PathCmd::QuadTo(c, _), Some(from)) => {
                    // The cubic with the same shape.
                    let c = at(c)?;
                    let toward = |p: [f64; 2]| -> Result<String, Error> {
                        Ok(format!(
                            "{} {}",
                            num(p[0] + (c[0] - p[0]) * 2.0 / 3.0)?,
                            num(p[1] + (c[1] - p[1]) * 2.0 / 3.0)?
                        ))
                    };
                    out.push_str(&format!("{} {} {end} c\n", toward(from)?, toward(to)?));
                }
                (PathCmd::CubicTo(a, b, _), Some(_)) => {
                    let (a, b) = (at(a)?, at(b)?);
                    out.push_str(&format!(
                        "{} {} {} {} {end} c\n",
                        num(a[0])?,
                        num(a[1])?,
                        num(b[0])?,
                        num(b[1])?
                    ));
                }
                _ => out.push_str(&format!("{end} l\n")),
            }
            pen = Some(to);
        }
        Ok(out)
    }

    pub(crate) fn path(
        &mut self,
        cmds: &[PathCmd],
        color: Color,
        stroke: Option<f32>,
    ) -> Result<(), Error> {
        let out = self.outline(cmds)?;
        if out.is_empty() {
            return Ok(());
        }
        self.content.extend_from_slice(b"q\n");
        let (color_op, paint) = if let Some(width) = stroke {
            let width = finite(width, "path width")?;
            if width < 0.0 {
                return Err(Error::InvalidGeometry("path width is negative"));
            }
            self.content
                .extend_from_slice(format!("{} w\n", num(width * self.scale)?).as_bytes());
            ("RG", "S")
        } else {
            ("rg", "f")
        };
        write_color(&mut self.content, color, color_op, &mut self.used_alphas)?;
        self.content.extend_from_slice(out.as_bytes());
        self.content
            .extend_from_slice(format!("{paint}\nQ\n").as_bytes());
        Ok(())
    }
}

/// The part of a span's text that one of its glyphs stands for, so that the
/// glyphs together give the text in the right order, also where they are
/// drawn in another one, as in "कि". `None` when there are more glyphs than
/// characters.
fn share(text: &str, glyphs: usize, index: usize) -> Option<&str> {
    if glyphs <= 1 || text.is_empty() {
        return Some(text);
    }
    // The first glyph gets what is left over.
    let place = |from_end: usize| text.char_indices().rev().nth(from_end).map(|(at, _)| at);
    place(glyphs - 1)?;
    let start = if index == 0 {
        0
    } else {
        place(glyphs - 1 - index)?
    };
    let end = match glyphs - 1 - index {
        0 => text.len(),
        after => place(after - 1)?,
    };
    text.get(start..end)
}

/// Glyphs on one baseline are shown together, moved by the difference to
/// where their widths alone would put them: readers take a piece of text
/// shown on its own for a word on its own.
fn write_lines(
    content: &mut Vec<u8>,
    entry: &FontEntry,
    glyphs: &[RunGlyph],
    size: f64,
) -> Result<(), Error> {
    // A slanted font leans right in the text matrix.
    let slant = num(entry.slant)?;
    let mut rest = glyphs;
    while let Some(first) = rest.first() {
        // Signs a little above or below the line belong to it.
        let is_near = |glyph: &&RunGlyph| (glyph.y - first.y).abs() < size / 2.0;
        let line;
        (line, rest) = rest.split_at(rest.iter().take_while(is_near).count().max(1));
        content.extend_from_slice(
            format!("1 0 {slant} 1 {} {} Tm\n", num(first.x)?, num(first.y)?).as_bytes(),
        );
        if line.len() == 1 {
            content.extend_from_slice(format!("<{:04X}> Tj\n", first.code).as_bytes());
            continue;
        }
        let mut pen = first.x;
        let mut rise = 0.0;
        for piece in line.chunk_by(|a, b| a.y == b.y) {
            if piece[0].y - first.y != rise {
                rise = piece[0].y - first.y;
                content.extend_from_slice(format!("{} Ts\n", num(rise)?).as_bytes());
            }
            pen = write_piece(content, entry, piece, pen, size)?;
        }
        if rise != 0.0 {
            content.extend_from_slice(b"0 Ts\n");
        }
    }
    Ok(())
}

/// Shows glyphs of one height from the pen on, and gives the new pen.
fn write_piece(
    content: &mut Vec<u8>,
    entry: &FontEntry,
    glyphs: &[RunGlyph],
    mut pen: f64,
    size: f64,
) -> Result<f64, Error> {
    content.push(b'[');
    let mut is_open = false;
    for glyph in glyphs {
        // In thousandths of the size, to the left.
        let back = ((pen - glyph.x) * 1000.0 / size).round();
        if back != 0.0 {
            if std::mem::take(&mut is_open) {
                content.push(b'>');
            }
            content.extend_from_slice(num(back)?.as_bytes());
            pen -= back * size / 1000.0;
        }
        if !is_open {
            content.push(b'<');
            is_open = true;
        }
        content.extend_from_slice(format!("{:04X}", glyph.code).as_bytes());
        pen += entry.width(glyph.gid) as f64 * size / 1000.0;
    }
    content.extend_from_slice(b">] TJ\n");
    Ok(pen)
}

pub(crate) fn write_color(
    content: &mut Vec<u8>,
    color: Color,
    operator: &str,
    alphas: &mut BTreeSet<u8>,
) -> Result<(), Error> {
    let value = color.0;
    let r = f64::from(((value >> 24) & 0xFF) as u8) / 255.0;
    let g = f64::from(((value >> 16) & 0xFF) as u8) / 255.0;
    let b = f64::from(((value >> 8) & 0xFF) as u8) / 255.0;
    let a = (value & 0xFF) as u8;
    content
        .extend_from_slice(format!("{} {} {} {operator}\n", num(r)?, num(g)?, num(b)?).as_bytes());
    if a != 255 {
        alphas.insert(a);
        content.extend_from_slice(format!("/GS{a} gs\n").as_bytes());
    }
    Ok(())
}

pub(crate) fn finite(value: f32, what: &'static str) -> Result<f64, Error> {
    if value.is_finite() {
        Ok(f64::from(value))
    } else {
        Err(Error::NonFiniteCoordinate(what))
    }
}

pub(crate) fn num(value: f64) -> Result<String, Error> {
    format_real_places(value, 4)
}

fn actual_text_hex(text: &str) -> String {
    let mut out = String::from("<FEFF");
    for unit in text.encode_utf16() {
        out.push_str(&format!("{unit:04X}"));
    }
    out.push('>');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyphs_share_the_text_of_their_span() {
        let shares = |text, glyphs| -> Vec<Option<&str>> {
            (0..glyphs)
                .map(|index| share(text, glyphs, index))
                .collect()
        };
        assert_eq!(shares("ffi", 1), [Some("ffi")]);
        assert_eq!(shares("कि", 2), [Some("क"), Some("ि")]);
        assert_eq!(shares("क्षे", 2), [Some("क्ष"), Some("े")]);
        assert_eq!(shares("é", 2), [None, None]);
        assert_eq!(shares("", 2), [Some(""), Some("")]);
    }
}
