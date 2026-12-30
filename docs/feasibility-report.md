# Feasibility report (R-048)

The feasibility gate of spec R-048, AC-048 (plan, increment 5): the
prototype checked by the smoke suite on every R-003 environment, by the
manual checklist on the reference machine and the owner's notebook, and
measured with the R-041 protocol in the prototype profile on both reference
installations. Disposition D-017 (spec 0.3.4) changes this at the gate: agent
runs with injected input on Bazzite and the notebook stand in for the manual
checklist, and the notebook stands in for the reference machine's Windows
installation. No PASS here is without a recorded run.

## Status

Met by disposition: spec 0.3.4, D-017 (owner, 2026-12-21). Shell feature work
may start.

- **Passed:**
  - every numeric check on the Bazzite reference installation (gate evidence)
  - the smoke suite on every R-003 environment
  - the agent runs of the checklist with injected input on Bazzite and the
    notebook, which stand in for the manual runs at the gate (D-017): items
    1–3 and 5–10 met their required results on both
- **Failed, with disposition:** keystroke-to-display p95 on the notebook,
  which stands in for the reference Windows installation (D-017): 20.2 ms at
  60 Hz, max 16 ms. Disposition: optimize; the budget does not change, and the
  work does not block later increments. Every other notebook metric passes.
- **Deferred to the release gates (D-017):**
  - the full checklist by a person with real input devices on Bazzite and on
    the reference machine's Windows installation (AC-003)
  - Japanese IME commit and cancel (item 4, AC-008): at approval it had run
    on no installation; an agent run on Bazzite with IBus Anthy met item 4
    afterwards (2026-12-21). Windows and a run by a person stay open
  - a second display scaling (AC-004)
  - the R-041 numbers on the reference machine's Windows installation
    (AC-041)

## Smoke suite

`scripts/smoke.sh` (launch, typing, long line, bidi Hebrew and Arabic, IME
composition, clipboard, paste from another application, sample plugin, open of
a missing file, resize, save, clean shutdown). CI rows: main CI run
50643974786 at 2bd9757, binary built on ubuntu-22.04.

