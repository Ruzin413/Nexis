use std::sync::Arc;

use super::*;
use crate::doc::{Link, ThemeFonts};

pub(crate) fn theme_color(color: ThemeColor) -> Color {
    Color::Theme {
        color,
        tint: None,
        shade: None,
    }
}

fn level(size: u32, margin: Emu) -> Option<LevelStyle> {
    Some(LevelStyle {
        para: SlideParaFormat {
            margin_left: Some(margin),
            indent: Some(-228_600),
            bullet: Some(Bullet::Char("•".into())),
            ..SlideParaFormat::default()
        },
        chars: CharFormat {
            size: Some(size),
            ..CharFormat::default()
        },
    })
}

fn placeholder(id: ShapeId, kind: PlaceholderKind, index: u32, t: Option<Transform>) -> Shape {
    let mut s = Shape::new(
        id,
        kind.name(),
        ShapeKind::Auto(AutoShape {
            geometry: Geometry::Rect,
            text: Some(TextBody::default()),
            text_box: false,
            connector: false,
        }),
    );
    s.placeholder = Some(Placeholder { kind, index });
    s.transform = t;
    s
}

pub(crate) struct Sample {
    pub pres: Presentation,
    pub slide: SlideId,
    pub title: ShapeId,
    pub body: ShapeId,
    pub text_box: ShapeId,
    pub table: ShapeId,
    pub picture: ShapeId,
    pub chart: ShapeId,
    pub layout: LayoutId,
    pub blank: LayoutId,
}

