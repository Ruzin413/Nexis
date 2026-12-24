//! Makes the document.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use ed_model::doc::{
    self, Anchor, Block, BlockId, BorderLine, BorderSide, BoxId, Cell, CharFormat, Color, Columns,
    Container, Doc, FontRef, FromX, FromY, HeaderKind, HeaderPages, HeaderPlace, Image, Inline,
    LineSpacing, Link, Media, NOTE_NUMBER, NoteId, NoteKind, Opaque, PageBorder, PageField,
    PageSetup, ParaBorders, ParaFormat, Paragraph, Place, Placement, RichText, Row, SectionStart,
    Shape, ShapeFill, ShapeLine, Style as DocStyle, StyleKind, TabAlign, TabLeader, TabStop, Table,
    Underline, VMerge, VerticalAlign, Wrap,
};

use crate::flow::Pitches;
use crate::flow::{Item, Placed, Section, cell_paragraphs};
use crate::fonts::{Cut, Rulers, cut_of, highlight, is_readable, marker_behind, measures};
use crate::layout::{Boxed, Float, Line, MARGIN, Table as FoundTable, Thing};
use crate::notes::{Label, Notes};
use crate::numbers::Lists;
use crate::page::{Extras, Inset, Look, Rule, Shown};
use crate::para::{Align, Para, paragraphs};
use crate::repeat::{Counted, Headers, Repeated, Splitter};
use crate::styles::{Role, Style, Styles, extra, is_complex, spacing_of, squeezed};
use crate::text::{Bit, Text, Words};
use crate::wrap;
use ed_model::doc::LINE_BREAK;

/// [`ed_model::doc::COLUMN_BREAK`] as text.
const COLUMN_BREAK_TEXT: &str = "\u{E}";

/// Where a link leads.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Address(String),
    /// A page and the height on it, from its top.
    Place(usize, f32),
}

pub struct Input {
    pub sections: Vec<Section>,
    pub placed: Vec<Placed>,
    pub styles: Styles,
    pub headers: [Headers; 2],
    pub targets: Vec<Target>,
    pub media: BTreeMap<String, Media>,
    pub words: Words,
    pub properties: doc::Properties,
    pub notes: Notes,
    /// The colour of the pages.
    pub background: Option<u32>,
    /// How much further apart the letters of some fonts stand, in twips.
    pub fits: BTreeMap<Cut, i16>,
    pub rulers: Option<Rulers>,
}

pub fn twips(points: f32) -> i32 {
    // Files round to a twentieth of a point or worse.
    ((points * 2.0).round() * 10.0).clamp(-31_000.0, 31_000.0) as i32
}

fn emu(points: f32) -> i64 {
    (f64::from(points) * 12_700.0).round() as i64
}

fn half_points(size: f32) -> u32 {
    (size * 2.0).round().clamp(2.0, 3276.0) as u32
}

fn align(align: Align) -> doc::Align {
    match align {
        Align::Left => doc::Align::Left,
        Align::Center => doc::Align::Center,
        Align::Right => doc::Align::Right,
        Align::Justify => doc::Align::Justify,
    }
}

fn style_id(role: Role) -> String {
    match role {
        Role::Body => "Normal".into(),
        Role::Title => "Title".into(),
        Role::Subtitle => "Subtitle".into(),
        Role::Heading(level) => format!("Heading{level}"),
        Role::Note => "FootnoteText".into(),
    }
}

struct Builder {
    doc: Doc,
    styles: Styles,
    targets: Vec<Target>,
    words: Words,
    lists: Lists,
    /// How links look, if they are alike.
    link_look: Option<(u32, bool)>,
    /// The names of the places that links lead to.
    names: HashMap<usize, String>,
    /// The last paragraph, which the next one may still change.
    pending: Option<Paragraph>,
    /// The last block, and whether it is a paragraph.
    last: Option<(BlockId, bool)>,
    /// What each note is called by.
    notes: Vec<(NoteId, Label)>,
    /// Objects on a page lie in the order in which they came.
    order: u32,
    fits: BTreeMap<Cut, i16>,
    rulers: Option<Rulers>,
    /// What the paragraph that is being made adds to that, for as many lines as
    /// it had.
    more: i32,
    /// Where the text of a page ends.
    lowest: f32,
    /// The colour behind the text that is being made.
    background: u32,
    /// The levels of the lines of a table of contents.
    contents: Vec<Option<u8>>,
}

pub fn build(mut input: Input) -> Result<Doc, doc::DocError> {
    let mut names: HashMap<usize, String> = HashMap::new();
    let mut anchors: HashMap<usize, Vec<String>> = HashMap::new();
    for (index, target) in input.targets.iter().enumerate() {
        let Target::Place(page, y) = target else {
            continue;
        };
        // The first thing below the place, or the last one above it.
        let is_below = |placed: &Placed| (placed.page, placed.item.top() + 3.0) >= (*page, *y);
        let at = input.placed.iter().position(is_below);
        let at = at.unwrap_or(input.placed.len().saturating_sub(1));
        let name = format!("_Place{}", at + 1);
        let known = anchors.entry(at).or_default();
        if !known.contains(&name) {
            known.push(name.clone());
        }
        names.insert(index, name);
    }

    let note_paras = note_paragraphs(&input.notes, &input.sections);
    let mut styles = input.styles;
    if !note_paras.is_empty() {
        let all: Vec<Para> = note_paras.iter().flatten().cloned().collect();
        styles.add_note(&all);
    }
    let ids = input.notes.all.iter().zip(1..);
    let ids = ids.map(|(note, id)| {
        let kind = note.kind;
        (NoteId { kind, id }, note.label.clone())
    });
    let mut builder = Builder {
        notes: ids.collect(),
        order: 0,
        contents: contents(&input.placed, &styles.roles),
        background: input.background.unwrap_or(0xFF_FFFF),
        fits: input.fits,
        rulers: input.rulers,
        more: 0,
        lowest: input
            .sections
            .first()
            .map_or(792.0, |section| section.frame.bottom),
        doc: Doc::default(),
        link_look: link_look(&input.placed),
        styles,
        targets: input.targets,
        words: input.words,
        lists: Lists::default(),
        names,
        pending: None,
        last: None,
    };
    builder.doc.media = input.media;
    builder.doc.properties = input.properties;
    builder.add_styles();
    let (pages, missing) = setups(&input.sections, &input.placed, &input.headers);
    tighten(&mut input.placed, &input.sections, &missing);
    builder.body(&input.placed, &pages, &anchors)?;
    builder.doc.page.background = input.background;
    builder.add_notes(&note_paras)?;
    builder.doc.note_numbers = input.notes.setup.clone();
    let sections = builder.doc.sections();
    let first = sections.first().copied().unwrap_or(doc::Section::Last);
    for (kind, headers) in [HeaderKind::Header, HeaderKind::Footer]
        .into_iter()
        .zip(&input.headers)
    {
        let sides = input.sections.first().map_or((72.0, 540.0), |section| {
            (section.frame.left, section.frame.right)
        });
        let all = [
            (HeaderPages::Default, headers.usual.as_ref()),
            (
                HeaderPages::First,
                headers.first.as_ref().and_then(Option::as_ref),
            ),
            (
                HeaderPages::Even,
                headers.even.as_ref().and_then(Option::as_ref),
            ),
        ];
        for (which, repeated) in all {
            if let Some(repeated) = repeated {
                let place = HeaderPlace::new(first, kind, which);
                builder.header(place, repeated, sides)?;
            }
        }
    }
    let Builder { mut doc, lists, .. } = builder;
    doc.numbering = lists.finish();
    Ok(doc)
}

/// The paragraphs of each note, which may go on over a page.
fn note_paragraphs(notes: &Notes, sections: &[Section]) -> Vec<Vec<Para>> {
    let sides = sections.first().map_or((72.0, 540.0), |section| {
        (section.frame.left, section.frame.right)
    });
    let pages = notes.all.iter().flat_map(|note| &note.pages);
    let pitches = Pitches::of(pages.map(Vec::as_slice));
    let of = |note: &crate::notes::Note| {
        let mut out: Vec<Para> = Vec::new();
        for lines in &note.pages {
            // Those below a column are as wide as it is.
            let start = lines.iter().map(|line| line.x0).fold(f32::MAX, f32::min);
            let end = lines.iter().map(|line| line.x1).fold(f32::MIN, f32::max);
            let columns = sections.iter().flat_map(|section| &section.columns);
            let mut own = columns.filter(|column| {
                column.1 - column.0 < (sides.1 - sides.0) * 0.7
                    && (-2.0..24.0).contains(&(start - column.0))
                    && end < column.1 + 4.0
            });
            let sides = own.next().copied().unwrap_or(sides);
            for para in paragraphs(lines.clone(), sides, &pitches) {
                match out.last_mut() {
                    Some(last) if last.goes_on_with(&para) => last.add(para),
                    _ => out.push(para),
                }
            }
        }
        out
    };
    notes.all.iter().map(of).collect()
}

