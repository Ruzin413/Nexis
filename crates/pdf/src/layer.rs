//! Layers, gradients and freely placed pictures on a page.

use std::collections::BTreeSet;

use ed_render::{Affine, Blend, Color, Gradient, GradientLine, Layer, PathCmd, Point, Rect};

use crate::Error;
use crate::file::PdfFile;
use crate::object::{Object, Stream};
use crate::page::{MISSING_PICTURE, PageWriter, finite, glyph_count, num, write_color};

/// What the content of a page uses besides fonts, pictures and alphas. The
/// content names each by its place: `Gr0`, `Sh0`, `SM0`.
#[derive(Default)]
pub(crate) struct Extras {
    groups: Vec<Group>,
    shadings: Vec<Object>,
    masks: Vec<Mask>,
    blends: BTreeSet<&'static str>,
}

/// Content painted as one.
struct Group {
    content: Vec<u8>,
    bounds: [f64; 4],
}

/// Lets through what a shading in grey says.
struct Mask {
    shading: usize,
    bounds: [f64; 4],
}

fn entry(key: &str, value: Object) -> (String, Object) {
    (key.to_string(), value)
}

fn name(name: &str) -> Object {
    Object::Name(name.to_string())
}

fn numbers(values: &[f64]) -> Object {
    let tidy = |v: &f64| Object::Real((v * 10_000.0).round() / 10_000.0);
    Object::Array(values.iter().map(tidy).collect())
}

/// Adds to a dictionary of the resources, which may not be there yet.
fn add(resources: &mut Vec<(String, Object)>, key: &str, more: Vec<(String, Object)>) {
    if more.is_empty() {
        return;
    }
    match resources.iter_mut().find(|(k, _)| k == key) {
        Some((_, Object::Dict(dict))) => dict.extend(more),
        _ => resources.push(entry(key, Object::Dict(more))),
    }
}

impl Extras {
    /// Writes the objects and gives the resources with them, for the page.
    pub fn embed(
        &self,
        file: &mut PdfFile,
        mut resources: Vec<(String, Object)>,
    ) -> Result<Object, Error> {
        let named = |prefix: &str, objects: Vec<Object>, file: &mut PdfFile| {
            let numbered = objects.into_iter().enumerate();
            numbered
                .map(|(i, o)| {
                    (
                        format!("{prefix}{i}"),
                        Object::Reference(file.add_object(o)),
                    )
                })
                .collect::<Vec<_>>()
        };
        let shadings = named("Sh", self.shadings.clone(), file);
        add(&mut resources, "Shading", shadings);
        let blends = self.blends.iter().map(|&blend| {
            let dict = vec![entry("Type", name("ExtGState")), entry("BM", name(blend))];
            (format!("BM{blend}"), Object::Dict(dict))
        });
        add(&mut resources, "ExtGState", blends.collect());
        if self.groups.is_empty() && self.masks.is_empty() {
            return Ok(Object::Dict(resources));
        }
        // Groups can hold groups, so they share the resources of the page.
        let shared = file.add_object(Object::Null);
        let form = |content: Vec<u8>, bounds: &[f64; 4], space: &str| {
            let group = vec![
                entry("S", name("Transparency")),
                entry("CS", name(space)),
                entry("I", Object::Bool(true)),
            ];
            let dict = vec![
                entry("Type", name("XObject")),
                entry("Subtype", name("Form")),
                entry("BBox", numbers(bounds)),
                entry("Group", Object::Dict(group)),
                entry("Resources", Object::Reference(shared)),
            ];
            Object::Stream(Stream::with_dict(dict, content))
        };
        let groups = self.groups.iter();
        let groups = groups.map(|g| form(g.content.clone(), &g.bounds, "DeviceRGB"));
        let groups = named("Gr", groups.collect(), file);
        add(&mut resources, "XObject", groups);
        let masks = self.masks.iter().map(|mask| {
            let content = format!("/Sh{} sh\n", mask.shading).into_bytes();
            let form = file.add_object(form(content, &mask.bounds, "DeviceGray"));
            let soft = vec![
                entry("Type", name("Mask")),
                entry("S", name("Luminosity")),
                entry("G", Object::Reference(form)),
            ];
            Object::Dict(vec![
                entry("Type", name("ExtGState")),
                entry("SMask", Object::Dict(soft)),
            ])
        });
        let masks: Vec<Object> = masks.collect();
        let masks = named("SM", masks, file);
        add(&mut resources, "ExtGState", masks);
        file.set_object(shared, Object::Dict(resources))?;
        Ok(Object::Reference(shared))
    }
}

