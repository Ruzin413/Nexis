//! The functions of the Word ribbon lent to the chat model: each task is
//! done by an editor on a copy, and what it did comes back as operations to
//! be proposed. Pages are drawn and checked the same way.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use ed_ai_tools::{
    DesignTask, LayoutTask, Looks, ObjectKind, ObjectTask, PageTask, PagesSeen, TableTask,
    WordHands, WordTask, Worked,
};
use ed_editor::rich::{
    Cover, DocEditor, NumberLook, NumberPlace, SetupScope, TableDesign, TablePart, style_sets,
    take_look, with_own_nepali,
};
use ed_model::doc::{
    Align, Block, BlockId, Color as DocColor, Columns, Container, Doc, FontRef, Fragment,
    HeaderKind, Inline, PAGE_BREAK, ParaFormat, Paragraph, Pos, SectionStart, ShapeFill, THEMES,
    ThemeColor, Watermark,
};
use ed_model::doc_ops::DocOp;
use ed_model::history::Document;
use ed_model::suggest::{SuggestionId, Suggestions};
use ed_shapes::{Diagram, Entry};
use ed_slides::charts::{Cell, Kind, Stacking};
use ed_text::TextShaper;
use ed_ui::chat::Drawing;

use super::eyes::{SMALL, WHITE, card_picture};
use super::given::{Look, Read};
use crate::canvas::{Area, Artist, Canvas};
use crate::print::source::FromMedia;
use crate::view::objects_drawn::png;

/// Names of the covers, in the editor's order.
const COVERS: [(&str, Cover); 5] = [
    ("band", Cover::Band),
    ("block", Cover::Block),
    ("frame", Cover::Frame),
    ("night", Cover::Night),
    ("plain", Cover::Plain),
];
/// In the first, second and sixth accent of the theme.
const TABLES: [(&str, TableDesign); 7] = [
    ("theme", TableDesign::Blue),
    ("theme2", TableDesign::Orange),
    ("theme6", TableDesign::Green),
    ("grid", TableDesign::Grid),
    ("light", TableDesign::Light),
    ("plain", TableDesign::Plain),
    ("gray", TableDesign::Gray),
];
/// As they are called with the colors of Office.
const ACCENTS: [(&str, TableDesign); 3] = [
    ("blue", TableDesign::Blue),
    ("orange", TableDesign::Orange),
    ("green", TableDesign::Green),
];
/// Twentieths of a point.
const PAPERS: [(&str, i32, i32); 5] = [
    ("a3", 16_838, 23_811),
    ("a4", 11_906, 16_838),
    ("a5", 8_391, 11_906),
    ("letter", 12_240, 15_840),
    ("legal", 12_240, 20_160),
];
/// The usual height of a chart, in EMU.
const CHART: i64 = 3_200_400;
const TWIPS_OF_MM: f64 = 1440.0 / 25.4;
/// Width of one page in the picture, and how many stand beside each other.
const WIDE: usize = 560;
const BESIDE: usize = 2;
const GAP: usize = 12;
/// A longer document is not laid out whole for a look.
const MOST_BLOCKS: usize = 3_000;
/// Cards of one answer that get a picture.
const MOST_CARDS: usize = 6;
const MOST_PROBLEMS: usize = 12;

#[derive(Default)]
pub struct Hands {
    artist: Artist,
    /// Files whose look can be taken over.
    files: Vec<Arc<Read>>,
}

impl Hands {
    pub fn with_files(files: Vec<Arc<Read>>) -> Hands {
        Hands {
            files,
            ..Hands::default()
        }
    }

    fn take_layout(&self, doc: &Doc, t: &LayoutTask) -> Result<Worked, String> {
        let file = t.file.checked_sub(1).and_then(|i| self.files.get(i));
        let file = file.ok_or("There is no file with this number.")?;
        let like = match &file.look {
            Look::Word(like) => like,
            other => {
                let theme = with_own_nepali(other.theme(), &doc.theme);
                let ops = match doc.theme == theme {
                    true => Vec::new(),
                    false => vec![DocOp::SetTheme(Box::new(theme))],
                };
                let note = "Only its colors and fonts could be taken over, as it is no text.";
                return Ok(Worked {
                    ops,
                    notes: vec![note.into()],
                });
            }
        };
        let meant = t.matches.iter().flat_map(|m| {
            let blocks = m.blocks.iter();
            blocks.map(|b| (BlockId(*b), m.style.clone()))
        });
        let looked = take_look(doc, like, &meant.collect::<Vec<_>>());
        Ok(Worked {
            ops: looked.ops,
            notes: looked.notes,
        })
    }
}

type Editor = DocEditor<TextShaper>;

pub(super) fn editor(doc: Doc) -> Result<Editor, String> {
    let shaper = crate::fonts::shaper().map_err(|_| "The fonts are not there.".to_owned())?;
    Ok(DocEditor::new(shaper, doc))
}

fn named<T: Copy>(all: &[(&str, T)], name: &str) -> Option<T> {
    let name = name.trim().to_lowercase();
    all.iter().find(|a| a.0 == name).map(|a| a.1)
}

/// Which names there are, for a call with another one.
fn no_such<'a>(what: &str, names: impl Iterator<Item = &'a str>) -> String {
    let names: Vec<&str> = names.collect();
    format!(
        "There is no {what} of this name. There are: {}.",
        names.join(", ")
    )
}

fn has_contents(doc: &Doc) -> bool {
    doc.fields().iter().any(|f| f.code.starts_with("TOC"))
}

/// The caret goes to the end of a block; of a table to its first cell.
fn go_to(e: &mut Editor, block: BlockId) -> bool {
    let doc = e.doc();
    let first = match doc.block(block) {
        Some(Block::Table(t)) => t.rows.first().and_then(|r| r.cells.first()).and_then(|c| {
            doc.children(Container::Cell(c.id))
                .and_then(|b| b.first().copied())
        }),
        _ => Some(block),
    };
    let Some(first) = first else { return false };
    let Some(len) = doc.paragraph(first).map(|p| p.text.len()) else {
        return false;
    };
    e.select_range(Pos::new(first, len), Pos::new(first, len));
    true
}

