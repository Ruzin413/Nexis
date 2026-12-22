//! Cover pages: five designs of our own, drawn with shapes and text boxes
//! that all hang on one paragraph in front of the text. The title and the
//! others are fields that show the properties of the document.

use ed_model::doc::{
    Align, Block, BoxId, CharFormat, Container, Emu, Fragment, FromX, FromY, Inline, LineSpacing,
    PAGE_BREAK, ParaFormat, Paragraph, Place, Placement, Pos, Properties, RichText, Section, Shape,
    ShapeFill, ShapeLine, ThemeColor, Wrap,
};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::DocEditor;
use super::edit::Plan;
use super::objects_diagrams::{readable, theme};

/// What the shapes of a cover page are called, before their own names.
const NAME: &str = "Cover page";
const INCH: f64 = 914_400.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cover {
    /// A band of colour down the left side.
    Band,
    /// Colour over the upper half, with the title in it.
    Block,
    /// Everything in the middle of a thin frame.
    Frame,
    /// Dark paper with large circles.
    Night,
    /// Large type and a short line, nothing else.
    Plain,
}

impl Cover {
    pub const ALL: [Cover; 5] = [
        Cover::Band,
        Cover::Block,
        Cover::Frame,
        Cover::Night,
        Cover::Plain,
    ];
}

/// What a cover page says. Empty ones are left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CoverText {
    pub title: String,
    pub subtitle: String,
    pub author: String,
    pub company: String,
    pub date: String,
}

/// A line of text on a cover page.
#[derive(Clone, Copy)]
struct Says<'a> {
    text: &'a str,
    /// The field that shows it.
    code: Option<&'static str>,
    /// In points.
    size: u32,
    bold: bool,
    color: ThemeColor,
}

/// A page as it is drawn on: everything in inches.
struct Sheet<'a> {
    paper: (f64, f64),
    text: &'a CoverText,
    next_box: u32,
    shapes: Vec<Shape>,
    boxes: Vec<(BoxId, Vec<Paragraph>)>,
}

impl Sheet<'_> {
    fn emu(v: f64) -> Emu {
        (v * INCH).round() as Emu
    }

    fn shape(&mut self, name: &str, form: &str, [x, y, w, h]: [f64; 4]) -> &mut Shape {
        let order = self.shapes.len() as u32;
        self.shapes.push(Shape {
            form: form.into(),
            width: Self::emu(w).max(0),
            height: Self::emu(h).max(0),
            placement: Some(Placement {
                wrap: Wrap::Behind,
                from_x: FromX::Page,
                from_y: FromY::Page,
                x: Place::At(Self::emu(x)),
                y: Place::At(Self::emu(y)),
                distance: [0; 4],
                order: Placement::default().order + order,
                ..Placement::default()
            }),
            name: format!("{NAME}: {name}"),
            decorative: true,
            fill: ShapeFill::None,
            line: None,
            ..Shape::default()
        });
        self.shapes.last_mut().expect("just added")
    }

    fn fill(&mut self, name: &str, form: &str, at: [f64; 4], color: ThemeColor, clear: u32) {
        let s = self.shape(name, form, at);
        (s.fill, s.clear) = (ShapeFill::Solid(theme(color, None)), clear);
    }

    fn write(&mut self, name: &str, at: [f64; 4], align: &Align, place: Place, lines: &[Says]) {
        let paras: Vec<Paragraph> = (lines.iter())
            .filter(|l| !l.text.is_empty())
            .map(|l| paragraph(l, align))
            .collect();
        if paras.is_empty() {
            return;
        }
        let id = BoxId(self.next_box);
        self.next_box += 1;
        let s = self.shape(name, "rect", at);
        s.decorative = false;
        s.text = Some(id);
        s.text_place = place;
        s.insets = [0; 4];
        // Over the shapes, so that a click goes to the text.
        s.placement = s.placement.map(|p| Placement {
            wrap: Wrap::Front,
            ..p
        });
        self.boxes.push((id, paras));
    }
}

fn paragraph(l: &Says, align: &Align) -> Paragraph {
    let half = Some(l.size * 2);
    let format = CharFormat {
        size: half,
        size_cs: half,
        bold: l.bold.then_some(true),
        color: Some(theme(l.color, None)),
        ..CharFormat::default()
    };
    let mut text = RichText::default();
    match l.code {
        Some(code) => {
            text.push_object(Inline::field_start(code), format.clone());
            text.push_str(l.text, format.clone());
            text.push_object(Inline::field_end(), format);
        }
        None => text.push_str(l.text, format),
    }
    let after = if l.size >= 20 { 160 } else { 60 };
    Paragraph {
        text,
        format: ParaFormat {
            align: Some(align.clone()),
            space_before: Some(0),
            space_after: Some(after),
            line_spacing: Some(LineSpacing::Auto(240)),
            ..ParaFormat::default()
        },
    }
}

