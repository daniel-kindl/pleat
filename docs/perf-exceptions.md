# Performance exceptions

A pull request that makes a gated metric more than 5% worse than the baseline
merges only with an entry here and the owner's approval (spec R-042). CI checks
both:

- The pull request adds a row below whose "Pull request" cell is `#<number>`
  and whose Rationale is not empty.
- The owner approved the current head commit: an approving review of that
  commit, or, only when the owner authored the pull request, a comment with a line
  that is exactly `perf-exception approved <head-sha>`. Then re-run the failed CI job.

A new push needs a new approval. The ceilings of the spec's budget table stay mandatory;
no entry can waive them.

| Date | Pull request | Metric | Baseline | Candidate | Change | Rationale |
| --- | --- | --- | --- | --- | --- | --- |
| 2026-12-19 | #21 | Binary size, Linux x64 (`target/release/pleat`) | 287,656 bytes (the empty `main` before increment 4a) | 15,153,672 bytes | +5,168% | Increment 4a adds GPUI, the UI framework the spec names (D-002), to a binary that had no code. The GPUI probe measured the same size (14.85 MB without editor code); the decided profile keeps it under the 20 MB ceiling (plan, Risks). |
| 2026-12-19 | #21 | Binary size, Windows x64 (`target/release/pleat.exe`) | the empty `main` before increment 4a (not measured locally) | 6,576,640 bytes | far above +5% | As for Linux: GPUI joins a binary that had no code. Measured on the owner's Windows 11 notebook at 46fcfa2; the Windows GPUI probe measured 6.40 MB with the same profile. |