fn design(e: &mut Editor, t: &DesignTask) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    if let Some(name) = &t.theme {
        let set = THEMES
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name.trim()));
        let set = set.ok_or_else(|| no_such("theme", THEMES.iter().map(|t| t.name)))?;
        e.set_theme(e.theme().with_all(set));
    }
    if let Some(name) = &t.style_set {
        let set = style_sets().position(|s| s.eq_ignore_ascii_case(name.trim()));
        e.use_style_set(set.ok_or_else(|| no_such("style set", style_sets()))?);
    }
    match t.cover.as_deref().map(str::trim) {
        None => {}
        Some(none) if none.eq_ignore_ascii_case("none") => {
            e.remove_cover();
        }
        Some(name) => {
            let cover = named(&COVERS, name);
            let cover = cover.ok_or_else(|| no_such("cover", COVERS.iter().map(|c| c.0)))?;
            let mut text = e.cover_text();
            for (new, old) in [
                (&t.title, &mut text.title),
                (&t.subtitle, &mut text.subtitle),
                (&t.author, &mut text.author),
                (&t.company, &mut text.company),
                (&t.date, &mut text.date),
            ] {
                if let Some(new) = new {
                    *old = new.split_whitespace().collect::<Vec<_>>().join(" ");
                }
            }
            if text.title.is_empty() {
                return Err("Give the cover its title.".into());
            }
            if !e.set_cover(cover, &text) {
                return Err("This document cannot have a cover page.".into());
            }
        }
    }
    if t.cover.is_none() && (t.title.is_some() || t.subtitle.is_some()) {
        notes.push("Titles are only used with cover.".into());
    }
    Ok(notes)
}

fn chart(t: &ObjectTask) -> Result<(String, Vec<u8>), String> {
    let kind = match t.look.trim().to_lowercase().as_str() {
        "bar" => Kind::Bar(Stacking::Beside),
        "line" => Kind::LineMarkers(Stacking::Beside),
        "pie" => Kind::Pie,
        _ => Kind::Column(Stacking::Beside),
    };
    let head = t.series.iter().map(|s| Cell::Text(s.name.clone()));
    let mut rows = vec![std::iter::once(Cell::Empty).chain(head).collect::<Vec<_>>()];
    for (i, name) in t.names.iter().enumerate() {
        let values = t
            .series
            .iter()
            .map(|s| s.values.get(i).map_or(Cell::Empty, |v| Cell::Number(*v)));
        rows.push(
            std::iter::once(Cell::Text(name.clone()))
                .chain(values)
                .collect(),
        );
    }
    let title = match (t.text.trim(), t.series.as_slice()) {
        ("", [one]) => one.name.trim(),
        (title, _) => title,
    };
    crate::view::chart_with(kind, &rows, Some(title))
        .map_err(|_| "The chart could not be made.".to_owned())
}

/// An empty paragraph in the middle after a block, for an object of its own.
fn new_line(doc: &mut Doc, after: BlockId) -> Result<(BlockId, DocOp), String> {
    let parent = doc
        .parent(after)
        .ok_or("This block has no place in the text.")?;
    let id = doc.new_block_id();
    let format = ParaFormat {
        align: Some(Align::Center),
        ..ParaFormat::default()
    };
    let paragraph = Paragraph {
        format,
        ..Paragraph::default()
    };
    let op = DocOp::InsertBlocks {
        parent,
        after: Some(after),
        blocks: Fragment {
            top: vec![id],
            blocks: vec![(id, Block::Paragraph(paragraph))],
        },
    };
    doc.apply(&op)
        .map_err(|e| format!("Nothing can go there: {e}."))?;
    Ok((id, op))
}

/// The page a block ends on.
fn page_of(e: &mut Editor, block: BlockId) -> Option<usize> {
    go_to(e, block).then(|| e.page_info().0)
}

/// A chart that is a little too high for the rest of the page is made to
/// fit: otherwise it goes to the next one, and the page stays half empty.
fn insert_chart(doc: &Doc, t: &ObjectTask) -> Result<(Vec<DocOp>, Option<String>), String> {
    let height = t.height.map_or(CHART, |mm| (mm * 36_000.0) as i64);
    let whole = insert(doc, t, height)?;
    if t.height.is_some() || doc.body().len() > MOST_BLOCKS {
        return Ok((whole, None));
    }
    // The pages of the text before and of the chart.
    let pages = |ops: &[DocOp]| -> Option<(usize, usize)> {
        let mut doc = doc.clone();
        let chart = ops.iter().find_map(|op| match op {
            DocOp::InsertBlocks { blocks, .. } => blocks.top.first().copied(),
            _ => None,
        })?;
        ops.iter()
            .try_for_each(|op| doc.apply(op).map(|_| ()))
            .ok()?;
        let mut e = editor(doc).ok()?;
        e.lay_out_all();
        Some((page_of(&mut e, BlockId(t.after))?, page_of(&mut e, chart)?))
    };
    let Some((before, on)) = pages(&whole).filter(|(before, on)| on > before) else {
        return Ok((whole, None));
    };
    for share in [0.85, 0.7, 0.6] {
        let ops = insert(doc, t, (CHART as f64 * share) as i64)?;
        if pages(&ops).is_some_and(|(before, on)| on == before) {
            return Ok((ops, None));
        }
    }
    let note = format!(
        "The chart does not fit on page {before} and begins page {on}. If much of page {before} stays empty, put text before it or give it a height."
    );
    Ok((whole, Some(note)))
}

