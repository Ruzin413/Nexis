//! Conditional formatting and data validation of a worksheet, the newer
//! kinds in its extension list included.

use std::ops::Range;

use ed_model::sheet::{
    Allowed, Bounds, CellRange, Look, Message, Relation, Rule, RuleKind, Severity, Sheet, Stop,
    TextTest, Validation, origin,
};

use crate::Error;
use crate::formulas::{self, SheetFormulas};
use crate::parts::{is_true, range, range_name};
use crate::refs;
use crate::sheet::Layout;
use crate::styles::{Palette, StyleWriter, look};
use crate::xml::{self, Node, escape_attr, escape_text};

pub(crate) const X14: &str = "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main";
pub(crate) const XM: &str = "http://schemas.microsoft.com/office/excel/2006/main";
const RULES_URI: &str = "{78C0D931-6437-407d-A8EE-F0AAD7539E65}";
const RULE_ID_URI: &str = "{B025F937-C7B1-47D3-B67F-A62EFF666E3E}";
const SPARKS_URI: &str = "{05C60535-1F16-4fd2-B633-F4F36F0B64E0}";

/// A rule or validation of the file and where it stands there.
#[derive(Clone, Debug)]
pub(crate) struct Source<T> {
    pub item: T,
    /// Its element.
    pub span: Range<usize>,
    /// From the extension list.
    pub extension: bool,
    /// Joins a rule with its other half in the extension list.
    pub id: Option<String>,
}

/// What the extension list says about a rule that also stands outside it.
#[derive(Clone, Debug)]
pub(crate) struct Half {
    id: String,
    span: Range<usize>,
}

#[derive(Debug, Default)]
pub(crate) struct Rules {
    pub rules: Vec<Source<Rule>>,
    pub halves: Vec<Half>,
    pub validations: Vec<Source<Validation>>,
}

impl Rules {
    pub fn model(&self) -> (Vec<Rule>, Vec<Validation>) {
        let rules = self.rules.iter().map(|s| s.item.clone()).collect();
        let validations = self.validations.iter().map(|s| s.item.clone()).collect();
        (rules, validations)
    }
}

pub(crate) fn ranges(list: &str) -> Vec<CellRange> {
    list.split_whitespace().filter_map(range).collect()
}

pub(crate) fn sqref(ranges: &[CellRange]) -> String {
    let names: Vec<String> = ranges.iter().map(range_name).collect();
    names.join(" ")
}

pub(crate) struct Reader<'a> {
    pub text: &'a str,
    pub part: &'a str,
    pub looks: &'a [Look],
    pub palette: &'a Palette,
}

type Attrs = Vec<(String, String)>;

