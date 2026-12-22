//! Form fields: reading, filling, and copying them to another file.

use std::collections::{HashMap, HashSet};

use crate::Error;
use crate::document::{Document, Rect};
use crate::field_look::ShapeText;
use crate::object::{Dict, Object};
use crate::pages::Import;

const MAX_FIELDS: usize = 200_000;
const MAX_DEPTH: usize = 32;
const MAX_TEXT: usize = 4 << 20;

const READ_ONLY: i64 = 1;
const REQUIRED: i64 = 1 << 1;
pub(crate) const MULTILINE: i64 = 1 << 12;
pub(crate) const PASSWORD: i64 = 1 << 13;
const NO_TOGGLE_TO_OFF: i64 = 1 << 14;
pub(crate) const RADIO: i64 = 1 << 15;
pub(crate) const PUSH_BUTTON: i64 = 1 << 16;
pub(crate) const COMBO: i64 = 1 << 17;
const EDIT: i64 = 1 << 18;
const MULTI_SELECT: i64 = 1 << 21;
pub(crate) const COMB: i64 = 1 << 24;
const IN_UNISON: i64 = 1 << 25;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Text {
        multiline: bool,
        /// In characters.
        max_length: Option<usize>,
    },
    CheckBox,
    /// One of the widgets can be on.
    Radio,
    Choice {
        /// What the user sees.
        options: Vec<String>,
        /// Takes text that is not among the options.
        editable: bool,
        multiple: bool,
    },
    Button,
    Signature,
}

/// A place where a field shows on a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Widget {
    /// `None` for one that is on no page.
    pub page: Option<usize>,
    /// In page units; y grows upwards.
    pub rect: Rect,
    /// For check boxes and radio buttons.
    pub checked: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// Stays the same as long as the document is open, also in its clones.
    pub id: u32,
    /// The full name, with dots between its parts.
    pub name: String,
    /// What to call the field when talking to the user; often empty.
    pub label: String,
    pub kind: FieldKind,
    /// The text, or the chosen options as the user sees them.
    pub values: Vec<String>,
    pub read_only: bool,
    pub required: bool,
    pub widgets: Vec<Widget>,
}

/// A signature that someone gave. Whether it is genuine is not checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    /// The name of its field.
    pub field: String,
    /// The signer as the file has it; may be empty.
    pub signer: String,
    pub reason: String,
    /// Such as `D:20261222101500+05'45'`.
    pub date: String,
    /// Nothing was added to the file after signing.
    pub covers_file: bool,
    /// For the signature of the author, what may be changed without breaking
    /// it: 1 nothing, 2 filling fields and signing, 3 annotations as well.
    pub allows: Option<u8>,
}

/// An option of a choice field.
pub(crate) struct Choice {
    pub export: Object,
    pub shown: String,
}

impl Document {
    /// The dictionary of the form, empty if there is none.
    pub(crate) fn form_dict(&self) -> Dict {
        let form = self
            .catalog()
            .and_then(|root| self.lookup(&root, "AcroForm"));
        match form {
            Ok(Object::Dict(form)) => form,
            _ => Dict::default(),
        }
    }

    fn set_form_dict(&mut self, form: Dict) -> Result<(), Error> {
        let mut catalog = self.catalog()?;
        match catalog.get("AcroForm").and_then(Object::as_reference) {
            Some(reference) => self.replace(reference.number, Object::Dict(form)),
            None => {
                catalog.set("AcroForm", Object::Dict(form));
                self.set_catalog(catalog);
            }
        }
        Ok(())
    }

    /// An attribute of a field or widget, its own or that of a parent.
    pub(crate) fn field_value(&self, dict: &Dict, key: &str) -> Object {
        let mut dict = dict.clone();
        for _ in 0..MAX_DEPTH {
            match self.lookup(&dict, key) {
                Ok(Object::Null) | Err(_) => {}
                Ok(value) => return value,
            }
            match self.lookup(&dict, "Parent") {
                Ok(Object::Dict(parent)) => dict = parent,
                _ => break,
            }
        }
        Object::Null
    }

    pub(crate) fn field_flags(&self, dict: &Dict) -> i64 {
        self.field_value(dict, "Ff").as_int().unwrap_or(0)
    }

