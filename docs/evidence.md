# Evidence matrix

Maps each [Initial] and [Foundation] acceptance criterion of the approved
specification ([spec.md](spec.md), 0.3.4, requirement text @ 378acf0) to its
check and latest result (spec R-044, §8). [Vision] ACs are out of scope for the
first release and not listed.

Update a row when its check exists or runs. Result is PASS or FAIL with the
commit, environment and command; NOT RUN until then. An AC passes only when its
whole criterion is checked.

| AC | Tag | Check or procedure | Result | Commit and environment | Command |
| --- | --- | --- | --- | --- | --- |
| AC-001 | Initial | portability E2E and write audit | NOT RUN | | |
| AC-002 | Initial | distribution E2E | NOT RUN | | |
| AC-003 | Initial | smoke suite `scripts/smoke.sh` on the CI matrix (from increment 4a; release artifacts and the Windows 11 notebook run per release candidate come later) and release checklist | NOT RUN | | |
| AC-004 | Initial | UI E2E, token contrast check, screenshot review | NOT RUN | | |
| AC-005 | Initial | unit and property tests | PASS: headless edits, caret and selection by character, grapheme, word, line and page, copy, cut and paste through `MemoryClipboard`, undo and redo, byte-exact open and save of LF, CRLF, CR, mixed, BOM, Unicode and every protocol fixture (10k, 100k lines and 100 MB); the kernel has no `gpui` dependency | 13e574c (plan increment 7c, on 7a and 7b); Linux build container (Ubuntu 22.04 image) | `cargo test -p pleat-kernel`; `cargo tree -p pleat-kernel -e normal` |
| AC-006 | Foundation | property and contract tests | PASS: 100 seeds × 1,000 random operations per backend (`RopeStorage`; `ChunkedStorage` at 4-byte, 64-byte and default chunks) match a `String` model in text, selection, revision, undo and redo state, lines and UTF-16 offsets after every operation | 13e574c (plan increments 7a, 7b); Linux build container (Ubuntu 22.04 image) | `cargo test -p pleat-kernel --test model` |
| AC-008 | Initial | encoding/Unicode tests and platform E2E | NOT RUN | | |
| AC-009 | Initial | fault-injection E2E | NOT RUN | | |
| AC-010a | Initial | property tests | PASS: 50 seeds × 400 random edits, undos, redos and budget changes under budgets of 0 to 2,000 bytes match a model of the spec's rule (oldest whole undo transactions first; when only redo history is left over a lowered budget, the farthest redo first; text unchanged); full undo restores the original without eviction and the state before the oldest kept transaction after it; full redo restores the final text; lowering the budget evicts at once; a reopened document has no history; default budget 64 MB | c848b9b (plan increment 8c); Linux build container (Ubuntu 22.04 image) | `cargo test -p pleat-kernel --test undo_budget` |
| AC-011 | Foundation | failure E2E | NOT RUN | | |
| AC-047 | Foundation | multi-instance E2E | NOT RUN | | |
| AC-012 | Initial | SDK conformance tests | NOT RUN | | |
| AC-013 | Initial | instrumentation and dependency check | NOT RUN | | |
| AC-014 | Initial | security and fault tests | NOT RUN | | |
| AC-015 | Initial | lifecycle tests | NOT RUN | | |
| AC-016 | Foundation | contract tests | NOT RUN | | |
| AC-017 | Initial | UI and API conformance | NOT RUN | | |
| AC-018 | Initial | integration and security tests | NOT RUN | | |
| AC-019 | Initial | dependency graph fixtures | NOT RUN | | |
| AC-020 | Initial | API compatibility suite | NOT RUN | | |
| AC-021 | Foundation | ABI conformance and fuzzing | NOT RUN | | |
| AC-022 | Initial | fault injection | NOT RUN | | |
| AC-023 | Initial | clean-environment SDK E2E | NOT RUN | | |
| AC-024a | Initial | offline E2E | NOT RUN | | |
| AC-025 | Initial | security fixtures | NOT RUN | | |
| AC-026 | Initial | configuration tests | NOT RUN | | |
| AC-027 | Initial | reload E2E | NOT RUN | | |
| AC-028 | Initial | workspace E2E | NOT RUN | | |
| AC-029 | Initial | session E2E and I/O instrumentation | NOT RUN | | |
| AC-030 | Initial | command tests | NOT RUN | | |
| AC-031 | Initial | visual and configuration tests | NOT RUN | | |
| AC-032a | Initial | search integration and resource tests | NOT RUN | | |
| AC-033 | Initial | Markdown E2E and network audit | NOT RUN | | |
| AC-035 | Foundation | differential and resource tests | NOT RUN | | |
| AC-036 | Initial | concurrency and performance tests | NOT RUN | | |
| AC-038a | Foundation | signing tests | NOT RUN | | |
| AC-039a | Initial | accessibility E2E and lint | NOT RUN | | |
| AC-040 | Initial | diagnostics and privacy E2E | NOT RUN | | |
| AC-041 | Foundation | reference benchmark suite | NOT RUN | | |
| AC-042 | Foundation | CI regression gate | NOT RUN | | |
| AC-043 | Foundation | dependency audit | NOT RUN | | |
| AC-044 | Foundation | evidence matrix | NOT RUN | | |
| AC-045 | Initial | build and SDK E2E | NOT RUN | | |
| AC-046 | Initial | token differential tests and plugin E2E | NOT RUN | | |
| AC-048 | Foundation | feasibility report [feasibility-report.md](feasibility-report.md) | PASS: results and manifests recorded; the one failed ceiling (Windows keystroke p95 on the notebook) has the disposition D-017 (spec 0.3.4); the deferred checks are listed there | 9086fa0; Bazzite reference machine, Windows 11 notebook, CI matrix | report sections Smoke suite, Manual checklist, Numeric gates |
