//! Times of whole frames on 100,000 cells: opens a window, scrolls, types,
//! prints and ends. With `rules`, the cells have conditional formatting.

use std::time::Instant;

use ed_grid::{Book, Rect, SheetView};
use ed_model::sheet::{Cell, CellRef, CellValue, Look, Relation, Rule, RuleKind, Stop, Workbook};
use gpui::{
    App, AppContext, Bounds, Entity, Focusable, Window, WindowBounds, WindowOptions, point, px,
    size,
};

const ROWS: u32 = 10_000;

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn large(rules: bool) -> Book {
    let mut wb: Workbook = Book::new().workbook().clone();
    let s = &mut wb.sheets[0];
    for row in 0..ROWS {
        for col in 0..10 {
            let n = (row * 7919 + col * 31) % 10_007;
            let mut cell = Cell::default();
            match col {
                0 => cell.value = CellValue::Text(format!("Item {n}")),
                9 => cell.formula = Some(format!("SUM(B{0}:I{0})", row + 1)),
                _ => cell.value = CellValue::Number(f64::from(n)),
            }
            s.cells.insert(at(row, col), cell);
        }
    }
    if rules {
        let rule = |col, kind| Rule {
            ranges: vec![Rect::spanning(at(0, col), at(ROWS - 1, col)).into()],
            kind,
            look: Look {
                fill_color: Some(0xffc7ce),
                ..Look::default()
            },
            stop: false,
        };
        let over = |a: &str| RuleKind::Compare {
            op: Relation::Greater,
            a: a.into(),
            b: None,
        };
        s.rules = vec![
            rule(0, RuleKind::Duplicate),
            rule(1, over("5000")),
            rule(2, over("AVERAGE($C$1:$C$10000)")),
            rule(3, RuleKind::Formula("COUNTIF($D$1:$D$10000,D1)>1".into())),
            rule(
                4,
                RuleKind::Scale(vec![(Stop::Min, 0xf8696b), (Stop::Max, 0x63be7b)]),
            ),
            rule(
                5,
                RuleKind::Bar {
                    min: Stop::Auto,
                    max: Stop::Auto,
                    color: 0x638ec6,
                    show_value: true,
                },
            ),
            rule(
                6,
                RuleKind::Top {
                    count: 10,
                    percent: true,
                    bottom: false,
                },
            ),
        ];
    }
    Book::from_workbook(wb)
}

fn report(name: &str, mut ms: Vec<f64>) {
    ms.sort_by(f64::total_cmp);
    println!(
        "{name:<28} median {:>7.2} ms   worst {:>7.2} ms",
        ms[ms.len() / 2],
        ms[ms.len() - 1]
    );
}

fn measure(sheet: &Entity<SheetView>, window: &mut Window, cx: &mut App) {
    let mut times = |name: &str, n: usize, step: &dyn Fn(usize, &mut Window, &mut App)| {
        let one = |i| {
            let start = Instant::now();
            step(i, window, cx);
            window.draw(cx).clear(cx);
            start.elapsed().as_secs_f64() * 1000.0
        };
        report(name, (0..n).map(one).collect());
    };
    times("first frame", 1, &|_, _, _| {});
    times("the same frame", 50, &|_, _, cx| {
        sheet.update(cx, |_, cx| cx.notify())
    });
    times("scroll, 3 rows", 200, &|_, _, cx| {
        sheet.update(cx, |v, cx| v.scroll(point(px(0.), px(-60.)), false, cx))
    });
    times("scroll, a screen", 100, &|_, _, cx| {
        sheet.update(cx, |v, cx| v.scroll(point(px(0.), px(-800.)), false, cx))
    });
    times("type a cell", 50, &|i, _, cx| {
        sheet.update(cx, |v, cx| {
            v.select(Rect::cell(at(3000 + i as u32, 4)), cx);
            v.start_editing(Some("77"), cx);
            v.commit_edit(cx);
        })
    });
}

fn main() {
    let rules = std::env::args().any(|a| a == "rules");
    gpui_platform::application().run(move |cx: &mut App| {
        ed_grid::bind_keys(cx);
        let bounds = Bounds::centered(None, size(px(1600.), px(900.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        };
        let mut sheet = None;
        let window = cx.open_window(options, |window, cx| {
            let view = cx.new(|cx| SheetView::new(large(rules), cx));
            window.focus(&view.focus_handle(cx), cx);
            sheet = Some(view.clone());
            view
        });
        if let (Ok(window), Some(sheet)) = (window, sheet) {
            cx.defer(move |cx| {
                let any: gpui::AnyWindowHandle = window.into();
                let _ = any.update(cx, |_, window, cx| measure(&sheet, window, cx));
                cx.quit();
            });
        }
    });
}
