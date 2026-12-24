//! Several objects at once: selecting them, lining them up, making a group
//! of them and taking one apart, and the list of all objects by name.
//!
//! The selection of the text covers the first of them; the others are kept
//! beside it and forgotten as soon as something else is selected or changed.

use ed_model::doc::{
    Block, Container, FromX, FromY, GroupPart, Inline, Media, Place, Placement, Pos, RichText,
    Shape, ShapeFill, ShapeGroup,
};
use ed_model::doc_ops::DocOp;
use ed_render::Rect;
use ed_render::shape::turned_bounds;
use ed_text::Shaper;

use super::DocEditor;
use super::objects::{MARK, extent};
use super::objects_arrange::Side;
use super::objects_edit::{ObjectSort, covering, set_extent, set_placement, sort_of};
use super::objects_paint::parts_drawn;

/// The objects selected beside the first one, for as long as that one is
/// selected and nothing has changed.
#[derive(Clone, Debug)]
pub(crate) struct Others {
    changes: u64,
    first: Pos,
    at: Vec<Pos>,
}

/// An object in the list of all.
#[derive(Clone, Debug, PartialEq)]
pub struct ListedObject {
    pub at: Pos,
    pub name: String,
    pub sort: ObjectSort,
    pub hidden: bool,
    /// Beside the text, so that it can be put over or under others.
    pub floats: bool,
    pub chosen: bool,
}

/// Where an object is, as it is seen: from the page's left, and absolute.
#[derive(Clone, Copy, Debug)]
struct Spot {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    /// The corner of its unturned frame, from the corner of its page.
    corner: [f64; 2],
}

/// `p` further right and down by pixels. A place that is not a distance,
/// such as the middle of the page, becomes one.
fn shifted(p: Placement, [dx, dy]: [f64; 2], corner: [f64; 2]) -> Placement {
    let emu = |v: f64| (v * 9525.0).round() as i64;
    let mut p = p;
    if dx != 0.0 {
        (p.from_x, p.x) = match p.x {
            Place::At(x) => (p.from_x, Place::At(x.saturating_add(emu(dx)))),
            _ => (FromX::Page, Place::At(emu(corner[0] + dx))),
        };
    }
    if dy != 0.0 {
        (p.from_y, p.y) = match p.y {
            Place::At(y) => (p.from_y, Place::At(y.saturating_add(emu(dy)))),
            _ => (FromY::Page, Place::At(emu(corner[1] + dy))),
        };
    }
    p
}

fn name_of(object: &Inline) -> &str {
    match object {
        Inline::Image(i) => &i.name,
        Inline::Shape(s) => &s.name,
        _ => "",
    }
}

fn label(sort: ObjectSort) -> &'static str {
    match sort {
        ObjectSort::Picture => "Picture",
        ObjectSort::Chart => "Chart",
        ObjectSort::Shape => "Shape",
        ObjectSort::TextBox => "Text Box",
        ObjectSort::Line => "Line",
        ObjectSort::Group => "Group",
        ObjectSort::Special => "Object",
    }
}

impl<S: Shaper> DocEditor<S> {
    /// Every selected object, the first one in front; none when the
    /// selection is text.
    pub fn chosen_objects(&self) -> Vec<Pos> {
        let Some(first) = self.core.chosen_object() else {
            return Vec::new();
        };
        let mut all = vec![first];
        if let Some(o) = &self.core.objects.others
            && (o.changes, o.first) == (self.changes, first)
        {
            all.extend(&o.at);
        }
        all
    }

    pub(crate) fn choose(&mut self, all: &[Pos]) {
        let Some((first, rest)) = all.split_first() else {
            return;
        };
        self.core.sel = covering(*first);
        self.core.objects.others = (!rest.is_empty()).then(|| Others {
            changes: self.changes,
            first: *first,
            at: rest.to_vec(),
        });
    }

    fn floats(&self, at: Pos) -> bool {
        self.core
            .object(at)
            .is_some_and(|o| o.placement().is_some())
    }

    /// Selects one more object, or one less: a click with Ctrl or Shift. As
    /// in Word, only objects beside the text can be selected together.
    pub fn toggle_object(&mut self, at: Pos) {
        let mut all = self.chosen_objects();
        if let Some(i) = all.iter().position(|p| *p == at) {
            if all.len() > 1 {
                all.remove(i);
                self.choose(&all);
            }
            return;
        }
        let story = self.core.doc.story(at.block);
        let together = all.iter().chain([&at]).all(|p| self.floats(*p))
            && all.iter().all(|p| self.core.doc.story(p.block) == story);
        match together && !all.is_empty() {
            true => {
                all.push(at);
                self.choose(&all);
            }
            false => self.select_object(at),
        }
    }

