//! Pictures the model would like: what they show and where they belong. It
//! never chooses where they come from. The user is asked that, once for all
//! pictures of a request, and nothing is taken or paid before.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use ed_ai_client::{ToolCall, ToolDefinition};

/// Most pictures wanted at once.
pub const MOST_WISHES: usize = 12;
const LONGEST: usize = 400;
/// Searches for one picture.
const MOST_SEARCHES: usize = 3;

/// What a picture is of, which says where it best comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PictureKind {
    /// A real place, person, thing or event.
    Real,
    /// An idea or a mood.
    #[default]
    Idea,
    /// A plain sign.
    Symbol,
}

/// Where a picture belongs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WishPlace {
    /// On a slide, in the place of this shape if one is named.
    Slide { slide: u64, shape: Option<u64> },
    /// After this paragraph of a text.
    Block(u64),
    /// At this cell of the sheet that is shown, such as "B4".
    Cell(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PictureWish {
    pub place: WishPlace,
    /// Its width by its height.
    pub ratio: f64,
    /// What is to be seen.
    pub shows: String,
    /// Why it belongs there.
    pub why: String,
    pub mood: String,
    /// For those who cannot see it.
    pub alt: String,
    /// Two to five plain words to look for a photo or a sign. Only these
    /// leave the PC in a search.
    pub search: String,
    /// Wider words, for when these find too little.
    #[serde(default)]
    pub wider: Vec<String>,
    pub kind: PictureKind,
    /// It shows certain real people, a building or an event: painted, their
    /// faces would be invented.
    #[serde(default)]
    pub real: bool,
}

/// The pictures of one call, with one line of style for all of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Wishes {
    pub style: String,
    pub pictures: Vec<PictureWish>,
}

pub(crate) const WANT: &str = "want_pictures";

#[derive(Deserialize)]
struct Args {
    #[serde(default)]
    style: String,
    #[serde(default)]
    pictures: Vec<One>,
}

#[derive(Deserialize)]
struct One {
    slide: Option<u64>,
    shape: Option<u64>,
    block: Option<u64>,
    cell: Option<String>,
    #[serde(default)]
    shows: String,
    #[serde(default)]
    why: String,
    #[serde(default)]
    mood: String,
    #[serde(default)]
    alt: String,
    #[serde(default)]
    search: Value,
    #[serde(default)]
    kind: Value,
    #[serde(default)]
    real: Value,
}

fn line(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    text.chars().take(LONGEST).collect()
}

/// Reads a call. `there` says how wide by its height a place is, if it is in
/// the file.
pub(crate) fn read(
    call: &ToolCall,
    there: &dyn Fn(&WishPlace) -> Option<f64>,
) -> Result<Wishes, String> {
    let args: Args = serde_json::from_str(&call.function.arguments)
        .map_err(|e| format!("Bad arguments for {WANT}: {e}. {HOW}"))?;
    if args.pictures.is_empty() || args.pictures.len() > MOST_WISHES {
        return Err(format!("Give 1 to {MOST_WISHES} pictures. {HOW}"));
    }
    let mut pictures = Vec::new();
    for (i, p) in args.pictures.into_iter().enumerate() {
        let n = i + 1;
        let place = match (p.slide, p.block, p.cell) {
            (Some(slide), None, None) => WishPlace::Slide {
                slide,
                shape: p.shape,
            },
            (None, Some(block), None) => WishPlace::Block(block),
            (None, None, Some(cell)) => WishPlace::Cell(line(&cell)),
            _ => return Err(format!("Picture {n} needs one place. {HOW}")),
        };
        let ratio = there(&place).ok_or_else(|| {
            format!(
                "The place of picture {n} is not in this file. Use ids from the latest tool results."
            )
        })?;
        let shows = line(&p.shows);
        if shows.is_empty() {
            return Err(format!("Say in shows what picture {n} is to show."));
        }
        let or_shows = |text: String| match text.is_empty() {
            true => shows.clone(),
            false => text,
        };
        // A few words are enough for a search, and all that may leave.
        let asked: Vec<String> = match &p.search {
            Value::String(one) => vec![line(one)],
            Value::Array(all) => all.iter().filter_map(|s| s.as_str().map(line)).collect(),
            _ => Vec::new(),
        };
        let few = |s: String| s.split(' ').take(8).collect::<Vec<_>>().join(" ");
        let asked = asked.into_iter().filter(|s| !s.is_empty()).map(few);
        let mut asked = asked.take(MOST_SEARCHES);
        let search = asked.next().unwrap_or_else(|| few(shows.clone()));
        pictures.push(PictureWish {
            place,
            ratio,
            why: line(&p.why),
            mood: line(&p.mood),
            alt: or_shows(line(&p.alt)),
            search,
            wider: asked.collect(),
            real: p.real == Value::Bool(true) || p.real.as_str() == Some("true"),
            kind: serde_json::from_value(p.kind).unwrap_or_default(),
            shows,
        });
    }
    Ok(Wishes {
        style: line(&args.style),
        pictures,
    })
}

