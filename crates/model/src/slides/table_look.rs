//! The styles of tables: which fill, lines and letters a cell has by its
//! place. Files name the styles of the gallery only by their ids.

use super::*;

/// A color of a style.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TableInk {
    pub color: Color,
    pub changes: Vec<ColorChange>,
    /// 1000ths of a percent.
    pub alpha: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TableEdge {
    None,
    Line {
        width: Emu,
        double: bool,
        ink: TableInk,
    },
    /// A line as thick as the theme's of this number.
    Theme(u32, TableInk),
}

/// What a style says of a part of a table; `None` leaves it to the parts
/// below.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct TablePart {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub text: Option<TableInk>,
    /// `Some(None)`: nothing inside.
    pub fill: Option<Option<TableInk>>,
    pub left: Option<TableEdge>,
    pub right: Option<TableEdge>,
    pub top: Option<TableEdge>,
    pub bottom: Option<TableEdge>,
    pub inside_h: Option<TableEdge>,
    pub inside_v: Option<TableEdge>,
}

/// The parts of a table in the order they cover each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TableArea {
    Whole,
    Band1H,
    Band2H,
    Band1V,
    Band2V,
    LastColumn,
    FirstColumn,
    LastRow,
    FirstRow,
    BottomRight,
    BottomLeft,
    TopRight,
    TopLeft,
}

pub const TABLE_AREAS: [TableArea; 13] = [
    TableArea::Whole,
    TableArea::Band1H,
    TableArea::Band2H,
    TableArea::Band1V,
    TableArea::Band2V,
    TableArea::LastColumn,
    TableArea::FirstColumn,
    TableArea::LastRow,
    TableArea::FirstRow,
    TableArea::BottomRight,
    TableArea::BottomLeft,
    TableArea::TopRight,
    TableArea::TopLeft,
];

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct TableStyle {
    /// By [`TableArea`].
    pub parts: [TablePart; 13],
    /// The fill of the theme behind all cells, by its number, and its color.
    pub back: Option<(u32, TableInk)>,
}

/// How a line is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellEdge {
    pub width: Emu,
    pub double: bool,
    /// 0xRRGGBB and 1000ths of a percent.
    pub color: (u32, u32),
}

/// How a cell looks by its style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellLook {
    pub bold: bool,
    pub italic: bool,
    pub text: Option<u32>,
    pub fill: Option<(u32, u32)>,
    pub left: Option<CellEdge>,
    pub right: Option<CellEdge>,
    pub top: Option<CellEdge>,
    pub bottom: Option<CellEdge>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Family {
    NoGrid,
    Themed1,
    Themed2,
    Grid,
    Light1,
    Light2,
    Light3,
    Medium1,
    Medium2,
    Medium3,
    Medium4,
    DarkOne,
    DarkTwo,
}

impl Family {
    fn name(self) -> &'static str {
        match self {
            Family::NoGrid => "No Style, No Grid",
            Family::Themed1 => "Themed Style 1",
            Family::Themed2 => "Themed Style 2",
            Family::Grid => "No Style, Table Grid",
            Family::Light1 => "Light Style 1",
            Family::Light2 => "Light Style 2",
            Family::Light3 => "Light Style 3",
            Family::Medium1 => "Medium Style 1",
            Family::Medium2 => "Medium Style 2",
            Family::Medium3 => "Medium Style 3",
            Family::Medium4 => "Medium Style 4",
            Family::DarkOne => "Dark Style 1",
            Family::DarkTwo => "Dark Style 2",
        }
    }
}

use Family::*;

