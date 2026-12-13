# Interface motion

Every animation in the editor goes through `src/motion.rs`. Nothing calls
`ctx.animate_*` directly, and nothing animates without checking
`motion::enabled()` first, so **Settings → Interface → Interface animations**
turns the whole thing off in one place. With it off, every helper returns its
final value immediately and allocates nothing.

## Why a module instead of egui's animation map

egui's `ctx.animate_*` returns the *target* on the very first call, so it cannot
animate a first appearance: a window that has never been drawn pops in at full
opacity. Entrances here are driven from an `Instant` instead
(`motion::progress(elapsed, dur)`), which needs no seeding frame. Exits are
driven by keeping the thing alive for a beat after its owner says it is gone.

## Timings

| Constant | Seconds | Used for |
|---|---|---|
| `HOVER` | 0.13 | hover washes, card lift |
| `PRESS` | 0.10 | press scale |
| `CARD` | 0.20 | card surfaces |
| `PANEL` | 0.26 | panel bodies, Start Page section changes |
| `WINDOW` | 0.30 | window entrances |
| `ENTER` | 0.55 | large surfaces (wizard, bootstrapper) |
| `window_fx::EXIT` | 0.22 | window exits — shorter than the entrance, so leaving feels decisive |
| `list_fx::IN` / `OUT` | 0.20 / 0.16 | search results arriving / leaving |
| `exit_fx::EXIT` | 0.22 | any floating layer that vanished, faded from its own last shapes |
| `layout_fx::TAU` | 0.055 | time constant of a smoothed chrome height (~0.2 s to settle) |
| `panel_fx::IN` / `OUT` | 0.24 / 0.20 | a docked panel arriving / leaving the dock |
| `welcome::PAGE_SECS` | 0.26 | the setup wizard's step cross-fade |
| `splash::INTRO_END` | 2.00 | the startup wordmark (choreography stretched by `TEMPO`) |
| `splash::LEAVE` | 0.78 | the startup wordmark exit: staggered wave peel, backwards sheen, spark release |
| `bootstrapper::LEAVE` | 0.38 | loading screen cross-fading into the wizard |

Easing is `out_cubic` (`motion::ease_out`); `motion::spring` overshoots to about
1.10 for things that should feel physical.

### The viewport rests while only the chrome moves

A UI-only animation (a panel fading in/out, the ribbon height chase, the tab
pill, the account popover's spring, a `window_fx` surface, a `list_fx` row
cascade, the Explorer's filter ramp, a docked-panel open/close toggle's first
reflow frame) drives repaints at the display rate, but the 3D world is not
changing. Re-rendering the whole scene on the GPU for each of those frames is
what used to tank the frame rate on a phone. The animation drivers call
`motion::mark_ui_anim`; `finish_frame` publishes the mark with
`motion::end_ui_anim_frame`; and the viewport (`Game::draw_world`) reuses its last
rendered texture while the mark is set **and** a doc-journal + camera signature
still matches. A moved camera or an edited document always forces a fresh render.
This generalizes the cached-texture trick the dock separator drag already used.
egui's own `Context::animate_bool*` / `animate_value*` stamp their viewport's
pass when they request an in-flight repaint; `ui_anim_now` treats that pass and
the following one as animated and the stamp then expires on its own (the standalone
Player has no editor swap hook). Native scroll bars, collapsing headers, windows
and direct `animate_*` callers therefore cannot silently bypass the contract. A
manual `Instant` driver that requests a repaint without marking still leaves the
viewport rendering the full scene every frame.

There are two related but distinct signals:

- **`ui_anim` means the chrome moves, not the world.** It rests the viewport and
  holds its render-target size, avoiding `ensure_target`'s ~12-texture +
  bind-group reallocation per intermediate size. The image stretches to the
  moving rect and snaps to the real size on the first calm frame.
- **`layout_anim` means panel layout geometry itself is moving.** Only the
  ribbon height chase, a panel toggle's one-frame reflow, dock separator drags
  and live floating-window resize grips set it. When a panel cannot exact-replay
  or rigid-move-replay its snapshot, this
  signal selects a normal one-tessellation draw instead of capturing (which
  would tessellate a second time). A hover, Settings fade or unrelated floating
  spring must **not** select that bypass: after a single reflow, a stationary
  panel captures its new geometry on the next frame and then replays.

Rigid-move replay accepts translation in X and Y when the layout width is
unchanged **and** the widget-tree id, layer, enabled state and focus still match;
a docked ↔ floating transition crosses layers and must recapture. Replay
transforms widget hit rects with the paint and intersects both shape clips and
`interact_rect` with the live clip, so hidden rows are not clickable.

