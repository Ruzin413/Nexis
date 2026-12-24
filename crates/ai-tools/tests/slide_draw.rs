//! Drawings, backgrounds and layouts: what the model sends against known
//! places and looks, on slides and on what all slides follow.

use ed_ai_client::{ToolDefinition, ToolExecutor};
use ed_ai_tools::{
    Seen, SlideEyes, SlideTools, TemplateAbout, TemplateShelf, by_slide, slide_definitions,
    slides_of,
};
use ed_model::doc::{Color, Theme, ThemeColor};
use ed_model::history::History;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    AutoShape, Background, Fill, FillDetail, Geometry, Layout, LayoutId, Master, Placeholder,
    PlaceholderKind, Presentation, Shape, ShapeId, ShapeKind, SlideId, SlideSize, TextBody,
    Transform,
};
use ed_model::suggest::Suggestions;
use serde_json::{Value, json};

/// One unit of a drawing on a wide slide.
const UNIT: i64 = 12_192;

fn place(kind: PlaceholderKind, index: u32, id: u64) -> Shape {
    let kind_of_shape = ShapeKind::Auto(AutoShape {
        geometry: Geometry::Rect,
        text: Some(TextBody::default()),
        text_box: false,
        connector: false,
    });
    let mut s = Shape::new(ShapeId(id), "", kind_of_shape);
    s.placeholder = Some(Placeholder { kind, index });
    s.transform = Some(at(70, 30 + 130 * i64::from(index), 860, 110));
    s
}

fn at(x: i64, y: i64, w: i64, h: i64) -> Transform {
    Transform::new(x * UNIT, y * UNIT, w * UNIT, h * UNIT)
}

/// A master with a title and text, two layouts, and a slide of the second.
fn deck() -> (Presentation, SlideId) {
    let mut pres = Presentation::new(SlideSize::WIDESCREEN);
    let mut master = Master::new(Theme::default());
    let (title, body) = (PlaceholderKind::Title, PlaceholderKind::Body);
    master.shapes = vec![place(title.clone(), 0, 900), place(body, 1, 901)];
    let master = pres.add_master(master);
    for (name, second) in [
        ("Title Slide", PlaceholderKind::Subtitle),
        ("Title and Content", PlaceholderKind::Object),
    ] {
        let id = 910 + 10 * pres.layouts.len() as u64;
        pres.add_layout(Layout {
            name: name.into(),
            kind: None,
            master,
            background: Background::Inherit,
            shapes: vec![place(title.clone(), 0, id), place(second, 1, id + 1)],
            show_master_shapes: true,
            color_map: None,
            source: None,
        })
        .unwrap();
    }
    let mut list = Suggestions::new();
    let mut tools = SlideTools::new(pres, &mut list, "AI");
    let slide = json!({"slides": [{"title": "चिया", "content": ["Tea"]}]});
    tools.call("add_slide", &slide.to_string()).unwrap();
    let pres = tools.scratch().clone();
    let id = pres.slide_ids()[0];
    (pres, id)
}

fn layout(pres: &Presentation, name: &str) -> (LayoutId, Layout) {
    let found = pres.layouts.iter().find(|(_, l)| l.name == name);
    let (id, layout) = found.unwrap_or_else(|| panic!("no layout {name}"));
    (*id, layout.clone())
}

/// Runs calls, and checks accepting and undoing.
fn run(pres: &Presentation, calls: &[(&str, Value)]) -> (Presentation, Vec<Value>) {
    let mut list = Suggestions::new();
    let mut tools = SlideTools::new(pres.clone(), &mut list, "AI");
    let answers = calls.iter().map(|(name, args)| {
        let answer = tools.call(name, &args.to_string());
        answer.unwrap_or_else(|e| panic!("{name} {args}: {e}"))
    });
    let answers = answers.collect();
    let shown = tools.scratch().clone();
    let (mut real, mut history) = (pres.clone(), History::new());
    list.accept_all(&mut real, &mut history).unwrap();
    assert_eq!(real, shown);
    history.undo(&mut real).unwrap();
    assert_eq!(&real, pres);
    (shown, answers)
}

fn refused(pres: &Presentation, name: &str, args: Value) -> String {
    let mut list = Suggestions::new();
    let mut tools = SlideTools::new(pres.clone(), &mut list, "AI");
    let error = tools.call(name, &args.to_string()).unwrap_err();
    assert_eq!(tools.scratch(), pres);
    error
}

fn theme(color: ThemeColor) -> Color {
    Color::Theme {
        color,
        tint: None,
        shade: None,
    }
}

