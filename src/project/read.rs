//! Reads JSON values into the format's types. An error names its place by ids, and reading goes on after an unknown field.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Display};
use std::marker::PhantomData;

use serde::de::value::{MapAccessDeserializer, SeqAccessDeserializer, StrDeserializer};
use serde::de::{DeserializeSeed, Error as _, IntoDeserializer, MapAccess, SeqAccess, Unexpected, Visitor};
use serde::{forward_to_deserialize_any, Deserialize, Deserializer};
use serde_json::Value;

use super::check::{Finding, Severity};
use super::format::Kind;

/// What the places in one output's film share.
pub struct Source {
    output: String,
    /// Which entry of a choice was taken, by the path of the choice.
    picked: RefCell<BTreeMap<String, String>>,
}

impl Source {
    pub fn new(output: &str) -> Source {
        Source { output: output.into(), picked: RefCell::default() }
    }
}

/// A place in the project. List items are named by id, and an element directly under its layout or scene, however deep it is.
#[derive(Clone)]
pub struct Spot<'a> {
    source: &'a Source,
    path: String,
    scene: Option<String>,
    element: Option<String>,
    /// Path of the `elements` list this place is in.
    elements: String,
}

/// The id of a list item, which for a scene's own elements is the id of the element inside.
pub fn id_of(item: &Value) -> Option<&str> {
    item.get("id").or_else(|| item.get("element")?.get("id"))?.as_str()
}

impl<'a> Spot<'a> {
    pub fn root(source: &'a Source, name: &str) -> Self {
        Spot { source, path: name.into(), scene: None, element: None, elements: String::new() }
    }

    fn last(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or_default()
    }

    fn join(path: &str, step: &str) -> String {
        if path.is_empty() {
            step.into()
        } else {
            format!("{path}/{step}")
        }
    }

    pub fn key(&self, key: &str) -> Self {
        let element = if self.last() == "overrides" && self.scene.is_some() { Some(key.into()) } else { self.element.clone() };
        Spot { path: Self::join(&self.path, key), element, ..self.clone() }
    }

    /// An element of the list this place is in.
    pub fn element(&self, id: &str) -> Self {
        let elements = if self.elements.is_empty() { &self.path } else { &self.elements };
        Spot { path: Self::join(elements, id), element: Some(id.into()), elements: elements.clone(), ..self.clone() }
    }

    pub fn scene(&self, id: &str) -> Self {
        Spot { scene: Some(id.into()), ..self.key(id) }
    }

    pub fn item(&self, item: &Value, index: usize) -> Self {
        let Some(id) = id_of(item) else { return self.key(&index.to_string()) };
        match self.last() {
            "elements" | "children" => self.element(id),
            "scenes" => self.scene(id),
            _ => self.key(id),
        }
    }

    pub fn child(&self, key: &str, value: &Value) -> Self {
        match (key, id_of(value)) {
            ("element", Some(_)) if self.element.is_some() => self.clone(),
            ("item", Some(id)) if self.element.is_some() => self.element(id),
            _ => self.key(key),
        }
    }

    /// Notes that the value here is this entry of a choice.
    pub fn picked(&self, key: &str) {
        let mut picked = self.source.picked.borrow_mut();
        let keys = picked.entry(self.path.clone()).or_default();
        *keys = Self::join(keys, key);
    }

    /// The path in the files, with the chosen entries.
    fn shown(&self) -> String {
        let picked = self.source.picked.borrow();
        let (mut path, mut shown) = (String::new(), String::new());
        for step in self.path.split('/') {
            path = Self::join(&path, step);
            shown = Self::join(&shown, step);
            if let Some(key) = picked.get(&path) {
                shown = Self::join(&shown, key);
            }
        }
        shown
    }

    pub fn error(&self, code: &'static str, message: String, fix: Option<String>) -> Finding {
        let shown = self.shown();
        Finding {
            code,
            severity: Severity::Error,
            path: self.path.clone(),
            outputs: vec![self.source.output.clone()],
            scene: self.scene.clone(),
            element: self.element.clone(),
            time: None,
            message: if shown.is_empty() { message } else { format!("{shown}: {message}") },
            fix,
        }
    }
}

/// The end of a message about an unknown name, and the fix.
pub fn suggestion<'a>(name: &str, known: impl Iterator<Item = &'a str>) -> (String, String) {
    let known: Vec<&str> = known.collect();
    let close = known.iter().map(|k| (distance(name, k), k)).min().filter(|(distance, _)| *distance <= name.chars().count() / 3);
    match close {
        Some((_, close)) => (format!(", did you mean {close}?"), format!("write \"{close}\"")),
        None => (format!("; known: {}", known.join(", ")), format!("use one of: {}", known.join(", "))),
    }
}

