//! A new version of Nexis takes over: unsaved work is asked about first, and
//! the files that are open come back in the new one.

use ed_ai_client::serde_json::json;
use ed_ui::updates::OfferEvent;

use super::*;
use crate::updates::{Updates, UpdatesEvent, Waiting};

/// What the next start opens, left by the one before it.
const REOPEN: &str = "app.reopen";
/// The new version starts at once: what is older than this was left by one
/// that never came.
const REOPEN_AGE: i64 = 10 * 60 * 1000;

/// Reads what is to be opened again, once.
fn take_reopen(store: &mut Store, now: i64) -> Vec<PathBuf> {
    let Some(left) = store.get_setting(REOPEN).ok().flatten() else {
        return Vec::new();
    };
    let _ = store.remove_setting(REOPEN);
    let age = now - left["time"].as_i64().unwrap_or_default();
    let files = left["files"]
        .as_array()
        .filter(|_| (0..REOPEN_AGE).contains(&age));
    let files = files.into_iter().flatten().filter_map(|f| f.as_str());
    let files = files.map(PathBuf::from).filter(|f| f.is_file());
    files.take(Kind::ALL.len() + 1).collect()
}

fn leave_reopen(store: &mut Store, files: &[PathBuf], now: i64) {
    let files: Vec<_> = files.iter().map(|f| f.to_string_lossy()).collect();
    let _ = store.set_setting(REOPEN, &json!({"time": now, "files": files}));
}

impl Files {
    /// New versions are looked for from now on, as the settings say.
    pub fn set_updates(
        &mut self,
        updates: Entity<Updates>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let look = self.prefs.look_for_updates;
        updates.update(cx, |updates, cx| updates.set_looks(look, cx));
        cx.subscribe(&updates, |this, _, event, cx| match event {
            UpdatesEvent::Look(look) => this.look_for_updates(*look, cx),
            UpdatesEvent::Line(line) => this.each_settings(cx, |settings, cx| {
                settings.set_update_line(line.clone(), cx)
            }),
        })
        .detach();
        self.updates = Some(updates);
        self.show_updates(window, cx);
    }

    fn each_settings(
        &self,
        cx: &mut Context<Self>,
        mut change: impl FnMut(&mut Settings, &mut Context<Settings>),
    ) {
        for open in &self.windows {
            let settings = open.shell().read(cx).settings();
            settings.update(cx, |settings, cx| change(settings, cx));
        }
    }

