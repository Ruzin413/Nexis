//! A template from one sentence. A template is a recipe, plain data: the
//! model begins with one of the designs of Nexis and says what is to be
//! different, Nexis draws it and tells what is wrong with it. The person
//! goes on by hand, or with another sentence.

use ed_ai_client::{ToolCall, ToolDefinition, ToolExecutor};
use ed_model::slides::Presentation;
use ed_slides::template::{self, Block, DECORATIONS, Recipe, invent::FONT_PAIRS, ours};
use serde_json::{Map, Value, json};

use crate::args::Call;
use crate::slides::Seen;

/// Most times one request may make it.
const MOST_TRIES: usize = 4;
/// Slides that are looked at.
const LOOKED_AT: usize = 9;
const MAKE: &str = "make_template";

/// Sent first in every request for a template.
pub const TEMPLATE_PROMPT: &str = "\
You design a presentation template in an office editor, from what the user says it is for. Call make_template once with all of it. It answers with what is wrong, and with a picture if you can see one. Correct every problem and what looks poor in one more call that holds only what changes; then answer in one or two sentences, in the language of the user, what you made and why it fits. The user goes on by hand.

Begin with the design in the list whose form fits best, as base: what you leave out stays as it is there. Then make it this user's own: always name, about (for whom and what for), good_for, style, language, colors and slides; fonts, back, look and decor when they should differ. When a template is given as present, change only what the user asks for.

colors: one to four sets, the first is the one used. Give each a back and one to six accents that belong together, as RRGGBB; the first two accents carry the design. Take them from the subject, not blue by habit. For a dark template back is dark, such as 0B1A22. Nexis works out text, boxes and everything else from them, with enough contrast.

A slide is 1280 x 720; at is left, top, width, height. In decor and back write no RRGGBB: a color is text, back, text2, back2 or accent1 to accent6; ~80 behind it is 80 % lighter, !25 darker, @30 only 30 % opaque. decor lies behind the text and must leave it quiet: strong forms on title, section and closing, little on pages with content (inside), at the edges. Those have back or back2 behind them. A list of decor replaces all there is, an empty one takes it away.

slides: six to nine samples with real words about the user's subject, not placeholder text: a title page, pages that show different blocks, a closing page. Titles say something. Names, dates and figures you make up stand as samples in [brackets]. Only letters of the languages the user writes.";

/// Looks at a template and may show it to the user at once.
pub trait TemplateEyes {
    fn made(&mut self, recipe: &Recipe, pres: &Presentation, picture: bool) -> Seen;
}

/// The tool of one request.
pub struct TemplateMaker<'a> {
    eyes: &'a mut dyn TemplateEyes,
    sees: bool,
    /// The template as it is now.
    recipe: Option<Recipe>,
    made: bool,
    tries: usize,
    pictures: Vec<Vec<u8>>,
    /// The user asked for a dark one.
    dark: bool,
}

/// These are put together field by field, all others are taken whole.
const JOINED: [&str; 4] = ["fonts", "back", "look", "pages"];

fn join(into: &mut Value, new: Map<String, Value>) {
    for (key, value) in new {
        if value.is_null() {
            continue;
        }
        if let (true, Some(Value::Object(old)), Value::Object(new)) =
            (JOINED.contains(&key.as_str()), into.get_mut(&key), &value)
        {
            old.extend(new.clone());
        } else {
            into[&key] = value;
        }
    }
}

/// Whether a request asks for a dark design.
fn wants_dark(request: &str) -> bool {
    let text = request.to_lowercase();
    let letter = |c: char| c.is_alphanumeric() || ('\u{900}'..='\u{97f}').contains(&c);
    let mut words = text.split(|c: char| !letter(c));
    let said = words.any(|w| matches!(w, "dark" | "night" | "अँध्यारो" | "कालो" | "रात"));
    let not = [
        "not dark",
        "not too dark",
        "less dark",
        "no dark",
        "without dark",
    ];
    said && !not.iter().any(|n| text.contains(n))
}

