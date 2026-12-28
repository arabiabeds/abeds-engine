//! Reads JSON into a struct the way Go's `encoding/json` does.
//!
//! Callers send what their own systems hold: a `null` where a number belongs, a field in another
//! case, a text in a numeric field. [`decode`] keeps Go's rules for all of that, so both services
//! read the same document the same way:
//!
//! - `null` leaves a field at its zero value, and so does a field that is missing;
//! - a field name matches whatever its case;
//! - of a field that is sent twice the last value counts, and two objects are read as one;
//! - a value of the wrong type does not stop the reading. Everything else is still filled in, and
//!   the caller gets it together with the error ([`Unreadable::partial`]).
//!
//! The last rule matters most. A booking answer with one odd field still names the booking, and a
//! booking we made must never be lost over a field nobody uses.
//!
//! The structs derive `Deserialize` with `#[serde(default)]` and need nothing else. Four rules differ
//! from Go on documents nobody has sent: a list or a map that is sent twice counts as the last one
//! alone, a wrong value that a later `null` takes away again goes unnoticed, a number beyond the
//! range of a double makes the whole document unreadable, and a text that is no number in a
//! [`Number`] costs only that field, where Go stops reading there.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::fmt;
use std::marker::PhantomData;

use serde::de::value::{BorrowedStrDeserializer, MapDeserializer, SeqDeserializer};
use serde::de::{DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize, Serializer, forward_to_deserialize_any};
use serde_json::value::RawValue;

use crate::error::ApiError;

/// An answer that is not JSON, or not of the shape we know.
#[derive(Debug)]
pub struct Unreadable<T> {
    /// What could be read. Its zero value when the document is not JSON at all.
    pub partial: T,
    pub reason: String,
}

impl<T> fmt::Display for Unreadable<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.reason)
    }
}

/// Reads `document`. See the module's rules.
pub fn decode<T: for<'de> Deserialize<'de> + Default>(document: &[u8]) -> Result<T, Unreadable<T>> {
    decode_with(document, Mismatch::default())
}

/// Reads the body of a request the way the Go service does, whatever its `Content-Type` says. The end of the last message
/// is this service's own: Go names its types there.
pub fn read_json<T: for<'de> Deserialize<'de> + Default>(body: &[u8]) -> Result<T, ApiError> {
    if String::from_utf8_lossy(body).trim().is_empty() {
        return Err(ApiError::invalid("request body is empty"));
    }
    decode(body)
        .map_err(|unreadable| ApiError::invalid(format!("request body is not valid JSON: {}", unreadable.reason)))
}

/// Reads `document` and refuses a field that `T` does not have. For a document of our own pages, where an unknown
/// field is a mistake of ours and not something a newer caller knows and we do not.
pub fn decode_known<T: for<'de> Deserialize<'de> + Default>(document: &[u8]) -> Result<T, Unreadable<T>> {
    decode_with(
        document,
        Mismatch {
            refuses_unknown: true,
            ..Default::default()
        },
    )
}

fn decode_with<T: for<'de> Deserialize<'de> + Default>(
    document: &[u8],
    mut mismatch: Mismatch,
) -> Result<T, Unreadable<T>> {
    let text = readable(document);
    let mut read = read(&text, &mismatch);
    // Almost no document repeats a field, so only one that does pays for a reading that merges.
    if mismatch.repeated.get() {
        mismatch = Mismatch {
            merge: true,
            refuses_unknown: mismatch.refuses_unknown,
            ..Default::default()
        };
        read = self::read(&text, &mismatch);
    }
    match read {
        Ok(value) => match mismatch.first.into_inner() {
            None => Ok(value),
            Some(reason) => Err(Unreadable { partial: value, reason }),
        },
        Err(error) => Err(Unreadable {
            partial: T::default(),
            reason: error.to_string(),
        }),
    }
}

