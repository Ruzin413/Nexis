//! Number format codes: sections with conditions, fractions, and codes with
//! more or fewer decimals, other signs and the grouping of Nepal and India.

/// Where the characters of a section are that stand for something: not those
/// in quotes, in brackets, or after `\`, `_` and `*`.
fn live(section: &str) -> Vec<(usize, char)> {
    let mut out = Vec::new();
    let mut chars = section.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => while chars.next().is_some_and(|(_, c)| c != '"') {},
            '[' => while chars.next().is_some_and(|(_, c)| c != ']') {},
            '\\' | '_' | '*' => {
                chars.next();
            }
            _ => out.push((i, c)),
        }
    }
    out
}

fn is_digit(c: char) -> bool {
    matches!(c, '0' | '#' | '?')
}

/// The condition of a section such as `[>=100]0.0`.
fn condition(section: &str) -> Option<(&str, f64)> {
    let mut rest = section.trim_start();
    while let Some(inner) = rest.strip_prefix('[') {
        let (inner, after) = inner.split_once(']')?;
        let op = ["<=", ">=", "<>", "<", ">", "="]
            .into_iter()
            .find(|op| inner.starts_with(op));
        if let Some(op) = op {
            return Some((op, inner[op.len()..].trim().parse().ok()?));
        }
        rest = after;
    }
    None
}

/// The section for `n` in a code with conditions, and whether a minus goes
/// before it. `None` when the code has none, or none fits.
pub(crate) fn conditional(parts: &[&str], n: f64) -> Option<(usize, bool)> {
    let given: Vec<_> = parts.iter().take(2).map(|p| condition(p)).collect();
    given.iter().flatten().next()?;
    let last = parts.len().min(3) - 1;
    for (i, c) in given.iter().enumerate() {
        let Some((op, than)) = *c else {
            // Without a condition the second of three is for negative numbers.
            if i < last && (i == 0 && n > 0.0 || i == 1 && n < 0.0) {
                return Some((i, false));
            }
            continue;
        };
        let fits = match op {
            "<=" => n <= than,
            ">=" => n >= than,
            "<>" => n != than,
            "<" => n < than,
            ">" => n > than,
            _ => n == than,
        };
        if fits {
            // What only holds for negative numbers says so by itself.
            let below = match op {
                "<" => than <= 0.0,
                "<=" | "=" => than < 0.0,
                _ => false,
            };
            return Some((i, n < 0.0 && !below));
        }
    }
    let i = if last == 0 { 0 } else { last };
    Some((i, n < 0.0))
}

/// A section such as `# ?/?`: what stands before and after the fraction, the
/// places of its two numbers, and the number below the line if it is given.
struct Fraction<'a> {
    before: &'a str,
    after: &'a str,
    above: usize,
    below: usize,
    given: Option<u32>,
}

fn fraction_of(section: &str) -> Option<Fraction<'_>> {
    let live = live(section);
    let at = live.iter().position(|(_, c)| *c == '/')?;
    if live.iter().any(|(_, c)| "ymdhsYMDHS".contains(*c)) {
        return None;
    }
    let above = live[..at].iter().rev().take_while(|(_, c)| is_digit(*c));
    let above = above.count();
    let below = live[at + 1..]
        .iter()
        .take_while(|(_, c)| is_digit(*c) || c.is_ascii_digit())
        .count();
    if above == 0 || below == 0 {
        return None;
    }
    let (first, end) = (live[at + 1].0, live[at + below].0 + 1);
    Some(Fraction {
        before: &section[..live[at - above].0],
        after: &section[end..],
        above,
        below: below.min(4),
        given: section[first..end].parse().ok().filter(|d| *d > 0),
    })
}

/// The fraction next to `x` (0 to 1) with at most `digits` digits below.
fn nearest(x: f64, digits: usize) -> (u32, u32) {
    let mut best = (0, 1);
    let mut off = f64::INFINITY;
    for d in 1..10u32.pow(digits.min(4) as u32) {
        let n = (x * f64::from(d)).round();
        let now = (x - n / f64::from(d)).abs();
        if now < off - 1e-12 {
            (best, off) = ((n as u32, d), now);
        }
        if off < 1e-12 {
            break;
        }
    }
    best
}

