//! Pictures of all diagrams.

/// Writes the outlines and texts of every diagram for a picture.
#[test]
fn pictures() {
    use ed_render::{PathCmd::*, Rect};
    use ed_shapes::{Diagram, Entry, diagram};
    use std::fmt::Write;
    let Ok(folder) = std::env::var("NX_DIAGRAMS") else {
        return;
    };
    let list = |items: &[(&str, u8)]| -> Vec<Entry> {
        let one = |(t, level): &(&str, u8)| Entry {
            text: t.to_string(),
            level: *level,
        };
        items.iter().map(one).collect()
    };
    let lists = [
        list(&[("Plan", 0), ("Build", 0), ("Test", 0), ("Release", 0)]),
        list(&[
            ("Director", 0),
            ("Sales and marketing", 1),
            ("North", 2),
            ("South", 2),
            ("Finance", 1),
            ("Production", 1),
            ("Office", 0),
            ("Letters", 1),
            ("Archive", 0),
        ]),
        list(&[
            ("One", 0),
            ("Two", 0),
            ("Three", 0),
            ("Four", 0),
            ("Five", 0),
            ("Six", 0),
            ("Seven", 0),
        ]),
    ];
    // About as wide as Arial.
    let measure = |text: &str, size: f32, width: f32| {
        let (mut lines, mut x, mut widest) = (1, 0.0f32, 0.0f32);
        for word in text.split(' ') {
            let w = word.chars().count() as f32 * size * 0.55;
            if x > 0.0 && x + w > width {
                lines += 1;
                x = 0.0;
            }
            x += w + size * 0.28;
            widest = widest.max(x - size * 0.28);
        }
        (widest, lines as f32 * size * 1.2)
    };
    let mut out = String::new();
    for (n, entries) in lists.iter().enumerate() {
        for d in Diagram::all() {
            writeln!(out, "D {n} {}", d.name()).unwrap();
            for s in diagram(d, entries, Rect::new(0.0, 0.0, 480.0, 300.0), &measure) {
                let g = ed_shapes::preset(s.preset).unwrap();
                let f = s.frame;
                let area = g.text_area(f, &s.adjusts);
                let centre = (f.x + f.w / 2.0, f.y + f.h / 2.0);
                let (sin, cos) = s.turn.to_radians().sin_cos();
                let to = |p: ed_render::Point| {
                    let y = if s.flip_v { 2.0 * centre.1 - p.y } else { p.y };
                    let (dx, dy) = (p.x - centre.0, y - centre.1);
                    let x = centre.0 + dx * cos - dy * sin;
                    format!("{x} {}", centre.1 + dx * sin + dy * cos)
                };
                for o in g.outlines(f, &s.adjusts) {
                    write!(
                        out,
                        "P {:?} {} {} {}",
                        s.paint,
                        s.tone,
                        o.fill.name(),
                        o.stroke
                    )
                    .unwrap();
                    for c in &o.cmds {
                        match *c {
                            MoveTo(p) => write!(out, " M {}", to(p)),
                            LineTo(p) => write!(out, " L {}", to(p)),
                            QuadTo(a, p) => write!(out, " Q {} {}", to(a), to(p)),
                            CubicTo(a, b, p) => write!(out, " C {} {} {}", to(a), to(b), to(p)),
                            Close => write!(out, " Z"),
                        }
                        .unwrap();
                    }
                    out.push('\n');
                }
                let texts: Vec<&str> = s
                    .entries
                    .iter()
                    .map(|i| entries[*i].text.as_str())
                    .collect();
                writeln!(
                    out,
                    "T {:?} {} {} {} {} {} {} {}",
                    s.paint,
                    s.size,
                    s.is_list,
                    area.x,
                    area.y,
                    area.w,
                    area.h,
                    texts.join("|")
                )
                .unwrap();
            }
        }
    }
    std::fs::write(format!("{folder}/diagrams.txt"), out).unwrap();
}
