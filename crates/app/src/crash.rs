//! No silent exits. A panic, or a start that fails, leaves a short report in
//! the data folder's `logs` and tells the user. A start that fails for the
//! graphics card's sake is tried again first.
//!
//! Reports never hold document text, keys or file contents. A panic message
//! can quote any of them, so only messages known to be harmless are kept, and
//! those only up to the first quoted value; the place in the source says the
//! rest.

use std::backtrace::Backtrace;
use std::fmt::Write as _;
use std::fs;
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Reports kept, newest first, and the size of each.
const KEEP: usize = 10;
const MAX_REPORT: usize = 24 * 1024;
const MAX_MESSAGE: usize = 400;

/// How often a start is tried, counting the first.
pub const ATTEMPTS: u32 = 3;
/// Left behind by a crash, for the next start to mention.
const MARK: &str = "crashed";
const SYSTEM: &str = if cfg!(windows) {
    "Windows"
} else {
    "the system"
};
/// Autosave writes a copy three seconds after the last change.
const LET_AUTOSAVE_FINISH: Duration = Duration::from_secs(5);

struct Setup {
    logs: Option<PathBuf>,
    attempt: u32,
}

static SETUP: OnceLock<Setup> = OnceLock::new();
static STARTED: AtomicBool = AtomicBool::new(false);
static TOLD: AtomicBool = AtomicBool::new(false);

/// Reports go to `data_dir`'s `logs` from now on. `attempt` counts from 1.
pub fn install(data_dir: Option<&Path>, attempt: u32) {
    let first = SETUP
        .set(Setup {
            logs: data_dir.map(|d| d.join("logs")),
            attempt,
        })
        .is_ok();
    if !first {
        return;
    }
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        before(info);
        on_panic(info);
    }));
}

/// The first window is up: from here on a failure is a crash, not a failed
/// start.
pub fn started() {
    STARTED.store(true, Ordering::Relaxed);
}

fn on_panic(info: &PanicHookInfo) {
    let thread = thread::current();
    let name = thread.name().unwrap_or("unnamed");
    let message = message_of(info);
    let place = info
        .location()
        .map(|l| format!("{}:{}", l.file(), l.line()))
        .unwrap_or_default();
    let starting = !STARTED.load(Ordering::Relaxed);
    let report = write_report(name, &place, &message, &Backtrace::force_capture());
    match name {
        // The main thread's panics end the process, some by unwinding and
        // some by an abort inside a window procedure, so all is done here.
        "main" => {
            if starting && is_platform_failure(&message) {
                retry_or_give_up(report);
            }
            mark();
            tell(&stopped_text(starting, report.as_deref()));
        }
        // GPUI's frame clock stops when the graphics card is lost for good.
        // The window would stay up frozen, so end it, after autosave had
        // its turn on the main thread, which still runs.
        "VSyncProvider" => {
            mark();
            thread::sleep(LET_AUTOSAVE_FINISH);
            tell(&stopped_text(false, report.as_deref()));
            std::process::exit(101);
        }
        // Other threads fail alone; their owners show that in the window.
        _ => {}
    }
}

/// The window could not be made. Tries again in a new process, or tells the
/// user and ends.
pub fn window_failed(why: &str) -> ! {
    let message = format!("window creation failed: {why}");
    let report = write_report("main", "", &keep_harmless(&message), &Backtrace::disabled());
    retry_or_give_up(report)
}

/// The command line made no sense: say so instead of ending in silence. A
/// program that called this one reads it, and needs no box on the screen.
pub fn bad_options(why: &str) -> ! {
    let words = format!("Nexis could not start: {why}");
    match is_read() {
        true => eprintln!("{words}"),
        false => tell(&words),
    }
    std::process::exit(2);
}

/// Whether what goes to the error output arrives somewhere. After a double
/// click there is none in Windows.
#[cfg(windows)]
fn is_read() -> bool {
    use std::os::windows::io::AsRawHandle;
    !std::io::stderr().as_raw_handle().is_null()
}

#[cfg(not(windows))]
fn is_read() -> bool {
    std::io::IsTerminal::is_terminal(&std::io::stderr())
}

/// Started where no window can be shown, as on a server.
#[cfg(target_os = "linux")]
pub fn no_screen() -> ! {
    tell("Nexis could not start: there is no screen here to show its window on.");
    std::process::exit(1);
}

fn retry_or_give_up(report: Option<PathBuf>) -> ! {
    let attempt = SETUP.get().map_or(ATTEMPTS, |s| s.attempt);
    if attempt < ATTEMPTS && start_again(attempt + 1) {
        std::process::exit(75);
    }
    tell(&format!(
        "Nexis could not start, because {SYSTEM} gave it no working graphics device or window. \
         It tried {attempt} times.\n\nRestarting the PC or updating the graphics driver usually \
         helps.{}",
        report_line(report.as_deref())
    ));
    std::process::exit(101);
}

