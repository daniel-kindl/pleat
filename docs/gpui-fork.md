# GPUI fork: Vulkan-only renderer and presentation timestamps

Design for the two GPUI patches that increment 4d carries (plan, Risks:
"Presentation timestamps" and the GPUI probe decisions). This is a design only.
Creating the fork and opening anything upstream need the owner's OK.

All code references are to the published 0.3.0 crates, which were built from
`zed-industries/gpui` tag `v0.3.0` (commit `531fd5df2f7f`). Paths are relative
to each crate. The facts were read from that source on 2026-12-15. Facts not
yet confirmed are listed under "Verify in 4d".

## Goals

- Patch A (timestamps): for each frame that GPUI presents, the app learns when
  the compositor or DWM put it on the screen, as a `std::time::Instant`. The
  benchmark hooks need this for `keystroke latency_ns` and `frame present_ns`
  ([benchmark.md](benchmark.md), spec §5 "Keystroke-to-display").
- Patch B (Vulkan-only): on Linux, pleat can build GPUI's wgpu renderer
  without the GL backend, so EGL and `libgallium` are never loaded (probe, both
  with `panic = "abort"`: idle PSS 75.3 MB with `opt-level = "s"` and GL, 54.5 MB
  Vulkan-only with `opt-level = "z"`; plan, Risks).
- pleat keeps `unsafe_code = "forbid"`. pleat calls no clock or platform API
  of its own, so the patches do every conversion.
- Both patches are small, opt-in and keep the default behavior. Then they can
  be offered upstream unchanged.

Out of scope: macOS, iOS and web, and X11 timestamps (see Patch A, X11).

## Patch B: Vulkan-only renderer on Linux

### Today

- `WgpuContext::instance` (`gpui_renderer_wgpu/src/wgpu_context.rs:491-500`)
  hardcodes `backends: VULKAN | GL`. It is called on first window creation
  (`wgpu_renderer.rs:325`), after device loss (`wgpu_renderer.rs:2230`) and for
  headless contexts (`wgpu_context.rs:211`).
- The adapter lists at `wgpu_context.rs:215` and `:537` use `Backends::all()`.
  They only filter the instance's backends, so they need no change.
- The renderer enables wgpu's `gles` and `vulkan` features on Linux
  (`gpui_renderer_wgpu/Cargo.toml`, the Linux `wgpu` dependency).
- No configuration reaches the renderer. `gpui_platform::application()`,
  `linux_platform()` and `WindowOptions` carry no renderer option. GPUI never
  calls wgpu's `Backends::from_env`, so `WGPU_BACKEND` has no effect.
- GL is the fallback when no Vulkan adapter passes the surface test
  (`select_adapter_and_device`, `wgpu_context.rs:536-600`, with the surface
  test `try_adapter_with_surface` at `:663`). Without GL, window
  creation fails with an error on a system without Vulkan. R-003 requires
  Vulkan 1.3, so pleat does not need that fallback.

### Options

| Option | Change | pleat can use it? | Effect |
| --- | --- | --- | --- |
| B1. Honor `WGPU_BACKEND` | `.with_env()` on the backend set (1 line) | No. Setting the variable in-process needs `std::env::set_var`, which is `unsafe` in edition 2024. A launcher script is not the product | Runtime only |
| B2. Runtime option | A process-wide setter in `gpui_renderer_wgpu` (for example a `OnceLock<Backends>`), reached through a new builder such as `gpui_platform::application_with_linux_renderer(...)` | Yes | Runtime only: GL code still compiled in |
| B3. Cargo feature `gles` | A default-on `gles` feature in `gpui_renderer_wgpu` gates wgpu's `gles` feature and `Backends::GL`. `gpui_platform_linux` and `gpui_platform` forward it in their defaults | Yes, with `default-features = false` on `gpui_platform` and the needed features listed | GL not compiled: −0.43 MB more |

