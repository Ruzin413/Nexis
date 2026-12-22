//! Tables, find and replace, links, moving slides, animations, cropping and
//! the format painter.

use ed_model::slides::*;
use ed_render::{Point, Rect};
use ed_text::{FakeShaper, TextShaper};

use crate::painter::crop_to;
use crate::table::{delete_column, delete_row, insert_column, insert_row};
use crate::*;

fn editor() -> SlideEditor<FakeShaper> {
    let (pres, _) = ed_pptx::blank().unwrap();
    SlideEditor::new(FakeShaper, pres)
}

fn text_box(e: &mut SlideEditor<impl ed_text::Shaper>, y: f32, text: &str) -> ShapeId {
    let r = Rect::new(100.0, y, 600.0, 40.0);
    let id = e.insert_shape(NewShape::TextBox, r).unwrap();
    e.type_text(text).unwrap();
    e.end_text();
    id
}

fn plain(e: &SlideEditor<impl ed_text::Shaper>, id: ShapeId) -> String {
    let slide = e.current_slide().unwrap();
    let text = e.presentation().text(TextLoc::shape(slide, id));
    text.unwrap().to_plain()
}

/// Each row's cells: text, or `<` and `^` where merged into a neighbour,
/// with spans after a colon.
fn grid(t: &SlideTable) -> Vec<String> {
    let cell = |c: &SlideCell| {
        let mut s = match (c.h_merge, c.v_merge) {
            (true, _) => "<".to_string(),
            (_, true) => "^".to_string(),
            _ => c.text.to_plain(),
        };
        if !c.h_merge && !c.v_merge && (c.grid_span, c.row_span) != (1, 1) {
            s += &format!(":{}x{}", c.grid_span, c.row_span);
        }
        s
    };
    let rows = t.rows.iter();
    rows.map(|r| r.cells.iter().map(cell).collect::<Vec<_>>().join(" "))
        .collect()
}

/// a b c / d E E / f E E with E over two rows and columns.
fn merged() -> SlideTable {
    let row = |cells: [&str; 3]| SlideRow {
        height: 100,
        cells: cells.map(SlideCell::new).to_vec(),
    };
    let mut t = SlideTable {
        columns: vec![10, 20, 30],
        rows: vec![
            row(["a", "b", "c"]),
            row(["d", "E", ""]),
            row(["f", "", ""]),
        ],
        ..SlideTable::default()
    };
    // As PowerPoint writes a merged block.
    for (r, c, w, h, left, up) in [
        (1, 1, 2, 2, false, false),
        (1, 2, 1, 2, true, false),
        (2, 1, 2, 1, false, true),
        (2, 2, 1, 1, true, true),
    ] {
        let x = &mut t.rows[r].cells[c];
        (x.grid_span, x.row_span, x.h_merge, x.v_merge) = (w, h, left, up);
    }
    t
}

#[test]
fn rows_and_columns_keep_merged_cells_right() {
    let t = merged();
    assert_eq!(grid(&t), ["a b c", "d E:2x2 <", "f ^ <"]);
    let mut x = t.clone();
    insert_row(&mut x, 2, 1);
    assert_eq!(grid(&x), ["a b c", "d E:2x3 <", " ^ <", "f ^ <"]);
    delete_row(&mut x, 2);
    assert_eq!(grid(&x), grid(&t));
    let mut x = t.clone();
    insert_column(&mut x, 2, 1);
    assert_eq!(grid(&x), ["a b  c", "d E:3x2 < <", "f ^ < <"]);
    assert_eq!(x.columns, [10, 20, 20, 30]);
    delete_column(&mut x, 2);
    assert_eq!(grid(&x), grid(&t));
    // Beside the block nothing merges.
    let mut x = t.clone();
    insert_row(&mut x, 1, 1);
    assert_eq!(grid(&x), ["a b c", "  ", "d E:2x2 <", "f ^ <"]);
    // Deleting where the block starts keeps its text.
    let mut x = t.clone();
    delete_row(&mut x, 1);
    assert_eq!(grid(&x), ["a b c", "f E:2x1 <"]);
    delete_column(&mut x, 1);
    assert_eq!(grid(&x), ["a c", "f E"]);
    x.check().unwrap();
}