fn read<'de, T: Deserialize<'de>>(text: &'de str, mismatch: &Mismatch) -> serde_json::Result<T> {
    let mut inner = serde_json::Deserializer::from_str(text);
    let value = T::deserialize(Lenient {
        inner: &mut inner,
        mismatch,
    })?;
    inner.end().map(|()| value)
}

/// Go reads a broken character as U+FFFD, serde refuses the document. A supplier that cuts a long
/// text in the middle of an emoji sends one half of a surrogate pair.
fn readable(document: &[u8]) -> Cow<'_, str> {
    let text = String::from_utf8_lossy(document);
    match lone_surrogates(text.as_bytes()) {
        lone if lone.is_empty() => text,
        lone => {
            let mut text = text.into_owned();
            for at in lone {
                text.replace_range(at..at + 6, r"\ufffd");
            }
            Cow::Owned(text)
        }
    }
}

/// Where a `\uD800`-`\uDFFF` escape stands without its other half.
fn lone_surrogates(text: &[u8]) -> Vec<usize> {
    let unit = |at: usize| -> Option<u16> {
        let escape = text.get(at..at + 6)?;
        let digits = str::from_utf8(escape.strip_prefix(br"\u")?).ok()?;
        u16::from_str_radix(digits, 16).ok()
    };

    let (mut lone, mut at) = (Vec::new(), 0);
    while let Some(next) = text[at..].iter().position(|byte| *byte == b'\\') {
        at += next;
        at += match unit(at) {
            Some(0xD800..=0xDBFF) if matches!(unit(at + 6), Some(0xDC00..=0xDFFF)) => 12,
            Some(0xD800..=0xDFFF) => {
                lone.push(at);
                6
            }
            Some(_) => 6,
            None => 2,
        };
        if at >= text.len() {
            break;
        }
    }
    lone
}

/// A number kept as the supplier wrote it: ids that are decimals ("1032480.2687413") or longer than
/// 64 bits. Go's `json.Number`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Number(String);

/// Asks [`Lenient`] for a number's own text. No other type has this name.
const NUMBER: &str = "abeds::Number";
/// How `serde_json` hands out a value's own text.
const RAW_VALUE: &str = "$serde_json::private::RawValue";

impl Number {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// Empty when the field was missing.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for Number {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Text;
        impl Visitor<'_> for Text {
            type Value = Number;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a number read by `decode`")
            }

            fn visit_str<E>(self, text: &str) -> Result<Number, E> {
                Ok(Number(text.to_owned()))
            }
        }
        deserializer.deserialize_newtype_struct(NUMBER, Text)
    }
}

/// Writes the number as it came, and a missing one as 0.
impl Serialize for Number {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::Error;

        let text = if self.0.is_empty() { "0" } else { &self.0 };
        if !is_number(text) {
            return Err(S::Error::custom(format_args!("json: invalid number literal {text:?}")));
        }
        RawValue::from_string(text.to_owned())
            .map_err(S::Error::custom)?
            .serialize(serializer)
    }
}

/// A number as JSON writes it.
fn is_number(text: &str) -> bool {
    text.bytes()
        .all(|byte| matches!(byte, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E'))
        && serde_json::from_str::<&RawValue>(text).is_ok()
}

/// What one reading finds out on its way.
#[derive(Default)]
struct Mismatch {
    /// The first value of a wrong type. Reading goes on after it.
    first: RefCell<Option<String>>,
    /// Some object has a field twice.
    repeated: Cell<bool>,
    /// This reading merges such fields. Without it their first value is taken.
    merge: bool,
    /// A field the struct does not have counts as a wrong value.
    refuses_unknown: bool,
}

impl Mismatch {
    fn note(&self, found: &str, expected: Expected) {
        self.first
            .borrow_mut()
            .get_or_insert_with(|| format!("cannot read {found} as {}", expected.name()));
    }

    fn note_unknown(&self, field: &str) {
        if self.refuses_unknown {
            self.first
                .borrow_mut()
                .get_or_insert_with(|| format!("unknown field {field:?}"));
        }
    }
}

/// What the struct has in this place.
#[derive(Clone, Copy)]
enum Expected {
    Bool,
    Integer { min: i64, max: u64 },
    Float,
    Text,
    List,
    Map,
    Struct(&'static [&'static str]),
}

impl Expected {
    const fn integer(min: i64, max: u64) -> Self {
        Self::Integer { min, max }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Bool => "a boolean",
            Self::Integer { .. } => "an integer",
            Self::Float => "a number",
            Self::Text => "a text",
            Self::List => "a list",
            Self::Map | Self::Struct(_) => "an object",
        }
    }
}

