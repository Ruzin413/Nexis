//! The media player of Windows. It reads the file while it plays, decodes
//! with the graphics card where it can, and gives each picture of a video to
//! a thread here, which copies it out.

use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use windows_media::Foundation::{TimeSpan, TypedEventHandler, Uri};
use windows_media::Graphics::DirectX::DirectXPixelFormat;
use windows_media::Graphics::Imaging::SoftwareBitmap;
use windows_media::Media::Core::MediaSource;
use windows_media::Media::Playback::{MediaPlayer, MediaPlayerError, MediaPlayerFailedEventArgs};
use windows_media::Media::VideoFrame;
use windows_media::Storage::Streams::{Buffer, DataReader};
use windows_media::core::{HSTRING, IInspectable, Result as Said};

use crate::{Error, Frame, Info, State, fitted};

/// What hears from the player.
type Heard<T = IInspectable> = TypedEventHandler<MediaPlayer, T>;

#[derive(Default)]
struct Now {
    info: Option<Info>,
    ended: bool,
    error: Option<Error>,
    /// The player has a picture that was not copied yet.
    waiting: bool,
    frame: Option<Frame>,
    most: (u32, u32),
    /// The player is gone.
    over: bool,
}

#[derive(Default)]
struct Shared {
    now: Mutex<Now>,
    changed: Condvar,
}

impl Shared {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut Now)) {
        change(&mut self.now());
        self.changed.notify_all();
    }
}

/// One file, open to be played.
pub struct Player {
    player: MediaPlayer,
    source: MediaSource,
    shared: Arc<Shared>,
}

/// Hundreds of nanoseconds in a millisecond.
const TICKS: i64 = 10_000;

