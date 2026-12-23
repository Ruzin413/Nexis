//! The page setup of a worksheet, how it is shown, and the pictures behind
//! its cells and in its headers.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use ed_model::sheet::header::{Pages, PicturePlace, Section};
use ed_model::sheet::{
    HeaderFooter, HeaderPicture, HeaderTexts, MAX_BREAKS, MAX_MARGIN, MAX_PRINT_SCALE, MAX_ZOOM,
    MIN_PRINT_SCALE, MIN_ZOOM, Margins, Outline, PageSetup, Paper, PrintComments, PrintErrors,
    Screen, Sheet, SheetViewKind,
};
use ed_model::sheet_ops::{MAX_COLS, MAX_ROWS};
use ed_opc::Package;

use crate::Error;
use crate::drawings::picture_type;
use crate::links::{self, Links};
use crate::parts::is_true;
use crate::sheet::Layout;
use crate::tab;
use crate::workbook::RELS_NS;
use crate::xml::{self, Node, escape_attr, escape_text};

const VML_CT: &str = "application/vnd.openxmlformats-officedocument.vmlDrawing";
/// Headers and footers longer than this are no use to anyone.
const MAX_TEXT: usize = 1 << 16;

type Attrs = Vec<(String, String)>;

fn value<T: std::str::FromStr>(attrs: &Attrs, name: &str) -> Option<T> {
    xml::get(attrs, name)?.trim().parse().ok()
}

/// Whether an attribute that is on by default is on.
fn on(attrs: &Attrs, name: &str) -> bool {
    xml::get(attrs, name).is_none_or(|v| is_true(Some(v)))
}

/// What the elements around the cells say. Pictures come from other parts,
/// see [`read_pictures`].
pub(crate) fn read(text: &str, top: &[Node], part: &str) -> Result<(PageSetup, Screen), Error> {
    let (mut page, mut screen) = (PageSetup::default(), Screen::default());
    for node in top {
        let attrs = || xml::tag_attrs(node.tag(text), part);
        match node.local.as_str() {
            "sheetPr" => {
                for c in xml::children(text, node, part)? {
                    if c.local == "pageSetUpPr" {
                        let a = xml::tag_attrs(c.tag(text), part)?;
                        page.fit.on = is_true(xml::get(&a, "fitToPage"));
                    }
                }
            }
            "sheetViews" => {
                let views = xml::children(text, node, part)?;
                if let Some(v) = views.iter().find(|v| v.local == "sheetView") {
                    let a = xml::tag_attrs(v.tag(text), part)?;
                    screen.view = match xml::get(&a, "view") {
                        Some("pageBreakPreview") => SheetViewKind::PageBreaks,
                        Some("pageLayout") => SheetViewKind::PageLayout,
                        _ => SheetViewKind::Normal,
                    };
                    screen.gridlines = on(&a, "showGridLines");
                    screen.headings = on(&a, "showRowColHeaders");
                    screen.formulas = is_true(xml::get(&a, "showFormulas"));
                    let zoom = xml::get(&a, "zoomScale").and_then(|v| v.parse().ok());
                    screen.zoom = zoom.map_or(100, |z: u16| z.clamp(MIN_ZOOM, MAX_ZOOM));
                }
            }
            "printOptions" => {
                let a = attrs()?;
                page.center_x = is_true(xml::get(&a, "horizontalCentered"));
                page.center_y = is_true(xml::get(&a, "verticalCentered"));
                page.headings = is_true(xml::get(&a, "headings"));
                page.gridlines = is_true(xml::get(&a, "gridLines")) && on(&a, "gridLinesSet");
            }
            "pageMargins" => page.margins = read_margins(&attrs()?),
            "pageSetup" => read_setup(&attrs()?, &mut page),
            "headerFooter" => {
                let pictures = std::mem::take(&mut page.header.pictures);
                page.header = read_header(text, node, part)?;
                page.header.pictures = pictures;
            }
            "rowBreaks" => page.row_breaks = read_breaks(text, node, part, MAX_ROWS)?,
            "colBreaks" => page.col_breaks = read_breaks(text, node, part, MAX_COLS)?,
            _ => {}
        }
    }
    Ok((page, screen))
}

