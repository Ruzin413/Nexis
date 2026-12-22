//! Operations for grouping, aligning and spreading out shapes. Positions
//! are those the user sees: a rotated shape counts with the upright box
//! around it.

use super::*;

/// Which edge or middle to line up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AlignShapes {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
}

/// What shapes are lined up with or spread over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArrangeIn {
    /// The box around the shapes.
    Selection,
    Slide,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    Horizontal,
    Vertical,
}

/// The box around several boxes, as left, top, right and bottom.
fn around(boxes: &[Transform]) -> [Emu; 4] {
    boxes.iter().fold(
        [Emu::MAX, Emu::MAX, Emu::MIN, Emu::MIN],
        |[l, t, r, b], x| {
            [
                l.min(x.x),
                t.min(x.y),
                r.max(x.x.saturating_add(x.width)),
                b.max(x.y.saturating_add(x.height)),
            ]
        },
    )
}

impl Presentation {
    /// The positions of `shapes` (inherited ones included), each once.
    fn places(
        &self,
        slide: SlideId,
        shapes: &[ShapeId],
    ) -> Result<Vec<(ShapeId, Transform)>, SlideError> {
        let s = self.slide(slide).ok_or(SlideError::NoSlide(slide))?;
        let mut out: Vec<(ShapeId, Transform)> = Vec::new();
        for id in shapes {
            if out.iter().any(|(x, _)| x == id) {
                continue;
            }
            s.find_shape(*id).ok_or(SlideError::NoShape(slide, *id))?;
            let t = self
                .placed_transform(slide, *id)
                .ok_or(SlideError::NotEditable(*id))?;
            out.push((*id, t));
        }
        Ok(out)
    }

    /// Lines shapes up; shapes already in place get no operation.
    pub fn align_shapes(
        &self,
        slide: SlideId,
        shapes: &[ShapeId],
        align: AlignShapes,
        within: ArrangeIn,
    ) -> Result<Vec<SlideOp>, SlideError> {
        let places = self.places(slide, shapes)?;
        let boxes: Vec<Transform> = places.iter().map(|(_, t)| t.bounds()).collect();
        let [l, t, r, b] = match within {
            ArrangeIn::Selection => around(&boxes),
            ArrangeIn::Slide => [0, 0, self.size.width, self.size.height],
        };
        let mut moves = Vec::new();
        for ((shape, place), x) in places.iter().zip(&boxes) {
            let middle = |from: Emu, to: Emu, size: Emu| {
                ((i128::from(from) + i128::from(to) - i128::from(size)) / 2) as Emu
            };
            let (dx, dy) = match align {
                AlignShapes::Left => (l.saturating_sub(x.x), 0),
                AlignShapes::Center => (middle(l, r, x.width).saturating_sub(x.x), 0),
                AlignShapes::Right => (r.saturating_sub(x.x.saturating_add(x.width)), 0),
                AlignShapes::Top => (0, t.saturating_sub(x.y)),
                AlignShapes::Middle => (0, middle(t, b, x.height).saturating_sub(x.y)),
                AlignShapes::Bottom => (0, b.saturating_sub(x.y.saturating_add(x.height))),
            };
            moves.extend(moved(*shape, place, dx, dy));
        }
        self.place_shapes(slide, &moves)
    }