fn draw(cover: Cover, s: &mut Sheet, [on_accent, on_dark]: [ThemeColor; 2]) {
    use ThemeColor::*;
    let (w, h) = s.paper;
    let t = s.text;
    let says = |text, code, size, bold, color| Says {
        text,
        code,
        size,
        bold,
        color,
    };
    // Long titles in smaller type: they have to fit in their box.
    let large = match t.title.chars().count() {
        0..=24 => 44,
        25..=60 => 34,
        _ => 26,
    };
    let title = |size, color| says(&t.title, Some("TITLE"), size, true, color);
    let subtitle = |color| says(&t.subtitle, Some("SUBJECT"), 18, false, color);
    let author = |color| says(&t.author, Some("AUTHOR"), 13, true, color);
    let company = |color| says(&t.company, Some("DOCPROPERTY Company"), 12, false, color);
    let date = |color| says(&t.date, None, 12, false, color);
    let (left, right, top, bottom) = (&Align::Left, &Align::Right, Place::Start, Place::End);
    match cover {
        Cover::Band => {
            let band = w * 0.27;
            s.fill("band", "rect", [0.0, 0.0, band, h], Accent1, 0);
            s.fill("stripe", "rect", [band, 0.0, 0.12, h], Accent2, 0);
            let (x, room) = (band + 0.6, w - band - 1.3);
            let head = [title(large, Text2), subtitle(Text1)];
            s.write("title", [x, h * 0.24, room, h * 0.34], left, bottom, &head);
            s.fill("line", "rect", [x, h * 0.6, 1.2, 0.06], Accent1, 0);
            let who = [author(Text1), company(Text1)];
            s.write("author", [x, h * 0.63, room, 1.2], left, top, &who);
            let at = [0.35, h - 1.3, band - 0.7, 0.8];
            s.write("date", at, left, bottom, &[date(on_accent)]);
        }
        Cover::Block => {
            let high = h * 0.52;
            s.fill("block", "rect", [0.0, 0.0, w, high], Accent1, 0);
            let corner = [w - 3.2, high - 3.2, 3.2, 3.2];
            s.fill("corner", "diagStripe", corner, Background1, 82_000);
            let at = [0.9, 0.9, w - 1.8, high - 1.35];
            s.write("title", at, left, bottom, &[title(large, on_accent)]);
            let at = [0.9, high + 0.35, w - 1.8, 1.4];
            s.write("subtitle", at, left, top, &[subtitle(Text2)]);
            let who = [author(Text1), company(Text1)];
            s.write("author", [0.9, h - 1.9, w * 0.5, 1.0], left, bottom, &who);
            let at = [w * 0.5 + 0.9, h - 1.9, w * 0.5 - 1.8, 1.0];
            s.write("date", at, right, bottom, &[date(Text1)]);
        }
        Cover::Frame => {
            let line = |width| {
                Some(ShapeLine {
                    color: theme(Accent1, None),
                    width,
                    ..ShapeLine::default()
                })
            };
            s.shape("frame", "rect", [0.55, 0.55, w - 1.1, h - 1.1])
                .line = line(28_575);
            s.shape("inner frame", "rect", [0.65, 0.65, w - 1.3, h - 1.3])
                .line = line(9_525);
            let (x, room, mid) = (1.2, w - 2.4, &Align::Center);
            let at = [x, h * 0.2, room, h * 0.26];
            s.write("title", at, mid, bottom, &[title(large, Accent1)]);
            let at = [w / 2.0 - 1.0, h * 0.48, 2.0, 0.03];
            s.fill("line", "rect", at, Accent1, 0);
            let at = [x, h * 0.5, room, h * 0.14];
            s.write("subtitle", at, mid, top, &[subtitle(Text2)]);
            let who = [author(Text1), company(Text1), date(Text1)];
            s.write("author", [x, h - 2.7, room, 1.6], mid, bottom, &who);
        }
        Cover::Night => {
            s.fill("paper", "rect", [0.0, 0.0, w, h], Text2, 0);
            // Inside the page: Word moves shapes that stand out of it.
            let big = w * 0.62;
            s.fill(
                "large circle",
                "ellipse",
                [w - big, 0.0, big, big],
                Accent1,
                45_000,
            );
            let small = w * 0.3;
            let at = [w - big - small * 0.35, big * 0.55, small, small];
            s.fill("small circle", "ellipse", at, Accent2, 35_000);
            let room = w - 1.8;
            let head = [title(large, on_dark), subtitle(on_dark)];
            s.write("title", [0.9, h * 0.52, room, h * 0.26], left, top, &head);
            let who = [author(on_dark), company(on_dark), date(on_dark)];
            s.write("author", [0.9, h - 2.2, room, 1.4], left, bottom, &who);
        }
        Cover::Plain => {
            let room = w - 2.0;
            s.fill("line", "rect", [1.0, 1.4, 1.4, 0.09], Accent1, 0);
            let head = [title(large + 8, Text1), subtitle(Accent1)];
            s.write("title", [1.0, 1.75, room, h * 0.42], left, top, &head);
            let who = [author(Text1), company(Text1), date(Text1)];
            s.write("author", [1.0, h - 2.4, room, 1.4], left, bottom, &who);
        }
    }
}