fn read_margins(a: &Attrs) -> Margins {
    let normal = Margins::NORMAL;
    let inches = |name, normal| {
        let v = value::<f64>(a, name).filter(|v| v.is_finite());
        v.map_or(normal, |v| v.clamp(0.0, MAX_MARGIN))
    };
    Margins {
        left: inches("left", normal.left),
        right: inches("right", normal.right),
        top: inches("top", normal.top),
        bottom: inches("bottom", normal.bottom),
        header: inches("header", normal.header),
        footer: inches("footer", normal.footer),
    }
}

fn read_setup(a: &Attrs, page: &mut PageSetup) {
    let own = || {
        let (w, h) = (length(a, "paperWidth")?, length(a, "paperHeight")?);
        let fits = |v: f64| (1.0..=20_000.0).contains(&v);
        (fits(w) && fits(h)).then_some((w, h))
    };
    page.paper = Paper {
        code: value(a, "paperSize").unwrap_or(0),
        own: own(),
    };
    page.landscape = xml::get(a, "orientation") == Some("landscape");
    let scale = MIN_PRINT_SCALE..=MAX_PRINT_SCALE;
    page.scale = value(a, "scale")
        .filter(|s| scale.contains(s))
        .unwrap_or(100);
    page.fit.wide = value(a, "fitToWidth").unwrap_or(1);
    page.fit.tall = value(a, "fitToHeight").unwrap_or(1);
    page.across = xml::get(a, "pageOrder") == Some("overThenDown");
    page.black_white = is_true(xml::get(a, "blackAndWhite"));
    page.draft = is_true(xml::get(a, "draft"));
    page.comments = match xml::get(a, "cellComments") {
        Some("atEnd") => PrintComments::AtEnd,
        Some("asDisplayed") => PrintComments::InPlace,
        _ => PrintComments::None,
    };
    page.errors = match xml::get(a, "errors") {
        Some("blank") => PrintErrors::Blank,
        Some("dash") => PrintErrors::Dash,
        Some("NA") => PrintErrors::NotAvailable,
        _ => PrintErrors::Shown,
    };
    let numbered = is_true(xml::get(a, "useFirstPageNumber"));
    page.first_page = value(a, "firstPageNumber").filter(|_| numbered);
}

/// A length with a unit, such as `210mm`, in points.
fn length(a: &Attrs, name: &str) -> Option<f64> {
    points(xml::get(a, name)?)
}

fn points(text: &str) -> Option<f64> {
    let text = text.trim();
    let unit =
        text.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '+'));
    let number: f64 = text[..text.len() - unit.len()].parse().ok()?;
    let per = match unit.trim() {
        "mm" => 72.0 / 25.4,
        "cm" => 72.0 / 2.54,
        "in" => 72.0,
        "pt" => 1.0,
        "pc" | "pi" => 12.0,
        "px" | "" => 0.75,
        _ => return None,
    };
    Some(number * per).filter(|v| v.is_finite())
}

fn read_header(text: &str, node: &Node, part: &str) -> Result<HeaderFooter, Error> {
    let a = xml::tag_attrs(node.tag(text), part)?;
    let mut texts: [HeaderTexts; 3] = Default::default();
    for c in xml::children(text, node, part)? {
        let place = match c.local.as_str() {
            "oddHeader" => &mut texts[0].header,
            "oddFooter" => &mut texts[0].footer,
            "evenHeader" => &mut texts[1].header,
            "evenFooter" => &mut texts[1].footer,
            "firstHeader" => &mut texts[2].header,
            "firstFooter" => &mut texts[2].footer,
            _ => continue,
        };
        if c.inner().len() <= MAX_TEXT {
            *place = xml::decode_xstring(&xml::element_text(text, &c, part)?);
        }
    }
    let [odd, even, first] = texts;
    Ok(HeaderFooter {
        odd,
        even: is_true(xml::get(&a, "differentOddEven")).then_some(even),
        first: is_true(xml::get(&a, "differentFirst")).then_some(first),
        scale_with_sheet: on(&a, "scaleWithDoc"),
        align_with_margins: on(&a, "alignWithMargins"),
        pictures: BTreeMap::new(),
    })
}

