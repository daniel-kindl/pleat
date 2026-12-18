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
| ropey | 1.6.1 | MIT | Text storage of the editing kernel (`pleat-kernel`, R-006, D-008) | Pure Rust; Linux and Windows | Ships in the editor from increment 4a. Pulls smallvec and str_indices. Default features off: `cr_lines` and `simd` on, `unicode_lines` off, because R-008 knows only LF, CRLF and CR as line endings. Tests turn on `small_chunks`, a test-only feature for tiny rope chunks | Named in the spec (A-003). Ropey 2.0 is still a beta. A piece table or gap buffer of our own: more code to prove. Kept behind the kernel's own interface, so a second backend can replace it (R-006) |
| unicode-segmentation | 1.13.3 | MIT OR Apache-2.0 | Grapheme cluster boundaries for caret movement and deletion (`pleat-kernel`, R-008) | Pure Rust; no dependencies | Ships in the editor from increment 4a. Implements Unicode 17.0.0, while AC-008 pins Unicode 16 test data: settle that in the R-008 work | Named in the spec (A-003). ICU4X segmenter: larger, with data providers. 1.14.0 (released 2026-12-08) is held back by the 14-day rule |
| wasmi | 2.0.6 | MIT OR Apache-2.0 | WASM runtime of the plugin host (`pleat-plugins`, R-013, D-005), behind the internal `Runtime` trait | Pure Rust; Linux and Windows | Not yet in the `pleat` binary; the window (increment 4a) links it. Probe 2026-12-15: +0.86 MB Linux, +0.72 MB Windows. Default features off; `stable`, `std`, `validate` and `auto-dispatch` on, no `wat`. Pulls wasmi_core, wasmi_ir and wasmi_collections 2.0.6 (same release), spin 0.9.9, libm 0.2.16, wasmparser 0.228.0, bitflags 2.13.2 | Named in the spec (A-003, locked). 14-day rule exception approved by the owner (2026-12-18) for 2.0.6 (released 2026-12-11) and its same-release crates: 2.0.3–2.0.5 do not compile on Rust 1.100.1 and 2.0.0–2.0.2 are yanked (plan, Risks) |
| wat | 1.264.0 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Compiles the WAT sample and test plugins to WASM (`pleat-plugins`, plan 4c) | Pure Rust | Dev dependency only, so the release binary has no WAT parser. Pulls wast, wasm-encoder, bumpalo, leb128fmt, memchr, unicode-width | Bytecode Alliance, the reference WAT parser. Checking in `.wasm` binaries: not reviewable. Transitive indexmap held at 2.14.2 (14-day rule) |

## Release prerequisites

- Third-party notices: every release archive ships a generated notices file
  (AC-043). Set up with the release packaging; not needed before the first
  dependency is released.
