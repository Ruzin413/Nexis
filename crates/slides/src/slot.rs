//! Pictures that come into a place kept for them: they fill it, cut at the
//! sides where their form is another one, and may bring a small line with
//! their author.

use ed_editor::picture::picture_size;
use ed_model::doc::{Align, CharProp, Color, ThemeColor};
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    BodyProps, Crop, Picture, PlaceholderKind, Shape, ShapeId, ShapeKind, SlideError, SlideId,
    SlideParaProp, TextAnchor, Transform,
};
use ed_text::Shaper;

use crate::SlideEditor;

/// Pictures that come one after the other are one step to undo.
const COMING: u64 = 0x_51_07;
/// Height of a line with the author, in EMU, and its letters in half points.
const LINE: i64 = 150_000;
const LETTERS: u32 = 18;
/// Room over it, and how wide a letter is on average.
const OVER: i64 = 30_000;
const LETTER: i64 = 62_000;
const MOST_LINES: i64 = 3;
/// How the name of a place that is left for a picture begins; a number
/// follows where it was drawn.
const EMPTY: &str = "Picture goes here";

/// Whether this shape only keeps a place for a picture.
pub fn is_empty_place(shape: &Shape) -> bool {
    shape.name.starts_with(EMPTY)
}

/// What comes into a place.
pub enum Coming {
    /// The bytes of a picture file, its words for those who cannot see it,
    /// and who is to be named.
    Picture {
        bytes: Vec<u8>,
        alt: String,
        credit: Option<String>,
    },
    /// An icon of Nexis by its name.
    Icon(&'static str),
}

/// What stands there now, to be exchanged or taken out later.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Put {
    pub shape: Option<ShapeId>,
    pub credit: Option<ShapeId>,
    /// Text that was made narrower for it.
    pub aside: Vec<Aside>,
}

/// A text box that made room for a picture: where it was and where it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Aside {
    shape: ShapeId,
    before: Option<Transform>,
    after: Transform,
}

/// What is cut off a picture of `w` by `h` to have the form of `to`.
fn cut(w: u32, h: u32, to: &Transform) -> Crop {
    let (w, h) = (f64::from(w.max(1)), f64::from(h.max(1)));
    let (tw, th) = (to.width.max(1) as f64, to.height.max(1) as f64);
    let (have, want) = (w / h, tw / th);
    let side = |kept: f64| (((1.0 - kept) / 2.0) * 100_000.0).round() as i32;
    let mut crop = Crop::default();
    if have > want {
        (crop.left, crop.right) = (side(want / have), side(want / have));
    } else {
        // Faces and skies are at the top: less is cut there, and hardly
        // anything of an upright one, which mostly shows a person.
        let all = 2 * side(have / want);
        let top = if h > w * 1.1 { all / 8 } else { all / 5 };
        (crop.top, crop.bottom) = (top, all - top);
    }
    crop
}

impl<S: Shaper> SlideEditor<S> {
    /// Where a picture place is, as width by height.
    pub fn slot_ratio(&self, slide: SlideId, slot: Option<ShapeId>) -> f64 {
        let place = self.slot(slide, slot);
        place.width.max(1) as f64 / place.height.max(1) as f64
    }

    /// The first empty place for a picture on the slide that is shown.
    pub fn empty_picture_place(&self) -> Option<ShapeId> {
        let slide = self.deck.pres.slide(self.current_slide()?)?;
        let empty = slide.shapes.iter().find(|s| is_empty_place(s));
        empty.map(|s| s.id)
    }

    /// The place itself, or on a slide without one the right part.
    fn slot(&self, slide: SlideId, slot: Option<ShapeId>) -> Transform {
        let pres = &self.deck.pres;
        let found = slot.and_then(|s| {
            pres.placed_transform(slide, s)
                .or_else(|| pres.shape_transform(slide, s))
        });
        let found = found.filter(|t| t.width > 0 && t.height > 0);
        found.unwrap_or_else(|| {
            let (w, h) = (pres.size.width, pres.size.height);
            Transform::new(w * 58 / 100, h * 26 / 100, w * 36 / 100, h * 56 / 100)
        })
    }

