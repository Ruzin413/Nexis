//! Putting a new program in the place of the one that runs, and the old one
//! back if the new one does not start.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

use crate::Error;

/// Beside the program, as the installer leaves it.
const UNINSTALLER: &str = "Uninstall.exe";
/// The program that was downloaded.
pub(crate) const NEW: &str = "nexis-new.exe";
/// The one before, until the new one has started well.
const OLD: &str = "nexis-old.exe";
/// A new one that did not start.
const BAD: &str = "nexis-bad.exe";
const LOCK: &str = "nexis-update.lock";
/// In the data folder: a new program is to show that it starts.
const NOTE: &str = "update.json";
/// In the data folder: the build that is not to be offered again.
const SKIP: &str = "update-skip.txt";
/// A lock as old as this was left by a Nexis that ended.
const LOCK_AGE: Duration = Duration::from_secs(3600);
/// A download may wait as long as this for its Nexis to be closed.
const NEW_AGE: Duration = Duration::from_secs(48 * 3600);
/// How often a new program may start without showing a window.
const TRIES: u32 = 2;
/// How long a new program may take to say which one it is.
const ANSWER_TIME: Duration = Duration::from_secs(60);

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Note {
    /// The build that has to start.
    build: u32,
    program: PathBuf,
    tries: u32,
}

/// Whether the installer put the program there and it can be exchanged.
pub fn is_installed(program: &Path) -> bool {
    let Some(folder) = program.parent() else {
        return false;
    };
    if !folder.join(UNINSTALLER).is_file() {
        return false;
    }
    // Whether files can be made there shows only when one is.
    let trial = folder.join(format!("nexis-trial-{}", std::process::id()));
    let can_write = File::create(&trial).is_ok();
    let _ = fs::remove_file(&trial);
    can_write
}

/// Held by the one Nexis that updates.
#[derive(Debug)]
pub struct Lock(PathBuf);

impl Lock {
    pub fn take(folder: &Path) -> Result<Self, Error> {
        let path = folder.join(LOCK);
        for _ in 0..2 {
            match File::create_new(&path) {
                Ok(_) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if !is_older(&path, LOCK_AGE) {
                        return Err(Error::Busy);
                    }
                    let _ = fs::remove_file(&path);
                }
                Err(e) => return Err(e.into()),
            }
        }
        Err(Error::Busy)
    }
}

