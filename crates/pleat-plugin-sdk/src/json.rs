//! The JSON of the host (`docs/abi/v1.md`, section 11), without a crate for
//! it. The SDK reads the fields that the ABI defines; the objects that
//! plugins define stay text, for whatever reader the plugin has.

use std::borrow::Cow;
use std::fmt::Write;

use pleat_plugin_api::{Refusal as Error, Status};

use crate::strings;

/// `text` as a JSON string.
pub fn string(text: &str) -> String {
    let mut json = String::from("\"");
    for character in text.chars() {
        match character {
            '"' | '\\' => json.extend(['\\', character]),
            '\0'..='\x1f' => {
                // Writing to a string cannot fail.
                let _ = write!(json, "\\u{:04x}", u32::from(character));
            }
            _ => json.push(character),
        }
    }
    json.push('"');
    json
}

/// `texts` as a JSON array of strings.
pub fn strings(texts: &[impl AsRef<str>]) -> String {
    let texts: Vec<String> = texts.iter().map(|text| string(text.as_ref())).collect();
    format!("[{}]", texts.join(","))
}

/// The fields of a message, each value as it is written.
pub struct Fields<'a>(Vec<(Cow<'a, str>, &'a str)>);

impl<'a> Fields<'a> {
    /// The fields of the object `json`. The host wrote it, so only what is
    /// needed to find the fields is checked.
    ///
    /// # Errors
    ///
    /// It is no such object.
    pub fn read(json: &'a [u8]) -> Result<Self, Error> {
        let json = std::str::from_utf8(json).map_err(|_| broken(strings::NOT_UTF_8))?;
        Self::parse(json).ok_or_else(|| broken(strings::NOT_AN_OBJECT))
    }

    fn parse(json: &'a str) -> Option<Self> {
        let mut rest = json.trim_start().strip_prefix('{')?.trim_start();
        let mut fields = Vec::new();
        if rest.starts_with('}') {
            return Some(Self(fields));
        }
        loop {
            let (key, after) = split_value(rest)?;
            let value = after.trim_start().strip_prefix(':')?.trim_start();
            let (value, after) = split_value(value)?;
            fields.push((plain(key)?, value));
            let after = after.trim_start();
            if after.starts_with('}') {
                return Some(Self(fields));
            }
            rest = after.strip_prefix(',')?.trim_start();
        }
    }

    /// The keys, each with its value as it is written.
    pub fn into_entries(self) -> impl Iterator<Item = (String, &'a str)> {
        let entries = self.0.into_iter();
        entries.map(|(key, value)| (key.into_owned(), value))
    }

    /// The string of each key.
    pub fn strings_by_key(self) -> Result<Vec<(String, String)>, Error> {
        let strings = self.0.into_iter().map(|(key, value)| {
            let text = unquoted(value);
            let text = text.ok_or_else(|| broken(&strings::no_string(&format_args!("{key:?}"))))?;
            Ok((key.into_owned(), text))
        });
        strings.collect()
    }

    /// Whether there is a `key`.
    pub fn has(&self, key: &str) -> bool {
        self.0.iter().any(|(found, _)| found == key)
    }

