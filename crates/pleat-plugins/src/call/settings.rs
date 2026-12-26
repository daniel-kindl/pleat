//! The request for the plugin's own settings (R-026; section 11.4).

use pleat_plugin_api::{Refusal, Status};

use super::{Answer, Call, utf8};
use crate::json::{self, Value};
use crate::manifest::{Fields, bad};

/// The most levels of one value: the answer wraps it in two objects, and has at
/// most 64 levels (section 11.1).
pub const MAX_VALUE_DEPTH: usize = 62;

impl Call {
    /// The values of the keys that the plugin names, or of all.
    pub(super) fn settings_get(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        let object = json::parse(utf8(input)?)?;
        let mut fields = Fields::new("the input of `settings_get`", object);
        let keys = fields.optional("keys").map(names).transpose()?;
        fields.end()?;
        let wanted = |key: &String| keys.as_ref().is_none_or(|keys| keys.contains(key));
        let mut result = String::from(r#"{"values":{"#);
        let mut first = true;
        for (key, value) in self.values.iter().filter(|(key, _)| wanted(key)) {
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
                format!(
                    "the settings are longer than {} bytes: ask for some keys",
                    self.message_limit
                ),
            ));
        }
        Ok(result.into_bytes())
    }
}

/// The strings that `keys` has to be.
fn names(keys: Value) -> Answer<std::collections::BTreeSet<String>> {
    let wrong = || bad("`keys` of the input of `settings_get` is not a list of strings".to_owned());
    let Value::Array(keys) = keys else {
        return Err(wrong());
    };
    let names = keys.into_iter().map(|key| match key {
        Value::String(name) => Ok(name),
        _ => Err(wrong()),
    });
    names.collect()
}
