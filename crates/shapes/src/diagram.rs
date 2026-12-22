//! Diagrams from a list of text: lists, processes, cycles, trees, pyramids.
//! What comes out are ordinary shapes, so every program can show and change
//! them.

use crate::geometry::Adjust;
use crate::presets::preset;
use ed_render::Rect;

/// One entry of the list; entries of a deeper level belong to the one before.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Entry {
    pub text: String,
    /// 0 is the outermost.
    pub level: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DiagramGroup {
    List,
    Process,
    Cycle,
    Hierarchy,
    Relationship,
    Matrix,
    Pyramid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Diagram {
    #[default]
    Blocks,
    Columns,
    Rows,
    TitledRows,
    Process,
    Chevrons,
    DownProcess,
    Stairs,
    Timeline,
    Cycle,
    Ring,
    Radial,
    Tree,
    SideTree,
    Overlap,
    Target,
    Balance,
    Matrix,
    Pyramid,
    Funnel,
}

/// How a shape of a diagram is painted, in the colours of the theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Paint {
    /// Filled with the accent colour, text in the colour that shows on it.
    Strong,
    /// A light tint of it, text dark.
    Light,
    /// See-through, for shapes that overlap.
    Clear,
    /// White with a line in the accent colour.
    Framed,
    /// An arrow between shapes: a lighter accent colour.
    Arrow,
    /// A line only.
    Line,
    /// Text without a shape.
    Bare,
    /// The same on a strong shape, in the colour that shows there.
    Over,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DiagramShape {
    pub preset: &'static str,
    pub adjusts: Vec<Adjust>,
    /// Upright, before it is turned.
    pub frame: Rect,
    /// Clockwise in degrees.
    pub turn: f32,
    /// Mirrored, for lines that rise.
    pub flip_v: bool,
    pub paint: Paint,
    /// Counts the entries of the first level, for diagrams in many colours.
    pub tone: usize,
    /// The entries that stand in it, each a paragraph.
    pub entries: Vec<usize>,
    /// The size of its text in pixels.
    pub size: f32,
    /// Text from the left with points before it, not in the middle.
    pub is_list: bool,
}

/// How large a text is, wrapped to a width: `(text, size, width) -> (width,
/// height)`.
pub type Measure<'a> = &'a dyn Fn(&str, f32, f32) -> (f32, f32);

/// Text is not made smaller or larger than this.
const SIZES: (f32, f32) = (6.0, 64.0);
/// The room around text in a shape, in its size.
const MARGIN: f32 = 0.35;

impl DiagramGroup {
    pub const ALL: [DiagramGroup; 7] = [
        DiagramGroup::List,
        DiagramGroup::Process,
        DiagramGroup::Cycle,
        DiagramGroup::Hierarchy,
        DiagramGroup::Relationship,
        DiagramGroup::Matrix,
        DiagramGroup::Pyramid,
    ];

    pub fn label(self) -> &'static str {
        match self {
            DiagramGroup::List => "List",
            DiagramGroup::Process => "Process",
            DiagramGroup::Cycle => "Cycle",
            DiagramGroup::Hierarchy => "Hierarchy",
            DiagramGroup::Relationship => "Relationship",
            DiagramGroup::Matrix => "Matrix",
            DiagramGroup::Pyramid => "Pyramid",
        }
    }
}

/// Every diagram with the name that is kept in files, the one that is shown
/// and what it is good for.
#[rustfmt::skip]
const DIAGRAMS: [(Diagram, &str, &str, DiagramGroup, &str); 20] = {
    use Diagram::*;
    use DiagramGroup as G;
    [
        (Blocks, "blocks", "Blocks", G::List, "Equal blocks for things that have no order."),
        (Columns, "columns", "Columns", G::List, "Groups side by side, each with its points below."),
        (Rows, "rows", "Rows", G::List, "Bars below each other, for longer texts."),
        (TitledRows, "titledRows", "Titles and Points", G::List, "A title on the left, its points on the right."),
        (Process, "process", "Steps", G::Process, "Steps that follow each other."),
        (Chevrons, "chevrons", "Chevrons", G::Process, "Phases of a plan, with details below."),
        (DownProcess, "downProcess", "Steps Down", G::Process, "Steps from top to bottom."),
        (Stairs, "stairs", "Stairs", G::Process, "Steps that lead up to a goal."),
        (Timeline, "timeline", "Timeline", G::Process, "Dates or events along an arrow."),
        (Cycle, "cycle", "Cycle", G::Cycle, "Steps that begin again after the last."),
        (Ring, "ring", "Ring", G::Cycle, "Parts of a whole around a middle."),
        (Radial, "radial", "Around the Middle", G::Cycle, "What belongs to one thing: the first entry is the middle."),
        (Tree, "tree", "Organization Chart", G::Hierarchy, "Who reports to whom, from top to bottom."),
        (SideTree, "sideTree", "Tree to the Right", G::Hierarchy, "A topic and its parts, from left to right."),
        (Overlap, "overlap", "Overlapping Circles", G::Relationship, "What several things have in common."),
        (Target, "target", "Target", G::Relationship, "Each contains the one before."),
        (Balance, "balance", "For and Against", G::Relationship, "Two sides that are weighed."),
        (Matrix, "matrix", "Four Fields", G::Matrix, "Four parts of one field."),
        (Pyramid, "pyramid", "Pyramid", G::Pyramid, "Layers, the largest at the foot."),
        (Funnel, "funnel", "Funnel", G::Pyramid, "Less and less from stage to stage."),
    ]
};

