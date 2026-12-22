use super::*;
use ed_render::{Glyph, GradientLine, rect_path};

const WHITE: Color = Color(0xffffffff);
const BLACK: Color = Color(0x000000ff);
const RED: Color = Color(0xff0000ff);

/// A picture of two pixels, red and blue, and a square as every glyph.
struct Two;

impl Sources for Two {
    fn picture(&mut self, _: &str, _: f32, _: f32) -> Option<Picture> {
        Picture::from_rgba(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255])
    }
    fn outline(&mut self, _: FontId, _: u32, size: f32) -> Vec<PathCmd> {
        rect_path(Rect::new(0.0, -size, size, size))
    }
}

fn area(width: usize, height: usize) -> Area {
    Area {
        left: 0,
        top: 0,
        width,
        height,
    }
}

fn drawn_in(items: &[Item], area: Area) -> Canvas {
    let mut canvas = Canvas::new(area, WHITE);
    Artist::default().draw(items, &Affine::IDENTITY, &mut canvas, &mut Two);
    canvas
}

/// The rows of the red or grey value of each pixel.
fn reds(canvas: &Canvas) -> Vec<Vec<u8>> {
    let rows = canvas.pixels.chunks(canvas.area.width);
    rows.map(|row| row.iter().map(|p| p[0]).collect()).collect()
}

fn path(cmds: Vec<PathCmd>, stroke: Option<f32>) -> Item {
    Item::Path {
        cmds,
        color: BLACK,
        stroke,
    }
}

fn fill(points: &[(f32, f32)]) -> Item {
    let mut cmds = vec![PathCmd::MoveTo(Point::new(points[0].0, points[0].1))];
    let rest = points[1..].iter();
    cmds.extend(rest.map(|&(x, y)| PathCmd::LineTo(Point::new(x, y))));
    path(cmds, None)
}

#[test]
fn rectangles_and_thin_lines_fall_on_whole_pixels() {
    let rect = |x, w| Item::Rect {
        rect: Rect::new(x, 0.0, w, 1.0),
        color: BLACK,
    };
    // Two cells that meet at 2.4 leave no gap and do not overlap.
    let canvas = drawn_in(&[rect(0.6, 1.8), rect(2.4, 1.2)], area(6, 1));
    assert_eq!(reds(&canvas), [[255, 0, 0, 0, 255, 255]]);
    // A line of 0.4 pixels is one full pixel.
    let line = Item::Line {
        from: Point::new(0.0, 1.5),
        to: Point::new(3.0, 1.5),
        width: 0.4,
        color: BLACK,
    };
    let canvas = drawn_in(&[line], area(3, 3));
    assert_eq!(reds(&canvas), [[255; 3], [0; 3], [255; 3]]);
}

#[test]
fn a_shape_covers_pixels_by_area_wherever_the_canvas_starts() {
    // x + y <= 2 covers half of the pixels on the diagonal.
    let triangle = fill(&[(0.0, 0.0), (2.0, 0.0), (0.0, 2.0)]);
    let whole = drawn_in(std::slice::from_ref(&triangle), area(3, 2));
    assert_eq!(reds(&whole), [[0, 127, 255], [127, 255, 255]]);
    // A canvas that starts inside the shape sees the same pixels.
    let part = Area {
        left: 1,
        top: 0,
        width: 2,
        height: 2,
    };
    let part = drawn_in(&[triangle], part);
    assert_eq!(reds(&part), [[127, 255], [255, 255]]);
    // A shape far larger than the canvas fills it all.
    let big = fill(&[(-1e5, -1e5), (1e5, -1e5), (1e5, 1e5), (-1e5, 1e5)]);
    assert_eq!(reds(&drawn_in(&[big], area(2, 1))), [[0, 0]]);
    let beside = fill(&[(5.0, 0.0), (9.0, 0.0), (9.0, 2.0)]);
    assert_eq!(reds(&drawn_in(&[beside], area(2, 1))), [[255, 255]]);
}

#[test]
fn a_canvas_in_parts_equals_the_whole() {
    let items = [
        fill(&[(3.3, 1.2), (17.8, 6.1), (9.4, 18.9), (-4.0, 11.0)]),
        path(
            vec![
                PathCmd::MoveTo(Point::new(1.0, 19.0)),
                PathCmd::CubicTo(
                    Point::new(4.0, -9.0),
                    Point::new(25.0, 30.0),
                    Point::new(19.0, 2.0),
                ),
            ],
            Some(2.5),
        ),
    ];
    let whole = drawn_in(&items, area(20, 20));
    for left in [0, 7, 13] {
        let part = Area {
            left,
            top: 5,
            width: 7,
            height: 11,
        };
        let part = drawn_in(&items, part);
        for (y, row) in part.pixels.chunks(7).enumerate() {
            for (x, p) in row.iter().enumerate() {
                let other = whole.pixels[(y + 5) * 20 + x + left as usize];
                assert!(p[0].abs_diff(other[0]) <= 1, "{left} {x} {y}");
            }
        }
    }
}

