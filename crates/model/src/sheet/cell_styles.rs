//! Turned text, patterns behind cells, and the named styles of cells.

use std::sync::Arc;

use super::{Border, BorderLine, Borders, Style, Theme, apply_tint};

/// Which way the text of a cell runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Turn {
    #[default]
    Level,
    /// Counterclockwise, from -90 (reading down) to 90 (reading up). Never 0.
    Degrees(i8),
    /// The letters stand below each other.
    Stacked,
}

impl Turn {
    pub fn degrees(d: i32) -> Turn {
        match d.clamp(-90, 90) {
            0 => Turn::Level,
            d => Turn::Degrees(d as i8),
        }
    }
}

/// Lines or dots over the color of a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Pattern {
    pub kind: PatternKind,
    /// 0xRRGGBB; `None` is black.
    pub color: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PatternKind {
    DarkGray,
    MediumGray,
    LightGray,
    Gray125,
    Gray0625,
    DarkHorizontal,
    DarkVertical,
    DarkDown,
    DarkUp,
    DarkGrid,
    DarkTrellis,
    LightHorizontal,
    LightVertical,
    LightDown,
    LightUp,
    LightGrid,
    LightTrellis,
}

impl PatternKind {
    pub const ALL: [PatternKind; 17] = [
        PatternKind::DarkGray,
        PatternKind::MediumGray,
        PatternKind::LightGray,
        PatternKind::Gray125,
        PatternKind::Gray0625,
        PatternKind::DarkHorizontal,
        PatternKind::DarkVertical,
        PatternKind::DarkDown,
        PatternKind::DarkUp,
        PatternKind::DarkGrid,
        PatternKind::DarkTrellis,
        PatternKind::LightHorizontal,
        PatternKind::LightVertical,
        PatternKind::LightDown,
        PatternKind::LightUp,
        PatternKind::LightGrid,
        PatternKind::LightTrellis,
    ];

    /// How much of the cell the pattern covers, measured on a page of the real
    /// Excel: its grays are lighter there than their names (75%, 50%, ...) say.
    fn share(self) -> f64 {
        use PatternKind::*;
        match self {
            DarkTrellis => 0.75,
            DarkGray | DarkHorizontal | DarkVertical | DarkDown | DarkUp | DarkGrid => 0.5,
            LightGrid | LightTrellis => 0.4375,
            MediumGray | LightHorizontal | LightVertical | LightDown | LightUp => 0.25,
            LightGray => 0.125,
            Gray125 => 0.0625,
            Gray0625 => 0.03125,
        }
    }
}

impl Style {
    /// The color behind the text; a pattern as the color it has from afar.
    pub fn shown_fill(&self) -> Option<u32> {
        let Some(p) = self.pattern else {
            return self.fill_color;
        };
        let (back, front) = (
            self.fill_color.unwrap_or(0xFFFFFF),
            p.color.unwrap_or_default(),
        );
        let share = p.kind.share();
        let mix = |shift: u32| {
            let part = |c: u32| f64::from((c >> shift) & 0xFF);
            ((part(back) * (1.0 - share) + part(front) * share).round() as u32) << shift
        };
        Some(mix(16) | mix(8) | mix(0))
    }
}

