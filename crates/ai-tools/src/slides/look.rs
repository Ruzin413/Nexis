//! Looking at slides: a picture for models that see, and for all of them a
//! list of what is wrong. The app draws and checks; here is chosen what is
//! shown, and layouts nobody uses yet get a slide with sample text.

use ed_model::doc::{Color, ThemeColor};
use ed_model::history::Document;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    Fill, LayoutId, PlaceholderKind, Presentation, ShapeId, ShapeKind, SlideId, TextAnchor,
    TextBody,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::pages::{Page, find_page};
use super::words::faults;
use super::{LayoutArg, SlideTools, place_name, takes_text};

/// Most slides in one look.
pub const MAX_SHOWN: usize = 6;
/// Most looks in one request; each picture costs the user.
const MAX_LOOKS: usize = 5;

/// What the app sees of some slides.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    /// All of them in one picture, encoded, if one was asked for.
    pub picture: Option<Vec<u8>>,
    /// For each slide what is wrong with it, in words.
    pub problems: Vec<Vec<String>>,
    /// For each slide what could look better but may stay.
    pub advice: Vec<Vec<String>>,
}

/// Draws and checks slides. The app has the fonts for it.
pub trait SlideEyes {
    fn look(&mut self, pres: &Presentation, slides: &[SlideId], picture: bool) -> Seen;

    /// These slides look different now: the user may want to see it.
    fn changed(&mut self, _: &Presentation, _: &[SlideId]) {}
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LookArgs {
    #[serde(default)]
    slides: Vec<u64>,
    #[serde(default)]
    layouts: Vec<LayoutArg>,
}

fn has_text(pres: &Presentation, slide: SlideId) -> bool {
    let shapes = pres.slide(slide).into_iter().flat_map(|s| &s.shapes);
    let mut texts = shapes.filter_map(|s| s.text());
    texts.any(|t| !t.to_plain().trim().is_empty())
}

/// A slide with sample text made from a layout, on a copy.
fn sample(pres: &mut Presentation, layout: LayoutId) -> Option<SlideId> {
    let op = pres.add_slide(layout, pres.slide_ids().len()).ok()?;
    let SlideOp::InsertSlide {
        index,
        section,
        id,
        mut slide,
    } = op
    else {
        return None;
    };
    for shape in &mut slide.shapes {
        let kind = shape.placeholder.as_ref().map(|p| p.kind.master_kind());
        let picture = place_name(shape) == Some("picture");
        let text = match kind {
            Some(PlaceholderKind::Title) => "The title of this slide",
            _ if picture => "Picture",
            _ if place_name(shape) == Some("subtitle") => "One line below the title",
            _ if takes_text(shape) => {
                "The first point of the slide\nA second point that is a little longer than the first\nThe third point"
            }
            _ => continue,
        };
        if picture {
            shape.fill = Some(Fill::Solid(Color::Theme {
                color: ThemeColor::Text1,
                tint: Some(110),
                shade: None,
            }));
        }
        if let ShapeKind::Auto(a) = &mut shape.kind {
            let mut body = TextBody::plain(text);
            if picture {
                body.props.anchor = Some(TextAnchor::Middle);
            }
            a.text = Some(body);
        }
    }
    let op = SlideOp::InsertSlide {
        index,
        section,
        id,
        slide,
    };
    pres.apply(&op).ok()?;
    Some(id)
}

impl SlideTools<'_> {
    /// An empty place the user is asked about is no fault.
    fn leave_asked(&self, problems: &mut Vec<String>) {
        let waits = |p: &String| {
            let of = |s: &ShapeId| p.contains(&format!("(id {})", s.0));
            p.contains(" is empty") && self.asked.iter().any(of)
        };
        problems.retain(|p| !waits(p));
    }

    /// Advice about a slide's looks, unless it was given before.
    fn advice(&mut self, slide: SlideId, advice: Vec<String>) -> Option<Value> {
        let new = !advice.is_empty() && self.advised.insert(slide);
        new.then(|| json!(advice))
    }

    /// Puts what is wrong with new slides into the answer about them, which
    /// is one slide or a list of them.
    pub(super) fn say_problems(&mut self, slides: &[SlideId], out: &mut Value) {
        let Some(eyes) = &mut self.eyes else {
            return;
        };
        let seen = eyes.look(&self.scratch, slides, false);
        let mut advice = seen.advice.into_iter();
        for (i, (id, mut problems)) in slides.iter().zip(seen.problems).enumerate() {
            self.leave_asked(&mut problems);
            problems.extend(faults(&self.scratch, *id));
            let advice = self.advice(*id, advice.next().unwrap_or_default());
            let about = match out.get_mut("slides") {
                Some(list) => &mut list[i],
                None => &mut *out,
            };
            if !problems.is_empty() {
                about["problems"] = json!(problems);
            }
            if let Some(advice) = advice {
                about["could_be_better"] = advice;
            }
        }
    }