    /// The text on a slide that a picture at `place` would cover, narrower.
    fn aside(&self, slide: SlideId, place: &Transform) -> Vec<Aside> {
        let pres = &self.deck.pres;
        let shapes = pres.slide(slide).map_or(&[][..], |s| s.shapes.as_slice());
        let wide = pres.size.width;
        let narrower = |s: &Shape| {
            s.text().filter(|t| !t.to_plain().trim().is_empty())?;
            let at = pres.shape_transform(slide, s.id)?;
            let beside = at.x + at.width <= place.x || at.x >= place.x + place.width;
            let above = at.y + at.height <= place.y || at.y >= place.y + place.height;
            let width = place.x - wide * 2 / 100 - at.x;
            // Hardly a word would fit into less.
            let some = width >= wide / 5 && width >= at.width * 2 / 5;
            if beside || above || at.rotation != 0 || !some {
                return None;
            }
            Some(Aside {
                shape: s.id,
                before: s.transform,
                after: Transform { width, ..at },
            })
        };
        shapes.iter().filter_map(narrower).collect()
    }

    /// Puts something in the place `slot` of a slide, instead of what is
    /// there and of `before`, which came there earlier.
    pub fn put_in_slot(
        &mut self,
        slide: SlideId,
        slot: Option<ShapeId>,
        before: &Put,
        new: Coming,
    ) -> Result<Put, SlideError> {
        let mut place = self.slot(slide, before.shape.or(slot));
        // The line with the author below it was cut from the same place,
        // unless the user has moved one of them since.
        let line = before.credit.filter(|_| before.shape.is_some());
        let line = line.and_then(|c| self.deck.pres.shape_transform(slide, c));
        if let Some(line) = line
            .filter(|l| (l.x, l.width) == (place.x, place.width) && l.y == place.y + place.height)
        {
            place.height += line.height;
        }
        let place = Transform {
            rotation: 0,
            flip_h: false,
            flip_v: false,
            ..place
        };
        let mut gone: Vec<ShapeId> = [before.shape.or(slot), before.credit]
            .into_iter()
            .flatten()
            .collect();
        let shapes = &self
            .deck
            .pres
            .slide(slide)
            .ok_or(SlideError::NoSlide(slide))?
            .shapes;
        // The sign that stood in the empty place.
        let middle = (place.x + place.width / 2, place.y + place.height / 2);
        let sign = |s: &&Shape| {
            let at = s.transform.map(|t| t.bounds());
            let inside = at.is_some_and(|t| {
                (t.x..=t.x + t.width).contains(&middle.0)
                    && (t.y..=t.y + t.height).contains(&middle.1)
                    && t.width < place.width
                    && t.height < place.height
            });
            inside && s.name.starts_with("Icon ")
        };
        let empty = slot.and_then(|s| shapes.iter().find(|x| x.id == s));
        if empty.is_some_and(is_empty_place) {
            gone.extend(shapes.iter().filter(sign).map(|s| s.id));
        }
        gone.retain(|id| shapes.iter().any(|s| s.id == *id));
        let index = gone
            .iter()
            .filter_map(|id| shapes.iter().position(|s| s.id == *id));
        let index = index.min().unwrap_or(shapes.len());

        let id = self.deck.pres.new_shape_id();
        // Where no place was kept, the text makes room once.
        let free = slot.is_none() && before.shape.is_none();
        let aside = match free {
            true => self.aside(slide, &place),
            false => Vec::new(),
        };
        let moved: Vec<SlideOp> = aside
            .iter()
            .map(|a| SlideOp::SetTransform {
                slide,
                shape: a.shape,
                transform: Some(a.after),
            })
            .collect();
        let mut put = Put {
            shape: Some(id),
            credit: None,
            aside: if free { aside } else { before.aside.clone() },
        };
        let mut made = Vec::new();
        match new {
            Coming::Icon(name) => {
                let icon = crate::form::new_icon(id, place, name);
                made.push(icon.ok_or(SlideError::NotEditable(id))?);
            }
            Coming::Picture { bytes, alt, credit } => {
                let (w, h) = picture_size(&bytes).ok_or(SlideError::NoMedia(alt.clone()))?;
                let mut place = place;
                if let Some(credit) = credit {
                    let line = self.deck.pres.new_shape_id();
                    let (credit, high) = credit_in(&credit, place.width);
                    let whole = place.height;
                    place.height = (whole - high).max(whole / 2);
                    let under = Transform::new(place.x, place.y + place.height, place.width, high);
                    made.push(credit_line(line, under, &credit));
                    put.credit = Some(line);
                }
                let media = self.add_media(bytes, &alt)?;
                let picture = Picture {
                    media,
                    crop: cut(w, h, &place),
                    clip: None,
                };
                let name = format!("Picture {}", id.0);
                let mut shape = Shape::new(id, &name, ShapeKind::Picture(picture));
                shape.transform = Some(place);
                shape.description = alt;
                made.insert(0, shape);
            }
        }
        let gone = gone
            .into_iter()
            .map(|shape| SlideOp::DeleteShape { slide, shape });
        let made = made
            .into_iter()
            .enumerate()
            .map(|(n, shape)| SlideOp::InsertShape {
                slide,
                index: index + n,
                shape: Box::new(shape),
            });
        let ops = moved.into_iter().chain(gone).chain(made).collect();
        self.edit("Insert pictures", Some(COMING), ops, |_, v| v.clone())?;
        Ok(put)
    }

