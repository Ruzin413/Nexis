//! Text Effects: outline, shadow, reflection and glow of the letters.

use ed_editor::rich::LetterEffect;
use ed_model::doc::{CharProp, Color, ThemeColor};
use ed_model::slides::{Fill, Glow, LetterLook, Outline, Reflection, Shadow, ShadowSetting};
use ed_ui::actions::LetterCommand;
use ed_ui::color_picker::Colors;
use ed_ui::colors::Paint;
use ed_ui::dialog::{Dialog, Form, Input, Row};
use gpui::{Context, Window};

use super::DocumentView;
use super::objects::{doc_color, paint};

const POINT: f64 = 12_700.0;
const DEGREE: f64 = 60_000.0;
/// 0 to 100,000 stands for nothing to all.
const PERCENT: f64 = 1000.0;

/// Where a shadow falls, in degrees; the one on all sides has none.
const DIRECTIONS: [Option<i32>; 9] = [
    Some(45),
    Some(90),
    Some(135),
    Some(0),
    None,
    Some(180),
    Some(315),
    Some(270),
    Some(225),
];

const DASHES: [(&str, Option<&str>); 6] = [
    ("Line", None),
    ("Dots", Some("sysDot")),
    ("Short dashes", Some("sysDash")),
    ("Dashes", Some("dash")),
    ("Dash and dot", Some("dashDot")),
    ("Long dashes", Some("lgDash")),
];

fn theme(color: ThemeColor) -> Color {
    Color::Theme {
        color,
        tint: None,
        shade: None,
    }
}

fn emu(points: f64) -> i64 {
    (points * POINT).round() as i64
}

fn shadow(i: usize) -> Option<Shadow> {
    let to = *DIRECTIONS.get(i)?;
    let old = Shadow::default();
    Some(Shadow {
        distance: if to.is_some() { old.distance } else { 0 },
        direction: to.unwrap_or(0) * DEGREE as i32,
        ..old
    })
}

/// The nine of Word, as it saves them.
fn reflection(i: usize) -> Option<Reflection> {
    let distance = *[0, 29_997, 60_007].get(i / 3)?;
    let (alpha, end_alpha, size) = match (i % 3, i / 3) {
        (0, 0) => (55_000, 300, 45_500),
        (0, _) => (50_000, 300, 50_000),
        (1, 0) => (60_000, 900, 58_000),
        (1, _) => (60_000, 900, 60_000),
        _ => (55_000, 50, 85_000),
    };
    Some(Reflection {
        blur: 6350,
        distance,
        alpha,
        end_alpha,
        size,
    })
}

fn glow(accent: usize, points: u8) -> Option<Glow> {
    use ThemeColor as T;
    const ACCENTS: [ThemeColor; 6] = [
        T::Accent1,
        T::Accent2,
        T::Accent3,
        T::Accent4,
        T::Accent5,
        T::Accent6,
    ];
    Some(Glow {
        color: theme(*ACCENTS.get(accent)?),
        alpha: 40_000,
        radius: emu(points.into()),
    })
}

fn outline(slot: usize) -> Option<Outline> {
    let slot = u8::try_from(slot).ok()?;
    let color = doc_color(Paint::Theme { slot, tint: 0 })?;
    Some(Outline {
        width: Some(9525),
        fill: Some(Fill::Solid(color)),
        ..Outline::default()
    })
}

