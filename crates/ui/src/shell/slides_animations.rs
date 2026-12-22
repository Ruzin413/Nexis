//! The Animations tab.

use gpui::{Context, Div, prelude::*};

use super::slides::{STARTS, SlideMenu, seconds};
use super::{Shell, column, group};
use crate::actions::{EffectStart, SlideCommand};

impl Shell {
    pub(super) fn animations_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        let s = self.slide_ribbon.state.clone();
        let effects = column()
            .gap_0p5()
            .child(self.slide_menu_if(
                s.shape_selected,
                "entrance",
                "play",
                "Entrance",
                SlideMenu::Entrance,
                cx,
            ))
            .child(self.slide_menu_if(
                s.shape_selected,
                "exit",
                "eye-off",
                "Exit",
                SlideMenu::Exit,
                cx,
            ));
        let animated = s.animation.is_some();
        let (start, time) = s.animation.unwrap_or((EffectStart::OnClick, 500));
        let start = STARTS.iter().find(|x| x.0 == start).map_or("", |x| x.1);
        let timing = column()
            .gap_0p5()
            .child(self.slide_menu_if(
                animated,
                "animation-start",
                "play",
                format!("Start: {start}"),
                SlideMenu::Start,
                cx,
            ))
            .child(self.slide_menu_if(
                animated,
                "animation-time",
                "history",
                format!("Duration {}", seconds(time)),
                SlideMenu::AnimationTime,
                cx,
            ));
        let order = column()
            .gap_0p5()
            .child(self.slide_button(
                "animation-pane",
                "panel-right",
                "Animation Pane",
                (true, s.animation_pane),
                SlideCommand::ToggleAnimationPane,
                cx,
            ))
            .child(self.slide_button(
                "animation-remove",
                "trash-2",
                "Remove",
                (animated, false),
                SlideCommand::RemoveAnimation,
                cx,
            ));
        bar.child(group("Animation", effects))
            .child(group("Timing", timing))
            .child(group("Order", order))
    }
}
