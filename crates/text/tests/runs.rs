//! Paragraphs made of runs in different faces and sizes. Expected widths
//! come from shaping the same text with a store that holds only the face
//! in question, through the single-size `shape`, which the HarfBuzz-checked
//! tests in `shaping.rs` cover.

use std::sync::OnceLock;

use ed_text::{
    BUNDLED, FamilyId, FontId, FontStore, ObjectBox, PathCmd, RunStyle, SYNTHETIC_SLANT,
    ShapedText, Shaper, StyledRun, TextShaper,
};
use proptest::prelude::*;

fn shaper() -> &'static TextShaper {
    static SHAPER: OnceLock<TextShaper> = OnceLock::new();
    SHAPER.get_or_init(|| TextShaper::bundled().expect("bundled fonts load"))
}

/// A shaper with only bundled face `i`.
fn only(i: usize) -> TextShaper {
    let mut store = FontStore::new();
    store.load_static(BUNDLED[i].data).unwrap();
    TextShaper::new(store)
}

const CARLITO: FamilyId = FamilyId(0);
const NOTO: FamilyId = FamilyId(1);

fn style(family: FamilyId, bold: bool, italic: bool, size: f32) -> RunStyle {
    RunStyle {
        family,
        bold,
        italic,
        size,
        ..RunStyle::new(size)
    }
}

fn run(len: usize, style: RunStyle) -> StyledRun {
    StyledRun { len, style }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-3 * a.abs().max(b.abs()).max(1.0)
}

fn fonts_of(s: &ShapedText) -> Vec<u32> {
    let mut v: Vec<u32> = s.glyphs.iter().map(|g| g.font.0).collect();
    v.dedup();
    v
}

#[test]
fn bundled_faces_and_families() {
    let store = FontStore::bundled().unwrap();
    assert_eq!(store.len(), 8);
    assert_eq!(store.families(), ["Carlito", "Noto Sans Devanagari"]);
    assert_eq!(store.face(CARLITO, false, false), Some(FontId(0)));
    assert_eq!(store.face(NOTO, false, false), Some(FontId(1)));
    assert_eq!(store.face(CARLITO, true, false), Some(FontId(2)));
    assert_eq!(store.face(CARLITO, false, true), Some(FontId(3)));
    assert_eq!(store.face(CARLITO, true, true), Some(FontId(4)));
    assert_eq!(store.face(NOTO, true, false), Some(FontId(5)));
    assert_eq!(store.face(NOTO, false, true), Some(FontId(6)));
    assert_eq!(store.face(NOTO, true, true), Some(FontId(7)));
    assert_eq!(store.face(FamilyId(9), false, false), None);
    assert_eq!(store.face_info(FontId(7)), Some((NOTO, true, true)));
}

#[test]
fn a_family_without_a_face_takes_the_nearest() {
    let mut store = FontStore::new();
    store
        .load_face(BUNDLED[0].data.to_vec(), "Carlito", false, false)
        .unwrap();
    store
        .load_face(BUNDLED[2].data.to_vec(), "Carlito", true, false)
        .unwrap();
    // No bold italic: bold keeps the weight.
    assert_eq!(store.face(CARLITO, true, true), Some(FontId(1)));
    assert_eq!(store.face(CARLITO, false, true), Some(FontId(0)));
}

#[test]
fn document_font_names_map_to_bundled_families() {
    let s = shaper();
    let m = s.match_font("Calibri");
    assert_eq!(m.family, CARLITO);
    assert!(m.substituted && m.metric_compatible);
    let m = s.match_font("carlito");
    assert_eq!(m.family, CARLITO);
    assert!(!m.substituted);
    let m = s.match_font("Noto Sans Devanagari");
    assert_eq!(m.family, NOTO);
    assert!(!m.substituted);
    for name in ["Mangal", "Nirmala UI", "Kokila"] {
        let m = s.match_font(name);
        assert_eq!(m.family, NOTO, "{name}");
        assert!(m.substituted && !m.metric_compatible, "{name}");
    }
    for name in ["Arial", "Times New Roman", "", "Wingdings"] {
        let m = s.match_font(name);
        assert_eq!(m.family, CARLITO, "{name}");
        assert!(m.substituted && !m.metric_compatible, "{name}");
    }
}