/// A master with title and body styles, a "Title and Content" layout and a
/// blank one, and two slides: the first with a title, a two-level body, a
/// styled text box, a table, a picture and a chart; the second empty, in a
/// second section.
pub(crate) fn sample() -> Sample {
    let mut pres = Presentation::new(SlideSize::WIDESCREEN);
    pres.media.insert(
        "/ppt/media/image1.png".into(),
        Media {
            content_type: "image/png".into(),
            bytes: Arc::from(&b"png"[..]),
        },
    );
    pres.default_text.levels[0] = level(36, 0);
    let theme = Theme {
        major: ThemeFonts {
            latin: "Caladea".into(),
            ..ThemeFonts::default()
        },
        minor: ThemeFonts {
            latin: "Carlito".into(),
            cs: "Noto Sans Devanagari".into(),
            ..ThemeFonts::default()
        },
        ..Theme::default()
    };
    let mut master = Master::new(theme);
    master.background = Background::Solid(theme_color(ThemeColor::Background1));
    master.title_style.levels[0] = Some(LevelStyle {
        para: SlideParaFormat {
            align: Some(Align::Left),
            ..SlideParaFormat::default()
        },
        chars: CharFormat {
            size: Some(88),
            font: Some(FontRef::Theme(ThemeFont::MajorAscii)),
            color: Some(theme_color(ThemeColor::Text1)),
            ..CharFormat::default()
        },
    });
    master.body_style.levels[0] = level(56, 228_600);
    master.body_style.levels[1] = level(48, 685_800);
    master.other_style.levels[0] = level(36, 0);
    let ids: Vec<ShapeId> = (0..2).map(|_| pres.new_shape_id()).collect();
    master.shapes = vec![
        placeholder(
            ids[0],
            PlaceholderKind::Title,
            0,
            Some(Transform::new(838_200, 365_125, 10_515_600, 1_325_563)),
        ),
        placeholder(
            ids[1],
            PlaceholderKind::Body,
            1,
            Some(Transform::new(838_200, 1_825_625, 10_515_600, 4_351_338)),
        ),
    ];
    let master = pres.add_master(master);

    let mut title_ph = placeholder(pres.new_shape_id(), PlaceholderKind::Title, 0, None);
    // The layout makes level-1 title text centred and red.
    if let ShapeKind::Auto(a) = &mut title_ph.kind {
        let t = a.text.as_mut().unwrap();
        t.list_style.levels[0] = Some(LevelStyle {
            para: SlideParaFormat {
                align: Some(Align::Center),
                ..SlideParaFormat::default()
            },
            chars: CharFormat {
                color: Some(Color::Rgb(0xC00000)),
                ..CharFormat::default()
            },
        });
        t.props.anchor = Some(TextAnchor::Bottom);
    }
    let body_ph = placeholder(
        pres.new_shape_id(),
        PlaceholderKind::Object,
        1,
        Some(Transform::new(1_000_000, 2_000_000, 5_000_000, 3_000_000)),
    );
    let layout = pres
        .add_layout(Layout {
            name: "Title and Content".into(),
            kind: Some("obj".into()),
            master,
            background: Background::Inherit,
            shapes: vec![title_ph, body_ph],
            show_master_shapes: true,
            color_map: None,
            source: None,
        })
        .unwrap();
    let blank = pres
        .add_layout(Layout {
            name: "Blank".into(),
            kind: Some("blank".into()),
            master,
            background: Background::Solid(Color::Rgb(0x112233)),
            shapes: Vec::new(),
            show_master_shapes: true,
            color_map: Some(ColorMap {
                background1: ThemeColor::Dark1,
                text1: ThemeColor::Light1,
                ..ColorMap::default()
            }),
            source: None,
        })
        .unwrap();

    let mut slide = Slide::new(layout);
    let title = pres.new_shape_id();
    let mut t = placeholder(title, PlaceholderKind::Title, 0, None);
    if let ShapeKind::Auto(a) = &mut t.kind {
        a.text = Some(TextBody::plain("Hello नमस्ते"));
    }
    let body = pres.new_shape_id();
    let mut b = placeholder(body, PlaceholderKind::Object, 1, None);
    if let ShapeKind::Auto(a) = &mut b.kind {
        let mut text = TextBody::plain("first\nsecond क्ष");
        text.paragraphs[1].format.level = Some(1);
        text.paragraphs[0].text.spans[0].format.bold = Some(true);
        a.text = Some(text);
    }
    let text_box = pres.new_shape_id();
    let mut tb = Shape::text_box(
        text_box,
        Transform::new(100, 200, 3_000_000, 400_000),
        "styled",
    );
    tb.style = Some(ShapeStyle {
        fill_ref: 1,
        fill_color: Some(theme_color(ThemeColor::Accent1)),
        line_ref: 2,
        line_color: Some(Color::Theme {
            color: ThemeColor::Accent1,
            tint: None,
            shade: Some(128),
        }),
        font_major: Some(false),
        font_color: Some(theme_color(ThemeColor::Background1)),
        ..ShapeStyle::default()
    });
    let table = pres.new_shape_id();
    let mut tab = Shape::new(
        table,
        "Table 1",
        ShapeKind::Table(SlideTable {
            columns: vec![2_000_000, 2_000_000],
            rows: vec![
                SlideRow {
                    height: 370_840,
                    cells: vec![SlideCell::new("a1"), SlideCell::new("b1")],
                },
                SlideRow {
                    height: 370_840,
                    cells: vec![SlideCell::new("a2 नेपाल"), SlideCell::new("")],
                },
            ],
            style: None,
            options: vec!["firstRow".into()],
        }),
    );
    tab.transform = Some(Transform::new(0, 3_000_000, 4_000_000, 741_680));
    let picture = pres.new_shape_id();
    let mut pic = Shape::new(
        picture,
        "Picture 1",
        ShapeKind::Picture(Picture {
            media: "/ppt/media/image1.png".into(),
            crop: Crop {
                left: 10_000,
                ..Crop::default()
            },
            clip: None,
        }),
    );
    pic.transform = Some(Transform::new(5_000_000, 0, 1_000_000, 1_000_000));
    let chart = pres.new_shape_id();
    let mut ch = Shape::new(
        chart,
        "Chart 1",
        ShapeKind::Opaque(Opaque {
            kind: "chart".into(),
            text: String::new(),
            raw: Arc::from("<p:graphicFrame/>"),
        }),
    );
    ch.transform = Some(Transform::new(6_000_000, 0, 3_000_000, 2_000_000));
    slide.shapes = vec![t, b, tb, tab, pic, ch];
    slide.notes = Some("speaker notes".into());
    let first = pres.push_slide(slide).unwrap();
    pres.push_slide(Slide::new(blank)).unwrap();
    assert!(pres.set_sections(vec![
        ("Intro".into(), "{A}".into(), 1),
        ("Rest".into(), "{B}".into(), 1),
    ]));
    Sample {
        pres,
        slide: first,
        title,
        body,
        text_box,
        table,
        picture,
        chart,
        layout,
        blank,
    }
}

