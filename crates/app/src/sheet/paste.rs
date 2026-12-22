//! Paste Special and the format painter.

use ed_grid::{PasteMath, PasteSpecial, PasteWhat, SheetView};
use ed_ui::actions::SheetPasteCommand;
use ed_ui::dialog::{Dialog, Input, Row};
use gpui::{App, Context, Entity, Window};

use super::SheetPane;

const WHAT: [(PasteWhat, &str); 10] = [
    (PasteWhat::All, "Everything"),
    (PasteWhat::Formulas, "Formulas"),
    (PasteWhat::Values, "Values"),
    (PasteWhat::Formats, "Formats"),
    (PasteWhat::Notes, "Notes"),
    (PasteWhat::Validation, "Data validation"),
    (PasteWhat::NoBorders, "Everything except borders"),
    (PasteWhat::Widths, "Column widths"),
    (PasteWhat::FormulasAndNumbers, "Formulas and number formats"),
    (PasteWhat::ValuesAndNumbers, "Values and number formats"),
];

const MATH: [(PasteMath, &str); 5] = [
    (PasteMath::None, "None"),
    (PasteMath::Add, "Add"),
    (PasteMath::Subtract, "Subtract"),
    (PasteMath::Multiply, "Multiply"),
    (PasteMath::Divide, "Divide"),
];

pub(super) fn run(pane: &mut SheetPane, command: SheetPasteCommand, cx: &mut Context<SheetPane>) {
    use SheetPasteCommand as C;
    let only = |what| PasteSpecial {
        what,
        ..PasteSpecial::default()
    };
    pane.sheet.update(cx, |s, cx| match command {
        C::Formulas => s.paste_special(only(PasteWhat::Formulas), cx),
        C::Values => s.paste_special(only(PasteWhat::Values), cx),
        C::Formats => s.paste_special(only(PasteWhat::Formats), cx),
        C::Transposed => s.paste_special(
            PasteSpecial {
                transpose: true,
                ..PasteSpecial::default()
            },
            cx,
        ),
        C::Link => s.paste_link(cx),
        C::Ask => s.ask_to_paste(cx),
        C::Painter => s.paint_format(cx),
    });
}

pub(super) fn open(sheet: &Entity<SheetView>, window: &mut Window, cx: &mut App) {
    let (done, link) = (sheet.clone(), sheet.clone());
    Dialog::new("Paste Special")
        .width(420.)
        .rows([
            Row::new("Paste", Input::pick("what", WHAT.map(|w| w.1), 0)),
            Row::new("Operation", Input::choice("math", MATH.map(|m| m.1), 0)),
            Row::wide(Input::check("blanks", "Skip empty cells", false)),
            Row::wide(Input::check("turn", "Turn rows into columns", false)),
        ])
        .button("Paste Link", move |form, window, cx| {
            link.update(cx, |v, cx| v.paste_link(cx));
            form.close(window, cx);
        })
        .on_ok(move |form, _, cx| {
            let what = form.chosen("what").and_then(|i| WHAT.get(i));
            let math = form.chosen("math").and_then(|i| MATH.get(i));
            let how = PasteSpecial {
                what: what.map(|w| w.0).unwrap_or_default(),
                math: math.map(|m| m.0).unwrap_or_default(),
                skip_blanks: form.is_on("blanks"),
                transpose: form.is_on("turn"),
            };
            done.update(cx, |v, cx| v.paste_special(how, cx));
            Ok(())
        })
        .open(window, cx);
}