    /// The window that came last shows the card too.
    pub(super) fn show_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(updates), Some(open)) = (&self.updates, self.windows.last_mut()) else {
            return;
        };
        let card = updates.read(cx).card();
        let pressed = cx.subscribe_in(&card, window, |this, _, event, window, cx| {
            // All windows hear it; one does it.
            if *event == OfferEvent::Restart && this.is_front(window, cx) {
                this.restart(window, cx);
            }
        });
        open.keep(pressed);
        open.shell()
            .update(cx, |shell, cx| shell.set_update_card(card, cx));
        let settings = open.shell().read(cx).settings();
        settings.update(cx, |settings, cx| settings.set_about(about(true), cx));
    }

    /// The answer to the first question.
    fn look_for_updates(&mut self, look: bool, cx: &mut Context<Self>) {
        self.prefs.look_for_updates = Some(look);
        let prefs = self.prefs.clone();
        if let Ok(mut store) = self.store.lock() {
            let _ = preferences::save(&mut store, &prefs);
        }
        self.each_settings(cx, |settings, cx| {
            settings.set_preferences(prefs.clone(), cx)
        });
        self.follow_updates(cx);
    }

    pub(super) fn follow_updates(&self, cx: &mut Context<Self>) {
        let look = self.prefs.look_for_updates;
        if let Some(updates) = &self.updates {
            updates.update(cx, |updates, cx| updates.set_looks(look, cx));
        }
    }

    pub(super) fn look_now(&self, cx: &mut Context<Self>) {
        if let Some(updates) = &self.updates {
            updates.update(cx, |updates, cx| updates.look(true, cx));
        }
    }

    /// The files that are open, the one in front last.
    fn open_files(&self, cx: &App) -> Vec<PathBuf> {
        let front = self.shell.read(cx).kind();
        let others = Kind::ALL.into_iter().filter(|kind| *kind != front);
        // A PDF file is open beside the three.
        let mut kinds: Vec<_> = others.chain([front]).collect();
        if front != Kind::Pdf {
            kinds.insert(0, Kind::Pdf);
        }
        let paths = kinds.into_iter().filter_map(|kind| self.path(kind));
        paths.map(Path::to_owned).collect()
    }

    /// Opens what was open before the restart. False when there was none.
    pub(super) fn reopen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let files = match self.store.lock() {
            Ok(mut store) => take_reopen(&mut store, now_ms()),
            Err(_) => Vec::new(),
        };
        if files.is_empty() || self.working {
            return false;
        }
        self.working = true;
        cx.spawn_in(window, async move |this, cx| {
            for file in files {
                open_path(&this, file, None, cx).await;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.working = false;
                this.update_title(window, cx);
            });
        })
        .detach();
        true
    }

    /// Closes Nexis as the user would, puts the new version in place and
    /// starts it. "Cancel" at a question about unsaved work ends this.
    fn restart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let waiting = self
            .updates
            .as_ref()
            .and_then(|updates| updates.read(cx).waiting());
        let Some(waiting) = waiting.filter(|_| !self.working) else {
            return;
        };
        self.working = true;
        self.keep_habits(cx);
        cx.spawn_in(window, async move |this, cx| {
            restart(&this, waiting, cx).await;
            let _ = this.update(cx, |this, cx| {
                this.working = false;
                this.busy(None, cx);
            });
        })
        .detach();
    }
}

async fn restart(
    this: &WeakEntity<Files>,
    waiting: Waiting,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    if !confirm(this, cx, Leave::CloseWindow).await? {
        return None;
    }
    this.update(cx, |this, cx| {
        this.busy(Some("Putting the new version in place\u{2026}".into()), cx);
        this.updates
            .as_ref()?
            .update(cx, |updates, cx| updates.working(cx));
        Some(())
    })
    .ok()??;
    let program = waiting.clone();
    let done = cx
        .background_executor()
        .spawn(async move { program.put_in_place() })
        .await;
    this.update(cx, |this, cx| {
        if let Err(error) = done {
            let updates = this.updates.as_ref()?;
            updates.update(cx, |updates, cx| updates.failed(&error, cx));
            return None;
        }
        let files = this.open_files(cx);
        if let Ok(mut store) = this.store.lock() {
            leave_reopen(&mut store, &files, now_ms());
        }
        this.closed();
        waiting.start();
        cx.quit();
        Some(())
    })
    .ok()?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_opened_again_once_and_soon() {
        let folder = std::env::temp_dir().join(format!("nexis-reopen-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let files = ["पत्र.docx", "sums.xlsx"].map(|name| folder.join(name));
        for file in &files {
            std::fs::write(file, "x").unwrap();
        }
        let mut store = Store::in_memory().unwrap();
        assert!(take_reopen(&mut store, 5).is_empty());

        leave_reopen(&mut store, &files, 1_000);
        assert_eq!(take_reopen(&mut store, 2_000), files);
        assert!(take_reopen(&mut store, 2_000).is_empty());

        leave_reopen(&mut store, &files, 1_000);
        assert!(take_reopen(&mut store, 1_000 + REOPEN_AGE).is_empty());

        std::fs::remove_file(&files[0]).unwrap();
        leave_reopen(&mut store, &files, 1_000);
        assert_eq!(take_reopen(&mut store, 2_000), files[1..]);
        let _ = std::fs::remove_dir_all(folder);
    }
}
