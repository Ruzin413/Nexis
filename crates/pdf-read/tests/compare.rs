//! Compares pages with what Windows.Data.Pdf draws. `NX_PDF_FOLDER` names a
//! folder with PDF files; the pictures go there too. Run with
//! `--ignored --nocapture`.

#![cfg(windows)]

mod support;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ed_pdf_read::{Document, FontFile, FontRequest, Renderer};
use support::raster::{Canvas, read_bmp, write_png};

/// The installed fonts that stand in for the standard ones.
fn installed(request: &FontRequest) -> Option<FontFile> {
    let name = match request.family.as_str() {
        "Times New Roman" => "times",
        "Courier New" => "cour",
        "Cambria Math" => "cambria",
        "Segoe UI Symbol" => "seguisym",
        _ if request.serif => "times",
        _ => "arial",
    };
    let style = match (request.bold, request.italic) {
        (true, true) => "bi",
        (true, false) => "bd",
        (false, true) => "i",
        _ => "",
    };
    let (file, index) = match name {
        "cambria" => ("cambria.ttc".into(), 1),
        "seguisym" => ("seguisym.ttf".into(), 0),
        _ => (format!("{name}{style}.ttf"), 0),
    };
    let data = std::fs::read(Path::new("C:/Windows/Fonts").join(file)).ok()?;
    Some(FontFile {
        data: data.into(),
        index,
    })
}

/// The mean difference of the pixels, and the share of blocks of 8 x 8 whose
/// mean colours differ a lot. The second hardly sees smoothing.
fn difference(a: &Canvas, b: &Canvas) -> (f32, f32, Canvas) {
    let (width, height) = (a.width.min(b.width), a.height.min(b.height));
    let mut sum = 0.0;
    let (mut bad, mut blocks) = (0, 0);
    let mut marked = vec![[255.0; 3]; width * height];
    for top in (0..height).step_by(8) {
        for left in (0..width).step_by(8) {
            let mut means = [0f32; 3];
            let mut count = 0.0;
            for y in top..(top + 8).min(height) {
                for x in left..(left + 8).min(width) {
                    let (p, q) = (a.pixels[y * a.width + x], b.pixels[y * b.width + x]);
                    for c in 0..3 {
                        means[c] += p[c] - q[c];
                        sum += (p[c] - q[c]).abs() / 3.0;
                    }
                    count += 1.0;
                }
            }
            blocks += 1;
            if means.iter().any(|mean| (mean / count).abs() > 16.0) {
                bad += 1;
                for y in top..(top + 8).min(height) {
                    marked[y * width + left..][..8.min(width - left)].fill([255.0, 0.0, 0.0]);
                }
            }
        }
    }
    let marked = Canvas {
        width,
        height,
        pixels: marked,
    };
    (
        sum / (width * height) as f32,
        bad as f32 / blocks as f32 * 100.0,
        marked,
    )
}

#[test]
#[ignore = "needs files and Windows.Data.Pdf"]
fn pages_look_as_in_windows() {
    let Ok(folder) = std::env::var("NX_PDF_FOLDER").map(PathBuf::from) else {
        return;
    };
    let scale: f64 = std::env::var("NX_PDF_SCALE").map_or(1.0, |scale| scale.parse().unwrap());
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/windows.ps1");
    let output = std::process::Command::new("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(script)
        .arg(&folder)
        .arg(scale.to_string())
        .output()
        .unwrap();
    print!("{}", String::from_utf8_lossy(&output.stdout));
    eprint!("{}", String::from_utf8_lossy(&output.stderr));
    let mut files: Vec<PathBuf> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "pdf"))
        .collect();
    files.sort();
    let only = std::env::var("NX_PDF_ONLY").unwrap_or_default();
    for path in files {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        if !name.contains(&only) {
            continue;
        }
        let document = match Document::open(std::fs::read(&path).unwrap()) {
            Ok(document) => Arc::new(document),
            Err(error) => {
                println!("{name}: {error}");
                continue;
            }
        };
        let count = document.page_count();
        let mut renderer = Renderer::new(document).with_fonts(Box::new(installed));
        for index in 0..count.min(6) {
            let expected = folder.join(format!("{name}-{}.bmp", index + 1));
            if !expected.exists() {
                continue;
            }
            let expected = read_bmp(&expected);
            // Windows also enlarges by the setting of the screen.
            let width = renderer.page(index, 1.0).unwrap().width;
            let scale = expected.width as f64 / f64::from(width);
            let view = renderer.page(index, scale).unwrap();
            let ours = Canvas::from(renderer.paint(&view));
            let (mean, bad, marked) = difference(&ours, &expected);
            let fonts: Vec<&str> = view.substitutes.iter().map(|f| &*f.base_font).collect();
            println!(
                "{name} {}: mean {mean:.2}, blocks {bad:.2}% {:?} {fonts:?}{}",
                index + 1,
                view.unsupported,
                if view.truncated { " TRUNCATED" } else { "" }
            );
            let png = folder.join(format!("{name}-{}.png", index + 1));
            write_png(&png, &[&ours, &expected, &marked]);
        }
    }
}
