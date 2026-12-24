//! Formulas, which become pictures: their letters stand above and below one
//! another, and as text nobody could read them. One on lines of its own is a
//! picture of its whole height; a root or fraction in a line of text is a
//! small one that stands in the line.

use std::collections::BTreeMap;
use std::ops::Range;

use crate::page::{Area, Extras, Inset, Letter, Piece, Rule, Sheet};

const SIGNS: &str = "=<>≤≥≠≈∼≡∈→←↦∑∏∫√∝±×⊂⊆∪∩∞∂∇";
/// Signs that reach far below the place where they are written.
const TALL: &str = "∑∏∫⋃⋂";
const ROOT: char = '√';
/// Longer ones are text with some formula in it.
const MAX_LETTERS: usize = 240;
/// Pages with more pieces of text than this are none to read.
const MAX_PIECES: usize = 6000;

/// A formula to cut out of its page.
#[derive(Clone, Debug)]
pub struct Formula {
    pub area: Area,
    /// Where its neighbours start: it may reach up to there.
    pub limit: Area,
    pub text: String,
    /// It stands in a line of text, where a letter holds its place.
    pub is_inset: bool,
}

/// Pieces beside one another on one baseline.
struct Row {
    pieces: Range<usize>,
    area: Area,
    y: f32,
    size: f32,
    text: String,
    is_main: bool,
    is_part: bool,
    /// Text, which shows how wide its column is.
    is_text: bool,
    /// `(12)`, as at the end of a line.
    is_number: bool,
}

fn letter_text<'a>(text: &'a str, letter: &Letter) -> &'a str {
    &text[letter.text.start as usize..letter.text.end as usize]
}

/// About where the ink of a piece is.
fn bounds(piece: &Piece, text: &str) -> Area {
    let is_tall = |letter: &Letter| letter_text(text, letter).contains(|c| TALL.contains(c));
    let below = if piece.letters.iter().any(is_tall) {
        1.4
    } else {
        0.25
    };
    Area {
        y1: piece.y + piece.size * below,
        ..piece.area()
    }
}

/// The size of most letters.
fn body_size(pieces: &[Piece]) -> f32 {
    let mut sizes: BTreeMap<i32, usize> = BTreeMap::new();
    for piece in pieces {
        *sizes.entry((piece.size * 2.0) as i32).or_default() += piece.letters.len();
    }
    let most = sizes.into_iter().max_by_key(|own| own.1);
    most.map_or(10.0, |own| own.0 as f32 / 2.0)
}

fn is_number(text: &str) -> bool {
    let inner = text.trim().strip_prefix('(');
    let inner = inner.and_then(|text| text.strip_suffix(')'));
    inner.is_some_and(|text| {
        (1..8).contains(&text.len()) && text.chars().all(|c| c.is_ascii_digit() || c == '.')
    })
}

/// Words of text, not names such as `max` and `softmax(`.
fn words(letters: &[(char, bool)]) -> usize {
    let mut count = 0;
    let mut length = 0;
    for &(c, is_formula) in letters.iter().chain([&(' ', false)]) {
        if c.is_alphabetic() && !is_formula {
            length += 1;
            continue;
        }
        count += usize::from(length > 3 && c != '(');
        length = 0;
    }
    count
}

fn row(sheet: &Sheet, own: &[Piece], pieces: Range<usize>, body: f32) -> Row {
    let mut letters: Vec<(char, bool)> = Vec::new();
    let mut end = None;
    for piece in own {
        for letter in &piece.letters {
            // Many files have no spaces, only room between the words.
            if end.is_some_and(|end| letter.x0 - end > piece.size * 0.15) {
                letters.push((' ', false));
            }
            end = Some(letter.x1);
            let look = sheet.looks.get(usize::from(letter.look));
            let is_formula = look.is_some_and(|look| look.is_formula);
            let chars = letter_text(&sheet.text, letter).chars();
            letters.extend(chars.map(|c| (c, is_formula)));
        }
    }
    let shown = letters.iter().filter(|own| !own.0.is_whitespace());
    let all = shown.clone().count();
    let formula = shown.filter(|own| own.1).count();
    let words = words(&letters);
    let has_sign = letters.iter().any(|own| SIGNS.contains(own.0));
    let text: String = letters.iter().map(|own| own.0).collect();
    let areas = own.iter().map(|piece| bounds(piece, &sheet.text));
    let area = areas.reduce(|a, b| a.join(&b)).unwrap_or(own[0].area());
    let size = own.iter().map(|piece| piece.size).fold(0.0, f32::max);
    Row {
        pieces,
        y: own[0].y,
        size,
        is_main: formula > 0
            && size > body * 0.8
            && all <= MAX_LETTERS
            && words <= 3
            && (has_sign || formula * 2 > all)
            && (formula * 4 >= all || has_sign && formula >= 2),
        is_part: all <= 60 && words <= 1 && (formula * 3 >= all || all <= 4 || size < body * 0.8),
        is_text: words >= 5 && area.width() > size * 10.0,
        is_number: is_number(&text),
        area,
        text,
    }
}

