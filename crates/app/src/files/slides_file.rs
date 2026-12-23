//! A presentation's link to its .pptx file: where it lives and the package
//! it was read from, which every save patches so that animations, notes,
//! charts and everything else the model does not edit stay as they were.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ed_model::slides::Presentation;
use ed_pptx::PptxFile;
use ed_slides::SlideEditor;
use ed_text::Shaper;

use super::disk::{Io, Stamp};
use super::instructions::Instructions;
use super::link::{Check, Link, SaveError};

pub struct SlidesFile {
    link: Link,
    /// The package the presentation was read from, or the blank template
    /// a new one starts from.
    base: Option<Arc<PptxFile>>,
    pub instructions: Instructions,
}

/// What is needed to encode the presentation away from the window.
pub struct Snapshot {
    pub pres: Presentation,
    base: Option<Arc<PptxFile>>,
    pub instructions: Instructions,
}

impl Snapshot {
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let r = match &self.base {
            Some(base) => base.save(&self.pres),
            None => ed_pptx::save_new(&self.pres),
        };
        self.instructions.put(r.map_err(|e| e.to_string())?)
    }
}

/// Reads a .pptx file. Errors are written for the user.
pub fn read_pptx(bytes: &[u8]) -> Result<(Presentation, SlidesFile), String> {
    let (pres, file) = ed_pptx::open(bytes)
        .map_err(|e| format!("This is not a PowerPoint presentation that Nexis can read ({e})."))?;
    crate::fonts::of_presentation(&file);
    Ok((
        pres,
        SlidesFile {
            link: Link::default(),
            base: Some(Arc::new(file)),
            instructions: Instructions::read(bytes),
        },
    ))
}

/// A new presentation: one title slide from the built-in template.
pub fn blank() -> (Presentation, SlidesFile) {
    match ed_pptx::blank() {
        Ok((pres, file)) => (
            pres,
            SlidesFile {
                link: Link::default(),
                base: Some(Arc::new(file)),
                instructions: Instructions::default(),
            },
        ),
        Err(_) => (Presentation::default(), SlidesFile::new()),
    }
}

