//! Why cells show errors: the part of the formula that fails, the cell the
//! error comes from and the values that cause it.

use std::collections::{BTreeMap, BTreeSet};

use ed_formula::{BinaryOp, Expr, RefTarget, Reference, parse};
use ed_model::sheet::{CellRef, CellValue};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::arrange::visit;
use super::{OUTLINE_TEXT_CHARS, Tools, cells_in, clip, has_content, used_extent, value_json};
use crate::address::{Range, find_sheet, parse_place, range_name};
use crate::formula::Source;

/// Most causes explained in one answer.
const MAX_CAUSES: usize = 25;
/// Most error cells looked at.
const MAX_ERRORS: usize = 2_000;
/// How far an error is followed from cell to cell.
const MAX_STEPS: usize = 50;
/// Most cells of a lookup range that are compared.
const MAX_SEARCHED: usize = 5_000;
const MAX_NAMED: usize = 10;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ExplainArgs {
    #[serde(default)]
    range: Option<String>,
}

const LOOKUPS: [&str; 6] = ["VLOOKUP", "HLOOKUP", "XLOOKUP", "LOOKUP", "MATCH", "XMATCH"];

type Place = (usize, CellRef);

impl Tools<'_> {
    pub(super) fn explain_errors(&self, args: ExplainArgs) -> Result<Value, String> {
        let wb = &self.scratch;
        let areas = match &args.range {
            Some(text) => vec![parse_place(text, wb, self.default_sheet)?],
            None => (0..wb.sheets.len())
                .filter_map(|sheet| {
                    let (first, last) = used_extent(&wb.sheets[sheet])?;
                    Some(Range { sheet, first, last })
                })
                .collect(),
        };
        let errors: Vec<Place> = areas
            .iter()
            .flat_map(|a| cells_in(&wb.sheets[a.sheet], a).map(|(at, c)| ((a.sheet, at), c)))
            .filter(|(_, c)| matches!(c.value, CellValue::Error(_)))
            .map(|(place, _)| place)
            .take(MAX_ERRORS)
            .collect();
        if errors.is_empty() {
            return Ok(json!({"errors": [], "note": "No cell shows an error here."}));
        }
        let source = Source::new(wb);
        let mut roots: BTreeMap<Place, Vec<String>> = BTreeMap::new();
        for place in &errors {
            let root = self.root(&source, *place);
            let broken = roots.entry(root).or_default();
            if root != *place {
                broken.push(self.name(*place));
            }
        }
        let count = roots.len();
        let list: Vec<Value> = roots
            .into_iter()
            .take(MAX_CAUSES)
            .map(|(place, mut broken)| {
                let mut out = self.explain(&source, place);
                if !broken.is_empty() {
                    out.insert("breaks_cells".into(), json!(broken.len()));
                    broken.truncate(MAX_NAMED);
                    out.insert("breaks".into(), json!(broken));
                }
                Value::Object(out)
            })
            .collect();
        let mut out = json!({"cells_with_errors": errors.len(), "errors": list});
        if count > MAX_CAUSES {
            out["note"] = json!(format!(
                "The first {MAX_CAUSES} of {count} causes are shown. Fix these, then call explain_errors again."
            ));
        }
        Ok(out)
    }

    fn name(&self, (sheet, at): Place) -> String {
        let range = Range {
            sheet,
            first: at,
            last: at,
        };
        range_name(&self.scratch, &range)
    }

    fn formula_at(&self, (sheet, at): Place) -> Option<Expr> {
        parse(
            self.scratch
                .sheets
                .get(sheet)?
                .cells
                .get(&at)?
                .formula
                .as_ref()?,
        )
        .ok()
    }

    fn value_of(&self, (sheet, at): Place) -> CellValue {
        let sheet = self.scratch.sheets.get(sheet);
        let cell = sheet.and_then(|s| s.cells.get(&at));
        cell.map(|c| c.value.clone()).unwrap_or_default()
    }

    /// The cell an error first appears in.
    fn root(&self, source: &Source<'_>, from: Place) -> Place {
        let mut seen = BTreeSet::from([from]);
        let mut place = from;
        for _ in 0..MAX_STEPS {
            let next = self
                .formula_at(place)
                .and_then(|f| self.source_cell(source, self.failing(source, &f, place), place));
            match next {
                Some(next) if seen.insert(next) => place = next,
                _ => break,
            }
        }
        place
    }

    fn evaluate(&self, source: &Source<'_>, expr: &Expr, (sheet, at): Place) -> CellValue {
        source.evaluate(&expr.to_formula(), sheet, at, self.now)
    }

    /// The innermost part of a formula that gives its error.
    fn failing<'e>(&self, source: &Source<'_>, expr: &'e Expr, place: Place) -> &'e Expr {
        let mut part = expr;
        loop {
            let error = self.evaluate(source, part, place);
            if !matches!(error, CellValue::Error(_)) {
                return part;
            }
            let inner: Vec<&Expr> = match part {
                Expr::Paren(x) | Expr::Unary(_, x) | Expr::Percent(x) => vec![x],
                Expr::Binary { first, rest } => std::iter::once(&**first)
                    .chain(rest.iter().map(|(_, x)| x))
                    .collect(),
                // Variables have no value outside of these.
                Expr::Call { name, .. } if has_variables(name) => return part,
                // Only the branch that is taken counts.
                Expr::Call { name, args } if name == "IF" && args.len() > 1 => {
                    let test = self.evaluate(source, &args[0], place);
                    let taken = match test {
                        CellValue::Error(_) => 0,
                        CellValue::Bool(false) | CellValue::Empty => 2,
                        CellValue::Number(0.0) => 2,
                        _ => 1,
                    };
                    args.get(taken).into_iter().collect()
                }
                Expr::Call { args, .. } => args.iter().collect(),
                _ => return part,
            };
            let next = inner
                .into_iter()
                .find(|x| self.evaluate(source, x, place) == error);
            match next {
                Some(x) => part = x,
                None => return part,
            }
        }
    }

    fn area(&self, r: &Reference, own: usize) -> Option<Range> {
        let index = |name: &str| find_sheet(&self.scratch, name).map(|i| i as u32);
        let a = r.area(own as u32, &index)?;
        let range = Range {
            sheet: a.sheet as usize,
            first: CellRef {
                row: a.first_row,
                col: a.first_col,
            },
            last: CellRef {
                row: a.last_row,
                col: a.last_col,
            },
        };
        let extent = used_extent(self.scratch.sheets.get(range.sheet)?)?;
        clip(&range, extent)
    }

    /// The cells a lookup searches, and the value it looks for.
    fn searched(
        &self,
        source: &Source<'_>,
        part: &Expr,
        place: Place,
    ) -> Option<(CellValue, Option<Range>)> {
        let Expr::Call { name, args } = part else {
            return None;
        };
        let name = name.trim_start_matches("_XLFN.");
        let (true, [wanted, Expr::Ref(list), ..]) = (LOOKUPS.contains(&name), args.as_slice())
        else {
            return None;
        };
        let mut area = self.area(list, place.0);
        if let Some(area) = &mut area {
            match name {
                "VLOOKUP" => area.last.col = area.first.col,
                "HLOOKUP" => area.last.row = area.first.row,
                _ => {}
            }
        }
        Some((self.evaluate(source, wanted, place), area))
    }

    /// The first cell among those `part` uses that gives it its error.
    fn source_cell(&self, source: &Source<'_>, part: &Expr, place: Place) -> Option<Place> {
        let error = self.evaluate(source, part, place);
        // Of a lookup that finds nothing, only the value looked for counts.
        let missing = self
            .searched(source, part, place)
            .is_some_and(|(value, area)| {
                let found = area.is_some_and(|a| {
                    let mut cells = cells_in(&self.scratch.sheets[a.sheet], &a);
                    cells.any(|(_, c)| c.value == value)
                });
                !found && !matches!(value, CellValue::Error(_))
            });
        if missing {
            return None;
        }
        let mut found = None;
        for r in references(part) {
            let Some(area) = self.area(&r, place.0) else {
                continue;
            };
            let mut cells = cells_in(&self.scratch.sheets[area.sheet], &area);
            found = found.or_else(|| {
                let (at, _) = cells.find(|(at, c)| {
                    matches!(c.value, CellValue::Error(_))
                        && c.value == error
                        && (area.sheet, *at) != place
                })?;
                Some((area.sheet, at))
            });
        }
        found
    }

    fn explain(&self, source: &Source<'_>, place: Place) -> Map<String, Value> {
        let mut out = Map::new();
        out.insert("cell".into(), json!(self.name(place)));
        let error = match self.value_of(place) {
            CellValue::Error(e) => e,
            _ => String::new(),
        };
        out.insert("error".into(), json!(error));
        let Some(formula) = self.formula_at(place) else {
            out.insert(
                "because".into(),
                json!("The error itself stands in the cell; there is no formula to repair."),
            );
            return out;
        };
        out.insert(
            "formula".into(),
            json!(format!("={}", formula.to_formula())),
        );
        let now = self.evaluate(source, &formula, place);
        if !matches!(now, CellValue::Error(_)) {
            out.insert(
                "because".into(),
                json!("The formula works now: the error goes away when it is calculated again."),
            );
            out.insert("value_now".into(), value_json(&now, OUTLINE_TEXT_CHARS));
            return out;
        }
        let part = self.failing(source, &formula, place);
        if *part != formula {
            out.insert("failing_part".into(), json!(part.to_formula()));
        }
        let because = self.because(source, part, &now, place, &mut out);
        out.insert("because".into(), json!(because));
        let mut values = Map::new();
        for r in references(part) {
            if let RefTarget::Cell(c) = r.target
                && values.len() < MAX_NAMED
                && let Some(area) = r.area(place.0 as u32, &|n| {
                    find_sheet(&self.scratch, n).map(|i| i as u32)
                })
            {
                let at = CellRef {
                    row: c.row,
                    col: c.col,
                };
                let value = self.value_of((area.sheet as usize, at));
                values.insert(r.to_string(), value_json(&value, OUTLINE_TEXT_CHARS));
            }
        }
        if !values.is_empty() {
            out.insert("values".into(), Value::Object(values));
        }
        out
    }

    fn because(
        &self,
        source: &Source<'_>,
        part: &Expr,
        error: &CellValue,
        place: Place,
        out: &mut Map<String, Value>,
    ) -> String {
        let CellValue::Error(error) = error else {
            return String::new();
        };
        let mut lost = part.to_formula().contains("#REF!");
        visit(&mut part.clone(), &mut |r| {
            lost |= r.target == RefTarget::Invalid;
        });
        if lost {
            return "It refers to cells that were deleted. Put the right address in place of #REF!."
                .into();
        }
        match (error.as_str(), part) {
            ("#DIV/0!", Expr::Binary { first: _, rest }) => {
                let divisor = rest.iter().filter(|(op, _)| *op == BinaryOp::Div).find(|(_, x)| {
                    let value = self.evaluate(source, x, place);
                    matches!(value, CellValue::Number(0.0) | CellValue::Empty)
                });
                let what = divisor.map_or("the divisor".into(), |(_, x)| x.to_formula());
                format!("{what} is 0 or empty, and nothing can be divided by 0.")
            }
            ("#DIV/0!", Expr::Call { name, .. }) => format!(
                "{name} found no numbers to work with: the cells are empty, hold text, or none fits the condition."
            ),
            ("#VALUE!", Expr::Binary { first, rest }) => {
                let operands = std::iter::once(&**first).chain(rest.iter().map(|(_, x)| x));
                let texts: Vec<String> = operands
                    .filter_map(|x| match self.evaluate(source, x, place) {
                        CellValue::Text(t) => {
                            let shown: String = t.chars().take(OUTLINE_TEXT_CHARS).collect();
                            Some(format!("{} is the text \"{shown}\"", x.to_formula()))
                        }
                        _ => None,
                    })
                    .collect();
                match texts.as_slice() {
                    [] => "A value has the wrong kind for this calculation.".into(),
                    t => format!("{}, and text cannot be calculated with.", t.join(" and ")),
                }
            }
            ("#N/A", Expr::Call { name, args }) => {
                match (self.searched(source, part, place), args.first()) {
                    (Some((value, area)), Some(wanted)) => {
                        self.not_found(value, area, wanted, out)
                    }
                    _ => format!("{name} found no value."),
                }
            }
            ("#NAME?", _) => format!(
                "{} is not a function or a name this workbook knows. Look for a spelling mistake, or text without quotes.",
                part.to_formula()
            ),
            ("#REF!", _) => {
                "It reaches outside the cells it was given, such as a column number larger than the table is wide."
                    .into()
            }
            ("#NUM!", _) => "The numbers are outside of what this calculation allows.".into(),
            ("#SPILL!", _) => {
                "The formula fills several cells, and some of them are not empty.".into()
            }
            ("#VALUE!", _) => "An argument has the wrong kind, such as text in place of a number, or ranges of different sizes.".into(),
            _ => "The cells it uses give this error.".into(),
        }
    }

    /// Why a lookup finds nothing.
    fn not_found(
        &self,
        value: CellValue,
        area: Option<Range>,
        wanted: &Expr,
        out: &mut Map<String, Value>,
    ) -> String {
        out.insert("looked_for".into(), value_json(&value, OUTLINE_TEXT_CHARS));
        if matches!(value, CellValue::Empty) || value == CellValue::Text(String::new()) {
            return format!(
                "{} is empty, so there is nothing to look for.",
                wanted.to_formula()
            );
        }
        let Some(area) = area else {
            return "The cells it searches are empty.".into();
        };
        let searched = range_name(&self.scratch, &area);
        out.insert("looked_in".into(), json!(searched));
        let cells = || {
            cells_in(&self.scratch.sheets[area.sheet], &area)
                .filter(|(_, c)| has_content(c))
                .take(MAX_SEARCHED)
        };
        let text = shown(&value);
        let tidy = |t: &str| {
            t.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
        };
        for (at, c) in cells() {
            let there = self.name((area.sheet, at));
            if c.value == value {
                return format!(
                    "{there} holds this value, so the way of searching is wrong. For an exact match give FALSE to VLOOKUP and HLOOKUP, or 0 to MATCH."
                );
            }
            if shown(&c.value).trim() == text.trim()
                && matches!(c.value, CellValue::Text(_)) != matches!(value, CellValue::Text(_))
            {
                let (a, b) = match value {
                    CellValue::Text(_) => ("text", "a number"),
                    _ => ("a number", "text"),
                };
                return format!(
                    "{there} holds the same, but the value looked for is {a} and the one there is {b}. Give both the same kind."
                );
            }
            if tidy(&shown(&c.value)) == tidy(&text) {
                return format!("{there} differs only by spaces. Remove them or use TRIM.");
            }
        }
        let mut near: Vec<(usize, String, String)> = cells()
            .filter_map(|(at, c)| {
                let CellValue::Text(t) = &c.value else {
                    return None;
                };
                let far = distance(&tidy(t), &tidy(&text))?;
                Some((far, self.name((area.sheet, at)), t.clone()))
            })
            .collect();
        near.sort();
        near.truncate(3);
        if near.is_empty() {
            return format!("The value is not in {searched}.");
        }
        let all: Vec<Value> = near
            .into_iter()
            .map(|(_, cell, text)| json!({"cell": cell, "value": text}))
            .collect();
        out.insert("closest".into(), json!(all));
        format!("The value is not in {searched}, but one spelled nearly the same is.")
    }
}

