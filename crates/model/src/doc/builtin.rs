//! Word's built-in styles that a document may not have yet.

use super::*;

impl Doc {
    /// The paragraph or character style with this name, whatever its case.
    pub fn style_named(&self, name: &str) -> Option<&Style> {
        let name = name.to_lowercase();
        self.styles.values().find(|s| s.name.to_lowercase() == name)
    }

    /// A built-in style as Word makes it, on top of this document's default
    /// style. `None` for names that Word does not know or we do not.
    pub fn builtin_style(&self, name: &str) -> Option<Style> {
        let name = name.to_lowercase();
        let numbered = |prefix: &str| {
            let n: u8 = name.strip_prefix(prefix)?.parse().ok()?;
            (1..=9).contains(&n).then_some(n)
        };
        let normal = self.default_style(StyleKind::Paragraph);
        let normal = normal.map(|s| s.id.clone());
        let style = |id: &str, name: &str| Style {
            based_on: normal.clone(),
            next: normal.clone(),
            ..Style::new(id, name, StyleKind::Paragraph)
        };
        let theme = |color, shade| Color::Theme {
            color,
            tint: None,
            shade,
        };
        let mut s;
        if let Some(n) = numbered("toc ") {
            s = style(&format!("TOC{n}"), &format!("toc {n}"));
            s.para.space_after = Some(100);
            s.para.indent_left = (n > 1).then(|| 220 * (Twips::from(n) - 1));
            return Some(s);
        }
        if let Some(n) = numbered("heading ") {
            s = style(&format!("Heading{n}"), &format!("heading {n}"));
            s.para.space_before = Some(if n == 1 { 240 } else { 40 });
            s.para.space_after = Some(0);
            s.para.outline = Some(n - 1);
            let size = [32, 26, 24, 22, 22, 22, 22, 21, 21][usize::from(n) - 1];
            (s.chars.size, s.chars.size_cs) = (Some(size), Some(size));
            s.chars.font = Some(FontRef::Theme(ThemeFont::MajorHAnsi));
            s.chars.font_cs = Some(FontRef::Theme(ThemeFont::MajorBidi));
            let shade = if matches!(n, 3 | 6 | 7) { 0x7F } else { 0xBF };
            s.chars.color = Some(theme(ThemeColor::Accent1, Some(shade)));
            if matches!(n, 4 | 7 | 9) {
                (s.chars.italic, s.chars.italic_cs) = (Some(true), Some(true));
            }
            return Some(s);
        }
        if let Some(n) = numbered("index ") {
            s = style(&format!("Index{n}"), &format!("index {n}"));
            s.para.space_after = Some(0);
            s.para.line_spacing = Some(LineSpacing::Auto(240));
            s.para.indent_left = Some(220 * Twips::from(n));
            s.para.indent_first = Some(-220);
            return Some(s);
        }
        match name.as_str() {
            "index heading" => {
                s = style("IndexHeading", "index heading");
                s.para.space_before = Some(160);
                s.para.keep_next = Some(true);
                (s.chars.bold, s.chars.bold_cs) = (Some(true), Some(true));
            }
            "table of authorities" => {
                s = style("TableofAuthorities", "table of authorities");
                s.para.space_after = Some(0);
                s.para.indent_left = Some(220);
                s.para.indent_first = Some(-220);
            }
            "toa heading" => {
                s = style("TOAHeading", "toa heading");
                s.para.space_before = Some(120);
                s.para.keep_next = Some(true);
                (s.chars.bold, s.chars.bold_cs) = (Some(true), Some(true));
                (s.chars.size, s.chars.size_cs) = (Some(24), Some(24));
                s.chars.font = Some(FontRef::Theme(ThemeFont::MajorHAnsi));
                s.chars.font_cs = Some(FontRef::Theme(ThemeFont::MajorBidi));
            }
            // Unlike Word's own, which leaves this to the author: the first
            // line hangs out, as the usual styles for sources want it.
            "bibliography" => {
                s = style("Bibliography", "Bibliography");
                s.para.indent_left = Some(720);
                s.para.indent_first = Some(-720);
            }
            "caption" => {
                s = style("Caption", "caption");
                s.para.space_after = Some(200);
                s.para.line_spacing = Some(LineSpacing::Auto(240));
                (s.chars.italic, s.chars.italic_cs) = (Some(true), Some(true));
                (s.chars.size, s.chars.size_cs) = (Some(18), Some(18));
                s.chars.color = Some(theme(ThemeColor::Text2, None));
            }
            "table of figures" => {
                s = style("TableofFigures", "table of figures");
                s.para.space_after = Some(0);
            }
            "toc heading" => {
                s = style("TOCHeading", "TOC Heading");
                if let Some(h) = self.style_named("heading 1") {
                    s.based_on = Some(h.id.clone());
                }
                // Not itself in the table of contents.
                s.para.outline = Some(9);
            }
            "title" => {
                s = style("Title", "Title");
                s.para.space_after = Some(0);
                (s.chars.size, s.chars.size_cs) = (Some(56), Some(56));
                s.chars.font = Some(FontRef::Theme(ThemeFont::MajorHAnsi));
                s.chars.font_cs = Some(FontRef::Theme(ThemeFont::MajorBidi));
            }
            "subtitle" => {
                s = style("Subtitle", "Subtitle");
                s.para.space_after = Some(160);
                s.chars.color = Some(Color::Rgb(0x5A5A5A));
            }
            "quote" => {
                s = style("Quote", "Quote");
                (s.para.space_before, s.para.space_after) = (Some(200), Some(160));
                (s.para.indent_left, s.para.indent_right) = (Some(864), Some(864));
                s.para.align = Some(Align::Center);
                (s.chars.italic, s.chars.italic_cs) = (Some(true), Some(true));
                s.chars.color = Some(Color::Rgb(0x404040));
            }
            "no spacing" => {
                s = Style::new("NoSpacing", "No Spacing", StyleKind::Paragraph);
                s.para.space_after = Some(0);
                s.para.line_spacing = Some(LineSpacing::Auto(240));
            }
            "list paragraph" => {
                s = style("ListParagraph", "List Paragraph");
                s.next = None;
                s.para.indent_left = Some(720);
            }
            "strong" => {
                s = Style::new("Strong", "Strong", StyleKind::Character);
                (s.chars.bold, s.chars.bold_cs) = (Some(true), Some(true));
            }
            "emphasis" => {
                s = Style::new("Emphasis", "Emphasis", StyleKind::Character);
                (s.chars.italic, s.chars.italic_cs) = (Some(true), Some(true));
            }
            _ => return None,
        }
        Some(s)
    }
}