/// Many faults of one kind on a slide are one fault.
fn joined(all: &[String]) -> Vec<String> {
    let hard = |p: &&String| p.contains("is hard to read");
    let (faint, others): (Vec<&String>, Vec<&String>) = all.iter().partition(hard);
    let mut out: Vec<String> = others.into_iter().cloned().collect();
    match faint.as_slice() {
        [] => {}
        [one] => out.push((*one).clone()),
        [one, more @ ..] => out.push(format!("{one} The same for {} more there.", more.len())),
    }
    out
}

/// Pages with places of their own show no block. A quote goes into them, any
/// other block onto a page for contents.
fn arrange(recipe: &mut Recipe) {
    for s in &mut recipe.slides {
        let own = !matches!(s.page.as_str(), "content" | "only" | "two" | "");
        match s.show.take() {
            Some(Block::Quote(q)) if s.page == "quote" => {
                if s.title.trim().is_empty() {
                    s.title = q.text;
                }
                if s.text.trim().is_empty() {
                    s.text = q.by;
                }
            }
            Some(block) => {
                if own {
                    s.page = "content".into();
                }
                s.show = Some(block);
            }
            None => {}
        }
    }
}

/// What a recipe lacks or gets wrong that no drawing shows.
fn faults(r: &Recipe) -> Vec<String> {
    let mut out = Vec::new();
    if r.name.trim().is_empty() || r.about.trim().is_empty() {
        out.push("Give it a name, and in about for whom and what for it is.".into());
    }
    let unknown = r.decor.iter().map(|d| d.kind.as_str());
    let unknown: Vec<&str> = unknown.filter(|k| !template::is_decoration(k)).collect();
    if !unknown.is_empty() {
        out.push(format!(
            "There is no decor {}. There are: {}.",
            unknown.join(", "),
            DECORATIONS.join(", ")
        ));
    }
    if r.slides.len() < 3 {
        out.push("Give six to nine sample slides.".into());
    }
    out
}

impl<'a> TemplateMaker<'a> {
    /// `present` is the template to change, if there is one already.
    pub fn new(eyes: &'a mut dyn TemplateEyes, present: Option<Recipe>, sees: bool) -> Self {
        TemplateMaker {
            eyes,
            sees,
            recipe: present,
            made: false,
            tries: 0,
            pictures: Vec::new(),
            dark: false,
        }
    }

    /// What was made, if anything was.
    pub fn into_recipe(self) -> Option<Recipe> {
        self.recipe.filter(|_| self.made)
    }

    /// The message of the request, with what there is to begin with.
    pub fn message(&mut self, request: &str) -> String {
        self.dark = wants_dark(request);
        let design = |o: &ours::Ours| {
            let r = &o.recipe;
            json!({"id": o.id, "for": r.good_for, "looks": r.style, "language": r.language,
                   "fonts": [r.fonts.head, r.fonts.body]})
        };
        let designs: Vec<Value> = ours::all().iter().map(design).collect();
        let present = match &self.recipe {
            Some(r) => format!("\nThe present template: {}", json!(r)),
            None => String::new(),
        };
        format!(
            "Designs: {}{present}\n\nThe user asks: {request}",
            json!(designs)
        )
    }

