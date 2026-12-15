# Dependencies

Rationale for each direct dependency (spec R-043, A-003). Add a row in the same
pull request that adds the dependency. `cargo deny check` enforces the license
allowlist in [deny.toml](../deny.toml); a license outside it needs a review
recorded here first.

| Crate | Version | License | Purpose | Platform notes | Footprint | Alternatives and rationale |
| --- | --- | --- | --- | --- | --- | --- |
| sha2 | 0.11.3 | MIT OR Apache-2.0 | SHA-256 of the benchmark fixtures and their manifest (`pleat-fixtures`, spec §5) | Pure Rust; Linux and Windows | Dev tool only, not in the `pleat` binary. Pulls block-buffer, cfg-if, const-oid, cpufeatures, crypto-common, digest, hybrid-array, typenum, and libc on some non-x86 targets (via cpufeatures) | RustCrypto, widely used. Own SHA-256: avoidable risk. `ring`/`aws-lc-rs`: C or assembly build, more than a hash needs. Transitive versions held at releases at least 14 days old: block-buffer 0.12.1, cpufeatures 0.3.1, hybrid-array 0.4.15 |
| serde | 1.0.228 | MIT OR Apache-2.0 | Serialization of the benchmark report (`pleat-bench`) | Pure Rust | Dev tool only. With `derive`: serde_core, serde_derive, proc-macro2, quote, syn, unicode-ident | The standard; a hand-written writer and parser for the report would be more code to test |
| serde_json | 1.0.157 | MIT OR Apache-2.0 | JSON report of `pleat-bench`; parses `kscreen-doctor -j` | Pure Rust | Dev tool only. Pulls itoa, memchr, zmij | JSON is readable and diffable; TOML would need another crate. 14-day rule exception approved by the owner (2026-12-15): 1.0.157 (released 2026-12-07) fixes RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659, which affect every older release. Transitive memchr held at 2.8.3 (14-day rule) |

## Release prerequisites

- Third-party notices: every release archive ships a generated notices file
  (AC-043). Set up with the release packaging; not needed before the first
  dependency is released.