/// The gallery: the ids PowerPoint gives, the family and the accent, or 0 for
/// the dark color.
#[rustfmt::skip]
const GALLERY: [(&str, Family, usize); 74] = [
    ("{2D5ABB26-0587-4C30-8999-92F81FD0307C}", NoGrid, 0),
    ("{3C2FFA5D-87B4-456A-9821-1D502468CF0F}", Themed1, 1),
    ("{284E427A-3D55-4303-BF80-6455036E1DE7}", Themed1, 2),
    ("{69C7853C-536D-4A76-A0AE-DD22124D55A5}", Themed1, 3),
    ("{775DCB02-9BB8-47FD-8907-85C794F793BA}", Themed1, 4),
    ("{35758FB7-9AC5-4552-8A53-C91805E547FA}", Themed1, 5),
    ("{08FB837D-C827-4EFA-A057-4D05807E0F7C}", Themed1, 6),
    ("{5940675A-B579-460E-94D1-54222C63F5DA}", Grid, 0),
    ("{D113A9D2-9D6B-4929-AA2D-F23B5EE8CBE7}", Themed2, 1),
    ("{18603FDC-E32A-4AB5-989C-0864C3EAD2B8}", Themed2, 2),
    ("{306799F8-075E-4A3A-A7F6-7FBC6576F1A4}", Themed2, 3),
    ("{E269D01E-BC32-4049-B463-5C60D7B0CCD2}", Themed2, 4),
    ("{327F97BB-C833-4FB7-BDE5-3F7075034690}", Themed2, 5),
    ("{638B1855-1B75-4FBE-930C-398BA8C253C6}", Themed2, 6),
    ("{9D7B26C5-4107-4FEC-AEDC-1716B250A1EF}", Light1, 0),
    ("{3B4B98B0-60AC-42C2-AFA5-B58CD77FA1E5}", Light1, 1),
    ("{0E3FDE45-AF77-4B5C-9715-49D594BDF05E}", Light1, 2),
    ("{C083E6E3-FA7D-4D7B-A595-EF9225AFEA82}", Light1, 3),
    ("{D27102A9-8310-4765-A935-A1911B00CA55}", Light1, 4),
    ("{5FD0F851-EC5A-4D38-B0AD-8093EC10F338}", Light1, 5),
    ("{68D230F3-CF80-4859-8CE7-A43EE81993B5}", Light1, 6),
    ("{7E9639D4-E3E2-4D34-9284-5A2195B3D0D7}", Light2, 0),
    ("{69012ECD-51FC-41F1-AA8D-1B2483CD663E}", Light2, 1),
    ("{72833802-FEF1-4C79-8D5D-14CF1EAF98D9}", Light2, 2),
    ("{F2DE63D5-997A-4646-A377-4702673A728D}", Light2, 3),
    ("{17292A2E-F333-43FB-9621-5CBBE7FDCDCB}", Light2, 4),
    ("{5A111915-BE36-4E01-A7E5-04B1672EAD32}", Light2, 5),
    ("{912C8C85-51F0-491E-9774-3900AFEF0FD7}", Light2, 6),
    ("{616DA210-FB5B-4158-B5E0-FEB733F419BA}", Light3, 0),
    ("{BC89EF96-8CEA-46FF-86C4-4CE0E7609802}", Light3, 1),
    ("{5DA37D80-6434-44D0-A028-1B22A696006F}", Light3, 2),
    ("{8799B23B-EC83-4686-B30A-512413B5E67A}", Light3, 3),
    ("{ED083AE6-46FA-4A59-8FB0-9F97EB10719F}", Light3, 4),
    ("{BDBED569-4797-4DF1-A0F4-6AAB3CD982D8}", Light3, 5),
    ("{E8B1032C-EA38-4F05-BA0D-38AFFFC7BED3}", Light3, 6),
    ("{793D81CF-94F2-401A-BA57-92F5A7B2D0C5}", Medium1, 0),
    ("{B301B821-A1FF-4177-AEE7-76D212191A09}", Medium1, 1),
    ("{9DCAF9ED-07DC-4A11-8D7F-57B35C25682E}", Medium1, 2),
    ("{1FECB4D8-DB02-4DC6-A0A2-4F2EBAE1DC90}", Medium1, 3),
    ("{1E171933-4619-4E11-9A3F-F7608DF75F80}", Medium1, 4),
    ("{FABFCF23-3B69-468F-B69F-88F6DE6A72F2}", Medium1, 5),
    ("{10A1B5D5-9B99-4C35-A422-299274C87663}", Medium1, 6),
    ("{073A0DAA-6AF3-43AB-8588-CEC1D06C72B9}", Medium2, 0),
    ("{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}", Medium2, 1),
    ("{21E4AEA4-8DFA-4A89-87EB-49C32662AFE0}", Medium2, 2),
    ("{F5AB1C69-6EDB-4FF4-983F-18BD219EF322}", Medium2, 3),
    ("{00A15C55-8517-42AA-B614-E9B94910E393}", Medium2, 4),
    ("{7DF18680-E054-41AD-8BC1-D1AEF772440D}", Medium2, 5),
    ("{93296810-A885-4BE3-A3E7-6D5BEEA58F35}", Medium2, 6),
    ("{8EC20E35-A176-4012-BC5E-935CFFF8708E}", Medium3, 0),
    ("{6E25E649-3F16-4E02-A733-19D2CDBF48F0}", Medium3, 1),
    ("{85BE263C-DBD7-4A20-BB59-AAB30ACAA65A}", Medium3, 2),
    ("{EB344D84-9AFB-497E-A393-DC336BA19D2E}", Medium3, 3),
    ("{EB9631B5-78F2-41C9-869B-9F39066F8104}", Medium3, 4),
    ("{74C1A8A3-306A-4EB7-A6B1-4F7E0EB9C5D6}", Medium3, 5),
    ("{2A488322-F2BA-4B5B-9748-0D474271808F}", Medium3, 6),
    ("{D7AC3CCA-C797-4891-BE02-D94E43425B78}", Medium4, 0),
    ("{69CF1AB2-1976-4502-BF36-3FF5EA218861}", Medium4, 1),
    ("{8A107856-5554-42FB-B03E-39F5DBC370BA}", Medium4, 2),
    ("{0505E3EF-67EA-436B-97B2-0124C06EBD24}", Medium4, 3),
    ("{C4B1156A-380E-4F78-BDF5-A606A8083BF9}", Medium4, 4),
    ("{22838BEF-8BB2-4498-84A7-C5851F593DF1}", Medium4, 5),
    ("{16D9F66E-5EB9-4882-86FB-DCBF35E3C3E4}", Medium4, 6),
    ("{E8034E78-7F5D-4C2E-B375-FC64B27BC917}", DarkOne, 0),
    ("{125E5076-3810-47DD-B79F-674D7AD40C01}", DarkOne, 1),
    ("{37CE84F3-28C3-443E-9E96-99CF82512B78}", DarkOne, 2),
    ("{D03447BB-5D67-496B-8E87-E561075AD55C}", DarkOne, 3),
    ("{E929F9F4-4A8F-4326-A1B4-22849713DDAB}", DarkOne, 4),
    ("{8FD4443E-F989-4FC4-A0C8-D5A2AF1F390B}", DarkOne, 5),
    ("{AF606853-7671-496A-8E4F-DF71F8EC918B}", DarkOne, 6),
    ("{5202B0CA-FC54-4496-8BCA-5EF66A818D29}", DarkTwo, 0),
    ("{0660B408-B3CF-4A94-85FC-2B1E0A45F4A2}", DarkTwo, 1),
    ("{91EBBBCC-DAD2-459C-BE2E-F6DE35CF9A28}", DarkTwo, 3),
    ("{46F890A9-2807-4EBB-B81D-B2AA78EC7F39}", DarkTwo, 5),
];

