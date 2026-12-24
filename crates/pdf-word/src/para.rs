//! Lines of text as paragraphs.

use std::collections::HashMap;

use crate::layout::{Chunk, Line};
use crate::lists::{self, Label, Mark};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
    Justify,
}

/// A paragraph with the places of its lines.
#[derive(Clone, Debug)]
pub struct Para {
    pub lines: Vec<Line>,
    pub align: Align,
    /// Two lines that end alike: justified if others are.
    pub may_justify: bool,
    /// The indents of all lines but the first, and how much further in the
    /// first one starts, in points.
    pub left: f32,
    pub first: f32,
    pub right: f32,
    /// From line to line.
    pub pitch: Option<f32>,
    /// The last line is so long that the paragraph may go on elsewhere.
    pub is_full: bool,
    pub label: Option<Label>,
}

/// The usual distance of lines by the size of the text, in half points.
#[derive(Clone, Debug, Default)]
pub struct Pitches(HashMap<u32, f32>);

fn half_points(size: f32) -> u32 {
    (size * 2.0).round().clamp(0.0, 10_000.0) as u32
}

impl Pitches {
    /// Counts the distances between lines below one another.
    pub fn of<'a>(groups: impl Iterator<Item = &'a [Line]>) -> Self {
        let mut counts: HashMap<u32, HashMap<i32, usize>> = HashMap::new();
        for lines in groups {
            for pair in lines.windows(2) {
                let distance = pair[1].y - pair[0].y;
                let size = pair[1].size;
                if (size - pair[0].size).abs() < 0.3 && (0.9..2.7).contains(&(distance / size)) {
                    let counts = counts.entry(half_points(size)).or_default();
                    *counts.entry((distance * 2.0).round() as i32).or_default() += 1;
                }
            }
        }
        let usual = counts.into_iter().map(|(size, counts)| {
            // The smallest that is not rare: others have space added.
            let most = counts.values().copied().max().unwrap_or(0);
            let often = counts.iter().filter(|(_, count)| **count * 5 >= most);
            let least = often.map(|(distance, _)| *distance).min().unwrap_or(0);
            (size, least as f32 / 2.0)
        });
        Self(usual.collect())
    }

    fn get(&self, size: f32) -> f32 {
        let known = self.0.get(&half_points(size)).copied();
        known.unwrap_or(size * 1.25)
    }
}

/// Makes paragraphs of lines in one column between `left` and `right`.
pub fn paragraphs(lines: Vec<Line>, sides: (f32, f32), pitches: &Pitches) -> Vec<Para> {
    let mut out = Vec::new();
    let mut starts = vec![0];
    let mut start = 0;
    let mut edge = right_edge(&lines, sides);
    let mut last_label = None;
    for index in 1..lines.len() {
        if index == start + 1 {
            last_label = lists::label(&lines[start].text());
        }
        if !goes_on(&lines, start, index, (sides.0, edge), pitches, &last_label) {
            starts.push(index);
            start = index;
            edge = right_edge(&lines[index..], sides);
        }
    }
    let mut lines = lines.into_iter();
    starts.push(lines.len());
    for pair in starts.windows(2) {
        let own: Vec<Line> = lines.by_ref().take(pair[1] - pair[0]).collect();
        if !own.is_empty() {
            out.push(paragraph(own, sides));
        }
    }
    end_alike(&mut out, sides);
    out
}

/// Lines below one another that end at one place but start anywhere are at
/// the right, though not at the side of the column.
fn end_alike(paras: &mut [Para], (left, right): (f32, f32)) {
    let is_loose = |para: &Para| {
        let line = &para.lines[0];
        para.lines.len() == 1
            && para.label.is_none()
            && matches!(para.align, Align::Left | Align::Right)
            && line.x0 > left + (right - left) * 0.25
            && !has_gap(line)
    };
    let same_end = |a: &Para, b: &Para| {
        is_loose(a) && is_loose(b) && (a.lines[0].x1 - b.lines[0].x1).abs() < 0.8
    };
    for group in paras.chunk_by_mut(same_end) {
        let starts = group.iter().map(|para| para.lines[0].x0);
        let (least, most) = (
            starts.clone().fold(f32::MAX, f32::min),
            starts.fold(f32::MIN, f32::max),
        );
        if group.len() < 2 || most - least < 3.0 {
            continue;
        }
        for para in group {
            para.align = Align::Right;
            (para.left, para.first) = (0.0, 0.0);
            para.right = (right - para.lines[0].x1).max(0.0);
        }
    }
}

/// Whether a part of the line stands apart, as behind a tab or dots.
fn has_gap(line: &Line) -> bool {
    let mut pairs = line.chunks.windows(2);
    pairs.any(|pair| pair[1].x0 - pair[0].x1 > line.size * 1.6)
        || line.chunks.iter().any(|chunk| {
            let mut runs = chunk.runs.iter();
            runs.any(|run| run.text.contains(".....") || run.text.contains("_____"))
        })
}