Probe measurement for B3 (2026-12-15, same probe and profile as the plan):
- Binary: 14.42 MB without wgpu's `gles` feature, 14.85 MB with the runtime-only patch.
- Idle PSS: the same in both (38.4 MB in one sample). Neither build maps
  `libEGL` or `libgallium`.

### Decision proposed: B3, with B1 offered upstream as well

B3 gives the smaller binary, and the choice is fixed at build time, so it
cannot silently regress.

Cost: four manifests change. In the GPUI workspace, `gpui_platform_linux` and
`gpui_platform` inherit `gpui_renderer_wgpu` with `workspace = true`, and a
member cannot turn off default features that the workspace entry keeps on.
- Root `Cargo.toml`: `[workspace.dependencies] gpui_renderer_wgpu` gets
  `default-features = false`.
- `gpui_renderer_wgpu`: remove `"gles"` from the Linux `wgpu` dependency's
  features and add `gles = ["wgpu/gles"]` to `default`. Gate `Backends::GL`
  and the GL-only code paths with `cfg(feature = "gles")`.
- `gpui_platform_linux`: the renderer is optional (enabled by `wayland` or
  `x11`), so it forwards with a weak dependency, `gles = ["gpui_renderer_wgpu?/gles"]`,
  and lists `gles` in `default`. A strong forward would pull the renderer into
  builds without `wayland` and `x11`.
- `gpui_platform`: forwards `gles = ["gpui_platform_linux/gles", "gpui_renderer_wgpu?/gles"]`
  in its defaults; its own optional `gpui_renderer_wgpu` dependency (for
  `test-support` and `bench-support`) inherits `default-features = false` from
  the workspace.

pleat then depends on `gpui_platform` with `default-features = false` and
features `wayland` and `x11` (`multithreaded` only affects the web platform).
CI asserts that `gles` stays off in the shipped graph with
`cargo tree -e features,no-dev -i wgpu --target x86_64-unknown-linux-gnu`.
A dependency that turns on GPUI's defaults would bring it back, and that check
catches it.

B1 is a one-line, independent upstream change, useful to other GPUI users for
debugging. Offer it upstream separately. pleat does not rely on it.

## Patch A: presentation timestamps

### Public API (in `gpui`)

```rust
pub struct FramePresented {
    /// Present sequence number of the window, from `Window::next_present_seq`.
    pub seq: u64,
    pub outcome: PresentOutcome,
}

pub enum PresentOutcome {
    /// On the screen at `at`; `refresh` is the display period when known.
    Presented { at: std::time::Instant, refresh: Option<std::time::Duration> },
    /// Replaced before it reached the screen (for example by Mailbox).
    Discarded,
    /// The platform cannot report this frame: no `wp_presentation`, a
    /// clock that is not monotonic, or failed DXGI statistics.
    Unavailable,
}

impl Window {
    /// Sequence number the next presented frame will get.
    pub fn next_present_seq(&self) -> u64;
    /// Called on the main thread, once for each presented frame, after it reached the screen.
    pub fn on_frame_presented(&mut self, callback: impl FnMut(FramePresented, &mut Window, &mut App) + 'static);
}
```

Platform side (`gpui/src/platform.rs`):
- `PlatformWindow` gets two defaulted methods, so every other implementor still
  compiles unchanged:
  - `on_frame_presented(&self, Box<dyn FnMut(FramePresented)>) {}`
  - `present_seq(&self) -> Option<u64> { None }`
- The other implementors are X11, headless, test, macOS, iOS and web.
- The platform increments its window's present sequence only when the renderer
  really presented.
- `Window` registers the platform callback in `Window::new`. It always
  defers the app callback with a foreground-executor spawn, as
  `on_appearance_changed` does (`gpui/src/window.rs:2483-2504`), never a
  synchronous `handle.update`. A platform may report from inside `draw`
  (for example `Unavailable`), when `App` and `Window` are already borrowed
  (`window.rs:2361-2376`); a synchronous update would panic there.
- `next_present_seq` is `present_seq() + 1`. If the platform returns `None`,
  `next_present_seq` returns 0 and no callback is called.