    /// A text that is a string or a stream.
    pub(crate) fn field_text(&self, value: &Object) -> Option<String> {
        match value {
            Object::String(bytes) => Some(crate::text_string(bytes)),
            Object::Stream(stream) => {
                let data = self.decode_data(stream, MAX_TEXT, 0).ok()?;
                Some(crate::text_string(&data))
            }
            _ => None,
        }
    }

    pub(crate) fn field_choices(&self, dict: &Dict) -> Vec<Choice> {
        let options = self.field_value(dict, "Opt");
        let options = options.as_array().unwrap_or_default().iter();
        let read = |option: &Object| {
            let option = self.resolve(option).ok()?;
            let (export, shown) = match option.as_array() {
                Some([export, shown, ..]) => {
                    (self.resolve(export).ok()?, self.resolve(shown).ok()?)
                }
                _ => (option.clone(), option),
            };
            let shown = self.field_text(&shown)?;
            Some(Choice { export, shown })
        };
        options.filter_map(read).collect()
    }

    /// The values of a text or choice field as the user sees them.
    pub(crate) fn field_values(&self, dict: &Dict) -> Vec<String> {
        let value = self.field_value(dict, "V");
        let values = match value {
            Object::Array(values) => values,
            other => vec![other],
        };
        let choices = self.field_choices(dict);
        let known: HashMap<Vec<u8>, &str> = choices
            .iter()
            .rev()
            .filter_map(|choice| Some((choice.export.as_string()?.to_vec(), &*choice.shown)))
            .collect();
        let read = |value: &Object| {
            let value = self.resolve(value).ok()?;
            if let Some(shown) = value.as_string().and_then(|v| known.get(v)) {
                return Some((*shown).to_owned());
            }
            self.field_text(&value)
        };
        values.iter().filter_map(read).collect()
    }

    /// All fields that can hold a value, with the numbers of their widgets.
    fn field_nodes(&self) -> Vec<(u32, String, Dict, Vec<u32>)> {
        let form = self.form_dict();
        let fields = self.lookup(&form, "Fields").unwrap_or(Object::Null);
        let fields = fields.as_array().unwrap_or_default().iter().rev();
        let mut waiting: Vec<(Object, String)> =
            fields.map(|field| (field.clone(), String::new())).collect();
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        while let Some((object, mut name)) = waiting.pop() {
            let Some(number) = object.as_reference().map(|reference| reference.number) else {
                continue;
            };
            if seen.len() >= MAX_FIELDS || !seen.insert(number) {
                continue;
            }
            let Ok(Object::Dict(dict)) = self.object(number) else {
                continue;
            };
            if dict.get("T").is_some() {
                // Names in circles or thousands of levels would only grow.
                if name.len() > 4096 {
                    continue;
                }
                if !name.is_empty() {
                    name.push('.');
                }
                name += &self.text_of(&dict, "T");
            }
            let kids = self.lookup(&dict, "Kids").unwrap_or(Object::Null);
            let kids = kids.as_array().unwrap_or_default();
            let mut widgets = Vec::new();
            for kid in kids.iter().rev() {
                let is_field = match self.resolve(kid) {
                    Ok(Object::Dict(dict)) => dict.get("T").is_some() || dict.get("Kids").is_some(),
                    _ => continue,
                };
                if is_field {
                    waiting.push((kid.clone(), name.clone()));
                } else if let Some(kid) = kid.as_reference() {
                    widgets.push(kid.number);
                }
            }
            widgets.reverse();
            if kids.is_empty() && dict.get("Rect").is_some() {
                widgets.push(number);
            }
            if kids.is_empty() || !widgets.is_empty() {
                out.push((number, name, dict, widgets));
            }
        }
        out
    }

    fn field_kind(&self, dict: &Dict) -> Option<FieldKind> {
        let flags = self.field_flags(dict);
        let has = |flag| flags & flag != 0;
        Some(match self.field_value(dict, "FT").as_name()? {
            b"Tx" => {
                let most = self.field_value(dict, "MaxLen").as_int();
                FieldKind::Text {
                    multiline: has(MULTILINE),
                    max_length: most.and_then(|most| usize::try_from(most).ok()),
                }
            }
            b"Btn" if has(PUSH_BUTTON) => FieldKind::Button,
            b"Btn" if has(RADIO) => FieldKind::Radio,
            b"Btn" => FieldKind::CheckBox,
            b"Ch" => {
                let choices = self.field_choices(dict).into_iter();
                FieldKind::Choice {
                    options: choices.map(|choice| choice.shown).collect(),
                    editable: has(COMBO) && has(EDIT),
                    multiple: has(MULTI_SELECT),
                }
            }
            b"Sig" => FieldKind::Signature,
            _ => return None,
        })
    }