fn insert(doc: &Doc, t: &ObjectTask, height: i64) -> Result<Vec<DocOp>, String> {
    let after = BlockId(t.after);
    let mut doc = doc.clone();
    let mut before = Vec::new();
    let mut at = after;
    if matches!(
        t.kind,
        ObjectKind::Chart | ObjectKind::Diagram | ObjectKind::Icon
    ) {
        let (id, op) = new_line(&mut doc, after)?;
        before.push(op);
        at = id;
    }
    let mut e = editor(doc)?;
    if t.kind == ObjectKind::Contents {
        // The pages in it are only known when all is laid out.
        e.lay_out_all();
    }
    if !go_to(&mut e, at) {
        return Err("Nothing can go after this block.".into());
    }
    let done = match t.kind {
        ObjectKind::Contents => {
            let title = match t.text.trim() {
                "" => "Contents",
                title => title,
            };
            e.insert_contents(title)
        }
        ObjectKind::Chart => {
            let (chart, book) = chart(t)?;
            e.insert_chart_of(&chart, book, height)
        }
        ObjectKind::Diagram => {
            let kind = Diagram::from_name(t.look.trim());
            let kind = kind.ok_or_else(|| no_such("diagram", Diagram::all().map(Diagram::name)))?;
            let entries = t.items.iter().map(|l| Entry {
                text: l.text.trim().to_owned(),
                level: l.level.min(3),
            });
            e.insert_diagram_of(kind, entries.collect())
        }
        ObjectKind::Icon => {
            let found = ed_shapes::find_icons(t.icon.trim());
            let icon = found.first().and_then(|i| crate::view::new_icon(i.name));
            let mut icon = icon.ok_or("No icon is called so. Try another English word.")?;
            icon.fill = ShapeFill::Solid(DocColor::Theme {
                color: ThemeColor::Accent1,
                tint: None,
                shade: None,
            });
            e.insert_objects("Insert icon", vec![Inline::Shape(icon)], Vec::new()) == 1
        }
        ObjectKind::PageBreak => {
            e.page_break();
            true
        }
        ObjectKind::SectionBreak => e.insert_section_break(SectionStart::NextPage),
        ObjectKind::Caption => {
            let nepali = t.text.contains(|c| ('\u{900}'..='\u{97F}').contains(&c));
            let table = matches!(e.doc().block(after), Some(Block::Table(_)));
            let label = match (nepali, table) {
                (true, true) => "तालिका",
                (true, false) => "चित्र",
                (false, true) => "Table",
                (false, false) => "Figure",
            };
            e.add_caption(label, &t.text, !table)
        }
    };
    if !done {
        return Err("This cannot go there.".into());
    }
    before.extend(e.into_ops());
    Ok(before)
}

/// The headings may stand on other pages now than a table of contents says.
/// No card holds this: it is done whenever the user accepts one, for the
/// cards that are accepted.
fn renew(e: &mut Editor) {
    if has_contents(e.doc()) {
        e.update_fields();
    }
}

fn set_page(e: &mut Editor, t: &PageTask) -> Result<(), String> {
    let scope = match t.block {
        Some(_) => SetupScope::ThisSection,
        None => SetupScope::WholeDocument,
    };
    if let Some(name) = &t.paper {
        let name = name.trim().to_lowercase();
        let paper = PAPERS.iter().find(|p| p.0 == name);
        let (_, width, height) = paper.ok_or("There is no paper of this name.")?;
        e.set_paper(scope, *width, *height);
    }
    if let Some(landscape) = t.landscape {
        e.set_landscape(scope, landscape);
    }
    if let Some(margins) = t.margins {
        let twips = margins.map(|mm| (mm * TWIPS_OF_MM).round() as i32);
        let page = e.page_here();
        let room = (page.width - twips[2] - twips[3]).min(page.height - twips[0] - twips[1]);
        if room < 1440 {
            return Err("These margins leave no room for the text.".into());
        }
        e.set_margins(scope, twips);
    }
    if let Some(count) = t.columns {
        e.set_columns(scope, Columns::equal(count, 720));
    }
    if let Some(place) = &t.page_numbers {
        let align = match place.trim().to_lowercase().as_str() {
            "left" => Some(Align::Left),
            "center" => Some(Align::Center),
            "right" => Some(Align::Right),
            _ => None,
        };
        match align {
            Some(align) => e.number_pages(NumberPlace {
                kind: HeaderKind::Footer,
                align,
                look: NumberLook::Plain,
            }),
            None => e.remove_page_numbers(),
        }
    }
    if let Some(text) = &t.watermark {
        let mark = (!text.trim().is_empty()).then(|| Watermark::new(text.trim()));
        e.set_watermark(mark.as_ref());
    }
    Ok(())
}

fn design_table(e: &mut Editor, t: &TableTask) -> Result<(), String> {
    if !matches!(e.doc().block(BlockId(t.table)), Some(Block::Table(_))) {
        return Err("This block is no table.".into());
    }
    if let Some(name) = &t.design {
        let design = named(&TABLES, name).or_else(|| named(&ACCENTS, name));
        let design = design.ok_or_else(|| no_such("design", TABLES.iter().map(|t| t.0)))?;
        e.set_table_design(design);
    }
    for (part, on) in [
        (TablePart::TotalRow, t.total_row),
        (TablePart::FirstColumn, t.first_column),
    ] {
        if on.is_some_and(|on| on != e.shown_table_parts().contains(&part)) {
            e.toggle_table_part(part);
        }
    }
    Ok(())
}