### How the benchmark uses it

1. The 4d injector runs inside the pleat process, as a benchmark-hook thread,
   so it shares the `Instant` clock with Patch A. It stamps `Instant::now()`
   immediately before it writes the key to `/dev/uinput` (Linux) or calls
   `SendInput` (Windows). This is the spec's input-event timestamp. It includes
   the OS input path and any wait for the UI thread, which a stamp taken when
   the app receives the key would miss. Both OS calls need FFI: 4d either uses a
   safe wrapper crate (a `docs/dependencies.md` row) or records a crate-level
   `unsafe` exception for the hook, as increment 9 will for the native adapter.
   An injector outside the process would instead need raw clock values from
   Patch A, because an `Instant` cannot cross a process boundary.
2. When the app applies the key, it records `(input_instant, next_present_seq)`.
3. The keystroke's latency is `at − input_instant` of the first `Presented`
   frame with `seq ≥` the recorded number. Frame content is cumulative, so a
   `Discarded` frame passes the keystroke to the next presented one.
4. `frame present_ns` uses each `at`, as nanoseconds since a fixed `Instant`
   taken when the program started (the program's monotonic clock).
5. An `Unavailable` frame during a measured series makes the program exit with
   an error and write no further events, so the harness records a failed run
   (an early exit fails every mode). Neither a later frame nor a skipped
   `frame` event may stand in for it. The event format needs no new event; the
   harness records the early exit (it discards the program's stderr today, so
   4d adds capturing the cause if the report should name it).

### Wayland

Today:
- GPUI binds globals in `Globals::new` (`gpui_platform_linux/src/linux/wayland/client.rs:271-321`).
- In `WaylandWindow::draw` (`wayland/window.rs:2068`), GPUI requests a
  `wl_surface.frame` callback (`:2099-2102`, only when none is pending) before
  calling `renderer.draw` (`:2103-2104`).
- wgpu then presents through `vkQueuePresentKHR`. The Vulkan driver's WSI
  attaches and commits the `wl_surface` on the same `wl_display` connection
  (`wgpu-hal/src/vulkan/instance.rs:559-581`), so GPUI's requests go out
  before that commit.
- GPUI ignores the frame-callback time and uses `Instant::now()` on receipt
  (`client.rs:1722-1725`).
- `wp_presentation` is available in `wayland-protocols` 0.32.13
  (`wayland_protocols::wp::presentation_time::client`, not feature-gated).
  GPUI does not bind it.

Change:
1. Bind `wp_presentation` (version 1..=2) as an optional global in `Globals`,
   and store its `clock_id`.
2. In `draw`, just before `renderer.draw`, request
   `wp_presentation.feedback(surface)` with user data `{window, seq = present_seq + 1}`.
   Request it on every draw, outside the `pending_frame_callback` guard, so
   unthrottled presents also get feedback.
3. If `renderer.draw` returns `false` (no present, `window.rs:2107`), mark that
   feedback stale. Its event then attaches to a later commit of GPUI's own and
   is ignored. On `true`, increment `present_seq`.
4. On `presented`: if `clock_id` is `CLOCK_MONOTONIC`, convert the timestamp to
   `Instant` from `Instant::now()` and the signed difference
   `t − clock_gettime(CLOCK_MONOTONIC)` (`checked_add` or `checked_sub`; `t` can
   be in the future, because the protocol lets the compositor include display
   latency). Report `Presented`, with `refresh` from the event, or `None` when
   the event's `refresh` is 0 (unknown). Otherwise report `Unavailable`.
   On `discarded`, report `Discarded`. Without the global, report `Unavailable`.
   `libc` is already a dependency on Linux.
5. Rust's `Instant` uses `CLOCK_MONOTONIC` on Linux. That is documented in std's
   platform notes, but std does not guarantee it as a stable API. A unit test in
   the fork asserts that the conversion round-trips within 1 ms.

Facts checked: KWin on the reference machine (Bazzite 45) advertises
`wp_presentation` version 2 with clock id 1 (`CLOCK_MONOTONIC`), per `wayland-info`.

Verify in 4d:
- With `WAYLAND_DEBUG=1`, the feedback request precedes the commit of the same
  frame for Mesa RADV, for both FIFO and Mailbox. Mesa could commit from another
  thread.
- Headless Weston on the CI images (ubuntu-22.04 Weston 9, ubuntu-24.04,
  Fedora 45) advertises `wp_presentation`. The 4d CI test needs it.
  `scripts/display-check.sh` runs a surface-only Vulkan check there, because
  ubuntu-22.04 has no `vkcube-wayland`; whether the probe presents there is not
  known yet. If it cannot, that runner checks the event file format only, and
  the report records why the latency series is missing.

X11: GPUI uses no Present extension. It paces frames with a timer at the RandR
refresh rate (`x11/client.rs:2058-2096`). The X11 window keeps the default
methods and reports nothing. That is acceptable: the latency gate runs on
Bazzite (Wayland) and Windows only (spec §5).

### Windows

Today:
- GPUI creates a flip-model swap chain (`DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL`)
  with `CreateSwapChainForComposition` on a DirectComposition visual
  (`gpui_renderer_d3d11/src/directx_renderer.rs:1390-1414`).
- `GPUI_DISABLE_DIRECT_COMPOSITION` selects `CreateSwapChainForHwnd`
  (`:1416-1445`).
- `D3D11Renderer::present` calls `Present(0, 0)` (`:312-321`). GPUI paces
  frames with its own vsync thread (`gpui_platform_windows/src/vsync.rs`).
- `IDXGISwapChain::GetFrameStatistics` and `GetLastPresentCount` are reachable
  through `IDXGISwapChain1` with the `windows` features GPUI already enables.

Change:
1. `D3D11Renderer::draw` returns whether `Present` ran and, if it did,
   `GetLastPresentCount` (call it `N`). It does not present while `skip_draws`
   is set after device loss (`directx_renderer.rs:399-411`). The Windows window
   queues `(seq, N)` only for a real present. `unavailable::GraphicsRenderer` in
   `gpui_platform_windows/src/graphics.rs`, the stub for builds without
   `d3d11`, gets the matching methods: the new `draw` result and the statistics
   poll, because `draw_window` is not gated on `d3d11`.
2. Poll `GetFrameStatistics` on the main thread, in `draw_window`
   (`gpui_platform_windows/src/events.rs:1374`), which runs after each vsync
   tick, outside the `App` borrow. The vsync thread itself cannot touch the
   renderer. The call reports the latest present that reached the screen:
   `PresentCount` (call it `P`) and `SyncQPCTime`.
   - Each queued frame with `N == P` is `Presented` at `SyncQPCTime`.
   - Each queued frame with `N < P` that was not reported is `Discarded`.
   - `DXGI_ERROR_FRAME_STATISTICS_DISJOINT`, or all-zero fields, keep the
     queue waiting. After 8 such polls in a row with frames queued, the queued
     frames are reported `Unavailable`. The start of each window shows one
     `DISJOINT` and two all-zero polls, so a measured series starts after a
     warm-up of at least 10 presented frames.
   - When the swap chain is recreated (`handle_device_lost`,
     `directx_renderer.rs:323`), present counts restart, so the queued frames
     are reported `Unavailable`.
3. Convert `SyncQPCTime` to `Instant` from `Instant::now()`, the current
   `QueryPerformanceCounter` value and the signed difference
   `(SyncQPCTime − QPC_now) / frequency`, with `checked_add` or `checked_sub`.
   `QueryPerformanceFrequency` is already used in `vsync.rs:15-21`. `Instant`
   uses QPC on Windows. `refresh` is `None`: the statistics carry no refresh
   period.

Facts checked (2026-12-15, the owner's notebook, 60 Hz display, unlocked,
the probe redrawing every frame for 10 s, both swap-chain paths):
- `GetFrameStatistics` works on the DirectComposition swap chain as well as
  the HWND one. The first call returns `DXGI_ERROR_FRAME_STATISTICS_DISJOINT`
  and the next two return all-zero fields: the warm-up that step 2 waits
  through.
- From then on `PresentCount` advances by one per present and trails
  `GetLastPresentCount` by 2 to 3 presents; successive `SyncQPCTime` values
  are 16.65 ms apart (one missed vblank in each run shows as 33 ms).
- So step 2 maps each present to its own vblank time, reported 2 to 3 frames
  later.
- One HWND-path row had a `SyncQPCTime` 2 ms after the call that read it, so
  the conversion must allow `at` to be later than `Instant::now()` (use
  `checked_add`, not a subtraction that assumes the past).
- With the session locked or the lid closed, every field stays 0, so after
  8 polls the frames are `Unavailable`.

Verify in 4d:
- The spike presented every frame. When presents stop, for example after the
  last keystroke, `PresentCount` must still reach the last `N` on later polls.
  `draw_window` must also keep running while nothing is drawn, or a final
  poll must be scheduled.

The spike shows that no fallback is needed. If a future Windows or driver
breaks the statistics, the frames report `Unavailable` and the run fails; the
benchmark does not switch to the HWND swap chain, which users do not get.

## Fork layout

- Repository: a GitHub fork of `zed-industries/gpui` under the owner's account
  (`daniel-kindl/gpui`). The owner creates it.
- Branch: `pleat/v0.3.0`, from tag `v0.3.0` (`531fd5df2f7f`). It carries one
  commit per patch (A, B), and later one more for B1 if it is not upstream.
  When pleat moves to a newer GPUI, a new branch `pleat/vX.Y.Z` is made from
  that tag, and the patches are rebased onto it there. A pushed branch is never
  rebased.
- pleat pins it by commit, in the root `Cargo.toml`:

  ```toml
  [patch.crates-io]
  gpui = { git = "https://github.com/daniel-kindl/gpui", rev = "<sha>" }
  gpui_platform = { git = "https://github.com/daniel-kindl/gpui", rev = "<sha>" }
  ```

  - Only the crates pleat takes from crates.io directly are patched. Inside
    the fork, `gpui_platform` reaches `gpui_platform_linux`,
    `gpui_platform_windows`, the renderers and the other `gpui_*` crates
    through workspace path dependencies, so they come from the same commit.
    Patching them as well would only produce "patch was not used" warnings.
  - `cargo tree -d` must show one copy of each `gpui*` crate.
  - The crate versions stay `0.3.0`, so the existing `=0.3.0` requirements still match.
- `deny.toml`: `[sources] allow-git = ["https://github.com/daniel-kindl/gpui"]`.
  The plan's decision (a) approved this entry.
- `docs/dependencies.md`: the GPUI rows name the fork, its commit and this file.
- The fork's license files and per-crate licenses stay unchanged
  (Apache-2.0).

## Upstream

`CONTRIBUTING.md` in `zed-industries/gpui` (read 2026-12-15) says:
- Public API changes need a maintainer-confirmed issue or a GitHub discussion first.
- Contributors sign the Zed CLA.
- Agents may write code and pull request text, but the human author must hold
  the conversation with reviewers.

So the owner, not an agent, does each of these:
- Opens a discussion for patch A (new public API) and for B3 (new Cargo feature).
- Signs the CLA.
- Answers the review.

B1 is a small behavior change, so it may go straight to an issue and a pull
request. Agents only prepare the branches and drafts on request.

Removal:
- Drop a patch from the fork when an upstream release has the same capability.
- Remove the fork, its `[patch]` entries and the `allow-git` entry only when
  upstream covers every patch the fork carries, including any later one, such
  as a fix for the Windows idle-CPU failure (plan, Risks).
- If upstream accepts a different API, pleat adapts to it, and the patch is not
  kept.

## Owner actions

1. Create the fork `daniel-kindl/gpui` (before 4d).
2. Upstream: open the discussions, sign the CLA and hold the conversation (any time).

## Size and risk

- Patch A adds a little code per platform. Patch B removes code.
- Risk: the fork misses upstream security and platform fixes until pleat
  moves to a newer GPUI. Renovate does not update a git pin, so each GPUI
  release needs a manual check of its fixes.

## Later patches (increment 5)

Added to branch `pleat-0.3.0` for the Windows notebook findings of the
feasibility gate ([feasibility-report.md](feasibility-report.md)). The fork's
`RELEASE_NOTES.md` lists them.

- **Frames on demand (Windows).** The vsync thread used to repaint every window
  at every vsync, which cost about 1 % of a core at idle. It now repaints a
  window only when the window wants a frame. Windows implements
  `schedule_frame` and `frame_waker`, as macOS does. Pleat PR #30.
- **No DirectComposition by default (Windows).** A DirectComposition swap chain
  reached the screen one vsync later. `GPUI_DISABLE_DIRECT_COMPOSITION=0`
  turns it back on; transparent and blurred window backgrounds need it.
  Pleat PR #30.
- **Draw right after input (Windows).** A window draws as soon as handled
  input asks for a frame, instead of at the next vsync tick. Pleat PR #31.
- **GPUI frame requests.** A frame request that cannot run (another window is
  drawing, or the app is busy) keeps its demand and asks the platform again.
  Tests in `gpui/src/window.rs`. Pleat PRs #30 and #31.

## Later patches (increment 11c3)

- **SVG without the images inside it.** `resvg` comes without its feature
  `raster-images`, so it brings no decoder for JPEG, WebP and GIF, which Pleat
  never uses. An SVG shows no image inside it, and no character that its font
  has only as a bitmap. Without the patch, `pleat.exe` was 6.3 % larger than
  before the panel images, over the 5 % limit. It can go when upstream has a
  feature that turns `raster-images` off. Pleat PR #85. The fork's
  `RELEASE_NOTES.md` lists it.

## Later patches (after increment 15d)

- **No blur protocol of older KDE.** `gpui_platform_linux` comes without
  `wayland-protocols-plasma`: its code is generated from descriptions of protocols
  of which some, among them `org_kde_kwin_blur`, are under LGPL-2.1-or-later (owner
  decision 2026-12-29). Pleat has no blurred window. KDE Plasma from 6.7 on has the
  protocol `ext-background-effect`, which stays. It can go when upstream drops the
  protocol too. The fork's `RELEASE_NOTES.md` lists it.

## Later patches (before the first release)

- **Color glyphs of `COLR` version 1 (Linux).** Fedora and Bazzite have Noto Color
  Emoji in this format only, and Swash 0.2.11, which GPUI draws glyphs with, reads
  only version 0. So each emoji was an empty gap. `gpui_renderer_wgpu` now draws these
  glyphs itself, with `skrifa` and `tiny-skia`; both were dependencies of GPUI
  already. It can go when Swash draws version 1 (`zed-industries/gpui` issue 86). The
  fork's `RELEASE_NOTES.md` lists it. Limits:
  - A character that the font of the text has too, such as U+2764 (heart) or U+26A0
    (warning sign), stays in one color, also with a variation selector for color.
  - What a glyph draws in the color of the text is gray, as with version 0.
  - Gradients are mixed in sRGB with straight alpha. The OpenType specification asks for
    linear light with premultiplied alpha, but Chromium and Pango do it like Pleat
    (measured on 2026-12-30 with the test font), and emoji fonts are made for them.
  - A font is untrusted input, so there is a limit for the work and for the memory of one
    glyph: 65,536 paints and color stops, 2^30 pixels for all of them together, 128 MiB of
    layers and clips, and 4,096 pixels for a side. A glyph above a limit is an empty gap.
    All glyphs of Noto Color Emoji are drawn at 128 pixels. The most complex ones reach a
    limit from about 330 pixels on.
