//! Pictures, charts and simple shapes. The markup they were read from stays
//! apart from what changed.

use super::*;
use crate::drawing::*;
use crate::group;
use crate::workbook;
use crate::xml::Tree;

impl<'a> Writer<'a> {
    pub(super) fn image(&mut self, i: &Image, f: &CharFormat) -> Result<String, Error> {
        if let Some(origin) = &i.origin {
            let origin = self.kept(origin)?;
            if let Some(kept) = self.kept_image(&origin, i)? {
                return Ok(kept);
            }
        }
        let media = self.media(&i.media)?;
        let id = self.media_rel(&i.media, None)?;
        let n = self.next_drawing;
        self.next_drawing += 1;
        let (r, decl) = self.r_attr();
        let frame = Frame::from(i);
        let tag = self.w.q("drawing");
        let drawing = if media.is_chart() {
            let chart = format!("<c:chart xmlns:c=\"{CHART_NS}\"{decl} {r}:id=\"{id}\"/>");
            new_drawing(&tag, &frame, n, "Chart", CHART_NS, &chart)?
        } else {
            let descr = xml::escape_attr(&i.description);
            let picture = format!(
                "<pic:pic xmlns:pic=\"{PIC_NS}\"><pic:nvPicPr>\
<pic:cNvPr id=\"0\" name=\"Picture {n}\" descr=\"{descr}\"/><pic:cNvPicPr/></pic:nvPicPr>\
<pic:blipFill><a:blip{decl} {r}:embed=\"{id}\">{}</a:blip>{}<a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
<pic:spPr>{}</pic:spPr></pic:pic>",
                tone(&i.tone),
                src_rect(&i.crop),
                Look::from(i).parts(&frame).concat(),
            );
            new_drawing(&tag, &frame, n, "Picture", PIC_NS, &picture)?
        };
        self.run_around(&drawing, f)
    }