    /// Takes out what came.
    pub fn take_out(&mut self, slide: SlideId, put: &Put) -> Result<(), SlideError> {
        let there = |id: &ShapeId| self.deck.pres.shape(slide, *id).is_some();
        let gone = [put.shape, put.credit].into_iter().flatten().filter(there);
        let gone = gone.map(|shape| SlideOp::DeleteShape { slide, shape });
        // The text gets its room back, unless the user moved it since.
        let as_left = |a: &&Aside| {
            let at = self.deck.pres.shape(slide, a.shape);
            at.is_some_and(|s| s.transform == Some(a.after))
        };
        let back = put.aside.iter().filter(as_left);
        let back = back.map(|a| SlideOp::SetTransform {
            slide,
            shape: a.shape,
            transform: a.before,
        });
        let ops = gone.chain(back).collect();
        self.edit("Insert pictures", Some(COMING), ops, |_, v| v.clone())
    }

    /// Takes out an empty place that gets no picture, with its sign.
    pub fn remove_empty(&mut self, slide: SlideId, slot: ShapeId) -> Result<(), SlideError> {
        let place = self.slot(slide, Some(slot)).bounds();
        let shapes = self
            .deck
            .pres
            .slide(slide)
            .map_or(&[][..], |s| s.shapes.as_slice());
        let Some(empty) = shapes.iter().find(|s| s.id == slot) else {
            return Ok(());
        };
        let own = is_empty_place(empty);
        if !own
            && !empty
                .placeholder
                .as_ref()
                .is_some_and(|p| p.kind == PlaceholderKind::Picture)
        {
            return Ok(());
        }
        let sign = |s: &&Shape| {
            let inside = s.transform.map(|t| t.bounds()).is_some_and(|t| {
                t.x > place.x
                    && t.y > place.y
                    && t.x + t.width < place.x + place.width
                    && t.y + t.height < place.y + place.height
            });
            own && inside && s.name.starts_with("Icon ")
        };
        let gone = shapes.iter().filter(sign).map(|s| s.id).chain([slot]);
        let ops = gone.map(|shape| SlideOp::DeleteShape { slide, shape });
        let ops = ops.collect();
        self.edit("Insert pictures", Some(COMING), ops, |_, v| v.clone())
    }