/// The page of each section, and how much room is still missing on its pages.
fn setups(
    sections: &[Section],
    placed: &[Placed],
    [header, footer]: &[Headers; 2],
) -> (Vec<PageSetup>, Vec<f32>) {
    let needs = slack(sections, placed);
    let mut slack = needs.clone();
    // Not into the footer.
    for (own, section) in slack.iter_mut().zip(sections) {
        let line = footer.usual.as_ref().and_then(|own| own.lines.first());
        let end = line.map_or(section.frame.height - 18.0, |line| line.y - line.size * 1.3);
        *own = own.min(end - section.frame.bottom).max(0.0);
    }
    let has_first = header.first.is_some() || footer.first.is_some();
    let has_even = header.even.is_some() || footer.even.is_some();
    let mut out: Vec<PageSetup> = sections
        .iter()
        .enumerate()
        .map(|(index, section)| {
            let frame = &section.frame;
            let columns = &section.columns;
            let gap = |pair: &[(f32, f32)]| pair[1].0 - pair[0].1;
            let first_gap = columns.windows(2).map(gap).next().unwrap_or(36.0);
            let widths = columns.iter().map(|c| c.1 - c.0);
            let widest = widths.clone().fold(0.0, f32::max);
            let is_even = widths.clone().all(|w| (w - widest).abs() < 3.0);
            let count = columns.len().clamp(1, 45);
            let columns = if is_even {
                Columns::equal(count as u8, twips(first_gap).max(0))
            } else {
                let gaps = columns.windows(2).map(gap).chain([0.0]);
                let own: Vec<doc::Column> = widths
                    .zip(gaps)
                    .map(|(width, gap)| doc::Column {
                        width: twips(width).max(1),
                        gap: twips(gap).max(0),
                    })
                    .collect();
                Columns::custom(&own).unwrap_or(Columns::equal(count as u8, 720))
            };
            let base = PageSetup::a4();
            // The header starts where its first line does.
            let edge = |repeated: Option<&Repeated>, is_header: bool| {
                let lines = &repeated?.lines;
                let line = if is_header {
                    lines.first()
                } else {
                    lines.last()
                }?;
                let (height, ascent) = line
                    .chunks
                    .first()
                    .and_then(|chunk| chunk.runs.first())
                    .map_or((1.2, 0.94), |run| measures(&run.look.family));
                Some(twips(if is_header {
                    line.y - ascent * line.size
                } else {
                    frame.height - line.y - (height - ascent) * line.size
                }))
            };
            let mut page = PageSetup {
                width: (frame.width * 20.0).round() as i32,
                height: (frame.height * 20.0).round() as i32,
                landscape: frame.width > frame.height,
                top: twips(frame.top),
                right: twips(frame.width - frame.right).max(0),
                bottom: twips(frame.height - frame.bottom - slack[index]),
                left: twips(frame.left).max(0),
                header: edge(header.usual.as_ref(), true)
                    .unwrap_or(base.header)
                    .max(0),
                footer: edge(footer.usual.as_ref(), false)
                    .unwrap_or(base.footer)
                    .max(0),
                first_page: has_first && index == 0,
                even_and_odd: has_even,
                start: if section.is_continuous && index > 0 {
                    SectionStart::Continuous
                } else {
                    SectionStart::NextPage
                },
                columns,
                ..base
            };
            let offset = if header.offset != 0 {
                header.offset
            } else {
                footer.offset
            };
            let is_front = !sections[..=index].iter().any(|section| section.restarts);
            if is_front && (header.is_roman || footer.is_roman) {
                page.number_format = doc::PageNumbers::LowerRoman;
            }
            page.first_number = u32::try_from(offset + 1)
                .ok()
                .filter(|n| index == 0 && *n != 1);
            if section.restarts {
                page.first_number = Some(1);
            }
            if page.is_valid() { page } else { base }
        })
        .collect();
    if out.is_empty() {
        out.push(PageSetup::a4());
    }
    let missing = needs.iter().zip(&slack).map(|(need, own)| need - own);
    (out, missing.collect())
}

/// How most links look: their colour, and whether they have a line below.
fn link_look(placed: &[Placed]) -> Option<(u32, bool)> {
    let mut counter = crate::styles::Counter::new();
    for own in placed {
        if let Item::Para(para) = &own.item {
            for run in para.chunks().flat_map(|chunk| &chunk.runs) {
                if run.extras.link.is_some() {
                    counter.add((run.look.color, run.extras.underline), 1);
                }
            }
        }
    }
    counter.most().filter(|look| look.0 != 0)
}

impl Builder {
    fn add_styles(&mut self) {
        let body = self.styles.of[&Role::Body].clone();
        let mut normal = DocStyle::new("Normal", "Normal", StyleKind::Paragraph);
        normal.is_default = true;
        normal.in_gallery = true;
        normal.para = ParaFormat {
            space_after: Some(twips(body.after)),
            line_spacing: Some(LineSpacing::Auto(body.spacing)),
            ..ParaFormat::default()
        };
        normal.chars = style_chars(&body, None);
        let fit = self.fit(&body.look);
        normal.chars.spacing = (fit != 0).then_some(model_spacing(fit));
        self.doc.styles.insert(normal.id.clone(), normal);
        let id = "DefaultParagraphFont";
        let mut font = DocStyle::new(id, "Default Paragraph Font", StyleKind::Character);
        font.is_default = true;
        self.doc.styles.insert(id.into(), font);

        self.add_note_styles(&body, id);
        let mut roles: Vec<Role> = vec![Role::Title, Role::Subtitle];
        roles.extend((1..=9).map(Role::Heading));
        for role in roles {
            let name = match role {
                Role::Title => "title".to_string(),
                Role::Subtitle => "subtitle".to_string(),
                Role::Heading(level) => format!("heading {level}"),
                Role::Body | Role::Note => continue,
            };
            let Some(mut style) = self.doc.builtin_style(&name) else {
                continue;
            };
            let Some(own) = self.styles.of.get(&role) else {
                // The next levels are there to go on with.
                if matches!(role, Role::Heading(1..=3)) {
                    let family = FontRef::Name(body.look.family.to_string());
                    style.chars.font = Some(family);
                    style.chars.font_cs = Some(FontRef::Name(body.complex.to_string()));
                    self.doc.styles.insert(style.id.clone(), style);
                }
                continue;
            };
            style.id = style_id(role);
            style.in_gallery = true;
            style.para = ParaFormat {
                space_before: Some(twips(own.before)),
                space_after: Some(twips(own.after)),
                line_spacing: (own.spacing != body.spacing)
                    .then_some(LineSpacing::Auto(own.spacing)),
                align: (own.align != Align::Left).then(|| align(own.align)),
                outline: style.para.outline,
                keep_next: matches!(role, Role::Heading(_)).then_some(true),
                keep_lines: matches!(role, Role::Heading(_)).then_some(true),
                ..ParaFormat::default()
            };
            style.chars = style_chars(own, Some(&body));
            style.chars.spacing = Some(self.fit(&own.look))
                .filter(|own| *own != fit)
                .map(model_spacing);
            self.doc.styles.insert(style.id.clone(), style);
        }
        let mut levels: Vec<u8> = self.contents.iter().flatten().copied().collect();
        levels.sort_unstable();
        levels.dedup();
        for level in levels {
            // As the text, for each line says where it is.
            let id = format!("TOC{level}");
            let mut style = DocStyle::new(&id, &format!("toc {level}"), StyleKind::Paragraph);
            style.based_on = Some("Normal".into());
            self.doc.styles.insert(id, style);
        }
        if let Some((color, is_underlined)) = self.link_look {
            let mut link = DocStyle::new("Hyperlink", "Hyperlink", StyleKind::Character);
            link.based_on = Some(id.into());
            link.chars.color = Some(Color::Rgb(color));
            link.chars.underline = is_underlined.then_some(Underline::Single);
            self.doc.styles.insert(link.id.clone(), link);
        }
    }

    fn add_note_styles(&mut self, body: &Style, base: &str) {
        let Some(note) = self.styles.of.get(&Role::Note).cloned() else {
            return;
        };
        let kinds = [
            (NoteKind::Footnote, "Footnote", "footnote"),
            (NoteKind::Endnote, "Endnote", "endnote"),
        ];
        for (kind, id, name) in kinds {
            if !self.notes.iter().any(|(note, _)| note.kind == kind) {
                continue;
            }
            let (text, number) = (format!("{id}Text"), format!("{id}Reference"));
            let mut style = DocStyle::new(&text, &format!("{name} text"), StyleKind::Paragraph);
            style.based_on = Some("Normal".into());
            style.para = ParaFormat {
                space_after: Some(0),
                line_spacing: Some(LineSpacing::Auto(note.spacing)),
                ..ParaFormat::default()
            };
            style.chars = style_chars(&note, Some(body));
            let fit = self.fit(&note.look);
            style.chars.spacing = Some(fit)
                .filter(|own| *own != self.fit(&body.look))
                .map(model_spacing);
            self.doc.styles.insert(text, style);
            let mut style =
                DocStyle::new(&number, &format!("{name} reference"), StyleKind::Character);
            style.based_on = Some(base.into());
            style.chars.vertical = Some(VerticalAlign::Superscript);
            self.doc.styles.insert(number, style);
        }
    }

    /// The number or sign of note `index`, in the text or in the note.
    fn note_mark(&self, index: usize, is_in_note: bool) -> Option<(Inline, CharFormat)> {
        let (id, label) = self.notes.get(index)?;
        let name = match id.kind {
            NoteKind::Footnote => "Footnote",
            NoteKind::Endnote => "Endnote",
        };
        let chars = CharFormat {
            style: Some(format!("{name}Reference")),
            ..CharFormat::default()
        };
        let object = if is_in_note {
            Inline::Opaque(Opaque {
                kind: NOTE_NUMBER.into(),
                text: String::new(),
                raw: "".into(),
            })
        } else if label.is_sign() {
            // Word takes the rest of the run for the mark.
            let raw = format!(
                "<w:r><w:rPr><w:rStyle w:val=\"{name}Reference\"/></w:rPr>\
                 <w:{}Reference w:customMarkFollows=\"1\" w:id=\"{}\"/><w:t>{}</w:t></w:r>",
                name.to_lowercase(),
                id.id,
                label.text
            );
            Inline::Opaque(Opaque {
                kind: name.to_lowercase(),
                text: label.text.clone(),
                raw: raw.into(),
            })
        } else {
            Anchor::Note(*id).inline()
        };
        Some((object, chars))
    }