/// The breaks set by hand; the others follow from the rest.
fn read_breaks(text: &str, node: &Node, part: &str, limit: u32) -> Result<BTreeSet<u32>, Error> {
    let mut out = BTreeSet::new();
    for c in xml::children(text, node, part)? {
        let a = xml::tag_attrs(c.tag(text), part)?;
        let id = value::<u32>(&a, "id").filter(|id| (1..limit).contains(id));
        if let Some(id) = id.filter(|_| is_true(xml::get(&a, "man")) && out.len() < MAX_BREAKS) {
            out.insert(id);
        }
    }
    Ok(out)
}

/// The elements that say something else than `model`, for `put`.
pub(crate) fn patch(
    text: &str,
    layout: &Layout,
    model: &Sheet,
    part: &str,
    put: &mut dyn FnMut(&str, String),
) -> Result<(), Error> {
    let p = layout.prefix.as_str();
    let (old, new) = (&layout.parts.page, &model.page);
    let node = |name: &str| layout.top.iter().find(|n| n.local == name);
    let tag = |name: &str| node(name).map_or(format!("<{p}{name}/>"), |n| closed(n.tag(text)));
    let flag = |on: bool| on.then_some("1");

    let color = model.tab.color;
    let color = (layout.parts.tab.color != color).then(|| tab::element(p, color));
    let outline = !crate::outline::same_sides(&layout.parts.outline, &model.outline);
    let outline = outline.then_some(&model.outline);
    if old.fit.on != new.fit.on || color.is_some() || outline.is_some() {
        put(
            "sheetPr",
            sheet_pr(text, node("sheetPr"), p, new.fit.on, color, outline, part)?,
        );
    }
    let options = |s: &PageSetup| (s.center_x, s.center_y, s.headings, s.gridlines);
    if options(old) != options(new) {
        let changes = [
            ("horizontalCentered", flag(new.center_x)),
            ("verticalCentered", flag(new.center_y)),
            ("headings", flag(new.headings)),
            ("gridLines", flag(new.gridlines)),
            ("gridLinesSet", None),
        ];
        let element = xml::set_attrs(&tag("printOptions"), &changes, part)?;
        let empty = xml::tag_attrs(&element, part)?.is_empty();
        put("printOptions", if empty { String::new() } else { element });
    }
    if old.margins != new.margins {
        let m = new.margins;
        let all = [m.left, m.right, m.top, m.bottom, m.header, m.footer].map(xml::number);
        let names = ["left", "right", "top", "bottom", "header", "footer"];
        let changes: Vec<_> = names
            .into_iter()
            .zip(all.iter().map(|v| Some(v.as_str())))
            .collect();
        put(
            "pageMargins",
            xml::set_attrs(&tag("pageMargins"), &changes, part)?,
        );
    }
    if setup_differs(old, new) {
        put("pageSetup", page_setup(&tag("pageSetup"), old, new, part)?);
    }
    if header_differs(&old.header, &new.header) {
        put(
            "headerFooter",
            header_footer(&tag("headerFooter"), p, &new.header, part)?,
        );
    }
    for (name, old, new, across) in [
        ("rowBreaks", &old.row_breaks, &new.row_breaks, MAX_COLS),
        ("colBreaks", &old.col_breaks, &new.col_breaks, MAX_ROWS),
    ] {
        if old != new {
            let list: String = new
                .iter()
                .map(|id| format!("<{p}brk id=\"{id}\" max=\"{}\" man=\"1\"/>", across - 1))
                .collect();
            let count = new.len();
            let element = format!(
                "<{p}{name} count=\"{count}\" manualBreakCount=\"{count}\">{list}</{p}{name}>"
            );
            put(
                name,
                if new.is_empty() {
                    String::new()
                } else {
                    element
                },
            );
        }
    }
    Ok(())
}

/// A start tag as an element without content.
fn closed(tag: &str) -> String {
    let inner = tag.trim_end_matches("/>").trim_end_matches('>');
    format!("{inner}/>")
}