impl Reader<'_> {
    fn children(&self, node: &Node) -> Result<Vec<Node>, Error> {
        xml::children(self.text, node, self.part)
    }

    fn attrs(&self, node: &Node) -> Result<Attrs, Error> {
        xml::tag_attrs(node.tag(self.text), self.part)
    }

    /// The text of an element, which in the extension list is in an `<xm:f>`
    /// inside it.
    fn formula(&self, node: &Node) -> Result<String, Error> {
        let inner = self.children(node)?;
        let node = inner.iter().find(|n| n.local == "f").unwrap_or(node);
        xml::element_text(self.text, node, self.part).map(formulas::shown)
    }

    pub fn read(&self, layout: &Layout) -> Result<Rules, Error> {
        let mut out = Rules::default();
        let mut rules: Vec<(i64, Source<Rule>)> = Vec::new();
        let mut list = None;
        for node in &layout.top {
            match node.local.as_str() {
                "conditionalFormatting" => {
                    let attrs = self.attrs(node)?;
                    let ranges = ranges(xml::get(&attrs, "sqref").unwrap_or(""));
                    self.rules_in(node, &ranges, false, &mut rules)?;
                }
                "dataValidations" => self.validations_in(node, false, &mut out.validations)?,
                "extLst" => list = Some(node),
                _ => {}
            }
        }
        for node in self.extensions(list)? {
            match node.local.as_str() {
                "conditionalFormattings" => {
                    for group in self.children(&node)? {
                        let inner = self.children(&group)?;
                        let place = inner.iter().find(|n| n.local == "sqref");
                        let place = place.map(|n| xml::element_text(self.text, n, self.part));
                        let ranges = ranges(&place.transpose()?.unwrap_or_default());
                        self.extension_rules(&group, &ranges, &mut rules, &mut out.halves)?;
                    }
                }
                "dataValidations" => self.validations_in(&node, true, &mut out.validations)?,
                _ => {}
            }
        }
        rules.sort_by_key(|(priority, _)| *priority);
        out.rules = rules.into_iter().map(|(_, r)| r).collect();
        Ok(out)
    }

    /// The elements inside the `<ext>` elements.
    fn extensions(&self, list: Option<&Node>) -> Result<Vec<Node>, Error> {
        let mut out = Vec::new();
        for ext in list.map_or(Ok(Vec::new()), |n| self.children(n))? {
            out.extend(self.children(&ext)?);
        }
        Ok(out)
    }

    fn rules_in(
        &self,
        node: &Node,
        ranges: &[CellRange],
        extension: bool,
        out: &mut Vec<(i64, Source<Rule>)>,
    ) -> Result<(), Error> {
        if ranges.is_empty() {
            return Ok(());
        }
        for n in self.children(node)? {
            if n.local != "cfRule" {
                continue;
            }
            let attrs = self.attrs(&n)?;
            let (rule, id) = self.rule(&n, &attrs, ranges, extension)?;
            let priority = xml::get(&attrs, "priority").and_then(|v| v.trim().parse().ok());
            let source = Source {
                item: rule,
                span: n.range(),
                extension,
                id,
            };
            out.push((priority.unwrap_or(i64::MAX), source));
        }
        Ok(())
    }

    /// Rules that stand only in the extension list, and the second halves of
    /// data bars that stand outside.
    fn extension_rules(
        &self,
        group: &Node,
        ranges: &[CellRange],
        rules: &mut Vec<(i64, Source<Rule>)>,
        halves: &mut Vec<Half>,
    ) -> Result<(), Error> {
        for n in self.children(group)? {
            if n.local != "cfRule" {
                continue;
            }
            let attrs = self.attrs(&n)?;
            let id = xml::get(&attrs, "id").unwrap_or("").to_owned();
            let half = rules
                .iter_mut()
                .find(|(_, r)| !r.extension && r.id.as_deref() == Some(&id));
            if let Some((_, first)) = half {
                self.join(&mut first.item, &n)?;
                let span = n.range();
                halves.push(Half { id, span });
                continue;
            }
            if ranges.is_empty() {
                continue;
            }
            let (item, _) = self.rule(&n, &attrs, ranges, true)?;
            let priority = xml::get(&attrs, "priority").and_then(|v| v.trim().parse().ok());
            let source = Source {
                item,
                span: n.range(),
                extension: true,
                id: Some(id),
            };
            rules.push((priority.unwrap_or(i64::MAX), source));
        }
        Ok(())
    }

    /// Takes over the ends of a data bar from its second half, where they can
    /// be automatic.
    fn join(&self, rule: &mut Rule, half: &Node) -> Result<(), Error> {
        let RuleKind::Bar { min, max, .. } = &mut rule.kind else {
            return Ok(());
        };
        for bar in self.children(half)? {
            if bar.local != "dataBar" {
                continue;
            }
            let mut ends = Vec::new();
            for c in self.children(&bar)? {
                if c.local == "cfvo" {
                    ends.extend(self.stop(&c)?);
                }
            }
            if let [a, b] = ends.as_slice() {
                (*min, *max) = (a.clone(), b.clone());
            }
        }
        Ok(())
    }

    fn stop(&self, node: &Node) -> Result<Option<Stop>, Error> {
        let attrs = self.attrs(node)?;
        let value = match xml::get(&attrs, "val") {
            Some(v) => v.to_owned(),
            None => self.formula(node)?,
        };
        Ok(Some(match xml::get(&attrs, "type").unwrap_or("num") {
            "min" => Stop::Min,
            "max" => Stop::Max,
            "autoMin" | "autoMax" => Stop::Auto,
            "num" => Stop::Number(value),
            "percent" => Stop::Percent(value),
            "percentile" => Stop::Percentile(value),
            "formula" => Stop::Formula(formulas::shown(value)),
            _ => return Ok(None),
        }))
    }

    fn rule(
        &self,
        node: &Node,
        attrs: &Attrs,
        ranges: &[CellRange],
        extension: bool,
    ) -> Result<(Rule, Option<String>), Error> {
        let get = |name| xml::get(attrs, name);
        let mut formulas = Vec::new();
        let mut look_here = None;
        let mut special = None;
        let mut id = None;
        for c in self.children(node)? {
            match c.local.as_str() {
                "formula" | "f" => formulas.push(self.formula(&c)?),
                "dxf" => look_here = Some(look::read(self.text, &c, self.palette, &[])?),
                "colorScale" | "dataBar" | "iconSet" => special = self.special(&c)?,
                "extLst" => {
                    for n in self.extensions(Some(&c))? {
                        if n.local == "id" {
                            id = Some(xml::element_text(self.text, &n, self.part)?);
                        }
                    }
                }
                _ => {}
            }
        }
        let number = |name| get(name).and_then(|v| v.trim().parse::<usize>().ok());
        let from_styles = || self.looks.get(number("dxfId")?).cloned();
        let kind = match get("type").unwrap_or("") {
            "cellIs" => relation(get("operator")).and_then(|op| {
                let mut f = formulas.iter().cloned();
                Some(RuleKind::Compare {
                    op,
                    a: f.next()?,
                    b: f.next().filter(|_| op.sign().is_none()),
                })
            }),
            "expression" => formulas.first().cloned().map(RuleKind::Formula),
            kind @ ("containsText" | "notContainsText" | "beginsWith" | "endsWith") => {
                let op = match kind {
                    "containsText" => TextTest::Contains,
                    "notContainsText" => TextTest::NotContains,
                    "beginsWith" => TextTest::Begins,
                    _ => TextTest::Ends,
                };
                match get("text") {
                    Some(text) => Some(RuleKind::Text {
                        op,
                        text: text.to_owned(),
                    }),
                    // The text is in a cell the formula names.
                    None => formulas.first().cloned().map(RuleKind::Formula),
                }
            }
            "containsBlanks" => Some(RuleKind::Blank(true)),
            "notContainsBlanks" => Some(RuleKind::Blank(false)),
            "containsErrors" => Some(RuleKind::Error(true)),
            "notContainsErrors" => Some(RuleKind::Error(false)),
            "duplicateValues" => Some(RuleKind::Duplicate),
            "uniqueValues" => Some(RuleKind::Unique),
            "timePeriod" => get("timePeriod").map(|p| RuleKind::Dates(p.to_owned())),
            "top10" => Some(RuleKind::Top {
                count: number("rank").unwrap_or(10) as u32,
                percent: is_true(get("percent")),
                bottom: is_true(get("bottom")),
            }),
            "aboveAverage" => Some(RuleKind::Average {
                below: matches!(get("aboveAverage"), Some("0" | "false")),
                or_equal: is_true(get("equalAverage")),
                deviations: number("stdDev").unwrap_or(0) as u32,
            }),
            "colorScale" | "dataBar" | "iconSet" => special,
            _ => None,
        };
        let rule = Rule {
            ranges: ranges.to_vec(),
            kind: kind.unwrap_or_else(|| RuleKind::Other {
                xml: self.text[node.range()].to_owned(),
                extension,
            }),
            look: look_here.or_else(from_styles).unwrap_or_default(),
            stop: is_true(get("stopIfTrue")),
        };
        Ok((rule, id))
    }

    /// A colour scale, data bar or icon set.
    fn special(&self, node: &Node) -> Result<Option<RuleKind>, Error> {
        let attrs = self.attrs(node)?;
        let (mut stops, mut colors) = (Vec::new(), Vec::new());
        for c in self.children(node)? {
            match c.local.as_str() {
                "cfvo" => stops.push(self.stop(&c)?),
                "color" => colors.push(self.palette.color(&self.attrs(&c)?)),
                // Icons picked one by one.
                "cfIcon" => return Ok(None),
                _ => {}
            }
        }
        let stops: Option<Vec<Stop>> = stops.into_iter().collect();
        let colors: Option<Vec<u32>> = colors.into_iter().collect();
        let (Some(stops), Some(colors)) = (stops, colors) else {
            return Ok(None);
        };
        let show_value = !matches!(xml::get(&attrs, "showValue"), Some("0" | "false"));
        Ok(match node.local.as_str() {
            "colorScale" if stops.len() == colors.len() && (2..=3).contains(&stops.len()) => {
                Some(RuleKind::Scale(stops.into_iter().zip(colors).collect()))
            }
            "dataBar" => match (stops.as_slice(), colors.as_slice()) {
                ([min, max], [color, ..]) => Some(RuleKind::Bar {
                    min: min.clone(),
                    max: max.clone(),
                    color: *color,
                    show_value,
                }),
                _ => None,
            },
            "iconSet" if (3..=5).contains(&stops.len()) => {
                let set = xml::get(&attrs, "iconSet").unwrap_or("3TrafficLights1");
                let fits = set.starts_with(&stops.len().to_string());
                fits.then(|| RuleKind::Icons {
                    set: set.to_owned(),
                    stops,
                    reverse: is_true(xml::get(&attrs, "reverse")),
                    show_value,
                })
            }
            _ => None,
        })
    }

    fn validations_in(
        &self,
        node: &Node,
        extension: bool,
        out: &mut Vec<Source<Validation>>,
    ) -> Result<(), Error> {
        for n in self.children(node)? {
            if n.local != "dataValidation" {
                continue;
            }
            let attrs = self.attrs(&n)?;
            let get = |name| xml::get(&attrs, name);
            let mut place = get("sqref").unwrap_or("").to_owned();
            let (mut a, mut b) = (None, None);
            for c in self.children(&n)? {
                match c.local.as_str() {
                    "formula1" => a = Some(self.formula(&c)?),
                    "formula2" => b = Some(self.formula(&c)?),
                    "sqref" => place = xml::element_text(self.text, &c, self.part)?,
                    _ => {}
                }
            }
            let ranges = ranges(&place);
            if ranges.is_empty() {
                continue;
            }
            let a = a.unwrap_or_default();
            let op = relation(get("operator")).unwrap_or(Relation::Between);
            let bounds = Bounds {
                op,
                a: a.clone(),
                b: b.filter(|_| op.sign().is_none()),
            };
            let kind = match get("type").unwrap_or("none") {
                "list" => Allowed::List(a),
                "whole" => Allowed::Whole(bounds),
                "decimal" => Allowed::Decimal(bounds),
                "date" => Allowed::Date(bounds),
                "time" => Allowed::Time(bounds),
                "textLength" => Allowed::TextLength(bounds),
                "custom" => Allowed::Custom(a),
                _ => Allowed::Any,
            };
            let message = |on, title, text_name| {
                let text = |name| xml::decode_xstring(get(name).unwrap_or(""));
                let m = Message {
                    title: text(title),
                    text: text(text_name),
                };
                (is_true(get(on)) && m != Message::default()).then_some(m)
            };
            out.push(Source {
                item: Validation {
                    ranges,
                    kind,
                    allow_blank: is_true(get("allowBlank")),
                    // The attribute means the opposite of its name.
                    dropdown: !is_true(get("showDropDown")),
                    prompt: message("showInputMessage", "promptTitle", "prompt"),
                    checks: is_true(get("showErrorMessage")),
                    severity: match get("errorStyle") {
                        Some("warning") => Severity::Warning,
                        Some("information") => Severity::Information,
                        _ => Severity::Stop,
                    },
                    error: message("showErrorMessage", "errorTitle", "error"),
                },
                span: n.range(),
                extension,
                id: None,
            });
        }
        Ok(())
    }
}

