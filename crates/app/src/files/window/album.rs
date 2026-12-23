//! Makes a new presentation of picture files.

use super::*;
use crate::deck::MakeAlbum;

/// The largest file that is read as a picture.
const MOST_BYTES: u64 = 64 << 20;
/// All pictures of an album together; more would not fit into the memory of
/// a small PC.
const MOST_TOGETHER: u64 = 1 << 30;

/// The pictures that can be read, and the names of the others.
fn read_all(paths: &[PathBuf]) -> (Vec<(Vec<u8>, String)>, Vec<String>) {
    let (mut good, mut bad, mut total) = (Vec::new(), Vec::new(), 0);
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let size = std::fs::metadata(path).map_or(u64::MAX, |m| m.len());
        let fits = size <= MOST_BYTES && total + size <= MOST_TOGETHER;
        match fits.then(|| std::fs::read(path)) {
            Some(Ok(bytes)) => {
                total += size;
                good.push((bytes, name.into_owned()));
            }
            _ => bad.push(name.into_owned()),
        }
    }
    (good, bad)
}

async fn make(this: &WeakEntity<Files>, ask: MakeAlbum, cx: &mut AsyncWindowContext) -> Option<()> {
    if !confirm(this, cx, replacing(Kind::Presentation)).await? {
        return Some(());
    }
    let say = "Reading the pictures\u{2026}".to_string();
    this.update(cx, |this, cx| this.busy(Some(say), cx)).ok()?;
    let paths = ask.pictures.clone();
    let work = cx.background_executor();
    let (good, mut bad) = work.spawn(async move { read_all(&paths) }).await;
    let made = this
        .update_in(cx, |this, window, cx| {
            this.busy(None, cx);
            let (pres, link) = slides_file::blank();
            this.install_slides(pres, link, false, cx);
            let made = this.slides.update(cx, |s, cx| {
                let made = s.editor_mut().make_album(good, &ask.how);
                cx.notify();
                made
            });
            this.shell
                .update(cx, |s, cx| s.show_editor(Kind::Presentation, window, cx));
            made
        })
        .ok()?;
    match made {
        Ok(more) => bad.extend(more),
        Err(e) => {
            tell(
                cx,
                PromptLevel::Info,
                "The album could not be made",
                &e.to_string(),
            )
            .await;
            return Some(());
        }
    }
    if !bad.is_empty() {
        let mut names = bad.iter().take(10).cloned().collect::<Vec<_>>().join("\n");
        if bad.len() > 10 {
            names += &format!("\nand {} more", bad.len() - 10);
        }
        let why = format!("PNG, JPEG, GIF and BMP files work.\n\n{names}");
        let title = "Some files are not in the album";
        tell(cx, PromptLevel::Info, title, &why).await;
    }
    Some(())
}

impl Files {
    pub(super) fn make_album(&mut self, ask: MakeAlbum, w: &mut Window, cx: &mut Context<Self>) {
        if self.working {
            return;
        }
        self.working = true;
        cx.spawn_in(w, async move |this, cx| {
            make(&this, ask, cx).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.working = false;
                this.update_title(window, cx);
            });
        })
        .detach();
    }
}