    /// The object at a point of the view, also where its text is.
    pub fn object_here(&mut self, p: ed_render::Point) -> Option<Pos> {
        let found = self.seen(|e| e.core.object_under(p))?;
        self.object_behind(found)
    }

    /// Takes hold of one of several selected objects: it is the first now.
    /// `false` when it is not one of them.
    pub fn lead_object(&mut self, at: Pos) -> bool {
        let mut all = self.chosen_objects();
        let i = all.iter().position(|p| *p == at).filter(|_| all.len() > 1);
        if let Some(i) = i {
            all.swap(0, i);
            self.choose(&all);
        }
        i.is_some()
    }

    /// The frames of the objects selected beside the first, unturned, as
    /// they were drawn last or as far as they are dragged, with how they are
    /// turned.
    pub fn other_frames(&self) -> Vec<(Rect, f32)> {
        let [dx, dy] = self.dragged().unwrap_or_default();
        let all = self.chosen_objects();
        let others = all.get(1..).unwrap_or_default().iter();
        let others: Vec<Pos> = others.map(|p| self.place_shown(*p)).collect();
        let seen = self.face().objects.seen.iter();
        seen.filter(|s| others.contains(&s.at))
            .map(|s| {
                let f = s.frame;
                let f = Rect::new(f.x + dx as f32, f.y + dy as f32, f.w, f.h);
                (f, s.degrees)
            })
            .collect()
    }

    fn spot(&mut self, at: Pos) -> Option<Spot> {
        let (x, y, w, h) = self.core.object_frame(at)?;
        let (.., degrees, _) = extent(self.core.object(at)?)?;
        let page = self.core.float_at(at).map(|f| f.page);
        let page = page.unwrap_or_else(|| self.core.page_of(y));
        let b = turned_bounds(Rect::new(0.0, 0.0, w, h), degrees);
        Some(Spot {
            x: f64::from(x + b.x),
            y: y + f64::from(b.y),
            w: b.w.into(),
            h: b.h.into(),
            corner: [
                f64::from(x - self.core.page_sheet(page).x),
                y - self.core.page_top(page),
            ],
        })
    }

    /// Changes several objects as one undo step; they stay selected.
    fn change_all(
        &mut self,
        label: &str,
        all: &[Pos],
        mut f: impl FnMut(usize, &mut Inline),
    ) -> bool {
        let mut ops = Vec::new();
        for (i, at) in all.iter().enumerate() {
            let Some(mut object) = self.core.doc.object_at(*at).cloned() else {
                return false;
            };
            f(i, &mut object);
            match self.core.doc.replace_object(*at, object) {
                Ok(more) => ops.extend(more),
                Err(_) => return false,
            }
        }
        if ops.is_empty() || !self.change(label, ops, all[0]) {
            return false;
        }
        self.choose(all);
        true
    }

    fn shift_all(&mut self, label: &str, all: &[Pos], by: &[[f64; 2]], spots: &[Spot]) -> bool {
        self.change_all(label, all, |i, o| {
            if let Some(p) = o.placement() {
                set_placement(o, Some(shifted(p, by[i], spots[i].corner)));
            }
        })
    }

    /// Lines the selected objects up with each other. `None` when there is
    /// only one: that goes by the margins.
    pub(super) fn align_many(&mut self, side: Side) -> Option<bool> {
        let all = self.chosen_objects();
        if all.len() < 2 {
            return None;
        }
        self.core.settle();
        let spots: Option<Vec<Spot>> = all.iter().map(|at| self.spot(*at)).collect();
        let Some(spots) = spots else {
            return Some(false);
        };
        let least = |f: fn(&Spot) -> f64| spots.iter().map(f).fold(f64::INFINITY, f64::min);
        let most = |f: fn(&Spot) -> f64| spots.iter().map(f).fold(f64::NEG_INFINITY, f64::max);
        let (left, right) = (least(|s| s.x), most(|s| s.x + s.w));
        let (top, bottom) = (least(|s| s.y), most(|s| s.y + s.h));
        let by = |s: &Spot| match side {
            Side::Left => [left - s.x, 0.0],
            Side::Center => [(left + right - s.w) / 2.0 - s.x, 0.0],
            Side::Right => [right - s.w - s.x, 0.0],
            Side::Top => [0.0, top - s.y],
            Side::Middle => [0.0, (top + bottom - s.h) / 2.0 - s.y],
            Side::Bottom => [0.0, bottom - s.h - s.y],
        };
        let by: Vec<_> = spots.iter().map(by).collect();
        Some(self.shift_all("Align", &all, &by, &spots))
    }

