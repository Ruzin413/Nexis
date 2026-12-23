//! Mail merge: one text for many people. The people are in a list outside
//! the document; what is in the text are fields such as
//! `MERGEFIELD First_Name`, which are worked out here for one person.
//!
//! In a code, a field inside another one stands between [`FIELD_IN`] and
//! [`FIELD_OUT`], and its last result after [`FIELD_SHOWS`].

use std::cmp::Ordering;
use std::collections::BTreeSet;

use super::*;

mod address;
mod code;
mod query;
mod values;

pub use address::{ADDRESS_PARTS, ADDRESS_SHAPES, AddressPart, AddressShape, GREETINGS};
pub use code::{MergeRow, MergeRule, MergeStep, RuleKind, merge_field_code, unresolved};
pub(crate) use code::{columns_named, is_merge_field, may_vanish};

pub const FIELD_IN: char = '\u{13}';
pub const FIELD_SHOWS: char = '\u{14}';
pub const FIELD_OUT: char = '\u{15}';

/// What is made for the people.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MergeKind {
    #[default]
    Letters,
    /// The text of e-mails. Nothing is ever sent from here.
    Email,
    Envelopes,
    Labels,
    /// All people in one text, one below the other.
    Directory,
}

/// The file with the list of people.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergeSource {
    pub path: String,
    /// The sheet of a workbook, without a `$`; nothing for a text file.
    pub table: String,
}

/// One condition on a column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MergeTest {
    #[default]
    Is,
    IsNot,
    Less,
    More,
    AtMost,
    AtLeast,
    Empty,
    Filled,
    Contains,
    Lacks,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergeFilter {
    pub column: String,
    pub test: MergeTest,
    pub value: String,
    /// The column has numbers, for the program that reads the file.
    pub number: bool,
    /// Joined to the condition before it with "or" instead of "and".
    pub or: bool,
}

/// How a document goes with its list of people.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MailMerge {
    pub kind: MergeKind,
    pub source: Option<MergeSource>,
    /// The column for a part of an address, by its place in
    /// [`ADDRESS_PARTS`], where the user has chosen; nothing for none.
    pub parts: BTreeMap<usize, String>,
    /// The columns of the list when it was chosen, for the file; nothing
    /// for a document of another program.
    pub columns: Vec<String>,
    pub filters: Vec<MergeFilter>,
    /// Columns to sort by, and whether downwards.
    pub sort: Vec<(String, bool)>,
    /// The [`Recipients::tag`]s of people who get nothing.
    pub left_out: BTreeSet<u64>,
    /// Whose text is shown, counted from 0 among those chosen.
    pub at: usize,
    /// The text shows what is in the list instead of the names of the
    /// fields.
    pub preview: bool,
    /// What the file asks for, when we do not understand it.
    pub other_query: Option<String>,
    /// Its markup, for what else is in it.
    pub origin: Option<Arc<str>>,
}

/// The list of people: names of columns, and a row for each.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recipients {
    columns: Vec<String>,
    keys: Vec<String>,
    rows: Vec<Vec<String>>,
    /// Numbers and days whose cells show them in another way, by row and
    /// column.
    exact: HashMap<(usize, usize), String>,
}

