//! Screenshot: a window, the screen or a part of it as a picture on the page.
//! A helper of Windows takes the pictures and hands them over in memory:
//! none is ever written to the disk.

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::rc::Rc;
use std::sync::Arc;

use ed_ui::dialog::{Dialog, Form, Input, Row};
use ed_ui::icons::icon;
use ed_ui::names::Named;
use ed_ui::theme::{self, rgb};
use gpui::{
    Context, Div, Entity, Image, ImageFormat, PromptLevel, WeakEntity, Window, div, img,
    prelude::*, px,
};

use super::DocumentView;

/// Letters of one answer at most: a picture of six large screens.
const LONGEST: u64 = 512 << 20;

/// The program that takes pictures. It ends when this is dropped.
struct Camera {
    child: Child,
    to: ChildStdin,
    from: BufReader<ChildStdout>,
}

impl Drop for Camera {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What the camera says.
#[derive(Debug, PartialEq)]
enum Said {
    Window(Shot),
    Listed,
    Picture(Vec<u8>),
    Nothing,
}

/// One of the open windows, small.
#[derive(Debug, PartialEq)]
struct Shot {
    window: i64,
    title: String,
    png: Vec<u8>,
}

/// What the user can choose.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Take {
    Window(i64),
    Screen,
    Part,
}

impl Take {
    fn words(self) -> String {
        match self {
            Take::Window(w) => format!("window {w}"),
            Take::Screen => "screen".into(),
            Take::Part => "part".into(),
        }
    }
}

/// Bytes written with 64 letters.
fn unpack(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut held, mut bits) = (0u32, 0);
    for b in text.trim_end_matches('=').bytes() {
        let value = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        held = held << 6 | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn heard(line: &str) -> Option<Said> {
    let mut words = line.trim().split(' ');
    Some(match words.next()? {
        "window" => Said::Window(Shot {
            window: words.next()?.parse().ok()?,
            title: String::from_utf8(unpack(words.next()?)?).ok()?,
            png: unpack(words.next()?)?,
        }),
        "listed" => Said::Listed,
        "picture" => Said::Picture(unpack(words.next()?)?),
        "nothing" => Said::Nothing,
        _ => return None,
    })
}

impl Camera {
    fn start() -> Option<Self> {
        if cfg!(not(windows)) {
            return None;
        }
        let mut command = Command::new("powershell.exe");
        command
            .args(["-NoLogo", "-NoProfile", "-NonInteractive"])
            .args(["-ExecutionPolicy", "Bypass", "-Command"])
            .arg(include_str!("objects_screen.ps1"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(NO_WINDOW);
        }
        let mut child = command.spawn().ok()?;
        let to = child.stdin.take()?;
        let from = BufReader::new(child.stdout.take()?);
        Some(Camera { child, to, from })
    }

    fn say(&mut self, words: &str) -> Option<()> {
        writeln!(self.to, "{words}").ok()?;
        self.to.flush().ok()
    }

    fn hear(&mut self) -> Option<Said> {
        let mut line = String::new();
        let mut from = std::io::Read::take(&mut self.from, LONGEST);
        // Nothing at all: it has ended.
        (from.read_line(&mut line).ok()? > 0).then(|| heard(&line))?
    }

    fn list(&mut self) -> Option<Vec<Shot>> {
        self.say(&format!("list {}", std::process::id()))?;
        let mut shots = Vec::new();
        loop {
            match self.hear()? {
                Said::Window(s) => shots.push(s),
                _ => return Some(shots),
            }
        }
    }

    /// `Ok(None)` when the user wanted none after all.
    fn take(&mut self, what: Take) -> Result<Option<Vec<u8>>, ()> {
        self.say(&what.words()).ok_or(())?;
        match self.hear() {
            Some(Said::Picture(png)) => Ok(Some(png)),
            Some(Said::Nothing) if what == Take::Part => Ok(None),
            _ => Err(()),
        }
    }
}

struct Tile {
    take: Take,
    title: String,
    image: Option<Arc<Image>>,
}

/// What the dialog shows.
struct Choice {
    camera: Option<Camera>,
    tiles: Vec<Tile>,
    note: &'static str,
}

/// Entry `n` of the dialog `form`.
fn tile(
    n: usize,
    t: &Tile,
    view: &Entity<DocumentView>,
    choice: &Rc<RefCell<Choice>>,
    form: WeakEntity<Form>,
) -> Div {
    let (take, view, choice) = (t.take, view.clone(), choice.clone());
    let sign = if take == Take::Part {
        "screen-part"
    } else {
        "monitor"
    };
    div().w(px(188.)).child(
        div()
            .id(("shot", n))
            .named(t.title.clone())
            .w_full()
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .rounded_md()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::HOVER)))
            .child(
                div()
                    .h(px(104.))
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .map(|d| match &t.image {
                        Some(i) => d.child(img(i.clone()).max_w_full().max_h_full()),
                        None => d
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(theme::BORDER))
                            .child(icon(sign, 40., theme::MUTED)),
                    }),
            )
            .child(
                div()
                    .w_full()
                    .truncate()
                    .text_center()
                    .child(t.title.clone()),
            )
            .on_click(move |_, window, cx| {
                let camera = choice.borrow_mut().camera.take();
                if let Some(camera) = camera {
                    let _ = form.update(cx, |form, cx| form.close(window, cx));
                    view.update(cx, |v, cx| v.take_picture(camera, take, window, cx));
                }
            }),
    )
}

