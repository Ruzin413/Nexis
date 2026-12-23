//! Pictures, charts and simple shapes.

use super::*;
use crate::drawing::{Frame, View};
use crate::{group, special, workbook};

impl Reader<'_> {
    /// The object in a `w:drawing`, or in the choice between one and its
    /// older form; `None` for one that the model does not know. `raw` is the
    /// run with it.
    pub(super) fn drawing(
        &mut self,
        tree: &Tree,
        i: usize,
        raw: &str,
    ) -> Result<Option<Inline>, Error> {
        let view = View {
            xml: self.xml,
            tree,
        };
        let found = view.drawing(i).and_then(|d| {
            let holder = view.holder(d)?;
            Some((holder, view.content(holder)?))
        });
        let Some((holder, (kind, content))) = found else {
            return Ok(None);
        };
        if kind == "wordprocessingShape" {
            return self.shape(view, holder, content, raw);
        }
        if kind == "wordprocessingGroup" {
            return self.group(view, holder, content, raw);
        }
        let (rel, crop) = match kind.as_str() {
            "picture" => {
                let Some(blip) = view.blip(content) else {
                    return Ok(None);
                };
                if view.attr(blip, "link").is_some() {
                    return Ok(None);
                }
                (view.attr(blip, "embed"), view.crop(content))
            }
            _ => (view.attr(content, "id"), Crop::default()),
        };
        let Some(media) = rel.and_then(|r| self.media(&r)) else {
            return Ok(None);
        };
        let f: Frame = view.frame(holder, content);
        let mut image = Image {
            media,
            width: f.width,
            height: f.height,
            crop,
            rotation: f.rotation,
            flip: f.flip,
            placement: f.placement,
            name: f.name,
            description: f.description,
            decorative: f.decorative,
            hidden: f.hidden,
            origin: Some(Arc::from(raw)),
            ..Image::default()
        };
        if kind == "picture" {
            view.dress(content, &mut image);
        }
        Ok(Some(Inline::Image(image)))
    }

    /// A file in the document or a line for a signature.
    pub(super) fn special(&mut self, tree: &Tree, i: usize, raw: &str) -> Option<Inline> {
        let view = View {
            xml: self.xml,
            tree,
        };
        let mut image = special::read(view, i)?;
        image.media = self.media(&image.media)?;
        if let Some(Stands::File(e)) = image.stands.as_deref_mut() {
            e.file = self.media(&e.file)?;
        }
        image.origin = Some(Arc::from(raw));
        Some(Inline::Image(image))
    }

    /// Takes the part of a relationship into the document. Returns its key.
    fn media(&mut self, id: &str) -> Option<String> {
        let rel = self.rels.iter().find(|r| r.id == id && !r.external)?;
        let name = resolve_target(Some(self.part), &rel.target).ok()?;
        let bytes = self.package.part(&name)?;
        let key = media_key(&name);
        if !self.doc.media.contains_key(&key) {
            let content_type = self.package.content_type(&name);
            let media = Media {
                content_type: content_type.unwrap_or("application/octet-stream").into(),
                bytes: Arc::from(bytes),
            };
            if media.is_chart()
                && let Some(book) = workbook::read(self.package, &name)
            {
                self.doc.media.insert(workbook_key(&key), book);
            }
            self.doc.media.insert(key.clone(), media);
        }
        Some(key)
    }

    fn shape(
        &mut self,
        view: View,
        holder: usize,
        wsp: usize,
        raw: &str,
    ) -> Result<Option<Inline>, Error> {
        // Text that runs on from another shape has no story of its own, and
        // Word has no shapes with text in shapes.
        if self.boxed || view.kid(wsp, "linkedTxbx").is_some() {
            return Ok(None);
        }
        let mut shape = view.shape(holder, wsp);
        let content = view.kid(wsp, "txbx");
        if let Some(c) = content.and_then(|t| view.kid(t, "txbxContent")) {
            shape.text = self.box_text(&view.tree.nodes[c])?;
        }
        shape.origin = Some(Arc::from(raw));
        Ok(Some(Inline::Shape(shape)))
    }

    fn group(
        &mut self,
        view: View,
        holder: usize,
        wgp: usize,
        raw: &str,
    ) -> Result<Option<Inline>, Error> {
        if self.boxed {
            return Ok(None);
        }
        let mut nodes = Vec::new();
        let parts = group::read(view, wgp, 0, &mut nodes);
        if parts.parts.is_empty() || nodes.iter().any(|n| view.kid(*n, "linkedTxbx").is_some()) {
            return Ok(None);
        }
        let mut shape = group::group_shape(view.frame(holder, wgp), parts);
        let mut nodes = nodes.into_iter();
        let mut failed = Ok(());
        shape.each_part_mut(&mut |o| {
            let Some(n) = nodes.next() else {
                return;
            };
            match o {
                Inline::Image(i) => i.media = self.media(&i.media).unwrap_or_default(),
                Inline::Shape(s) => {
                    let content = view.kid(n, "txbx").and_then(|t| view.kid(t, "txbxContent"));
                    if let Some(c) = content.filter(|_| s.group.is_none() && failed.is_ok()) {
                        match self.box_text(&view.tree.nodes[c]) {
                            Ok(id) => s.text = id,
                            Err(e) => failed = Err(e),
                        }
                    }
                }
                _ => {}
            }
        });
        failed?;
        shape.origin = Some(Arc::from(raw));
        Ok(Some(Inline::Shape(shape)))
    }

    fn box_text(&mut self, n: &Node) -> Result<Option<BoxId>, Error> {
        let nodes = xml::children(self.xml, n, self.part)?;
        let id = self.doc.new_box_id();
        // A field around the shape does not go on in it.
        let code = self.code.take();
        self.boxed = true;
        let inner = n.inner();
        let trailing = self.container(Container::Box(id), &nodes, inner.start, inner.end)?;
        self.boxed = false;
        self.code = code;
        if self.doc.children(Container::Box(id)).is_none() {
            return Ok(None);
        }
        self.origins.box_trailing.insert(id, trailing);
        Ok(Some(id))
    }
}