/// Letters to add, remove or replace to get from one word to the other.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut diagonal = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let replaced = diagonal + usize::from(x != *y);
            diagonal = row[j + 1];
            row[j + 1] = replaced.min(diagonal + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

/// Reads a value, or adds what is wrong with it to `found`.
pub fn read<'de, T: Deserialize<'de>>(value: &'de Value, at: &Spot<'de>, found: &mut Vec<Finding>) -> Option<T> {
    let new = RefCell::new(Vec::new());
    let read = T::deserialize(Reader { value, at: at.clone(), found: &new }).ok();
    let new = new.into_inner();
    let read = read.filter(|_| new.is_empty());
    found.extend(new);
    read
}

#[derive(Debug)]
pub struct Fault {
    code: &'static str,
    message: String,
    fix: Option<String>,
    /// The unknown field the fault is about.
    field: Option<String>,
    /// Whether it is among the findings already.
    noted: bool,
}

impl Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Fault {}

impl serde::de::Error for Fault {
    fn custom<T: Display>(message: T) -> Self {
        Fault { code: "invalid-value", message: message.to_string(), fix: None, field: None, noted: false }
    }

    fn unknown_field(field: &str, expected: &'static [&'static str]) -> Self {
        let (hint, fix) = suggestion(field, expected.iter().copied());
        let message = format!("unknown field{hint}");
        Fault { code: "unknown-field", message, fix: Some(fix), field: Some(field.into()), noted: false }
    }

    fn unknown_variant(variant: &str, expected: &'static [&'static str]) -> Self {
        let (hint, fix) = suggestion(variant, expected.iter().copied());
        Fault { fix: Some(fix), ..Fault::custom(format!("\"{variant}\" is not allowed here{hint}")) }
    }
}

struct Reader<'de, 'f> {
    value: &'de Value,
    at: Spot<'de>,
    found: &'f RefCell<Vec<Finding>>,
}

impl<'de, 'f> Reader<'de, 'f> {
    fn note(&self, fault: Fault) -> Fault {
        if !fault.noted {
            let at = fault.field.as_ref().map_or_else(|| self.at.clone(), |field| self.at.key(field));
            self.found.borrow_mut().push(at.error(fault.code, fault.message.clone(), fault.fix.clone()));
        }
        Fault { noted: true, ..fault }
    }

    fn unexpected(&self) -> Unexpected<'de> {
        match self.value {
            Value::Null => Unexpected::Unit,
            Value::Bool(b) => Unexpected::Bool(*b),
            Value::Number(n) => Unexpected::Float(n.as_f64().unwrap_or_default()),
            Value::String(s) => Unexpected::Str(s),
            Value::Array(_) => Unexpected::Seq,
            Value::Object(_) => Unexpected::Map,
        }
    }

    /// Notes the fields that do not belong to the struct and returns the others.
    fn fields(&self, name: &str, known: &'static [&'static str]) -> Entries<'de, 'f> {
        let kind = self.value.get("kind").filter(|_| name == "Element").and_then(|kind| Kind::deserialize(kind).ok());
        let mut entries = Vec::new();
        for (key, value) in self.value.as_object().into_iter().flatten() {
            if !known.contains(&key.as_str()) {
                self.note(Fault::unknown_field(key, known));
                continue;
            }
            if let Some(kind) = kind.filter(|kind| !kind.uses(key)) {
                let id = id_of(self.value).unwrap_or_default();
                let message = format!("element \"{id}\" is of kind {}, which does not use `{key}`", kind.name());
                self.found.borrow_mut().push(self.at.error("kind-mismatch", message, Some(format!("remove `{key}`"))));
            }
            entries.push((key.as_str(), value));
        }
        self.entries(entries)
    }

    fn entries(&self, entries: Vec<(&'de str, &'de Value)>) -> Entries<'de, 'f> {
        Entries { entries: entries.into_iter(), value: None, at: self.at.clone(), found: self.found }
    }
}

struct Entries<'de, 'f> {
    entries: std::vec::IntoIter<(&'de str, &'de Value)>,
    value: Option<(&'de str, &'de Value)>,
    at: Spot<'de>,
    found: &'f RefCell<Vec<Finding>>,
}