/// Puts the pieces in order and into rows; a large gap parts them, unless
/// something of a formula stands in it.
fn rows(sheet: &mut Sheet, body: f32) -> Vec<Row> {
    let order = |a: &Piece, b: &Piece| a.y.total_cmp(&b.y).then(a.x0.total_cmp(&b.x0));
    sheet.pieces.sort_by(order);
    let mut from = 0;
    while from < sheet.pieces.len() {
        let y = sheet.pieces[from].y;
        let count = sheet.pieces[from..].partition_point(|piece| piece.y - y < 0.25);
        let own = &mut sheet.pieces[from..from + count.max(1)];
        own.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        from += own.len();
    }
    let pieces = &sheet.pieces;
    let is_filled = |a: &Piece, b: &Piece| {
        let (x0, x1) = (a.x1, b.x0);
        let first = pieces.partition_point(|piece| piece.y < a.y - a.size * 1.2);
        let near = pieces[first..].iter();
        let near = near.take_while(|piece| piece.y < a.y + a.size * 1.2);
        let covers = near.map(|piece| (piece.x0, piece.x1, piece.y));
        let rules = sheet.across.iter().filter(|rule| {
            (rule.at - a.y).abs() < a.size * 1.2 && rule.to - rule.from < (x1 - x0) * 1.5
        });
        let covers = covers.chain(rules.map(|rule| (rule.from, rule.to, rule.at)));
        let widest = covers
            .filter(|own| (own.2 - a.y).abs() > 0.2)
            .map(|own| own.1.min(x1) - own.0.max(x0))
            .fold(0.0, f32::max);
        widest > (x1 - x0) * 0.4
    };
    let mut out = Vec::new();
    let mut from = 0;
    for at in 1..=pieces.len() {
        let goes_on = pieces.get(at).is_some_and(|next| {
            let last = &pieces[at - 1];
            let gap = next.x0 - last.x1;
            (next.y - last.y).abs() < 0.25
                && gap > -last.size
                && (gap < last.size * 2.0 || gap < last.size * 8.0 && is_filled(last, next))
        });
        if !goes_on {
            out.push(row(sheet, &pieces[from..at], from..at, body));
            from = at;
        }
    }
    out
}

/// The sides of the column of text that `area` is in.
fn column(rows: &[Row], area: &Area) -> (f32, f32) {
    let middle = (area.y0 + area.y1) / 2.0;
    let own = |row: &&Row| {
        row.is_text
            && row.area.x0 < area.x1
            && row.area.x1 > area.x0
            && (row.y - middle).abs() < row.size * 15.0
    };
    let at = rows.partition_point(|row| row.y < middle);
    let above = rows[..at].iter().rev().filter(own).take(2);
    let below = rows[at..].iter().filter(own).take(2);
    let sides = above.chain(below).map(|row| (row.area.x0, row.area.x1));
    sides
        .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
        .unwrap_or((area.x0 - 60.0, area.x1 + 60.0))
}

/// How far a picture of `area` may reach before it shows what is above or
/// below.
fn limit<'a>(area: &Area, others: impl Iterator<Item = &'a Piece>) -> Area {
    let middle = (area.y0 + area.y1) / 2.0;
    let mut out = Area {
        x0: area.x0 - 2.0,
        y0: (area.y0 - 14.0).max(0.0),
        x1: area.x1 + 2.0,
        y1: area.y1 + 14.0,
    };
    for other in others.filter(|other| other.x0 < area.x1 && other.x1 > area.x0) {
        let (top, bottom) = (other.y - other.size * 0.74, other.y + other.size * 0.23);
        if (top + bottom) / 2.0 < middle {
            out.y0 = out.y0.max(bottom);
        } else {
            out.y1 = out.y1.min(top);
        }
    }
    out
}

/// The part of `area` within `limit`, if there is any.
fn within(area: Area, limit: &Area) -> Area {
    let (y0, y1) = (area.y0.max(limit.y0), area.y1.min(limit.y1));
    if y1 - y0 > 2.0 {
        Area { y0, y1, ..area }
    } else {
        area
    }
}

fn rule_area(rule: &Rule) -> Area {
    Area {
        x0: rule.from,
        y0: rule.at - 0.5,
        x1: rule.to,
        y1: rule.at + 0.5,
    }
}

/// Takes the formulas out of the text of a page. They are to be cut out of
/// its picture, and those in lines leave a letter in their place.
pub fn take(sheet: &mut Sheet) {
    if !sheet.looks.iter().any(|look| look.is_formula) || sheet.pieces.len() > MAX_PIECES {
        return;
    }
    let figures = std::mem::take(&mut sheet.figures);
    let is_drawn = |piece: &Piece| {
        let (x, y) = ((piece.x0 + piece.x1) / 2.0, piece.y - piece.size * 0.3);
        figures.iter().any(|area| area.contains(x, y))
    };
    let all = std::mem::take(&mut sheet.pieces);
    let (drawn, rest): (Vec<Piece>, Vec<Piece>) = all.into_iter().partition(is_drawn);
    sheet.pieces = rest;
    take_alone(sheet);
    take_insets(sheet);
    sheet.pieces.extend(drawn);
    sheet.figures = figures;
}

