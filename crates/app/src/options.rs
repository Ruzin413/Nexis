//! Command line options.

use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlyphMode {
    /// Outlines filled by GPUI's path renderer.
    Path,
    /// Coverage masks rasterised by us, painted as images.
    Image,
    /// Our glyph ids rasterised by GPUI into its shared glyph atlas, from
    /// the same font files the shaper used.
    Atlas,
}

/// What the window opens on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// The start page.
    Home,
    Word,
    Excel,
    /// The bare document window used for measuring.
    Bare,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub start: Start,
    pub stress: bool,
    pub glyphs: GlyphMode,
    pub timing: bool,
    /// Paint this many frames, scrolling each one, then print a summary and quit.
    pub bench: Option<u32>,
    /// Paint a fixed display list instead of an editable document.
    pub fixed: bool,
    /// `None` uses the default: 18 px in the bare window, 11 pt on the page.
    pub font_size: Option<f32>,
    /// For testing: the AI talks to a local fake server (or uses a test
    /// account), and the key and settings live in memory only.
    pub fake_ai: Option<FakeAi>,
    /// For testing with `--fake-ai`: send this request when the window opens.
    pub ask: Option<String>,
    /// For testing with `--fake-ai`: open the AI settings when the window
    /// opens.
    pub ai_settings: bool,
    /// Keep settings, chats, recent files and recovery copies here instead
    /// of the user's app data folder.
    pub data_dir: Option<PathBuf>,
    /// A file to open when the window opens.
    pub open: Option<PathBuf>,
    /// Which try to start this is, counting from 1. See [`crate::crash`].
    pub attempt: u32,
    /// For testing [`crate::crash`]: fail on purpose.
    pub crash: Option<Crash>,
    /// Print how long the steps up to the first drawn window took.
    pub startup_times: bool,
    /// Print how fast the opened PDF file shows and scrolls, then quit.
    pub pdf_times: bool,
    /// Write the opened file as this PDF, then quit.
    pub export: Option<PathBuf>,
    /// For testing: ask without a window, accept, save here and quit. See
    /// [`crate::ai::trial`].
    pub answer: Option<PathBuf>,
    /// The model for that.
    pub model: Option<String>,
    /// For testing: new versions come from this address of the own PC.
    pub update_from: Option<String>,
    /// Say which build this is, then quit. An update asks it of the new
    /// program before that takes the place of the old one.
    pub check: bool,
    /// Given by a new version that did not start to the one before it.
    pub went_back: bool,
}

