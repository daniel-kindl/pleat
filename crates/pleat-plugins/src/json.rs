//! JSON as the plugin ABI allows it (`docs/abi/v1.md`, section 11.1): RFC
//! 8259 with an object at the top, no duplicate key at any depth, at most 64
//! levels and no U+0000. `serde_json` does the parsing; it would keep the last
//! of two duplicate keys, so the values are collected here.

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::HashMap;
use std::fmt;

use serde::de::{DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::value::RawValue;

use pleat_plugin_api::{Refusal, Status};
use pleat_strings::plugins as strings;

/// The most levels a message may nest, the top object included.
const MAX_DEPTH: usize = 64;

/// The largest integer in a field that the ABI defines, 2^53 - 1.
const MAX_INTEGER: i64 = (1 << 53) - 1;

/// A parsed value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    /// An integer within ±(2^53 − 1), written without fraction or exponent.
    Integer(i64),
    /// Any other number: not allowed in a field that the ABI defines.
    OtherNumber,
    String(String),
    Array(Vec<Self>),
    Object(Object),
}

/// The keys and values of an object, in the order they were written.
pub type Object = Vec<(String, Value)>;

impl Value {
    /// How many levels it nests: 0 for a value that is no array or object.
    pub fn depth(&self) -> usize {
        match self {
            Self::Array(items) => 1 + items.iter().map(Self::depth).max().unwrap_or(0),
            Self::Object(entries) => 1 + entries.iter().map(|(_, v)| v.depth()).max().unwrap_or(0),
            _ => 0,
        }
    }
}

/// The text of the value of `key` in `json`, which [`parse`] accepted, as it
/// was written: a [`Value`] does not keep every number.
pub fn raw(json: &str, key: &str) -> Option<String> {
    let values: HashMap<String, &RawValue> = serde_json::from_str(json).ok()?;
    values.get(key).map(|value| value.get().to_owned())
}

/// A value of an object with its key: its text as it was written, and how many
/// levels it nests.
pub struct Entry {
    pub key: String,
    pub text: String,
    pub depth: usize,
}

/// The values of the object `json`, which has to be a valid message.
pub fn entries(json: &str) -> Result<Vec<Entry>, Refusal> {
    let object = parse(json)?;
    let mut texts: HashMap<String, &RawValue> = serde_json::from_str(json)
        .map_err(|error| Refusal::new(Status::BadJson, strings::reason::bad_json(&error)))?;
    let entries = object.into_iter().filter_map(|(key, value)| {
        let text = texts.remove(&key)?.get().to_owned();
        let depth = value.depth();
        Some(Entry { key, text, depth })
    });
    Ok(entries.collect())
}

/// `text` as a JSON string.
pub fn string(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

/// Parses a message, whose top level must be an object.
pub fn parse(json: &str) -> Result<Object, Refusal> {
    let too_deep = Cell::new(false);
    let json = minus_zero_as_zero(json);
    let mut parser = serde_json::Deserializer::from_str(&json);
    let value = Seed {
        depth: 0,
        too_deep: &too_deep,
    }
    .deserialize(&mut parser)
    .and_then(|value| parser.end().map(|()| value));
    match value {
        Ok(Value::Object(object)) => Ok(object),
        Ok(_) => Err(Refusal::new(
            Status::BadJson,
            strings::reason::NO_JSON_OBJECT.to_owned(),
        )),
        Err(_) if too_deep.get() => Err(Refusal::new(
            Status::LimitExceeded,
            strings::reason::json_too_deep(&MAX_DEPTH),
        )),
        Err(error) => Err(Refusal::new(
            Status::BadJson,
            strings::reason::bad_json(&error),
        )),
    }
}

/// Writes `0 ` for each value `-0`. The ABI counts it as an integer, but
/// `serde_json` reads it as the same float as `-0.0`. The length and the
/// start stay, so an error message names the right place.
fn minus_zero_as_zero(json: &str) -> Cow<'_, str> {
    if !json.contains("-0") {
        return Cow::Borrowed(json);
    }
    let mut text = String::with_capacity(json.len());
    let mut in_string = false;
    // The last character that is not whitespace.
    let mut before = None;
    let mut characters = json.char_indices();
    while let Some((index, character)) = characters.next() {
        let value_starts = !in_string && matches!(before, Some(':' | ',' | '['));
        match character {
            '-' if value_starts && starts_with_minus_zero(&json[index..]) => {
                text.push_str("0 ");
                characters.next();
            }
            _ => text.push(character),
        }
        match character {
            '"' => in_string = !in_string,
            // An escaped quote does not end the string.
            '\\' if in_string => text.extend(characters.next().map(|(_, escaped)| escaped)),
            _ => {}
        }
        if !character.is_ascii_whitespace() {
            before = Some(character);
        }
    }
    Cow::Owned(text)
}