    /// Whether a slide and its place are in the presentation by now.
    pub fn has_slot(&self, slide: SlideId, slot: Option<ShapeId>) -> bool {
        let pres = &self.deck.pres;
        pres.slide(slide).is_some() && slot.is_none_or(|s| pres.shape(slide, s).is_some())
    }

    /// A slide at the end with this list, such as the authors of pictures.
    pub fn add_credits(&mut self, title: &str, lines: &[String]) -> Result<(), SlideError> {
        let made = crate::template::Slide {
            title: title.to_owned(),
            text: lines.join("\n"),
            ..Default::default()
        };
        let last = self.deck.pres.slide_ids().last().copied();
        let (op, _) = crate::template::new_slide(&mut self.deck.pres, last, &made)?;
        self.edit("Insert pictures", Some(COMING), vec![op], |_, v| v.clone())
    }
}

/// The credit as it fits under a picture so wide, with the height it needs.
/// Only a very long title is cut: author, license and place stay whole.
fn credit_in(credit: &str, width: i64) -> (String, i64) {
    let in_line = (width / LETTER).max(8);
    let most = (in_line * MOST_LINES - in_line / 4).max(24) as usize;
    let count = credit.chars().count();
    let mut text = credit.to_owned();
    if count > most
        && let (Some(a), Some(b)) = (credit.find('\u{201c}'), credit.find('\u{201d}'))
        && a < b
    {
        let from = a + '\u{201c}'.len_utf8();
        let title: Vec<char> = credit[from..b].chars().collect();
        let keep = title.len().saturating_sub(count - most + 1).max(8);
        if keep < title.len() {
            let short: String = title[..keep].iter().collect();
            text = format!(
                "{}{}\u{2026}{}",
                &credit[..from],
                short.trim_end(),
                &credit[b..]
            );
        }
    }
    let lines = (text.chars().count() as i64 + in_line - 1) / in_line;
    (text, OVER + LINE * lines.clamp(1, MOST_LINES + 1))
}