/// Each slide's text in order, for checking a saved file.
fn slide_texts(pres: &Presentation) -> Vec<String> {
    pres.slide_ids()
        .iter()
        .filter_map(|id| pres.slide(*id))
        .map(|s| {
            s.shapes
                .iter()
                .filter_map(|x| x.text().map(|t| t.to_plain()))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .collect()
}

impl SlidesFile {
    /// A presentation made from nothing, saved as a new package.
    pub fn new() -> SlidesFile {
        SlidesFile {
            link: Link::default(),
            base: None,
            instructions: Instructions::default(),
        }
    }

    /// A new presentation that came with this package.
    pub fn made(base: PptxFile) -> SlidesFile {
        SlidesFile {
            link: Link::default(),
            base: Some(Arc::new(base)),
            instructions: Instructions::default(),
        }
    }

    /// A presentation read from `path`, whose bytes were `stamp` on disk.
    pub fn opened(mut self, path: PathBuf, stamp: Option<Stamp>) -> SlidesFile {
        self.link = Link::opened(path, stamp);
        self
    }

    pub fn path(&self) -> Option<&Path> {
        self.link.path()
    }

    pub fn stamp(&self) -> Option<Stamp> {
        self.link.stamp()
    }

    /// The file name, or `untitled` for a presentation never saved.
    pub fn name(&self, untitled: &str) -> String {
        self.link.name(untitled)
    }

    /// The package saves start from.
    pub fn base(&self) -> Option<Arc<PptxFile>> {
        self.base.clone()
    }

    /// The same package with parts that slides taken elsewhere need.
    pub fn set_base(&mut self, base: Arc<PptxFile>) {
        self.base = Some(base);
    }

    pub fn snapshot(&self, pres: &Presentation) -> Snapshot {
        Snapshot {
            pres: pres.clone(),
            base: self.base.clone(),
            instructions: self.instructions.clone(),
        }
    }

    #[cfg(test)]
    pub fn unchanged_on_disk(&self) -> bool {
        self.link.unchanged_on_disk()
    }

    /// Saves the presentation to `path`, marks it saved and makes `path`
    /// its file. On error nothing changed, on disk or here, except as
    /// [`SaveError::Verify`] says.
    pub fn save<S: Shaper>(
        &mut self,
        editor: &mut SlideEditor<S>,
        path: &Path,
        check: Check,
        io: &mut dyn Io,
    ) -> Result<(), SaveError> {
        let bytes = self
            .snapshot(editor.presentation())
            .encode()
            .map_err(SaveError::Encode)?;
        self.link.write(&bytes, path, check, io)?;
        // Later saves still patch the package first read.
        let (back, _) = ed_pptx::open(&bytes).map_err(|e| SaveError::Verify(e.to_string()))?;
        if slide_texts(&back) != slide_texts(editor.presentation()) {
            return Err(SaveError::Verify("the text read back differs".into()));
        }
        editor.mark_saved();
        Ok(())
    }
}

impl Default for SlidesFile {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;

    use ed_model::doc::{CharProp, Color, RichText};
    use ed_model::slide_ops::SlideOp;
    use ed_model::slides::{
        Fill, Geometry, Shape, ShapeKind, SlideId, SlideParaProp, TextLoc, Transform,
    };
    use ed_text::FakeShaper;

    use super::*;
    use crate::files::disk::{self, RealIo};
    use crate::files::link::Check;
    use crate::files::testdir::TestDir;

    const PPTX: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../pptx/tests/data/powerpoint.pptx"
    );

    fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
        let package = ed_opc::Package::open(bytes).unwrap();
        package
            .part_names()
            .into_iter()
            .map(|n| (n.to_string(), package.part(n).unwrap().to_vec()))
            .collect()
    }

    fn open_path(path: &Path) -> (SlideEditor<FakeShaper>, SlidesFile) {
        let (pres, link) = read_pptx(&fs::read(path).unwrap()).unwrap();
        (
            SlideEditor::new(FakeShaper, pres),
            link.opened(path.to_path_buf(), disk::stamp(path).unwrap()),
        )
    }

    fn copy(dir: &TestDir) -> PathBuf {
        let path = dir.path().join("नेपाली talk.pptx");
        fs::copy(PPTX, &path).unwrap();
        path
    }

    fn slide(e: &SlideEditor<FakeShaper>, i: usize) -> SlideId {
        e.presentation().slide_ids()[i]
    }

    fn keep() -> impl FnOnce(&Presentation, &ed_slides::View) -> ed_slides::View {
        |_, v| v.clone()
    }

    /// Edits on slides 2 and 3: typing, bold, a paragraph level, moving a
    /// shape, a fill and a new shape.
    fn edit_shapes(e: &mut SlideEditor<FakeShaper>) {
        let s2 = slide(e, 1);
        let shapes: Vec<_> = e.presentation().slide(s2).unwrap().shapes.clone();
        let (title, body) = (shapes[0].id, shapes[1].id);
        let t = TextLoc::shape(s2, title);
        let b = TextLoc::shape(s2, body);
        e.edit(
            "Typing",
            None,
            vec![SlideOp::InsertText {
                at: t.at(0, 0),
                text: RichText::plain("Edited ", Default::default()),
            }],
            keep(),
        )
        .unwrap();
        e.edit(
            "Bold",
            None,
            vec![SlideOp::FormatText {
                at: b.at(0, 0),
                len: 5,
                props: vec![CharProp::Bold(Some(true))],
            }],
            keep(),
        )
        .unwrap();
        e.edit(
            "Level",
            None,
            vec![SlideOp::FormatParagraph {
                loc: b,
                para: 2,
                props: vec![SlideParaProp::Level(Some(1))],
            }],
            keep(),
        )
        .unwrap();
        e.edit(
            "Move",
            None,
            vec![SlideOp::SetTransform {
                slide: s2,
                shape: body,
                transform: Some(Transform::new(914_400, 1_828_800, 6_096_000, 3_048_000)),
            }],
            keep(),
        )
        .unwrap();
        let s3 = slide(e, 2);
        let rect = e.presentation().slide(s3).unwrap().shapes[0].id;
        e.edit(
            "Fill",
            None,
            vec![SlideOp::SetFill {
                slide: s3,
                shape: rect,
                fill: Some(Fill::Solid(Color::Rgb(0x00B050))),
            }],
            keep(),
        )
        .unwrap();
        let id = ShapeId(9_000_001);
        let mut star = Shape::geometry(
            id,
            Transform::new(6_096_000, 3_429_000, 1_524_000, 1_524_000),
            Geometry::Ellipse,
        );
        star.fill = Some(Fill::Solid(Color::Rgb(0xFFC000)));
        e.edit(
            "Insert shape",
            None,
            vec![SlideOp::InsertShape {
                slide: s3,
                index: 4,
                shape: Box::new(star),
            }],
            keep(),
        )
        .unwrap();
    }

    use ed_model::slides::ShapeId;

    #[test]
    fn edits_change_only_their_slides_and_read_back() {
        let dir = TestDir::new("slides-edits");
        let path = copy(&dir);
        let before = parts(&fs::read(&path).unwrap());
        let (mut e, mut link) = open_path(&path);
        edit_shapes(&mut e);
        assert!(e.is_modified());
        let edited = e.presentation().clone();
        link.save(&mut e, &path, Check::IfUnchanged, &mut RealIo)
            .unwrap();
        assert!(!e.is_modified());
        if let Some(out) = std::env::var_os("NEXIS_PPTX_SAMPLES") {
            fs::copy(&path, Path::new(&out).join("shapes-by-nexis.pptx")).unwrap();
        }
        let after = parts(&fs::read(&path).unwrap());
        let may_change = ["/ppt/slides/slide2.xml", "/ppt/slides/slide3.xml"];
        for (name, bytes) in &before {
            if !may_change.contains(&name.as_str()) {
                assert_eq!(Some(bytes), after.get(name), "{name} changed");
            }
        }
        assert_eq!(
            before.keys().collect::<Vec<_>>(),
            after.keys().collect::<Vec<_>>()
        );
        for name in may_change {
            assert_ne!(before[name], after[name], "{name} kept its bytes");
        }
        let (back, _) = open_path(&path);
        let p = back.presentation();
        assert_eq!(slide_texts(p), slide_texts(&edited));
        let s2 = p.slide_ids()[1];
        let shapes = &p.slide(s2).unwrap().shapes;
        assert!(
            shapes[0]
                .text()
                .unwrap()
                .to_plain()
                .starts_with("Edited Bullets")
        );
        let b = TextLoc::shape(s2, shapes[1].id);
        assert!(p.char_format(b.at(0, 0)).unwrap().bold);
        assert!(!p.char_format(b.at(0, 6)).unwrap().bold);
        assert_eq!(p.para_format(b, 2).unwrap().level, 1);
        assert_eq!(
            shapes[1].transform,
            Some(Transform::new(914_400, 1_828_800, 6_096_000, 3_048_000))
        );
        let s3 = p.slide_ids()[2];
        let shapes = &p.slide(s3).unwrap().shapes;
        assert_eq!(
            p.shape_fill(s3, shapes[0].id),
            ed_model::slides::Paint::Solid(0x00B050)
        );
        assert_eq!(shapes.len(), 5);
        assert!(matches!(
            &shapes[4].kind,
            ShapeKind::Auto(a) if a.geometry == Geometry::Ellipse
        ));
    }

    #[test]
    fn slide_changes_keep_the_rest_of_the_package() {
        let dir = TestDir::new("slides-order");
        let path = copy(&dir);
        let before = parts(&fs::read(&path).unwrap());
        let (mut e, mut link) = open_path(&path);
        let titles = |p: &Presentation| -> Vec<String> {
            p.slide_ids()
                .iter()
                .map(|s| p.slide(*s).unwrap().title().unwrap_or_default())
                .collect()
        };
        let layout = e.layouts()[1].0;
        // A new slide after the first, a copy of the third (now "Bullets"),
        // the last moved to the front, then slide 2 hidden.
        e.go_to(0);
        e.add_slide(layout).unwrap();
        e.go_to(2);
        e.duplicate_slide().unwrap();
        e.go_to(5);
        e.move_slide(0).unwrap();
        e.go_to(1);
        e.toggle_hidden().unwrap();
        assert_eq!(e.slide_count(), 6);
        let expect = titles(e.presentation());
        link.save(&mut e, &path, Check::IfUnchanged, &mut RealIo)
            .unwrap();
        let after = parts(&fs::read(&path).unwrap());
        for name in before.keys().filter(|n| {
            n.starts_with("/ppt/slideLayouts/")
                || n.starts_with("/ppt/slideMasters/")
                || n.starts_with("/ppt/theme/")
                || n.starts_with("/ppt/media/")
                || n.starts_with("/ppt/notes")
        }) {
            assert_eq!(before[name], after[name], "{name} changed");
        }
        let (back, _) = open_path(&path);
        assert_eq!(titles(back.presentation()), expect);
        assert_eq!(expect[0], "End");
        assert!(back.is_hidden(1));
        assert!(!back.is_hidden(0));
        // Undo after saving returns to the file as it was opened.
        for _ in 0..4 {
            assert!(e.undo());
        }
        assert!(e.is_modified());
        let (original, _) = read_pptx(&fs::read(PPTX).unwrap()).unwrap();
        assert_eq!(titles(e.presentation()), titles(&original));
    }

    #[test]
    fn a_new_presentation_saves_and_reopens() {
        let dir = TestDir::new("slides-new");
        let path = dir.path().join("new.pptx");
        let (pres, mut link) = blank();
        let mut e = SlideEditor::new(FakeShaper, pres);
        let layout = e.layouts()[1].0;
        e.add_slide(layout).unwrap();
        let s = slide(&e, 1);
        let title = e.presentation().slide(s).unwrap().shapes[0].id;
        e.edit(
            "Typing",
            None,
            vec![SlideOp::InsertText {
                at: TextLoc::shape(s, title).at(0, 0),
                text: RichText::plain("नयाँ स्लाइड", Default::default()),
            }],
            keep(),
        )
        .unwrap();
        link.save(&mut e, &path, Check::IfUnchanged, &mut RealIo)
            .unwrap();
        assert!(link.unchanged_on_disk());
        let (back, _) = open_path(&path);
        assert_eq!(back.slide_count(), 2);
        assert_eq!(
            back.presentation()
                .slide(back.presentation().slide_ids()[1])
                .unwrap()
                .title()
                .as_deref(),
            Some("नयाँ स्लाइड")
        );
    }

    #[test]
    fn a_presentation_made_with_the_editor_saves_and_reopens() {
        use ed_render::Rect;
        use ed_slides::NewShape;
        let dir = TestDir::new("slides-round-trip");
        let path = dir.path().join("made with editor.pptx");
        let (pres, mut link) = blank();
        let mut e = SlideEditor::new(FakeShaper, pres);
        let layout = e.layouts()[1].0;
        e.add_slide(layout).unwrap();
        assert_eq!(e.slide_count(), 2);
        let s = slide(&e, 1);
        // A text box typed with English and Devanagari.
        let tb = e
            .insert_shape(NewShape::TextBox, Rect::new(60.0, 40.0, 300.0, 80.0))
            .unwrap();
        e.type_text("Hello नमस्ते").unwrap();
        e.end_text();
        // An ellipse with text, moved ten pixels right and five up.
        let ellipse = e
            .insert_shape(NewShape::Ellipse, Rect::new(100.0, 100.0, 96.0, 48.0))
            .unwrap();
        e.edit_text_at(TextLoc::shape(s, ellipse).at(0, 0));
        e.type_text("Label नेपाली").unwrap();
        e.end_text();
        e.select_shapes(vec![ellipse]);
        e.move_shapes(95_250, -47_625, false).unwrap();
        // The text box also rotated a quarter turn and nudged right.
        let tb_transform = Transform {
            x: 762_000,
            y: 381_000,
            width: 2_857_500,
            height: 762_000,
            rotation: 2_700_000,
            flip_h: false,
            flip_v: false,
        };
        e.select_shapes(vec![tb]);
        // A new text box is as high as its text; this one keeps its height.
        let fixed = ed_slides::select_format::ShapeChange::Autofit(ed_model::slides::Autofit::None);
        e.change_shape("fit", &fixed).unwrap();
        e.set_transform(tb, tb_transform, "Rotate").unwrap();
        let ellipse_transform = Transform::new(1_047_750, 904_875, 914_400, 457_200);
        assert_eq!(e.transform_of(ellipse), Some(ellipse_transform));
        assert_eq!(e.transform_of(tb), Some(tb_transform));
        let expected_texts = slide_texts(e.presentation());
        link.save(&mut e, &path, Check::IfUnchanged, &mut RealIo)
            .unwrap();
        if let Some(out) = std::env::var_os("NEXIS_PPTX_SAMPLES") {
            fs::copy(&path, Path::new(&out).join("made-with-editor.pptx")).unwrap();
        }
        assert!(!e.is_modified());
        let (back, _) = open_path(&path);
        let p = back.presentation();
        assert_eq!(p.slide_ids().len(), 2);
        assert_eq!(slide_texts(p), expected_texts);
        let bs = p.slide_ids()[1];
        let shapes = &p.slide(bs).unwrap().shapes;
        let n = shapes.len();
        assert!(n >= 2);
        assert_eq!(shapes[n - 2].text().unwrap().to_plain(), "Hello नमस्ते");
        assert_eq!(shapes[n - 2].transform, Some(tb_transform));
        assert_eq!(shapes[n - 1].text().unwrap().to_plain(), "Label नेपाली");
        assert_eq!(shapes[n - 1].transform, Some(ellipse_transform));
    }

    #[test]
    fn recovery_copies_read_back_as_presentations() {
        let (pres, link) = read_pptx(&fs::read(PPTX).unwrap()).unwrap();
        let mut e = SlideEditor::new(FakeShaper, pres);
        edit_shapes(&mut e);
        let bytes = link.snapshot(e.presentation()).encode().unwrap();
        let (back, _) = read_pptx(&bytes).unwrap();
        assert_eq!(slide_texts(&back), slide_texts(e.presentation()));
    }

    #[test]
    fn junk_is_refused_in_plain_words() {
        let e = read_pptx(b"not a zip").err().unwrap();
        assert!(
            e.starts_with("This is not a PowerPoint presentation"),
            "{e}"
        );
    }
}