/// Where the lines of the paragraph that starts here have to end: before the
/// side of the column if words that had room there went to the next line.
fn right_edge(lines: &[Line], (left, right): (f32, f32)) -> f32 {
    let Some(second) = lines.get(1) else {
        return right;
    };
    let distance = second.y - lines[0].y;
    let mut count = 2;
    while let Some(line) = lines.get(count) {
        let same = (line.y - lines[count - 1].y - distance).abs() < 0.8
            && (line.x0 - second.x0).abs() < 1.0
            && count < 40;
        if !same {
            break;
        }
        count += 1;
    }
    let lines = &lines[..count];
    let edge = lines.iter().map(|line| line.x1).fold(f32::MIN, f32::max);
    // The words that did not fit say how far the edge may be at most.
    let ends = lines.windows(2).map(|pair| pair[0].x1 + needed(&pair[1]));
    let most = ends.fold(f32::MAX, f32::min);
    // Short lines that end long before the column does are each their own, as
    // in an address.
    let aside = lines[0].aside;
    let share = if count < 6 { 0.6 } else { 0.45 };
    let is_short = edge - aside < left + (right - aside - left) * share;
    if count < 3 || most > right - 2.0 || most < edge || is_short {
        return right;
    }
    // Mostly the text is as far from both sides.
    let first = lines.iter().map(|line| line.x0).fold(f32::MAX, f32::min);
    let even = right - (first - left);
    let nice = [36.0, 18.0, 28.35, 14.17].into_iter().find_map(|step| {
        let steps = ((right - most) / step).ceil();
        Some(right - steps * step).filter(|at| *at >= edge && *at <= most)
    });
    if even >= edge - 0.5 && even <= most && first > left + 2.0 {
        even
    } else {
        nice.unwrap_or(edge)
    }
}

/// The room that the first word of a line takes with a space before it.
fn needed(line: &Line) -> f32 {
    let word = line.chunks.first().map_or(0.0, |chunk| chunk.first_word);
    word + line.size * 0.2
}

fn is_centered(a: &Line, b: &Line) -> bool {
    let middle = |line: &Line| (line.x0 + line.x1) / 2.0;
    (middle(a) - middle(b)).abs() < 1.2 && (a.x0 - b.x0).abs() > 2.5
}

/// `Table 1: ...` and the like, which starts a text of its own.
fn is_caption(text: &str) -> bool {
    let mut words = text.split_whitespace();
    let is_name = matches!(words.next(), Some("Table" | "Figure" | "Fig."));
    let number = words.next().and_then(|word| word.strip_suffix([':', '.']));
    is_name
        && number.is_some_and(|number| {
            number.starts_with(|c: char| c.is_ascii_digit()) && number.len() < 6
        })
}

/// Whether it ends with a line to write on.
fn ends_open(line: &Line) -> bool {
    let last = line.chunks.last().and_then(|chunk| chunk.runs.last());
    last.is_some_and(|run| run.text.trim_end().ends_with("________"))
}

/// Whether dots lead to a number at its end, as in a table of contents.
fn ends_with_page(line: &Line) -> bool {
    let text = line.text();
    text.ends_with(char::is_numeric) && (text.contains(".....") || text.contains(". . . ."))
}

