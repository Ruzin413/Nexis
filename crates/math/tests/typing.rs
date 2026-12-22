//! Typing builds what the whole linear text means.

use ed_math::*;

fn typed(keys: &str) -> Editor {
    let mut e = Editor::default();
    e.type_text(keys);
    e.finish();
    e
}

#[test]
fn typing_builds_up() {
    let cases = [
        ("a/b ", "a/b"),
        ("x^2 +y^2=z^2", "x^2+y^2=z^2"),
        ("x^2+y", "x^2+y"),
        ("x_1^2 ", "x_1^2"),
        ("(a+b)/(c+d) ", "(a+b)/(c+d)"),
        ("(a/b+c)/2 ", "(a/b+c)/2"),
        ("e^-x ", "e^(-x)"),
        ("\\alpha +\\beta ", "α+β"),
        ("\\sqrt(x+1) ", "√(x+1)"),
        ("a<=b", "a≤b"),
        ("a->b", "a→b"),
        ("a<=>b", "a⇔b"),
        ("\"if \"x", "\"if \"x"),
        ("\\sum_(k=0)^n k^2 ", "∑_(k=0)^n▒k^2"),
        ("sin x", "sin⁡x"),
        ("क/ख ", "क/ख"),
    ];
    for (keys, wanted) in cases {
        assert_eq!(typed(keys).row, from_linear(wanted), "{keys}");
    }
}

#[test]
fn the_caret_goes_where_one_types_on() {
    let mut e = Editor::default();
    assert_eq!(e.type_text("a/b "), Change::Built);
    assert_eq!((e.caret.path.len(), e.caret.at), (0, 1));
    let mut e = Editor::default();
    e.type_text("\\int_0^1 ");
    // Into what the integral is of.
    assert_eq!(e.caret.path, [Step { node: 0, slot: 2 }]);
    e.type_text("x^2 dx");
    assert_eq!(e.row, from_linear("∫_0^1▒〖x^2 dx〗"));
}

#[test]
fn structures_take_the_selection() {
    let mut e = Editor::new(from_linear("a+b"));
    e.select_all();
    e.type_char('/');
    e.type_text("2");
    assert_eq!(e.row, from_linear("(a+b)/2"));
    // The second press deletes it.
    e.go_to(Move::Right, false);
    assert_eq!(e.delete(false), Change::None);
    assert_eq!(e.selected(), from_linear("(a+b)/2"));
    e.delete(false);
    assert!(e.row.is_empty());
}

#[test]
fn an_empty_script_goes() {
    let mut e = Editor::default();
    e.type_text("x^2 ");
    e.go_to(Move::Left, false);
    e.delete(false);
    assert_eq!(e.row, from_linear("x"));
    assert_eq!((e.caret.path.len(), e.caret.at), (0, 1));
}

#[test]
fn a_letter_of_devanagari_is_one_step() {
    let mut e = Editor::new(vec![Node::words("क्षि")]);
    let all = length(&e.row);
    assert!(e.go_to(Move::Left, false));
    assert_eq!(e.caret.at, 0);
    e.go_to(Move::End, false);
    // Backspace takes the last sign only, as in text.
    e.delete(false);
    assert_eq!(length(&e.row), all - 3);
}

#[test]
fn matrices_grow() {
    let mut e = Editor::default();
    e.insert(from_linear("(■(a&b@c&d))"));
    e.caret = Place {
        path: vec![Step { node: 0, slot: 0 }, Step { node: 0, slot: 1 }],
        at: 0,
    };
    assert!(e.table(Table::ColumnRight));
    e.type_text("x");
    assert!(e.table(Table::RowBelow));
    assert!(e.table(Table::DeleteColumn));
    assert_eq!(e.row, from_linear("(■(a&b@&@c&d))"));
    for _ in 0..3 {
        e.table(Table::DeleteRow);
    }
    // The brackets stay.
    assert_eq!(e.row.len(), 1);
}

#[test]
fn return_makes_lines() {
    let mut e = Editor::new(from_linear("a=b"));
    e.new_line();
    e.type_text("c=d");
    e.new_line();
    assert!(matches!(&e.row[0].kind, Kind::Lines(rows) if rows.len() == 3));
}

#[test]
fn latex_can_be_pasted() {
    let cases = [
        (r"\frac{a}{b}", "a/b"),
        (
            r"$x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}$",
            "x=(-b±√(b^2-4ac))/2a",
        ),
        (r"\sum_{k=0}^{n} k^2", "∑_(k=0)^n▒k^2"),
        (
            r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}",
            "(■(a&b@c&d))",
        ),
        (r"\sqrt[3]{x+1}", "√(3&x+1)"),
        (r"\left( \frac{1}{2} \right)^n", "(1/2)^n"),
    ];
    for (latex, wanted) in cases {
        let mut e = Editor::default();
        e.paste(latex);
        assert_eq!(
            to_linear(&e.row),
            to_linear(&from_linear(wanted)),
            "{latex}"
        );
    }
}
