//! "Create a template": the choices at the left, the slides as they will be
//! at the right. What is chosen is kept apart from what comes of it, so that
//! every choice can be taken back.

use std::collections::BTreeSet;
use std::sync::Arc;

use ed_slides::template::invent::{Behind, FONT_PAIRS, color_of_picture, colors_from};
use ed_slides::template::{self, About, ColorSet, Logo, Recipe, ours};
use ed_ui::controls::{field, heading, muted, small_button};
use ed_ui::names::Named;
use ed_ui::theme::{self, rgb};
use gpui::{
    AnyElement, Context, Div, PathPromptOptions, SharedString, Stateful, Window, div, prelude::*,
    px,
};

use super::page::ask_about;
use super::sentence::Sentence;
use super::*;

/// The colors one can begin with, around the circle.
const COLORS: [u32; 12] = [
    0x1D4E89, 0x0E7490, 0x0F766E, 0x2F7D4F, 0x5F7012, 0xB7791F, 0xC2410C, 0xB42318, 0xA21C5B,
    0x7A2E7E, 0x5B47B5, 0x334155,
];
const CORNERS: [(&str, f64); 3] = [("Square", 0.), ("Soft corners", 10.), ("Round", 24.)];
const FILLS: [(&str, &str); 5] = [
    ("Soft", "soft"),
    ("Color", "solid"),
    ("Outline", "outline"),
    ("Tinted", "tint"),
    ("No boxes", "none"),
];
/// A logo larger than this is refused.
const LARGEST: usize = 5 << 20;
const PANEL: f32 = 348.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Ornament {
    AsItIs,
    None,
    Of(usize),
}

/// What the user chose; the rest is as in the design they began with.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Choices {
    /// Into [`ours::all`].
    pub base: usize,
    /// What the AI made, in place of the design at `base`.
    pub own: Option<Arc<Recipe>>,
    colors: Option<Vec<ColorSet>>,
    pub set: usize,
    fonts: Option<usize>,
    behind: Behind,
    ornament: Ornament,
    pub corner: Option<f64>,
    fill: Option<&'static str>,
    /// Slides that are not wanted.
    skip: BTreeSet<usize>,
    pub logo: Option<Arc<Logo>>,
}

impl Choices {
    pub fn of(base: usize) -> Choices {
        Choices {
            base: base.min(ours::all().len().saturating_sub(1)),
            own: None,
            colors: None,
            set: 0,
            fonts: None,
            behind: Behind::AsItIs,
            ornament: Ornament::AsItIs,
            corner: None,
            fill: None,
            skip: BTreeSet::new(),
            logo: None,
        }
    }

    fn design(&self) -> &Recipe {
        match &self.own {
            Some(own) => own,
            None => &ours::all()[self.base].recipe,
        }
    }

    /// The template with the set of colors in use as its first.
    pub fn recipe_in_use(&self) -> Recipe {
        let mut recipe = self.recipe();
        let set = self.set.min(recipe.colors.len().saturating_sub(1));
        if !recipe.colors.is_empty() {
            recipe.colors.rotate_left(set);
        }
        recipe
    }

    /// Goes on from what the AI made; a logo stays.
    pub fn take(&mut self, recipe: Recipe) {
        let logo = self.logo.take();
        *self = Choices {
            own: Some(Arc::new(recipe)),
            logo,
            ..Choices::of(self.base)
        };
    }

    /// Whether anything was chosen, by hand or by the AI, that a sentence
    /// may be about.
    pub fn is_begun(&self) -> bool {
        *self != Choices::of(self.base)
    }

    fn sets(&self) -> &[ColorSet] {
        self.colors.as_deref().unwrap_or(&self.design().colors)
    }