const HOW: &str = "Each picture has one place (slide, with shape for a picture place; block; or cell), shows, why, mood, alt, search and kind.";

pub(crate) fn definition() -> ToolDefinition {
    let text = |d: &str| json!({"type": "string", "description": d});
    ToolDefinition::function(
        WANT,
        "Ask for pictures where they help, all in one call, the one that adds most first: the user may take only the first ones. The user is asked where each comes from: own file, icon, free photo or painted. Never promise a picture before.",
        json!({
            "type": "object",
            "properties": {
                "style": text("One line for all pictures, for one look."),
                "pictures": {"type": "array", "items": {
                    "type": "object",
                    "properties": {
                        "slide": {"type": "integer"},
                        "shape": {"type": "integer", "description": "The picture place on it."},
                        "block": {"type": "integer", "description": "In a text: the paragraph it follows."},
                        "cell": {"type": "string"},
                        "shows": {"type": "string"},
                        "why": {"type": "string"},
                        "mood": {"type": "string"},
                        "alt": text("For those who cannot see it."),
                        "search": {"type": "array", "items": {"type": "string"}, "description": "2 or 3 short searches for a free photo, from narrow to wide: name and year, name of the album or place, the name alone, such as [\"Beatles 1967\", \"Beatles Sgt Pepper\", \"The Beatles\"]. Never a sentence, nothing private, and other ones for each picture, or all get the same photo."},
                        "kind": {"type": "string", "enum": ["real", "idea", "symbol"]},
                        "real": {"type": "boolean", "description": "True for certain real people, a group, building or event, such as the Beatles: these need a true photo."},
                    },
                    "required": ["shows", "search", "kind"],
                }},
            },
            "required": ["pictures"],
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(args: Value) -> ToolCall {
        ToolCall::function("c", WANT, args.to_string())
    }

    #[test]
    fn a_wish_says_what_and_where_but_never_from_where() {
        let there = |p: &WishPlace| (*p != WishPlace::Block(9)).then_some(1.5);
        let args = json!({"style": "calm watercolor", "pictures": [
            {"slide": 4, "shape": 7, "shows": "Two hands\n plant a tree", "why": "step two",
             "search": "hands planting tree seedling garden spring soil water sun", "kind": "real", "real": true},
            {"block": 3, "shows": "A lamp", "kind": "nonsense"},
            {"block": 4, "shows": "The Beatles in 1967",
             "search": ["Beatles 1967", "", "Sgt Pepper", "The Beatles", "music"]},
        ]});
        let wishes = read(&call(args), &there).unwrap();
        assert_eq!(wishes.style, "calm watercolor");
        let [first, second, third] = &wishes.pictures[..] else {
            panic!()
        };
        let slot = WishPlace::Slide {
            slide: 4,
            shape: Some(7),
        };
        assert_eq!((&first.place, first.kind), (&slot, PictureKind::Real));
        assert_eq!((first.real, second.real), (true, false));
        assert_eq!(third.search, "Beatles 1967");
        assert_eq!(third.wider, ["Sgt Pepper", "The Beatles"]);
        assert!(first.wider.is_empty());
        assert_eq!(first.shows, "Two hands plant a tree");
        assert_eq!(first.alt, first.shows);
        assert_eq!(first.search.split(' ').count(), 8);
        assert_eq!(
            (second.kind, second.search.as_str()),
            (PictureKind::Idea, "A lamp")
        );
        for (wrong, part) in [
            (json!({"pictures": []}), "1 to 12"),
            (json!({"pictures": [{"shows": "x"}]}), "one place"),
            (
                json!({"pictures": [{"block": 1, "slide": 2, "shows": "x"}]}),
                "one place",
            ),
            (
                json!({"pictures": [{"block": 9, "shows": "x"}]}),
                "not in this file",
            ),
            (json!({"pictures": [{"block": 1}]}), "shows"),
            (json!({"pictures": "many"}), "Bad arguments"),
        ] {
            let error = read(&call(wrong.clone()), &there).unwrap_err();
            assert!(error.contains(part), "{wrong}: {error}");
        }
    }
}
