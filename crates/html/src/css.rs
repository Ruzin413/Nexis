//! The part of CSS that copied text uses: style sheets with simple
//! selectors, declarations, lengths and colors. Selectors that ask for what
//! is around an element are left out.

use std::collections::HashMap;

/// More rules than this are left out, with what is longest in Excel's own.
const MAX_RULES: usize = 70_000;

/// Property in lower case and value.
pub(crate) type Declarations<'a> = Vec<(String, &'a str)>;

#[derive(Default)]
pub(crate) struct Sheet<'a> {
    /// By tag and class; either can be empty.
    rules: HashMap<(String, String), Declarations<'a>>,
    /// The levels of Word's lists: `l0:level1`, or `l0:level1 lfo2` where
    /// one list differs.
    pub lists: HashMap<String, Declarations<'a>>,
    count: usize,
}

impl<'a> Sheet<'a> {
    pub fn read(&mut self, css: &'a str) {
        let mut rest = css;
        while self.count < MAX_RULES {
            rest = blank(rest);
            let Some(open) = rest.find('{') else { return };
            let head = rest[..open].trim();
            if head.starts_with('@') && !head.starts_with("@list") {
                // `@media` holds rules, `@font-face` none that count here.
                rest = &rest[after_block(rest, open)..];
                continue;
            }
            let end = rest[open..].find('}').map_or(rest.len(), |i| open + i);
            let body = declarations(&rest[open + 1..end]);
            rest = rest.get(end + 1..).unwrap_or_default();
            self.count += 1;
            if let Some(name) = head.strip_prefix("@list") {
                let name = name.split_ascii_whitespace().collect::<Vec<_>>();
                self.lists.entry(name.join(" ")).or_default().extend(body);
                continue;
            }
            for one in head.split(',').take(100) {
                if let Some(key) = selector(one) {
                    self.rules
                        .entry(key)
                        .or_default()
                        .extend(body.iter().cloned());
                }
            }
        }
    }

    /// What the rules say about an element, the ones that count more last.
    pub fn of(&self, tag: &str, class: &str) -> impl Iterator<Item = &(String, &'a str)> {
        let classes = || class.split_ascii_whitespace().take(20);
        let keys = std::iter::once((tag.to_string(), String::new()))
            .chain(classes().map(|c| (String::new(), c.to_ascii_lowercase())))
            .chain(classes().map(|c| (tag.to_string(), c.to_ascii_lowercase())));
        let empty = self.rules.is_empty();
        let keys = keys.take_while(move |_| !empty);
        keys.filter_map(|k| self.rules.get(&k)).flatten()
    }
}

/// Without blanks, comments and the marks of an HTML comment in front.
fn blank(mut css: &str) -> &str {
    loop {
        css = css.trim_start();
        if let Some(c) = css.strip_prefix("/*") {
            css = c.find("*/").map_or("", |i| &c[i + 2..]);
        } else if let Some(c) = css.strip_prefix("<!--").or(css.strip_prefix("-->")) {
            css = c;
        } else {
            return css;
        }
    }
}

/// The place after the block that opens at `open`, with those inside it.
fn after_block(css: &str, open: usize) -> usize {
    let mut depth = 0usize;
    for (i, c) in css.bytes().enumerate().skip(open) {
        match c {
            b'{' => depth += 1,
            b'}' if depth <= 1 => return i + 1,
            b'}' => depth -= 1,
            _ => {}
        }
    }
    css.len()
}

/// Tag and class of `p`, `.a`, `p.a` and `a:link`.
fn selector(text: &str) -> Option<(String, String)> {
    let text = text.trim().to_ascii_lowercase();
    let text = text.strip_suffix(":link").unwrap_or(&text);
    let word = |t: &str| {
        t.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
    };
    let (tag, class) = text.split_once('.').unwrap_or((text, ""));
    (!text.is_empty() && word(tag) && word(class)).then(|| (tag.into(), class.into()))
}