/// What is wrong in a document that is laid out whole.
fn problems(e: &mut Editor) -> Vec<String> {
    let doc = e.doc().clone();
    let count = e.page_list().len();
    let page = doc.page;
    let column = i64::from(page.width - page.left - page.right) * 635;
    let short = |p: &Paragraph| -> String { p.text.text.chars().take(40).collect() };
    let mut out = Vec::new();
    let mut used = BTreeSet::new();
    let mut fonts: BTreeSet<String> = BTreeSet::new();
    let mut level_before = 0;
    let toc = doc.fields().into_iter().find(|f| f.name() == "TOC");
    let toc = toc.map(|f| f.end.block);
    let pages = e.page_list();
    // Where the text before ends: its page and how far down.
    let mut end: Option<(usize, f64)> = None;
    let mut last_block: Option<BlockId> = None;
    // A heading and the page it stands on.
    let mut heading: Option<(String, usize)> = None;
    for &id in doc.body() {
        let starts = match go_to(e, id) {
            true => e.page_info().0,
            false => continue,
        };
        let bottom = e.scroll_offset() + f64::from(e.caret_box().y + e.caret_box().h);
        let ended = end.replace((starts, bottom));
        let before = last_block.replace(id);
        match doc.block(id) {
            Some(Block::Paragraph(p)) => {
                let large = p.text.objects.iter().any(|o| matches!(o, Inline::Image(_)));
                let breaks =
                    p.format.page_break_before == Some(true) || p.text.text.starts_with(PAGE_BREAK);
                // Only the contents stand before the break.
                let alone = breaks && toc.is_some() && before == toc;
                if let Some((on, bottom)) = ended.filter(|(on, _)| (large || alone) && starts > *on)
                    && let Some(sheet) = pages.get(on - 1)
                {
                    let high = f64::from(sheet.height);
                    let edge =
                        high * (1.0 - f64::from(page.bottom) / f64::from(page.height.max(1)));
                    let free = (sheet.y + edge - bottom) / high * 100.0;
                    if alone && free > 40.0 {
                        out.push(format!(
                            "{free:.0} % of page {on} stay empty below the contents, as block {} begins a new page. Let it follow on the same page.",
                            id.0
                        ));
                    } else if large && free > 25.0 {
                        out.push(format!(
                            "{free:.0} % of page {on} stay empty: the chart or picture in block {} does not fit there. Make it lower, or move text before it.",
                            id.0
                        ));
                    }
                }
                e.select_range(Pos::new(id, 0), Pos::new(id, 0));
                let first = e.page_info().0;
                if let Some((title, on)) = heading.take()
                    && first > on
                {
                    out.push(format!(
                        "Page {on}: the heading \u{201c}{title}\u{201d} stands alone at the end of the page; its text begins on the next."
                    ));
                }
                if !p.text.is_empty() {
                    used.extend(first..=starts);
                }
                fonts.extend(p.text.spans.iter().filter_map(|s| match &s.format.font {
                    Some(FontRef::Name(name)) => Some(name.clone()),
                    _ => None,
                }));
                if let Some(level) = doc.outline_level(&p.format).filter(|_| !p.text.is_empty()) {
                    if level_before > 0 && level > level_before + 1 {
                        out.push(format!(
                            "Page {first}: the heading \u{201c}{}\u{201d} (block {}) jumps from level {level_before} to {level}.",
                            short(p),
                            id.0
                        ));
                    }
                    level_before = level;
                    heading = Some((short(p), starts));
                }
                for o in &p.text.objects {
                    if let Inline::Image(i) = o
                        && i.placement.is_none()
                        && i.width > column + 12_700
                    {
                        out.push(format!(
                            "Page {first}: the picture in block {} is wider than the text and is cut off.",
                            id.0
                        ));
                    }
                }
            }
            Some(Block::Table(t)) => {
                heading = None;
                used.insert(starts);
                let wide: i64 = t.grid.iter().map(|w| i64::from(*w) * 635).sum();
                if wide > column + 127_000 {
                    out.push(format!(
                        "Page {starts}: the table {} is wider than the text.",
                        id.0
                    ));
                }
            }
            _ => {}
        }
    }
    if let Some((title, on)) = heading {
        out.push(format!(
            "Page {on}: nothing follows the heading \u{201c}{title}\u{201d}."
        ));
    }
    // A last page for a line or two.
    if let (Some((on, bottom)), Some(sheet)) = (end, pages.last())
        && on == count
        && count > 1
    {
        let top = f64::from(page.top) / f64::from(page.height.max(1));
        let share = (bottom - sheet.y) / f64::from(sheet.height) - top;
        let table = doc.body().last().and_then(|b| doc.block(*b));
        if share < 0.09 && !matches!(table, Some(Block::Table(_))) {
            out.push(format!(
                "Page {on} holds only a line or two. Make a chart lower or the text shorter, so that it ends on page {}.",
                on - 1
            ));
        }
    }
    let empty: Vec<String> = (1..=count)
        .filter(|p| !used.contains(p))
        .map(|p| p.to_string())
        .collect();
    if !empty.is_empty()
        && doc
            .body()
            .iter()
            .any(|b| matches!(doc.block(*b), Some(Block::Paragraph(p)) if !p.text.is_empty()))
    {
        out.push(format!("Nothing stands on page {}.", empty.join(", ")));
    }
    if fonts.len() > 2 {
        let count = fonts.len();
        let fonts: Vec<String> = fonts.into_iter().take(6).collect();
        out.push(format!(
            "The text is set by hand in {count} fonts: {}. Better change the styles or the theme.",
            fonts.join(", ")
        ));
    }
    out.truncate(MOST_PROBLEMS);
    out
}

impl Hands {
    /// Pages of a document that is laid out in one picture, two beside each
    /// other.
    fn picture(
        &mut self,
        e: &mut Editor,
        pages: &[usize],
        wide: usize,
    ) -> Result<Option<Vec<u8>>, String> {
        let list = e.page_list();
        let shown: Vec<_> = pages
            .iter()
            .filter_map(|p| list.get(p.checked_sub(1)?))
            .collect();
        let shaper = crate::fonts::shaper().map_err(|_| "The fonts are not there.".to_owned())?;
        let high = |p: &&ed_editor::rich::PageBox| {
            (p.height * wide as f32 / p.width.max(1.0)).ceil() as usize
        };
        let Some(row) = shown.iter().map(high).max() else {
            return Ok(None);
        };
        let row = row.clamp(1, 4 * wide);
        let columns = shown.len().min(BESIDE);
        let rows = shown.len().div_ceil(BESIDE);
        let whole = Area {
            left: 0,
            top: 0,
            width: columns * wide + (columns - 1) * GAP,
            height: rows * row + (rows - 1) * GAP,
        };
        let mut canvas = Canvas::new(whole, super::eyes::BETWEEN);
        let mut pictures = HashMap::new();
        for (i, page) in shown.iter().enumerate() {
            let at = Area {
                left: (i % BESIDE * (wide + GAP)) as i32,
                top: (i / BESIDE * (row + GAP)) as i32,
                width: wide,
                height: high(page).min(row),
            };
            let mut part = Canvas::new(at, WHITE);
            let scale = wide as f32 / page.width.max(1.0);
            let map = ed_render::Affine([scale, 0.0, 0.0, scale, at.left as f32, at.top as f32]);
            let items = e.print_page(page).items;
            let mut sources = FromMedia {
                media: &e.doc().media,
                pictures: &mut pictures,
                shaper: &shaper,
            };
            self.artist.draw(&items, &map, &mut part, &mut sources);
            canvas.paint(&part);
        }
        let dots: Vec<u8> = canvas
            .pixels
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        Ok(Some(png(whole.width, whole.height, &dots)))
    }

