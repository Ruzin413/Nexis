//! Pictures, shapes and text boxes over the cells, as the ribbon asks for
//! them.

use std::cell::RefCell;
use std::rc::Rc;

use ed_grid::{ObjectOrder, ObjectSort, SheetEvent, SheetView, Stage};
use ed_model::doc::{Align, Color, Theme, ThemeColor};
use ed_model::slide_ops::{AlignShapes, Axis};
use ed_model::slides::{Fill, Outline, ShadowSetting, SlideError, TextAnchor};
use ed_shapes::EndKind;
use ed_slides::NewShape;
use ed_slides::fancy::styles;
use ed_ui::actions::{
    FancyPicture, ObjectAlign, ObjectKind, ObjectOrder as Order, SheetObject, SheetObjectCommand,
    SlideFancyState,
};
use ed_ui::colors::Paint;
use ed_ui::{CellVAlign, FormatCommand, FormatState, ParaAlign, SheetCommand, SheetFormat};
use gpui::{App, Context, Entity, PathPromptOptions};

use super::SheetPane;

/// Bytes of one picture file at most.
const LARGEST: u64 = 128 << 20;
/// EMU in an eighth of a point.
const EIGHTH: f64 = 12_700.0 / 8.0;

const SLOTS: [ThemeColor; 12] = [
    ThemeColor::Text1,
    ThemeColor::Background1,
    ThemeColor::Text2,
    ThemeColor::Background2,
    ThemeColor::Accent1,
    ThemeColor::Accent2,
    ThemeColor::Accent3,
    ThemeColor::Accent4,
    ThemeColor::Accent5,
    ThemeColor::Accent6,
    ThemeColor::Hyperlink,
    ThemeColor::FollowedHyperlink,
];

/// The color of the file for one chosen in the ribbon.
fn color_of(paint: Paint) -> Option<Color> {
    // Lighter by 40 percent keeps 60 percent of the color.
    let keep = |percent: u8| {
        let part = f32::from(100 - percent.min(100)) / 100.0;
        Some((part * 255.0).round() as u8)
    };
    Some(match paint {
        Paint::Clear => return None,
        Paint::Rgb(c) => Color::Rgb(c),
        Paint::Theme { slot, tint } => {
            let part = keep(tint.unsigned_abs());
            Color::Theme {
                color: *SLOTS.get(usize::from(slot))?,
                tint: part.filter(|_| tint > 0),
                shade: part.filter(|_| tint < 0),
            }
        }
    })
}

fn paint_of(color: Option<&Color>) -> Paint {
    let percent = |keep: u8| 100 - (f32::from(keep) / 2.55).round() as i8;
    match color {
        None => Paint::Clear,
        Some(Color::Auto) => Paint::Rgb(0),
        Some(Color::Rgb(c)) => Paint::Rgb(*c),
        Some(Color::Mixed { color, white, left }) => {
            let part = (100 - left.clamp(&0, &100_000) / 1000) as i8;
            Paint::Theme {
                slot: color.slot() as u8,
                tint: if *white { part } else { -part },
            }
        }
        Some(Color::Theme { color, tint, shade }) => Paint::Theme {
            slot: color.slot() as u8,
            tint: match (tint, shade) {
                (Some(t), _) => percent(*t),
                (None, Some(s)) => -percent(*s),
                (None, None) => 0,
            },
        },
    }
}

/// The pictures of Fancy Text, made anew when the colors of the workbook
/// change.
#[derive(Default)]
pub(super) struct Letters(RefCell<Option<(Theme, Rc<Vec<FancyPicture>>)>>);

