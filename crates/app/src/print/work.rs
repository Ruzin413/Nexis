//! The thread that draws the pages for the preview and for the printer. The
//! pages stay on it, for they hold fonts and layouts that cannot move.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use ed_print::Settings;
use gpui::RenderImage;

use super::layout::Side;
use super::source::{Pages, Source};
use crate::canvas::Area;

/// Rows drawn at a time for a printer: at 600 dots to an inch 5 MB.
const BAND: u32 = 256;

/// Sizes of the pages in points.
type Sizes = Result<Vec<(f32, f32)>, String>;

enum Ask {
    Load(Source, Sender<Sizes>),
    /// A side, `width` device pixels wide.
    Show(Side, u32, Sender<Option<Arc<RenderImage>>>),
    Print(
        Vec<Side>,
        Settings,
        u32,
        Arc<Watch>,
        Sender<Result<(), String>>,
    ),
}

/// Seen by the window while a job is drawn.
#[derive(Default)]
pub struct Watch {
    pub cancel: AtomicBool,
    /// Sides that were handed over.
    pub done: AtomicUsize,
}

/// Ends with the last of its clones.
#[derive(Clone)]
pub struct Worker(Sender<Ask>);

impl Worker {
    pub fn start() -> Worker {
        let (ask, asks) = channel();
        let thread = std::thread::Builder::new().name("print".into());
        // Without a thread every question gets no answer, which is told.
        let _ = thread.spawn(move || work(asks));
        Worker(ask)
    }

    pub fn load(&self, source: Source) -> Receiver<Sizes> {
        let (answer, back) = channel();
        let _ = self.0.send(Ask::Load(source, answer));
        back
    }

    pub fn show(&self, side: Side, width: u32) -> Receiver<Option<Arc<RenderImage>>> {
        let (answer, back) = channel();
        let _ = self.0.send(Ask::Show(side, width, answer));
        back
    }

    /// `times`: whole copies made here, for a printer that makes none.
    pub fn print(
        &self,
        sides: Vec<Side>,
        settings: Settings,
        times: u32,
        watch: Arc<Watch>,
    ) -> Receiver<Result<(), String>> {
        let (answer, back) = channel();
        let ask = Ask::Print(sides, settings, times, watch, answer);
        let _ = self.0.send(ask);
        back
    }
}

fn work(asks: Receiver<Ask>) {
    let mut pages: Option<Pages> = None;
    while let Ok(ask) = asks.recv() {
        match ask {
            Ask::Load(source, answer) => {
                pages = None;
                let made = Pages::new(source);
                let _ = answer.send(made.map(|p| {
                    let sizes = p.sizes().to_vec();
                    pages = Some(p);
                    sizes
                }));
            }
            Ask::Show(side, width, answer) => {
                let image = pages.as_mut().and_then(|p| preview(p, &side, width));
                let _ = answer.send(image);
            }
            Ask::Print(sides, settings, times, watch, answer) => {
                let done = match pages.as_mut() {
                    Some(p) => print(p, &sides, &settings, times, &watch),
                    None => Err("There is nothing to print.".into()),
                };
                let _ = answer.send(done);
            }
        }
    }
}

fn preview(pages: &mut Pages, side: &Side, width: u32) -> Option<Arc<RenderImage>> {
    let (w, h) = lying(side);
    let scale = width as f32 / w.max(1.0);
    let area = Area {
        left: 0,
        top: 0,
        width: width.clamp(1, 4096) as usize,
        height: ((h * scale).round() as usize).clamp(1, 8192),
    };
    pages.draw(side, (scale, scale), area).image()
}

/// Width and height of the paper as it lies, in points.
pub fn lying(side: &Side) -> (f32, f32) {
    let sheet = &side.sheet;
    match sheet.landscape {
        true => (sheet.height, sheet.width),
        false => (sheet.width, sheet.height),
    }
}

/// The pixels of a band as a printer takes them; `None` when all is white.
fn for_printer(pixels: &[[u8; 4]], gray: bool) -> Option<Vec<u8>> {
    if pixels.iter().all(|p| p[..3] == [255; 3]) {
        return None;
    }
    let mut out = Vec::with_capacity(pixels.len() * 4);
    for &[r, g, b, _] in pixels {
        let [r, g, b] = match gray {
            true => {
                let y = (u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114 + 500) / 1000;
                [y as u8; 3]
            }
            false => [r, g, b],
        };
        out.extend_from_slice(&[b, g, r, 0]);
    }
    Some(out)
}