/// The ids of the gallery with their names.
pub fn table_styles() -> impl Iterator<Item = (&'static str, String)> {
    GALLERY.iter().map(|(id, family, accent)| {
        let name = family.name();
        let name = match (family, accent) {
            (_, 0) => name.to_string(),
            (DarkTwo, n) => format!("{name} - Accent {n}/Accent {}", n + 1),
            (_, n) => format!("{name} - Accent {n}"),
        };
        (*id, name)
    })
}

const ACCENTS: [ThemeColor; 7] = [
    ThemeColor::Dark1,
    ThemeColor::Accent1,
    ThemeColor::Accent2,
    ThemeColor::Accent3,
    ThemeColor::Accent4,
    ThemeColor::Accent5,
    ThemeColor::Accent6,
];

fn plain(color: ThemeColor) -> TableInk {
    TableInk {
        color: Color::Theme {
            color,
            tint: None,
            shade: None,
        },
        changes: Vec::new(),
        alpha: OPAQUE,
    }
}

fn tint(color: ThemeColor, v: i32) -> TableInk {
    TableInk {
        changes: vec![ColorChange::Tint(v)],
        ..plain(color)
    }
}

fn shade(color: ThemeColor, v: i32) -> TableInk {
    TableInk {
        changes: vec![ColorChange::Shade(v)],
        ..plain(color)
    }
}

