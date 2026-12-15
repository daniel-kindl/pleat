# GPUI fork: Vulkan-only renderer and presentation timestamps

Design for the two GPUI patches that increment 4d carries (plan, Risks:
"Presentation timestamps" and the GPUI probe decisions). This is a design only.
Creating the fork and opening anything upstream need the owner's OK.

All code references are to the published 0.3.0 crates, which were built from
`zed-industries/gpui` tag `v0.3.0` (commit `531fd5df2f7f`). Paths are relative
to each crate. The facts were read from that source on 2026-12-15. A fact marked
**verify** was not confirmed and has an increment-4d check.

## Goals

- Patch A (timestamps): for each frame that GPUI presents, the app learns when
  the compositor or DWM put it on the screen, as a `std::time::Instant`. The
  benchmark hooks need this for `keystroke latency_ns` and `frame present_ns`
  ([benchmark.md](benchmark.md), spec §5 "Keystroke-to-display").
- Patch B (Vulkan-only): on Linux, pleat can build GPUI's wgpu renderer
  without the GL backend, so EGL and `libgallium` are never loaded (probe: idle
  PSS 75.3 MB → 54.5 MB, with the profile decided in the plan).
- pleat keeps `unsafe_code = "forbid"`. pleat calls no clock or platform API
  of its own, so the patches do every conversion.
- Both patches are small, opt-in and keep the default behavior. Then they can
  be offered upstream unchanged.

Out of scope: macOS, iOS and web, and X11 timestamps (see Patch A, X11).

## Patch B: Vulkan-only renderer on Linux

### Today

- `WgpuContext::instance` (`gpui_renderer_wgpu/src/wgpu_context.rs:490-499`)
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
  (`try_adapter_with_surface`, `wgpu_context.rs:536-600`). Without GL, window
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

Cost: three manifests change.
- `gpui_renderer_wgpu`: add `gles = ["wgpu/gles"]` to `default`. Gate `Backends::GL`
  and the GL-only code paths with `cfg(feature = "gles")`.
- `gpui_platform_linux`: depend on the renderer with `default-features = false`
  and forward `gles`.
- `gpui_platform`: forward `gles` to `gpui_platform_linux`, in its defaults.

pleat then depends on `gpui_platform` with `default-features = false`, plus
the features it needs (`wayland`, `x11`, and `multithreaded` if it is still
needed after 4a). `cargo tree -e features -i wgpu` in CI asserts that `gles`
stays off. Any other crate that enables the default would turn it back on.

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
- The other implementors are X11, headless, test, macOS, iOS, web and the
  Windows `d3d11`-off stub in `gpui_platform_windows/src/graphics.rs`.
- The platform increments its window's present sequence only when the renderer
  really presented.
- `Window` registers the platform callback in `Window::new`. It dispatches to
  the app on the main thread, as `on_request_frame` does
  (`gpui/src/window.rs:2192`).
- `next_present_seq` is `present_seq() + 1`. If the platform returns `None`,
  `next_present_seq` returns 0 and no callback is called.

### How the benchmark uses it

1. The 4d injector stamps `Instant::now()` immediately before it writes the key
   to `/dev/uinput` (Linux) or calls `SendInput` (Windows). This is the
   spec's input-event timestamp, on the same clock as `at`. It includes the
   OS input path and any wait for the UI thread, which a stamp taken when the
   app receives the key would miss.
2. When the app applies the key, it records `(input_instant, next_present_seq)`.
3. The keystroke's latency is `at − input_instant` of the first `Presented`
   frame with `seq ≥` the recorded number. Frame content is cumulative, so a
   `Discarded` frame passes the keystroke to the next presented one.
