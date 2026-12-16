//! Command line options.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlyphMode {
    /// Outlines filled by GPUI's path renderer.
    Path,
    /// Coverage masks rasterised by us, painted as images.
    Image,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub stress: bool,
    pub glyphs: GlyphMode,
    pub timing: bool,
    /// Paint this many frames, scrolling each one, then print a summary and quit.
    pub bench: Option<u32>,
    /// Paint a fixed display list instead of an editable document.
    pub fixed: bool,
    pub font_size: f32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            stress: false,
            glyphs: GlyphMode::Path,
            timing: false,
            bench: None,
            fixed: false,
            font_size: 18.0,
        }
    }
}

pub const USAGE: &str = "\
usage: ed-app [--stress] [--glyphs=path|image] [--timing] [--bench[=FRAMES]] [--fixed] [--size=PX]
  --stress          open 10,000 generated paragraphs of English and Devanagari
  --glyphs=MODE     paint glyphs as GPU paths (path) or as images we rasterise (image)
  --timing          print display-list and paint times for every frame
  --bench[=FRAMES]  paint FRAMES frames (default 300) scrolling down, print a summary, quit
  --fixed           paint a fixed display list instead of the editor
  --size=PX         font size in logical pixels (default 18)";

pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Result<Options, String> {
    let mut o = Options::default();
    for arg in args {
        let (name, value) = match arg.split_once('=') {
            Some((n, v)) => (n, Some(v)),
            None => (arg.as_str(), None),
        };
        match (name, value) {
            ("--stress", None) => o.stress = true,
            ("--timing", None) => o.timing = true,
            ("--fixed", None) => o.fixed = true,
            ("--glyphs", Some("path")) => o.glyphs = GlyphMode::Path,
            ("--glyphs", Some("image")) => o.glyphs = GlyphMode::Image,
            ("--bench", None) => o.bench = Some(300),
            ("--bench", Some(n)) => {
                let n: u32 = n.parse().map_err(|_| format!("bad frame count: {arg}"))?;
                o.bench = Some(n.max(1));
            }
            ("--size", Some(v)) => {
                let s: f32 = v.parse().map_err(|_| format!("bad size: {arg}"))?;
                if !(4.0..=200.0).contains(&s) {
                    return Err(format!("size out of range 4..200: {arg}"));
                }
                o.font_size = s;
            }
            _ => return Err(format!("unknown option: {arg}")),
        }
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<Options, String> {
        parse(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn defaults() {
        let o = p(&[]).unwrap();
        assert_eq!(o, Options::default());
        assert_eq!(o.glyphs, GlyphMode::Path);
        assert!(!o.stress && !o.timing && o.bench.is_none());
    }

    #[test]
    fn all_options() {
        let o = p(&[
            "--stress",
            "--glyphs=image",
            "--timing",
            "--bench=50",
            "--size=24",
        ])
        .unwrap();
        assert!(o.stress && o.timing);
        assert_eq!(o.glyphs, GlyphMode::Image);
        assert_eq!(o.bench, Some(50));
        assert_eq!(o.font_size, 24.0);
        assert_eq!(p(&["--glyphs=path"]).unwrap().glyphs, GlyphMode::Path);
        assert_eq!(p(&["--bench"]).unwrap().bench, Some(300));
    }

    #[test]
    fn rejects_bad_input() {
        assert!(p(&["--glyphs=svg"]).is_err());
        assert!(p(&["--glyphs"]).is_err());
        assert!(p(&["--stress=1"]).is_err());
        assert!(p(&["--bench=x"]).is_err());
        assert!(p(&["--size=0"]).is_err());
        assert!(p(&["stress"]).is_err());
    }
}
