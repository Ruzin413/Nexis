//! Watermarks of text, which Word writes as VML in a header.

use ed_model::doc::{PageSetup, Watermark};

use crate::props::W;
use crate::xml::{self, Tree};

/// What Word calls the shape; it finds its watermarks by this name.
const NAME: &str = "PowerPlusWaterMarkObject";

/// Word's shape for text in a line (136).
const TYPE: &str = "<v:shapetype id=\"_x0000_t136\" coordsize=\"21600,21600\" o:spt=\"136\" adj=\"10800\" path=\"m@7,l@8,m@5,21600l@6,21600e\"><v:formulas><v:f eqn=\"sum #0 0 10800\"/><v:f eqn=\"prod #0 2 1\"/><v:f eqn=\"sum 21600 0 @1\"/><v:f eqn=\"sum 0 0 @2\"/><v:f eqn=\"sum 21600 0 @3\"/><v:f eqn=\"if @0 @3 0\"/><v:f eqn=\"if @0 21600 @1\"/><v:f eqn=\"if @0 0 @2\"/><v:f eqn=\"if @0 @4 21600\"/><v:f eqn=\"mid @5 @6\"/><v:f eqn=\"mid @8 @5\"/><v:f eqn=\"mid @7 @8\"/><v:f eqn=\"mid @6 @7\"/><v:f eqn=\"sum @6 0 @5\"/></v:formulas><v:path textpathok=\"t\" o:connecttype=\"custom\" o:connectlocs=\"@9,0;@10,10800;@11,21600;@12,10800\" o:connectangles=\"270,180,90,0\"/><v:textpath on=\"t\" fitshape=\"t\"/><v:handles><v:h position=\"#0,bottomRight\" xrange=\"6629,14971\"/></v:handles><o:lock v:ext=\"edit\" text=\"t\" shapetype=\"t\"/></v:shapetype>";

const COLORS: &[(&str, u32)] = &[
    ("silver", 0xC0_C0C0),
    ("gray", 0x80_8080),
    ("black", 0),
    ("white", 0xFF_FFFF),
    ("red", 0xFF_0000),
    ("maroon", 0x80_0000),
    ("yellow", 0xFF_FF00),
    ("olive", 0x80_8000),
    ("lime", 0x00_FF00),
    ("green", 0x00_8000),
    ("aqua", 0x00_FFFF),
    ("teal", 0x00_8080),
    ("blue", 0x00_00FF),
    ("navy", 0x00_0080),
    ("fuchsia", 0xFF_00FF),
    ("purple", 0x80_0080),
];

fn color(s: &str) -> Option<u32> {
    // A theme colour is followed by its number: `#a5a5a5 [2092]`.
    let s = s.split(' ').next()?;
    match s.strip_prefix('#') {
        Some(hex) if hex.len() == 3 && hex.is_ascii() => {
            let n = u32::from_str_radix(hex, 16).ok()?;
            Some((n >> 8) * 0x11_0000 + (n >> 4 & 15) * 0x1100 + (n & 15) * 0x11)
        }
        Some(hex) if hex.len() == 6 => u32::from_str_radix(hex, 16).ok(),
        Some(_) => None,
        None => COLORS.iter().find(|(n, _)| *n == s).map(|(_, c)| *c),
    }
}

/// A value of a VML `style`.
fn styled<'a>(style: &'a str, name: &str) -> Option<&'a str> {
    let mut all = style.split(';').filter_map(|s| s.split_once(':'));
    all.find(|(n, _)| n.trim() == name).map(|(_, v)| v.trim())
}

