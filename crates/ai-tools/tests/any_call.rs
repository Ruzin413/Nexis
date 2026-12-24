//! Calls made at random after the tools' own schemas, so that most of them
//! are nearly right. A refused call changes nothing, accepting gives what the
//! tools showed, and undo brings the file back.

use std::sync::OnceLock;

use ed_ai_client::ToolDefinition;
use ed_ai_tools::{SlideTools, Tools, WordTools, definitions, slide_definitions, word_definitions};
use ed_formula::DateTime;
use ed_model::doc::{Container, Doc, Theme};
use ed_model::history::{Document, History};
use ed_model::sheet::{Cell, CellRef, CellValue, Sheet, Style, Workbook};
use ed_model::slides::{
    AutoShape, Background, Geometry, Layout, Master, Placeholder, PlaceholderKind, Presentation,
    Shape, ShapeId, ShapeKind, SlideSize, TextBody, Transform,
};
use ed_model::suggest::{Inspect, Suggestions};
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use serde_json::{Map, Value, json};

const WORDS: [&str; 38] = [
    "master",
    "Title and Content",
    "accent2-25/40",
    "light",
    "content",
    "M0 400C300 300 600 500 1000 400V563H0Z",
    "M10 10h50v50A20 20 0 0 1 10 10",
    "footer",
    "Tea",
    "Item",
    "चिया",
    "राम घर गयो",
    "स्",
    "",
    " ",
    "a\nb",
    "heading 1",
    "Normal",
    "none",
    "#1F3864",
    "accent1",
    "A1",
    "A1:B4",
    "B2:B4",
    "A:A",
    "1:3",
    "C2",
    "Sales",
    "=B2*2",
    "=SUM(B2:B4)",
    "=1/0",
    "0.00%",
    "2026-12-16",
    "1-6",
    "7-12",
    "3",
    "\u{FFFC}",
    "Page {page}",
];
const NUMBERS: [f64; 12] = [
    0.0, 1.0, 2.0, 3.0, 11.5, 20.0, -1.0, 0.3, 1e9, 400.0, 100.0, 45.0,
];

/// Values for a schema, chosen by numbers proptest gives.
struct Maker<'a> {
    choices: std::slice::Iter<'a, u16>,
    ids: &'a [u64],
}

impl Maker<'_> {
    fn pick(&mut self, n: usize) -> usize {
        usize::from(self.choices.next().copied().unwrap_or(0)) % n
    }

    fn make(&mut self, name: &str, schema: &Value) -> Value {
        // Now and then something else altogether.
        if self.pick(60) == 59 {
            return [json!(null), json!([]), json!("x"), json!(-3)][self.pick(4)].clone();
        }
        if let Some(all) = schema["enum"].as_array() {
            return all[self.pick(all.len())].clone();
        }
        let kind = match &schema["type"] {
            Value::Array(kinds) => &kinds[self.pick(kinds.len())],
            kind => kind,
        };
        match kind.as_str().unwrap_or("string") {
            "object" => {
                let empty = Map::new();
                let fields = schema["properties"].as_object().unwrap_or(&empty);
                let required = schema["required"].as_array();
                let mut out = Map::new();
                for (field, schema) in fields {
                    let needed = required.is_some_and(|r| r.iter().any(|r| r == field));
                    if needed || self.pick(3) == 0 {
                        out.insert(field.clone(), self.make(field, schema));
                    }
                }
                Value::Object(out)
            }
            "array" => {
                let n = 1 + self.pick(3);
                (0..n).map(|_| self.make(name, &schema["items"])).collect()
            }
            "integer" => {
                let is_id = !matches!(name, "at" | "level" | "count" | "rows" | "from")
                    && !name.contains("_rows")
                    && !name.contains("_columns");
                if is_id && !self.ids.is_empty() && self.pick(8) > 0 {
                    json!(self.ids[self.pick(self.ids.len())])
                } else {
                    json!(self.pick(6))
                }
            }
            "number" => json!(NUMBERS[self.pick(NUMBERS.len())]),
            "boolean" => json!(self.pick(2) == 1),
            "null" => Value::Null,
            _ => json!(WORDS[self.pick(WORDS.len())]),
        }
    }
}

type Calls = Vec<(prop::sample::Index, Vec<u16>)>;

fn calls() -> impl Strategy<Value = Calls> {
    let choices = prop::collection::vec(any::<u16>(), 0..120);
    prop::collection::vec((any::<prop::sample::Index>(), choices), 1..7)
}

