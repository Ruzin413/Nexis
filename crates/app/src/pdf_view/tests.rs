use std::path::PathBuf;

use super::*;
use gpui::size;
use proptest::prelude::*;

/// A file with `pages` pages of 200 by 300 points, with `text` on each.
pub fn made(pages: usize, text: &str) -> Vec<u8> {
    let content = format!("BT /F 12 Tf 20 250 Td ({text}) Tj ET");
    let kids: String = (0..pages).map(|i| format!("{} 0 R ", i + 10)).collect();
    let mut out = format!(
        "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n\
         2 0 obj<</Type/Pages/Kids[{kids}]/Count {pages}/MediaBox[0 0 200 300]\
         /Resources<</Font<</F 3 0 R>>>>>>endobj\n\
         3 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>endobj\n\
         4 0 obj<</Length {}>>stream\n{content}\nendstream endobj\n",
        content.len()
    );
    for i in 0..pages {
        out += &format!(
            "{} 0 obj<</Type/Page/Parent 2 0 R/Contents 4 0 R>>endobj\n",
            i + 10
        );
    }
    out += "trailer<</Root 1 0 R>>\n";
    out.into_bytes()
}

fn open(pages: usize) -> Open {
    let file = PdfFile::open(made(pages, "Total 42"), "").unwrap();
    Open::new(file, 1)
}

fn area(width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(30.0), px(50.0)), size(px(width), px(height)))
}

#[test]
fn zooming_keeps_what_is_under_the_mouse() {
    // Narrower than the page, which would else be centred.
    let area = area(250.0, 400.0);
    let mut open = open(20);
    open.y = 3000.0;
    let mouse = point(px(130.0), px(300.0));
    let before = open.spot(&area, mouse);
    for zoom in [1.3, 4.0, 2.0] {
        open.zoom = zoom;
        open.hold(&area, before, mouse);
        let after = open.spot(&area, mouse);
        assert_eq!(after.page, before.page);
        assert!((after.x - before.x).abs() < 0.01 && (after.y - before.y).abs() < 0.01);
    }
}

#[test]
fn the_page_named_is_the_one_asked_for() {
    let area = area(500.0, 1000.0);
    let mut open = open(10);
    for page in 0..10 {
        open.jump(&area, page, None);
        assert_eq!(open.page(&area), page);
    }
    // Pages are 400 pixels high at 100 %, with 12 between.
    open.pinned = None;
    open.y = 0.0;
    assert_eq!(open.page(&area), 0);
    open.y = 250.0;
    assert_eq!(open.page(&area), 1);
    open.y = open.max_y(&area);
    assert_eq!(open.page(&area), 9);
    assert_eq!(open.max_y(&area), 10.0 * 412.0 + 12.0 - 1000.0);
}

#[test]
fn what_shows_is_drawn_before_what_comes_next() {
    let area = area(500.0, 400.0);
    let mut open = open(50);
    open.jump(&area, 20, None);
    open.listed = 0..3;
    let mut order = Vec::new();
    while let Some(job) = open.next_job(&area, 1.0) {
        order.push((job.key.page, job.thumb));
        // As if it had been drawn.
        if job.thumb {
            open.thumbs.fail(job.key);
        } else {
            open.pages.fail(job.key);
        }
    }
    let expected = [
        (20, false),
        (21, false),
        (19, false),
        (0, true),
        (1, true),
        (2, true),
    ];
    assert_eq!(order, expected);
    // While zooming goes on, nothing is drawn for the zoom of the moment.
    open.zoom = 2.0;
    open.settle = Some(Instant::now());
    assert!(open.next_job(&area, 1.0).is_none());
}

#[test]
fn a_selection_covers_whole_pages_between() {
    let mut open = open(5);
    open.select = Some(((1, 6), (3, 2)));
    assert_eq!(open.selected(0), None);
    assert_eq!(open.selected(1), Some(6..usize::MAX));
    assert_eq!(open.selected(2), Some(0..usize::MAX));
    assert_eq!(open.selected(3), Some(0..2));
    let words = read_words(&open.file, 1);
    assert_eq!(words.slice(6, usize::MAX), "42");
}