#[test]
fn a_table_is_made_typed_in_and_grown_with_tab() {
    let mut e = editor();
    let id = e.insert_table(2, 2).unwrap();
    for t in ["एक", "two", "three"] {
        e.type_text(t).unwrap();
        e.tab(false).unwrap();
    }
    e.type_text("four").unwrap();
    // Tab in the last cell adds a row.
    e.tab(false).unwrap();
    e.type_text("five").unwrap();
    let table = |e: &SlideEditor<FakeShaper>| {
        let s = e.presentation().shape(e.current_slide().unwrap(), id);
        s.unwrap().table().unwrap().clone()
    };
    assert_eq!(grid(&table(&e)), ["एक two", "three four", "five "]);
    e.tab(true).unwrap();
    assert_eq!(e.selected_text(), "four");
    e.edit_table(TableEdit::DeleteColumn).unwrap();
    assert_eq!(grid(&table(&e)), ["एक", "three", "five"]);
    // The box is as wide and high as what is left.
    let t = e.transform_of(id).unwrap();
    assert_eq!(t.width, table(&e).columns[0]);
    assert_eq!(t.height, 3 * 370_840);
    e.undo();
    assert_eq!(table(&e).columns.len(), 2);
    // Down from the last line of a cell goes on into the next row.
    e.edit_text_at(TextLoc::cell(e.current_slide().unwrap(), id, 0, 0).at(0, 0));
    e.move_caret(ed_editor::Motion::Down, false);
    assert_eq!(e.editing_text().unwrap().cell, Some((1, 0)));
}

#[test]
fn text_is_found_everywhere_and_replaced_in_one_step() {
    let mut e = editor();
    let a = text_box(&mut e, 100.0, "Ram and ram, Ramesh");
    e.duplicate_slide().unwrap();
    let id = e.insert_table(1, 1).unwrap();
    e.type_text("the ram").unwrap();
    e.end_text();
    e.go_to(0);
    let mut q = Query {
        text: "RAM".into(),
        ..Query::default()
    };
    assert_eq!(e.find_all(&q).len(), 7);
    q.whole_words = true;
    assert_eq!(e.find_all(&q).len(), 5);
    q.match_case = true;
    q.text = "ram".into();
    assert_eq!(e.find_all(&q).len(), 3);
    // Round and round.
    assert_eq!(e.find_next(&q, false), Some((1, 3)));
    assert_eq!(e.selected_text(), "ram");
    assert_eq!(e.find_next(&q, false), Some((2, 3)));
    assert_eq!(e.current(), 1);
    assert_eq!(e.find_next(&q, false), Some((3, 3)));
    assert_eq!(e.editing_text().unwrap().shape, id);
    assert_eq!(e.find_next(&q, false), Some((1, 3)));
    assert_eq!(e.find_next(&q, true), Some((3, 3)));
    e.go_to(0);
    e.find_next(&q, false);
    assert_eq!(e.replace_next(&q, "हरि").unwrap(), Some((1, 2)));
    e.go_to(0);
    assert_eq!(plain(&e, a), "Ram and हरि, Ramesh");
    assert_eq!(e.replace_all(&q, "").unwrap(), 2);
    assert!(e.find_all(&q).is_empty());
    e.undo();
    assert_eq!(e.find_all(&q).len(), 2);
}