fn made(calls: &Calls, tools: &[ToolDefinition], ids: &[u64]) -> Vec<(String, String)> {
    let calls = calls.iter().map(|(tool, choices)| {
        let tool = &tools[tool.index(tools.len())].function;
        let choices = choices.iter();
        let args = Maker { choices, ids }.make("", &tool.parameters);
        (tool.name.clone(), args.to_string())
    });
    calls.collect()
}

fn accepted<D: Document + Inspect + Clone + PartialEq + std::fmt::Debug>(
    list: &mut Suggestions<D>,
    before: &D,
    shown: &D,
) -> Result<(), TestCaseError> {
    let mut real = before.clone();
    let mut history = History::new();
    prop_assert!(list.accept_all(&mut real, &mut history).is_ok());
    prop_assert_eq!(&real, shown);
    while history.undo(&mut real).unwrap() {}
    prop_assert_eq!(&real, before);
    Ok(())
}

/// Text, a list, a table, a footer and a comment.
fn doc() -> &'static (Doc, Vec<u64>) {
    static DOC: OnceLock<(Doc, Vec<u64>)> = OnceLock::new();
    DOC.get_or_init(|| {
        let mut list = Suggestions::new();
        let mut tools = WordTools::new(Doc::new(), &mut list, "AI");
        let mut call = |name: &str, args: Value| {
            let answer = tools.call(name, &args.to_string());
            answer.unwrap_or_else(|e| panic!("{name}: {e}"))
        };
        let paragraphs = json!([
            {"text": "Tea", "style": "heading 1"}, "Tea is sold here. Tea is good.",
            {"text": "राम घर गयो", "list": "number"}, {"text": "Item", "list": "bullet"},
        ]);
        let new = call("insert_paragraphs", json!({"paragraphs": paragraphs}));
        let block = new["new_blocks"][1].clone();
        let rows = json!([["Item", "Price"], ["Tea", 20], ["चिया", 30]]);
        call("insert_table", json!({"rows": rows, "after": block}));
        call(
            "set_header_footer",
            json!({"place": "footer", "text": "Page {page}"}),
        );
        call(
            "add_notes",
            json!({"changes": [{"kind": "comment", "block": block, "text": "Good"}]}),
        );
        let doc = tools.scratch().clone();
        let ids = doc
            .blocks_within(Container::Body)
            .iter()
            .map(|b| b.0)
            .collect();
        (doc, ids)
    })
}

fn deck() -> &'static (Presentation, Vec<u64>) {
    static DECK: OnceLock<(Presentation, Vec<u64>)> = OnceLock::new();
    DECK.get_or_init(|| {
        let place = |kind, index: u32, y, height| {
            let kind_of_shape = ShapeKind::Auto(AutoShape {
                geometry: Geometry::Rect,
                text: Some(TextBody::default()),
                text_box: false,
                connector: false,
            });
            let mut s = Shape::new(ShapeId(500 + u64::from(index)), "", kind_of_shape);
            s.placeholder = Some(Placeholder { kind, index });
            s.transform = Some(Transform::new(838_200, y, 10_515_600, height));
            s
        };
        let mut pres = Presentation::new(SlideSize::WIDESCREEN);
        let master = pres.add_master(Master::new(Theme::default()));
        pres.add_layout(Layout {
            name: "Title and Content".into(),
            kind: None,
            master,
            background: Background::Inherit,
            shapes: vec![
                place(PlaceholderKind::Title, 0, 300_000, 1_000_000),
                place(PlaceholderKind::Body, 1, 1_825_625, 4_351_338),
            ],
            show_master_shapes: true,
            color_map: None,
            source: None,
        })
        .unwrap();
        let mut list = Suggestions::new();
        let mut tools = SlideTools::new(pres, &mut list, "AI");
        let slides =
            json!({"slides": [{"title": "Tea", "content": ["Item", "चिया"]}, {"title": "Item"}]});
        tools.call("add_slide", &slides.to_string()).unwrap();
        let last = tools.scratch().slide_ids()[1].0;
        let table = json!({"slide": last, "shapes": [
            {"kind": "table", "rows": [["Item", "Price"], ["Tea", 20]]},
            {"kind": "rounded", "paragraphs": ["Tea"]},
        ]});
        tools.call("add_shapes", &table.to_string()).unwrap();
        let pres = tools.scratch().clone();
        let slides = pres.slide_ids().iter();
        let ids = slides.flat_map(|id| {
            let shapes = pres.slide(*id).unwrap().shapes.iter().map(|s| s.id.0);
            std::iter::once(id.0).chain(shapes)
        });
        let ids = ids.collect();
        (pres, ids)
    })
}