/// Wraps a deserializer and puts [`Expecting`] in front of every visitor.
struct Lenient<'m, D> {
    inner: D,
    mismatch: &'m Mismatch,
}

impl<'m, D> Lenient<'m, D> {
    fn read<'de, V: Visitor<'de>>(self, expected: Expected, visitor: V) -> Result<V::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        let mismatch = self.mismatch;
        self.inner.deserialize_any(Expecting {
            expected,
            visitor,
            mismatch,
        })
    }
}

macro_rules! read_as {
    ($($method:ident: $expected:expr,)*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, D::Error> {
            self.read($expected, visitor)
        }
    )*};
}

impl<'de, D: Deserializer<'de>> Deserializer<'de> for Lenient<'_, D> {
    type Error = D::Error;

    read_as! {
        deserialize_bool: Expected::Bool,
        deserialize_i8: Expected::integer(i8::MIN as i64, i8::MAX as u64),
        deserialize_i16: Expected::integer(i16::MIN as i64, i16::MAX as u64),
        deserialize_i32: Expected::integer(i32::MIN as i64, i32::MAX as u64),
        deserialize_i64: Expected::integer(i64::MIN, i64::MAX as u64),
        deserialize_u8: Expected::integer(0, u8::MAX as u64),
        deserialize_u16: Expected::integer(0, u16::MAX as u64),
        deserialize_u32: Expected::integer(0, u32::MAX as u64),
        deserialize_u64: Expected::integer(0, u64::MAX),
        deserialize_f32: Expected::Float,
        deserialize_f64: Expected::Float,
        deserialize_str: Expected::Text,
        deserialize_string: Expected::Text,
        deserialize_seq: Expected::List,
        deserialize_map: Expected::Map,
    }