/// The name of a blend mode in a file.
fn blend_name(blend: Blend) -> &'static str {
    match blend {
        Blend::Normal => "Normal",
        Blend::Multiply => "Multiply",
        Blend::Screen => "Screen",
        Blend::Overlay => "Overlay",
        Blend::Darken => "Darken",
        Blend::Lighten => "Lighten",
        Blend::ColorDodge => "ColorDodge",
        Blend::ColorBurn => "ColorBurn",
        Blend::HardLight => "HardLight",
        Blend::SoftLight => "SoftLight",
        Blend::Difference => "Difference",
        Blend::Exclusion => "Exclusion",
        Blend::Hue => "Hue",
        Blend::Saturation => "Saturation",
        Blend::Color => "Color",
        Blend::Luminosity => "Luminosity",
    }
}

impl PageWriter<'_> {
    fn put(&mut self, text: &str) {
        self.content.extend_from_slice(text.as_bytes());
    }

    /// The box of `r` on the page, y up: left, bottom, right, top.
    fn sides(&self, r: Rect) -> Result<[f64; 4], Error> {
        let s = self.scale;
        let (x, y) = (finite(r.x, "bounds")? * s, finite(r.y, "bounds")? * s);
        let (w, h) = (finite(r.w, "bounds")? * s, finite(r.h, "bounds")? * s);
        Ok([x, self.height - y - h, x + w, self.height - y])
    }

    /// `bounds`: the box in which the layer paints.
    pub(crate) fn layer(&mut self, layer: &Layer, bounds: Option<Rect>) -> Result<(), Error> {
        let clip = match &layer.clip {
            Some(cmds) => Some(self.outline(cmds)?),
            None => None,
        };
        let alpha = match layer.alpha.is_finite() {
            true => (layer.alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
            false => 255,
        };
        if alpha == 0 || clip.as_ref().is_some_and(String::is_empty) {
            // Nothing shows, but the texts of later glyphs are counted on.
            self.flat += layer.items.iter().map(glyph_count).sum::<usize>();
            return Ok(());
        }
        self.end_mark();
        self.put("q\n");
        if let Some(clip) = clip {
            self.put(&clip);
            self.put("W n\n");
        }
        if layer.blend != Blend::Normal {
            let blend = blend_name(layer.blend);
            self.extras.blends.insert(blend);
            self.put(&format!("/BM{blend} gs\n"));
        }
        let single = alpha == 255 && layer.blend == Blend::Normal;
        if single {
            self.items(&layer.items)?;
        } else if !self.nodes.is_empty() {
            // The parts of a tagged page have to be in its own content, so
            // each item is faded by itself.
            let mut items = layer.items.clone();
            for item in &mut items {
                item.fade(layer.alpha);
            }
            self.items(&items)?;
        } else if let Some(bounds) = bounds {
            let bounds = self.sides(bounds)?;
            let around = std::mem::take(&mut self.content);
            let written = self.items(&layer.items);
            let content = std::mem::replace(&mut self.content, around);
            written?;
            if alpha != 255 {
                self.used_alphas.insert(alpha);
                self.put(&format!("/GS{alpha} gs\n"));
            }
            self.put(&format!("/Gr{} Do\n", self.extras.groups.len()));
            self.extras.groups.push(Group { content, bounds });
        } else {
            self.flat += layer.items.iter().map(glyph_count).sum::<usize>();
        }
        self.end_mark();
        self.put("Q\n");
        Ok(())
    }

    /// A picture where `map` puts the unit square.
    pub(crate) fn placed_picture(&mut self, media: &str, map: &Affine) -> Result<(), Error> {
        for value in map.0 {
            finite(value, "picture")?;
        }
        let Some(number) = self.pictures.keys().position(|k| k == media) else {
            let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
            let mut corners = corners
                .map(|(x, y)| map.apply(Point::new(x, y)))
                .into_iter();
            let start = corners.next().map(PathCmd::MoveTo);
            let cmds: Vec<PathCmd> = start
                .into_iter()
                .chain(corners.map(PathCmd::LineTo))
                .collect();
            return self.path(&cmds, MISSING_PICTURE, None);
        };
        // In a file the unit square of a picture has its top at 1.
        let [a, b, c, d, e, f] = map.0.map(f64::from);
        let (s, h) = (self.scale, self.height);
        let place = [a * s, -b * s, -c * s, d * s, (c + e) * s, h - (d + f) * s];
        let mut line = String::new();
        for value in place {
            line.push_str(&num(value)?);
            line.push(' ');
        }
        self.put(&format!("q\n{line}cm\n/Im{number} Do\nQ\n"));
        self.used_pictures.insert(media.to_string());
        Ok(())
    }

    pub(crate) fn gradient(&mut self, cmds: &[PathCmd], gradient: &Gradient) -> Result<(), Error> {
        let outline = self.outline(cmds)?;
        let (Some(bounds), Some(&(_, first))) =
            (ed_render::path_bounds(cmds), gradient.stops.first())
        else {
            return Ok(());
        };
        if outline.is_empty() {
            return Ok(());
        }
        let alpha = |c: Color| c.0 as u8;
        let Some(colors) = self.shading(gradient, |c| {
            let [r, g, b, _] = c.0.to_be_bytes().map(|v| f64::from(v) / 255.0);
            vec![r, g, b]
        })?
        else {
            return Ok(());
        };
        self.put("q\n");
        self.put(&outline);
        self.put("W n\n");
        if gradient
            .stops
            .iter()
            .all(|(_, c)| alpha(*c) == alpha(first))
        {
            if alpha(first) != 255 {
                self.used_alphas.insert(alpha(first));
                self.put(&format!("/GS{} gs\n", alpha(first)));
            }
        } else {
            let grey = self.shading(gradient, |c| vec![f64::from(alpha(c)) / 255.0])?;
            if let Some(shading) = grey {
                let bounds = self.sides(bounds)?;
                self.put(&format!("/SM{} gs\n", self.extras.masks.len()));
                self.extras.masks.push(Mask { shading, bounds });
            }
        }
        self.put(&format!("/Sh{colors} sh\nQ\n"));
        Ok(())
    }

    /// Keeps a gradient for the page and gives its number. `None` when it
    /// paints nothing.
    fn shading(
        &mut self,
        gradient: &Gradient,
        channels: impl Fn(Color) -> Vec<f64>,
    ) -> Result<Option<usize>, Error> {
        let (s, height) = (self.scale, self.height);
        let at = |p: Point| -> Result<[f64; 2], Error> {
            let (x, y) = (finite(p.x, "gradient")?, finite(p.y, "gradient")?);
            Ok([x * s, height - y * s])
        };
        let (kind, line) = match gradient.line {
            GradientLine::Linear { from, to } => {
                let ([x0, y0], [x1, y1]) = (at(from)?, at(to)?);
                (2, vec![x0, y0, x1, y1])
            }
            GradientLine::Radial {
                from,
                from_radius,
                to,
                to_radius,
            } => {
                let ([x0, y0], [x1, y1]) = (at(from)?, at(to)?);
                let r0 = finite(from_radius, "gradient")?.max(0.0) * s;
                let r1 = finite(to_radius, "gradient")?.max(0.0) * s;
                (3, vec![x0, y0, r0, x1, y1, r1])
            }
        };
        let Some(function) = function(&gradient.stops, &channels) else {
            return Ok(None);
        };
        let grey = channels(Color(0)).len() == 1;
        let extend = [gradient.extend.0, gradient.extend.1];
        self.extras.shadings.push(Object::Dict(vec![
            entry("ShadingType", Object::Int(kind)),
            entry(
                "ColorSpace",
                name(if grey { "DeviceGray" } else { "DeviceRGB" }),
            ),
            entry("Coords", numbers(&line)),
            entry("Extend", Object::Array(extend.map(Object::Bool).to_vec())),
            entry("Function", function),
        ]));
        Ok(Some(self.extras.shadings.len() - 1))
    }
}