const RELATIONS: [(Relation, &str); 8] = [
    (Relation::Equal, "equal"),
    (Relation::NotEqual, "notEqual"),
    (Relation::Less, "lessThan"),
    (Relation::LessOrEqual, "lessThanOrEqual"),
    (Relation::Greater, "greaterThan"),
    (Relation::GreaterOrEqual, "greaterThanOrEqual"),
    (Relation::Between, "between"),
    (Relation::NotBetween, "notBetween"),
];

fn relation(name: Option<&str>) -> Option<Relation> {
    let name = name?;
    RELATIONS.iter().find(|(_, n)| *n == name).map(|(r, _)| *r)
}

fn relation_name(r: Relation) -> &'static str {
    RELATIONS
        .iter()
        .find(|(x, _)| *x == r)
        .map_or("equal", |(_, n)| n)
}

/// Writes rules and validations of `model` over those of the file.
pub(crate) struct Writer<'a, 'b, 's> {
    pub text: &'a str,
    pub part: &'a str,
    pub layout: &'a Layout,
    pub old: &'a Rules,
    pub model: &'a Sheet,
    pub formulas: SheetFormulas<'a>,
    pub styles: &'b mut StyleWriter<'s>,
    /// The new sparklines, if they are others.
    pub sparks: Option<String>,
}

