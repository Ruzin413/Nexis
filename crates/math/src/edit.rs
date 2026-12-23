//! Typing in an equation. What is typed in the linear form builds up as soon
//! as a space or an operator shows that it is complete.

use std::ops::Range;

use crate::latex::{from_latex, is_latex};
use crate::layout::{Layout, Step};
use crate::letters::{Class, class};
use crate::linear::{from_linear, named, parsed};
use crate::place::*;
use crate::symbols::*;
use crate::tree::*;

/// Structures in text on its way through the parser.
const PART: u32 = 0xF_0000;
const LAST_PART: u32 = 0xF_FFFD;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Editor {
    pub row: Row,
    pub caret: Place,
    /// Where the selection began.
    pub anchor: Option<Place>,
}

/// What a key did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    None,
    Typed,
    /// Text became a structure: a step of its own for undo.
    Built,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    /// To the ends of the row.
    Start,
    End,
    /// To the next or the last row with nothing in it, or simply the next.
    Next,
    Previous,
}

/// What to do to the matrix or the lines around the caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Table {
    RowAbove,
    RowBelow,
    ColumnLeft,
    ColumnRight,
    DeleteRow,
    DeleteColumn,
    Align(Align),
}

impl Editor {
    pub fn new(row: Row) -> Editor {
        let caret = Place {
            path: Vec::new(),
            at: length(&row),
        };
        Editor {
            row,
            caret,
            anchor: None,
        }
    }

    /// The row that is selected in and what of it.
    pub fn selection(&self) -> Option<(Vec<Step>, Range<usize>)> {
        let (path, range) = between(&self.row, self.anchor.as_ref()?, &self.caret);
        (!range.is_empty()).then_some((path, range))
    }

    pub fn selected(&self) -> Row {
        let Some((path, range)) = self.selection() else {
            return Vec::new();
        };
        row_at(&self.row, &path)
            .map(|r| cut_out(r, range))
            .unwrap_or_default()
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(Place::default());
        self.caret = Place {
            path: Vec::new(),
            at: length(&self.row),
        };
    }

    /// Puts the caret somewhere; with `extend` the selection goes there.
    pub fn go(&mut self, to: Place, extend: bool) {
        if !extend {
            self.anchor = None;
        } else if self.anchor.is_none() {
            self.anchor = Some(self.caret.clone());
        }
        self.caret = to;
        self.hold();
    }

    /// Keeps the caret on a place that is there.
    fn hold(&mut self) {
        for place in [Some(&mut self.caret), self.anchor.as_mut()]
            .into_iter()
            .flatten()
        {
            while row_at(&self.row, &place.path).is_none() {
                place.path.pop();
            }
            let Some(row) = row_at(&self.row, &place.path) else {
                continue;
            };
            place.at = place.at.min(length(row));
            if let Some((i, inside)) = part_at(row, place.at)
                && let Some(t) = row[i].as_text()
            {
                let down = (0..=inside).rev().find(|n| t.text.is_char_boundary(*n));
                place.at -= inside - down.unwrap_or(0);
            }
        }
    }

    /// Moves the caret. False if it stands at the end of the equation already.
    pub fn go_to(&mut self, to: Move, extend: bool) -> bool {
        if !extend && let Some((path, range)) = self.selection() {
            let at = match to {
                Move::Left | Move::Start | Move::Previous => range.start,
                _ => range.end,
            };
            self.go(Place { path, at }, false);
            return true;
        }
        let to = match to {
            Move::Left => self.beside(&self.caret, false),
            Move::Right => self.beside(&self.caret, true),
            Move::Start => Some(Place {
                at: 0,
                ..self.caret.clone()
            }),
            Move::End => {
                let at = row_at(&self.row, &self.caret.path).map_or(0, length);
                Some(Place {
                    at,
                    ..self.caret.clone()
                })
            }
            Move::Next => self.next_row(true),
            Move::Previous => self.next_row(false),
        };
        let Some(to) = to else {
            return false;
        };
        self.go(to, extend);
        true
    }

    /// Up or down, by what the eye sees.
    pub fn go_vertically(&mut self, layout: &Layout, up: bool, extend: bool) -> bool {
        let Some(to) = layout.vertical(&self.caret, up) else {
            return false;
        };
        self.go(to, extend);
        true
    }