/// The colours from 0 to 1.
fn function(stops: &[(f32, Color)], channels: impl Fn(Color) -> Vec<f64>) -> Option<Object> {
    let place = |at: f32| {
        f64::from(if at.is_finite() {
            at.clamp(0.0, 1.0)
        } else {
            0.0
        })
    };
    let mut stops: Vec<(f64, Color)> = stops.iter().map(|&(at, c)| (place(at), c)).collect();
    let (first, last) = (stops.first()?.1, stops.last()?.1);
    stops.insert(0, (0.0, first));
    stops.push((1.0, last));
    let mut parts = Vec::new();
    let mut ends = Vec::new();
    for pair in stops.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        // Two colours at one place are a hard edge.
        if to.0 - from.0 < 1e-4 {
            continue;
        }
        parts.push(Object::Dict(vec![
            entry("FunctionType", Object::Int(2)),
            entry("Domain", numbers(&[0.0, 1.0])),
            entry("C0", numbers(&channels(from.1))),
            entry("C1", numbers(&channels(to.1))),
            entry("N", Object::Int(1)),
        ]));
        ends.push(to.0);
    }
    if parts.len() == 1 {
        return parts.pop();
    }
    ends.pop();
    let encode = [0.0, 1.0].repeat(parts.len());
    Some(Object::Dict(vec![
        entry("FunctionType", Object::Int(3)),
        entry("Domain", numbers(&[0.0, 1.0])),
        entry("Bounds", numbers(&ends)),
        entry("Encode", numbers(&encode)),
        entry("Functions", Object::Array(parts)),
    ]))
}
