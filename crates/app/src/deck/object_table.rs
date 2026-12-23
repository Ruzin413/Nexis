//! The tabs of a table: its style, borders and cells.

use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use ed_model::doc::{Color, Emu};
use ed_model::slides::{Fill, Outline, SlideCell, SlideId, SlideRow, SlideTable, table_styles};
use ed_slides::CellSides;
use ed_ui::actions::{
    SLIDE_TABLE_PARTS, SlideCellLines as L, SlideTableCommand as T, SlideTableLook, SlideTablePick,
    SlideTableState,
};
use ed_ui::colors::Paint;
use ed_ui::dialog::{Dialog, Input, Row};
use gpui::{Context, Window};

use super::{EMU_PER_POINT, SlidesView};
use crate::view::doc_color;

/// The pen that draws borders.
#[derive(Clone, Debug)]
pub(super) struct Pen {
    color: Color,
    /// Points.
    width: f32,
    dash: &'static str,
}

impl Default for Pen {
    fn default() -> Self {
        Pen {
            color: Color::Rgb(0),
            width: 1.0,
            dash: "solid",
        }
    }
}

type Looks = Rc<Vec<SlideTableLook>>;

/// The small tables of the gallery, drawn again only when the colors of the
/// slide or the parts of the style change.
#[derive(Default)]
pub(super) struct Gallery(RefCell<Option<(u64, Looks)>>);

fn emu(points: f64) -> Emu {
    (points * f64::from(EMU_PER_POINT)).round() as Emu
}

fn points(v: Emu) -> f64 {
    v as f64 / f64::from(EMU_PER_POINT)
}

/// `color` on white, as far as one can see through it.
fn on_white((rgb, alpha): (u32, u32)) -> u32 {
    [16, 8, 0].into_iter().fold(0, |out, at| {
        let v = (rgb >> at) & 0xFF;
        let mixed = 255 - (255 - v) * alpha.min(100_000) / 100_000;
        out | mixed << at
    })
}

impl SlidesView {
    fn table_looks(&self, slide: SlideId, options: &[String]) -> Looks {
        let pres = self.editor.presentation();
        let mut h = DefaultHasher::new();
        options.hash(&mut h);
        pres.colors(slide).hash(&mut h);
        let key = h.finish();
        let mut kept = self.table_gallery.0.borrow_mut();
        if let Some((_, looks)) = kept.as_ref().filter(|k| k.0 == key) {
            return looks.clone();
        }
        let row = SlideRow {
            height: 0,
            cells: vec![SlideCell::new(""); 4],
        };
        let mut table = SlideTable {
            columns: vec![0; 4],
            rows: vec![row; 5],
            style: None,
            options: options.to_vec(),
        };
        let looks = table_styles().map(|(id, name)| {
            table.style = Some(id.to_string());
            let looks = pres.table_looks(slide, &table);
            let line = |e: Option<ed_model::slides::CellEdge>| e.map(|e| on_white(e.color));
            let cell = |r, c| looks.cell(r, c);
            SlideTableLook {
                id,
                name,
                back: looks.back().and_then(|f| match f {
                    Fill::Solid(c) => Some(pres.rgb(slide, &c)),
                    _ => None,
                }),
                fills: std::array::from_fn(|r| {
                    std::array::from_fn(|c| cell(r, c).fill.map(on_white))
                }),
                words: std::array::from_fn(|r| {
                    std::array::from_fn(|c| cell(r, c).text.unwrap_or(0))
                }),
                across: std::array::from_fn(|r| {
                    std::array::from_fn(|c| line(looks.line_above(r, c)))
                }),
                down: std::array::from_fn(|r| {
                    std::array::from_fn(|c| line(looks.line_before(r, c)))
                }),
            }
        });
        let looks: Looks = Rc::new(looks.collect());
        *kept = Some((key, looks.clone()));
        looks
    }