fn see_through(color: ThemeColor, alpha: u32) -> TableInk {
    TableInk {
        alpha,
        ..plain(color)
    }
}

/// Points of a line, in one color.
fn line(points: i64, color: ThemeColor) -> Option<TableEdge> {
    Some(TableEdge::Line {
        width: points * 12_700,
        double: false,
        ink: plain(color),
    })
}

fn double(color: ThemeColor) -> Option<TableEdge> {
    Some(TableEdge::Line {
        width: 50_800,
        double: true,
        ink: plain(color),
    })
}

fn themed(number: u32, color: ThemeColor) -> Option<TableEdge> {
    Some(TableEdge::Theme(number, plain(color)))
}

impl TablePart {
    fn filled(ink: TableInk) -> TablePart {
        TablePart {
            fill: Some(Some(ink)),
            ..TablePart::default()
        }
    }

    fn bold() -> TablePart {
        TablePart {
            bold: Some(true),
            ..TablePart::default()
        }
    }

    fn text(self, color: ThemeColor) -> TablePart {
        TablePart {
            text: Some(plain(color)),
            ..self
        }
    }

    fn fill(self, ink: TableInk) -> TablePart {
        TablePart {
            fill: Some(Some(ink)),
            ..self
        }
    }

    fn empty(self) -> TablePart {
        TablePart {
            fill: Some(None),
            ..self
        }
    }

    fn top(self, top: Option<TableEdge>) -> TablePart {
        TablePart { top, ..self }
    }

    fn bottom(self, bottom: Option<TableEdge>) -> TablePart {
        TablePart { bottom, ..self }
    }

    fn left(self, left: Option<TableEdge>) -> TablePart {
        TablePart { left, ..self }
    }

    fn right(self, right: Option<TableEdge>) -> TablePart {
        TablePart { right, ..self }
    }

    fn sides(self, edge: Option<TableEdge>) -> TablePart {
        self.left(edge.clone()).right(edge)
    }

    fn ends(self, edge: Option<TableEdge>) -> TablePart {
        self.top(edge.clone()).bottom(edge)
    }

    fn around(self, edge: Option<TableEdge>) -> TablePart {
        self.sides(edge.clone()).ends(edge)
    }

    fn inside(self, h: Option<TableEdge>, v: Option<TableEdge>) -> TablePart {
        TablePart {
            inside_h: h,
            inside_v: v,
            ..self
        }
    }
}

