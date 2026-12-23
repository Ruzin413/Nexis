use super::*;

/// PowerPoint's own colors for the theme of 2013: 4472C4, ED7D31, ...
fn deck() -> (Presentation, SlideId) {
    let mut p = Presentation::new(SlideSize::WIDESCREEN);
    let mut theme = crate::doc::Theme::default();
    theme.colors[..6].copy_from_slice(&[0, 0xFFFFFF, 0x44546A, 0xE7E6E6, 0x4472C4, 0xED7D31]);
    let master = p.add_master(Master::new(theme));
    let layout = p
        .add_layout(Layout {
            name: String::new(),
            kind: None,
            master,
            background: Background::Inherit,
            shapes: Vec::new(),
            show_master_shapes: true,
            color_map: None,
            source: None,
        })
        .unwrap();
    let slide = p.push_slide(Slide::new(layout)).unwrap();
    (p, slide)
}

fn table(name: &str, options: &[&str]) -> SlideTable {
    let id = table_styles().find(|s| s.1 == name).unwrap().0;
    SlideTable {
        columns: vec![100; 3],
        rows: vec![
            SlideRow {
                height: 100,
                cells: vec![SlideCell::new(""); 3],
            };
            5
        ],
        style: Some(id.into()),
        options: options.iter().map(|o| o.to_string()).collect(),
    }
}

const PLAIN: u32 = OPAQUE;

#[test]
fn the_usual_table_has_the_colors_of_powerpoint() {
    let (p, slide) = deck();
    let t = table("Medium Style 2 - Accent 1", &["firstRow", "bandRow"]);
    let looks = p.table_looks(slide, &t);
    let head = looks.cell(0, 1);
    assert_eq!(head.fill, Some((0x4472C4, PLAIN)));
    assert!(head.bold && head.text == Some(0xFFFFFF));
    let first = looks.cell(1, 0);
    assert_eq!(first.fill, Some((0xCFD5EA, PLAIN)));
    assert_eq!(first.text, Some(0));
    assert!(!first.bold);
    assert_eq!(looks.cell(2, 0).fill, Some((0xE9EBF5, PLAIN)));
    // The thick line under the head counts more than the thin one.
    let under = looks.line_above(1, 0).unwrap();
    assert_eq!((under.width, under.color.0), (38_100, 0xFFFFFF));
    assert_eq!(looks.line_above(2, 0).unwrap().width, 12_700);
    assert_eq!(looks.line_above(5, 0).unwrap().width, 12_700);
}

#[test]
fn rows_and_columns_that_stand_out() {
    let (p, slide) = deck();
    let all = ["firstRow", "lastRow", "firstCol", "lastCol", "bandCol"];
    let t = table("Medium Style 3 - Accent 2", &all);
    let looks = p.table_looks(slide, &t);
    let own = Some((0xED7D31, PLAIN));
    assert_eq!(looks.cell(2, 0).fill, own);
    assert_eq!(looks.cell(2, 2).fill, own);
    // The last row covers the first column, with dark letters in the corner.
    let corner = looks.cell(4, 0);
    assert_eq!(corner.fill, Some((0xFFFFFF, PLAIN)));
    assert_eq!(corner.text, Some(0));
    let over = looks.line_above(4, 1).unwrap();
    assert!(over.double && over.width == 50_800);
    // One column between the two is a band.
    assert_eq!(looks.cell(2, 1).fill, Some((0xE7E7E7, PLAIN)));
    assert_eq!(looks.line_before(2, 1), None);
}

#[test]
fn tables_without_a_known_style_are_bare() {
    let (p, slide) = deck();
    let mut t = table("No Style, Table Grid", &["firstRow", "bandRow"]);
    let looks = p.table_looks(slide, &t);
    let cell = looks.cell(0, 0);
    assert_eq!((cell.fill, cell.bold), (None, false));
    assert_eq!(looks.line_before(3, 3).unwrap().color, (0, PLAIN));
    t.style = Some("{00000000-0000-0000-0000-000000000000}".into());
    let looks = p.table_looks(slide, &t);
    assert_eq!(looks.cell(0, 0), CellLook::default());
    assert_eq!(looks.line_above(0, 0), None);
}

#[test]
fn the_gallery_is_complete() {
    let all: Vec<_> = table_styles().collect();
    assert_eq!(all.len(), 74);
    let mut names: Vec<_> = all.iter().map(|s| &s.1).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 74);
    for (id, name) in &all {
        let s = TableStyle::built_in(id).unwrap();
        assert!(s.parts[0].text.is_some(), "{name}");
    }
}