/// Found by chance on 2026-12-24: the notes of one slide stayed when the
/// slides of the same call were refused.
#[test]
fn notes_do_not_stay_when_the_slides_are_refused() {
    let (before, _) = deck();
    let last = before.slide_ids()[1].0;
    let show = json!({
        "kind": "chart", "periods": ["master", "master", "master"], "source": "master",
        "series": [{"name": "master", "values": [0.0]}, {"name": "master"}, {"values": [0.0]}],
        "tasks": [{"bars": [{}, null], "name": "master"}], "text": "master",
    });
    let slides = json!({"slides": [
        {"title": "\u{fffc}", "show": show},
        {"layout": "master", "notes": "a\nb", "replace": last},
    ]});
    let mut list = Suggestions::new();
    let mut tools = SlideTools::new(before.clone(), &mut list, "AI");
    assert!(tools.call("add_slide", &slides.to_string()).is_err());
    assert!(tools.scratch() == before);
}

fn book() -> Workbook {
    let text = |t: &str| CellValue::Text(t.into());
    let rows = [
        [text("Item"), text("Price"), text("Twice")],
        [
            text("Tea"),
            CellValue::Number(20.0),
            CellValue::Number(40.0),
        ],
        [
            text("चिया"),
            CellValue::Number(30.0),
            CellValue::Error("#N/A".into()),
        ],
        [CellValue::Empty, CellValue::Number(50.0), CellValue::Empty],
    ];
    let mut sheet = Sheet {
        name: "Sales".into(),
        ..Sheet::default()
    };
    for (row, values) in (0..).zip(rows) {
        for (col, value) in (0..).zip(values) {
            let formula = match (row, col) {
                (1, 2) => Some("B2*2".to_owned()),
                (2, 2) => Some("VLOOKUP(\"x\",A1:B3,2,FALSE)".to_owned()),
                (3, 1) => Some("SUM(B2:B3)".to_owned()),
                _ => None,
            };
            if value != CellValue::Empty {
                let cell = Cell {
                    value,
                    formula,
                    ..Cell::default()
                };
                sheet.cells.insert(CellRef { row, col }, cell);
            }
        }
    }
    let other = Sheet {
        name: "चिया".into(),
        ..Sheet::default()
    };
    Workbook {
        sheets: vec![sheet, other],
        styles: vec![Style::default()],
        ..Workbook::default()
    }
}

const NOW: DateTime = DateTime {
    year: 2026,
    month: 12,
    day: 16,
    hour: 10,
    minute: 0,
    second: 0,
};

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn on_a_document(calls in calls()) {
        let (before, ids) = doc();
        let mut list = Suggestions::new();
        let mut tools = WordTools::new(before.clone(), &mut list, "AI");
        for (name, args) in made(&calls, &word_definitions(), ids) {
            let old = tools.scratch().clone();
            if tools.call(&name, &args).is_err() {
                prop_assert_eq!(tools.scratch(), &old, "{} {}", name, args);
            }
        }
        let shown = tools.scratch().clone();
        accepted(&mut list, before, &shown)?;
    }

    #[test]
    fn on_slides(calls in calls()) {
        let (before, ids) = deck();
        let mut list = Suggestions::new();
        let mut tools = SlideTools::new(before.clone(), &mut list, "AI");
        for (name, args) in made(&calls, &slide_definitions(), ids) {
            let old = tools.scratch().clone();
            if tools.call(&name, &args).is_err() {
                prop_assert_eq!(tools.scratch(), &old, "{} {}", name, args);
            }
        }
        let shown = tools.scratch().clone();
        accepted(&mut list, before, &shown)?;
    }

    #[test]
    fn on_a_workbook(calls in calls()) {
        let before = book();
        let mut list = Suggestions::new();
        let mut tools = Tools::new(before.clone(), &mut list, "AI", 0, NOW);
        for (name, args) in made(&calls, &definitions(), &[]) {
            let old = tools.scratch().clone();
            if tools.call(&name, &args).is_err() {
                prop_assert_eq!(tools.scratch(), &old, "{} {}", name, args);
            }
        }
        let shown = tools.scratch().clone();
        accepted(&mut list, &before, &shown)?;
    }
}

/// The generator above is of use only if many calls are taken.
#[test]
fn many_of_these_calls_work() {
    let mut runner = proptest::test_runner::TestRunner::deterministic();
    let (mut worked, mut all) = (0, 0);
    for _ in 0..200 {
        let calls = calls().new_tree(&mut runner).unwrap().current();
        let (before, ids) = doc();
        let mut list = Suggestions::new();
        let mut tools = WordTools::new(before.clone(), &mut list, "AI");
        for (name, args) in made(&calls, &word_definitions(), ids) {
            worked += usize::from(tools.call(&name, &args).is_ok());
            all += 1;
        }
    }
    assert!(worked * 5 > all, "only {worked} of {all}");
}
