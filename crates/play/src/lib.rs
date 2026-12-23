//! Plays a sound or a video from a file with the player of the system.
//! Nothing is loaded before the first [`Player`] is made.

#[cfg(windows)]
mod system;
#[cfg(not(windows))]
#[path = "none.rs"]
mod system;

pub use system::Player;

use std::path::Path;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("This computer cannot play this kind of file.")]
    Kind,
    #[error("The file could not be read.")]
    File,
    #[cfg_attr(windows, error("The player of this computer does not answer."))]
    #[cfg_attr(
        not(windows),
        error("Nexis cannot play videos and sounds on Linux yet.")
    )]
    NoPlayer,
}

/// One picture of a video, 4 bytes a pixel: blue, green, red, alpha.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// What the file says of itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    /// Milliseconds.
    pub length: u32,
    /// Width and height in pixels; `None` for a sound.
    pub size: Option<(u32, u32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// The file is being opened.
    Opening,
    Ready(Info),
    /// It has played to its end.
    Ended(Info),
}

/// Whether this program must not make a sound: tests and windows nobody
/// sees set `NEXIS_SILENT`.
pub fn silent() -> bool {
    std::env::var_os("NEXIS_SILENT").is_some_and(|v| !v.is_empty() && v != "0")
}

/// The picture of a video at a moment in milliseconds, at most this large,
/// and what the file says of itself; no picture for a sound. Waits for the
/// file, so not for the thread of a window.
pub fn still(path: &Path, ms: u32, most: (u32, u32)) -> Result<(Info, Option<Frame>), Error> {
    const WAIT: Duration = Duration::from_millis(10);
    let player = Player::open(path, true)?;
    player.fit(most);
    let mut info = None;
    // Ten seconds at most.
    for _ in 0..1000 {
        match player.state()? {
            State::Opening => {}
            State::Ready(i) | State::Ended(i) => {
                if i.size.is_none() {
                    return Ok((i, None));
                }
                if info.is_none() {
                    info = Some(i);
                    player.seek(ms.min(i.length));
                }
                if let Some(frame) = player.frame() {
                    return Ok((i, Some(frame)));
                }
            }
        }
        std::thread::sleep(WAIT);
    }
    Err(Error::NoPlayer)
}

/// The largest size with the proportions of `size` inside `most`.
fn fitted(size: (u32, u32), most: (u32, u32)) -> (u32, u32) {
    let (w, h) = (f64::from(size.0.max(1)), f64::from(size.1.max(1)));
    let s = (f64::from(most.0) / w).min(f64::from(most.1) / h).min(1.0);
    let side = |v: f64| ((v * s).round() as u32).max(2);
    (side(w), side(h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_keeps_its_proportions() {
        assert_eq!(fitted((1920, 1080), (960, 960)), (960, 540));
        assert_eq!(fitted((640, 360), (1920, 1080)), (640, 360));
        assert_eq!(fitted((100, 4000), (10, 100)), (3, 100));
        assert_eq!(fitted((0, 0), (0, 0)), (2, 2));
    }
}