#[test]
fn a_drawing_lies_behind_the_text_and_is_replaced_by_name() {
    let (pres, id) = deck();
    let sun = json!({"circle": [800, 150, 60], "fill": "accent2/50"});
    let hill =
        json!({"path": "M0 563 V400 Q500 300 1000 400 V563 Z", "fill": ["accent1", "#102030"]});
    let two = json!({"slide": id.0, "name": "Dawn", "shapes": [sun, hill]});
    let (new, answers) = run(&pres, &[("draw", two.clone())]);
    let shapes = &new.slide(id).unwrap().shapes;
    assert_eq!((shapes.len(), shapes[0].name.as_str()), (3, "Dawn"));
    let group = shapes[0].group.as_ref().unwrap();
    let [sun, hill] = &group.shapes[..] else {
        panic!("{} shapes", group.shapes.len())
    };
    assert_eq!(sun.transform, Some(at(740, 90, 120, 120)));
    assert_eq!(sun.fill, Some(Fill::Solid(theme(ThemeColor::Accent2))));
    let seen = sun.fill_detail.as_ref().and_then(|d| d.one_color());
    assert_eq!(seen.map(|c| c.1), Some(50_000));
    // The curve reaches half as high as its middle point.
    assert_eq!(hill.transform, Some(at(0, 350, 1000, 213)));
    assert!(matches!(&hill.fill_detail, Some(FillDetail::Gradient(g)) if g.stops.len() == 2));
    assert_eq!(answers[0]["box"], json!([0, 90, 1000, 473]));

    // The same name again takes its place; without shapes it goes.
    let one = json!({"slide": id.0, "name": "dawn", "shapes": [{"rect": [0, 0, 100, 50]}]});
    let gone = json!({"slide": id.0, "name": "Dawn", "shapes": []});
    let (new, _) = run(&pres, &[("draw", two.clone()), ("draw", one)]);
    let shapes = &new.slide(id).unwrap().shapes;
    assert_eq!(
        (shapes.len(), shapes[0].transform),
        (3, Some(at(0, 0, 100, 50)))
    );
    let (new, _) = run(&pres, &[("draw", two.clone()), ("draw", gone)]);
    assert_eq!(new, pres);
    // Shapes with text find room on top of a drawing.
    let words = json!({"slide": id.0, "shapes": [{"kind": "text", "paragraphs": ["Hi"], "box": [100, 300, 200, 60]}]});
    let (new, _) = run(&pres, &[("draw", two), ("add_shapes", words)]);
    let last = new.slide(id).unwrap().shapes.last().unwrap();
    assert_eq!(last.transform, Some(at(100, 300, 200, 60)));
}

#[test]
fn copies_turn_about_a_point() {
    let (pres, id) = deck();
    let petal = json!({"path": "M500 300 L490 200 L510 200 Z", "fill": "#D4AF37",
        "repeat": {"count": 4, "turn": 90, "around": [500, 300]}});
    let args = json!({"slide": id.0, "name": "Flower", "shapes": [petal], "front": true});
    let (new, answers) = run(&pres, &[("draw", args)]);
    let flower = new.slide(id).unwrap().shapes.last().unwrap();
    assert_eq!(flower.transform, Some(at(400, 200, 200, 200)));
    assert_eq!(answers[0]["box"], json!([400, 200, 200, 200]));
    let form = flower.form.custom.as_ref().unwrap();
    // Each copy is a path of its own, so that none cuts a hole in another.
    assert_eq!(form.raw.matches("<a:path ").count(), 4);
}

#[test]
fn a_whole_look_goes_on_the_master_and_the_layouts() {
    let (pres, id) = deck();
    let calls = [
        (
            "set_background",
            json!({"layout": "master", "fill": "light2", "pattern": "waves"}),
        ),
        (
            "draw",
            json!({"layout": "master", "name": "Edge", "shapes": [{"rect": [0, 540, 1000, 23]}]}),
        ),
        (
            "design_layouts",
            json!({"layouts": [
                {"layout": "master", "places": [{"place": "title", "size": 36, "color": "accent1-25", "bold": true}]},
                {"layout": "Title Slide", "text_color": "light", "master_drawings": false,
                 "places": [{"place": "title", "box": [80, 180, 840, 120], "size": 54, "align": "left", "anchor": "bottom"}]},
                {"layout": "Content with Picture", "like": "Title and Content",
                 "places": [{"place": "content", "box": [70, 160, 420, 340]}, {"place": "picture", "box": [520, 160, 410, 340]}]},
            ]}),
        ),
        (
            "set_background",
            json!({"layout": "Title Slide", "fill": ["dark2", "accent1"], "angle": 0}),
        ),
        (
            "edit_slides",
            json!({"slides": [id.0], "layout": "Content with Picture"}),
        ),
    ];
    let (new, answers) = run(&pres, &calls);
    let master = new.masters.values().next().unwrap();
    assert_eq!(
        master.background,
        Background::Solid(theme(ThemeColor::Background2))
    );
    let names: Vec<&str> = master.shapes.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Background pattern", "Edge", "", ""]);
    let title = master.title_style.level(0).unwrap();
    assert_eq!((title.chars.size, title.chars.bold), (Some(72), Some(true)));
    let darker = Color::Theme {
        color: ThemeColor::Accent1,
        tint: None,
        shade: Some(191),
    };
    assert_eq!(title.chars.color, Some(darker));

    let (first, title_slide) = layout(&new, "Title Slide");
    assert!(!title_slide.show_master_shapes);
    assert!(new.layout_backgrounds.contains_key(&first));
    let place = &title_slide.shapes[0];
    assert_eq!(place.transform, Some(at(80, 180, 840, 120)));
    let level = place.text().unwrap().list_style.level(0).unwrap();
    assert_eq!(level.chars.size, Some(108));
    assert_eq!(level.chars.color, Some(theme(ThemeColor::Background1)));

    // The new layout is listed, has a third place, and the slide kept its
    // text there.
    let (added, with_picture) = layout(&new, "Content with Picture");
    assert!(master.layouts.contains(&added));
    let kinds = with_picture
        .shapes
        .iter()
        .filter_map(|s| Some(&s.placeholder.as_ref()?.kind));
    assert_eq!(kinds.last(), Some(&PlaceholderKind::Picture));
    let slide = new.slide(id).unwrap();
    assert_eq!(
        (slide.layout, slide.title().as_deref()),
        (added, Some("चिया"))
    );
    let box_of_text = new.shape_transform(id, slide.shapes[1].id);
    assert_eq!(box_of_text, Some(at(70, 160, 420, 340)));
    assert_eq!(
        answers[2]["layouts"][2]["places"]["picture"],
        json!([520, 160, 410, 340])
    );
    // Drawings on what slides follow are told, so that they can be changed.
    let outline = run(&new, &[("get_outline", json!({}))]).1;
    assert_eq!(
        outline[0]["master_drawings"],
        json!(["Background pattern", "Edge"])
    );
}

