//! Which paragraphs are headings, and what the styles of the document are.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Arc;

use crate::flow::{Item, Placed};
use crate::fonts::measures;
use crate::lists::Mark;
use crate::page::Look;
use crate::para::{Align, Para};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Body,
    Title,
    /// Right below the title.
    Subtitle,
    /// From 1.
    Heading(u8),
    /// The text of footnotes and endnotes.
    Note,
}

/// What a style says, in points.
#[derive(Clone, Debug)]
pub struct Style {
    pub look: Look,
    /// The font of Devanagari and other complex scripts.
    pub complex: Arc<str>,
    /// The size of those scripts, which are often written larger.
    pub complex_size: f32,
    pub before: f32,
    pub after: f32,
    /// In 240ths of a line.
    pub spacing: u32,
    pub align: Align,
}

pub struct Styles {
    pub roles: Vec<Role>,
    pub of: HashMap<Role, Style>,
    /// Text that may be justified is.
    pub is_justified: bool,
}

/// A bookmark of the file or a heading that its structure names.
#[derive(Clone, Debug)]
pub struct Outline {
    pub depth: usize,
    /// As [`squeezed`] text.
    pub title: String,
}

/// The letters alone, for comparing texts.
pub fn squeezed(text: &str) -> String {
    let letters = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '\u{A0}');
    letters.flat_map(char::to_lowercase).collect()
}

/// Whether letters use the font for complex scripts.
pub fn is_complex(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{109F}' | '\u{1780}'..='\u{17FF}' | '\u{A8E0}'..='\u{A8FF}'
        | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFE}')
}

/// The most common one; the first of several.
pub struct Counter<T>(HashMap<T, (usize, usize)>);

impl<T: Hash + Eq + Clone> Counter<T> {
    pub fn new() -> Self {
        Self(HashMap::new())
    }

    pub fn add(&mut self, value: T, times: usize) {
        let next = self.0.len();
        self.0.entry(value).or_insert((0, next)).0 += times;
    }

    pub fn most(&self) -> Option<T> {
        let best = self
            .0
            .iter()
            .max_by_key(|(_, (n, at))| (*n, usize::MAX - at));
        best.map(|(value, _)| value.clone())
    }
}

/// One look of letters that can be a key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    family: Arc<str>,
    half_points: i32,
    bold: bool,
    italic: bool,
    color: u32,
}

impl Key {
    fn of(look: &Look) -> Self {
        Self {
            family: look.family.clone(),
            half_points: (look.size * 2.0).round() as i32,
            bold: look.bold,
            italic: look.italic,
            color: look.color,
        }
    }

    fn look(&self) -> Look {
        Look {
            family: self.family.clone(),
            size: self.half_points as f32 / 2.0,
            bold: self.bold,
            italic: self.italic,
            color: self.color,
            is_formula: false,
            is_other: false,
        }
    }
}

/// The look of most letters, and their share.
fn main_look(para: &Para) -> Option<(Key, f32)> {
    let mut counter = Counter::new();
    let mut all = 0;
    let label = para.label.as_ref().map_or(0, |label| label.len);
    let mut skip = label;
    for run in para.chunks().flat_map(|chunk| &chunk.runs) {
        let text = &run.text;
        let from = (0..=text.len())
            .find(|at| *at >= skip.min(text.len()) && text.is_char_boundary(*at))
            .unwrap_or(0);
        skip = skip.saturating_sub(text.len());
        let count = text[from..].chars().filter(|c| c.is_alphanumeric()).count();
        counter.add(Key::of(&run.look), count);
        all += count;
    }
    let key = counter.most()?;
    let share = counter.0[&key].0 as f32 / all.max(1) as f32;
    (all > 0).then_some((key, share))
}

/// The usual sizes of plain and of complex letters, in half points.
#[derive(Clone, Copy)]
struct Sizes {
    plain: f32,
    complex: f32,
}

impl Sizes {
    /// The one that most letters of `text` have.
    fn of(self, text: &str) -> f32 {
        let letters = text.chars().filter(|c| c.is_alphabetic() || is_complex(*c));
        let (hard, easy): (Vec<char>, Vec<char>) = letters.partition(|c| is_complex(*c));
        if hard.len() > easy.len() {
            self.complex
        } else {
            self.plain
        }
    }
}