pub(crate) fn declarations(css: &str) -> Declarations<'_> {
    let mut out = Vec::new();
    let mut from = 0;
    let (mut quote, mut depth) = (None, 0u32);
    let ends = css.bytes().enumerate().chain([(css.len(), b';')]);
    for (i, c) in ends {
        match (quote, c) {
            _ if i == css.len() => {}
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(c),
            (None, b'(') => depth += 1,
            (None, b')') => depth = depth.saturating_sub(1),
            _ => {}
        }
        if c != b';' || (i < css.len() && (quote.is_some() || depth > 0)) {
            continue;
        }
        let one = blank(&css[from..i]);
        from = i + 1;
        if let Some((name, value)) = one.split_once(':') {
            let value = value.trim();
            let value = value.strip_suffix("!important").unwrap_or(value).trim_end();
            out.push((name.trim().to_ascii_lowercase(), value));
        }
    }
    out
}

/// The value without quotes around it, and what `\` and hex digits stand
/// for, as in Excel's `"\#\,\#\#0\.00"`.
pub(crate) fn unquoted(value: &str) -> String {
    let v = value.trim();
    let inner = v.strip_prefix('"').and_then(|v| v.strip_suffix('"'));
    let v = inner
        .or(v.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
        .unwrap_or(v);
    let mut out = String::with_capacity(v.len());
    let mut chars = v.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let mut code = String::new();
        while code.len() < 4 && chars.peek().is_some_and(char::is_ascii_hexdigit) {
            code.extend(chars.next());
        }
        match u32::from_str_radix(&code, 16).ok().and_then(char::from_u32) {
            Some(c) => {
                out.push(c);
                chars.next_if(|c| *c == ' ' && code.len() < 4);
            }
            None => out.extend(chars.next()),
        }
    }
    out
}

/// The first font of a list, without quotes. `None` for the general names.
pub(crate) fn font(value: &str) -> Option<String> {
    let first = value.split(',').next()?.trim();
    let name = first.trim_matches(['"', '\'']).trim();
    let general = [
        "",
        "serif",
        "sans-serif",
        "monospace",
        "cursive",
        "fantasy",
        "system-ui",
        "inherit",
        "initial",
        "unset",
        "ui-sans-serif",
        "ui-serif",
        "ui-monospace",
        "-apple-system",
        "blinkmacsystemfont",
        "var(--font)",
    ];
    let lower = name.to_ascii_lowercase();
    let odd = general.contains(&lower.as_str()) || lower.starts_with("var(") || name.len() > 100;
    (!odd).then(|| name.to_string())
}

/// Points. `em` is the size of the letters around, and what `%` is of.
pub(crate) fn length(value: &str, em: f32) -> Option<f32> {
    let v = value.trim();
    let end = v.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')));
    let (number, unit) = v.split_at(end.unwrap_or(v.len()));
    let n: f32 = number.parse().ok().filter(|n: &f32| n.is_finite())?;
    let one = match unit.trim().to_ascii_lowercase().as_str() {
        "pt" => 1.0,
        "px" => 0.75,
        "in" => 72.0,
        "cm" => 72.0 / 2.54,
        "mm" => 72.0 / 25.4,
        "pc" => 12.0,
        "em" => em,
        "ex" | "ch" => em / 2.0,
        "rem" => 12.0,
        "%" => em / 100.0,
        "" if n == 0.0 => 0.0,
        _ => return None,
    };
    Some((n * one).clamp(-20_000.0, 20_000.0))
}

/// Like [`length`], without `%` and with plain numbers as pixels, as in
/// `width=100`.
pub(crate) fn width(value: &str) -> Option<f32> {
    let v = value.trim();
    if v.ends_with('%') {
        return None;
    }
    length(v, 12.0).or_else(|| {
        let n: f32 = v.parse().ok()?;
        (n.is_finite()).then(|| (n * 0.75).clamp(0.0, 20_000.0))
    })
}