/// Formulas on lines of their own.
fn take_alone(sheet: &mut Sheet) {
    let body = body_size(&sheet.pieces);
    let rows = rows(sheet, body);
    let mut taken = vec![false; rows.len()];
    let mut taken_rules = vec![false; sheet.across.len()];
    let mut found = Vec::new();
    for start in 0..rows.len() {
        if taken[start] || !rows[start].is_main {
            continue;
        }
        let size = rows[start].size;
        let mut area = rows[start].area;
        let mut own = vec![start];
        let mut own_rules: Vec<usize> = Vec::new();
        loop {
            let before = own.len() + own_rules.len();
            for (at, row) in rows.iter().enumerate() {
                let wide = Area {
                    x0: row.area.x0 - size * 1.6,
                    x1: row.area.x1 + size * 1.6,
                    ..row.area
                };
                if (row.is_main || row.is_part)
                    && !taken[at]
                    && wide.touches(&area, 2.5)
                    && wide.x0 <= area.x1
                    && wide.x1 >= area.x0
                    && !own.contains(&at)
                {
                    area = area.join(&row.area);
                    own.push(at);
                }
            }
            for (at, rule) in sheet.across.iter().enumerate() {
                let is_short = rule.to - rule.from < (area.width() + size * 2.0).min(300.0);
                if is_short
                    && !taken_rules[at]
                    && rule_area(rule).touches(&area, 2.0)
                    && !own_rules.contains(&at)
                {
                    area = area.join(&rule_area(rule));
                    own_rules.push(at);
                }
            }
            if own.len() + own_rules.len() == before {
                break;
            }
        }
        let (left, right) = column(&rows, &area);
        let beside: Vec<usize> = (0..rows.len())
            .filter(|at| {
                let row = &rows[*at];
                (area.y0 + 1.0..area.y1 - 1.0).contains(&row.y)
                    && row.area.x1 > left - 2.0
                    && row.area.x0 < right + 2.0
                    && !own.contains(at)
            })
            .collect();
        // The number of the formula; anything else makes it a row of a table
        // or a part of a line.
        let is_number = |at: &usize| rows[*at].is_number && rows[*at].area.x0 > area.x1 - size;
        let has_number = !beside.is_empty() && beside.iter().all(is_number);
        let is_ruled = sheet.down.iter().any(|rule| {
            (area.x0 - 6.0..area.x1 + 6.0).contains(&rule.at)
                && rule.from < area.y1
                && rule.to > area.y0
                && rule.to - rule.from > size * 1.3
        });
        let is_inside = area.x0 > left + (right - left) * 0.04 || has_number;
        if !beside.is_empty() && !has_number || is_ruled || !is_inside {
            continue;
        }
        own.extend(beside);
        own.sort_unstable();
        let area = own.iter().fold(area, |area, at| area.join(&rows[*at].area));
        let texts: Vec<&str> = own.iter().map(|at| rows[*at].text.as_str()).collect();
        let text = texts.join(" ");
        own.iter().for_each(|at| taken[*at] = true);
        own_rules.iter().for_each(|at| taken_rules[*at] = true);
        found.push((area, text));
    }
    if found.is_empty() {
        return;
    }
    let mut is_gone = vec![false; sheet.pieces.len()];
    for (row, _) in rows.iter().zip(&taken).filter(|(_, taken)| **taken) {
        is_gone[row.pieces.clone()].fill(true);
    }
    let mut gone = is_gone.into_iter();
    sheet.pieces.retain(|_| !gone.next().unwrap_or(false));
    let mut gone = taken_rules.into_iter();
    sheet.across.retain(|_| !gone.next().unwrap_or(false));
    for (area, text) in found {
        let limit = limit(&area, sheet.pieces.iter());
        sheet.formulas.push(Formula {
            area: within(area, &limit),
            limit,
            text,
            is_inset: false,
        });
    }
}

/// The place of a formula in a line of text.
struct Spot {
    /// The baseline and size of the text.
    y: f32,
    size: f32,
    x0: f32,
    x1: f32,
    rules: Vec<usize>,
}

