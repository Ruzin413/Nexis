//! Shaping with the bundled fonts. Expected glyph IDs and advances come from
//! HarfBuzz (uharfbuzz 0.57) run on the same font files, and glyph names and
//! bounds from fontTools, not from this crate's own output.

use ed_text::{
    CARLITO, Cluster, FontError, FontId, FontStore, NOTO_SANS_DEVANAGARI, PathCmd, ShapedText,
    Shaper, TextShaper,
};
use proptest::prelude::*;
use std::sync::OnceLock;

fn shaper() -> &'static TextShaper {
    static SHAPER: OnceLock<TextShaper> = OnceLock::new();
    SHAPER.get_or_init(|| TextShaper::bundled().expect("bundled fonts load"))
}

// Shaping at the font's units per em makes pixels equal font units.
const CARLITO_UPEM: f32 = 2048.0;
const NOTO_UPEM: f32 = 1000.0;

fn ids(s: &ShapedText) -> Vec<u32> {
    s.glyphs.iter().map(|g| g.id).collect()
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-3 * a.abs().max(b.abs()).max(1.0)
}

/// Clusters cover the text in order, on grapheme boundaries, and glyphs and
/// widths add up.
fn check_invariants(text: &str, s: &ShapedText) {
    let graphemes = shaper().graphemes(text);
    let mut at = 0;
    let mut glyph = 0;
    let mut x = 0.0;
    for c in &s.clusters {
        assert_eq!(
            c.text.start, at,
            "gap or overlap in {text:?}: {:?}",
            s.clusters
        );
        assert!(c.text.end > c.text.start, "empty cluster in {text:?}");
        assert!(
            graphemes.contains(&c.text.end),
            "cluster end inside a grapheme in {text:?}"
        );
        assert_eq!(
            c.glyphs.start, glyph,
            "glyph ranges out of order in {text:?}"
        );
        assert!(c.glyphs.end >= c.glyphs.start);
        assert!(c.advance.is_finite());
        assert!(close(c.x, x), "cluster x {} expected {x} in {text:?}", c.x);
        at = c.text.end;
        glyph = c.glyphs.end;
        x += c.advance;
    }
    assert_eq!(at, text.len(), "clusters do not reach the end of {text:?}");
    assert_eq!(glyph, s.glyphs.len());
    assert!(
        close(s.width, x),
        "width {} but advances sum to {x}",
        s.width
    );
    // Every grapheme boundary is a cluster boundary.
    let ends: Vec<usize> = std::iter::once(0)
        .chain(s.clusters.iter().map(|c| c.text.end))
        .collect();
    assert_eq!(
        ends, graphemes,
        "clusters are not one per grapheme in {text:?}"
    );
}

#[test]
fn bundled_fonts_load_in_order() {
    let store = FontStore::bundled().unwrap();
    assert_eq!(store.len(), 8);
    assert_eq!(CARLITO, FontId(0));
    assert_eq!(NOTO_SANS_DEVANAGARI, FontId(1));
}

#[test]
fn bad_font_data_is_an_error() {
    let mut store = FontStore::new();
    assert_eq!(store.load(Vec::new()), Err(FontError::NotAFont));
    assert_eq!(
        store.load(b"not a font at all, just some text".to_vec()),
        Err(FontError::NotAFont)
    );
    assert!(store.is_empty());
    let good = include_bytes!("../../../assets/fonts/Carlito-Regular.ttf");
    assert_eq!(store.load(good.to_vec()), Ok(FontId(0)));
    assert_eq!(store.load(good.to_vec()), Ok(FontId(1)));
}

#[test]
fn kerning_narrows_av() {
    let s = shaper();
    let av = s.shape("AV", CARLITO_UPEM);
    let a = s.shape("A", CARLITO_UPEM);
    let v = s.shape("V", CARLITO_UPEM);
    assert_eq!(ids(&av), vec![3, 40]);
    assert_eq!(a.width, 1185.0);
    assert_eq!(v.width, 1162.0);
    assert_eq!(av.width, 2258.0);
    assert!(av.width < a.width + v.width);
    assert_eq!(av.glyphs[1].x, 1096.0);
    check_invariants("AV", &av);
}