fn credit_line(id: ShapeId, at: Transform, text: &str) -> Shape {
    let mut s = Shape::text_box(id, at, text);
    s.name = format!("Picture credit {}", id.0);
    if let ShapeKind::Auto(a) = &mut s.kind
        && let Some(body) = &mut a.text
    {
        body.props = BodyProps {
            anchor: Some(TextAnchor::Top),
            inset_left: Some(0),
            inset_top: Some(OVER),
            inset_right: Some(0),
            inset_bottom: Some(0),
            wrap: Some(true),
            ..BodyProps::default()
        };
        let color = Color::Theme {
            color: ThemeColor::Text2,
            tint: None,
            shade: None,
        };
        let look = [
            CharProp::Size(Some(LETTERS)),
            CharProp::SizeCs(Some(LETTERS)),
            CharProp::Color(Some(color)),
        ];
        for p in &mut body.paragraphs {
            for span in &mut p.text.spans {
                look.iter().for_each(|l| span.format.apply(l));
            }
            look.iter().for_each(|l| p.end.apply(l));
            p.format.apply(&SlideParaProp::Align(Some(Align::Left)));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::{Block, Slide, new_slide};
    use ed_model::slides::Presentation;
    use ed_text::FakeShaper;

    fn coming(w: usize, h: usize, credit: Option<&str>) -> Coming {
        Coming::Picture {
            bytes: crate::png::png(w, h, &vec![90; w * h * 3], false),
            alt: "Two hands plant a tree".into(),
            credit: credit.map(str::to_owned),
        }
    }

    #[test]
    fn what_is_cut_leaves_the_form_of_the_place() {
        let to = Transform::new(0, 0, 200, 100);
        // Twice as high as needed: half of it goes, less at the top.
        let crop = cut(100, 100, &to);
        assert_eq!((crop.left, crop.right), (0, 0));
        assert_eq!(crop.top + crop.bottom, 50_000);
        assert!(crop.top < crop.bottom);
        // An upright one keeps its head.
        let face = cut(100, 200, &to);
        assert_eq!(face.top + face.bottom, 75_000);
        assert!(face.top < 10_000, "{face:?}");
        let crop = cut(400, 100, &to);
        assert_eq!((crop.left, crop.right, crop.top), (25_000, 25_000, 0));
        assert_eq!(cut(200, 100, &to), Crop::default());
    }

    #[test]
    fn a_picture_fills_its_place_and_can_be_exchanged() {
        let (mut pres, _) = ed_pptx::blank().unwrap();
        let show = Block::Picture(Default::default());
        let made = Slide {
            title: "Step two".into(),
            show: Some(show),
            ..Slide::default()
        };
        let (op, _) = new_slide(&mut pres, None, &made).unwrap();
        ed_model::history::Document::apply(&mut pres, &op).unwrap();
        let slide = pres.slide_ids()[1];
        let empty = |s: &&Shape| is_empty_place(s);
        let slot = pres
            .slide(slide)
            .unwrap()
            .shapes
            .iter()
            .find(empty)
            .unwrap();
        let (slot, place) = (slot.id, slot.transform.unwrap());
        let mut e = SlideEditor::new(FakeShaper, pres);
        let before = e.presentation().clone();
        assert!(e.has_slot(slide, Some(slot)));

        let first = coming(300, 300, Some("\u{201c}Hands\u{201d} by A, CC BY 4.0"));
        let put = e
            .put_in_slot(slide, Some(slot), &Put::default(), first)
            .unwrap();
        let shape = |e: &SlideEditor<FakeShaper>, id: Option<ShapeId>| {
            e.presentation().shape(slide, id.unwrap()).cloned()
        };
        let picture = shape(&e, put.shape).unwrap();
        let line = shape(&e, put.credit).unwrap();
        assert_eq!(picture.description, "Two hands plant a tree");
        let (at, below) = (picture.transform.unwrap(), line.transform.unwrap());
        assert_eq!((at.x, at.y, at.width), (place.x, place.y, place.width));
        // Together they are as high as the place.
        assert_eq!(at.height + below.height, place.height);
        assert_eq!(below.y, at.y + at.height);
        // The sign of the empty place is gone too.
        let names = |e: &SlideEditor<FakeShaper>| -> Vec<String> {
            let shapes = &e.presentation().slide(slide).unwrap().shapes;
            shapes.iter().map(|s| s.name.clone()).collect()
        };
        assert!(
            names(&e)
                .iter()
                .all(|n| !n.starts_with("Icon ") && !n.starts_with(EMPTY))
        );

        // Another one without an author takes the whole height again.
        let next = e
            .put_in_slot(slide, Some(slot), &put, coming(800, 200, None))
            .unwrap();
        assert!(shape(&e, put.shape).is_none() && shape(&e, put.credit).is_none());
        assert_eq!(
            shape(&e, next.shape).unwrap().transform.unwrap().height,
            place.height
        );
        let icon = e
            .put_in_slot(slide, Some(slot), &next, Coming::Icon("camera"))
            .unwrap();
        assert!(shape(&e, icon.shape).is_some());
        e.take_out(slide, &icon).unwrap();
        // All of it is one step. The bytes of pictures stay until the file is
        // saved, which leaves out those nobody uses.
        assert!(e.undo());
        let slides = |p: &Presentation| {
            let mut p = p.clone();
            p.media.clear();
            p
        };
        assert_eq!(slides(e.presentation()), slides(&before));
        let wrong = Coming::Picture {
            bytes: b"no picture".to_vec(),
            alt: String::new(),
            credit: None,
        };
        // Without a picture the grey place and its sign go too.
        e.remove_empty(slide, slot).unwrap();
        assert_eq!(names(&e).len(), 1, "only the title: {:?}", names(&e));
        assert!(e.undo());
        let refused = e.put_in_slot(slide, Some(slot), &Put::default(), wrong);
        assert!(refused.is_err());
        assert_eq!(slides(e.presentation()), slides(&before));
    }

    /// Without a kept place the picture comes to the right, where text may be.
    #[test]
    fn text_makes_room_for_a_picture_and_gets_it_back() {
        let (mut pres, _) = ed_pptx::blank().unwrap();
        let made = Slide {
            title: "Beginnings in Liverpool".into(),
            text: "Nights at the Cavern Club and in Hamburg".into(),
            ..Slide::default()
        };
        let (op, _) = new_slide(&mut pres, None, &made).unwrap();
        ed_model::history::Document::apply(&mut pres, &op).unwrap();
        let slide = pres.slide_ids()[1];
        let mut e = SlideEditor::new(FakeShaper, pres);
        let texts = |e: &SlideEditor<FakeShaper>| -> Vec<(ShapeId, Transform)> {
            let pres = e.presentation();
            let with = pres.slide(slide).unwrap().shapes.iter();
            let with = with.filter(|s| s.text().is_some_and(|t| !t.to_plain().is_empty()));
            with.filter_map(|s| Some((s.id, pres.shape_transform(slide, s.id)?)))
                .collect()
        };
        let before = texts(&e);
        let put = e
            .put_in_slot(slide, None, &Put::default(), coming(300, 300, None))
            .unwrap();
        let at = |e: &SlideEditor<FakeShaper>, p: &Put| {
            let picture = p.shape.unwrap();
            e.presentation().shape_transform(slide, picture).unwrap()
        };
        let covers = |a: &Transform, b: &Transform| {
            a.x < b.x + b.width
                && b.x < a.x + a.width
                && a.y < b.y + b.height
                && b.y < a.y + a.height
        };
        let picture = at(&e, &put);
        assert!(before.iter().any(|(_, t)| covers(t, &picture)));
        let now = texts(&e);
        let mut texts_now = now.iter().filter(|(id, _)| Some(*id) != put.shape);
        assert!(texts_now.all(|(_, t)| !covers(t, &picture)), "{now:?}");
        // Another picture in its place changes nothing more.
        let other = e
            .put_in_slot(slide, None, &put, coming(200, 100, None))
            .unwrap();
        assert_eq!(at(&e, &other), picture);
        assert_eq!(texts(&e), now);
        e.take_out(slide, &other).unwrap();
        assert_eq!(texts(&e), before);
    }

    #[test]
    fn a_credit_stays_under_its_picture() {
        // A picture six centimetres wide, as on a slide with two columns.
        let wide = 2_200_000;
        let long = format!(
            "\u{201c}{}\u{201d} by Ank Kumar, CC BY-SA 4.0, via Wikimedia Commons",
            "Stained glass window with a portrait of a musician ".repeat(4)
        );
        let (text, high) = credit_in(&long, wide);
        let in_line = wide / LETTER;
        assert!(
            text.chars().count() as i64 <= in_line * MOST_LINES,
            "{text}"
        );
        assert!(text.contains('\u{2026}'));
        assert!(text.ends_with("by Ank Kumar, CC BY-SA 4.0, via Wikimedia Commons"));
        assert_eq!(high, OVER + 3 * LINE);
        let short = "\u{201c}Hands\u{201d} by A, CC0";
        assert_eq!(credit_in(short, wide), (short.to_owned(), OVER + LINE));
        assert_eq!(credit_in("Painted by AI", wide).1, OVER + LINE);
        // Nepali titles are cut between letters, not inside one.
        let nepali = format!("\u{201c}{}\u{201d} by B, CC0", "काठमाडौँ ".repeat(40));
        assert!(credit_in(&nepali, wide).0.ends_with("by B, CC0"));
    }
}