    /// The value of `key` as it is written.
    pub fn raw(&self, key: &str) -> Result<&'a str, Error> {
        let field = self.0.iter().find(|(found, _)| found == key);
        let (_, value) = field.ok_or_else(|| broken(&strings::no_key(&format_args!("{key:?}"))))?;
        Ok(value)
    }

    /// The string that `key` has.
    pub fn string(&self, key: &str) -> Result<String, Error> {
        unquoted(self.raw(key)?)
            .ok_or_else(|| broken(&strings::no_string(&format_args!("{key:?}"))))
    }

    /// The string that `key` has, or nothing if that is `null`.
    pub fn string_or_null(&self, key: &str) -> Result<Option<String>, Error> {
        if self.raw(key)? == "null" {
            return Ok(None);
        }
        self.string(key).map(Some)
    }

    /// The object that `key` has.
    pub fn object(&self, key: &str) -> Result<Self, Error> {
        Self::read(self.raw(key)?.as_bytes())
    }

    /// The same for a short one of a few that the ABI names.
    pub fn name(&self, key: &str) -> Result<Cow<'a, str>, Error> {
        plain(self.raw(key)?).ok_or_else(|| broken(&strings::no_string(&format_args!("{key:?}"))))
    }

    /// The strings in the array that `key` has.
    pub fn strings(&self, key: &str) -> Result<Vec<String>, Error> {
        texts(self.raw(key)?).ok_or_else(|| broken(&strings::no_strings(&format_args!("{key:?}"))))
    }

    /// The objects in the array that `key` has.
    pub fn objects(&self, key: &str) -> Result<Vec<Self>, Error> {
        self.each_object(key)?.collect()
    }

    /// The same, each one read when it is its turn.
    pub fn each_object(
        &self,
        key: &str,
    ) -> Result<impl Iterator<Item = Result<Self, Error>>, Error> {
        let wrong = move |key: &str| broken(&strings::no_objects(&format_args!("{key:?}")));
        let items = array(self.raw(key)?).ok_or_else(|| wrong(key))?;
        let key = key.to_owned();
        let items = items.into_iter();
        Ok(items.map(move |item| Self::parse(item).ok_or_else(|| wrong(&key))))
    }

    /// The integer that `key` has.
    pub fn integer(&self, key: &str) -> Result<u64, Error> {
        let integer = self.raw(key)?.parse();
        integer.map_err(|_| broken(&strings::no_integer(&format_args!("{key:?}"))))
    }

    /// The handle that `key` has: 16 hexadecimal digits.
    pub fn handle(&self, key: &str) -> Result<u64, Error> {
        u64::from_str_radix(&self.string(key)?, 16)
            .map_err(|_| broken(&strings::no_handle(&format_args!("{key:?}"))))
    }
}

/// The texts of a JSON array of strings.
pub fn texts(json: &str) -> Option<Vec<String>> {
    let items = array(json)?.into_iter().map(unquoted);
    items.collect()
}

/// The host breaks the ABI.
fn broken(reason: &str) -> Error {
    Error::new(Status::Internal, strings::host_message(&reason))
}

/// The values in a JSON array, each as it is written.
fn array(json: &str) -> Option<Vec<&str>> {
    let mut rest = json.strip_prefix('[')?.trim_start();
    let mut items = Vec::new();
    if rest.starts_with(']') {
        return Some(items);
    }
    loop {
        let (item, after) = split_value(rest)?;
        items.push(item);
        let after = after.trim_start();
        if after.starts_with(']') {
            return Some(items);
        }
        rest = after.strip_prefix(',')?.trim_start();
    }
}

/// The value at the start of `json`, and what follows it.
///
/// A listing of a folder has some hundred thousand bytes. The fuel of a plugin pays for
/// the whole body of a loop in each round, so those that go through bytes are small.
fn split_value(json: &str) -> Option<(&str, &str)> {
    let bytes = json.as_bytes();
    let end = match bytes.first()? {
        b'"' => string_end(bytes, 1)?,
        b'{' | b'[' => nested_end(bytes)?,
        _ => {
            // The end of a number or a word is not a part of it.
            let ends = |byte| matches!(byte, b',' | b'}' | b']' | b':' | b' ' | b'\t'..=b'\r');
            let end = bytes.iter().position(|byte| ends(*byte))?;
            (end > 0).then_some(end)?
        }
    };
    // The byte before or the one after is ASCII, so a character starts there.
    json.split_at_checked(end)
}

/// Where the string ends whose text begins at `at`.
#[inline(never)]
fn string_end(bytes: &[u8], mut at: usize) -> Option<usize> {
    loop {
        let rest = bytes.get(at..)?;
        at += rest.iter().position(|byte| matches!(byte, b'"' | b'\\'))?;
        if bytes[at] == b'"' {
            return Some(at + 1);
        }
        // What follows the backslash belongs to it.
        at += 2;
    }
}

/// Where the object or the array ends that is at the start.
#[inline(never)]
fn nested_end(bytes: &[u8]) -> Option<usize> {
    let mut depth = 1_usize;
    let mut at = 1;
    loop {
        let rest = bytes.get(at..)?;
        at += rest
            .iter()
            .position(|byte| matches!(byte, b'"' | b'{' | b'}' | b'[' | b']'))?;
        match bytes[at] {
            b'"' => {
                at = string_end(bytes, at + 1)?;
                continue;
            }
            b'{' | b'[' => depth += 1,
            _ => depth -= 1,
        }
        at += 1;
        if depth == 0 {
            return Some(at);
        }
    }
}

