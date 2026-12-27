//! The request for the plugin's own settings (R-026; section 11.4).

use std::sync::Arc;

use pleat_plugin_api::{Refusal, Status};
use pleat_strings::plugins as strings;

use super::{Answer, Call, utf8};
use crate::json::{self, Value};
use crate::manifest::{Fields, bad};

/// The most levels of one value: the answer wraps it in two objects, and has at
/// most 64 levels (section 11.1).
pub const MAX_VALUE_DEPTH: usize = 62;

impl Call {
    /// The values of the keys that the plugin names, or of all.
    pub(super) fn settings_get(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        let values = Arc::clone(&self.values);
        let values = values.iter().map(|(key, value)| (key, value.as_str()));
        self.values_of(strings::reason::INPUT_OF_SETTINGS_GET, input, values)
    }

    /// The object with those of `values` that `input`, which is called `name`,
    /// asks for.
    pub(super) fn values_of<'a>(
        &self,
        name: &'static str,
        input: &[u8],
        values: impl Iterator<Item = (&'a String, &'a str)>,
    ) -> Answer<Vec<u8>> {
        let mut fields = Fields::new(name, json::parse(utf8(input)?)?);
        let keys = fields.optional("keys").map(names).transpose()?;
        fields.end()?;
        let wanted = |key: &String| keys.as_ref().is_none_or(|keys| keys.contains(key));
        let mut result = String::from(r#"{"values":{"#);
        let mut first = true;
        for (key, value) in values.filter(|(key, _)| wanted(key)) {
            if !first {
                result.push(',');
            }
            first = false;
            result.push_str(&json::string(key));
            result.push(':');
            result.push_str(value);
            // Before the text gets much longer than that.
            if result.len() > self.message_limit {
                break;
            }
        }
        result.push_str("}}");
        if result.len() > self.message_limit {
            return Err(Refusal::new(
                Status::LimitExceeded,
                strings::reason::values_too_long(&self.message_limit),
            ));
        }
        Ok(result.into_bytes())
    }
}

/// The strings that `keys` has to be.
fn names(keys: Value) -> Answer<std::collections::BTreeSet<String>> {
    let wrong = || bad(strings::reason::KEYS_NO_STRINGS.to_owned());
    let Value::Array(keys) = keys else {
        return Err(wrong());
    };
    let names = keys.into_iter().map(|key| match key {
        Value::String(name) => Ok(name),
        _ => Err(wrong()),
    });
    names.collect()
}