/// Whether line `index` belongs to the paragraph that starts at `start`.
fn goes_on(
    lines: &[Line],
    start: usize,
    index: usize,
    (left, right): (f32, f32),
    pitches: &Pitches,
    label: &Option<Label>,
) -> bool {
    let (above, line) = (&lines[index - 1], &lines[index]);
    if let (Some(a), Some(b)) = (above.mark(), line.mark()) {
        return a == b;
    }
    // Lines to write on are each their own.
    let is_open = [above, line].iter().any(|line| ends_open(line));
    if is_open || ends_with_page(above) || above.fill != line.fill {
        return false;
    }
    // Parts far from one another, as two addresses side by side, are lines
    // with tabs. The label of a list stands apart as well.
    let is_number = |line: &Line| line.chunks[0].text().chars().count() <= 3;
    let is_first = index == start + 1 && (label.is_some() || is_number(above));
    if has_gap(line) || has_gap(above) && !is_first {
        return false;
    }
    let next = lines.get(index + 1);
    let distance = line.y - above.y;
    let size = line.size.max(above.size);
    if (line.size - above.size).abs() > size * 0.12 || !(0.5..=2.8).contains(&(distance / size)) {
        return false;
    }
    // The distance of the lines.
    if index - start >= 2 {
        let before = above.y - lines[index - 2].y;
        if (distance - before).abs() > before * 0.12 + 0.4 {
            return false;
        }
    } else if distance > pitches.get(line.size) * 1.15 + 0.4 {
        // Widely spaced lines go on in the same steps.
        let same = |next: &Line| (next.y - line.y - distance).abs() < distance * 0.05;
        if !next.is_some_and(same) {
            return false;
        }
    }
    // Whether the first word had room on the line above.
    let centered = is_centered(above, line) && above.x0 > left + 2.0;
    let at_right = (above.x1 - line.x1).abs() < 1.0
        && (above.x0 - line.x0).abs() > 3.0
        && (above.x1 - right).abs() < 2.0
        && above.x0 > left + 30.0
        && line.x0 > left + 2.0;
    let room = if centered {
        right - left - (above.x1 - above.x0)
    } else if at_right {
        above.x0 - left
    } else {
        right - above.x1
    };
    if needed(line) < room - 1.0 {
        return false;
    }
    // A label of the list that the paragraph is in.
    if let Some(own) = lists::label(&line.text()) {
        let follows = match (&own.mark, label.as_ref().map(|label| &label.mark)) {
            (Mark::Bullet(own), Some(Mark::Bullet(before))) => own == before,
            (Mark::Bullet(own), _) => !"-–—*·".contains(*own),
            (Mark::Number { values: own, .. }, Some(Mark::Number { values, .. })) => {
                let is_next = |value: &(_, u32)| {
                    let mut before = values.iter();
                    before.any(|before| before.0 == value.0 && before.1 + 1 == value.1)
                };
                own.iter().any(is_next)
            }
            (Mark::Number { values, .. }, _) => values.iter().any(|value| value.1 == 1),
        };
        if follows && (line.x0 - above.x0).abs() + distance > 0.0 {
            return false;
        }
    }
    if centered || at_right {
        return true;
    }
    if index - start >= 2 {
        return (line.x0 - above.x0).abs() < 1.5;
    }
    // The second line may start further out or, below a label, further in.
    let inwards = line.x0 - above.x0;
    if inwards <= 1.5 {
        return inwards > -120.0;
    }
    if label.is_some() {
        return inwards < 80.0;
    }
    inwards < 120.0 && next.is_some_and(|next| (next.x0 - line.x0).abs() < 1.0)
}

fn paragraph(mut lines: Vec<Line>, (left, right): (f32, f32)) -> Para {
    let label = lists::label(&lines[0].text());
    let first = lines[0].x0;
    // The text of a list starts behind the label.
    let behind = label.as_ref().and_then(|_| {
        let chunks = &lines[0].chunks;
        let second = chunks[0].second_word;
        second.or_else(|| chunks.get(1).map(|chunk| chunk.x0))
    });
    let count = lines.len();
    let body = lines.get(1).map(|line| line.x0);
    let body = body.or(behind).unwrap_or(first);
    let ends: Vec<f32> = lines[..count - 1].iter().map(|line| line.x1).collect();
    let edge = ends.iter().copied().fold(f32::MIN, f32::max);
    // The last letters of a line may be narrower or wider than they are drawn.
    let far = if (edge - right).abs() < 1.5 { 1.3 } else { 0.7 };
    let near = ends.iter().filter(|end| (**end - edge).abs() < far).count();
    // Signs at the end of a line may stand a little further out.
    let same_ends = near == ends.len() || near >= 4 && near * 5 >= ends.len() * 4;
    let same_starts = lines[1..].iter().all(|line| (line.x0 - body).abs() < 1.5);
    let middle = |line: &Line| (line.x0 + line.x1) / 2.0;
    let center = (left + right) / 2.0;
    let last = &lines[count - 1];

    let mut may_justify = false;
    let align = if count == 1 {
        if first < left + 6.0 || label.is_some() || has_gap(last) {
            Align::Left
        } else if (middle(last) - center).abs() < 2.0 {
            Align::Center
        } else if (last.x1 - right).abs() < 2.0 {
            Align::Right
        } else {
            Align::Left
        }
    } else if lines
        .windows(2)
        .all(|pair| (middle(&pair[0]) - middle(&pair[1])).abs() < 1.2)
        && lines
            .windows(2)
            .any(|pair| (pair[0].x0 - pair[1].x0).abs() > 2.5)
    {
        Align::Center
    } else if (!same_starts || count == 2 && (first - body).abs() > 3.0)
        && same_ends
        && (last.x1 - edge).abs() < 1.2
        && label.is_none()
        && first > left + 6.0
        && lines[1..].iter().all(|line| line.x0 > left + 3.0)
    {
        Align::Right
    } else if same_ends && count >= 3 {
        Align::Justify
    } else {
        may_justify = same_ends && (edge - right).abs() < 1.5;
        Align::Left
    };

    let is_indented = matches!(align, Align::Left | Align::Justify);
    let mut from_right = 0.0;
    if is_indented && count >= 3 {
        let own = right_edge(&lines, (left, right));
        if own < right {
            from_right = right - own;
        }
    }
    let room = match align {
        Align::Center => right - left - (last.x1 - last.x0),
        Align::Right => last.x0 - left,
        _ => right - from_right - last.x1,
    };
    // A box or dots a little off their line are none of their own.
    let steps = lines.windows(2);
    let steps = steps.filter(|pair| pair[1].y - pair[0].y > pair[1].size * 0.5);
    let steps = steps.count();
    let pitch = (steps > 0).then(|| (last.y - lines[0].y) / steps as f32);
    let is_full = room < last.size * 4.5;
    for line in &mut lines {
        line.chunks.retain(|chunk| !chunk.runs.is_empty());
    }
    Para {
        align,
        may_justify,
        left: if is_indented { body - left } else { 0.0 },
        first: if is_indented { first - body } else { 0.0 },
        right: from_right,
        pitch,
        is_full,
        label,
        lines,
    }
}