    fn add_notes(&mut self, notes: &[Vec<Para>]) -> Result<(), doc::DocError> {
        for (index, paras) in notes.iter().enumerate() {
            let Some((id, label)) = self.notes.get(index).cloned() else {
                break;
            };
            let mark = if label.is_sign() {
                let chars = self.note_mark(index, true).map(|mark| mark.1);
                let mut text = RichText::default();
                text.push_str(&label.text, chars.unwrap_or_default());
                text
            } else {
                let mut text = RichText::default();
                if let Some((object, chars)) = self.note_mark(index, true) {
                    text.push_object(object, chars);
                }
                text
            };
            let mut start = Some(mark);
            for (at, para) in paras.iter().enumerate() {
                let sides = (0.0, 0.0);
                let (own, mut format) = self.para(para, Role::Note, paras.get(at + 1), sides);
                if id.kind == NoteKind::Endnote {
                    format.style = Some("EndnoteText".into());
                }
                // Tabs and indents were measured from the number.
                (format.tabs, format.indent_right) = (None, None);
                let mut text = start.take().unwrap_or_default();
                if at == 0 {
                    text.push_str(" ", CharFormat::default());
                }
                text.append(own);
                self.append(Container::Note(id), text, format)?;
            }
            if let Some(text) = start {
                let format = ParaFormat {
                    style: Some("FootnoteText".into()),
                    ..ParaFormat::default()
                };
                self.append(Container::Note(id), text, format)?;
            }
        }
        Ok(())
    }

    /// The code of the field that a table of contents is, if it starts here.
    fn contents_start(&self, index: usize) -> Option<String> {
        self.contents[index]?;
        let above = index.checked_sub(1).and_then(|above| self.contents[above]);
        let all = self.contents[index..].iter().map_while(|level| *level);
        let most = all.max().unwrap_or(3).max(3);
        above
            .is_none()
            .then(|| format!("TOC \\o \"1-{most}\" \\h \\z \\u"))
    }

    /// The style and the end of the lines of a table of contents.
    fn mark_contents(&self, index: usize, text: &mut RichText, format: &mut ParaFormat) {
        let Some(level) = self.contents[index] else {
            return;
        };
        format.style = Some(format!("TOC{level}"));
        if self.contents.get(index + 1).copied().flatten().is_none() {
            text.push_object(Inline::field_end(), CharFormat::default());
        }
    }

    /// Pictures and boxes that belong to the lines of a paragraph.
    fn floats(
        &mut self,
        text: &mut RichText,
        para: &Para,
        sides: (f32, f32),
    ) -> Result<(), doc::DocError> {
        let floats: Vec<&Float> = para.lines.iter().flat_map(|line| &line.floats).collect();
        if floats.is_empty() {
            return Ok(());
        }
        let top = Item::Para(para.clone()).top();
        self.place_floats(text, floats, top, sides)
    }

    fn place_floats(
        &mut self,
        text: &mut RichText,
        floats: Vec<&Float>,
        top: f32,
        sides: (f32, f32),
    ) -> Result<(), doc::DocError> {
        for float in floats {
            let area = float.thing.area();
            self.order += 1;
            let placement = Placement {
                wrap: if float.is_behind {
                    Wrap::Behind
                } else {
                    Wrap::Square
                },
                x: Place::At(emu(area.x0 - sides.0)),
                y: Place::At(emu(area.y0 - top)),
                order: self.order * 1024,
                ..Placement::default()
            };
            let placement = if float.on_page {
                Placement {
                    wrap: if float.is_behind {
                        Wrap::Behind
                    } else {
                        Wrap::Front
                    },
                    from_x: FromX::Page,
                    x: Place::At(emu(area.x0)),
                    from_y: FromY::Page,
                    y: Place::At(emu(area.y0)),
                    ..placement
                }
            } else {
                placement
            };
            let object = match &float.thing {
                Thing::Shown(shown) => {
                    let known = shown.picture.clone();
                    let Some(media) = known.filter(|key| self.doc.media.contains_key(key)) else {
                        continue;
                    };
                    doc::Inline::Image(Image {
                        media,
                        width: emu(area.width()),
                        height: emu(area.height()),
                        placement: Some(placement),
                        description: doc::clean_text(&shown.text),
                        ..Image::default()
                    })
                }
                Thing::Boxed(boxed) => self.text_box(boxed, placement)?,
                Thing::Table(table) => self.table_box(table, placement)?,
            };
            text.push_object(object, CharFormat::default());
        }
        Ok(())
    }

    /// A table that text goes around, in a box without a frame.
    fn table_box(
        &mut self,
        table: &FoundTable,
        placement: Placement,
    ) -> Result<Inline, doc::DocError> {
        let area = table.grid.area();
        let id: BoxId = self.doc.new_box_id();
        self.table(table, (area.x0, area.x1), Container::Box(id))?;
        // A box ends with a paragraph, whatever is above it.
        let last = ParaFormat {
            space_after: Some(0),
            line_spacing: Some(LineSpacing::Exact(20)),
            ..ParaFormat::default()
        };
        self.append(Container::Box(id), RichText::default(), last)?;
        Ok(Inline::Shape(Shape {
            width: emu(area.width() + 1.0),
            height: emu((area.height() + 2.0).min(self.lowest - area.y0).max(20.0)),
            placement: Some(placement),
            fill: ShapeFill::None,
            line: None,
            text: Some(id),
            insets: [0; 4],
            ..Shape::default()
        }))
    }

    fn text_box(&mut self, boxed: &Boxed, placement: Placement) -> Result<Inline, doc::DocError> {
        let area = boxed.area;
        let id: BoxId = self.doc.new_box_id();
        let paras = cell_paragraphs(&boxed.lines, boxed.inner, MARGIN);
        let room: [f32; 4] = if boxed.line.is_some() {
            [7.2, 3.6, 7.2, 3.6]
        } else {
            [0.0; 4]
        };
        let insets = room.map(emu);
        let body = self.styles.of[&Role::Body].clone();
        let outside = std::mem::replace(&mut self.background, boxed.fill.unwrap_or(0xFF_FFFF));
        for (index, para) in paras.iter().enumerate() {
            let sides = (boxed.inner.x0 + room[0], boxed.inner.x1 - room[2]);
            let (text, mut format) = self.para(para, Role::Body, paras.get(index + 1), sides);
            if index + 1 == paras.len() {
                format.space_after = tight(&body).space_after;
            }
            // The insets are not the ones of cells.
            format.indent_left = format.indent_left.filter(|left| left.abs() > 60);
            if boxed.turn != 0 {
                format.line_spacing = Some(LineSpacing::Auto(240));
            }
            self.append(Container::Box(id), text, format)?;
        }
        self.background = outside;
        Ok(Inline::Shape(Shape {
            width: emu(area.width()),
            height: emu(area.height()),
            placement: Some(placement),
            fill: match boxed.fill {
                Some(color) => ShapeFill::Solid(Color::Rgb(color)),
                None => ShapeFill::None,
            },
            line: boxed.line.map(|(width, color)| ShapeLine {
                color: Color::Rgb(color),
                width: emu(width.max(0.25)),
                ..ShapeLine::default()
            }),
            rotation: i32::from(boxed.turn).rem_euclid(360) * 60_000,
            text: Some(id),
            insets,
            ..Shape::default()
        }))
    }

    /// What `bit` has beside its style.
    fn chars(&self, bit: &Bit, style: &Style) -> CharFormat {
        let (look, extras) = (&*bit.look, &bit.extras);
        let mut out = look_chars(look, style, &bit.text);
        self.extras(&mut out, extras, look, style);
        if bit.text.chars().any(is_complex) {
            // Else Word takes the font for Latin letters, and for what that
            // one lacks a font of its own choice.
            out.complex = Some(true);
        }
        if !bit.text.trim().is_empty() {
            let is_other = bit.text.chars().any(is_complex);
            let own = if is_other { 0 } else { self.fit(look) };
            let own = own + i32::from(extras.spacing) + self.more;
            let own = Some(own).filter(|own| *own != self.fit(&style.look));
            out.spacing = own.map(model_spacing);
        }
        out
    }

    /// The room between letters that a font needs, in twips.
    fn fit(&self, look: &Look) -> i32 {
        self.fits.get(&cut_of(look)).copied().map_or(0, i32::from)
    }

