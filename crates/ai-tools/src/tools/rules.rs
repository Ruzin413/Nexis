//! Conditional formatting and data validation.

use ed_formula::column_name;
use ed_model::sheet::{
    Allowed, Bounds, CellRange, CellRef, Look, Message, Relation, Rule, RuleKind, SheetPart, Stop,
    TextTest, Validation, cut_ranges, origin,
};
use ed_model::sheet_ops::{SheetOp, StructureChange};
use serde::Deserialize;
use serde_json::{Value, json};

use super::arrange::cell_range;
use super::{Tools, iso_date};
use crate::address::{cell_name, parse_range, range_name};
use crate::cell_format::parse_color;
use crate::formula::{check_formula, rewrite_formula};

const MAX_RULES: usize = 100;
const MAX_LIST_CHARS: usize = 255;
/// What Excel offers first: dark red on light red.
const BAD: (u32, u32) = (0x9C0006, 0xFFC7CE);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ConditionalArgs {
    #[serde(default)]
    rules: Vec<RuleArgs>,
    #[serde(default)]
    clear: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleArgs {
    range: String,
    when: When,
    #[serde(default)]
    value: Value,
    #[serde(default)]
    value2: Value,
    #[serde(default)]
    fill_color: Option<String>,
    #[serde(default)]
    font_color: Option<String>,
    #[serde(default)]
    bold: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum When {
    Equal,
    NotEqual,
    Greater,
    GreaterOrEqual,
    Less,
    LessOrEqual,
    Between,
    NotBetween,
    Contains,
    NotContains,
    Begins,
    Ends,
    Duplicate,
    Unique,
    Top,
    Bottom,
    TopPercent,
    BottomPercent,
    AboveAverage,
    BelowAverage,
    Blank,
    NotBlank,
    Error,
    Formula,
    ColorScale,
    DataBar,
    Icons,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ValidationArgs {
    rules: Vec<AllowArgs>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AllowArgs {
    range: String,
    allow: Allow,
    #[serde(default)]
    values: Vec<Value>,
    #[serde(default)]
    list_range: Option<String>,
    #[serde(default)]
    min: Value,
    #[serde(default)]
    max: Value,
    #[serde(default)]
    formula: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Allow {
    List,
    Whole,
    Decimal,
    Date,
    TextLength,
    Formula,
    Anything,
}

fn relation(when: When) -> Option<Relation> {
    Some(match when {
        When::Equal => Relation::Equal,
        When::NotEqual => Relation::NotEqual,
        When::Greater => Relation::Greater,
        When::GreaterOrEqual => Relation::GreaterOrEqual,
        When::Less => Relation::Less,
        When::LessOrEqual => Relation::LessOrEqual,
        When::Between => Relation::Between,
        When::NotBetween => Relation::NotBetween,
        _ => return None,
    })
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

impl Tools<'_> {
    /// A number, date, text or formula as a rule holds it: without `=`.
    fn operand(&self, value: &Value, what: &str) -> Result<String, String> {
        match value {
            Value::Number(n) => Ok(n.to_string()),
            Value::String(t) if t.starts_with('=') => check_formula(t, &self.scratch),
            Value::String(t) if !t.is_empty() => Ok(match iso_date(t, self.scratch.date1904) {
                Some(day) => day.to_string(),
                None if t.trim().parse::<f64>().is_ok_and(f64::is_finite) => t.trim().to_owned(),
                None => quoted(t),
            }),
            _ => Err(format!(
                "{what} is missing. Give a number, a text, a date as YYYY-MM-DD or a formula starting with =."
            )),
        }
    }

    fn rule_kind(&self, args: &RuleArgs) -> Result<RuleKind, String> {
        if let Some(op) = relation(args.when) {
            let two = matches!(op, Relation::Between | Relation::NotBetween);
            let b = two
                .then(|| self.operand(&args.value2, "value2"))
                .transpose()?;
            return Ok(RuleKind::Compare {
                op,
                a: self.operand(&args.value, "value")?,
                b,
            });
        }
        let text = |op| match &args.value {
            Value::String(t) if !t.is_empty() => Ok(RuleKind::Text {
                op,
                text: t.clone(),
            }),
            Value::Number(n) => Ok(RuleKind::Text {
                op,
                text: n.to_string(),
            }),
            _ => Err("value is missing. Give the text to look for.".to_owned()),
        };
        let top = |bottom, percent| {
            let count = match &args.value {
                Value::Null => Some(10.0),
                Value::String(t) => t.trim().parse().ok(),
                v => v.as_f64(),
            };
            let most = if percent { 100.0 } else { 1000.0 };
            match count.filter(|n| (1.0..=most).contains(n) && n.fract() == 0.0) {
                Some(n) => Ok(RuleKind::Top {
                    count: n as u32,
                    percent,
                    bottom,
                }),
                None => Err(format!("value must be a whole number from 1 to {most}.")),
            }
        };
        let average = |below| RuleKind::Average {
            below,
            or_equal: false,
            deviations: 0,
        };
        Ok(match args.when {
            When::Contains => text(TextTest::Contains)?,
            When::NotContains => text(TextTest::NotContains)?,
            When::Begins => text(TextTest::Begins)?,
            When::Ends => text(TextTest::Ends)?,
            When::Duplicate => RuleKind::Duplicate,
            When::Unique => RuleKind::Unique,
            When::Top => top(false, false)?,
            When::Bottom => top(true, false)?,
            When::TopPercent => top(false, true)?,
            When::BottomPercent => top(true, true)?,
            When::AboveAverage => average(false),
            When::BelowAverage => average(true),
            When::Blank => RuleKind::Blank(true),
            When::NotBlank => RuleKind::Blank(false),
            When::Error => RuleKind::Error(true),
            When::Formula => match args.value.as_str().map(str::trim) {
                Some(f) if f.starts_with('=') => {
                    RuleKind::Formula(check_formula(f, &self.scratch)?)
                }
                _ => {
                    return Err(
                        "value must be a formula for the first cell of the range, such as =$C2>100."
                            .to_owned(),
                    );
                }
            },
            // Excel's own: red, yellow, green.
            When::ColorScale => RuleKind::Scale(vec![
                (Stop::Min, 0xF8696B),
                (Stop::Percentile("50".into()), 0xFFEB84),
                (Stop::Max, 0x63BE7B),
            ]),
            When::DataBar => {
                let color = args.fill_color.as_deref().map(parse_color).transpose()?;
                RuleKind::Bar {
                    min: Stop::Auto,
                    max: Stop::Auto,
                    color: color.flatten().unwrap_or(0x638EC6),
                    show_value: true,
                }
            }
            When::Icons => RuleKind::Icons {
                set: "3Arrows".into(),
                stops: ["0", "33", "67"]
                    .map(|p| Stop::Percent(p.to_owned()))
                    .to_vec(),
                reverse: false,
                show_value: true,
            },
            _ => return Err("This condition is not known.".to_owned()),
        })
    }

    pub(super) fn conditional_format(&mut self, args: ConditionalArgs) -> Result<Value, String> {
        if args.rules.is_empty() && args.clear.is_empty() {
            return Err("Give at least one rule, or ranges to clear.".to_owned());
        }
        if args.rules.len() > MAX_RULES {
            return Err(format!("One call takes at most {MAX_RULES} rules."));
        }
        let wb = &self.scratch;
        let mut changed: Vec<Option<Vec<Rule>>> = vec![None; wb.sheets.len()];
        let mut done = Vec::new();
        let mut names = Vec::new();
        for text in &args.clear {
            let range = parse_range(text, wb, self.default_sheet)?;
            let rules =
                changed[range.sheet].get_or_insert_with(|| wb.sheets[range.sheet].rules.clone());
            let area = cell_range(&range);
            if !rules
                .iter()
                .flat_map(|r| &r.ranges)
                .any(|r| r.intersects(&area))
            {
                return Err(format!(
                    "{} has no conditional formatting to clear.",
                    range_name(wb, &range)
                ));
            }
            for rule in rules.iter_mut() {
                cut_rule(rule, area);
            }
            rules.retain(|r| !r.ranges.is_empty());
            names.push(range_name(wb, &range));
            done.push(json!({"cleared": range_name(wb, &range)}));
        }
        for (i, rule) in args.rules.iter().enumerate() {
            let range = parse_range(&rule.range, wb, self.default_sheet)?;
            let name = range_name(wb, &range);
            let kind = self
                .rule_kind(rule)
                .map_err(|e| format!("The rule for {name}: {e}"))?;
            let color = |c: &Option<String>| -> Result<Option<u32>, String> {
                Ok(c.as_deref().map(parse_color).transpose()?.flatten())
            };
            let drawn = matches!(
                kind,
                RuleKind::Scale(_) | RuleKind::Bar { .. } | RuleKind::Icons { .. }
            );
            let mut look = Look {
                bold: rule.bold,
                font_color: color(&rule.font_color)?,
                fill_color: color(&rule.fill_color)?,
                ..Look::default()
            };
            if drawn {
                look = Look::default();
            } else if look == Look::default() {
                (look.font_color, look.fill_color) = (Some(BAD.0), Some(BAD.1));
            }
            let mut shown = json!({"range": name, "relative_to": cell_name(range.first)});
            if let Some(fill) = look.fill_color {
                shown["fill_color"] = json!(format!("#{fill:06X}"));
            }
            let rules =
                changed[range.sheet].get_or_insert_with(|| wb.sheets[range.sheet].rules.clone());
            // A new rule goes before the old ones, as in Excel; those of one
            // call keep their order.
            let at = args.rules[..i]
                .iter()
                .filter_map(|r| parse_range(&r.range, wb, self.default_sheet).ok())
                .filter(|r| r.sheet == range.sheet)
                .count();
            rules.insert(
                at.min(rules.len()),
                Rule {
                    ranges: vec![cell_range(&range)],
                    kind,
                    look,
                    stop: false,
                },
            );
            names.push(name);
            done.push(shown);
        }
        let ops = self.part_ops(changed, SheetPart::Rules);
        self.finish(
            "Conditional formatting",
            &names,
            ops,
            json!({"rules": done}),
        )
    }

    fn part_ops<T>(
        &self,
        changed: Vec<Option<Vec<T>>>,
        part: fn(Vec<T>) -> SheetPart,
    ) -> Vec<SheetOp> {
        changed
            .into_iter()
            .enumerate()
            .filter_map(|(sheet, list)| Some((sheet, part(list?))))
            .flat_map(|(sheet, part)| self.changed_parts(sheet, [part]))
            .collect()
    }

    fn finish(
        &mut self,
        what: &str,
        names: &[String],
        ops: Vec<SheetOp>,
        details: Value,
    ) -> Result<Value, String> {
        if ops.is_empty() {
            return Ok(json!({
                "proposed": "nothing",
                "note": "It is already so, so no suggestion was made.",
            }));
        }
        let label = match names {
            [one] => format!("{what} on {one}"),
            [one, ..] => format!("{what} on {one} and {} more ranges", names.len() - 1),
            [] => what.to_owned(),
        };
        let id = self.propose(label.clone(), ops)?;
        Ok(self.proposed(id, &label, details))
    }

    fn allowed(&self, rule: &AllowArgs) -> Result<Allowed, String> {
        let bounds = || -> Result<Bounds, String> {
            let end = |v: &Value, what| match v {
                Value::Null => Ok(None),
                v => self.operand(v, what).map(Some),
            };
            Ok(match (end(&rule.min, "min")?, end(&rule.max, "max")?) {
                (Some(a), Some(b)) => Bounds {
                    op: Relation::Between,
                    a,
                    b: Some(b),
                },
                (Some(a), None) => Bounds {
                    op: Relation::GreaterOrEqual,
                    a,
                    b: None,
                },
                (None, Some(a)) => Bounds {
                    op: Relation::LessOrEqual,
                    a,
                    b: None,
                },
                (None, None) => {
                    return Err("Give min, max or both.".to_owned());
                }
            })
        };
        Ok(match rule.allow {
            Allow::Anything => Allowed::Any,
            Allow::Whole => Allowed::Whole(bounds()?),
            Allow::Decimal => Allowed::Decimal(bounds()?),
            Allow::Date => Allowed::Date(bounds()?),
            Allow::TextLength => Allowed::TextLength(bounds()?),
            Allow::Formula => match rule.formula.as_deref().map(str::trim) {
                Some(f) if f.starts_with('=') => Allowed::Custom(check_formula(f, &self.scratch)?),
                _ => {
                    return Err(
                        "formula must hold a formula for the first cell of the range, such as =LEN(A2)=5."
                            .to_owned(),
                    );
                }
            },
            Allow::List => match (&rule.list_range, rule.values.as_slice()) {
                (Some(text), []) => {
                    let list = parse_range(text, &self.scratch, self.default_sheet)?;
                    if list.rows() > 1 && list.cols() > 1 {
                        return Err("list_range must be one column or one row.".to_owned());
                    }
                    let sheet = &self.scratch.sheets[list.sheet].name;
                    let corner = |at: CellRef| format!("${}${}", column_name(at.col), at.row + 1);
                    let text = format!(
                        "'{}'!{}:{}",
                        sheet.replace('\'', "''"),
                        corner(list.first),
                        corner(list.last)
                    );
                    Allowed::List(check_formula(&text, &self.scratch)?)
                }
                (None, values @ [_, ..]) => {
                    let texts: Vec<String> = values
                        .iter()
                        .map(|v| match v {
                            Value::String(t) => t.trim().to_owned(),
                            v => v.to_string(),
                        })
                        .collect();
                    if let Some(bad) = texts.iter().find(|t| t.is_empty() || t.contains(',')) {
                        return Err(format!(
                            "'{bad}' cannot be in values, which are kept with commas between them. Write the values in cells and give their address in list_range."
                        ));
                    }
                    let all = texts.join(",");
                    if all.encode_utf16().count() > MAX_LIST_CHARS {
                        return Err(format!(
                            "The values are longer than {MAX_LIST_CHARS} characters together. Write them in cells and give their address in list_range."
                        ));
                    }
                    Allowed::List(quoted(&all))
                }
                _ => {
                    return Err(
                        "A list needs either values, such as [\"Yes\", \"No\"], or list_range, the cells that hold them."
                            .to_owned(),
                    );
                }
            },
        })
    }

    pub(super) fn validate_cells(&mut self, args: ValidationArgs) -> Result<Value, String> {
        if args.rules.is_empty() || args.rules.len() > MAX_RULES {
            return Err(format!("Give between 1 and {MAX_RULES} rules."));
        }
        let wb = &self.scratch;
        let mut changed: Vec<Option<Vec<Validation>>> = vec![None; wb.sheets.len()];
        let mut names = Vec::new();
        for rule in &args.rules {
            let range = parse_range(&rule.range, wb, self.default_sheet)?;
            let name = range_name(wb, &range);
            let kind = self
                .allowed(rule)
                .map_err(|e| format!("The rule for {name}: {e}"))?;
            let area = cell_range(&range);
            let list = changed[range.sheet]
                .get_or_insert_with(|| wb.sheets[range.sheet].validations.clone());
            // A cell has one validation; the new one takes its place.
            for old in list.iter_mut() {
                cut_validation(old, area);
            }
            list.retain(|v| !v.ranges.is_empty());
            if kind != Allowed::Any {
                let message = rule.message.as_deref().map(str::trim);
                list.push(Validation {
                    ranges: vec![area],
                    kind,
                    allow_blank: true,
                    dropdown: true,
                    checks: true,
                    error: message.filter(|t| !t.is_empty()).map(|t| Message {
                        title: String::new(),
                        text: t.chars().take(MAX_LIST_CHARS).collect(),
                    }),
                    ..Validation::default()
                });
            }
            names.push(name);
        }
        let ops = self.part_ops(changed, SheetPart::Validations);
        let details = json!({
            "ranges": names,
            "note": "Checks what is entered from now on; values already there are not checked.",
        });
        self.finish("Data validation", &names, ops, details)
    }
}

/// Takes `cut` out of the ranges. Formulas are relative to the top left cell,
/// so they are rewritten where that one changes.
fn cut_rule(rule: &mut Rule, cut: CellRange) {
    let old = origin(&rule.ranges);
    cut_ranges(&mut rule.ranges, cut);
    let new = origin(&rule.ranges);
    if !rule.ranges.is_empty() {
        follow(rule.formulas_mut(), old, new);
    }
}

fn cut_validation(rule: &mut Validation, cut: CellRange) {
    let old = origin(&rule.ranges);
    cut_ranges(&mut rule.ranges, cut);
    let new = origin(&rule.ranges);
    if !rule.ranges.is_empty() {
        follow(rule.formulas_mut(), old, new);
    }
}

fn follow(formulas: Vec<&mut String>, old: CellRef, new: CellRef) {
    let by = StructureChange::Copied {
        rows: i64::from(new.row) - i64::from(old.row),
        cols: i64::from(new.col) - i64::from(old.col),
    };
    if old == new {
        return;
    }
    for f in formulas {
        if let Some(moved) = rewrite_formula(f, "", &by) {
            *f = moved;
        }
    }
}