/// The start and middle of the root or fraction that a line belongs to, and
/// how large the text around it is at least.
fn root_or_fraction(sheet: &Sheet, rule: &Rule) -> Option<(f32, f32, f32)> {
    let (first, last) = (rule.at - 14.0, rule.at + 22.0);
    let from = sheet.pieces.partition_point(|piece| piece.y < first);
    let near = sheet.pieces[from..].iter();
    let near = near.take_while(|piece| piece.y < last);
    let mut parts = [false; 2];
    let mut is_sure = false;
    let mut largest: f32 = 0.0;
    for piece in near {
        let size = piece.size;
        for letter in &piece.letters {
            let text = letter_text(&sheet.text, letter);
            let up = piece.y - rule.at;
            let is_root = text.contains(ROOT)
                && (letter.x1 - rule.from).abs() < 1.6
                && (-1.5..size * 1.2).contains(&up);
            if is_root {
                return Some((letter.x0, rule.at + size * 0.5, 0.0));
            }
            let middle = (letter.x0 + letter.x1) / 2.0;
            // Both parts are small, and between the ends of the line.
            let is_own = piece.x0 > rule.from - 1.5 && piece.x1 < rule.to + 1.5;
            if !is_own || !(rule.from..rule.to).contains(&middle) || text.trim().is_empty() {
                continue;
            }
            if (-size..-size * 0.05).contains(&up) {
                parts[0] = true;
            } else if (size * 0.5..size * 1.5).contains(&up) {
                parts[1] = true;
            } else {
                continue;
            }
            largest = largest.max(size);
            let look = sheet.looks.get(usize::from(letter.look));
            is_sure |= look.is_some_and(|look| look.is_formula)
                || text.chars().all(|c| c.is_ascii_digit());
        }
    }
    (parts == [true; 2] && is_sure).then_some((rule.from, rule.at, largest * 1.2))
}

/// Roots and fractions in lines of text.
fn take_insets(sheet: &mut Sheet) {
    let mut spots: Vec<Spot> = Vec::new();
    sheet.pieces.sort_by(|a, b| a.y.total_cmp(&b.y));
    for (index, rule) in sheet.across.iter().enumerate() {
        if rule.to - rule.from > 150.0 {
            continue;
        }
        let Some((start, middle, least)) = root_or_fraction(sheet, rule) else {
            continue;
        };
        // The line of text around it.
        let from = sheet.pieces.partition_point(|p| p.y < rule.at - 20.0);
        let near = sheet.pieces[from..].iter();
        let near = near.take_while(|piece| piece.y < rule.at + 20.0);
        let text = near.filter(|piece| {
            let gap = (start - piece.x1).max(piece.x0 - rule.to);
            gap < piece.size * 1.5 && piece.size > least && piece.x1 - piece.x0 > piece.size * 1.5
        });
        let far = |piece: &Piece| (piece.y - piece.size * 0.25 - middle).abs();
        let Some(line) = text
            .min_by(|a, b| far(a).total_cmp(&far(b)))
            .filter(|line| far(line) < line.size * 0.6)
        else {
            continue;
        };
        let near = spots.iter_mut().find(|spot| {
            (spot.y - line.y).abs() < 0.3 && spot.x0 < rule.to + 0.5 && spot.x1 > start - 0.5
        });
        match near {
            Some(spot) => {
                (spot.x0, spot.x1) = (spot.x0.min(start), spot.x1.max(rule.to));
                spot.rules.push(index);
            }
            None => spots.push(Spot {
                y: line.y,
                size: line.size,
                x0: start,
                x1: rule.to,
                rules: vec![index],
            }),
        }
    }
    spots.extend(sums(sheet));
    spots.extend(nested(sheet));
    let spots = joined(spots);
    let mut gone = vec![false; sheet.across.len()];
    for spot in spots {
        if take_inset(sheet, &spot) {
            spot.rules.iter().for_each(|rule| gone[*rule] = true);
        }
    }
    let mut gone = gone.into_iter();
    sheet.across.retain(|_| !gone.next().unwrap_or(false));
}

/// Sums and the like in lines of text, with small letters above and below.
fn sums(sheet: &Sheet) -> Vec<Spot> {
    let mut out = Vec::new();
    for (index, piece) in sheet.pieces.iter().enumerate() {
        let tall = |letter: &&Letter| {
            let look = sheet.looks.get(usize::from(letter.look));
            let is_formula = look.is_some_and(|look| look.is_formula);
            is_formula && letter_text(&sheet.text, letter).contains(|c| TALL.contains(c))
        };
        let Some(sign) = piece.letters.iter().find(tall) else {
            continue;
        };
        let from = sheet
            .pieces
            .partition_point(|p| p.y < piece.y - piece.size * 1.5);
        let near = sheet.pieces[from..].iter().enumerate();
        let near = near.map(|(at, other)| (at + from, other));
        let near: Vec<&Piece> = near
            .take_while(|other| other.1.y < piece.y + piece.size * 2.0)
            .filter(|other| other.0 != index)
            .map(|other| other.1)
            .collect();
        // It stands on the line or hangs from its top.
        let far = |line: &Piece| {
            let down = line.y - piece.y;
            down.abs().min((down - piece.size * 0.8).abs())
        };
        let text = near.iter().filter(|line| {
            let gap = (sign.x0 - line.x1).max(line.x0 - sign.x1);
            gap < line.size * 3.0 && line.x1 - line.x0 > line.size * 2.0
        });
        let Some(line) = text
            .min_by(|a, b| far(a).total_cmp(&far(b)))
            .filter(|line| far(line) < line.size * 0.4)
        else {
            continue;
        };
        let mut end = sign.x1;
        let mut sides = [false; 2];
        loop {
            let next = near.iter().find(|small| {
                small.size < line.size * 0.85
                    && (small.y - line.y).abs() < line.size * 0.72
                    && small.x0 > sign.x0 - line.size
                    && small.x0 < end + 1.5
                    && small.x1 > end
            });
            let Some(next) = next else { break };
            end = next.x1;
        }
        for small in near.iter().filter(|small| small.size < line.size * 0.85) {
            if small.x0 > sign.x0 - line.size && small.x1 <= end + 0.1 {
                sides[usize::from(small.y > line.y)] = true;
            }
        }
        if sides == [true; 2] {
            out.push(Spot {
                y: line.y,
                size: line.size,
                x0: sign.x0,
                x1: end,
                rules: Vec::new(),
            });
        }
    }
    out
}