    /// Pictures for the cards of suggestions that change how the document
    /// looks: the page of each and the next one, with all of them done.
    pub fn cards(&mut self, mut doc: Doc, list: &Suggestions<Doc>) -> Vec<(SuggestionId, Drawing)> {
        let mut places: Vec<(SuggestionId, Option<BlockId>)> = Vec::new();
        for s in list.iter() {
            let (mut looks, mut at) = (false, None);
            for p in s.ops() {
                match &p.op {
                    DocOp::SetTheme(_) | DocOp::SetPage(_) | DocOp::SetMedia { .. } => looks = true,
                    // Headers and footers.
                    DocOp::InsertBlocks { parent, .. }
                        if !matches!(parent, Container::Body | Container::Cell(_)) =>
                    {
                        looks = true;
                    }
                    DocOp::InsertBlocks {
                        parent: Container::Body,
                        blocks,
                        ..
                    } => {
                        at = at.or(blocks.top.first().copied());
                        looks |= blocks.blocks.iter().any(|(_, b)| match b {
                            Block::Paragraph(p) => p
                                .text
                                .objects
                                .iter()
                                .any(|o| matches!(o, Inline::Image(_) | Inline::Shape(_))),
                            Block::Table(_) => true,
                            _ => false,
                        });
                    }
                    _ => {}
                }
                // It worked for the request, on the same content.
                let _ = doc.apply(&p.op);
            }
            if looks {
                places.push((s.id(), at));
            }
        }
        places.truncate(MOST_CARDS);
        if places.is_empty() || doc.body().len() > MOST_BLOCKS {
            return Vec::new();
        }
        let Ok(mut e) = editor(doc) else {
            return Vec::new();
        };
        e.set_cursor_visible(false);
        renew(&mut e);
        e.lay_out_all();
        let drawn = places.into_iter().filter_map(|(id, at)| {
            // Where it begins: a cover ends with a page break.
            let begins = at.filter(|b| go_to(&mut e, *b)).map(|b| {
                if e.doc().paragraph(b).is_some() {
                    e.select_range(Pos::new(b, 0), Pos::new(b, 0));
                }
                e.page_info().0
            });
            let page = begins.unwrap_or(1);
            let wide = (SMALL - GAP) / 2;
            let picture = self.picture(&mut e, &[page, page + 1], wide).ok()??;
            Some((id, card_picture(picture)?))
        });
        drawn.collect()
    }
}

impl WordHands for Hands {
    fn looks(&self) -> Looks {
        Looks {
            themes: THEMES.iter().map(|t| t.name.to_owned()).collect(),
            style_sets: style_sets().map(str::to_owned).collect(),
            covers: COVERS.iter().map(|c| c.0.to_owned()).collect(),
            tables: TABLES.iter().map(|t| t.0.to_owned()).collect(),
            diagrams: Diagram::all().map(|d| d.name().to_owned()).collect(),
        }
    }

    fn work(&mut self, doc: &Doc, task: &WordTask) -> Result<Worked, String> {
        let mut notes = Vec::new();
        let ops = match task {
            WordTask::Object(t) if t.kind == ObjectKind::Chart => {
                let (ops, note) = insert_chart(doc, t)?;
                notes.extend(note);
                ops
            }
            // Two of them would only say the same twice.
            WordTask::Object(t) if t.kind == ObjectKind::Contents && has_contents(doc) => {
                let why = "There is a table of contents already. It follows the headings and pages by itself.";
                notes.push(why.into());
                Vec::new()
            }
            WordTask::Object(t) => insert(doc, t, CHART)?,
            WordTask::Layout(t) => return self.take_layout(doc, t),
            other => {
                let mut e = editor(doc.clone())?;
                match other {
                    WordTask::Design(t) => notes = design(&mut e, t)?,
                    WordTask::Page(t) => {
                        if let Some(block) = t.block {
                            go_to(&mut e, BlockId(block));
                        }
                        set_page(&mut e, t)?;
                    }
                    WordTask::Table(t) => {
                        go_to(&mut e, BlockId(t.table));
                        design_table(&mut e, t)?;
                    }
                    WordTask::Object(_) | WordTask::Layout(_) => {}
                }
                e.into_ops()
            }
        };
        Ok(Worked { ops, notes })
    }

