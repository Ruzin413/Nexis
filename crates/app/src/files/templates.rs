//! New files that are not empty: letters, reports, budgets, slides. They are
//! made here, with the functions the user has too, so nothing in them is
//! special. What is to be replaced stands in square brackets.

use ed_editor::rich::{DocEditor, StyleChoice, TableDesign};
use ed_grid::{Book, Rect};
use ed_model::doc::{Doc, Pos};
use ed_model::sheet::{CellRef, HAlign, Style};
use ed_model::slides::{PlaceholderKind, Presentation, TextLoc, TextPos};
use ed_slides::SlideEditor;
use ed_ui::Kind;
use ed_ui::shell::file_page::TemplateRow;

use crate::view::AppShaper;

/// Lines of text. "# " begins the title, "## " and "### " headings, "- " an
/// entry of a list, and "|" a row of a table with "|" between its cells.
type Text = &'static str;

/// Rows with "|" between the cells, first the widths of the columns.
struct Table {
    name: &'static str,
    widths: &'static [f64],
    rows: &'static [&'static str],
    /// The row with the names of the columns, counted from 0.
    head: u32,
    /// Columns that hold money, and how many rows below the head are for it.
    money: &'static [u32],
    /// The last row is a sum.
    total: bool,
}

enum What {
    Word(Text),
    Excel(Table),
    /// Title and text of each slide; the first is the title slide.
    Slides(&'static [(&'static str, &'static str)]),
}

struct Template {
    name: &'static str,
    note: &'static str,
    what: What,
}

const TEMPLATES: [Template; 10] = [
    Template {
        name: "Letter",
        note: "To a company or an office",
        what: What::Word(
            "[Your name]\n[Your address]\n[Phone, e-mail]\n\n[Date]\n\n[Name of the receiver]\n\
             [Address]\n\nSubject: [What the letter is about]\n\nDear [Name],\n\n\
             [Say in the first sentence what you want.]\n\n[Give the reasons and details.]\n\n\
             [Say what should happen next, and by when.]\n\nYours sincerely,\n\n\n[Your name]",
        ),
    },
    Template {
        name: "निवेदन",
        note: "Application in Nepali",
        what: What::Word(
            "मिति: [मिति]\n\nश्रीमान् [पद] ज्यू,\n[कार्यालयको नाम]\n[ठेगाना]\n\n\
             विषय: [विषय] सम्बन्धमा ।\n\nमहोदय,\n\n\
             उपर्युक्त विषयमा [के चाहिएको हो, छोटकरीमा लेख्नुहोस्] ।\n\n\
             [कारण र विवरण लेख्नुहोस्] ।\n\nअतः आवश्यक कारबाहीका लागि अनुरोध गर्दछु ।\n\n\
             निवेदक\n\nनाम: [नाम]\nठेगाना: [ठेगाना]\nसम्पर्क नं.: [फोन]",
        ),
    },
    Template {
        name: "Report",
        note: "With headings, a table and next steps",
        what: What::Word(
            "# [Title of the report]\n[Your name], [date]\n## Summary\n\
             [The result in three sentences: what was asked, what was found, what to do.]\n\
             ## Background\n[Why this report was made.]\n## Results\n\
             [What was found.]\n|Subject|Result|Remark\n|[Subject 1]|[Result]|[Remark]\n\
             |[Subject 2]|[Result]|[Remark]\n### [Detail]\n[More about one of the results.]\n\
             ## Next steps\n- [What, who, by when]\n- [What, who, by when]",
        ),
    },
    Template {
        name: "Resume",
        note: "One page about you",
        what: What::Word(
            "# [Your name]\n[Phone] · [E-mail] · [Town]\n## Profile\n\
             [Two sentences: what you do and what you look for.]\n## Experience\n\
             ### [Position], [company]\n[From – to]\n- [What you achieved, with a number]\n\
             - [What you were responsible for]\n### [Position], [company]\n[From – to]\n\
             - [What you achieved]\n## Education\n### [Degree], [school]\n[Year]\n## Skills\n\
             - [Skill]\n- [Languages, and how well]",
        ),
    },
    Template {
        name: "Meeting notes",
        note: "Topics, decisions and tasks",
        what: What::Word(
            "# [Subject of the meeting]\n[Date, time, place]\n## Present\n[Names]\n## Topics\n\
             - [Topic 1]\n- [Topic 2]\n## Decisions\n- [Decision]\n## Tasks\n\
             |Task|Who|By when\n|[Task]|[Name]|[Date]\n|[Task]|[Name]|[Date]",
        ),
    },
    Template {
        name: "Monthly budget",
        note: "Plan and spending, with sums",
        what: What::Excel(Table {
            name: "Budget",
            widths: &[24.0, 14.0, 14.0, 14.0],
            rows: &[
                "Monthly budget",
                "",
                "Item|Planned|Spent|Left",
                "Rent|0|0|=B4-C4",
                "Food|0|0|=B5-C5",
                "Transport|0|0|=B6-C6",
                "School|0|0|=B7-C7",
                "Health|0|0|=B8-C8",
                "Phone and internet|0|0|=B9-C9",
                "Other|0|0|=B10-C10",
                "Total|=SUM(B4:B10)|=SUM(C4:C10)|=B11-C11",
            ],
            head: 2,
            money: &[1, 2, 3],
            total: true,
        }),
    },
    Template {
        name: "Invoice",
        note: "Works out the tax and the total",
        what: What::Excel(Table {
            name: "Invoice",
            widths: &[34.0, 12.0, 14.0, 16.0],
            rows: &[
                "Invoice",
                "[Your company]||Number|[1]",
                "[Your address]||Date|[Date]",
                "",
                "To: [Customer]||Tax rate|13%",
                "",
                "Description|Quantity|Price|Amount",
                "[Product or service]|1|0|=B8*C8",
                "[Product or service]|1|0|=B9*C9",
                "[Product or service]|1|0|=B10*C10",
                "Sum|||=SUM(D8:D10)",
                "Tax|||=D11*D5",
                "Total|||=D11+D12",
            ],
            head: 6,
            money: &[2, 3],
            total: true,
        }),
    },
    Template {
        name: "Task list",
        note: "Who does what, by when",
        what: What::Excel(Table {
            name: "Tasks",
            widths: &[36.0, 16.0, 14.0, 14.0, 30.0],
            rows: &[
                "Task list",
                "",
                "Task|Who|By when|Done|Remark",
                "[Task]|[Name]|[Date]|No|",
                "[Task]|[Name]|[Date]|No|",
                "[Task]|[Name]|[Date]|No|",
            ],
            head: 2,
            money: &[],
            total: false,
        }),
    },
    Template {
        name: "Proposal",
        note: "Six slides to win somebody over",
        what: What::Slides(&[
            ("[Name of the project]", "[Your name], [date]"),
            (
                "The problem",
                "[Who has it]\n[What it costs them]\n[Why nobody has solved it]",
            ),
            (
                "Our idea",
                "[In one sentence]\n[How it works]\n[What is new about it]",
            ),
            (
                "Plan",
                "[First step, date]\n[Second step, date]\n[Finished, date]",
            ),
            (
                "Costs",
                "[What is needed]\n[How much, and when]\n[What it brings]",
            ),
            (
                "What we ask for",
                "[The decision you need today]\n[Contact]",
            ),
        ]),
    },
    Template {
        name: "Lesson",
        note: "Aims, content and exercises",
        what: What::Slides(&[
            ("[Subject of the lesson]", "[Class], [teacher]"),
            (
                "Aims",
                "[What everybody can do after this lesson]\n[What is needed for it]",
            ),
            ("[First part]", "[Main point]\n[Example]"),
            ("[Second part]", "[Main point]\n[Example]"),
            ("Exercises", "[Exercise 1]\n[Exercise 2]\n[Homework]"),
            ("What we learned", "[In three sentences]"),
        ]),
    },
];

/// What the New page shows.
pub fn rows() -> Vec<TemplateRow> {
    TEMPLATES
        .iter()
        .map(|t| TemplateRow {
            name: t.name.into(),
            note: t.note.into(),
            kind: match t.what {
                What::Word(_) => Kind::Word,
                What::Excel(_) => Kind::Excel,
                What::Slides(_) => Kind::Presentation,
            },
        })
        .collect()
}

pub enum Made {
    Word(Doc),
    Sheet(Book),
    Slides(Presentation),
}

/// Makes the file with this number. `blank` is an empty document in the font
/// the user has chosen.
pub fn make(number: usize, blank: Doc, shaper: impl Fn() -> AppShaper) -> Result<Made, String> {
    let template = TEMPLATES.get(number).ok_or("There is no such template.")?;
    match &template.what {
        What::Word(text) => Ok(Made::Word(word(text, blank, shaper()))),
        What::Excel(table) => sheet(table).map(Made::Sheet),
        What::Slides(all) => slides(all, shaper()).map(Made::Slides),
    }
}

fn word(text: &str, blank: Doc, shaper: AppShaper) -> Doc {
    let mut e = DocEditor::new(shaper, blank);
    let mut lines = text.split('\n').peekable();
    let mut first = true;
    let mut in_list = false;
    while let Some(line) = lines.next() {
        // A table leaves an empty paragraph below it, for what follows.
        if !first {
            e.type_text("\n");
        }
        first = false;
        if let Some(cells) = line.strip_prefix('|') {
            let mut rows = vec![cells];
            while let Some(next) = lines.peek().and_then(|l| l.strip_prefix('|')) {
                rows.push(next);
                lines.next();
            }
            plain(&mut e, &mut in_list);
            table(&mut e, &rows);
            first = true;
            continue;
        }
        if let Some(entry) = line.strip_prefix("- ") {
            if !in_list {
                e.apply_style(StyleChoice::Normal);
                e.toggle_bullets();
                in_list = true;
            }
            e.type_text(entry);
            continue;
        }
        plain(&mut e, &mut in_list);
        let (style, line) = match line.split_once(' ') {
            Some(("#", rest)) => (StyleChoice::Title, rest),
            Some(("##", rest)) => (StyleChoice::Heading1, rest),
            Some(("###", rest)) => (StyleChoice::Heading2, rest),
            _ => (StyleChoice::Normal, line),
        };
        e.apply_style(style);
        e.type_text(line);
    }
    e.doc().clone()
}

fn plain(e: &mut DocEditor<AppShaper>, in_list: &mut bool) {
    if std::mem::take(in_list) {
        e.toggle_bullets();
    }
    e.apply_style(StyleChoice::Normal);
}

fn table(e: &mut DocEditor<AppShaper>, rows: &[&str]) {
    let columns = rows.first().map_or(1, |r| r.split('|').count());
    if !e.insert_table(rows.len(), columns) {
        return;
    }
    e.set_table_design(TableDesign::Light);
    let head = e.selection().head.block;
    let cell = match e.doc().parent(head) {
        Some(ed_model::doc::Container::Cell(id)) => id,
        _ => return,
    };
    let Some(t) = e.doc().cell_table(cell).and_then(|t| e.doc().table(t)) else {
        return;
    };
    let places: Vec<Vec<_>> = t
        .rows
        .iter()
        .map(|r| {
            r.cells
                .iter()
                .filter_map(|c| c.blocks.first().copied())
                .collect()
        })
        .collect();
    for (places, row) in places.iter().zip(rows) {
        for (block, text) in places.iter().zip(row.split('|')) {
            e.select_range(Pos::new(*block, 0), Pos::new(*block, 0));
            e.type_text(text);
        }
    }
    e.select_all();
    let (_, end) = e.selection_range();
    e.select_range(end, end);
}

const HEAD: u32 = 0x1F6F43;

fn sheet(table: &Table) -> Result<Book, String> {
    let mut book = Book::new();
    let said = |e: &dyn std::fmt::Display| e.to_string();
    book.rename_sheet(0, table.name).map_err(|e| said(&e))?;
    let entries: Vec<(CellRef, String)> = (0..)
        .zip(table.rows)
        .flat_map(|(row, line)| {
            (0..)
                .zip(line.split('|'))
                .filter(|(_, text)| !text.is_empty())
                .map(move |(col, text)| (CellRef { row, col }, text.to_owned()))
        })
        .collect();
    book.enter_many(0, "Template", &entries)
        .map_err(|e| said(&e))?;
    for (col, width) in (0..).zip(table.widths) {
        book.set_col_width(0, col, Some(*width))
            .map_err(|e| said(&e))?;
    }
    let right = table.widths.len() as u32 - 1;
    let bottom = table.rows.len() as u32 - 1;
    let mut style = |top, left, bottom, right, change: &dyn Fn(&mut Style)| {
        let cells = Rect {
            top,
            left,
            bottom,
            right,
        };
        book.format_range(0, cells, "Template", change)
            .map_err(|e| e.to_string())
    };
    style(0, 0, 0, 0, &|s| {
        s.bold = true;
        s.font_size = Some(16.0);
    })?;
    for &col in table.money {
        style(table.head + 1, col, bottom, col, &|s| {
            s.number_format = "#,##0.00".into();
        })?;
    }
    style(table.head, 0, table.head, right, &|s| {
        s.bold = true;
        s.font_color = Some(0xFFFFFF);
        s.fill_color = Some(HEAD);
    })?;
    let first = table.rows.get(table.head as usize + 1);
    let numbers = (0..)
        .zip(first.unwrap_or(&"").split('|'))
        .filter(|(_, text)| text.parse::<f64>().is_ok())
        .map(|(col, _)| col);
    for col in table.money.iter().copied().chain(numbers) {
        style(table.head, col, table.head, col, &|s| {
            s.h_align = HAlign::Right
        })?;
    }
    if table.total {
        style(bottom, 0, bottom, right, &|s| {
            s.bold = true;
            s.fill_color = Some(0xE2EFDA);
        })?;
    }
    Ok(Book::from_workbook(book.workbook().clone()))
}

fn slides(all: &[(&str, &str)], shaper: AppShaper) -> Result<Presentation, String> {
    let (pres, _) = super::slides_file::blank();
    let mut e = SlideEditor::new(shaper, pres);
    let layouts = e.layouts();
    let content = layouts.get(1).or(layouts.first()).map(|l| l.0);
    let content = content.ok_or("The presentation has no layouts.")?;
    for (i, (title, text)) in all.iter().enumerate() {
        if i >= e.slide_count() {
            e.add_slide(content).map_err(|e| e.to_string())?;
        }
        e.go_to(i);
        let slide = e.presentation().slide_ids()[i];
        let shapes = e.presentation().slide(slide).map(|s| &s.shapes);
        let places: Vec<_> = shapes
            .into_iter()
            .flatten()
            .filter_map(|s| {
                let kind = &s.placeholder.as_ref()?.kind;
                let title = matches!(
                    kind,
                    PlaceholderKind::Title | PlaceholderKind::CenteredTitle
                );
                Some((s.id, title))
            })
            .collect();
        for (what, titled) in [(title, true), (text, false)] {
            let place = places.iter().find(|(_, title)| *title == titled);
            let Some((shape, _)) = place else { continue };
            e.edit_text_at(TextPos {
                loc: TextLoc {
                    slide,
                    shape: *shape,
                    cell: None,
                },
                para: 0,
                offset: 0,
            });
            e.type_text(what).map_err(|e| e.to_string())?;
        }
    }
    Ok(e.presentation().clone())
}

#[cfg(test)]
mod tests {
    use ed_model::sheet::CellValue;

