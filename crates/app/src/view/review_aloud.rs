//! Read Aloud: the text from the caret on, spoken by a voice of Windows,
//! with the word that is spoken marked on the page.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::Duration;

use ed_editor::rich::ProofText;
use ed_model::doc::{BlockId, Pos};
use ed_ui::theme::{self, rgb};
use gpui::{Context, Div, SharedString, Window, div, prelude::*, px};

use super::DocumentView;
use super::bar::button;

/// So often the voice is asked how far it is.
const LOOK: Duration = Duration::from_millis(30);
/// The voice's own numbers, and what they are called.
const RATES: [(i32, &str); 7] = [
    (-6, "0.5x"),
    (-3, "0.75x"),
    (0, "1x"),
    (2, "1.25x"),
    (4, "1.5x"),
    (6, "2x"),
    (9, "3x"),
];

/// What the voice is to do.
enum Order {
    Say {
        id: u64,
        rate: i32,
        voice: String,
        text: String,
    },
    Pause,
    Go,
}

impl Order {
    /// A line for the program that speaks.
    fn line(&self) -> String {
        match self {
            Order::Say {
                id,
                rate,
                voice,
                text,
            } => format!(
                "{{\"do\":\"say\",\"id\":{id},\"rate\":{rate},\"voice\":{},\"text\":{}}}",
                quoted(voice),
                quoted(text)
            ),
            Order::Pause => "{\"do\":\"pause\"}".into(),
            Order::Go => "{\"do\":\"go\"}".into(),
        }
    }
}

enum Voice {
    /// The program that speaks. It ends when this is dropped.
    Windows(Child, Option<ChildStdin>),
    /// Makes no sound, but goes through the words in time.
    Silent(Sender<Order>),
}

struct Speaker {
    voice: Voice,
    from: Receiver<String>,
}

impl Drop for Voice {
    fn drop(&mut self) {
        if let Voice::Windows(child, to) = self {
            *to = None;
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Where the words of a text are, in UTF-16.
fn words(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let (mut at, mut start) = (0, None);
    for c in text.chars().chain([' ']) {
        match (c.is_whitespace(), start) {
            (true, Some(s)) => {
                out.push((s, at - s));
                start = None;
            }
            (false, None) => start = Some(at),
            _ => {}
        }
        at += c.len_utf16();
    }
    out
}

/// Answers like the program that speaks, a word in each `pace` at the usual
/// speed, until nobody gives orders any more.
fn go_through(orders: &Receiver<Order>, said: &Sender<String>, pace: Duration) {
    for line in ["voice en-US Silent One", "voice en-GB Silent Two", "ready"] {
        let _ = said.send(line.into());
    }
    let mut now: Option<(u64, std::vec::IntoIter<(usize, usize)>)> = None;
    let (mut paused, mut wait) = (false, pace);
    loop {
        match orders.recv_timeout(wait) {
            Ok(Order::Say { id, rate, text, .. }) => {
                now = Some((id, words(&text).into_iter()));
                paused = false;
                wait = pace * (12 - rate.clamp(-10, 10)) as u32 / 12;
            }
            Ok(Order::Pause) => paused = true,
            Ok(Order::Go) => paused = false,
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) if paused => {}
            Err(RecvTimeoutError::Timeout) => {
                let Some((id, left)) = &mut now else { continue };
                let line = match left.next() {
                    Some((at, len)) => format!("at {id} {at} {len}"),
                    None => format!("done {id}"),
                };
                if line.starts_with("done") {
                    now = None;
                }
                if said.send(line).is_err() {
                    return;
                }
            }
        }
    }
}

/// Text in quotes as JSON has it, in ASCII whatever the script: the other
/// side reads bytes in the code page of the computer.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for u in text.encode_utf16() {
        match char::from_u32(u.into()) {
            Some(c) if c.is_ascii_alphanumeric() || c == ' ' => out.push(c),
            _ => out.push_str(&format!("\\u{u:04x}")),
        }
    }
    out + "\""
}