    fn beside(&self, from: &Place, right: bool) -> Option<Place> {
        let row = row_at(&self.row, &from.path)?;
        let next = if right {
            part_at(row, from.at)
        } else {
            part_at(row, from.at.checked_sub(1).unwrap_or(usize::MAX))
        };
        let Some((node, _)) = next else {
            // Out of the row, into the next one of the part or out of it.
            let mut path = from.path.clone();
            let step = path.pop()?;
            let outer = row_at(&self.row, &path)?;
            let slots = outer.get(step.node)?.slots();
            let slot = if right {
                Some(step.slot + 1)
            } else {
                step.slot.checked_sub(1)
            };
            if let Some(slot) = slot.filter(|s| *s < slots.len()) {
                let at = if right { 0 } else { length(slots[slot]) };
                path.push(Step { slot, ..step });
                return Some(Place { path, at });
            }
            let at = start_of(outer, step.node) + usize::from(right);
            return Some(Place { path, at });
        };
        let slots = row[node].slots();
        if slots.is_empty() {
            let at = if right {
                next_stop(row, from.at)
            } else {
                previous_stop(row, from.at)
            };
            return Some(Place { at, ..from.clone() });
        }
        let slot = if right { 0 } else { slots.len() - 1 };
        let mut path = from.path.clone();
        path.push(Step { node, slot });
        let at = if right { 0 } else { length(slots[slot]) };
        Some(Place { path, at })
    }

    /// The next empty row; without one the end of the next row at all.
    fn next_row(&self, forward: bool) -> Option<Place> {
        let mut all = Vec::new();
        rows_of(&self.row, &mut Vec::new(), &mut all);
        let here = all.iter().position(|(p, _)| *p == self.caret.path)?;
        let mut others: Vec<&(Vec<Step>, usize)> = if forward {
            all[here + 1..].iter().chain(&all[..here]).collect()
        } else {
            all[..here]
                .iter()
                .rev()
                .chain(all[here + 1..].iter().rev())
                .collect()
        };
        let empty = others.iter().position(|(_, n)| *n == 0);
        if others.is_empty() {
            return None;
        }
        let (path, at) = others.swap_remove(empty.unwrap_or(0));
        Some(Place {
            path: path.clone(),
            at: *at,
        })
    }

    /// Takes out what is selected and returns it.
    pub fn cut(&mut self) -> Row {
        let Some((path, range)) = self.selection() else {
            return Vec::new();
        };
        self.anchor = None;
        let Some(row) = row_at_mut(&mut self.row, &path) else {
            return Vec::new();
        };
        let (from, to) = (split(row, range.start), split(row, range.end));
        let taken: Row = row.drain(from..to).collect();
        joined(row);
        self.caret = Place {
            path,
            at: range.start,
        };
        self.drop_empty_scripts();
        taken
    }

    /// An empty script goes with its last letter.
    fn drop_empty_scripts(&mut self) {
        let Some((step, outer)) = self.caret.path.split_last() else {
            return;
        };
        let Some(row) = row_at_mut(&mut self.row, outer) else {
            return;
        };
        let start = start_of(row, step.node);
        let Some(node) = row.get_mut(step.node) else {
            return;
        };
        let Kind::Script { sub, sup, .. } = &mut node.kind else {
            return;
        };
        if step.slot == 0 {
            return;
        }
        let first = if step.slot == 1 && sub.is_some() {
            sub
        } else {
            sup
        };
        if first.as_ref().is_none_or(|r| !r.is_empty()) {
            return;
        }
        *first = None;
        let mut at = start + 1;
        if let Kind::Script {
            base,
            sub: None,
            sup: None,
        } = &mut node.kind
        {
            let base = std::mem::take(base);
            at = start + length(&base);
            row.splice(step.node..=step.node, base);
            joined(row);
        }
        let path = outer.to_vec();
        self.caret = Place { path, at };
    }