impl<S: Shaper> DocEditor<S> {
    /// The paragraph with the cover page.
    fn cover_at(&self) -> Option<ed_model::doc::BlockId> {
        let first = *self.core.doc.body().first()?;
        let text = &self.core.doc.paragraph(first)?.text;
        let is = |o: &Inline| matches!(o, Inline::Shape(s) if s.name.starts_with(NAME));
        text.objects.iter().any(is).then_some(first)
    }

    pub fn has_cover(&self) -> bool {
        self.cover_at().is_some()
    }

    /// What a cover page of this document says now, or would say.
    pub fn cover_text(&self) -> CoverText {
        let doc = &self.core.doc;
        let p = &doc.properties;
        let mut out = CoverText {
            title: p.title.clone(),
            subtitle: p.subject.clone(),
            author: p.author.clone(),
            company: p.company.clone(),
            date: String::new(),
        };
        let shapes = self.cover_at().and_then(|b| doc.paragraph(b));
        for o in shapes.iter().flat_map(|p| &p.text.objects) {
            let Inline::Shape(Shape { text: Some(id), .. }) = o else {
                continue;
            };
            // The date is the one line without a field.
            for b in doc.children(Container::Box(*id)).unwrap_or_default() {
                let Some(p) = doc.paragraph(*b) else { continue };
                if p.text.objects.is_empty() && !p.text.is_empty() {
                    out.date = p.text.text.to_string();
                }
            }
        }
        out
    }

    /// Takes the cover page out: its paragraph and the text of its shapes.
    fn uncover(&self) -> Vec<DocOp> {
        let doc = &self.core.doc;
        let Some(first) = self.cover_at() else {
            return Vec::new();
        };
        let mut ops = vec![DocOp::DeleteBlocks { first, count: 1 }];
        for o in &doc.paragraph(first).expect("it was found").text.objects {
            if let Inline::Shape(s) = o {
                ops.extend(s.boxes().into_iter().filter_map(|id| doc.empty_box(id)));
            }
        }
        ops
    }

    /// Puts a cover page before the text, in place of the one there is. The
    /// title and the others become properties of the document.
    pub fn set_cover(&mut self, cover: Cover, text: &CoverText) -> bool {
        let doc = &self.core.doc;
        let section = doc.body().first().and_then(|b| doc.section_of(*b));
        let section = section.unwrap_or(Section::Last);
        let page = *doc.section_page(section).unwrap_or(&doc.page);
        let inches = |twips: i32| f64::from(twips) / 1440.0;
        let mut sheet = Sheet {
            paper: (inches(page.width), inches(page.height)),
            text,
            next_box: doc.new_box_id().0,
            shapes: Vec::new(),
            boxes: Vec::new(),
        };
        let on = |c| {
            readable(
                doc,
                &theme(c, None),
                [ThemeColor::Light1, ThemeColor::Dark1],
            )
        };
        let inks = [on(ThemeColor::Accent1), on(ThemeColor::Text2)];
        draw(cover, &mut sheet, inks);
        let Sheet { shapes, boxes, .. } = sheet;

        let mut ops = self.uncover();
        let doc = &mut self.core.doc;
        for (id, paras) in boxes {
            let mut blocks = Fragment::default();
            for p in paras {
                let id = doc.new_block_id();
                blocks.top.push(id);
                blocks.blocks.push((id, Block::Paragraph(p)));
            }
            ops.push(DocOp::InsertBlocks {
                parent: Container::Box(id),
                after: None,
                blocks,
            });
        }
        let mut line = RichText::default();
        for s in shapes {
            line.push_object(Inline::Shape(s), CharFormat::default());
        }
        line.push_str(&PAGE_BREAK.to_string(), CharFormat::default());
        let id = doc.new_block_id();
        let first = Paragraph {
            text: line,
            format: ParaFormat {
                space_before: Some(0),
                space_after: Some(0),
                ..ParaFormat::default()
            },
        };
        ops.push(DocOp::InsertBlocks {
            parent: Container::Body,
            after: None,
            blocks: Fragment {
                top: vec![id],
                blocks: vec![(id, Block::Paragraph(first))],
            },
        });
        let properties = Properties {
            title: text.title.clone(),
            subject: text.subtitle.clone(),
            author: text.author.clone(),
            company: text.company.clone(),
            ..doc.properties.clone()
        };
        if properties != doc.properties {
            ops.push(DocOp::SetProperties(Box::new(properties)));
        }
        // No header on the cover, and the page after it is the first.
        let mut new = page;
        new.first_page = true;
        if !self.has_cover() && page.first_number.is_none() {
            new.first_number = Some(0);
        }
        if new != page {
            ops.extend(self.core.doc.set_section_page(section, new));
        }
        self.close_header();
        self.put_step("Cover page", Plan::at(ops, Pos::new(id, 0)))
    }