    fn extras(&self, out: &mut CharFormat, extras: &Extras, look: &Look, style: &Style) {
        if extras.underline {
            out.underline = Some(Underline::Single);
        }
        if extras.strike {
            out.strike = Some(true);
        }
        out.highlight = extras.highlight.and_then(highlight);
        // Light text on a dark area that this document does not have here.
        if let Some(behind) = extras.behind.filter(|_| out.highlight.is_none())
            && !is_readable(look.color, self.background)
        {
            out.highlight = Some(marker_behind(behind, look.color));
        }
        if extras.rise != 0 {
            let is_raised = extras.rise > 0;
            out.vertical = Some(if is_raised {
                VerticalAlign::Superscript
            } else {
                VerticalAlign::Subscript
            });
            // The program makes the letters smaller itself.
            let full = look.size / 0.65;
            if (full - style.look.size).abs() < 1.1 {
                (out.size, out.size_cs) = (None, None);
            } else {
                (out.size, out.size_cs) = (Some(half_points(full)), Some(half_points(full)));
            }
        }
        let Some(link) = extras.link.map(|link| link as usize) else {
            return;
        };
        out.link = match self.targets.get(link) {
            Some(Target::Address(url)) => Some(Link {
                url: Some(url.clone()),
                ..Link::default()
            }),
            Some(Target::Place(..)) => self.names.get(&link).map(|name| Link {
                anchor: Some(name.clone()),
                ..Link::default()
            }),
            None => None,
        };
        if out.link.is_some() && look.color == 0 {
            // As it is, whatever links look like elsewhere.
            out.color = Some(Color::Rgb(0));
        }
        if out.link.is_some() && self.link_look == Some((look.color, extras.underline)) {
            out.style = Some("Hyperlink".into());
            (out.color, out.underline) = (None, None);
        }
    }

    fn body(
        &mut self,
        placed: &[Placed],
        pages: &[PageSetup],
        anchors: &HashMap<usize, Vec<String>>,
    ) -> Result<(), doc::DocError> {
        let mut marks = 0;
        // The room that the paragraph above asks for below it.
        let mut above: Option<Above> = None;
        for (index, own) in placed.iter().enumerate() {
            if index > 0 && own.section != placed[index - 1].section {
                self.end_section(&pages[placed[index - 1].section])?;
                if pages[own.section].start != SectionStart::Continuous {
                    above = None;
                }
            }
            let is_new_page = index > 0
                && own.section == placed[index - 1].section
                && own.page > placed[index - 1].page
                && (breaks_early(placed, index) || starts_page(placed, index) || [index - 1, index].into_iter().any(|at| {
                    let own = &placed[at];
                    matches!(&own.item, Item::Shown(shown) if fills_page(shown, pages[own.section]))
                }));
            // The column above ends though there was room.
            let is_new_column = index > 0
                && !is_new_page
                && own.section == placed[index - 1].section
                && own.page == placed[index - 1].page
                && own.sides.0 > placed[index - 1].sides.1 - 1.0
                && breaks_early(placed, index);
            let start = match (is_new_page, is_new_column) {
                (true, _) => "\u{C}",
                (_, true) => COLUMN_BREAK_TEXT,
                _ => "",
            };
            let is_new_page = is_new_page || is_new_column;
            match &own.item {
                Item::Table(table) => {
                    let gap = own.gap.filter(|_| !is_new_page);
                    if let (Some(gap), Some(above)) = (gap, above) {
                        let gap = gap - above.extra;
                        if (gap - above.after).abs() > 0.8 {
                            let after = Some(twips(gap.max(0.0)));
                            self.change(|format| format.space_after = after);
                        }
                    }
                    self.flush()?;
                    if self.last.is_some_and(|last| !last.1) && !is_new_page {
                        // Two tables would become one.
                        let format = ParaFormat {
                            space_after: Some(0),
                            line_spacing: Some(LineSpacing::Exact(
                                twips(gap.unwrap_or(1.0)).clamp(20, 1440),
                            )),
                            ..ParaFormat::default()
                        };
                        self.append(Container::Body, RichText::default(), format)?;
                    }
                    if is_new_page {
                        let text = RichText::plain(start, CharFormat::default());
                        self.append(Container::Body, text, ParaFormat::default())?;
                    }
                    let id = self.table(table, own.sides, Container::Body)?;
                    self.last = Some((id, false));
                    above = None;
                }
                item => {
                    let mut text = RichText::default();
                    let names = anchors.get(&index).map_or(&[][..], Vec::as_slice);
                    for name in names {
                        marks += 1;
                        let raw = format!("start id=\"{marks}\" name=\"{name}\"");
                        text.push_object(mark(&raw), CharFormat::default());
                        let raw = format!("end id=\"{marks}\"");
                        text.push_object(mark(&raw), CharFormat::default());
                    }
                    if is_new_page {
                        text.push_str(start, CharFormat::default());
                    }
                    let format = match item {
                        Item::Para(para) => {
                            let next = placed.get(index + 1).and_then(|next| match &next.item {
                                Item::Para(para) => Some(para),
                                _ => None,
                            });
                            let role = self.styles.roles[index];
                            self.floats(&mut text, para, own.sides)?;
                            let outside = self.background;
                            if let Some(fill) = band_behind(para) {
                                self.background = fill;
                            }
                            let (own_text, mut format) = self.para(para, role, next, own.sides);
                            self.background = outside;
                            if let Some(code) = self.contents_start(index) {
                                text.push_object(Inline::field_start(&code), CharFormat::default());
                            }
                            text.append(own_text);
                            borders(&mut format, para);
                            self.mark_contents(index, &mut text, &mut format);
                            // A title above a picture stays with it.
                            let is_title = para.lines.len() == 1
                                && placed.get(index + 1).is_some_and(|next| {
                                    matches!(next.item, Item::Shown(_))
                                        && next.page == own.page
                                        && next.gap.is_some_and(|gap| gap < 30.0)
                                });
                            if is_title {
                                format.keep_next = Some(true);
                            }
                            let gap = own.gap.filter(|_| !is_new_page);
                            above = self.space(&mut format, para, role, gap, above);
                            // The room above a heading counts at the top of a
                            // page that a break starts.
                            let is_start = is_new_page
                                || index == 0
                                || own.section != placed[index - 1].section
                                    && pages[own.section].start != SectionStart::Continuous;
                            let style = self.styles.of[&role].before;
                            let top = own.from_top.filter(|top| is_start && style - top > 3.0);
                            if let Some(top) = top.filter(|_| gap.is_none()) {
                                format.space_before = Some(twips(top.max(0.0)));
                            }
                            let mut floats = para.lines.iter().flat_map(|line| &line.floats);
                            if !is_new_page && floats.any(|float| !float.on_page) {
                                self.raise_space(&mut format, role);
                            }
                            format
                        }
                        Item::Shown(shown) if fills_page(shown, pages[own.section]) => {
                            above = None;
                            self.whole_page(&mut text, shown)
                        }
                        Item::Shown(shown) => {
                            let style = &self.styles.of[&Role::Body];
                            let (height, ascent) = measures(&style.look.family);
                            let after = style.after;
                            let extra = (height - ascent) * style.look.size;
                            let gap = own.gap.filter(|_| !is_new_page);
                            let mut before = None;
                            if let (Some(gap), Some(above)) = (gap, above) {
                                let gap = (gap - above.extra).max(0.0);
                                if (gap - above.after).abs() > 0.8 {
                                    self.change(|format| format.space_after = Some(twips(gap)));
                                }
                            } else {
                                before = gap.filter(|gap| *gap > 1.0).map(twips);
                            }
                            // It stands on the line, as letters do.
                            above = Some(Above {
                                after,
                                extra,
                                height: 0.0,
                                is_single: false,
                            });
                            let mut format = self.picture(&mut text, shown, own.sides);
                            format.space_before = before;
                            format
                        }
                        Item::Anchor(floats) => {
                            self.place_floats(&mut text, floats.iter().collect(), 0.0, own.sides)?;
                            ParaFormat {
                                space_after: Some(0),
                                line_spacing: Some(LineSpacing::Exact(20)),
                                ..ParaFormat::default()
                            }
                        }
                        Item::Table(_) => continue,
                    };
                    self.flush()?;
                    text.normalize();
                    self.pending = Some(Paragraph { text, format });
                }
            }
        }
        self.flush()?;
        if !self.last.is_some_and(|last| last.1) {
            self.append(Container::Body, RichText::default(), ParaFormat::default())?;
        }
        if let Some(page) = placed
            .last()
            .map(|own| &pages[own.section])
            .or(pages.first())
        {
            self.doc.page = *page;
        }
        self.doc.page.even_and_odd = pages.iter().any(|page| page.even_and_odd);
        Ok(())
    }

    fn append(
        &mut self,
        to: Container,
        mut text: RichText,
        format: ParaFormat,
    ) -> Result<BlockId, doc::DocError> {
        text.normalize();
        self.doc
            .append(to, Block::Paragraph(Paragraph { text, format }))
    }

    fn flush(&mut self) -> Result<(), doc::DocError> {
        if let Some(paragraph) = self.pending.take() {
            let id = self
                .doc
                .append(Container::Body, Block::Paragraph(paragraph))?;
            self.last = Some((id, true));
        }
        Ok(())
    }

    fn end_section(&mut self, page: &PageSetup) -> Result<(), doc::DocError> {
        self.flush()?;
        let block = match self.last {
            Some((block, true)) => block,
            _ => self.append(Container::Body, RichText::default(), ParaFormat::default())?,
        };
        self.doc.add_section_break(block, *page)
    }