    /// Backspace, or Delete with `forward`. A structure is selected first and
    /// goes with the second press.
    pub fn delete(&mut self, forward: bool) -> Change {
        if self.selection().is_some() {
            self.cut();
            return Change::Typed;
        }
        self.anchor = None;
        let Some(row) = row_at_mut(&mut self.row, &self.caret.path) else {
            return Change::None;
        };
        let at = self.caret.at;
        let near = if forward { Some(at) } else { at.checked_sub(1) };
        let Some((node, inside)) = near.and_then(|n| part_at(row, n)) else {
            return self.delete_around();
        };
        let Kind::Text(t) = &mut row[node].kind else {
            let (from, to) = if forward { (at, at + 1) } else { (at - 1, at) };
            let path = self.caret.path.clone();
            self.anchor = Some(Place {
                path,
                at: if forward { to } else { from },
            });
            // The caret stays where the key works from.
            return Change::None;
        };
        if forward {
            let len = next_stop_in(&t.text, inside);
            t.text.replace_range(inside..inside + len, "");
        } else {
            // Of a letter with signs around it only the last sign goes.
            let start = t.text[..=inside]
                .char_indices()
                .next_back()
                .map_or(0, |(i, _)| i);
            let end = inside + 1;
            t.text.replace_range(start..end, "");
            self.caret.at = at - (end - start);
        }
        joined(row);
        self.drop_empty_scripts();
        Change::Typed
    }

    /// At the edge of a row the whole part is meant.
    fn delete_around(&mut self) -> Change {
        let Some((step, outer)) = self.caret.path.split_last() else {
            return Change::None;
        };
        let (step, outer) = (*step, outer.to_vec());
        let Some(row) = row_at_mut(&mut self.row, &outer) else {
            return Change::None;
        };
        let start = start_of(row, step.node);
        let is_empty = row
            .get(step.node)
            .is_some_and(|n| n.slots().iter().all(|r| r.is_empty()));
        if is_empty {
            row.remove(step.node);
            joined(row);
            self.caret = Place {
                path: outer,
                at: start,
            };
            return Change::Typed;
        }
        self.anchor = Some(Place {
            path: outer.clone(),
            at: start,
        });
        self.caret = Place {
            path: outer,
            at: start + 1,
        };
        Change::None
    }

    /// Puts parts in at the caret, in place of the selection. The caret goes
    /// to the first empty row in them, or behind them.
    pub fn insert(&mut self, mut parts: Row) {
        let taken = self.cut();
        tidy(&mut parts);
        // What was selected goes into the first empty place.
        if !taken.is_empty()
            && let Some(slot) = parts.iter_mut().find_map(first_empty)
        {
            *slot = taken;
        }
        let Some(row) = row_at_mut(&mut self.row, &self.caret.path) else {
            return;
        };
        let i = split(row, self.caret.at);
        let (start, len) = (self.caret.at, length(&parts));
        row.splice(i..i, parts);
        joined(row);
        self.caret.at = start + len;
        self.enter_empty(start..start + len);
    }

    /// Puts the caret into the first empty row of these parts.
    fn enter_empty(&mut self, range: Range<usize>) -> bool {
        let Some(row) = row_at(&self.row, &self.caret.path) else {
            return false;
        };
        let (mut start, mut found) = (0, None);
        for (node, n) in row.iter().enumerate() {
            if start >= range.start && start < range.end {
                let mut all = Vec::new();
                for (slot, r) in n.slots().into_iter().enumerate() {
                    rows_of(r, &mut vec![Step { node, slot }], &mut all);
                }
                found = all.into_iter().find(|(_, n)| *n == 0);
                if found.is_some() {
                    break;
                }
            }
            start += units(n);
        }
        let Some((path, _)) = found else {
            return false;
        };
        self.caret.path.extend(path);
        self.caret.at = 0;
        true
    }

    /// Text from elsewhere: LaTeX or the linear form, all built.
    pub fn paste(&mut self, text: &str) {
        let row = if is_latex(text) {
            from_latex(text)
        } else {
            from_linear(text.trim())
        };
        self.insert(row);
    }

    /// Types text key by key.
    pub fn type_text(&mut self, text: &str) -> Change {
        let mut change = Change::None;
        for c in text.chars() {
            match self.type_char(c) {
                Change::Built => change = Change::Built,
                Change::Typed if change == Change::None => change = Change::Typed,
                _ => {}
            }
        }
        change
    }

