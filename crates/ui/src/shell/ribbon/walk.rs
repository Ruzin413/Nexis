//! Everything the ribbon can do now, as a list, so that a test can do each
//! of them. New buttons are in it by themselves; only the groups made before
//! [`Group`] had items are not.

use super::*;

/// A button, or an entry of the list below it.
#[derive(Clone)]
pub struct Step {
    pub tab: usize,
    /// "Insert › Pages › Page Break", or with the entry after that.
    pub name: String,
    /// The button's own name in the code.
    pub button: SharedString,
    what: What,
}

#[derive(Clone)]
enum What {
    Act(Act),
    /// Opens a picker or panel below the button.
    Open(Opens),
    /// Cannot be pressed now, for this reason.
    Not(&'static str),
}

const GREY: &str = "grey";

impl Step {
    pub fn event(&self) -> Option<&ShellEvent> {
        match &self.what {
            What::Act(Act::Event(event)) => Some(event),
            _ => None,
        }
    }

    /// The command for the sheet it sends.
    pub fn sheet(&self) -> Option<&SheetCommand> {
        match &self.what {
            What::Act(Act::Sheet(command)) => Some(command),
            _ => None,
        }
    }

    /// Why it cannot be pressed now.
    pub fn not(&self) -> Option<&'static str> {
        match self.what {
            What::Not(why) => Some(why),
            _ => None,
        }
    }

    pub fn opens(&self) -> bool {
        matches!(self.what, What::Open(_))
    }
}

impl Shell {
    /// Everything in every tab but File. The tab shown stays.
    pub fn steps(&mut self, cx: &mut Context<Self>) -> Vec<Step> {
        let shown = self.tab;
        let mut steps = Vec::new();
        for tab in self.ribbon_tabs() {
            if tab.id == 0 {
                continue;
            }
            self.tab = tab.id;
            let groups = self.tab_groups(cx);
            if groups.is_none() {
                steps.push(Step {
                    tab: tab.id,
                    name: format!("{} \u{203a} (all)", tab.name),
                    button: "old".into(),
                    what: What::Not("a tab drawn in the old way"),
                });
            }
            for group in groups.unwrap_or_default() {
                let place = format!("{} \u{203a} {}", tab.name, group.label);
                if let Some((act, _)) = &group.more {
                    steps.push(Step {
                        tab: tab.id,
                        name: format!("{place} \u{203a} (corner)"),
                        button: group.id.into(),
                        what: What::Act(act.clone()),
                    });
                }
                for item in &group.items {
                    match item {
                        Item::Button(b) => self.steps_of(b, tab.id, &place, &mut steps, cx),
                        Item::Rows(rows) => {
                            for small in rows.iter().flatten() {
                                let b = match small {
                                    Small::Button(b) => b,
                                    Small::Field(f) => &f.button,
                                    Small::Number(n) => {
                                        steps.push(Step {
                                            tab: tab.id,
                                            name: format!("{place} \u{203a} {}", n.button.label),
                                            button: "number".into(),
                                            what: What::Not("a field for a number"),
                                        });
                                        continue;
                                    }
                                };
                                self.steps_of(b, tab.id, &place, &mut steps, cx);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        self.tab = shown;
        steps
    }

    /// What the window shows beside the file: which buttons are on or grey,
    /// what the fields say, the status bar, messages and panes.
    pub fn showing(&mut self, window: &Window, cx: &mut Context<Self>) -> String {
        use std::fmt::Write;
        let shown = self.tab;
        let mut out = format!(
            "{:?} {:?} {} {} {:?}",
            self.pane().status,
            self.notice,
            self.chat_open,
            self.settings_open.is_some(),
            crate::pane::seen(window, cx),
        );
        for tab in self.ribbon_tabs() {
            if tab.id == 0 {
                continue;
            }
            self.tab = tab.id;
            let _ = write!(out, "\n{}", tab.name);
            for group in self.tab_groups(cx).unwrap_or_default() {
                for item in &group.items {
                    let one = |b: &Button| format!(" {}{}{}", b.label, b.on, b.enabled);
                    match item {
                        Item::Button(b) => out.push_str(&one(b)),
                        Item::Rows(rows) => {
                            for small in rows.iter().flatten() {
                                match small {
                                    Small::Button(b) => out.push_str(&one(b)),
                                    Small::Field(f) => {
                                        out.push_str(&one(&f.button));
                                        out.push_str(&f.value);
                                    }
                                    Small::Number(_) => {}
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        self.tab = shown;
        out
    }

    fn steps_of(
        &self,
        button: &Button,
        tab: usize,
        place: &str,
        steps: &mut Vec<Step>,
        cx: &mut Context<Self>,
    ) {
        let name = format!("{place} \u{203a} {}", button.label);
        let mut add = |name: String, what| {
            steps.push(Step {
                tab,
                name,
                button: button.id.into(),
                what,
            });
        };
        if !button.enabled {
            add(name, What::Not(GREY));
            return;
        }
        if let Some(act) = &button.act {
            add(name.clone(), What::Act(act.clone()));
        }
        match &button.drop {
            Some(Opens::List(list)) => {
                for entry in list(self, cx).entries {
                    let can = entry.can();
                    if let Some(act) = entry.act {
                        let what = if can { What::Act(act) } else { What::Not(GREY) };
                        add(format!("{name} \u{203a} {}", entry.label), what);
                    }
                }
            }
            Some(opens) => add(format!("{name} \u{203a} (list)"), What::Open(opens.clone())),
            None => {}
        }
    }

    /// Does what a click on it does.
    pub fn do_step(&mut self, step: &Step, window: &mut Window, cx: &mut Context<Self>) {
        self.close_drops(window, cx);
        self.tab = step.tab;
        match &step.what {
            What::Act(act) => self.choose(act, window, cx),
            What::Open(Opens::View(make)) => {
                let view = make(self, window, cx);
                window.focus(&view.focus, cx);
                self.ribbon.view = Some(view);
                self.ribbon.drop = Some(step.button.clone());
            }
            What::Open(Opens::Old(menu)) => {
                self.ribbon.size = (0, 0);
                self.menu = Some(menu.0);
            }
            What::Open(Opens::List(_)) | What::Not(_) => {}
        }
        cx.notify();
    }
}