/// The names of columns are the same whatever stands between their words.
fn key(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.trim().chars() {
        // Signs on letters of Devanagari are part of the word.
        if c.is_alphanumeric() || ('\u{900}'..='\u{97F}').contains(&c) || c == '\u{200D}' {
            out.extend(c.to_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    out.trim_matches('_').to_string()
}

impl Recipients {
    /// Rows may be shorter than the names. Columns without a name get one.
    pub fn new(columns: Vec<String>, mut rows: Vec<Vec<String>>) -> Self {
        let mut names: Vec<String> = Vec::with_capacity(columns.len());
        let mut keys: Vec<String> = Vec::with_capacity(columns.len());
        for (i, name) in columns.iter().enumerate() {
            let name = match name.trim() {
                "" => format!("Column {}", i + 1),
                name => name.to_string(),
            };
            let mut names_like = (1..).map(|n| match n {
                1 => name.clone(),
                n => format!("{name} {n}"),
            });
            let free = |n: &String| !keys.contains(&key(n));
            let name = names_like.find(free).unwrap_or(name);
            keys.push(key(&name));
            names.push(name);
        }
        for row in &mut rows {
            row.resize(names.len(), String::new());
        }
        Recipients {
            columns: names,
            keys,
            rows,
            exact: HashMap::new(),
        }
    }

    /// What a cell holds when it shows a number or day in another way: a
    /// plain number, or a day such as `2026-12-22`.
    pub fn set_exact(&mut self, row: usize, column: usize, value: String) {
        self.exact.insert((row, column), value);
    }

    pub fn columns(&self) -> &[String] {
        &self.columns
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn row(&self, row: usize) -> &[String] {
        self.rows.get(row).map_or(&[], Vec::as_slice)
    }

    pub fn value(&self, row: usize, column: usize) -> &str {
        self.row(row).get(column).map_or("", String::as_str)
    }

    fn exact(&self, row: usize, column: usize) -> &str {
        let exact = self.exact.get(&(row, column));
        exact.map_or_else(|| self.value(row, column), String::as_str)
    }

    /// The column a field names; `First_Name` is `First Name`.
    pub fn column(&self, name: &str) -> Option<usize> {
        let name = key(name);
        self.keys.iter().position(|k| *k == name)
    }

    /// Whether every cell of a column that has something has a number.
    pub fn is_number(&self, column: usize) -> bool {
        let mut any = false;
        (0..self.len()).all(|r| match self.exact(r, column).trim() {
            "" => true,
            v => {
                any = true;
                values::number(v).is_some()
            }
        }) && any
    }

    /// Tells a person from the others by what is in the row, wherever in
    /// the list it is.
    pub fn tag(&self, row: usize) -> u64 {
        // FNV-1a: it is kept in files, so it must never change.
        let mut out = 0xcbf2_9ce4_8422_2325u64;
        for cell in self.row(row) {
            for b in cell.trim().bytes().chain([0xFF]) {
                out = (out ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
            }
        }
        out
    }
}

impl MergeTest {
    /// Whether the value `a` of a person passes, compared with `b`. Case
    /// does not count.
    pub fn holds(self, a: &str, b: &str) -> bool {
        let order = values::compare(a, b);
        let within = || a.to_lowercase().contains(&b.trim().to_lowercase());
        match self {
            MergeTest::Is => order.is_eq(),
            MergeTest::IsNot => order.is_ne(),
            MergeTest::Less => order.is_lt(),
            MergeTest::More => order.is_gt(),
            MergeTest::AtMost => order.is_le(),
            MergeTest::AtLeast => order.is_ge(),
            MergeTest::Empty => a.trim().is_empty(),
            MergeTest::Filled => !a.trim().is_empty(),
            MergeTest::Contains => within(),
            MergeTest::Lacks => !within(),
        }
    }

    /// Whether it is compared with something.
    pub fn takes_value(self) -> bool {
        !matches!(self, MergeTest::Empty | MergeTest::Filled)
    }
}

impl MailMerge {
    fn passes(&self, data: &Recipients, columns: &[Option<usize>], row: usize) -> bool {
        // "And" binds closer than "or".
        let (mut any, mut all) = (false, true);
        for (i, f) in self.filters.iter().enumerate() {
            if f.or && i > 0 {
                any |= all;
                all = true;
            }
            // A column that is gone leaves nobody out.
            all &= columns[i].is_none_or(|c| {
                let holds = |v| f.test.holds(v, &f.value);
                holds(data.value(row, c)) || holds(data.exact(row, c))
            });
        }
        any || all
    }

    /// The rows of the people that the filter lets through, in their order,
    /// also those who are left out one by one.
    pub fn listed(&self, data: &Recipients) -> Vec<usize> {
        let columns: Vec<Option<usize>> = self
            .filters
            .iter()
            .map(|f| data.column(&f.column))
            .collect();
        let mut out: Vec<usize> = (0..data.len())
            .filter(|r| self.passes(data, &columns, *r))
            .collect();
        let by: Vec<(usize, bool)> = self
            .sort
            .iter()
            .filter_map(|(name, down)| Some((data.column(name)?, *down)))
            .collect();
        if !by.is_empty() {
            // Keys once, not for every comparison.
            let keys: HashMap<usize, Vec<values::SortKey>> = out
                .iter()
                .map(|r| {
                    let of = |(c, _): &(usize, bool)| values::SortKey::new(data.exact(*r, *c));
                    (*r, by.iter().map(of).collect())
                })
                .collect();
            out.sort_by(|a, b| {
                let pairs = keys[a].iter().zip(&keys[b]).zip(&by);
                pairs.fold(Ordering::Equal, |o, ((a, b), (_, down))| {
                    o.then_with(|| match down {
                        true => b.cmp(a),
                        false => a.cmp(b),
                    })
                })
            });
        }
        out
    }

    /// The rows of the people who get something, in their order.
    pub fn chosen(&self, data: &Recipients) -> Vec<usize> {
        let mut out = self.listed(data);
        if !self.left_out.is_empty() {
            out.retain(|r| !self.left_out.contains(&data.tag(*r)));
        }
        out
    }

    /// The column for a part of an address: the one the user chose, or that
    /// with a name for it.
    pub fn part_column(&self, data: &Recipients, part: usize) -> Option<usize> {
        match self.parts.get(&part) {
            Some(name) if name.is_empty() => None,
            Some(name) => data.column(name),
            None => address::usual_column(data, part),
        }
    }
}

#[cfg(test)]
mod tests;