    /// The text of a paragraph and its format without the space around it.
    fn para(
        &mut self,
        para: &Para,
        role: Role,
        next: Option<&Para>,
        sides: (f32, f32),
    ) -> (RichText, ParaFormat) {
        let style = self.styles.of[&role].clone();
        let mut text = Text::of(para, sides, &self.words);
        let mut format = ParaFormat {
            style: (role != Role::Body).then(|| style_id(role)),
            ..ParaFormat::default()
        };
        let own = match para.align {
            Align::Left if para.may_justify && self.styles.is_justified => Align::Justify,
            own => own,
        };
        if own != style.align {
            format.align = Some(align(own));
        }
        let (mut left, mut first) = (twips(para.left), twips(para.first));
        if role != Role::Body {
            self.lists.close();
        } else if para.label.is_some() {
            let look = para.lines[0].chunks[0].runs[0].look.clone();
            let rest = text.bits.last().map(|bit| bit.look.clone());
            let mut chars = CharFormat::default();
            // Numbers that are bold when their text is not, and so on.
            if let Some(rest) = rest {
                if look.bold && !rest.bold {
                    (chars.bold, chars.bold_cs) = (Some(true), Some(true));
                }
                if look.color != rest.color {
                    chars.color = Some(color(look.color));
                }
            }
            let is_followed = para.lines[0].chunks.len() > 1
                || text.bits.iter().any(|bit| bit.text.contains([' ', '\t']));
            let place = if is_followed {
                self.lists.place(para, next, chars)
            } else {
                None
            };
            if let (Some(place), Some(label)) = (place, &para.label) {
                text.cut(label.len);
                format.list = Some(place.num);
                format.list_level = Some(place.level);
                if (left - place.left).abs() > 20 || (first - place.first).abs() > 20 {
                    format.indent_left = Some(left);
                    format.indent_first = Some(first);
                }
                (left, first) = (0, 0);
            }
        }
        if format.list.is_none() && matches!(own, Align::Left | Align::Justify) {
            format.indent_left = (left.abs() > 20).then_some(left);
            format.indent_first = (first.abs() > 20).then_some(first);
        }
        let right = twips(para.right);
        format.indent_right = (right > 20).then_some(right);
        if text.bits.iter().any(|bit| bit.text.contains('\t')) && !text.tabs.is_empty() {
            text.tabs.sort_by_key(|stop| stop.pos);
            format.tabs = Some(text.tabs.as_slice().into());
        }
        self.more = self.correction(para, &text, sides);
        let mut out = RichText::default();
        for bit in &text.bits {
            let note = bit.extras.note.map(|note| note as usize);
            if let Some(inset) = bit.extras.inset {
                self.inset(&mut out, inset);
                let rest = bit.text.trim_start_matches(doc::OBJECT);
                if !rest.is_empty() {
                    out.push_str(rest, CharFormat::default());
                }
                continue;
            }
            if let Some((object, chars)) = note.and_then(|note| self.note_mark(note, false)) {
                out.push_object(object, chars);
                if bit.text.ends_with(' ') {
                    out.push_str(" ", CharFormat::default());
                }
                continue;
            }
            out.push_str(&bit.text, self.chars(bit, &style));
        }
        self.more = 0;
        (out, format)
    }

    /// What the letters of a paragraph in a stand-in font need for as many
    /// lines as it had.
    fn correction(&mut self, para: &Para, text: &Text, sides: (f32, f32)) -> i32 {
        let is_other = text.bits.iter().any(|bit| bit.look.is_other);
        let is_plain = text.bits.iter().all(|bit| {
            !bit.text.contains(['\t', LINE_BREAK])
                && !bit.text.chars().any(is_complex)
                && bit.extras.note.is_none()
        });
        let has_floats = para.lines.iter().any(|line| !line.floats.is_empty());
        let has_room = sides.1 - sides.0 > 40.0;
        if !is_other || !is_plain || has_floats || !has_room {
            return 0;
        }
        let Some(mut rulers) = self.rulers.take() else {
            return 0;
        };
        let rest = sides.1 - sides.0 - para.right - para.left;
        // Behind a label that hangs the text starts where the other lines do.
        let first = if para.label.is_some() && para.first < 0.0 {
            rest
        } else {
            rest - para.first
        };
        let fit = |bit: &Bit| self.fit(&bit.look) + i32::from(bit.extras.spacing);
        let count = para.lines.len();
        let more = wrap::correction(&text.bits, count, (first, rest), fit, &mut rulers);
        self.rulers = Some(rulers);
        more
    }

    /// Sets the room above a paragraph, which is the larger one of what the
    /// two paragraphs ask for, and its line spacing.
    fn space(
        &mut self,
        format: &mut ParaFormat,
        para: &Para,
        role: Role,
        gap: Option<f32>,
        above: Option<Above>,
    ) -> Option<Above> {
        let style = &self.styles.of[&role];
        let spacing = spacing_of(para, style);
        if spacing != style.spacing {
            format.line_spacing = Some(LineSpacing::Auto(spacing));
        }
        let mut before = style.before;
        if let (Some(gap), Some(above)) = (gap, above) {
            let mut gap = gap - above.extra;
            if gap < -0.4 && above.is_single && above.extra > 0.0 {
                // Too close for the spacing of the style.
                gap += above.extra;
                self.change(|format| format.line_spacing = Some(LineSpacing::Auto(240)));
            }
            if gap < -0.6 && above.is_single && above.height > 0.0 {
                // Lines of their own that stand closer than the font asks for.
                let share = (above.height + gap) / above.height;
                let own = (share * 240.0).round().clamp(160.0, 240.0) as u32;
                self.change(|format| format.line_spacing = Some(LineSpacing::Auto(own)));
            }
            let gap = if gap < 1.0 { 0.0 } else { gap };
            let asked = above.after.max(before);
            if gap > asked + 0.8 {
                before = gap;
            } else if gap < asked - 0.8 {
                if above.after > gap + 0.8 {
                    let after = Some(twips(gap));
                    self.change(|format| format.space_after = after);
                }
                before = before.min(gap);
            }
        } else if let Some(gap) = gap.filter(|gap| *gap > before + 0.8) {
            // Below a table or picture.
            before = gap;
        }
        if (before - self.styles.of[&role].before).abs() > 0.8 {
            format.space_before = Some(twips(before));
        }
        Some(Above {
            after: self.styles.of[&role].after,
            extra: extra(para, spacing),
            // A large number beside small text says nothing of the lines.
            height: if is_mixed(para) {
                0.0
            } else {
                extra(para, 480)
            },
            is_single: para.lines.len() == 1,
        })
    }

    /// Gives the room above a paragraph to the one before it: what stands
    /// beside a paragraph is placed from the top of that room.
    fn raise_space(&mut self, format: &mut ParaFormat, role: Role) {
        let style = twips(self.styles.of[&role].before);
        let before = format.space_before.unwrap_or(style);
        if let Some(above) = self.pending.as_mut().filter(|_| before > 0) {
            let after = &mut above.format.space_after;
            *after = Some(after.unwrap_or(0).max(before));
            format.space_before = Some(0);
        }
    }

    /// Changes the format of the paragraph above.
    fn change(&mut self, change: impl FnOnce(&mut ParaFormat)) {
        if let Some(paragraph) = &mut self.pending {
            change(&mut paragraph.format);
        }
    }

    /// A formula in a line of text.
    fn inset(&self, text: &mut RichText, inset: Inset) {
        let media = inset.key();
        if !self.doc.media.contains_key(&media) {
            return;
        }
        let image = Image {
            media,
            width: emu(inset.width),
            height: emu(inset.height),
            ..Image::default()
        };
        let down = (inset.below * 2.0).round() as i32;
        let format = CharFormat {
            raise: Some(-down).filter(|raise| *raise != 0),
            ..CharFormat::default()
        };
        text.push_object(doc::Inline::Image(image), format);
    }

    /// Pictures side by side, with tabs between them.
    fn row(&self, text: &mut RichText, shown: &Shown, sides: (f32, f32)) -> ParaFormat {
        let mut tabs: Vec<TabStop> = Vec::new();
        let mut left = 0;
        for (index, own) in shown.beside.iter().enumerate() {
            let known = own.picture.clone();
            let Some(media) = known.filter(|key| self.doc.media.contains_key(key)) else {
                continue;
            };
            let pos = twips(own.area.x0 - sides.0).max(0);
            if index == 0 {
                left = pos;
            } else {
                text.push_str("\t", CharFormat::default());
                tabs.push(TabStop {
                    pos,
                    align: TabAlign::Left,
                    leader: TabLeader::None,
                });
            }
            let image = Image {
                media,
                width: emu(own.area.width()),
                height: emu(own.area.height()),
                description: doc::clean_text(&own.text),
                ..Image::default()
            };
            let raise = ((shown.area.y1 - own.area.y1) * 2.0).round() as i32;
            let format = CharFormat {
                raise: Some(raise).filter(|raise| *raise > 1),
                ..CharFormat::default()
            };
            text.push_object(doc::Inline::Image(image), format);
        }
        ParaFormat {
            indent_left: Some(left).filter(|left| *left > 20),
            tabs: Some(tabs.as_slice().into()).filter(|_| !tabs.is_empty()),
            ..ParaFormat::default()
        }
    }

    fn picture(&self, text: &mut RichText, shown: &Shown, sides: (f32, f32)) -> ParaFormat {
        if !shown.beside.is_empty() {
            return self.row(text, shown, sides);
        }
        let area = shown.area;
        let mut format = ParaFormat::default();
        let Some(media) = shown
            .picture
            .clone()
            .filter(|key| self.doc.media.contains_key(key))
        else {
            return format;
        };
        let room = (sides.1 - sides.0).max(36.0);
        let scale = (room / area.width()).min(1.0);
        let image = Image {
            media,
            width: emu(area.width() * scale),
            height: emu(area.height() * scale),
            description: doc::clean_text(&shown.text),
            ..Image::default()
        };
        text.push_object(doc::Inline::Image(image), CharFormat::default());
        let middle = (area.x0 + area.x1 - sides.0 - sides.1) / 2.0;
        if area.x0 - sides.0 < 3.0 {
        } else if middle.abs() < 3.0 {
            format.align = Some(doc::Align::Center);
        } else if (area.x1 - sides.1).abs() < 3.0 {
            format.align = Some(doc::Align::Right);
        } else if area.x1 < sides.1 {
            format.indent_left = Some(twips(area.x0 - sides.0));
        }
        format
    }