impl Letters {
    /// The looks to choose from, and that of the selected letters.
    pub(super) fn state(&self, sheet: &SheetView) -> SlideFancyState {
        let theme = sheet.book().object_theme();
        let mut made = self.0.borrow_mut();
        if made.as_ref().is_none_or(|m| m.0 != theme) {
            let pictures = crate::deck::fancy::pictures(|c| theme.color_rgb(c));
            *made = Some((theme.clone(), Rc::new(pictures)));
        }
        let styles = made.as_ref().map(|m| m.1.clone()).unwrap_or_default();
        let Some(now) = sheet.letter_state() else {
            return SlideFancyState {
                styles,
                ..SlideFancyState::default()
            };
        };
        let known = |name: &str| ed_shapes::warp_names().find(|n| *n == name);
        let line = now.look.outline.and_then(|l| l.fill);
        SlideFancyState {
            styles,
            text: true,
            bends: now.bends,
            form: now.form.as_deref().and_then(known),
            line: match &line {
                Some(Fill::Solid(c)) => Some(theme.color_rgb(c)),
                _ => None,
            },
            shadow: matches!(now.look.shadow, Some(ShadowSetting::On(_))),
        }
    }
}

/// The selected objects, for the ribbon.
pub(super) fn state(sheet: &SheetView) -> Option<SheetObject> {
    let s = sheet.object_state()?;
    Some(SheetObject {
        kind: match s.sort {
            ObjectSort::Picture => ObjectKind::Picture,
            ObjectSort::Chart => ObjectKind::Chart,
            ObjectSort::Line => ObjectKind::Line,
            ObjectSort::TextBox => ObjectKind::TextBox,
            ObjectSort::Shape | ObjectSort::Group => ObjectKind::Shape,
        },
        count: s.count,
        can_group: s.can_group,
        can_ungroup: s.can_ungroup,
        takes_text: s.takes_text,
        diagram: sheet.diagram().is_some(),
        fill: paint_of(s.fill.as_ref()),
        outline: paint_of(s.outline.as_ref()),
        weight: s.weight.map_or(0, |w| (w as f64 / EIGHTH).round() as u16),
        arrows: s.arrows,
        theme: sheet.book().object_theme().colors,
    })
}

/// What the Home tab shows while an object with text is selected.
pub(super) fn text_format(sheet: &SheetView) -> Option<SheetFormat> {
    let s = sheet.object_state().filter(|s| s.takes_text)?;
    let t = s.text;
    let align = match t.align {
        Some(Align::Center) => ParaAlign::Center,
        Some(Align::Right) => ParaAlign::Right,
        Some(Align::Justify | Align::Distribute) => ParaAlign::Justify,
        _ => ParaAlign::Left,
    };
    Some(SheetFormat {
        text: FormatState {
            bold: t.bold,
            italic: t.italic,
            underline: t.underline,
            strike: t.strike,
            size: t.size,
            font: t.font,
            color: t.color,
            ..FormatState::default()
        },
        align: Some(align),
        v_align: match s.anchor {
            TextAnchor::Middle => CellVAlign::Middle,
            TextAnchor::Bottom => CellVAlign::Bottom,
            _ => CellVAlign::Top,
        },
        fill: match s.fill {
            Some(Color::Rgb(c)) => Some(c),
            _ => None,
        },
        ..SheetFormat::default()
    })
}

