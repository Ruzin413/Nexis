//! A plain number formatter, for callers without a full one.

/// Shows `v` with the number format `code`: digits, thousands, decimals,
/// percent and literal text. Dates and anything else not understood read as
/// General. The app should pass the spreadsheet's own formatter instead.
pub fn format_number(v: f64, code: &str) -> String {
    if !v.is_finite() {
        return String::new();
    }
    let mut sections = split_sections(code).into_iter();
    let first = sections.next().unwrap_or_default();
    let (negative, zero) = (sections.next(), sections.next());
    let section = match (negative, zero) {
        (Some(n), _) if v < 0.0 => return apply(-v, &n).unwrap_or_else(|| general(v)),
        (_, Some(z)) if v == 0.0 => z,
        _ => first,
    };
    if v < 0.0 {
        let text = apply(-v, &section).unwrap_or_else(|| general(-v));
        // A value that rounds to nothing shows without its sign.
        return if text.chars().any(|c| c.is_ascii_digit() && c != '0') {
            format!("-{text}")
        } else {
            text
        };
    }
    apply(v, &section).unwrap_or_else(|| general(v))
}

fn split_sections(code: &str) -> Vec<String> {
    let (mut out, mut quoted) = (vec![String::new()], false);
    for c in code.chars().take(255) {
        quoted ^= c == '"';
        if c == ';' && !quoted {
            out.push(String::new());
        } else if let Some(s) = out.last_mut() {
            s.push(c);
        }
    }
    out
}

/// None when the section holds something not handled here.
fn apply(v: f64, section: &str) -> Option<String> {
    if section.trim().eq_ignore_ascii_case("general") || section.trim().is_empty() {
        return None;
    }
    let (mut before, mut after) = (String::new(), String::new());
    let (mut whole, mut decimals, mut optional) = (0usize, 0usize, 0usize);
    let (mut point, mut group, mut seen) = (false, false, false);
    let mut percent = 0;
    let mut chars = section.chars();
    while let Some(c) = chars.next() {
        let text = if seen { &mut after } else { &mut before };
        match c {
            '0' | '#' | '?' => {
                seen = true;
                match (point, c) {
                    (false, '0') => whole += 1,
                    (false, _) => {}
                    (true, '0') => decimals += 1,
                    (true, _) => optional += 1,
                }
            }
            '.' if !point => {
                seen = true;
                point = true;
            }
            ',' => group = true,
            '%' => {
                percent += 1;
                text.push('%');
            }
            '"' => text.extend(chars.by_ref().take_while(|c| *c != '"')),
            '\\' => text.extend(chars.next()),
            // Fill and padding.
            '_' | '*' => {
                chars.next();
            }
            '[' => {
                let inner: String = chars.by_ref().take_while(|c| *c != ']').collect();
                if let Some(currency) = inner.strip_prefix('$') {
                    text.push_str(currency.split('-').next().unwrap_or(""));
                }
            }
            c if c.is_ascii_alphabetic() || c == '/' || c == '@' => return None,
            c => text.push(c),
        }
    }
    if !seen {
        return Some(before);
    }
    let v = v * 100f64.powi(percent.min(4));
    let mut digits = format!("{v:.*}", (decimals + optional).min(30));
    for _ in 0..optional {
        if digits.ends_with('0') && digits.contains('.') {
            digits.pop();
        }
    }
    let digits = digits.trim_end_matches('.');
    let (int, frac) = digits.split_once('.').unwrap_or((digits, ""));
    let mut int = if whole == 0 && int == "0" && point {
        String::new()
    } else {
        format!("{int:0>whole$}")
    };
    if group {
        int = int
            .char_indices()
            .flat_map(|(i, c)| {
                let comma = i > 0 && (int.len() - i).is_multiple_of(3);
                comma.then_some(',').into_iter().chain([c])
            })
            .collect();
    }
    let dot = if frac.is_empty() { "" } else { "." };
    Some(format!("{before}{int}{dot}{frac}{after}"))
}

fn general(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let e = v.abs().log10().floor() as i32;
    if !(-5..11).contains(&e) {
        let text = format!("{v:.5E}");
        let (m, e) = text.split_once('E').unwrap_or((&text, "0"));
        let m = m.trim_end_matches('0').trim_end_matches('.');
        let e: i32 = e.parse().unwrap_or(0);
        let sign = if e < 0 { '-' } else { '+' };
        return format!("{m}E{sign}{:02}", e.abs());
    }
    let decimals = (9 - e).clamp(0, 15) as usize;
    let text = format!("{v:.decimals$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::format_number as f;

    #[test]
    fn common_formats() {
        for (v, code, want) in [
            (1234.5, "General", "1234.5"),
            (0.1 + 0.2, "General", "0.3"),
            (1e12, "General", "1E+12"),
            (1234567.0, "#,##0", "1,234,567"),
            (-1234.5, "#,##0.00", "-1,234.50"),
            (0.25, "0%", "25%"),
            (5.0, "\"Rs \"0.0", "Rs 5.0"),
            (-3.0, "0;(0)", "(3)"),
            (0.0, "0;-0;\"nil\"", "nil"),
            (12.0, "[$€-407]0", "€12"),
            (1.5, "0.##", "1.5"),
            (2.0, "0.##", "2"),
            (-0.001, "0.0", "0.0"),
        ] {
            assert_eq!(f(v, code), want, "{v} as {code}");
        }
    }
}
