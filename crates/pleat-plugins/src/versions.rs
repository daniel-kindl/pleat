//! Which plugins the host's plugin API fits, and what of it is deprecated
//! (R-020; `docs/plugin-compatibility.md`).

use pleat_plugin_api::API_VERSION;

/// A version of the plugin API, major and minor.
pub type ApiVersion = (u64, u64);

/// The plugin API that a host has.
#[derive(Debug)]
pub struct Api {
    pub version: ApiVersion,
    pub deprecations: &'static [Deprecation],
}

/// What is deprecated in the plugin API of this Pleat: nothing.
const DEPRECATIONS: &[Deprecation] = &[];
/// The plugin API of this Pleat.
pub static API: Api = Api {
    version: API_VERSION,
    deprecations: DEPRECATIONS,
};
// A request that goes too early does not compile.
const _: () = assert!(
    keep_the_promise(API_VERSION, DEPRECATIONS),
    "a deprecated request was removed too early (R-020)"
);

/// A host request that plugins must stop using. Its entry stays after the
/// request was removed, so a plugin that uses it learns what to do.
#[derive(Debug)]
pub struct Deprecation {
    /// The request's kind.
    pub request: u32,
    /// The request's name.
    pub name: &'static str,
    /// What to use now.
    pub instead: &'static str,
    /// The first API version that has the notice.
    pub since: ApiVersion,
    /// When that version was released.
    pub notice: Date,
    /// The API version without the request and its release, if there is one.
    pub removed: Option<(ApiVersion, Date)>,
}

/// A day, as year, month and day.
pub type Date = (u16, u8, u8);

impl Api {
    /// Whether a plugin made for `plugin` runs with this API: before 1.0
    /// only with the same version, then with the same major version and a
    /// minor one that is not newer.
    pub const fn runs(&self, plugin: ApiVersion) -> bool {
        let (major, minor) = self.version;
        plugin.0 == major && (plugin.1 == minor || (major > 0 && plugin.1 < minor))
    }

    /// The deprecation of a request kind.
    pub fn deprecation(&self, request: u32) -> Option<&'static Deprecation> {
        let mut deprecations = self.deprecations.iter();
        deprecations.find(|deprecation| deprecation.request == request)
    }
}

impl Deprecation {
    /// Whether API `version`, released on `day`, may come without the
    /// request: it is a later major version, and the notice is at least 6
    /// months old.
    const fn may_go(&self, version: ApiVersion, day: Date) -> bool {
        let (year, month, of_month) = self.notice;
        // A day that its month does not have, such as 31 February, is before
        // the first of the next month.
        let earliest = if month > 6 {
            (year + 1, month - 6, of_month)
        } else {
            (year, month + 6, of_month)
        };
        version.0 > self.since.0 && number(day) >= number(earliest)
    }
}

/// Whether each removed request was one that could go, and is gone from the
/// API version `host`: a removal is not entered before its version.
const fn keep_the_promise(host: ApiVersion, deprecations: &[Deprecation]) -> bool {
    let mut index = 0;
    while index < deprecations.len() {
        let deprecation = &deprecations[index];
        if let Some((version, day)) = deprecation.removed
            && !(deprecation.may_go(version, day) && has_reached(host, version))
        {
            return false;
        }
        index += 1;
    }
    true
}

const fn has_reached(host: ApiVersion, version: ApiVersion) -> bool {
    host.0 > version.0 || (host.0 == version.0 && host.1 >= version.1)
}

/// A number that is larger for a later day.
const fn number((year, month, day): Date) -> u32 {
    year as u32 * 10_000 + month as u32 * 100 + day as u32
}

#[cfg(test)]
mod tests;