/// Formats the text of the selected objects. False when none is selected.
pub(super) fn format(sheet: &Entity<SheetView>, command: &FormatCommand, cx: &mut App) -> bool {
    if !sheet.read(cx).has_drawing() {
        return false;
    }
    type Change = Box<dyn FnOnce(&mut Stage) -> Result<(), SlideError>>;
    let (label, f): (_, Change) = match command.clone() {
        FormatCommand::Bold => ("Bold", Box::new(|e| e.toggle_bold())),
        FormatCommand::Italic => ("Italic", Box::new(|e| e.toggle_italic())),
        FormatCommand::Underline => ("Underline", Box::new(|e| e.toggle_underline())),
        FormatCommand::Strike => ("Strikethrough", Box::new(|e| e.toggle_strike())),
        FormatCommand::Align(a) => {
            let align = match a {
                ParaAlign::Left => Align::Left,
                ParaAlign::Center => Align::Center,
                ParaAlign::Right => Align::Right,
                ParaAlign::Justify => Align::Justify,
            };
            ("Alignment", Box::new(move |e| e.set_align(align)))
        }
        FormatCommand::Bullets => ("Bullets", Box::new(|e| e.toggle_bullets())),
        FormatCommand::Numbers => ("Numbering", Box::new(|e| e.toggle_numbers())),
        FormatCommand::Indent(more) => {
            let by = if more { 1 } else { -1 };
            ("Indent", Box::new(move |e| e.change_level(by)))
        }
        FormatCommand::Size(points) => ("Font size", Box::new(move |e| e.set_size(points))),
        FormatCommand::Grow(up) => (
            "Font size",
            Box::new(move |e| {
                let now = f64::from(e.text_state().size.unwrap_or(11.0));
                e.set_size(super::step_size(now, up) as f32)
            }),
        ),
        FormatCommand::Font(name) => ("Font", Box::new(move |e| e.set_font(&name))),
        FormatCommand::Color(color) => ("Font color", Box::new(move |e| e.set_color(color))),
        FormatCommand::Highlight(_)
        | FormatCommand::Style(_)
        | FormatCommand::LineSpacing(_)
        | FormatCommand::ParaSpacing(..) => return true,
    };
    sheet.update(cx, |s, cx| s.edit_objects(label, cx, f));
    true
}

/// What buttons for cells do to the selected objects. False when they are
/// for the cells.
pub(super) fn on_objects(
    s: &mut SheetView,
    command: &SheetCommand,
    cx: &mut Context<SheetView>,
) -> bool {
    if !s.has_drawing() {
        return false;
    }
    match command {
        SheetCommand::Fill(color) => s.fill_objects(color.map(Color::Rgb), cx),
        SheetCommand::VAlign(v) => s.anchor_text(
            match v {
                CellVAlign::Top => TextAnchor::Top,
                CellVAlign::Middle => TextAnchor::Middle,
                CellVAlign::Bottom => TextAnchor::Bottom,
            },
            cx,
        ),
        _ => return false,
    }
    true
}

