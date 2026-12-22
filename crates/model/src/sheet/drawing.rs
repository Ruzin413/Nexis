//! Charts and pictures that float over the cells of a sheet.

use std::sync::Arc;

use super::CellRef;

/// English metric units per point, the measure of the file format.
pub const EMU_PER_POINT: f64 = 12_700.0;

#[derive(Clone, Debug, PartialEq)]
pub struct SheetDrawing {
    pub name: String,
    pub anchor: Anchor,
    pub kind: DrawingKind,
    /// Its place among the drawings of the file the sheet was read from;
    /// `None` for a new one.
    pub source: Option<u32>,
}

/// A point in a cell; `dx` and `dy` are in EMU from its top left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Corner {
    pub cell: CellRef,
    pub dx: i64,
    pub dy: i64,
}

/// Where a drawing is. Lengths are in EMU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    /// Follows both corners' cells: grows with the rows in between. Unless
    /// `sized`, it only moves with the first one.
    Cells {
        from: Corner,
        to: Corner,
        sized: bool,
    },
    /// Moves with its cell and keeps its size.
    Cell {
        from: Corner,
        width: i64,
        height: i64,
    },
    /// Stays in place.
    Sheet {
        x: i64,
        y: i64,
        width: i64,
        height: i64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum DrawingKind {
    Chart(ChartPart),
    /// The file of a picture, such as a PNG.
    Picture(Arc<[u8]>),
    /// Kept in the file and not drawn.
    Other,
}

/// A chart as its part in the file states it.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartPart {
    pub xml: Arc<str>,
    /// The cells it uses, in the order of the formulas in `xml`. They win
    /// over the ones there.
    pub refs: Vec<String>,
}
