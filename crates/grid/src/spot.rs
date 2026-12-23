//! Which sheet was open, what was selected and how far each sheet was
//! scrolled: kept in the file, but no change of the workbook.

use ed_model::sheet::{CellRange, CellRef, Spot};

use crate::book::Book;
use crate::nav::{Rect, Selection};
use crate::view::{Place, SheetView};

fn area(r: &Rect) -> CellRange {
    CellRange {
        top: r.top,
        left: r.left,
        bottom: r.bottom,
        right: r.right,
    }
}

fn rect(a: &CellRange) -> Rect {
    Rect {
        top: a.top,
        left: a.left,
        bottom: a.bottom,
        right: a.right,
    }
}

/// The selection that `spot` keeps, without areas apart from it.
fn selection(book: &Book, sheet: usize, spot: &Spot) -> Selection {
    let at = spot.active;
    let Some(a) = spot.areas.first().map(rect) else {
        return Selection::at(at);
    };
    if book.merge_at(sheet, at) == Some(a) {
        return Selection::at(at);
    }
    let ends = |from: u32, to: u32, v: u32| match v {
        v if v == from => Some((from, to)),
        v if v == to => Some((to, from)),
        _ => None,
    };
    let rows = ends(a.top, a.bottom, at.row);
    let cols = ends(a.left, a.right, at.col);
    // Shift moves the corner that is not the active cell.
    let ((top, bottom), (left, right)) = match (rows, cols) {
        (Some(rows), Some(cols)) => (rows, cols),
        _ => ((a.top, a.bottom), (a.left, a.right)),
    };
    Selection {
        active: at,
        anchor: CellRef {
            row: top,
            col: left,
        },
        corner: CellRef {
            row: bottom,
            col: right,
        },
    }
}

/// Where the view begins in a sheet that was not shown yet.
fn place(book: &Book, sheet: usize) -> Place {
    let Some(s) = book.sheet(sheet) else {
        return Place::default();
    };
    let mut start = s.spot.corner;
    if let Some(split) = s.screen.split {
        // Along a bar both parts show the same; across it they find their
        // places themselves.
        start = split.first;
    }
    Place {
        sel: selection(book, sheet, &s.spot),
        more: s.spot.areas.iter().skip(1).map(rect).collect(),
        top: start.row,
        left: start.col,
        ..Place::default()
    }
}

fn same(a: &Place, b: &Place) -> bool {
    let all = |p: &Place| (p.sel, p.top, p.left, p.parts.starts(p.top, p.left));
    all(a) == all(b) && a.more == b.more
}

impl Book {
    /// The sheet to open and the places in all sheets.
    fn recalled(&self) -> (usize, Vec<Place>) {
        let open = self.shown_sheet(self.open_spot());
        let places = (0..self.sheet_count()).map(|i| place(self, i));
        (open, places.collect())
    }

    fn open_spot(&self) -> usize {
        let mut sheets = self.workbook().sheets.iter();
        sheets.position(|s| s.spot.open).unwrap_or(0)
    }

    /// Writes down that `open` shows and where each sheet is. No change to
    /// undo or to save.
    fn keep_spots(&mut self, open: usize, places: &[Place]) {
        let before = self.shown_sheet(self.open_spot());
        for i in 0..self.sheet_count() {
            let here = i == open;
            let now = places.get(i).cloned().unwrap_or_default();
            let was = place(self, i);
            let main = self.with_merges(i, now.sel.rect());
            let mut areas = Vec::new();
            if !main.is_cell() || !now.more.is_empty() {
                areas.push(area(&main));
            }
            areas.extend(now.more.iter().map(area));
            let Some((spot, split)) = self.spot_mut(i) else {
                continue;
            };
            spot.open = here;
            if before != open {
                spot.selected = here;
            }
            if !same(&now, &was) || (here && spot.areas != areas) {
                spot.active = now.sel.active;
                spot.areas = areas;
                spot.corner = CellRef {
                    row: now.top,
                    col: now.left,
                };
            }
            let starts = now.parts.starts(now.top, now.left);
            if let (Some(split), Some((first, rest))) = (split, starts) {
                (split.first, split.rest) = (first, rest);
            }
        }
    }
}