    pub fn definitions() -> Vec<ToolDefinition> {
        let text = json!({"type": "string"});
        let texts = json!({"type": "array", "items": text});
        let number = json!({"type": "number"});
        let yes = json!({"type": "boolean"});
        let place = json!({"type": "array", "items": number});
        let one_of = |all: &[&str]| json!({"type": "string", "enum": all});
        let ids: Vec<&str> = ours::all().iter().map(|o| o.id).collect();
        let fonts = |i: usize| {
            let mut all: Vec<&str> = FONT_PAIRS.iter().map(|p| [p.0, p.1][i]).collect();
            all.sort_unstable();
            all.dedup();
            all
        };
        let show = crate::slides::slide_definitions()
            .into_iter()
            .find_map(|d| {
                let slides = &d.function.parameters["properties"]["slides"];
                let show = &slides["items"]["properties"]["show"];
                show.is_object().then(|| show.clone())
            });
        let pages = json!([
            "title", "section", "content", "two", "picture", "quote", "closing"
        ]);
        vec![ToolDefinition::function(
            MAKE,
            "Make the template, or change it: only what is given changes.",
            json!({"type": "object", "properties": {
                "base": {"type": "string", "enum": ids, "description": "The design to begin with. Not when changing."},
                "name": text, "about": text, "good_for": texts,
                "style": {"type": "string", "description": "How it looks, in a few words."},
                "language": {"type": "string", "enum": ["en", "ne"]},
                "colors": {"type": "array", "items": {"type": "object", "properties": {
                    "name": text, "back": text, "accents": texts}}},
                "fonts": {"type": "object", "properties": {"head": one_of(&fonts(0)), "body": one_of(&fonts(1))}},
                "back": {"type": "object", "description": "What is behind title, section, closing or * for all: back, back2, accent1 and so on, or {from, to, angle}.",
                    "properties": {"title": {}, "section": {}, "closing": {}, "*": {}}},
                "look": {"type": "object", "properties": {
                    "title": {"type": "number", "description": "Points, 28 to 40."},
                    "text": {"type": "number", "description": "Points, 18 to 24."},
                    "bold": yes, "align": one_of(&["left", "center"]),
                    "mark": one_of(&["none", "bar", "side", "rule"]),
                    "fill": one_of(&["soft", "solid", "outline", "tint", "none"]),
                    "corner": {"type": "number", "description": "Of boxes, 0 to 30."},
                    "shadow": yes, "strip": yes, "many": yes,
                    "icon": one_of(&["circle", "square", "ring", "plain"]),
                    "steps": one_of(&["path", "arrows", "stairs"]),
                    "table": one_of(&["lines", "header", "grid"])}},
                "decor": {"type": "array", "items": {"type": "object", "properties": {
                    "kind": {"type": "string", "enum": DECORATIONS, "description": "glow: light that fades out. bars: count columns. tiles: squares of size. waves: one for each of colors. dots: step apart. rings, rays: count. garland, rosette, wreath: flowers of size. braid, corners: borders. seal. confetti: count. icons: names at places. letters: text of size. picture: a landscape. shape: form is a preset of PowerPoint."},
                    "on": {"type": "array", "items": text, "description": "Pages; inside for all with content, * for all."},
                    "not": texts, "at": place, "color": text, "colors": texts,
                    "count": number, "size": number, "width": number, "turn": number,
                    "corner": number, "hole": {"type": "number", "description": "Of a circle, 0 to 1."},
                    "strength": number, "step": number, "depth": number,
                    "form": text, "text": {"type": "string", "description": "Only for letters."}, "names": {"type": "array", "items": text, "description": "Only for icons."},
                    "places": {"type": "array", "items": place, "description": "Left, top, size of each icon."}},
                    "required": ["kind", "on"]}},
                "slides": {"type": "array", "items": {"type": "object", "properties": {
                    "page": {"type": "string", "enum": pages}, "title": text,
                    "text": {"type": "string", "description": "Lines."},
                    "show": show.unwrap_or_else(|| json!({"type": "object"})),
                    "notes": text}, "required": ["page", "title"]}}}}),
        )]
    }