/// `value` as a fraction, or `None` when the section has none. `number`
/// formats what stands before it.
pub(crate) fn fraction(
    section: &str,
    value: f64,
    minus: bool,
    number: impl Fn(f64, &str) -> String,
) -> Option<String> {
    let f = fraction_of(section)?;
    let mixed = live(f.before).iter().any(|(_, c)| is_digit(*c));
    let mut whole = if mixed { value.floor() } else { 0.0 };
    let part = value - whole;
    let (mut n, d) = match f.given {
        Some(d) => ((part * f64::from(d)).round(), d),
        None if mixed => {
            let (n, d) = nearest(part, f.below);
            (f64::from(n), d)
        }
        None => {
            let (n, d) = nearest(part.fract(), f.below);
            (part.floor() * f64::from(d) + f64::from(n), d)
        }
    };
    if mixed && n == f64::from(d) {
        whole += 1.0;
        n = 0.0;
    }
    let mut out = String::from(if minus && (whole > 0.0 || n > 0.0) {
        "-"
    } else {
        ""
    });
    if mixed && n == 0.0 {
        let zero = whole == 0.0;
        let text = number(whole, f.before);
        out.push_str(&if zero {
            text.trim_end().to_owned() + "0"
        } else {
            text
        });
        // The line and both numbers leave their room.
        out.extend(std::iter::repeat_n(' ', f.above + 1 + f.below));
    } else {
        out.push_str(&number(whole, f.before));
        out.push_str(&format!("{n:>0$}/{d:<1$}", f.above, f.below));
    }
    out.push_str(&number(0.0, f.after));
    Some(out)
}

/// The digits a code asks for by its language: those of Devanagari.
pub(crate) fn own_digits(code: &str, text: String) -> String {
    let tagged = code.contains("-4000439]") || code.contains("-4000461]");
    match tagged {
        false => text,
        true => text
            .chars()
            .map(|c| match c.to_digit(10) {
                Some(d) => char::from_u32(0x966 + d).unwrap_or(c),
                None => c,
            })
            .collect(),
    }
}

/// Whether the code is one for numbers written with decimals.
pub(crate) fn has_decimals(code: &str) -> bool {
    use crate::format::{Kind, kind, sections};
    matches!(kind(code), Kind::Number | Kind::Percent)
        && sections(code).iter().all(|s| fraction_of(s).is_none())
}

/// The most decimals a code can have.
pub(crate) const MAX_DECIMALS: usize = 30;

/// How many decimals the first section shows.
pub(crate) fn decimals(code: &str) -> usize {
    let section = crate::format::sections(code)[0];
    let live = live(section);
    let after = live.iter().skip_while(|(_, c)| *c != '.').skip(1);
    after
        .take_while(|(_, c)| !matches!(c, 'E' | 'e'))
        .filter(|(_, c)| is_digit(*c))
        .count()
}

/// The code with one decimal more or less.
pub(crate) fn step_decimals(code: &str, more: bool) -> String {
    if !has_decimals(code) || (more && decimals(code) >= MAX_DECIMALS) {
        return code.to_owned();
    }
    let sections = crate::format::sections(code);
    let changed = sections.iter().map(|s| step_section(s, more));
    changed.collect::<Vec<_>>().join(";")
}

fn step_section(section: &str, more: bool) -> String {
    let live = live(section);
    let exp = live.iter().position(|(_, c)| matches!(c, 'E' | 'e'));
    let live = &live[..exp.unwrap_or(live.len())];
    let point = live.iter().position(|(_, c)| *c == '.');
    let last = live.iter().rposition(|(_, c)| is_digit(*c));
    let mut out = section.to_owned();
    match (point, last, more) {
        (Some(p), Some(l), true) if l > p => out.insert(live[l].0 + 1, '0'),
        (Some(p), _, true) => out.insert(live[p].0 + 1, '0'),
        (Some(p), Some(l), false) if l > p => {
            out.remove(live[l].0);
            if l == p + 1 {
                out.remove(live[p].0);
            }
        }
        (Some(p), _, false) => {
            out.remove(live[p].0);
        }
        // Only room for digits, as after the dash for zero.
        (None, Some(l), _) if live.iter().all(|(_, c)| !matches!(c, '0' | '#')) => match more {
            true => out.insert(live[l].0, '?'),
            false => {
                out.remove(live[l].0);
            }
        },
        (None, Some(l), true) => out.insert_str(live[l].0 + 1, ".0"),
        _ => {}
    }
    out
}

/// How digits before the point are put into groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Grouping {
    None,
    /// 1,234,567
    Thousands,
    /// 12,34,567, as in Nepal and India.
    Lakhs,
}

/// How a number below zero is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Negative {
    Minus,
    Red,
    Brackets,
    RedBrackets,
}

/// What the page Number of Format Cells asks for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Amount {
    pub decimals: usize,
    pub grouping: Grouping,
    pub negative: Negative,
    /// Before the number, with its space.
    pub sign: String,
    /// The sign stands at the side of the cell, and zero is a dash.
    pub accounting: bool,
    /// For cells that hold a number below zero: a code has room for two
    /// conditions, so groups of two digits are either for numbers above zero
    /// or for those below.
    pub below_zero: bool,
    /// Written with the digits of Nepali: १२३.
    pub nepali: bool,
}

/// Goes before each section that is to show the digits of Devanagari.
pub(crate) const NEPALI: &str = "[$-4000439]";