    pub fn type_char(&mut self, c: char) -> Change {
        if c.is_control() {
            return Change::None;
        }
        if self.selection().is_some() {
            let made: Option<Kind> = match c {
                '/' => Some(Kind::Fraction {
                    line: FractionLine::Bar,
                    num: Vec::new(),
                    den: Vec::new(),
                }),
                '^' => Some(Kind::Script {
                    base: Vec::new(),
                    sub: None,
                    sup: Some(Vec::new()),
                }),
                '_' => Some(Kind::Script {
                    base: Vec::new(),
                    sub: Some(Vec::new()),
                    sup: None,
                }),
                _ => closing(c).map(|close| Kind::Fenced {
                    open: Some(c),
                    close: Some(close),
                    separator: Some('|'),
                    grows: true,
                    items: vec![Vec::new()],
                }),
            };
            if let Some(kind) = made {
                self.insert(vec![kind.into()]);
                return Change::Built;
            }
            self.cut();
        }
        self.anchor = None;
        if self.is_in_words() {
            self.put(c);
            return Change::Typed;
        }
        let is_quoted = self.region().iter().filter(|p| p.c == '"').count() % 2 == 1;
        if is_quoted {
            self.put(c);
            if c == '"' {
                return self.build(false);
            }
            return Change::Typed;
        }
        if let Some(sign) = self.sign_with_last(c) {
            self.delete(false);
            self.put(sign);
            return Change::Typed;
        }
        let mut change = Change::Typed;
        if !c.is_ascii_alphabetic() && self.build_name() {
            if c == ' ' {
                return Change::Built;
            }
            change = Change::Built;
        }
        let ends = c == ' ' || matches!(class(c), Class::Binary | Class::Relation | Class::Comma);
        if ends && self.build(c == ' ') == Change::Built {
            if c == ' ' {
                return Change::Built;
            }
            change = Change::Built;
        }
        self.put(c);
        change
    }

    /// Letters that an input method is still changing: puts `text` in place of
    /// the `before` bytes that it gave last, without building anything.
    /// Returns how many bytes there are now.
    pub fn compose(&mut self, before: usize, text: &str) -> usize {
        if before > 0 && before <= self.caret.at {
            let from = Place {
                at: self.caret.at - before,
                ..self.caret.clone()
            };
            self.anchor = Some(from);
        }
        if self.selection().is_some() {
            self.cut();
        }
        self.anchor = None;
        let from = self.caret.at;
        let letters = text.chars().filter(|c| !c.is_control());
        letters.for_each(|c| self.put(c));
        self.caret.at - from
    }

    /// Builds what stands before the caret, as before leaving the equation.
    pub fn finish(&mut self) -> Change {
        let is_named = self.build_name();
        match self.build(false) {
            Change::Built => Change::Built,
            _ if is_named => Change::Built,
            _ => Change::None,
        }
    }

    fn is_in_words(&self) -> bool {
        let row = row_at(&self.row, &self.caret.path);
        let part = row.and_then(|r| part_at(r, self.caret.at).map(|(i, inside)| (&r[i], inside)));
        part.is_some_and(|(n, inside)| inside > 0 && n.as_text().is_some_and(|t| t.look.words))
    }

    /// Puts one character in at the caret, in the look of what is before it.
    fn put(&mut self, c: char) {
        let Some(row) = row_at_mut(&mut self.row, &self.caret.path) else {
            return;
        };
        let at = self.caret.at;
        self.caret.at += c.len_utf8();
        if let Some((i, inside)) = at.checked_sub(1).and_then(|b| part_at(row, b))
            && let Kind::Text(t) = &mut row[i].kind
            && (!t.look.words || inside + 1 < t.text.len())
        {
            t.text.insert(inside + 1, c);
            return;
        }
        let i = split(row, at);
        let near = i.checked_sub(1).and_then(|b| row.get(b)).or(row.get(i));
        let format = near.and_then(|n| n.format.clone());
        row.insert(
            i,
            Node {
                format,
                ..Node::text(c)
            },
        );
        joined(row);
    }