impl<'de> MapAccess<'de> for Entries<'de, '_> {
    type Error = Fault;

    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Fault> {
        self.value = self.entries.next();
        let key = |(key, _): (&'de str, _)| seed.deserialize(IntoDeserializer::<Fault>::into_deserializer(key));
        self.value.map(key).transpose()
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Fault> {
        let (key, value) = self.value.take().ok_or_else(|| Fault::custom("a value without its key"))?;
        seed.deserialize(Reader { value, at: self.at.child(key, value), found: self.found })
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.entries.len())
    }
}

struct Items<'de, 'f> {
    items: std::iter::Enumerate<std::slice::Iter<'de, Value>>,
    at: Spot<'de>,
    found: &'f RefCell<Vec<Finding>>,
}

impl<'de> SeqAccess<'de> for Items<'de, '_> {
    type Error = Fault;

    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>, Fault> {
        let item = self.items.next();
        item.map(|(i, value)| seed.deserialize(Reader { value, at: self.at.item(value, i), found: self.found })).transpose()
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.items.len())
    }
}

impl<'de> Deserializer<'de> for Reader<'de, '_> {
    type Error = Fault;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Fault> {
        let read = match self.value {
            Value::Null => visitor.visit_unit(),
            Value::Bool(b) => visitor.visit_bool(*b),
            Value::Number(n) => match (n.as_u64(), n.as_i64()) {
                (Some(n), _) => visitor.visit_u64(n),
                (_, Some(n)) => visitor.visit_i64(n),
                _ => visitor.visit_f64(n.as_f64().unwrap_or(f64::NAN)),
            },
            Value::String(s) => visitor.visit_borrowed_str(s),
            Value::Array(list) => {
                let mut items = Items { items: list.iter().enumerate(), at: self.at.clone(), found: self.found };
                visitor.visit_seq(&mut items).and_then(|read| match items.items.len() {
                    0 => Ok(read),
                    left => Err(Fault::custom(format!("{} items, {left} more than allowed", list.len()))),
                })
            }
            Value::Object(map) => visitor.visit_map(self.entries(map.iter().map(|(key, value)| (key.as_str(), value)).collect())),
        };
        read.map_err(|fault| self.note(fault))
    }

    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Fault> {
        match self.value.as_f64() {
            Some(n) if !(n as f32).is_finite() => Err(self.note(Fault::custom(format!("{n} is out of range")))),
            _ => self.deserialize_any(visitor),
        }
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Fault> {
        match self.value {
            Value::Null => visitor.visit_none(),
            _ => visitor.visit_some(self),
        }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _: &'static str, visitor: V) -> Result<V::Value, Fault> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Fault> {
        if !self.value.is_object() {
            return Err(self.note(Fault::invalid_type(self.unexpected(), &"an object")));
        }
        visitor.visit_map(self.fields(name, fields)).map_err(|fault| self.note(fault))
    }

    fn deserialize_enum<V: Visitor<'de>>(self, _: &'static str, names: &'static [&'static str], visitor: V) -> Result<V::Value, Fault> {
        let read = match self.value {
            Value::String(name) => visitor.visit_enum(StrDeserializer::<Fault>::new(name)),
            _ => Err(Fault::invalid_type(self.unexpected(), &format!("one of: {}", names.join(", ")).as_str())),
        };
        read.map_err(|fault| self.note(fault))
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f64 char str string bytes byte_buf unit unit_struct
        seq tuple tuple_struct map identifier ignored_any
    }
}

/// A list that reads on after a bad item, so every item's errors are found at once.
pub fn list<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Vec<T>, D::Error> {
    struct List<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for List<T> {
        type Value = Vec<T>;

        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("a list")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<T>, A::Error> {
            let (mut items, mut failed) = (Vec::new(), None);
            loop {
                match seq.next_element() {
                    Ok(Some(item)) => items.push(item),
                    Ok(None) => return failed.map_or(Ok(items), Err),
                    // Only a source that knows its length is sure to move on after an error.
                    Err(e) if seq.size_hint().is_none() => return Err(e),
                    Err(e) => failed = failed.or(Some(e)),
                }
            }
        }
    }
    d.deserialize_seq(List(PhantomData))
}

/// A map that reads on after a bad value, as `list` does.
pub fn map<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<BTreeMap<String, T>, D::Error> {
    struct Named<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for Named<T> {
        type Value = BTreeMap<String, T>;

        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("an object")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<Self::Value, A::Error> {
            let (mut read, mut failed) = (BTreeMap::new(), None);
            while let Some(key) = entries.next_key()? {
                match entries.next_value() {
                    Ok(value) => drop(read.insert(key, value)),
                    Err(e) if entries.size_hint().is_none() => return Err(e),
                    Err(e) => failed = failed.or(Some(e)),
                }
            }
            failed.map_or(Ok(read), Err)
        }
    }
    d.deserialize_map(Named(PhantomData))
}

