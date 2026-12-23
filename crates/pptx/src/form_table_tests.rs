use super::*;
use ed_model::slides::table_styles;
use proptest::prelude::*;

/// Written by PowerPoint 16 when tables got these styles of its gallery.
const WRITTEN: &str = include_str!("../tests/data/table_styles.xml");

#[test]
fn the_gallery_is_what_powerpoint_writes() {
    let all = read(WRITTEN, "tableStyles.xml").unwrap();
    assert_eq!(all.len(), 22);
    let names: BTreeMap<_, _> = table_styles().collect();
    for (id, style) in &all {
        let name = &names[id.as_str()];
        assert!(WRITTEN.contains(&format!("styleId=\"{id}\" styleName=\"{name}\"")));
        let own = TableStyle::built_in(id).unwrap();
        for (i, (_, area)) in AREAS.iter().enumerate() {
            let at = *area as usize;
            assert_eq!(own.parts[at], style.parts[at], "{name}, part {i}");
        }
        assert_eq!(own.back, style.back, "{name}");
    }
}

#[test]
fn changes_of_colors_and_doubled_lines_are_read() {
    let text = r#"<a:tblStyleLst xmlns:a="x"><a:tblStyle styleId="{A}" styleName="Own">
      <a:lastRow><a:tcTxStyle b="on" i="off"><a:srgbClr val="102030"/></a:tcTxStyle>
      <a:tcStyle><a:tcBdr><a:top><a:ln w="50800" cmpd="dbl"><a:solidFill>
      <a:schemeClr val="accent2"><a:shade val="60000"/><a:alpha val="40000"/></a:schemeClr>
      </a:solidFill></a:ln></a:top></a:tcBdr><a:fill><a:noFill/></a:fill></a:tcStyle>
      </a:lastRow></a:tblStyle></a:tblStyleLst>"#;
    let all = read(text, "t").unwrap();
    let part = &all["{A}"].parts[TableArea::LastRow as usize];
    assert_eq!((part.bold, part.italic), (Some(true), Some(false)));
    let ink = part.text.as_ref().unwrap();
    assert_eq!(ink.color, Color::Rgb(0x102030));
    assert_eq!(part.fill, Some(None));
    let Some(TableEdge::Line { width, double, ink }) = &part.top else {
        panic!("no line")
    };
    assert_eq!((*width, *double, ink.alpha), (50_800, true, 40_000));
    assert_eq!(ink.changes, [ColorChange::Shade(60_000)]);
}

proptest! {
    #[test]
    fn nothing_makes_it_panic(text in "(<a:tblStyle styleId=\"\\{1\\}\">|</a:tblStyle>|<a:wholeTbl>|</a:wholeTbl>|<a:tcStyle>|<a:tcBdr>|<a:top>|<a:ln w=\"-9\">|<a:lnRef idx=\"99999999999\"/>|<a:fill>|<a:solidFill>|<a:schemeClr val=\"é\"/>|</a:fill>|[ -~é]){0,40}") {
        let _ = read(&text, "t");
    }
}
