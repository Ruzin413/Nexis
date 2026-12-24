//! Tables: commands, layout, breaking across pages and saving.

use ed_model::doc::{NoteKind, Table, VMerge};
use ed_render::Color;
use ed_text::FakeShaper;
use proptest::prelude::*;

use super::core::Geom;
use super::header_tests::{doc, editor, has, printed};
use super::*;

type Ed = DocEditor<FakeShaper>;

fn table(e: &Ed) -> &Table {
    let doc = e.doc();
    doc.body()
        .iter()
        .find_map(|b| doc.table(*b))
        .expect("a table")
}

/// Every row as its cells: text, `>n` for a cell n columns wide, `^` for one
/// merged with the cell above.
fn show(e: &Ed) -> Vec<String> {
    let cell = |c: &ed_model::doc::Cell| {
        let texts: Vec<&str> = c
            .blocks
            .iter()
            .filter_map(|b| Some(e.doc().paragraph(*b)?.text.text.as_str()))
            .collect();
        let span = if c.span > 1 {
            format!(">{}", c.span)
        } else {
            String::new()
        };
        let merged = if c.v_merge == Some(VMerge::Continue) {
            "^"
        } else {
            ""
        };
        format!("{}{span}{merged}", texts.join("+"))
    };
    let rows = table(e).rows.iter();
    rows.map(|r| r.cells.iter().map(cell).collect::<Vec<_>>().join("|"))
        .collect()
}

/// A table of `rows` by `cols` cells holding a, b, c... at the caret.
fn with_table(rows: usize, cols: usize) -> Ed {
    let mut e = editor(doc(2));
    assert!(e.insert_table(rows, cols));
    for i in 0..rows * cols {
        if i > 0 {
            assert!(e.tab_cell(false));
        }
        e.type_text(&char::from(b'a' + (i % 26) as u8).to_string());
    }
    e
}

fn at(e: &mut Ed, r: usize, c: usize) -> Pos {
    Pos::new(table(e).rows[r].cells[c].blocks[0], 0)
}

fn choose(e: &mut Ed, a: (usize, usize), b: (usize, usize)) {
    let (a, b) = (at(e, a.0, a.1), at(e, b.0, b.1));
    e.select_range(a, b);
}

#[test]
fn a_new_table_takes_the_width_of_the_text_and_tab_fills_it() {
    let mut e = with_table(2, 3);
    assert_eq!(show(&e), ["a|b|c", "d|e|f"]);
    // The blank document is A4 with one inch margins: 9026 twips of text.
    assert_eq!(table(&e).grid, [3008, 3008, 3008]);
    assert_eq!(e.doc().body().len(), 4);
    // Tab after the last cell makes a new row; Shift+Tab goes back.
    e.tab(false);
    assert_eq!(show(&e), ["a|b|c", "d|e|f", "||"]);
    e.tab(true);
    assert_eq!(e.selected_text(), "f");
    let s = e.table_state().unwrap();
    assert_eq!(
        (s.rows, s.columns, s.design),
        (3, 3, Some(TableDesign::Grid))
    );
    // Not inside another table.
    assert!(!e.can_insert_table() && !e.insert_table(2, 2));
    while e.undo() {}
    assert_eq!(e.doc().body().len(), 3);
    assert_eq!(e.doc(), &doc(2));
}

#[test]
fn another_document_may_have_a_larger_table_with_the_same_id() {
    let mut e = with_table(3, 2);
    let large = e.doc().clone();
    let pos = at(&mut e, 1, 0);
    e.select_range(pos, pos);
    assert!(e.delete_rows());
    fills(&mut e);
    assert_eq!(show(&e), ["a|b", "e|f"]);
    e.set_document(large);
    fills(&mut e);
    assert_eq!(show(&e), ["a|b", "c|d", "e|f"]);
}