#[test]
fn size_scales_linearly() {
    let s = shaper().shape("AV", 11.0);
    assert!(close(s.width, 2258.0 * 11.0 / 2048.0));
    // Carlito's OS/2 win ascent and descent are 1950 and 550.
    assert!(close(s.ascent, 1950.0 * 11.0 / 2048.0));
    assert!(close(s.descent, 550.0 * 11.0 / 2048.0));
}

#[test]
fn office_ligature_splits_evenly_for_the_cursor() {
    let text = "office";
    let s = shaper().shape(text, CARLITO_UPEM);
    // o, uniFB03 (ffi), c, e
    assert_eq!(ids(&s), vec![111, 76, 49, 59]);
    check_invariants(text, &s);
    let texts: Vec<_> = s.clusters.iter().map(|c| c.text.clone()).collect();
    assert_eq!(texts, vec![0..1, 1..2, 2..3, 3..4, 4..5, 5..6]);
    let third = 1654.0 / 3.0;
    let expect = [
        (0.0, 1080.0, 0..1),
        (1080.0, third, 1..2),
        (1080.0 + third, third, 2..2),
        (1080.0 + 2.0 * third, third, 2..2),
        (2734.0, 866.0, 2..3),
        (3600.0, 1019.0, 3..4),
    ];
    for (c, (x, advance, glyphs)) in s.clusters.iter().zip(expect) {
        assert!(
            close(c.x, x) && close(c.advance, advance),
            "{c:?} expected x {x} advance {advance}"
        );
        assert_eq!(c.glyphs, glyphs);
    }
    assert_eq!(s.width, 4619.0);
}

#[test]
fn devanagari_conjuncts_are_one_glyph_and_one_cluster() {
    // Glyph IDs are k_ssa-deva, t_ra-deva, j_nya-deva and sh_ra-deva.
    for (text, glyph, advance) in [
        ("क्ष", 90, 717.0),
        ("त्र", 304, 552.0),
        ("ज्ञ", 91, 641.0),
        ("श्र", 317, 708.0),
    ] {
        let s = shaper().shape(text, NOTO_UPEM);
        assert_eq!(ids(&s), vec![glyph], "{text}");
        assert!(s.glyphs.len() < text.chars().count());
        assert_eq!(s.glyphs[0].font, NOTO_SANS_DEVANAGARI);
        assert_eq!(
            s.clusters,
            vec![Cluster {
                text: 0..9,
                glyphs: 0..1,
                x: 0.0,
                advance
            }]
        );
        assert_eq!(s.width, advance);
    }
}

#[test]
fn ra_virama_ma_shows_reph() {
    let s = shaper().shape("र्म", NOTO_UPEM);
    // ma-deva, then reph-deva with no advance.
    assert_eq!(ids(&s), vec![80, 506]);
    assert_eq!(
        s.clusters,
        vec![Cluster {
            text: 0..9,
            glyphs: 0..2,
            x: 0.0,
            advance: 598.0
        }]
    );
    assert_eq!(s.glyphs[1].x, 598.0);
}

/// U+1AB0 is a sign above letters that neither font has.
#[test]
fn a_sign_no_font_has_does_not_take_its_letter_away() {
    let shaper = TextShaper::bundled().expect("bundled fonts load");
    assert!(ids(&shaper.shape("र\u{1AB0}", NOTO_UPEM)).contains(&0));
    assert_eq!(ids(&shaper.shape("र्म", NOTO_UPEM)), vec![80, 506]);
}

