//! Videos and sounds that play, in the slide show and on the slide in the
//! editor.

use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::Duration;

use ed_model::slides::{
    Clip, ClipCall, ClipSource, Presentation, ShapeId, SlideId, TransitionSound,
};
use ed_play::{Error, Frame, Info, Player, State};
use ed_slides::Due;
use gpui::{Image, ImageFormat, RenderImage, SvgRenderer};

/// A call that is this long over (milliseconds) when the slide comes was
/// carried out when it was there before.
const LONG_OVER: u32 = 1500;

/// The files of a presentation's media while they play: the system's player
/// reads from files only.
struct Files {
    folder: PathBuf,
    /// Held while one is written.
    writing: Mutex<()>,
}

impl Files {
    fn new() -> Self {
        let mut name = DefaultHasher::new();
        std::time::SystemTime::now().hash(&mut name);
        let name = format!("nexis-{}-{:x}", std::process::id(), name.finish());
        Files {
            folder: std::env::temp_dir().join(name),
            writing: Mutex::new(()),
        }
    }

    fn path(&self, key: &str, bytes: &[u8]) -> Result<PathBuf, Error> {
        let mut name = DefaultHasher::new();
        key.hash(&mut name);
        let end = key.rsplit_once('.').map_or("", |e| e.1);
        let plain = end.len() <= 5 && end.bytes().all(|b| b.is_ascii_alphanumeric());
        let end = if plain { end } else { "" };
        let path = self.folder.join(format!("{:x}.{end}", name.finish()));
        let _one = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        if !path.exists() {
            let written =
                std::fs::create_dir_all(&self.folder).and_then(|()| std::fs::write(&path, bytes));
            written.map_err(|_| Error::File)?;
        }
        Ok(path)
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        // The player lets go of its file a little after it is closed.
        let folder = std::mem::take(&mut self.folder);
        std::thread::spawn(move || {
            for _ in 0..20 {
                if !folder.exists() || std::fs::remove_dir_all(&folder).is_ok() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        });
    }
}

/// Where a linked file is. One on another computer or the internet is not
/// asked for by itself.
fn linked(path: &str, beside: Option<&Path>) -> Result<PathBuf, Error> {
    let far = path.contains("://") || path.starts_with("\\\\") || path.starts_with("//");
    let path = PathBuf::from(path);
    match beside {
        _ if far => Err(Error::File),
        _ if path.is_absolute() => Ok(path),
        Some(folder) => Ok(folder.join(path)),
        None => Err(Error::File),
    }
}

type Newest = Arc<Mutex<Option<Arc<RenderImage>>>>;

struct Playing {
    shape: ShapeId,
    clip: Arc<Clip>,
    coming: Option<mpsc::Receiver<Result<Arc<Player>, Error>>>,
    player: Option<Arc<Player>>,
    info: Option<Info>,
    /// It is to go on; without, it stands still.
    going: bool,
    /// It is at its end.
    over: bool,
    /// On how many slides it is still heard, this one included.
    slides: u32,
    /// Where to begin, from the start of what is left of it.
    from: u32,
    volume: f32,
    newest: Newest,
    picture: Option<Arc<RenderImage>>,
    problem: Option<Error>,
}

/// How loud a clip is at a moment, from 0 to 1. `length` is that of the
/// file, in milliseconds.
fn volume(clip: &Clip, at: u32, length: u32) -> f32 {
    if clip.mute {
        return 0.0;
    }
    let share = |ms: u32, time: u32| match time {
        0 => 1.0,
        _ => (ms as f32 / time as f32).min(1.0),
    };
    let left = end(clip, length).saturating_sub(at);
    let come = share(at.saturating_sub(clip.cut[0]), clip.fade[0]);
    let go = share(left, clip.fade[1]);
    clip.volume as f32 / 100_000.0 * come * go
}

/// Where a clip ends in its file.
fn end(clip: &Clip, length: u32) -> u32 {
    length.saturating_sub(clip.cut[1]).max(clip.cut[0])
}

/// A picture as GPUI shows it.
pub fn image(frame: Frame) -> Option<Arc<RenderImage>> {
    let header = format!(
        "P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n",
        frame.width, frame.height
    );
    let mut bytes = Vec::with_capacity(header.len() + frame.pixels.len());
    bytes.extend_from_slice(header.as_bytes());
    bytes.extend_from_slice(&frame.pixels);
    for p in bytes[header.len()..].chunks_exact_mut(4) {
        p.swap(0, 2);
        p[3] = 255;
    }
    let image = Image::from_bytes(ImageFormat::Pnm, bytes);
    image.to_image_data(SvgRenderer::new(Arc::new(()))).ok()
}

impl Playing {
    fn call(&mut self, call: ClipCall) {
        match call {
            ClipCall::Play(from) => {
                (self.from, self.going, self.over) = (from, true, false);
                if self.info.is_some() {
                    self.begin();
                }
            }
            ClipCall::Toggle if self.over => self.call(ClipCall::Play(0)),
            ClipCall::Toggle => {
                self.going = !self.going;
                if let Some(p) = self.player.as_ref().filter(|_| self.info.is_some()) {
                    if self.going { p.play() } else { p.pause() }
                }
            }
            ClipCall::Stop => {
                (self.going, self.over) = (false, true);
                if let Some(p) = &self.player {
                    p.pause();
                }
            }
        }
    }