#[test]
fn a_letter_is_not_found_inside_another() {
    let shaper = TextShaper::bundled().unwrap();
    let (pres, _) = ed_pptx::blank().unwrap();
    let mut e = SlideEditor::new(shaper, pres);
    text_box(&mut e, 100.0, "किताब क कमल");
    let find = |e: &SlideEditor<TextShaper>, text: &str, whole_words| {
        let text = text.into();
        let q = Query {
            text,
            whole_words,
            ..Query::default()
        };
        e.find_all(&q).len()
    };
    assert_eq!(find(&e, "क", false), 2);
    assert_eq!(find(&e, "क", true), 1);
    assert_eq!(find(&e, "किताब", true), 1);
    assert_eq!(find(&e, "ताब", true), 0);
}

#[test]
fn only_web_and_mail_addresses_are_links() {
    let e = editor();
    let p = e.presentation();
    let url = |s: &str| Ok(LinkTarget::Url(s.into()));
    assert_eq!(
        parse_link(" example.com/a?b=c:d ", p),
        url("https://example.com/a?b=c:d")
    );
    assert_eq!(parse_link("HTTP://x.y", p), url("HTTP://x.y"));
    assert_eq!(parse_link("a@b.np", p), url("mailto:a@b.np"));
    assert_eq!(
        parse_link("slide 1", p),
        Ok(LinkTarget::Slide(p.slide_ids()[0]))
    );
    assert_eq!(parse_link("Next", p), Ok(LinkTarget::NextSlide));
    for bad in [
        "slide 9",
        "",
        "file:///c:/x.exe",
        "javascript:alert.x",
        "C:\\windows\\calc.exe",
        "c:/windows/calc.exe",
        "ms-word:x.y",
        "https://",
        "https://a b.c",
    ] {
        assert!(parse_link(bad, p).is_err(), "{bad}");
    }
    assert!(!safe_url("https://a\u{0}b") && !safe_url("file://a.b"));
}

#[test]
fn a_click_finds_the_link_on_text_then_on_the_shape() {
    let mut e = editor();
    let id = text_box(&mut e, 100.0, "see नेपाल now");
    let slide = e.current_slide().unwrap();
    let web = LinkTarget::Url("https://example.com".into());
    // With the caret in a word the link goes on the word.
    e.edit_text_at(TextLoc::shape(slide, id).at(0, 7));
    e.set_link(Some(web.clone())).unwrap();
    assert_eq!(e.current_link(), Some(web.clone()));
    // Typing in the middle stays in the link, after its end does not.
    e.type_text("क").unwrap();
    e.edit_text_at(TextLoc::shape(slide, id).at(0, 4 + "नेपालक".len()));
    e.type_text("!").unwrap();
    let spans = |e: &SlideEditor<FakeShaper>| -> Vec<(usize, bool)> {
        let p = e.presentation().paragraph(TextLoc::shape(slide, id), 0);
        let s = p.unwrap().text.spans.iter();
        s.map(|s| (s.len, s.format.link.is_some())).collect()
    };
    assert_eq!(spans(&e), [(4, false), ("नेपालक".len(), true), (5, false)]);
    e.end_text();
    e.set_link(Some(LinkTarget::NextSlide)).unwrap();
    let scene = e.scene(0).unwrap();
    let tb = scene.shape(id).unwrap().text.clone().unwrap();
    let mid = |a: usize, b: usize| {
        let r = tb.span_rects(0, a, b, false)[0];
        Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0)
    };
    let at = |p| link_at(e.presentation(), slide, &scene, p, |_| false);
    assert_eq!(at(mid(4, 7)), Some(web));
    assert_eq!(at(mid(0, 3)), Some(LinkTarget::NextSlide));
    assert_eq!(at(Point::new(5.0, 700.0)), None);
    let hidden = link_at(e.presentation(), slide, &scene, mid(4, 7), |s| s == id);
    assert_eq!(hidden, None);
}