#[test]
fn mixed_text_uses_both_fonts() {
    let text = "Hello नमस्ते world";
    let s = shaper().shape(text, 16.0);
    check_invariants(text, &s);
    let font_of = |byte: usize| {
        let c = s.clusters.iter().find(|c| c.text.contains(&byte)).unwrap();
        let g = c.glyphs.start;
        s.glyphs[g].font
    };
    // "Hello " is 0..6, the Devanagari word 6..24, " world" 24..30. The
    // spaces are in the font of the run.
    for b in [0, 4, 5, 24, 26, 29] {
        assert_eq!(font_of(b), CARLITO, "byte {b}");
    }
    for b in [6, 9, 12] {
        assert_eq!(font_of(b), NOTO_SANS_DEVANAGARI, "byte {b}");
    }
    let deva: Vec<u32> = s
        .glyphs
        .iter()
        .filter(|g| g.font == NOTO_SANS_DEVANAGARI)
        .map(|g| g.id)
        .collect();
    // na, ma, s (half form), ta, e-matra
    assert_eq!(deva, vec![75, 80, 256, 71, 40]);
    // न, म, स्ते (the conjunct is one grapheme), space
    let deva_clusters: Vec<_> = s
        .clusters
        .iter()
        .filter(|c| (6..25).contains(&c.text.start))
        .map(|c| c.text.clone())
        .collect();
    assert_eq!(deva_clusters, vec![6..9, 9..12, 12..24, 24..25]);
    // The higher font counts on each side. Noto asks for its typographic
    // heights (896 and 408 of 1000), and Word goes by them; Carlito is higher.
    assert!(close(s.ascent, 1950.0 * 16.0 / 2048.0));
    assert!(close(s.descent, 408.0 * 16.0 / 1000.0));
}

#[test]
fn digits_and_signs_after_devanagari_are_in_the_font_of_the_run() {
    let text = "चिया 6, खर्च। 5%";
    let s = shaper().shape(text, 16.0);
    check_invariants(text, &s);
    for c in &s.clusters {
        let shown = &text[c.text.clone()];
        let own = shown.is_ascii();
        let font = if own { CARLITO } else { NOTO_SANS_DEVANAGARI };
        assert_eq!(s.glyphs[c.glyphs.start].font, font, "{shown}");
    }
}

#[test]
fn unsupported_text_shows_notdef() {
    for text in ["中", "a😀b", "مرحبا"] {
        let s = shaper().shape(text, 16.0);
        check_invariants(text, &s);
        assert!(s.glyphs.iter().any(|g| g.id == 0), "{text}");
    }
    // .notdef advance in Carlito is 1038.
    let s = shaper().shape("中", CARLITO_UPEM);
    assert_eq!(ids(&s), vec![0]);
    assert_eq!(s.glyphs[0].font, CARLITO);
    assert_eq!(s.width, 1038.0);
}

#[test]
fn empty_string() {
    let s = shaper().shape("", 16.0);
    assert!(s.glyphs.is_empty() && s.clusters.is_empty());
    assert_eq!(s.width, 0.0);
    assert!(close(s.ascent, 1950.0 * 16.0 / 2048.0));
    assert_eq!(shaper().graphemes(""), vec![0]);
    assert_eq!(shaper().line_breaks(""), vec![0]);
    assert_eq!(shaper().word_at("", 0), 0..0);
}

#[test]
fn width_is_sum_of_advances() {
    for text in [
        "The quick brown fox",
        "नमस्ते संसार",
        "Hello नमस्ते world",
        "fi fl ffi",
    ] {
        let s = shaper().shape(text, 13.5);
        check_invariants(text, &s);
    }
}

#[test]
fn glyph_offsets_are_y_down() {
    // ड़ु: dda, nukta, u-matra. HarfBuzz moves the u-matra by (-99, -180)
    // with y up, so here it sits 180 below the baseline.
    let s = shaper().shape("ड़ु", NOTO_UPEM);
    assert_eq!(ids(&s), vec![68, 672, 702]);
    let pos: Vec<(f32, f32)> = s.glyphs.iter().map(|g| (g.x, g.y)).collect();
    assert_eq!(pos, vec![(0.0, 0.0), (558.0, 0.0), (436.0, 180.0)]);
    assert_eq!(s.width, 535.0);
}