    fn make(&mut self, mut args: Map<String, Value>) -> Result<Value, String> {
        if self.tries >= MOST_TRIES {
            return Err(format!(
                "It was made {MOST_TRIES} times, which is enough. Tell the user what you made."
            ));
        }
        let base = args.remove("base");
        let base = base.as_ref().and_then(Value::as_str).map(str::trim);
        let start = match (base.filter(|b| !b.is_empty()), &self.recipe) {
            (None, Some(now)) => now.clone(),
            (None, None) => Recipe::default(),
            (Some(id), _) => {
                let id = id.trim_start_matches("nexis:");
                let found = ours::all().iter().find(|o| o.id == id);
                let ids = || ours::all().iter().map(|o| o.id).collect::<Vec<_>>();
                let found = found.ok_or_else(|| {
                    format!("There is no design {id}. There are: {}.", ids().join(", "))
                })?;
                found.recipe.clone()
            }
        };
        if args.is_empty() {
            return Err("Say what is different: colors, slides, name and so on.".into());
        }
        let mut value = serde_json::to_value(&start).map_err(|e| e.to_string())?;
        join(&mut value, args);
        let mut recipe: Recipe = serde_json::from_value(value).map_err(|e| {
            format!("This cannot be read: {e}. Give only the fields that are described.")
        })?;
        arrange(&mut recipe);
        let mut accents = recipe.colors.iter().flat_map(|s| &s.accents);
        if accents.all(|a| a.trim().is_empty()) {
            return Err("Give colors at least a back and one accent, as RRGGBB.".into());
        }
        // The model chooses colors; that all can be read is up to Nexis.
        template::settle(&mut recipe, self.dark);
        let wrong = faults(&recipe);
        if !wrong.is_empty() {
            return Err(wrong.join(" "));
        }
        let slides = recipe.slides.iter_mut().enumerate();
        let bare = slides.filter_map(|(i, s)| Some((i, s.show.as_mut()?.tidy())));
        let bare = bare.flat_map(|(i, all)| {
            let one = move |p: String| format!("Slide {}: {p}", i + 1);
            all.into_iter().map(one)
        });
        let bare: Vec<String> = bare.collect();
        let made = template::make(&recipe).map_err(|e| format!("It cannot be made: {e}."))?;
        self.tries += 1;
        let seen = self.eyes.made(&recipe, &made.pres, self.sees);
        let ids = made.pres.slide_ids();
        let mut problems: Vec<String> = made.notes;
        problems.extend(bare);
        for (i, all) in seen.problems.iter().enumerate() {
            problems.extend(joined(all).iter().map(|p| format!("Slide {}: {p}", i + 1)));
        }
        for (i, id) in made.pres.slide_ids().iter().enumerate() {
            let slide = made.pres.slide(*id);
            let mut shapes = slide.into_iter().flat_map(|s| &s.shapes);
            // Numbers and dates are no contents.
            let says = |s: &ed_model::slides::Shape| {
                let small = s.placeholder.as_ref().is_some_and(|p| p.kind.is_footer());
                let text = s.text().is_some_and(|t| !t.to_plain().trim().is_empty());
                !small && (text || s.placeholder.is_none())
            };
            if !shapes.any(says) {
                problems.push(format!("Slide {} is empty.", i + 1));
            }
        }
        for (page, [x, y, w, h]) in template::covered_text(&recipe) {
            problems.push(format!(
                "On the page \u{201c}{page}\u{201d} decor lies behind the text at [{x:.0}, {y:.0}, {w:.0}, {h:.0}], so the text got a pale box. Move the decor away from there or make it quieter."
            ));
        }
        problems.truncate(16);
        self.recipe = Some(recipe);
        self.made = true;
        let mut out =
            json!({"made": true, "slides": ids.len(), "tries_left": MOST_TRIES - self.tries});
        out["problems"] = match problems.is_empty() {
            true => {
                json!("none found: answer the user now, unless the picture shows something wrong")
            }
            false => json!(problems),
        };
        if let Some(picture) = seen.picture.filter(|_| self.sees) {
            out["picture"] = json!("shows the slides in their order, row by row");
            self.pictures.push(picture);
        }
        Ok(out)
    }

    /// Runs the tool. Errors are messages for the model.
    pub fn call(&mut self, name: &str, arguments: &str) -> Result<Value, String> {
        let call = Call::read(name, arguments, &[MAKE], Self::definitions())?;
        match call.name {
            MAKE => self.make(call.args()?),
            _ => Err(call.unknown(&[MAKE])),
        }
    }
}