In-app floating windows use this too: during their entrance/collapse spring they
lay out the body once at its **expanded size**, while the visible clip, position
and alpha travel. Intermediate sizes therefore neither re-wrap text, change
`ScrollArea`'s bar reservation nor invalidate the snapshot every frame. A manual
resize disables the held size, lays out at the real width and marks
`layout_anim` so it draws once per frame and recaptures when the grip stops.

## Modules

- **`motion.rs`** — the switch, the easings, and paint helpers. `radial_glow`
  draws a triangle fan with per-vertex alpha rather than stacked translucent
  discs, which band visibly on a phone panel. `gradient` is a two-triangle
  linear falloff. `stagger(i, n, t, spread)` delays item `i` of `n`.
- **`window_fx.rs`** — entrance *and exit* for floating surfaces. `show` wraps
  `egui::Window`; `phase` exposes the same state machine to callers that drive
  their own geometry (the Settings dialog, the Area-based popups). A closed
  window keeps drawing for `EXIT` with `interactable(false)`, so the real
  content fades out instead of a grey ghost of its title bar.
- **`list_fx.rs`** — presence per row for live search. Rows that stop matching
  collapse and fade; new matches grow in, staggered 9 ms apart. The caller
  allocates `height * presence`, so the rows below slide into the gap instead
  of jumping. Leaving rows are capped at 16.
- **`start_fx.rs`** — the Start Page's layout metrics and motion. One scale from
  the viewport's **short side** sizes the chrome, the type and the card grid;
  the column count is whatever fits after the rail, never fewer than two.
- **`exit_fx.rs`** — an exit for *every* floating surface, without touching its
  call site. Once per frame it snapshots the shapes of each visible
  `Order::Foreground` layer, diffs against the previous frame, and keeps painting
  a vanished layer's real shapes for `EXIT` with the opacity falling. Menus,
  `menu_button` popups, ComboBoxes, About, Config Files, the plugin prompts — all
  of them get the same fade-out, and new ones get it for free. A surface that
  animates its own exit calls `exit_fx::handled(layer_id)` so it is not faded
  twice. Docked panels (`Background`), the mobile window manager (`Middle`) and
  tooltips are out of scope.
- **`layout_fx.rs`** — smoothed sizes for chrome measured from its content. A
  `Panel::top` sized by its contents snaps to a new height the moment the
  contents change, which is what made the ribbon jump when switching from Script
  to UI. The panel reports its natural height each frame and is drawn at a value
  that chases it (`motion::chase`), clipped to the panel while it travels.
- **`panel_fx.rs`** — entrance and exit for docked panels and the bodies of
  in-app floating windows, which `exit_fx` deliberately skips. `enter(ui, key)`
  reports an opacity ramp the `TabViewer` applies to the panel's `Ui`; `tick`
  diffs the panels drawn last frame against all live docked + floating keys and
  fades docked panels that left. A
  departing Explorer / Properties / Output dissolves with its **real** last
  paint, borrowed from the snapshot `panel_cache.rs` already keeps — nothing is
  captured per frame for this. Any other panel falls back to three rects of
  chrome. Still docked but not drawn (a background tab) is not a close.
- **`top_cluster.rs`** — not motion, but the same class of bug: the top row's
  right-hand cluster is planned from the points actually left over, so it folds
  into an overflow menu instead of overlapping the ribbon tabs. See below.
- **`ui_bounds.rs`** — not motion, but the reason motion looked broken on a
  phone: `window_rect` is the constrain rect floating surfaces must use, with the
  soft keyboard's strip put back. See below.
- **`splash.rs`** — the startup wordmark drawing itself, from the generated
  outlines in `brand_paths.rs`.

## Measuring animated UI, not a static sheet

The desktop harness's opt-in motion benchmark drives the real Editor with a
stationary world and camera:

```sh
RUSTUDIO_BENCH_STILL=1 RUSTUDIO_GPU_TIMING=1 \
RUSTUDIO_BENCH_UI_MOTION=settings \
  target/debug/rustudio --demo --bench /tmp/settings.json --seconds 6
```

`RUSTUDIO_BENCH_UI_MOTION` accepts `ribbon` (Avatar ↔ UI), `settings` (entrance,
then Graphics ↔ Interface page rises), `panels` (Explorer toggles beside a
docked Output) and `floating` (Android-style floating Explorer collapse/expand
beside Properties). Warm-up builds the real layout and settles fonts before the
six-second window. `RUSTUDIO_BENCH_STILL=1` is essential: the default bench
turns the camera, which legitimately invalidates the scene signature every
frame. Reports include `count: vp_scene_reuse` / `count: vp_scene_render`,
`panel_replay`, `panel_replay_moved`, `panel_capture`, `panel_anim_draw`,
`ui_floating_body`, frame-time quantiles and (when enabled) GPU spans. llvmpipe
wall FPS is noisy and its windowed egui pass is not in the GPU timestamp sum;
compare scene-render ratio and section calls/work alongside FPS, never a static
Ruppy bench alone.

