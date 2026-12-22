//! Conditional formatting, data validation and cell comments.

use super::{Borders, CellRange, CellRef};
use crate::slides::{CommentId, Remark};

/// Formats the cells of some ranges when a condition holds. Of the rules of
/// a sheet, an earlier one wins where two set the same thing.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    /// Formulas are relative to the top left cell of these.
    pub ranges: Vec<CellRange>,
    pub kind: RuleKind,
    /// What cells that meet the condition look like. Scales, bars and icons
    /// have a look of their own.
    pub look: Look,
    /// Later rules do not apply to a cell that meets this one.
    pub stop: bool,
}

/// What a rule changes in a cell's look; `None` leaves the cell's own.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Look {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    /// 0xRRGGBB
    pub font_color: Option<u32>,
    pub fill_color: Option<u32>,
    pub number_format: Option<String>,
    pub borders: Option<Borders>,
}

/// Formulas are without the leading `=`.
#[derive(Clone, Debug, PartialEq)]
pub enum RuleKind {
    Compare {
        op: Relation,
        a: String,
        /// For between and not between.
        b: Option<String>,
    },
    Text {
        op: TextTest,
        text: String,
    },
    Duplicate,
    Unique,
    Top {
        count: u32,
        percent: bool,
        bottom: bool,
    },
    Average {
        below: bool,
        or_equal: bool,
        /// So many standard deviations away from the average.
        deviations: u32,
    },
    Blank(bool),
    Error(bool),
    /// A time period in the words of the file format, such as `last7Days`.
    Dates(String),
    Formula(String),
    /// Two or three points with their colours.
    Scale(Vec<(Stop, u32)>),
    Bar {
        min: Stop,
        max: Stop,
        color: u32,
        show_value: bool,
    },
    Icons {
        /// The name of the set in the file format, such as `3Arrows`.
        set: String,
        /// Where each icon begins, the first one for the lowest values.
        stops: Vec<Stop>,
        reverse: bool,
        show_value: bool,
    },
    /// A kind this program does not evaluate, as the file writes it.
    Other {
        xml: String,
        /// From the file's extension list.
        extension: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Relation {
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    Between,
    NotBetween,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextTest {
    Contains,
    NotContains,
    Begins,
    Ends,
}

/// A point on a colour scale, data bar or icon set.
#[derive(Clone, Debug, PartialEq)]
pub enum Stop {
    /// The least value, or as the program sees fit.
    Min,
    Max,
    Auto,
    /// A number or formula.
    Number(String),
    Percent(String),
    Percentile(String),
    Formula(String),
}

/// What may be entered in the cells of some ranges.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Validation {
    /// Formulas are relative to the top left cell of these.
    pub ranges: Vec<CellRange>,
    pub kind: Allowed,
    pub allow_blank: bool,
    /// Whether a list shows its drop-down button.
    pub dropdown: bool,
    /// Shown while a cell is selected.
    pub prompt: Option<Message>,
    /// Whether entries that are not allowed are answered at all.
    pub checks: bool,
    pub severity: Severity,
    /// Shown in place of the standard words.
    pub error: Option<Message>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Message {
    pub title: String,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Severity {
    /// The entry is refused.
    #[default]
    Stop,
    /// The user is asked.
    Warning,
    Information,
}

/// Formulas are without the leading `=`.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Allowed {
    #[default]
    Any,
    /// `"a,b,c"` with its quotes, or a formula that gives a range.
    List(String),
    Whole(Bounds),
    Decimal(Bounds),
    Date(Bounds),
    Time(Bounds),
    TextLength(Bounds),
    Custom(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bounds {
    pub op: Relation,
    pub a: String,
    pub b: Option<String>,
}

/// A note on a cell, or a comment that can be answered.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Comment {
    pub author: String,
    pub text: String,
    /// What a comment has and a note has not.
    pub thread: Option<Thread>,
}

/// When a comment was written, the replies and whether it is settled.
#[derive(Clone, Debug, PartialEq)]
pub struct Thread {
    pub id: CommentId,
    /// Milliseconds since 1970, UTC.
    pub created: i64,
    pub resolved: bool,
    pub replies: Vec<Remark>,
}

/// The top left cell of the ranges, which formulas are relative to.
pub fn origin(ranges: &[CellRange]) -> CellRef {
    let row = ranges.iter().map(|r| r.top).min();
    let col = ranges.iter().map(|r| r.left).min();
    CellRef {
        row: row.unwrap_or(0),
        col: col.unwrap_or(0),
    }
}

impl Rule {
    pub fn covers(&self, at: CellRef) -> bool {
        self.ranges.iter().any(|r| r.contains(at))
    }

    /// Every formula in the rule.
    pub fn formulas_mut(&mut self) -> Vec<&mut String> {
        fn stop(s: &mut Stop) -> Option<&mut String> {
            match s {
                Stop::Number(f) | Stop::Percent(f) | Stop::Percentile(f) | Stop::Formula(f) => {
                    Some(f)
                }
                Stop::Min | Stop::Max | Stop::Auto => None,
            }
        }
        match &mut self.kind {
            RuleKind::Compare { a, b, .. } => std::iter::once(a).chain(b).collect(),
            RuleKind::Formula(f) => vec![f],
            RuleKind::Scale(list) => list.iter_mut().filter_map(|(s, _)| stop(s)).collect(),
            RuleKind::Bar { min, max, .. } => [min, max].into_iter().filter_map(stop).collect(),
            RuleKind::Icons { stops, .. } => stops.iter_mut().filter_map(stop).collect(),
            _ => Vec::new(),
        }
    }
}

impl Relation {
    /// The operator in a formula; `None` for the two with two bounds.
    pub fn sign(self) -> Option<&'static str> {
        Some(match self {
            Relation::Equal => "=",
            Relation::NotEqual => "<>",
            Relation::Less => "<",
            Relation::LessOrEqual => "<=",
            Relation::Greater => ">",
            Relation::GreaterOrEqual => ">=",
            Relation::Between | Relation::NotBetween => return None,
        })
    }

    /// The comparison of `value` with the bounds, as a formula.
    pub fn formula(self, value: &str, a: &str, b: Option<&str>) -> String {
        let b = b.unwrap_or(a);
        match self.sign() {
            Some(sign) => format!("{value}{sign}({a})"),
            None => {
                let inside = format!("AND({value}>=MIN({a},{b}),{value}<=MAX({a},{b}))");
                match self {
                    Relation::NotBetween => format!("NOT({inside})"),
                    _ => inside,
                }
            }
        }
    }
}

impl RuleKind {
    /// The condition as a formula about the cell named `cell`; `None` for
    /// kinds that look at all cells of the rule.
    pub fn condition(&self, cell: &str) -> Option<String> {
        Some(match self {
            RuleKind::Compare { op, a, b } => op.formula(cell, a, b.as_deref()),
            RuleKind::Formula(f) => f.clone(),
            RuleKind::Text { op, text } => {
                let t = format!("\"{}\"", text.replace('"', "\"\""));
                match op {
                    TextTest::Contains => format!("NOT(ISERROR(SEARCH({t},{cell})))"),
                    TextTest::NotContains => format!("ISERROR(SEARCH({t},{cell}))"),
                    TextTest::Begins => format!("LEFT({cell},LEN({t}))={t}"),
                    TextTest::Ends => format!("RIGHT({cell},LEN({t}))={t}"),
                }
            }
            RuleKind::Blank(true) => format!("LEN(TRIM({cell}))=0"),
            RuleKind::Blank(false) => format!("LEN(TRIM({cell}))>0"),
            RuleKind::Error(true) => format!("ISERROR({cell})"),
            RuleKind::Error(false) => format!("NOT(ISERROR({cell}))"),
            RuleKind::Dates(period) => {
                let day = format!("ROUNDDOWN({cell},0)");
                let month = |by: &str| {
                    let other = format!("EDATE(TODAY(),{by})");
                    format!("AND(MONTH({cell})=MONTH({other}),YEAR({cell})=YEAR({other}))")
                };
                match period.as_str() {
                    "today" => format!("FLOOR({cell},1)=TODAY()"),
                    "yesterday" => format!("FLOOR({cell},1)=TODAY()-1"),
                    "tomorrow" => format!("FLOOR({cell},1)=TODAY()+1"),
                    "last7Days" => {
                        format!("AND(TODAY()-FLOOR({cell},1)<=6,FLOOR({cell},1)<=TODAY())")
                    }
                    "lastWeek" => format!(
                        "AND(TODAY()-{day}>=(WEEKDAY(TODAY())),TODAY()-{day}<(WEEKDAY(TODAY())+7))"
                    ),
                    "thisWeek" => format!(
                        "AND(TODAY()-{day}<=WEEKDAY(TODAY())-1,{day}-TODAY()<=7-WEEKDAY(TODAY()))"
                    ),
                    "nextWeek" => format!(
                        "AND({day}-TODAY()>(7-WEEKDAY(TODAY())),{day}-TODAY()<(15-WEEKDAY(TODAY())))"
                    ),
                    "lastMonth" => month("0-1"),
                    "thisMonth" => month("0"),
                    "nextMonth" => month("0+1"),
                    _ => return None,
                }
            }
            _ => return None,
        })
    }
}

impl Validation {
    pub fn covers(&self, at: CellRef) -> bool {
        self.ranges.iter().any(|r| r.contains(at))
    }

    /// Every formula in it.
    pub fn formulas_mut(&mut self) -> Vec<&mut String> {
        match &mut self.kind {
            Allowed::Any => Vec::new(),
            Allowed::List(f) | Allowed::Custom(f) => vec![f],
            Allowed::Whole(b)
            | Allowed::Decimal(b)
            | Allowed::Date(b)
            | Allowed::Time(b)
            | Allowed::TextLength(b) => std::iter::once(&mut b.a).chain(&mut b.b).collect(),
        }
    }
}

/// Takes `cut` out of `ranges`.
pub fn cut_ranges(ranges: &mut Vec<CellRange>, cut: CellRange) {
    let old = std::mem::take(ranges);
    for r in old {
        if !r.intersects(&cut) {
            ranges.push(r);
            continue;
        }
        let (top, bottom) = (r.top.max(cut.top), r.bottom.min(cut.bottom));
        if r.top < cut.top {
            let bottom = cut.top - 1;
            ranges.push(CellRange { bottom, ..r });
        }
        if r.left < cut.left {
            let right = cut.left - 1;
            ranges.push(CellRange {
                top,
                bottom,
                right,
                ..r
            });
        }
        if r.right > cut.right {
            let left = cut.right + 1;
            ranges.push(CellRange {
                top,
                bottom,
                left,
                ..r
            });
        }
        if r.bottom > cut.bottom {
            let top = cut.bottom + 1;
            ranges.push(CellRange { top, ..r });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutting_leaves_the_cells_around() {
        let r = |top, left, bottom, right| CellRange {
            top,
            left,
            bottom,
            right,
        };
        let mut list = vec![r(0, 0, 9, 4), r(20, 0, 20, 0)];
        cut_ranges(&mut list, r(3, 1, 5, 2));
        for row in 0..21 {
            for col in 0..5 {
                let at = CellRef { row, col };
                let was = row < 10 || (row == 20 && col == 0);
                let cut = (3..=5).contains(&row) && (1..=2).contains(&col);
                let count = list.iter().filter(|r| r.contains(at)).count();
                assert_eq!(count, usize::from(was && !cut), "{at:?}");
            }
        }
        cut_ranges(&mut list, r(0, 0, 30, 30));
        assert!(list.is_empty());
    }
}