#[test]
fn each_run_uses_its_face_and_size() {
    let text = "Plain Bold Italic";
    let runs = [
        run(6, style(CARLITO, false, false, 20.0)),
        run(5, style(CARLITO, true, false, 30.0)),
        run(6, style(CARLITO, false, true, 40.0)),
    ];
    let s = shaper().shape_runs(text, &runs);
    assert_eq!(fonts_of(&s), [0, 2, 3]);
    assert_eq!(s.runs.len(), 3);
    assert_eq!(
        s.runs.iter().map(|r| r.text.clone()).collect::<Vec<_>>(),
        [0..6, 6..11, 11..17]
    );
    assert_eq!(
        s.runs.iter().map(|r| r.size).collect::<Vec<_>>(),
        [20.0, 30.0, 40.0]
    );
    // Widths as each face shapes the words alone.
    let widths = [
        only(0).shape("Plain ", 20.0).width,
        only(2).shape("Bold ", 30.0).width,
        only(3).shape("Italic", 40.0).width,
    ];
    let run_width = |r: usize| {
        let range = s.runs[r].text.clone();
        s.clusters
            .iter()
            .filter(|c| range.contains(&c.text.start))
            .map(|c| c.advance)
            .sum::<f32>()
    };
    for (r, w) in widths.iter().enumerate() {
        assert!(close(run_width(r), *w), "run {r}: {} vs {w}", run_width(r));
    }
    assert!(close(s.width, widths.iter().sum()));
    // Bold is wider than regular for the same text and size.
    assert!(only(2).shape("Bold", 20.0).width > only(0).shape("Bold", 20.0).width);
    // The tallest run sets the extents.
    let carlito_40 = only(3).shape("x", 40.0);
    assert!(close(s.ascent, carlito_40.ascent));
    assert!(close(s.descent, carlito_40.descent));
}

#[test]
fn devanagari_in_a_latin_run_falls_back_in_the_same_weight() {
    let text = "Bold नेपाली text";
    let runs = [run(text.len(), style(CARLITO, true, false, 20.0))];
    let s = shaper().shape_runs(text, &runs);
    // Carlito Bold, Noto Sans Devanagari Bold, Carlito Bold.
    assert_eq!(fonts_of(&s), [2, 5, 2]);
    let deva = s.runs.iter().find(|r| r.font == FontId(5)).unwrap();
    // The space is in the font of the run: in Word's PDF of this text it is
    // Calibri, before and behind the word.
    assert_eq!(&text[deva.text.clone()], "नेपाली");
    assert!(close(
        s.clusters
            .iter()
            .filter(|c| deva.text.contains(&c.text.start))
            .map(|c| c.advance)
            .sum(),
        only(5).shape("नेपाली", 20.0).width
    ));
    // Italic Devanagari uses the slanted face; Latin stays in its italic.
    let runs = [run(text.len(), style(CARLITO, false, true, 20.0))];
    assert_eq!(fonts_of(&shaper().shape_runs(text, &runs)), [3, 6, 3]);
    // A Devanagari family asked for Latin falls back to Carlito.
    let runs = [run(text.len(), style(NOTO, true, true, 20.0))];
    assert_eq!(fonts_of(&shaper().shape_runs(text, &runs)), [4, 7, 4]);
}

#[test]
fn a_run_edge_inside_a_cluster_does_not_split_it() {
    // "क्ष" is one grapheme; the edge after "क्" falls inside it.
    let text = "कक्ष";
    let ka = "क".len();
    let edge = ka + "क्".len();
    let runs = [
        run(edge, style(NOTO, false, false, 20.0)),
        run(text.len() - edge, style(NOTO, true, false, 20.0)),
    ];
    let s = shaper().shape_runs(text, &runs);
    let ends: Vec<usize> = s.clusters.iter().map(|c| c.text.end).collect();
    assert_eq!(ends, [ka, text.len()]);
    // The whole conjunct is in the first run's face.
    assert_eq!(fonts_of(&s), [1]);
    assert_eq!(s.runs.len(), 1);
    assert_eq!(s.runs[0].text, 0..text.len());
    // An edge on the grapheme boundary does switch.
    let runs = [
        run(ka, style(NOTO, false, false, 20.0)),
        run(text.len() - ka, style(NOTO, true, false, 20.0)),
    ];
    assert_eq!(fonts_of(&shaper().shape_runs(text, &runs)), [1, 5]);
}

#[test]
fn shaping_continues_across_run_edges() {
    // The same conjunct split into runs of one face shapes as one piece.
    let text = "धर्म";
    let one = shaper().shape_runs(text, &[run(text.len(), style(NOTO, false, false, 20.0))]);
    let split = shaper().shape_runs(
        text,
        &[
            run(3, style(NOTO, false, false, 20.0)),
            run(text.len() - 3, style(NOTO, false, false, 20.0)),
        ],
    );
    assert_eq!(
        one.glyphs.iter().map(|g| g.id).collect::<Vec<_>>(),
        split.glyphs.iter().map(|g| g.id).collect::<Vec<_>>()
    );
    assert!(close(one.width, split.width));
}

#[test]
fn objects_are_boxes_without_glyphs() {
    let text = "a\u{FFFC}b";
    let object = ObjectBox {
        width: 50.0,
        ascent: 40.0,
        descent: 0.0,
    };
    let runs = [
        run(1, style(CARLITO, false, false, 20.0)),
        run(
            3,
            RunStyle {
                object: Some(object),
                ..style(CARLITO, false, false, 20.0)
            },
        ),
        run(1, style(CARLITO, false, false, 20.0)),
    ];
    let s = shaper().shape_runs(text, &runs);
    assert_eq!(s.clusters.len(), 3);
    assert_eq!(s.clusters[1].advance, 50.0);
    assert!(s.clusters[1].glyphs.is_empty());
    assert_eq!(s.glyphs.len(), 2);
    assert!(close(s.clusters[2].x, s.clusters[0].advance + 50.0));
    assert_eq!(s.ascent, 40.0);
}

