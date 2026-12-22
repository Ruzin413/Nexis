//! The look of the whole text: sets of styles, and the space between
//! paragraphs and lines.

use ed_model::doc::{
    Align, CharFormat, Color, Defaults, LineSpacing, Style, StyleKind, ThemeColor,
};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::DocEditor;

/// How one style looks in a set.
struct Look {
    /// As Word calls it.
    style: &'static str,
    /// Half-points.
    size: u32,
    /// A colour of the theme and how much of it is left when it is darkened.
    color: (ThemeColor, Option<u8>),
    bold: bool,
    italic: bool,
    center: bool,
    /// Twips before and after.
    space: (u32, u32),
}

const fn look(
    style: &'static str,
    size: u32,
    color: (ThemeColor, Option<u8>),
    space: (u32, u32),
) -> Look {
    Look {
        style,
        size,
        color,
        bold: false,
        italic: false,
        center: false,
        space,
    }
}

impl Look {
    const fn bold(self) -> Look {
        Look { bold: true, ..self }
    }

    const fn italic(self) -> Look {
        Look {
            italic: true,
            ..self
        }
    }

    const fn center(self) -> Look {
        Look {
            center: true,
            ..self
        }
    }
}

const TEXT: (ThemeColor, Option<u8>) = (ThemeColor::Text1, None);
const DARK: (ThemeColor, Option<u8>) = (ThemeColor::Text2, None);
const ONE: (ThemeColor, Option<u8>) = (ThemeColor::Accent1, Some(0xBF));
const TWO: (ThemeColor, Option<u8>) = (ThemeColor::Accent2, Some(0xBF));

/// Titles, headings and quotes of a set.
type Set = (&'static str, [Look; 6]);

static SETS: [Set; 6] = [
    (
        "Office",
        [
            look("Title", 56, TEXT, (0, 0)),
            look("Subtitle", 22, TEXT, (0, 160)),
            look("heading 1", 32, ONE, (240, 0)),
            look("heading 2", 26, ONE, (40, 0)),
            look("heading 3", 24, (ThemeColor::Accent1, Some(0x7F)), (40, 0)),
            look("Quote", 22, TEXT, (200, 160)).italic().center(),
        ],
    ),
    (
        "Clear",
        [
            look("Title", 64, TEXT, (0, 120)).bold(),
            look("Subtitle", 28, ONE, (0, 320)),
            look("heading 1", 36, TEXT, (400, 120)).bold(),
            look("heading 2", 28, TEXT, (280, 80)).bold(),
            look("heading 3", 24, ONE, (200, 60)).bold(),
            look("Quote", 24, ONE, (200, 200)).italic(),
        ],
    ),
    (
        "Centered",
        [
            look("Title", 60, DARK, (240, 80)).center(),
            look("Subtitle", 26, TWO, (0, 480)).italic().center(),
            look("heading 1", 34, DARK, (480, 160)).center(),
            look("heading 2", 28, TWO, (320, 120)).center(),
            look("heading 3", 24, DARK, (240, 80)).italic().center(),
            look("Quote", 24, DARK, (240, 240)).italic().center(),
        ],
    ),
    (
        "Compact",
        [
            look("Title", 40, ONE, (0, 40)).bold(),
            look("Subtitle", 20, TEXT, (0, 120)).italic(),
            look("heading 1", 26, ONE, (160, 40)).bold(),
            look("heading 2", 23, ONE, (120, 20)).bold(),
            look("heading 3", 22, TEXT, (80, 0)).bold(),
            look("Quote", 21, TEXT, (80, 80)).italic(),
        ],
    ),
    (
        "Large",
        [
            look("Title", 88, ONE, (0, 160)),
            look("Subtitle", 32, TEXT, (0, 560)),
            look("heading 1", 48, ONE, (560, 160)),
            look("heading 2", 36, TWO, (400, 120)),
            look("heading 3", 28, TEXT, (280, 80)).bold(),
            look("Quote", 30, TWO, (280, 280)),
        ],
    ),
    (
        "Quiet",
        [
            look("Title", 48, TEXT, (0, 80)),
            look("Subtitle", 24, TEXT, (0, 320)).italic(),
            look("heading 1", 30, TEXT, (360, 100)),
            look("heading 2", 26, TEXT, (240, 80)).italic(),
            look("heading 3", 22, TEXT, (200, 40)).bold(),
            look("Quote", 22, TEXT, (160, 160)).italic(),
        ],
    ),
];

/// The names of the sets of styles.
pub fn style_sets() -> impl Iterator<Item = &'static str> {
    SETS.iter().map(|s| s.0)
}

/// Name, twips before and after a paragraph, and the lines in 240ths: as
/// Word has them.
pub const PARA_SPACINGS: [(&str, u32, u32, i32); 6] = [
    ("No Paragraph Space", 0, 0, 240),
    ("Compact", 0, 80, 240),
    ("Tight", 0, 120, 276),
    ("Open", 0, 200, 276),
    ("Relaxed", 0, 120, 360),
    ("Double", 0, 160, 480),
];