impl DocumentView {
    /// Shows what a picture can be taken of.
    pub(super) fn ask_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let of = |take, title: &str| Tile {
            take,
            title: title.into(),
            image: None,
        };
        let choice = Rc::new(RefCell::new(Choice {
            camera: None,
            tiles: vec![
                of(Take::Part, "Part of the Screen"),
                of(Take::Screen, "Whole Screen"),
            ],
            note: "Looking for the open windows…",
        }));
        let (view, shown) = (cx.entity(), choice.clone());
        let form = Dialog::new("Screenshot")
            .width(640.)
            .only_close()
            .rows([Row::wide(Input::own(move |_: &Form, _, cx| {
                let c = shown.borrow();
                let form = cx.entity().downgrade();
                // Nothing can be taken before the camera is there.
                let ready = c.camera.is_some();
                let tiles = c.tiles.iter().enumerate();
                let tiles = tiles.map(|(n, t)| tile(n, t, &view, &shown, form.clone()));
                let tiles: Vec<_> = tiles.collect();
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .id("shots")
                            .max_h(px(420.))
                            .overflow_y_scroll()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .when(!ready, |d| d.opacity(0.5))
                            .children(tiles),
                    )
                    .child(div().text_color(rgb(theme::MUTED)).child(c.note))
            }))])
            .open(window, cx);
        let started = cx.background_executor().spawn(async {
            let mut camera = Camera::start()?;
            let shots = camera.list()?;
            Some((camera, shots))
        });
        let form = form.downgrade();
        cx.spawn(async move |_, cx| {
            let started = started.await;
            let _ = form.update(cx, |_, cx| {
                let mut c = choice.borrow_mut();
                c.note = match started {
                    Some((camera, shots)) => {
                        c.camera = Some(camera);
                        c.tiles.extend(shots.into_iter().map(|s| Tile {
                            take: Take::Window(s.window),
                            title: s.title,
                            image: Some(Arc::new(Image::from_bytes(ImageFormat::Png, s.png))),
                        }));
                        "For the screen, this window steps aside. Minimized windows are not listed."
                    }
                    None if cfg!(windows) => {
                        "Windows does not let Nexis take pictures of the screen here."
                    }
                    None => {
                        "Nexis cannot take pictures of the screen on Linux yet. Take one with \
                         the program of your desktop and insert it as a picture."
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn take_picture(
        &mut self,
        mut camera: Camera,
        what: Take,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let taken = cx
            .background_executor()
            .spawn(async move { camera.take(what) });
        cx.spawn_in(window, async move |this, cx| {
            let taken = taken.await;
            let _ = this.update_in(cx, |this, window, cx| match taken {
                Ok(Some(png)) => {
                    this.word_edit(window, cx, |e| {
                        e.insert_pictures(vec![(png, "Screenshot".into())]);
                    });
                }
                Ok(None) => {}
                Err(()) => {
                    let _answer = window.prompt(
                        PromptLevel::Info,
                        "The picture could not be taken",
                        Some("The window may have been closed or minimized meanwhile."),
                        &["OK"],
                        cx,
                    );
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_camera_says_is_read() {
        // From RFC 4648, section 10.
        for (text, bytes) in [
            ("", ""),
            ("Zg==", "f"),
            ("Zm8=", "fo"),
            ("Zm9vYmFy", "foobar"),
        ] {
            assert_eq!(unpack(text).as_deref(), Some(bytes.as_bytes()));
        }
        assert_eq!(unpack("Zm 9v"), None);
        // "नमस्ते" in UTF-8.
        let line = "window 66 4KSo4KSu4KS44KWN4KSk4KWH Zm9v\r\n";
        let shot = Shot {
            window: 66,
            title: "नमस्ते".into(),
            png: b"foo".to_vec(),
        };
        assert_eq!(heard(line), Some(Said::Window(shot)));
        assert_eq!(heard("picture Zm9v"), Some(Said::Picture(b"foo".to_vec())));
        assert_eq!(heard("listed"), Some(Said::Listed));
        assert_eq!(heard("nothing"), Some(Said::Nothing));
        assert_eq!(heard("window x"), None);
        assert_eq!(heard(""), None);
    }
}