#[test]
fn runs_past_or_short_of_the_text() {
    let s = shaper().shape_runs("abc", &[run(1, style(CARLITO, true, false, 20.0))]);
    assert_eq!(fonts_of(&s), [2]);
    let s = shaper().shape_runs(
        "ab",
        &[
            run(1, style(CARLITO, false, false, 20.0)),
            run(100, style(CARLITO, true, false, 20.0)),
            run(100, style(CARLITO, false, true, 20.0)),
        ],
    );
    assert_eq!(fonts_of(&s), [0, 2]);
    let s = shaper().shape_runs("", &[]);
    assert!(s.clusters.is_empty() && s.runs.is_empty());
    let s = shaper().shape_runs("ab", &[]);
    assert_eq!(s.clusters.len(), 2);
}

#[test]
fn slanted_faces_lean_their_outlines() {
    let s = shaper();
    let glyph = s.shape("क", 100.0).glyphs[0].id;
    let upright = s.outline(FontId(1), glyph, 100.0);
    let slanted = s.outline(FontId(6), glyph, 100.0);
    assert_eq!(upright.len(), slanted.len());
    assert!(!upright.is_empty());
    let lean = |p: ed_text::PathCmd| match p {
        PathCmd::MoveTo(p) | PathCmd::LineTo(p) => Some(p),
        _ => None,
    };
    for (a, b) in upright.iter().zip(&slanted) {
        if let (Some(a), Some(b)) = (lean(*a), lean(*b)) {
            assert!(close(b.y, a.y));
            // y is down: points above the baseline move right.
            assert!(close(b.x, a.x - a.y * SYNTHETIC_SLANT), "{a:?} {b:?}");
        }
    }
    // The real italic is a different font, not a slanted regular.
    assert!(BUNDLED[3].italic && !BUNDLED[3].slanted);
}

fn mixed_text() -> impl Strategy<Value = String> {
    proptest::collection::vec(
        prop_oneof![
            Just("a"),
            Just(" "),
            Just("fi"),
            Just("क्ष"),
            Just("र्म"),
            Just("े"),
            Just("\u{FFFC}"),
            Just("👍🏽"),
            Just("।"),
        ],
        0..12,
    )
    .prop_map(|v| v.concat())
}

proptest! {
    #[test]
    fn random_runs_cover_the_text_by_whole_graphemes(
        text in mixed_text(),
        cuts in proptest::collection::vec((1usize..8, 0u8..8), 1..6),
    ) {
        let runs: Vec<StyledRun> = cuts
            .iter()
            .map(|&(len, f)| {
                let family = FamilyId(u32::from(f & 1));
                let mut st = style(family, f & 2 != 0, f & 4 != 0, 10.0 + f32::from(f) * 3.0);
                if f == 7 {
                    st.object = Some(ObjectBox { width: 9.0, ascent: 5.0, descent: 1.0 });
                }
                run(len, st)
            })
            .collect();
        let s = shaper().shape_runs(&text, &runs);
        let graphemes = shaper().graphemes(&text);
        let ends: Vec<usize> = std::iter::once(0)
            .chain(s.clusters.iter().map(|c| c.text.end))
            .collect();
        prop_assert_eq!(&ends, &graphemes);
        let mut at = 0;
        let mut glyph = 0;
        for r in &s.runs {
            prop_assert_eq!(r.text.start, at);
            prop_assert!(r.text.end > r.text.start);
            prop_assert!(graphemes.contains(&r.text.end));
            prop_assert_eq!(r.glyphs.start, glyph);
            prop_assert!(r.style < runs.len());
            at = r.text.end;
            glyph = r.glyphs.end;
        }
        prop_assert_eq!(at, text.len());
        prop_assert_eq!(glyph, s.glyphs.len());
        let sum: f32 = s.clusters.iter().map(|c| c.advance).sum();
        prop_assert!(close(sum, s.width));
    }
}

#[test]
fn letters_are_kerned_and_joined_only_when_asked() {
    let width = |text: &str, kern, ligatures| {
        let style = RunStyle {
            kern,
            ligatures,
            ..style(CARLITO, false, false, 2048.0)
        };
        shaper().shape_runs(text, &[run(text.len(), style)]).width
    };
    // The advances of Carlito's glyphs, 2048 to the em: T 998, o 1080.
    assert_eq!(width("To", false, false), 998.0 + 1080.0);
    assert!(width("To", true, false) < 2078.0);
    // Joined, "ffi" is one glyph.
    let glyphs = |ligatures| {
        let style = RunStyle {
            ligatures,
            ..style(CARLITO, false, false, 20.0)
        };
        let shaped = shaper().shape_runs("ffi", &[run(3, style)]);
        shaped.glyphs.len()
    };
    assert_eq!((glyphs(true), glyphs(false)), (1, 3));
}