fn style(family: Family, accent: usize) -> TableStyle {
    use TableArea as A;
    use ThemeColor::{Background1, Dark1, Light1, Text1};
    let own = ACCENTS.get(accent).copied().unwrap_or(Dark1);
    // Light tables draw in the color of the text.
    let ink = if accent == 0 { Text1 } else { own };
    let none = || Some(TableEdge::None);
    let part = TablePart::default;
    let mut s = TableStyle::default();
    let mut set = |all: Vec<(TableArea, TablePart)>| {
        for (area, part) in all {
            s.parts[area as usize] = part;
        }
    };
    let bands = |ink: TableInk| {
        vec![
            (A::Band1H, TablePart::filled(ink.clone())),
            (A::Band1V, TablePart::filled(ink)),
        ]
    };
    set(vec![
        (A::FirstColumn, TablePart::bold()),
        (A::LastColumn, TablePart::bold()),
        (A::FirstRow, TablePart::bold()),
        (A::LastRow, TablePart::bold()),
    ]);
    match family {
        NoGrid => set([A::FirstColumn, A::LastColumn, A::FirstRow, A::LastRow]
            .map(|a| (a, part()))
            .into_iter()
            .chain([(
                A::Whole,
                part()
                    .text(Text1)
                    .empty()
                    .around(none())
                    .inside(none(), none()),
            )])
            .collect()),
        Grid => set([A::FirstColumn, A::LastColumn, A::FirstRow, A::LastRow]
            .map(|a| (a, part()))
            .into_iter()
            .chain([(
                A::Whole,
                part()
                    .text(Text1)
                    .empty()
                    .around(line(1, Text1))
                    .inside(line(1, Text1), line(1, Text1)),
            )])
            .collect()),
        Themed1 => {
            let (one, two) = (themed(1, own), themed(2, own));
            let row = part().around(one.clone()).inside(one.clone(), none());
            set(vec![
                (
                    A::Whole,
                    part()
                        .text(Dark1)
                        .empty()
                        .around(one.clone())
                        .inside(one.clone(), one.clone()),
                ),
                (A::Band1H, TablePart::filled(see_through(own, 40_000))),
                (
                    A::Band1V,
                    TablePart::filled(see_through(own, 40_000)).ends(one.clone()),
                ),
                (
                    A::LastColumn,
                    TablePart {
                        bold: Some(true),
                        ..row.clone().left(two.clone())
                    },
                ),
                (
                    A::FirstColumn,
                    TablePart {
                        bold: Some(true),
                        ..row.right(two.clone())
                    },
                ),
                (
                    A::LastRow,
                    TablePart::bold()
                        .empty()
                        .sides(one.clone())
                        .ends(two)
                        .inside(none(), none()),
                ),
                (
                    A::FirstRow,
                    TablePart::bold()
                        .text(Light1)
                        .fill(plain(own))
                        .sides(one.clone())
                        .top(one)
                        .bottom(themed(2, Light1))
                        .inside(none(), none()),
                ),
            ]);
            s.back = Some((2, plain(own)));
        }
        Themed2 => {
            set(bands(see_through(Light1, 20_000)));
            set(vec![
                (
                    A::Whole,
                    part()
                        .text(Light1)
                        .empty()
                        .around(themed(1, own))
                        .inside(none(), none()),
                ),
                (A::LastColumn, TablePart::bold().left(themed(2, Light1))),
                (A::FirstColumn, TablePart::bold().right(themed(2, Light1))),
                (A::LastRow, TablePart::bold().empty().top(themed(2, Light1))),
                (A::BottomRight, part().left(none()).top(none())),
                (A::BottomLeft, part().right(none()).top(none())),
                (
                    A::FirstRow,
                    TablePart::bold().empty().bottom(themed(3, Light1)),
                ),
                (A::TopRight, part().bottom(none())),
            ]);
            s.back = Some((3, plain(own)));
        }
        Family::Light1 => {
            set(bands(see_through(ink, 20_000)));
            set(vec![
                (
                    A::Whole,
                    part()
                        .text(Text1)
                        .empty()
                        .sides(none())
                        .ends(line(1, ink))
                        .inside(none(), none()),
                ),
                (A::LastRow, TablePart::bold().empty().top(line(1, ink))),
                (A::FirstRow, TablePart::bold().empty().bottom(line(1, ink))),
            ]);
        }
        Light2 => {
            let one = themed(1, ink);
            set(vec![
                (
                    A::Whole,
                    part()
                        .text(Text1)
                        .empty()
                        .around(one.clone())
                        .inside(none(), none()),
                ),
                (A::Band1H, part().ends(one.clone())),
                (A::Band1V, part().sides(one.clone())),
                (A::Band2V, part().sides(one)),
                (A::LastRow, TablePart::bold().top(double(ink))),
                (
                    A::FirstRow,
                    TablePart::bold().text(Background1).fill(plain(ink)),
                ),
            ]);
        }
        Light3 => {
            let one = line(1, ink);
            set(bands(see_through(ink, 20_000)));
            set(vec![
                (
                    A::Whole,
                    part()
                        .text(Text1)
                        .empty()
                        .around(one.clone())
                        .inside(one.clone(), one),
                ),
                (A::LastRow, TablePart::bold().empty().top(double(ink))),
                (A::FirstRow, TablePart::bold().empty().bottom(line(2, ink))),
            ]);
        }
        Medium1 => {
            let one = line(1, own);
            set(bands(tint(own, 20_000)));
            set(vec![
                (
                    A::Whole,
                    part()
                        .text(Dark1)
                        .fill(plain(Light1))
                        .around(one.clone())
                        .inside(one, none()),
                ),
                (
                    A::LastRow,
                    TablePart::bold().fill(plain(Light1)).top(double(own)),
                ),
                (A::FirstRow, TablePart::bold().text(Light1).fill(plain(own))),
            ]);
        }
        Medium2 => {
            let one = line(1, Light1);
            let strong = || TablePart::bold().text(Light1).fill(plain(own));
            set(bands(tint(own, 40_000)));
            set(vec![
                (
                    A::Whole,
                    part()
                        .text(Dark1)
                        .fill(tint(own, 20_000))
                        .around(one.clone())
                        .inside(one.clone(), one),
                ),
                (A::LastColumn, strong()),
                (A::FirstColumn, strong()),
                (A::LastRow, strong().top(line(3, Light1))),
                (A::FirstRow, strong().bottom(line(3, Light1))),
            ]);
        }
        Medium3 => {
            let strong = || TablePart::bold().text(Light1).fill(plain(own));
            set(bands(tint(Dark1, 20_000)));
            set(vec![
                (
                    A::Whole,
                    part()
                        .text(Dark1)
                        .fill(plain(Light1))
                        .sides(none())
                        .ends(line(2, Dark1))
                        .inside(none(), none()),
                ),
                (A::LastColumn, strong()),
                (A::FirstColumn, strong()),
                (
                    A::LastRow,
                    TablePart::bold().fill(plain(Light1)).top(double(Dark1)),
                ),
                (A::BottomRight, TablePart::bold().text(Dark1)),
                (A::BottomLeft, TablePart::bold().text(Dark1)),
                (A::FirstRow, strong().bottom(line(2, Dark1))),
            ]);
        }
        Medium4 => {
            let one = line(1, own);
            set(bands(tint(own, 40_000)));
            set(vec![
                (
                    A::Whole,
                    part()
                        .text(Dark1)
                        .fill(tint(own, 20_000))
                        .around(one.clone())
                        .inside(one.clone(), one),
                ),
                (
                    A::LastRow,
                    TablePart::bold().fill(tint(own, 20_000)).top(line(2, own)),
                ),
                (A::FirstRow, TablePart::bold().fill(tint(own, 20_000))),
            ]);
        }
        DarkOne => {
            // The dark one is lighter in its rows, the others darker.
            let (whole, band, side, last) = match accent {
                0 => (
                    tint(own, 20_000),
                    tint(own, 40_000),
                    tint(own, 60_000),
                    tint(own, 60_000),
                ),
                _ => (
                    plain(own),
                    shade(own, 60_000),
                    shade(own, 60_000),
                    shade(own, 40_000),
                ),
            };
            let two = line(2, Light1);
            set(bands(band));
            set(vec![
                (
                    A::Whole,
                    part()
                        .text(Light1)
                        .fill(whole)
                        .around(none())
                        .inside(none(), none()),
                ),
                (
                    A::LastColumn,
                    TablePart::bold().fill(side.clone()).left(two.clone()),
                ),
                (
                    A::FirstColumn,
                    TablePart::bold().fill(side).right(two.clone()),
                ),
                (A::LastRow, TablePart::bold().fill(last).top(two.clone())),
                (A::BottomRight, part().left(none())),
                (A::BottomLeft, part().right(none())),
                (
                    A::FirstRow,
                    TablePart::bold().fill(plain(Dark1)).bottom(two),
                ),
                (A::TopRight, part().left(none())),
                (A::TopLeft, part().right(none())),
            ]);
        }
        DarkTwo => {
            set(bands(tint(own, 40_000)));
            // These have the color of the next accent in the row on top.
            let head = match accent {
                0 => own,
                n => ACCENTS.get(n + 1).copied().unwrap_or(own),
            };
            set(vec![
                (
                    A::Whole,
                    part()
                        .text(Dark1)
                        .fill(tint(own, 20_000))
                        .around(none())
                        .inside(none(), none()),
                ),
                (
                    A::LastRow,
                    TablePart::bold().fill(tint(own, 20_000)).top(double(Dark1)),
                ),
                (
                    A::FirstRow,
                    TablePart::bold().text(Light1).fill(plain(head)),
                ),
            ]);
        }
    }
    s
}