/// What the dialog says that `old` is not.
fn changes(form: &Form, old: &LetterLook) -> Vec<LetterEffect> {
    let number = |id| form.number(id).unwrap_or(0.0);
    let color = |id| doc_color(form.paint(id));
    let seen = |id| ((100.0 - number(id)) * PERCENT).round() as u32;

    let old_line = old.outline.clone().unwrap_or_default();
    let line = form.is_on("line").then(|| Outline {
        width: Some(emu(number("line-width"))),
        fill: color("line-color").map(Fill::Solid).or(old_line.fill),
        dash: form
            .chosen("line-dash")
            .and_then(|i| DASHES.get(i))
            .map_or(old_line.dash, |d| d.1.map(String::from)),
        ends: old_line.ends,
        alpha: old_line.alpha,
    });
    let shadow = form.is_on("shadow").then(|| Shadow {
        color: color("shadow-color").unwrap_or(Color::Rgb(0)),
        alpha: seen("shadow-clear"),
        blur: emu(number("shadow-blur")),
        distance: emu(number("shadow-far")),
        direction: (number("shadow-angle") * DEGREE).round() as i32,
    });
    let reflection = form.is_on("mirror").then(|| Reflection {
        blur: emu(number("mirror-blur")),
        distance: emu(number("mirror-far")),
        alpha: seen("mirror-clear"),
        end_alpha: old.reflection.as_ref().map_or(300, |r| r.end_alpha),
        size: (number("mirror-size") * PERCENT).round() as u32,
    });
    let glow = form.is_on("glow").then(|| Glow {
        color: color("glow-color").unwrap_or(theme(ThemeColor::Accent1)),
        alpha: seen("glow-clear"),
        radius: emu(number("glow-size")),
    });

    let mut all = Vec::new();
    if line != old.outline {
        all.push(LetterEffect::Outline(line));
    }
    if shadow.as_ref() != shadow_of(old) {
        all.push(LetterEffect::Shadow(shadow));
    }
    if reflection != old.reflection {
        all.push(LetterEffect::Reflection(reflection));
    }
    if glow != old.glow {
        all.push(LetterEffect::Glow(glow));
    }
    all
}

fn shadow_of(look: &LetterLook) -> Option<&Shadow> {
    match look.shadow.as_ref()? {
        ShadowSetting::On(s) => Some(s),
        ShadowSetting::Off => None,
    }
}

impl DocumentView {
    pub(super) fn letter_command(
        &mut self,
        command: LetterCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use LetterCommand as L;
        let props = match command {
            L::Ask => return self.ask_letters(window, cx),
            L::Plain => vec![CharProp::Look(None)],
            L::Look(i) => {
                let Some(style) = ed_slides::fancy::styles().into_iter().nth(i) else {
                    return;
                };
                let look = (!style.look.is_plain()).then(|| style.look.into());
                vec![CharProp::Color(Some(style.color)), CharProp::Look(look)]
            }
            L::Shadow(i) => {
                return self.letter_effects(
                    vec![LetterEffect::Shadow(i.and_then(shadow))],
                    window,
                    cx,
                );
            }
            L::Reflection(i) => {
                let effect = LetterEffect::Reflection(i.and_then(reflection));
                return self.letter_effects(vec![effect], window, cx);
            }
            L::Glow(g) => {
                let effect = LetterEffect::Glow(g.and_then(|(i, points)| glow(i, points)));
                return self.letter_effects(vec![effect], window, cx);
            }
            L::Outline(i) => {
                let effect = LetterEffect::Outline(i.and_then(outline));
                return self.letter_effects(vec![effect], window, cx);
            }
        };
        self.word_edit(window, cx, |e| e.format_chars("Text effects", &props));
    }

    fn letter_effects(
        &mut self,
        effects: Vec<LetterEffect>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.word_edit(window, cx, |e| {
            e.set_letter_effects(&effects);
        });
    }

    fn ask_letters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word_mut() else { return };
        // The gallery may still show what the mouse went over.
        e.end_trial();
        let colors = e.theme().colors;
        let old = e.letter_look();
        let color = |id, now: &Color| Input::color(id, Colors::new(colors, paint(now)));
        let points = |id, of: i64| Input::points(id, of as f64 / POINT);
        let percent = |id, of: f64| Input::number(id, of).range(0.0, 100.0);
        let clear = |id, alpha: u32| percent(id, 100.0 - f64::from(alpha) / PERCENT);

        let line = old.outline.clone();
        let line_color = match line.as_ref().and_then(|l| l.fill.as_ref()) {
            Some(Fill::Solid(c)) => c.clone(),
            _ => theme(ThemeColor::Accent1),
        };
        let dash = line.as_ref().and_then(|l| l.dash.as_deref());
        let dash = match dash {
            Some("solid") | None => Some(0),
            dash => DASHES.iter().position(|d| d.1 == dash),
        };
        let width = line.as_ref().and_then(|l| l.width).unwrap_or(9525);
        let has = |id: &'static str| move |f: &Form| f.is_on(id);
        let of_line = [
            Row::wide(Input::check("line", "Outline", line.is_some())),
            Row::new("Color", color("line-color", &line_color)).when(has("line")),
            Row::new("Width", points("line-width", width).range(0.0, 100.0)).when(has("line")),
            Row::new("Line", Input::pick("line-dash", DASHES.map(|d| d.0), dash)).when(has("line")),
        ];

