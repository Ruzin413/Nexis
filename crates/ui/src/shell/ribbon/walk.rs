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
}

impl Step {
    pub fn event(&self) -> Option<&ShellEvent> {
        match &self.what {
            What::Act(Act::Event(event)) => Some(event),
            _ => None,
        }
    }

    pub fn opens(&self) -> bool {
        matches!(self.what, What::Open(_))
    }
}

impl Shell {
    /// All that is not grey now, in every tab but File. The tab shown stays.
    pub fn steps(&mut self, cx: &mut Context<Self>) -> Vec<Step> {
        let shown = self.tab;
        let mut steps = Vec::new();
        for tab in self.ribbon_tabs() {
            if tab.id == 0 {
                continue;
            }
            self.tab = tab.id;
            for group in self.tab_groups(cx).unwrap_or_default() {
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
                                    // Its numbers are any: no list of them.
                                    Small::Number(_) => continue,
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

    fn steps_of(
        &self,
        button: &Button,
        tab: usize,
        place: &str,
        steps: &mut Vec<Step>,
        cx: &mut Context<Self>,
    ) {
        if !button.enabled {
            return;
        }
        let name = format!("{place} \u{203a} {}", button.label);
        let mut add = |name: String, what| {
            steps.push(Step {
                tab,
                name,
                button: button.id.into(),
                what,
            });
        };
        if let Some(act) = &button.act {
            add(name.clone(), What::Act(act.clone()));
        }
        match &button.drop {
            Some(Opens::List(list)) => {
                for entry in list(self, cx).entries {
                    if let (true, Some(act)) = (entry.can(), entry.act) {
                        add(format!("{name} \u{203a} {}", entry.label), What::Act(act));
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
            What::Open(Opens::Old(menu)) => self.menu = Some(menu.0),
            What::Open(Opens::List(_)) => {}
        }
        cx.notify();
    }
}