#[test]
fn several_slides_move_together() {
    let mut e = editor();
    for _ in 0..5 {
        e.duplicate_slide().unwrap();
    }
    let ids = e.presentation().slide_ids().to_vec();
    let order = |e: &SlideEditor<FakeShaper>| -> Vec<usize> {
        let now = e.presentation().slide_ids().iter();
        now.map(|x| ids.iter().position(|y| x == y).unwrap())
            .collect()
    };
    e.move_slides(&[ids[4], ids[1]], 3).unwrap();
    assert_eq!(order(&e), [0, 2, 1, 4, 3, 5]);
    e.undo();
    assert_eq!(order(&e), [0, 1, 2, 3, 4, 5]);
    e.move_slides(&[ids[0], ids[1]], 6).unwrap();
    assert_eq!(order(&e), [2, 3, 4, 5, 0, 1]);
    e.undo();
    e.move_slides(&[ids[2]], 2).unwrap();
    assert!(!e.is_modified() || order(&e) == [0, 1, 2, 3, 4, 5]);
    e.delete_slides(&[ids[1], ids[3]]).unwrap();
    assert_eq!(order(&e), [0, 2, 4, 5]);
}

fn boxes(e: &mut SlideEditor<FakeShaper>, n: usize) -> Vec<ShapeId> {
    let at = |i: usize| Rect::new(100.0 + 200.0 * i as f32, 300.0, 100.0, 60.0);
    (0..n)
        .map(|i| e.insert_shape(NewShape::Rect, at(i)).unwrap())
        .collect()
}

#[test]
fn animations_play_step_by_step() {
    use AnimationEffect as E;
    use AnimationKind as K;
    let mut e = editor();
    let ids = boxes(&mut e, 3);
    e.select_shapes(vec![ids[0]]);
    e.animate(E::Fade, K::Entrance).unwrap();
    e.select_shapes(vec![ids[1]]);
    e.animate(E::Fly(Edge::Left), K::Entrance).unwrap();
    let fly = e.current_animation().unwrap();
    e.set_animation_start(fly, AnimationStart::AfterPrevious)
        .unwrap();
    e.set_animation_time(fly, 1000).unwrap();
    e.select_shapes(vec![ids[2]]);
    e.animate(E::Appear, K::Exit).unwrap();
    let slide = e.current_slide().unwrap();
    let scene = e.scene(0).unwrap();
    let play = Playback::new(e.presentation().slide(slide).unwrap(), &scene);
    assert_eq!(play.clicks(), 2);
    assert_eq!([0, 1, 2].map(|s| play.length(s)), [0, 1500, 0]);
    let shown = |step, ms, id: usize| play.at(step, ms)[&ids[id]];
    let whole = Some(Shown {
        alpha: 1.0,
        dx: 0.0,
        dy: 0.0,
    });
    // The slide comes up without the first two.
    assert_eq!([0, 1, 2].map(|i| shown(0, 0, i)), [None, None, whole]);
    // Half through the fade; the other waits for it.
    assert_eq!(shown(1, 250, 0).unwrap().alpha, 0.5);
    assert_eq!(shown(1, 250, 1), None);
    // The second box spans 300 to 400: it starts 400 to the left.
    assert_eq!(shown(1, 500, 1).unwrap().dx, -400.0);
    assert_eq!(shown(1, 1000, 1).unwrap().dx, -200.0);
    assert_eq!([0, 1, 2].map(|i| shown(1, 1500, i)), [whole; 3]);
    assert_eq!([0, 1, 2].map(|i| shown(2, 0, i)), [whole, whole, None]);
    // Drawn as what is still, then what fades, then what is still again.
    let parts = play.parts(&scene, 1, 250);
    assert_eq!(parts.len(), 3);
    assert_eq!((parts[1].1.alpha, parts[0].0.start), (0.5, 0));
    let last = &scene.parts.iter().find(|p| p.0 == ids[2]).unwrap().1;
    assert_eq!(parts[2].0, *last);
    // Without animations the slide is one part.
    let all = Playback::default().parts(&scene, 0, 0);
    assert_eq!(all[0].0, 0..scene.items.len());
    // Order, removal and undo.
    e.move_animation(2, 0).unwrap();
    assert_eq!(e.animations()[0].shape, ids[2]);
    e.select_shapes(vec![ids[0]]);
    e.remove_animations().unwrap();
    assert_eq!(e.animations().len(), 2);
    e.undo();
    e.undo();
    assert_eq!(e.animations()[0].shape, ids[0]);
    // A deleted shape takes its effects out of the show; undo brings them
    // back.
    e.delete_shapes().unwrap();
    assert_eq!(e.listed_animations().len(), 2);
    e.undo();
    assert_eq!(e.listed_animations().len(), 3);
}