    /// The fields of the form, in the order of the file.
    pub fn fields(&self) -> Vec<Field> {
        let nodes = self.field_nodes();
        let mut places = HashMap::new();
        if !nodes.is_empty() {
            for index in 0..self.page_count() {
                let Ok(page) = self.page(index) else { continue };
                let list = self.lookup(&page.dict, "Annots").unwrap_or(Object::Null);
                let list = list.as_array().unwrap_or_default().iter();
                for number in list.filter_map(Object::as_reference) {
                    places.entry(number.number).or_insert(index);
                }
            }
        }
        let read = |(id, name, dict, widgets): (u32, String, Dict, Vec<u32>)| {
            let kind = self.field_kind(&dict)?;
            let flags = self.field_flags(&dict);
            let widgets = widgets.into_iter().filter_map(|number| {
                let object = self.object(number).ok()?;
                let widget = object.as_dict()?;
                let state = self.lookup(widget, "AS").unwrap_or(Object::Null);
                Some(Widget {
                    page: places.get(&number).copied(),
                    rect: self.rect(&self.lookup(widget, "Rect").ok()?)?,
                    checked: matches!(kind, FieldKind::CheckBox | FieldKind::Radio)
                        && state.as_name().is_some_and(|state| state != b"Off"),
                })
            });
            Some(Field {
                id,
                name,
                label: self.text_of(&dict, "TU"),
                widgets: widgets.collect(),
                values: match kind {
                    FieldKind::Text { .. } | FieldKind::Choice { .. } => self.field_values(&dict),
                    _ => Vec::new(),
                },
                kind,
                read_only: flags & READ_ONLY != 0,
                required: flags & REQUIRED != 0,
            })
        };
        nodes.into_iter().filter_map(read).collect()
    }

    /// A field's dictionary, kind and the numbers of its widgets.
    fn field(&self, id: u32) -> Result<(Dict, FieldKind, Vec<u32>), Error> {
        let Object::Dict(dict) = self.object(id)? else {
            return Err(Error::NoSuchField);
        };
        let kind = self.field_kind(&dict).ok_or(Error::NoSuchField)?;
        let kids = self.lookup(&dict, "Kids")?;
        let widgets = match kids.as_array() {
            Some(kids) if !kids.is_empty() => {
                let kids = kids.iter().filter_map(Object::as_reference);
                let kids = kids.map(|kid| kid.number);
                let is_widget = |number: &u32| {
                    let kid = self.object(*number);
                    let kid = kid.as_ref().ok().and_then(Object::as_dict);
                    kid.is_some_and(|kid| kid.get("T").is_none() && kid.get("Kids").is_none())
                };
                kids.filter(is_widget).collect()
            }
            _ => vec![id],
        };
        Ok((dict, kind, widgets))
    }

    /// The form in XML that some files have besides would show old values.
    fn drop_xml_form(&mut self) -> Result<(), Error> {
        let mut form = self.form_dict();
        if form.get("XFA").is_some() {
            form.remove("XFA");
            self.set_form_dict(form)?;
        }
        Ok(())
    }

    /// Draws the widgets of a field anew.
    fn renew_looks(&mut self, widgets: &[u32], shape: ShapeText) -> Result<(), Error> {
        let mut is_missing = false;
        for &number in widgets {
            let Object::Dict(mut widget) = self.object(number)? else {
                continue;
            };
            if self.rect(&self.lookup(&widget, "Rect")?).is_none() {
                continue;
            }
            match self.widget_look(&widget, shape) {
                Some(look) => {
                    let mut looks = Dict::default();
                    looks.set("N", self.add(Object::Stream(look)));
                    widget.set("AP", Object::Dict(looks));
                }
                None => {
                    widget.remove("AP");
                    is_missing = true;
                }
            }
            self.replace(number, Object::Dict(widget));
        }
        if is_missing {
            let mut form = self.form_dict();
            form.set("NeedAppearances", Object::Bool(true));
            self.set_form_dict(form)?;
        }
        Ok(())
    }

