//! Lists: which labels belong together.

use std::collections::BTreeMap;

use ed_model::doc::{
    AbstractNum, CharFormat, LabelEnd, Level, Num, NumFormat, Numbering, ParaFormat,
};

use crate::build::twips;
use crate::lists::Mark;
use crate::para::Para;

/// A list whose last item may be followed by another one.
struct Open {
    /// Where its labels are.
    x: f32,
    num: u32,
    level: u8,
    kind: Kind,
    /// The indents of its items in twips.
    left: i32,
    first: i32,
}

#[derive(Clone, PartialEq)]
enum Kind {
    Bullet(char),
    Number {
        format: NumFormat,
        before: &'static str,
        after: &'static str,
        last: u32,
    },
}

/// The place of a paragraph in a list.
pub struct Place {
    pub num: u32,
    pub level: u8,
    /// The indents that the list gives.
    pub left: i32,
    pub first: i32,
}

#[derive(Default)]
pub struct Lists {
    open: Vec<Open>,
    pub numbering: Numbering,
}

impl Lists {
    /// Ends all lists, as headings do.
    pub fn close(&mut self) {
        self.open.clear();
    }

    /// Puts a paragraph with a label into a list; `None` if its number does
    /// not belong to one. `next` is the paragraph after it.
    pub fn place(&mut self, para: &Para, next: Option<&Para>, chars: CharFormat) -> Option<Place> {
        let label = para.label.as_ref()?;
        // Together these say where the label is.
        let x = para.left + para.first;
        let (left, first) = (twips(para.left), twips(para.first));
        let known = self.open.iter().rposition(|open| {
            (open.x - x).abs() < 4.0
                && match (&open.kind, &label.mark) {
                    (Kind::Bullet(a), Mark::Bullet(b)) => a == b,
                    (
                        Kind::Number {
                            format,
                            before,
                            after,
                            last,
                        },
                        Mark::Number {
                            values,
                            before: b,
                            after: a,
                        },
                    ) => before == b && after == a && values.contains(&(format.clone(), last + 1)),
                    _ => false,
                }
        });
        if let Some(known) = known {
            self.open.truncate(known + 1);
            let open = &mut self.open[known];
            if let Kind::Number { last, .. } = &mut open.kind {
                *last += 1;
            }
            // A single line does not show whether its label hangs: when the
            // next one says that it does not, that goes for all.
            let hangs_not = para.lines.len() > 1 && first > -80 && open.first <= -80;
            if hangs_not {
                (open.left, open.first) = (left, first);
            }
            let own = Place {
                num: open.num,
                level: open.level,
                left: open.left,
                first: open.first,
            };
            if hangs_not && let Some(list) = self.numbering.abstracts.get_mut(&own.num) {
                let level = &mut list.levels[usize::from(own.level)];
                level.end = LabelEnd::Space;
                level.para.indent_left = Some(left);
                level.para.indent_first = Some(first);
            }
            return Some(own);
        }
        let kind = match &label.mark {
            Mark::Bullet(c) => {
                // A dash alone may be a dash.
                if "-–—*·".contains(*c) && para.first > -4.0 {
                    return None;
                }
                Kind::Bullet(*c)
            }
            Mark::Number {
                values,
                before,
                after,
            } => {
                let follows = |number: &(NumFormat, u32)| {
                    let next = next.and_then(|next| next.label.as_ref());
                    let next = next.map(|label| &label.mark);
                    let after = (number.0.clone(), number.1 + 1);
                    matches!(next, Some(Mark::Number { values, .. }) if values.contains(&after))
                };
                let first = values.iter().find(|value| value.1 == 1);
                let (format, last) = values.iter().find(|v| follows(v)).or(first)?.clone();
                Kind::Number {
                    format,
                    before,
                    after,
                    last,
                }
            }
        };
        // Labels further in are a level below.
        let parent = self.open.iter().rposition(|open| open.x < x - 4.0);
        self.open.truncate(parent.map_or(0, |parent| parent + 1));
        let level = self.open.last().map_or(0, |open| (open.level + 1).min(8));
        let mut made = match &kind {
            Kind::Bullet(c) => Level::new(NumFormat::Bullet, &c.to_string()),
            Kind::Number {
                format,
                before,
                after,
                last,
            } => Level {
                start: *last,
                ..Level::new(format.clone(), &format!("{before}%{}{after}", level + 1))
            },
        };
        made.para = ParaFormat {
            indent_left: Some(left),
            indent_first: Some(first),
            ..ParaFormat::default()
        };
        made.chars = chars;
        // Behind a label that does not hang the text goes on as it does here.
        if first > -80 {
            made.end = LabelEnd::Space;
        }
        let num = match self.open.last().map(|open| open.num) {
            // The same list goes on with another level, unless it has one of
            // another kind already.
            Some(parent) if self.fits(parent, level, &made) => {
                self.set(parent, level, made);
                parent
            }
            _ => self.add(level, made),
        };
        self.open.push(Open {
            x,
            num,
            level,
            kind,
            left,
            first,
        });
        Some(Place {
            num,
            level,
            left,
            first,
        })
    }

    fn fits(&self, num: u32, level: u8, made: &Level) -> bool {
        let list = &self.numbering.abstracts[&num];
        let known = &list.levels[usize::from(level)];
        known.format == NumFormat::None || known == made
    }

    fn set(&mut self, num: u32, level: u8, made: Level) {
        if let Some(list) = self.numbering.abstracts.get_mut(&num) {
            list.levels[usize::from(level)] = made;
        }
    }

    fn add(&mut self, level: u8, made: Level) -> u32 {
        // Lists of bullets that are alike are one.
        if made.format == NumFormat::Bullet {
            let same = self
                .numbering
                .abstracts
                .iter()
                .find(|(_, list)| list.levels[usize::from(level)] == made);
            if let Some((num, _)) = same {
                return *num;
            }
        }
        let num = self.numbering.nums.len() as u32 + 1;
        let empty = |_| Level::new(NumFormat::None, "");
        let list = AbstractNum {
            levels: (0..9).map(empty).collect(),
            ..AbstractNum::default()
        };
        self.numbering.abstracts.insert(num, list);
        self.numbering.nums.insert(
            num,
            Num {
                abstract_id: num,
                start_overrides: BTreeMap::new(),
                ..Num::default()
            },
        );
        self.set(num, level, made);
        num
    }

    /// Fills the levels that nothing uses, so that an editor can go on.
    pub fn finish(mut self) -> Numbering {
        for list in self.numbering.abstracts.values_mut() {
            let first = list
                .levels
                .iter()
                .find(|level| level.format != NumFormat::None);
            let Some(first) = first.cloned() else {
                continue;
            };
            for (index, level) in list.levels.iter_mut().enumerate() {
                if level.format != NumFormat::None {
                    continue;
                }
                let is_bullet = first.format == NumFormat::Bullet;
                let text = if is_bullet {
                    ["•", "◦", "▪"][index % 3].to_string()
                } else {
                    format!("%{}.", index + 1)
                };
                *level = Level::new(first.format.clone(), &text);
                level.para.indent_left = Some(720 + 360 * index as i32);
                level.para.indent_first = Some(-360);
            }
        }
        self.numbering
    }
}
