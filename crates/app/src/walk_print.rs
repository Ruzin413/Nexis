//! The print page in a real window: its preview comes, also when the page
//! measures its room anew and nothing else asks for another frame.

use super::*;

const DONE: &str = "THE PREVIEW IS THERE";

#[test]
fn the_print_page_shows_the_paper() {
    let program = std::env::current_exe().expect("this program");
    let out = std::process::Command::new(program)
        .args(["--exact", "walk::print::in_a_process_of_its_own"])
        .args(["--ignored", "--nocapture", "--test-threads=1"])
        .env("NEXIS_WALK_KIND", "print")
        .env("NEXIS_CLIPBOARD", "own")
        .output()
        .expect("it starts");
    let text = String::from_utf8_lossy(&out.stdout);
    let told = String::from_utf8_lossy(&out.stderr);
    assert!(text.contains(DONE), "{text}\n{told}");
}

#[test]
#[ignore = "the_print_page_shows_the_paper starts it"]
fn in_a_process_of_its_own() {
    if std::env::var("NEXIS_WALK_KIND").as_deref() != Ok("print") {
        return;
    }
    std::panic::set_hook(Box::new(|info| {
        eprintln!("{info}");
        std::process::exit(1);
    }));
    hidden(async |parts, window, cx| preview(parts, window, cx).await);
}

async fn preview(parts: Parts, window: AnyWindowHandle, cx: &mut AsyncApp) {
    let asked = window.update(cx, |_, window, cx| {
        parts.shell.update(cx, |s, cx| s.show_print(window, cx))
    });
    asked.expect("the window is there");
    let pane = cx.update(|cx| parts.files.read(cx).print_page());
    // The printers of the PC may take a while to answer.
    for _ in 0..500 {
        settle(window, cx).await;
        if cx.update(|cx| pane.read(cx).is_seen_with_printers()) {
            break;
        }
        let wait = Duration::from_millis(20);
        cx.background_executor().timer(wait).await;
    }
    let ready = cx.update(|cx| pane.read(cx).is_seen_with_printers());
    assert!(ready, "the page never showed its paper");

    // As it first opens, but with nobody else who asks for a frame: a wish
    // for one while this one is drawn is not heard.
    let heard = Arc::new(Mutex::new(0));
    let count = heard.clone();
    let _watch = cx.update(|cx| cx.observe(&pane, move |_, _| *count.lock().unwrap() += 1));
    let drawn = window.update(cx, |_, window, cx| {
        pane.update(cx, |p, _| p.forget_room());
        window.draw(cx).clear(cx);
    });
    drawn.expect("the window is there");
    assert_eq!(*heard.lock().unwrap(), 1, "no second frame is asked for");
    println!("{DONE}");
}