    /// The sign that this key makes with the one before it.
    fn sign_with_last(&self, c: char) -> Option<char> {
        let row = row_at(&self.row, &self.caret.path)?;
        let (i, inside) = part_at(row, self.caret.at.checked_sub(1)?)?;
        let last = row[i].as_text()?.text.get(..=inside)?.chars().next_back()?;
        match (last, c) {
            ('≤', '>') => return Some('⇔'),
            ('←', '>') => return Some('↔'),
            // It may be the start of a name.
            ('/', _) => return None,
            _ => {}
        }
        let two: String = [last, c].into_iter().collect();
        keys(&two)
            .filter(|(_, len)| *len == two.len())
            .map(|(s, _)| s)
    }

    /// The signs before the caret that may belong together: back to an
    /// operator, a space or an open bracket.
    fn region(&self) -> Vec<Token> {
        let mut out = Vec::new();
        let Some(row) = row_at(&self.row, &self.caret.path) else {
            return out;
        };
        let mut at = 0;
        for (i, node) in row.iter().enumerate() {
            match &node.kind {
                Kind::Text(t) => {
                    let is_plain = t.look == Look::default();
                    for (j, c) in t.text.char_indices() {
                        out.push(Token {
                            c,
                            at: at + j,
                            node: i,
                            is_part: !is_plain,
                        });
                    }
                }
                _ => out.push(Token {
                    c: '\0',
                    at,
                    node: i,
                    is_part: true,
                }),
            }
            at += units(node);
        }
        out.retain(|t| t.at < self.caret.at);
        let quotes = out.iter().filter(|t| !t.is_part && t.c == '"').count();
        if quotes > 0 {
            let first = out
                .iter()
                .position(|t| !t.is_part && t.c == '"')
                .unwrap_or(0);
            return out.split_off(first);
        }
        let mut depth = 0usize;
        let mut start = 0;
        for i in (0..out.len()).rev() {
            let Token { c, is_part, .. } = out[i];
            if is_part {
                continue;
            }
            if is_closing(c) {
                depth += 1;
            } else if closing(c).is_some() {
                if depth == 0 {
                    start = i + 1;
                    break;
                }
                depth -= 1;
            } else if depth == 0 {
                let is_end =
                    c == ' ' || matches!(class(c), Class::Binary | Class::Relation | Class::Comma);
                let before = i
                    .checked_sub(1)
                    .map(|b| &out[b])
                    .filter(|t| !t.is_part)
                    .map(|t| t.c);
                let is_sign = matches!(before, Some('^' | '_' | '/' | '¦' | '⁄' | '∕' | '\\'));
                if is_end && !is_sign {
                    start = i + 1;
                    break;
                }
            }
        }
        out.split_off(start)
    }

    /// Puts the sign in place of its name before the caret.
    fn build_name(&mut self) -> bool {
        let region = self.region();
        let is_letter = |t: &&Token| !t.is_part && t.c.is_ascii_alphabetic();
        let count = region.iter().rev().take_while(is_letter).count();
        let start = region.len() - count;
        let slash = start.checked_sub(1).map(|i| &region[i]);
        let Some(slash) = slash.filter(|t| count > 0 && !t.is_part && t.c == '\\') else {
            return false;
        };
        let name: String = region[start..].iter().map(|t| t.c).collect();
        let new = match linear_symbol(&name) {
            Some(c) => c.to_string(),
            None if is_function(&name) => name,
            None => return false,
        };
        let at = slash.at;
        self.replace(at, vec![Node::text(new)]);
        true
    }

    /// Puts parts in place of all from `at` to the caret.
    fn replace(&mut self, at: usize, mut parts: Row) {
        let Some(row) = row_at_mut(&mut self.row, &self.caret.path) else {
            return;
        };
        let (from, to) = (split(row, at), split(row, self.caret.at));
        let format = row.get(from).and_then(|n| n.format.clone());
        if format.is_some() {
            for n in parts.iter_mut().filter(|n| n.format.is_none()) {
                n.format = format.clone();
            }
        }
        self.caret.at = at + length(&parts);
        row.splice(from..to, parts);
        joined(row);
    }