#[test]
fn wrong_calls_say_how_to_do_it_right() {
    let (pres, id) = deck();
    let draw = |shape: Value| json!({"slide": id.0, "name": "X", "shapes": [shape]});
    for (name, args, part) in [
        (
            "draw",
            draw(json!({"path": "10 20 L 5 5"})),
            "begins with M",
        ),
        ("draw", draw(json!({})), "one of path, circle and rect"),
        ("draw", draw(json!({"circle": [5, 5]})), "[x, y, radius]"),
        (
            "draw",
            draw(json!({"rect": [0, 0, 10, 10], "fill": "sunny"})),
            "accent1-25/60",
        ),
        (
            "draw",
            draw(json!({"rect": [0, 0, 9, 9], "repeat": {"count": 100000}})),
            "copies",
        ),
        (
            "draw",
            json!({"slide": 1, "layout": "master", "name": "X", "shapes": [{"rect": [0, 0, 9, 9]}]}),
            "Say where",
        ),
        (
            "draw",
            json!({"layout": "Closing", "name": "X", "shapes": [{"rect": [0, 0, 9, 9]}]}),
            "Title Slide",
        ),
        (
            "set_background",
            json!({"layout": "master"}),
            "fill, pattern",
        ),
        (
            "design_layouts",
            json!({"layouts": [{"layout": "Closing"}]}),
            "like",
        ),
        (
            "design_layouts",
            json!({"layouts": [{"layout": "Title Slide", "places": [{"place": "chart"}]}]}),
            "The places are: title, subtitle",
        ),
        (
            "design_layouts",
            json!({"layouts": [{"layout": "Title Slide", "places": [{"place": "title", "box": [900, 10, 300, 50]}]}]}),
            "not on the slide",
        ),
        ("look", json!({}), "cannot be looked at"),
    ] {
        let error = refused(&pres, name, args.clone());
        assert!(error.contains(part), "{name} {args}: {error}");
    }
}

/// Remembers what it was asked to show.
#[derive(Default)]
struct Asked(Vec<(Vec<String>, bool)>);

impl SlideEyes for Asked {
    fn look(&mut self, pres: &Presentation, slides: &[SlideId], picture: bool) -> Seen {
        let titles = slides.iter().filter_map(|id| pres.slide(*id)?.title());
        self.0.push((titles.collect(), picture));
        Seen {
            picture: Some(vec![1, 2, 3]),
            problems: vec![vec!["Too dark.".into()]; slides.len()],
            advice: vec![vec!["Much room is left.".into()]; slides.len()],
        }
    }
}

#[test]
fn a_look_shows_what_was_worked_on() {
    let (pres, _) = deck();
    for sees in [true, false] {
        let mut eyes = Asked::default();
        let mut list = Suggestions::new();
        let mut tools = SlideTools::new(pres.clone(), &mut list, "AI").with_eyes(&mut eyes, sees);
        let fill = json!({"layout": "master", "fill": "light2"});
        tools.call("set_background", &fill.to_string()).unwrap();
        let answer = tools.call("look", "{}").unwrap();
        // A layout with a slide shows that slide, the other a sample.
        assert_eq!(answer["slides"][0]["text"], "sample");
        assert!(answer["slides"][1]["on_slide"].is_u64());
        assert_eq!(answer["slides"][0]["problems"], json!(["Too dark."]));
        assert_eq!(answer.get("picture").is_some(), sees);
        for _ in 0..4 {
            tools.call("look", "{}").unwrap();
        }
        assert!(tools.call("look", "{}").unwrap_err().contains("enough"));
        let (titles, picture) = &eyes.0[0];
        assert_eq!(titles[..], ["The title of this slide", "चिया"]);
        assert_eq!(*picture, sees);
    }
}