### Measured baseline → fixed

Homogeneous six-second runs on hosted llvmpipe at 1600×1000: baseline
[`4e57686` / run 49131476375](https://github.com/kozzy-km/testing-phases/actions/runs/49131476375)
and fixed
[`17e5ba2` / run 49137382522](https://github.com/kozzy-km/testing-phases/actions/runs/49137382522).
The `still` reference was comparable (12.6051 → 12.2729 ms work, −2.6%):

| Driver | Avg FPS before → after | 1% low FPS | Avg work ms/frame | 3D renders/frame |
|---|---:|---:|---:|---:|
| `still` | 31.39 → 30.81 | 24.33 → 21.41 | 12.6051 → 12.2729 | 1.0000 → 1.0000 |
| `ribbon` | 43.47 → 40.66 | 26.14 → 25.26 | 4.2338 → 4.0641 | 0.2299 → 0.2418 |
| `settings` | **21.21 → 23.83** | **16.65 → 18.82** | **8.0573 → 1.5709** | **0.5625 → 0.0350** |
| `panels` | 38.93 → 39.31 | 26.95 → 28.74 | **6.1790 → 5.4685** | 0.4060 → 0.3924 |
| `floating` | 35.60 → 35.26 | **22.55 → 25.96** | **7.2141 → 6.6685** | 0.4019 → 0.4009 |

The mechanism counters show where the time went:

- **Settings:** `vp_render` fell **6.5338 → 0.3875 ms/frame** and total work fell
  **80.5%**; 96.5% of measured frames now reuse the stationary world instead of
  43.75%. The remaining wall time is dominated by work outside `avg_work_ms`
  (windowed egui/present), which is why −80.5% measured work is +12.4% wall FPS,
  not a 5× FPS claim.
- **Docked toggles:** `panel_anim_draw` fell **1.0940 → 0.0928 calls/frame**
  (−91.5%; 0.2391 → 0.0257 ms), while exact replay rose **1.3162 → 2.3080
  calls/frame**. Total work fell 11.5%. The demo tree is small; a large place
  benefits more from not re-laying-out Explorer.
- **Floating collapse/expand:** `panel_capture` (**0.1916 → 0**) and
  `panel_anim_draw` (**0.2243 → 0**) disappeared, replaced by rigid replay
  (**0 → 0.3538 calls/frame**). `ui_floating_body` fell **0.1298 → 0.0411
  ms/frame** (−68.3%) and the whole floating-window section **0.1989 → 0.1025
  ms/frame**; 1% low improved 15.1%, while average FPS stayed flat on llvmpipe.
- **Ribbon:** this path was already marked. Work fell 4.0% and moved replay fell
  0.2311 → 0.2077 ms/frame, but this single wall-FPS sample went down; do not
  claim a Ribbon FPS win from these runs.

CI gates the structural rates (not llvmpipe FPS): Settings must render the world
on <15% of frames, docked toggles must keep `panel_anim_draw` <0.25 with replay
>1.8 calls/frame, and floating motion must keep capture/anim draws <0.05 while
rigid replay runs.

For visual inspection, `RUSTUDIO_UI_SHOTS=floating` with `--demo --ui-shots DIR`
captures entrance, partial collapse and settled expanded Explorer + Properties
on a virtual 60 Hz clock. The shutter asserts that both tabs really left the dock
and that the spring is in the requested range. In the verified 1265×900 PNGs from
run 49137382522, row positions match between entrance and settled frames and the
collapsing body's paint stays inside its live frame.

## Rules when adding motion

1. **Gate on `motion::enabled()`.** A new animation that ignores the switch is a
   bug, not a feature.
2. **Never rebuild a `Color32` from `r()/g()/b()`.** `Color32` is premultiplied;
   use `motion::fade` or `gamma_multiply`, or the colour shifts as it fades.
3. **Keep hit rects stable.** Animate what is painted, not what is allocated,
   unless the allocation *is* the animation (collapsing rows). A card that lifts
   must not move its own click target.
4. **Do not feed an offset back into stored state.** `window_fx` applies its
   position offset against a remembered base, and drops it while the window is
   being dragged, so the animation can never drift the window away.
5. **Restore `Ui` state.** If a row narrows the clip rect or lowers the opacity,
   put both back before anything else draws (`Painter::restore` in
   `src/properties.rs`).
6. **Tests that flip the switch take `motion::test_support::pin(on)`.** Cargo
   runs tests in parallel threads; without the lock a test that disables motion
   flakes the animation tests running beside it. `pin` holds the lock *and*
   restores the previous value, so every switch-dependent test uses it.
7. **Request your own frames — and mark them.** egui is reactive: an
   `Instant`-driven animation advances only when something else schedules a
   frame. Every time-driven animation calls `ctx.request_repaint()` while it is
   still travelling — and stops asking once it settles, or an idle editor
   repaints forever. Missing this is what made the Settings dialog look like
   "the first tap on Close does nothing, then tapping anywhere makes it
   disappear": the fade had frozen at its first value and only finished when
   the next touch woke the frame loop. But a repaint at display rate is not
   enough by itself: the 3D viewport only stands down when
   `motion::mark_ui_anim` was also called (rule of thumb: every animation that
   calls `request_repaint` in this file also calls `mark_ui_anim`), and when a
   docked panel's open state flips, `panel_requests` in `frame()` calls
   `mark_layout_anim` so only the next frame's actual dock reflow defers panel
   capture. Mark for the driver's **whole** duration, not only the shorter
   `window_fx` opacity ramp (Settings' backdrop and page rise were a regression).
   Native egui animations mark themselves; manual `Instant` / spring drivers
   must do it explicitly. A driver that only repaints re-renders the world every frame of the
   animation — that is the "lag on open/close" bug, seen and fixed too many
   times in the ribbon tabs, the panels, the popovers and the row cascades.
8. **Never size a floating surface against the soft keyboard.** On Android the
   keyboard arrives as a bottom safe-area inset, so `ctx.content_rect()` loses
   that strip. `egui::Window` clamps `Resize::max_size` to its constrain rect and
   `Resize` *persists* `desired_size`; `Area::begin` clamps the same way. A popup
   open when the keyboard appeared was therefore shrunk and stayed shrunk after
   the keyboard left. Constrain to `ui_bounds::window_rect(ctx)` and position
   with `ui_bounds::place`, which prefers the visible rect but falls back to the
   full one when the surface is taller than the gap. `egui::Modal` has the same
   problem through its `Area`, so modals are built with `ui_bounds::modal(ctx, id)`
   rather than `egui::Modal::new(id)`. `Window::max_size` / `max_width` /
   `max_height` are persisted too and must come from the same rect.

## Close is not minimize

The mobile window manager (`src/mobile_windows.rs`) plays two different exits,
because they mean different things:

- **Minimize** folds the title strip towards the rail edge it is heading to
  (`scale_about(strip, 1 - 0.55t, rail_anchor)`). Something is still there.
- **Close** lets go of the whole window: it settles 5 points, shrinks 6% about
  its own centre and fades, with no rail to travel to. Nothing is kept.

The Explorer's search animates like the other search bars, with one difference
forced by virtualisation: `ScrollArea::show_rows` needs a uniform row height, so
a departing row cannot collapse. Instead the rows that stopped matching are drawn
as ghosts at their last position (icon and name, sliding 6 points left as they
fade) while the live rows re-flow underneath, and new matches fade up in place.
The matching set is only walked when the list is rebuilt, never per frame, and
scrolling never produces a ghost.

## Nothing overlaps at any scale

The Studio top row used to reserve a hard-coded 360 points for its right-hand
cluster, while the cluster itself was wider than that and grew with the language
(two of its buttons were text pills). At a narrow width or a high interface
scale the ribbon tabs and the cluster drew over each other.

Now every action is one fixed-size icon, and `top_cluster::fit(budget, n)`
decides how many stay out before anything is positioned. The tabs reserve the
plan's real width and are clipped to their own region. The budget is measured in
**points**, which already carry both the display's DPI and the user's interface
scale, so one arithmetic covers a 3× phone and a 200% desktop.

Folding one action into a menu saves nothing — the menu button costs what the
action did — so the plan either shows everything or folds at least two. The
account and the overflow button never fold. The planning is pure and unit
tested across every budget from 0 to 900 points.

## CI

`.github/workflows/android-apk.yml` runs `motion::`, `splash::`, `window_fx::`,
`list_fx::`, `start_fx::`, `ui_bounds::`, `exit_fx::`, `layout_fx::`,
`panel_fx::`, `top_cluster::` and `welcome::` unit tests on the host. The modules are registered unconditionally in `src/lib.rs` for that
reason, even where only Android instantiates them.