    /// Leaves the same room between the selected objects, from left to right
    /// or from top to bottom; the outer ones stay. It takes three.
    pub fn distribute_objects(&mut self, across: bool) -> bool {
        let all = self.chosen_objects();
        if all.len() < 3 {
            return false;
        }
        self.core.settle();
        let spots: Option<Vec<Spot>> = all.iter().map(|at| self.spot(*at)).collect();
        let Some(spots) = spots else {
            return false;
        };
        let line = |s: &Spot| if across { (s.x, s.w) } else { (s.y, s.h) };
        let mut row: Vec<usize> = (0..spots.len()).collect();
        row.sort_by(|a, b| line(&spots[*a]).0.total_cmp(&line(&spots[*b]).0));
        let (first, last) = (line(&spots[row[0]]), line(&spots[row[row.len() - 1]]));
        let filled: f64 = spots.iter().map(|s| line(s).1).sum();
        let room = (last.0 + last.1 - first.0 - filled) / (row.len() - 1) as f64;
        let mut by = vec![[0.0; 2]; spots.len()];
        let mut next = first.0;
        for i in row {
            let (from, long) = line(&spots[i]);
            by[i][usize::from(!across)] = next - from;
            next += long + room;
        }
        self.shift_all("Distribute", &all, &by, &spots)
    }

    /// How far the objects are dragged now, in pixels; `None` when the first
    /// one is not being moved.
    fn dragged(&self) -> Option<[f64; 2]> {
        let grab = self.core.objects.grab.as_ref()?;
        let trial = self.core.objects.trial.as_ref()?;
        let same = grab.object.size_and_turn() == trial.object.size_and_turn();
        let p = trial.object.placement().filter(|_| same)?;
        let (Place::At(x), Place::At(y)) = (p.x, p.y) else {
            return None;
        };
        let down = self.core.page_top(trial.page?) - self.core.page_top(grab.page);
        let px = |e: i64| e as f64 / 9525.0;
        Some([px(x - grab.from.x), px(y - grab.from.y) + down])
    }

    /// Lets go of several objects that are moved. `None` when it is one, or
    /// something else is done to it.
    pub(super) fn drop_many(&mut self, label: &str) -> Option<bool> {
        let all = self.chosen_objects();
        let by = self.dragged().filter(|_| all.len() > 1)?;
        self.cancel_drag();
        self.core.settle();
        Some(self.move_many(label, &all, by))
    }

    fn move_many(&mut self, label: &str, all: &[Pos], by: [f64; 2]) -> bool {
        let spots: Option<Vec<Spot>> = all.iter().map(|at| self.spot(*at)).collect();
        spots.is_some_and(|spots| self.shift_all(label, all, &vec![by; all.len()], &spots))
    }

    /// Moves several selected objects a little; `None` when it is one.
    pub(super) fn nudge_many(&mut self, dx: f32, dy: f32) -> Option<bool> {
        let all = self.chosen_objects();
        (all.len() > 1).then(|| self.move_many("Move", &all, [dx.into(), dy.into()]))
    }

    /// Takes several selected objects out; `false` when it is one or none,
    /// which goes the way of text.
    pub(super) fn delete_many(&mut self) -> bool {
        let mut all = self.chosen_objects();
        if all.len() < 2 {
            return false;
        }
        let first = all[0];
        all.sort_by_key(|p| std::cmp::Reverse((p.block.0, p.offset)));
        let mut ops = Vec::new();
        for at in &all {
            match self.core.doc.delete_object(*at) {
                Ok(more) => ops.extend(more),
                Err(_) => return false,
            }
        }
        let before = all.iter().filter(|p| before_in_block(**p, first)).count();
        let caret = Pos::new(first.block, first.offset - before * MARK);
        self.history.end_merge();
        let done = self.run("Delete", None, super::edit::Plan::at(ops, caret));
        self.history.end_merge();
        done.is_ok()
    }

    // ---- Groups ----

    pub fn can_group(&self) -> bool {
        self.chosen_objects().len() > 1
    }

    pub fn can_ungroup(&self) -> bool {
        self.chosen_objects().len() == 1 && self.object_sort() == Some(ObjectSort::Group)
    }