/// The share of letters that are larger than those of the text, or bold.
fn set_apart(para: &Para, sizes: Sizes, is_bold: bool) -> f32 {
    let (mut apart, mut all) = (0, 0);
    for run in para.chunks().flat_map(|chunk| &chunk.runs) {
        let count = run.text.chars().filter(|c| c.is_alphanumeric()).count();
        let is_larger = run.look.size * 2.0 >= sizes.of(&run.text) * 1.08;
        all += count;
        apart += if is_larger || run.look.bold && !is_bold {
            count
        } else {
            0
        };
    }
    apart as f32 / all.max(1) as f32
}

fn ends_sentence(text: &str) -> bool {
    text.trim_end().ends_with(['.', ',', ';', '।'])
}

/// The room between lines as Word counts it, in 240ths of a line.
fn spacing(para: &Para) -> Option<u32> {
    let pitch = para.pitch?;
    let height = para
        .chunks()
        .flat_map(|chunk| &chunk.runs)
        .skip(usize::from(para.label.is_some()))
        // A box to tick is higher than the letters of its line.
        .filter(|run| run.extras.rise == 0 && !matches!(run.text.trim(), "☐" | "☒"))
        .map(|run| measures(&run.look.family).0 * run.look.size)
        .fold(1.0, f32::max);
    let spacing = pitch / height * 240.0;
    let usual = [
        240.0, 252.0, 259.0, 264.0, 276.0, 278.0, 288.0, 300.0, 312.0, 336.0, 360.0, 480.0,
    ];
    let near = usual.into_iter().min_by(|a: &f32, b: &f32| {
        let far = |v: &f32| (v - spacing).abs();
        far(a).total_cmp(&far(b))
    });
    let near = near.filter(|near| (near - spacing).abs() < spacing * 0.006);
    Some(near.unwrap_or(spacing).round().clamp(120.0, 1440.0) as u32)
}

/// The spacing of the lines of a paragraph, and how much room it leaves
/// below each of them.
pub fn spacing_of(para: &Para, style: &Style) -> u32 {
    match spacing(para) {
        // What the measures cannot tell apart is what the style says.
        Some(own) if own.abs_diff(style.spacing) * 40 > style.spacing => own,
        _ => style.spacing,
    }
}

/// The room below the last line that its spacing adds, in points.
pub fn extra(para: &Para, spacing: u32) -> f32 {
    let last = &para.lines[para.lines.len() - 1];
    let runs = last.chunks.iter().flat_map(|chunk| &chunk.runs);
    let height = runs
        .map(|run| measures(&run.look.family).0 * run.look.size)
        .fold(0.0, f32::max);
    height * (spacing as f32 / 240.0 - 1.0)
}

fn para(placed: &Placed) -> Option<&Para> {
    match &placed.item {
        Item::Para(para) => Some(para),
        _ => None,
    }
}

impl Styles {
    /// Adds the style of notes with these paragraphs.
    pub fn add_note(&mut self, paras: &[Para]) {
        let mut keys = Counter::new();
        let mut spacings = Counter::new();
        for para in paras {
            keys.extend_with(main_look(para).map(|(key, _)| Key {
                bold: false,
                italic: false,
                ..key
            }));
            spacings.extend_with(spacing(para));
        }
        let body = &self.of[&Role::Body];
        let look = keys.most().map_or(body.look.clone(), |key: Key| key.look());
        let style = Style {
            complex: body.complex.clone(),
            complex_size: look.size,
            look,
            before: 0.0,
            after: 0.0,
            spacing: spacings.most().unwrap_or(240),
            align: Align::Left,
        };
        self.of.insert(Role::Note, style);
    }
}