/// 0xRRGGBB. `None` for no color, one that is clear, and `windowtext`, which
/// is the automatic one.
pub(crate) fn color(value: &str) -> Option<u32> {
    let v = value.trim().to_ascii_lowercase();
    if let Some(hex) = v.strip_prefix('#') {
        let hex = hex.split(|c: char| !c.is_ascii_hexdigit()).next()?;
        let n = u32::from_str_radix(hex.get(..hex.len().min(8))?, 16).ok()?;
        let twice = |d: u32| (d & 15) * 17;
        let short = |n: u32| twice(n >> 8) << 16 | twice(n >> 4) << 8 | twice(n);
        return match hex.len() {
            3 => Some(short(n)),
            4 if n & 15 > 0 => Some(short(n >> 4)),
            6 => Some(n),
            8 if n & 255 > 0 => Some(n >> 8),
            _ => None,
        };
    }
    if let Some(inside) = v.strip_prefix("rgb") {
        let inside = inside
            .trim_start_matches('a')
            .trim_start()
            .strip_prefix('(')?;
        let parts = inside.split([',', ' ', '/', ')']).filter(|p| !p.is_empty());
        let part = |p: &str| match p.strip_suffix('%') {
            Some(p) => p.parse::<f32>().ok().map(|p| p * 2.55),
            None => p.parse::<f32>().ok(),
        };
        let parts: Vec<f32> = parts.take(4).map_while(part).collect();
        if parts.len() < 3 || parts.get(3).is_some_and(|a| *a <= 0.0) {
            return None;
        }
        let byte = |i: usize| parts[i].round().clamp(0.0, 255.0) as u32;
        return Some(byte(0) << 16 | byte(1) << 8 | byte(2));
    }
    // `background: yellow none repeat` and `solid windowtext 1.0pt`.
    let name = v.split_ascii_whitespace().next()?;
    let i = COLORS.binary_search_by(|(n, _)| (*n).cmp(name)).ok()?;
    Some(COLORS[i].1)
}