#[test]
fn cropping_keeps_the_picture_in_its_place() {
    let t = |x: i64, y: i64, width: i64, height: i64| {
        Transform::new(x * 9525, y * 9525, width * 9525, height * 9525)
    };
    let whole = Crop::default();
    // A quarter off the left of a 400 by 200 picture.
    let (to, crop) = crop_to(t(100, 100, 400, 200), whole, Handle::W, 100.0, 0.0);
    assert_eq!(to, t(200, 100, 300, 200));
    let left = Crop {
        left: 25_000,
        ..whole
    };
    assert_eq!(crop, left);
    // Back out, but not past the picture's edge.
    let (to, crop) = crop_to(to, crop, Handle::W, -500.0, 0.0);
    assert_eq!((to, crop), (t(100, 100, 400, 200), whole));
    // A corner crops two sides.
    let (to, crop) = crop_to(t(200, 100, 300, 200), left, Handle::SE, -100.0, -50.0);
    assert_eq!(to, t(200, 100, 200, 150));
    assert_eq!((crop.right, crop.bottom), (25_000, 25_000));
    // Past the other side something is left.
    let (_, crop) = crop_to(t(100, 100, 400, 200), whole, Handle::E, -900.0, 0.0);
    assert_eq!(crop.right, 99_000);
}

#[test]
fn a_format_is_painted_on_another_shape_and_on_text() {
    let mut e = editor();
    let ids = boxes(&mut e, 2);
    e.select_shapes(vec![ids[0]]);
    e.type_text("क ख").unwrap();
    e.select_all_text();
    e.set_color(Some(0xFF0000)).unwrap();
    e.set_size(40.0).unwrap();
    e.end_text();
    e.set_fill(Some(0x00FF00)).unwrap();
    e.set_outline_width(38_100).unwrap();
    let format = e.copy_format().unwrap();
    let words = text_box(&mut e, 500.0, "one two");
    e.select_shapes(vec![ids[1]]);
    e.paint_format(&format).unwrap();
    let slide = e.current_slide().unwrap();
    let pres = e.presentation();
    let of = |id| {
        let s = pres.shape(slide, id).unwrap();
        (s.fill.clone(), s.outline.clone())
    };
    assert_eq!(of(ids[1]), of(ids[0]));
    // On the word the caret is in, only the text's format.
    e.edit_text_at(TextLoc::shape(slide, words).at(0, 5));
    e.paint_format(&format).unwrap();
    let p = e.presentation().paragraph(TextLoc::shape(slide, words), 0);
    let sizes: Vec<_> = p
        .unwrap()
        .text
        .spans
        .iter()
        .map(|s| (s.len, s.format.size))
        .collect();
    assert_eq!(sizes, [(4, None), (3, Some(80))]);
    e.undo();
    let p = e.presentation().paragraph(TextLoc::shape(slide, words), 0);
    assert_eq!(p.unwrap().text.spans.len(), 1);
}

#[test]
fn a_chart_is_drawn_and_kept_while_typing() {
    let (pres, _) =
        ed_pptx::open(include_bytes!("../../pptx/tests/data/python-pptx.pptx")).unwrap();
    let mut e = SlideEditor::new(FakeShaper, pres);
    let scene = e.scene(3).unwrap();
    let chart = scene
        .shapes
        .iter()
        .find(|s| s.kind == BoxKind::Opaque)
        .unwrap();
    let part = scene.parts.iter().find(|p| p.0 == chart.id).unwrap();
    // More than the grey box and label of something unknown.
    assert!(scene.items[part.1.clone()].len() > 6);
}