    /// A type that takes any value sets its own rules from here on.
    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, D::Error> {
        self.inner.deserialize_any(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, D::Error> {
        let mismatch = self.mismatch;
        self.inner.deserialize_option(Optional { visitor, mismatch })
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(self, name: &'static str, visitor: V) -> Result<V::Value, D::Error> {
        match name {
            RAW_VALUE => self.inner.deserialize_newtype_struct(name, visitor),
            NUMBER => {
                let raw = Box::<RawValue>::deserialize(self.inner)?;
                let text = raw.get().trim_matches('"');
                if raw.get() == "null" {
                    visitor.visit_str("")
                } else if is_number(text) {
                    visitor.visit_str(text)
                } else {
                    self.mismatch.note("another value", Expected::Float);
                    visitor.visit_str("")
                }
            }
            _ => visitor.visit_newtype_struct(self),
        }
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, D::Error> {
        self.read(Expected::Struct(fields), visitor)
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, D::Error> {
        self.inner.deserialize_ignored_any(visitor)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, D::Error> {
        self.inner.deserialize_enum(name, variants, visitor)
    }

    forward_to_deserialize_any! {
        i128 u128 char bytes byte_buf unit unit_struct tuple tuple_struct identifier
    }
}

struct Optional<'m, V> {
    visitor: V,
    mismatch: &'m Mismatch,
}

impl<'de, V: Visitor<'de>> Visitor<'de> for Optional<'_, V> {
    type Value = V::Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.visitor.expecting(f)
    }

    fn visit_none<E: serde::de::Error>(self) -> Result<V::Value, E> {
        self.visitor.visit_none()
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<V::Value, E> {
        self.visitor.visit_none()
    }

    fn visit_some<D: Deserializer<'de>>(self, inner: D) -> Result<V::Value, D::Error> {
        self.visitor.visit_some(Lenient {
            inner,
            mismatch: self.mismatch,
        })
    }
}

/// Passes a value of the expected type on, and gives the zero value for everything else.
struct Expecting<'m, V> {
    expected: Expected,
    visitor: V,
    mismatch: &'m Mismatch,
}

impl<'de, V: Visitor<'de>> Expecting<'_, V> {
    fn zero<E: serde::de::Error>(self) -> Result<V::Value, E> {
        match self.expected {
            Expected::Bool => self.visitor.visit_bool(false),
            Expected::Integer { .. } => self.visitor.visit_i64(0),
            Expected::Float => self.visitor.visit_f64(0.0),
            Expected::Text => self.visitor.visit_str(""),
            Expected::List => self
                .visitor
                .visit_seq(SeqDeserializer::<_, E>::new(std::iter::empty::<()>())),
            Expected::Map | Expected::Struct(_) => self
                .visitor
                .visit_map(MapDeserializer::<_, E>::new(std::iter::empty::<((), ())>())),
        }
    }

    fn wrong<E: serde::de::Error>(self, found: &str) -> Result<V::Value, E> {
        self.mismatch.note(found, self.expected);
        self.zero()
    }
}

impl<'de, V: Visitor<'de>> Visitor<'de> for Expecting<'_, V> {
    type Value = V::Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.visitor.expecting(f)
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<V::Value, E> {
        self.zero()
    }

    fn visit_bool<E: serde::de::Error>(self, value: bool) -> Result<V::Value, E> {
        match self.expected {
            Expected::Bool => self.visitor.visit_bool(value),
            _ => self.wrong("a boolean"),
        }
    }

    fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<V::Value, E> {
        match self.expected {
            Expected::Integer { min, max } if value >= min && u64::try_from(value).unwrap_or(0) <= max => {
                self.visitor.visit_i64(value)
            }
            Expected::Float => self.visitor.visit_f64(value as f64),
            _ => self.wrong("a number"),
        }
    }

    fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<V::Value, E> {
        match self.expected {
            Expected::Integer { max, .. } if value <= max => self.visitor.visit_u64(value),
            Expected::Float => self.visitor.visit_f64(value as f64),
            _ => self.wrong("a number"),
        }
    }

    /// A number with a fraction or an exponent. Go takes neither for an integer, not even `1.0`. A
    /// `-0` arrives here too, and that one is an integer.
    fn visit_f64<E: serde::de::Error>(self, value: f64) -> Result<V::Value, E> {
        match self.expected {
            Expected::Float => self.visitor.visit_f64(value),
            Expected::Integer { .. } if value == 0.0 && value.is_sign_negative() => self.zero(),
            _ => self.wrong("a decimal"),
        }
    }

    fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<V::Value, E> {
        match self.expected {
            Expected::Text => self.visitor.visit_str(value),
            _ => self.wrong("a text"),
        }
    }

    fn visit_borrowed_str<E: serde::de::Error>(self, value: &'de str) -> Result<V::Value, E> {
        match self.expected {
            Expected::Text => self.visitor.visit_borrowed_str(value),
            _ => self.wrong("a text"),
        }
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut values: A) -> Result<V::Value, A::Error> {
        if let Expected::List = self.expected {
            let mismatch = self.mismatch;
            return self.visitor.visit_seq(Values {
                inner: values,
                mismatch,
            });
        }
        while values.next_element::<IgnoredAny>()?.is_some() {}
        self.wrong("a list")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<V::Value, A::Error> {
        let mismatch = self.mismatch;
        match self.expected {
            Expected::Map => self.visitor.visit_map(Entries {
                inner: entries,
                mismatch,
            }),
            Expected::Struct(fields) if mismatch.merge => {
                let merged = Merged::new(fields, collect(entries)?, mismatch);
                self.visitor.visit_map(merged)
            }
            Expected::Struct(fields) => self.visitor.visit_map(Fields {
                inner: entries,
                fields,
                seen: 0,
                mismatch,
            }),
            _ => {
                while entries.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                self.wrong("an object")
            }
        }
    }
}

/// Carries the rules into a nested value.
struct Nested<'m, S> {
    seed: S,
    mismatch: &'m Mismatch,
}

impl<'de, S: DeserializeSeed<'de>> DeserializeSeed<'de> for Nested<'_, S> {
    type Value = S::Value;

    fn deserialize<D: Deserializer<'de>>(self, inner: D) -> Result<S::Value, D::Error> {
        self.seed.deserialize(Lenient {
            inner,
            mismatch: self.mismatch,
        })
    }
}

struct Values<'m, A> {
    inner: A,
    mismatch: &'m Mismatch,
}

