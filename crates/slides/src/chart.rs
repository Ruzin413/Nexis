//! Charts on slides, drawn by [`ed_chart`] in the slide's theme colours.

use std::sync::Arc;

use ed_chart::Theme;
use ed_model::doc::{Color as ModelColor, Emu, Opaque, ThemeColor};
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    ChartPart, Presentation, Shape, ShapeId, ShapeKind, SlideError, SlideId, Transform,
};
use ed_text::Shaper;

use crate::editor::{SlideEditor, View};
use crate::text::color;

const CHART_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// The markup of a frame with a chart. What the chart's part is called is
/// known when the file is written.
fn frame(name: &str, t: &Transform) -> String {
    format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"2\" name=\"{name}\"/>\
         <p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>\
         <p:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></p:xfrm>\
         <a:graphic><a:graphicData uri=\"{CHART_NS}\">\
         <c:chart xmlns:c=\"{CHART_NS}\" xmlns:r=\"{REL_NS}\" r:id=\"\"/>\
         </a:graphicData></a:graphic></p:graphicFrame>",
        t.x, t.y, t.width, t.height
    )
}

impl<S: Shaper> SlideEditor<S> {
    /// A new chart in the middle of the slide, or in the place of an empty
    /// content placeholder. `chart` is its XML and `data` the workbook with
    /// its numbers.
    pub fn insert_chart(&mut self, chart: &str, data: Vec<u8>) -> Result<ShapeId, SlideError> {
        let Some(slide) = self.deck.view.slide else {
            return Err(SlideError::NoSlide(SlideId(0)));
        };
        let size = self.deck.pres.size;
        let empty = self.empty_body();
        let place = empty.and_then(|id| self.deck.pres.shape_transform(slide, id));
        let place = place.unwrap_or_else(|| {
            let (w, h): (Emu, Emu) = (size.width * 2 / 3, size.height * 2 / 3);
            Transform::new((size.width - w) / 2, (size.height - h) / 2, w, h)
        });
        let place = Transform::new(place.x, place.y, place.width, place.height);
        let id = self.deck.pres.new_shape_id();
        let name = format!("Chart {}", id.0);
        let raw: Arc<str> = Arc::from(frame(&name, &place));
        let kind = ShapeKind::Opaque(Opaque {
            kind: "chart".into(),
            text: String::new(),
            raw: raw.clone(),
        });
        let mut shape = Shape::new(id, &name, kind);
        shape.transform = Some(place);
        shape.origin = Some(raw);
        shape.chart = Some(ChartPart(Arc::from(chart.as_bytes())));
        shape.chart_data = Some(ChartPart(data.into()));
        let mut index = self.deck.pres.slide(slide).map_or(0, |s| s.shapes.len());
        let mut ops = Vec::new();
        if let Some(old) = empty {
            ops.push(SlideOp::DeleteShape { slide, shape: old });
            index -= 1;
        }
        ops.push(SlideOp::InsertShape {
            slide,
            index,
            shape: Box::new(shape),
        });
        self.history.end_merge();
        self.edit("Insert chart", None, ops, move |_, v| View {
            shapes: vec![id],
            text: None,
            ..v.clone()
        })?;
        Ok(id)
    }

    /// The colours a chart gets on the current slide.
    pub fn chart_theme(&self) -> Theme {
        let slide = self.deck.view.slide.unwrap_or(SlideId(0));
        theme(&self.deck.pres, slide)
    }

    /// The chart that is selected, if it is the only thing.
    pub fn selected_chart(&self) -> Option<&Shape> {
        let [id] = self.deck.view.shapes[..] else {
            return None;
        };
        let slide = self.deck.pres.slide(self.deck.view.slide?)?;
        slide.find_shape(id).filter(|s| s.chart.is_some())
    }

    /// Gives a chart another look or other numbers. Changes with the same
    /// `merge` one after the other are one undo step.
    pub fn set_chart(
        &mut self,
        slide: SlideId,
        shape: ShapeId,
        chart: ChartPart,
        data: Option<ChartPart>,
        merge: Option<u64>,
    ) -> Result<(), SlideError> {
        let now = self
            .deck
            .pres
            .slide(slide)
            .and_then(|s| s.find_shape(shape));
        let now = now.ok_or(SlideError::NoShape(slide, shape))?;
        if now.chart.as_ref() == Some(&chart) && now.chart_data == data {
            return Ok(());
        }
        let op = SlideOp::SetChart {
            slide,
            shape,
            chart: Some(chart),
            data,
        };
        self.edit("Change chart", merge, vec![op], |_, v| v.clone())
    }
}

pub(crate) fn theme(pres: &Presentation, slide: SlideId) -> Theme {
    let c = |c: ThemeColor| {
        let c = ModelColor::Theme {
            color: c,
            tint: None,
            shade: None,
        };
        color(pres.rgb(slide, &c))
    };
    use ThemeColor as T;
    // Charts name their colours text and background, as the slide maps them.
    Theme {
        dark1: c(T::Text1),
        light1: c(T::Background1),
        dark2: c(T::Text2),
        light2: c(T::Background2),
        accents: [
            T::Accent1,
            T::Accent2,
            T::Accent3,
            T::Accent4,
            T::Accent5,
            T::Accent6,
        ]
        .map(c),
        link: c(T::Hyperlink),
        followed_link: c(T::FollowedHyperlink),
    }
}