    /// Fills in a text field, or a choice field that takes any text.
    ///
    /// `shape` gives the outlines of text that the font of the field does not
    /// have, such as Devanagari. If it gives none, other programs are asked
    /// to draw the field.
    pub fn set_field_text(&mut self, id: u32, text: &str, shape: ShapeText) -> Result<(), Error> {
        let (mut dict, kind, widgets) = self.field(id)?;
        let mut text = text.replace("\r\n", "\n").replace('\r', "\n");
        match kind {
            FieldKind::Text {
                multiline,
                max_length,
            } => {
                if !multiline {
                    text = text.replace('\n', " ");
                }
                if max_length.is_some_and(|most| most > 0 && text.chars().count() > most) {
                    return Err(Error::WrongValue("the text is too long for the field"));
                }
            }
            FieldKind::Choice { editable: true, .. } => {
                text = text.replace('\n', " ");
                dict.remove("I");
            }
            _ => return Err(Error::WrongValue("the field does not take text")),
        }
        dict.set("V", crate::annotations::text_object(&text));
        // A formatted copy would go on saying the old text.
        dict.remove("RV");
        self.replace(id, Object::Dict(dict));
        self.drop_xml_form()?;
        self.renew_looks(&widgets, shape)
    }

    /// Chooses options of a choice field by their places in its list.
    pub fn set_field_choice(
        &mut self,
        id: u32,
        chosen: &[usize],
        shape: ShapeText,
    ) -> Result<(), Error> {
        let (mut dict, kind, widgets) = self.field(id)?;
        let FieldKind::Choice { multiple, .. } = kind else {
            return Err(Error::WrongValue("the field has no options"));
        };
        let mut chosen = chosen.to_vec();
        chosen.sort_unstable();
        chosen.dedup();
        if chosen.len() > 1 && !multiple {
            return Err(Error::WrongValue("the field takes only one option"));
        }
        let choices = self.field_choices(&dict);
        let mut values = Vec::new();
        for &index in &chosen {
            let choice = choices.get(index);
            let choice = choice.ok_or(Error::WrongValue("the field has no such option"))?;
            values.push(choice.export.clone());
        }
        // Null hides what a parent might have.
        dict.set(
            "V",
            match values.len() {
                0 => Object::String(Vec::new()),
                1 => values.remove(0),
                _ => Object::Array(values),
            },
        );
        let chosen = chosen.into_iter().map(|index| Object::Int(index as i64));
        dict.set("I", Object::Array(chosen.collect()));
        self.replace(id, Object::Dict(dict));
        self.drop_xml_form()?;
        self.renew_looks(&widgets, shape)
    }

    /// The name of the state in which a check box or radio button is on.
    fn on_state(&self, widget: &Dict) -> Option<Vec<u8>> {
        let looks = self.lookup(widget, "AP").ok()?;
        let looks = self.lookup(looks.as_dict()?, "N").ok()?;
        let Object::Dict(states) = looks else {
            return None;
        };
        let mut names = states.entries.into_iter().map(|(name, _)| name);
        names.find(|name| name != b"Off")
    }