    /// The recipe that comes of it.
    pub fn recipe(&self) -> Recipe {
        let mut r = self.design().clone();
        let mut from = r.clone();
        match self.ornament {
            Ornament::AsItIs => {}
            Ornament::None => {
                r.undecorate();
                from = r.clone();
            }
            Ornament::Of(i) => {
                if let Some(o) = ours::all().get(i) {
                    r.decorate_as(&o.recipe);
                    from = r.clone();
                }
            }
        }
        self.behind.put_in(&mut r, &from);
        r.colors = self.sets().to_vec();
        if let Some(pair) = self.fonts {
            r.set_fonts(pair);
        }
        if let Some(corner) = self.corner {
            r.look.corner = corner;
        }
        if let Some(fill) = self.fill {
            r.look.fill = fill.into();
        }
        let mut n = 0;
        r.slides.retain(|_| {
            n += 1;
            !self.skip.contains(&(n - 1))
        });
        r
    }
}

pub(super) struct Creator {
    pub choices: Choices,
    /// The slide shown large.
    at: usize,
    color: Entity<Prompt>,
    pub sentence: Sentence,
}

impl Gallery {
    pub(super) fn begin_creator(
        &mut self,
        base: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let color = cx.new(|cx| Prompt::search("Color, such as 0F766E", cx));
        cx.subscribe(&color, |this, prompt, _: &Pressed, cx| {
            let text = prompt
                .read(cx)
                .text()
                .trim()
                .trim_start_matches('#')
                .to_owned();
            if let (6, Ok(c)) = (text.len(), u32::from_str_radix(&text, 16)) {
                this.choice(cx, |all| {
                    all.colors = Some(colors_from(c));
                    all.set = 0;
                });
            }
        })
        .detach();
        let sentence = Sentence::new(cx);
        self.chosen = None;
        self.creator = Some(Creator {
            choices: Choices::of(base),
            at: 0,
            color,
            sentence,
        });
        self.redraft();
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn choice(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Choices)) {
        if let Some(c) = &mut self.creator {
            let before = c.choices.clone();
            change(&mut c.choices);
            if c.choices != before {
                self.redraft();
            }
            cx.notify();
        }
    }

    /// The slides are drawn anew; until then the old ones stay.
    pub(super) fn redraft(&mut self) {
        let Some(c) = &mut self.creator else {
            return;
        };
        let recipe = c.choices.recipe();
        c.at = c.at.min(recipe.slides.len().saturating_sub(1));
        self.draft_number += 1;
        let old = self.draft.take().map(|e| e.id);
        if let Some(old) = old {
            for (key, image) in &self.pictures {
                if let (true, Some(image)) = (key.id == old, image) {
                    self.before.insert((key.at, key.across), image.clone());
                }
            }
            self.pictures.retain(|k, _| k.id != old);
            self.order.retain(|k| k.id != old);
            self.made.retain(|m| m.0.0 != old);
            self.waiting.retain(|k| k.id != old);
        }
        self.draft = Some(Entry {
            id: TemplateId(format!("draft:{}", self.draft_number)),
            about: recipe.about(),
            kind: Kind::Presentation,
            source: Source::Draft(Arc::new(shelf::Draft {
                recipe,
                set: c.choices.set,
                logo: c.choices.logo.clone(),
            })),
            sets: Vec::new(),
            written: None,
        });
    }

    pub(super) fn end_creator(&mut self, cx: &mut Context<Self>) {
        self.creator = None;
        self.draft = None;
        for (_, image) in self.before.drain() {
            cx.drop_image(image, None);
        }
        cx.notify();
    }