    /// The picture of a scanned page, where it was.
    fn whole_page(&mut self, text: &mut RichText, shown: &Shown) -> ParaFormat {
        let known = shown.picture.clone();
        if let Some(media) = known.filter(|key| self.doc.media.contains_key(key)) {
            let area = shown.area;
            self.order += 1;
            let image = Image {
                media,
                width: emu(area.width()),
                height: emu(area.height()),
                placement: Some(Placement {
                    wrap: Wrap::Behind,
                    from_x: FromX::Page,
                    x: Place::At(emu(area.x0)),
                    from_y: FromY::Page,
                    y: Place::At(emu(area.y0)),
                    distance: [0; 4],
                    order: self.order * 1024,
                    ..Placement::default()
                }),
                description: doc::clean_text(&shown.text),
                ..Image::default()
            };
            text.push_object(doc::Inline::Image(image), CharFormat::default());
        }
        ParaFormat::default()
    }

    fn table(
        &mut self,
        found: &FoundTable,
        sides: (f32, f32),
        to: Container,
    ) -> Result<BlockId, doc::DocError> {
        let grid = &found.grid;
        let (columns, rows) = (grid.xs.len() - 1, grid.ys.len() - 1);
        let mut slots = vec![usize::MAX; columns * rows];
        for (index, cell) in grid.cells.iter().enumerate() {
            for row in cell.rows.clone() {
                slots[row * columns + cell.columns.start..row * columns + cell.columns.end]
                    .fill(index);
            }
        }
        let mut table = Table {
            grid: grid
                .xs
                .windows(2)
                .map(|x| twips(x[1] - x[0]).max(1))
                .collect(),
            rows: Vec::with_capacity(rows),
            origin: Some(table_markup(found, sides).into()),
        };
        // The cells that have text, in the order of the rows.
        let mut fill = Vec::new();
        for row in 0..rows {
            let mut own = Row::default();
            let mut column = 0;
            while column < columns {
                let index = slots[row * columns + column];
                let mut cell = Cell::new(self.doc.new_cell_id());
                let Some(source) = grid.cells.get(index) else {
                    own.cells.push(cell);
                    column += 1;
                    continue;
                };
                cell.span = source.columns.len() as u32;
                if source.rows.len() > 1 {
                    cell.v_merge = Some(if source.rows.start == row {
                        VMerge::Restart
                    } else {
                        VMerge::Continue
                    });
                }
                cell.origin = cell_markup(found, index).map(Arc::from);
                let is_start = source.rows.start == row;
                fill.push((cell.id, is_start.then_some(index)));
                own.cells.push(cell);
                column = source.columns.end;
            }
            own.origin = row_markup(found, row).map(Arc::from);
            table.rows.push(own);
        }
        let id = self.doc.append(to, Block::Table(table))?;
        let body = self.styles.of[&Role::Body].clone();
        let aligns = column_ends(found);
        for (cell, source) in fill {
            let to = Container::Cell(cell);
            let has_more = |index: usize| {
                !found.cells[index].is_empty() || pictures(found, index).next().is_some()
            };
            let Some(source) = source.filter(|index| has_more(*index)) else {
                self.append(to, RichText::default(), tight(&body))?;
                continue;
            };
            let area = grid.cell_area(&grid.cells[source]);
            let outside = self.background;
            self.background = grid.cells[source].fill.unwrap_or(outside);
            for shown in pictures(found, source) {
                let mut text = RichText::default();
                let mut format = self.picture(
                    &mut text,
                    shown,
                    (area.x0 + found.margin, area.x1 - found.margin),
                );
                format.space_after = tight(&body).space_after;
                self.append(to, text, format)?;
            }
            let paras = cell_paragraphs(&found.cells[source], area, found.margin);
            let mut above: Option<f32> = None;
            for (index, para) in paras.iter().enumerate() {
                let sides = (area.x0 + found.margin, area.x1 - found.margin);
                let (text, mut format) = self.para(para, Role::Body, paras.get(index + 1), sides);
                aligns[grid.cells[source].columns.end - 1].set(&mut format, para, area, sides);
                let tight = tight(&body);
                format.space_after = tight.space_after;
                let spacing = spacing_of(para, &body);
                // A row whose only line stands closer than its font asks for.
                let rows = &grid.cells[source].rows;
                let height = grid.ys[rows.end] - grid.ys[rows.start];
                let natural = extra(para, 480);
                let is_low = rows.len() == 1
                    && paras.len() == 1
                    && para.lines.len() == 1
                    && natural > height + 0.3;
                format.line_spacing = if spacing == body.spacing {
                    tight.line_spacing
                } else {
                    Some(LineSpacing::Auto(spacing))
                };
                if para.lines.len() > 1 && spacing_of(para, &body) == body.spacing {
                    format.line_spacing = None;
                }
                if is_low {
                    let own = (height / natural * 240.0).round().clamp(160.0, 240.0);
                    format.line_spacing = Some(LineSpacing::Auto(own as u32));
                }
                let top = Item::Para(para.clone()).top();
                if let Some(gap) = above.map(|above| top - above).filter(|gap| *gap > 1.0) {
                    format.space_before = Some(twips(gap));
                }
                let last = &para.lines[para.lines.len() - 1];
                above = Some(last.y + last.size * 0.26);
                self.append(to, text, format)?;
            }
            self.background = outside;
        }
        Ok(id)
    }

    fn header(
        &mut self,
        place: HeaderPlace,
        repeated: &Repeated,
        sides: (f32, f32),
    ) -> Result<(), doc::DocError> {
        let style = self.styles.of[&Role::Body].clone();
        let to = Container::Header(place);
        for shown in &repeated.shown {
            let mut text = RichText::default();
            let mut format = self.picture(&mut text, shown, sides);
            if !text.objects.is_empty() {
                format.space_after = Some(0);
                self.append(to, text, format)?;
            }
        }
        for (index, line) in repeated.lines.iter().enumerate() {
            let fields = repeated.fields.get(index).map_or(&[][..], Vec::as_slice);
            let mut splitter = Splitter::default();
            let mut text = RichText::default();
            let mut format = tight(&style);
            let (place, tabs) = header_place(line, sides);
            format.align = (place != Align::Left).then(|| align(place));
            format.borders = rules_of(line, line).map(Arc::new);
            format.tabs = (!tabs.is_empty()).then(|| tabs.as_slice().into());
            let mut end: Option<f32> = None;
            for chunk in &line.chunks {
                let is_far = end.is_some_and(|end| chunk.x0 - end > chunk.size * 1.6);
                let mut is_apart = end.is_none_or(|end| chunk.is_apart(end));
                if is_far {
                    text.push_str("\t", CharFormat::default());
                } else if is_apart && end.is_some() {
                    text.push_str(" ", CharFormat::default());
                }
                end = Some(chunk.x1);
                for run in &chunk.runs {
                    for (part, counted) in splitter.split(run, is_apart, fields) {
                        let bit = Bit {
                            text: part,
                            look: run.look.clone(),
                            extras: run.extras,
                        };
                        let chars = self.chars(&bit, &style);
                        match counted {
                            Some(Counted::Page) => {
                                text.push_object(PageField::Page.inline(), chars)
                            }
                            Some(Counted::Pages) => {
                                text.push_object(PageField::PageCount.inline(), chars);
                            }
                            None => text.push_str(&bit.text, chars),
                        }
                    }
                    is_apart = false;
                }
            }
            self.append(to, text, format)?;
        }
        Ok(())
    }
}

/// The lines of a table of contents: at least two below one another that name
/// a heading further down and end with a number.
fn contents(placed: &[Placed], roles: &[Role]) -> Vec<Option<u8>> {
    let mut headings: HashMap<String, (usize, u8)> = HashMap::new();
    for (index, (own, role)) in placed.iter().zip(roles).enumerate() {
        if let (Item::Para(para), Role::Heading(level)) = (&own.item, role) {
            headings.insert(squeezed(&para.text()), (index, *level));
        }
    }
    let level = |(index, own): (usize, &Placed)| {
        let Item::Para(para) = &own.item else {
            return None;
        };
        if para.lines.len() > 3 || roles[index] != Role::Body {
            return None;
        }
        let text = squeezed(&para.text());
        let name = text.trim_end_matches(|c: char| c.is_numeric());
        let name = (name.len() < text.len()).then(|| name.trim_end_matches(['.', '…', '_']))?;
        let (at, level) = headings.get(name)?;
        (*at > index).then_some(*level)
    };
    let mut out: Vec<Option<u8>> = placed.iter().enumerate().map(level).collect();
    for group in out.chunk_by_mut(|a, b| a.is_some() == b.is_some()) {
        if group.len() < 2 {
            group.fill(None);
        }
    }
    out
}

/// The pictures in a cell.
fn pictures(found: &FoundTable, cell: usize) -> impl Iterator<Item = &Shown> {
    let own = found.shown.iter().filter(move |own| own.0 == cell);
    own.map(|own| &own.1)
}

/// Where most texts of a column of a table end, if they do not start alike.
#[derive(Clone, Copy)]
enum Ends {
    Right(f32),
    Center(f32),
    No,
}

