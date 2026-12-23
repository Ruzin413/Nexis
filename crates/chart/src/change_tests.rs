use super::*;
use crate::kinds::{Kind, Stacking, Table};

const LOOK: Look = Look {
    text_size: 12.0,
    framed: false,
};

fn rows() -> Vec<Vec<Cell>> {
    let t = |s: &str| Cell::Text(s.into());
    let n = Cell::Number;
    vec![
        vec![Cell::Empty, t("North"), t("दक्षिण")],
        vec![t("Q1"), n(1.0), n(4.0)],
        vec![t("Q2"), n(2.0), n(5.0)],
        vec![t("Q3"), n(3.0), n(6.0)],
    ]
}

fn columns() -> Chart {
    Kind::Column(Stacking::Beside).chart(&Table::from_rows(&rows(), "Sheet1"), &LOOK)
}

/// The same after a file.
fn saved(c: &Chart) -> Chart {
    crate::read(crate::write(c).as_bytes()).unwrap()
}

#[test]
fn rows_become_the_series_and_columns_again() {
    let mut c = columns();
    let before = c.clone();
    c.switch_rows().unwrap();
    let all = &c.plots[0].series;
    let names: Vec<_> = all.iter().map(|s| s.name.clone().unwrap()).collect();
    assert_eq!(all.len(), 3);
    assert_eq!(names[1].text, "Q2");
    assert_eq!(names[1].formula.as_deref(), Some("Sheet1!$A$3"));
    let values = &all[1].values;
    assert_eq!(values.formula.as_deref(), Some("Sheet1!$B$3:$C$3"));
    assert_eq!(values.cells, [Cell::Number(2.0), Cell::Number(5.0)]);
    let heads = all[2].categories.as_ref().unwrap();
    assert_eq!(heads.formula.as_deref(), Some("Sheet1!$B$1:$C$1"));
    assert_eq!(heads.cells[1], Cell::Text("दक्षिण".into()));
    c.switch_rows().unwrap();
    let (a, b) = (&c.plots[0].series, &before.plots[0].series);
    assert_eq!(a.len(), 2);
    for (a, b) in a.iter().zip(b) {
        assert_eq!((&a.name, &a.values), (&b.name, &b.values));
        assert_eq!(a.categories, b.categories);
    }
}

#[test]
fn what_is_no_table_stays() {
    let mut c = columns();
    c.plots[0].series[1].categories = None;
    let before = c.clone();
    assert!(c.switch_rows().is_err());
    assert_eq!(c, before);
    // Columns that are not beside each other keep their numbers, without
    // one range for them.
    let mut c = columns();
    c.plots[0].series[1].values.formula = Some("Sheet1!$H$2:$H$4".into());
    c.switch_rows().unwrap();
    assert_eq!(c.plots[0].series[0].values.formula, None);
    assert_eq!(c.plots[0].series[0].values.cells.len(), 2);
}

#[test]
fn every_part_goes_on_and_off_and_into_a_file() {
    use Part::*;
    let mut c = columns();
    for part in [Title, AxisTitles, Labels, Table, Gridlines] {
        let now = c.shows(part);
        c.show(part, !now, &LOOK);
        assert_eq!(c.shows(part), !now, "{part:?}");
        assert_eq!(saved(&c).shows(part), !now, "{part:?}");
        c.show(part, now, &LOOK);
        assert_eq!(saved(&c).shows(part), now, "{part:?}");
    }
    // A pie has no axes to name.
    let mut pie = Kind::Pie.chart(&crate::kinds::Table::from_rows(&rows(), "Sheet1"), &LOOK);
    assert!(!pie.has_axes() && !pie.takes_trends());
    pie.show(AxisTitles, true, &LOOK);
    pie.show(Gridlines, true, &LOOK);
    assert!(!pie.shows(AxisTitles) && !pie.shows(Gridlines));
}

#[test]
fn trend_lines_are_found_again() {
    let mut c = columns();
    assert!(c.takes_trends());
    assert_eq!(c.trend_line(), Some(0));
    for i in (0..TREND_LINES.len()).rev() {
        c.set_trend_line(i);
        assert_eq!(saved(&c).trend_line(), Some(i));
    }
    assert!(columns().plots[0].series[0].trends.is_empty());
}

#[test]
fn colors_and_styles_come_back_from_a_file() {
    let theme = crate::Theme::default();
    let fill = |c: &Chart, i: usize| match &c.plots[0].series[i].shape.fill {
        Fill::Solid(c) => Some(c.resolve(&theme).0 >> 8),
        _ => None,
    };
    let mut c = columns();
    c.set_colors(1);
    // The second and the fourth color of the theme.
    let back = saved(&c);
    assert_eq!(
        (fill(&back, 0), fill(&back, 1)),
        (Some(0xED7D31), Some(0xFFC000))
    );
    c.set_colors(4);
    let back = saved(&c);
    // Half as light, and lighter: 4472C4 both.
    assert_eq!(fill(&back, 0), Some(0x203864));
    c.set_colors(0);
    assert_eq!(fill(&saved(&c), 0), None);
    for i in 0..STYLES.len() {
        let mut c = columns();
        c.set_style(i, &LOOK);
        let back = saved(&c);
        assert_eq!(back.shows(Part::Labels), STYLES[i].labels, "{i}");
        assert_eq!(back.shows(Part::Gridlines), STYLES[i].gridlines, "{i}");
        assert_eq!(back.shape.fill == Fill::None, STYLES[i].paper.is_none());
        // Going back to the first leaves nothing of it.
        c.set_style(0, &LOOK);
        let mut plain = columns();
        plain.set_style(0, &LOOK);
        assert_eq!(c.plots[0].series, plain.plots[0].series, "{i}");
    }
    let mut pie = Kind::Pie.chart(&Table::from_rows(&rows(), "Sheet1"), &LOOK);
    pie.set_colors(5);
    assert_eq!(saved(&pie).plots[0].series[0].points.len(), 3);
    pie.set_colors(0);
    assert!(pie.plots[0].series[0].points.is_empty());
}

#[test]
fn the_axis_title_is_below_the_data_table() {
    let mut c = columns();
    c.legend = None;
    c.show(Part::Table, true, &LOOK);
    c.show(Part::AxisTitles, true, &LOOK);
    let options = crate::Options::default();
    let d = crate::draw(&c, &ed_text::FakeShaper, &options, 640.0, 400.0);
    let rows = d.list.items.iter().filter_map(|i| match i {
        ed_render::Item::Glyphs { origin, glyphs, .. } => Some((origin.y, glyphs.len())),
        _ => None,
    });
    let mut rows: Vec<_> = rows.collect();
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    assert_eq!(rows[0].1, "Axis Title".len());
    assert!(rows[0].0 - rows[1].0 > 8.0, "{:?}", &rows[..2]);
}

#[test]
fn another_kind_keeps_the_data_table() {
    let mut c = columns();
    c.show(Part::Table, true, &LOOK);
    let stacked = Kind::Column(Stacking::Stacked).apply(&c, &LOOK);
    assert_eq!(stacked.table, c.table);
    assert_eq!(Kind::Pie.apply(&c, &LOOK).table, None);
}