/// A look with a name, as in the list Cell Styles.
#[derive(Clone, Debug, PartialEq)]
pub struct NamedStyle {
    pub name: Arc<str>,
    /// The number files give the styles that every workbook has.
    pub built_in: Option<u32>,
    /// What it changes in a cell; the rest stays.
    pub sets: Sets,
    pub style: Style,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sets {
    pub number: bool,
    pub font: bool,
    pub fill: bool,
    pub border: bool,
    pub alignment: bool,
    pub protection: bool,
}

impl Sets {
    pub const ALL: Sets = Sets {
        number: true,
        font: true,
        fill: true,
        border: true,
        alignment: true,
        protection: true,
    };
    const NONE: Sets = Sets {
        number: false,
        font: false,
        fill: false,
        border: false,
        alignment: false,
        protection: false,
    };
}

/// The name of the style that every cell has without another.
pub const NORMAL_STYLE: &str = "Normal";

impl NamedStyle {
    /// Gives `to` this look.
    pub fn put_on(&self, to: &mut Style) {
        let from = &self.style;
        if self.sets.number {
            to.number_format.clone_from(&from.number_format);
        }
        if self.sets.font {
            to.font_name.clone_from(&from.font_name);
            to.font_size = from.font_size;
            to.font_color = from.font_color;
            (to.bold, to.italic) = (from.bold, from.italic);
            (to.underline, to.strike) = (from.underline, from.strike);
            (to.themed.font, to.themed.face) = (from.themed.font, from.themed.face);
        }
        if self.sets.fill {
            to.fill_color = from.fill_color;
            to.pattern = from.pattern;
            (to.themed.fill, to.themed.pattern) = (from.themed.fill, from.themed.pattern);
        }
        if self.sets.border {
            to.borders = from.borders;
            to.themed.lines = from.themed.lines;
        }
        if self.sets.alignment {
            (to.h_align, to.v_align) = (from.h_align, from.v_align);
            (to.indent, to.wrap) = (from.indent, from.wrap);
            (to.turn, to.shrink) = (from.turn, from.shrink);
        }
        if self.sets.protection {
            to.unlocked = from.unlocked;
            to.formula_hidden = from.formula_hidden;
        }
        to.cell_style = (&*self.name != NORMAL_STYLE).then(|| self.name.clone());
    }