    /// Builds the text before the caret if it stands for a structure. With
    /// `enter` the caret goes to what is still empty in it.
    fn build(&mut self, enter: bool) -> Change {
        let region = self.region();
        let Some(start) = region.first().map(|t| t.at) else {
            return Change::None;
        };
        // A script or a fraction still waits for its second part.
        if region
            .last()
            .is_some_and(|t| !t.is_part && matches!(t.c, '^' | '_' | '/'))
        {
            return Change::None;
        }
        let Some(row) = row_at(&self.row, &self.caret.path) else {
            return Change::None;
        };
        let mut parts: Row = Vec::new();
        let mut text = String::new();
        let mut signs = Vec::new();
        for t in &region {
            if t.is_part || (PART..=LAST_PART).contains(&(t.c as u32)) {
                let node = &row[t.node];
                let node = match &node.kind {
                    Kind::Text(own) => {
                        let text = Text {
                            text: t.c.into(),
                            look: own.look,
                        };
                        Node {
                            kind: Kind::Text(text),
                            format: node.format.clone(),
                        }
                    }
                    _ => node.clone(),
                };
                let Some(c) =
                    char::from_u32(PART + parts.len() as u32).filter(|c| *c as u32 <= LAST_PART)
                else {
                    return Change::None;
                };
                parts.push(node);
                signs.extend(named(&text));
                text.clear();
                signs.push(c);
            } else {
                text.push(t.c);
            }
        }
        signs.extend(named(&text));
        // The name of a function alone waits for what it is of.
        let is_name = region.iter().all(|t| !t.is_part) && is_function(&text);
        if is_name {
            signs.push('\u{2061}');
        }
        let mut made = parsed(signs);
        // What was cut off by a bracket or an operator stays text.
        let has_structure = made
            .iter()
            .any(|n| n.as_text().is_none_or(|t| t.look != Look::default()));
        put_back(&mut made, &parts);
        tidy(&mut made);
        let old = cut_out(row, start..self.caret.at);
        if !has_structure || made == old {
            return Change::None;
        }
        let len = length(&made);
        self.replace(start, made);
        if enter {
            self.enter_empty(start..start + len);
        }
        Change::Built
    }

    /// Return: a new line in lines below each other, or two lines from one.
    pub fn new_line(&mut self) {
        self.finish();
        self.cut();
        let outer = self.caret.path.split_last().map(|(s, p)| (*s, p.to_vec()));
        if let Some((step, path)) = outer
            && let Some(node) = row_at_mut(&mut self.row, &path).and_then(|r| r.get_mut(step.node))
        {
            if let Kind::Lines(rows) = &mut node.kind
                && let Some(row) = rows.get_mut(step.slot)
            {
                let i = split(row, self.caret.at);
                let rest = row.split_off(i);
                rows.insert(step.slot + 1, rest);
                self.caret.path = path;
                self.caret.path.push(Step {
                    slot: step.slot + 1,
                    ..step
                });
                self.caret.at = 0;
                return;
            }
            if matches!(node.kind, Kind::Matrix { .. }) {
                self.table(Table::RowBelow);
                return;
            }
        }
        let Some(row) = row_at_mut(&mut self.row, &self.caret.path) else {
            return;
        };
        let i = split(row, self.caret.at);
        let rest = row.split_off(i);
        let first = std::mem::take(row);
        row.push(Kind::Lines(vec![first, rest]).into());
        self.caret.path.push(Step { node: 0, slot: 1 });
        self.caret.at = 0;
    }

    /// The part around the caret, or the one that is selected.
    pub fn around(&self) -> Option<&Node> {
        let (path, i) = self.around_at()?;
        row_at(&self.row, &path)?.get(i)
    }

    /// The same to change its brackets, its line or its limits.
    pub fn around_mut(&mut self) -> Option<&mut Node> {
        let (path, i) = self.around_at()?;
        row_at_mut(&mut self.row, &path)?.get_mut(i)
    }

    fn around_at(&self) -> Option<(Vec<Step>, usize)> {
        if let Some((path, range)) = self.selection() {
            let row = row_at(&self.row, &path)?;
            let (i, _) = part_at(row, range.start)?;
            if row[i].as_text().is_none() && range.len() == 1 {
                return Some((path, i));
            }
        }
        let (step, path) = self.caret.path.split_last()?;
        Some((path.to_vec(), step.node))
    }

