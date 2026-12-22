//! Measures the view for `--pdf-times`: the first page, then frames while
//! scrolling through the file.

use std::time::Instant;

use gpui::Context;

use super::PdfView;

/// Frames to scroll for.
const FRAMES: usize = 600;

pub struct Times {
    start: Instant,
    shown: bool,
    /// When each frame was painted.
    frames: Vec<Instant>,
    drawn: usize,
    /// Frames in which part of a page was not drawn yet.
    waited_for_page: usize,
}

impl Times {
    pub fn new() -> Self {
        Times {
            start: Instant::now(),
            shown: false,
            frames: Vec::new(),
            drawn: 0,
            waited_for_page: 0,
        }
    }

    fn ms(&self) -> f64 {
        self.start.elapsed().as_secs_f64() * 1e3
    }

    pub fn opened(&mut self) {
        println!("pdf: file read {:.0} ms after the window", self.ms());
        self.start = Instant::now();
        self.shown = false;
    }

    pub fn drawn(&mut self) {
        self.drawn += 1;
    }
}

impl PdfView {
    /// Counts a painted frame while measuring. Returns whether another one
    /// is wanted.
    pub(super) fn count_frame(&mut self, cx: &mut Context<Self>) -> bool {
        let page = self.current_page();
        let (Some(times), Some(open)) = (&mut self.times, &mut self.open) else {
            return false;
        };
        let height = f64::from(self.area.size.height.as_f32());
        let all_there = open.settle.is_none() && {
            // Nothing left to draw in the view itself.
            let job = open.next_job(&self.area, self.dense);
            job.is_none_or(|job| {
                job.thumb
                    || open.column.top(job.key.page, open.zoom) >= open.y + height
                    || !open
                        .column
                        .visible(open.y, open.y + height, open.zoom)
                        .contains(&job.key.page)
            })
        };
        if !times.shown {
            if all_there {
                times.shown = true;
                println!("pdf: first pages shown after {:.0} ms", times.ms());
            }
            return true;
        }
        times.frames.push(Instant::now());
        times.waited_for_page += usize::from(!all_there);
        if times.frames.len() < FRAMES {
            // A brisk hand on the wheel: a screen in about 20 frames.
            let y = open.y + height / 20.0;
            open.y = if y > open.max_y(&self.area) { 0.0 } else { y };
            return true;
        }
        let mut gaps: Vec<f64> = times
            .frames
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).as_secs_f64() * 1e3)
            .collect();
        gaps.sort_by(f64::total_cmp);
        let at = |part: f64| gaps[((gaps.len() - 1) as f64 * part) as usize];
        println!(
            "pdf: {} frames to page {}: median {:.1} ms, p95 {:.1} ms, max {:.1} ms; {} parts drawn, \
             {} frames before a page was sharp; {} MB of pages kept",
            times.frames.len(),
            page + 1,
            at(0.5),
            at(0.95),
            at(1.0),
            times.drawn,
            times.waited_for_page,
            open.pages.bytes() >> 20,
        );
        self.times = None;
        cx.quit();
        false
    }
}