    fn media(&self, key: &str) -> Result<&'a Media, Error> {
        let media = self.doc.media.get(key);
        media.ok_or(Error::Missing("picture bytes"))
    }

    /// The original markup of a picture or chart with the changes made, if
    /// it is one that this file has.
    fn kept_image(&mut self, origin: &str, i: &Image) -> Result<Option<String>, Error> {
        let Ok(tree) = Tree::parse(origin, 0..origin.len(), "picture") else {
            return Ok(None);
        };
        let view = View {
            xml: origin,
            tree: &tree,
        };
        let Some((holder, content)) = drawn(view) else {
            return Ok(None);
        };
        let blip = view.blip(content);
        let Some(id) = (match blip {
            Some(b) => view.attr(b, "embed"),
            None => view.attr(content, "id"),
        }) else {
            return Ok(None);
        };
        let Some(part) = self.rel_part(&id) else {
            return Ok(None);
        };
        let mut patch = Patch::new(view);
        let media = self.media(&i.media)?;
        if part != i.media || !self.is_kept(&i.media) {
            // Another picture may have other effects, and is made anew. The
            // workbook and styles of a chart go with it.
            if blip.is_some() || !media.is_chart() {
                return Ok(None);
            }
            let new = self.media_rel(&i.media, Some(&part))?;
            patch.attrs(content, &[("id", Some(new))])?;
        }
        let (was, now) = (view.frame(holder, content), Frame::from(i));
        patch.frame(holder, content, &was, &now)?;
        dress(&mut patch, content, &now, i)?;
        let out = patch.done();
        Ok(Some(if was.placement == now.placement {
            out
        } else {
            place(&out, was.placement, now.placement)?
        }))
    }

    pub(super) fn shape(&mut self, s: &Shape, f: &CharFormat) -> Result<String, Error> {
        // Word has no shapes in the text of shapes.
        if matches!(self.story, Container::Box(_)) {
            return Ok(String::new());
        }
        let text = match s.text {
            Some(id) => self.box_text(id)?,
            None => None,
        };
        if let Some(group) = &s.group {
            return self.group(s, group, f);
        }
        if let Some(origin) = &s.origin {
            let origin = self.kept(origin)?;
            if let Some(kept) = self.kept_shape(&origin, s, text.as_deref())? {
                return Ok(kept);
            }
        }
        let n = self.next_drawing;
        self.next_drawing += 1;
        let name = if text.is_some() { "Text Box" } else { "Shape" };
        let markup = new_shape(s, &s.into(), "", text.as_deref());
        let tag = self.w.q("drawing");
        let drawing = new_drawing(&tag, &s.into(), n, name, WPS_NS, &markup)?;
        let choice = format!(
            "<mc:AlternateContent xmlns:mc=\"{MC_NS}\" xmlns:wps=\"{WPS_NS}\">\
<mc:Choice Requires=\"wps\">{drawing}</mc:Choice></mc:AlternateContent>"
        );
        self.run_around(&choice, f)
    }

    /// The `w:txbxContent` with the text of a shape, if it has any.
    fn box_text(&mut self, id: BoxId) -> Result<Option<String>, Error> {
        let story = Container::Box(id);
        let doc = self.doc;
        let Some(blocks) = doc.children(story) else {
            return Ok(None);
        };
        let trailing = self.source.origins.box_trailing.get(&id).cloned();
        let around = std::mem::replace(&mut self.story, story);
        let mut out = format!("<{}>", self.w.q("txbxContent"));
        self.container(story, blocks, trailing.unwrap_or(0..0), &mut out)?;
        self.end_with_paragraph(blocks, &mut out);
        out.push_str(&format!("</{}>", self.w.q("txbxContent")));
        self.story = around;
        Ok(Some(out))
    }

    fn kept_shape(
        &mut self,
        origin: &str,
        s: &Shape,
        text: Option<&str>,
    ) -> Result<Option<String>, Error> {
        let Ok(tree) = Tree::parse(origin, 0..origin.len(), "shape") else {
            return Ok(None);
        };
        let view = View {
            xml: origin,
            tree: &tree,
        };
        let Some((holder, wsp)) = drawn(view) else {
            return Ok(None);
        };
        let was = view.shape(holder, wsp);
        let mut patch = Patch::new(view);
        patch.frame(holder, wsp, &(&was).into(), &s.into())?;
        patch.shape(wsp, &was, s)?;
        other_text(&mut patch, wsp, text);
        finish(patch, holder, was.placement, s.placement).map(Some)
    }

    fn group(&mut self, s: &Shape, group: &ShapeGroup, f: &CharFormat) -> Result<String, Error> {
        if let Some(origin) = &s.origin {
            let origin = self.kept(origin)?;
            if let Some(kept) = self.kept_group(&origin, s, group)? {
                return Ok(kept);
            }
        }
        let n = self.next_drawing;
        self.next_drawing += 1;
        let frame = Frame::from(s);
        let parts = self.new_parts(group)?;
        let markup = format!(
            "<wpg:wgp><wpg:cNvGrpSpPr/>{}{parts}</wpg:wgp>",
            group::properties(&frame, group)
        );
        let tag = self.w.q("drawing");
        let drawing = new_drawing(&tag, &frame, n, "Group", WPG_NS, &markup)?;
        let choice = format!(
            "<mc:AlternateContent xmlns:mc=\"{MC_NS}\" xmlns:wpg=\"{WPG_NS}\" xmlns:wps=\"{WPS_NS}\">\
<mc:Choice Requires=\"wpg\">{drawing}</mc:Choice></mc:AlternateContent>"
        );
        self.run_around(&choice, f)
    }

    fn new_parts(&mut self, group: &ShapeGroup) -> Result<String, Error> {
        let mut out = String::new();
        for p in &group.parts {
            let frame = group::part_frame(p);
            let n = self.next_drawing;
            self.next_drawing += 1;
            match &p.object {
                Inline::Shape(s) => match &s.group {
                    Some(inner) => {
                        let about = group::about("wpg", &frame, n, "Group");
                        out.push_str(&format!(
                            "<wpg:grpSp>{about}<wpg:cNvGrpSpPr/>{}{}</wpg:grpSp>",
                            group::properties(&frame, inner),
                            self.new_parts(inner)?
                        ));
                    }
                    None => {
                        let text = match s.text {
                            Some(id) => self.box_text(id)?,
                            None => None,
                        };
                        let kind = if text.is_some() { "Text Box" } else { "Shape" };
                        let about = group::about("wps", &frame, n, kind);
                        out.push_str(&new_shape(s, &frame, &about, text.as_deref()));
                    }
                },
                // A picture that was not found has nothing to show.
                Inline::Image(i) if self.doc.media.contains_key(&i.media) => {
                    if !self.media(&i.media)?.is_chart() {
                        out.push_str(&self.new_picture(i, &frame, n)?);
                        continue;
                    }
                    let id = self.media_rel(&i.media, None)?;
                    let (r, decl) = self.r_attr();
                    let xfrm = new_xfrm(&frame).replace("a:xfrm", "wpg:xfrm");
                    let about = group::about("wpg", &frame, n, "Chart");
                    out.push_str(&format!(
                        "<wpg:graphicFrame>{about}<wpg:cNvFrPr/>{xfrm}<a:graphic>\
<a:graphicData uri=\"{CHART_NS}\"><c:chart xmlns:c=\"{CHART_NS}\"{decl} {r}:id=\"{id}\"/>\
</a:graphicData></a:graphic></wpg:graphicFrame>"
                    ));
                }
                _ => {}
            }
        }
        Ok(out)
    }

    fn new_picture(&mut self, i: &Image, frame: &Frame, n: u64) -> Result<String, Error> {
        let id = self.media_rel(&i.media, None)?;
        let (r, decl) = self.r_attr();
        Ok(format!(
            "<pic:pic xmlns:pic=\"{PIC_NS}\"><pic:nvPicPr>{}<pic:cNvPicPr/></pic:nvPicPr>\
<pic:blipFill><a:blip{decl} {r}:embed=\"{id}\">{}</a:blip>{}<a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
<pic:spPr>{}</pic:spPr></pic:pic>",
            group::about("pic", frame, n, "Picture"),
            tone(&i.tone),
            src_rect(&i.crop),
            Look::from(i).parts(frame).concat(),
        ))
    }

    /// The original markup of a group with the changes made, if it still
    /// holds the same things.
    fn kept_group(
        &mut self,
        origin: &str,
        s: &Shape,
        group: &ShapeGroup,
    ) -> Result<Option<String>, Error> {
        let Ok(tree) = Tree::parse(origin, 0..origin.len(), "group") else {
            return Ok(None);
        };
        let view = View {
            xml: origin,
            tree: &tree,
        };
        let Some((holder, wgp)) = drawn(view) else {
            return Ok(None);
        };
        let mut nodes = Vec::new();
        let old = group::read(view, wgp, 0, &mut nodes);
        if !group::alike(&old, group) {
            return Ok(None);
        }
        let mut patch = Patch::new(view);
        let was = view.frame(holder, wgp);
        patch.frame(holder, wgp, &was, &s.into())?;
        if old.space != group.space {
            patch.space(wgp, group)?;
        }
        self.kept_parts(&mut patch, &old, group, &mut nodes.into_iter())?;
        finish(patch, holder, was.placement, s.placement).map(Some)
    }

    fn kept_parts(
        &mut self,
        patch: &mut Patch,
        old: &ShapeGroup,
        new: &ShapeGroup,
        nodes: &mut dyn Iterator<Item = usize>,
    ) -> Result<(), Error> {
        for (was, now) in old.parts.iter().zip(&new.parts) {
            let Some(n) = nodes.next() else {
                return Ok(());
            };
            let frame = group::part_frame(now);
            patch.frame(n, n, &group::part_frame(was), &frame)?;
            match (&was.object, &now.object) {
                (Inline::Shape(a), Inline::Shape(b)) => match (&a.group, &b.group) {
                    (Some(a), Some(b)) => {
                        if a.space != b.space {
                            patch.space(n, b)?;
                        }
                        self.kept_parts(patch, a, b, nodes)?;
                    }
                    _ => {
                        let text = match b.text {
                            Some(id) => self.box_text(id)?,
                            None => None,
                        };
                        patch.shape_in(n, &frame, a, b)?;
                        other_text(patch, n, text.as_deref());
                    }
                },
                (Inline::Image(a), Inline::Image(b)) => {
                    let part = self.rel_part(&a.media);
                    if self.doc.media.contains_key(&b.media)
                        && (part.as_ref() != Some(&b.media) || !self.is_kept(&b.media))
                    {
                        let new = self.media_rel(&b.media, part.as_deref())?;
                        let view = patch.view();
                        match (view.blip(n), group::chart(view, n)) {
                            (Some(b), _) => patch.attrs(b, &[("embed", Some(new))])?,
                            (_, Some(c)) => patch.attrs(c, &[("id", Some(new))])?,
                            _ => {}
                        }
                    }
                    dress(patch, n, &frame, b)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The part a relationship id points at.
    fn rel_part(&self, id: &str) -> Option<String> {
        let r = self.rels.iter().find(|r| r.id == id && !r.external)?;
        resolve_target(Some(&self.source.part), &r.target).ok()
    }

    /// Whether the file has this picture or chart as it is.
    fn is_kept(&self, key: &str) -> bool {
        let media = self.doc.media.get(key);
        let book = self.doc.media.get(&workbook_key(key));
        media.is_some_and(|m| self.package.part(key) == Some(&m.bytes[..]))
            && (book.is_none() || workbook::read(self.package, key).as_ref() == book)
    }

    /// The relationship id for a picture or chart, adding the part when
    /// needed. `like` is the part of the chart it was before.
    pub(super) fn media_rel(&mut self, key: &str, like: Option<&str>) -> Result<String, Error> {
        if let Some(id) = self.media_rels.get(key) {
            return Ok(id.clone());
        }
        let media = self.media(key)?;
        let chart = media.is_chart();
        let dir = self.source.part.rsplit_once('/').map_or("", |(d, _)| d);
        let part = if self.is_kept(key) {
            key.to_string()
        } else {
            let (names, ext) = match chart {
                true => ("charts/chart", "xml"),
                false => ("media/image", extension(&media.content_type)),
            };
            let name = (1..)
                .map(|n| format!("{dir}/{names}{n}.{ext}"))
                .find(|n| self.package.part(n).is_none())
                .expect("an unused name exists");
            let (kind, bytes) = (media.content_type.clone(), media.bytes.to_vec());
            self.package.set_part(&name, &kind, bytes)?;
            if let Some(like) = like {
                for mut rel in self.package.relationships(Some(like))? {
                    if !rel.external {
                        rel.target = resolve_target(Some(like), &rel.target)?;
                    }
                    self.package.add_relationship(Some(&name), rel)?;
                }
            }
            if let Some(book) = self.doc.media.get(&workbook_key(key)).filter(|_| chart)
                && workbook::read(self.package, &name).as_ref() != Some(book)
            {
                workbook::write(self.package, dir, &name, book)?;
            }
            name
        };
        let kind = if chart { "chart" } else { "image" };
        let existing = self.rels.iter().find(|r| {
            !r.external
                && xml_name(&r.rel_type) == kind
                && resolve_target(Some(&self.source.part), &r.target).is_ok_and(|t| t == part)
        });
        let id = match existing {
            Some(r) => r.id.clone(),
            None => {
                let target = part.strip_prefix(dir).and_then(|t| t.strip_prefix('/'));
                let target = target.unwrap_or(&part).to_string();
                self.add_rel(kind, &target, false)?
            }
        };
        self.media_rels.insert(key.to_string(), id.clone());
        Ok(id)
    }
}

/// Crop, colours, border and form of a picture, where they changed.
fn dress(patch: &mut Patch, content: usize, now: &Frame, i: &Image) -> Result<(), Error> {
    let view = patch.view();
    if view.crop(content) != i.crop {
        patch.crop(content, &i.crop);
    }
    let Some(blip) = view.blip(content) else {
        return Ok(());
    };
    let mut old = Image::default();
    view.dress(content, &mut old);
    if old.tone != i.tone {
        patch.tone(blip, &i.tone);
    }
    patch.look(content, now, (&old).into(), i.into(), old.form != i.form)
}

/// Another text in a `wps:wsp`: `text` is its `w:txbxContent`.
fn other_text(patch: &mut Patch, wsp: usize, text: Option<&str>) {
    let view = patch.view();
    let there = view.kid(wsp, "txbx");
    let content = there.and_then(|t| view.kid(t, "txbxContent"));
    let node = |i: usize| &view.tree.nodes[i];
    match (text, there, content) {
        (Some(new), _, Some(c)) => {
            if node(c).text(view.xml) != new {
                patch.replace(node(c).range(), new.to_string());
            }
        }
        (Some(new), _, None) => {
            let before = ["style", "spPr"].iter().find_map(|l| view.kid(wsp, l));
            let at = before.map_or(node(wsp).tag_end, |b| node(b).end);
            let new = format!("<wps:txbx xmlns:wps=\"{WPS_NS}\">{new}</wps:txbx>");
            patch.replace(at..at, new);
        }
        (None, Some(t), _) => patch.replace(node(t).range(), String::new()),
        (None, None, _) => {}
    }
}

/// The markup with its edits, at its new place.
fn finish(
    mut patch: Patch,
    holder: usize,
    was: Option<Placement>,
    now: Option<Placement>,
) -> Result<String, Error> {
    let view = patch.view();
    if patch.is_empty() && was == now {
        return Ok(view.xml.to_string());
    }
    // The older form would show what was there before.
    let old = view.tree.nodes.iter().find(|n| n.local == "Fallback");
    if let Some(old) = old.filter(|o| o.start >= view.tree.nodes[holder].end) {
        patch.replace(old.range(), String::new());
    }
    let out = patch.done();
    match was == now {
        true => Ok(out),
        false => place(&out, was, now),
    }
}

/// The holder and content of the first drawing in a run.
fn drawn(view: View) -> Option<(usize, usize)> {
    let run = *view.tree.top.first()?;
    let mut kids = view.tree.nodes[run].children.iter();
    let drawing = kids.find_map(|k| view.drawing(*k))?;
    let holder = view.holder(drawing)?;
    Some((holder, view.content(holder)?.1))
}

/// The last part of a relationship type.
fn xml_name(rel_type: &str) -> &str {
    rel_type.rsplit('/').next().unwrap_or_default()
}

fn extension(content_type: &str) -> &str {
    match content_type {
        "image/png" => "png",
        "image/jpeg" => "jpeg",
        "image/gif" => "gif",
        "image/bmp" => "bmp",
        "image/tiff" => "tiff",
        "image/svg+xml" => "svg",
        "image/x-emf" => "emf",
        "image/x-wmf" => "wmf",
        _ => "bin",
    }
}