| Environment | Where | Build | Result |
| --- | --- | --- | --- |
| Ubuntu 22.04, X11 | CI, Xvfb | runner image 20261213.390.1 | PASS, 10/10 |
| Ubuntu 22.04, Wayland | CI, headless Weston | runner image 20261213.390.1 | PASS, 9/10; paste from another application not checked |
| Ubuntu 24.04, X11 | CI, Xvfb | runner image 20261129.29.1 | PASS, 10/10 |
| Ubuntu 24.04, Wayland | CI, headless Weston | runner image 20261129.29.1 | PASS, 9/10; paste from another application not checked |
| Fedora 45, Wayland | CI container, headless Weston | fedora:45 container image | PASS, 9/10; paste from another application not checked |
| Bazzite 45, Wayland | CI container, headless Weston | 45.20261217 (Kinoite) | PASS, 9/10; paste from another application not checked |
| Bazzite 45, Wayland | reference machine, KDE Plasma session, 2026-12-20, at 2bd9757 | 45.20261207 | PASS, 9/10 with `wl-copy` (PR #28); copy inside pleat not checked |
| Windows 11 | owner's notebook, 2026-12-20, at 203e78b | 10.0.26300.10251 | PASS, 10/10 |
| Windows Server 2025 | CI runner (extra, WARP) | windows-2025-vs2026 20261213.340.1 | PASS, 10/10 |

Headless Weston has no data-control protocol, so no other client can set the
clipboard there. A desktop Wayland session needs real input before pleat may
copy. The Bazzite pre-run of the checklist showed that copy out of pleat works
on the desktop session with injected uinput keys (item 6).

## Manual checklist

[feasibility-checklist.md](feasibility-checklist.md), items 1–10.

| Installation | Result |
| --- | --- |
| Bazzite 45 on the reference machine | Agent run (D-017) 2026-12-20: items 1–3 and 5–10 met their required results with injected input; item 4 not performed then; agent run 2026-12-21 at 9c28259 with IBus Anthy: item 4 met its required results |
| Windows on the reference machine (dual boot) | Not run at the gate; deferred to AC-003 (D-017) |
| Owner's Windows 11 notebook | Agent run (D-017) 2026-12-20/21 at 9086fa0: items 1–3 and 5–10 met their required results with injected input; item 4 not performed (no Japanese IME installed) |

The pre-runs and their findings are in the checklist's
[Agent pre-runs](feasibility-checklist.md#agent-pre-runs). Among them: the
emoji of `unicode.txt` line 2 shows as an empty gap on Bazzite (Noto Color
Emoji, COLRv1); the notebook draws it as one color glyph. On the notebook, a
large wheel delta can leave only the empty last line of the fixture in view. An agent run is not a manual checklist run, so the checklist's run record
stays empty; D-017 accepts the agent runs at the gate only.

## Numeric gates

R-041 protocol in the prototype profile: 20 startups, 10 s settle and 30 s
memory window, 30 s settle and 60 s CPU window, 1,000 keystrokes typed through
the OS (`--input os`), 30 s of scrolling, 20 opens of the 100 MB fixture,
nearest-rank percentiles. The distribution is a folder with the binary and
`uppercase.wasm`, because the packaged layout comes in increment 6.

| Metric | Max | Bazzite (reference machine) | Windows on the reference machine | Windows 11 notebook (stands in for reference Windows, D-017) |
| --- | --- | --- | --- | --- |
| Core binary size | 20 MB | PASS 16.16 MB | not run | PASS 7.41 MB |
| Distribution size | 50 MB | PASS 16.16 MB | not run | PASS 7.41 MB |
| Distribution archive | reported | 6.94 MB (tar.gz) | not run | 3.23 MB (zip) |
| Cold startup p95 | 300 ms | PASS 214 ms (median 198) | not run | PASS 234 ms (median 220) |
| Warm startup p95 | reported | 183 ms | not run | 236 ms |
| Idle memory max | 60 MB | PASS 57.7 MB (PSS) | not run | PASS 7.4 MB (private working set) |
| Idle CPU | 0.5 % of one core | PASS 0.00 % | not run | PASS 0.21 % |
| Keystroke-to-display p95 | 16 ms | PASS 6.68 ms | not run | FAIL 20.16 ms (disposition: optimize, D-017) |
| Scroll frame time p95 | 16.7 ms | PASS 6.95 ms | not run | PASS 16.66 ms |
| Open 100 MB p95 | 1000 ms | PASS 229 ms (full load 204) | not run | PASS 151 ms (full load 120) |
| Harness gate evidence (protocol held) | | yes | | yes |
| Gate evidence for Windows | | | deferred to AC-041 (D-017) | yes (D-017) |

Every run verified the `fixtures-v1` files against their manifest, with the
same SHA-256 hashes:

| Fixture | SHA-256 |
| --- | --- |
| `fixtures-v1-10k-lines.txt` | `88da8b354810b750baa54ed3525a323146eda952f35d7cd250ed5a3aa65408e1` |
| `fixtures-v1-100k-lines.txt` | `f107422aeca7fcecbd35f22124d6c7ceaa3fb4a5219aa97f9b8f30be2a700b23` |
| `fixtures-v1-100mb.txt` | `680d1bdd8c6d753bff20df09163ce6b6d3ba84f7602c4b50ba6c3623d11c930f` |

The Windows installation of the reference machine is not measured yet. Its
display runs at 144 Hz, where one refresh is 6.9 ms instead of 16.7 ms.

### Bazzite run

2026-12-20, `pleat-bench --input os`, candidate 2bd9757, baseline a8548fe.

| Field | Value |
| --- | --- |
| OS | Bazzite 45.20261207, kernel 7.3.6-ogc4.1.fc45.x86_64 |
| CPU and memory | AMD Ryzen 5 3600, 16 GB |
| GPU and driver | AMD Radeon RX 7600 (Navi 33), RADV Mesa 26.3.1 |
| Compositor | KDE Plasma, Wayland |
| Display | DP-1 1920x1080 at 144 Hz; HDMI-A-1 1366x768 at 60 Hz |
| Power profile | tuned `balanced-bazzite` |
| Cache eviction | `vmtouch -e` |
| Toolchain | rustc 1.100.1 |

Idle memory has the least headroom of the Linux budgets: 2.3 MB.

### Windows 11 notebook runs

All runs 2026-12-20, `pleat-bench --input os`, elevated, with
`--evict-command "C:\Bench\bin\Sysinternals\RAMMap64.exe -accepteula -Es"`.

| Field | Value |
| --- | --- |
| OS | Windows 11 Pro 10.0.26300.10251 |
| CPU and memory | AMD Ryzen 5 5500U, 15.3 GB |
| GPU and driver | AMD Radeon integrated graphics, 31.0.12016.9 |
| Compositor | DWM |
| Display | 1920x1080 at 60 Hz |
| Power | Balanced, on AC |
| Session | active from before the first run until after the last |
| Toolchain | rustc 1.100.1 |

| Candidate | Change | Idle CPU | Keystroke p95 | Cold startup p95 |
| --- | --- | --- | --- | --- |
| 2c5c97e | before the fork changes | FAIL 1.083 % | FAIL 48.28 ms | 273 ms |
| 4e651fe (PR #30) | frames on demand, no DirectComposition | 0.310 % | 32.14 ms | 231 ms |
| 61e2f0a (PR #31) | draw right after input | 0.206 % | 20.16 ms | 234 ms |

An earlier run of 203e78b without cache eviction is superseded by these.

- **Idle CPU:** GPUI's vsync thread repainted every window at every vsync.
  Repainting only windows that want a frame removed the cost.
- **Keystroke latency:** two changes cut it:
  - The DirectComposition swap chain reached the screen one vsync later than
    a window swap chain. A split measurement of 300 in-program keystrokes
    (scratch branch `exp/windows-latency-split`) put paint-to-presentation at
    two refreshes with it (median 30.7 ms) and one without (13.9 ms).
  - A frame waited for the next vsync tick after the input: 0 to 17 ms.
    Drawing right after input removed that wait.
- **What is left:** at 60 Hz, a frame still waits for the next refresh, and a
  key comes at any time between two. That wait alone has a p95 of 15.8 ms.
  Runs on 2026-12-30 (Pleat e0813ce, 1,280 keys at random times, posted to
  the window) put the way from the window procedure to `Present` at 1.7 ms
  (median) and 2.3 ms (p95). The way of the message to the window procedure
  took 0.3 ms (median) and 0.4 ms (p95) more, measured apart. A waitable swap chain, the flip-discard model and both
  together were not faster, and Windows did not use tearing when allowed.
  The whole latency of these runs, p95 37 ms, does not stand for normal use:
  an open dialog of Windows Security covered the screen, and DWM showed each
  frame one refresh later. So D-019 (spec 0.3.6) ties the limit to the
  refresh rate. The reference machine's Windows display runs at 144 Hz, where
  one refresh is 6.9 ms. That is not measured.

The GPUI fork changes are described in [gpui-fork.md](gpui-fork.md#later-patches-increment-5).

## Deferred items (D-017)

These move to the release gates; nothing here blocks later increments.

1. **Reference machine, Windows (AC-041, at release):** boot into Windows
   and run the numeric protocol on `main`. The machine needs Rust 1.100.1, Git for Windows, the
   repository and RAMMap. The baseline is the commit before `main`'s head.
   From an elevated PowerShell in the repository:

   ```powershell
   git checkout main
   git pull --ff-only
   $baseline = git rev-parse --short HEAD~1
   cargo build --workspace --release --locked
   cargo run --release --locked -p pleat-plugins --example sample-wasm -- target/release/uppercase.wasm
   cargo run --release --locked -p pleat-fixtures
   New-Item -ItemType Directory -Force target\dist\pleat | Out-Null
   Copy-Item target\release\pleat.exe, target\release\uppercase.wasm target\dist\pleat
   Compress-Archive -Force target\dist\pleat\* target\dist\pleat.zip
   target\release\pleat-bench.exe --app target\release\pleat.exe --input os --distribution target\dist\pleat --archive target\dist\pleat.zip --set candidate_commit=$(git rev-parse --short HEAD) --set baseline_commit=$baseline --evict-command "C:\path\to\RAMMap64.exe -accepteula -Es" --out target\bench\reference-windows.json
   ```

   Leave the machine untouched while it types about 1,000 keys into the pleat
   window, and keep the display on.
2. **Manual checklist (AC-003, at release):** by a person on Bazzite and
   on the reference machine's Windows. Item 4 needs a Japanese input method
   (Mozc or Anthy on Bazzite, the Microsoft IME on Windows).
3. **Windows keystroke latency:** optimize; the notebook is at 20.2 ms
   against 16 ms at 60 Hz. Closed on 2026-12-30 by D-019 (spec 0.3.6): the limit
   is one refresh and 6 ms, so 22.7 ms at 60 Hz. The number for
   the release comes from a new run (AC-041).
4. **Emoji:** Bazzite shows the emoji of `unicode.txt` as an empty gap
   (Noto Color Emoji, COLRv1); the notebook draws it. Done on 2026-12-30: a patch of
   the GPUI fork draws it ([gpui-fork.md](gpui-fork.md)). The checklist does not
   require it; it is input for the shell work.
