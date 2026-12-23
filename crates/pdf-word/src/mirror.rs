//! Books have a wider margin on the inner side of each page: left on one, right
//! on the next. All pages are moved to the margin of the first ones, so that
//! the text is not indented on every second page.

use std::collections::HashMap;

use crate::layout::{Boxed, Float, Line, Parts, Thing};
use crate::page::Area;

/// Where most lines of a page start, if most start at one place.
fn left_of(page: &Parts) -> Option<f32> {
    let mut counts: HashMap<i32, usize> = HashMap::new();
    for line in &page.lines {
        *counts.entry((line.x0 * 2.0).round() as i32).or_default() += 1;
    }
    let (at, count) = counts.into_iter().max_by_key(|(at, count)| (*count, -at))?;
    (count >= 4 && count * 5 >= page.lines.len() * 2).then_some(at as f32 / 2.0)
}

/// The place that nearly all of them have.
fn common(places: &[f32]) -> Option<f32> {
    let mut sorted = places.to_vec();
    sorted.sort_by(f32::total_cmp);
    let middle = *sorted.get(sorted.len() / 2)?;
    let near = sorted
        .iter()
        .filter(|at| (**at - middle).abs() < 1.5)
        .count();
    (places.len() >= 2 && near * 5 >= places.len() * 4).then_some(middle)
}

pub fn level(pages: &mut [Parts]) {
    let mut lefts = [Vec::new(), Vec::new()];
    for (index, page) in pages.iter().enumerate() {
        lefts[index % 2].extend(left_of(page));
    }
    let (Some(first), Some(second)) = (common(&lefts[0]), common(&lefts[1])) else {
        return;
    };
    let same_size = pages
        .windows(2)
        .all(|pair| (pair[0].width - pair[1].width).abs() < 1.0);
    let by = first - second;
    if by.abs() < 4.0 || by.abs() > pages[0].width * 0.15 || !same_size {
        return;
    }
    for page in pages.iter_mut().skip(1).step_by(2) {
        move_page(page, by);
    }
}

fn move_area(area: &mut Area, by: f32) {
    area.x0 += by;
    area.x1 += by;
}

fn move_line(line: &mut Line, by: f32) {
    line.x0 += by;
    line.x1 += by;
    for chunk in &mut line.chunks {
        chunk.x0 += by;
        chunk.x1 += by;
        chunk.second_word = chunk.second_word.map(|x| x + by);
    }
    for rule in line.rule.iter_mut().chain(&mut line.over) {
        rule.from += by;
        rule.to += by;
    }
}

fn move_box(boxed: &mut Boxed, by: f32) {
    move_area(&mut boxed.area, by);
    if boxed.turn == 0 {
        move_area(&mut boxed.inner, by);
        boxed.lines.iter_mut().for_each(|line| move_line(line, by));
    }
}

fn move_page(page: &mut Parts, by: f32) {
    page.lines.iter_mut().for_each(|line| move_line(line, by));
    for table in &mut page.tables {
        table.grid.xs.iter_mut().for_each(|x| *x += by);
        let lines = table.cells.iter_mut().flatten();
        lines.for_each(|line| move_line(line, by));
        table
            .shown
            .iter_mut()
            .for_each(|own| move_area(&mut own.1.area, by));
    }
    page.shown
        .iter_mut()
        .for_each(|own| move_area(&mut own.area, by));
    page.fills
        .iter_mut()
        .for_each(|own| move_area(&mut own.0, by));
    page.boxes.iter_mut().for_each(|own| move_box(own, by));
    for rule in &mut page.rules {
        rule.from += by;
        rule.to += by;
    }
    for Float { thing, .. } in &mut page.fixed {
        match thing {
            Thing::Boxed(boxed) => move_box(boxed, by),
            Thing::Shown(shown) => move_area(&mut shown.area, by),
            Thing::Table(_) => {}
        }
    }
}