/// Every token of the descriptions is paid for in each round, so the ones
/// for a design go out only when they are needed.
#[test]
fn the_descriptions_stay_short() {
    let size = |all: &[ToolDefinition]| serde_json::to_string(all).unwrap().len();
    let has = |all: &[ToolDefinition], name: &str| all.iter().any(|d| d.function.name == name);
    let (pres, _) = deck();
    let (shelf, mut eyes, mut list) = (Shelf::default(), Asked::default(), Suggestions::new());
    let tools = SlideTools::new(pres, &mut list, "AI").with_templates(&shelf);
    let mut tools = tools.with_eyes(&mut eyes, false);
    let small = tools.definitions();
    // 700 of it declare the contents of a block: without them a real model
    // left them out and lost up to eight rounds.
    assert!(size(&small) < 8_400, "{}", size(&small));
    assert!(has(&small, "design_tools") && !has(&small, "draw"));
    assert!(tools.more_tools().is_empty());
    tools.call("design_tools", "{}").unwrap();
    let more = tools.more_tools();
    assert!(size(&more) < 5_200, "{}", size(&more));
    assert!(has(&more, "draw") && tools.more_tools().is_empty());
    // Together they are all there are.
    assert_eq!(small.len() + more.len(), slide_definitions().len());
    assert!(ed_ai_tools::SLIDES_SYSTEM_PROMPT.len() < 3_000);
}

/// Two templates, and what was kept.
#[derive(Default)]
struct Shelf(std::cell::RefCell<Vec<TemplateAbout>>);

fn about(name: &str, uses: &[&str]) -> TemplateAbout {
    TemplateAbout {
        name: name.into(),
        description: format!("Slides for a {name} and the people there."),
        good_for: uses.iter().map(|u| u.to_string()).collect(),
        ..TemplateAbout::default()
    }
}

impl TemplateShelf for Shelf {
    fn list(&self) -> Vec<(String, TemplateAbout)> {
        let own = vec![
            (
                "w1".to_owned(),
                about("Wedding", &["wedding", "engagement"]),
            ),
            ("l1".to_owned(), about("Lesson", &["school"])),
        ];
        own.into_iter()
            .chain(
                self.0
                    .borrow()
                    .iter()
                    .map(|a| ("own".to_owned(), a.clone())),
            )
            .collect()
    }

    /// Gold on dark red.
    fn dress(&self, _: &str, pres: &mut Presentation) -> Result<Vec<SlideOp>, String> {
        let (id, master) = pres.masters.iter().next().ok_or("no master")?;
        let mut theme = master.theme.clone();
        theme.colors[..2].copy_from_slice(&[0xFFF7E8, 0x7A1022]);
        Ok(vec![SlideOp::SetTheme {
            master: *id,
            theme: Box::new(theme),
        }])
    }

    fn save(&self, about: &TemplateAbout, _: &Presentation) -> Result<String, String> {
        self.0.borrow_mut().push(about.clone());
        Ok("own".into())
    }
}