impl Writer<'_, '_, '_> {
    /// `put` replaces all elements of a name, or adds them.
    pub fn write(&mut self, put: &mut dyn FnMut(&str, String)) -> Result<(), Error> {
        let (rules, validations) = self.old.model();
        let rules_changed = rules != self.model.rules;
        let validations_changed = validations != self.model.validations;
        if !rules_changed && !validations_changed && self.sparks.is_none() {
            return Ok(());
        }
        let mut in_list = String::new();
        if rules_changed {
            let mut main = String::new();
            in_list = self.rules(&mut main)?;
            put("conditionalFormatting", main);
        }
        let mut validations_in_list = String::new();
        if validations_changed {
            let mut main = String::new();
            validations_in_list = self.validations(&mut main)?;
            put("dataValidations", main);
        }
        let sparks = self.sparks.take();
        let list = self.extension_list(
            rules_changed.then_some(in_list),
            validations_changed.then_some(validations_in_list),
            sparks,
        )?;
        if let Some(list) = list {
            put("extLst", list);
        }
        Ok(())
    }

    /// Fills `main`; returns what goes to the extension list.
    fn rules(&mut self, main: &mut String) -> Result<String, Error> {
        let p = self.layout.prefix.clone();
        let mut used = vec![false; self.old.rules.len()];
        let mut in_list = String::new();
        let mut made = 0;
        for (i, rule) in self.model.rules.iter().enumerate() {
            let priority = (i + 1).to_string();
            let place = sqref(&rule.ranges);
            let same = |s: &Source<Rule>| {
                s.item.kind == rule.kind && s.item.look == rule.look && s.item.stop == rule.stop
            };
            let old = (0..used.len()).find(|&i| !used[i] && same(&self.old.rules[i]));
            let raw = match (&rule.kind, old) {
                (_, Some(at)) => {
                    used[at] = true;
                    let s = &self.old.rules[at];
                    Some((
                        self.text[s.span.clone()].to_owned(),
                        s.extension,
                        s.id.clone(),
                    ))
                }
                (RuleKind::Other { xml, extension }, None) => Some((xml.clone(), *extension, None)),
                _ => None,
            };
            if let Some((raw, extension, id)) = raw {
                let node = xml::root(&raw, self.part)?;
                let tag =
                    xml::set_attrs(node.tag(&raw), &[("priority", Some(&priority))], self.part)?;
                let element = tag + &raw[node.tag_end..];
                if extension {
                    in_list += &extension_group(&element, &place);
                    continue;
                }
                *main += &group(&p, &element, &place);
                let half = id.and_then(|id| self.old.halves.iter().find(|h| h.id == id));
                if let Some(half) = half {
                    in_list += &extension_group(&self.text[half.span.clone()], &place);
                }
                continue;
            }
            let mut id = None;
            if let RuleKind::Bar { .. } = &rule.kind {
                made += 1;
                id = Some(self.unused_id(&mut made));
            }
            let element = self.rule_xml(rule, i + 1, id.as_deref());
            *main += &group(&p, &element, &place);
            if let (Some(id), Some(half)) = (id, bar_half(rule, self.formulas)) {
                let rule = format!("<x14:cfRule type=\"dataBar\" id=\"{id}\">{half}</x14:cfRule>");
                in_list += &extension_group(&rule, &place);
            }
        }
        Ok(in_list)
    }

    fn unused_id(&self, n: &mut u32) -> String {
        loop {
            let id = format!("{{4E455849-5300-4000-8000-{n:012X}}}");
            if !self.text.contains(&id) {
                return id;
            }
            *n += 1;
        }
    }

    fn rule_xml(&mut self, rule: &Rule, priority: usize, id: Option<&str>) -> String {
        let p = &self.layout.prefix.clone();
        let at = origin(&rule.ranges);
        let cell = refs::cell_name(at);
        let spelled = self.formulas;
        let mut attrs = String::new();
        let mut formulas = Vec::new();
        let mut body = String::new();
        let bool = |b: bool| if b { "1" } else { "0" };
        let cfvo = |s: &Stop, low: bool| {
            let (kind, value) = match s {
                Stop::Min => ("min", None),
                Stop::Max => ("max", None),
                Stop::Auto if low => ("min", None),
                Stop::Auto => ("max", None),
                Stop::Number(v) => ("num", Some(v)),
                Stop::Percent(v) => ("percent", Some(v)),
                Stop::Percentile(v) => ("percentile", Some(v)),
                Stop::Formula(v) => ("formula", Some(v)),
            };
            let value = value.map(|v| spelled.text(v, at));
            let value = value.map_or(String::new(), |v| format!(" val=\"{}\"", escape_attr(&v)));
            format!("<{p}cfvo type=\"{kind}\"{value}/>")
        };
        let kind = match &rule.kind {
            RuleKind::Compare { op, a, b } => {
                attrs += &format!(" operator=\"{}\"", relation_name(*op));
                formulas.push(a.clone());
                formulas.extend(b.clone());
                "cellIs"
            }
            RuleKind::Formula(f) => {
                formulas.push(f.clone());
                "expression"
            }
            RuleKind::Text { op, text } => {
                let (kind, operator) = match op {
                    TextTest::Contains => ("containsText", "containsText"),
                    TextTest::NotContains => ("notContainsText", "notContains"),
                    TextTest::Begins => ("beginsWith", "beginsWith"),
                    TextTest::Ends => ("endsWith", "endsWith"),
                };
                attrs += &format!(" operator=\"{operator}\" text=\"{}\"", escape_attr(text));
                kind
            }
            RuleKind::Blank(true) => "containsBlanks",
            RuleKind::Blank(false) => "notContainsBlanks",
            RuleKind::Error(true) => "containsErrors",
            RuleKind::Error(false) => "notContainsErrors",
            RuleKind::Dates(period) => {
                attrs += &format!(" timePeriod=\"{}\"", escape_attr(period));
                "timePeriod"
            }
            RuleKind::Duplicate => "duplicateValues",
            RuleKind::Unique => "uniqueValues",
            RuleKind::Top {
                count,
                percent,
                bottom,
            } => {
                if *percent {
                    attrs += " percent=\"1\"";
                }
                if *bottom {
                    attrs += " bottom=\"1\"";
                }
                attrs += &format!(" rank=\"{count}\"");
                "top10"
            }
            RuleKind::Average {
                below,
                or_equal,
                deviations,
            } => {
                if *below {
                    attrs += " aboveAverage=\"0\"";
                }
                if *or_equal {
                    attrs += " equalAverage=\"1\"";
                }
                if *deviations > 0 {
                    attrs += &format!(" stdDev=\"{deviations}\"");
                }
                "aboveAverage"
            }
            RuleKind::Scale(stops) => {
                body += &format!("<{p}colorScale>");
                for (i, (s, _)) in stops.iter().enumerate() {
                    body += &cfvo(s, i == 0);
                }
                for (_, c) in stops {
                    body += &format!("<{p}color rgb=\"FF{c:06X}\"/>");
                }
                body += &format!("</{p}colorScale>");
                "colorScale"
            }
            RuleKind::Bar {
                min,
                max,
                color,
                show_value,
            } => {
                let show = if *show_value { "" } else { " showValue=\"0\"" };
                body += &format!(
                    "<{p}dataBar{show}>{}{}<{p}color rgb=\"FF{color:06X}\"/></{p}dataBar>",
                    cfvo(min, true),
                    cfvo(max, false)
                );
                "dataBar"
            }
            RuleKind::Icons {
                set,
                stops,
                reverse,
                show_value,
            } => {
                body += &format!(
                    "<{p}iconSet iconSet=\"{}\" showValue=\"{}\" reverse=\"{}\">",
                    escape_attr(set),
                    bool(*show_value),
                    bool(*reverse)
                );
                for s in stops {
                    body += &cfvo(s, true);
                }
                body += &format!("</{p}iconSet>");
                "iconSet"
            }
            RuleKind::Other { .. } => "expression",
        };
        if formulas.is_empty() {
            formulas.extend(rule.kind.condition(&cell));
        }
        if rule.look != Look::default() {
            let id = self.styles.look_id(&rule.look);
            attrs = format!(" dxfId=\"{id}\"{attrs}");
        }
        if rule.stop {
            attrs += " stopIfTrue=\"1\"";
        }
        for f in formulas {
            body += &format!(
                "<{p}formula>{}</{p}formula>",
                escape_text(&spelled.text(&f, at))
            );
        }
        if let Some(id) = id {
            body += &format!(
                "<{p}extLst><{p}ext xmlns:x14=\"{X14}\" uri=\"{RULE_ID_URI}\"><x14:id>{id}</x14:id></{p}ext></{p}extLst>"
            );
        }
        format!("<{p}cfRule type=\"{kind}\" priority=\"{priority}\"{attrs}>{body}</{p}cfRule>")
    }

    /// Fills `main`; returns what goes to the extension list.
    fn validations(&self, main: &mut String) -> Result<String, Error> {
        let p = &self.layout.prefix;
        let mut used = vec![false; self.old.validations.len()];
        let (mut body, mut in_list, mut count) = (String::new(), String::new(), 0);
        for v in &self.model.validations {
            let place = sqref(&v.ranges);
            let same = |s: &Source<Validation>| {
                let ranges = v.ranges.clone();
                let old = &s.item;
                *v == Validation {
                    ranges,
                    ..old.clone()
                }
            };
            let old = (0..used.len()).find(|&i| !used[i] && same(&self.old.validations[i]));
            let Some(at) = old else {
                body += &validation_xml(p, v, &place, self.formulas);
                count += 1;
                continue;
            };
            used[at] = true;
            let s = &self.old.validations[at];
            let raw = &self.text[s.span.clone()];
            let node = xml::root(raw, self.part)?;
            if !s.extension {
                let tag = xml::set_attrs(node.tag(raw), &[("sqref", Some(&place))], self.part)?;
                body += &(tag + &raw[node.tag_end..]);
                count += 1;
                continue;
            }
            let mut new = String::from(node.tag(raw));
            for c in xml::children(raw, &node, self.part)? {
                match c.local.as_str() {
                    "sqref" => {
                        new += &format!("<{0}sqref>{place}</{0}sqref>", c.prefix);
                    }
                    _ => new += &raw[c.range()],
                }
            }
            in_list += &new;
            in_list += &raw[node.inner_end..];
        }
        if count > 0 {
            let list = self
                .layout
                .top
                .iter()
                .find(|n| n.local == "dataValidations");
            let count = count.to_string();
            let tag = match list {
                Some(n) => {
                    let tag = n.tag(self.text);
                    xml::open_tag(&xml::set_attrs(tag, &[("count", Some(&count))], self.part)?)
                }
                None => format!("<{p}dataValidations count=\"{count}\">"),
            };
            *main = format!("{tag}{body}</{p}dataValidations>");
        }
        Ok(in_list)
    }

    /// The sheet's extension list with other rules and validations in it;
    /// `None` if it stays as it is.
    fn extension_list(
        &self,
        mut rules: Option<String>,
        mut validations: Option<String>,
        mut sparks: Option<String>,
    ) -> Result<Option<String>, Error> {
        let (text, part) = (self.text, self.part);
        let p = &self.layout.prefix;
        let list = self.layout.top.iter().find(|n| n.local == "extLst");
        let mut body = String::new();
        let mut changed = false;
        for ext in list.map_or(Ok(Vec::new()), |n| xml::children(text, n, part))? {
            let inner = xml::children(text, &ext, part)?;
            let new = match inner.first().map(|n| n.local.as_str()) {
                Some("conditionalFormattings") => rules.take(),
                Some("dataValidations") => validations.take(),
                Some("sparklineGroups") => sparks.take(),
                _ => None,
            };
            let (Some(new), Some(holder)) = (new, inner.first()) else {
                body += &text[ext.range()];
                continue;
            };
            changed = true;
            if new.is_empty() {
                continue;
            }
            let mut tag = holder.tag(text).to_owned();
            if holder.local == "dataValidations" {
                let count = new
                    .matches("</x14:dataValidation>")
                    .count()
                    .max(1)
                    .to_string();
                tag = xml::set_attrs(&tag, &[("count", Some(&count))], part)?;
            }
            body += &xml::open_tag(ext.tag(text));
            body += &format!(
                "{}{new}</{}{}></{}ext>",
                xml::open_tag(&tag),
                holder.prefix,
                holder.local,
                ext.prefix
            );
        }
        if let Some(new) = rules.filter(|r| !r.is_empty()) {
            changed = true;
            body += &format!(
                "<{p}ext xmlns:x14=\"{X14}\" uri=\"{RULES_URI}\"><x14:conditionalFormattings>{new}</x14:conditionalFormattings></{p}ext>"
            );
        }
        if let Some(new) = sparks.filter(|s| !s.is_empty()) {
            changed = true;
            body += &format!(
                "<{p}ext xmlns:x14=\"{X14}\" uri=\"{SPARKS_URI}\"><x14:sparklineGroups xmlns:xm=\"{XM}\">{new}</x14:sparklineGroups></{p}ext>"
            );
        }
        if !changed {
            return Ok(None);
        }
        if body.is_empty() {
            return Ok(Some(String::new()));
        }
        let tag = list.map_or(format!("<{p}extLst>"), |n| xml::open_tag(n.tag(text)));
        Ok(Some(format!("{tag}{body}</{p}extLst>")))
    }
}