/// Equal to within one step in each channel.
pub(crate) fn near(a: u32, b: u32) -> bool {
    [16, 8, 0]
        .iter()
        .all(|s| ((a >> s) & 0xFF).abs_diff((b >> s) & 0xFF) <= 1)
}

#[test]
fn placeholders_take_their_place_from_layout_then_master() {
    let s = sample();
    // The body has no transform; the layout's placeholder has one.
    assert_eq!(
        s.pres.shape_transform(s.slide, s.body),
        Some(Transform::new(1_000_000, 2_000_000, 5_000_000, 3_000_000))
    );
    // Neither the slide's nor the layout's title has one; the master's has.
    assert_eq!(
        s.pres.shape_transform(s.slide, s.title),
        Some(Transform::new(838_200, 365_125, 10_515_600, 1_325_563))
    );
    assert_eq!(
        s.pres.shape_transform(s.slide, s.text_box),
        Some(Transform::new(100, 200, 3_000_000, 400_000))
    );
    assert_eq!(s.pres.inherited(s.slide, s.text_box).len(), 0);
}

#[test]
fn title_text_comes_through_master_and_layout() {
    let s = sample();
    let loc = TextLoc::shape(s.slide, s.title);
    let c = s.pres.char_format(loc.at(0, 0)).unwrap();
    assert_eq!(c.size, 88);
    assert_eq!(c.font, "Caladea");
    // The layout's red wins over the master's text colour.
    assert_eq!(c.color, Some(0xC00000));
    assert!(!c.bold);
    let p = s.pres.para_format(loc, 0).unwrap();
    assert_eq!(p.align, Align::Center);
    assert_eq!(p.bullet, None);
    let body = s.pres.body_props(s.slide, s.title);
    assert_eq!(body.anchor, Some(TextAnchor::Bottom));
    assert_eq!(body.inset_left, Some(91_440));
}

#[test]
fn body_levels_use_the_master_body_style() {
    let s = sample();
    let loc = TextLoc::shape(s.slide, s.body);
    let first = s.pres.char_format(loc.at(0, 0)).unwrap();
    assert_eq!(first.size, 56);
    assert!(first.bold);
    assert_eq!(first.font, "Carlito");
    assert_eq!(first.font_cs, "Noto Sans Devanagari");
    // Text 1 is Dark 1 under the default colour map: black.
    assert_eq!(first.color, Some(0x000000));
    let second = s.pres.char_format(loc.at(1, 3)).unwrap();
    assert_eq!(second.size, 48);
    assert!(!second.bold);
    let p = s.pres.para_format(loc, 1).unwrap();
    assert_eq!(p.level, 1);
    assert_eq!(p.margin_left, 685_800);
    assert_eq!(p.indent, -228_600);
    assert_eq!(p.bullet, Some(Bullet::Char("•".into())));
    // Inside a character is not a position.
    assert!(matches!(
        s.pres.char_format(loc.at(1, "second क्ष".len() - 1)),
        Err(SlideError::BadOffset { .. })
    ));
}

#[test]
fn shape_style_gives_font_fill_and_outline() {
    let s = sample();
    let loc = TextLoc::shape(s.slide, s.text_box);
    let c = s.pres.char_format(loc.at(0, 0)).unwrap();
    // fontRef: body font, Background 1 = white.
    assert_eq!(c.color, Some(0xFFFFFF));
    assert_eq!(c.font, "Carlito");
    // Text boxes take the master's other style.
    assert_eq!(c.size, 36);
    assert_eq!(
        s.pres.shape_fill(s.slide, s.text_box),
        Paint::Solid(0x4472C4)
    );
    // Accent 1 at half its luminance is Office's "Accent 1, Darker 50%",
    // 1F3864, to within one step per channel (the model keeps the shade
    // in 255ths, the file in 100,000ths); width from line style 2.
    let (paint, width) = s.pres.shape_outline(s.slide, s.text_box);
    assert_eq!(width, 12_700);
    let Paint::Solid(rgb) = paint else {
        panic!("{paint:?}")
    };
    assert!(near(rgb, 0x1F3864), "{rgb:06X}");
    assert_eq!(s.pres.shape_fill(s.slide, s.picture), Paint::None);
}