impl TableStyle {
    /// The style of the gallery with this id.
    pub fn built_in(id: &str) -> Option<TableStyle> {
        let (_, family, accent) = GALLERY.iter().find(|g| g.0.eq_ignore_ascii_case(id))?;
        Some(style(*family, *accent))
    }

    fn part(&self, area: TableArea) -> &TablePart {
        &self.parts[area as usize]
    }
}

/// The looks of the cells of one table by its style.
pub struct TableLooks<'a> {
    pres: &'a Presentation,
    slide: SlideId,
    style: std::borrow::Cow<'a, TableStyle>,
    rows: usize,
    columns: usize,
    on: [bool; 6],
}

const OPTIONS: [&str; 6] = [
    "firstRow", "lastRow", "firstCol", "lastCol", "bandRow", "bandCol",
];

/// A line with how much it counts against that of the cell beside it.
type Ranked = Option<(TableArea, Option<CellEdge>)>;

impl Presentation {
    pub fn table_looks<'a>(&'a self, slide: SlideId, table: &SlideTable) -> TableLooks<'a> {
        use std::borrow::Cow;
        let id = table.style.as_deref().unwrap_or_default();
        let own = self.table_styles.get(id).map(|s| Cow::Borrowed(&**s));
        let style = own.or_else(|| TableStyle::built_in(id).map(Cow::Owned));
        TableLooks {
            pres: self,
            slide,
            style: style.unwrap_or_default(),
            rows: table.rows.len(),
            columns: table.columns.len(),
            on: OPTIONS.map(|o| table.options.iter().any(|x| x == o)),
        }
    }
}

