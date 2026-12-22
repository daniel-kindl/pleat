# Evidence matrix

Maps each [Initial] and [Foundation] acceptance criterion of the approved
specification ([spec.md](spec.md), 0.3.5, requirement text @ 03540cb) to its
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
| AC-008 | Initial | encoding/Unicode tests and platform E2E | NOT RUN: the whole criterion is not checked yet. Checked so far (plan increment 8a): byte-exact round trip of a fixture per encoding and line-ending style; detection order and reopening with an explicit encoding; the pinned Unicode 18.0.0 grapheme break test data (853 cases, spec 0.3.5); a file with invalid bytes opens read-only with a warning, and typing and saving leave it byte-identical; an unrepresentable save leaves the file byte-identical, names the character and line, and Save as UTF-8 writes UTF-8; F6 reopens with another encoding and a save keeps it; in the window, the caret moves over combining accents, a ZWJ emoji, and Hebrew/Latin and Arabic/Latin lines with vowel marks one grapheme at a time in both directions, is drawn where the text's direction puts it, and a click puts it back. Open: Japanese IME commit and cancel on Windows and Linux (deferred to the release gates, D-017) | plan increment 8a (8a1 #47, 8a2), caret movement 3cf5949; Linux build container (Ubuntu 22.04 image), headless Weston, and Xvfb for the caret movement | `cargo test -p pleat-files`; `cargo test -p pleat-kernel --test grapheme_conformance`; `PLEAT_DISPLAY_SURFACE_ONLY=1 scripts/display-check.sh weston scripts/smoke.sh target/release/pleat` (cases read-only, unrepresentable-cancel, unrepresentable-utf8, reopen-encoding, caret-unicode) |
| AC-009 | Initial | fault-injection E2E | PASS: a kill during a save leaves the old or the new file complete (a crash at each step of the save in a child process, and 40 kills at fixed pseudo-random times of a child that saves 1 MiB texts in a loop); a failed write keeps the buffer unsaved with an error naming the path and the reason, and the buffer is still checkpointed; the prototype ended at once 6 s after its last edit offers the latest text at the next launch, recovers it, and the file is unchanged; checkpoints are due 2 s after the last edit and at most 5 s after the first while typing goes on (controlled clock); over the cap, closed sessions' checkpoints go first, then older revisions, never the latest of a dirty document; when nothing may go, the checkpoint is skipped, the documents are named as unprotected, and checkpointing resumes once space is free; a focus loss checkpoints at once; a store that cannot be created turns recovery off with a warning that stays while other messages come and go. With `PLEAT_AUTOSAVE=on` the text is saved 30 s after the last edit, and not 32 s after an earlier one; it overwrites no file that changed on disk and does not write a deleted file again; one that the encoding cannot represent names the path and the reason and writes nothing; without the setting nothing is saved. With the 256 MB taken by what a crash left, the window warns that the storage is full and names the document, the warning stays through other messages and more edits, no checkpoint is written, and one is written once those edits are discarded. | 511e448 (plan increments 8b, 8d, 8e); Linux build container (Ubuntu 22.04 image), Xvfb and headless Weston | `cargo test -p pleat-files --lib save recovery`; `cargo test -p pleat`; smoke cases write-failure, recover, focus-loss, recovery-off, storage-full, autosave, autosave-off, autosave-conflict, autosave-deleted, autosave-unrepresentable |
| AC-010a | Initial | property tests | PASS: 50 seeds × 400 random edits, undos, redos and budget changes under budgets of 0 to 2,000 bytes match a model of the spec's rule (oldest whole undo transactions first; when only redo history is left over a lowered budget, the farthest redo first; text unchanged); full undo restores the original without eviction and the state before the oldest kept transaction after it; full redo restores the final text; lowering the budget evicts at once; a reopened document has no history; default budget 64 MB | c848b9b (plan increment 8c); Linux build container (Ubuntu 22.04 image) | `cargo test -p pleat-kernel --test undo_budget` |
| AC-011 | Foundation | failure E2E | PASS: a read-only file, a folder without write permission (CI as a normal user) and a full disk (1 MiB tmpfs) each fail the save with the reason and leave the file unchanged; Save As to a writable path then succeeds; in the editor the edits stay unsaved and the status line names the path and the reason and offers Save As; a clean document whose file changes on disk reloads it and says so, or with `PLEAT_RELOAD=prompt` offers the reload on Alt+R; a document with edits keeps them when the file changes, Ctrl+S then does not save, and the conflict offers Compare (the file on disk, read-only, in another window), Reload (after a second Alt+R), Save As and Overwrite; Save As in the conflict writes the edits to the other file and leaves the changed one as it is on disk; a deleted file leaves the document open and edited, and Ctrl+S writes it again; a save compares the file's modification time and size with those at open or at the last save; recovered edits do not replace an existing file without Overwrite. The Compare window draws the text on disk and refuses edits, while the document keeps its own. | 511e448 (plan increments 8b, 8e); Linux build container (Ubuntu 22.04 image), Xvfb and headless Weston | `PLEAT_FULL_DISK_DIR=<1 MiB tmpfs> cargo test -p pleat-files --lib save external`; `cargo test -p pleat save_target external`; smoke cases write-failure, external-reload, external-prompt, external-conflict, external-conflict-reload, external-conflict-save-as, external-reload-invalid, external-deleted |
| AC-047 | Foundation | multi-instance E2E | NOT RUN: the whole criterion is not checked yet. Checked so far (plan increment 8f): a second launch with a file hands it to the running process and ends, also with a file name that is not UTF-8 and from 8 launches at once; the file opens in a new window, or its own window comes up with its edits when it is open already, also by another spelling of its path; a file that cannot be opened, or a process that does not answer, fails the second launch with an error, and it writes nothing; after a kill the next launch becomes the running process; a second launch works from an installation without write permission (CI as a normal user), and the folder does not change; on Linux another user that holds the endpoint gets no byte and the launch says so and ends, and another user's own request is closed without an answer; a file open from two installations and saved in one reloads in the other, or conflicts when that one has edits; Open and Save As do not open a second buffer of a file that another window has, nor does the recovery of a crash, and neither a save nor an autosave writes over it. Open: another user on Windows (the pipe's access list and owner are set and compared, but no second account has tried them), a release-gate check (plan increment 15) | plan increment 8f; Linux build container (Ubuntu 22.04 image), Xvfb and headless Weston | `cargo test -p pleat-instance`; `scripts/other-user-check.sh`; smoke cases second-launch, recover-open, autosave-open-elsewhere, read-only-installation, two-installations |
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
