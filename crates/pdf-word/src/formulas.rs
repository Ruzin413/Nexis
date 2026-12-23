//! Formulas that stand alone, which become pictures: their letters lie above
//! and below one another, and as text nobody could read them.

use crate::flow::{Item, Placed};
use crate::layout::{Line, Run};
use crate::page::{Area, Shown};
use crate::para::{Align, Para};

const SIGNS: &str = "=<>≤≥≠≈∼≡∈→←↦∑∏∫√∝±×⊂⊆∪∩∞∂∇";
/// Longer ones are text with some formula in it.
const MAX_LETTERS: usize = 240;

/// A formula that is to be cut out of its page.
pub struct Formula {
    pub page: usize,
    pub area: Area,
    /// The key of its picture.
    pub key: String,
}

fn runs(lines: &[Line]) -> impl Iterator<Item = &Run> {
    let chunks = lines.iter().flat_map(|line| &line.chunks);
    chunks.flat_map(|chunk| &chunk.runs)
}

/// How many letters are in a font for formulas, and how many there are.
fn letters(lines: &[Line]) -> (usize, usize) {
    runs(lines).fold((0, 0), |(formula, all), run| {
        let count = run.text.chars().filter(|c| !c.is_whitespace()).count();
        let own = if run.look.is_formula { count } else { 0 };
        (formula + own, all + count)
    })
}

/// Words of text, not names such as `max` and `log`.
fn words(lines: &[Line]) -> usize {
    let texts = runs(lines).filter(|run| !run.look.is_formula);
    let count = |run: &Run| {
        let words = run.text.split(|c: char| !c.is_alphabetic());
        words.filter(|word| word.chars().count() > 3).count()
    };
    texts.map(count).sum()
}

/// `(12)` at the end of a line.
fn has_number(line: &Line) -> bool {
    let Some(last) = line.chunks.last().filter(|_| line.chunks.len() > 1) else {
        return false;
    };
    let text = last.text();
    let inner = text
        .trim()
        .strip_prefix('(')
        .and_then(|text| text.strip_suffix(')'));
    inner.is_some_and(|text| {
        !text.is_empty() && text.chars().all(|c| c.is_ascii_digit() || c == '.')
    })
}

fn is_main(para: &Para, (left, right): (f32, f32)) -> bool {
    let (formula, all) = letters(&para.lines);
    let has_sign = runs(&para.lines).any(|run| run.text.contains(|c| SIGNS.contains(c)));
    let is_inside = para.lines[0].x0 > left + (right - left) * 0.06;
    let is_alone = para.align == Align::Center || para.lines.iter().any(has_number) || is_inside;
    para.lines.len() <= 4
        && para.label.is_none()
        && formula > 0
        && (has_sign || formula * 2 > all)
        && (formula * 4 >= all || has_sign && formula >= 2)
        && all <= MAX_LETTERS
        && is_alone
        && words(&para.lines) <= 4
}

/// A numerator, a limit of a sum and the like.
fn is_part(lines: &[Line]) -> bool {
    let (formula, all) = letters(lines);
    all <= 60 && (formula * 3 >= all || all <= 4) && words(lines) <= 1
}

fn area_of(lines: &[Line]) -> Option<Area> {
    lines.iter().map(Line::area).reduce(|a, b| a.join(&b))
}

/// The lines of something that may be a formula or a part of one.
fn lines_of(item: &Item) -> Option<Vec<Line>> {
    match item {
        Item::Para(para) => Some(para.lines.clone()),
        // Parts below one another look like a table without lines.
        Item::Table(table) if table.grid.line.is_none() && !table.is_ruled => {
            Some(table.cells.iter().flatten().cloned().collect())
        }
        _ => None,
    }
}

/// Puts pictures in the place of formulas, and says what is to be cut out.
pub fn take(placed: &mut Vec<Placed>) -> Vec<Formula> {
    let mut out: Vec<Formula> = Vec::new();
    let mut index = 0;
    while index < placed.len() {
        let own = &placed[index];
        let is_formula = match &own.item {
            Item::Para(para) => is_main(para, own.sides),
            item => lines_of(item).is_some_and(|lines| {
                let (formula, all) = letters(&lines);
                formula * 5 >= all * 2 && all <= MAX_LETTERS && words(&lines) <= 4
            }),
        };
        let area = lines_of(&own.item).filter(|_| is_formula);
        let Some(mut area) = area.and_then(|lines| area_of(&lines)) else {
            index += 1;
            continue;
        };
        let (page, section) = (own.page, own.section);
        // What lies close above and below is part of it.
        let joins = |other: &Placed, area: &Area| -> Option<Area> {
            let lines = lines_of(&other.item)?;
            let own = area_of(&lines)?;
            let is_near = own.y0 < area.y1 + 5.0 && own.y1 > area.y0 - 5.0;
            let is_inside = own.x0 > area.x0 - 20.0 && own.x1 < area.x1 + 20.0;
            let is_same = other.page == page && other.section == section;
            (is_same && is_near && is_inside && is_part(&lines)).then_some(own)
        };
        let (mut first, mut last) = (index, index);
        while let Some(own) = first
            .checked_sub(1)
            .and_then(|above| joins(&placed[above], &area))
        {
            area = area.join(&own);
            first -= 1;
        }
        while let Some(own) = placed.get(last + 1).and_then(|below| joins(below, &area)) {
            area = area.join(&own);
            last += 1;
        }
        let texts: Vec<String> = placed[first..=last]
            .iter()
            .filter_map(|own| lines_of(&own.item))
            .flatten()
            .map(|line| line.text())
            .collect();
        let key = format!("formula-{}-{}", page + 1, out.len());
        let area = Area {
            x0: area.x0 - 1.0,
            y0: area.y0 - 2.0,
            x1: area.x1 + 1.0,
            y1: area.y1 + 2.0,
        };
        let rest = placed[last].rest;
        placed.drain(first + 1..=last);
        placed[first].rest = rest;
        placed[first].item = Item::Shown(Shown {
            area,
            picture: Some(key.clone()),
            text: texts.join(" "),
            is_under: false,
        });
        out.push(Formula { page, area, key });
        index = first + 1;
    }
    out
}