impl TableLooks<'_> {
    fn color(&self, ink: &TableInk) -> (u32, u32) {
        let rgb = self.pres.rgb(self.slide, &ink.color);
        let rgb = ink.changes.iter().fold(rgb, |c, change| change.of(c));
        (rgb, ink.alpha)
    }

    fn edge(&self, e: &TableEdge) -> Option<CellEdge> {
        match e {
            TableEdge::None => None,
            TableEdge::Line { width, double, ink } => Some(CellEdge {
                width: *width,
                double: *double,
                color: self.color(ink),
            }),
            TableEdge::Theme(n, ink) => {
                let lines = self.pres.colors(self.slide).map(|c| c.0.effects.lines);
                let own = lines.and_then(|l| l.get((*n as usize).checked_sub(1)?).copied());
                Some(CellEdge {
                    width: own.unwrap_or(9525),
                    double: false,
                    color: self.color(ink),
                })
            }
        }
    }

    /// The parts that cover a cell, the lowest first, each with the rows and
    /// the columns it goes over.
    fn areas(&self, r: usize, c: usize) -> impl Iterator<Item = (TableArea, [usize; 4])> {
        use TableArea as A;
        let (rows, columns) = (self.rows, self.columns);
        let [first_row, last_row, first_col, last_col, band_row, band_col] = self.on;
        let top = first_row && r == 0;
        let bottom = last_row && r + 1 == rows && !top;
        let left = first_col && c == 0;
        let right = last_col && c + 1 == columns && !left;
        let all = [0, rows, 0, columns];
        let row = [r, r + 1, 0, columns];
        let column = [0, rows, c, c + 1];
        let one = [r, r + 1, c, c + 1];
        // Rows and columns are counted between the special ones.
        let odd = |i: usize, first: bool| i.saturating_sub(usize::from(first)) % 2 == 1;
        let (down, across) = (odd(r, first_row), odd(c, first_col));
        let in_row = band_row && !top && !bottom;
        let in_column = band_col && !left && !right;
        [
            (A::Whole, true, all),
            (A::Band1H, in_row && !down, row),
            (A::Band2H, in_row && down, row),
            (A::Band1V, in_column && !across, column),
            (A::Band2V, in_column && across, column),
            (A::LastColumn, right, column),
            (A::FirstColumn, left, column),
            (A::LastRow, bottom, row),
            (A::FirstRow, top, row),
            (A::BottomRight, bottom && right, one),
            (A::BottomLeft, bottom && left, one),
            (A::TopRight, top && right, one),
            (A::TopLeft, top && left, one),
        ]
        .into_iter()
        .filter_map(|(area, on, range)| on.then_some((area, range)))
    }

    /// Letters and fill of a cell.
    pub fn cell(&self, r: usize, c: usize) -> CellLook {
        let mut look = CellLook::default();
        for (area, _) in self.areas(r, c) {
            let part = self.style.part(area);
            look.bold = part.bold.unwrap_or(look.bold);
            look.italic = part.italic.unwrap_or(look.italic);
            if let Some(ink) = &part.text {
                look.text = Some(self.color(ink).0);
            }
            if let Some(fill) = &part.fill {
                look.fill = fill.as_ref().map(|ink| self.color(ink));
            }
        }
        let side = |e: Ranked| e.and_then(|e| e.1);
        look.top = side(self.side(r, c, 0));
        look.bottom = side(self.side(r, c, 1));
        look.left = side(self.side(r, c, 2));
        look.right = side(self.side(r, c, 3));
        look
    }

    /// The line on one side of a cell: top, bottom, left, right.
    fn side(&self, r: usize, c: usize, which: usize) -> Ranked {
        let mut out = None;
        for (area, [r0, r1, c0, c1]) in self.areas(r, c) {
            let part = self.style.part(area);
            let edge = match which {
                0 if r == r0 => &part.top,
                1 if r + 1 == r1 => &part.bottom,
                2 if c == c0 => &part.left,
                3 if c + 1 == c1 => &part.right,
                0 | 1 => &part.inside_h,
                _ => &part.inside_v,
            };
            if let Some(e) = edge {
                out = Some((area, self.edge(e)));
            }
        }
        out
    }

    /// The line above row `r` at a column, or below the last row.
    pub fn line_above(&self, r: usize, c: usize) -> Option<CellEdge> {
        let above = r.checked_sub(1).and_then(|r| self.side(r, c, 1));
        let below = (r < self.rows).then(|| self.side(r, c, 0)).flatten();
        strongest(above, below)
    }

    /// The line left of column `c` in a row, or right of the last column.
    pub fn line_before(&self, r: usize, c: usize) -> Option<CellEdge> {
        let before = c.checked_sub(1).and_then(|c| self.side(r, c, 3));
        let after = (c < self.columns).then(|| self.side(r, c, 2)).flatten();
        strongest(before, after)
    }

    /// What is behind all cells.
    pub fn back(&self) -> Option<Fill> {
        let (_, ink) = self.style.back.as_ref()?;
        Some(Fill::Solid(Color::Rgb(self.color(ink).0)))
    }

    /// The same when it is a gradient.
    pub fn back_detail(&self) -> Option<FillDetail> {
        let (n, ink) = self.style.back.as_ref()?;
        let theme = self.pres.colors(self.slide)?.0;
        let fill = theme.effects.fills.get((*n as usize).checked_sub(1)?)?;
        fill.detail(self.color(ink).0)
    }
}

fn strongest(a: Ranked, b: Ranked) -> Option<CellEdge> {
    match (a, b) {
        (Some(a), Some(b)) => match a.0 > b.0 {
            true => a.1,
            false => b.1,
        },
        (a, b) => a.or(b)?.1,
    }
}

#[cfg(test)]
#[path = "table_look_tests.rs"]
mod tests;