#[test]
fn a_template_gives_its_look_and_the_text_stays() {
    let (pres, id) = deck();
    let shelf = Shelf::default();
    let mut list = Suggestions::new();
    let mut tools = SlideTools::new(pres.clone(), &mut list, "AI").with_templates(&shelf);
    let listed = tools.call("list_templates", "{}").unwrap();
    assert_eq!(listed["templates"][0]["good_for"], "wedding, engagement");
    let answer = tools
        .call("use_template", r#"{"template": "wedding"}"#)
        .unwrap();
    assert_eq!(answer["layouts"][1]["name"], "Title and Content");
    let new = tools.scratch().clone();
    let master = new.masters.values().next().unwrap();
    assert_eq!(master.theme.colors[..2], [0xFFF7E8, 0x7A1022]);
    assert_eq!(new.slide(id).unwrap().title().as_deref(), Some("चिया"));

    // It must say what it is for, and never replaces one that is there.
    let bare = tools.call(
        "save_template",
        r#"{"name": "New", "description": "Nice", "good_for": ["x"]}"#,
    );
    assert!(bare.unwrap_err().contains("for whom"));
    let mine = |name: &str| serde_json::to_string(&about(name, &["trek"])).unwrap();
    assert!(
        tools
            .call("save_template", &mine("wedding"))
            .unwrap_err()
            .contains("another name")
    );
    tools.call("save_template", &mine("Trek")).unwrap();
    assert_eq!(shelf.0.borrow()[0].name, "Trek");

    let (mut real, mut history) = (pres.clone(), History::new());
    list.accept_all(&mut real, &mut history).unwrap();
    assert_eq!(real, new);
    history.undo(&mut real).unwrap();
    assert_eq!(real, pres);
}

/// Contents that Nexis lays out by itself, in a presentation just begun.
#[test]
fn a_slide_shows_blocks_in_the_design_there_is() {
    let (mut pres, _) = ed_pptx::blank().unwrap();
    let blank = pres.slide_ids()[0];
    let slides = json!({"slides": [
        {"title": "Three steps to good tea", "notes": "Pour slowly.", "show": {"kind": "steps",
            "items": [{"head": "Boil", "text": "Fresh water"}, {"head": "Pour"}, {"head": "Wait", "text": "4 minutes"}]}},
        {"title": "Sales grew by half", "content": ["Mostly in March"], "show": {"kind": "chart", "type": "col",
            "names": ["Jan", "Feb", "Mar"], "series": [{"name": "Tea", "values": [20, 22, 30]}], "source": "Shop"}},
    ]});
    let (new, answers) = run(&pres, &[("add_slide", slides)]);
    // The untouched first slide makes way.
    let ids = new.slide_ids();
    assert_eq!((ids.len(), ids.contains(&blank)), (2, false));
    assert_eq!(answers[0]["slides"][0]["number"], 1);
    let all = |i: usize| {
        let shapes = new
            .slide(ids[i])
            .unwrap()
            .shapes
            .iter()
            .flat_map(|s| s.flattened());
        shapes.collect::<Vec<Shape>>()
    };
    let words: Vec<String> = all(0)
        .iter()
        .filter_map(|s| Some(s.text()?.to_plain()))
        .collect();
    for word in ["Three steps to good tea", "Boil", "4 minutes"] {
        assert!(words.iter().any(|w| w.contains(word)), "{word}: {words:?}");
    }
    let notes = new.slide(ids[0]).unwrap().notes.as_deref();
    assert_eq!(notes, Some("Pour slowly."));
    assert!(all(1).iter().any(|s| s.chart.is_some()));
    // What cannot be read says what each kind takes.
    let wrong = json!({"slides": [{"title": "X", "show": {"kind": "pyramid"}}]});
    let error = refused(&pres, "add_slide", wrong);
    assert!(error.contains("cards, steps"), "{error}");
    // Asking for ids changes no slide.
    pres.new_slide_id();
}

#[test]
fn one_answer_is_put_together_by_slide() {
    let (pres, id) = deck();
    let mut list = Suggestions::new();
    let mut tools = SlideTools::new(pres.clone(), &mut list, "AI");
    let mut call = |name: &str, args: Value| tools.call(name, &args.to_string()).unwrap();
    call(
        "draw",
        json!({"slide": id.0, "name": "Sun", "shapes": [{"circle": [800, 100, 50]}]}),
    );
    let two = json!({"slides": [{"title": "One"}, {"title": "Two"}]});
    let made = call("add_slide", two);
    call(
        "set_background",
        json!({"layout": "master", "fill": "light2"}),
    );
    let one = made["slides"][0]["slide"].clone();
    call("set_background", json!({"slide": one, "fill": "accent1"}));
    call(
        "draw",
        json!({"slide": id.0, "name": "Moon", "shapes": [{"circle": [100, 100, 50]}]}),
    );
    let shown = tools.scratch().clone();

    let mut list = by_slide(&pres, list);
    let labels: Vec<&str> = list.iter().map(|s| s.label()).collect();
    let expected = [
        "Set the background of all slides",
        "Slide 1 \u{201c}चिया\u{201d}: 2 changes",
        "Add slide 2 \u{201c}One\u{201d}",
        "Add slide 3 \u{201c}Two\u{201d}",
    ];
    assert_eq!(labels, expected);
    let counts: Vec<usize> = list.iter().map(|s| slides_of(&shown, s).len()).collect();
    assert_eq!(counts, [3, 1, 1, 1]);
    // Together they are what the model had, and one step to undo.
    let (mut real, mut history) = (pres.clone(), History::new());
    list.accept_all(&mut real, &mut history).unwrap();
    assert_eq!(real, shown);
    history.undo(&mut real).unwrap();
    assert_eq!(real, pres);
}

/// What a real model did on 2026-12-23: a kind without its contents, eight
/// times, as the empty slides were taken without a word.
#[test]
fn a_block_without_contents_is_refused_with_an_example() {
    let (pres, _) = deck();
    for kind in [
        "cards", "steps", "list", "circle", "timeline", "numbers", "table", "chart", "plan",
        "quote",
    ] {
        let args = json!({"slides": [{"title": "Sales", "show": {"kind": kind}}]});
        let error = refused(&pres, "add_slide", args);
        assert!(error.contains("no contents"), "{kind}: {error}");
        // The example itself works.
        let example = error
            .split_once("such as ")
            .unwrap()
            .1
            .trim_end_matches('.');
        let example = example.split(". No slide").next().unwrap();
        let show: Value = serde_json::from_str(example).unwrap();
        let args = json!({"slides": [{"title": "Sales", "show": show}]});
        run(&pres, &[("add_slide", args)]);
    }
}

#[test]
fn every_field_of_a_block_is_declared() {
    let tools = slide_definitions();
    let tool = tools
        .iter()
        .find(|t| t.function.name == "add_slide")
        .unwrap();
    let slide = &tool.function.parameters["properties"]["slides"]["items"]["properties"];
    let show = &slide["show"]["properties"];
    for name in [
        "items", "names", "series", "rows", "periods", "tasks", "text", "by",
    ] {
        assert!(show[name].is_object(), "{name}");
    }
    assert!(slide["replace"].is_object());
}

#[test]
fn a_slide_takes_the_place_of_another_and_advice_comes_once() {
    let (pres, _) = deck();
    let count = pres.slide_ids().len();
    let old = pres.slide_ids()[0].0;
    let mut eyes = Asked::default();
    let mut list = Suggestions::new();
    let mut tools = SlideTools::new(pres.clone(), &mut list, "AI").with_eyes(&mut eyes, true);
    let show = json!({"kind": "steps", "items": [{"head": "Dig"}, {"head": "Plant"}]});
    let mut call = |args: Value| tools.call("add_slide", &args.to_string()).unwrap();
    let first = call(json!({"slides": [{"title": "New", "show": show, "replace": old}]}));
    assert_eq!(
        (&first["number"], &first["problems"]),
        (&json!(1), &json!(["Too dark."]))
    );
    assert_eq!(first["could_be_better"], json!(["Much room is left."]));
    // Once more in its place: what is wrong is said again, advice is not.
    let again =
        call(json!({"slides": [{"title": "Newer", "show": show, "replace": first["slide"]}]}));
    assert_eq!(again["problems"], json!(["Too dark."]));
    assert!(again.get("could_be_better").is_none());
    let now = tools.scratch();
    assert_eq!(now.slide_ids().len(), count);
    assert_eq!(
        now.slide(now.slide_ids()[0]).unwrap().title().unwrap(),
        "Newer"
    );
}

#[test]
fn a_number_at_the_corner_of_its_card_is_not_hidden() {
    let (pres, slide) = deck();
    let shapes = json!({"slide": slide.0, "shapes": [
        {"kind": "ellipse", "box": [60, 200, 64, 64], "paragraphs": ["1"]},
        {"kind": "rounded", "box": [60, 240, 260, 200]},
        {"kind": "text", "box": [80, 300, 220, 60], "paragraphs": ["Dig the hole"]},
    ]});
    let (new, _) = run(&pres, &[("add_shapes", shapes)]);
    let all = new.slide(slide).unwrap();
    let names: Vec<&str> = all
        .shapes
        .iter()
        .rev()
        .take(3)
        .map(|s| s.name.as_str())
        .collect();
    // From the front: the number, the text, the card.
    assert!(
        names[0].ends_with(" 1") && names[1].ends_with(" 3") && names[2].ends_with(" 2"),
        "{names:?}"
    );
}

/// The wedding of 2026-12-23: the model named the one empty slide in all
/// three, and lost them all, again and again.
#[test]
fn a_wrong_slide_does_not_take_the_others_with_it() {
    let (pres, _) = ed_pptx::blank().unwrap();
    let old = pres.slide_ids()[0].0;
    let shelf = Shelf::default();
    let mut list = Suggestions::new();
    let mut tools = SlideTools::new(pres, &mut list, "AI")
        .with_templates(&shelf)
        .about("Slides for my cousin's wedding, three slides.");
    let cards = json!({"kind": "cards", "items": [{"head": "When"}, {"head": "Where"}]});
    let args = json!({"slides": [
        {"layout": "Title Slide", "replace": old},
        {"title": "The day", "show": cards, "replace": old},
        {"title": "Thank you", "content": [["With love"], ["R.S.V.P. by May"]], "replace": old},
    ]});
    let done = tools.call("add_slide", &args.to_string()).unwrap();
    let failed = done["not_made"].as_array().unwrap();
    assert!(
        failed.len() == 1 && failed[0].as_str().unwrap().contains("Slide 1 of the list"),
        "{done}"
    );
    // It says which template fits, so that no list is needed.
    assert_eq!(done["no_design_yet"]["fitting"][0]["id"], "w1");
    let titles = |tools: &SlideTools| -> Vec<String> {
        let pres = tools.scratch();
        let all = pres.slide_ids().iter();
        all.map(|id| pres.slide(*id).unwrap().title().unwrap_or_default())
            .collect()
    };
    assert_eq!(titles(&tools), ["The day", "Thank you"]);
    // The first once more, whole and with the old number: nothing is lost.
    tools.call("use_template", r#"{"template": "w1"}"#).unwrap();
    let args = json!({"slides": [{"title": "Sita and Ram", "replace": old}]});
    let done = tools.call("add_slide", &args.to_string()).unwrap();
    assert!(done.get("no_design_yet").is_none(), "{done}");
    assert_eq!(titles(&tools), ["The day", "Thank you", "Sita and Ram"]);
    // A number where an id is asked for.
    tools.call("delete_slide", r#"{"slide": 2}"#).unwrap();
    assert_eq!(titles(&tools), ["The day", "Sita and Ram"]);
}

#[test]
fn a_request_in_other_words_is_sent_to_the_list() {
    let (pres, _) = ed_pptx::blank().unwrap();
    let shelf = Shelf::default();
    let add = r#"{"slides": [{"title": "One"}]}"#;
    for (request, id) in [
        ("A talk for my school", Some("l1")),
        ("Weddings in Nepal", Some("w1")),
        ("Slides, please", None),
    ] {
        let mut list = Suggestions::new();
        let mut tools = SlideTools::new(pres.clone(), &mut list, "AI")
            .with_templates(&shelf)
            .about(request);
        let done = tools.call("add_slide", add).unwrap();
        let hint = &done["no_design_yet"];
        match id {
            Some(id) => assert_eq!(hint["fitting"][0]["id"], id, "{request}"),
            None => assert!(hint.as_str().unwrap().contains("list_templates")),
        }
    }
}

/// A model wrote `"replace": 0` for "none", got an error for each such slide
/// and gave the title of one slide to the text of another.
#[test]
fn what_a_model_leaves_out_of_a_slide_is_understood() {
    let (pres, _) = ed_pptx::blank().unwrap();
    let old = pres.slide_ids()[0].0;
    let mut eyes = Asked::default();
    let mut list = Suggestions::new();
    let mut tools = SlideTools::new(pres, &mut list, "AI").with_eyes(&mut eyes, false);
    let steps = json!({"kind": "steps", "items": [{"head": "Light"}, {"head": "Water"}]});
    let text = [
        "Every food chain starts with a leaf.",
        "Name the gas a leaf takes in.",
    ];
    let args = json!({"slides": [
        {"title": "How a leaf makes food", "content": [["Class 8"]], "replace": old},
        {"show": steps, "notes": "Draw a leaf.", "replace": 0},
        {"title": "Four steps in the leaf", "content": [text], "replace": 0},
        {"title": "It feeds us all", "content": [text], "replace": 0},
    ]});
    let made = tools.call("add_slide", &args.to_string()).unwrap();
    assert!(made.get("not_made").is_none(), "{made}");
    let slides = made["slides"].as_array().unwrap();
    assert_eq!(slides.len(), 4);
    let layout = |tools: &SlideTools, i: usize| {
        let pres = tools.scratch();
        let slide = pres.slide(pres.slide_ids()[i]).unwrap();
        pres.layouts[&slide.layout].name.clone()
    };
    assert_eq!(layout(&tools, 0), "Title Slide");
    // The steps have a place that waits for the title.
    assert_eq!(slides[1]["shapes"][0]["place"], "title");
    let says = |slide: &Value, words: &str| slide["problems"].to_string().contains(words);
    assert!(says(&slides[2], "the same as on slide 4"), "{made}");
    assert!(
        says(&slides[2], "promises 4, and the slide has only 2"),
        "{made}"
    );
    assert!(says(&slides[3], "the same as on slide 3") && !says(&slides[3], "promises"));

    // Only notes: the slide stays as it is.
    let id = slides[2]["slide"].clone();
    let args = json!({"slides": [{"replace": id, "notes": "Ask the class."}]});
    let done = tools.call("add_slide", &args.to_string()).unwrap();
    assert_eq!(done["notes_changed"], json!([3]), "{done}");
    // New contents without a title and notes: both stay.
    let four = ["Light", "Water", "Air", "Sugar"].map(|h| json!({"head": h}));
    let args = json!({"slides": [{"replace": id, "show": {"kind": "steps", "items": four}}]});
    let done = tools.call("add_slide", &args.to_string()).unwrap();
    assert_eq!(done["number"], 3, "{done}");
    assert!(!says(&done, "promises") && !says(&done, "same"), "{done}");
    // The first of several slides opens them, also when it is made anew.
    let first = tools.scratch().slide_ids()[0].0;
    let args = json!({"slides": [{"content": [["Class 8 Science"]], "replace": first}]});
    tools.call("add_slide", &args.to_string()).unwrap();
    assert_eq!(layout(&tools, 0), "Title Slide");
    let pres = tools.scratch();
    let slide = pres.slide(pres.slide_ids()[2]).unwrap();
    assert_eq!(slide.title().as_deref(), Some("Four steps in the leaf"));
    assert_eq!(slide.notes.as_deref(), Some("Ask the class."));
    assert_eq!(pres.slide_ids().len(), 4);
}

#[test]
fn a_figure_of_many_words_is_divided() {
    let (pres, _) = ed_pptx::blank().unwrap();
    let show =
        json!({"kind": "numbers", "items": [{"value": "38 lakh rupees in Q4"}, {"value": "+90%"}]});
    let args = json!({"slides": [{"title": "Sales", "show": show}]});
    let (new, answers) = run(&pres, &[("add_slide", args)]);
    let slide = new.slide(new.slide_ids()[0]).unwrap();
    let shapes = slide.shapes.iter().flat_map(|s| s.flattened());
    let words: Vec<String> = shapes.filter_map(|s| Some(s.text()?.to_plain())).collect();
    for word in ["38", "lakh rupees in Q4", "+90%"] {
        assert!(words.iter().any(|w| w == word), "{word}: {words:?}");
    }
    let notes = answers[0]["notes"].to_string();
    assert!(
        notes.contains("+90%") && notes.contains("no words"),
        "{notes}"
    );
}

#[test]
fn sentences_without_headings_leave_no_empty_boxes() {
    let (pres, _) = ed_pptx::blank().unwrap();
    for kind in ["list", "cards", "steps"] {
        let show = json!({"kind": kind, "items": [{"text": "Plants use sunlight."}, {"text": "Leaves are green."}]});
        let args = json!({"slides": [{"title": "Light", "show": show}]});
        let (new, _) = run(&pres, &[("add_slide", args)]);
        let slide = new.slide(new.slide_ids()[0]).unwrap();
        let shapes = slide.shapes.iter().flat_map(|s| s.flattened());
        let texts: Vec<String> = shapes
            .filter(|s| s.name.starts_with("Heading"))
            .filter_map(|s| Some(s.text()?.to_plain()))
            .collect();
        assert!(texts.iter().all(|t| !t.is_empty()), "{kind}: {texts:?}");
    }
}

/// The calls of a lesson that opened with a page of contents: the slide to
/// replace and what is to stand there came as two entries.
#[test]
fn a_deck_opens_with_a_title_page_however_it_comes_there() {
    let layout = |tools: &SlideTools, i: usize| {
        let pres = tools.scratch();
        let slide = pres.slide(pres.slide_ids()[i]).unwrap();
        (
            pres.layouts[&slide.layout].name.clone(),
            slide.title().unwrap_or_default(),
        )
    };
    let opens = (
        "Title Slide".to_owned(),
        "How a plant makes its food".to_owned(),
    );
    let cards = json!({"kind": "cards", "items": [{"head": "Sunlight"}, {"head": "Water"}]});
    let page = json!({"title": "How a plant makes its food", "content": [["Class 8 Science"]]});

    let (pres, _) = ed_pptx::blank().unwrap();
    let old = pres.slide_ids()[0].0;
    let mut list = Suggestions::new();
    let mut tools = SlideTools::new(pres.clone(), &mut list, "AI").about("A lesson, four slides");
    let args = json!({"slides": [{"replace": old}, {"title": "What a leaf needs", "show": cards},
        {"title": "Two steps", "show": cards}]});
    let made = tools.call("add_slide", &args.to_string()).unwrap();
    assert!(
        made["not_made"][0]
            .as_str()
            .unwrap()
            .contains("still empty"),
        "{made}"
    );
    let args = json!({"slides": [{"replace": old}, page]});
    let made = tools.call("add_slide", &args.to_string()).unwrap();
    assert!(made.get("not_made").is_none(), "{made}");
    assert_eq!(layout(&tools, 0), opens);
    assert_eq!(tools.scratch().slide_ids().len(), 3);

    // As it came in the trial: made at the end, moved to the front.
    let mut list = Suggestions::new();
    let mut tools = SlideTools::new(pres, &mut list, "AI").about("A lesson, four slides");
    let args = json!({"slides": [{"title": "What a leaf needs", "show": cards}, {"title": "Two steps", "show": cards}]});
    tools.call("add_slide", &args.to_string()).unwrap();
    let made = tools
        .call("add_slide", &json!({"slides": [page]}).to_string())
        .unwrap();
    assert_eq!(layout(&tools, 2).0, "Title and Content");
    tools
        .call(
            "move_slides",
            &json!({"slides": [made["slide"]], "after": 0}).to_string(),
        )
        .unwrap();
    assert_eq!(layout(&tools, 0), opens);
    let first = tools
        .scratch()
        .slide(tools.scratch().slide_ids()[0])
        .unwrap();
    let texts: Vec<String> = first
        .shapes
        .iter()
        .filter_map(|s| Some(s.text()?.to_plain()))
        .collect();
    assert_eq!(texts, ["How a plant makes its food", "Class 8 Science"]);
    // A slide with real contents is no title page.
    tools
        .call("delete_slide", &json!({"slide": made["slide"]}).to_string())
        .unwrap();
    assert_eq!(layout(&tools, 0).1, "What a leaf needs");
}