#[test]
fn rows_and_columns_come_and_go() {
    let mut e = with_table(2, 2);
    choose(&mut e, (0, 0), (0, 0));
    e.insert_rows(false);
    assert_eq!(show(&e), ["|", "a|b", "c|d"]);
    choose(&mut e, (1, 0), (2, 0));
    e.insert_rows(true);
    assert_eq!(show(&e), ["|", "a|b", "c|d", "|", "|"]);
    choose(&mut e, (1, 1), (1, 1));
    e.insert_columns(false);
    e.type_text("X");
    assert_eq!(show(&e), ["||", "a|X|b", "c||d", "||", "||"]);
    assert_eq!(table(&e).grid.len(), 3);
    let total: i32 = table(&e).grid.iter().sum();
    assert!((9000..=9026).contains(&total), "{total}");
    choose(&mut e, (1, 0), (1, 1));
    e.delete_columns();
    assert_eq!(show(&e), ["", "b", "d", "", ""]);
    choose(&mut e, (1, 0), (4, 0));
    e.delete_rows();
    assert_eq!(show(&e), [""]);
    e.delete_rows();
    assert_eq!(e.doc().body().len(), 3);
    for _ in 0..5 {
        e.undo();
    }
    assert_eq!(show(&e), ["|", "a|b", "c|d", "|", "|"]);
}

#[test]
fn cells_merge_and_split_like_words() {
    let mut e = with_table(3, 3);
    choose(&mut e, (0, 0), (1, 1));
    assert!(e.merge_cells());
    assert_eq!(show(&e), ["a+b+d+e>2|c", ">2^|f", "g|h|i"]);
    // A row put into the merged cell is part of it; a column too.
    choose(&mut e, (0, 1), (0, 1));
    e.insert_rows(true);
    assert_eq!(show(&e), ["a+b+d+e>2|c", ">2^|", ">2^|f", "g|h|i"]);
    e.undo();
    choose(&mut e, (2, 1), (2, 1));
    e.insert_columns(false);
    assert_eq!(show(&e), ["a+b+d+e>3|c", ">3^|f", "g||h|i"]);
    e.undo();
    // Without its first row the merged text moves down.
    choose(&mut e, (0, 1), (0, 1));
    e.delete_rows();
    assert_eq!(show(&e), ["a+b+d+e>2|f", "g|h|i"]);
    e.undo();
    // One by one takes the merge apart.
    choose(&mut e, (0, 0), (0, 0));
    e.split_cell(1, 1);
    assert_eq!(show(&e), ["a+b+d+e||c", "||f", "g|h|i"]);
    // Two columns in one cell widen the cells above and below.
    choose(&mut e, (2, 2), (2, 2));
    e.split_cell(2, 1);
    assert_eq!(show(&e), ["a+b+d+e||c>2", "||f>2", "g|h|i|"]);
    // Two rows in one cell make the others go over both.
    choose(&mut e, (2, 0), (2, 0));
    e.split_cell(1, 2);
    assert_eq!(show(&e), ["a+b+d+e||c>2", "||f>2", "g|h|i|", "|^|^|^"]);
    // A selection that touches part of a merged cell takes all of it.
    choose(&mut e, (2, 0), (2, 1));
    assert_eq!(e.selected_text(), "g\th\n");
}

#[test]
fn whole_cells_are_formatted_cleared_and_copied() {
    let mut e = with_table(2, 3);
    // From the top right to the bottom left: the columns between.
    choose(&mut e, (0, 1), (1, 0));
    assert_eq!(e.selected_text(), "a\tb\nd\te");
    e.toggle_bold();
    assert!(e.char_state().bold);
    let bold = |e: &Ed, r: usize, c: usize| {
        let b = table(e).rows[r].cells[c].blocks[0];
        e.doc()
            .paragraph(b)
            .unwrap()
            .text
            .format_at(0)
            .unwrap()
            .bold
    };
    assert_eq!(bold(&e, 1, 1), Some(true));
    assert_eq!(bold(&e, 0, 2), None);
    e.delete_selection("Delete");
    assert_eq!(show(&e), ["||c", "||f"]);
    e.undo();
    choose(&mut e, (0, 0), (0, 1));
    e.type_text("X");
    assert_eq!(show(&e), ["X||c", "d|e|f"]);
}