impl Diagram {
    pub fn all() -> impl Iterator<Item = Diagram> {
        DIAGRAMS.iter().map(|d| d.0)
    }

    fn about(
        self,
    ) -> &'static (
        Diagram,
        &'static str,
        &'static str,
        DiagramGroup,
        &'static str,
    ) {
        // The table is in the order of the kinds.
        &DIAGRAMS[self as usize]
    }

    /// The name to keep in a file.
    pub fn name(self) -> &'static str {
        self.about().1
    }

    pub fn from_name(name: &str) -> Option<Diagram> {
        DIAGRAMS.iter().find(|d| d.1 == name).map(|d| d.0)
    }

    pub fn label(self) -> &'static str {
        self.about().2
    }

    pub fn group(self) -> DiagramGroup {
        self.about().3
    }

    /// What it is good for, for the gallery.
    pub fn purpose(self) -> &'static str {
        self.about().4
    }
}

/// An entry of the first level, or below another, with what belongs to it.
struct Branch {
    entry: usize,
    children: Vec<Branch>,
}

impl Branch {
    /// It and all below it, in order.
    fn below(&self) -> Vec<usize> {
        let mut out = Vec::new();
        for c in &self.children {
            out.push(c.entry);
            out.extend(c.below());
        }
        out
    }

    fn depth(&self) -> usize {
        1 + self.children.iter().map(Branch::depth).max().unwrap_or(0)
    }

    fn leaves(&self) -> usize {
        self.children
            .iter()
            .map(Branch::leaves)
            .sum::<usize>()
            .max(1)
    }
}

/// An entry in a tree.
struct Node {
    entry: usize,
    level: usize,
    /// Its place across the levels, counted in leaves.
    at: f32,
    /// That of the one above it.
    parent: Option<f32>,
    tone: usize,
}

/// Puts a branch into a tree, every entry over the middle of those below it.
fn grow(b: &Branch, level: usize, tone: usize, leaves: &mut f32, out: &mut Vec<Node>) -> f32 {
    let own = out.len();
    out.push(Node {
        entry: b.entry,
        level,
        at: 0.0,
        parent: None,
        tone,
    });
    let below: Vec<f32> = b
        .children
        .iter()
        .map(|c| grow(c, level + 1, tone, leaves, out))
        .collect();
    let at = match (below.first(), below.last()) {
        (Some(a), Some(b)) => (a + b) / 2.0,
        _ => {
            *leaves += 1.0;
            *leaves - 1.0
        }
    };
    out[own].at = at;
    for n in &mut out[own + 1..] {
        if n.level == level + 1 {
            n.parent = Some(at);
        }
    }
    at
}

/// Deeper entries count as of this level.
const MOST_LEVELS: u8 = 8;

fn branches(entries: &[Entry]) -> Vec<Branch> {
    fn read(entries: &[Entry], at: &mut usize, level: u8) -> Vec<Branch> {
        let mut out = Vec::new();
        while let Some(e) = entries.get(*at) {
            let own = e.level.min(MOST_LEVELS);
            if own < level {
                break;
            }
            let entry = *at;
            *at += 1;
            let children = read(entries, at, own + 1);
            out.push(Branch { entry, children });
        }
        out
    }
    read(entries, &mut 0, 0)
}

struct Drawing<'a> {
    entries: &'a [Entry],
    frame: Rect,
    measure: Measure<'a>,
    out: Vec<DiagramShape>,
}

/// The shapes of a diagram that fill `frame`, from the back to the front.
/// Shapes of one kind have text of one size, the largest at which all fits.
pub fn diagram(
    kind: Diagram,
    entries: &[Entry],
    frame: Rect,
    measure: Measure,
) -> Vec<DiagramShape> {
    let tops = branches(entries);
    let fits = frame.w.is_finite() && frame.h.is_finite() && frame.w > 0.0 && frame.h > 0.0;
    if tops.is_empty() || !fits {
        return Vec::new();
    }
    let mut d = Drawing {
        entries,
        frame,
        measure,
        out: Vec::new(),
    };
    match kind {
        Diagram::Blocks => d.blocks(&tops),
        Diagram::Columns => d.columns(&tops),
        Diagram::Rows => d.rows(&tops),
        Diagram::TitledRows => d.titled_rows(&tops),
        Diagram::Process => d.process(&tops),
        Diagram::Chevrons => d.chevrons(&tops),
        Diagram::DownProcess => d.down_process(&tops),
        Diagram::Stairs => d.stairs(&tops),
        Diagram::Timeline => d.timeline(&tops),
        Diagram::Cycle => d.cycle(&tops),
        Diagram::Ring => d.ring(&tops),
        Diagram::Radial => d.radial(&tops),
        Diagram::Tree => d.tree(&tops, false),
        Diagram::SideTree => d.tree(&tops, true),
        Diagram::Overlap => d.overlap(&tops),
        Diagram::Target => d.target(&tops),
        Diagram::Balance => d.balance(&tops),
        Diagram::Matrix => d.matrix(&tops),
        Diagram::Pyramid => d.layers(&tops, false),
        Diagram::Funnel => d.layers(&tops, true),
    }
    d.fit_text();
    d.out
}

