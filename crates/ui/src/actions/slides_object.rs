//! What the tabs that come with a selected shape, picture, table, diagram or
//! chart of a slide know about it.

/// What is selected on the slide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideObject {
    /// Also a text box, a line and several objects together.
    Shape,
    Picture,
    /// A video or a sound.
    Clip,
    Table,
    Diagram,
    Chart,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlideObjectState {
    pub kind: Option<SlideObject>,
    /// Goes up when something was put on the slide or clicked twice: the
    /// ribbon goes to its tab then.
    pub opened: u64,
}