    /// Makes one object of the selected ones, where they are. They have to
    /// be on one page.
    pub fn group_objects(&mut self) -> bool {
        let all = self.chosen_objects();
        if all.len() < 2 {
            return false;
        }
        self.core.settle();
        let pages: Vec<_> = all
            .iter()
            .map(|at| self.core.float_at(*at).map(|f| f.page))
            .collect();
        if pages.iter().any(|p| p.is_none() || *p != pages[0]) {
            return false;
        }
        let spots: Option<Vec<Spot>> = all.iter().map(|at| self.spot(*at)).collect();
        let objects = all.iter().map(|at| self.core.object(*at).cloned());
        let (Some(spots), Some(objects)) = (spots, objects.collect::<Option<Vec<_>>>()) else {
            return false;
        };
        let x = spots.iter().map(|s| s.x).fold(f64::INFINITY, f64::min);
        let y = spots.iter().map(|s| s.y).fold(f64::INFINITY, f64::min);
        let right = spots.iter().map(|s| s.x + s.w).fold(x, f64::max);
        let bottom = spots.iter().map(|s| s.y + s.h).fold(y, f64::max);
        let emu = |v: f64| (v * 9525.0).round() as i64;
        let (width, height) = (emu(right - x).max(1), emu(bottom - y).max(1));
        // The corner of the page they are on, from the corner of the group.
        let page = |s: &Spot, at: Pos, core: &mut super::core::Core<S>| {
            let (fx, fy, ..) = core.object_frame(at)?;
            Some([s.corner[0] - (f64::from(fx) - x), s.corner[1] - (fy - y)])
        };
        let Some(corner) = page(&spots[0], all[0], &mut self.core) else {
            return false;
        };
        let Some(like) = objects[0].placement() else {
            return false;
        };
        let mut placement = shifted(
            like,
            [
                corner[0] - spots[0].corner[0],
                corner[1] - spots[0].corner[1],
            ],
            spots[0].corner,
        );
        let order = |o: &Inline| o.placement().map_or(0, |p| p.order);
        placement.order = objects.iter().map(order).max().unwrap_or(like.order);
        let mut stack: Vec<_> = objects.into_iter().zip(&spots).collect();
        stack.sort_by_key(|(o, _)| order(o));
        let parts = stack.into_iter().map(|(mut object, s)| {
            set_placement(&mut object, None);
            match &mut object {
                Inline::Image(i) => i.origin = None,
                Inline::Shape(s) => s.origin = None,
                _ => {}
            }
            GroupPart {
                x: emu(s.corner[0] - corner[0]),
                y: emu(s.corner[1] - corner[1]),
                object,
            }
        });
        let group = Shape {
            width,
            height,
            fill: ShapeFill::None,
            line: None,
            placement: Some(placement),
            name: self.free_name(ObjectSort::Group),
            group: Some(ShapeGroup {
                space: [0, 0, width, height],
                parts: parts.collect(),
            }),
            ..Shape::default()
        };
        let first = all[0];
        let Ok(mut ops) = self.core.doc.replace_object(first, Inline::Shape(group)) else {
            return false;
        };
        let mut rest = all[1..].to_vec();
        rest.sort_by_key(|p| std::cmp::Reverse((p.block.0, p.offset)));
        ops.extend(
            rest.iter()
                .map(|at| DocOp::DeleteText { at: *at, len: MARK }),
        );
        let before = rest.iter().filter(|p| before_in_block(**p, first)).count();
        let at = Pos::new(first.block, first.offset - before * MARK);
        self.change("Group", ops, at)
    }

    /// Makes the parts of the selected group objects of their own, where and
    /// as they are; they are all selected.
    pub fn ungroup_object(&mut self) -> bool {
        self.core.settle();
        let Some(at) = self.core.chosen_object() else {
            return false;
        };
        let Some(spot) = self.spot(at) else {
            return false;
        };
        let Some(Inline::Shape(s)) = self.core.object(at).cloned() else {
            return false;
        };
        let count = s.group.as_ref().map_or(0, |g| g.parts.len());
        if count == 0 {
            return false;
        }
        // One in the line is taken apart in front of the text.
        let base = s.placement.unwrap_or(Placement {
            wrap: ed_model::doc::Wrap::Front,
            from_x: FromX::Page,
            x: Place::At((spot.corner[0] * 9525.0) as i64),
            from_y: FromY::Page,
            y: Place::At((spot.corner[1] * 9525.0) as i64),
            order: self.core.next_order(),
            ..Placement::default()
        });
        // In EMU: a whole page has fewer than fit into the float.
        let frame = Rect::new(0.0, 0.0, s.width as f32, s.height as f32);
        let turn = (s.rotation as f32 / 60_000.0, s.flip);
        let format = self.core.doc.paragraph(at.block);
        let format = format.and_then(|p| p.text.format_at(at.offset)).cloned();
        let format = format.unwrap_or_default();
        let mut text = RichText::default();
        for (i, (part, f, (degrees, flip))) in parts_drawn(&s, frame, turn).into_iter().enumerate()
        {
            let mut object = part.clone();
            let t = ed_model::slides::Transform {
                x: 0,
                y: 0,
                width: f.w.round() as i64,
                height: f.h.round() as i64,
                rotation: ((degrees * 60_000.0).round() as i32).rem_euclid(21_600_000),
                flip_h: flip[0],
                flip_v: flip[1],
            };
            set_extent(&mut object, &t);
            let by = [f64::from(f.x) / 9525.0, f64::from(f.y) / 9525.0];
            let mut p = shifted(base, by, spot.corner);
            p.order = base.order.saturating_add(i as u32);
            set_placement(&mut object, Some(p));
            text.push_object(object, format.clone());
        }
        let ops = vec![
            DocOp::DeleteText { at, len: MARK },
            DocOp::InsertText { at, text },
        ];
        if !self.change("Ungroup", ops, at) {
            return false;
        }
        let parts = (0..count).map(|i| Pos::new(at.block, at.offset + i * MARK));
        let parts: Vec<Pos> = parts.collect();
        self.choose(&parts);
        true
    }