/// A type written in more than one way, such as a number or a word.
/// serde's own `untagged` would lose the place of an error and accept unknown fields.
pub trait Loose<'de>: Sized {
    const EXPECTS: &'static str;

    fn number(_: f64) -> Option<Self> {
        None
    }

    fn text(_: &str) -> Option<Self> {
        None
    }

    fn list<D: Deserializer<'de>>(_: D) -> Result<Self, D::Error> {
        Err(D::Error::invalid_type(Unexpected::Seq, &Self::EXPECTS))
    }

    fn object<D: Deserializer<'de>>(_: D) -> Result<Self, D::Error> {
        Err(D::Error::invalid_type(Unexpected::Map, &Self::EXPECTS))
    }
}

struct LooseVisitor<T>(PhantomData<T>);

impl<'de, T: Loose<'de>> Visitor<'de> for LooseVisitor<T> {
    type Value = T;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(T::EXPECTS)
    }

    fn visit_f64<E: serde::de::Error>(self, n: f64) -> Result<T, E> {
        T::number(n).ok_or_else(|| E::invalid_value(Unexpected::Float(n), &self))
    }

    fn visit_u64<E: serde::de::Error>(self, n: u64) -> Result<T, E> {
        self.visit_f64(n as f64)
    }

    fn visit_i64<E: serde::de::Error>(self, n: i64) -> Result<T, E> {
        self.visit_f64(n as f64)
    }

    fn visit_str<E: serde::de::Error>(self, s: &str) -> Result<T, E> {
        T::text(s).ok_or_else(|| E::invalid_value(Unexpected::Str(s), &self))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<T, A::Error> {
        T::list(SeqAccessDeserializer::new(seq))
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
        T::object(MapAccessDeserializer::new(map))
    }
}

pub fn loose<'de, D: Deserializer<'de>, T: Loose<'de>>(d: D) -> Result<T, D::Error> {
    d.deserialize_any(LooseVisitor(PhantomData))
}

struct Wrapped<T>(T);

impl<'de, T: Loose<'de>> Deserialize<'de> for Wrapped<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        loose(d).map(Wrapped)
    }
}

pub fn loose_option<'de, D: Deserializer<'de>, T: Loose<'de>>(d: D) -> Result<Option<T>, D::Error> {
    Ok(Option::<Wrapped<T>>::deserialize(d)?.map(|w| w.0))
}

pub fn loose_map<'de, D: Deserializer<'de>, T: Loose<'de>>(d: D) -> Result<BTreeMap<String, T>, D::Error> {
    Ok(BTreeMap::<String, Wrapped<T>>::deserialize(d)?.into_iter().map(|(key, w)| (key, w.0)).collect())
}

/// Reads any JSON, but refuses a key written twice in one object: `Value` would drop the first without a word.
pub struct NoKeyTwice;

impl<'de> Deserialize<'de> for NoKeyTwice {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(NoKeyTwice)
    }
}

impl<'de> Visitor<'de> for NoKeyTwice {
    type Value = Self;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("JSON")
    }

    fn visit_unit<E>(self) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_bool<E>(self, _: bool) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_u64<E>(self, _: u64) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_i64<E>(self, _: i64) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_f64<E>(self, _: f64) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_str<E>(self, _: &str) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self, A::Error> {
        while seq.next_element::<Self>()?.is_some() {}
        Ok(self)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self, A::Error> {
        let mut seen = BTreeSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if seen.contains(&key) {
                return Err(A::Error::custom(format!("the key \"{key}\" is written twice in one object")));
            }
            seen.insert(key);
            map.next_value::<Self>()?;
        }
        Ok(self)
    }
}

/// The names of a type's fields, or of an enum's words.
pub fn words_of<'de, T: Deserialize<'de>>() -> &'static [&'static str] {
    struct Probe<'a>(&'a mut &'static [&'static str]);
    impl<'de> Deserializer<'de> for Probe<'_> {
        type Error = Fault;

        fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Fault> {
            Err(Fault::custom("only names are asked for"))
        }

        fn deserialize_struct<V: Visitor<'de>>(self, _: &'static str, words: &'static [&'static str], v: V) -> Result<V::Value, Fault> {
            *self.0 = words;
            self.deserialize_any(v)
        }

        fn deserialize_enum<V: Visitor<'de>>(self, _: &'static str, words: &'static [&'static str], v: V) -> Result<V::Value, Fault> {
            *self.0 = words;
            self.deserialize_any(v)
        }

        forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf option unit unit_struct
            newtype_struct seq tuple tuple_struct map identifier ignored_any
        }
    }
    let mut words: &'static [&'static str] = &[];
    let _ = T::deserialize(Probe(&mut words));
    words
}