impl Amount {
    pub fn code(&self) -> String {
        let code = self.plain_code();
        match self.nepali {
            false => code,
            true => {
                let sections = crate::format::sections(&code);
                let all = sections.iter().map(|s| format!("{NEPALI}{s}"));
                all.collect::<Vec<_>>().join(";")
            }
        }
    }

    fn plain_code(&self) -> String {
        let fraction = match self.decimals {
            0 => String::new(),
            n => format!(".{}", "0".repeat(n.min(MAX_DECIMALS))),
        };
        let sign = match self.sign.as_str() {
            "" => String::new(),
            s => format!("\"{}\"", s.replace('"', "")),
        };
        let minus = matches!(self.negative, Negative::Red | Negative::RedBrackets);
        let red = if minus { "[Red]" } else { "" };
        let brackets = matches!(self.negative, Negative::Brackets | Negative::RedBrackets);
        let (sign, side) = match self.accounting {
            true => (format!("{sign}* "), "_("),
            false => (sign, ""),
        };
        let end = if self.accounting || brackets {
            "_)"
        } else {
            ""
        };
        let above = |digits: &str| format!("{side}{sign}{digits}{fraction}{end}");
        let below = |digits: &str| match (self.accounting, brackets) {
            (true, _) => format!("{red}{side}{sign}\\({digits}{fraction}\\)"),
            (_, true) => format!("{red}({sign}{digits}{fraction})"),
            _ => format!("{red}-{sign}{digits}{fraction}"),
        };
        let plain = match self.grouping {
            Grouping::None => "0",
            Grouping::Thousands => "#,##0",
            Grouping::Lakhs => "##,##0",
        };
        if self.grouping == Grouping::Lakhs {
            const LAKH: &str = "##\\,##\\,##0";
            const CRORE: &str = "##\\,##\\,##\\,##0";
            return match self.below_zero {
                false => format!(
                    "[>=10000000]{};[>=100000]{};{}",
                    above(CRORE),
                    above(LAKH),
                    above(plain)
                ),
                true => format!(
                    "[<=-10000000]{};[<=-100000]{};{}",
                    below(CRORE),
                    below(LAKH),
                    above(plain)
                ),
            };
        }
        if self.accounting {
            let zero = "?".repeat(self.decimals.min(MAX_DECIMALS));
            return format!(
                "{};{};_({sign}\"-\"{zero}_);_(@_)",
                above(plain),
                below(plain)
            );
        }
        match self.negative {
            Negative::Minus => above(plain),
            _ => format!("{};{}", above(plain), below(plain)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::format_number;

    const VALUES: [f64; 15] = [
        12345678.5,
        1234567.891,
        123456.,
        1234.5,
        0.,
        -1234.5,
        -1234567.891,
        -12345678.5,
        0.3333,
        2.75,
        -2.75,
        1.,
        2.,
        101.,
        0.98,
    ];

    /// What the real Excel shows for `VALUES`.
    #[test]
    fn conditions_and_fractions_as_in_excel() {
        for (code, shown) in [
            (
                r"[>=10000000]##\,##\,##\,##0.00;[>=100000]##\,##\,##0.00;##,##0.00",
                "1,23,45,678.50|12,34,567.89|1,23,456.00|1,234.50|0.00|-1,234.50|-1,234,567.89|-12,345,678.50|0.33|2.75|-2.75|1.00|2.00|101.00|0.98",
            ),
            (
                r"[<=-10000000]-##\,##\,##\,##0.00;[<=-100000]-##\,##\,##0.00;##,##0.00",
                "12,345,678.50|1,234,567.89|123,456.00|1,234.50|0.00|-1,234.50|-12,34,567.89|-1,23,45,678.50|0.33|2.75|-2.75|1.00|2.00|101.00|0.98",
            ),
            (
                "[$-4000439]#,##,##0.00",
                "१२,३४५,६७८.५०|१,२३४,५६७.८९|१२३,४५६.००|१,२३४.५०|०.००|-१,२३४.५०|-१,२३४,५६७.८९|-१२,३४५,६७८.५०|०.३३|२.७५|-२.७५|१.००|२.००|१०१.००|०.९८",
            ),
            (
                "# ?/?",
                "12345678 1/2|1234567 8/9|123456|1234 1/2|0|-1234 1/2|-1234567 8/9|-12345678 1/2|1/3|2 3/4|-2 3/4|1|2|101|1",
            ),
            (
                "# ??/??",
                "12345678  1/2|1234567 49/55|123456|1234  1/2|0|-1234  1/2|-1234567 49/55|-12345678  1/2|1/3|2  3/4|-2  3/4|1|2|101|49/50",
            ),
            (
                "# ?/2",
                "12345678 1/2|1234568|123456|1234 1/2|0|-1234 1/2|-1234568|-12345678 1/2|1/2|3|-3|1|2|101|1",
            ),
            (
                "# ?/8",
                "12345678 4/8|1234567 7/8|123456|1234 4/8|0|-1234 4/8|-1234567 7/8|-12345678 4/8|3/8|2 6/8|-2 6/8|1|2|101|1",
            ),
            (
                "# ??/100",
                "12345678 50/100|1234567 89/100|123456|1234 50/100|0|-1234 50/100|-1234567 89/100|-12345678 50/100|33/100|2 75/100|-2 75/100|1|2|101|98/100",
            ),
            (
                "# ???/???",
                "12345678   1/2|1234567 703/789|123456|1234   1/2|0|-1234   1/2|-1234567 703/789|-12345678   1/2|1/3|2   3/4|-2   3/4|1|2|101|49/50",
            ),
            (
                "[>100]0.0;[<-5]0.00;0",
                "12345678.5|1234567.9|123456.0|1234.5|0|1234.50|1234567.89|12345678.50|0|3|-3|1|2|101.0|1",
            ),
            (
                "[>100]0.0;0.00",
                "12345678.5|1234567.9|123456.0|1234.5|0.00|-1234.50|-1234567.89|-12345678.50|0.33|2.75|-2.75|1.00|2.00|101.0|0.98",
            ),
            (
                r#"[=1]"one";[=2]"two";0"#,
                "12345679|1234568|123456|1235|0|-1235|-1234568|-12345679|0|3|-3|one|two|101|1",
            ),
        ] {
            let ours: Vec<String> = VALUES
                .iter()
                .map(|v| format_number(*v, code, false).text.unwrap_or_default())
                .collect();
            let ours: Vec<&str> = ours.iter().map(|t| t.trim()).collect();
            assert_eq!(ours.join("|"), shown, "{code}");
        }
    }

    #[test]
    fn one_decimal_more_or_less() {
        for (less, more) in [
            ("0", "0.0"),
            ("0.0", "0.00"),
            ("#,##0", "#,##0.0"),
            ("0%", "0.0%"),
            ("0E+00", "0.0E+00"),
            ("$#,##0.0_);[Red]($#,##0.0)", "$#,##0.00_);[Red]($#,##0.00)"),
            (r#""a.0" 0,"#, r#""a.0" 0.0,"#),
            (
                r#"_(* #,##0.0_);_(* \(#,##0.0\);_(* "-"?_);_(@_)"#,
                r#"_(* #,##0.00_);_(* \(#,##0.00\);_(* "-"??_);_(@_)"#,
            ),
            (
                r"[>=10000000]##\,##\,##\,##0;[>=100000]##\,##\,##0;##,##0",
                r"[>=10000000]##\,##\,##\,##0.0;[>=100000]##\,##\,##0.0;##,##0.0",
            ),
        ] {
            assert_eq!(step_decimals(less, true), more);
            assert_eq!(step_decimals(more, false), less);
        }
        for same in ["yyyy-mm-dd", "@", "# ?/?", "h:mm:ss"] {
            assert_eq!(step_decimals(same, true), same);
        }
        assert_eq!(step_decimals("0", false), "0");
    }

    #[test]
    fn codes_of_amounts() {
        let amount = |grouping, negative, sign: &str, accounting| Amount {
            decimals: 2,
            grouping,
            negative,
            sign: sign.into(),
            accounting,
            below_zero: false,
            nepali: false,
        };
        let code = |a: Amount| a.code();
        let shown = |code: &str, v| format_number(v, code, false).text.unwrap();
        use Grouping::*;
        use Negative::*;
        assert_eq!(code(amount(Thousands, Minus, "", false)), "#,##0.00");
        assert_eq!(
            code(amount(Thousands, Red, "", false)),
            "#,##0.00;[Red]-#,##0.00"
        );
        assert_eq!(
            code(amount(Thousands, Minus, "", true)),
            r#"_(* #,##0.00_);_(* \(#,##0.00\);_(* "-"??_);_(@_)"#
        );
        let rupees = code(amount(Lakhs, Minus, "रू ", false));
        assert_eq!(shown(&rupees, 1234567.), "रू 12,34,567.00");
        assert_eq!(shown(&rupees, 99999.), "रू 99,999.00");
        let nepali = Amount {
            nepali: true,
            ..amount(Lakhs, Minus, "", false)
        };
        assert_eq!(shown(&nepali.code(), 12345678.5), "१,२३,४५,६७८.५०");
        assert_eq!(shown(&nepali.code(), 1234.5), "१,२३४.५०");
        let owed = Amount {
            below_zero: true,
            ..amount(Lakhs, Brackets, "Rs. ", false)
        };
        assert_eq!(shown(&owed.code(), -1234567.), "(Rs. 12,34,567.00)");
    }
}