fn sheet_pr(
    text: &str,
    node: Option<&Node>,
    p: &str,
    fit: bool,
    color: Option<String>,
    outline: Option<&Outline>,
    part: &str,
) -> Result<String, Error> {
    let new = format!("<{p}pageSetUpPr fitToPage=\"1\"/>");
    let Some(node) = node else {
        let mut color = color.unwrap_or_default();
        if let Some(o) = outline {
            color += &crate::outline::element(p, None, o, part)?;
        }
        return Ok(match fit {
            true => format!("<{p}sheetPr>{color}{new}</{p}sheetPr>"),
            false if color.is_empty() => String::new(),
            false => format!("<{p}sheetPr>{color}</{p}sheetPr>"),
        });
    };
    // The color comes first.
    let mut inner = color.clone().unwrap_or_default();
    let mut found = false;
    let children = xml::children(text, node, part)?;
    if color.is_none() {
        let own = children.iter().filter(|c| c.local == "tabColor");
        own.for_each(|c| inner += &text[c.range()]);
    }
    if let Some(o) = outline {
        let own = children.iter().find(|c| c.local == "outlinePr");
        let own = own.map(|c| closed(c.tag(text)));
        inner += &crate::outline::element(p, own.as_deref(), o, part)?;
    }
    for c in children {
        if c.local == "tabColor" || c.local == "outlinePr" && outline.is_some() {
            continue;
        }
        if c.local == "pageSetUpPr" {
            found = true;
            let changes = [("fitToPage", fit.then_some("1"))];
            inner += &xml::set_attrs(c.tag(text), &changes, part)?;
            inner += &text[c.tag_end..c.end];
        } else {
            inner += &text[c.range()];
        }
    }
    if !found && fit {
        inner += &new;
    }
    let open = xml::open_tag(node.tag(text));
    Ok(format!("{open}{inner}</{}sheetPr>", node.prefix))
}

fn setup_differs(a: &PageSetup, b: &PageSetup) -> bool {
    let numbers = |s: &PageSetup| (s.paper, s.landscape, s.scale, s.fit.wide, s.fit.tall);
    let looks = |s: &PageSetup| (s.across, s.black_white, s.draft, s.comments, s.errors);
    numbers(a) != numbers(b) || looks(a) != looks(b) || a.first_page != b.first_page
}

fn page_setup(tag: &str, old: &PageSetup, new: &PageSetup, part: &str) -> Result<String, Error> {
    let attrs = xml::tag_attrs(tag, part)?;
    let flag = |on: bool| on.then(|| "1".to_owned());
    let other = |v: u16, usual: u16| (v != usual).then(|| v.to_string());
    let mm = |v: f64| {
        format!(
            "{}mm",
            xml::number((v * 25.4 / 72.0 * 100.0).round() / 100.0)
        )
    };
    let mut changes: Vec<(&str, Option<String>)> = vec![
        ("paperSize", other(new.paper.code, 0)),
        ("paperHeight", new.paper.own.map(|s| mm(s.1))),
        ("paperWidth", new.paper.own.map(|s| mm(s.0))),
        ("scale", other(new.scale, 100)),
        ("firstPageNumber", new.first_page.map(|n| n.to_string())),
        ("fitToWidth", other(new.fit.wide, 1)),
        ("fitToHeight", other(new.fit.tall, 1)),
        ("pageOrder", new.across.then(|| "overThenDown".to_owned())),
        (
            "orientation",
            Some(
                if new.landscape {
                    "landscape"
                } else {
                    "portrait"
                }
                .to_owned(),
            ),
        ),
        ("blackAndWhite", flag(new.black_white)),
        ("draft", flag(new.draft)),
        (
            "cellComments",
            match new.comments {
                PrintComments::None => None,
                PrintComments::AtEnd => Some("atEnd".to_owned()),
                PrintComments::InPlace => Some("asDisplayed".to_owned()),
            },
        ),
        ("useFirstPageNumber", flag(new.first_page.is_some())),
        (
            "errors",
            match new.errors {
                PrintErrors::Shown => None,
                PrintErrors::Blank => Some("blank".to_owned()),
                PrintErrors::Dash => Some("dash".to_owned()),
                PrintErrors::NotAvailable => Some("NA".to_owned()),
            },
        ),
    ];
    // The settings of a printer name a paper of their own.
    let printer = attrs.iter().find(|(k, _)| xml::local_of(k) == "id");
    if let Some((id, _)) = printer
        && (old.paper, old.landscape) != (new.paper, new.landscape)
    {
        changes.push((id.as_str(), None));
    }
    let changes: Vec<_> = changes.iter().map(|(k, v)| (*k, v.as_deref())).collect();
    xml::set_attrs(tag, &changes, part)
}

