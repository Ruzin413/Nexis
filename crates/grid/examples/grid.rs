//! The sheet view on its own with a small budget:
//! `cargo run -p ed-grid --example grid`

#![windows_subsystem = "windows"]

use ed_grid::nav::Rect;
use ed_grid::{Book, SheetEvent, SheetView};
use ed_model::sheet::CellRef;
use gpui::{
    App, Bounds, Context, Entity, Focusable, TitlebarOptions, Window, WindowBounds, WindowOptions,
    div, prelude::*, px, rgb, size,
};

fn at(name: &str) -> CellRef {
    let letters: String = name.chars().take_while(char::is_ascii_alphabetic).collect();
    let row: u32 = name[letters.len()..].parse().unwrap_or(1);
    CellRef {
        row: row.saturating_sub(1),
        col: ed_formula::parse_column(&letters).unwrap_or(0),
    }
}

fn sample() -> Book {
    let mut b = Book::new();
    let mut put = |cell: &str, text: &str| {
        let _ = b.enter(0, at(cell), text);
    };
    put("A1", "Household budget");
    put("A2", "मासिक बजेट (Monthly budget)");
    for (cell, text) in [
        ("A4", "Item"),
        ("B4", "Jan"),
        ("C4", "Feb"),
        ("D4", "Mar"),
        ("E4", "Total"),
        ("F4", "Share"),
    ] {
        put(cell, text);
    }
    let rows = [
        ("Rent", "1200", "1200", "1200"),
        ("Groceries", "350.5", "410", "389.25"),
        ("Transport", "120", "95", "130"),
        ("Utilities", "180", "165", "172"),
        ("Internet", "45", "45", "45"),
        ("Savings", "400", "400", "450"),
    ];
    for (i, (item, jan, feb, mar)) in rows.iter().enumerate() {
        let r = i + 5;
        put(&format!("A{r}"), item);
        put(&format!("B{r}"), jan);
        put(&format!("C{r}"), feb);
        put(&format!("D{r}"), mar);
        put(&format!("E{r}"), &format!("=SUM(B{r}:D{r})"));
        put(&format!("F{r}"), &format!("=E{r}/$E$11"));
    }
    put("A11", "Total");
    for col in ["B", "C", "D", "E"] {
        put(&format!("{col}11"), &format!("=SUM({col}5:{col}10)"));
    }
    put("F11", "=SUM(F5:F10)");
    put("A13", "Average month");
    put("B13", "=AVERAGE(E5:E10)/3");
    put("A14", "Largest item");
    put("B14", "=INDEX(A5:A10,MATCH(MAX(E5:E10),E5:E10,0))");
    put("A15", "Updated");
    put("B15", "12/16/2026");
    put("A16", "Over 1,000?");
    put("B16", "=E11>1000");
    put(
        "A18",
        "A note that is long enough to run across the empty cells beside it.",
    );
    let _ = b.format_range(0, Rect::spanning(at("B5"), at("E11")), "Format", |s| {
        s.number_format = "#,##0.00".into()
    });
    let _ = b.format_range(0, Rect::spanning(at("F5"), at("F11")), "Format", |s| {
        s.number_format = "0.0%".into()
    });
    let _ = b.format_range(0, Rect::spanning(at("A4"), at("F4")), "Bold", |s| {
        s.bold = true;
        s.fill_color = Some(0xe2efda);
    });
    let _ = b.format_range(0, Rect::spanning(at("A11"), at("F11")), "Bold", |s| {
        s.bold = true
    });
    let _ = b.format_range(0, Rect::cell(at("A1")), "Bold", |s| {
        s.bold = true;
        s.font_color = Some(0x107c41);
    });
    let _ = b.set_col_width(0, 0, Some(16.0));
    // Start with an empty history, as if the file had just been opened.
    Book::from_workbook(b.workbook().clone())
}

struct Demo {
    sheet: Entity<SheetView>,
}