#[test]
fn strokes_have_their_width_and_square_corners() {
    // A closed square, 2 wide, around (3, 3)-(7, 7).
    let item = path(rect_path(Rect::new(3.0, 3.0, 4.0, 4.0)), Some(2.0));
    let rows = reds(&drawn_in(&[item], area(10, 10)));
    for (y, row) in rows.iter().enumerate() {
        for (x, v) in row.iter().enumerate() {
            let out = (2..8).contains(&x) && (2..8).contains(&y);
            let hole = (4..6).contains(&x) && (4..6).contains(&y);
            assert_eq!(*v == 0, out && !hole, "{x} {y}");
        }
    }
    // An open line ends flat, and a fold back on itself has no spike.
    let line = path(
        vec![
            PathCmd::MoveTo(Point::new(1.0, 2.0)),
            PathCmd::LineTo(Point::new(4.0, 2.0)),
            PathCmd::LineTo(Point::new(2.0, 2.0)),
        ],
        Some(2.0),
    );
    let rows = reds(&drawn_in(&[line], area(7, 4)));
    assert_eq!(rows[1], [255, 0, 0, 0, 255, 255, 255]);
    assert_eq!(rows[0], [255; 7]);
}

#[test]
fn a_glyph_keeps_a_quarter_of_a_pixel() {
    let glyphs = Item::Glyphs {
        origin: Point::new(1.0, 3.2),
        size: 2.0,
        color: BLACK,
        glyphs: vec![Glyph {
            font: FontId(0),
            id: 1,
            x: 0.5,
            y: 0.0,
        }],
    };
    let rows = reds(&drawn_in(std::slice::from_ref(&glyphs), area(5, 4)));
    assert_eq!(rows[0], [255; 5]);
    // From 1.5 to 3.5, on the baseline 3.
    assert_eq!(rows[1], [255, 127, 0, 127, 255]);
    assert_eq!(rows[2], rows[1]);
    assert_eq!(rows[3], [255; 5]);
    // Upside down the square hangs below the baseline.
    let turned = Item::Rotated {
        center: Point::new(2.5, 2.0),
        degrees: 180.0,
        flip_h: false,
        flip_v: false,
        items: vec![glyphs],
    };
    // From 0.8 to 2.8.
    let rows = reds(&drawn_in(&[turned], area(5, 4)));
    let middle: Vec<u8> = rows.iter().map(|row| row[2]).collect();
    assert_eq!(middle, [204, 0, 51, 255]);
}

#[test]
fn pictures_can_be_turned_and_cut() {
    let shown = |item: Item, area: Area| -> Vec<[u8; 3]> {
        let canvas = drawn_in(&[item], area);
        canvas.pixels.iter().map(|p| [p[0], p[1], p[2]]).collect()
    };
    let (red, blue) = ([255, 0, 0], [0, 0, 255]);
    let rect = Rect::new(0.0, 0.0, 2.0, 1.0);
    let image = Item::Image {
        rect,
        media: "two".into(),
    };
    assert_eq!(shown(image.clone(), area(2, 1)), [red, blue]);
    // A quarter turn clockwise puts the left side on top.
    let turned = Item::Rotated {
        center: Point::new(1.0, 0.5),
        degrees: 90.0,
        flip_h: false,
        flip_v: false,
        items: vec![image],
    };
    let tall = Item::Picture {
        media: "two".into(),
        map: Affine([0.0, 2.0, -1.0, 0.0, 1.0, 0.0]),
    };
    assert_eq!(shown(tall, area(1, 2)), [red, blue]);
    assert_eq!(shown(turned, area(2, 2)).len(), 4);
    let cut = Item::ClippedImage {
        clip: Rect::new(1.0, 0.0, 1.0, 1.0),
        image: rect,
        media: "two".into(),
    };
    assert_eq!(shown(cut, area(2, 1)), [[255; 3], blue]);
}

#[test]
fn a_smaller_picture_is_the_mean() {
    let grey = [[0u8, 0, 0, 255], [100, 100, 100, 255], [200, 200, 200, 255]].concat();
    let p = Picture::from_rgba(3, 1, &grey).unwrap();
    let small = p.reduced(1.0, 5.0);
    assert_eq!((small.width, small.height), (1, 1));
    assert_eq!(small.pixels[0], [100, 100, 100, 255]);
    // A transparent pixel lends its alpha, not its colour.
    let p = Picture::from_rgba(2, 1, &[200, 0, 0, 255, 9, 9, 9, 0]).unwrap();
    assert_eq!(p.reduced(1.0, 1.0).pixels[0], [200, 0, 0, 128]);
    assert!(Picture::from_rgba(2, 2, &[0; 12]).is_none());
}

