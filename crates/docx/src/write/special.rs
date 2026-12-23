//! Files in the document and lines for signatures.

use ed_model::doc::{Stands, embedded_ending};

use super::*;
use crate::drawing::View;
use crate::special::{self, Links};
use crate::xml::{Node, Tree};

impl Writer<'_> {
    pub(super) fn special(
        &mut self,
        i: &Image,
        stands: &Stands,
        f: &CharFormat,
    ) -> Result<String, Error> {
        if let Some(origin) = &i.origin {
            let origin = self.kept(origin)?;
            if let Some(kept) = self.kept_special(&origin, i, stands)? {
                return Ok(kept);
            }
        }
        let picture = self.media_rel(&i.media, None)?;
        let file = match stands {
            Stands::File(e) => self.file_rel(&e.file)?,
            Stands::Signature(_) => String::new(),
        };
        let mut n = self.next_drawing;
        while self.source.xml.contains(&special::shape_id(n)) {
            n += 1;
        }
        self.next_drawing = n + 1;
        let (r, decl) = self.r_attr();
        let links = Links {
            r: &r,
            decl: &decl,
            picture: &picture,
            file: &file,
        };
        let new = special::new(i, stands, &links, n, &self.w);
        self.run_around(&new, f)
    }

    /// The markup it was read from, in another size or with other words for
    /// those who cannot see it; `None` if more changed.
    fn kept_special(
        &mut self,
        origin: &str,
        i: &Image,
        stands: &Stands,
    ) -> Result<Option<String>, Error> {
        let Ok(tree) = Tree::parse(origin, 0..origin.len(), "object") else {
            return Ok(None);
        };
        let view = View {
            xml: origin,
            tree: &tree,
        };
        let holder = |n: &Node| matches!(n.local.as_str(), "object" | "pict");
        let Some(at) = tree.nodes.iter().position(holder) else {
            return Ok(None);
        };
        let Some(mut was) = special::read(view, at) else {
            return Ok(None);
        };
        let same = |id: &str, key: &str| {
            let r = self.rels.iter().find(|r| r.id == id && !r.external);
            let part = r.and_then(|r| resolve_target(Some(&self.source.part), &r.target).ok());
            let bytes = self.doc.media.get(key).map(|m| &m.bytes[..]);
            part.as_deref() == Some(key) && self.package.part(key) == bytes
        };
        let mut kept = same(&was.media, &i.media);
        if let (Some(old), Stands::File(new)) = (was.stands.as_deref_mut(), stands)
            && let Stands::File(old) = old
        {
            kept &= same(&old.file, &new.file);
            old.file = new.file.clone();
        }
        if !kept || was.stands.as_deref() != Some(stands) {
            return Ok(None);
        }
        special::patch(view, at, &was, i).map(Some)
    }

    /// The relationship to a file in the document.
    fn file_rel(&mut self, key: &str) -> Result<String, Error> {
        if let Some(id) = self.media_rels.get(key) {
            return Ok(id.clone());
        }
        let media = self.doc.media.get(key);
        let media = media.ok_or(Error::Missing("file in the document"))?;
        let dir = self.source.part.rsplit_once('/').map_or("", |(d, _)| d);
        let known = embedded_ending(&media.content_type);
        let (name, ending, kind) = match known {
            Some(ending) => ("file", ending, "package"),
            None => ("oleObject", "bin", "oleObject"),
        };
        let part = if self.package.part(key) == Some(&media.bytes[..]) {
            key.to_string()
        } else {
            let part = (1..)
                .map(|n| format!("{dir}/embeddings/{name}{n}.{ending}"))
                .find(|n| self.package.part(n).is_none())
                .expect("an unused name exists");
            let bytes = media.bytes.to_vec();
            self.package.set_part(&part, &media.content_type, bytes)?;
            part
        };
        let target = part.strip_prefix(dir).and_then(|t| t.strip_prefix('/'));
        let target = target.unwrap_or(&part).to_string();
        let id = self.add_rel(kind, &target, false)?;
        self.media_rels.insert(key.to_string(), id.clone());
        Ok(id)
    }
}
