//! The requests for the plugin's private storage (section 11.11).

use std::sync::Arc;

use pleat_strings::plugins as strings;

use super::{Answer, Call, FUEL_PER_ITEM, fuel_for, utf8};
use crate::json;
use crate::manifest::Fields;
use crate::storage::{self, StoredValues};

impl Call {
    /// What the storage holds for this transaction.
    fn stored(&mut self) -> Answer<Arc<StoredValues>> {
        let values = self.storages.values(&self.manifest.id)?;
        let staged = self.transaction.stored.get(&self.plugin);
        let staged = staged.filter(|staged| staged.len() > 0).cloned();
        // The host goes over all of it.
        let items = values.iter().count() + staged.as_ref().map_or(0, |staged| staged.len());
        self.charge(items as u64 * FUEL_PER_ITEM + fuel_for(values.size() as u64))?;
        Ok(match staged {
            Some(staged) => Arc::new(values.with(&staged)),
            None => values,
        })
    }

    /// The values of the keys that the plugin names, or of all.
    pub(super) fn storage_get(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        let values = self.stored()?;
        let name = strings::reason::INPUT_OF_STORAGE_GET;
        self.values_of(name, input, values.iter())
    }

    pub(super) fn storage_set(&mut self, input: &[u8]) -> Answer<Vec<u8>> {
        let input = utf8(input)?;
        let name = strings::reason::INPUT_OF_STORAGE_SET;
        let mut fields = Fields::new(name, json::parse(input)?);
        let values = fields.required("values")?;
        fields.end()?;
        let values = storage::object(input, &values)?;
        let before = self.stored()?;
        let staged = self.transaction.stored.get(&self.plugin);
        let mut staged = staged.map_or_else(Default::default, |staged| (**staged).clone());
        staged.add(&values)?;
        self.charge(staged.len() as u64 * FUEL_PER_ITEM)?;
        staged.check_size(self.message_limit)?;
        before.with(&staged).check_size(self.message_limit)?;
        let stored = &mut self.transaction.stored;
        stored.insert(self.plugin, Arc::new(staged));
        Ok(b"{}".to_vec())
    }
}
