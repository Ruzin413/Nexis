//! Charts in the text: a new one, and other looks or numbers for one.

use std::sync::Arc;

use ed_model::doc::{BOOK_TYPE, CHART_TYPE, Image, Inline, Media, workbook_key};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::DocEditor;
use super::edit::Plan;
use super::objects_edit::{covering, units};

/// The size Word gives a new chart, in EMU.
const SIZE: (i64, i64) = (5_486_400, 3_200_400);

/// The parts of a chart in [`ed_model::doc::Doc::media`].
fn parts(key: &str, chart: &str, book: Option<Vec<u8>>) -> Vec<DocOp> {
    let part = |key: String, kind: &str, bytes: &[u8]| DocOp::SetMedia {
        key,
        media: Some(Media {
            content_type: kind.into(),
            bytes: Arc::from(bytes),
        }),
    };
    let mut ops = vec![part(key.into(), CHART_TYPE, chart.as_bytes())];
    if let Some(book) = book {
        ops.push(part(workbook_key(key), BOOK_TYPE, &book));
    }
    ops
}

/// The XML of a chart and its workbook.
pub type ChartParts<'a> = (&'a Arc<[u8]>, Option<&'a Arc<[u8]>>);

impl<S: Shaper> DocEditor<S> {
    /// The colours of the document's theme for charts.
    pub fn chart_theme(&self) -> ed_chart::Theme {
        self.core.chart_theme()
    }

    /// Puts a chart into the line at the caret: its XML, and the workbook
    /// with its numbers.
    pub fn insert_chart(&mut self, chart: &str, book: Vec<u8>) -> bool {
        self.insert_chart_of(chart, book, SIZE.1)
    }

    /// The same with a height of its own, in EMU.
    pub fn insert_chart_of(&mut self, chart: &str, book: Vec<u8>, height: i64) -> bool {
        let key = self.core.doc.new_media_key("chart.xml", 0);
        let room = units(self.core.sheet(0).column).max(1);
        let width = SIZE.0.min(room);
        let image = Image {
            media: key.clone(),
            width,
            height: (height as f64 * width as f64 / SIZE.0 as f64) as i64,
            ..Image::default()
        };
        let ops = parts(&key, chart, Some(book));
        self.insert_objects("Insert chart", vec![Inline::Image(image)], ops) == 1
    }

    /// The XML of the selected chart, and its workbook if it has one that
    /// can be opened.
    pub fn selected_chart(&self) -> Option<ChartParts<'_>> {
        let Inline::Image(i) = self.selected_object()? else {
            return None;
        };
        let media = &self.core.doc.media;
        let chart = media.get(&i.media).filter(|m| m.is_chart())?;
        let book = media.get(&workbook_key(&i.media));
        Some((&chart.bytes, book.map(|b| &b.bytes)))
    }

    /// Gives the selected chart another look, or other numbers with their
    /// workbook. Changes with the same `merge` one after the other are one
    /// undo step.
    pub fn set_chart(&mut self, chart: &str, book: Option<Vec<u8>>, merge: Option<u64>) -> bool {
        let Some((old, had)) = self.selected_chart() else {
            return false;
        };
        let same = book.is_none() || book.as_deref() == had.map(|b| &b[..]);
        if &old[..] == chart.as_bytes() && same {
            return false;
        }
        let book = book.or(had.map(|b| b.to_vec()));
        let Some(at) = self.core.chosen_object() else {
            return false;
        };
        let Some(Inline::Image(image)) = self.selected_object().cloned() else {
            return false;
        };
        // A copy of the chart keeps its own numbers. Only what this row of
        // changes made itself is written over.
        let own = &self.core.objects.own_chart;
        let own = own
            .as_ref()
            .filter(|o| Some(o.0) == merge && o.1 == image.media);
        let (key, new) = match own {
            Some(o) => (o.1.clone(), false),
            None => (self.core.doc.new_media_key("chart.xml", 0), true),
        };
        let mut ops = parts(&key, chart, book);
        if new {
            let media = key.clone();
            let image = Inline::Image(Image { media, ..image });
            match self.core.doc.replace_object(at, image) {
                Ok(more) => ops.extend(more),
                Err(_) => return false,
            }
        }
        let done = (self.run("Change chart", merge, Plan::new(ops, covering(at)))).is_ok();
        self.core.objects.own_chart = merge.filter(|_| done).map(|m| (m, key));
        done
    }
}

#[cfg(test)]
mod tests {
    use ed_text::FakeShaper;

    use super::*;

    fn image(e: &DocEditor<impl Shaper>) -> Image {
        match e.selected_object() {
            Some(Inline::Image(i)) => i.clone(),
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn a_chart_stays_upright() {
        let mut e = DocEditor::new(FakeShaper, ed_docx::blank());
        assert!(e.insert_chart("<one/>", b"PK1".to_vec()));
        assert!(!e.turn_object(90) && !e.flip_object(true));
        assert_eq!((image(&e).rotation, image(&e).flip), (0, [false; 2]));
    }

    #[test]
    fn a_chart_has_its_numbers_and_changes_in_one_step() {
        let mut e = DocEditor::new(FakeShaper, ed_docx::blank());
        assert!(e.insert_chart("<one/>", b"PK1".to_vec()));
        let first = image(&e);
        // As wide as the text at most, and as high as Word has it to that.
        let ratio = first.width as f64 / first.height as f64;
        assert!((ratio - 12.0 / 7.0).abs() < 0.001, "{ratio}");
        let (chart, book) = e.selected_chart().unwrap();
        assert_eq!(
            (&chart[..], &book.unwrap()[..]),
            (&b"<one/>"[..], &b"PK1"[..])
        );

        assert!(!e.set_chart("<one/>", None, None));
        assert!(e.set_chart("<two/>", Some(b"PK2".to_vec()), Some(9)));
        let second = image(&e);
        assert_ne!(second.media, first.media);
        assert!(e.set_chart("<three/>", Some(b"PK3".to_vec()), Some(9)));
        assert_eq!(image(&e).media, second.media);
        let (chart, book) = e.selected_chart().unwrap();
        assert_eq!(
            (&chart[..], &book.unwrap()[..]),
            (&b"<three/>"[..], &b"PK3"[..])
        );

        assert!(e.undo());
        let (chart, book) = e.selected_chart().unwrap();
        assert_eq!(
            (&chart[..], &book.unwrap()[..]),
            (&b"<one/>"[..], &b"PK1"[..])
        );
        assert!(e.undo());
        assert!(e.selected_chart().is_none());
        assert!(e.doc().media.is_empty());
    }
}
