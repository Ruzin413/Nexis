mod common;

use common::bounds;
use ed_render::{PathCmd, Point, Rect};
use ed_shapes::{find_icons, icon, icon_groups, icons};

#[test]
fn every_icon_lies_in_its_square() {
    assert_eq!(icons().len(), 2212);
    assert_eq!(icon_groups().len(), 45);
    let frame = Rect::new(100.0, 0.0, 48.0, 24.0);
    for i in icons() {
        let p = i.paths(frame);
        assert_eq!(p.width, 2.0);
        let all = [p.lines, p.fills].concat();
        assert!(!all.is_empty(), "{}", i.name);
        let b = bounds(&all).unwrap();
        // The line itself is one unit wide on each side.
        let inside = b.x >= 112.9 && b.x + b.w <= 135.1 && b.y >= 0.9 && b.y + b.h <= 23.1;
        assert!(inside, "{}: {b:?}", i.name);
        assert!(
            i.groups
                .iter()
                .all(|g| usize::from(*g) < icon_groups().len())
        );
    }
}

#[test]
fn an_icon_is_drawn_as_in_its_file() {
    // <path d="M5 12h14"/><path d="M12 5v14"/>
    let p = |x, y| Point::new(x, y);
    let plus = icon("plus").unwrap().paths(Rect::new(0.0, 0.0, 24.0, 24.0));
    let lines = [
        PathCmd::MoveTo(p(5.0, 12.0)),
        PathCmd::LineTo(p(19.0, 12.0)),
        PathCmd::MoveTo(p(12.0, 5.0)),
        PathCmd::LineTo(p(12.0, 19.0)),
    ];
    assert_eq!(plus.lines, lines);
    let svg = icon("plus").unwrap().svg("#FF0000");
    assert!(
        svg.contains(r##"d="M5 12L19 12M12 5L12 19" fill="none" stroke="#FF0000""##),
        "{svg}"
    );
}

#[test]
fn icons_are_found_by_what_they_mean() {
    let names = |text: &str| -> Vec<&str> { find_icons(text).iter().map(|i| i.name).collect() };
    assert_eq!(names("house")[0], "house");
    assert!(names("home").contains(&"house"));
    // The plant, not the folders of a computer.
    assert!(
        names("tree")[0].starts_with("tree"),
        "{:?}",
        &names("tree")[..4]
    );
    assert_eq!(names("Arrow LEFT")[0], "arrow-left");
    assert!(names("calend").contains(&"calendar"));
    assert!(names("qqqq").is_empty());
    assert_eq!(names(" ").len(), icons().len());
    assert_eq!(icon("arrow-down-left").unwrap().label(), "Arrow down left");
}
