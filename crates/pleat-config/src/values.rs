//! The settings of a plugin's own, from the text of `config/plugins/<id>.toml`
//! (R-026; plan increment 12c3). Only the plugin knows its keys, so each value
//! goes on to it as JSON.

use pleat_plugins::{MAX_VALUE_DEPTH, Values};
use serde_json::{Map, Number, Value};
use toml::Spanned;
use toml::de::{DeTable, DeValue};

use crate::{Problem, line, not, parse, quoted};
use pleat_strings::config as strings;

/// Reads the bytes of the file of a plugin.
///
/// # Errors
///
/// Everything that is wrong, in the order of the text; the first error only
/// if it is no TOML. No setting of it holds then.
pub fn read_values(bytes: &[u8]) -> Result<Values, Vec<Problem>> {
    let table = parse(bytes).map_err(|problem| vec![problem])?;
    let mut reader = Reader {
        bytes,
        errors: Vec::new(),
    };
    let values = reader.table("", table.get_ref(), 0);
    if reader.errors.is_empty() {
        let values = values.into_iter();
        return Ok(values
            .map(|(key, value)| (key, value.to_string()))
            .collect());
    }
    reader.errors.sort_by_key(|error| error.line);
    Err(reader.errors)
}

struct Reader<'a> {
    bytes: &'a [u8],
    errors: Vec<Problem>,
}

impl Reader<'_> {
    /// The entries of a table that `depth` levels surround. `prefix` is what
    /// comes before their names.
    fn table(&mut self, prefix: &str, table: &DeTable<'_>, depth: usize) -> Map<String, Value> {
        let mut values = Map::new();
        for (key, value) in table {
            let name = format!("{prefix}{}", quoted(key.get_ref()));
            if key.get_ref().contains('\0') {
                self.wrong(key, not(&name, strings::KEY_WITHOUT_NUL));
            }
            let value = self.value(&name, value, depth);
            values.insert(key.get_ref().to_string(), value);
        }
        values
    }

    /// The value of `name` as JSON; null if it has an error.
    fn value(&mut self, name: &str, value: &Spanned<DeValue<'_>>, depth: usize) -> Value {
        let result = match value.get_ref() {
            DeValue::Boolean(on) => Ok(Value::from(*on)),
            DeValue::String(text) if text.contains('\0') => {
                Err(strings::TEXT_WITHOUT_NUL.to_owned())
            }
            DeValue::String(text) => Ok(Value::from(&**text)),
            DeValue::Integer(number) => i64::from_str_radix(number.as_str(), number.radix())
                .map(Value::from)
                .map_err(|_| strings::WHOLE_NUMBER_OF_64_BITS.to_owned()),
            DeValue::Float(number) => {
                let number = number.as_str().parse().ok().and_then(Number::from_f64);
                number
                    .map(Value::from)
                    .ok_or(strings::FINITE_NUMBER.to_owned())
            }
            DeValue::Datetime(time) => Ok(Value::from(time.to_string())),
            DeValue::Array(_) | DeValue::Table(_) if depth == MAX_VALUE_DEPTH => {
                Err(strings::nested_at_most(&MAX_VALUE_DEPTH))
            }
            DeValue::Array(items) => {
                let items = items.iter().map(|item| self.value(name, item, depth + 1));
                Ok(Value::Array(items.collect()))
            }
            DeValue::Table(table) => Ok(Value::Object(self.table(
                &format!("{name}."),
                table,
                depth + 1,
            ))),
        };
        result.unwrap_or_else(|expected| {
            self.wrong(value, not(name, &expected));
            Value::Null
        })
    }

    fn wrong<T>(&mut self, place: &Spanned<T>, reason: String) {
        self.errors.push(Problem {
            line: line(self.bytes, place.span().start),
            reason,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_VALUE_DEPTH, read_values};

    fn values(text: &str) -> Vec<(String, String)> {
        let values = read_values(text.as_bytes());
        let values = values.unwrap_or_else(|errors| panic!("{text}: {errors:?}"));
        values.into_iter().collect()
    }

    fn errors(bytes: &[u8]) -> Vec<String> {
        let errors = read_values(bytes).err().unwrap_or_default();
        errors.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn each_value_of_toml_has_one_in_json() {
        assert_eq!(values("# nothing\n"), []);
        for (toml, json) in [
            ("true", "true"),
            (r#""a \"b\"\n\u00e9""#, r#""a \"b\"\né""#),
            ("1_000", "1000"),
            ("+7", "7"),
            ("-0x1", ""),
            ("0xff", "255"),
            ("0o17", "15"),
            ("0b11", "3"),
            ("-9223372036854775808", "-9223372036854775808"),
            ("1.50", "1.5"),
            ("-2e3", "-2000.0"),
            ("2026-12-26T10:00:00Z", r#""2026-12-26T10:00:00Z""#),
            ("2026-12-26", r#""2026-12-26""#),
            ("10:00:00", r#""10:00:00""#),
            ("[1, 'a', [], {}]", r#"[1,"a",[],{}]"#),
            ("{ b = 1, 'c d'.e = false }", r#"{"b":1,"c d":{"e":false}}"#),
        ] {
            let text = format!("a = {toml}");
            if json.is_empty() {
                assert!(!errors(text.as_bytes()).is_empty(), "{toml}");
                continue;
            }
            assert_eq!(values(&text), [("a".to_owned(), json.to_owned())], "{toml}");
        }
        let text = "z = 1\n\"\" = 2\n[t]\na.b = 1\n[[l]]\nc = 1\n[[l]]\n";
        let expected = [
            ("", "2"),
            ("l", r#"[{"c":1},{}]"#),
            ("t", r#"{"a":{"b":1}}"#),
            ("z", "1"),
        ];
        assert_eq!(
            values(text),
            expected.map(|(key, value)| (key.to_owned(), value.to_owned()))
        );
    }

    #[test]
    fn what_json_or_the_abi_does_not_have_is_an_error_with_its_line() {
        let text = "ok = 1\na = inf\n[b]\nc = [\n1.0,\n-nan]\nd = 9223372036854775808\n\"e f\" = \"\\u0000\"\n\"\\u0000\" = 1\n";
        assert_eq!(
            errors(text.as_bytes()),
            [
                "line 2: `a` is not a finite number",
                "line 6: `b.c` is not a finite number",
                "line 7: `b.d` is not a whole number of 64 bits",
                "line 8: `b.\"e f\"` is not a text without U+0000",
                "line 9: `b.\"\\0\"` is not a key without U+0000",
            ]
        );
        assert_eq!(errors(b"a = 1\nb = \"\xff\"\n"), ["line 2: not UTF-8"]);
        assert_eq!(errors(b"a = 1\n\nb = \n").len(), 1);
        assert_eq!(errors(b"a = 1\na = 2\n").len(), 1);
    }

    #[test]
    fn a_value_nests_as_deep_as_the_answer_to_the_plugin_may() {
        let nested = |levels: usize| format!("a = {}{}", "[".repeat(levels), "]".repeat(levels));
        assert_eq!(values(&nested(MAX_VALUE_DEPTH)).len(), 1);
        assert_eq!(
            errors(nested(MAX_VALUE_DEPTH + 1).as_bytes()),
            ["line 1: `a` is not nested in at most 62 levels"]
        );
        // Without a stack overflow.
        assert_eq!(errors(nested(100_000).as_bytes()).len(), 1);
    }
}