    /// Changes the matrix around the caret; in lines the rows. False outside
    /// of them.
    pub fn table(&mut self, change: Table) -> bool {
        let is_table = |n: &Node| matches!(n.kind, Kind::Matrix { .. } | Kind::Lines(_));
        let path = self.caret.path.clone();
        for depth in (0..path.len()).rev() {
            let Some(row) = row_at_mut(&mut self.row, &path[..depth]) else {
                continue;
            };
            let step = path[depth];
            let Some(node) = row.get_mut(step.node).filter(|n| is_table(n)) else {
                continue;
            };
            let slot = changed(node, step.slot, change);
            self.anchor = None;
            self.caret.path.truncate(depth);
            match slot {
                Some(slot) => {
                    self.caret.path.push(Step { slot, ..step });
                    self.caret.at = 0;
                }
                None => {
                    // Nothing is left of it.
                    let start = start_of(row, step.node);
                    row.remove(step.node);
                    joined(row);
                    self.caret.at = start;
                }
            }
            return true;
        }
        false
    }

    /// Changes the look of the letters that are selected.
    pub fn look(&mut self, change: impl Fn(&mut Look)) {
        self.each_selected(&|node| {
            if let Kind::Text(t) = &mut node.kind {
                change(&mut t.look);
            }
        });
    }

    /// Changes the markup of size and colour of all that is selected.
    pub fn format(&mut self, change: impl Fn(&mut Option<Box<str>>)) {
        self.each_selected(&|node| change(&mut node.format));
    }

    fn each_selected(&mut self, change: &dyn Fn(&mut Node)) {
        let Some((path, range)) = self.selection() else {
            return;
        };
        let Some(row) = row_at_mut(&mut self.row, &path) else {
            return;
        };
        let (from, to) = (split(row, range.start), split(row, range.end));
        each(&mut row[from..to], change);
        tidy(row);
        // Parts may have joined, but not so that they count differently.
        self.anchor = Some(Place {
            path: path.clone(),
            at: range.start,
        });
        self.caret = Place {
            path,
            at: range.end,
        };
    }
}

struct Token {
    c: char,
    at: usize,
    node: usize,
    /// A structure, or a letter with a look of its own.
    is_part: bool,
}

fn each(nodes: &mut [Node], change: &dyn Fn(&mut Node)) {
    for node in nodes {
        for slot in node.slots_mut() {
            each(slot, change);
        }
        change(node);
    }
}

fn next_stop_in(text: &str, at: usize) -> usize {
    use unicode_segmentation::UnicodeSegmentation;
    let rest = text.get(at..).unwrap_or_default();
    rest.graphemes(true).next().map_or(0, str::len)
}

/// All rows with their length, in the order of the caret.
fn rows_of(row: &Row, path: &mut Vec<Step>, out: &mut Vec<(Vec<Step>, usize)>) {
    out.push((path.clone(), length(row)));
    for (node, n) in row.iter().enumerate() {
        for (slot, r) in n.slots().into_iter().enumerate() {
            path.push(Step { node, slot });
            rows_of(r, path, out);
            path.pop();
        }
    }
}

/// Makes a border between parts at `at` and returns the part behind it.
fn split(row: &mut Row, at: usize) -> usize {
    let Some((i, inside)) = part_at(row, at) else {
        return row.len();
    };
    if inside == 0 {
        return i;
    }
    let format = row[i].format.clone();
    let Kind::Text(t) = &mut row[i].kind else {
        return i;
    };
    let inside = (0..=inside)
        .rev()
        .find(|n| t.text.is_char_boundary(*n))
        .unwrap_or(0);
    let rest = Text {
        text: t.text.split_off(inside),
        look: t.look,
    };
    row.insert(
        i + 1,
        Node {
            kind: Kind::Text(rest),
            format,
        },
    );
    i + 1
}