impl Render for Demo {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let info = self.sheet.read(cx).selection_info();
        let s = &info.stats;
        let mut status = String::from(if info.editing { "Edit" } else { "Ready" });
        if s.numbers > 0 && info.rect.rows() * info.rect.cols() > 1 {
            let avg = s.average.unwrap_or(0.0);
            status = format!(
                "{status}      Average: {}   Count: {}   Sum: {}",
                ed_grid::format::general_number(avg, 11).unwrap_or_default(),
                s.count,
                ed_grid::format::general_number(s.sum, 11).unwrap_or_default()
            );
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .font_family("Segoe UI")
            .text_size(px(12.))
            .child(div().flex_1().min_h_0().child(self.sheet.clone()))
            .child(
                div()
                    .flex_none()
                    .h(px(24.))
                    .px_3()
                    .flex()
                    .items_center()
                    .bg(rgb(0xf5f5f5))
                    .border_t_1()
                    .border_color(rgb(0xd4d4d4))
                    .text_color(rgb(0x6b6b6b))
                    .child(status),
            )
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        ed_grid::bind_keys(cx);
        let bounds = Bounds::centered(None, size(px(1100.), px(700.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Sheet (grid example)".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let demo = std::env::args().nth(1).unwrap_or_default();
        cx.open_window(options, move |window, cx| {
            let sheet = cx.new(|cx| SheetView::new(sample(), cx));
            window.focus(&sheet.focus_handle(cx), cx);
            // Optional starting states, for looking at the view without input.
            let states = demo.split(',').map(str::to_owned);
            for state in states {
                sheet.update(cx, |v, cx| match state.as_str() {
                    "select" => v.select(Rect::spanning(at("B5"), at("D10")), cx),
                    "edit" => {
                        v.select(Rect::cell(at("A20")), cx);
                        v.start_editing(Some("नमस्ते संसार, हिन्दी"), cx);
                    }
                    "error" => {
                        v.select(Rect::cell(at("C13")), cx);
                        v.start_editing(Some("=B13*(1+"), cx);
                        v.commit_edit(cx);
                    }
                    "far" => v.select(Rect::spanning(at("XFB1048570"), at("XFD1048576")), cx),
                    "tab" => v.rename_sheet(0, cx),
                    "days" => v.update_book(cx, |b| {
                        let days = [
                            "Day",
                            "12/22/2026",
                            "12/3/2026",
                            "11/30/2026",
                            "1/5/2025",
                            "12/22/2026",
                            "11/2/2026",
                        ];
                        for (i, day) in days.iter().enumerate() {
                            let _ = b.enter(0, at(&format!("G{}", i + 4)), day);
                        }
                    }),
                    "rules" => {
                        v.select(Rect::spanning(at("B5"), at("B10")), cx);
                        v.add_bars(0x638ec6, cx);
                        v.select(Rect::spanning(at("C5"), at("C10")), cx);
                        v.add_icons("3TrafficLights1", cx);
                        v.select(Rect::spanning(at("D5"), at("D10")), cx);
                        v.add_scale(&[0xf8696b, 0xffeb84, 0x63be7b], cx);
                    }
                    "manage" => v.open_rules(cx),
                    "spill" => {
                        v.update_book(cx, |b| {
                            let _ = b.enter(0, at("H4"), "=SORT(A5:A10)");
                        });
                        v.select(Rect::cell(at("H6")), cx);
                    }
                    "list" => {
                        v.update_book(cx, |b| {
                            let v = ed_model::sheet::Validation {
                                kind: ed_model::sheet::Allowed::List("$A$5:$A$10".into()),
                                dropdown: true,
                                checks: true,
                                prompt: Some(ed_model::sheet::Message {
                                    title: "Item".into(),
                                    text: "Choose one from the table".into(),
                                }),
                                ..Default::default()
                            };
                            let _ = b.set_validation(0, Rect::cell(at("H5")), Some(v));
                        });
                        v.select(Rect::cell(at("H5")), cx);
                    }
                    "note" => v.update_book(cx, |b| {
                        let _ = b.set_note(0, at("B6"), "Dashain shopping\nदशैँको किनमेल", "Sita");
                    }),
                    "validate" => v.open_validation(cx),
                    "names" => v.open_name(cx),
                    "table" => v.select(Rect::cell(at("A5")), cx),
                    "filter" => v.toggle_filter(cx),
                    "sort" => v.open_sort(cx),
                    "find" => v.open_find(false, cx),
                    "replace" => v.open_find(true, cx),
                    _ => {}
                })
            }
            cx.new(|cx| {
                cx.subscribe(&sheet, |_, _, _: &SheetEvent, cx| cx.notify())
                    .detach();
                Demo { sheet }
            })
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