/// The names of colors, sorted.
const COLORS: &[(&str, u32)] = &[
    ("aliceblue", 0xF0F8FF),
    ("antiquewhite", 0xFAEBD7),
    ("aqua", 0x00FFFF),
    ("aquamarine", 0x7FFFD4),
    ("azure", 0xF0FFFF),
    ("beige", 0xF5F5DC),
    ("bisque", 0xFFE4C4),
    ("black", 0x000000),
    ("blanchedalmond", 0xFFEBCD),
    ("blue", 0x0000FF),
    ("blueviolet", 0x8A2BE2),
    ("brown", 0xA52A2A),
    ("burlywood", 0xDEB887),
    ("cadetblue", 0x5F9EA0),
    ("chartreuse", 0x7FFF00),
    ("chocolate", 0xD2691E),
    ("coral", 0xFF7F50),
    ("cornflowerblue", 0x6495ED),
    ("cornsilk", 0xFFF8DC),
    ("crimson", 0xDC143C),
    ("cyan", 0x00FFFF),
    ("darkblue", 0x00008B),
    ("darkcyan", 0x008B8B),
    ("darkgoldenrod", 0xB8860B),
    ("darkgray", 0xA9A9A9),
    ("darkgreen", 0x006400),
    ("darkgrey", 0xA9A9A9),
    ("darkkhaki", 0xBDB76B),
    ("darkmagenta", 0x8B008B),
    ("darkolivegreen", 0x556B2F),
    ("darkorange", 0xFF8C00),
    ("darkorchid", 0x9932CC),
    ("darkred", 0x8B0000),
    ("darksalmon", 0xE9967A),
    ("darkseagreen", 0x8FBC8F),
    ("darkslateblue", 0x483D8B),
    ("darkslategray", 0x2F4F4F),
    ("darkslategrey", 0x2F4F4F),
    ("darkturquoise", 0x00CED1),
    ("darkviolet", 0x9400D3),
    ("deeppink", 0xFF1493),
    ("deepskyblue", 0x00BFFF),
    ("dimgray", 0x696969),
    ("dimgrey", 0x696969),
    ("dodgerblue", 0x1E90FF),
    ("firebrick", 0xB22222),
    ("floralwhite", 0xFFFAF0),
    ("forestgreen", 0x228B22),
    ("fuchsia", 0xFF00FF),
    ("gainsboro", 0xDCDCDC),
    ("ghostwhite", 0xF8F8FF),
    ("gold", 0xFFD700),
    ("goldenrod", 0xDAA520),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("greenyellow", 0xADFF2F),
    ("grey", 0x808080),
    ("honeydew", 0xF0FFF0),
    ("hotpink", 0xFF69B4),
    ("indianred", 0xCD5C5C),
    ("indigo", 0x4B0082),
    ("ivory", 0xFFFFF0),
    ("khaki", 0xF0E68C),
    ("lavender", 0xE6E6FA),
    ("lavenderblush", 0xFFF0F5),
    ("lawngreen", 0x7CFC00),
    ("lemonchiffon", 0xFFFACD),
    ("lightblue", 0xADD8E6),
    ("lightcoral", 0xF08080),
    ("lightcyan", 0xE0FFFF),
    ("lightgoldenrodyellow", 0xFAFAD2),
    ("lightgray", 0xD3D3D3),
    ("lightgreen", 0x90EE90),
    ("lightgrey", 0xD3D3D3),
    ("lightpink", 0xFFB6C1),
    ("lightsalmon", 0xFFA07A),
    ("lightseagreen", 0x20B2AA),
    ("lightskyblue", 0x87CEFA),
    ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xB0C4DE),
    ("lightyellow", 0xFFFFE0),
    ("lime", 0x00FF00),
    ("limegreen", 0x32CD32),
    ("linen", 0xFAF0E6),
    ("magenta", 0xFF00FF),
    ("maroon", 0x800000),
    ("mediumaquamarine", 0x66CDAA),
    ("mediumblue", 0x0000CD),
    ("mediumorchid", 0xBA55D3),
    ("mediumpurple", 0x9370DB),
    ("mediumseagreen", 0x3CB371),
    ("mediumslateblue", 0x7B68EE),
    ("mediumspringgreen", 0x00FA9A),
    ("mediumturquoise", 0x48D1CC),
    ("mediumvioletred", 0xC71585),
    ("midnightblue", 0x191970),
    ("mintcream", 0xF5FFFA),
    ("mistyrose", 0xFFE4E1),
    ("moccasin", 0xFFE4B5),
    ("navajowhite", 0xFFDEAD),
    ("navy", 0x000080),
    ("oldlace", 0xFDF5E6),
    ("olive", 0x808000),
    ("olivedrab", 0x6B8E23),
    ("orange", 0xFFA500),
    ("orangered", 0xFF4500),
    ("orchid", 0xDA70D6),
    ("palegoldenrod", 0xEEE8AA),
    ("palegreen", 0x98FB98),
    ("paleturquoise", 0xAFEEEE),
    ("palevioletred", 0xDB7093),
    ("papayawhip", 0xFFEFD5),
    ("peachpuff", 0xFFDAB9),
    ("peru", 0xCD853F),
    ("pink", 0xFFC0CB),
    ("plum", 0xDDA0DD),
    ("powderblue", 0xB0E0E6),
    ("purple", 0x800080),
    ("rebeccapurple", 0x663399),
    ("red", 0xFF0000),
    ("rosybrown", 0xBC8F8F),
    ("royalblue", 0x4169E1),
    ("saddlebrown", 0x8B4513),
    ("salmon", 0xFA8072),
    ("sandybrown", 0xF4A460),
    ("seagreen", 0x2E8B57),
    ("seashell", 0xFFF5EE),
    ("sienna", 0xA0522D),
    ("silver", 0xC0C0C0),
    ("skyblue", 0x87CEEB),
    ("slateblue", 0x6A5ACD),
    ("slategray", 0x708090),
    ("slategrey", 0x708090),
    ("snow", 0xFFFAFA),
    ("springgreen", 0x00FF7F),
    ("steelblue", 0x4682B4),
    ("tan", 0xD2B48C),
    ("teal", 0x008080),
    ("thistle", 0xD8BFD8),
    ("tomato", 0xFF6347),
    ("turquoise", 0x40E0D0),
    ("violet", 0xEE82EE),
    ("wheat", 0xF5DEB3),
    ("white", 0xFFFFFF),
    ("whitesmoke", 0xF5F5F5),
    ("yellow", 0xFFFF00),
    ("yellowgreen", 0x9ACD32),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn found<'a>(s: &Sheet<'a>, tag: &str, class: &str, name: &str) -> Option<&'a str> {
        s.of(tag, class).filter(|d| d.0 == name).last().map(|d| d.1)
    }

    #[test]
    fn rules_of_word_and_excel_are_read() {
        let mut s = Sheet::default();
        s.read(
            "<!-- /* Font Definitions */ @font-face {font-family:Mangal;}\n\
             p.MsoNormal, li.MsoNormal\n\t{mso-style-parent:\"\"; margin:0in; font-size:11.0pt;}\n\
             h1 {color:#2F5496} .xl65 {mso-number-format:\"\\#\\,\\#\\#0\\.00\";}\n\
             @media print { p {color:red} } p {color:blue}\n\
             @list l0:level1\n\t{mso-level-number-format:bullet;}\n\
             @list l0:level1 lfo2 {mso-level-start-at:4} div p {color:green} -->",
        );
        assert_eq!(found(&s, "p", "MsoNormal", "font-size"), Some("11.0pt"));
        assert_eq!(found(&s, "div", "MsoNormal", "font-size"), None);
        assert_eq!(found(&s, "h1", "", "color"), Some("#2F5496"));
        assert_eq!(found(&s, "p", "", "color"), Some("blue"));
        let format = found(&s, "td", "xl65", "mso-number-format").unwrap();
        assert_eq!(unquoted(format), "#,##0.00");
        assert_eq!(s.lists["l0:level1"][0].1, "bullet");
        assert_eq!(s.lists["l0:level1 lfo2"][0].1, "4");
    }

    #[test]
    fn a_semicolon_in_quotes_ends_nothing() {
        let d = declarations(
            "mso-number-format:\"a\\;b\"; background:url(data:x;y) ;color : Red !important",
        );
        let names: Vec<&str> = d.iter().map(|d| d.0.as_str()).collect();
        assert_eq!(names, ["mso-number-format", "background", "color"]);
        assert_eq!(d[2].1, "Red");
        assert_eq!(unquoted("\"\\0022Rs\\0022\\ 0\""), "\"Rs\" 0");
        assert_eq!(unquoted("\"\\@\""), "@");
    }

    #[test]
    fn lengths_are_points() {
        assert_eq!(length("1in", 12.0), Some(72.0));
        assert_eq!(length("16px", 12.0), Some(12.0));
        assert_eq!(length(" -.25in", 12.0), Some(-18.0));
        assert_eq!(length("1.5em", 10.0), Some(15.0));
        assert_eq!(length("120%", 10.0), Some(12.0));
        assert_eq!(length("0", 12.0), Some(0.0));
        assert_eq!(length("12", 12.0), None);
        assert_eq!(width("100"), Some(75.0));
        assert_eq!(width("50%"), None);
    }

    #[test]
    fn colors_have_three_ways() {
        assert!(COLORS.is_sorted_by_key(|c| c.0));
        assert_eq!(color("#F00"), Some(0xFF0000));
        assert_eq!(color("Yellow"), Some(0xFFFF00));
        assert_eq!(color("rgb(1, 2,3)"), Some(0x010203));
        assert_eq!(color("rgba(1, 2, 3, 0)"), None);
        assert_eq!(color("rgb(0 0 255 / 50%)"), Some(0x0000FF));
        assert_eq!(color("windowtext"), None);
        assert_eq!(color("yellow none repeat"), Some(0xFFFF00));
    }
}