fn header_differs(a: &HeaderFooter, b: &HeaderFooter) -> bool {
    let rest = |h: &HeaderFooter| (h.scale_with_sheet, h.align_with_margins);
    a.odd != b.odd || a.even != b.even || a.first != b.first || rest(a) != rest(b)
}

fn header_footer(tag: &str, p: &str, h: &HeaderFooter, part: &str) -> Result<String, Error> {
    let off = |on: bool| (!on).then_some("0");
    let changes = [
        ("differentOddEven", h.even.as_ref().map(|_| "1")),
        ("differentFirst", h.first.as_ref().map(|_| "1")),
        ("scaleWithDoc", off(h.scale_with_sheet)),
        ("alignWithMargins", off(h.align_with_margins)),
    ];
    let tag = xml::set_attrs(tag, &changes, part)?;
    let mut inner = String::new();
    let sets = [
        ("odd", Some(&h.odd)),
        ("even", h.even.as_ref()),
        ("first", h.first.as_ref()),
    ];
    for (name, texts) in sets {
        let Some(t) = texts else { continue };
        for (end, text) in [("Header", &t.header), ("Footer", &t.footer)] {
            if !text.is_empty() {
                let text = escape_text(&xml::encode_xstring(text));
                inner += &format!("<{p}{name}{end}>{text}</{p}{name}{end}>");
            }
        }
    }
    if inner.is_empty() && xml::tag_attrs(&tag, part)?.is_empty() {
        return Ok(String::new());
    }
    Ok(format!("{}{inner}</{p}headerFooter>", xml::open_tag(&tag)))
}

/// `views` (a `<sheetViews>` element) showing the sheet as `screen` says.
pub(crate) fn views(
    views: &str,
    screen: &Screen,
    frozen: bool,
    part: &str,
) -> Result<String, Error> {
    let root = xml::root(views, part)?;
    let list = xml::children(views, &root, part)?;
    let Some(view) = list.iter().find(|v| v.local == "sheetView") else {
        return Ok(views.to_owned());
    };
    let off = |on: bool| (!on).then_some("0");
    let zoom = (screen.zoom != 100).then(|| screen.zoom.to_string());
    let changes = [
        ("showFormulas", screen.formulas.then_some("1")),
        ("showGridLines", off(screen.gridlines)),
        ("showRowColHeaders", off(screen.headings)),
        ("zoomScale", zoom.as_deref()),
        ("zoomScaleNormal", zoom.as_deref()),
        (
            "view",
            match screen.view {
                SheetViewKind::PageBreaks => Some("pageBreakPreview"),
                // Excel does not freeze anything there.
                SheetViewKind::PageLayout if !frozen => Some("pageLayout"),
                _ => None,
            },
        ),
    ];
    let tag = xml::set_attrs(view.tag(views), &changes, part)?;
    let at: Range<usize> = view.start..view.tag_end;
    Ok(xml::splice(views, vec![(at, tag)]))
}

/// Whether the attributes of the view are the same.
pub(crate) fn same_view(a: &Screen, b: &Screen) -> bool {
    let all = |s: &Screen| (s.view, s.gridlines, s.headings, s.formulas, s.zoom, s.split);
    all(a) == all(b)
}

/// The id in an element after the cells, such as `<picture r:id="rId4"/>`.
fn tail_id(text: &str, name: &str) -> Option<String> {
    let tail = text.rfind("sheetData").map_or(text, |i| &text[i..]);
    let mut from = 0;
    while let Some(i) = tail[from..].find(name) {
        let (start, end) = (from + i, from + i + name.len());
        from = end;
        let before = tail[..start].ends_with(['<', ':']);
        if before && tail[end..].starts_with(char::is_whitespace) {
            let tag = tail[end..].split('>').next()?;
            let (_, value) = tag.split_once("id=\"")?;
            return Some(value.split_once('"')?.0.to_owned());
        }
    }
    None
}

