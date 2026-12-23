use super::*;
use std::time::Instant;

#[test]
fn a_path_becomes_an_address() {
    let path = Path::new(r"C:\Users\A B\फ#1.mp4");
    assert_eq!(address(path), "file:///C:/Users/A%20B/%E0%A4%AB%231.mp4");
}

#[test]
fn a_file_that_is_not_there_says_so() {
    let path = std::env::temp_dir().join("nexis-no-such-file.mp4");
    assert_eq!(Player::open(&path, true).err(), Some(Error::File));
}

/// How many pictures a second come through. `ED_PLAY_FILE` is the video.
#[test]
#[ignore = "measures; needs a video"]
fn speed_of_pictures() {
    let Some(path) = std::env::var_os("ED_PLAY_FILE") else {
        return;
    };
    let path = Path::new(&path);
    let t = Instant::now();
    let (info, still) = crate::still(path, 1000, (1920, 1080)).unwrap();
    let still = still.unwrap();
    println!(
        "still {}x{} of {info:?} after {:?}, first pixels {:?}",
        still.width,
        still.height,
        t.elapsed(),
        &still.pixels[..8]
    );
    for most in [(1920, 1080), (1280, 720), (640, 360)] {
        let player = Player::open(path, true).unwrap();
        player.fit(most);
        while player.state().unwrap() == State::Opening {
            std::thread::sleep(Duration::from_millis(2));
        }
        player.play();
        let mut times = Vec::new();
        let begin = Instant::now();
        while begin.elapsed() < Duration::from_secs(5) {
            if player.frame().is_some() {
                times.push(begin.elapsed());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let mut gaps: Vec<_> = times.windows(2).map(|w| w[1] - w[0]).collect();
        gaps.sort_unstable();
        println!(
            "{most:?}: {} pictures in 5 s, first after {:?}, gap in the middle {:?}, longest {:?}, player at {} ms",
            times.len(),
            times.first(),
            gaps.get(gaps.len() / 2),
            gaps.last(),
            player.at()
        );
    }
}