    pub fn remove_cover(&mut self) -> bool {
        let Some(first) = self.cover_at() else {
            return false;
        };
        let doc = &mut self.core.doc;
        let section = doc.section_of(first).unwrap_or(Section::Last);
        let page = *doc.section_page(section).unwrap_or(&doc.page);
        let mut ops = self.uncover();
        let doc = &mut self.core.doc;
        let rest = doc.body().iter().skip(1);
        let after = match rest.copied().find(|b| doc.paragraph(*b).is_some()) {
            Some(b) => b,
            None => {
                let id = doc.new_block_id();
                let p = Block::Paragraph(Paragraph::default());
                ops.push(DocOp::InsertBlocks {
                    parent: Container::Body,
                    after: None,
                    blocks: Fragment {
                        top: vec![id],
                        blocks: vec![(id, p)],
                    },
                });
                id
            }
        };
        if page.first_number == Some(0) {
            let mut new = page;
            (new.first_number, new.first_page) = (None, false);
            ops.extend(self.core.doc.set_section_page(section, new));
        }
        self.close_header();
        self.put_step("Remove cover page", Plan::at(ops, Pos::new(after, 0)))
    }
}

#[cfg(test)]
mod tests {
    use ed_text::FakeShaper;

    use super::*;

    fn says() -> CoverText {
        CoverText {
            title: "नदी र Rivers".into(),
            subtitle: String::new(),
            author: "A. Rai".into(),
            company: "Office".into(),
            date: "22 December 2026".into(),
        }
    }

    #[test]
    fn a_cover_comes_changes_and_goes() {
        let mut e = DocEditor::new(FakeShaper, ed_docx::blank());
        e.type_text("text");
        let before = e.doc().clone();
        for cover in Cover::ALL {
            assert!(e.set_cover(cover, &says()));
            assert_eq!(e.doc().body().len(), before.body().len() + 1, "{cover:?}");
            assert_eq!(e.cover_text(), says(), "{cover:?}");
        }
        assert_eq!(e.doc().properties.title, "नदी र Rivers");
        assert_eq!(e.doc().page.first_number, Some(0));
        assert!(e.doc().page.first_page);
        // Its shapes stay inside the page, or Word would move them.
        let paper = (
            i64::from(e.doc().page.width) * 635,
            i64::from(e.doc().page.height) * 635,
        );
        let first = e.doc().paragraph(e.doc().body()[0]).unwrap();
        for o in &first.text.objects {
            let Inline::Shape(s) = o else { panic!() };
            let p = s.placement.unwrap();
            let (Place::At(x), Place::At(y)) = (p.x, p.y) else {
                panic!()
            };
            assert!(x >= 0 && x + s.width <= paper.0 + 10, "{}", s.name);
            assert!(y >= 0 && y + s.height <= paper.1 + 10, "{}", s.name);
        }
        assert!(e.remove_cover());
        assert_eq!(e.doc().body(), before.body());
        assert_eq!(e.doc().page, before.page);
        for _ in 0..6 {
            assert!(e.undo());
        }
        assert_eq!(e.doc().body(), before.body());
        assert_eq!(e.doc().properties, before.properties);
        assert!(!e.remove_cover());
    }

    #[test]
    fn a_cover_is_a_page_of_its_own() {
        let mut e = DocEditor::new(FakeShaper, ed_docx::blank());
        e.set_viewport(1000.0);
        e.type_text("text");
        e.set_cover(Cover::Night, &says());
        e.lay_out_all();
        assert_eq!(e.page_list().len(), 2);
    }
}