    /// Makes the gaps between shapes equal. Within the selection the outer
    /// shapes stay; within the slide they go to its edges. Needs three
    /// shapes, or two within the slide.
    pub fn distribute_shapes(
        &self,
        slide: SlideId,
        shapes: &[ShapeId],
        axis: Axis,
        within: ArrangeIn,
    ) -> Result<Vec<SlideOp>, SlideError> {
        let mut places: Vec<(ShapeId, Transform, Transform)> = self
            .places(slide, shapes)?
            .into_iter()
            .map(|(id, t)| (id, t, t.bounds()))
            .collect();
        let least = match within {
            ArrangeIn::Selection => 3,
            ArrangeIn::Slide => 2,
        };
        if places.len() < least {
            return Err(SlideError::TooFew(places.len()));
        }
        let along = |b: &Transform| match axis {
            Axis::Horizontal => (b.x, b.width),
            Axis::Vertical => (b.y, b.height),
        };
        // By their middles, as they read across the slide.
        places.sort_by_key(|(_, _, b)| {
            let (at, size) = along(b);
            i128::from(at) * 2 + i128::from(size)
        });
        let (from, to) = match within {
            ArrangeIn::Slide => match axis {
                Axis::Horizontal => (0, self.size.width),
                Axis::Vertical => (0, self.size.height),
            },
            ArrangeIn::Selection => {
                let boxes: Vec<Transform> = places.iter().map(|p| p.2).collect();
                let [l, t, r, b] = around(&boxes);
                match axis {
                    Axis::Horizontal => (l, r),
                    Axis::Vertical => (t, b),
                }
            }
        };
        let sizes: i128 = places.iter().map(|p| i128::from(along(&p.2).1)).sum();
        let space = i128::from(to) - i128::from(from) - sizes;
        let gaps = places.len() as i128 - 1;
        let mut before = 0i128;
        let mut moves = Vec::new();
        for (i, (shape, place, b)) in places.iter().enumerate() {
            let (at, size) = along(b);
            let target = i128::from(from) + before + space * i as i128 / gaps;
            before += i128::from(size);
            let d = (target - i128::from(at)).clamp(Emu::MIN.into(), Emu::MAX.into()) as Emu;
            let (dx, dy) = match axis {
                Axis::Horizontal => (d, 0),
                Axis::Vertical => (0, d),
            };
            moves.extend(moved(*shape, place, dx, dy));
        }
        self.place_shapes(slide, &moves)
    }

    /// Puts shapes into a new group in front of where the frontmost of them
    /// was; nothing moves on the slide. Placeholders and tables cannot be
    /// grouped, as in PowerPoint. The group's id is in the operation's
    /// `insert`.
    pub fn group_shapes(
        &mut self,
        slide: SlideId,
        shapes: &[ShapeId],
    ) -> Result<SlideOp, SlideError> {
        let s = self.slide(slide).ok_or(SlideError::NoSlide(slide))?;
        for id in shapes {
            let x = s.shape(*id).ok_or(SlideError::NoShape(slide, *id))?;
            let fixed = x.placeholder.is_some() || matches!(x.kind, ShapeKind::Table(_));
            if fixed || x.transform.is_none() {
                return Err(SlideError::NotEditable(*id));
            }
        }
        // Back to front, whatever order they were picked in.
        let members: Vec<(usize, Shape)> = s
            .shapes
            .iter()
            .enumerate()
            .filter(|(_, x)| shapes.contains(&x.id))
            .map(|(i, x)| (i, x.clone()))
            .collect();
        if members.len() < 2 {
            return Err(SlideError::TooFew(members.len()));
        }
        let boxes: Vec<Transform> = members
            .iter()
            .filter_map(|(_, x)| Some(x.transform?.bounds()))
            .collect();
        let [l, t, r, b] = around(&boxes);
        let frame = Transform::new(l, t, r.saturating_sub(l), b.saturating_sub(t));
        let index = members.last().map_or(0, |m| m.0) + 1 - members.len();
        let id = self.new_shape_id();
        let mut group = Shape::new(
            id,
            &format!("Group {}", id.0),
            ShapeKind::Opaque(crate::doc::Opaque {
                kind: "group".into(),
                text: String::new(),
                raw: "".into(),
            }),
        );
        group.transform = Some(frame);
        let remove = members.iter().map(|(_, x)| x.id).collect();
        group.group = Some(Box::new(Group {
            x: frame.x,
            y: frame.y,
            width: frame.width,
            height: frame.height,
            shapes: members.into_iter().map(|(_, x)| x).collect(),
        }));
        group.check()?;
        Ok(SlideOp::ReplaceShapes {
            slide,
            remove,
            insert: vec![(index, group)],
        })
    }

