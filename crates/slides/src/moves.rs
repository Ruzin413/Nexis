//! Plays an effect that is described by its markup: where the shape is, how
//! large, turned and colored at a moment.

use ed_model::doc::Color;
use ed_pptx::effects::{Act, Effect, Key, ToColor, Track, Trait};
use ed_render::{Item, Rect};

/// A shape's color on its way to another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tint {
    /// 0xRRGGBB.
    To(u32),
    /// Degrees around the color circle, and saturation and lightness, to add.
    By(f32, f32, f32),
}

/// How a shape shows at a moment of the slide show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    /// 0 to 1.
    pub alpha: f32,
    /// How far from its place, slide pixels.
    pub dx: f32,
    pub dy: f32,
    /// Times as wide and high, about its middle. Below zero it is mirrored.
    pub sx: f32,
    pub sy: f32,
    /// Degrees clockwise, about its middle.
    pub turn: f32,
    /// How far the top leans to the left, in heights.
    pub shear: f32,
    /// The transition that uncovers it, and how far it is.
    pub mask: Option<(&'static str, f32)>,
    /// Fill, lines and text: another color and how much of it.
    pub tints: [Option<(Tint, f32)>; 3],
}

impl Default for Shown {
    /// As it is on the slide.
    fn default() -> Shown {
        Shown {
            alpha: 1.0,
            dx: 0.0,
            dy: 0.0,
            sx: 1.0,
            sy: 1.0,
            turn: 0.0,
            shear: 0.0,
            mask: None,
            tints: [None; 3],
        }
    }
}

impl Shown {
    /// Without what is only left of counting.
    pub(crate) fn settled(mut self) -> Shown {
        let near = |v: &mut f32, to: f32, by: f32| {
            if (*v - to).abs() < by {
                *v = to;
            }
        };
        near(&mut self.dx, 0.0, 0.01);
        near(&mut self.dy, 0.0, 0.01);
        near(&mut self.sx, 1.0, 1e-4);
        near(&mut self.sy, 1.0, 1e-4);
        near(&mut self.alpha, 1.0, 1e-4);
        self.turn %= 360.0;
        near(&mut self.turn, 0.0, 1e-3);
        self
    }

    /// Only moved and see-through.
    pub fn is_simple(&self) -> bool {
        let moved = Shown {
            alpha: self.alpha,
            dx: self.dx,
            dy: self.dy,
            ..Shown::default()
        };
        *self == moved
    }
}

/// The names of masks in the file, and the transitions that look the same.
const MASKS: [(&str, &str); 38] = [
    // These say where it begins, the transitions where they go.
    ("wipe(up)", "wipe dir=d"),
    ("wipe(down)", "wipe dir=u"),
    ("wipe(left)", "wipe dir=r"),
    ("wipe(right)", "wipe dir=l"),
    ("blinds(horizontal)", "blinds dir=horz"),
    ("blinds(vertical)", "blinds dir=vert"),
    ("box(in)", "zoom dir=in"),
    ("box(out)", "zoom dir=out"),
    ("checkerboard(across)", "checker dir=horz"),
    ("checkerboard(down)", "checker dir=vert"),
    ("circle(in)", "circle dir=in"),
    ("circle(out)", "circle dir=out"),
    ("circle", "circle"),
    ("diamond(in)", "diamond dir=in"),
    ("diamond(out)", "diamond dir=out"),
    ("diamond", "diamond"),
    ("plus(in)", "plus dir=in"),
    ("plus(out)", "plus dir=out"),
    ("plus", "plus"),
    ("dissolve", "dissolve"),
    ("randombar(horizontal)", "randomBar dir=horz"),
    ("randombar(vertical)", "randomBar dir=vert"),
    ("barn(inVertical)", "split orient=vert dir=in"),
    ("barn(inHorizontal)", "split orient=horz dir=in"),
    ("barn(outVertical)", "split orient=vert dir=out"),
    ("barn(outHorizontal)", "split orient=horz dir=out"),
    ("strips(downLeft)", "strips dir=ld"),
    ("strips(downRight)", "strips dir=rd"),
    ("strips(upLeft)", "strips dir=lu"),
    ("strips(upRight)", "strips dir=ru"),
    ("wedge", "wedge"),
    ("wheel(1)", "wheel spokes=1"),
    ("wheel(2)", "wheel spokes=2"),
    ("wheel(3)", "wheel spokes=3"),
    ("wheel(4)", "wheel spokes=4"),
    ("wheel(8)", "wheel spokes=8"),
    ("slide(fromBottom)", "push dir=u"),
    ("slide(fromLeft)", "push dir=r"),
];

