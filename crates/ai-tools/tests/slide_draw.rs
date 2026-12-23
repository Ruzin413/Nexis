//! Drawings, backgrounds and layouts: what the model sends against known
//! places and looks, on slides and on what all slides follow.

use ed_ai_tools::{Seen, SlideEyes, SlideTools, slide_definitions};
use ed_model::doc::{Color, Theme, ThemeColor};
use ed_model::history::History;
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
            json!({"name": "X", "shapes": [{"rect": [0, 0, 9, 9]}]}),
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

/// Every token of the descriptions is paid for in each round.
#[test]
fn the_descriptions_stay_short() {
    let all = slide_definitions();
    let size = |names: &[&str]| -> usize {
        let some = all
            .iter()
            .filter(|d| names.contains(&d.function.name.as_str()));
        some.map(|d| serde_json::to_string(d).unwrap().len()).sum()
    };
    let new = size(&["draw", "set_background", "design_layouts", "look"]);
    let whole: usize = serde_json::to_string(&all).unwrap().len();
    println!("descriptions: {whole} bytes, {new} of them for design");
    // About four bytes are a token.
    assert!(new < 6_500, "{new}");
}
