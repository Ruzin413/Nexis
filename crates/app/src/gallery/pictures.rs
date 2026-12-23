//! Small pictures of slides, drawn away from the window's thread when
//! somebody looks at them.

use std::sync::Arc;

use ed_model::slides::Presentation;
use ed_slides::Renderer;
use gpui::RenderImage;

use crate::options::GlyphMode;
use crate::paint::Painter;

/// Slide `at`, `across` pixels wide.
pub fn draw(pres: &Presentation, at: usize, across: usize) -> Option<Arc<RenderImage>> {
    let id = *pres.slide_ids().get(at)?;
    let shaper = crate::shaper();
    let mut renderer = Renderer::new(crate::shaper());
    let scene = renderer.scene(pres, id)?;
    let scale = across as f32 / scene.width.max(1.0);
    let down = (scene.height * scale).ceil().max(1.0) as usize;
    let white = ed_render::Color(0xFFFF_FFFF);
    let with = (&shaper, Some(&pres.media));
    Painter::new(GlyphMode::Atlas).still(&scene.items, scale, (across, down), white, with)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_slides::template::ours;

    #[test]
    fn every_template_has_a_picture() {
        for o in ours::all() {
            let pres = ed_slides::template::make(&o.recipe).unwrap().pres;
            let image = draw(&pres, 0, 240).unwrap_or_else(|| panic!("{}", o.id));
            let size = image.size(0);
            assert_eq!(size.width.0, 240, "{}", o.id);
            assert!((130..=175).contains(&size.height.0), "{}: {size:?}", o.id);
            // More than one color.
            let bytes = image.as_bytes(0).unwrap();
            let first = &bytes.as_chunks::<4>().0[0];
            assert!(
                bytes.as_chunks::<4>().0.iter().any(|p| p != first),
                "{}",
                o.id
            );
        }
        assert!(draw(&Presentation::default(), 0, 100).is_none());
    }

    /// How long the pictures of the gallery take:
    /// `cargo test --release -p ed-app gallery -- --ignored --nocapture`.
    #[test]
    #[ignore = "measures"]
    fn speed_of_the_gallery() {
        let begun = std::time::Instant::now();
        let all = ours::all();
        println!("reading {} recipes: {:?}", all.len(), begun.elapsed());
        for o in all {
            let begun = std::time::Instant::now();
            let pres = ed_slides::template::make(&o.recipe).unwrap().pres;
            let made = begun.elapsed();
            draw(&pres, 0, 464).unwrap();
            println!(
                "{}: made in {made:?}, with picture {:?}",
                o.id,
                begun.elapsed()
            );
        }
    }
}