impl Ends {
    /// Sets the alignment of a paragraph in a cell whose place says little.
    fn set(self, format: &mut ParaFormat, para: &Para, area: crate::page::Area, sides: (f32, f32)) {
        let margin = sides.0 - area.x0;
        if para.label.is_some() || para.lines.len() > 1 && para.align != Align::Left {
            return;
        }
        let lines = || para.lines.iter();
        let own = match self {
            Self::Right(x) if lines().all(|line| (line.x1 - x).abs() < 0.9) => {
                // More room than cells have is an indent.
                let room = twips(area.x1 - x);
                format.indent_right = Some(room - twips(margin)).filter(|room| *room > 40);
                doc::Align::Right
            }
            Self::Center(x)
                if lines().all(|line| ((line.x0 + line.x1) / 2.0 - x).abs() < 0.9)
                    && (x - (sides.0 + sides.1) / 2.0).abs() < 4.0 =>
            {
                doc::Align::Center
            }
            _ => return,
        };
        format.align = Some(own);
        (format.indent_left, format.indent_first) = (None, None);
    }
}

fn column_ends(found: &FoundTable) -> Vec<Ends> {
    let grid = &found.grid;
    let mut lines: Vec<Vec<(f32, f32)>> = vec![Vec::new(); grid.xs.len() - 1];
    for (cell, own) in grid.cells.iter().zip(&found.cells) {
        if cell.columns.len() == 1 {
            lines[cell.columns.start].extend(own.iter().map(|line| (line.x0, line.x1)));
        }
    }
    // The place that most have in common, and how many.
    let common = |places: &mut dyn Iterator<Item = f32>| -> (usize, f32) {
        let mut counts: BTreeMap<i32, (usize, f32)> = BTreeMap::new();
        for place in places {
            let entry = counts
                .entry((place * 2.0).round() as i32)
                .or_insert((0, place));
            entry.0 += 1;
        }
        let near = |at: i32| {
            let around = counts.range(at - 1..=at + 1);
            around.map(|(_, (count, _))| count).sum::<usize>()
        };
        let best = counts.iter().max_by_key(|(at, _)| (near(**at), **at));
        best.map_or((0, 0.0), |(at, (_, place))| (near(*at), *place))
    };
    let of = |lines: &Vec<(f32, f32)>| {
        let starts = common(&mut lines.iter().map(|line| line.0));
        let ends = common(&mut lines.iter().map(|line| line.1));
        let middles = common(&mut lines.iter().map(|line| (line.0 + line.1) / 2.0));
        if lines.len() < 2 || starts.0 * 2 > lines.len() && starts.0 >= ends.0.max(middles.0) {
            Ends::No
        } else if ends.0 * 2 >= lines.len() && ends.0 > starts.0 && ends.0 >= middles.0 {
            Ends::Right(ends.1)
        } else if middles.0 * 3 >= lines.len() * 2 && middles.0 > starts.0 {
            Ends::Center(middles.1)
        } else {
            Ends::No
        }
    };
    lines.iter().map(of).collect()
}

/// The lines drawn above the first and below the last line of a paragraph.
fn rules_of(first: &Line, last: &Line) -> Option<ParaBorders> {
    let side = |rule: &Rule, space: f32| {
        BorderSide::Line(PageBorder {
            line: BorderLine::Single,
            width: (rule.width * 8.0).round().clamp(2.0, 96.0) as _,
            space: space.round().clamp(0.0, 31.0) as _,
            color: (rule.color != 0).then_some(rule.color),
            shadow: false,
        })
    };
    let top = first.over.as_ref();
    let top = top.map(|rule| side(rule, first.y - first.size - rule.at));
    let bottom = last.rule.as_ref();
    let bottom = bottom.map(|rule| side(rule, rule.at - last.y - last.size * 0.25));
    (top.is_some() || bottom.is_some()).then(|| ParaBorders {
        top,
        bottom,
        ..ParaBorders::default()
    })
}

/// The line below a paragraph and the colour behind it.
fn borders(format: &mut ParaFormat, para: &Para) {
    let last = &para.lines[para.lines.len() - 1];
    format.borders = rules_of(&para.lines[0], last).map(Arc::new);
    if let Some(fill) = band_behind(para) {
        format.shading = Some(Color::Rgb(fill));
    }
}

/// The colour behind all lines of a paragraph.
fn band_behind(para: &Para) -> Option<u32> {
    let fill = para.lines[0].fill?;
    let is_all = para.lines.iter().all(|line| line.fill == Some(fill));
    is_all.then_some(fill)
}

/// Whether the last line has letters much larger than most of its text.
fn is_mixed(para: &Para) -> bool {
    let line = &para.lines[para.lines.len() - 1];
    let runs = line.chunks.iter().flat_map(|chunk| &chunk.runs);
    let largest = runs.map(|run| run.look.size).fold(0.0, f32::max);
    largest > line.size * 1.15
}

/// The model counts the room between letters in hundredths of a point, and
/// this crate in twips.
fn model_spacing(twips: i32) -> i32 {
    twips * 5
}

/// What the paragraph above leaves below it.
#[derive(Clone, Copy)]
struct Above {
    after: f32,
    extra: f32,
    /// How high its last line is with single spacing.
    height: f32,
    is_single: bool,
}

/// Lines that stand close together, whatever the style says.
fn tight(style: &Style) -> ParaFormat {
    ParaFormat {
        space_after: (style.after > 0.4).then_some(0),
        line_spacing: (style.spacing != 240).then_some(LineSpacing::Auto(240)),
        ..ParaFormat::default()
    }
}

/// Where the text of a header stands, and its tabs.
fn header_place(line: &Line, sides: (f32, f32)) -> (Align, Vec<TabStop>) {
    let center = (sides.0 + sides.1) / 2.0;
    let mut parts: Vec<(f32, f32)> = Vec::new();
    for chunk in &line.chunks {
        match parts.last_mut() {
            Some(last) if chunk.x0 - last.1 <= chunk.size * 1.6 => last.1 = chunk.x1,
            _ => parts.push((chunk.x0, chunk.x1)),
        }
    }
    let place = |part: &(f32, f32)| {
        if part.0 - sides.0 < 3.0 {
            Align::Left
        } else if ((part.0 + part.1) / 2.0 - center).abs() < 6.0 {
            Align::Center
        } else if (part.1 - sides.1).abs() < 6.0 {
            Align::Right
        } else {
            Align::Left
        }
    };
    if let [part] = parts.as_slice() {
        return (place(part), Vec::new());
    }
    let stops = parts.iter().skip(1).map(|part| {
        let (align, at) = match place(part) {
            Align::Center => (TabAlign::Center, center),
            Align::Right => (TabAlign::Right, sides.1),
            _ => (TabAlign::Left, part.0),
        };
        TabStop {
            pos: twips(at - sides.0).max(1),
            align,
            leader: TabLeader::None,
        }
    });
    let mut stops: Vec<TabStop> = stops.collect();
    stops.dedup_by_key(|stop| stop.pos);
    (Align::Left, stops)
}

fn mark(raw: &str) -> doc::Inline {
    doc::Inline::Opaque(doc::Opaque {
        kind: doc::BOOKMARK.into(),
        text: String::new(),
        raw: raw.into(),
    })
}

fn color(rgb: u32) -> Color {
    if rgb == 0 {
        Color::Auto
    } else {
        Color::Rgb(rgb)
    }
}

fn style_chars(style: &Style, under: Option<&Style>) -> CharFormat {
    let look = &style.look;
    let size = Some(half_points(look.size));
    let is = |own: bool, under: bool| (own != under).then_some(own);
    let bold = is(look.bold, under.is_some_and(|under| under.look.bold));
    let italic = is(look.italic, under.is_some_and(|under| under.look.italic));
    CharFormat {
        font: Some(FontRef::Name(look.family.to_string())),
        font_east_asia: Some(FontRef::Name(look.family.to_string())),
        font_cs: Some(FontRef::Name(style.complex.to_string())),
        size,
        size_cs: Some(half_points(style.complex_size)),
        bold,
        bold_cs: bold,
        italic,
        italic_cs: italic,
        color: (under.map_or(0, |under| under.look.color) != look.color).then(|| color(look.color)),
        ..CharFormat::default()
    }
}

/// What letters have beside their style.
fn look_chars(look: &Look, style: &Style, text: &str) -> CharFormat {
    let mut out = CharFormat::default();
    let base = &style.look;
    let has_complex = text.chars().any(is_complex);
    let has_plain = text.chars().any(|c| c.is_alphanumeric() && !is_complex(c));
    let has_none = !has_complex && !has_plain;
    let name = || Some(FontRef::Name(look.family.to_string()));
    // Spaces and signs take what is around them.
    let is_blank = text.trim().is_empty();
    if has_plain && look.family != base.family
        || has_none && !is_blank && look.family != base.family && look.family != style.complex
    {
        out.font = name();
        out.font_east_asia = name();
    }
    if has_complex && look.family != style.complex {
        out.font_cs = name();
    }
    let size = half_points(look.size);
    let is_base = size == half_points(base.size);
    let is_complex_base = size == half_points(style.complex_size);
    if has_plain && !is_base || has_none && !is_blank && !is_base && !is_complex_base {
        out.size = Some(size);
    }
    if has_complex && !is_complex_base {
        out.size_cs = Some(size);
    }
    if look.bold != base.bold {
        (out.bold, out.bold_cs) = (Some(look.bold), Some(look.bold));
    }
    if look.italic != base.italic {
        (out.italic, out.italic_cs) = (Some(look.italic), Some(look.italic));
    }
    if look.color != base.color && !is_blank {
        out.color = Some(color(look.color));
    }
    out
}