    /// A small button that shows whether it is chosen.
    fn pick(
        &self,
        id: (&'static str, usize),
        name: impl Into<SharedString>,
        on: bool,
        cx: &mut Context<Self>,
        change: impl Fn(&mut Choices) + 'static,
    ) -> Stateful<Div> {
        let name: SharedString = name.into();
        div()
            .id(id)
            .named(name.clone())
            .flex_none()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .text_size(px(12.))
            .cursor_pointer()
            .border_color(rgb(if on { theme::FOCUS } else { theme::BORDER }))
            .bg(rgb(if on { theme::SELECTED } else { theme::SURFACE }))
            .hover(|s| s.border_color(rgb(theme::FOCUS)))
            .child(name)
            .on_click(cx.listener(move |this, _, _, cx| this.choice(cx, &change)))
    }

    fn part(title: &'static str) -> Div {
        div().flex().flex_col().gap_2().child(heading(title))
    }

    fn wrap(all: Vec<impl IntoElement>) -> Div {
        div().flex().flex_wrap().gap_1p5().children(all)
    }

    fn color_part(&self, c: &Creator, cx: &mut Context<Self>) -> Div {
        let mut sets = Vec::new();
        let recipe = Recipe {
            colors: c.choices.sets().to_vec(),
            ..Recipe::default()
        };
        for (i, (name, colors)) in template::color_sets(&recipe).iter().enumerate() {
            let on = i == c.choices.set;
            let dots = colors[4..8]
                .iter()
                .map(|v| div().size(px(11.)).rounded_full().bg(gpui::rgb(*v)));
            sets.push(
                self.pick(("set", i), name.clone(), on, cx, move |c| c.set = i)
                    .flex()
                    .gap_1()
                    .items_center()
                    .bg(gpui::rgb(colors[1]))
                    .text_color(gpui::rgb(colors[0]))
                    .children(dots),
            );
        }
        let mut dots = Vec::new();
        for (i, color) in COLORS.into_iter().enumerate() {
            dots.push(
                div()
                    .id(("color", i))
                    .named(format!("Color {color:06X}"))
                    .size(px(20.))
                    .rounded_full()
                    .border_2()
                    .border_color(rgb(theme::SURFACE))
                    .bg(gpui::rgb(color))
                    .cursor_pointer()
                    .hover(|s| s.border_color(rgb(theme::FOCUS)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.choice(cx, |c| {
                            c.colors = Some(colors_from(color));
                            c.set = 0;
                        })
                    })),
            );
        }
        let made = c.choices.colors.is_some();
        Self::part("Colors")
            .child(Self::wrap(sets))
            .child(muted("Four sets made from one color:"))
            .child(Self::wrap(dots))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(field(c.color.clone()))
                    .child(
                        small_button("color-picture", "From a picture", false).on_click(
                            cx.listener(|this, _, window, cx| this.pick_picture(false, window, cx)),
                        ),
                    ),
            )
            .when(made, |d| {
                let back = "Back to those of the design";
                d.child(
                    div()
                        .flex()
                        .child(
                            small_button("colors-back", back, false).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.choice(cx, |c| {
                                        c.colors = None;
                                        c.set = 0;
                                    })
                                },
                            )),
                        ),
                )
            })
    }

    fn choices_panel(
        &self,
        c: &Creator,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ch = &c.choices;
        let mut designs = Vec::new();
        let ours: Vec<Entry> = self
            .entries
            .iter()
            .filter(|e| matches!(e.source, Source::Recipe(_)))
            .cloned()
            .collect();
        for (i, e) in ours.iter().enumerate() {
            let on = i == ch.base && ch.own.is_none();
            designs.push(
                div()
                    .id(("design", i))
                    .named(format!("Start from {}", e.about.name))
                    .border_2()
                    .border_color(rgb(if on { theme::FOCUS } else { theme::BORDER }))
                    .cursor_pointer()
                    .child(self.thumb(e, (0, 0), (92., 52.), window, cx))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.choice(cx, |c| {
                            // Another design with the colors, fonts and logo
                            // that were chosen.
                            let mut new = Choices::of(i);
                            if c.colors.is_some() {
                                (new.colors, new.set) = (c.colors.take(), c.set);
                            }
                            (new.fonts, new.logo) = (c.fonts, c.logo.take());
                            *c = new;
                        })
                    })),
            );
        }
        let mut fonts = Vec::new();
        let font = &ch.design().fonts;
        let own = format!("{} / {}", font.head, font.body);
        fonts.push(self.pick(("font", 99), own, ch.fonts.is_none(), cx, |c| {
            c.fonts = None
        }));
        for (i, (head, body)) in FONT_PAIRS.into_iter().enumerate() {
            if (font.head.as_str(), font.body.as_str()) == (head, body) {
                continue;
            }
            let name = format!("{head} / {body}");
            let on = ch.fonts == Some(i);
            let one = self.pick(("font", i), name, on, cx, move |c| c.fonts = Some(i));
            fonts.push(one.font_family(head));
        }
        let mut behind = Vec::new();
        for (i, (way, name)) in Behind::ALL.into_iter().enumerate() {
            let on = ch.behind == way;
            behind.push(self.pick(("behind", i), name, on, cx, move |c| c.behind = way));
        }
        let mut ornaments = Vec::new();
        for (i, (way, name)) in [
            (Ornament::AsItIs, "As in the design"),
            (Ornament::None, "None"),
        ]
        .into_iter()
        .enumerate()
        {
            let on = ch.ornament == way;
            ornaments.push(self.pick(("ornament", i), name, on, cx, move |c| c.ornament = way));
        }
        for (i, e) in ours.iter().enumerate().filter(|(i, _)| *i != ch.base) {
            let (way, name) = (Ornament::Of(i), e.about.name.clone());
            let on = ch.ornament == way;
            ornaments.push(self.pick(("ornament", i + 2), name, on, cx, move |c| {
                c.ornament = way;
            }));
        }
        let now = ch.corner.unwrap_or(ch.design().look.corner);
        let mut boxes = Vec::new();
        for (i, (name, corner)) in CORNERS.into_iter().enumerate() {
            let nearest = CORNERS
                .iter()
                .min_by(|a, b| (a.1 - now).abs().total_cmp(&(b.1 - now).abs()));
            let on = nearest.is_some_and(|n| n.1 == corner);
            boxes.push(self.pick(("corner", i), name, on, cx, move |c| {
                c.corner = Some(corner)
            }));
        }
        let now = ch.fill.unwrap_or(&ch.design().look.fill).to_owned();
        let mut fills = Vec::new();
        for (i, (name, fill)) in FILLS.into_iter().enumerate() {
            let on = now == fill;
            fills.push(self.pick(("fill", i), name, on, cx, move |c| c.fill = Some(fill)));
        }
        let logo = match &ch.logo {
            None => small_button("logo", "Choose a picture", false)
                .on_click(cx.listener(|this, _, window, cx| this.pick_picture(true, window, cx))),
            Some(_) => small_button("logo-none", "Take the logo away", false)
                .on_click(cx.listener(|this, _, _, cx| this.choice(cx, |c| c.logo = None))),
        };
        let mut slides = Vec::new();
        for (i, s) in ch.design().slides.iter().enumerate() {
            let on = !ch.skip.contains(&i);
            let title = s.title.replace('\u{b}', " ");
            let title = match title.char_indices().nth(40) {
                Some((at, _)) => format!("{}\u{2026}", title[..at].trim_end()),
                None => title,
            };
            let change = move |c: &mut Choices| {
                if !c.skip.remove(&i) && c.skip.len() + 1 < c.design().slides.len() {
                    c.skip.insert(i);
                }
            };
            slides.push(self.pick(("wanted", i), title, on, cx, change));
        }
        div()
            .id("choices")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(PANEL))
            .h_full()
            .overflow_y_scroll()
            .gap_5()
            .p_5()
            .border_r_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .child(Self::part("Describe it").child(self.sentence_part(
                &c.sentence,
                ch.is_begun(),
                cx,
            )))
            .child(Self::part("Start from a design").child(Self::wrap(designs)))
            .child(self.color_part(c, cx))
            .child(Self::part("Fonts").child(Self::wrap(fonts)))
            .child(Self::part("Background").child(Self::wrap(behind)))
            .child(Self::part("Decoration").child(Self::wrap(ornaments)))
            .child(
                Self::part("Boxes")
                    .child(Self::wrap(boxes))
                    .child(Self::wrap(fills)),
            )
            .child(
                Self::part("Logo")
                    .child(muted("On the title page and small on all others."))
                    .child(div().flex().child(logo)),
            )
            .child(Self::part("Slides").child(Self::wrap(slides)))
    }

    pub(super) fn creator_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(c) = self.creator.take() else {
            return div().into_any_element();
        };
        let panel = self.choices_panel(&c, window, cx);
        let count = self.draft.as_ref().map_or(0, |e| match &e.source {
            Source::Draft(d) => d.recipe.slides.len(),
            _ => 0,
        });
        let view = window.viewport_size();
        let w = (f32::from(view.width) - PANEL - 72.).clamp(300., 860.);
        let w = w.min((f32::from(view.height) - 250.).max(170.) * 16. / 9.);
        let mut small = Vec::new();
        // Five in a row, as wide as the large one.
        let tiny = (w - 4. * 8.) / 5. - 4.;
        let draft = self.draft.clone();
        let large = draft.as_ref().map(|e| {
            self.thumb(e, (0, c.at), (w, w * 9. / 16.), window, cx)
                .border_1()
                .border_color(rgb(theme::BORDER))
                .shadow_md()
        });
        for i in 0..count {
            let Some(e) = &draft else { break };
            let on = i == c.at;
            small.push(
                div()
                    .id(("draft-slide", i))
                    .named(format!("Slide {}", i + 1))
                    .border_2()
                    .border_color(rgb(if on { theme::FOCUS } else { theme::BORDER }))
                    .cursor_pointer()
                    .child(self.thumb(e, (0, i), (tiny, tiny * 9. / 16.), window, cx))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(c) = &mut this.creator {
                            c.at = i;
                        }
                        cx.notify();
                    })),
            );
        }
        self.creator = Some(c);
        let bar = self.bar("Create a template".into(), cx).child(
            small_button("template-save", "Save to my own", true)
                .on_click(cx.listener(|this, _, window, cx| this.save_draft(window, cx))),
        );
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(bar)
            .child(
                div().flex().flex_1().min_h_0().child(panel).child(
                    div()
                        .id("draft")
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_y_scroll()
                        .items_center()
                        .gap_4()
                        .p_6()
                        .children(large)
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .w(px(w + 1.))
                                .gap_2()
                                .children(small),
                        ),
                ),
            )
            .into_any_element()
    }

    /// Moves to another slide with the keys.
    pub(super) fn creator_step(&mut self, by: isize, cx: &mut Context<Self>) {
        let count = self
            .creator
            .as_ref()
            .map(|c| c.choices.recipe().slides.len());
        if let (Some(c), Some(n)) = (&mut self.creator, count) {
            c.at = c.at.saturating_add_signed(by).min(n.saturating_sub(1));
            cx.notify();
        }
    }

    fn save_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Source::Draft(draft)) = self.draft.as_ref().map(|e| e.source.clone()) else {
            return;
        };
        // The AI writes what its template is for; the user may change it.
        let own = self
            .creator
            .as_ref()
            .is_some_and(|c| c.choices.own.is_some());
        let about = match own {
            true => draft.recipe.about(),
            false => About {
                name: "My template".into(),
                language: draft.recipe.language.clone(),
                ..About::default()
            },
        };
        let folder = self.folder.clone();
        let this = cx.entity().downgrade();
        ask_about("Save the Template", about, window, cx, move |about, cx| {
            let (folder, draft) = (folder.clone(), draft.clone());
            let _ = this.update(cx, |this, cx| {
                this.end_creator(cx);
                this.filter = Filter::Own;
                let save = move || {
                    let recipe = Recipe {
                        name: about.name.clone(),
                        ..draft.recipe.clone()
                    };
                    let made = template::make_with(&recipe, draft.set, draft.logo.as_deref());
                    let made = made.map_err(|e| e.to_string())?;
                    let bytes = made.file.save(&made.pres).map_err(|e| e.to_string())?;
                    shelf::keep(&folder, Kind::Presentation, &bytes, &about).map(drop)
                };
                this.work("The template was not saved.", save, cx);
            });
        });
    }

    /// Asks for a picture: the logo, or one to take colors from.
    fn pick_picture(&mut self, logo: bool, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose a picture".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let read = cx
                .background_executor()
                .spawn(async move { picture(&path) });
            let read = read.await;
            let _ = this.update(cx, |this, cx| {
                let done = match (read, logo) {
                    (Ok((found, _)), true) => {
                        this.choice(cx, |c| c.logo = Some(Arc::new(found)));
                        return;
                    }
                    (Ok((_, Some(color))), false) => {
                        this.choice(cx, |c| {
                            c.colors = Some(colors_from(color));
                            c.set = 0;
                        });
                        return;
                    }
                    (Ok((_, None)), false) => "The picture has no color, only gray.".to_owned(),
                    (Err(why), _) => why,
                };
                let _ = this
                    .shell
                    .update(cx, |s, cx| s.set_notice(Some(done.into()), cx));
            });
        })
        .detach();
    }
}