fn group(p: &str, rule: &str, place: &str) -> String {
    format!("<{p}conditionalFormatting sqref=\"{place}\">{rule}</{p}conditionalFormatting>")
}

fn extension_group(rule: &str, place: &str) -> String {
    format!(
        "<x14:conditionalFormatting xmlns:x14=\"{X14}\" xmlns:xm=\"{XM}\">{rule}<xm:sqref>{place}</xm:sqref></x14:conditionalFormatting>"
    )
}

/// How newer programs draw a data bar: over the whole width of the cell, in
/// one colour, negative values the other way.
fn bar_half(rule: &Rule, spelled: SheetFormulas<'_>) -> Option<String> {
    let RuleKind::Bar { min, max, .. } = &rule.kind else {
        return None;
    };
    let cfvo = |s: &Stop, auto: &str| {
        let (kind, value) = match s {
            Stop::Min => ("min", None),
            Stop::Max => ("max", None),
            Stop::Auto => (auto, None),
            Stop::Number(v) => ("num", Some(v)),
            Stop::Percent(v) => ("percent", Some(v)),
            Stop::Percentile(v) => ("percentile", Some(v)),
            Stop::Formula(v) => ("formula", Some(v)),
        };
        let value = value.map(|v| spelled.text(v, origin(&rule.ranges)));
        match value {
            None => format!("<x14:cfvo type=\"{kind}\"/>"),
            Some(v) => format!(
                "<x14:cfvo type=\"{kind}\"><xm:f>{}</xm:f></x14:cfvo>",
                escape_text(&v)
            ),
        }
    };
    Some(format!(
        "<x14:dataBar minLength=\"0\" maxLength=\"100\" gradient=\"0\">{}{}<x14:negativeFillColor rgb=\"FFFF0000\"/><x14:axisColor rgb=\"FF000000\"/></x14:dataBar>",
        cfvo(min, "autoMin"),
        cfvo(max, "autoMax")
    ))
}

