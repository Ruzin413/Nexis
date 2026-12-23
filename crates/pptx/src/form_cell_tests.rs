use ed_model::doc::Color;
use ed_model::slides::{Fill, TextAnchor};

use super::*;

/// A cell as PowerPoint writes it.
const CELL: &str = r#"<a:tcPr marL="45720" marR="91440" vert="vert270" anchor="ctr" horzOverflow="overflow"><a:lnL w="12700" cap="flat" cmpd="sng" algn="ctr"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill><a:prstDash val="solid"/></a:lnL><a:lnTlToBr w="12700"><a:noFill/></a:lnTlToBr><a:solidFill><a:srgbClr val="00B050"/></a:solidFill><a:extLst><a:ext uri="{x}"/></a:extLst></a:tcPr>"#;

fn with_ctx(f: impl FnOnce(&Ctx)) {
    let theme = ed_model::doc::Theme::default();
    let slides = std::collections::HashMap::new();
    f(&Ctx {
        theme: &theme,
        map: Default::default(),
        rels: &[],
        part: "",
        slides: &slides,
    });
}

#[test]
fn a_cell_is_read_and_written_as_it_was() {
    with_ctx(|ctx| {
        let mut c = SlideCell::new("x");
        read(CELL, ctx, &mut c);
        let p = &c.text.props;
        assert_eq!((p.inset_left, p.inset_right), (Some(45_720), Some(91_440)));
        assert_eq!((p.inset_top, p.anchor), (None, Some(TextAnchor::Middle)));
        assert_eq!(p.vertical.as_deref(), Some("vert270"));
        assert_eq!(c.fill, Some(Fill::Solid(Color::Rgb(0x00B050))));
        let left = c.lines.left.as_ref().unwrap();
        assert_eq!(left.width, Some(12_700));
        assert_eq!(left.fill, Some(Fill::Solid(Color::Rgb(0xFF0000))));
        assert_eq!(c.lines.right, None);
        assert_eq!(write(&c, ctx).unwrap(), CELL);
    });
}

#[test]
fn only_what_changed_is_written_anew() {
    with_ctx(|ctx| {
        let mut c = SlideCell::new("x");
        read(CELL, ctx, &mut c);
        c.text.props.anchor = Some(TextAnchor::Bottom);
        c.text.props.vertical = None;
        c.lines.bottom = c.lines.left.take();
        c.fill = None;
        let want = r#"<a:tcPr marL="45720" marR="91440" anchor="b" horzOverflow="overflow"><a:lnB w="12700"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill><a:prstDash val="solid"/></a:lnB><a:lnTlToBr w="12700"><a:noFill/></a:lnTlToBr><a:extLst><a:ext uri="{x}"/></a:extLst></a:tcPr>"#;
        assert_eq!(write(&c, ctx).unwrap(), want);
        // A cell of our own.
        let mut new = SlideCell::new("x");
        assert_eq!(write(&new, ctx).unwrap(), "<a:tcPr/>");
        new.text.props.anchor = Some(TextAnchor::Middle);
        assert_eq!(write(&new, ctx).unwrap(), r#"<a:tcPr anchor="ctr"/>"#);
        let text = only_text(&new.text);
        assert_eq!(text, SlideCell::new("x").text);
    });
}