    /// Takes a group apart: its shapes take its place, where they show now.
    pub fn ungroup_shape(&mut self, slide: SlideId, group: ShapeId) -> Result<SlideOp, SlideError> {
        let s = self.slide(slide).ok_or(SlideError::NoSlide(slide))?;
        let index = s
            .shape_index(group)
            .ok_or(SlideError::NoShape(slide, group))?;
        let mut inner = s.shapes[index]
            .ungrouped()
            .ok_or(SlideError::NotEditable(group))?;
        // A copied group may still hold the ids of the one it was copied from.
        let taken: Vec<ShapeId> = s.shapes.iter().map(|x| x.id).collect();
        for x in &mut inner {
            if taken.contains(&x.id) {
                self.renew_shape_ids(x);
            }
        }
        Ok(SlideOp::ReplaceShapes {
            slide,
            remove: vec![group],
            insert: inner
                .into_iter()
                .enumerate()
                .map(|(i, x)| (index + i, x))
                .collect(),
        })
    }

    /// Puts shapes where `places` says, in slide coordinates. A shape in a
    /// group moves within it, and the group's box grows or shrinks to fit.
    pub fn place_shapes(
        &self,
        slide: SlideId,
        places: &[(ShapeId, Transform)],
    ) -> Result<Vec<SlideOp>, SlideError> {
        let s = self.slide(slide).ok_or(SlideError::NoSlide(slide))?;
        let mut ops = Vec::new();
        let mut groups: Vec<Shape> = Vec::new();
        for (id, t) in places {
            if t.width < 0 || t.height < 0 {
                return Err(SlideError::BadSize(t.width, t.height));
            }
            let top = s.outermost(*id).ok_or(SlideError::NoShape(slide, *id))?;
            if top.id == *id {
                ops.push(SlideOp::SetTransform {
                    slide,
                    shape: *id,
                    transform: Some(*t),
                });
                continue;
            }
            let i = match groups.iter().position(|g| g.id == top.id) {
                Some(i) => i,
                None => {
                    groups.push(top.clone());
                    groups.len() - 1
                }
            };
            place_inside(&mut groups[i], *id, t);
        }
        ops.extend(groups.into_iter().map(|g| replace_with(s, slide, vec![g])));
        Ok(ops)
    }

    /// Removes shapes. A group left with one shape becomes that shape, and
    /// one left with none goes too.
    pub fn delete_shapes(
        &self,
        slide: SlideId,
        shapes: &[ShapeId],
    ) -> Result<Vec<SlideOp>, SlideError> {
        fn prune(mut x: Shape, gone: &[ShapeId]) -> Option<Shape> {
            if gone.contains(&x.id) {
                return None;
            }
            let Some(g) = &mut x.group else {
                return Some(x);
            };
            let before = g.shapes.len();
            g.shapes = std::mem::take(&mut g.shapes)
                .into_iter()
                .filter_map(|s| prune(s, gone))
                .collect();
            if g.shapes.len() < 2 && g.shapes.len() < before {
                return x.ungrouped()?.pop();
            }
            refit(&mut x);
            Some(x)
        }
        let s = self.slide(slide).ok_or(SlideError::NoSlide(slide))?;
        let mut ops = Vec::new();
        let mut done: Vec<ShapeId> = Vec::new();
        for id in shapes {
            let top = s.outermost(*id).ok_or(SlideError::NoShape(slide, *id))?;
            if done.contains(&top.id) {
                continue;
            }
            done.push(top.id);
            if shapes.contains(&top.id) {
                ops.push(SlideOp::DeleteShape {
                    slide,
                    shape: top.id,
                });
                continue;
            }
            ops.push(match prune(top.clone(), shapes) {
                Some(left) => SlideOp::ReplaceShapes {
                    slide,
                    remove: vec![top.id],
                    insert: vec![(index_after(s, top.id, &done, shapes), left)],
                },
                None => SlideOp::DeleteShape {
                    slide,
                    shape: top.id,
                },
            });
        }
        Ok(ops)
    }

