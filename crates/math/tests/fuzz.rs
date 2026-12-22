//! Any bytes, any text and any keys: no panic, and the caret stays on a place
//! that is there.

mod common;

use common::*;
use ed_math::*;
use proptest::prelude::*;

const SIGNS: &str = r"[a-z0-9()\[\]{}|/^_ &@\\√∑∫■█▒┬┴├┤〖〗¯▭⏞⏟+=,.!'कि्ष\x{302}\x{F0001}-]{0,40}";

proptest! {
    #[test]
    fn any_text_is_an_equation(text in prop_oneof![SIGNS, ".{0,60}"]) {
        let row = from_linear(&text);
        let _ = to_latex(&from_latex(&text));
        let markup = write(&row, "");
        let back = read(&markup).unwrap();
        prop_assert_eq!(write(&back, ""), markup);
        let _ = from_linear(&to_linear(&row));
    }

    #[test]
    fn any_markup_is_read_or_refused(text in ".{0,80}", cut in 0usize..400) {
        let _ = read(&text);
        let whole = write(&from_linear("(■(a&b@c&d))+∑_a^b▒x/y"), "");
        let cut = (0..=cut.min(whole.len())).rev().find(|n| whole.is_char_boundary(*n)).unwrap_or(0);
        let _ = read(&format!("{}{text}{}", &whole[..cut], &whole[cut..]));
    }

    #[test]
    fn any_font_is_read_or_refused(at in 0usize..20_000, bytes in prop::collection::vec(any::<u8>(), 0..64)) {
        let _ = MathFont::new(bytes.clone().into(), 0);
        let _ = at;
    }

    #[test]
    fn any_keys_can_be_pressed(keys in prop::collection::vec((0u8..18, any::<char>(), SIGNS), 0..24)) {
        let mut e = Editor::default();
        let font = cambria();
        for (key, c, text) in keys {
            match key {
                0 => { e.type_char(c); }
                1..=5 => { e.type_text(&text); }
                6 => { e.delete(true); }
                7 => { e.delete(false); }
                8 => { e.go_to(Move::Left, c < 'k'); }
                9 => { e.go_to(Move::Right, c < 'k'); }
                10 => { e.go_to(Move::Next, false); }
                11 => { e.go_to(Move::Start, true); }
                12 => e.new_line(),
                13 => { e.table(if c < 'k' { Table::DeleteColumn } else { Table::ColumnLeft }); }
                14 => { e.table(if c < 'k' { Table::DeleteRow } else { Table::RowAbove }); }
                15 => e.paste(&text),
                16 => e.look(|l| l.style = Some(Style::Bold)),
                _ => { e.cut(); }
            }
            prop_assert!(length(&e.row) < 100_000);
        }
        if let Some(font) = font {
            let l = laid(&font, &e.row, true);
            prop_assert!(l.caret(&e.caret).is_some());
            prop_assert!(l.width.is_finite() && l.ascent.is_finite());
            e.go_vertically(&l, true, false);
            prop_assert!(l.caret(&e.caret).is_some());
        }
    }
}