fn address(path: &Path) -> String {
    let mut out = String::from("file:///");
    for b in path.to_string_lossy().bytes() {
        match b {
            b'\\' => out.push('/'),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b':' | b'.' | b'-' | b'_' => {
                out.push(char::from(b))
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn info(player: &MediaPlayer) -> Said<Info> {
    let session = player.PlaybackSession()?;
    let size = (session.NaturalVideoWidth()?, session.NaturalVideoHeight()?);
    let length = session.NaturalDuration()?.Duration / TICKS;
    Ok(Info {
        length: u32::try_from(length).unwrap_or(0),
        size: (size.0 > 0 && size.1 > 0).then_some(size),
    })
}

impl Player {
    /// Opens a file, at its beginning and standing still. `mute` plays it
    /// without a sound, as [`crate::silent`] does for all.
    pub fn open(path: &Path, mute: bool) -> Result<Player, Error> {
        if !path.is_file() {
            return Err(Error::File);
        }
        Self::start(path, mute || crate::silent()).map_err(|_| Error::NoPlayer)
    }

    fn start(path: &Path, mute: bool) -> Said<Player> {
        let shared = Arc::new(Shared::default());
        shared.now().most = (1920, 1080);
        let player = MediaPlayer::new()?;
        player.SetAutoPlay(false)?;
        player.SetIsMuted(mute)?;
        // Not one of the things the keys for music are for.
        player.CommandManager()?.SetIsEnabled(false)?;
        player.SetIsVideoFrameServerEnabled(true)?;
        let on = shared.clone();
        player.MediaOpened(&<Heard>::new(move |player, _| {
            let info = player.as_ref().map(info).and_then(Result::ok);
            on.change(|n| match info {
                Some(i) => n.info = Some(i),
                None => n.error = Some(Error::NoPlayer),
            });
            Ok(())
        }))?;
        let on = shared.clone();
        player.MediaEnded(&<Heard>::new(move |_, _| {
            on.change(|n| n.ended = true);
            Ok(())
        }))?;
        let on = shared.clone();
        player.MediaFailed(&Heard::<MediaPlayerFailedEventArgs>::new(move |_, why| {
            let why = why.as_ref().and_then(|w| w.Error().ok());
            on.change(|n| {
                n.error = Some(match why {
                    Some(MediaPlayerError::NetworkError) => Error::File,
                    _ => Error::Kind,
                })
            });
            Ok(())
        }))?;
        let on = shared.clone();
        player.VideoFrameAvailable(&<Heard>::new(move |_, _| {
            on.change(|n| n.waiting = true);
            Ok(())
        }))?;
        let source = MediaSource::CreateFromUri(&Uri::CreateUri(&HSTRING::from(address(path)))?)?;
        player.SetSource(&source)?;
        let (from, to) = (player.clone(), shared.clone());
        std::thread::spawn(move || copy_pictures(&from, &to));
        Ok(Player {
            player,
            source,
            shared,
        })
    }

    pub fn state(&self) -> Result<State, Error> {
        let now = self.shared.now();
        match (&now.error, now.info) {
            (Some(e), _) => Err(e.clone()),
            (None, None) => Ok(State::Opening),
            (None, Some(i)) if now.ended => Ok(State::Ended(i)),
            (None, Some(i)) => Ok(State::Ready(i)),
        }
    }

    // What the player refuses after this shows in its state.

    pub fn play(&self) {
        self.shared.now().ended = false;
        let _ = self.player.Play();
    }

    pub fn pause(&self) {
        let _ = self.player.Pause();
    }

    /// Milliseconds from the beginning of the file.
    pub fn seek(&self, ms: u32) {
        self.shared.now().ended = false;
        if let Ok(session) = self.player.PlaybackSession() {
            let _ = session.SetPosition(TimeSpan {
                Duration: i64::from(ms) * TICKS,
            });
        }
    }

    /// Where it is, in milliseconds.
    pub fn at(&self) -> u32 {
        let at = self.player.PlaybackSession().and_then(|s| s.Position());
        at.map_or(0, |t| u32::try_from(t.Duration / TICKS).unwrap_or(0))
    }

    /// Whether it starts over at the end.
    pub fn repeat(&self, on: bool) {
        let _ = self.player.SetIsLoopingEnabled(on);
    }

    /// From 0 to 1.
    pub fn volume(&self, volume: f32) {
        let _ = self.player.SetVolume(f64::from(volume.clamp(0.0, 1.0)));
    }

    /// Pictures come no larger than this.
    pub fn fit(&self, most: (u32, u32)) {
        self.shared.now().most = most;
    }

    /// The newest picture, once.
    pub fn frame(&self) -> Option<Frame> {
        self.shared.now().frame.take()
    }

    /// The same, waiting at most this long for one.
    pub fn next_frame(&self, wait: Duration) -> Option<Frame> {
        let now = self.shared.now();
        let changed = &self.shared.changed;
        let r = changed.wait_timeout_while(now, wait, |n| n.frame.is_none());
        r.unwrap_or_else(PoisonError::into_inner).0.frame.take()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.change(|n| n.over = true);
        let _ = self.player.Pause();
        let _ = self.player.Close();
        let _ = self.source.Close();
    }
}

/// Where the pictures of one size are copied through.
struct Way {
    size: (u32, u32),
    surface: VideoFrame,
    bytes: Buffer,
}

impl Way {
    fn new(size: (u32, u32)) -> Said<Way> {
        Ok(Way {
            size,
            surface: VideoFrame::CreateAsDirect3D11SurfaceBacked(
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                size.0 as i32,
                size.1 as i32,
            )?,
            bytes: Buffer::Create(size.0 * size.1 * 4)?,
        })
    }

    fn picture(&self, player: &MediaPlayer) -> Said<Frame> {
        let surface = self.surface.Direct3DSurface()?;
        player.CopyFrameToVideoSurface(&surface)?;
        let bitmap = SoftwareBitmap::CreateCopyFromSurfaceAsync(&surface)?.get()?;
        bitmap.CopyToBuffer(&self.bytes)?;
        bitmap.Close()?;
        let mut pixels = vec![0; self.size.0 as usize * self.size.1 as usize * 4];
        DataReader::FromBuffer(&self.bytes)?.ReadBytes(&mut pixels)?;
        Ok(Frame {
            width: self.size.0,
            height: self.size.1,
            pixels,
        })
    }
}

/// A film larger than this on a side is shown smaller.
const MOST: u32 = 8192;

fn copy_pictures(player: &MediaPlayer, shared: &Shared) {
    let mut way: Option<Way> = None;
    loop {
        let size = {
            let mut now = shared.now();
            while !now.over && !(now.waiting && now.info.is_some()) {
                now = shared
                    .changed
                    .wait(now)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            if now.over {
                return;
            }
            now.waiting = false;
            let most = (now.most.0.min(MOST), now.most.1.min(MOST));
            match now.info.and_then(|i| i.size) {
                Some(size) => fitted(size, most),
                None => return,
            }
        };
        if way.as_ref().is_none_or(|w| w.size != size) {
            way = Way::new(size).ok();
        }
        // One that could not be copied is left out; the next one follows.
        let picture = way.as_ref().map(|w| w.picture(player));
        if let Some(Ok(frame)) = picture {
            shared.change(|n| n.frame = Some(frame));
        }
    }
}

#[cfg(test)]
#[path = "system_tests.rs"]
mod tests;