#[test]
fn graphemes_keep_conjuncts_and_emoji_whole() {
    let s = shaper();
    assert_eq!(s.graphemes("नमस्ते"), vec![0, 3, 6, 18]);
    assert_eq!(s.graphemes("abc"), vec![0, 1, 2, 3]);
    // Family emoji: four people joined by ZWJ is one grapheme.
    let family = "👨\u{200d}👩\u{200d}👧\u{200d}👦";
    assert_eq!(s.graphemes(family), vec![0, family.len()]);
    assert_eq!(s.graphemes("e\u{301}x"), vec![0, 3, 4]);
}

#[test]
fn line_breaks_after_spaces() {
    let s = shaper();
    assert_eq!(s.line_breaks("Hello नमस्ते world"), vec![6, 25, 30]);
    assert_eq!(s.line_breaks("word"), vec![4]);
}

/// "|" is where Word broke a line that was too long for it.
#[test]
fn line_breaks_at_signs_as_in_word() {
    for marked in [
        "-|0.8%",
        "and-|0.8",
        "2024-|2025",
        "well-|known",
        "(-|5.25)",
        "a--|bcd",
        "a—|bcd",
        "a–|bcd",
        "1–|234",
        "२०८०-|८१",
        "x |--|abcd",
        "a/bcd",
        "http://abc",
        "a\\bcd",
        "a!bcd",
        "a?bcd",
        "a)bcd",
        "a(bcd",
        "a%bcd",
        "a}bcd",
        "a{bcd",
        "a…bcd",
        "a”bcd",
        "a“bcd",
        "a•bcd",
        "a→bcd",
        "a°bcd",
        "क।खगघ",
        "रु.५००",
        "abcकखग",
        "5°CCC",
        "$500",
        "500%aa",
        "123€aa",
    ] {
        let text = marked.replace('|', "");
        let mut parts: Vec<usize> = marked.split('|').map(str::len).collect();
        let mut at = 0;
        parts.iter_mut().for_each(|p| {
            at += *p;
            *p = at;
        });
        assert_eq!(shaper().line_breaks(&text), parts, "{marked}");
    }
}

#[test]
fn word_at_finds_words_and_spaces() {
    let s = shaper();
    let text = "Hello नमस्ते world";
    assert_eq!(s.word_at(text, 0), 0..5);
    assert_eq!(s.word_at(text, 3), 0..5);
    assert_eq!(s.word_at(text, 5), 5..6);
    assert_eq!(s.word_at(text, 6), 6..24);
    assert_eq!(s.word_at(text, 13), 6..24); // inside a character
    assert_eq!(s.word_at(text, 27), 25..30);
    assert_eq!(s.word_at(text, 30), 25..30);
    assert_eq!(s.word_at(text, 99), 25..30);
}

fn bounds(path: &[PathCmd]) -> (f32, f32, f32, f32, usize) {
    let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN, 0);
    for cmd in path {
        let points = match *cmd {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => vec![p],
            PathCmd::QuadTo(c, p) => vec![c, p],
            PathCmd::CubicTo(c0, c1, p) => vec![c0, c1, p],
            PathCmd::Close => {
                b.4 += 1;
                vec![]
            }
        };
        for p in points {
            b = (b.0.min(p.x), b.1.min(p.y), b.2.max(p.x), b.3.max(p.y), b.4);
        }
    }
    b
}