/// The text of a short JSON string, which most often stands there as it is.
fn plain(json: &str) -> Option<Cow<'_, str>> {
    let text = json.strip_prefix('"')?.strip_suffix('"')?;
    if text.as_bytes().contains(&b'\\') {
        return unquoted(json).map(Cow::Owned);
    }
    Some(Cow::Borrowed(text))
}

/// The text of a JSON string.
fn unquoted(json: &str) -> Option<String> {
    let mut rest = json.strip_prefix('"')?.strip_suffix('"')?;
    let mut text = String::with_capacity(rest.len());
    while let Some((before, after)) = rest.split_once('\\') {
        text.push_str(before);
        let escape = after.chars().next()?;
        rest = &after[escape.len_utf8()..];
        text.push(match escape {
            '"' | '\\' | '/' => escape,
            'b' => '\x08',
            'f' => '\x0c',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'u' => {
                let mut units = vec![unit(&mut rest)?];
                if (0xd800..0xdc00).contains(&units[0]) {
                    rest = rest.strip_prefix("\\u")?;
                    units.push(unit(&mut rest)?);
                }
                char::decode_utf16(units).next()?.ok()?
            }
            _ => return None,
        });
    }
    text.push_str(rest);
    Some(text)
}

/// Takes the four digits of a `\u` escape.
fn unit(rest: &mut &str) -> Option<u16> {
    let (digits, after) = rest.split_at_checked(4)?;
    *rest = after;
    u16::from_str_radix(digits, 16).ok()
}

#[cfg(test)]
mod tests {
    use pleat_fixtures::Damage;

    use super::*;