#[test]
fn table_cells_and_backgrounds() {
    let s = sample();
    let loc = TextLoc::cell(s.slide, s.table, 1, 0);
    assert_eq!(s.pres.text(loc).unwrap().to_plain(), "a2 नेपाल");
    assert_eq!(s.pres.char_format(loc.at(0, 0)).unwrap().size, 36);
    assert!(s.pres.text(TextLoc::cell(s.slide, s.table, 2, 0)).is_none());
    assert!(s.pres.text(TextLoc::shape(s.slide, s.chart)).is_none());

    assert_eq!(
        s.pres.background(s.slide),
        Background::Solid(theme_color(ThemeColor::Background1))
    );
    let second = s.pres.slide_ids()[1];
    assert_eq!(
        s.pres.background(second),
        Background::Solid(Color::Rgb(0x112233))
    );
    // The blank layout swaps text and background: Text 1 is Light 1.
    assert_eq!(
        s.pres.rgb(second, &theme_color(ThemeColor::Text1)),
        0xFFFFFF
    );
    assert_eq!(s.pres.rgb(s.slide, &theme_color(ThemeColor::Text1)), 0);
}

#[test]
fn titles_sections_and_links() {
    let s = sample();
    let slide = s.pres.slide(s.slide).unwrap();
    assert_eq!(slide.title().as_deref(), Some("Hello नमस्ते"));
    let sections = s.pres.sections();
    assert_eq!(sections.len(), 2);
    assert_eq!(sections[1].0.name, "Rest");
    assert_eq!(sections[1].1, 1..2);
    assert_eq!(s.pres.section_of(1), Some(1));
    assert_eq!(s.pres.section_for_insert(0), Some(0));
    assert_eq!(s.pres.section_for_insert(2), Some(1));

    let mut pres = s.pres.clone();
    assert!(!pres.set_sections(vec![("x".into(), "{C}".into(), 3)]));
    assert!(pres.set_sections(Vec::new()));
    assert_eq!(pres.section_for_insert(1), None);

    let f = CharFormat {
        link: Some(Link {
            url: Some("https://example.com/".into()),
            ..Link::default()
        }),
        ..CharFormat::default()
    };
    let r = s.pres.resolve_char(TextLoc::shape(s.slide, s.body), 0, &f);
    assert_eq!(r.link, f.link);
}

#[test]
fn checks_refuse_bad_content() {
    let mut s = sample();
    let mut slide = Slide::new(s.layout);
    let id = s.pres.new_shape_id();
    slide
        .shapes
        .push(Shape::text_box(id, Transform::default(), "a"));
    slide
        .shapes
        .push(Shape::text_box(id, Transform::default(), "b"));
    assert_eq!(s.pres.push_slide(slide), Err(SlideError::IdInUse(id.0)));

    let mut slide = Slide::new(s.blank);
    let mut tb = Shape::text_box(s.pres.new_shape_id(), Transform::default(), "");
    if let ShapeKind::Auto(a) = &mut tb.kind {
        a.text.as_mut().unwrap().paragraphs[0]
            .text
            .push_str("page\u{C}break", CharFormat::default());
    }
    slide.shapes.push(tb);
    assert_eq!(s.pres.push_slide(slide), Err(SlideError::BadChar('\u{C}')));
    let mut slide = Slide::new(LayoutId(999));
    slide.shapes.clear();
    assert_eq!(
        s.pres.push_slide(slide),
        Err(SlideError::NoLayout(LayoutId(999)))
    );
    let mut empty = TextBody::default();
    empty.paragraphs.clear();
    assert_eq!(empty.check(), Err(SlideError::EmptyBody));
}