#[test]
fn outlines_are_scaled_and_y_down() {
    let s = shaper();
    // Carlito "A" (glyph 3): bounds 8,0 to 1178,1314, two contours.
    assert_eq!(
        bounds(&s.outline(CARLITO, 3, CARLITO_UPEM)),
        (8.0, -1314.0, 1178.0, 0.0, 2)
    );
    let half = bounds(&s.outline(CARLITO, 3, CARLITO_UPEM / 2.0));
    assert_eq!(half, (4.0, -657.0, 589.0, 0.0, 2));
    // Noto k_ssa-deva (glyph 90): bounds 51,-85 to 731,632.
    assert_eq!(
        bounds(&s.outline(NOTO_SANS_DEVANAGARI, 90, NOTO_UPEM)),
        (51.0, -632.0, 731.0, 85.0, 2)
    );
    assert!(s.outline(CARLITO, 2, 16.0).is_empty()); // space
    assert!(s.outline(CARLITO, 999_999, 16.0).is_empty());
    assert!(s.outline(FontId(7), 3, 16.0).is_empty());
}

#[test]
fn shaper_is_shareable() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<TextShaper>();
}

/// Strings mixing scripts the fonts cover, scripts they do not, emoji,
/// joiners and stray combining marks.
fn mixed_text() -> impl Strategy<Value = String> {
    let piece = prop_oneof![
        "[a-zA-Z .,!?'-]{1,6}",
        "[\u{0900}-\u{097F}]{1,6}",
        "[क-ह]\u{094D}[क-ह]",
        "[\u{0300}-\u{036F}\u{093C}-\u{094D}\u{200C}\u{200D}\u{FE0F}]{1,3}",
        "[\u{1F300}-\u{1F6FF}\u{1F3FB}-\u{1F3FF}\u{200D}]{1,4}",
        "[\u{0600}-\u{06FF}\u{0E00}-\u{0E7F}\u{4E00}-\u{4E80}\u{AC00}-\u{AC80}]{1,4}",
        any::<char>().prop_map(String::from),
    ];
    prop::collection::vec(piece, 0..8).prop_map(|v| v.concat())
}

proptest! {
    #[test]
    fn clusters_cover_any_text(text in mixed_text(), size in 1.0f32..100.0) {
        let s = shaper().shape(&text, size);
        check_invariants(&text, &s);
        for b in shaper().line_breaks(&text) {
            prop_assert!(text.is_char_boundary(b));
        }
        for at in 0..=text.len() {
            let w = shaper().word_at(&text, at);
            prop_assert!(w.start <= w.end && w.end <= text.len());
            prop_assert!(text.is_char_boundary(w.start) && text.is_char_boundary(w.end));
        }
    }

    #[test]
    fn random_bytes_never_panic(data in prop::collection::vec(any::<u8>(), 0..2048)) {
        let mut store = FontStore::new();
        let _ = store.load(data);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// A damaged real font either fails to load or shapes and draws without
    /// panicking.
    #[test]
    fn damaged_fonts_never_panic(
        which in 0usize..2,
        damage in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..40),
    ) {
        let original: &[u8] = if which == 0 {
            include_bytes!("../../../assets/fonts/Carlito-Regular.ttf")
        } else {
            include_bytes!("../../../assets/fonts/NotoSansDevanagari-Regular.ttf")
        };
        let mut data = original.to_vec();
        for (at, byte) in damage {
            let i = at.index(data.len());
            data[i] = byte;
        }
        let mut store = FontStore::new();
        if store.load(data).is_ok() {
            let shaper = TextShaper::new(store);
            let s = shaper.shape("AV office क्ष र्म नमस्ते", 16.0);
            check_invariants_with(&shaper, "AV office क्ष र्म नमस्ते", &s);
            for g in &s.glyphs {
                let _ = shaper.outline(g.font, g.id, 16.0);
            }
        }
    }
}

fn check_invariants_with(shaper: &TextShaper, text: &str, s: &ShapedText) {
    let ends: Vec<usize> = std::iter::once(0)
        .chain(s.clusters.iter().map(|c| c.text.end))
        .collect();
    assert_eq!(ends, shaper.graphemes(text));
    assert_eq!(
        s.clusters.last().map_or(0, |c| c.glyphs.end),
        s.glyphs.len()
    );
}