    /// Remembers a page the model worked on: a look without arguments
    /// shows those.
    pub(super) fn see(&mut self, page: Page) {
        let page = match page {
            // Numbers change when slides move.
            Page::Slide(id, _) => Page::Slide(id, 0),
            other => other,
        };
        self.worked_on.retain(|p| *p != page);
        self.worked_on.push(page);
    }

    pub(super) fn look(&mut self, args: LookArgs) -> Result<Value, String> {
        if self.eyes.is_none() {
            return Err("Slides cannot be looked at here.".into());
        }
        if self.looks >= MAX_LOOKS {
            return Err(format!(
                "You have looked {MAX_LOOKS} times, which is enough. Tell the user what you made."
            ));
        }
        let mut pages: Vec<Page> = Vec::new();
        for id in &args.slides {
            let (id, number) = self.slide_number(*id)?;
            pages.push(Page::Slide(id, number));
        }
        for layout in &args.layouts {
            pages.push(find_page(&self.scratch, layout)?);
        }
        if pages.is_empty() {
            pages.clone_from(&self.worked_on);
        }
        if pages.is_empty() {
            let ids = self.scratch.slide_ids().iter();
            pages.extend(ids.enumerate().map(|(i, id)| Page::Slide(*id, i + 1)));
        }
        // The master shows on the layouts.
        let mut all: Vec<Page> = Vec::new();
        for page in pages {
            let more: Vec<Page> = match page {
                Page::Master(id) => {
                    let layouts = self.scratch.masters.get(&id).map(|m| m.layouts.as_slice());
                    let layouts = layouts.unwrap_or_default().iter();
                    layouts.map(|l| Page::Layout(*l)).collect()
                }
                other => vec![other],
            };
            for page in more {
                if !all.contains(&page) {
                    all.push(page);
                }
            }
        }
        let left_out = all.len().saturating_sub(MAX_SHOWN);
        all.truncate(MAX_SHOWN);

        let mut pres = self.scratch.clone();
        let (mut slides, mut shown) = (Vec::new(), Vec::new());
        for page in all {
            let (id, about) = match page {
                Page::Slide(id, _) => {
                    // The number of when it was drawn may have changed.
                    let number = pres.slide_index(id).map(|i| i + 1);
                    let Some(number) = number else { continue };
                    (id, json!({"slide": id.0, "number": number}))
                }
                Page::Layout(layout) => {
                    let name = pres.layouts.get(&layout).map(|l| l.name.clone());
                    let uses = |id: &&SlideId| {
                        pres.slide(**id).is_some_and(|s| s.layout == layout)
                            && has_text(&pres, **id)
                    };
                    let used = pres.slide_ids().iter().find(uses).copied();
                    match used {
                        Some(id) => (id, json!({"layout": name, "on_slide": id.0})),
                        None => {
                            let Some(id) = sample(&mut pres, layout) else {
                                continue;
                            };
                            (id, json!({"layout": name, "text": "sample"}))
                        }
                    }
                }
                Page::Master(_) => continue,
            };
            slides.push(id);
            shown.push(about);
        }
        let Some(eyes) = &mut self.eyes else {
            return Err("Slides cannot be looked at here.".into());
        };
        let seen = eyes.look(&pres, &slides, self.sees);
        self.looks += 1;
        let mut advice = seen.advice.into_iter();
        for (id, about) in slides.iter().zip(&mut shown) {
            let advice = advice.next().unwrap_or_default();
            if let Some(advice) = self.advice(*id, advice) {
                about["could_be_better"] = advice;
            }
        }
        for ((id, about), mut problems) in slides.iter().zip(&mut shown).zip(seen.problems) {
            self.leave_asked(&mut problems);
            problems.extend(faults(&pres, *id));
            about["problems"] = match problems.is_empty() {
                true => json!("none found"),
                false => json!(problems),
            };
        }
        let mut out = json!({"slides": shown});
        if let Some(picture) = seen.picture.filter(|_| self.sees) {
            if slides.len() > 1 {
                out["picture"] = json!("shows them in this order, row by row");
            }
            self.pictures.push(picture);
        }
        if left_out > 0 {
            out["not_shown"] = json!(left_out);
        }
        out["looks_left"] = json!(MAX_LOOKS - self.looks);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_model::slides::SlideSize;
    use ed_model::suggest::Suggestions;

    #[test]
    fn a_place_the_user_is_asked_about_is_no_fault() {
        let mut list = Suggestions::new();
        let pres = Presentation::new(SlideSize::WIDESCREEN);
        let mut tools = SlideTools::new(pres, &mut list, "AI");
        let of = |id: u64| {
            format!("The place \u{201c}Picture\u{201d} (id {id}) is empty: fill or delete it.")
        };
        tools.picture_asked(Some(7));
        let mut problems = vec![
            of(7),
            of(77),
            "The text of \u{201c}A\u{201d} (id 7) is hard to read.".into(),
        ];
        tools.leave_asked(&mut problems);
        assert_eq!(problems.len(), 2);
        assert_eq!(problems[0], of(77));
    }
}
