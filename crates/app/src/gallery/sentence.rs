//! "Describe it": the AI makes a template from a sentence, or changes the
//! one there is, and one goes on by hand.

use std::time::Duration;

use ed_ui::controls::{field, muted, small_button};
use gpui::{Context, Div, Entity, WeakEntity, Window, div, prelude::*, px};

use super::*;
use crate::ai::designing::{Came, Making};
use crate::ai::panel::Assistant;
use crate::ai::settings;

const LOOK_AGAIN: Duration = Duration::from_millis(80);

/// The sentence and what comes of it.
pub(super) struct Sentence {
    pub words: Entity<Prompt>,
    making: Option<Making>,
    /// What the model said, or why nothing came.
    said: Option<Result<String, String>>,
}

impl Sentence {
    pub fn new(cx: &mut Context<Gallery>) -> Sentence {
        let words = cx.new(|cx| Prompt::search("A warm one for a bakery", cx));
        cx.subscribe(&words, |this, _, key: &Pressed, cx| {
            if let Pressed::Enter = key {
                this.describe(cx);
            }
        })
        .detach();
        Sentence {
            words,
            making: None,
            said: None,
        }
    }
}

impl Gallery {
    /// Who asks the AI.
    pub fn know_assistant(&mut self, assistant: WeakEntity<Assistant>) {
        self.assistant = Some(assistant);
    }

    fn describe(&mut self, cx: &mut Context<Self>) {
        let assistant = self.assistant.as_ref().and_then(WeakEntity::upgrade);
        let Some(c) = self
            .creator
            .as_mut()
            .filter(|c| c.sentence.making.is_none())
        else {
            return;
        };
        let text = c.sentence.words.read(cx).text().trim().to_owned();
        if text.is_empty() {
            return;
        }
        // What was chosen by hand already stays, unless it speaks of it.
        let present = c.choices.is_begun().then(|| c.choices.recipe_in_use());
        let started = assistant
            .ok_or_else(|| "The AI is not there.".to_owned())
            .and_then(|a| a.update(cx, |a, _| a.make_template(&text, present)));
        match started {
            Ok(making) => {
                (c.sentence.making, c.sentence.said) = (Some(making), None);
                cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(LOOK_AGAIN).await;
                        let on = this.update(cx, |this, cx| this.look_at_making(cx));
                        if !on.unwrap_or(false) {
                            break;
                        }
                    }
                })
                .detach();
            }
            Err(why) => c.sentence.said = Some(Err(why)),
        }
        cx.notify();
    }

    /// Whether it goes on.
    fn look_at_making(&mut self, cx: &mut Context<Self>) -> bool {
        loop {
            let Some(c) = &mut self.creator else {
                return false;
            };
            let Some(making) = &mut c.sentence.making else {
                return false;
            };
            match making.next() {
                None => return true,
                Some(Came::Nothing) => {}
                Some(Came::Recipe(recipe)) => {
                    c.choices.take(*recipe);
                    self.redraft();
                }
                Some(Came::Ended(how)) => {
                    let (says, cost) = (std::mem::take(&mut making.says), making.cost);
                    let said = how.map(|()| match cost > 0.0 {
                        true => format!("{says} (Cost: {})", settings::dollars(cost)),
                        false => says,
                    });
                    if said.is_ok() {
                        c.sentence.words.update(cx, |p, cx| {
                            p.set_text("", cx);
                            p.set_placeholder("Darker, without the circles", cx);
                        });
                    }
                    (c.sentence.making, c.sentence.said) = (None, Some(said));
                }
            }
            cx.notify();
        }
    }

    pub(super) fn sentence_part(&self, s: &Sentence, begun: bool, cx: &mut Context<Self>) -> Div {
        let button = match &s.making {
            Some(_) => small_button("describe-stop", "Stop", false).on_click(cx.listener(
                |this, _, _, cx| {
                    if let Some(m) = this
                        .creator
                        .as_ref()
                        .and_then(|c| c.sentence.making.as_ref())
                    {
                        m.stop();
                    }
                    cx.notify();
                },
            )),
            None => {
                let name = if begun { "Change it" } else { "Make it" };
                small_button("describe", name, true)
                    .on_click(cx.listener(|this, _, _: &mut Window, cx| this.describe(cx)))
            }
        };
        let hint = match begun {
            false => {
                "One sentence: what for, for whom, how it should look. The AI draws it, and you go on by hand."
            }
            true => "Say what should be different, or go on by hand below.",
        };
        let line = match (&s.making, &s.said) {
            (Some(m), _) => Some((format!("{}\u{2026}", m.says), false)),
            (None, Some(Ok(said))) => Some((said.clone(), false)),
            (None, Some(Err(why))) => Some((why.clone(), true)),
            (None, None) => None,
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(muted(hint))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(field(s.words.clone()))
                    .child(button),
            )
            .children(line.map(|(text, bad)| {
                div()
                    .text_size(px(12.5))
                    .when(bad, |d| d.text_color(ed_ui::theme::rgb(ed_ui::theme::BAD)))
                    .child(text)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::super::creator::Choices;
    use ed_slides::template::{Recipe, ours};

    #[test]
    fn what_the_ai_made_is_gone_on_with_by_hand() {
        let mut c = Choices::of(3);
        assert!(!c.is_begun());
        let made = Recipe {
            name: "Bakery".into(),
            ..ours::all()[5].recipe.clone()
        };
        c.take(made.clone());
        assert!(c.is_begun());
        assert_eq!(c.recipe(), made);
        // By hand: another set of colors and no ornaments; the AI gets both.
        c.set = 1;
        c.corner = Some(24.0);
        let present = c.recipe_in_use();
        assert_eq!(present.colors[0], made.colors[1]);
        assert_eq!(
            (present.look.corner, present.name.as_str()),
            (24.0, "Bakery")
        );
        c.take(present.clone());
        assert_eq!((c.set, c.recipe()), (0, present));
    }
}