fn cut_out(row: &Row, range: Range<usize>) -> Row {
    let mut start = 0;
    let mut out = Vec::new();
    for node in row {
        let n = units(node);
        let from = range.start.max(start);
        let to = range.end.min(start + n);
        if from < to {
            let mut copy = node.clone();
            if let Kind::Text(t) = &mut copy.kind {
                t.text = t
                    .text
                    .get(from - start..to - start)
                    .unwrap_or_default()
                    .to_string();
            }
            out.push(copy);
        }
        start += n;
    }
    out
}

/// Joins texts of one look in this row only.
fn joined(row: &mut Row) {
    let mut out: Row = Vec::with_capacity(row.len());
    for node in row.drain(..) {
        if let Kind::Text(t) = &node.kind {
            if t.text.is_empty() {
                continue;
            }
            if let Some(Node {
                kind: Kind::Text(last),
                format,
            }) = out.last_mut()
                && last.look == t.look
                && *format == node.format
            {
                last.text.push_str(&t.text);
                continue;
            }
        }
        out.push(node);
    }
    *row = out;
}

/// The first empty row in a part, also deeper.
fn first_empty(node: &mut Node) -> Option<&mut Row> {
    for slot in node.slots_mut() {
        if slot.is_empty() {
            return Some(slot);
        }
        if let Some(found) = slot.iter_mut().find_map(first_empty) {
            return Some(found);
        }
    }
    None
}

/// Puts the parts back in place of the signs that stood for them.
fn put_back(row: &mut Row, parts: &[Node]) {
    let mut out: Row = Vec::with_capacity(row.len());
    for mut node in row.drain(..) {
        for slot in node.slots_mut() {
            put_back(slot, parts);
        }
        let Kind::Text(t) = &node.kind else {
            out.push(node);
            continue;
        };
        let part = |c: char| {
            (c as u32)
                .checked_sub(PART)
                .and_then(|i| parts.get(i as usize))
        };
        if !t.text.chars().any(|c| part(c).is_some()) {
            out.push(node);
            continue;
        }
        for c in t.text.chars() {
            match part(c) {
                Some(p) => out.push(p.clone()),
                None => {
                    let text = Text {
                        text: c.into(),
                        look: t.look,
                    };
                    out.push(Node {
                        kind: Kind::Text(text),
                        format: node.format.clone(),
                    });
                }
            }
        }
    }
    *row = out;
}

/// Changes a table and returns the slot for the caret, or None if nothing is
/// left of it.
fn changed(node: &mut Node, slot: usize, change: Table) -> Option<usize> {
    match &mut node.kind {
        Kind::Lines(rows) => {
            match change {
                Table::RowAbove => rows.insert(slot, Vec::new()),
                Table::RowBelow => {
                    rows.insert(slot + 1, Vec::new());
                    return Some(slot + 1);
                }
                Table::DeleteRow => {
                    rows.remove(slot);
                }
                _ => {}
            }
            (!rows.is_empty()).then(|| slot.min(rows.len() - 1))
        }
        Kind::Matrix { columns, rows } => {
            let width = columns.len();
            if width == 0 || rows.iter().any(|r| r.len() != width) || slot >= width * rows.len() {
                return Some(slot);
            }
            let (mut r, mut c) = (slot / width, slot % width);
            let empty = |n: usize| vec![Vec::new(); n];
            match change {
                Table::RowAbove => rows.insert(r, empty(width)),
                Table::RowBelow => {
                    r += 1;
                    rows.insert(r, empty(width));
                }
                Table::ColumnLeft | Table::ColumnRight => {
                    let align = columns.get(c).copied().unwrap_or_default();
                    c += usize::from(change == Table::ColumnRight);
                    columns.insert(c, align);
                    for row in rows.iter_mut() {
                        row.insert(c, Vec::new());
                    }
                }
                Table::DeleteRow => {
                    rows.remove(r);
                    r = r.min(rows.len().saturating_sub(1));
                }
                Table::DeleteColumn => {
                    columns.remove(c);
                    for row in rows.iter_mut() {
                        row.remove(c);
                    }
                    c = c.min(columns.len().saturating_sub(1));
                }
                Table::Align(align) => {
                    if let Some(a) = columns.get_mut(c) {
                        *a = align;
                    }
                }
            }
            (!rows.is_empty() && !columns.is_empty()).then(|| r * columns.len() + c)
        }
        _ => Some(slot),
    }
}