/// What stays of a shape that a mask takes away, as the mask that would
/// bring it: what `up` takes from the bottom, `down` brings.
fn opposite(key: &'static str) -> &'static str {
    let Some((name, setting)) = key.rsplit_once('=') else {
        return key;
    };
    let other = match setting {
        "u" => "d",
        "d" => "u",
        "l" => "r",
        "r" => "l",
        "in" => "out",
        "out" => "in",
        "ld" => "ru",
        "ru" => "ld",
        "rd" => "lu",
        "lu" => "rd",
        _ => return key,
    };
    let is = |k: &str| k.strip_suffix(other).and_then(|k| k.strip_suffix('=')) == Some(name);
    MASKS.iter().find(|m| is(m.1)).map_or(key, |m| m.1)
}

/// A shape's middle and size in widths and heights of the slide.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Place {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

/// Reads formulas such as `#ppt_y-sin(pi*$)/3`.
struct Formula<'a> {
    rest: &'a [u8],
    /// Where the shape belongs, and where it was as the effect began.
    home: Place,
    now: Place,
    /// `$`
    at: f32,
    depth: usize,
}

impl Formula<'_> {
    fn next(&mut self) -> Option<u8> {
        self.rest = self.rest.trim_ascii_start();
        self.rest.first().copied()
    }

    fn take(&mut self, c: u8) -> bool {
        let there = self.next() == Some(c);
        if there {
            self.rest = &self.rest[1..];
        }
        there
    }

    fn sum(&mut self) -> Option<f32> {
        self.depth += 1;
        if self.depth > 40 {
            return None;
        }
        let mut v = self.product()?;
        loop {
            if self.take(b'+') {
                v += self.product()?;
            } else if self.take(b'-') {
                v -= self.product()?;
            } else {
                self.depth -= 1;
                return Some(v);
            }
        }
    }

    fn product(&mut self) -> Option<f32> {
        let mut v = self.factor()?;
        loop {
            if self.take(b'*') {
                v *= self.factor()?;
            } else if self.take(b'/') {
                v /= self.factor()?;
            } else if self.take(b'%') {
                v %= self.factor()?;
            } else {
                return Some(v);
            }
        }
    }

    fn factor(&mut self) -> Option<f32> {
        let mut sign = 1.0;
        while let Some(c @ (b'-' | b'+')) = self.next() {
            self.rest = &self.rest[1..];
            if c == b'-' {
                sign = -sign;
            }
        }
        let v = self.atom()?;
        let v = if self.take(b'^') {
            v.powf(self.atom()?)
        } else {
            v
        };
        Some(sign * v)
    }

    fn atom(&mut self) -> Option<f32> {
        let c = self.next()?;
        if self.take(b'(') {
            let v = self.sum()?;
            return self.take(b')').then_some(v);
        }
        if self.take(b'$') {
            return Some(self.at);
        }
        let part = |rest: &[u8], more: fn(&u8) -> bool| {
            rest.iter().position(|c| !more(c)).unwrap_or(rest.len())
        };
        if c.is_ascii_digit() || c == b'.' {
            let mut n = part(self.rest, |c| c.is_ascii_digit() || *c == b'.');
            // 1e-3
            if let Some(b'e' | b'E') = self.rest.get(n) {
                let sign = matches!(self.rest.get(n + 1), Some(b'-' | b'+'));
                let from = n + 1 + usize::from(sign);
                let digits = part(self.rest.get(from..)?, u8::is_ascii_digit);
                if digits > 0 {
                    n = from + digits;
                }
            }
            let (word, rest) = self.rest.split_at(n);
            self.rest = rest;
            return std::str::from_utf8(word).ok()?.parse().ok();
        }
        let home = self.take(b'#');
        let n = part(self.rest, |c| c.is_ascii_alphanumeric() || *c == b'_');
        let (word, rest) = self.rest.split_at(n);
        self.rest = rest;
        let place = if home { self.home } else { self.now };
        match word {
            b"ppt_x" => return Some(place.x),
            b"ppt_y" => return Some(place.y),
            b"ppt_w" => return Some(place.w),
            b"ppt_h" => return Some(place.h),
            b"pi" => return Some(std::f32::consts::PI),
            b"e" => return Some(std::f32::consts::E),
            _ => {}
        }
        if !self.take(b'(') {
            return None;
        }
        let a = self.sum()?;
        let v = match word {
            b"sin" => a.sin(),
            b"cos" => a.cos(),
            b"tan" => a.tan(),
            b"asin" => a.asin(),
            b"acos" => a.acos(),
            b"atan" => a.atan(),
            b"abs" => a.abs(),
            b"sqrt" => a.sqrt(),
            b"exp" => a.exp(),
            b"ln" => a.ln(),
            b"ceil" => a.ceil(),
            b"floor" => a.floor(),
            b"max" | b"min" if self.take(b',') => {
                let b = self.sum()?;
                if word == b"max" { a.max(b) } else { a.min(b) }
            }
            _ => return None,
        };
        self.take(b')').then_some(v)
    }
}