        let cast = shadow_of(&old).cloned();
        let on = cast.is_some();
        let cast = cast.unwrap_or_default();
        let of_shadow = [
            Row::wide(Input::check("shadow", "Shadow", on)),
            Row::new("Color", color("shadow-color", &cast.color)).when(has("shadow")),
            Row::new("Transparency, %", clear("shadow-clear", cast.alpha)).when(has("shadow")),
            Row::new("Blur", points("shadow-blur", cast.blur).range(0.0, 100.0))
                .when(has("shadow")),
            Row::new(
                "Angle",
                Input::number("shadow-angle", f64::from(cast.direction) / DEGREE).range(0.0, 359.9),
            )
            .when(has("shadow")),
            Row::new(
                "Distance",
                points("shadow-far", cast.distance).range(0.0, 200.0),
            )
            .when(has("shadow")),
        ];

        let on = old.reflection.is_some();
        let r = old.reflection.clone().or_else(|| reflection(0));
        let of_mirror = r.into_iter().flat_map(|r| {
            [
                Row::wide(Input::check("mirror", "Reflection", on)),
                Row::new("Transparency, %", clear("mirror-clear", r.alpha)).when(has("mirror")),
                Row::new(
                    "Size, %",
                    percent("mirror-size", f64::from(r.size) / PERCENT),
                )
                .when(has("mirror")),
                Row::new("Blur", points("mirror-blur", r.blur).range(0.0, 100.0))
                    .when(has("mirror")),
                Row::new(
                    "Distance",
                    points("mirror-far", r.distance).range(0.0, 100.0),
                )
                .when(has("mirror")),
            ]
        });

        let on = old.glow.is_some();
        let g = old.glow.clone().or_else(|| glow(0, 5));
        let of_glow = g.into_iter().flat_map(|g| {
            [
                Row::wide(Input::check("glow", "Glow", on)),
                Row::new("Color", color("glow-color", &g.color)).when(has("glow")),
                Row::new("Size", points("glow-size", g.radius).range(0.0, 150.0)).when(has("glow")),
                Row::new("Transparency, %", clear("glow-clear", g.alpha)).when(has("glow")),
            ]
        });

        let view = cx.entity();
        let (shown, gone) = (view.clone(), view.clone());
        let before = old.clone();
        Dialog::new("Text Effects")
            .page("Outline", of_line)
            .page("Shadow", of_shadow)
            .page("Reflection", of_mirror)
            .page("Glow", of_glow)
            .on_change(move |form, _, window, cx| {
                let new = changes(form, &before);
                shown.update(cx, |v, cx| {
                    v.try_edit(window, cx, |e| {
                        e.set_letter_effects(&new);
                    });
                });
            })
            .on_cancel(move |_, _, cx| {
                gone.update(cx, |v, cx| {
                    if v.word_mut().is_some_and(|e| e.end_trial()) {
                        cx.notify();
                    }
                });
            })
            .on_ok(move |form, window, cx| {
                let new = changes(form, &old);
                view.update(cx, |v, cx| v.letter_effects(new, window, cx));
                Ok(())
            })
            .open(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Word saves for its own buttons.
    #[test]
    fn the_ready_effects_are_those_of_word() {
        let r = |i| {
            let r = reflection(i).unwrap();
            (r.alpha, r.end_alpha, r.size, r.distance)
        };
        assert_eq!(r(0), (55_000, 300, 45_500, 0));
        assert_eq!(r(1), (60_000, 900, 58_000, 0));
        assert_eq!(r(5), (55_000, 50, 85_000, 29_997));
        assert_eq!(r(6), (50_000, 300, 50_000, 60_007));
        assert_eq!(reflection(9), None);
        assert_eq!(shadow(2).unwrap().direction, 8_100_000);
        assert_eq!(shadow(4).unwrap().distance, 0);
        assert_eq!(glow(5, 18).unwrap().radius, 228_600);
        assert_eq!(glow(6, 18), None);
        assert_eq!(outline(4).unwrap().width, Some(9525));
    }
}