/// Exponents and indices that have indices of their own. Text has only one
/// step up or down.
fn nested(sheet: &Sheet) -> Vec<Spot> {
    let mut out: Vec<Spot> = Vec::new();
    let gap = |a: &Piece, b: &Piece| (a.x0 - b.x1).max(b.x0 - a.x1);
    for small in &sheet.pieces {
        let from = sheet
            .pieces
            .partition_point(|p| p.y < small.y - small.size * 3.0);
        let near = sheet.pieces[from..].iter();
        let near: Vec<&Piece> = near
            .take_while(|other| other.y < small.y + small.size * 3.0)
            .collect();
        // What it stands at, and the line that this stands at.
        let step = |own: &Piece, larger: &Piece| {
            let off = (larger.y - own.y).abs();
            own.size < larger.size * 0.85
                && (larger.size * 0.04..larger.size * 0.6).contains(&off)
                && gap(own, larger) < 1.5
        };
        // Sums and roots stand off the line themselves.
        let is_plain = |own: &Piece| {
            let mut texts = own.letters.iter().map(|l| letter_text(&sheet.text, l));
            !texts.any(|text| text.contains(|c| c == ROOT || TALL.contains(c)))
        };
        let holds = |middle: &Piece, line: &Piece| step(middle, line) && is_plain(line);
        let middle = near
            .iter()
            .find(|middle| step(small, middle) && near.iter().any(|line| holds(middle, line)));
        let Some(middle) = middle else { continue };
        let Some(line) = near.iter().find(|line| holds(middle, line)) else {
            continue;
        };
        let (mut start, mut end) = (small.x0.min(middle.x0), small.x1.max(middle.x1));
        let is_known =
            |spot: &Spot| (spot.y - line.y).abs() < 0.3 && spot.x0 <= start && spot.x1 >= end - 0.1;
        if out.iter().any(is_known) {
            continue;
        }
        loop {
            let next = near.iter().find(|other| {
                other.size < line.size * 0.85
                    && (other.y - line.y).abs() < line.size * 0.72
                    && other.x0 < end + 1.5
                    && other.x1 > start - 1.5
                    && (other.x0 < start || other.x1 > end)
            });
            let Some(next) = next else { break };
            (start, end) = (start.min(next.x0), end.max(next.x1));
        }
        // The letter that has them.
        let on_line = near.iter().filter(|own| (own.y - line.y).abs() < 0.3);
        let letters = on_line.flat_map(|own| &own.letters);
        let base = letters.filter(|letter| {
            (letter.x1 - start).abs() < 2.0 && !sheet.is_space(letter) && letter.x0 < start
        });
        let start = base.map(|letter| letter.x0).fold(start, f32::min);
        out.push(Spot {
            y: line.y,
            size: line.size,
            x0: start,
            x1: end,
            rules: Vec::new(),
        });
    }
    out
}

/// Makes one of the places that touch.
fn joined(mut spots: Vec<Spot>) -> Vec<Spot> {
    spots.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x0.total_cmp(&b.x0)));
    let mut out: Vec<Spot> = Vec::with_capacity(spots.len());
    for spot in spots {
        let known = out.iter_mut().rev().find(|known| {
            (known.y - spot.y).abs() < 0.3 && known.x0 < spot.x1 + 0.3 && known.x1 > spot.x0 - 0.3
        });
        match known {
            Some(known) => {
                (known.x0, known.x1) = (known.x0.min(spot.x0), known.x1.max(spot.x1));
                known.rules.extend(spot.rules);
            }
            None => out.push(spot),
        }
    }
    out
}