impl<'de, A: SeqAccess<'de>> SeqAccess<'de> for Values<'_, A> {
    type Error = A::Error;

    fn next_element_seed<S: DeserializeSeed<'de>>(&mut self, seed: S) -> Result<Option<S::Value>, A::Error> {
        let mismatch = self.mismatch;
        self.inner.next_element_seed(Nested { seed, mismatch })
    }

    fn size_hint(&self) -> Option<usize> {
        self.inner.size_hint()
    }
}

struct Entries<'m, A> {
    inner: A,
    mismatch: &'m Mismatch,
}

impl<'de, A: MapAccess<'de>> MapAccess<'de> for Entries<'_, A> {
    type Error = A::Error;

    fn next_key_seed<S: DeserializeSeed<'de>>(&mut self, seed: S) -> Result<Option<S::Value>, A::Error> {
        self.inner.next_key_seed(seed)
    }

    fn next_value_seed<S: DeserializeSeed<'de>>(&mut self, seed: S) -> Result<S::Value, A::Error> {
        let mismatch = self.mismatch;
        self.inner.next_value_seed(Nested { seed, mismatch })
    }
}

/// The entries of an object under the names of the struct's own fields.
struct Fields<'m, A> {
    inner: A,
    fields: &'static [&'static str],
    /// One bit per field. No answer has a struct near 128 fields.
    seen: u128,
    mismatch: &'m Mismatch,
}

impl<'de, A: MapAccess<'de>> MapAccess<'de> for Fields<'_, A> {
    type Error = A::Error;

    fn next_key_seed<S: DeserializeSeed<'de>>(&mut self, seed: S) -> Result<Option<S::Value>, A::Error> {
        while let Some(Key(key)) = self.inner.next_key()? {
            if let Some(at) = position(self.fields, &key) {
                if self.seen & (1 << at) == 0 {
                    self.seen |= 1 << at;
                    return seed
                        .deserialize(BorrowedStrDeserializer::<A::Error>::new(self.fields[at]))
                        .map(Some);
                }
                self.mismatch.repeated.set(true);
            } else {
                self.mismatch.note_unknown(&key);
            }
            self.inner.next_value::<IgnoredAny>()?;
        }
        Ok(None)
    }

    fn next_value_seed<S: DeserializeSeed<'de>>(&mut self, seed: S) -> Result<S::Value, A::Error> {
        let mismatch = self.mismatch;
        self.inner.next_value_seed(Nested { seed, mismatch })
    }
}

/// The field an object's key names. An exact name goes before one in another case.
fn position(fields: &[&str], key: &str) -> Option<usize> {
    let exact = fields.iter().position(|field| *field == key);
    exact.or_else(|| fields.iter().position(|field| is_same_name(field, key)))
}

/// Compares like Go, which also takes the Kelvin sign for a `k` and the long s for an `s`.
fn is_same_name(field: &str, key: &str) -> bool {
    let fold = |letter: char| match letter {
        '\u{212A}' => 'k',
        '\u{17F}' => 's',
        other => other.to_ascii_lowercase(),
    };
    field.chars().map(fold).eq(key.chars().map(fold))
}

