//! The preset shapes and text warps, unpacked from `data/presets.bin` and
//! `data/warps.bin` when first asked for. `data/pack.py` makes these files;
//! `data/NOTICE` says where they come from.

use crate::geometry::{Cmd, Fill, Geometry, Handle, OPS, PathSteps, Range, Ref, Step};
use crate::reader::Reader;
use std::sync::{LazyLock, OnceLock};

struct Entry {
    name: &'static str,
    data: &'static [u8],
    shape: OnceLock<Geometry>,
}

/// Sorted by name.
struct Set(LazyLock<Vec<Entry>>);

static PRESETS: Set = Set(LazyLock::new(|| {
    entries(include_bytes!("../data/presets.bin"))
}));
static WARPS: Set = Set(LazyLock::new(|| {
    entries(include_bytes!("../data/warps.bin"))
}));

fn entries(data: &'static [u8]) -> Vec<Entry> {
    let mut r = Reader(data);
    let mut all = Vec::new();
    while !r.0.is_empty() {
        let name = r.text();
        let len = r.count();
        all.push(Entry {
            name,
            data: r.bytes(len),
            shape: OnceLock::new(),
        });
    }
    all
}

impl Set {
    fn get(&self, name: &str) -> Option<&Geometry> {
        let i = self.0.binary_search_by(|e| e.name.cmp(name)).ok()?;
        let e = &self.0[i];
        Some(e.shape.get_or_init(|| Reader(e.data).shape()))
    }
}

/// The shape that files call `name` (`prst`), if there is one.
pub fn preset(name: &str) -> Option<&'static Geometry> {
    PRESETS.get(name)
}

/// The names of all presets, in alphabetical order.
pub fn preset_names() -> impl ExactSizeIterator<Item = &'static str> {
    PRESETS.0.iter().map(|e| e.name)
}

/// The lines between which [`bend`](crate::bend) puts text, by the name that
/// files give the warp (`a:prstTxWarp`).
pub fn warp(name: &str) -> Option<&'static Geometry> {
    WARPS.get(name)
}

/// The names of all warps, in alphabetical order.
pub fn warp_names() -> impl ExactSizeIterator<Item = &'static str> {
    WARPS.0.iter().map(|e| e.name)
}

impl Reader {
    /// The lowest bit tells a place from a number, the next one is the sign.
    fn value(&mut self) -> Ref {
        let v = self.number();
        if v & 1 == 1 {
            return Ref::Slot((v >> 1) as u32);
        }
        let size = (v >> 2) as f64;
        Ref::Number(if v & 2 == 2 { -size } else { size })
    }

    fn values<const N: usize>(&mut self) -> [Ref; N] {
        std::array::from_fn(|_| self.value())
    }

    fn step(&mut self) -> Step {
        let (_, op, count) = OPS[self.byte() as usize];
        let mut args = [Ref::Number(0.0); 3];
        for a in &mut args[..count] {
            *a = self.value();
        }
        Step { op, args }
    }

    fn range(&mut self) -> Option<Range> {
        let adjust = self.number().checked_sub(1)?;
        Some(Range {
            adjust: adjust as u32,
            min: self.value(),
            max: self.value(),
        })
    }

    fn shape(&mut self) -> Geometry {
        Geometry {
            adjusts: self.list(|r| (r.text().into(), r.step())),
            guides: self.list(Self::step),
            handles: self.list(|r| Handle {
                polar: r.byte() == 1,
                first: r.range(),
                second: r.range(),
                at: r.values(),
            }),
            sites: self.list(Self::values),
            text: (self.byte() == 1).then(|| self.values()),
            paths: self.list(|r| PathSteps {
                w: r.number() as f64,
                h: r.number() as f64,
                fill: [
                    Fill::Normal,
                    Fill::None,
                    Fill::Lighten,
                    Fill::LightenLess,
                    Fill::Darken,
                    Fill::DarkenLess,
                ][r.byte() as usize],
                stroke: r.byte() == 1,
                cmds: r.list(|r| match r.byte() {
                    0 => Cmd::Close,
                    1 => Cmd::Move(r.values()),
                    2 => Cmd::Line(r.values()),
                    3 => Cmd::Arc(r.values()),
                    4 => Cmd::Quad(r.values()),
                    _ => Cmd::Cubic(r.values()),
                }),
            }),
        }
    }
}