fn sheet_text<'a>(package: &'a Package, sheet: &str) -> Result<&'a str, Error> {
    let bytes = package
        .part(sheet)
        .ok_or(Error::Missing("worksheet part"))?;
    xml::utf8(bytes, sheet)
}

type HeaderPictures = BTreeMap<PicturePlace, HeaderPicture>;
type Pictures = (Option<Arc<[u8]>>, HeaderPictures);

/// The background and the pictures of the headers.
pub(crate) fn read_pictures(package: &Package, sheet: &str) -> Result<Pictures, Error> {
    let text = sheet_text(package, sheet)?;
    let file = |source: &str, id: &str| -> Result<Option<Arc<[u8]>>, Error> {
        let part = links::by_id(package, source, id)?;
        Ok(part.and_then(|p| package.part(&p)).map(Arc::from))
    };
    let background = match tail_id(text, "picture") {
        Some(id) => file(sheet, &id)?,
        None => None,
    };
    let mut pictures = BTreeMap::new();
    let vml = match tail_id(text, "legacyDrawingHF") {
        Some(id) => links::by_id(package, sheet, &id)?,
        None => None,
    };
    if let Some((vml, bytes)) = vml.and_then(|v| Some((v.clone(), package.part(&v)?))) {
        let text = String::from_utf8_lossy(bytes);
        for shape in text.split("<v:shape ").skip(1) {
            let shape = shape.split("</v:shape>").next().unwrap_or("");
            let quoted = |from: &str, name: &str| -> Option<String> {
                let (_, v) = shape.split_once(from)?;
                let (_, v) = v.split_once(name)?;
                let quote = v.chars().next().filter(|c| matches!(c, '"' | '\''))?;
                Some(v[1..].split_once(quote)?.0.to_owned())
            };
            let Some(place) = quoted("", "id=").and_then(|id| place_of(&id)) else {
                continue;
            };
            let style = quoted("", "style=").unwrap_or_default();
            let size = |name: &str| {
                let mut list = style.split(';').filter_map(|s| s.split_once(':'));
                let (_, v) = list.find(|(k, _)| k.trim() == name)?;
                points(v).filter(|v| (0.0..=10_000.0).contains(v))
            };
            let id = quoted("<v:imagedata", "relid=");
            let id = id.or_else(|| quoted("<v:imagedata", "r:id="));
            let data = match id {
                Some(id) => file(&vml, &id)?,
                None => None,
            };
            if let (Some(data), Some(width), Some(height)) = (data, size("width"), size("height")) {
                let name = quoted("<v:imagedata", "title=").unwrap_or_default();
                let plain = quick_xml::escape::unescape(&name).map(|n| n.into_owned());
                let name = plain.unwrap_or(name);
                pictures.insert(
                    place,
                    HeaderPicture {
                        name,
                        data,
                        width,
                        height,
                    },
                );
            }
        }
    }
    Ok((background, pictures))
}

/// `LH`, `CFEVEN`, `RHFIRST`.
fn place_of(id: &str) -> Option<PicturePlace> {
    let section = match id.get(..1)? {
        "L" => Section::Left,
        "C" => Section::Center,
        "R" => Section::Right,
        _ => return None,
    };
    let footer = match id.get(1..2)? {
        "H" => false,
        "F" => true,
        _ => return None,
    };
    let pages = match id.get(2..)? {
        "" => Pages::Odd,
        "EVEN" => Pages::Even,
        "FIRST" => Pages::First,
        _ => return None,
    };
    Some(PicturePlace {
        pages,
        footer,
        section,
    })
}

fn name_of(place: &PicturePlace) -> String {
    let section = match place.section {
        Section::Left => "L",
        Section::Center => "C",
        Section::Right => "R",
    };
    let pages = match place.pages {
        Pages::Odd => "",
        Pages::Even => "EVEN",
        Pages::First => "FIRST",
    };
    format!("{section}{}{pages}", if place.footer { "F" } else { "H" })
}