/// Writes `parts.pptx` for `tests/powerpoint_parts.ps1`, and `big.pptx` with
/// 200 slides to measure with, when `ED_PPTX_SAMPLES` names a folder.
#[test]
fn write_parts_for_powerpoint() {
    let Ok(dir) = std::env::var("ED_PPTX_SAMPLES") else {
        return;
    };
    let dir = std::path::Path::new(&dir);
    let data = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../pptx/tests/data/python-pptx.pptx"
    );
    // Its last slide has a table and a chart.
    let (pres, file) = ed_pptx::open(&std::fs::read(data).unwrap()).unwrap();
    let picture = pres.media.values().next().unwrap().bytes.to_vec();
    let mut e = SlideEditor::new(FakeShaper, pres);
    let blank = e.layouts().into_iter().find(|l| l.1 == "Blank").unwrap().0;
    e.go_to(3);

    e.add_slide(blank).unwrap();
    let boxes = [
        (NewShape::Rect, Rect::new(60.0, 60.0, 250.0, 120.0)),
        (NewShape::Ellipse, Rect::new(360.0, 60.0, 400.0, 120.0)),
        (NewShape::RoundRect, Rect::new(60.0, 260.0, 250.0, 120.0)),
    ];
    let ids = boxes.map(|(kind, r)| e.insert_shape(kind, r).unwrap());
    use ed_model::doc::{Color, ThemeColor};
    let theme = |color| Color::Theme {
        color,
        tint: None,
        shade: None,
    };
    e.select_shapes(vec![ids[1]]);
    e.fill_with(FillDetail::gradient(
        theme(ThemeColor::Light1),
        theme(ThemeColor::Accent2),
        GradientShape::Circle,
    ))
    .unwrap();
    let (fade, fly) = (AnimationEffect::Fade, AnimationEffect::Fly(Edge::Left));
    use AnimationKind::{Entrance, Exit};
    for (i, effect, kind) in [
        (0, fade, Entrance),
        (1, fly, Entrance),
        (2, AnimationEffect::Appear, Exit),
    ] {
        e.select_shapes(vec![ids[i]]);
        e.animate(effect, kind).unwrap();
    }
    e.set_animation_start(1, AnimationStart::AfterPrevious)
        .unwrap();
    e.set_animation_time(1, 750).unwrap();
    text_box(&mut e, 450.0, "नमस्ते link");
    let push = TransitionKind::Push(MoveDirection::Left);
    let mut t = Transition::new(push);
    t.after = Some(2000);
    e.set_transition(Some(t), false).unwrap();

    e.add_slide(blank).unwrap();
    e.insert_table(2, 3).unwrap();
    for cell in ["Name", "नाम", "Sum", "one", "दुई", "3"] {
        e.type_text(cell).unwrap();
        if cell != "3" {
            e.next_cell(false).unwrap();
        }
    }
    e.edit_table(TableEdit::RowBelow).unwrap();
    e.edit_table(TableEdit::ColumnRight).unwrap();
    e.end_text();
    let id = e.insert_picture(picture, "picture.png").unwrap();
    let t = Transform::new(952_500, 3_810_000, 1_905_000, 1_905_000);
    let crop = Crop {
        left: 25_000,
        ..Crop::default()
    };
    e.crop_picture(id, t, crop).unwrap();
    let web = parse_link("example.com/नेपाल", e.presentation()).unwrap();
    e.set_link(Some(web)).unwrap();
    let saved = file.save(e.presentation()).unwrap();
    std::fs::write(dir.join("parts.pptx"), saved).unwrap();

    e.go_to(4);
    while e.slide_count() < 200 {
        e.duplicate_slide().unwrap();
    }
    let saved = file.save(e.presentation()).unwrap();
    std::fs::write(dir.join("big.pptx"), saved).unwrap();
}
