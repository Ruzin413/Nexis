//! The presentation's Review tab.

use super::Shell;
use super::ribbon::{Button, Group};
use crate::actions::{SlideCommand, SlideReviewCommand, SlideReviewPane};

/// Whether the tab has a button that works: until then it is not shown.
pub(super) const READY: bool = true;

impl Shell {
    pub(super) fn slide_review_groups(&self) -> Vec<Group> {
        use SlideReviewCommand as R;
        let c = SlideCommand::Review;
        let s = &self.slide_ribbon.state.review;
        let on = |p| s.pane == Some(p);
        let checks = Group::new("checks", "Check", "accessibility").item(
            Button::new("accessibility", "accessibility", "Accessibility")
                .big()
                .letters("A1")
                .help(
                    "Find what is hard to follow for people who do not see well, and put it right.",
                )
                .on(on(SlideReviewPane::Accessibility))
                .does(c(R::Pane(SlideReviewPane::Accessibility))),
        );
        let comments = Group::new("comments", "Comments", "message-square").items([
            Button::new("new-comment", "message-square-plus", "New Comment")
                .big()
                .letters("C")
                .help("Write a remark about the slide or the selected shape.")
                .does(c(R::NewComment)),
            Button::new("delete-comment", "trash-2", "Delete")
                .letters("D")
                .help("Delete the chosen comment with its replies.")
                .enabled(s.chosen)
                .does(c(R::DeleteComment)),
            Button::new("previous-comment", "arrow-left", "Previous")
                .letters("V")
                .help("Go to the comment before, on any slide.")
                .enabled(s.comments)
                .does(c(R::GoToComment { back: true })),
            Button::new("next-comment", "arrow-right", "Next")
                .letters("N")
                .help("Go to the next comment, on any slide.")
                .enabled(s.comments)
                .does(c(R::GoToComment { back: false })),
            Button::new("show-comments", "message-square", "Show Comments")
                .letters("PP")
                .help("Show or hide the comments beside the slide.")
                .on(on(SlideReviewPane::Comments))
                .does(c(R::Pane(SlideReviewPane::Comments))),
        ]);
        vec![checks, comments]
    }
}