    /// The work of [`SlideOp::ReplaceShapes`].
    pub(super) fn replace_shapes(
        &mut self,
        slide: SlideId,
        remove: &[ShapeId],
        insert: &[(usize, Shape)],
    ) -> Result<SlideOp, SlideError> {
        let s = self.slide(slide).ok_or(SlideError::NoSlide(slide))?;
        for (i, id) in remove.iter().enumerate() {
            if s.shape(*id).is_none() || remove[..i].contains(id) {
                return Err(SlideError::NoShape(slide, *id));
            }
        }
        for (_, x) in insert {
            self.check_shape(x)?;
        }
        let mut shapes = s.shapes.clone();
        let mut removed = Vec::new();
        let mut index = 0;
        shapes.retain(|x| {
            let go = remove.contains(&x.id);
            if go {
                removed.push((index, x.clone()));
            }
            index += 1;
            !go
        });
        for (at, x) in insert {
            if shapes.iter().any(|y| y.id == x.id) {
                return Err(SlideError::IdInUse(x.id.0));
            }
            if *at > shapes.len() {
                return Err(SlideError::BadIndex(*at));
            }
            shapes.insert(*at, x.clone());
        }
        // The inverse inserts at final places, so these must be as well.
        for (at, x) in insert {
            if shapes[*at].id != x.id {
                return Err(SlideError::BadIndex(*at));
            }
        }
        for (_, x) in insert {
            self.reserve_shape(x);
        }
        self.slide_mut(slide)?.shapes = shapes;
        Ok(SlideOp::ReplaceShapes {
            slide,
            remove: insert.iter().map(|(_, x)| x.id).collect(),
            insert: removed,
        })
    }
}

fn moved(shape: ShapeId, t: &Transform, dx: Emu, dy: Emu) -> Option<(ShapeId, Transform)> {
    (dx != 0 || dy != 0).then(|| {
        let to = Transform {
            x: t.x.saturating_add(dx),
            y: t.y.saturating_add(dy),
            ..*t
        };
        (shape, to)
    })
}

/// Operation that puts changed copies of top-level shapes in their place.
fn replace_with(s: &Slide, slide: SlideId, shapes: Vec<Shape>) -> SlideOp {
    SlideOp::ReplaceShapes {
        slide,
        remove: shapes.iter().map(|x| x.id).collect(),
        insert: shapes
            .into_iter()
            .map(|x| (s.shape_index(x.id).unwrap_or(0), x))
            .collect(),
    }
}

/// Index of a shape once those of `done` that are deleted outright are gone.
fn index_after(s: &Slide, id: ShapeId, done: &[ShapeId], gone: &[ShapeId]) -> usize {
    s.shapes
        .iter()
        .take_while(|x| x.id != id)
        .filter(|x| !(done.contains(&x.id) && gone.contains(&x.id)))
        .count()
}

/// Gives the shape `id` inside `outer` the place `to`, in the space `outer`
/// is in, and fits every group around it. False when it is not in there.
fn place_inside(outer: &mut Shape, id: ShapeId, to: &Transform) -> bool {
    if outer.id == id {
        outer.transform = Some(*to);
        return true;
    }
    let (Some(t), Some(group)) = (outer.transform, outer.group.as_deref_mut()) else {
        return false;
    };
    let inner = t.unmap_child(group, to);
    if !group.shapes.iter_mut().any(|s| place_inside(s, id, &inner)) {
        return false;
    }
    refit(outer);
    true
}

/// Fits a group's box to its shapes, which stay where they show.
fn refit(outer: &mut Shape) {
    let (Some(t), Some(group)) = (outer.transform, outer.group.as_deref_mut()) else {
        return;
    };
    let boxes: Vec<Transform> = group
        .shapes
        .iter()
        .filter_map(|s| Some(s.transform?.bounds()))
        .collect();
    if boxes.is_empty() {
        return;
    }
    let [l, top, r, b] = around(&boxes);
    let extent = Transform::new(l, top, r.saturating_sub(l), b.saturating_sub(top));
    if (extent.x, extent.y, extent.width, extent.height)
        == (group.x, group.y, group.width, group.height)
    {
        return;
    }
    let placed = t.map_child(group, &extent);
    outer.transform = Some(Transform {
        rotation: t.rotation,
        flip_h: t.flip_h,
        flip_v: t.flip_v,
        ..placed
    });
    (group.x, group.y, group.width, group.height) =
        (extent.x, extent.y, extent.width, extent.height);
}