    pub(super) fn table_state(&self) -> SlideTableState {
        let (Some(slide), Some(s)) = (self.editor.current_slide(), self.editor.table_state())
        else {
            return SlideTableState::default();
        };
        let pen = &self.table_pen;
        SlideTableState {
            looks: self.table_looks(slide, &s.options),
            parts: SLIDE_TABLE_PARTS.map(|(part, _)| s.options.iter().any(|o| o == part)),
            style: s.style,
            fill: s.fill,
            row_height: points(s.row_height),
            column_width: points(s.column_width),
            can_merge: s.can_merge,
            can_split: s.can_split,
            pen_color: self.editor.presentation().rgb(slide, &pen.color),
            pen_width: pen.width,
            pen_dash: pen.dash,
        }
    }

    pub(super) fn table_command(
        &mut self,
        command: T,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let e = &mut self.editor;
        let r = match command {
            T::Style(id) => e.set_table_style(id),
            T::Part(i) => match SLIDE_TABLE_PARTS.get(i) {
                Some((part, _)) => e.toggle_table_option(part),
                None => Ok(()),
            },
            T::Fill(paint) => e.set_cell_fill(doc_color(paint)),
            T::Borders(side) => {
                let pen = Outline {
                    width: Some(emu(f64::from(self.table_pen.width))),
                    fill: Some(Fill::Solid(self.table_pen.color.clone())),
                    dash: Some(self.table_pen.dash.to_string()),
                    ends: Default::default(),
                    alpha: None,
                };
                let (sides, line) = match side {
                    L::None => (CellSides::All, None),
                    L::All => (CellSides::All, Some(pen)),
                    L::Outside => (CellSides::Outside, Some(pen)),
                    L::Inside => (CellSides::Inside, Some(pen)),
                    L::Top => (CellSides::Top, Some(pen)),
                    L::Bottom => (CellSides::Bottom, Some(pen)),
                    L::Left => (CellSides::Left, Some(pen)),
                    L::Right => (CellSides::Right, Some(pen)),
                    L::InsideAcross => (CellSides::InsideAcross, Some(pen)),
                    L::InsideDown => (CellSides::InsideDown, Some(pen)),
                };
                e.set_cell_lines(sides, line)
            }
            T::PenColor(paint) => {
                self.table_pen.color = match paint {
                    Paint::Clear => Color::Rgb(0),
                    paint => doc_color(paint).unwrap_or(Color::Rgb(0)),
                };
                Ok(())
            }
            T::PenWidth(w) => {
                self.table_pen.width = w;
                Ok(())
            }
            T::PenDash(dash) => {
                self.table_pen.dash = dash;
                Ok(())
            }
            T::ClearCells => e.clear_cells(),
            T::Merge => e.merge_cells(),
            T::AskSplit => return self.ask_split(window, cx),
            T::RowHeight(v) => e.set_row_height(emu(v)),
            T::ColumnWidth(v) => e.set_column_width(emu(v)),
            T::EvenRows => e.even_cells(true),
            T::EvenColumns => e.even_cells(false),
            T::Margins(across, down) => e.set_cell_margins(emu(across), emu(down)),
            T::Select(what) => {
                e.select_table_part(
                    what != SlideTablePick::Columns,
                    what != SlideTablePick::Rows,
                );
                Ok(())
            }
        };
        self.report(r, window, cx);
    }

    fn ask_split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        let most = ed_slides::table::MAX_SIDE as f64;
        let number = |id, value| Input::number(id, value).range(1.0, most).step(1.0);
        Dialog::new("Split Cells")
            .rows([
                Row::new("Number of columns", number("columns", 2.0)),
                Row::new("Number of rows", number("rows", 1.0)),
            ])
            .on_ok(move |form, window, cx| {
                let (Some(columns), Some(rows)) = (form.number("columns"), form.number("rows"))
                else {
                    return Err("Give a number of columns and of rows.".into());
                };
                view.update(cx, |v, cx| {
                    let (rows, columns) = (rows.round() as usize, columns.round() as usize);
                    let r = v.editor.split_cell(rows, columns);
                    v.report(r, window, cx);
                });
                Ok(())
            })
            .open(window, cx);
    }
}
