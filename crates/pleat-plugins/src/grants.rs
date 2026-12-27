//! What configuration lets a plugin do (spec R-014; `docs/abi/v1.md`, section
//! 13).

use pleat_plugin_api::{Refusal, Status};
use pleat_strings::plugins as strings;

use crate::manifest::CAPABILITIES;

/// The capabilities that configuration grants a plugin. The plugin gets only
/// those that its manifest declares too. `Default` grants nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grants(Vec<String>);

impl Grants {
    /// Grants the capabilities with these names.
    ///
    /// # Errors
    ///
    /// A [`Refusal`] if there is no capability with one of the names.
    pub fn new<'a>(names: impl IntoIterator<Item = &'a str>) -> Result<Self, Refusal> {
        let names = names.into_iter().map(|name| {
            if CAPABILITIES.contains(&name) {
                Ok(name.to_owned())
            } else {
                Err(Refusal::new(
                    Status::InvalidArgument,
                    strings::reason::unknown_capability(&format_args!("{name:?}")),
                ))
            }
        });
        names.collect::<Result<_, _>>().map(Self)
    }

    /// Whether it grants `capability`.
    pub(crate) fn contains(&self, capability: &str) -> bool {
        self.0.iter().any(|granted| granted == capability)
    }
}
