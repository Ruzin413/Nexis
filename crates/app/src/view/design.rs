//! What the Design tab does: the theme, sets of styles, and what is behind
//! and around the text of the pages.

use ed_editor::rich::SetupScope;
use ed_model::doc::{
    BorderLine, BorderPages, COLOR_SETS, FONT_SETS, PageBorder, PageBorders, THEMES, Theme,
    Watermark,
};
use ed_ui::actions::{DesignCommand, WATERMARKS};
use ed_ui::color_picker::Colors;
use ed_ui::colors::Paint;
use ed_ui::dialog::{Dialog, Input, Row};
use gpui::{Context, Window};

use super::DocumentView;

fn colors(theme: &Theme, i: usize) -> Option<Theme> {
    let (name, colors) = COLOR_SETS.get(i)?;
    Some(theme.with_colors(name, *colors))
}

fn fonts(theme: &Theme, i: usize) -> Option<Theme> {
    let (name, headings, text) = FONT_SETS.get(i)?;
    Some(theme.with_fonts(name, headings, text))
}

pub(super) const LINES: [(&str, BorderLine); 12] = [
    ("Line", BorderLine::Single),
    ("Thick line", BorderLine::Thick),
    ("Two lines", BorderLine::Double),
    ("Three lines", BorderLine::Triple),
    ("Dots", BorderLine::Dotted),
    ("Dashes", BorderLine::Dashed),
    ("Dash and dot", BorderLine::DotDash),
    ("Dash and two dots", BorderLine::DotDotDash),
    ("Wave", BorderLine::Wave),
    ("Two waves", BorderLine::DoubleWave),
    ("Thin and thick", BorderLine::ThinThick),
    ("Thick and thin", BorderLine::ThickThin),
];

const PAGES: [(&str, BorderPages); 3] = [
    ("All pages", BorderPages::All),
    ("The first page only", BorderPages::First),
    ("All but the first page", BorderPages::AllButFirst),
];

/// Its name and whether it is on top, left, bottom and right.
const SIDES: [(&str, &str); 4] = [
    ("top", "Top"),
    ("left", "Left"),
    ("bottom", "Bottom"),
    ("right", "Right"),
];

impl DocumentView {
    pub(super) fn design_command(
        &mut self,
        command: DesignCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use DesignCommand as D;
        let Some(e) = self.word() else { return };
        let theme = match command {
            D::Colors(i) => colors(e.theme(), i),
            D::Fonts(i) => fonts(e.theme(), i),
            D::Theme(i) => THEMES.get(i).map(|set| e.theme().with_all(set)),
            D::Effects(i) => Some(e.theme().with_effects(i)),
            _ => None,
        };
        let theme_colors = e.theme().colors;
        match command {
            D::Colors(_) | D::Fonts(_) | D::Theme(_) | D::Effects(_) => {
                self.word_edit(window, cx, |e| {
                    if let Some(theme) = theme {
                        e.set_theme(theme);
                    }
                });
            }
            D::StyleSet(i) => {
                self.word_edit(window, cx, |e| {
                    e.use_style_set(i);
                });
            }
            D::ParaSpacing(i) => {
                self.word_edit(window, cx, |e| {
                    e.set_para_spacing(i);
                });
            }
            D::Watermark { text, diagonal } => {
                let Some(text) = WATERMARKS.get(text) else {
                    return;
                };
                let new = Watermark {
                    diagonal,
                    ..Watermark::new(text)
                };
                self.word_edit(window, cx, |e| {
                    e.set_watermark(Some(&new));
                });
            }
            D::NoWatermark => {
                self.word_edit(window, cx, |e| {
                    e.set_watermark(None);
                });
            }
            D::PageColor(paint) => {
                let color = paint.rgb(&theme_colors);
                self.word_edit(window, cx, |e| {
                    e.set_page_color(color);
                });
            }
            D::AskWatermark => self.ask_watermark(window, cx),
            D::AskBorders => self.ask_borders(window, cx),
            D::BrowseTheme => self.browse_theme(window, cx),
            D::SaveTheme => self.save_theme(window, cx),
            D::AskDefault => self.ask_default(window, cx),
            D::Letters(l) => self.letter_command(l, window, cx),
        }
    }