/// A formula's value; `None` when it is none.
fn value(formula: &str, home: Place, now: Place, at: f32) -> Option<f32> {
    let mut f = Formula {
        rest: formula.as_bytes(),
        home,
        now,
        at,
        depth: 0,
    };
    let v = f.sum()?;
    (f.next().is_none() && v.is_finite()).then_some(v)
}

/// Bends the time so that it gets faster for `a` of it and slower for `d`.
fn eased(k: f32, a: f32, d: f32) -> f32 {
    let (a, d) = if a + d > 1.0 {
        (a / (a + d), d / (a + d))
    } else {
        (a, d)
    };
    let top = 1.0 / (1.0 - a / 2.0 - d / 2.0);
    if k < a {
        top * k * k / (2.0 * a)
    } else if k <= 1.0 - d {
        top * (k - a / 2.0)
    } else {
        let left = 1.0 - k;
        1.0 - top * left * left / (2.0 * d)
    }
}

/// How far a track is, `ms` after it began; `None` when it does nothing.
fn progress(t: &Track, ms: f32) -> Option<f32> {
    let run = t.long as f32 * if t.back { 2.0 } else { 1.0 };
    let whole = run * t.times;
    let k = if ms >= whole {
        if !t.stays {
            return None;
        }
        // Where the last run ended.
        let part = t.times.fract();
        match (t.back, part) {
            (true, p) if p == 0.0 || !p.is_finite() => 0.0,
            (true, p) => 1.0 - (2.0 * p - 1.0).abs(),
            (false, p) if p > 0.0 => p,
            _ => 1.0,
        }
    } else {
        let k = (ms % run) / t.long.max(1) as f32;
        if k > 1.0 { 2.0 - k } else { k }
    };
    let k = match t.bend.as_slice() {
        [] => k,
        bend => between(bend, k),
    };
    Some(eased(k.clamp(0.0, 1.0), t.accel, t.decel))
}

fn between(points: &[(f32, f32)], k: f32) -> f32 {
    let after = points.iter().position(|p| p.0 > k);
    match after {
        None => points.last().map_or(k, |p| p.1),
        Some(0) => points[0].1,
        Some(i) => {
            let (a, b) = (points[i - 1], points[i]);
            a.1 + (b.1 - a.1) * (k - a.0) / (b.0 - a.0).max(1e-6)
        }
    }
}

/// The value of a list of keys at `k`.
fn keyed(keys: &[Key], steps: bool, k: f32, home: Place, now: Place) -> Option<f32> {
    let next = keys.iter().position(|x| x.at > k);
    let i = match next {
        None => keys.len() - 1,
        Some(i) => i.saturating_sub(1),
    };
    let (a, b) = (&keys[i], keys.get(i + 1));
    let plain = |key: &Key| value(&key.value, home, now, k);
    let from = plain(a)?;
    let v = match b {
        Some(b) if !steps && k > a.at => {
            let part = (k - a.at) / (b.at - a.at).max(1e-6);
            from + (plain(b)? - from) * part
        }
        _ => from,
    };
    match &a.formula {
        Some(f) => value(f, home, now, v),
        // At the last key the one before it still says how.
        None if b.is_none() && i > 0 => match &keys[i - 1].formula {
            Some(f) => value(f, home, now, v),
            None => Some(v),
        },
        None => Some(v),
    }
}

