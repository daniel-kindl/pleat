# Dependencies

Rationale for each direct dependency (spec R-043, A-003). Add a row in the same
pull request that adds the dependency. `cargo deny check` enforces the license
allowlist in [deny.toml](../deny.toml); a license outside it needs a review
recorded here first.

| Crate | Version | License | Purpose | Platform notes | Footprint | Alternatives and rationale |
| --- | --- | --- | --- | --- | --- | --- |

No dependencies yet.

## Release prerequisites

- Third-party notices: every release archive ships a generated notices file
  (AC-043). Set up with the release packaging; not needed before the first
  dependency is released.