#[cfg(windows)]
fn print(
    pages: &mut Pages,
    sides: &[Side],
    settings: &Settings,
    times: u32,
    watch: &Watch,
) -> Result<(), String> {
    let first = sides.first().ok_or("There is nothing to print.")?;
    let mut run = || -> Result<(), ed_print::Error> {
        let mut job = ed_print::Job::start(settings, &first.sheet)?;
        for _ in 0..times.max(1) {
            for side in sides {
                let paper = job.start_page(&side.sheet)?;
                let scale = (paper.dpi.0 as f32 / 72.0, paper.dpi.1 as f32 / 72.0);
                let mut top = 0;
                while top < paper.height {
                    if watch.cancel.load(Ordering::Relaxed) {
                        return Err(ed_print::Error::Cancelled);
                    }
                    let rows = BAND.min(paper.height - top);
                    let area = Area {
                        left: 0,
                        top: top as i32,
                        width: paper.width as usize,
                        height: rows as usize,
                    };
                    let band = pages.draw(side, scale, area);
                    if let Some(bytes) = for_printer(&band.pixels, settings.gray) {
                        job.band(top, &bytes)?;
                    }
                    top += rows;
                }
                job.end_page()?;
                watch.done.fetch_add(1, Ordering::Relaxed);
            }
        }
        job.finish()
    };
    run().map_err(|e| e.to_string())
}

#[cfg(not(windows))]
fn print(
    pages: &mut Pages,
    sides: &[Side],
    settings: &Settings,
    times: u32,
    watch: &Watch,
) -> Result<(), String> {
    use ed_pdf::{PdfExport, Picture};
    use ed_render::{DisplayList, Item, Rect};

    const DOTS: f32 = 300.0;
    let first = sides.first().ok_or("There is nothing to print.")?;
    let mut pdf = PdfExport::new();
    for (i, side) in sides.iter().enumerate() {
        if watch.cancel.load(Ordering::Relaxed) {
            return Err(ed_print::Error::Cancelled.to_string());
        }
        let (w, h) = lying(side);
        let scale = DOTS / 72.0;
        let mut items = Vec::new();
        let (across, down) = ((w * scale) as u32, (h * scale) as u32);
        for top in (0..down).step_by(BAND as usize) {
            let rows = BAND.min(down - top);
            let area = Area {
                left: 0,
                top: top as i32,
                width: across as usize,
                height: rows as usize,
            };
            let mut bytes = match for_printer(
                &pages.draw(side, (scale, scale), area).pixels,
                settings.gray,
            ) {
                Some(bytes) => bytes,
                None => continue,
            };
            for p in bytes.as_chunks_mut::<4>().0 {
                p.swap(0, 2);
                p[3] = 255;
            }
            let media = format!("{i} {top}");
            if let Some(picture) = Picture::rgba(across, rows, &bytes) {
                pdf.add_picture(media.clone(), picture);
                let rect = Rect::new(0.0, top as f32 / scale, w, rows as f32 / scale);
                items.push(Item::Image { rect, media });
            }
        }
        pdf.add_page(w, h, 1.0, &DisplayList { items }, &[])
            .map_err(|e| e.to_string())?;
        watch.done.fetch_add(1, Ordering::Relaxed);
    }
    let bytes = pdf.finish().map_err(|e| e.to_string())?;
    let file = std::env::temp_dir().join(format!("nexis-print-{}.pdf", std::process::id()));
    std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
    let settings = Settings {
        copies: settings.copies * times.max(1),
        ..settings.clone()
    };
    let printed = ed_print::print_pdf(&settings, &first.sheet, &file);
    let _ = std::fs::remove_file(&file);
    printed.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_band_is_blue_first_and_white_ones_are_left_out() {
        assert_eq!(for_printer(&[[255; 4]; 9], false), None);
        let band = [[255, 0, 0, 255], [255; 4]];
        assert_eq!(
            for_printer(&band, false),
            Some(vec![0, 0, 255, 0, 255, 255, 255, 0])
        );
        assert_eq!(
            for_printer(&band, true),
            Some(vec![76, 76, 76, 0, 255, 255, 255, 0])
        );
    }
}