pub(super) fn run(pane: &mut SheetPane, command: SheetObjectCommand, cx: &mut Context<SheetPane>) {
    use SheetObjectCommand as C;
    if command == C::Pictures {
        return pane
            .sheet
            .update(cx, |_, cx| cx.emit(crate::wanted::WantPicture));
    }
    pane.sheet.update(cx, |s, cx| match command {
        C::Pictures => {}
        C::TextBox => s.draw_next(NewShape::TextBox, cx),
        C::Draw(pick) => {
            let (preset, arrows) = (pick.preset, pick.arrows);
            s.draw_next(NewShape::Form { preset, arrows }, cx);
        }
        C::Icon(name) => s.insert_icon(name, cx),
        C::Diagram(kind) => s.insert_diagram(kind, cx),
        C::DiagramList => cx.emit(SheetEvent::Diagram { fresh: false }),
        C::Fancy(i) => {
            if let Some(style) = styles().get(i) {
                s.insert_fancy(style, cx);
            }
        }
        C::LetterStyle(i) => {
            if let Some(style) = styles().get(i) {
                s.restyle_letters(style, cx);
            }
        }
        C::Bend(form) => s.bend_text(form, cx),
        C::LetterLine(rgb) => s.change_letters(
            |look| {
                look.outline = rgb.map(|c| Outline {
                    width: look.outline.as_ref().and_then(|l| l.width).or(Some(9_525)),
                    fill: Some(Fill::Solid(Color::Rgb(c))),
                    ..Outline::default()
                });
            },
            cx,
        ),
        C::LetterShadow(on) => s.change_letters(
            |look| look.shadow = on.then(|| ShadowSetting::On(Default::default())),
            cx,
        ),
        C::Order(how) => s.order_objects(
            match how {
                Order::Forward => ObjectOrder::Forward,
                Order::ToFront => ObjectOrder::ToFront,
                Order::Backward => ObjectOrder::Backward,
                Order::ToBack => ObjectOrder::ToBack,
            },
            cx,
        ),
        C::Align(to) => {
            let to = match to {
                ObjectAlign::Left => AlignShapes::Left,
                ObjectAlign::Center => AlignShapes::Center,
                ObjectAlign::Right => AlignShapes::Right,
                ObjectAlign::Top => AlignShapes::Top,
                ObjectAlign::Middle => AlignShapes::Middle,
                ObjectAlign::Bottom => AlignShapes::Bottom,
            };
            s.change_objects("Align", cx, |e| match e.selected_shapes().len() {
                0 | 1 => Ok(()),
                _ => e.align_selected(to),
            });
        }
        C::Distribute { across } => {
            let axis = if across {
                Axis::Horizontal
            } else {
                Axis::Vertical
            };
            s.change_objects("Distribute", cx, |e| match e.selected_shapes().len() {
                0..=2 => Ok(()),
                _ => e.distribute_selected(axis),
            });
        }
        C::Group => s.group_objects(cx),
        C::Ungroup => s.ungroup_objects(cx),
        C::Turn(degrees) => s.turn_objects(degrees, cx),
        C::Flip { across } => s.flip_objects(across, cx),
        C::EditText => s.write_in_object(cx),
        C::ChangeShape(preset) => {
            s.change_objects("Change shape", cx, |e| e.change_form(preset));
        }
        C::Arrows(on) => {
            let kind = |on| Some(if on { EndKind::Triangle } else { EndKind::None });
            s.change_objects("Arrows", cx, |e| e.set_line_ends(kind(on[0]), kind(on[1])));
        }
        C::Fill(paint) => s.fill_objects(color_of(paint), cx),
        C::Outline(paint) => s.outline_objects(color_of(paint), cx),
        C::Weight(eighths) => {
            s.weigh_outline((f64::from(eighths) * EIGHTH).round() as i64, cx);
        }
        C::Dash(dash) => s.dash_outline(dash, cx),
        C::Shadow(on) => s.shade_objects(on, cx),
        C::Size => s.ask_object_size(cx),
        C::AltText => s.ask_alt_text(cx),
        C::Pane => s.toggle_objects_pane(cx),
        C::Delete => s.delete_drawing(cx),
    });
}

/// Asks for picture files, reads them away from the window's thread and puts
/// them at the active cell.
pub fn choose_pictures(sheet: Entity<SheetView>, cx: &mut gpui::App) {
    let paths = ed_ui::outside::pick(
        PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Insert".into()),
        },
        cx,
    );
    cx.spawn(async move |cx| {
        let Some(paths) = paths.await else {
            return;
        };
        let read = cx.background_executor().spawn(async move {
            let one = |path: std::path::PathBuf| {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                let small = std::fs::metadata(&path).is_ok_and(|m| m.len() <= LARGEST);
                let bytes = small.then(|| std::fs::read(&path).ok()).flatten();
                (name.unwrap_or_default(), bytes.unwrap_or_default())
            };
            paths.into_iter().map(one).collect::<Vec<_>>()
        });
        let files = read.await;
        sheet.update(cx, |s, cx| s.insert_pictures(files, cx));
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_survive_the_ribbon() {
        for paint in [
            Paint::Clear,
            Paint::Rgb(0xFF_8800),
            Paint::Theme { slot: 4, tint: 0 },
            Paint::Theme { slot: 5, tint: 40 },
            Paint::Theme { slot: 9, tint: -25 },
        ] {
            assert_eq!(paint_of(color_of(paint).as_ref()), paint);
        }
        // Lighter by 60 percent, as Office writes it.
        let Some(Color::Theme { tint, shade, .. }) = color_of(Paint::Theme { slot: 4, tint: 60 })
        else {
            panic!("not of the theme")
        };
        assert_eq!((tint, shade), (Some(0x66), None));
    }
}