/// How many slides [`TemplateEyes`] should show.
pub fn shown_of(pres: &Presentation) -> &[ed_model::slides::SlideId] {
    let ids = pres.slide_ids();
    &ids[..ids.len().min(LOOKED_AT)]
}

impl ToolExecutor for TemplateMaker<'_> {
    fn execute(&mut self, call: &ToolCall) -> Result<String, String> {
        self.call(&call.function.name, &call.function.arguments)
            .map(|v| v.to_string())
    }

    fn pictures(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.pictures)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Eyes(Vec<String>);

    impl TemplateEyes for Eyes {
        fn made(&mut self, recipe: &Recipe, pres: &Presentation, picture: bool) -> Seen {
            self.0.push(recipe.name.clone());
            Seen {
                picture: picture.then(|| vec![1]),
                problems: vec![vec!["Too dark.".into()]; shown_of(pres).len().min(1)],
                advice: Vec::new(),
            }
        }
    }

    fn tea() -> Value {
        json!({
            "base": "strategy", "name": "Tea shop", "about": "For a tea shop in Ilam.",
            "good_for": ["tea"], "style": "green and calm", "language": "en",
            "colors": [{"name": "Leaf", "text": "#1F2A1C", "back": "FFFFFF", "text2": "56604F",
                "back2": "F1F5EC", "accents": ["3f7d20", "2B4A1B", "A4C686", "DDE8D0", "C98B2B", "6F7F63"]}],
            "look": {"corner": 14},
            "slides": [
                {"page": "title", "title": "Tea from Ilam", "text": "[Name of the shop]"},
                {"page": "content", "title": "Three teas to begin with", "show": {"kind": "cards",
                    "items": [{"head": "Green"}, {"head": "Black"}, {"head": "कालो चिया"}]}},
                {"page": "closing", "title": "Come and taste"}]
        })
    }

    #[test]
    fn a_template_is_made_from_a_design_and_changed_by_little() {
        let mut eyes = Eyes::default();
        let mut maker = TemplateMaker::new(&mut eyes, None, true);
        let done = maker.call(MAKE, &tea().to_string()).unwrap();
        assert_eq!(
            (&done["slides"], &done["problems"]),
            (&json!(3), &json!(["Slide 1: Too dark."]))
        );
        assert_eq!(maker.pictures().len(), 1);
        // Only the fonts change; the colors and slides stay.
        let more = json!({"fonts": {"head": "Georgia"}, "decor": []});
        maker.call(MAKE, &more.to_string()).unwrap();
        let r = maker.into_recipe().unwrap();
        let strategy = &ours::all()
            .iter()
            .find(|o| o.id == "strategy")
            .unwrap()
            .recipe;
        assert_eq!(
            (r.fonts.head.as_str(), &r.fonts.body),
            ("Georgia", &strategy.fonts.body)
        );
        // What can be read stays as it was chosen.
        assert_eq!(
            (r.colors[0].text.as_str(), r.colors[0].accents[0].as_str()),
            ("1F2A1C", "3F7D20")
        );
        assert_eq!((r.look.corner, r.look.title), (14.0, strategy.look.title));
        assert_eq!((r.slides.len(), r.decor.len()), (3, 0));
        assert_eq!(r.pages, strategy.pages);
        assert_eq!(eyes.0, ["Tea shop", "Tea shop"]);
    }

    #[test]
    fn no_sample_slide_is_empty() {
        let mut eyes = Eyes::default();
        let mut maker = TemplateMaker::new(&mut eyes, None, false);
        let mut args = tea();
        let slides = args["slides"].as_array_mut().unwrap();
        slides.push(json!({"page": "quote", "title": "", "show": {"kind": "quote", "text": "The best tea", "by": "[A guest]"}}));
        slides.push(json!({"page": "closing", "title": "Prices", "show": {"kind": "numbers", "items": [{"value": "120", "text": "rupees a cup"}]}}));
        slides.push(json!({"page": "content", "title": ""}));
        let done = maker.call(MAKE, &args.to_string()).unwrap();
        assert!(
            done["problems"].to_string().contains("Slide 6 is empty"),
            "{done}"
        );
        assert!(!done["problems"].to_string().contains("no room"), "{done}");
        let r = maker.into_recipe().unwrap();
        assert_eq!(
            (r.slides[3].title.as_str(), r.slides[3].text.as_str()),
            ("The best tea", "[A guest]")
        );
        assert_eq!(r.slides[4].page, "content");
    }

    #[test]
    fn wrong_calls_say_what_is_right() {
        let mut eyes = Eyes::default();
        let mut maker = TemplateMaker::new(&mut eyes, None, false);
        let with = |key: &str, value: Value| {
            let mut args = tea();
            args[key] = value;
            args
        };
        for (args, part) in [
            (with("base", json!("sunny")), "There are: business-plan"),
            (
                with("decor", json!([{"kind": "unicorn", "on": ["title"]}])),
                "rect, outline",
            ),
            (with("colors", json!([{"back": "FFFFFF"}])), "one accent"),
            (with("slides", json!([])), "six to nine"),
            (with("name", json!("")), "name"),
            (json!({}), "different"),
        ] {
            let error = maker.call(MAKE, &args.to_string()).unwrap_err();
            assert!(error.contains(part), "{args}: {error}");
        }
        assert!(maker.into_recipe().is_none());
        // It ends by itself.
        let mut maker = TemplateMaker::new(&mut eyes, None, false);
        for _ in 0..MOST_TRIES {
            maker.call(MAKE, &tea().to_string()).unwrap();
        }
        assert!(
            maker
                .call(MAKE, &tea().to_string())
                .unwrap_err()
                .contains("enough")
        );
    }

    #[test]
    fn what_is_sent_stays_small() {
        let mut eyes = Eyes::default();
        let mut maker = TemplateMaker::new(&mut eyes, None, false);
        let all = serde_json::to_string(&TemplateMaker::definitions()).unwrap();
        let message = maker.message("Something for a tea shop");
        assert!(
            all.len() < 7_500 && message.len() < 7_000,
            "{} {}",
            all.len(),
            message.len()
        );
        assert!(message.contains("\"lesson-ne\"") && message.ends_with("tea shop"));
        assert!(TEMPLATE_PROMPT.len() < 3_000, "{}", TEMPLATE_PROMPT.len());
    }

    /// The talk about the monsoon came out turquoise although dark was asked
    /// for, and each text was a fault of its own.
    #[test]
    fn dark_is_dark_and_faults_are_few() {
        for (text, dark) in [
            ("Something dark for a talk about the monsoon", true),
            ("A night sky", true),
            ("कालो पृष्ठभूमि", true),
            ("A darkroom course", false),
            ("Bright, not too dark", false),
        ] {
            assert_eq!(wants_dark(text), dark, "{text}");
        }
        let mut eyes = Eyes::default();
        let mut maker = TemplateMaker::new(&mut eyes, None, false);
        maker.message("Something dark, with rain");
        let mut args = tea();
        args["colors"] = json!([{"back": "F1F4F2", "accents": ["2AA79B"]},
            {"back": "0B1A22", "accents": ["4FD8CC"]}]);
        args["back"] = json!({"*": "0B1A22", "title": "4FD8CC"});
        maker.call(MAKE, &args.to_string()).unwrap();
        let r = maker.into_recipe().unwrap();
        assert!(template::is_dark(&r.colors[0]), "{:?}", r.colors[0]);
        assert_eq!(r.back["*"], template::Back::One("back".into()));
        let hard = |id: u8| format!("The text of \u{201c}A\u{201d} (id {id}) is hard to read.");
        let all = joined(&[hard(1), "It is empty.".into(), hard(2), hard(3)]);
        assert_eq!(all.len(), 2);
        assert!(
            all[1].contains("(id 1)") && all[1].ends_with("for 2 more there."),
            "{all:?}"
        );
    }
}