    fn begin(&self) {
        let Some(p) = &self.player else { return };
        let from = self.clip.cut[0].saturating_add(self.from);
        if from > 0 || p.at() > 0 {
            p.seek(from);
        }
        if self.going {
            p.play();
        }
    }

    /// Takes what the player has to say. Whether something is new to see.
    fn follow(&mut self) -> bool {
        if self.problem.is_some() {
            return false;
        }
        let changed = self.look().unwrap_or_else(|e| {
            (self.problem, self.going, self.player) = (Some(e), false, None);
            true
        });
        let mut newest = self.newest.lock().unwrap_or_else(PoisonError::into_inner);
        let new = newest.take();
        let any = new.is_some();
        self.picture = new.or(self.picture.take());
        changed || any
    }

    /// Whether it just came to its end.
    fn look(&mut self) -> Result<bool, Error> {
        if let Some(coming) = &self.coming {
            match coming.try_recv() {
                Ok(player) => {
                    self.coming = None;
                    self.player = Some(player?);
                }
                Err(mpsc::TryRecvError::Empty) => return Ok(false),
                Err(mpsc::TryRecvError::Disconnected) => return Err(Error::NoPlayer),
            }
        }
        let Some(player) = self.player.clone() else {
            return Ok(false);
        };
        let (info, ended) = match player.state()? {
            State::Opening => return Ok(false),
            State::Ready(i) => (i, false),
            State::Ended(i) => (i, true),
        };
        if self.info.is_none() {
            self.info = Some(info);
            self.volume = volume(&self.clip, self.clip.cut[0], info.length);
            player.volume(self.volume);
            self.begin();
            return Ok(false);
        }
        if !self.going {
            return Ok(false);
        }
        let at = player.at();
        let end = match self.clip.cut[1] {
            0 => u32::MAX,
            _ => end(&self.clip, info.length),
        };
        if ended || at >= end {
            if self.clip.repeat {
                player.seek(self.clip.cut[0]);
                player.play();
                return Ok(false);
            }
            player.pause();
            (self.going, self.over) = (false, true);
            return Ok(true);
        }
        let loud = volume(&self.clip, at, info.length);
        if (loud - self.volume).abs() > 0.01 {
            self.volume = loud;
            player.volume(loud);
        }
        Ok(false)
    }
}

/// Which slide is there, and which time it is that a slide came.
type Visit = (SlideId, u64);

/// All that plays now.
#[derive(Default)]
pub struct Clips {
    files: Option<Arc<Files>>,
    all: Vec<Playing>,
    /// The sound a slide came with.
    sound: Option<Playing>,
    /// The calls of this slide that were carried out.
    done: HashSet<(Option<u32>, usize, usize)>,
    visit: Option<Visit>,
    /// Pictures come no larger than this many pixels.
    pub most: (u32, u32),
    /// The folder of the presentation, for files beside it.
    pub beside: Option<PathBuf>,
}

impl Clips {
    /// The slide shown, and what is to be done on it by now.
    pub fn go(
        &mut self,
        pres: &Presentation,
        visit: Visit,
        sound: Option<&TransitionSound>,
        due: &[Due],
    ) {
        if self.visit != Some(visit) {
            self.arrive(pres, sound);
            self.visit = Some(visit);
            self.done.clear();
            self.all.retain_mut(|p| {
                p.slides -= 1;
                p.slides > 0
            });
        }
        for d in due {
            if self.done.insert(d.key) && d.since < LONG_OVER {
                self.call(pres, visit.0, d.shape, d.call);
            }
        }
    }