    /// Turns a check box or radio button on or off. `widget` is its place in
    /// [`Field::widgets`].
    pub fn set_field_checked(&mut self, id: u32, widget: usize, on: bool) -> Result<(), Error> {
        let (mut dict, kind, widgets) = self.field(id)?;
        let is_radio = kind == FieldKind::Radio;
        if !is_radio && kind != FieldKind::CheckBox {
            return Err(Error::WrongValue("the field cannot be checked"));
        }
        if widget >= widgets.len() {
            return Err(Error::NoSuchField);
        }
        let flags = self.field_flags(&dict);
        if !on && is_radio && flags & NO_TOGGLE_TO_OFF != 0 {
            return Ok(());
        }
        // Widgets without looks get their own.
        let mut states = Vec::new();
        for (index, &number) in widgets.iter().enumerate() {
            let Object::Dict(mut dict) = self.object(number)? else {
                return Err(Error::NoSuchField);
            };
            let state = match self.on_state(&dict) {
                Some(state) => state,
                None => {
                    let state = if is_radio {
                        index.to_string()
                    } else {
                        "Yes".to_owned()
                    };
                    let mut looks = Dict::default();
                    for name in [&*state, "Off"] {
                        dict.set("AS", Object::name(name));
                        if let Some(look) = self.widget_look(&dict, &|_| None) {
                            looks.set(name, self.add(Object::Stream(look)));
                        }
                    }
                    let mut normal = Dict::default();
                    normal.set("N", Object::Dict(looks));
                    dict.set("AP", Object::Dict(normal));
                    self.replace(number, Object::Dict(dict));
                    state.into_bytes()
                }
            };
            states.push(state);
        }
        let chosen = states[widget].clone();
        for (index, (&number, state)) in widgets.iter().zip(&states).enumerate() {
            let Object::Dict(mut dict) = self.object(number)? else {
                continue;
            };
            let together = !is_radio || flags & IN_UNISON != 0;
            let is_on = on && *state == chosen && (together || index == widget);
            let state = if is_on { state } else { &b"Off".to_vec() };
            dict.set("AS", Object::Name(state.clone()));
            self.replace(number, Object::Dict(dict));
        }
        // The field may be its own widget.
        if let Object::Dict(new) = self.object(id)? {
            dict = new;
        }
        let value = if on { chosen } else { b"Off".to_vec() };
        dict.set("V", Object::Name(value));
        self.replace(id, Object::Dict(dict));
        self.drop_xml_form()
    }

    /// The signatures in the file. Any change to a signed file, even one that
    /// is allowed, shows in programs that check them, so the app should warn
    /// before it saves one.
    pub fn signatures(&self) -> Vec<Signature> {
        let certified = || {
            let perms = self.lookup(&self.catalog().ok()?, "Perms").ok()?;
            perms.as_dict()?.get("DocMDP")?.as_reference()
        };
        let certified = certified();
        let mut out = Vec::new();
        for (_, field, dict, _) in self.field_nodes() {
            if !self.field_value(&dict, "FT").is_name("Sig") {
                continue;
            }
            let Object::Dict(signature) = self.field_value(&dict, "V") else {
                continue;
            };
            let number = dict.get("V").and_then(Object::as_reference);
            let get = |key: &str| self.lookup(&signature, key).unwrap_or(Object::Null);
            let range = self.numbers_of(&get("ByteRange"), 4);
            let end = range.map(|range| range[2] + range[3]);
            let is_white = |byte: &u8| byte.is_ascii_whitespace();
            let covers_file = end.is_some_and(|end| {
                let rest = self.data().get(end as usize..);
                end > 0.0 && rest.is_some_and(|rest| rest.iter().all(is_white))
            });
            let allows = self.allowed_changes(&get("Reference"));
            let is_certified = certified.is_some() && certified == number;
            out.push(Signature {
                field,
                signer: self.text_of(&signature, "Name"),
                reason: self.text_of(&signature, "Reason"),
                date: self.text_of(&signature, "M"),
                covers_file,
                allows: allows.or(is_certified.then_some(2)),
            });
        }
        out
    }

    /// The level in the transform parameters of an author's signature.
    fn allowed_changes(&self, references: &Object) -> Option<u8> {
        references.as_array()?.iter().find_map(|reference| {
            let reference = self.resolve(reference).ok()?;
            let reference = reference.as_dict()?;
            let method = self.lookup(reference, "TransformMethod").ok()?;
            if !method.is_name("DocMDP") {
                return None;
            }
            let parameters = self.lookup(reference, "TransformParams").ok()?;
            let level = self.lookup(parameters.as_dict()?, "P").ok()?.as_int();
            Some(level.unwrap_or(2).clamp(1, 3) as u8)
        })
    }

    /// Whether saving changes would touch a signed file.
    pub fn is_signed(&self) -> bool {
        !self.signatures().is_empty()
    }