/// A picture for a logo, and the color it is remembered by.
fn picture(path: &std::path::Path) -> Result<(Logo, Option<u32>), String> {
    let bytes = crate::files::disk::read(path).map_err(|e| e.to_string())?;
    if bytes.len() > LARGEST {
        return Err("The picture is too large; 5 MB is the most.".into());
    }
    let wrong = "Choose a picture that is a .png or a .jpg file.";
    let (kind, format) = match bytes.as_slice() {
        [0x89, b'P', b'N', b'G', ..] => ("png", gpui::ImageFormat::Png),
        [0xFF, 0xD8, ..] => ("jpg", gpui::ImageFormat::Jpeg),
        _ => return Err(wrong.into()),
    };
    let seen = crate::pictures::decoded(&bytes, format).ok_or(wrong)?;
    let color = color_of_picture(seen.pixels.iter().copied());
    let logo = Logo {
        bytes,
        kind,
        width: seen.width as u32,
        height: seen.height as u32,
    };
    Ok((logo, color))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_come_into_the_recipe_and_can_be_taken_back() {
        let plain = Choices::of(0);
        assert_eq!(plain.recipe(), ours::all()[0].recipe);
        let mut c = plain.clone();
        c.colors = Some(colors_from(0xB42318));
        c.set = 3;
        c.fonts = Some(3);
        c.corner = Some(24.);
        c.fill = Some("outline");
        c.skip.insert(1);
        c.ornament = Ornament::Of(7);
        c.behind = Behind::Accent;
        let r = c.recipe();
        assert_eq!(r.colors[3].name, "Dark");
        assert_eq!(r.fonts.head, "Georgia");
        assert_eq!((r.look.corner, r.look.fill.as_str()), (24., "outline"));
        assert_eq!(r.slides.len(), ours::all()[0].recipe.slides.len() - 1);
        assert_eq!(r.decor, ours::all()[7].recipe.decor);
        assert!(r.back.contains_key("section"));
        assert!(template::make(&r).is_ok());
        c = plain.clone();
        assert_eq!(c.recipe(), ours::all()[0].recipe);
    }

    #[test]
    fn a_logo_is_read_with_its_color() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/brand/nexis-192.png"
        );
        let (logo, color) = picture(std::path::Path::new(path)).unwrap();
        assert_eq!((logo.width, logo.height, logo.kind), (192, 192, "png"));
        assert!(color.is_some());
        assert!(picture(std::path::Path::new(env!("CARGO_MANIFEST_DIR"))).is_err());
    }
}