/// Given by Nexis to itself when it starts again after a failed start.
pub const ATTEMPT_OPTION: &str = "--attempt=";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Crash {
    /// Panic a second after the window opened.
    Open,
    /// The same, after typing into the Word document and leaving autosave
    /// time to keep a copy.
    Edited,
    /// Fail like a missing graphics device, on the first try only.
    Once,
    /// The same on every try.
    Start,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FakeAi {
    /// A key is saved and a model chosen.
    Ready,
    /// No key and no model yet.
    Empty,
    /// The real OpenRouter, with the key the system's credential store
    /// holds under this account name. It is not saved as the user's own.
    Account(String),
}

impl Default for Options {
    fn default() -> Self {
        Self {
            start: Start::Home,
            stress: false,
            glyphs: GlyphMode::Atlas,
            timing: false,
            bench: None,
            fixed: false,
            font_size: None,
            fake_ai: None,
            ai_settings: false,
            ask: None,
            data_dir: None,
            open: None,
            attempt: 1,
            crash: None,
            startup_times: false,
            pdf_times: false,
            export: None,
            answer: None,
            model: None,
            update_from: None,
            check: false,
            went_back: false,
        }
    }
}

pub const USAGE: &str = "\
usage: nexis [FILE] [--word | --excel] [--data-dir=DIR] [--stress] [--glyphs=path|image|atlas] [--timing] [--bench[=FRAMES]] [--fixed] [--size=PX]
  FILE              open this file (.docx, .xlsx, .pptx or .pdf)
  --word, --excel   skip the start page; with the options below, measure the Word page
  --data-dir=DIR    keep settings, chats, recent files and recovery copies in DIR
The options below alone open the bare document window instead of the start page.
  --stress          open 10,000 generated paragraphs of English and Devanagari
  --glyphs=MODE     paint glyphs as GPU paths (path), as images we rasterise (image),
                    or from GPUI's glyph atlas (atlas, the default)
  --timing          print display-list and paint times for every frame
  --bench[=FRAMES]  paint FRAMES frames (default 300) scrolling down, print a summary, quit
  --fixed           paint a fixed display list instead of the editor
  --size=PX         font size in logical pixels (default 18)
For testing the AI chat without a key or a network:
  --fake-ai[=empty] answer from a local fake server; key and settings stay in memory
                    (=empty starts without a key or model; =account:NAME uses
                    the real OpenRouter, which costs money, with the key saved
                    in the Credential Manager under NAME)
  --ask=TEXT        with --fake-ai, send TEXT when the window opens
  --answer=OUT      with --ask, ask without a window about FILE (.pptx or .docx, as OUT is),
                    accept what is proposed, save it as PPTX and quit
  --model=ID        the model for --answer
  --ai-settings     with --fake-ai, open the AI settings when the window opens
  --startup-times   print how long each step up to the first drawn window took
  --pdf-times       print how fast the PDF FILE shows and scrolls, then quit
  --export=PDF      write FILE as a PDF and quit, without a window; a PDF FILE becomes
                    a Word document (.docx)
  --check           print the number of this build, then quit
  --update-from=URL look for new versions at http://127.0.0.1:PORT/ instead of GitHub";

pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Result<Options, String> {
    let mut o = Options::default();
    let mut measuring = false;
    for arg in args {
        if !arg.starts_with("--") {
            if o.open.is_some() {
                return Err(format!("open one file at a time: {arg}"));
            }
            o.open = Some(PathBuf::from(arg));
            continue;
        }
        measuring |= !(matches!(arg.as_str(), "--word" | "--excel")
            || arg.starts_with("--fake-ai")
            || arg.starts_with("--ask=")
            || arg == "--ai-settings"
            || arg.starts_with("--data-dir=")
            || arg.starts_with(ATTEMPT_OPTION)
            || arg == "--startup-times"
            || arg == "--pdf-times"
            || arg.starts_with("--export=")
            || arg.starts_with("--answer=")
            || arg.starts_with("--model=")
            || arg.starts_with("--update-from=")
            || arg == "--check"
            || arg == crate::updates::WENT_BACK
            || arg.starts_with("--crash"));
        let (name, value) = match arg.split_once('=') {
            Some((n, v)) => (n, Some(v)),
            None => (arg.as_str(), None),
        };
        match (name, value) {
            ("--word", None) | ("--excel", None) => {
                let start = if name == "--word" {
                    Start::Word
                } else {
                    Start::Excel
                };
                if o.start != Start::Home && o.start != start {
                    return Err("choose one of --word and --excel".into());
                }
                o.start = start;
            }
            ("--fake-ai", None) => o.fake_ai = Some(FakeAi::Ready),
            ("--fake-ai", Some("empty")) => o.fake_ai = Some(FakeAi::Empty),
            ("--fake-ai", Some(v)) if v.len() > 8 && v.starts_with("account:") => {
                o.fake_ai = Some(FakeAi::Account(v["account:".len()..].to_owned()));
            }
            ("--ask", Some(text)) if !text.trim().is_empty() => o.ask = Some(text.to_owned()),
            ("--ai-settings", None) => o.ai_settings = true,
            ("--data-dir", Some(dir)) if !dir.is_empty() => o.data_dir = Some(PathBuf::from(dir)),
            ("--attempt", Some(n)) => {
                o.attempt = n.parse().map_err(|_| format!("bad attempt: {arg}"))?;
            }
            ("--pdf-times", None) => o.pdf_times = true,
            ("--export", Some(to)) if !to.is_empty() => o.export = Some(PathBuf::from(to)),
            ("--answer", Some(to)) if !to.is_empty() => o.answer = Some(PathBuf::from(to)),
            ("--model", Some(id)) if !id.is_empty() => o.model = Some(id.to_owned()),
            ("--update-from", Some(from)) if from.starts_with("http://127.0.0.1:") => {
                o.update_from = Some(from.to_owned());
            }
            ("--check", None) => o.check = true,
            (crate::updates::WENT_BACK, None) => o.went_back = true,
            ("--startup-times", None) => o.startup_times = true,
            ("--crash", None) => o.crash = Some(Crash::Open),
            ("--crash", Some("edited")) => o.crash = Some(Crash::Edited),
            ("--crash", Some("once")) => o.crash = Some(Crash::Once),
            ("--crash", Some("start")) => o.crash = Some(Crash::Start),
            ("--stress", None) => o.stress = true,
            ("--timing", None) => o.timing = true,
            ("--fixed", None) => o.fixed = true,
            ("--glyphs", Some("path")) => o.glyphs = GlyphMode::Path,
            ("--glyphs", Some("image")) => o.glyphs = GlyphMode::Image,
            ("--glyphs", Some("atlas")) => o.glyphs = GlyphMode::Atlas,
            ("--bench", None) => o.bench = Some(300),
            ("--bench", Some(n)) => {
                let n: u32 = n.parse().map_err(|_| format!("bad frame count: {arg}"))?;
                o.bench = Some(n.max(1));
            }
            ("--size", Some(v)) => {
                let s: f32 = v.parse().map_err(|_| format!("bad size: {arg}"))?;
                if !(4.0..=200.0).contains(&s) {
                    return Err(format!("size out of range 4..200: {arg}"));
                }
                o.font_size = Some(s);
            }
            _ => return Err(format!("unknown option: {arg}")),
        }
    }
    if o.export.is_some() && o.open.is_none() {
        return Err("--export needs a file to open".into());
    }
    if o.answer.is_some() && o.ask.is_none() {
        return Err("--answer needs --ask".into());
    }
    if o.ask.is_some() && o.fake_ai.is_none() {
        return Err("--ask needs --fake-ai".into());
    }
    if o.ai_settings && o.fake_ai.is_none() {
        return Err("--ai-settings needs --fake-ai".into());
    }
    if o.fixed || (measuring && o.start == Start::Home) {
        o.start = Start::Bare;
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<Options, String> {
        parse(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn defaults() {
        let o = p(&[]).unwrap();
        assert_eq!(o, Options::default());
        assert_eq!(o.start, Start::Home);
        assert_eq!(o.glyphs, GlyphMode::Atlas);
        assert!(!o.stress && !o.timing && o.bench.is_none());
    }

    #[test]
    fn all_options() {
        let o = p(&[
            "--stress",
            "--glyphs=image",
            "--timing",
            "--bench=50",
            "--size=24",
        ])
        .unwrap();
        assert!(o.stress && o.timing);
        assert_eq!(o.start, Start::Bare);
        assert_eq!(o.glyphs, GlyphMode::Image);
        assert_eq!(o.bench, Some(50));
        assert_eq!(o.font_size, Some(24.0));
        assert_eq!(p(&["--glyphs=path"]).unwrap().glyphs, GlyphMode::Path);
        assert_eq!(p(&["--glyphs=atlas"]).unwrap().glyphs, GlyphMode::Atlas);
        assert_eq!(p(&["--bench"]).unwrap().bench, Some(300));
    }

    #[test]
    fn a_trial_of_an_update_opens_the_usual_window() {
        let from = "http://127.0.0.1:8123/";
        let o = p(&[
            "--data-dir=C:\\trial",
            &format!("--update-from={from}"),
            "--went-back",
        ]);
        let o = o.unwrap();
        assert_eq!(o.start, Start::Home);
        assert_eq!(o.update_from.as_deref(), Some(from));
        assert!(o.went_back && !o.check);
        assert!(p(&["--check"]).unwrap().check);
    }

    #[test]
    fn rejects_bad_input() {
        assert!(p(&["--glyphs=svg"]).is_err());
        assert!(p(&["--glyphs"]).is_err());
        assert!(p(&["--stress=1"]).is_err());
        assert!(p(&["--bench=x"]).is_err());
        assert!(p(&["--size=0"]).is_err());
        assert!(p(&["a.xlsx", "b.xlsx"]).is_err());
        assert!(p(&["--data-dir="]).is_err());
        assert!(p(&["--update-from=https://example.org/"]).is_err());
        assert!(p(&["--word", "--excel"]).is_err());
    }

    #[test]
    fn measuring_alone_opens_the_bare_window() {
        for opt in [
            "--stress",
            "--timing",
            "--bench",
            "--glyphs=path",
            "--size=12",
        ] {
            assert_eq!(p(&[opt]).unwrap().start, Start::Bare, "{opt}");
        }
        assert_eq!(p(&["--word"]).unwrap().start, Start::Word);
        assert_eq!(p(&["--excel", "--excel"]).unwrap().start, Start::Excel);
        let o = p(&["--stress", "--word", "--bench=5"]).unwrap();
        assert_eq!((o.start, o.stress, o.bench), (Start::Word, true, Some(5)));
        // The fixed display list has no page.
        assert_eq!(p(&["--word", "--fixed"]).unwrap().start, Start::Bare);
    }

    #[test]
    fn a_file_and_a_data_folder() {
        let o = p(&[r"C:\काम\Budget.xlsx", r"--data-dir=D:\test data"]).unwrap();
        assert_eq!(o.open, Some(PathBuf::from(r"C:\काम\Budget.xlsx")));
        assert_eq!(o.data_dir, Some(PathBuf::from(r"D:\test data")));
        // Neither turns the start page into the measuring window.
        assert_eq!(o.start, Start::Home);
    }

    #[test]
    fn start_and_crash_options_keep_the_start_page() {
        let o = p(&["--crash=once", "--attempt=2", "--startup-times"]).unwrap();
        assert_eq!((o.crash, o.attempt), (Some(Crash::Once), 2));
        assert!(o.startup_times);
        assert_eq!(o.start, Start::Home);
        assert_eq!(p(&["--crash"]).unwrap().crash, Some(Crash::Open));
        assert!(p(&["--crash=never"]).is_err());
        assert!(p(&["--attempt=x"]).is_err());
    }

    #[test]
    fn fake_ai_options() {
        let o = p(&["--excel", "--fake-ai", "--ask=Add a total"]).unwrap();
        assert_eq!(o.start, Start::Excel);
        assert_eq!(o.fake_ai, Some(FakeAi::Ready));
        assert_eq!(o.ask.as_deref(), Some("Add a total"));
        assert_eq!(
            p(&["--fake-ai=empty"]).unwrap().fake_ai,
            Some(FakeAi::Empty)
        );
        assert_eq!(p(&["--fake-ai"]).unwrap().start, Start::Home);
        assert!(p(&["--ask=hello"]).is_err());
        assert!(p(&["--fake-ai=other"]).is_err());
        assert!(p(&["--fake-ai=account:"]).is_err());
        assert_eq!(
            p(&["--fake-ai=account:test-key"]).unwrap().fake_ai,
            Some(FakeAi::Account("test-key".into()))
        );
        let o = p(&["--excel", "--fake-ai", "--ai-settings"]).unwrap();
        assert!(o.ai_settings);
        assert_eq!(o.start, Start::Excel);
        assert!(p(&["--ai-settings"]).is_err());
    }
}
