//! Which language a file has, by its name (R-016; `docs/abi/v1.md`, section
//! 11.3).

use std::cmp::Reverse;
use std::fmt;

use pleat_kernel::Buffer;

use crate::{FileType, Plugin, PluginHost, Problem, Trigger};

/// What of a file's name a file type matches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilePattern {
    /// The whole name.
    Name(String),
    /// The end after a dot, in ASCII lower case.
    Extension(String),
}

impl FilePattern {
    /// The nearer the pattern, the lower: a name comes before an extension,
    /// and a longer extension before a shorter one.
    const fn distance(&self) -> (bool, Reverse<usize>) {
        match self {
            Self::Name(name) => (false, Reverse(name.len())),
            Self::Extension(extension) => (true, Reverse(extension.len())),
        }
    }
}

/// As a pattern for files.
impl fmt::Display for FilePattern {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name(name) => formatter.write_str(name),
            Self::Extension(extension) => write!(formatter, "*.{extension}"),
        }
    }
}

impl FileType {
    /// The nearest pattern of this type that matches the file `name`.
    fn pattern(&self, name: &str) -> Option<FilePattern> {
        if self.names.iter().any(|known| known == name) {
            return Some(FilePattern::Name(name.to_owned()));
        }
        // From the longest to the shortest.
        let extension = extensions(name).find(|extension| {
            let mut known = self.extensions.iter();
            known.any(|known| known.eq_ignore_ascii_case(extension))
        })?;
        Some(FilePattern::Extension(extension.to_ascii_lowercase()))
    }
}

/// Everything after a dot in `name`, the longest first.
fn extensions(name: &str) -> impl Iterator<Item = &str> {
    name.match_indices('.').map(|(dot, _)| &name[dot + 1..])
}

impl PluginHost {
    /// The registered file types. Only a plugin that has started has any.
    #[must_use]
    pub fn file_types(&self) -> Vec<&FileType> {
        let active = self.plugins.iter().filter_map(Plugin::active);
        active.flat_map(|active| &active.file_types).collect()
    }

    /// The language of the file `name`, a name without its folder. It starts
    /// the plugins that have one of the file's extensions as a trigger first,
    /// so a lazy plugin and an eager one give the same answer. If several
    /// plugins have an equally near file type, the lowest identifier decides,
    /// and the others get a diagnostic if theirs has another language.
    pub fn language_of(&mut self, name: &str, buffer: &mut Buffer) -> Option<String> {
        let triggers: Vec<_> = extensions(name).map(Trigger::Extension).collect();
        self.start_for_any(&triggers);
        self.deliver_events(buffer);
        self.nearest(name)
    }

    /// The language of the nearest file type for the file `name`.
    fn nearest(&mut self, name: &str) -> Option<String> {
        let mut found = Vec::new();
        for (index, plugin) in self.plugins.iter().enumerate() {
            let types = plugin.active().map_or(&[][..], |active| &active.file_types);
            for file_type in types {
                if let Some(pattern) = file_type.pattern(name) {
                    found.push((pattern, index, file_type));
                }
            }
        }
        found.sort_by_key(|(pattern, plugin, file_type)| {
            let plugin = self.plugins[*plugin].manifest.id.as_str();
            (pattern.distance(), plugin, file_type.id.as_str())
        });
        let mut found = found.into_iter();
        let (nearest, owner, used) = found.next()?;
        // As near as that one, so for the same files. One for each plugin.
        let mut others: Vec<_> = found
            .take_while(|(pattern, ..)| *pattern == nearest)
            .filter(|(_, plugin, _)| *plugin != owner)
            .collect();
        others.dedup_by_key(|(_, plugin, _)| *plugin);
        // What a plugin alone would give the file is the same then.
        others.retain(|(.., other)| other.language != used.language);
        let conflicts: Vec<_> = others
            .into_iter()
            .map(|(pattern, plugin, other)| {
                let problem = Problem::FileType {
                    id: other.id.clone(),
                    pattern,
                    used: used.id.clone(),
                };
                (plugin, problem)
            })
            .collect();
        let language = used.language.clone();
        for (index, problem) in conflicts {
            self.report_once(index, problem);
        }
        Some(language)
    }
}