#[test]
fn layers_fade_as_one_and_blend() {
    let square = |x: f32, color| Item::Rect {
        rect: Rect::new(x, 0.0, 2.0, 1.0),
        color,
    };
    let layer = |alpha, blend, clip| {
        Item::Layer(Layer {
            clip,
            alpha,
            blend,
            items: vec![square(0.0, BLACK), square(1.0, BLACK)],
        })
    };
    // Where the two overlap it is not darker.
    let half = drawn_in(&[layer(0.5, Blend::Normal, None)], area(4, 1));
    assert_eq!(reds(&half), [[127, 127, 127, 255]]);
    let clip = rect_path(Rect::new(1.0, 0.0, 1.0, 1.0));
    let cut = drawn_in(&[layer(1.0, Blend::Normal, Some(clip))], area(4, 1));
    assert_eq!(reds(&cut), [[255, 0, 255, 255]]);
    // Red multiplied with yellow is red, screened it is yellow.
    let on_yellow = |blend| {
        let items = [
            square(0.0, Color(0xffff00ff)),
            Item::Layer(Layer {
                blend,
                items: vec![square(0.0, RED)],
                ..Layer::default()
            }),
        ];
        drawn_in(&items, area(1, 1)).pixels[0]
    };
    assert_eq!(on_yellow(Blend::Multiply), [255, 0, 0, 255]);
    assert_eq!(on_yellow(Blend::Screen), [255, 255, 0, 255]);
    assert_eq!(on_yellow(Blend::Difference), [0, 255, 0, 255]);
    // The light of red (0.3) with the hue of yellow.
    let dark = on_yellow(Blend::Luminosity);
    assert!(dark[0] == dark[1] && dark[2] == 0 && (80..92).contains(&dark[0]));
}

#[test]
fn a_gradient_runs_from_end_to_end() {
    let item = Item::Gradient {
        cmds: rect_path(Rect::new(0.0, 0.0, 4.0, 1.0)),
        gradient: Gradient::new(
            GradientLine::Linear {
                from: Point::new(0.0, 0.0),
                to: Point::new(4.0, 0.0),
            },
            vec![(0.0, BLACK), (1.0, WHITE)],
        ),
    };
    // Pixel centres lie at 1/8, 3/8, 5/8 and 7/8.
    let row = &reds(&drawn_in(&[item], area(4, 1)))[0];
    for (v, want) in row.iter().zip([32u8, 96, 159, 223]) {
        assert!(v.abs_diff(want) <= 1, "{row:?}");
    }
}

#[test]
fn the_image_has_the_colours_of_the_canvas() {
    let mut canvas = Canvas::new(area(2, 1), RED);
    let bytes = |canvas: &Canvas| canvas.image().unwrap().as_bytes(0).unwrap().to_vec();
    assert_eq!(bytes(&canvas), [0, 0, 255, 255, 0, 0, 255, 255]);
    // Half transparent red keeps its full red.
    canvas.pixels[1] = [128, 0, 0, 128];
    assert_eq!(bytes(&canvas), [0, 0, 255, 255, 0, 0, 255, 128]);
}

#[test]
fn random_items_never_panic() {
    let mut seed = 0x2545_f491_u32;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        match seed % 50 {
            0 => f32::NAN,
            1 => f32::INFINITY,
            2 => 1e30,
            3 => 0.0,
            _ => (seed % 8_000) as f32 / 100.0 - 40.0,
        }
    };
    for round in 0..3000 {
        let mut point = || Point::new(next(), next());
        let cmds = vec![
            PathCmd::MoveTo(point()),
            PathCmd::QuadTo(point(), point()),
            PathCmd::CubicTo(point(), point(), point()),
            PathCmd::Close,
            PathCmd::LineTo(point()),
        ];
        let line = GradientLine::Radial {
            from: point(),
            from_radius: next(),
            to: Point::new(next(), next()),
            to_radius: next(),
        };
        let map = Affine([next(), next(), next(), next(), next(), next()]);
        let stops = vec![(next(), RED), (next(), BLACK)];
        let item = match round % 5 {
            0 => path(cmds, None),
            1 => path(cmds, Some(next())),
            2 => Item::Gradient {
                cmds,
                gradient: Gradient::new(line, stops),
            },
            3 => Item::Picture {
                media: String::new(),
                map,
            },
            _ => Item::Layer(Layer {
                clip: Some(cmds),
                alpha: next(),
                blend: Blend::SoftLight,
                items: vec![Item::ClippedImage {
                    clip: Rect::new(next(), next(), next(), next()),
                    image: Rect::new(next(), next(), next(), next()),
                    media: String::new(),
                }],
            }),
        };
        let mut canvas = Canvas::new(area(16, 16), WHITE);
        let turn = if round % 2 == 0 {
            Affine::IDENTITY
        } else {
            map
        };
        Artist::default().draw(&[item], &turn, &mut canvas, &mut Two);
        assert!(canvas.pixels.iter().all(|p| p[3] == 255));
    }
}
