//! Reads and draws charts.
//!
//! [`read`] turns a chart part (`xl/charts/chart1.xml`, `ppt/charts/...`,
//! `word/charts/...`) into a [`Chart`]. [`Chart::references`] lists the cells
//! it uses and [`Chart::set_data`] puts live values in place of the stored
//! ones. [`write`] makes a part and [`update`] changes one. [`draw`] lays the chart out as a display list and says where each
//! point ended up.

mod apart;
mod axes;
mod cache;
mod change;
mod color;
mod draw;
mod extras;
mod format;
mod ink;
mod kinds;
mod model;
mod read;
mod round;
mod scale;
mod space;
mod special;
mod special_draw;
mod stack;
mod trend;
mod write;
mod xml;

pub use cache::Cache;
pub use change::{COLORS, Part, STYLES, TREND_LINES, color_of};
pub use color::{BaseColor, ChartColor, ColorMod, Theme, ThemeSlot, default_color};
pub use draw::{Drawing, Mark, Options, Place, draw};
pub use ed_render::Color;
pub use format::format_number;
pub use kinds::{Column, KINDS, Kind, Look, SHEET_KINDS, Stacking, Table};
pub use model::*;
pub use read::read;
pub use special::{BinRule, Bins, Boxes, Heads, Special, SpecialKind};
pub use write::{update, write};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the chart is not valid XML: {0}")]
    Xml(String),
    #[error("the chart's text encoding is not supported or damaged")]
    Encoding,
    #[error("the chart is too large or too deeply nested")]
    TooLarge,
    #[error("this part is not a chart")]
    NotAChart,
}

#[cfg(test)]
mod draw_tests;
#[cfg(test)]
mod kinds_tests;
#[cfg(test)]
mod read_tests;
#[cfg(test)]
mod special_tests;
#[cfg(test)]
mod write_tests;