impl SheetView {
    /// Goes where the user was when the workbook was saved.
    pub(crate) fn recall(&mut self) {
        (self.sheet, self.places) = self.book.recalled();
        self.load_place();
    }

    /// Puts where the user is into the workbook, before it is saved.
    pub fn remember(&mut self) {
        self.save_place();
        self.book.keep_spots(self.sheet, &self.places);
    }
}

#[cfg(test)]
mod tests {
    use ed_model::sheet::{Sheet, Split, Workbook};

    use super::*;
    use crate::split::Parts;

    fn at(row: u32, col: u32) -> CellRef {
        CellRef { row, col }
    }

    fn range(top: u32, left: u32, bottom: u32, right: u32) -> CellRange {
        CellRange {
            top,
            left,
            bottom,
            right,
        }
    }

    fn book() -> Book {
        let mut second = Sheet {
            name: "दुई".into(),
            merges: vec![range(4, 0, 4, 2)],
            ..Sheet::default()
        };
        second.spot = Spot {
            active: at(9, 3),
            areas: vec![range(5, 1, 9, 3), range(20, 0, 21, 0)],
            corner: at(3, 1),
            open: true,
            selected: true,
        };
        let first = Sheet {
            name: "One".into(),
            ..Sheet::default()
        };
        Book::from_workbook(Workbook {
            sheets: vec![first, second],
            ..Workbook::default()
        })
    }

    #[test]
    fn a_workbook_opens_where_it_was() {
        let mut book = book();
        let (open, mut places) = book.recalled();
        assert_eq!((open, places[1].top, places[1].left), (1, 3, 1));
        let sel = places[1].sel;
        assert_eq!(sel.active, at(9, 3));
        assert_eq!((sel.anchor, sel.corner), (at(9, 3), at(5, 1)));
        assert_eq!(places[1].more, [rect(&range(20, 0, 21, 0))]);

        // Nobody moved: the same goes back.
        let was = book.workbook().clone();
        book.keep_spots(open, &places);
        assert_eq!(*book.workbook(), was);

        // A merged cell, and another sheet.
        places[1].sel = Selection::at(at(4, 0));
        places[1].more.clear();
        places[1].top = 0;
        places[0].sel = Selection::at(at(7, 7));
        places[0].left = 2;
        book.keep_spots(0, &places);
        assert!(!book.is_modified());
        let sheets = &book.workbook().sheets;
        let merged = Spot {
            active: at(4, 0),
            areas: vec![range(4, 0, 4, 2)],
            corner: at(0, 1),
            open: false,
            selected: false,
        };
        assert_eq!(sheets[1].spot, merged);
        let first = Spot {
            active: at(7, 7),
            areas: Vec::new(),
            corner: at(0, 2),
            open: true,
            selected: true,
        };
        assert_eq!(sheets[0].spot, first);
        let (open, mut places) = book.recalled();
        assert_eq!(open, 0);
        assert_eq!(places[0].sel, Selection::at(at(7, 7)));
        assert_eq!(places[1].sel, Selection::at(at(4, 0)));

        // Several areas stay in a sheet that is not the open one.
        places[1].sel = Selection::at(at(0, 3));
        places[1].more = vec![rect(&range(2, 0, 3, 1))];
        book.keep_spots(0, &places);
        let spot = &book.workbook().sheets[1].spot;
        assert_eq!(spot.areas, [range(0, 3, 0, 3), range(2, 0, 3, 1)]);
        assert_eq!(book.recalled().1[1].more, places[1].more);
        assert!(!book.is_modified());
    }

    #[test]
    fn the_parts_of_a_split_window_come_back() {
        let mut wb = book().workbook().clone();
        wb.sheets[1].screen.split = Some(Split {
            x: 0,
            y: 3000,
            first: at(2, 4),
            rest: at(50, 4),
        });
        let mut book = Book::from_workbook(wb);
        let (open, mut places) = book.recalled();
        assert_eq!(places[1].left, 4);
        places[1].top = 80;
        places[1].parts = Parts::between_rows(6);
        book.keep_spots(open, &places);
        let split = book.workbook().sheets[1].screen.split.unwrap();
        assert_eq!((split.first, split.rest), (at(6, 4), at(80, 4)));
        assert!(!book.is_modified());
    }
}