    pub fn call(&mut self, pres: &Presentation, slide: SlideId, shape: ShapeId, call: ClipCall) {
        if let Some(p) = self.all.iter_mut().find(|p| p.shape == shape) {
            return p.call(call);
        }
        let from = match call {
            ClipCall::Play(from) => from,
            ClipCall::Toggle => 0,
            ClipCall::Stop => return,
        };
        let s = pres.slide(slide).and_then(|s| s.find_shape(shape));
        let Some(clip) = s.and_then(|s| s.clip()) else {
            return;
        };
        let new = self.playing(pres, shape, clip.clone(), from);
        self.all.push(new);
    }

    /// A slide came with this transition's sound, or without one.
    pub fn arrive(&mut self, pres: &Presentation, sound: Option<&TransitionSound>) {
        match sound {
            None => {}
            Some(TransitionSound::Stop) => self.sound = None,
            Some(TransitionSound::Play { media, repeat, .. }) => {
                let clip = Clip {
                    volume: 100_000,
                    repeat: *repeat,
                    ..Clip::new(true, ClipSource::Inside(media.clone()))
                };
                self.sound = Some(self.playing(pres, ShapeId(0), clip, 0));
            }
        }
    }

    fn playing(&mut self, pres: &Presentation, shape: ShapeId, clip: Clip, from: u32) -> Playing {
        let (tell, coming) = mpsc::channel();
        let newest = Newest::default();
        let path = self.path(pres, &clip);
        self.open(tell, newest.clone(), path);
        Playing {
            shape,
            slides: clip.slides.max(1),
            clip: Arc::new(clip),
            coming: Some(coming),
            player: None,
            info: None,
            going: true,
            over: false,
            from,
            volume: 0.0,
            newest,
            picture: None,
            problem: None,
        }
    }

    /// Finds the file of a clip, or writes it: not for the thread of a
    /// window.
    pub fn path(
        &mut self,
        pres: &Presentation,
        clip: &Clip,
    ) -> impl FnOnce() -> Result<PathBuf, Error> + Send + use<> {
        let files = self.files.get_or_insert_with(|| Arc::new(Files::new()));
        let files = files.clone();
        // A file, or the bytes to write into one.
        let source = match &clip.source {
            ClipSource::Inside(key) => match pres.media.get(key) {
                Some(m) => Ok(Err((key.clone(), m.bytes.clone()))),
                None => Err(Error::File),
            },
            ClipSource::Linked(path) => linked(path, self.beside.as_deref()).map(Ok),
        };
        move || match source? {
            Ok(path) => Ok(path),
            Err((key, bytes)) => files.path(&key, &bytes),
        }
    }

    /// Opens a file on a thread of its own, which then turns the pictures of
    /// a video into those of GPUI.
    fn open(
        &self,
        tell: mpsc::Sender<Result<Arc<Player>, Error>>,
        newest: Newest,
        path: impl FnOnce() -> Result<PathBuf, Error> + Send + 'static,
    ) {
        let most = match self.most {
            (0, _) | (_, 0) => (1920, 1080),
            most => most,
        };
        std::thread::spawn(move || {
            let player = path().and_then(|p| Player::open(&p, false));
            let player = player.map(Arc::new);
            if let Ok(p) = &player {
                p.fit(most);
            }
            let own = player.as_ref().ok().map(Arc::downgrade);
            if tell.send(player).is_err() {
                return;
            }
            let Some(own) = own else { return };
            while let Some(player) = own.upgrade() {
                match player.state() {
                    Err(_) => return,
                    Ok(State::Ready(i) | State::Ended(i)) if i.size.is_none() => return,
                    Ok(_) => {}
                }
                let frame = player.next_frame(Duration::from_millis(100));
                drop(player);
                if let Some(image) = frame.and_then(image) {
                    *newest.lock().unwrap_or_else(PoisonError::into_inner) = Some(image);
                }
            }
        });
    }