/// Whether a picture is a page, such as a scanned one.
fn fills_page(shown: &Shown, page: PageSetup) -> bool {
    let size = (page.width as f32 / 20.0) * (page.height as f32 / 20.0);
    shown.beside.is_empty() && shown.area.width() * shown.area.height() > size * 0.5
}

/// How much further down the pages of each section may go: fonts that stand in
/// for others never fill quite as many lines, and what is a few lines too much
/// before a new page would get a page of its own.
fn slack(sections: &[Section], placed: &[Placed]) -> Vec<f32> {
    let mut out = vec![0.0; sections.len()];
    for (from, to) in page_groups(sections) {
        let is_own = |own: &&Placed| (from..to).contains(&own.section);
        let lines = placed
            .iter()
            .filter(is_own)
            .filter_map(|own| match &own.item {
                Item::Para(para) => Some(&para.lines),
                _ => None,
            });
        let runs = lines.flatten().flat_map(|line| &line.chunks);
        let mut runs = runs.flat_map(|chunk| &chunk.runs);
        if !runs.any(|run| run.look.is_other) {
            continue;
        }
        // The last lines of the group, and those before pages with a start of
        // their own.
        let last = placed.iter().rposition(|own| is_own(&own));
        let starts = (1..placed.len())
            .filter(|index| is_own(&&placed[*index]) && starts_page(placed, *index));
        let ends = starts.map(|index| index - 1).chain(last);
        let needs = ends.map(|index| {
            let own = &placed[index];
            let size = match &own.item {
                Item::Para(para) => para.lines[para.lines.len() - 1].size,
                _ => 11.0,
            };
            size * 1.25 * 2.5 - own.rest.unwrap_or(0.0).max(0.0)
        });
        out[from..to].fill(needs.fold(0.0, f32::max));
    }
    out
}

/// The sections that start on one page and those that go on there, by ranges.
fn page_groups(sections: &[Section]) -> Vec<(usize, usize)> {
    let starts = (0..sections.len()).filter(|at| *at == 0 || !sections[*at].is_continuous);
    let starts: Vec<usize> = starts.chain([sections.len()]).collect();
    starts.windows(2).map(|pair| (pair[0], pair[1])).collect()
}

/// Whether large things have their places on the page that starts here, so
/// that its text has to start there as well.
fn starts_page(placed: &[Placed], index: usize) -> bool {
    let (above, own) = (&placed[index - 1], &placed[index]);
    let Item::Para(para) = &own.item else {
        return false;
    };
    let mut floats = para.lines.iter().flat_map(|line| &line.floats);
    own.page > above.page
        && own.section == above.section
        && floats.any(|float| {
            let area = float.thing.area();
            // Pictures across the whole page, not at its side.
            float.on_page
                && area.width() > (own.sides.1 - own.sides.0) * 1.05
                && area.height() > 60.0
        })
}

/// Takes the room that is missing on the last page of each group of sections
/// from the gaps between its blocks, up to a quarter of them.
fn tighten(placed: &mut [Placed], sections: &[Section], missing: &[f32]) {
    const LEAST: f32 = 6.0;
    for (from, to) in page_groups(sections) {
        let is_own = |own: &Placed| (from..to).contains(&own.section);
        let Some(page) = placed.iter().rfind(|own| is_own(own)).map(|own| own.page) else {
            continue;
        };
        let on_page = |own: &Placed| is_own(own) && own.page == page;
        let gaps = placed.iter().filter(|own| on_page(own));
        let sum: f32 = gaps
            .filter_map(|own| own.gap)
            .filter(|gap| *gap > LEAST)
            .sum();
        if missing[from] <= 0.5 || sum <= 0.0 {
            continue;
        }
        let share = 1.0 - (missing[from] / sum).min(0.25);
        for own in placed.iter_mut().filter(|own| on_page(own)) {
            own.gap = own
                .gap
                .map(|gap| if gap > LEAST { gap * share } else { gap });
        }
    }
}

/// Whether the page above ends though there was room for what comes next.
fn breaks_early(placed: &[Placed], index: usize) -> bool {
    let above = &placed[index - 1];
    let Some(rest) = above.rest else { return false };
    let mut need = 0.0;
    for next in &placed[index..placed.len().min(index + 3)] {
        match &next.item {
            Item::Para(para) => {
                let count = para.lines.len();
                let own = if count <= 3 { count } else { 2 };
                let pitch = para.pitch.unwrap_or(para.lines[0].size * 1.4);
                need += own as f32 * pitch + next.gap.unwrap_or(0.0).max(0.0);
                // A heading stays with the text below it.
                let is_short = count == 1 && para.lines[0].x1 < next.sides.1 - 40.0;
                if !is_short {
                    break;
                }
            }
            Item::Table(table) => {
                need += table.grid.ys[1] - table.grid.ys[0];
                break;
            }
            Item::Shown(shown) => {
                need += shown.area.height() * 1.1 + 4.0;
                break;
            }
            Item::Anchor(_) => {}
        }
    }
    rest > need + 8.0
}

fn table_markup(found: &FoundTable, sides: (f32, f32)) -> String {
    let borders = match found.grid.line {
        Some((width, color)) => {
            let size = (width * 8.0).round().clamp(2.0, 96.0);
            let color = if color == 0 {
                "auto".into()
            } else {
                format!("{color:06X}")
            };
            let border = |side| {
                format!(
                    "<w:{side} w:val=\"single\" w:sz=\"{size}\" w:space=\"0\" w:color=\"{color}\"/>"
                )
            };
            ["top", "left", "bottom", "right", "insideH", "insideV"]
                .map(border)
                .concat()
        }
        None => String::new(),
    };
    let borders = if borders.is_empty() {
        borders
    } else {
        format!("<w:tblBorders>{borders}</w:tblBorders>")
    };
    let grid = &found.grid;
    let width: i32 = grid.xs.windows(2).map(|x| twips(x[1] - x[0]).max(1)).sum();
    let indent = twips(grid.xs[0] - sides.0);
    // Not rounded to half points, as Word's own is none.
    let margin = (found.margin * 20.0).round() as i32;
    let columns: String = grid
        .xs
        .windows(2)
        .map(|x| format!("<w:gridCol w:w=\"{}\"/>", twips(x[1] - x[0]).max(1)))
        .collect();
    format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"{width}\" w:type=\"dxa\"/>\
         <w:tblInd w:w=\"{indent}\" w:type=\"dxa\"/>{borders}\
         <w:tblLayout w:type=\"fixed\"/>\
         <w:tblCellMar><w:left w:w=\"{margin}\" w:type=\"dxa\"/>\
         <w:right w:w=\"{margin}\" w:type=\"dxa\"/></w:tblCellMar>\
         <w:tblLook w:val=\"04A0\"/></w:tblPr>\
         <w:tblGrid>{columns}</w:tblGrid></w:tbl>"
    )
}

/// The first and the last edge of the text in a cell.
fn text_edges(lines: &[Line]) -> Option<(f32, f32)> {
    let (first, last) = (lines.first()?, lines.last()?);
    Some((first.y - first.size * 0.95, last.y + last.size * 0.27))
}

fn cell_markup(found: &FoundTable, index: usize) -> Option<String> {
    let cell = &found.grid.cells[index];
    let mut out = String::new();
    if found.grid.line.is_some() && cell.lines.contains(&false) {
        let sides = ["top", "left", "bottom", "right"]
            .into_iter()
            .zip(cell.lines);
        let missing = sides.filter(|(_, is_there)| !is_there);
        let missing: String = missing
            .map(|(side, _)| format!("<w:{side} w:val=\"nil\"/>"))
            .collect();
        out += &format!("<w:tcBorders>{missing}</w:tcBorders>");
    }
    if let Some(color) = cell.fill {
        out += &format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{color:06X}\"/>");
    }
    if let Some((top, bottom)) = text_edges(&found.cells[index]) {
        let area = found.grid.cell_area(cell);
        let (above, below) = (top - area.y0, area.y1 - bottom);
        if above > 4.0 && (above - below).abs() < 3.0 && found.is_ruled {
            out += "<w:vAlign w:val=\"center\"/>";
        } else if above > 6.0 && below < 3.0 && found.is_ruled {
            out += "<w:vAlign w:val=\"bottom\"/>";
        }
    }
    (!out.is_empty()).then(|| format!("<w:tc><w:tcPr>{out}</w:tcPr></w:tc>"))
}

fn row_markup(found: &FoundTable, row: usize) -> Option<String> {
    let grid = &found.grid;
    let height = grid.ys[row + 1] - grid.ys[row];
    let own = grid.cells.iter().zip(&found.cells);
    let own = own.filter(|(cell, _)| cell.rows == (row..row + 1));
    let heights = own
        .filter_map(|(_, lines)| text_edges(lines))
        .map(|(a, b)| b - a);
    let text = heights.fold(8.0, f32::max);
    let mut out = String::new();
    if height > text + 1.5 {
        out += &format!(
            "<w:trHeight w:val=\"{}\" w:hRule=\"atLeast\"/>",
            // The line above a row comes on top of what Word is told.
            twips(height - found.grid.line.map_or(0.0, |line| line.0.min(1.0)))
        );
    }
    if row == 0 && found.has_heading {
        out += "<w:tblHeader/>";
    }
    (!out.is_empty()).then(|| format!("<w:tr><w:trPr>{out}</w:trPr></w:tr>"))
}