impl Speaker {
    /// Tests, and windows nobody sees, never open a voice.
    fn start() -> std::io::Result<Self> {
        if cfg!(test) || ed_play::silent() {
            return Ok(Self::silent());
        }
        if cfg!(not(windows)) {
            // Its end without a word brings the sentence about it.
            let (_, from) = channel();
            let voice = Voice::Silent(channel().0);
            return Ok(Speaker { voice, from });
        }
        Self::of_windows()
    }

    fn silent() -> Self {
        let (orders, taken) = channel();
        let (said, from) = channel();
        std::thread::spawn(move || go_through(&taken, &said, Duration::from_millis(300)));
        Speaker {
            voice: Voice::Silent(orders),
            from,
        }
    }

    fn of_windows() -> std::io::Result<Self> {
        let mut command = Command::new("powershell.exe");
        command
            .args(["-NoLogo", "-NoProfile", "-NonInteractive"])
            .args(["-ExecutionPolicy", "Bypass", "-Command"])
            .arg(include_str!("review_aloud.ps1"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(NO_WINDOW);
        }
        let mut child = command.spawn()?;
        let (send, from) = channel();
        if let Some(out) = child.stdout.take() {
            std::thread::spawn(move || {
                let lines = BufReader::new(out).lines().map_while(Result::ok);
                for line in lines {
                    if send.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        let to = child.stdin.take();
        Ok(Speaker {
            voice: Voice::Windows(child, to),
            from,
        })
    }

    fn send(&mut self, order: Order) {
        // When it is gone, reading from it says so.
        match &mut self.voice {
            Voice::Windows(_, Some(to)) => {
                let _ = writeln!(to, "{}", order.line()).and_then(|()| to.flush());
            }
            Voice::Windows(_, None) => {}
            Voice::Silent(to) => {
                let _ = to.send(order);
            }
        }
    }
}

/// What the speaker says.
#[derive(Debug, PartialEq)]
enum Said {
    Voice {
        culture: String,
        name: String,
    },
    Ready,
    /// The word of text `id` that begins at `at`, in UTF-16.
    At {
        id: u64,
        at: usize,
        len: usize,
    },
    Done(u64),
}

fn heard(line: &str) -> Option<Said> {
    let (what, rest) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
    let mut numbers = rest.split(' ');
    Some(match what {
        "voice" => {
            let (culture, name) = rest.split_once(' ')?;
            Said::Voice {
                culture: culture.into(),
                name: name.into(),
            }
        }
        "ready" => Said::Ready,
        "at" => Said::At {
            id: numbers.next()?.parse().ok()?,
            at: numbers.next()?.parse().ok()?,
            len: numbers.next()?.parse().ok()?,
        },
        "done" => Said::Done(rest.parse().ok()?),
        _ => return None,
    })
}

/// The bytes of `text` from the UTF-16 place `at` on, `len` long.
fn bytes(text: &str, at: usize, len: usize) -> std::ops::Range<usize> {
    let mut units = 0;
    let (mut start, mut end) = (text.len(), text.len());
    for (i, c) in text.char_indices() {
        // Also a place in the middle of a letter.
        if units + c.len_utf16() > at && start == text.len() {
            start = i;
        }
        if units >= at + len {
            end = i;
            break;
        }
        units += c.len_utf16();
    }
    start.min(end)..end
}

fn is_nepali(text: &str) -> bool {
    let of = |f: fn(&char) -> bool| text.chars().filter(f).count();
    of(|c| ('\u{900}'..='\u{97F}').contains(c)) > of(|c| c.is_alphabetic() && c.is_ascii())
}

pub(super) struct Aloud {
    speaker: Speaker,
    ready: bool,
    /// Culture and name of each voice.
    voices: Vec<(String, String)>,
    voice: Option<usize>,
    rate: usize,
    paused: bool,
    blocks: Vec<BlockId>,
    /// Which of them is read.
    at: usize,
    id: u64,
    /// What is spoken now.
    text: Option<(BlockId, ProofText)>,
    /// Where the caret was put last. When it is elsewhere, the user has
    /// begun to work.
    left: Option<(Pos, u64)>,
    note: SharedString,
}

impl Aloud {
    /// The voice for a text. For Nepali one that reads Devanagari.
    fn voice_for(&self, text: &str) -> Option<&str> {
        let deva = |v: &&(String, String)| v.0.starts_with("hi") || v.0.starts_with("ne");
        let found = match is_nepali(text) {
            true => self.voices.iter().find(deva),
            false => {
                let chosen = self.voice.and_then(|i| self.voices.get(i));
                let english = self.voices.iter().find(|v| v.0.starts_with("en"));
                chosen.or(english).or(self.voices.first())
            }
        };
        found.map(|v| v.1.as_str())
    }
}

impl DocumentView {
    pub(super) fn is_reading(&self) -> bool {
        self.aloud.is_some()
    }

    /// Begins to read at the caret, or stops.
    pub(super) fn read_aloud(&mut self, cx: &mut Context<Self>) {
        if self.is_reading() {
            return self.stop_reading(cx);
        }
        let Some(e) = self.word() else { return };
        let blocks = e.paragraphs_from_here();
        let speaker = match Speaker::start() {
            Ok(s) => s,
            Err(_) => return,
        };
        self.aloud = Some(Aloud {
            speaker,
            ready: false,
            voices: Vec::new(),
            voice: None,
            rate: 2,
            paused: false,
            blocks,
            at: 0,
            id: 0,
            text: None,
            left: None,
            note: "Starting the voice...".into(),
        });
        cx.notify();
        cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor().timer(LOOK).await;
                let goes_on = view.update(cx, |v, cx| v.listen(cx));
                if !goes_on.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn stop_reading(&mut self, cx: &mut Context<Self>) {
        self.aloud = None;
        if let Some(e) = self.word_mut() {
            e.hide_spoken();
        }
        cx.notify();
    }

    /// Takes in what the voice has said since. False when reading is over.
    fn listen(&mut self, cx: &mut Context<Self>) -> bool {
        // The user types or puts the caret elsewhere: the page is theirs.
        let now = self.word().map(|e| (e.selection(), e.changes()));
        let left = self.aloud.as_ref().and_then(|a| a.left);
        if let (Some((sel, changes)), Some((at, was))) = (now, left)
            && (sel.head != at || sel.anchor != at || changes != was)
        {
            self.stop_reading(cx);
        }
        loop {
            let Some(a) = &mut self.aloud else {
                return false;
            };
            let said = match a.speaker.from.try_recv() {
                Ok(line) => heard(&line),
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) if a.ready => {
                    self.stop_reading(cx);
                    return false;
                }
                Err(TryRecvError::Disconnected) => {
                    a.note = if cfg!(windows) {
                        "Windows could not start a voice on this computer.".into()
                    } else {
                        "Nexis cannot read aloud on Linux yet.".into()
                    };
                    cx.notify();
                    return false;
                }
            };
            match said {
                Some(Said::Voice { culture, name }) => a.voices.push((culture, name)),
                Some(Said::Ready) => {
                    a.ready = true;
                    a.note = "".into();
                    let caret = self.word().map(|e| e.selection_range().0.offset);
                    self.say(caret.unwrap_or(0), cx);
                }
                Some(Said::At { id, at, len }) if id == a.id => {
                    let Some((block, text)) = &a.text else {
                        continue;
                    };
                    let (block, range) = (*block, text.range(bytes(&text.text, at, len)));
                    let left = self.word_mut().and_then(|e| {
                        let shown = e.show_spoken(block, range.clone());
                        shown.then(|| (Pos::new(block, range.start), e.changes()))
                    });
                    if let (Some(a), Some(left)) = (&mut self.aloud, left) {
                        a.left = Some(left);
                    }
                    cx.notify();
                }
                Some(Said::Done(id)) if id == a.id => {
                    a.at += 1;
                    self.say(0, cx);
                }
                _ => {}
            }
        }
    }

    /// Reads the paragraph that is next, from `from` on. Empty ones, and
    /// those no voice can read, are passed over.
    fn say(&mut self, from: usize, cx: &mut Context<Self>) {
        let mut from = from;
        loop {
            let Some(block) = self
                .aloud
                .as_ref()
                .and_then(|a| a.blocks.get(a.at).copied())
            else {
                return self.stop_reading(cx);
            };
            let text = self.word().and_then(|e| e.proof_from(block, from));
            from = 0;
            let Some(a) = &mut self.aloud else { return };
            let Some(text) = text.filter(|t| t.text.contains(char::is_alphanumeric)) else {
                a.at += 1;
                continue;
            };
            let Some(voice) = a.voice_for(&text.text).map(str::to_string) else {
                a.note = "Nepali text is left out: Windows has no voice for it. Add Hindi in the \
                          Windows settings, below Speech."
                    .into();
                a.at += 1;
                continue;
            };
            a.id += 1;
            a.paused = false;
            a.speaker.send(Order::Say {
                id: a.id,
                rate: RATES[a.rate].0,
                voice,
                text: text.text.clone(),
            });
            a.text = Some((block, text));
            return cx.notify();
        }
    }

    fn pause_reading(&mut self, cx: &mut Context<Self>) {
        if let Some(a) = &mut self.aloud {
            a.paused = !a.paused;
            a.speaker.send(match a.paused {
                true => Order::Pause,
                false => Order::Go,
            });
            cx.notify();
        }
    }

    /// To the paragraph before or after this one.
    fn read_other(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(mut at) = self.aloud.as_ref().map(|a| a.at) else {
            return;
        };
        loop {
            at = match forward {
                true => at + 1,
                false if at == 0 => break,
                false => at - 1,
            };
            let block = self.aloud.as_ref().and_then(|a| a.blocks.get(at).copied());
            let Some(block) = block else { break };
            let text = self.word().and_then(|e| e.proof_text(block));
            if text.is_some_and(|t| t.text.contains(char::is_alphanumeric)) {
                break;
            }
        }
        if let Some(a) = &mut self.aloud {
            a.at = at;
        }
        self.say(0, cx);
    }

    /// Goes on from the word that is spoken, with another voice or speed.
    fn read_again(&mut self, change: impl FnOnce(&mut Aloud), cx: &mut Context<Self>) {
        let Some(a) = &mut self.aloud else { return };
        change(a);
        let from = a.left.map(|(at, _)| at);
        let here = a.blocks.get(a.at).copied();
        if a.ready {
            let from = from.filter(|p| Some(p.block) == here);
            self.say(from.map_or(0, |p| p.offset), cx);
        }
        cx.notify();
    }

    pub(super) fn render_aloud(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        let a = self.aloud.as_ref()?;
        let (ready, rate) = (a.ready, a.rate);
        let voice = a.voice_for("a").unwrap_or("").to_string();
        let voice = voice.replace("Microsoft ", "").replace(" Desktop", "");
        let several = a.voices.iter().filter(|v| v.0.starts_with("en")).count() > 1;
        let pause = if a.paused { "Go on" } else { "Pause" };
        let bar = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .px_3()
            .py_1p5()
            .bg(rgb(theme::PANEL))
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .child("Read Aloud");
        let bar = match ready {
            false => bar,
            true => bar
                .child(
                    button("aloud-before", "Previous", false)
                        .on_click(cx.listener(|v, _, _, cx| v.read_other(false, cx))),
                )
                .child(
                    button("aloud-pause", pause, a.paused)
                        .on_click(cx.listener(|v, _, _, cx| v.pause_reading(cx))),
                )
                .child(
                    button("aloud-next", "Next", false)
                        .on_click(cx.listener(|v, _, _, cx| v.read_other(true, cx))),
                )
                .child(div().pl_2().child("Speed"))
                .child(
                    button("aloud-slower", "\u{2212}", false).on_click(cx.listener(
                        |v, _, _, cx| {
                            v.read_again(|a| a.rate = a.rate.saturating_sub(1), cx);
                        },
                    )),
                )
                .child(RATES[rate].1)
                .child(
                    button("aloud-faster", "+", false).on_click(cx.listener(|v, _, _, cx| {
                        v.read_again(|a| a.rate = (a.rate + 1).min(RATES.len() - 1), cx);
                    })),
                )
                .children(several.then(|| {
                    button("aloud-voice", format!("Voice: {voice}"), false)
                        .on_click(cx.listener(|v, _, _, cx| v.read_again(Aloud::other_voice, cx)))
                })),
        };
        let bar = bar.child(
            button("aloud-stop", "Stop", false)
                .on_click(cx.listener(|v, _, _, cx| v.stop_reading(cx))),
        );
        let note = div().text_color(rgb(theme::MUTED));
        Some(bar.child(note.child(a.note.clone())))
    }

    /// Escape ends it.
    pub(super) fn escape_reading(&mut self, _: &mut Window, cx: &mut Context<Self>) -> bool {
        let was = self.is_reading();
        if was {
            self.stop_reading(cx);
        }
        was
    }
}

impl Aloud {
    fn other_voice(&mut self) {
        let english = |i: &usize| self.voices[*i].0.starts_with("en");
        let all: Vec<usize> = (0..self.voices.len()).filter(english).collect();
        let now = self.voice.or(all.first().copied());
        let at = all.iter().position(|i| Some(*i) == now).unwrap_or(0);
        self.voice = all.get((at + 1) % all.len().max(1)).copied();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_voice_says_is_understood() {
        let voice = Said::Voice {
            culture: "en-US".into(),
            name: "Microsoft David Desktop".into(),
        };
        assert_eq!(heard("voice en-US Microsoft David Desktop\r"), Some(voice));
        assert_eq!(heard("ready"), Some(Said::Ready));
        let at = Said::At {
            id: 3,
            at: 14,
            len: 5,
        };
        assert_eq!(heard("at 3 14 5"), Some(at));
        assert_eq!(heard("done 3"), Some(Said::Done(3)));
        for odd in ["", "at 3", "at x y z", "done", "voice", "Exception"] {
            assert_eq!(heard(odd), None, "{odd}");
        }
    }

    #[test]
    fn a_silent_voice_goes_through_the_words() {
        assert_eq!(words(" a \u{1F600} पानी\n"), [(1, 1), (3, 2), (6, 4)]);
        // What a test starts makes no sound.
        let speaker = Speaker::start().unwrap();
        assert!(matches!(speaker.voice, Voice::Silent(_)));

        let (orders, taken) = channel();
        let (said, from) = channel();
        let pace = Duration::from_millis(5);
        let voice = std::thread::spawn(move || go_through(&taken, &said, pace));
        let hear = || heard(&from.recv_timeout(Duration::from_secs(20)).unwrap());
        assert!(matches!(hear(), Some(Said::Voice { .. })));
        assert!(matches!(hear(), Some(Said::Voice { .. })));
        assert_eq!(hear(), Some(Said::Ready));
        let say = |id, text: &str| Order::Say {
            id,
            rate: 0,
            voice: String::new(),
            text: text.into(),
        };
        orders.send(say(7, "पानी is")).unwrap();
        let at = |id, at, len| Some(Said::At { id, at, len });
        assert_eq!(hear(), at(7, 0, 4));
        assert_eq!(hear(), at(7, 5, 2));
        assert_eq!(hear(), Some(Said::Done(7)));
        // Nothing is said in a pause.
        orders.send(say(8, "one two")).unwrap();
        orders.send(Order::Pause).unwrap();
        std::thread::sleep(Duration::from_millis(60));
        let before = from.try_iter().count();
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(from.try_iter().count(), 0);
        orders.send(Order::Go).unwrap();
        let rest = (before..3).map(|_| hear()).last();
        assert!(before == 3 || rest == Some(Some(Said::Done(8))));
        drop(orders);
        voice.join().unwrap();
    }

    #[test]
    fn places_count_letters_as_windows_does() {
        let text = "a \u{1F600} पानी end";
        assert_eq!(&text[bytes(text, 5, 4)], "पानी");
        assert_eq!(&text[bytes(text, 10, 3)], "end");
        assert_eq!(&text[bytes(text, 2, 2)], "\u{1F600}");
        assert_eq!(&text[bytes(text, 90, 3)], "");
    }

    #[test]
    fn text_is_sent_in_ascii() {
        let order = Order::Say {
            id: 2,
            rate: -3,
            voice: "V".into(),
            text: "न".into(),
        };
        let line = r#"{"do":"say","id":2,"rate":-3,"voice":"V","text":"\u0928"}"#;
        assert_eq!(order.line(), line);
        assert_eq!(quoted("a\"\\न\n"), "\"a\\u0022\\u005c\\u0928\\u000a\"");
        assert!(is_nepali("पानी and") && !is_nepali("water पा"));
    }
}