fn shown(value: &CellValue) -> String {
    match value {
        CellValue::Text(t) => t.clone(),
        CellValue::Number(n) => ed_formula::number_to_text(*n),
        CellValue::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

fn has_variables(name: &str) -> bool {
    let name = name.trim_start_matches("_XLFN.");
    let all = [
        "LET",
        "LAMBDA",
        "MAP",
        "REDUCE",
        "SCAN",
        "BYROW",
        "BYCOL",
        "MAKEARRAY",
        "()",
    ];
    all.contains(&name)
}

fn references(expr: &Expr) -> Vec<Reference> {
    let mut all = Vec::new();
    visit(&mut expr.clone(), &mut |r| all.push(r.clone()));
    all
}

/// How many letters differ, if they are few for the length of the texts.
fn distance(a: &str, b: &str) -> Option<usize> {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let most = (a.len().min(b.len()) / 3).min(3);
    if most == 0 || a.len() > 60 || a.len().abs_diff(b.len()) > most {
        return None;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let change = corner + usize::from(x != y);
            corner = row[j + 1];
            row[j + 1] = change.min(row[j] + 1).min(corner + 1);
        }
    }
    Some(row[b.len()]).filter(|d| *d <= most)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_spellings() {
        assert_eq!(distance("sugar", "suger"), Some(1));
        assert_eq!(distance("bananna", "banana"), Some(1));
        assert_eq!(distance("tea", "pen"), None);
        assert_eq!(distance("काठमाडौं", "काठमाडौ"), Some(1));
        assert_eq!(distance("", "a"), None);
    }
}