    fn look(&mut self, doc: &Doc, pages: &[usize], picture: bool) -> Result<PagesSeen, String> {
        if doc.body().len() > MOST_BLOCKS {
            return Err("The document is too long to be looked at here.".into());
        }
        let mut e = editor(doc.clone())?;
        e.set_cursor_visible(false);
        // As it will be when the user accepts.
        renew(&mut e);
        e.lay_out_all();
        let problems = problems(&mut e);
        let picture = match picture {
            true => self.picture(&mut e, pages, WIDE)?,
            false => None,
        };
        let list = e.page_list();
        Ok(PagesSeen {
            count: list.len(),
            problems,
            picture,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_ai_client::serde_json::{Value, json};
    use ed_ai_tools::WordTools;
    use ed_model::history::History;

    fn letter() -> Doc {
        let mut doc = ed_docx::blank();
        for (text, outline) in [
            ("Our garden", Some(0)),
            ("We planted forty trees in spring.", None),
            ("हाम्रो बगैंचा", Some(1)),
            ("Sales were 20 in Q1 and 24 in Q2.", None),
        ] {
            let format = ParaFormat {
                outline,
                ..ParaFormat::default()
            };
            let p = Paragraph::new(text, format);
            doc.append(Container::Body, Block::Paragraph(p)).unwrap();
        }
        doc
    }

    /// Runs the calls, accepts all and undoes all; gives the document as the
    /// model left it and the answers.
    fn run(before: &Doc, calls: &[(&str, Value)]) -> (Doc, Vec<Value>) {
        let (mut hands, mut list) = (Hands::default(), Suggestions::new());
        let mut tools =
            WordTools::new(before.clone(), &mut list, "AI").with_hands(&mut hands, true);
        let answers = calls.iter().map(|(name, args)| {
            let done = tools.call(name, &args.to_string());
            done.unwrap_or_else(|e| panic!("{name} {args}: {e}"))
        });
        let answers: Vec<Value> = answers.collect();
        let after = tools.scratch().clone();
        let (mut real, mut history) = (before.clone(), History::new());
        list.accept_all(&mut real, &mut history).unwrap();
        assert_eq!(real.body(), after.body());
        while history.undo(&mut real).unwrap() {}
        assert_eq!(real.body(), before.body());
        assert_eq!(real.theme, before.theme);
        (after, answers)
    }

    #[test]
    fn a_document_is_designed_with_the_functions_of_the_ribbon() {
        let before = letter();
        let looks = Hands::default().looks();
        let at = |i: usize| before.body()[i].0;
        let theme = looks
            .themes
            .iter()
            .find(|t| **t != before.theme.name)
            .unwrap();
        let (after, answers) = run(
            &before,
            &[
                (
                    "design_document",
                    json!({"theme": theme, "style_set": looks.style_sets[1],
                    "cover": "band", "title": "Our garden", "author": "सीता"}),
                ),
                ("insert_object", json!({"kind": "contents", "after": at(1)})),
                (
                    "insert_object",
                    json!({"kind": "chart", "after": at(4), "type": "col",
                    "names": ["Q1", "Q2"], "series": [{"name": "Sales", "values": [20, 24]}]}),
                ),
                (
                    "insert_object",
                    json!({"kind": "diagram", "after": at(2), "type": "process",
                    "items": [{"text": "Dig"}, {"text": "Plant"}, {"text": "पानी"}]}),
                ),
                (
                    "insert_object",
                    json!({"kind": "icon", "after": at(2), "icon": "tree"}),
                ),
                (
                    "insert_object",
                    json!({"kind": "page_break", "after": at(2)}),
                ),
                (
                    "set_page",
                    json!({"paper": "a4", "landscape": true, "margins": [20, 20, 25, 25],
                    "page_numbers": "center", "watermark": "मस्यौदा"}),
                ),
            ],
        );
        assert_eq!(after.theme.name, *theme);
        assert!((after.page.width, after.page.landscape) == (16_838, true));
        assert_eq!(after.page.top, 1134);
        assert_eq!(after.media.values().filter(|m| m.is_chart()).count(), 1);
        assert!(
            answers.iter().all(|a| a["proposed"].is_string()),
            "{answers:?}"
        );
        // It can be saved, and is still there when it is opened again.
        let bytes = ed_docx::save_new(&after).unwrap();
        let back = ed_docx::open(&bytes).unwrap().0;
        assert_eq!(back.media.values().filter(|m| m.is_chart()).count(), 1);
        assert_eq!(back.theme.colors, after.theme.colors);
        let text = |d: &Doc| -> String {
            let all = d.body().iter().filter_map(|b| d.paragraph(*b));
            all.map(|p| p.text.text.to_string() + "\n").collect()
        };
        assert!(text(&back).contains("हाम्रो बगैंचा") && text(&back).contains("Contents"));
    }

    #[test]
    fn a_table_gets_a_look_and_a_caption() {
        let before = letter();
        let last = before.body()[4].0;
        let table =
            json!({"after": last, "rows": [["Quarter", "Sales"], ["Q1", "20"], ["Sum", "20"]]});
        let (with, answers) = run(&before, &[("insert_table", table)]);
        let is_table = |b: &&BlockId| matches!(with.block(**b), Some(Block::Table(_)));
        let id = with.body().iter().find(is_table).unwrap().0;
        assert!(!answers.is_empty());
        let (after, _) = run(
            &with,
            &[
                (
                    "design_table",
                    json!({"table": id, "design": "blue", "total_row": true}),
                ),
                (
                    "insert_object",
                    json!({"kind": "caption", "after": id, "text": "Sales by quarter"}),
                ),
            ],
        );
        let Some(Block::Table(t)) = after.block(BlockId(id)) else {
            panic!("the table is gone");
        };
        assert!(
            t.origin
                .as_deref()
                .unwrap_or_default()
                .contains("GridTable4-Accent1")
        );
        // The number is a field, which counts on by itself.
        let texts: Vec<String> = after
            .body()
            .iter()
            .filter_map(|b| {
                Some(
                    after
                        .paragraph(*b)?
                        .text
                        .text
                        .replace(ed_model::doc::OBJECT, ""),
                )
            })
            .collect();
        assert!(
            texts.contains(&"Table 1: Sales by quarter".to_owned()),
            "{texts:?}"
        );
    }

    #[test]
    fn a_new_table_takes_the_colors_of_the_theme_and_room_around_it() {
        let before = letter();
        let after = before.body()[2].0;
        let (mut hands, mut list) = (Hands::default(), Suggestions::new());
        let mut tools = WordTools::new(before.clone(), &mut list, "AI")
            .with_hands(&mut hands, true)
            .about("A report with a nice design, please");
        let rows = json!([
            ["Planting", "Trees", "Cost"],
            ["Spring", "40", "3,400 rupees"],
            ["Autumn", "120", "10,200 rupees"]
        ]);
        let args = json!({"after": after, "rows": rows});
        tools.call("insert_table", &args.to_string()).unwrap();
        let doc = tools.scratch();
        let place = |b: &BlockId| matches!(doc.block(*b), Some(Block::Table(_)));
        let i = doc.body().iter().position(place).unwrap();
        let Some(Block::Table(t)) = doc.block(doc.body()[i]) else {
            panic!()
        };
        // Blue is the first accent of Office.
        assert_eq!(doc.theme.colors[4], 0x4472C4);
        assert!(
            t.origin
                .as_deref()
                .unwrap_or_default()
                .contains("GridTable4-Accent1")
        );
        let align = |c: usize| {
            let cell = doc
                .children(Container::Cell(t.rows[1].cells[c].id))
                .unwrap()[0];
            doc.para_format(cell).unwrap().align
        };
        assert_eq!(
            (align(0), align(1), align(2)),
            (None, Some(Align::Right), Some(Align::Right))
        );
        let around = |i: usize| doc.para_format(doc.body()[i]).unwrap();
        assert!(around(i - 1).space_after.unwrap() >= 160, "above");
        assert!(around(i + 1).space_before.unwrap() >= 160, "below");
    }

    #[test]
    fn a_chart_a_little_too_high_is_made_to_fit() {
        let chart = |after: u64| {
            json!({"kind": "chart", "after": after, "type": "col",
                "names": ["Q1", "Q2"], "series": [{"name": "Sales", "values": [20, 24]}]})
        };
        // More and more lines above it, until none of the chart fits.
        let (mut smaller, mut told) = (0, 0);
        for lines in [2, 18, 21, 24, 27, 30, 36] {
            let mut doc = letter();
            for i in 0..lines {
                let p = Paragraph::new(&format!("Line {i} of the text"), ParaFormat::default());
                doc.append(Container::Body, Block::Paragraph(p)).unwrap();
            }
            let last = doc.body().last().unwrap().0;
            let (with, answers) = run(&doc, &[("insert_object", chart(last))]);
            let mut images = with.body().iter().filter_map(|b| with.paragraph(*b));
            let height = images.find_map(|p| match p.text.objects.first() {
                Some(Inline::Image(i)) => Some(i.height),
                _ => None,
            });
            let height = height.unwrap();
            assert!(height <= CHART && height >= CHART * 55 / 100, "{height}");
            let seen = Hands::default().look(&with, &[1], false).unwrap();
            let empty = seen.problems.iter().any(|p| p.contains("stay empty"));
            let note = answers[0]["notes"].to_string().contains("does not fit");
            if height < CHART * 99 / 100 && !note {
                smaller += 1;
                assert_eq!(
                    (seen.count, empty),
                    (1, false),
                    "{lines}: {:?}",
                    seen.problems
                );
            }
            told += usize::from(note);
            assert!(!empty || note, "{lines}: {:?}", seen.problems);
        }
        assert!(smaller > 0 && told > 0, "{smaller} smaller, {told} told");
    }

    #[test]
    fn wrong_calls_say_what_is_right_and_change_nothing() {
        let before = letter();
        let (mut hands, mut list) = (Hands::default(), Suggestions::new());
        let mut tools =
            WordTools::new(before.clone(), &mut list, "AI").with_hands(&mut hands, true);
        let at = before.body()[1].0;
        for (name, args, part) in [
            ("design_document", json!({}), "at least one"),
            (
                "design_document",
                json!({"theme": "Sunny"}),
                "There are: Office",
            ),
            ("design_document", json!({"style_set": "Casual"}), "Clear"),
            ("design_document", json!({"cover": "band"}), "title"),
            (
                "insert_object",
                json!({"kind": "chart", "after": at}),
                "names and series",
            ),
            (
                "insert_object",
                json!({"kind": "diagram", "after": at, "type": "process"}),
                "needs its items",
            ),
            (
                "insert_object",
                json!({"kind": "icon", "after": at, "icon": "qqqq"}),
                "No icon",
            ),
            (
                "insert_object",
                json!({"kind": "page_break", "after": 999_999}),
                "no block",
            ),
            (
                "set_page",
                json!({"margins": [140, 140, 140, 140]}),
                "no room",
            ),
            ("set_page", json!({"columns": 9}), "1 to 4"),
            (
                "design_table",
                json!({"table": at, "design": "blue"}),
                "no table",
            ),
        ] {
            let error = tools.call(name, &args.to_string()).unwrap_err();
            assert!(error.contains(part), "{name} {args}: {error}");
        }
        assert!(tools.proposals().is_empty() && tools.scratch().body() == before.body());
    }

    #[test]
    fn tools_for_looks_are_sent_when_they_are_needed() {
        use ed_ai_client::ToolExecutor;
        let size = |all: &[ed_ai_client::ToolDefinition]| {
            ed_ai_client::serde_json::to_string(all).unwrap().len()
        };
        let known = |request: &str| {
            let (mut hands, mut list) = (Hands::default(), Suggestions::new());
            let tools = WordTools::new(letter(), &mut list, "AI").with_hands(&mut hands, true);
            let all = tools.about(request).definitions();
            (
                all.iter().any(|t| t.function.name == "design_document"),
                size(&all),
            )
        };
        let (plain, small) = known("Correct the spelling of this paragraph, please.");
        assert!(!plain);
        for request in [
            "A report with a cover page",
            "यो पृष्ठ राम्रो बनाउनुहोस्",
            "Add a chart",
        ] {
            let (there, large) = known(request);
            assert!(there && large > small + 2_000, "{request}: {small} {large}");
            assert!(large < small + 4_500, "{request}: {small} {large}");
        }
        // Asked for, they come with the next step, once.
        let (mut hands, mut list) = (Hands::default(), Suggestions::new());
        let mut tools = WordTools::new(letter(), &mut list, "AI").with_hands(&mut hands, true);
        assert!(tools.more_tools().is_empty());
        tools.call("design_tools", "{}").unwrap();
        assert_eq!(tools.more_tools().len(), 5);
        assert!(tools.more_tools().is_empty());
    }

    /// What comes in later moves the headings to other pages. The contents
    /// say so in what the user accepts, whichever cards that are.
    #[test]
    fn the_contents_are_right_whichever_cards_are_accepted() {
        let mut before = letter();
        let after = before.body()[2].0;
        let format = ParaFormat {
            outline: Some(0),
            ..ParaFormat::default()
        };
        let p = Paragraph::new("The end", format);
        before.append(Container::Body, Block::Paragraph(p)).unwrap();
        let end = before.body().last().unwrap().0;
        let entry = |d: &Doc, start: &str| -> String {
            let all = d.body().iter().filter_map(|b| d.paragraph(*b));
            let mut lines = all.map(|p| p.text.text.replace(ed_model::doc::OBJECT, ""));
            lines
                .find(|t| t.starts_with(&format!("{start}\t")))
                .unwrap()
        };
        let calls = [
            (
                "insert_object",
                json!({"kind": "contents", "after": before.body()[0].0}),
            ),
            (
                "insert_object",
                json!({"kind": "page_break", "after": after}),
            ),
            (
                "set_paragraph_style",
                json!({"blocks": [end], "page_break_before": true}),
            ),
            (
                "insert_paragraphs",
                json!({"after": end, "paragraphs": [{"text": "More", "style": "heading 1"}]}),
            ),
        ];
        let (mut hands, mut list) = (Hands::default(), Suggestions::new());
        let mut tools =
            WordTools::new(before.clone(), &mut list, "AI").with_hands(&mut hands, true);
        for (name, args) in &calls {
            tools.call(name, &args.to_string()).unwrap();
        }
        // Once more it is not put there twice.
        let twice = tools.call(calls[0].0, &calls[0].1.to_string()).unwrap();
        assert!(
            twice["note"].as_str().unwrap().contains("by itself"),
            "{twice}"
        );
        // Which cards, and the pages of "The end" and of "More".
        for (cards, pages) in [
            (&[0][..], ["1", ""]),
            (&[0, 1], ["2", ""]),
            (&[1, 0], ["2", ""]),
            (&[0, 2], ["2", ""]),
            (&[0, 1, 2], ["3", ""]),
            (&[0, 3], ["1", "1"]),
            (&[0, 1, 2, 3], ["3", "3"]),
            (&[3, 0, 2], ["2", "2"]),
        ] {
            let mut e = editor(before.clone()).unwrap();
            let all: Vec<_> = list.iter().collect();
            for card in cards {
                let ops: Vec<_> = all[*card].ops().iter().collect();
                let right = e.contents_are_right();
                assert!(right);
                e.accept_proposed("x", &ops)
                    .unwrap_or_else(|e| panic!("{cards:?}: {e:?}"));
                e.renew_contents(&[]);
            }
            for (title, page) in ["The end", "More"].into_iter().zip(pages) {
                if !page.is_empty() {
                    let wanted = format!("{title}\t{page}");
                    assert_eq!(entry(e.doc(), title), wanted, "{cards:?}");
                }
            }
            // Each card is one step to undo.
            for _ in cards {
                assert!(e.undo());
            }
            assert_eq!(e.doc().body(), before.body());
            assert!(!e.undo());
        }
    }

    #[test]
    fn contents_wait_for_cards_and_leave_old_ones_alone() {
        let mut doc = letter();
        // A page break in front of the words of a heading: Word writes those.
        let format = ParaFormat {
            outline: Some(0),
            ..ParaFormat::default()
        };
        let p = Paragraph::new("\u{c}The end", format);
        let end = doc.append(Container::Body, Block::Paragraph(p)).unwrap();
        let mut e = editor(doc).unwrap();
        let first = e.doc().body()[0];
        go_to(&mut e, first);
        assert!(e.insert_contents("Contents"));
        let last = |e: &Editor| {
            let all = e.doc().body().iter().filter_map(|b| e.doc().paragraph(*b));
            let mut all = all.map(|p| p.text.text.replace(ed_model::doc::OBJECT, ""));
            all.rfind(|t| t.starts_with("The end\t")).unwrap()
        };
        assert_eq!(last(&e), "The end\t2");
        assert!(e.contents_are_right());
        // A longer heading, while a card waits on a line of the contents.
        go_to(&mut e, end);
        e.type_text(" of it");
        assert!(!e.contents_are_right());
        let busy: Vec<_> = e
            .doc()
            .body()
            .iter()
            .map(|b| ed_model::doc_ops::DocTarget::Block(*b))
            .collect();
        e.renew_contents(&busy);
        assert_eq!(last(&e), "The end\t2");
        // It is still to be renewed, not one the user left old.
        assert!(e.contents_are_right());
        e.renew_contents(&[]);
        let all: Vec<_> = e
            .doc()
            .body()
            .iter()
            .filter_map(|b| e.doc().paragraph(*b))
            .collect();
        let shown = |t: &str| {
            all.iter()
                .any(|p| p.text.text.replace(ed_model::doc::OBJECT, "") == t)
        };
        assert!(shown("The end of it\t2"));
    }

    #[test]
    fn a_chart_says_what_it_shows_or_nothing() {
        let doc = letter();
        let after = doc.body()[1].0;
        let title = |text: &str, two: bool| {
            let mut series = vec![json!({"name": "Planted", "values": [40, 120]})];
            if two {
                series.push(json!({"name": "Alive", "values": [36, 108]}));
            }
            let args = json!({"kind": "chart", "after": after, "text": text, "type": "col",
                "names": ["Spring", "Autumn"], "series": series});
            let (with, _) = run(&doc, &[("insert_object", args)]);
            let chart = with.media.values().find(|m| m.is_chart()).unwrap();
            ed_slides::charts::read(&chart.bytes).unwrap().title_shown()
        };
        assert_eq!(
            title("Trees we planted", true).as_deref(),
            Some("Trees we planted")
        );
        assert_eq!(title("", false).as_deref(), Some("Planted"));
        assert_eq!(title("", true), None);
    }

    #[test]
    fn pages_are_seen_and_what_is_wrong_is_told_in_words() {
        let mut doc = letter();
        // From level 1 to 4, and nothing follows it.
        let format = ParaFormat {
            outline: Some(4),
            page_break_before: Some(true),
            ..ParaFormat::default()
        };
        let p = Paragraph::new("Alone", format);
        doc.append(Container::Body, Block::Paragraph(p)).unwrap();
        let seen = Hands::default().look(&doc, &[1, 2, 7], true).unwrap();
        assert_eq!(seen.count, 2);
        let all = seen.problems.join("\n");
        assert!(all.contains("jumps from level 2 to 5"), "{all}");
        assert!(
            all.contains("nothing follows the heading \u{201c}Alone\u{201d}"),
            "{all}"
        );
        let size = ed_editor::picture::picture_size(&seen.picture.unwrap()).unwrap();
        // Two pages beside each other; there is no seventh.
        assert_eq!(size.0 as usize, 2 * WIDE + GAP);
        let fine = Hands::default().look(&letter(), &[1], false).unwrap();
        assert!(
            fine.problems.is_empty() && fine.picture.is_none(),
            "{:?}",
            fine.problems
        );
    }
}