/// The watermark in a `w:pict`, if that is what it is.
pub(crate) fn read(xml: &str, tree: &Tree, i: usize) -> Option<Watermark> {
    let shape = tree.find(i, "shape")?;
    let of = |n: usize, name: &str| xml::attr(xml, &tree.nodes[n], name);
    if !of(shape, "id")?.starts_with(NAME) {
        return None;
    }
    let path = tree.find(shape, "textpath")?;
    let mut mark = Watermark::new(&of(path, "string")?);
    let style = of(shape, "style").unwrap_or_default();
    let turn = styled(&style, "rotation").and_then(|r| r.parse::<f64>().ok());
    mark.diagonal = turn.is_some_and(|r| r != 0.0);
    if let Some(c) = of(shape, "fillcolor").as_deref().and_then(color) {
        mark.color = c;
    }
    let opacity = tree
        .find(shape, "fill")
        .and_then(|f| of(f, "opacity"))
        .and_then(|o| match o.strip_suffix('f') {
            Some(n) => n.parse::<f64>().ok().map(|n| n / 65536.0),
            None => o.parse().ok(),
        });
    mark.faded = opacity.is_some_and(|o| o < 1.0);
    let style = of(path, "style").unwrap_or_default();
    if let Some(font) = styled(&style, "font-family") {
        mark.font = font.trim_matches(['"', '\'']).to_string();
    }
    // One point stands for "as large as fits".
    let size = styled(&style, "font-size").and_then(|s| s.strip_suffix("pt")?.parse::<f64>().ok());
    mark.size = size
        .filter(|s| (1.5..=1638.0).contains(s))
        .map(|s| (s * 2.0).round() as u32);
    Some(mark)
}

/// The watermark in a control that Word put around it, as it does for one
/// from its gallery.
pub(crate) fn in_control(xml: &str, tree: &Tree, i: usize, w: &W) -> Option<Watermark> {
    let content = tree.child(i, w.p(), "sdtContent")?;
    let [run] = tree.nodes[content].children[..] else {
        return None;
    };
    if !tree.nodes[run].is(w.p(), "r") {
        return None;
    }
    let mut pict = tree.nodes[run].children.iter();
    let pict = pict.clone().find(|k| tree.nodes[**k].is(w.p(), "pict"))?;
    let known = |k: &Tree, n: usize| k.nodes[n].is(w.p(), "rPr") || n == *pict;
    let alone = tree.nodes[run].children.iter().all(|k| known(tree, *k));
    alone.then(|| read(xml, tree, *pict)).flatten()
}

/// The `w:pict` of a watermark on pages of this size.
pub(crate) fn new(mark: &Watermark, page: &PageSetup, n: u64, w: &W) -> String {
    let (width, height) = mark.extent(page);
    let turn = if mark.diagonal { "rotation:315;" } else { "" };
    let fill = match mark.faded {
        true => "<v:fill opacity=\".5\"/>",
        false => "",
    };
    let size = mark.size.map_or(1.0, |s| f64::from(s) / 2.0);
    // Quotes and semicolons would end the name.
    let font = mark.font.replace(['"', ';'], "");
    let clean = crate::docprops::clean;
    let pict = w.q("pict");
    format!(
        "<{pict} xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\">{TYPE}\
<v:shape id=\"{NAME}{n}\" o:spid=\"_x0000_s{}\" type=\"#_x0000_t136\" style=\"position:absolute;\
margin-left:0;margin-top:0;width:{width:.2}pt;height:{height:.2}pt;{turn}z-index:-{};\
mso-position-horizontal:center;mso-position-horizontal-relative:margin;\
mso-position-vertical:center;mso-position-vertical-relative:margin\" o:allowincell=\"f\" \
fillcolor=\"#{:06x}\" stroked=\"f\">{fill}<v:textpath style=\"font-family:&quot;{}&quot;;\
font-size:{size}pt\" string=\"{}\"/></v:shape></{pict}>",
        2048 + n,
        251_658_752 - n.min(1_000_000) * 1024 % 200_000_000,
        mark.color & 0xFF_FFFF,
        xml::escape_attr(&clean(&font)),
        xml::escape_attr(&clean(&mark.text)),
    )
}