4. `frame present_ns` uses each `at`, as nanoseconds since a fixed `Instant`
   taken when the program started (the program's monotonic clock).
5. Any `Unavailable` frame in a measured series fails that run. It produces no
   number, as the harness already handles missing events.

### Wayland

Today:
- GPUI binds globals in `Globals::new` (`gpui_platform_linux/src/linux/wayland/client.rs:271-309`).
- In `WaylandWindow::draw` (`wayland/window.rs:2068`), GPUI requests a
  `wl_surface.frame` callback (`:2099-2102`) before calling `renderer.draw` (`:2104`).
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
2. In `draw`, next to the frame callback, request
   `wp_presentation.feedback(surface)` with user data `{window, seq = present_seq + 1}`.
3. If `renderer.draw` returns `false` (no present, `window.rs:2107`), mark that
   feedback stale. Its event then attaches to a later commit of GPUI's own and
   is ignored. On `true`, increment `present_seq`.
4. On `presented`: if `clock_id` is `CLOCK_MONOTONIC`, convert the timestamp to
   `Instant` (`Instant::now() − (clock_gettime(CLOCK_MONOTONIC) − t)`) and report
   `Presented`, with `refresh` from the event. Otherwise report `Unavailable`.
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
  `scripts/display-check.sh` already notes that Weston 9 on ubuntu-22.04 runs a
  surface-only Vulkan check. If that runner cannot present, it checks the event
  file format only and records `Unavailable`.

X11: GPUI uses no Present extension. It paces frames with a timer at the RandR
refresh rate (`x11/client.rs:2058-2096`). The X11 window keeps the default
methods and reports nothing. That is acceptable: the latency gate runs on
Bazzite (Wayland) and Windows only (spec §5).

### Windows

Today:
- GPUI creates a flip-model swap chain (`DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL`)
  with `CreateSwapChainForComposition` on a DirectComposition visual
  (`gpui_renderer_d3d11/src/directx_renderer.rs:1388-1413`).
- `GPUI_DISABLE_DIRECT_COMPOSITION` selects `CreateSwapChainForHwnd`
  (`:1415-1444`).
- `D3D11Renderer::present` calls `Present(0, 0)` (`:312-321`). GPUI paces
  frames with its own vsync thread (`gpui_platform_windows/src/vsync.rs`).
- `IDXGISwapChain::GetFrameStatistics` and `GetLastPresentCount` are reachable
  through `IDXGISwapChain1` with the `windows` features GPUI already enables.

Change:
1. After each successful `Present`, read `GetLastPresentCount` (call it `N`) and
   queue `(seq, N)`.
2. On each vsync tick or request frame, call `GetFrameStatistics`. It reports
   the latest present that reached the screen: `PresentCount` (call it `P`)
   and `SyncQPCTime`.
   - Each queued frame with `N == P` is `Presented` at `SyncQPCTime`.
   - Each queued frame with `N < P` that was not reported is `Discarded`.
   - A `DXGI_ERROR_FRAME_STATISTICS_DISJOINT` result restarts the queue. The
     frames in flight are reported `Unavailable`.
3. Convert QPC ticks to `Instant` from `Instant::now()` and the signed
   difference `SyncQPCTime − QPC_now` divided by the frequency.
   `QueryPerformanceFrequency` is already used in `vsync.rs:15-21`. `Instant`
   uses QPC on Windows.

Facts checked (2026-12-15, the owner's notebook, 60 Hz display, unlocked,
the probe redrawing every frame for 10 s, both swap-chain paths):
- `GetFrameStatistics` works on the DirectComposition swap chain as well as
  the HWND one. The first call returns `DXGI_ERROR_FRAME_STATISTICS_DISJOINT`
  and the next two return all-zero fields; the patch treats both as
  `Unavailable`.
- From then on `PresentCount` advances by one per present and trails
  `GetLastPresentCount` by 2 to 3 presents; successive `SyncQPCTime` values
  are 16.65 ms apart (one missed vblank in each run shows as 33 ms).
- So step 2 maps each present to its own vblank time, reported 2 to 3 frames
  later.
- One HWND-path row had a `SyncQPCTime` 2 ms after the call that read it, so
  the conversion must allow `at` to be later than `Instant::now()` (use
  `checked_add`, not a subtraction that assumes the past).
- With the session locked or the lid closed, every field stays 0, so a locked
  session reports `Unavailable`.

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
  gpui_platform_linux = { git = "https://github.com/daniel-kindl/gpui", rev = "<sha>" }
  gpui_platform_windows = { git = "https://github.com/daniel-kindl/gpui", rev = "<sha>" }
  gpui_renderer_wgpu = { git = "https://github.com/daniel-kindl/gpui", rev = "<sha>" }
  gpui_renderer_d3d11 = { git = "https://github.com/daniel-kindl/gpui", rev = "<sha>" }
  ```

  - Every `gpui*` crate in pleat's graph comes from the same commit.
    `cargo tree -d` must then show one copy of each.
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
  upstream has both (plan, Risks).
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
