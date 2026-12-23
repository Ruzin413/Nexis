use std::path::Path;
use std::time::Duration;

use crate::{Error, Frame, State};

/// There is no player here yet.
pub struct Player(());

impl Player {
    pub fn open(_: &Path, _: bool) -> Result<Player, Error> {
        Err(Error::NoPlayer)
    }
    pub fn state(&self) -> Result<State, Error> {
        Err(Error::NoPlayer)
    }
    pub fn play(&self) {}
    pub fn pause(&self) {}
    pub fn seek(&self, _: u32) {}
    pub fn at(&self) -> u32 {
        0
    }
    pub fn repeat(&self, _: bool) {}
    pub fn volume(&self, _: f32) {}
    pub fn fit(&self, _: (u32, u32)) {}
    pub fn frame(&self) -> Option<Frame> {
        None
    }
    pub fn next_frame(&self, _: Duration) -> Option<Frame> {
        None
    }
}