    /// Takes what is new from the players. Whether there is something new to
    /// see.
    pub fn follow(&mut self) -> bool {
        if let Some(p) = &mut self.sound {
            p.follow();
        }
        self.all.iter_mut().fold(false, |new, p| p.follow() | new)
    }

    /// Whether something plays or is about to.
    pub fn any(&self) -> bool {
        self.all.iter().chain(&self.sound).any(|p| p.going)
    }

    /// Whether the sound a slide came with plays or is about to.
    pub fn sounds(&self) -> bool {
        self.sound.as_ref().is_some_and(|p| p.going)
    }

    /// Whether a video plays.
    pub fn moves(&self) -> bool {
        let video = |p: &Playing| p.going && !p.clip.sound;
        self.all.iter().any(video)
    }

    pub fn plays(&self, shape: ShapeId) -> bool {
        self.all.iter().any(|p| p.shape == shape && p.going)
    }

    /// What a video shows now. At its end it keeps its last picture.
    pub fn picture(&self, shape: ShapeId) -> Option<&Arc<RenderImage>> {
        let p = self.all.iter().find(|p| p.shape == shape)?;
        p.picture.as_ref()
    }

    /// The pictures of all videos.
    pub fn pictures(&self) -> impl Iterator<Item = &Arc<RenderImage>> {
        self.all.iter().filter_map(|p| p.picture.as_ref())
    }

    /// The video that fills the screen.
    pub fn whole(&self) -> Option<&Arc<RenderImage>> {
        let whole = |p: &&Playing| p.clip.full_screen && !p.clip.sound && !p.over;
        self.all.iter().find(whole)?.picture.as_ref()
    }

    /// Why a clip does not play.
    pub fn problem(&self, shape: ShapeId) -> Option<String> {
        let p = self.all.iter().find(|p| p.shape == shape)?;
        p.problem.as_ref().map(Error::to_string)
    }

    /// Where a clip is and how long its file is, in milliseconds.
    pub fn at(&self, shape: ShapeId) -> Option<(u32, u32)> {
        let p = self.all.iter().find(|p| p.shape == shape)?;
        Some((p.player.as_ref()?.at(), p.info?.length))
    }

    pub fn stop(&mut self) {
        self.all.clear();
        self.sound = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip() -> Clip {
        Clip {
            volume: 50_000,
            cut: [1000, 500],
            fade: [200, 1000],
            ..Clip::new(true, ClipSource::Linked("a.mp3".into()))
        }
    }

    #[test]
    fn a_sound_comes_and_goes_slowly() {
        let c = clip();
        let near = |at, want: f32| {
            let v = volume(&c, at, 6000);
            assert!((v - want).abs() < 0.001, "{at}: {v}");
        };
        near(1000, 0.0);
        near(1100, 0.25);
        near(1200, 0.5);
        near(4000, 0.5);
        near(5000, 0.25);
        near(5500, 0.0);
        let silent = Clip { mute: true, ..c };
        assert_eq!(volume(&silent, 3000, 6000), 0.0);
        // More cut off than there is.
        assert_eq!(end(&silent, 1200), 1000);
    }

    #[test]
    fn a_file_far_away_is_not_asked_for() {
        let beside = Path::new(r"C:\slides");
        let near = linked("a.mp4", Some(beside));
        assert_eq!(near, Ok(PathBuf::from(r"C:\slides\a.mp4")));
        assert_eq!(linked("a.mp4", None), Err(Error::File));
        for far in [r"\\server\a.mp4", "https://a.org/a.mp4", "//server/a"] {
            assert_eq!(linked(far, Some(beside)), Err(Error::File), "{far}");
        }
    }

    #[test]
    fn a_picture_keeps_its_colors() {
        let frame = Frame {
            width: 2,
            height: 1,
            pixels: vec![1, 2, 3, 0, 4, 5, 6, 0],
        };
        let image = image(frame).unwrap();
        // GPUI has blue first, as the player does.
        assert_eq!(image.as_bytes(0), Some(&[1, 2, 3, 255, 4, 5, 6, 255][..]));
    }
}