fn turned(x: f32, y: f32, r: f32, degrees: f32) -> (f32, f32) {
    let (s, c) = degrees.to_radians().sin_cos();
    (x + r * c, y + r * s)
}

impl Drawing<'_> {
    fn put(
        &mut self,
        preset: &'static str,
        frame: Rect,
        paint: Paint,
        tone: usize,
    ) -> &mut DiagramShape {
        self.out.push(DiagramShape {
            preset,
            adjusts: Vec::new(),
            frame,
            turn: 0.0,
            flip_v: false,
            paint,
            tone,
            entries: Vec::new(),
            size: 0.0,
            is_list: false,
        });
        let last = self.out.len() - 1;
        &mut self.out[last]
    }

    /// A shape with an entry and all below it.
    fn whole(
        &mut self,
        preset: &'static str,
        frame: Rect,
        b: &Branch,
        tone: usize,
    ) -> &mut DiagramShape {
        let mut entries = vec![b.entry];
        entries.extend(b.below());
        let s = self.put(preset, frame, Paint::Strong, tone);
        s.entries = entries;
        s
    }

    fn title(
        &mut self,
        preset: &'static str,
        frame: Rect,
        b: &Branch,
        tone: usize,
    ) -> &mut DiagramShape {
        let s = self.put(preset, frame, Paint::Strong, tone);
        s.entries = vec![b.entry];
        s
    }

    fn points(&mut self, preset: &'static str, frame: Rect, b: &Branch, paint: Paint, tone: usize) {
        let entries = b.below();
        if entries.is_empty() && paint == Paint::Bare {
            return;
        }
        let s = self.put(preset, frame, paint, tone);
        s.entries = entries;
        s.is_list = true;
    }

    /// An arrow with its middle at a point.
    fn arrow(&mut self, x: f32, y: f32, length: f32, wide: f32, turn: f32) {
        let frame = Rect::new(x - length / 2.0, y - wide / 2.0, length, wide);
        self.put("rightArrow", frame, Paint::Arrow, 0).turn = turn;
    }

    fn line(&mut self, from: (f32, f32), to: (f32, f32)) {
        let (x, y) = (from.0.min(to.0), from.1.min(to.1));
        let frame = Rect::new(x, y, (to.0 - from.0).abs(), (to.1 - from.1).abs());
        let rises = (to.0 - from.0) * (to.1 - from.1) < 0.0;
        self.put("line", frame, Paint::Line, 0).flip_v = rises;
    }

    /// Text of one size for all shapes that are painted alike.
    fn fit_text(&mut self) {
        let mut sizes: Vec<(Paint, bool, f32)> = Vec::new();
        for s in &self.out {
            if s.entries.is_empty() {
                continue;
            }
            let area = preset(s.preset).map_or(s.frame, |g| g.text_area(s.frame, &s.adjusts));
            let size = self.largest(&s.entries, area, s.is_list);
            match sizes
                .iter_mut()
                .find(|(p, l, _)| (*p, *l) == (s.paint, s.is_list))
            {
                Some(found) => found.2 = found.2.min(size),
                None => sizes.push((s.paint, s.is_list, size)),
            }
        }
        // Points are not larger than their titles.
        let titles = sizes
            .iter()
            .filter(|s| !s.1)
            .map(|s| s.2)
            .fold(f32::MAX, f32::min);
        for s in &mut self.out {
            let found = sizes
                .iter()
                .find(|(p, l, _)| (*p, *l) == (s.paint, s.is_list));
            if let Some((_, is_list, size)) = found.filter(|_| !s.entries.is_empty()) {
                s.size = if *is_list { size.min(titles) } else { *size };
            }
        }
    }

    fn largest(&self, entries: &[usize], area: Rect, is_list: bool) -> f32 {
        let texts: Vec<&str> = entries
            .iter()
            .map(|i| self.entries[*i].text.as_str())
            .collect();
        let fits = |size: f32| {
            let indent = if is_list { size } else { 0.0 };
            let width = area.w - 2.0 * MARGIN * size - indent;
            let mut height = 2.0 * MARGIN * size * 0.6;
            for t in &texts {
                let (w, h) = (self.measure)(t, size, width);
                if w > width {
                    return false;
                }
                height += h;
            }
            height <= area.h
        };
        let (mut low, mut high) = SIZES;
        for _ in 0..9 {
            let middle = (low + high) / 2.0;
            if fits(middle) {
                low = middle;
            } else {
                high = middle;
            }
        }
        // Whole and half points.
        (low * 1.5).floor() / 1.5
    }

    fn blocks(&mut self, tops: &[Branch]) {
        let f = self.frame;
        const GAP: f32 = 0.1;
        // The number of columns that gives the largest blocks of 5 by 3.
        let count = tops.len();
        let width = |columns: usize| {
            let rows = count.div_ceil(columns) as f32;
            let c = columns as f32;
            let by_width = f.w / (c + GAP * (c - 1.0));
            by_width.min(f.h / (0.6 * rows + GAP * (rows - 1.0)))
        };
        let most = count.min(64);
        let columns = (1..=most)
            .max_by(|a, b| width(*a).total_cmp(&width(*b)))
            .unwrap_or(1);
        let w = width(columns);
        let (h, gap) = (0.6 * w, GAP * w);
        let rows = count.div_ceil(columns);
        let top = f.y + (f.h - rows as f32 * (h + gap) + gap) / 2.0;
        for (i, b) in tops.iter().enumerate() {
            let (row, column) = (i / columns, i % columns);
            let here = columns.min(count - row * columns) as f32;
            let left = f.x + (f.w - here * (w + gap) + gap) / 2.0;
            let frame = Rect::new(
                left + column as f32 * (w + gap),
                top + row as f32 * (h + gap),
                w,
                h,
            );
            self.whole("rect", frame, b, i);
        }
    }

    /// `count` equal parts of a length with gaps of `gap` parts between them:
    /// the size of one and the way to the next.
    fn parts(length: f32, count: usize, gap: f32) -> (f32, f32) {
        let n = count as f32;
        let one = length / (n + gap * (n - 1.0));
        (one, one * (1.0 + gap))
    }

    fn columns(&mut self, tops: &[Branch]) {
        let f = self.frame;
        let (w, step) = Self::parts(f.w, tops.len(), 0.12);
        let head = (f.h * 0.22).min(w * 0.45);
        for (i, b) in tops.iter().enumerate() {
            let x = f.x + step * i as f32;
            self.points(
                "rect",
                Rect::new(x, f.y + head, w, f.h - head),
                b,
                Paint::Light,
                i,
            );
            self.title("rect", Rect::new(x, f.y, w, head), b, i);
        }
    }

    fn rows(&mut self, tops: &[Branch]) {
        let f = self.frame;
        let (h, step) = Self::parts(f.h, tops.len(), 0.2);
        for (i, b) in tops.iter().enumerate() {
            self.whole(
                "roundRect",
                Rect::new(f.x, f.y + step * i as f32, f.w, h),
                b,
                i,
            );
        }
    }

    fn titled_rows(&mut self, tops: &[Branch]) {
        let f = self.frame;
        let (h, step) = Self::parts(f.h, tops.len(), 0.15);
        let w = f.w * 0.34;
        for (i, b) in tops.iter().enumerate() {
            let y = f.y + step * i as f32;
            let inset = h * 0.08;
            let body = Rect::new(f.x + w, y + inset, f.w - w, h - 2.0 * inset);
            self.points("rect", body, b, Paint::Light, i);
            self.title("roundRect", Rect::new(f.x, y, w, h), b, i);
        }
    }

    fn process(&mut self, tops: &[Branch]) {
        let f = self.frame;
        let (w, step) = Self::parts(f.w, tops.len(), 0.4);
        let h = (w * 0.9).min(f.h);
        let middle = f.y + f.h / 2.0;
        for (i, b) in tops.iter().enumerate() {
            let x = f.x + step * i as f32;
            if i > 0 {
                let gap = step - w;
                self.arrow(x - gap / 2.0, middle, gap * 0.62, (gap * 0.7).min(h), 0.0);
            }
            self.whole("roundRect", Rect::new(x, middle - h / 2.0, w, h), b, i);
        }
    }

    fn chevrons(&mut self, tops: &[Branch]) {
        let f = self.frame;
        // Each reaches into the one after it.
        let (w, step) = Self::parts(f.w, tops.len(), -0.1);
        let has_points = tops.iter().any(|b| !b.children.is_empty());
        let h = (w * 0.4).min(if has_points { f.h * 0.4 } else { f.h });
        let y = if has_points {
            f.y
        } else {
            f.y + (f.h - h) / 2.0
        };
        // The point is as long as a quarter of the width.
        let sharp = ((w * 0.2 / h.min(w)) * 100_000.0).round() as i64;
        for (i, b) in tops.iter().enumerate() {
            let x = f.x + step * i as f32;
            let form = if i == 0 { "homePlate" } else { "chevron" };
            let s = self.title(form, Rect::new(x, y, w, h), b, i);
            s.adjusts = vec![("adj".into(), sharp.clamp(0, 100_000))];
            if has_points {
                let body = Rect::new(x, y + h * 1.12, w * 0.78, f.h - h * 1.12);
                self.points("rect", body, b, Paint::Bare, i);
            }
        }
    }

    fn down_process(&mut self, tops: &[Branch]) {
        let f = self.frame;
        let (h, step) = Self::parts(f.h, tops.len(), 0.5);
        let w = (h * 4.0).min(f.w);
        let x = f.x + (f.w - w) / 2.0;
        for (i, b) in tops.iter().enumerate() {
            let y = f.y + step * i as f32;
            if i > 0 {
                let gap = step - h;
                self.arrow(
                    f.x + f.w / 2.0,
                    y - gap / 2.0,
                    gap * 0.7,
                    (gap * 0.9).min(w),
                    90.0,
                );
            }
            self.whole("roundRect", Rect::new(x, y, w, h), b, i);
        }
    }

    fn stairs(&mut self, tops: &[Branch]) {
        let f = self.frame;
        let n = tops.len() as f32;
        let (w, step) = Self::parts(f.w, tops.len(), 0.04);
        for (i, b) in tops.iter().enumerate() {
            let h = f.h * (0.35 + 0.65 * (i as f32 + 1.0) / n);
            let frame = Rect::new(f.x + step * i as f32, f.y + f.h - h, w, h);
            self.whole("rect", frame, b, i);
        }
    }

    fn timeline(&mut self, tops: &[Branch]) {
        let f = self.frame;
        let thick = f.h * 0.28;
        let middle = f.y + f.h / 2.0;
        self.put(
            "rightArrow",
            Rect::new(f.x, middle - thick / 2.0, f.w, thick),
            Paint::Light,
            0,
        );
        let (w, step) = Self::parts(f.w * 0.92, tops.len(), 0.05);
        let dot = (thick * 0.3).min(w * 0.4);
        for (i, b) in tops.iter().enumerate() {
            let x = f.x + step * i as f32;
            let frame = Rect::new(x + (w - dot) / 2.0, middle - dot / 2.0, dot, dot);
            self.put("ellipse", frame, Paint::Strong, i);
            let h = f.h / 2.0 - thick * 0.45;
            // Above and below in turn.
            let y = if i % 2 == 0 { f.y } else { f.y + f.h - h };
            let mut entries = vec![b.entry];
            entries.extend(b.below());
            self.put("rect", Rect::new(x, y, w, h), Paint::Bare, i)
                .entries = entries;
        }
    }

    /// Places around the middle: the middle, the radii and the angle of each.
    fn around(&self, count: usize, w: f32, h: f32) -> Vec<(f32, f32, f32)> {
        let f = self.frame;
        let (x, y) = (f.x + f.w / 2.0, f.y + f.h / 2.0);
        let r = ((f.w - w) / 2.0).min((f.h - h) / 2.0).max(0.0);
        let angle = |i: usize| -90.0 + 360.0 * i as f32 / count as f32;
        (0..count)
            .map(|i| {
                let (px, py) = turned(x, y, r, angle(i));
                (px, py, angle(i))
            })
            .collect()
    }

    /// How large boxes of 5 by 3 around a circle can be with `room` of their
    /// width between them.
    fn box_around(&self, count: usize, room: f32) -> (f32, f32) {
        let side = self.frame.w.min(self.frame.h);
        let half = std::f32::consts::PI / count.max(2) as f32;
        // The way between two neighbours is 2 r sin(half).
        let reach = 2.0 * half.sin();
        let w = side * reach / 2.0 / (1.0 + room + 0.3 * reach);
        let w = w.min(side * 0.4);
        (w, w * 0.6)
    }

    fn cycle(&mut self, tops: &[Branch]) {
        let count = tops.len();
        let (w, h) = self.box_around(count, 0.35);
        let places = self.around(count, w, h);
        let f = self.frame;
        let (x, y) = (f.x + f.w / 2.0, f.y + f.h / 2.0);
        let r = ((f.w - w) / 2.0).min((f.h - h) / 2.0).max(0.0);
        if count > 1 {
            let step = 360.0 / count as f32;
            for (px, py, angle) in &places {
                let (ax, ay) = turned(x, y, r, angle + step / 2.0);
                // Never larger than the room to the boxes beside it.
                let next = turned(x, y, r, angle + step);
                let room = [(*px, *py), next].map(|(bx, by)| {
                    let dx = ((ax - bx).abs() - w / 2.0).max(0.0);
                    let dy = ((ay - by).abs() - h / 2.0).max(0.0);
                    dx.hypot(dy)
                });
                let size = (room[0].min(room[1]) * 1.6).min(w * 0.28);
                self.arrow(ax, ay, size, size, angle + step / 2.0 + 90.0);
            }
        }
        for ((i, b), (px, py, _)) in tops.iter().enumerate().zip(places) {
            self.whole(
                "roundRect",
                Rect::new(px - w / 2.0, py - h / 2.0, w, h),
                b,
                i,
            );
        }
    }

    fn ring(&mut self, tops: &[Branch]) {
        let f = self.frame;
        let side = f.w.min(f.h);
        let frame = Rect::new(
            f.x + (f.w - side) / 2.0,
            f.y + (f.h - side) / 2.0,
            side,
            side,
        );
        let count = tops.len();
        let step = 360.0 / count as f32;
        const THICK: f32 = 0.3;
        let unit = |a: f32| (a.rem_euclid(360.0) * 60_000.0).round() as i64;
        let (x, y) = (f.x + f.w / 2.0, f.y + f.h / 2.0);
        let middle = side / 2.0 * (1.0 - THICK);
        for (i, _) in tops.iter().enumerate() {
            let from = -90.0 + step * i as f32;
            let s = self.put("blockArc", frame, Paint::Strong, i);
            let end = if count == 1 {
                from + 359.9
            } else {
                from + step - 1.0
            };
            s.adjusts = vec![
                ("adj1".into(), unit(from)),
                ("adj2".into(), unit(end)),
                ("adj3".into(), (THICK * 100_000.0) as i64),
            ];
        }
        // The text of a part stands on it, in a box of its own.
        let half = (step.min(90.0) / 2.0).to_radians().sin();
        let w = (2.0 * middle * half).min(side * THICK * 1.25);
        let h = side * THICK * 0.6;
        for (i, b) in tops.iter().enumerate() {
            let (px, py) = turned(
                x,
                y,
                side / 2.0 * (1.0 - THICK),
                -90.0 + step * (i as f32 + 0.5),
            );
            let s = self.whole("rect", Rect::new(px - w / 2.0, py - h / 2.0, w, h), b, i);
            s.paint = Paint::Over;
        }
    }

    fn radial(&mut self, tops: &[Branch]) {
        let centre = &tops[0];
        // What is around: the entries below the first, and the others.
        let around: Vec<&Branch> = centre.children.iter().chain(&tops[1..]).collect();
        let f = self.frame;
        let (x, y) = (f.x + f.w / 2.0, f.y + f.h / 2.0);
        let count = around.len();
        let (w, _) = self.box_around(count, 0.15);
        let side = f.w.min(f.h);
        let own = w.min(side * 0.3);
        let places = self.around(count, own, own);
        for (px, py, _) in &places {
            self.line((x, y), (*px, *py));
        }
        let c = if count == 0 {
            side * 0.6
        } else {
            (side * 0.32).max(own)
        };
        self.title(
            "ellipse",
            Rect::new(x - c / 2.0, y - c / 2.0, c, c),
            centre,
            0,
        );
        for ((i, b), (px, py, _)) in around.into_iter().enumerate().zip(places) {
            let frame = Rect::new(px - own / 2.0, py - own / 2.0, own, own);
            self.whole("ellipse", frame, b, i + 1);
        }
    }

    fn tree(&mut self, tops: &[Branch], sideways: bool) {
        let f = self.frame;
        let depth = tops.iter().map(Branch::depth).max().unwrap_or(1);
        let leaves: usize = tops.iter().map(Branch::leaves).sum();
        // Along the levels, and across them.
        let (along, across) = if sideways { (f.w, f.h) } else { (f.h, f.w) };
        let (a, a_step) = Self::parts(along, depth, if sideways { 0.3 } else { 0.5 });
        let (c, c_step) = Self::parts(across, leaves, if sideways { 0.25 } else { 0.15 });
        // Boxes keep a pleasant form.
        let (bw, bh) = if sideways {
            (a, c.min(a * 0.5))
        } else {
            (c.min(a * 2.5), a.min(c * 0.7))
        };
        let mut boxes = Vec::new();
        let mut leaf = 0.0;
        for (tone, b) in tops.iter().enumerate() {
            grow(b, 0, tone, &mut leaf, &mut boxes);
        }
        let used = if sideways {
            a + a_step * (depth - 1) as f32
        } else {
            bh + a_step.min(bh * 1.6) * (depth - 1) as f32
        };
        let step = if sideways {
            a_step
        } else {
            a_step.min(bh * 1.6)
        };
        let start = (along - used) / 2.0;
        let place = |level: usize, at: f32| {
            let middle = c_step * at + c / 2.0;
            let along = start + step * level as f32;
            if sideways {
                Rect::new(f.x + along, f.y + middle - bh / 2.0, bw, bh)
            } else {
                Rect::new(f.x + middle - bw / 2.0, f.y + along, bw, bh)
            }
        };
        for n in &boxes {
            let Some(parent) = n.parent else { continue };
            let from = place(n.level - 1, parent);
            let to = place(n.level, n.at);
            // Down, across, down.
            let points = if sideways {
                let (x, y) = (from.x + from.w, from.y + from.h / 2.0);
                let half = (x + to.x) / 2.0;
                let end = to.y + to.h / 2.0;
                [(x, y), (half, y), (half, end), (to.x, end)]
            } else {
                let (x, y) = (from.x + from.w / 2.0, from.y + from.h);
                let half = (y + to.y) / 2.0;
                let end = to.x + to.w / 2.0;
                [(x, y), (x, half), (end, half), (end, to.y)]
            };
            for p in points.windows(2) {
                if p[0] != p[1] {
                    self.line(p[0], p[1]);
                }
            }
        }
        for n in boxes {
            let paint = if n.level == 0 {
                Paint::Strong
            } else {
                Paint::Framed
            };
            self.put("roundRect", place(n.level, n.at), paint, n.tone)
                .entries = vec![n.entry];
        }
    }

    fn overlap(&mut self, tops: &[Branch]) {
        let f = self.frame;
        let side = f.w.min(f.h);
        let count = tops.len();
        if count == 1 {
            let frame = Rect::new(
                f.x + (f.w - side) / 2.0,
                f.y + (f.h - side) / 2.0,
                side,
                side,
            );
            self.whole("ellipse", frame, &tops[0], 0).paint = Paint::Clear;
            return;
        }
        if count == 2 {
            let d = (f.w / 1.65).min(f.h);
            let left = f.x + (f.w - d * 1.65) / 2.0;
            for (i, b) in tops.iter().enumerate() {
                let frame = Rect::new(left + d * 0.65 * i as f32, f.y + (f.h - d) / 2.0, d, d);
                self.whole("ellipse", frame, b, i).paint = Paint::Clear;
            }
            return;
        }
        // Neighbours overlap by a third.
        let reach = 2.0 * (std::f32::consts::PI / count as f32).sin();
        let r = side / 2.0 / (1.0 + reach * 0.75);
        let d = side - 2.0 * r;
        let places = self.around(count, d, d);
        for ((i, b), (x, y, _)) in tops.iter().enumerate().zip(places) {
            let frame = Rect::new(x - d / 2.0, y - d / 2.0, d, d);
            self.whole("ellipse", frame, b, i).paint = Paint::Clear;
        }
    }

    fn target(&mut self, tops: &[Branch]) {
        let f = self.frame;
        let count = tops.len();
        let side = (f.w * 0.6).min(f.h);
        let (x, y) = (f.x + side / 2.0, f.y + f.h / 2.0);
        for i in (0..count).rev() {
            let d = side * (i + 1) as f32 / count as f32;
            self.put(
                "ellipse",
                Rect::new(x - d / 2.0, y - d / 2.0, d, d),
                Paint::Strong,
                i,
            );
        }
        // The names stand to the right, each with a line to its circle.
        let left = f.x + side * 1.12;
        let (h, step) = Self::parts(side, count, 0.1);
        for (i, b) in tops.iter().enumerate() {
            let top = y - side / 2.0 + step * i as f32;
            // The lines leave at angles in the order of the names, so that
            // none crosses another.
            let radius = side * (i as f32 + 0.5) / count as f32 / 2.0;
            let spread = 120.0 * ((i as f32 + 0.5) / count as f32 - 0.5);
            self.line(turned(x, y, radius, spread), (left, top + h / 2.0));
            let s = self.whole("rect", Rect::new(left, top, f.x + f.w - left, h), b, i);
            s.paint = Paint::Bare;
        }
    }

    fn balance(&mut self, tops: &[Branch]) {
        let f = self.frame;
        // The first two are the sides; more go to them in turn.
        let gap = f.w * 0.06;
        let w = (f.w - gap) / 2.0;
        let head = f.h * 0.2;
        for (i, b) in tops.iter().take(2).enumerate() {
            let x = f.x + (w + gap) * i as f32;
            let mut entries = b.below();
            for extra in tops.iter().skip(2 + i).step_by(2) {
                entries.push(extra.entry);
                entries.extend(extra.below());
            }
            let s = self.put(
                "rect",
                Rect::new(x, f.y + head, w, f.h - head),
                Paint::Light,
                i,
            );
            s.entries = entries;
            s.is_list = true;
            self.title("rect", Rect::new(x, f.y, w, head), b, i);
        }
    }

    fn matrix(&mut self, tops: &[Branch]) {
        let f = self.frame;
        let gap = f.w.min(f.h) * 0.03;
        let columns = 2;
        let rows = tops.len().div_ceil(columns);
        let w = (f.w - gap) / 2.0;
        let h = (f.h - gap * (rows - 1) as f32).max(0.0) / rows as f32;
        for (i, b) in tops.iter().enumerate() {
            let (row, column) = (i / columns, i % columns);
            let frame = Rect::new(
                f.x + (w + gap) * column as f32,
                f.y + (h + gap) * row as f32,
                w,
                h,
            );
            self.whole("roundRect", frame, b, i);
        }
    }

    /// Layers that grow downwards or, in a funnel, upwards.
    fn layers(&mut self, tops: &[Branch], down: bool) {
        let f = self.frame;
        let count = tops.len();
        let h = f.h / count as f32;
        let gap = h * 0.04;
        // A funnel stays open at its foot.
        let end = if down { 0.25 } else { 0.0 };
        let width = |share: f32| f.w * (end + (1.0 - end) * share);
        for (i, b) in tops.iter().enumerate() {
            let place = if down { count - 1 - i } else { i };
            let (small, large) = (
                width(place as f32 / count as f32),
                width((place + 1) as f32 / count as f32),
            );
            let y = f.y + h * i as f32;
            let frame = Rect::new(f.x + (f.w - large) / 2.0, y, large, h - gap);
            let form = if small <= 0.0 {
                "triangle"
            } else {
                "trapezoid"
            };
            let slant = (large - small) / 2.0 / frame.w.min(frame.h) * 100_000.0;
            let s = self.put(form, frame, Paint::Strong, i);
            if form == "trapezoid" {
                s.adjusts = vec![("adj".into(), slant.round() as i64)];
            }
            if !down {
                s.entries = vec![b.entry];
                s.entries.extend(b.below());
                continue;
            }
            // Text would stand on its head with the shape, so it has a box of
            // its own.
            s.flip_v = true;
            let wide = (small + large) / 2.0;
            let area = Rect::new(f.x + (f.w - wide) / 2.0, y, wide, h - gap);
            self.whole("rect", area, b, i).paint = Paint::Over;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Letters half as wide as high, broken at spaces.
    fn measure(text: &str, size: f32, width: f32) -> (f32, f32) {
        let (mut lines, mut x, mut widest) = (1, 0.0f32, 0.0f32);
        for word in text.split(' ') {
            let w = word.chars().count() as f32 * size * 0.5;
            if x > 0.0 && x + w > width {
                lines += 1;
                x = 0.0;
            }
            x += w + size * 0.25;
            widest = widest.max(x - size * 0.25);
        }
        (widest, lines as f32 * size * 1.2)
    }

    fn entries(list: &[(&str, u8)]) -> Vec<Entry> {
        list.iter()
            .map(|(t, level)| Entry {
                text: t.to_string(),
                level: *level,
            })
            .collect()
    }

    const FRAME: Rect = Rect {
        x: 20.0,
        y: 10.0,
        w: 600.0,
        h: 400.0,
    };

    #[test]
    fn the_table_is_in_order() {
        for (i, d) in Diagram::all().enumerate() {
            assert_eq!(d as usize, i);
            assert_eq!(Diagram::from_name(d.name()), Some(d));
        }
    }

    #[test]
    fn every_entry_shows_once_and_inside() {
        let lists = [
            entries(&[("One", 0)]),
            entries(&[("Plan", 0), ("Build", 0), ("Test", 0)]),
            entries(&[
                ("Head", 0),
                ("Sales", 1),
                ("North", 2),
                ("South", 2),
                ("योजना", 1),
                ("Office", 0),
            ]),
            (0..9)
                .map(|i| Entry {
                    text: format!("Entry number {i}"),
                    level: 0,
                })
                .collect(),
        ];
        for d in Diagram::all() {
            for list in &lists {
                let shapes = diagram(d, list, FRAME, &measure);
                let mut seen: Vec<usize> = shapes.iter().flat_map(|s| s.entries.clone()).collect();
                seen.sort();
                assert_eq!(seen, (0..list.len()).collect::<Vec<_>>(), "{d:?}");
                for s in &shapes {
                    assert!(preset(s.preset).is_some());
                    let f = s.frame;
                    let inside = f.x >= FRAME.x - 0.1
                        && f.y >= FRAME.y - 0.1
                        && f.x + f.w <= FRAME.x + FRAME.w + 0.1
                        && f.y + f.h <= FRAME.y + FRAME.h + 0.1;
                    assert!(inside, "{d:?} {} of {}: {s:?}", s.preset, list.len());
                    assert!(s.entries.is_empty() || s.size >= SIZES.0 - 0.7, "{d:?}");
                }
            }
        }
    }

    #[test]
    fn a_tree_has_each_over_its_own() {
        let list = entries(&[("Head", 0), ("A", 1), ("B", 1), ("C", 1)]);
        let shapes = diagram(Diagram::Tree, &list, FRAME, &measure);
        let of = |i: usize| shapes.iter().find(|s| s.entries == [i]).unwrap().frame;
        assert!((of(0).x - of(2).x).abs() < 0.01);
        assert!(of(1).x + of(1).w < of(2).x && of(1).y > of(0).y + of(0).h);
        assert_eq!(of(1).y, of(3).y);
    }

    #[test]
    fn nonsense_does_no_harm() {
        let list = entries(&[("", 200), ("x", 3), ("y", 255), ("z", 0)]);
        for d in Diagram::all() {
            for frame in [
                Rect::new(0.0, 0.0, 0.0, 5.0),
                Rect::new(f32::NAN, 0.0, f32::INFINITY, 1.0),
                Rect::new(0.0, 0.0, 1.0, 1000.0),
            ] {
                diagram(d, &list, frame, &measure);
            }
            assert!(diagram(d, &[], FRAME, &measure).is_empty());
        }
    }
}