/// Starts this program with the same options in a new process: the graphics
/// and window system of this one are in an unknown state.
fn start_again(attempt: u32) -> bool {
    let Ok(program) = std::env::current_exe() else {
        return false;
    };
    let mut command = Command::new(program);
    command
        .args(std::env::args_os().skip(1).filter(|a| {
            !a.to_string_lossy()
                .starts_with(crate::options::ATTEMPT_OPTION)
        }))
        .arg(format!("{}{attempt}", crate::options::ATTEMPT_OPTION));
    if attempt == ATTEMPTS {
        // Last try: without the newest way of showing a window.
        command.env("GPUI_DISABLE_DIRECT_COMPOSITION", "1");
    }
    #[cfg(target_os = "linux")]
    for name in crate::linux::DRIVERS {
        command.env_remove(name);
    }
    command.spawn().is_ok()
}

/// Gives a graphics card that is waking up some time before another try.
pub fn wait_before(attempt: u32) {
    match attempt {
        0 | 1 => {}
        2 => thread::sleep(Duration::from_millis(500)),
        _ => thread::sleep(Duration::from_secs(2)),
    }
}

/// GPUI's messages when the graphics device or the platform is not there.
fn is_platform_failure(message: &str) -> bool {
    message.starts_with("failed to initialize graphics")
        || message.starts_with("failed to initialize Windows platform")
}

fn message_of(info: &PanicHookInfo) -> String {
    let payload = info.payload();
    if let Some(literal) = payload.downcast_ref::<&'static str>() {
        // Written in the source, so it cannot hold anything of the user's.
        return cut(literal, MAX_MESSAGE).to_owned();
    }
    payload
        .downcast_ref::<String>()
        .map_or_else(|| LEFT_OUT.to_owned(), |m| keep_harmless(m))
}

const LEFT_OUT: &str = "(message left out: it may quote the document)";

/// A formatted message, if it is of a kind known not to hold the user's
/// text, up to its first quoted value.
fn keep_harmless(message: &str) -> String {
    const KNOWN: [&str; 10] = [
        "failed to initialize graphics",
        "failed to initialize Windows platform",
        "window creation failed",
        "Device lost",
        "index out of bounds",
        "range start index",
        "range end index",
        "slice index starts at",
        "cannot open an in-memory store",
        "start the autosave thread",
    ];
    if !KNOWN.iter().any(|k| message.starts_with(k)) {
        return LEFT_OUT.to_owned();
    }
    let end = message.find(['`', '"', '\'']).unwrap_or(message.len());
    cut(&message[..end], MAX_MESSAGE).trim_end().to_owned()
}

/// At most `max` bytes of `s`, ending between characters.
fn cut(s: &str, max: usize) -> &str {
    let mut end = max.min(s.len());
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn write_report(
    thread: &str,
    place: &str,
    message: &str,
    backtrace: &Backtrace,
) -> Option<PathBuf> {
    let setup = SETUP.get()?;
    let logs = setup.logs.as_deref()?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let text = report_text(
        now.as_secs(),
        setup.attempt,
        thread,
        place,
        message,
        // With addresses: a release has no symbols beside it, so they are
        // looked up later, counted from `main`.
        &format!("main at {:p}\n{backtrace:#}", crate::main as fn()),
        crate::files::folders::home()
            .as_deref()
            .and_then(Path::to_str),
    );
    fs::create_dir_all(logs).ok()?;
    let path = logs.join(format!(
        "{:013}-{}.txt",
        now.as_millis(),
        std::process::id()
    ));
    fs::write(&path, text).ok()?;
    prune(logs);
    Some(path)
}

fn report_text(
    unix: u64,
    attempt: u32,
    thread: &str,
    place: &str,
    message: &str,
    backtrace: &str,
    home: Option<&str>,
) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        "Nexis {}\ntime: {}\nstart attempt: {attempt}\nthread: {thread}\nplace: {place}\n\
         message: {message}\n\n{backtrace}",
        env!("CARGO_PKG_VERSION"),
        utc(unix),
    );
    // The profile folder's name is the user's name.
    if let Some(home) = home.filter(|h| h.len() > 3) {
        out = out.replace(home, "~");
    }
    cut(&out, MAX_REPORT).to_owned()
}

/// Deletes all but the newest reports. Names start with the time.
fn prune(logs: &Path) {
    let Ok(entries) = fs::read_dir(logs) else {
        return;
    };
    let mut reports: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "txt"))
        .collect();
    reports.sort();
    let extra = reports.len().saturating_sub(KEEP);
    for old in &reports[..extra] {
        let _ = fs::remove_file(old);
    }
}

/// `2026-12-22 07:03:31 UTC`.
fn utc(unix: u64) -> String {
    let (days, s) = (unix / 86_400, unix % 86_400);
    // Days to a date, counting years from March (Howard Hinnant's method).
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} UTC",
        s / 3_600,
        s / 60 % 60,
        s % 60
    )
}