/// Whether the number at the start of `json` is `-0`, not `-0.0` or `-0e0`.
fn starts_with_minus_zero(json: &str) -> bool {
    json.strip_prefix("-0").is_some_and(|rest| {
        !rest.starts_with(|next: char| next.is_ascii_digit() || matches!(next, '.' | 'e' | 'E'))
    })
}

/// Reads one value that `depth` levels surround.
#[derive(Clone, Copy)]
struct Seed<'a> {
    depth: usize,
    too_deep: &'a Cell<bool>,
}

impl Seed<'_> {
    /// The seed for the values inside an array or object at this place.
    fn inside<E: Error>(self) -> Result<Self, E> {
        if self.depth == MAX_DEPTH {
            self.too_deep.set(true);
            return Err(E::custom(strings::reason::TOO_DEEP));
        }
        Ok(Self {
            depth: self.depth + 1,
            ..self
        })
    }
}

impl<'de> DeserializeSeed<'de> for Seed<'_> {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Seed<'_> {
    type Value = Value;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(strings::reason::A_JSON_VALUE)
    }

    fn visit_unit<E: Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E: Error>(self, value: bool) -> Result<Value, E> {
        Ok(Value::Bool(value))
    }

    fn visit_i64<E: Error>(self, value: i64) -> Result<Value, E> {
        Ok(if (-MAX_INTEGER..=MAX_INTEGER).contains(&value) {
            Value::Integer(value)
        } else {
            Value::OtherNumber
        })
    }

    fn visit_u64<E: Error>(self, value: u64) -> Result<Value, E> {
        i64::try_from(value).map_or(Ok(Value::OtherNumber), |value| self.visit_i64(value))
    }

    fn visit_f64<E: Error>(self, _: f64) -> Result<Value, E> {
        Ok(Value::OtherNumber)
    }

    fn visit_str<E: Error>(self, value: &str) -> Result<Value, E> {
        without_nul(value.to_owned()).map(Value::String)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Value, A::Error> {
        let inside = self.inside()?;
        let mut array = Vec::new();
        while let Some(value) = items.next_element_seed(inside)? {
            array.push(value);
        }
        Ok(Value::Array(array))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<Value, A::Error> {
        let inside = self.inside()?;
        let mut object = Object::new();
        let mut keys = std::collections::HashSet::new();
        while let Some(key) = entries.next_key::<String>()? {
            let key = without_nul(key)?;
            if !keys.insert(key.clone()) {
                return Err(A::Error::custom(strings::reason::duplicate_key(
                    &format_args!("{key:?}"),
                )));
            }
            object.push((key, entries.next_value_seed(inside)?));
        }
        Ok(Value::Object(object))
    }
}

fn without_nul<E: Error>(text: String) -> Result<String, E> {
    if text.contains('\0') {
        return Err(E::custom(strings::reason::NUL_IN_STRING));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::{Value, parse};
    use pleat_plugin_api::Status;

    fn status(json: &str) -> Option<Status> {
        parse(json).err().map(|refusal| refusal.status())
    }

    /// The cases of `check_json_rules` in `tests/abi/check_golden.c`, and
    /// the same inside a nested object.
    #[test]
    fn what_the_abi_rejects_is_bad_json() {
        for json in [
            "",
            "{",
            "[1]",
            "1",
            "{} {}",
            "\u{feff}{}",
            r#"{"a":1,"a":2}"#,
            r#"{"b":[{"a":1,"a":2}]}"#,
            r#"{"title":1,"tit\u006ce":2}"#,
            r#"{"a":[1,]}"#,
            r#"{"a":tru}"#,
            r#"{"a":1e999}"#,
            r#"{"a":"\ud800"}"#,
            r#"{"a":"\u0000"}"#,
            r#"{"\u0000":1}"#,
            "{\"a\":\"\0\"}",
            "{\"a\":\"b\\\0\"}",
        ] {
            assert_eq!(status(json), Some(Status::BadJson), "{json:?}");
        }
    }

    #[test]
    fn nesting_ends_at_64_levels() {
        let nested =
            |levels: usize| format!("{{\"a\":{}{}}}", "[".repeat(levels), "]".repeat(levels));
        assert_eq!(status(&nested(63)), None);
        assert_eq!(status(&nested(64)), Some(Status::LimitExceeded));
        // Far past the parser's own limit too, and without a stack overflow.
        assert_eq!(status(&nested(100_000)), Some(Status::LimitExceeded));
    }

    #[test]
    fn only_an_integer_that_a_double_holds_is_an_integer() {
        let number = |text: &str| match parse(&format!("{{\"a\":{text}}}")).as_deref() {
            Ok([(_, value)]) => value.clone(),
            other => panic!("{text}: {other:?}"),
        };
        assert_eq!(
            number("9007199254740991"),
            Value::Integer(9_007_199_254_740_991)
        );
        assert_eq!(
            number("-9007199254740991"),
            Value::Integer(-9_007_199_254_740_991)
        );
        for text in [
            "9007199254740992",
            "-9007199254740992",
            "18446744073709551615",
            "1.5",
            "1.0",
            "1e0",
            "-0.0",
            "-0e0",
            "-0E0",
            "1e-0",
        ] {
            assert_eq!(number(text), Value::OtherNumber, "{text}");
        }
    }

    #[test]
    fn minus_zero_is_the_integer_zero() {
        for json in [r#"{"a":-0}"#, "{\"a\": -0 }", r#"{"\"":"","a":-0}"#] {
            let object = parse(json).unwrap_or_default();
            assert_eq!(
                object.last(),
                Some(&("a".to_owned(), Value::Integer(0))),
                "{json}"
            );
        }
        assert_eq!(
            parse(r#"{"-0":["\"-0",-0]}"#).as_deref(),
            Ok([(
                "-0".to_owned(),
                Value::Array(vec![Value::String("\"-0".to_owned()), Value::Integer(0)])
            )]
            .as_slice())
        );
        // Bad JSON stays bad, and the message names the same place in it.
        for json in [
            r#"{"a":--0}"#,
            r#"{"a":-01}"#,
            r#"{"a":1-0}"#,
            r#"{"a":[1-0]}"#,
            r#"{"a":[1 -0]}"#,
            r#"{"a":-0-0}"#,
            r#"{"a":[-0 -0]}"#,
            r#"{"a":-0x}"#,
            r#"{"a":-0"#,
            r#"{"a":true-0}"#,
            r#"{"a":- 0}"#,
            r#"{"a":1,-0}"#,
            r#"{"a"-0}"#,
            "{-0:1}",
            "{}-0",
        ] {
            let expected = serde_json::from_str::<serde_json::Value>(json).err();
            assert_eq!(
                parse(json).err().map(|refusal| refusal.to_string()),
                expected.map(|error| format!("bad JSON: {error}")),
                "{json:?}"
            );
            assert_eq!(status(json), Some(Status::BadJson), "{json:?}");
        }
    }

    #[test]
    fn a_minus_zero_inside_a_string_stays_as_it_was_written() {
        let parsed = parse(r#"{"a":",-0","b":-0}"#);
        let entries = parsed.unwrap_or_else(|refusal| panic!("{refusal}"));
        assert!(matches!(&entries[0].1, Value::String(text) if text == ",-0"));
    }
}