fn validation_xml(p: &str, v: &Validation, place: &str, spelled: SheetFormulas<'_>) -> String {
    let mut attrs = String::new();
    let mut formulas: Vec<&str> = Vec::new();
    let mut bounds = |b: &'_ Bounds| {
        if b.op != Relation::Between {
            attrs += &format!(" operator=\"{}\"", relation_name(b.op));
        }
    };
    let kind = match &v.kind {
        Allowed::Any => "",
        Allowed::List(f) => {
            formulas.push(f);
            "list"
        }
        Allowed::Custom(f) => {
            formulas.push(f);
            "custom"
        }
        Allowed::Whole(b)
        | Allowed::Decimal(b)
        | Allowed::Date(b)
        | Allowed::Time(b)
        | Allowed::TextLength(b) => {
            bounds(b);
            formulas.push(&b.a);
            formulas.extend(b.b.as_deref());
            match &v.kind {
                Allowed::Whole(_) => "whole",
                Allowed::Decimal(_) => "decimal",
                Allowed::Date(_) => "date",
                Allowed::Time(_) => "time",
                _ => "textLength",
            }
        }
    };
    let mut out = format!("<{p}dataValidation");
    if !kind.is_empty() {
        out += &format!(" type=\"{kind}\"");
    }
    match v.severity {
        Severity::Stop => {}
        Severity::Warning => out += " errorStyle=\"warning\"",
        Severity::Information => out += " errorStyle=\"information\"",
    }
    out += &attrs;
    if v.allow_blank {
        out += " allowBlank=\"1\"";
    }
    if !v.dropdown {
        out += " showDropDown=\"1\"";
    }
    if v.prompt.is_some() {
        out += " showInputMessage=\"1\"";
    }
    if v.checks {
        out += " showErrorMessage=\"1\"";
    }
    let mut message = |m: &Option<Message>, title: &str, text: &str| {
        let Some(m) = m else { return };
        for (name, v) in [(title, &m.title), (text, &m.text)] {
            if !v.is_empty() {
                let v = escape_attr(&xml::encode_xstring(v));
                out += &format!(" {name}=\"{v}\"");
            }
        }
    };
    message(&v.error, "errorTitle", "error");
    message(&v.prompt, "promptTitle", "prompt");
    out += &format!(" sqref=\"{place}\"");
    if formulas.is_empty() {
        return out + "/>";
    }
    out += ">";
    for (i, f) in formulas.iter().enumerate() {
        let f = spelled.text(f, origin(&v.ranges));
        out += &format!("<{p}formula{0}>{1}</{p}formula{0}>", i + 1, escape_text(&f));
    }
    out + &format!("</{p}dataValidation>")
}