    use super::*;
    use crate::files::sheet_file::{SheetFile, read_xlsx};
    use crate::files::slides_file::read_pptx;
    use crate::files::word_file::{WordFile, read_docx};

    fn made(name: &str) -> Made {
        let number = TEMPLATES.iter().position(|t| t.name == name).unwrap();
        make(number, ed_docx::blank(), crate::shaper).unwrap()
    }

    #[test]
    fn every_template_can_be_made() {
        for (i, t) in TEMPLATES.iter().enumerate() {
            assert!(
                make(i, ed_docx::blank(), crate::shaper).is_ok(),
                "{}",
                t.name
            );
        }
        assert!(make(TEMPLATES.len(), ed_docx::blank(), crate::shaper).is_err());
    }

    /// With `NEXIS_TEMPLATES` set to a folder the files stay there, to be
    /// opened with `tools/office.py`.
    #[test]
    fn every_template_can_be_saved_and_opened() {
        let folder = std::env::var_os("NEXIS_TEMPLATES").map(std::path::PathBuf::from);
        for (i, t) in TEMPLATES.iter().enumerate() {
            let made = make(i, ed_docx::blank(), crate::shaper).unwrap();
            let (bytes, kind) = match made {
                Made::Word(doc) => {
                    let bytes = WordFile::new().snapshot(&doc).encode().unwrap();
                    let read = read_docx(&bytes).unwrap().0;
                    assert_eq!(read.body().len(), doc.body().len(), "{}", t.name);
                    (bytes, "docx")
                }
                Made::Sheet(book) => {
                    let mut file = SheetFile::new(&book);
                    let bytes = file.snapshot(&book).unwrap().encode().unwrap();
                    let read = read_xlsx(&bytes).unwrap().0;
                    let at = CellRef { row: 0, col: 0 };
                    let title = |b: &Book| b.cell(0, at).map(|c| c.value.clone());
                    assert_eq!(title(&read), title(&book), "{}", t.name);
                    (bytes, "xlsx")
                }
                Made::Slides(pres) => {
                    let (_, file) = super::super::slides_file::blank();
                    let bytes = file.snapshot(&pres).encode().unwrap();
                    let read = read_pptx(&bytes).unwrap().0;
                    assert_eq!(read.slide_ids().len(), pres.slide_ids().len());
                    (bytes, "pptx")
                }
            };
            if let Some(folder) = &folder {
                std::fs::create_dir_all(folder).unwrap();
                std::fs::write(folder.join(format!("{i}.{kind}")), bytes).unwrap();
            }
        }
    }

