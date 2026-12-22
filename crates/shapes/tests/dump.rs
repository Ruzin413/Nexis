//! Writes outlines for the comparison with pictures of PowerPoint: a line of
//! the file `NX_SHAPES_CASES` is `_ _ name x y w h a=1,b=2`.

use ed_render::{PathCmd, Point, Rect};
use ed_shapes::{Adjust, Piece, TextLine, bend, preset, warp};
use std::fmt::Write;

fn write_cmd(out: &mut String, c: &PathCmd) {
    match c {
        PathCmd::MoveTo(p) => write!(out, " M {} {}", p.x, p.y),
        PathCmd::LineTo(p) => write!(out, " L {} {}", p.x, p.y),
        PathCmd::QuadTo(a, p) => write!(out, " Q {} {} {} {}", a.x, a.y, p.x, p.y),
        PathCmd::CubicTo(a, b, p) => {
            write!(out, " C {} {} {} {} {} {}", a.x, a.y, b.x, b.y, p.x, p.y)
        }
        PathCmd::Close => write!(out, " Z"),
    }
    .unwrap();
}

#[test]
fn outlines_to_compare() {
    let Ok(file) = std::env::var("NX_SHAPES_CASES") else {
        return;
    };
    let mut out = String::new();
    for line in std::fs::read_to_string(&file).unwrap().lines() {
        let f: Vec<&str> = line.split(' ').collect();
        let [x, y, w, h] = [3, 4, 5, 6].map(|i| f[i].parse::<f32>().unwrap());
        let adjusts: Vec<Adjust> = f[7]
            .split(',')
            .filter_map(|a| a.split_once('='))
            .map(|(n, v)| (n.to_string(), v.parse().unwrap()))
            .collect();
        let g = preset(f[2]).unwrap();
        let frame = Rect::new(x, y, w, h);
        writeln!(out, "S {}", f[2]).unwrap();
        let t = g.text_area(frame, &adjusts);
        writeln!(out, "T {} {} {} {}", t.x, t.y, t.w, t.h).unwrap();
        for p in g.handles(frame, &adjusts) {
            writeln!(out, "H {} {}", p.x, p.y).unwrap();
        }
        for s in g.sites(frame, &adjusts) {
            writeln!(out, "C {} {} {}", s.at.x, s.at.y, s.angle).unwrap();
        }
        for o in g.outlines(frame, &adjusts) {
            write!(out, "P {} {}", o.fill.name(), o.stroke).unwrap();
            for c in &o.cmds {
                write_cmd(&mut out, c);
            }
            out.push('\n');
        }
    }
    std::fs::write(format!("{file}.out"), out).unwrap();
}

/// The same for warps: `W name x y w h`, then for each line of text
/// `L baseline` and for each letter `P x0 x1` with its outline.
#[test]
fn warps_to_compare() {
    let Ok(file) = std::env::var("NX_SHAPES_WARPS") else {
        return;
    };
    let text = std::fs::read_to_string(&file).unwrap();
    let mut out = String::new();
    for block in text.split("W ").skip(1) {
        let mut rows = block.lines();
        let head: Vec<&str> = rows.next().unwrap().split(' ').collect();
        let number = |s: &str| s.parse::<f32>().unwrap();
        let mut lines: Vec<TextLine> = Vec::new();
        for row in rows {
            let f: Vec<&str> = row.split_whitespace().collect();
            if f[0] == "L" {
                // Arial reaches 0.905 up and 0.212 down.
                let first = lines.first().map_or(number(f[1]), |l| l.baseline);
                lines.push(TextLine {
                    pieces: Vec::new(),
                    baseline: number(f[1]),
                    descent: first * 0.212 / 0.905,
                });
                continue;
            }
            let mut cmds = Vec::new();
            let mut rest = &f[3..];
            while let Some((kind, more)) = rest.split_first() {
                let p = |i: usize| Point::new(number(more[2 * i]), number(more[2 * i + 1]));
                let (cmd, used) = match *kind {
                    "M" => (PathCmd::MoveTo(p(0)), 2),
                    "L" => (PathCmd::LineTo(p(0)), 2),
                    "Q" => (PathCmd::QuadTo(p(0), p(1)), 4),
                    _ => (PathCmd::Close, 0),
                };
                cmds.push(cmd);
                rest = &more[used..];
            }
            lines.last_mut().unwrap().pieces.push(Piece {
                cmds,
                x: (number(f[1]), number(f[2])),
                bends: false,
            });
        }
        let frame = Rect::new(
            number(head[1]),
            number(head[2]),
            number(head[3]),
            number(head[4]),
        );
        writeln!(out, "S {}", head[0]).unwrap();
        write!(out, "P norm false").unwrap();
        for c in bend(warp(head[0]).unwrap(), frame, &[], &lines, 0.5)
            .concat()
            .concat()
        {
            write_cmd(&mut out, &c);
        }
        out.push('\n');
    }
    std::fs::write(format!("{file}.out"), out).unwrap();
}