#[test]
fn text_is_found_on_its_pages() {
    let open = open(300);
    let lines = find_lines(&open.file, "TOTAL", 3);
    let line = "Total 42".to_owned();
    assert_eq!(lines, [(0, line.clone()), (1, line.clone()), (2, line)]);
    let needle = Folded::new("total 4");
    let (mut next, mut pages) = (0, Vec::new());
    while next < 300 {
        let (found, done) = open
            .finder
            .run(&open.file, &needle, |n| (n + 290) % 300, next);
        pages.extend(
            found
                .into_iter()
                .map(|(page, found)| (page, found[0].clone())),
        );
        next = done;
    }
    assert_eq!(pages.len(), 300);
    assert_eq!(pages[0], (290, 0..7));
    assert_eq!(pages[10].0, 0);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(40))]

    /// Damaged files give an error or pages, never a panic.
    #[test]
    fn damaged_files_do_no_harm(
        changes in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..30),
        cut in any::<prop::sample::Index>(),
    ) {
        let mut bytes = made(3, "Total 42");
        for (at, byte) in changes {
            let at = at.index(bytes.len());
            bytes[at] = byte;
        }
        bytes.truncate(cut.index(bytes.len()).max(200));
        if let Ok(file) = PdfFile::open(bytes, "") {
            let mut drawer = Drawer::new(file.document.clone());
            for page in 0..file.pages.len().min(4) {
                let words = read_words(&file, page);
                words.rects(0..usize::MAX);
                file.places.links(&file.document, page, &file.pages);
                let area = Area { left: 0, top: 0, width: 40, height: 40 };
                drawer.draw(page, 0.2, area);
            }
        }
    }
}

/// Draws the first pages of the PDF files in the folder `PDF_FOLDER` as
/// `name-page-nexis.bmp`, and tells how far they are from `name-page.bmp`,
/// which crates/pdf-read/tests/support/windows.ps1 draws. Run with
/// `--ignored --nocapture`.
#[test]
#[ignore = "needs files made on this PC"]
fn compare_with_windows() {
    let folder = PathBuf::from(std::env::var("PDF_FOLDER").unwrap());
    let ms = |start: Instant| start.elapsed().as_secs_f64() * 1e3;
    for entry in std::fs::read_dir(&folder).unwrap().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "pdf") {
            continue;
        }
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let start = Instant::now();
        let file = PdfFile::open(std::fs::read(&path).unwrap(), "").unwrap();
        println!(
            "{name}: opened in {:.0} ms, {} pages, {} entries in the outline",
            ms(start),
            file.pages.len(),
            file.outline.len()
        );
        let mut drawer = Drawer::new(file.document.clone());
        for page in 0..file.pages.len().min(4) {
            let place = file.pages[page];
            let bmp = folder.join(format!("{name}-{}.bmp", page + 1));
            let theirs = std::fs::read(bmp).ok();
            // Windows draws larger on a dense screen.
            let wide = theirs
                .as_ref()
                .map(|bmp| i32::from_le_bytes(bmp[18..22].try_into().unwrap()));
            let scale = wide.map_or(1.0, |wide| wide as f32 / place.width);
            let grid = Grid::new(place.width, place.height, scale);
            let start = Instant::now();
            let whole = Area {
                left: 0,
                top: 0,
                width: grid.width,
                height: grid.height,
            };
            let drawn = drawer.draw(page, scale, whole).unwrap();
            let time = ms(start);
            let start = Instant::now();
            let words = read_words(&file, page);
            let read = ms(start);
            // BGRA from the top.
            let ours = drawn.image.as_bytes(0).unwrap();
            let far = theirs.map(|theirs| far(ours, &theirs, &grid));
            println!(
                "  page {}: drawn in {time:.0} ms, {} bytes of text in {read:.1} ms, {:.2?} % of blocks differ",
                page + 1,
                words.text.len(),
                far,
            );
            let mut out = b"BM".to_vec();
            let size = ours.len() as u32 + 54;
            for v in [
                size,
                0,
                54,
                40,
                grid.width as u32,
                (grid.height as u32).wrapping_neg(),
            ] {
                out.extend(v.to_le_bytes());
            }
            out.extend([1, 0, 32, 0]);
            out.extend([0; 24]);
            out.extend(ours);
            std::fs::write(folder.join(format!("{name}-{}-nexis.bmp", page + 1)), out).unwrap();
        }
    }
}

/// The share of blocks of 8 by 8 pixels whose mean colours are far apart.
fn far(ours: &[u8], bmp: &[u8], grid: &Grid) -> f32 {
    let number = |at: usize| i32::from_le_bytes(bmp[at..at + 4].try_into().unwrap());
    let (start, wide, high) = (number(10) as usize, number(18) as usize, number(22));
    let depth = usize::from(bmp[28]) / 8;
    let stride = (wide * depth).next_multiple_of(4);
    let theirs = |x: usize, y: usize, c: usize| {
        let row = if high > 0 { high as usize - 1 - y } else { y };
        i32::from(bmp[start + row * stride + x * depth + c])
    };
    let height = grid.height.min(high.unsigned_abs() as usize);
    let width = grid.width.min(wide);
    let (mut bad, mut all) = (0, 0);
    for top in (0..height - 8).step_by(8) {
        for left in (0..width - 8).step_by(8) {
            let mut worst = 0;
            for c in 0..3 {
                let mut sum = 0;
                for y in top..top + 8 {
                    for x in left..left + 8 {
                        sum += i32::from(ours[(y * grid.width + x) * 4 + c]) - theirs(x, y, c);
                    }
                }
                worst = worst.max(sum.abs() / 64);
            }
            all += 1;
            bad += i32::from(worst > 32);
        }
    }
    100.0 * bad as f32 / all as f32
}