    /// Makes the copied widgets of another file fields of this one.
    pub(crate) fn import_fields(
        &mut self,
        other: &Document,
        annotated: &[Vec<(Option<u32>, Dict)>],
        import: &mut Import,
    ) -> Result<(), Error> {
        let mut kept = HashSet::new();
        let mut roots = Vec::new();
        for (number, dict) in annotated.iter().flatten() {
            let subtype = other.lookup(dict, "Subtype").unwrap_or(Object::Null);
            let Some(number) = number.filter(|_| subtype.is_name("Widget")) else {
                continue;
            };
            let Some(&new) = import.numbers.get(&number) else {
                continue;
            };
            kept.insert(new);
            let mut root = (number, dict.clone());
            for _ in 0..MAX_DEPTH {
                let Some(parent) = root.1.get("Parent").and_then(Object::as_reference) else {
                    break;
                };
                let Ok(Object::Dict(dict)) = other.object(parent.number) else {
                    break;
                };
                root = (parent.number, dict);
            }
            if let Some(&root) = import.numbers.get(&root.0) {
                roots.push(root);
            }
        }
        if roots.is_empty() {
            return Ok(());
        }
        let mut known = HashSet::new();
        roots.retain(|root| known.insert(*root));

        let theirs = other.form_dict();
        let mut form = self.form_dict();
        let fields = self.lookup(&form, "Fields").unwrap_or(Object::Null);
        let mut fields = fields.as_array().unwrap_or_default().to_vec();
        let name_of = |document: &Self, field: &Object| match document.resolve(field) {
            Ok(Object::Dict(field)) => document.text_of(&field, "T"),
            _ => String::new(),
        };
        let mut names: HashSet<String> = fields.iter().map(|field| name_of(self, field)).collect();
        for root in roots {
            self.prune_field(root, &kept, 0);
            let Ok(Object::Dict(mut dict)) = self.object(root) else {
                continue;
            };
            let name = self.text_of(&dict, "T");
            let mut free = name.clone();
            let mut count = 1;
            while !names.insert(free.clone()) {
                count += 1;
                free = format!("{name}_{count}");
            }
            if free != name {
                dict.set("T", crate::annotations::text_object(&free));
            }
            for key in ["DA", "Q"] {
                if let (None, Some(value)) = (dict.get(key), theirs.get(key)) {
                    dict.set(key, import.value(self, value, 0));
                }
            }
            self.replace(root, Object::Dict(dict));
            fields.push(Object::reference(root));
        }
        form.set("Fields", Object::Array(fields));

        // The fonts that the fields name.
        let dict_in = |document: &Document, dict: &Dict, key: &str| match document.lookup(dict, key)
        {
            Ok(Object::Dict(dict)) => dict,
            _ => Dict::default(),
        };
        let mut resources = dict_in(self, &form, "DR");
        let mut fonts = dict_in(self, &resources, "Font");
        let their_fonts = dict_in(other, &dict_in(other, &theirs, "DR"), "Font");
        for (name, font) in &their_fonts.entries {
            if fonts.get_bytes(name).is_none() {
                fonts
                    .entries
                    .push((name.clone(), import.value(self, font, 0)));
            }
        }
        resources.set("Font", Object::Dict(fonts));
        form.set("DR", Object::Dict(resources));
        import.finish(self)?;
        self.set_form_dict(form)
    }

    /// Takes the widgets of pages that were not copied out of a field, and
    /// the signature, which does not hold for a copy. Says whether anything
    /// is left.
    fn prune_field(&mut self, number: u32, kept: &HashSet<u32>, depth: usize) -> bool {
        let Ok(Object::Dict(mut dict)) = self.object(number) else {
            return false;
        };
        if dict.get("FT").is_some_and(|kind| kind.is_name("Sig")) {
            dict.remove("V");
            dict.remove("Lock");
        }
        let kids = self.lookup(&dict, "Kids").unwrap_or(Object::Null);
        let Some(kids) = kids.as_array().filter(|_| depth < MAX_DEPTH) else {
            self.replace(number, Object::Dict(dict));
            return kept.contains(&number);
        };
        // Against circles.
        dict.remove("Kids");
        self.replace(number, Object::Dict(dict.clone()));
        let mut left = Vec::new();
        for kid in kids {
            let kid_number = kid.as_reference().map(|reference| reference.number);
            if kid_number.is_some_and(|kid| self.prune_field(kid, kept, depth + 1)) {
                left.push(kid.clone());
            }
        }
        let is_left = !left.is_empty();
        dict.set("Kids", Object::Array(left));
        self.replace(number, Object::Dict(dict));
        is_left
    }
}
