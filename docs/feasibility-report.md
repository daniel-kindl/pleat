# Feasibility report (R-048)

The feasibility gate of spec R-048, AC-048 (plan, increment 5): the
prototype checked by the smoke suite on every R-003 environment, by the
manual checklist on the reference machine and the owner's notebook, and
measured with the R-041 protocol in the prototype profile on both reference
installations. No PASS here is without a recorded run.

## Status

Not complete. The gate is not met yet:

- **Passed:** every numeric check on the Bazzite reference installation (gate
  evidence), and the smoke suite on every R-003 environment.
- **Failed on the Windows 11 notebook:**
  - keystroke-to-display p95: 48 ms (max 16 ms)
  - idle CPU: 0.95 % (max 0.5 %)

  Cache eviction does not touch these two metrics. The run as a whole is not
  gate evidence because it had no cache eviction. For the same reason, cold
  startup (389 ms p95 with a warm cache, max 300 ms) and the 100 MB open are
  not established on the notebook.
- **Not run:**
  - the manual checklist on all three installations
  - the numeric run on the reference machine's Windows installation
  - a notebook run with cache eviction

Each FAIL needs the owner's disposition in the specification (optimize,
change the budget or change scope) before shell feature work starts.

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
copy. Checklist item 6 covers both by hand.

## Manual checklist

[feasibility-checklist.md](feasibility-checklist.md), items 1–10.

| Installation | Result |
| --- | --- |
| Bazzite 45 on the reference machine | NOT RUN |
| Windows on the reference machine (dual boot) | NOT RUN |
| Owner's Windows 11 notebook | NOT RUN |

## Numeric gates

R-041 protocol in the prototype profile: 20 startups, 10 s settle and 30 s
memory window, 30 s settle and 60 s CPU window, 1,000 keystrokes typed through
the OS (`--input os`), 30 s of scrolling, 20 opens of the 100 MB fixture,
nearest-rank percentiles. The distribution is a folder with the binary and
`uppercase.wasm`, because the packaged layout comes in increment 6.

| Metric | Max | Bazzite (reference machine) | Windows 11 notebook |
| --- | --- | --- | --- |
| Core binary size | 20 MB | PASS 16.16 MB | PASS 7.40 MB |
| Distribution size | 50 MB | PASS 16.16 MB | PASS 7.40 MB |
| Distribution archive | reported | 6.94 MB (tar.gz) | 3.33 MB (zip) |
| Cold startup p95 | 300 ms | PASS 214 ms (median 198) | not established: 389 ms (median 262) with a warm cache |
| Warm startup p95 | reported | 183 ms | 369 ms |
| Idle memory max | 60 MB | PASS 57.7 MB (PSS) | PASS 7.5 MB (private working set) |
| Idle CPU | 0.5 % of one core | PASS 0.00 % | FAIL 0.95 % |
| Keystroke-to-display p95 | 16 ms | PASS 6.68 ms | FAIL 48.2 ms |
| Scroll frame time p95 | 16.7 ms | PASS 6.95 ms | PASS 16.66 ms |
| Open 100 MB p95 | 1000 ms | PASS 229 ms (full load 204) | not established: 150 ms (full load 110) with a warm cache |
| Gate evidence | | yes | no: no cache eviction |

Both runs verified the `fixtures-v1` files against their manifest, with the
same SHA-256 hashes:

| Fixture | SHA-256 |
| --- | --- |
| `fixtures-v1-10k-lines.txt` | `88da8b354810b750baa54ed3525a323146eda952f35d7cd250ed5a3aa65408e1` |
| `fixtures-v1-100k-lines.txt` | `f107422aeca7fcecbd35f22124d6c7ceaa3fb4a5219aa97f9b8f30be2a700b23` |
| `fixtures-v1-100mb.txt` | `680d1bdd8c6d753bff20df09163ce6b6d3ba84f7602c4b50ba6c3623d11c930f` |

The Windows installation of the reference machine is not measured yet.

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

### Windows 11 notebook run

2026-12-20, `pleat-bench --input os --evict none`, candidate 203e78b, baseline
2bd9757.

| Field | Value |
| --- | --- |
| OS | Windows 11 Pro 10.0.26300.10251 |
| CPU and memory | AMD Ryzen 5 5500U, 15.3 GB |
| GPU and driver | AMD Radeon integrated graphics, 31.0.12016.9 |
| Compositor | DWM |
| Display | 1920x1080 at 60 Hz |
| Power profile | Balanced (AC or battery not recorded) |
| Session | active from before the first run until after the last |
| Cache eviction | none: the shell was not elevated, which RAMMap needs |
| Toolchain | rustc 1.100.1 |

The run is not gate evidence because the shell was not elevated. A rerun from
an elevated shell with
`--evict-command "C:\Bench\bin\Sysinternals\RAMMap64.exe -accepteula -Es"` is
needed.

- **Keystroke latency:** p95 48 ms is about three refreshes at 60 Hz. The
  quick in-program runs of increment 4d on the same notebook gave 47.6–48.6
  ms, so the latency persists without the OS input path. A split measurement of 300 in-program keystrokes on the
  notebook (2026-12-20; scratch branch `exp/windows-latency-split` at 2da3ea4,
  which adds paint timestamps and is not merged) shows where it goes:

  | Part | Median | p95 | Max |
  | --- | --- | --- | --- |
  | input to the editor's paint of the frame with the character | 9.1 ms | 16.9 ms | 17.9 ms |
  | that paint to presentation (DXGI frame statistics) | 30.8 ms | 31.6 ms | 46.8 ms |
  | total | 39.6 ms | 47.7 ms | 64.5 ms |

  - **Input to paint:** ranges from 1 to 18 ms, about one 60 Hz refresh. That
    is consistent with drawing paced by the refresh.
  - **Paint to presentation:** almost always about two refreshes (296 of 300
    between 28 and 32 ms). The paint timestamp is taken when the editor paints,
    before GPUI finishes the frame. So this part includes the rest of the
    rendering, the submission, the swap chain and DWM composition. They are not
    separated.
  - **What it means:** this part alone is about 31 ms, nearly twice the 16 ms
    budget, wherever in it the time goes. If it cannot get shorter, the
    Windows budget is out of reach at 60 Hz. The options are:
    - measure the parts inside it, then try a GPUI change, such as a waitable
      swap chain with a lower frame latency, or a direct flip where the
      hardware allows it;
    - make the budget depend on the refresh rate.
- **Idle CPU:** idle CPU varied from 0.0 % to 2.5 % over earlier quick runs.
  The bare GPUI probe of increment 4a also used about 1.2 %. The cause is open.

## Open items for the owner

1. Run the manual checklist on Bazzite, on the reference machine's Windows
   installation and on the notebook.
2. Boot the reference machine into Windows for its numeric run. Rerun the
   notebook from an elevated shell with RAMMap eviction.
3. Record a disposition for each FAIL above: Windows keystroke latency and
   idle CPU. For the latency, the split measurement above shows that the
   time from the editor's paint to presentation is about two refreshes at
   60 Hz.
4. Decide the R-048 clipboard question for Wayland. The smoke suite checks
   paste from another application on a desktop Wayland session, but not on
   headless Weston. Copying out of pleat on Wayland is checked only by hand
   (checklist item 6).