fn take_inset(sheet: &mut Sheet, spot: &Spot) -> bool {
    let is_in = |piece: &Piece, letter: &Letter| {
        let middle = (letter.x0 + letter.x1) / 2.0;
        let text = letter_text(&sheet.text, letter);
        let is_tall = text.contains(|c| c == ROOT || TALL.contains(c));
        let up = if is_tall { 1.05 } else { 0.72 };
        (spot.x0 - 0.3..spot.x1 + 0.3).contains(&middle)
            && (-spot.size * up..spot.size * 0.72).contains(&(piece.y - spot.y))
    };
    // What is in it, from left to right.
    let mut own: Vec<(f32, char, bool)> = Vec::new();
    let mut area: Option<Area> = None;
    let mut first: Option<Piece> = None;
    for piece in &sheet.pieces {
        for letter in piece.letters.iter().filter(|letter| is_in(piece, letter)) {
            let text = letter_text(&sheet.text, letter);
            let look = sheet.looks.get(usize::from(letter.look));
            let is_formula = look.is_some_and(|look| look.is_formula);
            own.extend(text.chars().map(|c| (letter.x0, c, is_formula)));
            // A root hangs from its place in some fonts and stands on it in
            // others.
            let is_tall = text.contains(|c| c == ROOT || TALL.contains(c));
            let below = if is_tall { 0.9 } else { 0.23 };
            let ink = Area {
                x0: letter.x0,
                y0: piece.y - piece.size * 0.74,
                x1: letter.x1,
                y1: piece.y + piece.size * below,
            };
            area = Some(area.map_or(ink, |area| area.join(&ink)));
        }
        let is_line = (piece.y - spot.y).abs() < 0.3 && piece.size > spot.size * 0.8;
        if is_line && first.is_none() {
            first = Some(piece.clone());
        }
    }
    let (Some(mut area), Some(line)) = (area, first) else {
        return false;
    };
    own.sort_by(|a, b| a.0.total_cmp(&b.0));
    let letters: Vec<(char, bool)> = own.iter().map(|own| (own.1, own.2)).collect();
    // Names as small as an index are no words of the text.
    let is_large = |piece: &&Piece| piece.size > spot.size * 0.85;
    let large = sheet.pieces.iter().filter(is_large).map(|piece| {
        let own = piece.letters.iter().filter(|letter| is_in(piece, letter));
        let chars = own.flat_map(|letter| {
            let look = sheet.looks.get(usize::from(letter.look));
            let is_formula = look.is_some_and(|look| look.is_formula);
            letter_text(&sheet.text, letter)
                .chars()
                .map(move |c| (c, is_formula))
        });
        words(&chars.collect::<Vec<_>>())
    });
    if letters.len() > 40 || large.sum::<usize>() > 0 {
        return false;
    }
    let mut out = Vec::with_capacity(sheet.pieces.len() + 2);
    for piece in &sheet.pieces {
        let letters = piece.letters.iter();
        if !letters.clone().any(|letter| is_in(piece, letter)) {
            out.push(piece.clone());
            continue;
        }
        for part in piece
            .letters
            .chunk_by(|a, b| is_in(piece, a) == is_in(piece, b))
        {
            let is_blank = |letter: &&Letter| sheet.is_space(letter);
            let mut shown = part.iter().filter(|letter| !is_blank(letter));
            if is_in(piece, &part[0]) || shown.next().is_none() {
                continue;
            }
            let shown = part.iter().filter(|letter| !is_blank(letter));
            let ends = shown.fold((f32::MAX, f32::MIN), |ends, letter| {
                (ends.0.min(letter.x0), ends.1.max(letter.x1))
            });
            out.push(Piece {
                letters: part.to_vec(),
                x0: ends.0,
                x1: ends.1,
                ..piece.clone()
            });
        }
    }
    (area.x0, area.x1) = (area.x0.min(spot.x0), area.x1.max(spot.x1));
    for rule in spot.rules.iter().filter_map(|at| sheet.across.get(*at)) {
        area = area.join(&rule_area(rule));
    }
    let limit = Area {
        x0: area.x0,
        x1: area.x1 + 0.4,
        ..limit(&area, out.iter())
    };
    let from = sheet.text.len() as u32;
    sheet.text.push(ed_model::doc::OBJECT);
    let inset = Inset {
        number: sheet.formulas.len() as u32,
        ..Inset::default()
    };
    let look = line.letters.first().map_or(0, |letter| letter.look);
    out.push(Piece {
        letters: vec![Letter {
            text: from..sheet.text.len() as u32,
            x0: area.x0,
            x1: area.x1,
            look,
            extras: Extras {
                inset: Some(inset),
                ..Extras::default()
            },
        }],
        x0: area.x0,
        x1: area.x1,
        y: spot.y,
        size: spot.size,
        ..line
    });
    out.sort_by(|a, b| a.y.total_cmp(&b.y));
    sheet.pieces = out;
    sheet.formulas.push(Formula {
        area: within(area, &limit),
        limit,
        text: letters.iter().map(|own| own.0).collect(),
        is_inset: true,
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::Look;

    /// Text at a place: `is_formula` as in fonts for formulas.
    fn put(sheet: &mut Sheet, (x, y): (f32, f32), size: f32, is_formula: bool, text: &str) {
        let look = Look {
            family: "Times New Roman".into(),
            size,
            bold: false,
            italic: false,
            color: 0,
            is_formula,
            is_other: false,
        };
        let known = sheet.looks.iter().position(|own| *own == look);
        let look = known.unwrap_or_else(|| {
            sheet.looks.push(look);
            sheet.looks.len() - 1
        });
        let mut letters = Vec::new();
        let mut at = x;
        for c in text.chars() {
            let from = sheet.text.len() as u32;
            sheet.text.push(c);
            letters.push(Letter {
                text: from..sheet.text.len() as u32,
                x0: at,
                x1: at + size * 0.5,
                look: look as u16,
                extras: Extras::default(),
            });
            at += size * 0.5;
        }
        sheet.pieces.push(Piece {
            letters,
            x0: x,
            x1: at,
            y,
            size,
            mark: None,
            is_artifact: false,
            drawn: 0.0,
            turn: 0,
        });
    }

    fn rule(at: f32, from: f32, to: f32) -> Rule {
        Rule {
            at,
            from,
            to,
            width: 0.4,
            color: 0,
        }
    }

    fn page() -> Sheet {
        Sheet {
            width: 612.0,
            height: 792.0,
            ..Sheet::default()
        }
    }

    const LINE: &str =
        "The two most commonly used functions are additive attention and dot products too";

    #[test]
    fn a_formula_of_several_rows_is_one_picture() {
        let mut sheet = page();
        put(&mut sheet, (108.0, 448.0), 10.0, false, LINE);
        // Attention(Q) = QK^T over the root of d, as LaTeX places it.
        put(&mut sheet, (220.0, 480.8), 10.0, false, "Attention(");
        put(&mut sheet, (270.0, 480.8), 10.0, true, "Q)=");
        put(&mut sheet, (300.0, 474.0), 10.0, true, "QK");
        put(&mut sheet, (310.0, 470.4), 7.0, true, "T");
        put(&mut sheet, (300.0, 480.5), 10.0, true, "√");
        put(&mut sheet, (305.0, 488.2), 10.0, true, "d");
        put(&mut sheet, (493.0, 480.8), 10.0, false, "(1)");
        put(&mut sheet, (108.0, 507.0), 10.0, false, LINE);
        sheet.across = vec![rule(478.3, 299.0, 314.0), rule(480.3, 305.0, 311.0)];
        take(&mut sheet);
        assert_eq!(sheet.formulas.len(), 1);
        let own = &sheet.formulas[0];
        assert!(!own.is_inset);
        assert!(own.area.y0 < 466.0 && own.area.y1 > 489.0, "{:?}", own.area);
        assert!(own.limit.y0 > 449.0 && own.limit.y1 < 500.0);
        assert!(own.area.x0 <= 220.0 && own.area.x1 >= 508.0);
        // Only the two lines of text are left.
        assert_eq!(sheet.pieces.len(), 2);
        assert!(sheet.across.is_empty());
    }

    #[test]
    fn a_root_in_a_line_stands_in_the_line() {
        let mut sheet = page();
        put(&mut sheet, (108.0, 388.2), 10.0, false, LINE);
        put(&mut sheet, (108.0, 399.2), 10.0, false, "divide each by");
        put(&mut sheet, (181.0, 391.4), 10.0, true, "√");
        put(&mut sheet, (186.0, 399.2), 10.0, true, "d");
        put(&mut sheet, (191.0, 400.6), 7.0, true, "k");
        put(
            &mut sheet,
            (195.0, 399.2),
            10.0,
            false,
            ", and go on with it",
        );
        put(&mut sheet, (108.0, 410.1), 10.0, false, LINE);
        sheet.across = vec![rule(391.2, 186.0, 194.8)];
        take(&mut sheet);
        assert_eq!(sheet.formulas.len(), 1);
        assert!(sheet.formulas[0].is_inset);
        assert_eq!(sheet.formulas[0].text, "√dk");
        let line = sheet.pieces.iter().filter(|piece| piece.y == 399.2);
        assert_eq!(line.count(), 3);
        assert_eq!(sheet.pieces.len(), 5);
        let count = sheet.text.matches(ed_model::doc::OBJECT).count();
        assert_eq!(count, 1);
    }

    #[test]
    fn a_small_fraction_stands_in_the_line() {
        let mut sheet = page();
        put(&mut sheet, (108.0, 518.0), 10.0, false, LINE);
        put(&mut sheet, (108.0, 528.9), 10.0, false, "of");
        put(&mut sheet, (124.0, 525.0), 7.0, false, "1");
        put(&mut sheet, (124.0, 533.1), 7.0, true, "d");
        put(
            &mut sheet,
            (131.0, 528.9),
            10.0,
            false,
            ". Additive attention computes it",
        );
        sheet.across = vec![rule(526.4, 121.0, 130.0)];
        take(&mut sheet);
        assert_eq!(sheet.formulas.len(), 1);
        assert_eq!(sheet.formulas[0].text.len(), 2);
        assert!(sheet.pieces.iter().all(|piece| piece.size == 10.0));
    }

    #[test]
    fn a_sum_in_a_line_keeps_its_ends() {
        let mut sheet = page();
        put(&mut sheet, (120.0, 700.0), 9.0, false, "Then their product");
        // Its sign hangs from the top of the line, as in LaTeX.
        put(&mut sheet, (210.0, 693.0), 9.0, true, "∑");
        put(&mut sheet, (215.0, 695.5), 6.0, true, "d");
        put(&mut sheet, (218.0, 696.5), 5.0, true, "k");
        put(&mut sheet, (215.0, 702.5), 6.0, true, "i=1");
        put(&mut sheet, (226.0, 700.0), 9.0, true, "q");
        put(
            &mut sheet,
            (231.0, 700.0),
            9.0,
            false,
            "has mean 0 and more",
        );
        take(&mut sheet);
        assert_eq!(sheet.formulas.len(), 1);
        assert!(sheet.formulas[0].is_inset);
        assert!(sheet.pieces.iter().all(|piece| piece.y == 700.0));
        assert_eq!(sheet.pieces.len(), 4);
    }

    #[test]
    fn exponents_with_indices_are_pictures() {
        let mut sheet = page();
        put(
            &mut sheet,
            (108.0, 300.0),
            10.0,
            false,
            "The matrices are in",
        );
        put(&mut sheet, (208.0, 300.0), 10.0, true, "R");
        // d with "model" below it, times d with k below it, above the line.
        put(&mut sheet, (213.0, 296.4), 7.0, true, "d");
        put(&mut sheet, (216.5, 297.5), 5.0, false, "model");
        put(&mut sheet, (229.0, 296.4), 7.0, true, "×d");
        put(&mut sheet, (236.0, 297.5), 5.0, true, "k");
        put(&mut sheet, (240.0, 300.0), 10.0, false, "and no others");
        // One step is text as before.
        put(&mut sheet, (108.0, 312.0), 10.0, false, "of size d");
        put(&mut sheet, (153.0, 313.5), 7.0, true, "k");
        take(&mut sheet);
        assert_eq!(sheet.formulas.len(), 1);
        assert_eq!(sheet.formulas[0].text, "Rdmodel×dk");
        assert!(sheet.formulas[0].is_inset);
        assert_eq!(sheet.pieces.len(), 5);
    }

    #[test]
    fn a_root_over_a_name_is_a_picture() {
        let mut sheet = page();
        put(&mut sheet, (108.0, 300.0), 10.0, false, "those weights by");
        put(&mut sheet, (190.0, 292.2), 10.0, true, "√");
        put(&mut sheet, (195.0, 300.0), 10.0, true, "d");
        put(&mut sheet, (200.0, 301.5), 7.0, false, "model");
        put(&mut sheet, (218.0, 300.0), 10.0, false, ".");
        sheet.across = vec![rule(292.0, 195.0, 217.8)];
        take(&mut sheet);
        assert_eq!(sheet.formulas.len(), 1);
        assert_eq!(sheet.formulas[0].text, "√dmodel");
        assert_eq!(sheet.pieces.len(), 3);
    }

    #[test]
    fn a_line_of_text_with_a_formula_stays_text() {
        let mut sheet = page();
        put(&mut sheet, (108.0, 100.0), 10.0, false, LINE);
        put(&mut sheet, (108.0, 112.0), 10.0, true, "F=H-x");
        // The words have only room between them.
        for (at, word) in ["The", "original", "function", "thus", "becomes"]
            .into_iter()
            .enumerate()
        {
            put(
                &mut sheet,
                (140.0 + at as f32 * 43.0, 112.0),
                10.0,
                false,
                word,
            );
        }
        put(&mut sheet, (108.0, 124.0), 10.0, false, LINE);
        take(&mut sheet);
        assert!(sheet.formulas.is_empty(), "{:?}", sheet.formulas);
    }

    #[test]
    fn rows_of_tables_and_ends_of_paragraphs_stay_text() {
        let mut sheet = page();
        put(&mut sheet, (108.0, 100.0), 10.0, false, LINE);
        // The last line of a paragraph starts where the others do.
        put(&mut sheet, (108.0, 112.0), 10.0, true, "d=512");
        for y in [140.0, 152.0, 164.0] {
            put(&mut sheet, (120.0, y), 10.0, false, "Recurrent");
            put(&mut sheet, (220.0, y), 10.0, true, "O(n×d)");
            put(&mut sheet, (320.0, y), 10.0, true, "O(n)");
        }
        // A word with a line under it is no fraction.
        put(&mut sheet, (108.0, 190.0), 10.0, false, "under");
        put(&mut sheet, (108.0, 201.0), 10.0, false, "12");
        sheet.across = vec![rule(191.5, 108.0, 133.0)];
        let count = sheet.pieces.len();
        take(&mut sheet);
        assert!(sheet.formulas.is_empty(), "{:?}", sheet.formulas);
        assert_eq!(sheet.pieces.len(), count);
        assert_eq!(sheet.across.len(), 1);
    }
}