    #[test]
    fn a_report_has_styles_a_list_and_a_table() {
        let Made::Word(doc) = made("Report") else {
            panic!("not a document")
        };
        let styled = |text: &str| {
            let blocks = doc.blocks_in_order();
            let p = blocks
                .iter()
                .filter_map(|b| doc.paragraph(*b))
                .find(|p| p.text.text == text)
                .unwrap_or_else(|| panic!("no {text}"));
            p.format.style.clone().unwrap_or_default()
        };
        assert_eq!(styled("[Title of the report]"), "Title");
        assert_eq!(styled("Summary"), "Heading1");
        assert_eq!(styled("[Detail]"), "Heading2");
        let table = doc.body().iter().find_map(|b| doc.table(*b)).unwrap();
        assert_eq!((table.rows.len(), table.rows[0].cells.len()), (3, 3));
        styled("[Remark]");
        // The table is not at the end, and nothing begins with its marks.
        for b in doc.blocks_in_order() {
            if let Some(p) = doc.paragraph(b) {
                assert!(!p.text.text.starts_with(['#', '|', '-']));
            }
        }
    }

    #[test]
    fn the_invoice_works_out_tax_and_total() {
        let Made::Sheet(mut book) = made("Invoice") else {
            panic!("not a workbook")
        };
        let at = |row, col| CellRef { row, col };
        book.enter(0, at(7, 1), "2").unwrap();
        book.enter(0, at(7, 2), "150").unwrap();
        book.enter(0, at(8, 2), "100").unwrap();
        let value = |row, col| book.cell(0, at(row, col)).map(|c| c.value.clone());
        assert_eq!(value(10, 3), Some(CellValue::Number(400.0)));
        assert_eq!(value(11, 3), Some(CellValue::Number(52.0)));
        assert_eq!(value(12, 3), Some(CellValue::Number(452.0)));
    }

    #[test]
    fn slides_have_their_titles_and_text() {
        let Made::Slides(pres) = made("Proposal") else {
            panic!("not a presentation")
        };
        assert_eq!(pres.slide_ids().len(), 6);
        let told = |i: usize| format!("{:?}", pres.slide(pres.slide_ids()[i]));
        assert!(told(0).contains("[Name of the project]"));
        assert!(told(0).contains("[Your name], [date]"));
        assert!(told(3).contains("[First step, date]"));
        assert!(told(5).contains("What we ask for"));
    }
}