type RawEntry<'de> = (Key<'de>, &'de RawValue);

fn collect<'de, A: MapAccess<'de>>(mut entries: A) -> Result<Vec<RawEntry<'de>>, A::Error> {
    let mut collected = Vec::new();
    while let Some(entry) = entries.next_entry()? {
        collected.push(entry);
    }
    Ok(collected)
}

/// The entries of an object by field, with everything that was sent for the field.
struct Merged<'de, 'm, E> {
    entries: std::vec::IntoIter<(&'static str, Vec<&'de RawValue>)>,
    values: Vec<&'de RawValue>,
    mismatch: &'m Mismatch,
    error: PhantomData<E>,
}

impl<'de, 'm, E> Merged<'de, 'm, E> {
    fn new(fields: &'static [&'static str], sent: Vec<RawEntry<'de>>, mismatch: &'m Mismatch) -> Self {
        let mut entries = Vec::<(&'static str, Vec<&'de RawValue>)>::new();
        for (Key(key), value) in sent {
            let Some(at) = position(fields, &key) else {
                mismatch.note_unknown(&key);
                continue;
            };
            match entries.iter_mut().find(|(field, _)| *field == fields[at]) {
                Some((_, values)) => values.push(value),
                None => entries.push((fields[at], vec![value])),
            }
        }
        Self {
            entries: entries.into_iter(),
            values: Vec::new(),
            mismatch,
            error: PhantomData,
        }
    }
}

impl<'de, E: serde::de::Error> MapAccess<'de> for Merged<'de, '_, E> {
    type Error = E;

    fn next_key_seed<S: DeserializeSeed<'de>>(&mut self, seed: S) -> Result<Option<S::Value>, E> {
        let Some((field, values)) = self.entries.next() else {
            return Ok(None);
        };
        self.values = values;
        seed.deserialize(BorrowedStrDeserializer::new(field)).map(Some)
    }

    fn next_value_seed<S: DeserializeSeed<'de>>(&mut self, seed: S) -> Result<S::Value, E> {
        seed.deserialize(Sent {
            values: std::mem::take(&mut self.values),
            mismatch: self.mismatch,
            error: PhantomData,
        })
    }
}

/// Everything that was sent for one field, at least one value, in order.
struct Sent<'de, 'm, E> {
    values: Vec<&'de RawValue>,
    mismatch: &'m Mismatch,
    error: PhantomData<E>,
}

impl<'de, 'm, E: serde::de::Error> Sent<'de, 'm, E> {
    fn last(&self) -> Lenient<'m, &'de RawValue> {
        self.lenient(self.values[self.values.len() - 1])
    }

    fn lenient(&self, inner: &'de RawValue) -> Lenient<'m, &'de RawValue> {
        let mismatch = self.mismatch;
        Lenient { inner, mismatch }
    }

    /// The last value that `fits`. A `null` or a wrong type leaves what came before it.
    fn chosen(
        &self,
        fits: impl Fn(Lenient<'_, &'de RawValue>) -> serde_json::Result<()>,
    ) -> Result<Lenient<'m, &'de RawValue>, E> {
        let mut chosen = None;
        for &inner in &self.values {
            let probe = Mismatch::default();
            let mismatch = &probe;
            fits(Lenient { inner, mismatch }).map_err(E::custom)?;
            match probe.first.into_inner() {
                Some(reason) => {
                    self.mismatch.first.borrow_mut().get_or_insert(reason);
                }
                None if inner.get() != "null" => chosen = Some(inner),
                None => {}
            }
        }
        Ok(chosen.map_or_else(|| self.last(), |value| self.lenient(value)))
    }

    fn read<V: Visitor<'de>>(self, expected: Expected, visitor: V) -> Result<V::Value, E> {
        let value = self.chosen(|value| value.read(expected, IgnoredAny).map(drop))?;
        value.read(expected, visitor).map_err(E::custom)
    }
}