    fn ask_watermark(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word() else { return };
        let old = e.watermark().cloned();
        let theme = e.theme().colors;
        let had = old.is_some();
        let old = old.unwrap_or_else(|| Watermark::new(""));
        let view = cx.entity();
        let size = old.size.map(|s| f64::from(s) / 2.0);
        Dialog::new("Watermark")
            .rows([
                Row::new("Words", Input::text("text", old.text.clone())),
                Row::new("Font", Input::text("font", old.font.clone())),
                Row::new(
                    "Size",
                    Input::points("size", size)
                        .range(1.0, 1000.0)
                        .hint("As large as fits"),
                ),
                Row::new(
                    "Color",
                    Input::color("color", Colors::new(theme, Paint::Rgb(old.color))),
                ),
                Row::new("", Input::check("diagonal", "Diagonal", old.diagonal)),
                Row::new("", Input::check("faded", "Half transparent", old.faded)),
            ])
            .on_ok(move |form, window, cx| {
                let text = form.text("text").trim().to_string();
                if text.is_empty() && !had {
                    return Err("Type the words that go behind the text.".into());
                }
                let font = form.text("font").trim();
                let new = Watermark {
                    font: match font.is_empty() {
                        true => old.font.clone(),
                        false => font.to_string(),
                    },
                    size: form.number("size").map(|s| (s * 2.0).round() as u32),
                    color: form.paint("color").rgb(&theme).unwrap_or(old.color),
                    diagonal: form.is_on("diagonal"),
                    faded: form.is_on("faded"),
                    ..Watermark::new(&text)
                };
                // No words any more: no watermark.
                let new = (!text.is_empty()).then_some(new);
                view.update(cx, |v, cx| {
                    v.word_edit(window, cx, |e| {
                        e.set_watermark(new.as_ref());
                    });
                });
                Ok(())
            })
            .open(window, cx);
    }

    fn ask_borders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word() else { return };
        let old = e.page_borders();
        let theme = e.theme().colors;
        let sections = e.doc().sections().len() > 1;
        let is_new = old.is_empty();
        let sides = old.sides();
        let first = sides.iter().flatten().next().copied().unwrap_or_default();
        let line = LINES.iter().position(|l| l.1 == first.line);
        let color = first.color.map_or(Paint::Clear, Paint::Rgb);
        let from_edge = is_new || old.from_edge;
        let pages = PAGES.iter().position(|p| p.1 == old.pages).unwrap_or(0);
        let checks = SIDES
            .iter()
            .zip(sides)
            .map(|((id, name), side)| Input::check(id, *name, is_new || side.is_some()));
        let mut rows = vec![
            Row::of("Sides", checks),
            Row::new(
                "Line",
                Input::choice("line", LINES.map(|l| l.0), line.unwrap_or(0)),
            ),
            Row::new(
                "Width",
                Input::points("width", f64::from(first.width) / 8.0)
                    .range(0.25, 12.0)
                    .step(0.25),
            ),
            Row::new(
                "Color",
                Input::color("color", Colors::new(theme, color).clear("Automatic")),
            ),
            Row::new(
                "Distance",
                Input::points("space", f64::from(first.space)).range(0.0, 31.0),
            ),
            Row::new(
                "Measured from",
                Input::choice(
                    "from",
                    ["The edge of the page", "The text"],
                    usize::from(!from_edge),
                ),
            ),
            Row::new("On", Input::choice("pages", PAGES.map(|p| p.0), pages)),
        ];
        if sections {
            let input = Input::choice("scope", ["This section", "Whole document"], 1);
            rows.push(Row::new("For", input));
        }
        let view = cx.entity();
        Dialog::new("Page Borders")
            .rows(rows)
            .on_ok(move |form, window, cx| {
                let number = |id, usual: u8| form.number(id).unwrap_or(f64::from(usual));
                let one = PageBorder {
                    line: match form.chosen("line") {
                        // One of pictures stays until another is chosen.
                        Some(0) if line.is_none() && !is_new => first.line,
                        i => LINES[i.unwrap_or(0).min(LINES.len() - 1)].1,
                    },
                    width: (number("width", 1) * 8.0).round().clamp(2.0, 96.0) as u8,
                    space: number("space", 24).round().clamp(0.0, 31.0) as u8,
                    color: form.paint("color").rgb(&theme),
                    shadow: first.shadow,
                };
                let side = |i: usize| form.is_on(SIDES[i].0).then_some(one);
                let new = PageBorders {
                    top: side(0),
                    left: side(1),
                    bottom: side(2),
                    right: side(3),
                    from_edge: form.chosen("from") != Some(1),
                    pages: PAGES[form.chosen("pages").unwrap_or(0).min(2)].1,
                };
                let scope = match form.chosen("scope") {
                    Some(0) => SetupScope::ThisSection,
                    _ => SetupScope::WholeDocument,
                };
                view.update(cx, |v, cx| {
                    v.word_edit(window, cx, |e| {
                        e.set_page_borders(scope, new);
                    });
                });
                Ok(())
            })
            .open(window, cx);
    }
}
