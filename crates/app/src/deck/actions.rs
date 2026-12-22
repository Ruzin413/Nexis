//! The Action dialog: what a click on the selected shapes does in the slide
//! show.

use ed_model::slides::{LinkTarget, Presentation, ShapeLink};
use ed_slides::parse_link;
use ed_ui::asks;
use ed_ui::dialog::{Dialog, Form, Input, Row};
use gpui::{Context, SharedString, Window};

use super::SlidesView;

const CHOICES: [&str; 9] = [
    "Nothing",
    "Next slide",
    "Previous slide",
    "First slide",
    "Last slide",
    "End the show",
    "Go to a slide",
    "Open a web page",
    "Open a file",
];
const SLIDE: usize = 6;
const WEB: usize = 7;
const FILE: usize = 8;

/// The jumps that need no more than their name, from place 1 on.
const JUMPS: [LinkTarget; 5] = [
    LinkTarget::NextSlide,
    LinkTarget::PreviousSlide,
    LinkTarget::FirstSlide,
    LinkTarget::LastSlide,
    LinkTarget::EndShow,
];

/// Which choice an action is. `None` for one this dialog does not know.
fn choice(link: Option<&LinkTarget>) -> Option<usize> {
    let Some(link) = link else {
        return Some(0);
    };
    match link {
        LinkTarget::Slide(_) => Some(SLIDE),
        LinkTarget::Url(_) => Some(WEB),
        LinkTarget::File(_) => Some(FILE),
        LinkTarget::Other(_) => None,
        jump => JUMPS.iter().position(|j| j == jump).map(|i| i + 1),
    }
}

/// "3. Results", for every slide.
pub(super) fn slides(pres: &Presentation) -> Vec<SharedString> {
    let title = |id| pres.slide(id)?.title().filter(|t| !t.trim().is_empty());
    let name = |(i, id): (usize, &_)| match title(*id) {
        Some(t) => format!("{}. {}", i + 1, t.replace('\n', " ")).into(),
        None => format!("{}. No title", i + 1).into(),
    };
    pres.slide_ids().iter().enumerate().map(name).collect()
}

fn answer(form: &Form, pres: &Presentation) -> Result<Option<LinkTarget>, SharedString> {
    let chosen = form.chosen("what").ok_or("Choose what a click does.")?;
    match chosen {
        0 => Ok(None),
        SLIDE => {
            let id = form.chosen("slide").and_then(|i| pres.slide_ids().get(i));
            let id = id.ok_or("Choose the slide.")?;
            Ok(Some(LinkTarget::Slide(*id)))
        }
        WEB => match parse_link(form.text("web"), pres) {
            Ok(url @ LinkTarget::Url(_)) => Ok(Some(url)),
            _ => Err("Write the address of a page, such as example.com, without spaces.".into()),
        },
        FILE => {
            let path = form.text("file").trim().trim_matches('"');
            match path.is_empty() {
                true => Err("Choose the file.".into()),
                false => Ok(Some(LinkTarget::File(path.into()))),
            }
        }
        jump => Ok(JUMPS.get(jump - 1).cloned()),
    }
}

impl SlidesView {
    pub(super) fn ask_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.selected_shapes().is_empty() {
            return;
        }
        let pres = self.editor.presentation();
        let old = self.editor.action();
        let target = old.as_ref().map(|l| &l.target);
        let is = |kind: usize| move |form: &Form| form.chosen("what") == Some(kind);
        let slide = match target {
            Some(LinkTarget::Slide(id)) => pres.slide_index(*id),
            _ => Some(0),
        };
        let text =
            |f: fn(&LinkTarget) -> Option<&String>| target.and_then(f).cloned().unwrap_or_default();
        let web = text(|t| match t {
            LinkTarget::Url(u) => Some(u),
            _ => None,
        });
        let file = text(|t| match t {
            LinkTarget::File(p) => Some(p),
            _ => None,
        });
        let tip = old.as_ref().and_then(|l| l.tooltip.clone());
        let view = cx.entity();
        Dialog::new("Action")
            .rows([
                Row::new("A click", Input::pick("what", CHOICES, choice(target))),
                Row::new("Slide", Input::list("slide", slides(pres), slide, 180.)).when(is(SLIDE)),
                Row::new("Address", Input::text("web", web).hint("example.com")).when(is(WEB)),
                Row::of(
                    "File",
                    [
                        Input::text("file", file),
                        Input::button("browse", "Browse", asks::browse),
                    ],
                )
                .when(is(FILE)),
                Row::new(
                    "Hint",
                    Input::text("tip", tip.unwrap_or_default())
                        .hint("Shown when the mouse is on the shape"),
                )
                .when(|form| form.chosen("what") != Some(0)),
            ])
            .width(460.)
            .on_ok(move |form, window, cx| {
                let target = answer(form, view.read(cx).editor.presentation())?;
                let tip = form.text("tip").trim();
                let link = target.map(|target| ShapeLink {
                    target,
                    tooltip: (!tip.is_empty()).then(|| tip.to_string()),
                });
                view.update(cx, |v, cx| {
                    let r = v.editor.set_action(link);
                    v.report(r, window, cx);
                });
                Ok(())
            })
            .open(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_is_one_of_the_choices() {
        assert_eq!(choice(None), Some(0));
        for (target, name) in [
            (LinkTarget::NextSlide, "Next slide"),
            (LinkTarget::PreviousSlide, "Previous slide"),
            (LinkTarget::EndShow, "End the show"),
            (LinkTarget::Url("https://a.np".into()), "Open a web page"),
            (LinkTarget::File("a.txt".into()), "Open a file"),
        ] {
            assert_eq!(CHOICES[choice(Some(&target)).unwrap()], name);
        }
        assert_eq!(choice(Some(&LinkTarget::Other("x".into()))), None);
    }
}