    #[test]
    fn a_text_is_escaped() {
        assert_eq!(
            string("a \"b\" \\ \n\u{1f}\u{e9}"),
            r#""a \"b\" \\ \u000a\u001fé""#
        );
        assert_eq!(strings(&[""; 0]), "[]");
        assert_eq!(strings(&["a", "\""]), r#"["a","\""]"#);
    }

    #[test]
    fn the_fields_of_a_message_are_found() -> Result<(), Error> {
        let json = br#" { "event" : "a.b", "payload":{"a":"}\"","b":[{},1.50]} ,
            "n":12,"\u0068":"00000001000000ff","none":null,"e":{} } "#;
        let fields = Fields::read(json)?;
        assert_eq!(fields.string("event")?, "a.b");
        assert_eq!(fields.name("event")?, "a.b");
        assert_eq!(Fields::read(br#"{"k":"f\u0069le"}"#)?.name("k")?, "file");
        assert_eq!(fields.raw("payload")?, r#"{"a":"}\"","b":[{},1.50]}"#);
        assert_eq!(fields.integer("n")?, 12);
        assert_eq!(fields.handle("h")?, 0x0000_0001_0000_00ff);
        assert_eq!(fields.raw("none")?, "null");
        assert_eq!(fields.raw("e")?, "{}");
        for wrong in [
            fields.string("n").err(),
            fields.integer("event").err(),
            fields.handle("event").err(),
            fields.string("other").err(),
        ] {
            assert_eq!(wrong.map(|error| error.status()), Some(Status::Internal));
        }
        assert_eq!(Fields::read(b"{}")?.0.len(), 0);
        Ok(())
    }

    /// AC-044: a damaged message is refused or has its fields, which read again.
    #[test]
    fn a_damaged_message_is_refused_or_reads_back() {
        let parts = [
            "{", "}", "[", "]", "\"", ":", ",", "\\", "\\u0000", "\\ud800", "\\u00", "null", "-0",
            " ", "\n", "\0", "\u{e9}",
        ];
        let source = r#"{"a":"x\n\u00e9","b":["y","\"]"],"c":[{"d":1},{}],"e":"00000001000000ff"}"#;
        let mut taken = 0;
        for seed in 0..20_000 {
            let message = Damage::new(seed, &parts).text(source);
            let Ok(fields) = Fields::read(message.as_bytes()) else {
                continue;
            };
            taken += 1;
            for key in ["a", "b", "c", "e"] {
                // Their results do not matter here, only that there is one.
                drop((fields.integer(key), fields.handle(key), fields.name(key)));
                drop((fields.strings(key), fields.objects(key)));
            }
            let entries: Vec<_> = fields.into_entries().collect();
            let written = entries.iter().map(|(key, value)| {
                assert!(message.contains(value), "{message}");
                format!("{}:{value}", string(key))
            });
            let written = format!("{{{}}}", written.collect::<Vec<_>>().join(","));
            let again =
                Fields::read(written.as_bytes()).map(|fields| fields.into_entries().collect());
            assert_eq!(again, Ok(entries), "{message}");
        }
        assert!(taken > 200, "{taken} taken");
    }

    /// AC-044: each text comes back from its JSON.
    #[test]
    fn a_damaged_text_comes_back_from_its_json() {
        let parts = [
            "\"",
            "\\",
            "\\u0041",
            "\u{0}",
            "\u{1f}",
            "\u{7f}",
            "\u{1f600}",
        ];
        for seed in 0..20_000 {
            let text = Damage::new(seed, &parts).text("a \"b\" \\ \n\u{e9}");
            assert_eq!(
                texts(&strings(&[&text])),
                Some(vec![text.clone()]),
                "{text:?}"
            );
        }
    }

    #[test]
    fn an_array_of_strings_is_read() {
        let read = |array: &str| {
            let json = format!(r#"{{"a":{array}}}"#);
            Fields::read(json.as_bytes()).and_then(|fields| fields.strings("a"))
        };
        assert_eq!(read("[ ]"), Ok(Vec::new()));
        let texts = ["/a", "\"],[", "\\", ""];
        assert_eq!(
            read(&strings(&texts)),
            Ok(texts.map(str::to_owned).to_vec())
        );
        let spaced = r#"[ "a" , "b" ]"#;
        assert_eq!(read(spaced), Ok(vec!["a".to_owned(), "b".to_owned()]));
        for wrong in [
            "[1]",
            "[\"a\",null]",
            "\"a\"",
            "{}",
            "[\"a\" \"b\"]",
            "[\"a\",]",
        ] {
            let status = read(wrong).err().map(|error| error.status());
            assert_eq!(status, Some(Status::Internal), "{wrong}");
        }
    }

    #[test]
    fn an_array_of_objects_is_read() -> Result<(), Error> {
        let fields = Fields::read(br#"{"a":[{"n":1}, {"n":2}],"none":[],"b":[1],"c":{}}"#)?;
        let numbers = fields.objects("a")?.into_iter().map(|o| o.integer("n"));
        assert_eq!(numbers.collect::<Result<Vec<_>, _>>()?, [1, 2]);
        assert_eq!(fields.objects("none")?.len(), 0);
        for wrong in ["b", "c", "d"] {
            assert!(fields.objects(wrong).is_err(), "{wrong}");
        }
        Ok(())
    }

    #[test]
    fn a_string_is_read_back() {
        for text in ["", "a", "\"\\/", "\u{8}\u{c}\n\r\t\0", "\u{e9}\u{1f600}"] {
            assert_eq!(unquoted(&string(text)).as_deref(), Some(text));
        }
        let escaped = r#""\b\f\n\r\t\/\u00e9\ud83d\ude00é""#;
        let text = "\u{8}\u{c}\n\r\t/\u{e9}\u{1f600}\u{e9}";
        assert_eq!(unquoted(escaped).as_deref(), Some(text));
    }

    /// The host sends none of these. None panics or runs on.
    #[test]
    fn what_is_no_message_is_an_error() {
        for json in [
            "",
            "[]",
            "{",
            "{\"a\"",
            "{\"a\":",
            "{\"a\":1",
            "{\"a\":1,",
            "{\"a\":\"",
            "{\"a\":\"\\",
            "{\"a\":\"\\\"",
            "{\"a\":[\"]",
            "{\"a\":[{]",
            "{\"a\":[1}",
            "{\"a\" 1}",
            "{:1}",
            "{a:1}",
            "{\"\\u12\":1}",
            "{\"\\u\u{e9}\u{e9}\":1}",
            "{\"\\ud800\":1}",
            "{\"\\udc00\":1}",
            "{\"\\ud800\\u0041\":1}",
            "{\"\\x\":1}",
        ] {
            assert!(Fields::read(json.as_bytes()).is_err(), "{json:?}");
        }
        assert!(Fields::read(b"{\"\xff\":1}").is_err());
    }
}