    // ---- The list ----

    /// The objects of the body, or of the header being edited, with those
    /// in the line last and the one on top first.
    pub fn object_list(&self) -> Vec<ListedObject> {
        let doc = &self.core.doc;
        let story = match self.core.story {
            h @ Container::Header(_) => h,
            _ => Container::Body,
        };
        let chosen = self.chosen_objects();
        let mut out = Vec::new();
        for block in doc.blocks_within(story) {
            let Some(Block::Paragraph(p)) = doc.block(block) else {
                continue;
            };
            for (offset, object) in p.text.objects_at() {
                let media = match object {
                    Inline::Image(i) => doc.media.get(&i.media),
                    _ => None,
                };
                let Some(sort) = sort_of(object, media.is_some_and(Media::is_chart)) else {
                    continue;
                };
                let at = Pos::new(block, offset);
                let name = match name_of(object) {
                    "" => label(sort),
                    name => name,
                };
                let order = object.placement().map(|p| p.order);
                out.push((
                    order,
                    ListedObject {
                        at,
                        name: name.to_string(),
                        sort,
                        hidden: object.is_hidden(),
                        floats: order.is_some(),
                        chosen: chosen.contains(&at),
                    },
                ));
            }
        }
        // `None` is less than any order, and equal ones: the later on top.
        out.reverse();
        out.sort_by_key(|o| std::cmp::Reverse(o.0));
        out.into_iter().map(|o| o.1).collect()
    }

    /// A name such as "Group 3" that no other object has.
    fn free_name(&self, sort: ObjectSort) -> String {
        let used: std::collections::HashSet<String> =
            self.object_list().into_iter().map(|o| o.name).collect();
        let mut names = (1..).map(|n| format!("{} {n}", label(sort)));
        names.find(|n| !used.contains(n)).unwrap_or_default()
    }

    /// Changes objects of the list without selecting them.
    fn change_listed(&mut self, label: &str, all: &[Pos], f: impl Fn(&mut Inline)) -> bool {
        let mut ops = Vec::new();
        for at in all {
            let Some(mut object) = self.core.doc.object_at(*at).cloned() else {
                return false;
            };
            f(&mut object);
            match self.core.doc.replace_object(*at, object) {
                Ok(more) => ops.extend(more),
                Err(_) => return false,
            }
        }
        if ops.is_empty() {
            return false;
        }
        let chosen = self.chosen_objects();
        let after = self.core.sel;
        self.history.end_merge();
        let plan = super::edit::Plan::new(ops, after);
        let done = self.run(label, None, plan).is_ok();
        self.history.end_merge();
        if done && !chosen.is_empty() {
            self.choose(&chosen);
        }
        done
    }

    /// Shows or hides objects, on the page and on paper.
    pub fn show_objects(&mut self, all: &[Pos], show: bool) -> bool {
        let label = if show { "Show object" } else { "Hide object" };
        self.change_listed(label, all, |o| match o {
            Inline::Image(i) => i.hidden = !show,
            Inline::Shape(s) => s.hidden = !show,
            _ => {}
        })
    }

    pub fn rename_object(&mut self, at: Pos, name: &str) -> bool {
        let name = name.trim();
        !name.is_empty()
            && self.change_listed("Rename object", &[at], |o| match o {
                Inline::Image(i) => i.name = name.to_string(),
                Inline::Shape(s) => s.name = name.to_string(),
                _ => {}
            })
    }
}

fn before_in_block(p: Pos, first: Pos) -> bool {
    p.block == first.block && p.offset < first.offset
}