impl Para {
    /// Goes on with the lines at the top of the next column or page.
    pub fn add(&mut self, next: Para) {
        let is_first = self.lines.len() == 1;
        if is_first && next.lines.len() > 1 {
            // Only now does it show where its lines start.
            self.first += self.left - next.left;
            self.left = next.left;
            self.right = next.right;
        }
        if next.lines.len() > self.lines.len() {
            self.align = next.align;
            self.may_justify = next.may_justify;
        }
        self.pitch = self.pitch.or(next.pitch);
        self.is_full = next.is_full;
        self.lines.extend(next.lines);
    }

    /// Its number in the structure of the file.
    /// Whether the line above ends though the next word had much room there,
    /// in what the file says is one paragraph.
    pub fn is_broken(&self, above: &Line, line: &Line, (left, right): (f32, f32)) -> bool {
        let is_free = self.label.is_none() && self.lines.iter().all(|line| line.floats.is_empty());
        let is_one = above.mark().is_some() && above.mark() == line.mark();
        // Lines in the next column are measured from another place.
        let is_here = [above, line]
            .iter()
            .all(|line| line.x0 > left - 2.0 && line.x1 < right + 2.0);
        let width = right - self.right - left;
        let used = if self.align == Align::Center {
            above.x1 - above.x0
        } else {
            above.x1 - left
        };
        let rest = width - used - needed(line);
        is_free
            && is_one
            && is_here
            && !has_gap(above)
            && rest > (width * 0.15).max(line.size * 3.0)
    }

    pub fn mark(&self) -> Option<i64> {
        self.lines.iter().find_map(Line::mark)
    }

    pub fn chunks(&self) -> impl Iterator<Item = &Chunk> {
        self.lines.iter().flat_map(|line| &line.chunks)
    }

    pub fn text(&self) -> String {
        let lines: Vec<String> = self.lines.iter().map(Line::text).collect();
        lines.join(" ")
    }

    /// Whether `next`, at the top of the next column or page, goes on with
    /// this paragraph.
    pub fn goes_on_with(&self, next: &Para) -> bool {
        let (last, first) = (&self.lines[self.lines.len() - 1], &next.lines[0]);
        if let (Some(a), Some(b)) = (last.mark(), first.mark()) {
            return a == b;
        }
        if !self.is_full
            || (last.size - first.size).abs() > 0.3
            || next.label.is_some() && self.label.is_some()
            || matches!(
                next.label,
                Some(Label {
                    mark: Mark::Bullet(_),
                    ..
                })
            )
            || matches!((self.align, next.align), (Align::Center, a) | (a, Align::Center) if a != Align::Center)
        {
            return false;
        }
        // Lines of one paragraph start alike, whatever the column.
        let first_in = next.first;
        if next.lines.len() > 1 && first_in.abs() > 3.0 {
            return false;
        }
        if self.lines.len() > 1 && (self.left - next.left - next.first).abs() > 3.0 {
            return false;
        }
        let look = |line: &Line| {
            let run = line.chunks.last().and_then(|chunk| chunk.runs.last());
            run.map(|run| (run.look.family.clone(), run.look.bold))
        };
        let start = first.chunks.first().and_then(|chunk| chunk.runs.first());
        let same_look = look(last) == start.map(|run| (run.look.family.clone(), run.look.bold));
        let text = first.text();
        if is_caption(&text) {
            return false;
        }
        let starts_small = text.chars().next().is_some_and(char::is_lowercase);
        let before = last.text();
        let ends = before.trim_end_matches(['"', '”', '’', ')']);
        let is_end = ends.ends_with(['.', '!', '?', ':', '।', '॥']);
        starts_small || !is_end && same_look || is_end && same_look && self.lines.len() > 1
    }
}