/// `tagged` has the levels of headings by the numbers of their paragraphs.
pub fn styles(placed: &[Placed], outline: &[Outline], tagged: &HashMap<i64, u8>) -> Styles {
    // The look of the text.
    let mut looks = Counter::new();
    let mut complex = Counter::new();
    let mut latin = Counter::new();
    let (mut plain, mut all) = (0, 0);
    for run in placed
        .iter()
        .filter_map(para)
        .flat_map(Para::chunks)
        .flat_map(|c| &c.runs)
    {
        let count = run.text.chars().filter(|c| c.is_alphanumeric()).count();
        let key = Key {
            bold: false,
            italic: false,
            ..Key::of(&run.look)
        };
        looks.add(key, count);
        all += count;
        let hard = run.text.chars().filter(|c| is_complex(*c)).count();
        if hard > 0 {
            complex.add(
                (run.look.family.clone(), Key::of(&run.look).half_points),
                hard,
            );
        }
        let easy = run
            .text
            .chars()
            .filter(|c| c.is_alphabetic() && !is_complex(*c))
            .count();
        if easy > 0 {
            latin.add(
                (run.look.family.clone(), Key::of(&run.look).half_points),
                easy,
            );
            plain += easy;
        }
    }
    let body = looks.most().unwrap_or(Key {
        family: "Calibri".into(),
        half_points: 22,
        bold: false,
        italic: false,
        color: 0,
    });
    let usual_of = |counter: &Counter<(Arc<str>, i32)>| counter.most();
    let (family, plain_size) = usual_of(&latin).unwrap_or((body.family.clone(), body.half_points));
    // A few English words do not say how large the text is.
    let plain_size = if plain * 20 > all {
        plain_size
    } else {
        body.half_points
    };
    let (complex, complex_size) = usual_of(&complex).unwrap_or((family.clone(), plain_size));
    let sizes = Sizes {
        plain: plain_size as f32,
        complex: complex_size as f32,
    };

    // Paragraphs that look like headings, by their looks.
    let titles: HashMap<&str, usize> = outline
        .iter()
        .rev()
        .map(|entry| (entry.title.as_str(), entry.depth))
        .collect();
    let mut keys: Vec<Option<(Key, Option<usize>)>> = vec![None; placed.len()];
    for (index, own) in placed.iter().enumerate() {
        let Some(para) = para(own) else { continue };
        let Some((key, share)) = main_look(para) else {
            continue;
        };
        let text = para.text();
        let level = para.mark().and_then(|mark| tagged.get(&mark));
        let level = level.map(|level| usize::from(*level) - 1);
        let named = level.or_else(|| titles.get(squeezed(&text).as_str()).copied());
        let count = text.chars().count();
        let main: String = para
            .chunks()
            .flat_map(|chunk| &chunk.runs)
            .filter(|run| Key::of(&run.look) == key)
            .map(|run| run.text.as_str())
            .collect();
        let ratio = key.half_points as f32 / sizes.of(&main);
        // English and Devanagari in one heading have two fonts and sizes.
        let share = share.max(set_apart(para, sizes, body.bold));
        let has_link = para
            .chunks()
            .flat_map(|c| &c.runs)
            .any(|run| run.extras.link.is_some());
        let is_bullet = para
            .label
            .as_ref()
            .is_some_and(|l| matches!(l.mark, Mark::Bullet(_)));
        let is_other = ratio >= 1.08
            || ratio >= 0.95
                && (key.bold && !body.bold
                    || key.color != body.color && key.color != 0 && count < 100);
        let is_heading = is_other
            && share > 0.9
            && count <= 200
            && para.lines.len() <= if ratio > 1.3 { 4 } else { 2 }
            && !is_bullet
            && (!has_link || ratio >= 1.08)
            && (para.label.is_none() || ratio >= 1.08 || key.bold)
            && (!ends_sentence(&text) || ratio > 1.3)
            && para.align != Align::Justify
            && para.align != Align::Right
            && text.chars().any(char::is_alphabetic);
        // A file that names its headings names all of them, but no titles.
        let is_heading = is_heading && (para.mark().is_none() || ratio >= 1.5);
        if is_heading || named.is_some() && count <= 300 {
            keys[index] = Some((key, named));
        }
    }
    // Text that is all like this is no heading.
    let paras = placed.iter().filter_map(para).count();
    if keys.iter().flatten().count() * 3 > paras * 2
        && paras > 3
        && titles.is_empty()
        && tagged.is_empty()
    {
        keys.iter_mut().for_each(|key| {
            key.take_if(|key| key.0.half_points as f32 <= body.half_points as f32 * 1.2);
        });
    }

    let mut classes: Vec<(Key, Vec<usize>)> = Vec::new();
    for (index, key) in keys.iter().enumerate() {
        let Some((key, _)) = key else { continue };
        match classes.iter_mut().find(|class| class.0 == *key) {
            Some(class) => class.1.push(index),
            None => classes.push((key.clone(), vec![index])),
        }
    }
    classes.sort_by_key(|(key, _)| (-key.half_points, !key.bold, key.italic));
    let mut roles = vec![Role::Body; placed.len()];
    let mut of = HashMap::new();
    let first = keys.iter().position(Option::is_some);
    let has_names = keys.iter().flatten().any(|key| key.1.is_some());
    // The title is the largest text and stands first.
    if let Some((key, own)) = classes.first()
        && own.len() == 1
        && Some(own[0]) == first
        && placed[own[0]].page == 0
    {
        let depth = |index: usize| keys[index].as_ref().and_then(|key| key.1);
        // Word gives titles the level of a first heading.
        let shares = classes
            .iter()
            .skip(1)
            .any(|class| depth(class.1[0]) == depth(own[0]));
        let is_centered = para(&placed[own[0]]).is_some_and(|p| p.align == Align::Center);
        let ratio = key.half_points as f32 / body.half_points as f32;
        let is_named = depth(own[0]).is_some();
        if classes.len() > 1 && (is_centered && !is_named || has_names && !is_named)
            || ratio >= 1.9 && (!is_named || shares)
            || ratio >= 2.2
        {
            let title = own[0];
            roles[title] = Role::Title;
            classes.remove(0);
            // One of its kind right below it, larger than the text.
            let next = title + 1;
            let kind = classes.iter().position(|class| class.1 == [next]);
            // Headings are larger than what stands below a title.
            let kind = kind.filter(|kind| *kind > 0);
            let is_large = |key: &Key| key.half_points > body.half_points;
            if let Some(kind) = kind.filter(|kind| {
                is_large(&classes[*kind].0) && depth(next).is_none() && classes.len() > 1
            }) {
                roles[next] = Role::Subtitle;
                classes.remove(kind);
            }
        }
    }
    let mut last = 0;
    for (_, own) in &classes {
        let mut depths = Counter::new();
        for index in own {
            if let Some((_, Some(depth))) = &keys[*index] {
                depths.add(*depth, 1);
            }
        }
        let level = match depths.most() {
            Some(depth) => depth + 1,
            None if has_names => continue,
            None => last + 1,
        };
        last = level.min(9);
        for index in own {
            roles[*index] = Role::Heading(last as u8);
        }
    }

    // What the paragraphs of each kind have in common.
    let mut spacings: HashMap<Role, Counter<u32>> = HashMap::new();
    let (mut justified, mut ragged) = (0, 0);
    for (own, role) in placed.iter().zip(&roles) {
        let Some(para) = para(own) else { continue };
        if let Some(own) = spacing(para) {
            let counter = spacings.entry(*role).or_insert_with(Counter::new);
            counter.add(own, para.lines.len());
        }
        match para.align {
            Align::Justify => justified += para.lines.len(),
            Align::Left if para.lines.len() > 2 && !para.may_justify => ragged += para.lines.len(),
            _ => {}
        }
    }
    let usual = spacings
        .get(&Role::Body)
        .and_then(Counter::most)
        .unwrap_or(240);
    let mut befores: HashMap<Role, Counter<i32>> = HashMap::new();
    let mut afters: HashMap<Role, Counter<i32>> = HashMap::new();
    let half = |gap: f32| (gap * 2.0).round() as i32;
    // Single lines do not show their spacing, but the room below them does:
    // people choose whole numbers.
    let mut votes: HashMap<Role, i32> = HashMap::new();
    for index in 1..placed.len() {
        if let (Some(above), Some(gap)) = (para(&placed[index - 1]), placed[index].gap)
            && roles[index - 1] != Role::Body
            && above.lines.len() == 1
        {
            let is_whole = |gap: f32| gap > -0.4 && (gap / 2.0 - (gap / 2.0).round()).abs() < 0.1;
            let less = i32::from(is_whole(gap)) - i32::from(is_whole(gap - extra(above, usual)));
            *votes.entry(roles[index - 1]).or_default() += less;
        }
    }
    for (role, votes) in votes {
        if votes > 0 && !spacings.contains_key(&role) {
            spacings
                .entry(role)
                .or_insert_with(Counter::new)
                .add(240, 1);
        }
    }
    if let (Some(first), Some(gap)) = (placed.first(), placed.first().and_then(|own| own.gap))
        && roles[0] != Role::Body
        && para(first).is_some()
    {
        let counter = befores.entry(roles[0]).or_insert_with(Counter::new);
        counter.add(half(gap), 1);
    }
    let spacing_for = |role: Role| spacings.get(&role).and_then(Counter::most).unwrap_or(usual);
    for index in 1..placed.len() {
        let (Some(above), Some(_), Some(gap)) = (
            para(&placed[index - 1]),
            para(&placed[index]),
            placed[index].gap,
        ) else {
            continue;
        };
        let (a, b) = (roles[index - 1], roles[index]);
        let own = spacing(above).unwrap_or(spacing_for(a));
        let mut gap = gap - extra(above, own);
        if gap < -0.4 && above.lines.len() == 1 {
            gap += extra(above, own);
        }
        let gap = half(gap.max(0.0));
        if b == Role::Body {
            afters.entry(a).or_insert_with(Counter::new).add(gap, 1);
        } else {
            befores.entry(b).or_insert_with(Counter::new).add(gap, 1);
        }
    }
    let kinds: Vec<Role> = {
        let mut kinds = roles.clone();
        kinds.push(Role::Body);
        kinds.sort_by_key(|role| match role {
            Role::Body => 0,
            Role::Title => 1,
            Role::Subtitle => 2,
            Role::Heading(n) => 2 + n,
            Role::Note => 20,
        });
        kinds.dedup();
        kinds
    };
    for role in kinds {
        let points = |counters: &HashMap<Role, Counter<i32>>| {
            let most = counters.get(&role).and_then(Counter::most);
            most.map(|half| half as f32 / 2.0)
        };
        let own = |index: &usize| roles[*index] == role;
        let mut look = body.look();
        let mut align = Align::Left;
        let mut before = 0.0;
        if role != Role::Body {
            let mut keys_of = Counter::new();
            let mut aligns = Counter::new();
            for index in (0..placed.len()).filter(own) {
                keys_of.extend_with(keys[index].as_ref().map(|key| key.0.clone()));
                aligns.extend_with(para(&placed[index]).map(|p| p.align == Align::Center));
            }
            look = keys_of.most().map_or(look, |key: Key| key.look());
            if aligns.most() == Some(true) {
                align = Align::Center;
            }
            // What is far below something else is so only there.
            let most = (look.size * 2.5).max(36.0);
            before = points(&befores).filter(|gap| *gap <= most).unwrap_or(0.0);
        }
        let family = if role == Role::Body {
            look.size = sizes.plain / 2.0;
            family.clone()
        } else {
            look.family.clone()
        };
        // What the headings of a kind have for each of the scripts.
        let mut own_complex = (complex.clone(), sizes.complex / 2.0);
        let mut family = family;
        if role != Role::Body {
            let (mut hard, mut easy) = (Counter::new(), Counter::new());
            let paras = (0..placed.len()).filter(own);
            for para in paras.filter_map(|index| para(&placed[index])) {
                for run in para.chunks().flat_map(|chunk| &chunk.runs) {
                    let key = (run.look.family.clone(), Key::of(&run.look).half_points);
                    let count = run.text.chars().filter(|c| is_complex(*c)).count();
                    let plain = run
                        .text
                        .chars()
                        .filter(|c| c.is_alphabetic() && !is_complex(*c));
                    hard.add(key.clone(), count);
                    easy.add(key, plain.count());
                }
            }
            let of = |counter: &Counter<(Arc<str>, i32)>| {
                let most = counter.most()?;
                (counter.0[&most].0 > 0).then(|| (most.0, most.1 as f32 / 2.0))
            };
            if let Some(plain) = of(&easy) {
                (family, look.size) = plain;
            }
            own_complex = of(&hard).unwrap_or((family.clone(), look.size));
        }
        of.insert(
            role,
            Style {
                complex: own_complex.0,
                complex_size: own_complex.1,
                look: Look { family, ..look },
                before,
                after: points(&afters).unwrap_or(0.0),
                spacing: spacing_for(role),
                align,
            },
        );
    }
    Styles {
        roles,
        of,
        is_justified: justified > ragged,
    }
}

impl<T: Hash + Eq + Clone> Counter<T> {
    fn extend_with(&mut self, value: Option<T>) {
        if let Some(value) = value {
            self.add(value, 1);
        }
    }
}