macro_rules! read_sent_as {
    ($($method:ident: $expected:expr,)*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, E> {
            self.read($expected, visitor)
        }
    )*};
}

impl<'de, E: serde::de::Error> Deserializer<'de> for Sent<'de, '_, E> {
    type Error = E;

    read_sent_as! {
        deserialize_bool: Expected::Bool,
        deserialize_i8: Expected::integer(i8::MIN as i64, i8::MAX as u64),
        deserialize_i16: Expected::integer(i16::MIN as i64, i16::MAX as u64),
        deserialize_i32: Expected::integer(i32::MIN as i64, i32::MAX as u64),
        deserialize_i64: Expected::integer(i64::MIN, i64::MAX as u64),
        deserialize_u8: Expected::integer(0, u8::MAX as u64),
        deserialize_u16: Expected::integer(0, u16::MAX as u64),
        deserialize_u32: Expected::integer(0, u32::MAX as u64),
        deserialize_u64: Expected::integer(0, u64::MAX),
        deserialize_f32: Expected::Float,
        deserialize_f64: Expected::Float,
        deserialize_str: Expected::Text,
        deserialize_string: Expected::Text,
    }

    /// A `null` takes an optional value away, and what comes after it starts anew.
    fn deserialize_option<V: Visitor<'de>>(mut self, visitor: V) -> Result<V::Value, E> {
        if let Some(null) = self.values.iter().rposition(|value| value.get() == "null") {
            self.values.drain(..=null);
        }
        if self.values.is_empty() {
            return visitor.visit_none();
        }
        visitor.visit_some(self)
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, E> {
        let mut entries = Vec::new();
        for value in self.values.iter().filter(|value| value.get() != "null") {
            if value.get().starts_with('{') {
                entries.extend(value.deserialize_map(RawEntries).map_err(E::custom)?);
            } else {
                self.mismatch.note("another value", Expected::Struct(fields));
            }
        }
        visitor.visit_map(Merged::new(fields, entries, self.mismatch))
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(self, name: &'static str, visitor: V) -> Result<V::Value, E> {
        match name {
            NUMBER => {
                let value = self.chosen(|value| Number::deserialize(value).map(drop))?;
                value.deserialize_newtype_struct(name, visitor).map_err(E::custom)
            }
            RAW_VALUE => self.last().deserialize_newtype_struct(name, visitor).map_err(E::custom),
            _ => visitor.visit_newtype_struct(self),
        }
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, E> {
        // Notes what is no list. Which value counts does not depend on it.
        self.chosen(|value| value.read(Expected::List, IgnoredAny).map(drop))?;
        self.last().deserialize_seq(visitor).map_err(E::custom)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, E> {
        self.last().deserialize_map(visitor).map_err(E::custom)
    }

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, E> {
        self.last().deserialize_any(visitor).map_err(E::custom)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, E> {
        self.last().deserialize_enum(name, variants, visitor).map_err(E::custom)
    }

    forward_to_deserialize_any! {
        i128 u128 char bytes byte_buf unit unit_struct tuple tuple_struct identifier ignored_any
    }
}

struct RawEntries;

impl<'de> Visitor<'de> for RawEntries {
    type Value = Vec<RawEntry<'de>>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an object")
    }

    fn visit_map<A: MapAccess<'de>>(self, entries: A) -> Result<Self::Value, A::Error> {
        collect(entries)
    }
}

/// An object's key, borrowed unless it holds an escape.
struct Key<'de>(Cow<'de, str>);

impl<'de> Deserialize<'de> for Key<'de> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Text;
        impl<'de> Visitor<'de> for Text {
            type Value = Key<'de>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a key")
            }

            fn visit_borrowed_str<E>(self, key: &'de str) -> Result<Key<'de>, E> {
                Ok(Key(Cow::Borrowed(key)))
            }

            fn visit_str<E>(self, key: &str) -> Result<Key<'de>, E> {
                Ok(Key(Cow::Owned(key.to_owned())))
            }
        }
        deserializer.deserialize_str(Text)
    }
}
