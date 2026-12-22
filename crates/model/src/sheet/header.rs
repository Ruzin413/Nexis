//! The codes in the headers and footers of a sheet: `&P` for the page,
//! `&"Arial,Bold"` for a font and so on.

/// A part of a header: left, centre or right.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Section {
    Left,
    Center,
    Right,
}

impl Section {
    pub const ALL: [Section; 3] = [Section::Left, Section::Center, Section::Right];
}

/// Which pages a header is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Pages {
    Odd,
    Even,
    First,
}

/// Where a picture of a header stands. Each place has one at most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PicturePlace {
    pub pages: Pages,
    pub footer: bool,
    pub section: Section,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Text(String),
    /// The page number and what is added to it, as in `&P+2`.
    Page(i32),
    /// The number of pages.
    Pages,
    Date,
    Time,
    /// The name of the file.
    File,
    /// Its folder, with a separator at the end.
    Path,
    Sheet,
    Picture,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HeaderLine {
    #[default]
    None,
    Single,
    Double,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct HeaderLook {
    /// `None` is the default font of the workbook.
    pub font: Option<String>,
    /// Points.
    pub size: Option<f64>,
    pub bold: bool,
    pub italic: bool,
    pub underline: HeaderLine,
    pub strike: bool,
    pub superscript: bool,
    pub subscript: bool,
    pub color: Option<HeaderColor>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HeaderColor {
    /// 0xRRGGBB
    Rgb(u32),
    /// A theme colour by its number, and its tint from -1 to 1.
    Theme(u32, f64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub content: Content,
    pub look: HeaderLook,
}

/// The codes of the three sections, without `&L`, `&C` and `&R`. Text
/// before the first of them is in the centre.
pub fn split(text: &str) -> [String; 3] {
    let mut out = [String::new(), String::new(), String::new()];
    let mut at = 1;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '&' {
            out[at].push(c);
            continue;
        }
        match chars.next() {
            Some('L' | 'l') => at = 0,
            Some('C' | 'c') => at = 1,
            Some('R' | 'r') => at = 2,
            Some('"') => {
                let name: String = chars.by_ref().take_while(|c| *c != '"').collect();
                out[at] += &format!("&\"{name}\"");
            }
            Some(c) => out[at].extend(['&', c]),
            None => {}
        }
    }
    out
}

/// The whole text of three sections.
pub fn join(sections: &[String; 3]) -> String {
    let mut out = String::new();
    for (code, text) in ["&L", "&C", "&R"].iter().zip(sections) {
        if !text.is_empty() {
            out += code;
            out += text;
        }
    }
    out
}

/// Plain text that may hold `&`, as codes.
pub fn escape(text: &str) -> String {
    text.replace('&', "&&")
}

/// The pieces of one section.
pub fn pieces(section: &str) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    let mut look = HeaderLook::default();
    let mut rest = section;
    while !rest.is_empty() {
        let Some(i) = rest.find('&') else {
            push_text(&mut out, rest, &look);
            break;
        };
        push_text(&mut out, &rest[..i], &look);
        rest = &rest[i + 1..];
        let Some(code) = rest.chars().next() else {
            break;
        };
        let digits = |t: &str| t.bytes().take_while(u8::is_ascii_digit).count();
        if code.is_ascii_digit() {
            // More than three digits cannot all be a size.
            let n = digits(rest).min(3);
            look.size = rest[..n].parse::<f64>().ok().filter(|s| *s >= 1.0);
            rest = &rest[n..];
            continue;
        }
        rest = &rest[code.len_utf8()..];
        let mut put = |content| {
            out.push(Piece {
                content,
                look: look.clone(),
            })
        };
        match code.to_ascii_uppercase() {
            '&' => push_text(&mut out, "&", &look),
            'P' => {
                let sign = match rest.as_bytes().first() {
                    Some(b'+') => 1,
                    Some(b'-') => -1,
                    _ => 0,
                };
                let n = rest.get(1..).map_or(0, |t| digits(t).min(5));
                if sign != 0 && n > 0 {
                    let by: i32 = rest[1..=n].parse().unwrap_or(0);
                    rest = &rest[n + 1..];
                    put(Content::Page(sign * by));
                } else {
                    put(Content::Page(0));
                }
            }
            'N' => put(Content::Pages),
            'D' => put(Content::Date),
            'T' => put(Content::Time),
            'F' => put(Content::File),
            'Z' => put(Content::Path),
            'A' => put(Content::Sheet),
            'G' => put(Content::Picture),
            'B' => look.bold = !look.bold,
            'I' => look.italic = !look.italic,
            'U' => look.underline = toggled(look.underline, HeaderLine::Single),
            'E' => look.underline = toggled(look.underline, HeaderLine::Double),
            'S' => look.strike = !look.strike,
            'X' => {
                look.superscript = !look.superscript;
                look.subscript = false;
            }
            'Y' => {
                look.subscript = !look.subscript;
                look.superscript = false;
            }
            'K' => {
                let code: String = rest.chars().take(6).collect();
                if let Some(color) = color(&code) {
                    look.color = Some(color);
                    rest = &rest[code.len()..];
                }
            }
            '"' => {
                let (name, after) = rest.split_once('"').unwrap_or((rest, ""));
                rest = after;
                let (font, style) = name.split_once(',').unwrap_or((name, ""));
                // "-" keeps the font.
                if !matches!(font, "" | "-") {
                    look.font = Some(font.to_owned());
                }
                let style = style.to_lowercase();
                look.bold = style.contains("bold");
                look.italic = style.contains("italic") || style.contains("oblique");
            }
            _ => {}
        }
    }
    out
}

fn toggled(now: HeaderLine, to: HeaderLine) -> HeaderLine {
    if now == to { HeaderLine::None } else { to }
}

/// `FF0000`, or `01+049`: a colour of the theme and its tint in percent.
fn color(code: &str) -> Option<HeaderColor> {
    if code.len() != 6 {
        return None;
    }
    let sign = match code.as_bytes()[2] {
        b'+' => 1.0,
        b'-' => -1.0,
        _ => {
            let hex = code.bytes().all(|b| b.is_ascii_hexdigit());
            let rgb = u32::from_str_radix(code, 16).ok();
            return rgb.filter(|_| hex).map(HeaderColor::Rgb);
        }
    };
    let index = code.get(..2)?.parse().ok()?;
    let tint: f64 = code.get(3..)?.parse().ok()?;
    Some(HeaderColor::Theme(index, sign * (tint / 100.0).min(1.0)))
}

fn push_text(out: &mut Vec<Piece>, text: &str, look: &HeaderLook) {
    if text.is_empty() {
        return;
    }
    if let Some(Piece {
        content: Content::Text(t),
        look: l,
    }) = out.last_mut()
        && l == look
    {
        t.push_str(text);
        return;
    }
    out.push(Piece {
        content: Content::Text(text.to_owned()),
        look: look.clone(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn text(t: &str) -> Content {
        Content::Text(t.into())
    }

    // The texts are from a file that Excel wrote.
    #[test]
    fn sections_and_codes_are_read_as_excel_writes_them() {
        let header = "&L&G&C&\"Arial,Bold\"&14Report && &A&R&D &T";
        let parts = split(header);
        assert_eq!(parts, ["&G", "&\"Arial,Bold\"&14Report && &A", "&D &T"]);
        assert_eq!(join(&parts), header);
        let list = pieces(&parts[1]);
        let look = HeaderLook {
            font: Some("Arial".into()),
            size: Some(14.0),
            bold: true,
            ..HeaderLook::default()
        };
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].content, text("Report & "));
        assert_eq!(list[1].content, Content::Sheet);
        assert!(list.iter().all(|p| p.look == look));
        let footer = pieces("&KFF0000red&K000000 &U&Iनेपाली");
        assert_eq!(footer[0].look.color, Some(HeaderColor::Rgb(0xFF0000)));
        assert_eq!(footer[2].content, text("नेपाली"));
        assert_eq!(footer[2].look.underline, HeaderLine::Single);
        assert!(footer[2].look.italic);
    }

    #[test]
    fn page_numbers_can_be_moved_and_text_without_section_is_centred() {
        assert_eq!(split("Page &P")[1], "Page &P");
        let list = pieces("&P+12-&P-1/&N&P+x");
        let contents: Vec<_> = list.into_iter().map(|p| p.content).collect();
        assert_eq!(
            contents,
            [
                Content::Page(12),
                text("-"),
                Content::Page(-1),
                text("/"),
                Content::Pages,
                Content::Page(0),
                text("+x"),
            ]
        );
    }

    #[test]
    fn theme_colours_have_a_tint() {
        let look = pieces("&K04-024x")[0].look.clone();
        assert_eq!(look.color, Some(HeaderColor::Theme(4, -0.24)));
    }

    proptest! {
        #[test]
        fn any_text_is_read(s in "(&|[&\"LCRPKGX0-9+,-]|\\PC){0,40}") {
            let parts = split(&s);
            for p in &parts {
                pieces(p);
            }
            prop_assert_eq!(split(&join(&parts)), parts);
        }
    }
}