    /// The styles every workbook has, with the colors of its theme.
    pub fn built_in(theme: &Theme) -> Vec<NamedStyle> {
        const FILL: Sets = Sets {
            fill: true,
            ..Sets::NONE
        };
        const FONT: Sets = Sets {
            font: true,
            ..Sets::NONE
        };
        const LINE: Sets = Sets {
            border: true,
            ..Sets::NONE
        };
        const NUMBER: Sets = Sets {
            number: true,
            ..Sets::NONE
        };
        let with = |a: Sets, b: Sets| Sets {
            number: a.number || b.number,
            font: a.font || b.font,
            fill: a.fill || b.fill,
            border: a.border || b.border,
            ..Sets::NONE
        };
        let mut out = Vec::new();
        let mut add = |name: &str, id: u32, sets: Sets, style: Style| {
            out.push(NamedStyle {
                name: name.into(),
                built_in: Some(id),
                sets,
                style,
            });
        };
        let line = |line, color| {
            Some(Border {
                line,
                color: Some(color),
            })
        };
        let around = |kind, color| Borders {
            left: line(kind, color),
            right: line(kind, color),
            top: line(kind, color),
            bottom: line(kind, color),
            ..Borders::default()
        };
        let below = |kind, color| Borders {
            bottom: line(kind, color),
            ..Borders::default()
        };
        let font = |color: u32| Style {
            font_color: Some(color),
            ..Style::default()
        };
        let back = |fill: u32, color: u32| Style {
            fill_color: Some(fill),
            ..font(color)
        };
        let (light, text, dark, accent) = (theme.0[0], theme.0[1], theme.0[3], theme.0[4]);
        add(NORMAL_STYLE, 0, Sets::ALL, Style::default());
        let both = with(FONT, FILL);
        let boxed = with(both, LINE);
        add("Bad", 27, both, back(0xFFC7CE, 0x9C0006));
        add("Good", 26, both, back(0xC6EFCE, 0x006100));
        add("Neutral", 28, both, back(0xFFEB9C, 0x9C5700));
        let cell = |style: Style, kind, color| Style {
            borders: around(kind, color),
            ..style
        };
        let bold = |style: Style| Style {
            bold: true,
            ..style
        };
        use BorderLine::{Double, Medium, Thick, Thin};
        let calculation = bold(cell(back(0xF2F2F2, 0xFA7D00), Thin, 0x7F7F7F));
        add("Calculation", 22, boxed, calculation);
        let check = bold(cell(back(0xA5A5A5, light), Double, 0x3F3F3F));
        add("Check Cell", 23, boxed, check);
        let explain = Style {
            italic: true,
            ..font(0x7F7F7F)
        };
        add("Explanatory Text", 53, FONT, explain);
        let input = cell(back(0xFFCC99, 0x3F3F76), Thin, 0x7F7F7F);
        add("Input", 20, boxed, input);
        let linked = Style {
            borders: below(Double, 0xFF8001),
            ..font(0xFA7D00)
        };
        add("Linked Cell", 24, with(FONT, LINE), linked);
        let note = Style {
            fill_color: Some(0xFFFFCC),
            borders: around(Thin, 0xB2B2B2),
            ..Style::default()
        };
        add("Note", 10, with(FILL, LINE), note);
        let output = bold(cell(back(0xF2F2F2, 0x3F3F3F), Thin, 0x3F3F3F));
        add("Output", 21, boxed, output);
        add("Warning Text", 11, FONT, font(0xFF0000));
        let title = Style {
            font_name: Some("Cambria".into()),
            font_size: Some(18.0),
            ..font(dark)
        };
        add("Title", 15, FONT, title);
        let heading = |size: f64, borders| Style {
            font_size: Some(size),
            borders,
            ..bold(font(dark))
        };
        let lined = with(FONT, LINE);
        let first = heading(15.0, below(Thick, accent));
        add("Heading 1", 16, lined, first);
        let second = below(Thick, apply_tint(accent, 0.499984740745262));
        add("Heading 2", 17, lined, heading(13.0, second));
        let third = below(Medium, apply_tint(accent, 0.3999755851924192));
        add("Heading 3", 18, lined, heading(11.0, third));
        add("Heading 4", 19, FONT, heading(11.0, Borders::default()));
        let total = Style {
            borders: Borders {
                top: line(Thin, accent),
                bottom: line(Double, accent),
                ..Borders::default()
            },
            ..bold(font(text))
        };
        add("Total", 25, lined, total);
        for (share, tint, first) in [
            ("20% - ", 0.7999816888943144, 30),
            ("40% - ", 0.5999938962981048, 31),
            ("60% - ", 0.3999755851924192, 32),
            ("", 0.0, 29),
        ] {
            for i in 0..6 {
                let color = apply_tint(theme.0[4 + i as usize], tint);
                let name = format!("{share}Accent{}", i + 1);
                let on = if share.is_empty() { light } else { text };
                add(&name, first + 4 * i, both, back(color, on));
            }
        }
        let number = |code: &str| Style {
            number_format: code.into(),
            ..Style::default()
        };
        add("Comma", 3, NUMBER, number(COMMA));
        add("Comma [0]", 6, NUMBER, number(COMMA_WHOLE));
        add("Currency", 4, NUMBER, number(CURRENCY));
        add("Currency [0]", 7, NUMBER, number(CURRENCY_WHOLE));
        add("Percent", 5, NUMBER, number("0%"));
        super::pages_theme::mark_built_in(&mut out, theme);
        out
    }
}

const COMMA: &str = "_(* #,##0.00_);_(* \\(#,##0.00\\);_(* \"-\"??_);_(@_)";
const COMMA_WHOLE: &str = "_(* #,##0_);_(* \\(#,##0\\);_(* \"-\"_);_(@_)";
const CURRENCY: &str = "_(\"$\"* #,##0.00_);_(\"$\"* \\(#,##0.00\\);_(\"$\"* \"-\"??_);_(@_)";
const CURRENCY_WHOLE: &str = "_(\"$\"* #,##0_);_(\"$\"* \\(#,##0\\);_(\"$\"* \"-\"_);_(@_)";