/// The point `k` of the way along a line of points.
fn along(points: &[(f32, f32)], k: f32) -> (f32, f32) {
    let long = |w: &[(f32, f32)]| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
    let whole: f32 = points.windows(2).map(long).sum();
    let mut left = whole * k.clamp(0.0, 1.0);
    for w in points.windows(2) {
        let l = long(w);
        if left <= l && l > 0.0 {
            let part = left / l;
            return (
                w[0].0 + (w[1].0 - w[0].0) * part,
                w[0].1 + (w[1].1 - w[0].1) * part,
            );
        }
        left -= l;
    }
    points.last().copied().unwrap_or_default()
}

/// Milliseconds the effect takes with all its runs when one takes
/// `duration`. Without an end it counts as one run.
pub fn length(effect: &Effect, duration: u32) -> u32 {
    let run = duration as f32 * if effect.back { 2.0 } else { 1.0 };
    let times = if effect.times.is_finite() {
        effect.times
    } else {
        1.0
    };
    (run * times).min(3.6e6 * 24.0) as u32
}

/// Changes `s` by an effect `ms` after it began, when one run of it takes
/// `duration`. The result says whether the shape is seen.
pub fn play(
    effect: &Effect,
    (ms, duration): (u32, u32),
    frame: Rect,
    size: (f32, f32),
    rgb: &dyn Fn(&Color) -> u32,
    s: &mut Shown,
    seen: &mut bool,
) {
    let long = effect.long as f32;
    let run = duration as f32 * if effect.back { 2.0 } else { 1.0 };
    let endless = |t: &Track| t.stays && t.long == 0;
    let mut ms = ms as f32;
    if ms >= run * effect.times {
        if !effect.stays && !effect.tracks.iter().any(endless) {
            return;
        }
        ms = if effect.back { 0.0 } else { f32::MAX };
    } else {
        ms %= run.max(1.0);
        if ms > duration as f32 {
            ms = 2.0 * duration as f32 - ms;
        }
        // The markup's own time.
        ms *= long / duration.max(1) as f32;
    }
    let (w, h) = (size.0.max(1.0), size.1.max(1.0));
    let (cx, cy) = (frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
    let home = Place {
        x: cx / w,
        y: cy / h,
        w: frame.w / w,
        h: frame.h / h,
    };
    let now = Place {
        x: (cx + s.dx) / w,
        y: (cy + s.dy) / h,
        w: home.w * s.sx,
        h: home.h * s.sy,
    };
    let mask = |filter: &str, out: bool, k: f32, s: &mut Shown| {
        if filter == "fade" {
            s.alpha *= k;
        } else if let Some(m) = MASKS.iter().find(|m| m.0 == filter) {
            let key = if out { opposite(m.1) } else { m.1 };
            s.mask = (k < 1.0).then_some((key, k));
        } else {
            s.alpha *= k;
        }
    };
    // Those that began last have the last word.
    let mut order: Vec<&Track> = effect.tracks.iter().collect();
    order.sort_by_key(|t| t.from);
    for t in order {
        let since = ms - t.from as f32;
        if since < 0.0 {
            continue;
        }
        let Some(k) = progress(t, since) else {
            continue;
        };
        let mut set = |of: Trait, v: f32| match of {
            Trait::X => s.dx = v * w - cx,
            Trait::Y => s.dy = v * h - cy,
            Trait::Width => s.sx = v / home.w.max(1e-6),
            Trait::Height => s.sy = v / home.h.max(1e-6),
            Trait::Turn => s.turn = v,
            Trait::Shear => s.shear = v,
            Trait::Opacity => s.alpha = v.clamp(0.0, 1.0),
            _ => {}
        };
        match &t.act {
            Act::Set(Trait::Visible, v) => *seen = v == "visible",
            Act::Set(of, v) => {
                if let Some(v) = value(v, home, now, k) {
                    set(*of, v);
                }
            }
            Act::Keys {
                of: Trait::Visible,
                keys,
                ..
            } => {
                let key = keys.iter().rev().find(|x| x.at <= k);
                *seen = key.is_none_or(|x| x.value == "visible");
            }
            Act::Keys { of, keys, steps } => {
                if let Some(v) = keyed(keys, *steps, k, home, now) {
                    set(*of, v);
                }
            }
            Act::Color(of, to) => {
                let i = match of {
                    Trait::Fill => 0,
                    Trait::Line => 1,
                    _ => 2,
                };
                let tint = match to {
                    ToColor::To(c) => Tint::To(rgb(c)),
                    ToColor::By(h, s, l) => Tint::By(*h, *s, *l),
                };
                s.tints[i] = (k > 0.0).then_some((tint, k));
            }
            Act::Mask { filter, out } => mask(filter, *out, if *out { 1.0 - k } else { k }, s),
            Act::Path(points) => {
                let (x, y) = along(points, k);
                (s.dx, s.dy) = (x * w, y * h);
            }
            Act::Scale { from, to } => {
                s.sx *= from.0 + (to.0 - from.0) * k;
                s.sy *= from.1 + (to.1 - from.1) * k;
            }
            Act::Turn { from, to } => s.turn += from + (to - from) * k,
        }
    }
}

/// A color with a tint on it, both 0xRRGGBB.
pub fn tinted(rgb: u32, (tint, k): (Tint, f32)) -> u32 {
    let part = |c: u32, shift: u32| ((c >> shift) & 255) as f32;
    match tint {
        Tint::To(to) => [16, 8, 0].into_iter().fold(0, |all, shift| {
            let (a, b) = (part(rgb, shift), part(to, shift));
            all | (((a + (b - a) * k).round() as u32) << shift)
        }),
        Tint::By(h, s, l) => {
            let [r, g, b] = [16, 8, 0].map(|x| part(rgb, x) / 255.0);
            let (most, least) = (r.max(g).max(b), r.min(g).min(b));
            let (light, d) = ((most + least) / 2.0, most - least);
            let full = d / (1.0 - (2.0 * light - 1.0).abs()).max(1e-6);
            let hue = if d == 0.0 {
                0.0
            } else if most == r {
                60.0 * ((g - b) / d)
            } else if most == g {
                60.0 * ((b - r) / d + 2.0)
            } else {
                60.0 * ((r - g) / d + 4.0)
            };
            let hue = (hue + h * k).rem_euclid(360.0);
            let full = (full + s * k).clamp(0.0, 1.0);
            let light = (light + l * k).clamp(0.0, 1.0);
            let c = (1.0 - (2.0 * light - 1.0).abs()) * full;
            let one = |n: f32| {
                let x = (n + hue / 30.0).rem_euclid(12.0);
                let v = light - c / 2.0 * (x - 3.0).min(9.0 - x).clamp(-1.0, 1.0);
                (v * 255.0).round() as u32
            };
            (one(0.0) << 16) | (one(8.0) << 8) | one(4.0)
        }
    }
}

fn tint(c: &mut ed_render::Color, by: Option<(Tint, f32)>) {
    if let Some(by) = by {
        c.0 = (tinted(c.0 >> 8, by) << 8) | (c.0 & 0xFF);
    }
}

/// Puts the tints of [`Shown`] on what a shape is drawn with. Pictures keep
/// their colors.
pub fn tint_items(items: &mut [Item], tints: &[Option<(Tint, f32)>; 3]) {
    let [fill, line, text] = *tints;
    for item in items {
        match item {
            Item::Rect { color, .. } => tint(color, fill),
            Item::Line { color, .. } => tint(color, line),
            Item::Glyphs { color, .. } => tint(color, text),
            Item::Path { color, stroke, .. } => {
                tint(color, if stroke.is_some() { line } else { fill })
            }
            Item::Gradient { gradient, .. } => {
                for stop in &mut gradient.stops {
                    tint(&mut stop.1, fill);
                }
            }
            Item::Rotated { items, .. } => tint_items(items, tints),
            Item::Layer(layer) => tint_items(&mut layer.items, tints),
            Item::Image { .. } | Item::ClippedImage { .. } | Item::Picture { .. } => {}
        }
    }
}

#[cfg(test)]
#[path = "moves_tests.rs"]
mod tests;