fn mark() {
    if let Some(logs) = SETUP.get().and_then(|s| s.logs.as_deref()) {
        let _ = fs::create_dir_all(logs);
        let _ = fs::write(logs.join(MARK), "");
    }
}

/// Whether the last run crashed. Says so once.
pub fn take_mark() -> bool {
    SETUP
        .get()
        .and_then(|s| s.logs.as_deref())
        .is_some_and(|logs| fs::remove_file(logs.join(MARK)).is_ok())
}

fn stopped_text(starting: bool, report: Option<&Path>) -> String {
    let head = if starting {
        "Nexis could not start because of an error in the program."
    } else {
        "Nexis has to close because of an error in the program.\n\nWork that was not saved is \
         kept in recovery copies, made every few seconds. Start Nexis again to get it back."
    };
    format!("{head}{}", report_line(report))
}

fn report_line(report: Option<&Path>) -> String {
    report.map_or_else(String::new, |p| {
        format!(
            "\n\nA report without any of your text is in:\n{}",
            p.display()
        )
    })
}

/// Shows a message box, once per run. It belongs to a process of its own,
/// because this one is about to end or cannot show windows.
fn tell(text: &str) {
    eprintln!("{text}");
    if TOLD.swap(true, Ordering::Relaxed) {
        return;
    }
    show_box(text);
}

#[cfg(windows)]
fn show_box(text: &str) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const SCRIPT: &str = "Add-Type -AssemblyName System.Windows.Forms; \
        $o = New-Object System.Windows.Forms.Form; $o.TopMost = $true; \
        [void][System.Windows.Forms.MessageBox]::Show($o, $env:NEXIS_MESSAGE, 'Nexis', 'OK', 'Error')";
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let shell = Path::new(&system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let _ = Command::new(shell)
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("NEXIS_MESSAGE", text)
        // Or whoever reads the output of Nexis waits for the box to close.
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

/// With the first of the programs for this that the desktop has. Without any
/// the words are only where the program was started from.
#[cfg(not(windows))]
fn show_box(text: &str) {
    // `<` and `&` would be marks to zenity.
    let programs: [(&str, &[&str]); 3] = [
        (
            "zenity",
            &["--error", "--no-markup", "--title=Nexis", "--text"],
        ),
        ("kdialog", &["--title", "Nexis", "--error"]),
        ("xmessage", &["-center"]),
    ];
    for (program, args) in programs {
        let started = Command::new(program)
            .args(args)
            .arg(text)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if started.is_ok() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::testdir::TestDir;

    #[test]
    fn times_are_utc_dates() {
        assert_eq!(utc(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(utc(951_782_400), "2000-02-29 00:00:00 UTC");
        assert_eq!(utc(1_709_251_199), "2024-02-29 23:59:59 UTC");
        assert_eq!(utc(4_102_444_800), "2100-01-01 00:00:00 UTC");
    }

    #[test]
    fn messages_that_can_quote_the_document_are_left_out() {
        for secret in [
            "byte index 1 is not a char boundary; it is inside 'क' of `कखग salary`",
            "called `Result::unwrap()` on an `Err` value: Bad(\"salary\")",
            "assertion `left == right` failed\n  left: 5200\n right: 1",
            "cannot read salary",
        ] {
            assert_eq!(keep_harmless(secret), LEFT_OUT, "{secret}");
        }
        assert_eq!(
            keep_harmless("index out of bounds: the len is 3 but the index is 7"),
            "index out of bounds: the len is 3 but the index is 7"
        );
        assert_eq!(
            keep_harmless("failed to initialize graphics: bad `salary` device"),
            "failed to initialize graphics: bad"
        );
    }

    #[test]
    fn a_report_is_short_and_does_not_name_the_user() {
        let trace = "at C:\\Users\\Asha\\.cargo\\x.rs क ".repeat(3_000);
        let home = Some("C:\\Users\\Asha");
        let text = report_text(0, 2, "main", "a.rs:1", "m", &trace, home);
        assert!(text.len() <= MAX_REPORT);
        assert!(!text.contains("Asha"));
        assert!(text.contains("time: 1970-01-01") && text.contains("start attempt: 2"));
        assert!(text.contains(env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn only_the_newest_reports_stay() {
        let dir = TestDir::new("prune");
        for i in 0..15 {
            fs::write(dir.path().join(format!("{i:013}-1.txt")), "x").unwrap();
        }
        fs::write(dir.path().join("other.log"), "x").unwrap();
        prune(dir.path());
        let mut left: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(left.len(), KEEP + 1);
        assert_eq!(left[0], "0000000000005-1.txt");
        assert_eq!(left[KEEP], "other.log");
    }

    #[test]
    fn only_a_missing_graphics_device_is_tried_again() {
        assert!(is_platform_failure(
            "failed to initialize graphics: Creating DirectX devices"
        ));
        assert!(!is_platform_failure("index out of bounds"));
    }
}