/// `false` if its age cannot be told.
fn is_older(file: &Path, than: Duration) -> bool {
    let made = fs::metadata(file).and_then(|own| own.modified());
    let age = made
        .ok()
        .and_then(|at| SystemTime::now().duration_since(at).ok());
    age.is_some_and(|age| age > than)
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// What a program says to `--check`: one line with its build.
pub fn answer(build: u32) -> String {
    format!("nexis build {build}")
}

/// Asks a program for its build, without a window. A file that is broken, or
/// for another Windows, gives none.
fn build_of(program: &Path) -> Option<u32> {
    let mut command = Command::new(program);
    command.arg("--check").stdin(Stdio::null());
    command.stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = command.spawn().ok()?;
    let began = Instant::now();
    let status = loop {
        match child.try_wait().ok()? {
            Some(status) => break status,
            None if began.elapsed() > ANSWER_TIME => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    let mut said = String::new();
    std::io::Read::read_to_string(&mut child.stdout.take()?, &mut said).ok()?;
    let line = said.trim();
    let build: u32 = line.rsplit(' ').next()?.parse().ok()?;
    (status.success() && line == answer(build)).then_some(build)
}

fn write_note(data: &Path, note: &Note) -> Result<(), Error> {
    fs::create_dir_all(data)?;
    let part = data.join(format!("{NOTE}.part"));
    let mut file = File::create(&part)?;
    let text = serde_json::to_vec(note).map_err(|_| Error::Damaged)?;
    file.write_all(&text)?;
    file.sync_all()?;
    fs::rename(&part, data.join(NOTE))?;
    Ok(())
}

fn read_note(data: &Path) -> Option<Note> {
    serde_json::from_slice(&fs::read(data.join(NOTE)).ok()?).ok()
}

/// Puts `from` in the place of `program`, which goes on under the name `kept`.
/// There is a whole program at each moment, also when the power fails.
fn swap(from: &Path, program: &Path, kept: &Path) -> Result<(), Error> {
    remove(kept)?;
    // A second name for the old one, then the new one takes its first name in
    // one step. Windows allows that while the old one runs.
    if fs::hard_link(program, kept).is_ok() {
        if fs::rename(from, program).is_ok() {
            return Ok(());
        }
        fs::remove_file(kept).or_else(|_| fs::rename(kept, unused(kept)))?;
    }
    // A disk that has no second names, such as a stick.
    fs::rename(program, kept)?;
    if let Err(error) = fs::rename(from, program) {
        fs::rename(kept, program)?;
        return Err(error.into());
    }
    Ok(())
}

/// Takes a file away; one that still runs only gets another name.
fn remove(file: &Path) -> Result<(), Error> {
    if !file.exists() || fs::remove_file(file).is_ok() {
        return Ok(());
    }
    fs::rename(file, unused(file))?;
    Ok(())
}

/// A name beside `file` that nothing has.
fn unused(file: &Path) -> PathBuf {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let mut names = (1..).map(|n| file.with_file_name(format!("{stem}-{n}.exe")));
    names.find(|name| !name.exists()).unwrap_or_default()
}

/// Puts the program that was downloaded in the place of `program`. `data` is
/// the folder for the note. If another Nexis has done so already, there is
/// nothing to do. Call it with the lock held.
pub fn exchange(program: &Path, new: &Path, build: u32, data: &Path) -> Result<(), Error> {
    let done = exchange_with(program, new, build, data, build_of);
    let _ = fs::remove_file(new);
    done
}

fn exchange_with(
    program: &Path,
    new: &Path,
    build: u32,
    data: &Path,
    build_of: impl Fn(&Path) -> Option<u32>,
) -> Result<(), Error> {
    if build_of(program).is_some_and(|there| there >= build) {
        return Ok(());
    }
    if !new.is_file() {
        return Err(Error::NotThere);
    }
    if build_of(new) != Some(build) {
        return Err(Error::DoesNotRun);
    }
    let note = Note {
        build,
        program: program.to_owned(),
        tries: 0,
    };
    // First the note: without it nobody would look after the new one.
    write_note(data, &note)?;
    let done = swap(new, program, &program.with_file_name(OLD));
    if done.is_err() {
        let _ = fs::remove_file(data.join(NOTE));
    }
    done
}

/// What a program that starts has to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// Go on as always.
    Usual,
    /// The first start of a new one: say so once a window stands.
    New,
    /// It did not start before. The old one is in its place again: start that
    /// and end. The build is not to be offered again.
    GoBack(u32),
}

/// To be asked at each start, before anything that can fail.
pub fn starting(program: &Path, build: Option<u32>, data: &Path) -> Start {
    let Some(mut note) = read_note(data) else {
        return Start::Usual;
    };
    if Some(note.build) != build || note.program != program {
        // The exchange did not come to its end, or somebody installed another
        // one. An older program that still runs leaves the note alone.
        if build.is_some_and(|build| build > note.build) {
            let _ = fs::remove_file(data.join(NOTE));
        }
        return Start::Usual;
    }
    note.tries += 1;
    if note.tries <= TRIES {
        let _ = write_note(data, &note);
        return Start::New;
    }
    let old = program.with_file_name(OLD);
    let _ = fs::remove_file(data.join(NOTE));
    if old.is_file() && swap(&old, program, &program.with_file_name(BAD)).is_ok() {
        skip(data, note.build);
        return Start::GoBack(note.build);
    }
    Start::Usual
}

/// Does not offer this build again.
pub fn skip(data: &Path, build: u32) {
    let _ = fs::write(data.join(SKIP), build.to_string());
}

/// The build that is not to be offered.
pub fn skipped(data: &Path) -> Option<u32> {
    let text = fs::read_to_string(data.join(SKIP)).ok()?;
    text.trim().parse().ok()
}

/// The new program has shown its window.
pub fn started_well(program: &Path, data: &Path) {
    let _ = fs::remove_file(data.join(NOTE));
    tidy(program, data);
}

/// Takes away what earlier updates left, except what still runs or is needed.
pub fn tidy(program: &Path, data: &Path) {
    if data.join(NOTE).exists() {
        return;
    }
    let Some(folder) = program.parent().filter(|own| !own.join(LOCK).exists()) else {
        return;
    };
    let Ok(files) = fs::read_dir(folder) else {
        return;
    };
    for file in files.flatten() {
        let name = file.file_name();
        let name = name.to_string_lossy();
        let stems = [OLD, BAD, NEW].map(|own| own.trim_end_matches(".exe"));
        let is_ours = stems.iter().any(|stem| name.starts_with(stem));
        // It may wait for its Nexis to be closed.
        let waits = name == NEW && !is_older(&file.path(), NEW_AGE);
        if is_ours && name.ends_with(".exe") && file.path() != program && !waits {
            let _ = fs::remove_file(file.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder with a program in it, and one for the data.
    struct Place(PathBuf);

    impl Place {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("nexis-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(folder.join("data")).unwrap();
            fs::write(folder.join("nexis.exe"), "build 1").unwrap();
            Self(folder)
        }

        fn program(&self) -> PathBuf {
            self.0.join("nexis.exe")
        }

        fn data(&self) -> PathBuf {
            self.0.join("data")
        }

        fn text(&self, name: &str) -> Option<String> {
            fs::read_to_string(self.0.join(name)).ok()
        }

        /// Puts the build `n` in place, as after a download.
        fn update(&self, n: u32) -> Result<(), Error> {
            let new = self.0.join(NEW);
            fs::write(&new, format!("build {n}")).unwrap();
            let build_of = |file: &Path| {
                let text = fs::read_to_string(file).ok()?;
                text.strip_prefix("build ")?.parse().ok()
            };
            exchange_with(&self.program(), &new, n, &self.data(), build_of)
        }

        fn starts(&self, build: u32) -> Start {
            starting(&self.program(), Some(build), &self.data())
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_new_program_takes_the_place_and_the_old_one_goes() {
        let own = Place::new("well");
        own.update(2).unwrap();
        assert_eq!(own.text("nexis.exe").as_deref(), Some("build 2"));
        assert_eq!(own.text(OLD).as_deref(), Some("build 1"));
        assert_eq!(own.text(NEW), None);
        // Until a window stands, the old one stays.
        tidy(&own.program(), &own.data());
        assert!(own.text(OLD).is_some());
        assert_eq!(own.starts(2), Start::New);
        started_well(&own.program(), &own.data());
        assert_eq!(own.text(OLD), None);
        assert_eq!(own.starts(2), Start::Usual);
        assert_eq!(own.text("nexis.exe").as_deref(), Some("build 2"));
    }

    #[test]
    fn a_program_that_does_not_start_gives_way_to_the_old_one() {
        let own = Place::new("back");
        own.update(2).unwrap();
        assert_eq!(own.starts(2), Start::New);
        assert_eq!(own.starts(2), Start::New);
        assert_eq!(own.starts(2), Start::GoBack(2));
        assert_eq!(own.text("nexis.exe").as_deref(), Some("build 1"));
        assert_eq!(own.starts(1), Start::Usual);
        assert_eq!(skipped(&own.data()), Some(2));
        tidy(&own.program(), &own.data());
        assert_eq!(own.text(BAD), None);
    }

    #[test]
    fn a_program_that_does_not_answer_is_not_put_in_place() {
        let own = Place::new("mute");
        let new = own.0.join(NEW);
        fs::write(&new, "nothing").unwrap();
        let mute = |_: &Path| None;
        let done = exchange_with(&own.program(), &new, 2, &own.data(), mute);
        assert!(matches!(done, Err(Error::DoesNotRun)));
        assert_eq!(own.text("nexis.exe").as_deref(), Some("build 1"));
        assert_eq!(own.starts(1), Start::Usual);
        // Files that are no programs give no build.
        assert_eq!(build_of(&new), None);
        // One that waits is not taken away, and one that is gone is said so.
        tidy(&own.program(), &own.data());
        assert!(new.is_file());
        fs::remove_file(&new).unwrap();
        let done = exchange_with(&own.program(), &new, 2, &own.data(), |_| Some(1));
        assert!(matches!(done, Err(Error::NotThere)));
    }

    #[test]
    fn one_that_is_there_already_stays() {
        let own = Place::new("twice");
        own.update(3).unwrap();
        started_well(&own.program(), &own.data());
        own.update(2).unwrap();
        assert_eq!(own.text("nexis.exe").as_deref(), Some("build 3"));
        assert_eq!(own.starts(3), Start::Usual);
    }

    #[test]
    fn an_exchange_that_broke_off_does_no_harm() {
        let own = Place::new("power");
        let note = Note {
            build: 2,
            program: own.program(),
            tries: 0,
        };
        // The power failed between the note and the exchange.
        write_note(&own.data(), &note).unwrap();
        for _ in 0..5 {
            assert_eq!(own.starts(1), Start::Usual);
        }
        assert_eq!(own.text("nexis.exe").as_deref(), Some("build 1"));
        // A damaged note is none, and one of a later program is over.
        fs::write(own.data().join(NOTE), "{").unwrap();
        assert_eq!(own.starts(2), Start::Usual);
        write_note(&own.data(), &note).unwrap();
        assert_eq!(own.starts(3), Start::Usual);
        assert!(read_note(&own.data()).is_none());
    }

    #[test]
    fn only_one_updates_at_a_time() {
        let own = Place::new("lock");
        let lock = Lock::take(&own.0).unwrap();
        assert!(matches!(Lock::take(&own.0), Err(Error::Busy)));
        drop(lock);
        assert!(Lock::take(&own.0).is_ok());
    }

    #[test]
    fn only_what_was_installed_is_exchanged() {
        let own = Place::new("where");
        assert!(!is_installed(&own.program()));
        fs::write(own.0.join(UNINSTALLER), "").unwrap();
        assert!(is_installed(&own.program()));
        assert_eq!(fs::read_dir(&own.0).unwrap().count(), 3);
    }
}
