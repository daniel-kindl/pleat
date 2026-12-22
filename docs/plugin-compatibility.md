# Plugin compatibility

Which plugins run with which Pleat (spec R-020). A plugin names its plugin API
and ABI version in its manifest ([abi/v1.md](abi/v1.md), section 2), and Pleat
checks both before it loads any of the plugin's code.

## Versions of each release

| Pleat | Plugin API | Plugin ABI | Release |
| --- | --- | --- | --- |
| 0.0.0 | 0.1 | 1 | not released |

A plugin runs if its ABI version is the same and its API version fits:

- Before plugin API 1.0: only the same `0.MINOR`.
- From 1.0: the same major version, and a minor version that is not newer than
  Pleat's.

Each release adds a row. A test compares the row of the current version with
the code.

## Deprecated API

From plugin API 1.0, a deprecated request keeps working until both are true:

- The next major version of the plugin API is released.
- At least 6 months have passed since the release with the notice.

Pleat reports each deprecated request that a plugin uses, once each time the
plugin starts.

| Request | Use instead | Deprecated since | Notice | Removed in |
| --- | --- | --- | --- | --- |

Nothing is deprecated.