/// Brings the background and the pictures of the headers to what `model`
/// says.
pub(crate) fn write_pictures(
    package: &mut Package,
    sheet: &str,
    model: &Sheet,
    links: &mut Links,
) -> Result<(), Error> {
    let (background, pictures) = read_pictures(package, sheet)?;
    let text = sheet_text(package, sheet)?;
    let old_background = tail_id(text, "picture");
    let old_pictures = tail_id(text, "legacyDrawingHF");
    if background != model.screen.background {
        if let Some(id) = old_background {
            links::unlink(package, sheet, &[id])?;
        }
        let id = match &model.screen.background {
            Some(data) => add_image(package, sheet, data)?,
            None => None,
        };
        links.push(("picture", element("picture", id)));
    }
    if pictures != model.page.header.pictures {
        if let Some(id) = old_pictures {
            links::unlink(package, sheet, &[id])?;
        }
        let id = add_header_pictures(package, sheet, &model.page.header.pictures)?;
        links.push(("legacyDrawingHF", element("legacyDrawingHF", id)));
    }
    Ok(())
}

fn element(name: &str, id: Option<String>) -> String {
    id.map_or(String::new(), |id| {
        format!("{name} xmlns:r=\"{RELS_NS}\" r:id=\"{id}\"")
    })
}

/// Adds the file of a picture and links to it. `None` for a kind Excel does
/// not know.
fn add_image(package: &mut Package, source: &str, data: &[u8]) -> Result<Option<String>, Error> {
    let Some((ext, kind)) = picture_type(data) else {
        return Ok(None);
    };
    let part = links::free_name(package, "/xl/media/image", &format!(".{ext}"));
    package.set_part(&part, kind, data.to_vec())?;
    links::link(package, source, &part, "image").map(Some)
}

fn add_header_pictures(
    package: &mut Package,
    sheet: &str,
    pictures: &HeaderPictures,
) -> Result<Option<String>, Error> {
    if pictures.is_empty() {
        return Ok(None);
    }
    let part = links::free_name(package, "/xl/drawings/vmlDrawingHF", ".vml");
    package.set_part(&part, VML_CT, Vec::new())?;
    let mut shapes = String::new();
    for (i, (place, picture)) in pictures.iter().enumerate() {
        let Some(id) = add_image(package, &part, &picture.data)? else {
            continue;
        };
        shapes += &format!(
            "<v:shape id=\"{}\" o:spid=\"_x0000_s{}\" type=\"#_x0000_t75\" style='position:absolute;margin-left:0;margin-top:0;width:{}pt;height:{}pt;z-index:{}'><v:imagedata o:relid=\"{id}\" o:title=\"{}\"/><o:lock v:ext=\"edit\" rotation=\"t\"/></v:shape>",
            name_of(place),
            1025 + i,
            xml::number(picture.width),
            xml::number(picture.height),
            i + 1,
            escape_attr(&picture.name),
        );
    }
    let text = format!(
        "<xml xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\" xmlns:x=\"urn:schemas-microsoft-com:office:excel\"><o:shapelayout v:ext=\"edit\"><o:idmap v:ext=\"edit\" data=\"1\"/></o:shapelayout><v:shapetype id=\"_x0000_t75\" coordsize=\"21600,21600\" o:spt=\"75\" o:preferrelative=\"t\" path=\"m@4@5l@4@11@9@11@9@5xe\" filled=\"f\" stroked=\"f\"><v:stroke joinstyle=\"miter\"/><v:formulas><v:f eqn=\"if lineDrawn pixelLineWidth 0\"/><v:f eqn=\"sum @0 1 0\"/><v:f eqn=\"sum 0 0 @1\"/><v:f eqn=\"prod @2 1 2\"/><v:f eqn=\"prod @3 21600 pixelWidth\"/><v:f eqn=\"prod @3 21600 pixelHeight\"/><v:f eqn=\"sum @0 0 1\"/><v:f eqn=\"prod @6 1 2\"/><v:f eqn=\"prod @7 21600 pixelWidth\"/><v:f eqn=\"sum @8 21600 0\"/><v:f eqn=\"prod @7 21600 pixelHeight\"/><v:f eqn=\"sum @10 21600 0\"/></v:formulas><v:path o:extrusionok=\"f\" gradientshapeok=\"t\" o:connecttype=\"rect\"/><o:lock v:ext=\"edit\" aspectratio=\"t\"/></v:shapetype>{shapes}</xml>"
    );
    package.set_part(&part, VML_CT, text)?;
    links::link(package, sheet, &part, "vmlDrawing").map(Some)
}