#[test]
fn up_and_down_stay_in_the_column() {
    let mut e = with_table(3, 2);
    choose(&mut e, (0, 1), (0, 1));
    e.move_cursor(Motion::Down, false);
    assert_eq!(e.selection().head.block, at(&mut e, 1, 1).block);
    e.move_cursor(Motion::Down, false);
    e.move_cursor(Motion::Down, false);
    // Past the last row: the paragraph after the table.
    assert_eq!(e.doc().body()[1], e.selection().head.block);
    e.move_cursor(Motion::Up, false);
    assert_eq!(e.selection().head.block, at(&mut e, 2, 1).block);
}

fn fills(e: &mut Ed) -> Vec<(u32, [i32; 4])> {
    let list = e.display_list().items;
    list.iter()
        .filter_map(|i| match i {
            ed_render::Item::Rect { rect, color }
                if ![0xFFFFFFFF, 0xC8C8C8FF].contains(&color.0) =>
            {
                let r = [rect.x, rect.y, rect.w, rect.h].map(|v| v.round() as i32);
                Some((color.0 >> 8, r))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn shading_lines_and_designs_are_painted() {
    let mut e = with_table(3, 3);
    e.set_cursor_visible(false);
    let line_count = |e: &mut Ed, c: u32| {
        let items = e.display_list().items;
        let black = |i: &&ed_render::Item| matches!(i, ed_render::Item::Line { color, .. } if *color == Color((c << 8) | 0xFF));
        items.iter().filter(black).count()
    };
    // Four lines round every cell.
    assert_eq!(line_count(&mut e, 0), 36);
    choose(&mut e, (1, 1), (1, 1));
    e.set_cell_fill(Some(0xFFF2CC));
    let f = fills(&mut e);
    assert_eq!(f.len(), 1);
    // The middle of three columns 200.5 px wide from the margin at 96.
    assert_eq!((f[0].0, f[0].1[0], f[0].1[2]), (0xFFF2CC, 297, 201));
    e.set_cell_fill(None);
    assert_eq!(fills(&mut e), []);
    // The cell loses its lines, and the cells beside it theirs next to it.
    e.set_cell_borders(CellBorders::None, BorderPen::default());
    assert_eq!(line_count(&mut e, 0), 28);
    let red = BorderPen {
        width: 12,
        color: Some(0xFF0000),
    };
    e.set_cell_borders(CellBorders::Outside, red);
    assert_eq!(line_count(&mut e, 0xFF0000), 8);
    // A design: a blue first row with white bold text, and one band.
    assert!(e.set_table_design(TableDesign::Blue));
    let f = fills(&mut e);
    let count = |c: u32| f.iter().filter(|x| x.0 == c).count();
    // The middle cell was told to have no colour.
    assert_eq!((count(0x4472C4), count(0xD9E2F3)), (3, 2));
    let white =
        e.display_list().items.iter().any(
            |i| matches!(i, ed_render::Item::Glyphs { color, .. } if *color == Color(0xFFFFFFFF)),
        );
    assert!(white);
    assert!(e.toggle_table_part(TablePart::HeaderRow));
    let s = e.table_state().unwrap();
    assert_eq!(s.design, Some(TableDesign::Blue));
    assert_eq!(s.parts, [TablePart::Bands, TablePart::FirstColumn]);
    assert!(fills(&mut e).iter().all(|f| f.0 == 0xD9E2F3));
}

#[test]
fn a_design_follows_the_theme_of_the_document() {
    let mut e = with_table(3, 2);
    e.set_cursor_visible(false);
    let mut theme = e.theme().clone();
    theme.colors[4] = 0x156082;
    e.set_theme(theme.clone());
    assert!(e.set_table_design(TableDesign::Blue));
    let has = |e: &mut Ed, c: u32| fills(e).iter().any(|f| f.0 == c);
    assert!(has(&mut e, 0x156082) && !has(&mut e, 0x4472C4));
    // Another theme later on, as in Word.
    theme.colors[4] = 0x70AD47;
    e.set_theme(theme);
    // The band is what Word writes for a fifth of this green.
    assert!(
        has(&mut e, 0x70AD47) && has(&mut e, 0xE2EFD9),
        "{:X?}",
        fills(&mut e)
    );
}

#[test]
fn a_merged_cell_has_one_colour_in_a_banded_table() {
    let mut e = with_table(4, 2);
    e.set_cursor_visible(false);
    choose(&mut e, (1, 0), (2, 0));
    assert!(e.merge_cells());
    assert!(e.set_table_design(TableDesign::Green));
    let colours = |e: &mut Ed, left: bool| -> Vec<u32> {
        let mut all = fills(e);
        all.sort_by_key(|f| f.1[1]);
        let edge = all.iter().map(|f| f.1[0]).min().unwrap();
        let side = all.iter().filter(|f| (f.1[0] == edge) == left);
        side.map(|f| f.0).collect()
    };
    let (left, right) = (colours(&mut e, true), colours(&mut e, false));
    // Heading, the merged cell in rows 1 and 2, and row 3.
    assert_eq!(left.len(), 4);
    assert_eq!(left[1], left[2]);
    // Rows 1 and 3 are banded, row 2 is not.
    assert_eq!(right.len(), 3);
}

#[test]
fn dragging_a_line_moves_width_between_two_columns() {
    let mut e = with_table(2, 3);
    let b = at(&mut e, 0, 1);
    let (_, y) = e.core.origin(b.block);
    let y = (y - e.core.view_top()) as f32 + 4.0;
    // The second column starts 200.5 px from the margin at 96.
    let line = e.column_line(Point { x: 297.0, y }).expect("a line there");
    assert!(e.column_line(Point { x: 330.0, y }).is_none());
    assert_eq!(e.drag_column(line, 340.0), 340.0);
    // Both columns keep some width.
    assert!(e.drag_column(line, 0.0) > 96.0);
    assert!(e.move_column(line, 340.0));
    let g = &table(&e).grid;
    assert!((g[0] - 3660).abs() < 8 && (g[1] - 2356).abs() < 8, "{g:?}");
    assert_eq!(g[2], 3008);
    assert_eq!(table(&e).rows[1].cells[0].width, Some(g[0]));
    e.undo();
    assert_eq!(table(&e).grid, [3008, 3008, 3008]);
    e.redo();
    e.even_columns();
    assert_eq!(table(&e).grid, [3008, 3008, 3008]);
}

#[test]
fn rows_go_over_pages_and_header_rows_come_again() {
    // 16 px lines: an A4 page with one inch margins has room for 930 px.
    let mut e = with_table(80, 2);
    choose(&mut e, (0, 0), (0, 0));
    e.type_text("HEAD");
    // The caret alone in the next row still means the first one.
    e.tab(false);
    e.tab(false);
    e.type_text("next");
    e.toggle_repeated_rows();
    assert!(e.table_state().unwrap().repeats);
    e.lay_out_all();
    let pages = printed(&mut e);
    assert!(pages.len() >= 2);
    for (p, page) in pages.iter().enumerate() {
        let heads: Vec<i32> = page
            .iter()
            .filter(|l| l.1.starts_with("HEAD"))
            .map(|l| l.0)
            .collect();
        assert_eq!(heads.len(), 1, "page {p}");
        assert_eq!(page.iter().any(|l| l.1.contains("next")), p == 0);
        assert!(page.iter().all(|l| l.0 >= heads[0] && l.0 < 1123 - 96));
    }
    // A cell with more text than a page breaks inside.
    let mut e = with_table(1, 2);
    let text: String = (0..90).map(|i| format!("\nline {i}")).collect();
    e.type_text(&text);
    e.lay_out_all();
    let pages = printed(&mut e);
    assert!(has(&pages[0], "line 0") && !has(&pages[0], "line 89"));
    let all: usize = pages
        .iter()
        .map(|p| p.iter().filter(|l| l.1.starts_with("line")).count())
        .sum();
    assert_eq!(all, 90);
    let bottom = 1123 - 96;
    assert!(pages.iter().flatten().all(|l| (96..=bottom).contains(&l.0)));
}

#[test]
fn changed_tables_are_saved_and_read_back() {
    let mut e = with_table(3, 3);
    choose(&mut e, (0, 0), (1, 1));
    e.merge_cells();
    e.set_cell_fill(Some(0x00FF00));
    e.set_table_design(TableDesign::Green);
    let bytes = ed_docx::save_new(e.doc()).unwrap();
    let (back, _) = ed_docx::open(&bytes).unwrap();
    let mut again = editor(back);
    assert_eq!(show(&again), show(&e));
    assert_eq!(table(&again).grid, table(&e).grid);
    e.click(Point { x: 1.0, y: 1.0 }, false);
    again.click(Point { x: 1.0, y: 1.0 }, false);
    assert_eq!(fills(&mut again), fills(&mut e));
    assert!(fills(&mut e).iter().any(|f| f.0 == 0x00FF00));
    assert!(again.doc().styles.contains_key("GridTable4-Accent6"));
}

/// Where everything in the tables is.
fn places(e: &mut Ed) -> Vec<String> {
    e.lay_out_all();
    let mut out = Vec::new();
    for item in &e.core.items {
        if let Some(Geom::Table(g)) = &item.geom {
            for r in &g.rows {
                let cells: Vec<_> = r.cells.iter().map(|c| (&c.paras, &c.boxes)).collect();
                out.push(format!("{} {} {} {cells:?}", r.top, r.height, r.split));
            }
        }
        out.push(format!("{} {}", item.words, item.len16));
    }
    out
}

/// A row that went to the next page because the first line of a centered cell
/// did not fit comes back when more text moves that line up.
#[test]
fn a_row_comes_back_when_its_first_lines_fit() {
    let mut e = with_table(12, 3);
    choose(&mut e, (5, 0), (8, 1));
    e.set_cell_align(VAlign::Middle);
    let mut split = Vec::new();
    for (r, c, words) in [(0, 0, 0), (0, 0, 68), (7, 0, 138), (7, 1, 3)] {
        let p = at(&mut e, r, c);
        e.select_range(p, p);
        match words {
            0 => e.newline(),
            n => e.type_text(&"शब्द word ".repeat(n)),
        }
        e.display_list();
        let mut new = editor(e.doc().clone());
        assert_eq!(places(&mut e), places(&mut new));
        split.push(places(&mut e).iter().any(|p| p.contains(" true [")));
    }
    assert_eq!(split, [false, false, false, true]);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]
    /// Typing looks only at the row typed in; everything must be where a
    /// new layout of the whole document puts it.
    #[test]
    fn edited_rows_are_where_a_new_layout_puts_them(
        edits in proptest::collection::vec((0..8u8, 0..200usize, 1..400usize), 1..12),
        merged in any::<bool>(),
    ) {
        let mut e = with_table(12, 3);
        if merged {
            choose(&mut e, (2, 1), (4, 1));
            e.merge_cells();
        }
        choose(&mut e, (5, 0), (8, 1));
        e.set_cell_align(VAlign::Middle);
        places(&mut e);
        for (kind, cell, n) in edits {
            let id = e.doc().body().iter().copied().find(|b| e.doc().table(*b).is_some()).unwrap();
            let paras = e.core.table_paras(id);
            let at = Pos::new(paras[cell % paras.len()], 0);
            e.select_range(at, at);
            match kind {
                0 => e.type_text("x"),
                1 | 2 => e.type_text(&"शब्द word ".repeat(n)),
                3 => {
                    let len = e.doc().paragraph(at.block).unwrap().text.len();
                    e.select_range(at, Pos::new(at.block, len));
                    e.type_text("y");
                }
                4 => e.newline(),
                5 => { if e.add_note(NoteKind::Footnote).is_some() { e.type_text("note"); } }
                6 => { e.undo(); }
                _ => {
                    let len = e.doc().paragraph(at.block).unwrap().text.len();
                    e.select_range(at, Pos::new(at.block, len));
                    e.toggle_bold();
                }
            }
            e.close_header();
            e.display_list();
            let mut new = editor(e.doc().clone());
            prop_assert_eq!(places(&mut e), places(&mut new));
        }
    }
}

#[derive(Clone, Debug)]
enum Cmd {
    Rows(bool),
    Columns(bool),
    DeleteRows,
    DeleteColumns,
    Merge,
    Split(usize, usize),
    Fill,
    Borders,
    Type,
    Clear,
    Undo,
}

fn cmd() -> impl Strategy<Value = Cmd> {
    prop_oneof![
        any::<bool>().prop_map(Cmd::Rows),
        any::<bool>().prop_map(Cmd::Columns),
        Just(Cmd::DeleteRows),
        Just(Cmd::DeleteColumns),
        Just(Cmd::Merge),
        Just(Cmd::Merge),
        (1..4usize, 1..4usize).prop_map(|(a, b)| Cmd::Split(a, b)),
        Just(Cmd::Fill),
        Just(Cmd::Borders),
        Just(Cmd::Type),
        Just(Cmd::Clear),
        Just(Cmd::Undo),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]
    /// Whatever is done to a table, every row covers the whole grid, merged
    /// cells have something above them, the caret is somewhere, and undo
    /// brings everything back.
    #[test]
    fn random_changes_keep_tables_whole(
        cmds in proptest::collection::vec((cmd(), 0..40usize, 0..40usize), 1..16)
    ) {
        let mut e = editor(doc(1));
        let start = e.doc().clone();
        e.insert_table(3, 3);
        for (c, a, b) in cmds {
            let Some(id) = e.doc().body().iter().copied().find(|b| e.doc().table(*b).is_some())
            else { break };
            let paras = e.core.table_paras(id);
            let (a, b) = (paras[a % paras.len()], paras[b % paras.len()]);
            e.select_range(Pos::new(a, 0), Pos::new(b, 0));
            match c {
                Cmd::Rows(x) => { e.insert_rows(x); }
                Cmd::Columns(x) => { e.insert_columns(x); }
                Cmd::DeleteRows => { e.delete_rows(); }
                Cmd::DeleteColumns => { e.delete_columns(); }
                Cmd::Merge => { e.merge_cells(); }
                Cmd::Split(x, y) => { e.split_cell(x, y); }
                Cmd::Fill => { e.set_cell_fill(Some(0x123456)); }
                Cmd::Borders => { e.set_cell_borders(CellBorders::Outside, BorderPen::default()); }
                Cmd::Type => e.type_text("नेपाली"),
                Cmd::Clear => e.delete_selection("Delete"),
                Cmd::Undo => { e.undo(); }
            }
            e.display_list();
            let head = e.selection().head;
            prop_assert!(e.doc().check_pos(head).is_ok());
            prop_assert!(e.core.item_of(head.block).is_some());
            for id in e.doc().body() {
                let Some(t) = e.doc().table(*id) else { continue };
                for (r, row) in t.rows.iter().enumerate() {
                    let cover: u32 = row.cells.iter().map(|c| c.span).sum();
                    prop_assert_eq!(cover as usize, t.grid.len(), "row {} of {:?}", r, show(&e));
                    for c in &row.cells {
                        prop_assert!(!c.blocks.is_empty());
                        prop_assert!(r > 0 || c.v_merge != Some(VMerge::Continue));
                    }
                }
            }
        }
        while e.undo() {}
        prop_assert_eq!(e.doc(), &start);
        while e.redo() {}
        e.display_list();
    }
}