fn dressed(old: Style, l: &Look) -> Style {
    let (color, shade) = l.color;
    let align = if l.center { Align::Center } else { Align::Left };
    let set = |on: bool| on.then_some(true);
    Style {
        chars: CharFormat {
            size: Some(l.size),
            size_cs: Some(l.size),
            bold: set(l.bold),
            bold_cs: set(l.bold),
            italic: set(l.italic),
            italic_cs: set(l.italic),
            color: Some(Color::Theme {
                color,
                tint: None,
                shade,
            }),
            look: None,
            ..old.chars
        },
        para: ed_model::doc::ParaFormat {
            align: Some(align),
            space_before: Some(l.space.0 as _),
            space_after: Some(l.space.1 as _),
            borders: None,
            shading: None,
            ..old.para
        },
        ..old
    }
}

impl<S: Shaper> DocEditor<S> {
    /// Gives the titles and headings the looks of a set of
    /// [`style_sets`].
    pub fn use_style_set(&mut self, set: usize) -> bool {
        let Some((_, looks)) = SETS.get(set) else {
            return false;
        };
        let doc = &self.core.doc;
        let ops = looks.iter().filter_map(|l| {
            let own = doc.style_named(l.style).cloned();
            let old = own.clone().or_else(|| {
                Some(Style {
                    in_gallery: true,
                    ..doc.builtin_style(l.style)?
                })
            })?;
            let id = old.id.clone();
            let new = dressed(old, l);
            (own.as_ref() != Some(&new)).then_some(DocOp::SetStyle {
                id,
                style: Some(new),
            })
        });
        let ops: Vec<_> = ops.collect();
        !ops.is_empty() && self.apply_ops("Style set", ops).is_ok()
    }

    /// The set whose looks the styles have.
    pub fn style_set(&self) -> Option<usize> {
        let doc = &self.core.doc;
        SETS.iter().position(|(_, looks)| {
            looks.iter().all(|l| {
                let own = doc.style_named(l.style);
                own.is_some_and(|s| *s == dressed(s.clone(), l))
            })
        })
    }

    /// The space around paragraphs that say nothing about it: a place in
    /// [`PARA_SPACINGS`].
    pub fn set_para_spacing(&mut self, i: usize) -> bool {
        let Some(&(_, before, after, line)) = PARA_SPACINGS.get(i) else {
            return false;
        };
        let doc = &self.core.doc;
        let mut ops = Vec::new();
        let mut defaults = doc.defaults.clone();
        defaults.para.space_before = Some(before as _);
        defaults.para.space_after = Some(after as _);
        defaults.para.line_spacing = Some(LineSpacing::Auto(line as _));
        if defaults != doc.defaults {
            ops.push(DocOp::SetDefaults(defaults));
        }
        // What the style of plain text says would hide it.
        if let Some(normal) = doc.default_style(StyleKind::Paragraph) {
            let mut new = normal.clone();
            new.para.space_before = None;
            new.para.space_after = None;
            new.para.line_spacing = None;
            if new != *normal {
                ops.push(DocOp::SetStyle {
                    id: new.id.clone(),
                    style: Some(new),
                });
            }
        }
        !ops.is_empty() && self.apply_ops("Paragraph spacing", ops).is_ok()
    }

    pub fn para_spacing(&self) -> Option<usize> {
        let Defaults { para, .. } = &self.core.doc.defaults;
        PARA_SPACINGS.iter().position(|&(_, before, after, line)| {
            para.space_before.unwrap_or(0) == before as _
                && para.space_after.unwrap_or(0) == after as _
                && para.line_spacing == Some(LineSpacing::Auto(line as _))
        })
    }
}

#[cfg(test)]
mod tests {
    use ed_text::FakeShaper;

    use super::*;

    #[test]
    fn a_set_changes_the_styles_in_one_step() {
        let mut e = DocEditor::new(FakeShaper, ed_docx::blank());
        assert_eq!(e.style_set(), None);
        assert!(e.use_style_set(2));
        assert_eq!(e.style_set(), Some(2));
        let h = e.doc().style_named("heading 1").unwrap();
        assert_eq!(
            (h.chars.size, h.para.align.clone()),
            (Some(34), Some(Align::Center))
        );
        // What a set does not speak of stays.
        assert_eq!((h.para.keep_next, h.para.outline), (Some(true), Some(0)));
        assert!(e.doc().style_named("Quote").is_some());
        // The file has it.
        let saved = ed_docx::save_new(e.doc()).unwrap();
        let (again, _) = ed_docx::open(&saved).unwrap();
        let read = again.style_named("heading 1").unwrap();
        assert_eq!(
            (read.chars.size, &read.para.align),
            (Some(34), &Some(Align::Center))
        );
        assert!(e.undo());
        assert!(!e.can_undo() && e.doc().style_named("Quote").is_none());
    }

    #[test]
    fn spacing_is_set_for_all_plain_text() {
        let mut e = DocEditor::new(FakeShaper, ed_docx::blank());
        assert_eq!(e.para_spacing(), None);
        assert!(e.set_para_spacing(5));
        assert!(!e.set_para_spacing(5));
        assert_eq!(e.para_spacing(), Some(5));
        let saved = ed_docx::save_new(e.doc()).unwrap();
        let (again, _) = ed_docx::open(&saved).unwrap();
        assert_eq!(
            again.defaults.para.line_spacing,
            Some(LineSpacing::Auto(480))
        );
        assert_eq!(again.defaults.para.space_after, Some(160));
        assert!(e.undo());
        assert_eq!(e.para_spacing(), None);
    }
}
