# Changelog

## Unreleased

### Fixed
- **UI animations could still re-render the stationary 3D world and reflow panel
  text every frame.** egui's own animations (scroll bars, collapsing headers,
  windows and direct `animate_bool` / `animate_value` callers) now publish a
  self-expiring UI-motion pass stamp, including in the standalone Player, which
  has no editor frame-swap hook. Manual backdrop/page drivers in Studio Settings,
  Changelog and Language Picker mark their whole travel rather than only the
  shorter window fade. Dock-panel capture deferral now uses a separate
  `layout_anim` signal (ribbon chase, toggle reflow, separator drag) instead of
  any UI animation, so a hover or unrelated fade no longer keeps old-geometry
  panels redrawing after a single reflow. Android-style floating springs lay
  their body out at its expanded size and animate clip + 2D translation + alpha;
  the panel cache replays that rigid motion with live paint and hit-target
  clipping (and never across dock/floating layers) instead of re-wrapping,
  toggling scroll bars and double-tessellating the body at every spring size.
  Real animated-UI bench loops (`RUSTUDIO_BENCH_UI_MOTION`) cover ribbon,
  Settings, docked toggles and floating collapse/expand in the desktop harness.
- **The colour pickers could not be moved.** Opening a Frame's BackgroundColor
  showed a Select Color dialog pinned to the centre of the screen, covering the
  very part you were trying to preview, with no way to shift it. The dialog now
  drags by its title bar (with a grip and a "Drag to move" hint), remembers where
  you put it while it stays open, and is clamped so the title bar can never leave
  the screen. The BrickColor honeycomb popup is draggable too, by any empty
  background; pressing a colour cell still picks that colour, and dragging it no
  longer dismisses the popup. Both register as direct-drag surfaces so Android
  routes the gesture as a drag instead of a scroll.
- **Interface animations could not be turned on or off.** The Settings row was
  wired to the option but `shown()` had no arm for `ui_animations`, so it fell
  through to a catch-all that always reported `false`. The checkbox therefore
  stayed unticked no matter what the setting was, and clicking it wrote `true`,
  which is the default, so nothing was stored and the row never changed.
  Animations were in fact running the whole time; the row just lied about it.
  `shown()` is now split into an explicit per-option mapping plus an honest
  fallback, and a test asserts every option in `OPTS` has its own arm, so a new
  option cannot silently inherit the fallback again.
- **Switching a ribbon tab made the whole UI stutter.** The tab switch animates
  the ribbon's height with a damped chase, which moves the whole dock a few
  points per frame; egui repaints the whole window on a repaint request, and
  the panel cache could never match (its geometry check is exact), so every
  animation frame re-tessellated Explorer / Properties / Output from scratch —
  the dominant cost of the animation, on top of the (already cached) 3D view.
  Docked panels whose paint is still valid now replay their cached snapshot
  translated by the dock's delta instead, hit-test rects included and clipped
  to the panel's new bounds (`Context::replay_ui_snapshot_offset`, used when
  only a vertical translation keeps the width — the chase and a horizontal
  dock separator drag). Panels with changed content, active scrolling, text
  editing or focus still draw normally, and Properties deliberately keeps its
  own path because it keys off the viewport size. The 3D viewport is unchanged:
  it already rested on its cached texture during chrome motion; the one
  render-target rebuild a height change can still cause happens once,
  debounced to a few calm frames after the chase (H5 in docs/PERF_AUDIT.md).
- The standalone player hard-coded `animation_time = 0.0`, so its widgets snapped
  while the editor's animated. It now follows the same preference.

- **The editor pinned itself at 60 fps while waiting on background work.**
  The repaint gate in `finish_frame` treated every arm the same, so a stuck
  asset download, an image decode that never landed, an asset/draw mismatch,
  a pending light bake or a stale shadow kept requesting a fresh frame every
  refresh — meaning a full 3D re-render per frame for as long as the download
  crawled. Those "waiting" arms (downloads, decodes, bake, shadows) are now
  throttled to ~7 fps, and each prints a one-line note in the Dev Log console
  the first time per app run (`UI finish_frame awake: waiting on …`) so the
  exact arm can be named from a capture. Interactive arms (pointer down, play,
  drags, audio, screenshot/selftest, spinners) are unchanged. See
  docs/PERF_AUDIT.md §H7.

### Added
- **Ruppy can now work as a checked Studio agent.** Its 25 native tools inspect
  Explorer, scripts, references, schemas and Output; create and patch Luau with
  SHA-256 conflict checks; build or update transactional scene hierarchies; edit
  properties, move, clone and delete with revision checks; navigate Studio; ask
  structured questions; run Luau in a disposable offline sandbox; and verify
  changes with bounded Play tests. Place edits ask first by default, Live Team
  Create structural broadcasts require a separate permission, and Ruppy's undo
  never consumes a person's later action. Turns are bound to the open document,
  large tool payloads are compacted without losing patch hashes, and stopping a
  turn cancels both local work and its HTTP stream. The chat, approvals,
  questions, activity states and Settings are localized in all 10 languages;
  see [docs/RUPPY.md](docs/RUPPY.md).
- **The floating panels drag with a spring.** Dragging a floating window (or its
  release) integrates it with an underdamped spring instead of pinning it 1:1 to
  the pointer: the window trails the finger slightly and settles with a hint of
  elastic overshoot, Roblox Studio's drag feel with the elastic finish the
  motion language already uses. Picking a window up ticks a light haptic on
  Android. Every window stays draggable by its title bar; the target is clamped
  so a window can never be parked off-screen.
- **Studio now opens the way Roblox Studio does.** The default layout docks
  **Explorer on the right above Properties** (Toolbox stays on the left), and a
  fresh layout starts with **Output closed** — minimized onto the bottom rail,
  one tap to restore. The layout schema bumped to **v5**: upgrading users'
  docks, homes, popped windows, minimized tray and floating windows are reset
  to the new default (user preferences are kept), same as the v3 → v4 pass.
  Floating windows now default to positions matching Roblox Studio too:
  **Explorer top-right, Properties bottom-right** below it (Explorer used to
  open top-left, against its own documented placement).
- **Output is now a full-width bottom dock, and the old bottom status line is
  gone.** The layout schema bumped to **v4**: saved docks from v2/v3 are reset
  on first launch (user preferences are kept) so Output lands as a
  full-width row at the very bottom, with the RuANIMATOR tools above it.
  Output's header gains a **Team Create live chip** (click it to open the
  sync-details dialog when edits are missing from the server), and a
  minimized-Output rail chip is tinted when anything is not on the server.
  A new **Run row** at the bottom of Output evaluates a Luau line through the
  same edit-VM eval path as the Command Bar (Enter or the Run button, with
  ↑/↓ history; targets the Play server/client while Playing).
- **Script editor comfort pass.** An icon-only top toolbar (Fullscreen,
  portrait/landscape on Android, Find, **Text Wrapping** toggle wired to the
  Script Editor setting, **Symbol Outline**, **Minimap**), a symbol Outline
  panel (230 px, click a row to jump), a click-to-jump Minimap strip at the
  right edge, Tab/Shift+Tab indent/outdent of the selected lines (4 spaces,
  undo-able, caret re-stored), Android portrait/landscape helper bars, and a
  restyled bottom Ln/Col bar. The full-file symbol scan only runs while the
  Outline or Minimap is open.
- **Plush icon set** (`src/plush.rs`): a hand-drawn, candy-style glyph set
  used across the editor chrome, replacing thin line icons at small sizes.

- **New boot screen: Ruppy's welcome.** The pre-launch loading screen was
  redesigned around the new isotype: Ruppy springs in with a spring, breathes
  and bobs lazily, casts a soft ground shadow, blinks every few seconds (the
  lid slides over the isotype's real eye holes), and is orbited by warm rising
  sparkles over a deep gradient with a vignette and slow dust motes. The copy
  is friendly by design: no package counters, no MB totals, no downloader
  internals — just one calm line per phase, a slimmer meter and a rotating
  footer of real app tips (F to frame, Ctrl+S, Explorer search, autosave…).
  Update prompts moved to softer full-width pill buttons. All new strings are
  translated into the nine non-English UI languages. The exit is choreographed
  too: the wordmark peels off in four staggered waves (right to left, the
  reverse of the pen pass), with a backwards accent sheen, sparks released
  from the ink and one dying ring — replacing the old uniform dimmer fade.
  The boot meter was redesigned as a quiet slim line: recessed dark track,
  two-tone gradient fill, a single slow sheen, no glow plug or stripes.
- **Redesigned the Start Page, again — radical this time** (`src/start_page.rs`):
  one header instrument instead of a search row. A time-aware greeting (Good
  morning / afternoon / evening) under a letterspaced accent overline, over a
  quiet accent glow with Ruppy presiding head-only at low alpha, and a mono
  date tucked in the corner. The search field is now a **command bar** docked
  on the hero's bottom edge: it filters the page as you type, and when what
  you paste parses as a place link or ID it turns into an accent **Open**
  pill (Enter works too, and complains only when the input was trying to be
  a place). Ctrl+K focuses it; a mono CTRL K chip teaches the shortcut.
  Above the templates sits **Pick up where you left off**: the last place you
  touched, one tap away (or, on a fresh install, "A blank Baseplate, one tap
  away"). The account footer in the rail is a real profile card — face ringed
  in accent, @handle, presence dot — and the account popover is now a
  **profile sheet**: an identity plate (Ruppy blinks on the sign-in side),
  Copy ID and Roblox profile quick actions, SWITCH ACCOUNT rows, a dashed
  receipt for the sign-in code, and a whispered version line at the bottom.
  Opening a place by ID no longer lives in a sticky bottom toolbar. Cards are
  full-bleed posters (art owns the card, scrim carries a letterspaced tag,
  title and one dim line). All new strings are translated into the nine
  non-English UI languages.
- **Redesigned the Start Page** (`src/start_page.rs`): the launch deck, not a
  stack of bordered rows. The rail now carries a proper lockup (mark +
  letterspaced "Studio for Android" tagline), one loud accent **New Experience**
  action with a plus disc and Ctrl+N chip, the two file actions as one segmented
  card with hairline, letterspaced section overlines, a soft sliding active
  indicator with a bright leading bar, an account card with a presence dot and
  chevron into the account sheet, and capsule filter pills. The canvas opens
  with a greeting (accent overline "Welcome back" / "Welcome to RForge" over
  the display line "What are we making today?") over a whisper of accent light
  pooling at the top; the search field is taller with a new placeholder.
  Templates head the page under a "Create" overline with a display heading;
  template cards show their kind as a letterspaced tag over the title
  ("Gameplay", "Blank", "Themed", "My Template"). Section counts live in
  quiet chips, Recent Files use file-type glyphs in rounded tiles, cards are
  12-px radius throughout, and the Open button / pills are capsules. All new
  strings are translated into the nine non-English UI languages.
- **New isotype.** The brand mark is now the rounded claw isotype the team
  provided, replacing the old one everywhere it appears: the Android launcher
  icon, the native window icon, the in-app mark (tinted to the theme, so the
  loading/bootstrapper screen, the Start Page, the About dialog and every
  menu bar button pick it up), the README, the Linux and macOS packaging icons
  and the scalable SVG. The loading screen now shows the isotype with its
  background removed (the transparent white mark), so it floats over the boot
  glow instead of sitting on a black plate. Wide marks now scale up to fill
  the app icon instead of leaving it half empty.
- **First-launch setup wizard** (`src/welcome.rs`): redesigned from scratch as a
  phone-first introduction that owns the screen, shown once after the
  Bootstrapper finishes downloading assets. Painted in the illustrations' own
  palette — deep indigo ink, one periwinkle accent and Ruppy's light lavender
  speech bubble — with every line of text set in Epilogue (text / medium /
  semibold / bold / extrabold), large thumb-tall targets throughout (a
  full-width primary bar, a quiet circle Back) and four steps with
  **Back** / **Continue**, **Skip setup** at any point and a launch flourish on
  the way out:
  1. **Appearance** — Creator, Studio and Light as live miniature editor
     previews, applied instantly; Dark and Christmas stay in Settings.
  2. **Display** — interface size as a chunky segmented control (Compact /
     Default / Large) with a giant Aa demo, or Automatic from screen density.
  3. **Controls** — one big pointer toggle with sensitivity pills. The rest of
     the pointer options live in Settings, where they always have.
  4. **Account** — two full-width rows: sign in to Roblox, or keep it local.
  Ruppy leads every step — springing in on turns, bobbing lazily, and speaking
  through a docked light bubble whose words land one by one. An entrance ring
  blooms on open, a 3-px periwinkle hairline tracks progress, and step changes
  slide and fade directionally. Finish plays the launch flourish (Ruppy catches
  the rocket, sparks fly, "Let's build!") before the Start Page opens. All new
  strings are translated into the nine non-English UI languages. Reopen it any
  time from **Settings > Interface > Setup wizard > Run setup again**.
- **Full-screen Android boot screen.** The pre-launch update and asset download
  screen no longer floats a small card in the middle of the display: it owns the
  whole viewport, with the RForge crab mark springing in over a slow breathing
  glow, the wordmark under it, and a rotating arc while the amount of work is
  still unknown. The download meter is new: a pill track with a glossy fill,
  flowing diagonal stripes, a shimmer sweep, a glowing leading edge and a live
  percentage. It chases the real progress exponentially instead of snapping, so
  bursty package counters read as one smooth sweep, at a speed that does not
  depend on the device's frame rate.
- **RForge brand art** replaces the old Rustudio logo everywhere. Three marks,
  generated from `assets/brand/*.jpg` by `tools/brand/build_assets.py`: the crab
  isotype (app icon, boot screen, About), the RF monogram (Start Page and the
  Studio menu bar, where the crab is too detailed to read at 18 px) and the
  wordmark (boot screen, README banner). In-app marks are stored white with alpha
  and tinted to the active theme's text colour, so one asset works on both the
  dark and light themes; the native window icon and the installed desktop icons
  use the opaque plate version. The 1.5% alternate splash logo is gone.

### Changed
- **Studio micro-animations are now actually noticeable.** The motion tiers were
  retuned and a spring curve added, and the floating windows use it: they grow
  from 90% and rise 18 px on open with a slight overshoot, collapse and expand
  over a readable beat, and the focused one sits on a shadow that grows with
  focus. Minimizing or closing now plays an exit animation, the title strip
  shrinking towards the rail edge it came from instead of vanishing. Ribbon tools
  lift and squeeze under the finger with an accent bloom, the top-row icon
  buttons wash, lift and tint their glyph, and all three edge rails animate their
  restore chips. Every one of these goes through `src/motion.rs`, so the
  **Interface animations** switch turns the whole layer off; the floating windows
  previously animated even with it disabled.

## Unreleased

### Added
- **Creator theme, now the default.** A near-black neutral canvas with **white
  primary buttons**, grey/semi-black secondary buttons and a single **vivid blue
  hero action** (black text on both white and blue), modeled on Roblox Creator
  Hub's current interface. A new `accent_hero` palette token carries that one
  blue action; every other theme sets it to its own accent, so nothing else
  changed. The previous default **Studio** light theme is still one tap away in
  Settings > Themes, alongside Dark, Light and Christmas.
- **Interface animations, everywhere.** A new `src/motion.rs` layer plus egui's
  own widget interpolation give the whole app (Studio included) smooth hover,
  press, card lift, sliding ribbon tab indicator, and window/modal fade-and-rise.
  Startup gets a fade-in card and a wiping accent bar. They only schedule redraws
  while something is actually moving, so an idle screen costs no extra frames or
  battery, and no threads, timers or retained scene graph are involved. Toggle:
  **Settings > Interface > Interface animations** (or `RUSTUDIO_ANIMATIONS=0`),
  which makes every state change instant and allocation-free.
- **XML themes can now inherit any built-in.** `base=` accepts `creator`,
  `studio`, `dark`, `light` and `christmas` (previously only dark/light).
- `docs/ANDROID-32BIT.md`: feasibility study for 32-bit Android
  (`armeabi-v7a` / `x86`). Research only, nothing implemented.

### Changed
- **Branding cleanup.** The boot screen title said `RUSTUDIO` and the Start Page
  footer, About dialog, Settings version and profiler captures said
  `rustudio <version>`; all now read RForge. Also swept the remaining
  user-visible prose (window titles, macOS menu items, Settings descriptions,
  Output and error messages). Technical identity is untouched: package id, crate
  names, config folder, `RUSTUDIO_*` env vars, logcat tag, Luau chunk-name markers
  and MCP protocol name.
- README rewritten in a plainer, more direct voice, without em dashes, and the
  Contributing section was removed. Credits stays.

## Unreleased — RForge

The project is now **RForge** — a remodeled fork of
Rustudio-Android, focused
on a cleaner, fully multilingual Studio that feels good on a small screen.

### Added
- **Local-file handoff.** Get the current place/model **file** (`.rbxl` /
  `.rbxm`) out of RForge without publishing to Roblox:
  - **Share file…** opens the Android system share sheet (`ACTION_SEND`) via a
    grantable `MediaStore.Downloads` content URI, so the file goes to any app —
    Files, Discord, email, Quick Share, a PC-sync folder, …
  - **Send to PC (QR)** runs a tiny LAN HTTP server that serves the file and
    shows a QR of its URL; a computer on the same Wi-Fi scans it and downloads
    the file straight into desktop Studio. No cloud, no cable. The QR is
    rendered by the vendored Nayuki generator (`src/qrcodegen.rs`, MIT).
  - Both live in the ribbon top row beside **Share**, and in the Start Page
    card `⋯` menu for local templates.
- **Studio light theme (new default).** A clean Roblox-Studio-style look — soft
  white surfaces, near-black text, subtle grey borders and a restrained blue
  accent — easy on the eyes. The previous dark navy/blue theme remains
  selectable as **Dark**, alongside Light and Christmas.

### Changed
- **Rebranded to RForge** across all user-visible surfaces (launcher label,
  ribbon, Settings, Start Page, crash messages, CI workflow and release
  titles). The package ID (`com.rustudioreforge.androidapp`), crate names,
  config folder and `RUSTUDIO_*` environment variables are unchanged so
  in-place updates and side-by-side installs keep working.
- All repository links now point at <https://github.com/kozzy-km/testing-phases>; the
  in-app updater and post-update changelog read RForge's own releases.
- README and docs rewritten in English with an original RForge description and
  goal, crediting the upstream fork.

## v1.1.0 (2026-12-03)

A major **Studio Overhaul, Luau Scripting, Dynamic Themes, RuANIMATOR, 3D Import/Export, Team Create Recovery, Plugin Persistence & 24/7 Discord RPC** release over `v1.0.9r4`, packaged as a single signed **Universal Release APK (`arm64-v8a` + `x86_64`)** (`versionCode 16842771`) for seamless in-place upgrades.

### Highlights & Fixes
- **New Roblox Studio Luau Language & Scripting Updates (Oct–Nov 2026)**:
  - **`if local` / `if const` & `while local` / `while const`**: Enabled Luau's native `LuauExperimentalIfLocalSyntax` and `DebugLuauWhileLocalSyntax` flags in `luau_flags()` for `if local`, `elseif local`, `if const`, `if local ... then ... else ...` expressions, and `while local` / `while const` loops with per-iteration closure capture.
  - **Luau Modularity (`export` Values & Cyclic `require`s)**: Enabled `LuauExportValueSyntax`, `LuauOptimizeExportTable`, and `LuauExportedTypesParticipateInScc` (`export local`, `export const`, `export function`, frozen export tables), and added cyclic `require()` placeholder/freeze support for mutually dependent `export` modules (raising clear cyclic errors if an uninitialized field is accessed early or if a non-`export` module participates in a cycle).
  - **New Roblox Studio APIs**: Added WCAG 2.1 `Color3:GetLuminance()`, `Color3:GetContrastRatio(other)`, and `Color3:GetContrastingColor(...)` methods plus read-only `game.ServerRegion`.
  - **Script Editor & IntelliSense**: Added syntax highlighting, auto-close, and scope-aware type inference (with `T? -> T` optional narrowing) for `const`, `export`, `if local`/`if const`, and `while local`/`while const`; added `require(...)` completion for `export` module members with cycle guards; added `Color3` contrast/luminance and `game.ServerRegion` completions.
- **Plugin Freedom, 3D Model Interaction & Eclipse Animator Compatibility**:
  - **Camera Look / Orbit Unblocked**: Removed the blanket `active_plugin_exclusive_mouse` block on viewport camera look, zoom, and orbit; on Android, 1-finger drags on empty sky or locked background parts (such as `Baseplate`) freely orbit/look around while drags on unlocked rig body parts, 3D `Handles`/`ArcHandles`/`HandleAdornment` gizmos (including Eclipse Animator's `CurrentCamera` Axis gizmos with a 32px touch hit radius), or interactive `CoreGui` controls drive the plugin.
  - **`CoreGui` Passthrough & Touch Delivery**: Switched plugin `CoreGui` hit-testing to `pointer_over_sink()` so full-screen transparent `Active = false` plugin containers (like Eclipse Animator's layout root) no longer swallow 3D clicks or set `gameProcessed = true`; ensured `PluginMouse.Move` / `UserInputService.InputChanged` fire on Android touch frames and `InputEnded` always fires on lift/out-of-bounds release.
- **Fullscreen Plugin Mode**:
  - Added a 1-tap **Plugin Mode** toggle in the **Plugins** ribbon tab and top quick bar that hides all Studio chrome and built-in panels to give the 3D viewport, plugin `CoreGui`, and plugin dock widgets the entire screen (respecting Android display cutouts), with a guaranteed floating **"Exit Plugin Mode"** pill button to restore the full Rustudio GUI.
- **Editor Button & Dropdown Touch Responsiveness**:
  - Fixed long-session touch degradation where dropped Android `TouchPhase::End`/`Cancel` events leaked orphaned touch IDs in `touch_input` / `touch_gestures` and blocked future button taps; stopped `Event::PointerGone` from being swallowed; aligned UI tap slop (`12pt`, `16pt` when popups/dropdowns are open) with Android's `max_click_dist`; stopped floating mobile windows from stealing z-order focus over open dropdown menus and cleared stale `title_press` state.
- **Discord Rich Presence Cold-Start Reliability**:
  - Fixed cold-start cases where Discord status stayed blank until app restart by adding ACK tracking with a 3s post-connect verification retry (instead of waiting 60s), deferring `bootstrapped_tokens` latching until tokens are loaded, and deferring presence pushes while place details are blank.
- **RuANIMATOR — Built-In Eclipse-Inspired Animation Editor (`Avatar` Tab)**:
  - Added a dedicated **RuANIMATOR** button in the **Avatar** ribbon tab alongside Roblox's `Clip Editor` and `Graph Editor`, launching Rustudio's overhauled Eclipse-inspired, touch-friendly animation suite.
  - **Synchronized Multi-Track Dope Sheet & Events**: Pinned time ruler (Frames or Seconds), **Events / Markers** track (create, rename, edit, delete `KeyframeMarker`s), hierarchical R6/R15/Bone rig tree with collapse chevrons, per-joint **Lock (`L`)**, **Mute (`M`)**, and **`+Key` (`◆`)** controls, easing-colored keyframe diamonds, direct **drag-to-retime** with frame snapping, and timeline **Zoom (`-` / `+` / `Fit`)** / pan.
  - **Pro Animator Toolkit & Mobile Controls**: **Copy/Paste Pose**, **L↔R Pose Mirroring** (across R6, R15, Mixamo, and Blender `.L`/`.R` joints), **Copy/Paste/Duplicate/Delete Keyframe**, **Reverse Clip**, inline per-keyframe **Easing Style & Direction** picker, **Loop** / **Ping-Pong** / **Auto-Key** / **Snap** / **FPS (`24`/`30`/`60`)** / **Speed (`0.25x`–`2x`)** transport, 1-tap `Rotate`/`Move` and `Local`/`World` gizmo toggles, touch-friendly **Pose Controls** (`±15°` / `0°` nudges + Reset Joint/All), and an interactive **Graph Editor** (`RX`/`RY`/`RZ`/`PX`/`PY`/`PZ` curves with draggable keyframe points).
- **Eclipse Animator 3D Gizmos, Joint Posing & Keyboard Popup Fixes**:
  - **Edit-Mode Joint Solver**: Added `solve_edit_joints()` in `EditSync` so plugin writes to `Motor6D`/`Weld`/`AnimationConstraint` `C0`, `C1`, and `Transform` immediately pose `Part1` and descendant welded limbs/accessories in the Edit 3D viewport (fixing Eclipse Animator's static gizmo drag where the green Y guide stretched without moving `RIGHT ARM`).
  - **Hidden `TextBox:CaptureFocus()` Keyboard Suppression**: Filtered invisible/1×1/off-screen shortcut-sink `TextBox`es (such as Eclipse Animator's `userInputService` capture box) out of `has_text_focus()` so tapping the timeline or rig no longer pops up the Android soft keyboard, while preserving real visible `TextBox` input and hardware keyboard shortcuts.
  - **Offset `HandleAdornment` Hit Detection**: Updated 3D touch hit-testing and `ConeHandleAdornment` raycast centering (`-Z` cone height offset) for accurate gizmo grabbing.
- **Virtual Mouse in Fullscreen Plugin Mode**:
  - Registered the Virtual Mouse trackpad and `"Mouse"` toggle pill rects in `mobile_window_rects` and `touch.zones.ui`, wrapped the expanded pad in an interactable `Order::Foreground` area, added display-cutout safe insets and top-right Exit pill clearance, and intercepted `"Mouse"` pill taps + hide cooldowns cleanly so Virtual Mouse works reliably under `plugin_exclusive_mouse` in Plugin Mode.
- **3D Model & Skinned Bone Animation Importer Perfection (`fbx_anim.rs`, `import_studio.rs`, `anim_editor.rs`)**:
  - **FBX Skinned Bone Pipeline (`fbx_anim::read_skinned_bones`)**: Routed skinned `Bone` rigs through a dedicated right-handed solver instead of legacy R15 `turn()` conjugation — properly applying `UnitScaleFactor` (`unit / 100.0`), `UpAxis`, `PreRotation`/`RotationOrder`/`PostRotation`, pivots, `Cluster.TransformLink` bind poses, and per-axis static rest fallbacks so imported FBX bone animations no longer twist, flip, or blow up by 100×.
  - **glTF/GLB Skinned Animation Pipeline**: Evaluated full topological world matrices with ancestor/Armature node scale, `skins[*].inverseBindMatrices`, and `scale` tracks, computing exact `Bone.Transform = rest_local⁻¹ * anim_local` while preserving partial-channel rest TRS components. Added `compute_rig_scale_ratio` (median child-bone length ratio) to auto-reconcile translation scale when importing animations onto scaled rigs in the scene.
  - **Bone Playback & Alias Resolution**: Hardened `strip_rig_prefix_key` (`/` separators, `DEF-`/`ORG-`/`MCH-`/`Bip01_`/numeric `mixamorig` prefixes), orthonormalized live `Bone.Transform` writes without mutating `Bone.CFrame`, and synced live `Bone.Transform` edits across multi-`MeshPart` sibling bones.
- **Playtest Lag, Camera/Character Freezes & Stuck-in-Playtest Fixes (`rustudio-physics`, `rustudio-player`, `touch_input.rs`, `app.rs`)**:
  - **Zero-Allocation Avatar Accessory Signature**: Replaced per-frame Rapier `SharedShape` + `touch_hull()` convex-hull rebuilds inside `Physics::humanoid_sig` with cache-only `humanoid_mesh_shape_sig`, eliminating multi-second frame freezes on avatars with complex accessories (such as detailed wings).
  - **Physics Spiral-of-Death Prevention**: Clamped realtime `dt` to `MAX_FRAME_DT`, tapered overloaded Android physics step budgets (`throttle.rs`), and added a 28ms Android wall-clock batch budget in `advance_world` + capped `catch_up_environment` to 4 ticks/frame.
  - **90Hz/120Hz Touch-Move Event Coalescing**: Coalesced consecutive `TouchPhase::Move` / `TouchState::Change` events per finger across `app.rs`, `touch_input.rs`, and `play.rs` while preserving total `(dx, dy)` deltas so camera spinning and walking never trigger Luau callback storms.
  - **Stuck-in-Playtest Stop Button Fix**: Registered the fullscreen Playtest **Stop (`■`)** and **Studio (`□`)** buttons in both `zones.ui` and `zones.direct_drag` with padded release hit-testing so they respond cleanly on a single tap even during stalls, and drained queued game touches immediately in `stop_play`.
- **PowerVR GE8320 / Mali-G52 GPU & Android Launcher Optimization (`rustudio-render`, `lib.rs`, `RustudioActivity.java`)**:
  - **262× Lightgrid Memory Reduction**: Replaced 12.6 MB whole-grid occupancy + 4.2 MB changed-mask per-step allocations with dirty-chunk `DirtyChunkScratch` (~48 KB/dirty chunk) and reusable `changed_voxel` buffers, and tightly packed `set_lightgrid_region` sub-box GPU uploads (~1.6 KB contiguous vs 1–8.4 MB strided) to eliminate PowerVR GLES detiling stalls during character movement.
  - **Zero Steady-State Render Allocations & PowerVR Safety**: Added reusable `FrameScratch` for 19 per-frame render `Vec`s, expanded PowerVR GE8320/Rogue and MediaTek Helio G36/G37/G35/G25/P35/P22 detection, set `1x` anisotropy and skipped SSAO target allocations on PowerVR.
  - **Android Launcher Startup & 90Hz Touch Overhead**: Moved `harvestHistoricalExitReasons()` off the UI thread, cached dark fullscreen window drawables, guarded `dispatchTouchEvent()` hardware pointer-capture release so normal 90Hz finger drags do zero capture queries, and enabled `TRIM_MEMORY_RUNNING_MODERATE` trimming for 4GB RAM devices.
- **Real Implementations Replacing Grayed-Out Settings & Placeholders (`studio_settings.rs`, `explorer.rs`, `studio_actions.rs`, `studio_ribbon.rs`)**:
  - **Studio Settings**: Wired 10 previously grayed-out settings into real backing behavior (`Show plus button on hover in Explorer`, `Auto-Recovery Interval`, `AutoUpdateEnabled`, `Show Diagnostics Bar`, `Tab Width`, `Indent Using Spaces`, `Script Editor Color Preset` Dark/Light/High-Contrast, `DefaultInstancesDir`, `GraphicsMode` with restart tracking, `FrameRateManager`), and hid ~165 unwired Roblox-only schema rows behind an optional `Show all (Luau settings())` toggle.
  - **Explorer Context Menu**: Implemented real `Copy As` (`Copy Name`, `Copy Full Name`, `Copy Luau Path`, `Copy ClassName`), real BSP-tree CSG `Solid Modeling` (`Union`, `Intersect`, `Negate`, `Separate` with `CSGMDL` v5 `MeshData2` & undoable `ChildData2`), and `Hierarchy > Expand All / Collapse All`.
  - **Menus & Ribbon**: Implemented real Luau `Format Document`, `Format Selection`, `Indent`/`Unindent`, `Reload Script`, `Back`/`Fwd` tab cycling, `Texture`/`Decal`/`SurfaceAppearance` insert menu, 15-constraint native dropdown fallback, native `Pivot` centering fallback, `Lock`/`Anchor` tools, `Save as Default Instance`, `Performance Summary`, `Start Studio Tour`, and top-row `Share`.
- **RuANIMATOR Live Playback, Graph Editor & Vector Icons (`src/anim_editor.rs`)**:
  - **Live 3D Rig Posing During Playback & Scrubbing**: Extracted `apply_pose_to_rig()` with fallback topological FK (`Part1.CFrame = Part0.CFrame * C0 * Transform * C1⁻¹`) and immediate `scene.sync()` on playback, scrubbing, Graph Editor drags, and stop — fixing the frozen 3D rig while playing clips in Edit mode.
  - **Smooth Graph Editor Dragging**: Replaced absolute Y-to-degree mapping with relative vertical dragging (`graph_drag_value` / `apply_graph_channel_value`) plus a 6px horizontal retime deadzone and direct `pose_ref` updates so dragging curves smoothly poses limbs live without snapping to `180°`.
  - **Real Tabler Vector Icons & Compact 2-Row Toolbar**: Replaced all broken Unicode glyphs (`▶`, `❚❚`, `■`, `◆`, `⇄`, `●`, `⚑`, etc.) and single-letter `L`/`M` toggles with 40 verified Tabler vector icons via `rustudio_engine::ti::paint`, and condensed the 4-row header into 2 compact Eclipse-style rows.
- **Modern Dark UI Overhaul — Start Page, Studio Chrome & Update Screen (`theme.rs`, `start_page.rs`, `account_destination.rs`, `update.rs`, `studio_ui.rs`, `studio_ribbon.rs`, `app.rs`)**:
  - **Studio Workspace Theme & Chrome**: Applied a deep navy-slate dark palette (`#0F1117` / `#12151E` / `#161A23` / `#181C26`, crisp `#2A303E` borders, `#1D63FF` accent blue), rounded `8px` dock panels and bottom dock pills, rounded active ribbon tabs and `Collaborate` pill, and Rustudio's bundled app icon + `rustudio` lockup in the top menu bar.
  - **Start Page / Home Redesign**: Rebuilt the Start Page with a `#141720` top bar (app icon + Search + Settings + `@username`), `#141720` sidebar (`+ New Experience`, `Open from File...`, `Open Folder...`, `JUMP TO` blue active pills, dynamic version footer), `#11131A` template/experience grid with rounded cards and category pills, and sticky bottom `Open by place ID or URL` bar; harmonized the Save/Publish destination picker modal.
  - **Update Available Screen**: Replaced the small corner toast with a centered full-panel `#0F1117` update hero screen with Rustudio's app icon, version/size card, toggleable inline **Release Notes** drawer, and full-width `Update Now` / `Not Now` buttons.

- **Dynamic Theme Engine, Seasonal Christmas Theme & Custom XML Themes (`theme.rs`, `rustudio_settings.rs`, `file_dialog.rs`, `app.rs`)**:
  - **Built-in Themes**: Added live theme switching across **Dark**, **Light**, and a tasteful winter pine-night **Christmas `[NEW!]`** theme (automatically shown Dec 1 – Jan 1 via `is_christmas_season()`).
  - **Custom XML Theme Import & Full Documentation Export**: Added **Import XML Theme File** (saving user `.xml` themes into `<config_dir>/rustudio/themes/` under a dedicated **Imported** section with live swatch previews, 1-tap apply, and delete) and **Export XML Documentation** (generating a valid, fully commented `rustudio-theme-guide.xml` documenting every UI color token without breaking layouts).
- **Restructured Studio Settings & Full-App Dynamic Theme Sweep (`studio_settings.rs` + 27 UI modules)**:
  - **Dedicated `RUSTUDIO` Sidebar Category**: Split the old monolithic `rustudio` settings tab into a proper muted uppercase **`RUSTUDIO`** sidebar category with 5 focused tabs (**Themes**, **Performance**, **Controls & Input**, **Plugins & Tools**, **General & Sync**).
  - **100% App-Wide Theme Coverage**: Migrated every remaining dialog, popover, dock window, and editor panel (including the `@username` account popover, Start Page, Destination Picker, Update screen, Ribbon, Quick Bar, Collaborate/Team Create, File Sync, Crash Dialog, Live Status, Explorer, Properties, Output, Toolbox, Asset Picker, Terrain Editor, Character Builder, Studio Tool Panels, Mobile Floating Windows, RuANIMATOR, Script Editor, Color/Sequence Editors, Property Sliders, and Viewport Menu) to `studio_ui::theme::current()`.
- **Automatic Multi-Animation Import for 3D Models (`import_studio.rs`, `app.rs`)**:
  - Wired `import_embedded_animations_into()` into **Import 3D** (`import_3d_file`) for both **glTF/GLB** and **FBX** rigs so importing a 3D model automatically imports every embedded animation clip into `AnimSaves` with automatic rig bone-scale reconciliation (verified on `granny_7.glb` importing all 9 embedded animations: `idle`, `Hit`, `Walk`, `arrowHit`, `Look`, `lookBed`, `idle_1`, `pepperHit`, `freezeTrap`).

- **Complete Theme Polish, Themed Joystick & Virtual Mouse, and Christmas Palette (`theme.rs`, `editor_joystick.rs`, `virtual_mouse.rs`, `game_menu.rs`, `app.rs`, `studio_actions.rs`, `file_sync/ui.rs`, `mcp/ui.rs`)**:
  - **Light Theme Contrast Fixes**: Fixed the top-bar `rustudio` title, right-side place title (`Baseplate • - rustudio`), `File Sync` & `MCP` top-bar pills/popovers, Virtual **Mouse** pill/touchpad, and in-game menu overlays so every label and control adapts cleanly to Dark, Light, Christmas, and Custom XML themes.
  - **Themed Viewport Joystick & Polished Christmas `[NEW!]` Theme**: Added `joystick_bg`, `joystick_ring`, `joystick_knob`, and `joystick_accent` tokens to `ThemePalette`, XML theme parsing, and `rustudio-theme-guide.xml`; refined the Christmas palette with deep pine-night surfaces, snow-white text, warm gold & berry-red accents, and festive joystick colors.
- **Reorganized Studio Dock Layout, Zero-FPS-Loss Window Animations & Editor UI Performance (`panels.rs`, `layout_store.rs`, `studio_panels.rs`, `mobile_windows.rs`, `asset_manager/ui.rs`)**:
  - **Organized Default Layout (v3 migration)**: Left dock top tabs **Explorer** + **Toolbox**, left dock bottom places **Output** directly under Explorer, right dock tabs **Properties** + **Asset Manager** + **Terrain Editor**, and bottom dock places **Animation Editor (RuANIMATOR)** under the viewport (with automatic v2→v3 layout migration preserving user preferences).
  - **Smooth 0%-Idle-Overhead Animations & Perf**: Added 145–155ms ease-out cubic transitions for floating windows, modals, popups, and drawer expand/collapse with zero idle repaints; added zero-allocation `dock_fingerprint()` checks, 500ms `Saver::tick()` throttling, cached Insert Object filtering, and themed/zero-clone Asset Manager rendering.
- **RuANIMATOR Touch Scrolling & Compact Mobile Overhaul (`anim_editor.rs`)**:
  - **Fixed Android Vertical & Horizontal Touch Scrolling**: Removed full-lane `direct_drag` / `Sense::click_and_drag()` capture over empty tracks (limiting drag capture strictly to keyframe diamonds, graph points, scrub strip, and splitter), enabled `ScrollSource::ALL` across all scroll areas, and added smooth horizontal touch-swipe panning.
  - **Compact Mobile Landscape Layout**: Condensed the header into 2 single-line scrollable rows (`<= 28px`), narrowed the resizable joint tree column (`130–158px`), compacted track rows to `25px` with generous `14px` touch hitboxes, and made the Pose Inspector a 1-tap collapsible drawer (closed by default on Android).
- **Team Create "Stuck on Downloading" & Broken Experience Recovery (`rustudio-net`, `cloud_ui.rs`, `join_ui.rs`, `live_status.rs`)**:
  - **Bounded Timeouts, Multi-Relay Failover & Responsive Controls**: Added QUIC connect (15s), lane/header (15s), handshake (25s), and receiving stall (12s graceful / 30s hard) timeouts, multi-UDMUX relay failover, exponential-backoff retries, worker panic/disconnect reporting, live packet/instance/elapsed counters, and **Retry** / **Open Local Copy** actions on stalled or failed joins.
  - **Resilient Broken-Experience Recovery**: Replicator and cloud place decoders now gracefully skip/default-recover corrupt properties, chunks, cyclic reparents, orphaned instances, and invalid UTF-8 script sources instead of aborting or hanging, logging a warning summary and letting you enter the place cleanly.
- **Persistent Discord Rich Presence Across App Switches (`discord_rpc.rs`, `crates/rustudio-android/src/lib.rs`)**:
  - Moved Android Discord Gateway heartbeats, session resume, and reconnects onto a dedicated background worker thread independent of UI frame ticks so Rich Presence stays active while switching to other apps (until force-closed), with immediate post-resume liveness probes (`notify_app_resumed_global`) and automatic zombie-socket recovery on return.
- **Fullscreen Post-Update GitHub Changelog Screen (`changelog_screen.rs`, `rustudio_settings.rs`, `app.rs`)**:
  - Added a theme-aware fullscreen **"What's New"** screen that automatically fetches the current version's release notes from GitHub Releases only for users who updated (silently staying hidden on fresh installs or if no matching GitHub Release exists), featuring Markdown rendering (`#`/`##`/`###` headings, **`**bold**`**, `*italic*`, `` `code` ``, links, nested bullets), touch-friendly vertical scroll, and a **Finish** button.

- **First-Time Asset Setup CDN Retry & HTTP Range Resume (`studio_content.rs`, `bootstrapper.rs`)**:
  - Disabled stale keep-alive connection reuse (`Connection: close` + `max_idle_connections_per_host(0)`), lowered Android concurrent zip downloads to 2, extended mobile read timeouts (`20s` connect / `60s` per-chunk read), and added 5-attempt exponential-backoff retry + `Range: bytes=N-` resume (`206` append, `200`/`416` clean restart) with live retry/MB progress so `BuiltInPlugins.zip: Peer disconnected` recovers automatically.
- **glTF/GLB Bone-Child Prop Attachment & `rbxtemp://` Asset Persistence (`export_3d.rs`, `crates/rustudio-core/src/assets.rs`)**:
  - **Attached Rigid Props Under Skinned Bones**: Unskinned meshes parented under a glTF skin joint (such as `BatBloody` under `Bip01 R Hand_046`, plus `Hair`, `Eyes`, `Hat`, etc. in `granny_7.glb`) now synthesize a matching root-to-joint skin chain in bind space so props stay locked to the character's hand during every animation.
  - **Persistent Imported Assets & No More Output Flood**: Persisted `rbxtemp://rustudio/import/...` textures and meshes to disk cache (`cache/import_generated`) so reopening saved places restores imported textures seamlessly, and deduplicated missing-import warnings so shared places never flood Output.
- **Responsive Panel Resizing, Slimmer RuANIMATOR & Fullscreen Plugin Mode Support (`output_panel.rs`, `explorer.rs`, `properties.rs`, `asset_manager/ui.rs`, `mobile_windows.rs`, `panels.rs`, `anim_editor.rs`, `app.rs`)**:
  - Made Output, Explorer, Properties, Asset Manager, and Floating Mobile Windows adapt dynamically to narrow widths (wrapping toolbars, proportional label/value splits, auto-collapsing sidebars, dynamic grid tile widths) so controls never get hidden or clipped when resized.
  - Reduced RuANIMATOR's default bottom-dock footprint to `25%` with tighter vertical chrome (`22–23px` rows, `105–135px` tree column) and wired RuANIMATOR into **Fullscreen Plugin Mode** as a resizable bottom panel with a 1-tap show/hide toggle pill next to **Exit Plugin Mode**.
- **Christmas App Icon (`assets/icons/rustudio-{16..1024}.png`)**:
  - Updated all bundled in-app and Android launcher icons to the Santa-hat Ferris Christmas icon with clean transparent edges.

- **Team Create `0xa9` Compressed Replication Packet Support (`rustudio-net/src/replicator.rs`, `live.rs`)**:
  - Added clean-room `0xa9` (`COMPRESSED`) LZ4/zstd replication packet unwrapping (`unwrap_compressed_packet` / `unwrap_frame`) across all length-prefixed header layouts before `SET_GLOBALS`, `NEW_SCHEMA`, `MARKER`, `TERRAIN`, and `DATA` dispatch so live Team Create sessions no longer stall at ~100 instances waiting on compressed batches or compressed `Tag(13)` / `MARKER` completion frames.
- **App-Wide Mobile Network & Keep-Alive Hardening (`rustudio-account/src/http.rs`, `session.rs`, `api.rs`, `src/update.rs`, `src/changelog_screen.rs`)**:
  - Disabled idle HTTP keep-alive socket pooling on Android (`max_idle_connections_per_host(0)`, `max_idle_connections(0)`) and raised Android connect timeouts to `15s` to eliminate stale-socket `Peer disconnected` errors on mobile networks.
  - Added bounded exponential-backoff retry helpers for transient transport/5xx/429 errors on idempotent requests, and upgraded in-app APK update downloads (`src/update.rs`) with 5-attempt retry + HTTP `Range: bytes=N-` resume.

- **Explorer `.obj`/`.glb` Selection Export & Diffuse Texture Export (`explorer.rs`, `studio_actions.rs`, `file_dialog.rs`, `export_3d.rs`)**:
  - Added **Export Selection as .obj…** and **Export Selection as .glb…** directly inside Explorer's `Save / Export` submenu alongside `Save to File…`, exporting only the selected instances and their descendants instead of forcing `.rbxm`.
  - Added full diffuse texture resolution and export for both `.obj`/`.mtl` (writing sibling `<stem>_tex_<n>.png` files with `map_Kd` material entries) and `.glb` (embedding PNG textures), resolving `MeshPart.TextureID`/`TextureContent`, `SurfaceAppearance.ColorMap`, `SpecialMesh`/`FileMesh.TextureId`, `Decal`/`Texture`, and `rbxtemp://rustudio/import/...` generated assets.
- **Hardened 3D Model Importers — Full Binary & ASCII FBX, OBJ/MTL & glTF/GLB (`crates/rustudio-core/src/fbx.rs`, `mesh.rs`, `import_studio.rs`, `export_3d.rs`)**:
  - **FBX**: Added full support for both 32-bit (< 7500) and 64-bit (>= 7500) binary headers with bounds/overflow guards plus a clean-room **ASCII FBX** parser (BOM, comments, typed arrays, FBX 6.x), `ByControlPoint` mapping, smooth area-weighted normal auto-computation, safe quad/n-gon fan triangulation, NaN/Inf sanitization, corrupt sub-mesh recovery, base64 + raw embedded texture extraction, and Windows-path/case-insensitive external texture lookup.
  - **OBJ/MTL & glTF/GLB**: Hardened OBJ/MTL for UTF-8 BOM, CRLF, backslash line continuations, negative relative indices, quads/n-gons, vertex colors, and non-fatal missing `.mtl` files; hardened glTF/GLB with smooth normal auto-computation, singular normal-matrix guards, NaN/Inf and degenerate triangle filtering, non-indexed primitives, `TRIANGLE_STRIP`/`TRIANGLE_FAN`, case-insensitive `data:` URIs, and `KHR_materials_pbrSpecularGlossiness` fallback.
- **Universal Mesh Colliders Across All 4 `CollisionFidelity` Modes (`crates/rustudio-physics/src/collision.rs`, `physics_mesh.rs`, `physics.rs`)**:
  - Sanitized mesh geometry (`NaN`/`Inf`, `-0.0`, duplicate vertex welding, zero-area/collinear triangle stripping) and added panic-safe convex hull construction with thin/coplanar extrusion so flat planes never drop collisions or bloat into boxes.
  - Hardened all 4 modes (`Box`, `Hull`, `Default` with VHACD + fallback, and `PreciseConvexDecomposition` using exact sanitized `trimesh` for anchored meshes so hollow arches/rooms/tunnels have no invisible walls and high-res VHACD `resolution: 64, max_convex_hulls: 128` for dynamic meshes), added `MeshContent` support, and removed the 500ms `Missing` throttle for `rbxtemp://` imports so newly imported meshes build colliders immediately.

- **Team Create Cold-Start Matchmaker & Join Modal Fixes (`crates/rustudio-net/src/matchmaker.rs`, `src/join_ui.rs`)**:
  - Removed the conflicting synchronous `team-create-preemptive` call and premature 25-second `gameJoinAttemptId` rotation that aborted and restarted cold Roblox Team Create servers mid-boot; preserved a single `gameJoinAttemptId` for 60s (at most one rotation after 60s), extended the matchmaker budget to 120s with a smooth 1.0s→1.5s→2.0s poll cadence, and surfaced server-allocation progress when `jobId` is assigned.
  - Stopped active HTTP 200 matchmaker polls from triggering false `"Nothing from Roblox"` silence warnings, showing a calm cold-start notice after 35s while preserving true network-silence stall detection.
- **Experience, Root-Place, Subplace & Recent Naming Fixes (`crates/rustudio-account/src/cloud.rs`, `src/asset_manager/mod.rs`, `src/asset_manager/glue.rs`, `src/cloud_ui.rs`, `src/start_page.rs`)**:
  - Hardened place metadata updates (`patch_place_metadata`) with creation-lag retries (`403`/`404`/`429`/`5xx`, `[500, 1000, 1500, 2000]` ms backoff), full-config `GET`+`PATCH` fallback on `400`/`500`, and `POST /v1/places/{id}` fallback.
  - Fixed `create_experience` to retry universe metadata PATCHes and also rename the newly created `rootPlaceId` so new experiences and start places no longer remain `"Baseplate"` or `"<user>'s Place: <number>"`.
  - Protected newly created subplaces in `AssetManager` (`pending_edits`) against immediate lagging read-replica refreshes, preferred custom experience names over stale placeholder root-place names in `CloudApi::resolve()` and Start Page `Recent` cards, and synced experience/place renames live across open tabs, `PlaceCache` (`recent.json`), and Start Page lists.

- **Team Create QUIC Relay Port Fix (`crates/rustudio-net/src/transport.rs`)**:
  - Fixed `QuicTarget::all_from_join` to always connect UDMUX QUIC relays on `NetStackPort` instead of the RakNet `UdmuxEndpoints[].Port`, resolving the `"Connecting to the server"` hang across all Team Create places.
- **glTF/GLB Skinned Rig World-Space Rest Pose & Small-Triangle Fix (`src/export_3d.rs`)**:
  - Evaluated skinned glTF/GLB vertices in true glTF world rest space (`world_xform[joint] * inverseBindMatrix`) with exact rigid-body `Bone.CFrame` relative transforms (`parent_rot^T * (pos - parent_pos)`), eliminating 50x scale explosions, rest-pose bone drift, and backface-culled invisible meshes on scaled armatures (such as `granny_7.glb` and Blender/Mixamo/Sketchfab rigs).
  - Lowered the degenerate-triangle area threshold from `1e-14` to `1e-24` so small-scale model geometry is never culled during import.

- **Team Create Download-Stall & Matchmaker Header Hardening (`crates/rustudio-net/src/replicator.rs`, `live.rs`, `matchmaker.rs`, `src/join_ui.rs`)**:
  - Expanded `0xa9` (`COMPRESSED`) packet unwrapping to handle all `[comp][uncomp]` / `[uncomp][comp]` LE/BE/varint/flag+zstd layouts, length-prefixed multi-message inner streams, and concatenated top-level frames following `0x83`'s `0x00` sentinel.
  - Tracked `last_instance_at` on substantive initial-data operations so continuous keepalive pings/presence updates (~16 pkt/s) no longer block `Tag(13)` quiet-period completion or the 10-second post-instance completion fallback, ending the infinite `"Downloading the place"` hang.
  - Added Studio context headers (`Roblox-Place-Id`, `Roblox-Universe-Id`) to `Matchmaker`, accepted populated `joinScript`/`joinScriptUrl` payloads regardless of status, surfaced `statusData`/`authenticationTicket`/non-zero `jobId` details, and upgraded `new_attempt_id()` to OS-CSPRNG RFC 4122 v4 UUIDs.
- **glTF/GLB Skinned Body Deformation & Permuted Non-Uniform Scale Fix (`src/export_3d.rs`, `app.rs`, `import_studio.rs`, `crates/rustudio-render/src/scene.rs`)**:
  - Detected and corrected baked permuted non-uniform scales between `inverseBindMatrices` and `POSITION` vertices (e.g. `granny_7.glb`'s `(1, 2, 0)` axis-scale permutation where the skinned torso was squished down below her head/hat) and stripped improper `det < 0` reflections in `mat4_to_rot_pos` so all `Bone` rotations stay proper `SO(3)`.
  - Hardened `MeshPart`/`Bone` CFrame scale/clamping alignment on 3D import and ensured `Scene::apply` rebuilds `MeshPart`s that newly gain `Bone` dependencies, with GPU/scene tests verifying 68-bone `v4` palettes and isolated per-`MeshPart` bone hierarchies.
- **Complete Cloud Naming, Validation & Start Page Sync (`crates/rustudio-account/src/cloud.rs`, `src/start_page.rs`, `src/cloud_ui.rs`)**:
  - Trimmed and validated place/experience names before `PATCH`/`POST`, guarded `POST /v1/places` fallback scope, and added `develop/v2/places/{id}` fallback in `CloudApi::resolve()` when `multiget-place-details` returns a placeholder name.
  - Synced Start Page `Refresh` / `Msg::Page` experience names back into `PlaceCache` (`recent.json` & `origin.json`) and synced `Game Settings` / `Publish` renames live across window titles, `open_places` tabs, `AssetManager`, and Start Page `My Experiences` / `Recent`.

- **Universal 3D Format Upgrades — `EXT_meshopt_compression`, `KHR_mesh_quantization`, `.stl` & `.ply` (`src/export_3d.rs`, `src/file_dialog.rs`, `src/app.rs`, `src/import_studio.rs`, `crates/rustudio-core/src/fbx.rs`)**:
  - **Pure-Rust `EXT_meshopt_compression` & `KHR_mesh_quantization` Decoding**: Implemented a clean-room MIT-spec `EXT_meshopt_compression` / `KHR_meshopt_compression` decoder (`ATTRIBUTES` v0/v1, `TRIANGLES`, `INDICES`, plus `OCTAHEDRAL`, `QUATERNION`, `EXPONENTIAL`, and `COLOR` filters) so `gltfpack`-compressed `.glb`/`.gltf` models import cleanly, added full `KHR_mesh_quantization` (`i8`/`u8`/`i16`/`u16`/`u32`/`f32`, normalized & unnormalized), and added `KHR_materials_unlit` & `KHR_materials_pbrSpecularGlossiness` hardening.
  - **Native `.stl` & `.ply` Importers**: Added pure-Rust Binary & ASCII `.stl` and ASCII / Binary LE & BE `.ply` importers (with quad/n-gon fan triangulation, vertex color preservation, automatic smooth/flat normal generation, NaN/Inf filtering, `.zip` bundle support, and magic-byte detection for extensionless Android SAF files) wired directly into Import 3D and file filters.
  - **FBX Adversarial Hardening**: Added full `GlobalSettings` orthonormal axis-system remapping (`CoordAxis`, `UpAxis`, `FrontAxis` + signs with determinant-based winding flip), boolean `RotationActive` support, `Cluster.Transform` + `TransformLink` inverse bind alignment, legacy FBX 6.x ASCII subtype recognition, escaped backslash string parsing, and iterative malformed-ASCII recovery.
- **Full-Stack Adversarial Audit — Team Create, Tiny-Scale Mesh Colliders & Explorer Export (`rustudio-net`, `rustudio-physics`, `rustudio-account`, `src/join_ui.rs`, `src/explorer.rs`, `src/cloud_ui.rs`)**:
  - **Team Create Security & Stability**: Hardened `Matchmaker` against non-object `joinScript` values and added cancel checks around HTTP calls; rejected zero `NetStackPort` / normalized IPv4-mapped IPv6 relays and aligned `DialPlan::from_join` to `NetStackPort`; added 64 MiB streaming zstd & cumulative frame decompression caps, checked arithmetic, and iterative `decode_frame` dispatch to prevent OOM/stack overflows on malformed packets; guarded `LiveEdit::Event` in `EditGate` and fixed `JoinProgress` so unchanged counters no longer freeze `"last data 0.0s ago"`.
  - **Tiny-Scale Mesh Colliders & `MeshContent`**: Replaced fixed-epsilon triangle culling with scale-invariant `is_nondegenerate_tri`, bypassed persistent disk caching for `rbxtemp://` URIs, guarded non-finite scales and empty hulls, prioritized `MeshContent` over `MeshId`, and fixed `mesh_pending` polling & cleanup.
  - **Explorer Export Gating & Cloud Rename Sync**: Gated Explorer `Export Selection as .obj…` / `.glb…` via `selection_has_parts`, added `"Place {id}"` fallback in `CloudApi::resolve()`, and synced `UniverseConfigSaved` / `Action::PlaceRenamed` live across `doc.title`, `CloudUi`, and `AssetManager`.

- **Major Studio, Skinned-Model & Animation Editor Performance Overhaul (`rustudio-render`, `anim_editor.rs`, `viewport.rs`, `properties.rs`, `explorer.rs`, `app.rs`, `panels.rs`, `mobile_windows.rs`, `rustudio-physics`)**:
  - **13× Fewer `Bone` Instances on Multi-Mesh Skinned Imports**: Deduplicated shared skeletons per parent `Model` in `import_3d_file` (attaching sibling `MeshPart`s to the canonical bone root via `RigWeld` `WeldConstraint`s instead of duplicating ~68 `Bone`s under every `MeshPart`).
  - **Animation Editor (RuANIMATOR) Freeze Eliminated**: Deduplicated sibling-`MeshPart` bone tracks (syncing transforms across all siblings), replaced O(rows × keyframes × poses) string-allocating lookups with precomputed O(1) indices, virtualized the Dope Sheet via `show_rows`, cached rig/clip/joint/keyframe/tree lookups by revision, and restricted rest-pose snapshotting to `BasePart`s instead of 30k+ `Pose`/`Bone` nodes.
  - **Mali-G52 Skinned Rendering & Selection Outline Speedup**: Added a `scratch_skinned` fast path in `Scene::apply` (skipping `ScenePart`/`owners` rebuilds on `Bone.Transform` updates), cached CPU `posed_triangles` with position-only `deform_positions`, switched `HighlightPass` to a single sampled mask pass with `StoreOp::Discard` and read-only depth, and skipped idle shadow-cascade invalidations.
  - **Viewport, Properties, Explorer & Main-Loop Cleanup**: Filtered `sync_hover_refs` to scene parts, cached `Model.WorldPivot`, rig skeleton overlays, and `Panels::remember_windows` layout fingerprints, and eliminated per-frame Discord settings locks, `MobileWindowManager` string allocations, and `Physics` `SHAPES` cache key allocations.
- **Exact glTF 2.0 Sub-Mesh & Face Alignment Math Fix (`src/export_3d.rs`, `src/import_studio.rs`)**:
  - Upgraded `detect_permuted_ibm_scale_fix` with an exact scene-graph pivot pass (matching non-joint-descendant nodes carrying the permuted scale + signed axis-permutation rotation) and a fair 2-cycle-preferred fallback, eliminating axis-swap/centroid drift so rigid face/head accessories (such as eyes and teeth) align cleanly with skinned heads in both rest pose and animations.
- **Team Create Live Diagnostic Log ("Open Log" / "Copy Log") & Silent Hang Fixes (`crates/rustudio-net`, `src/join_ui.rs`, `src/cloud_ui.rs`)**:
  - Added a 400-line redacted, timestamped diagnostic log (`DiagLog`) streaming live phase events (resolve, matchmaker polls, relay failover, QUIC connect/handshake, schema/globals, `0xa9` decompression, packet/instance milestones, and stall diagnostics) into the Team Create Join Modal with **Open Log / Hide Log** and **Copy Log** buttons available in every state.
  - Fixed live `ChangeProperty`/`ChangeAttribute` updates resetting `last_instance_at` and blocking download completion, added a 5 s `Tag(13)` settle cap and 15 s `joinScriptUrl` timeout, replaced `open_cancelled` with a monotonic `open_gen` token so stale workers never swallow retries, and cleared orphaned Join Modals on document switch.

- **Crash-Safe Plugin Persistence, Dynamic Plugin Loading & Toolbox Reinstall/Repair (`src/plugin_store/*`, `src/plugin_host/*`, `src/toolbox/*`)**:
  - **Atomic Writes & Sudden-Shutdown Recovery (`plugin_store`, `plugin_host/settings.rs`, `widgets_ui.rs`)**: Switched `Plugin.rbxm`, `PluginMetadata.json` (plus `.bak` backup), `Permissions`, plugin `settings.json`, and `DockWidgetPluginGui` layout persistence to atomic temp-file + `sync_all()` + `rename()` writes; added startup disk repair (`repair_disk_state`) that purges 0-byte/truncated `.rbxm` files, recovers valid orphaned `.rbxm` files if the manifest is lost, recovers gracefully from corrupt `settings.json` with Output warnings, and auto-re-downloads missing enabled cloud plugins on startup/sync.
  - **Dynamic Plugin Lifecycle & Mobile Ribbon Scrolling (`plugin_host/*`)**: Fixed `on_place_opened`, `tick`, `Msg::Synced`, and `PluginHost::load`/`unload` so installed, reinstalled, enabled, and `task.spawn`/`task.defer`-registering plugins load and clean up dynamically without restarting Studio; added touch-drag horizontal scrolling + `»` overflow menu and failed-plugin warning cells with 1-tap **Reload** in the **Plugins** ribbon; implemented real `StudioService:IsPluginInstalled(assetId)`.
  - **Toolbox `"Installed"` Lockout Fix & Manage Plugins Repair (`toolbox/ui.rs`, `toolbox/glue.rs`, `plugin_store/ui.rs`)**: Checked actual on-disk `.rbxm` integrity, enabled state, and `PluginHost` load state so Toolbox dynamically shows **Reinstall** (when missing/0-byte), **Enable** (when disabled), or **Reload** (when unloaded) instead of locking the button on disabled `"Installed"`, and added **Reinstall Plugin** / **Reload Plugin** actions in both Toolbox `•••` menus and Manage Plugins cards.

- **Team Create Project Recovery from Local Copy (`src/join_ui.rs`, `src/cloud_ui.rs`)**:
  - Added a **Recover Project…** button right in the Team Create Join Modal (whenever Team Create stalls or fails) plus a dismissible **Local Copy Recovery** banner and Save-modal recovery trigger whenever a local copy of a Team Create place is open.
  - Added a theme-aware **Project Recovery** modal with 4 one-tap recovery actions: **Disable Team Create & Save Back to Roblox** (turns off the wedged Team Create session and saves the local copy directly back to the original place), **Reset Team Create (Off → On) & Rejoin**, **Publish as New Experience**, and **Save Local Backup (`.rbxl`)**.
- **Side-Edge Collapsible Icon Rails, Window Tab Icons & Dock Splitter Clamping (`src/panels.rs`, `src/app.rs`, `src/mobile_windows.rs`, `src/layout_store.rs`)**:
  - Added distinct Tabler vector icons (`ti::paint`) to every editor window tab header (`Explorer`, `Toolbox`, `Properties`, `Asset Manager`, `Terrain Editor`, `Output`, `Animation Editor`, `Script`, `File Sync`, `MCP`, `Character Builder`, `Find/Replace`, plugins).
  - Removed the old bulky bottom minimize bar and replaced it with structured, engine-style collapsible edge rails: a **Left Edge Icon Rail** (`34px`) for minimized left-side panels, a **Right Edge Icon Rail** (`34px`) for minimized right-side panels, and a compact **Bottom-Left Corner Tab Strip** (`24px`) for minimized bottom panels (`Output`, `Animation Editor`), all respecting Android cutouts, Fullscreen Plugin Mode, and touch-zone blocking.
  - Clamped left/right dock splitters (`>= 175px` / `15%` min, `<= 42%` max per side, guaranteeing `>= 28%` viewport width) and bottom splitters (`14%`–`50%` height) so side panels can never squish content or crush the 3D viewport.
- **100% App-Wide Dynamic Theme Engine Finalization (`src/theme.rs`, `crates/rustudio-engine/src/theme.rs` + 31 UI & Android modules)**:
  - Synchronized every `egui::Visuals` field (`dark_mode`, `window_fill`, `panel_fill`, `extreme_bg_color`, `faint_bg_color`, `code_bg_color`, `selection`, `hyperlink_color`, `warn_fg_color`, `error_fg_color`, all 5 `widgets.*` states) and `rustudio_engine::theme::EnginePalette` live from `studio_ui::theme::current()`.
  - Swept all remaining hardcoded colors and static `theme::` constants across Android Storage/TextBar/Bootstrapper screens, Manage Plugins, Plugins Ribbon, Shortcuts, Join Modal, Asset Manager, File Sync, Toolbox, Properties, Animation Editor, Script Editor, IntelliSense, Terrain Editor, Color/Sequence Editors, Studio/Graphics Settings, Perf Overlay, Play HUD, Emote Wheel, Start Page, Changelog, and Viewport UI chrome so Dark, Light, Christmas, and Custom XML themes apply uniformly everywhere.
- **Default Android Editor UI Scale (60–70%) (`src/android/mod.rs`, `src/graphics_settings.rs`)**:
  - Tuned Android's automatic editor UI density so landscape phones default to a crisp **60–70%** workspace scale (`ZOOM_RANGE = 0.60..=0.70`, `FIT_POINTS = 1350.0`), giving significantly more 3D viewport and panel breathing room out of the box without false comfortable-scale warnings.
- **Exact Minimize-to-Restore Window Position Preservation (`src/panels.rs`, `src/app.rs`, `src/mobile_windows.rs`)**:
  - Fixed minimizing and restoring docked or floating panels from the Left, Right, and Bottom-Left collapse rails so every window returns to its exact prior side, parent split, split fraction, tab order, and floating `(pos, size)` — preserving open `Script`/`Subplace` tabs, mid-minimize splitter resizes, and edge-aligned floating windows.
- **Compact Android-Friendly Project Recovery Modal (`src/cloud_ui.rs`)**:
  - Redesigned the **Project Recovery** dialog into a compact, screen-clamped modal (`320–540pt` wide × `210–360pt` max height) with a single-line header/metadata bar, responsive **2×2 action card grid** inside a touch-scrollable container, and compact status footer so it fits cleanly on Android landscape screens without overflowing.
- **24/7 Background Discord SDK & Android Foreground Service Hardening (`src/discord_rpc.rs`, `crates/rustudio-android/src/lib.rs`, `DiscordPresenceService.java`, `RustudioActivity.java`, `manifest.yaml`)**:
  - Added a crash-safe `START_STICKY` Android Foreground Service (`DiscordPresenceService`, `dataSync`, silent low-importance notification channel) and guarded `ConnectivityManager.NetworkCallback` so Android does not freeze or kill the Rust Discord Gateway worker when switching apps, locking the screen, or toggling Wi-Fi ↔ cellular.
  - Hardened the Rust Gateway worker with proactive OAuth2 token refresh (10-minute pre-expiry margin + immediate `4004`/auth-error forced refresh), a 12-second steady-background zombie-socket / heartbeat-ACK watchdog, 55-second presence keepalive re-pushes, and clean service start/stop lifecycle hooks.

## v1.0.9-r4 (2026-12-01)

A comprehensive **Properties Panel & Roblox Studio Parity** update over `v1.0.9r3`, fixing `Model.Scale`, `PivotOffset`, `WorldPivot`, `Origin`, Android property sliders, `Attachment`/`Bone` world properties, and compound property editors — packaged as a single signed **Universal Release APK (`arm64-v8a` + `x86_64`)** (`versionCode 16842769`) for seamless in-place upgrades.

### Highlights & Fixes
- **Model Scale & Pivot (`PivotOffset`, `WorldPivot`, `Origin`) Fixes**:
  - **`Model.Scale` Fixed**: Unset `Model.Scale` now defaults to `1.0` (instead of blank/`0`), and editing `Scale` in Properties now performs full Roblox Studio `Model:ScaleTo` scaling in a single atomic undo step — scaling descendant `BasePart` sizes and pivot-relative positions, `PivotOffset`, `Attachment`/`Bone` positions, `Motor6D`/`Weld`/`JointInstance` `C0`/`C1` offsets, `SpecialMesh`/`DataModelMesh` scales and offsets, nested `Model` scales and pivots, constraint lengths/thicknesses, `Humanoid.HipHeight`, `Beam` widths, and `Light.Range`.
  - **`WorldPivot` & `Origin` Precedence**: Unified `Model` `WorldPivot` and `Origin` reads with Roblox Studio's exact precedence (`PrimaryPart.CFrame * PrimaryPart.PivotOffset` -> `WorldPivotData` -> descendant bounding-box center). Editing `WorldPivot` on a `Model` with a `PrimaryPart` now updates `PrimaryPart.PivotOffset` so the viewport pivot moves immediately; editing `Model.Origin` now moves all descendant `BasePart`s (including models outside `Workspace`) with orthonormalized transforms.
  - **`BasePart.PivotOffset` Viewport Gizmo**: Editing `BasePart.PivotOffset` in Properties now immediately moves the viewport gizmo and pivot dot (`gizmo_frame`), and mixed `BasePart` + `Model` multi-selections keep `Origin` visible and editable without double-translating nested parts.
  - **Expandable `Position` & `Orientation` Axes**: Fixed non-functional expand arrows on `CFrame`, `Origin`, `PivotOffset`, `WorldPivot`, and generic `CFrame` rows — clicking now expands `Position` and `Orientation` into editable `X`, `Y`, `Z` rows with per-axis multi-select editing and Properties filter support for `"Position"` and `"Orientation"`.
- **Roblox Studio Properties Parity & Android Sliders**:
  - **Android Property Sliders Restored**: Replaced permanent empty `OnceLock` latching in `member_meta()` and `prop_slider::ranges()` with non-latching retry and added a built-in 39-property Roblox Studio slider fallback table (`Transparency`, `Reflectance`, `Brightness`, `ClockTime`, `ShadowSoftness`, `Volume`, `FieldOfView`, `WalkSpeed`, `JumpPower`, `WaterTransparency`, `GrassLength`, etc.) so sliders always work on Android.
  - **Layout & Read-Only Parity**: Preserved `Tool.Grip` under `Transform`, excluded `Workspace` and `Terrain` from bogus inherited `Transform`/`Pivot` rows, unhid `Model.ModelStreamingMode`, restored composite `Transform`/`Pivot` rows in reflection fallback mode, and enforced `api-dump.json` `Security.Write` read-only flags (e.g., `PartOperation.TriangleCount` read-only while keeping `MeshPart.MeshId`/`MeshContent` and `HttpService.HttpEnabled` editable).
  - **Computed & Derived Properties**: Added live computed reads for `Attachment`/`Bone` (`WorldCFrame`, `WorldAxis`, `WorldSecondaryAxis`, `Axis`, `SecondaryAxis`, `WorldPosition`, `WorldOrientation`, `Bone.TransformedWorldCFrame`) with `Attachment.CFrame` back-solve on edit, plus `BasePart.CenterOfMass`, `Camera.ViewportSize`, `Workspace.Terrain`, real `Variant::Faces` checkboxes for `BasePart.ResizeableFaces`, and expandable read-only `BasePart.CurrentPhysicalProperties` material values.
- **Property Editors, Sync, Attributes & Multi-Select Polish**:
  - Synced `BasePart.BrickColor` and `BasePart.Color` (`Color3uint8`) in both directions, clamped `BasePart.Size` to `[0.001, 2048.0]` and `UIScale.Scale >= 0.0`, added `AcousticAbsorption` (6th field) to `CustomPhysicalProperties`, fixed `Int64` large asset ID parsing precision, and added missing `api-dump.json` type fallbacks (`CFrame`, `OptionalCFrame`, `Faces`, `Axes`, `Vector*int16`, `PhysicalProperties`, `Ray`, `Region3int16`).
  - Added expandable sub-rows for `NumberRange` (`Min`, `Max`), `Rect` (`Min`, `Max`), and `Vector2int16`/`Vector3int16` (`X`, `Y`, `Z`); gated sub-row edits to the value column; fixed upper-row clicks discarding active lower-row edits; preserved unset DOM state on slider/modal Cancel and Undo.
  - Added `NumberRange`, `Rect`, `Font`, and `CFrame` to Attributes (`AttrKind`), placed `Attributes` above `Tags` (matching Studio), made `Tags` collapsible, filtered both `Attributes` and `Tags` by the search box, and added Android IME cursor reveal when adding attributes.

## v1.0.9-r3 (2026-12-01)

A focused hotfix release over `v1.0.9r2` fixing Toolbox/Asset Manager imports, invisible R6 rig rendering, and Playtest fullscreen movement, packaged as a single signed **Universal Release APK (`arm64-v8a` + `x86_64`)** (`versionCode 16842768`) for seamless in-place upgrades.

### Highlights & Fixes
- **Animation Editor & 3D/Toolbox Animation Import Overhaul**:
  - Added full skinned `Bone` rig support (`Bone.Transform` discovery, live preview, keyframing, and reset) in Animation Editor so imported glTF/GLB and FBX skinned characters (such as Granny GLB / Mixamo / Blender rigs) load all joints and play cleanly.
  - Fixed Animation Editor timeline fitting and loop bounds (`sync_timeline_to_clip`) so shorter clips (e.g., 0.6s R6 walk/run cycles) no longer stall at 2.0s; expanded clip discovery to `ReplicatedStorage` and `ServerStorage`, added v2 `RotationCurve` decoding, NaN/degenerate transform guards, Mixamo/Blender bone-name fallback matching, and automatic clip selection on Toolbox Rig+Animation bundles.
  - Fixed glTF/GLB animation import (`parse_gltf_animations`) to import all clips, compute exact rest-pose deltas (`rest_local.inverse() * anim_local`), interpolate multi-channel timestamp unions across `STEP`/`LINEAR`/`CUBICSPLINE`, decode quantized integer accessors and `matrix` rest transforms, and preserve raw bone names on custom skinned rigs (plus FBX custom-rig fallback and bounds clamping).
- **Terrain & Terrain Editor Optimization (Round 2, Zero Feature Loss)**:
  - **CPU & Edit Pipeline**: Tightened `dirty_box` from 27 chunks down to exact dependency bounds (1 chunk for interior brush edits), eliminated per-frame false-positive water remeshes during dry terrain strokes, added chunk-batched `fill_returning_bounds` without full-grid recounts, switched grass generation to zero-allocation stack shuffling + O(blades) region scatter, added thread-local scratch fast path for small brush batches, and added cached AABB-clipped hover raycasts.
  - **GPU, Grass & Mali-G52 Shaders**: Fixed permanent sun-shadow cascade cache busting when grass terrain exists, split dedicated `vs_grass`/`fs_grass` and backface-culled `grass_shadow` + position-only `vs_terrain_solid_shadow` pipelines (cutting varying scalars and removing PBR/derivative overhead from grass fragments), culled underground near-grass and distant sub-texel grass shadows, coalesced contiguous grass draw calls, and enabled incremental chunk-diff `lightgrid` updates on terrain edits.
- **Android SAF (`DocumentsProvider`)**:
  - Added `RustudioDocumentsProvider` (`com.logosforgestudios.rustudio.documents`) exposing Rustudio's App Data (`filesDir`), External Data (`externalFilesDir`), and Cache (`cacheDir`) directly in Android's Files app and SAF-compatible file managers with full browse/read/write/create/rename/copy/move/delete support and canonical-path traversal protection.
- **Discord Rich Presence Reliability**:
  - Fixed random disconnects and permanent drop-outs with indefinite capped exponential-backoff auto-reconnect (`2s..30s`), SDK transition tracking + immediate cached presence re-broadcast on reconnect, 60s periodic presence refresh, proactive token refresh, stalled-connect/zombie-session watchdogs, transient-vs-permanent OAuth error classification, Android background/resume wake, and continuous idle callback scheduling.
- **StarterGui Edit-Viewport Aspect Clamp**:
  - Fixed horizontal `StarterGui` stretching on landscape Android phones when Device Simulator is off and side panels are minimized by clamping extreme ultra-wide (`> 2.0`) and ultra-narrow (`< 0.45`) edit viewports in `Gui::active_screen_rect` while keeping 2D UI Editor selection/handles aligned.
- **Toolbox Animation Import & Completeness**:
  - Fixed missing keyframes when importing animations from Toolbox (`KeyframeSequence` and `CurveAnimation`): added native `CurveAnimation` decoding/evaluation (`Vector3Curve`, `EulerRotationCurve`, `RotationCurve`, `FloatCurve`, `MarkerCurve`), preserved omitted `Pose.Weight` defaults (`1.0`) without letting zero-weight duplicates overwrite active poses, added `Part1.Name` -> `Motor6D.Name` joint alias lookup across Clip Editor and Graph Editor, and auto-inserted Toolbox `Animation` assets into the selected rig's `AnimSaves` with automatic clip selection.
  - Completed Toolbox browsing and interaction parity: added optimistic Vote/Favorite toggling with rollback on error, Creator `"See All"` navigation, Audio `"See All"` filtering, stable swimlane widget IDs, Roblox creator filter on v1 marketplace endpoints, and an always-visible touch details button on Android cards.
- **True Terrain & Terrain Editor Optimization (Zero Feature Loss)**:
  - **Core Voxel Storage, Mesher & Raycast**: Split solid/water `Grid::fill`, replaced per-chunk HashMaps with reusable `ChunkMeshScratch` and `FxHashMap` welding, cached per-chunk solid/water counts and world bounds for O(1) interior-solid and dry-chunk early-outs, added chunk-skipping 3D DDA `raycast_voxel`, and chunk-batched `terrain_region` copy/paste/transform operations.
  - **Sculpting Brushes, Generator & Undo**: Added chunk-batched `Block::read`/`write_diff`, separable 1D box smoothing, generation-stamped visited grids, hoisted column biome noise with streaming `SlabIter` generation, and incremental copy-on-write per-chunk undo snapshots instead of full-world `Voxels` clones.
  - **GPU Renderer, Culling & Mali-G52 Shaders**: Added in-place `VERTEX | COPY_DST` terrain buffer reuse with a bounded buffer pool, front-to-back chunk sorting for Early-Z, grass radius/frustum culling, `fs_terrain` grass early-exit and uniform-corner fetch deduplication, `scene_view_depth` replacing matrix reconstructions in `fs_water` SSR, and faster integer/zero-clone `matpack` mip generation (validated across all WGSL variants via `naga`).
  - **Physics, Player Sync & Luau Terrain API**: Replaced full-world terrain collider rebuilds with incremental parallel per-chunk colliders, skipped empty neighbor chunk uploads, deferred heavy lightgrid rebuilds during active brush drags while keeping 60 FPS remeshing instant, and eliminated read-only `SmoothGrid` dirtying in `world_terrain.rs`.
  - **Terrain Editor UI & Viewport**: Added cached 2-triangle material ball rendering (`MAX_BAKES_PER_FRAME = 2`), `RayDistCache` with bounding-sphere pruning, and skipped redundant part hover/gizmo passes while native Terrain Editor tools own the pointer.
- **Playtest Fullscreen Movement Fix**:
  - Fixed a regression where the `"Opening Play Test…"` modal left `modal_open = true` and stale `mobile_window_rects` active after entering fullscreen Playtest (`play_full_frame`), blocking thumbstick/jump/camera movement until tapping the minimize/window button.
- **Invisible Toolbox Rig & Model Rendering Fixes**:
  - Fixed Toolbox-imported R6 rigs (`CharacterMesh` / `SpecialMesh` parts) rendering completely invisible with only a blue selection outline whenever cloud meshes were pending or unavailable — regular `Part` primitives now keep their visible fallback geometry instead of forcing `alpha = 0`.
  - Fixed `SpecialMesh.MeshType` defaulting to `FileMesh` instead of Roblox's `Head` default.
  - Added `BodyColors` sibling support for R6/R15 character limb coloring and live scene invalidation.
  - Filtered invisible helper parts (`HumanoidRootPart`, `alpha <= 0.001`) out of selection outlines when visible parts are selected alongside them.
- **Toolbox & Asset Manager Import Overhaul**:
  - Added direct `Document::paste_dom_groups` (and `Color3 <-> Color3uint8` serialization coercion) so Toolbox insertions no longer fail with `"Toolbox failed to encode asset"` or sever cross-group `Ref`s during unnecessary binary round-trips.
  - Fixed Android touch drag-and-drop from Toolbox into the 3D viewport cancelling and deleting the asset on finger release (`pointer_hover_pos()` fallback to `pointer_latest_pos()` / last drag position).
  - Fixed scattered/floating placement on multi-service and `Folder`-wrapped Toolbox models (skipping non-Workspace services, `ViewportFrame`/GUI subtrees, and invisible trigger parts in AABB placement; sanitizing stale `WorldPivotData` on nested `Model`s; skipping script subtrees during drag-in).
  - Fixed raw Mesh (`type_id == 4`) and Image (`type_id == 1`) inserts with proper `CFrame`, `Size`, `MeshContent`/`TextureContent`/`AudioContent`/`VideoContent` twins, automatic raw byte sniffing for Asset Manager in-experience meshes/images/audio, and automatic `acquire_free` for free Creator Store assets and fonts.
  - Guarded Toolbox cards and audio rows against accidental double-inserts on touch, kept scripted model thumbnails visible with a corner badge, capped the audio preview cache at 12 tracks (fixing playback-hijack races), set `detailed: true` on `develop` fallbacks, and eliminated 2x duplicate Group Inventory HTTP requests in Asset Manager.
- **3D Model & File Import Polish**:
  - Fixed OBJ and FBX `Import 3D` writing `Color3` instead of `Color3uint8` on `MeshPart.Color`, upgraded FBX bone parenting to topological multi-pass ordering, removed dead duplicate FBX texture registration, fixed `.mesh` format detection, and surfaced real decode errors in `Insert from File`.

## v1.0.9-r2 (2026-12-01)

A major stability, 3D import, memory, UI editor, input, and Roblox Studio parity update over `v1.0.9r1`, packaged as a single signed **Universal Release APK (`arm64-v8a` + `x86_64`)** (`versionCode 16842767`) for seamless in-place upgrades.

### Highlights & Fixes
- **2D UI Viewport Editor Parity & Realistic Device Emulator**:
  - Removed the permanent vertical black line from the edit viewport and replaced it with an opt-in **Device Simulator** (accessible from the top toolbar and `Test > Device Simulator`).
  - Added realistic vector device frames and cutouts in both Portrait and Landscape orientations for **iPhone 15** (Dynamic Island), **Pixel 7** (punch-hole camera), **iPad Pro**, and **Desktop 1080p** (monitor bezel + stand).
  - Upgraded the 2D UI Editor with oriented bounding boxes, 8 rotated handles, lollipop and corner-outside rotation, multi-select group drag, cross-input rotated `AnchorPoint` drag, smart move/resize alignment snap guides, and live `{Scale, Offset}` / rotation / anchor HUD readouts.
- **Complete 3D Model & Studio Asset Importer**:
  - **glTF / GLB**: Fixed Draco primitive decoding with external attribute fallback, normalized integer scaling, per-primitive error resilience, active-scene traversal, `EXT_mesh_gpu_instancing`, `KHR_texture_transform`, `AlphaMode`, emissive/metallic/roughness PBR maps, `blake3` texture deduplication, and 1-channel `GrayImage` MR splits.
  - **FBX**: Separated local vs. geometric transforms, added negative-determinant winding flips, `UpAxis` orientation, `"OP"` PBR map routing, `LayeredTexture` resolution, multi-material splitting, and full skinned Bone rig import (v4 meshes).
  - **OBJ / ZIP / Image / Audio**: Added multi-group OBJ+MTL scene parsing, `.zip` 3D archive extraction, WebP/BMP/TGA texture decoding, magic-byte image normalization, and audio validation.
- **RAM Leak Audit & Playtest Performance**:
  - Fixed retained memory across place switches and Playtest cycles by clearing `GENERATED`, `CONTENT_STATUS`, `PUBLIC_PREFETCH_STATES`, `MeshCache`, `MeshBvh`, `UNION_OFFSET_CACHE`, terrain, sky buffers, and stale pinned textures, plus cleaning Luau `Runtime::drop` thread-locals, `stop_play()` state, and Android JNI local refs/streams.
  - Reused per-frame Playtest scratch buffers, patched restyled parts in-place in `Scene::apply()`, and skipped redundant second `physics.sync` passes.
- **100% Hardened Roblox XML (`.rbxlx` / `.rbxmx`) Loader**:
  - Audited all 28 `rbx_xml 3.0.1` deserializers and hardened `normalize_roblox_xml` to fix `StartElement(Friction)` / `PhysicalProperties` failures, `Content`/`ContentId`, `Font`, `OptionalCoordinateFrame`, all composite/bitflag/sequence/scalar edge cases, unpadded base64, malformed entities, control characters, and strict document structure.
- **Team Create Sync Fixes & Failure Dialog**:
  - Fixed Team Create cold-start stalls, skipped non-replicated twins (`ScreenGui.IgnoreGuiInset`, `Lighting.ClockTime`, `MaterialService.Use2022Materials`), deduplicated benign notices, and added an interactive **Sync Warning** modal (**Continue Anyway** / **Retry** / **Cancel**) with a clickable status bar badge.
- **Toolbox Group Inventory Fix**:
  - Fixed HTTP 404 (*"This asset doesn't exist or was removed."*) on Group Inventory categories (`Group Audio`, `Group Models`, etc.) by routing through `/toolbox-service/v1/creations/group/{g}/{type}`.
- **Modal & Floating Window Touch Isolation**:
  - Unified `is_modal_open` across 25+ previously unguarded modals, moved blocking modal windows onto `Order::Foreground` with `Sense::click_and_drag()` backdrops, and unified viewport overlay/multi-touch/Playtest hit-testing so touches on pickers or floating windows never bleed through to the 3D viewport.
- **Discord Social SDK, Subplace Tabs & Mobile Controls**:
  - Integrated Discord Social SDK OAuth2 PKCE login (`GetCurrentUserV2` username/Account card + Rich Presence) under GPL-3.0-or-later with Discord SDK exception.
  - Added lightweight auto-saving Subplace Tabs, Asset Manager subplace create/edit/dedup, Godot-style mobile Rotate gizmo, Animation Editor joint-space gizmos & live FK, Virtual Mouse Mode, Android Display Camera Cutout support, resilient `.part`/HTTP `Range` asset downloader, IME auto-dismiss fixes, 10-second hold-to-hide viewport controls, Start Page dirty-check fixes, and a 1.5% rare launch splash logo easter egg.

## v1.0.9r1 (2026-11-29)

A hotfix and polish release over `v1.0.9`, packaged as a single signed **Universal Release APK (`arm64-v8a` + `x86_64`)** (`versionCode 16842766`) for seamless in-place upgrades.

### Highlights & Fixes
- **Animation Editor Improvements**:
  - Added configurable animation length beyond `1.0s` (`Len:` numeric input and `+1s` quick-extend button in the Animation Editor toolbar).
  - Enabled direct 3D viewport limb picking while the Animation Editor is open—tapping a rig limb selects that individual `BasePart` (instead of the whole rig model), and clicking a joint selects its `Part1` limb and switches to `Rotate` for immediate posing.
- **Playtest, Escape Menu & Keyboard/Mouse (KBM)**:
  - Restored the `v1.0.8` Escape Menu (`SettingsHub`) and full-bleed dark scrim layout.
  - Eliminated KBM Playtest camera stuttering by coalescing raw mouse packets, waking the render loop only on empty-to-non-empty transitions, and shortening the Android `PlayWorker` frame grace wait to 3 ms.
  - Boosted KBM mouse look sensitivity to 1:1 desktop parity using raw un-divided `MouseMoved` deltas, and guarded `registerInputDeviceListener` for clean lifecycle handling.
- **StarterGui Properties & 2D UI Parity**:
  - Fixed StarterGui Properties across all new UI classes: touch-scrollable enum popups, v744 enum priority, immediate viewport repaints on property edits, class-filtered `RefPicker`, `UIBlur` / `UIShadow` / `Path2D` / `UIDragDetector` / `UIGradient` defaults, live `StyleQuery` conditions, reverse `Content` twin sync, `UIDragDetector.BoundingUI`, `UICorner` 4-corner display, and read-only layout metrics.
- **Pre-Launch Bootstrapper & Content Auto-Download**:
  - Added automatic `BuiltInPlugins.zip` download and full Studio content cache verification on launch so missing assets download automatically when online.
  - Upgraded the bootstrapper screen with the official Rustudio logo and crisp, sharp Studio-style framing.
- **Crash & ANR Fixes**:
  - Fixed an O(N²) ANR freeze in `normalize_cframe_xml` when opening large Roblox Cloud `.rbxlx` places.
- **CI Cleanup**:
  - Removed unused non-Android CI workflows so builds focus exclusively on the Android Universal APK pipeline.

## v1.0.9 (2026-11-29)

A major Android stability, UI/UX, scripting, and Roblox Studio parity release, packaged as a single signed **Universal Release APK (`arm64-v8a` + `x86_64`)** for seamless in-place upgrades over `v1.0.8`.

### Highlights & New Features
- **Full StarterGui & 2D UI Editor Parity**:
  - Added full 2D viewport editing with resize handles, clamped/flipped rotation handle, Quick Actions bar, multi-select, and snap-to-corner `AnchorPoint` controls.
  - Added full support for `UICorner` (including per-corner radii and `CornerRadius` circle/pill clamping), `UIGradient` (Linear, Radial, Conical, Elliptical, Scale, TileMode), `UIStroke`, `UIBlur`, `UIShadow`, `CanvasGroup` descendant masking/tinting, `UIFlexItem`, `UITableLayout`, `Path2D`, `UIDragDetector`, and `StyleSheet` / `StyleRule` (`@QueryName` & built-in `@*` selectors) / `StyleLink` / `StyleDerive` / `StyleQuery`.
- **Direct Color Pickers & Sequence Editors**:
  - Built touch-friendly landscape dialogs for `ColorSequence` (`UIGradient.Color`) and `NumberSequence` (`UIGradient.Transparency`, particle curves, and attributes), plus direct color pickers for `Color3` / `BrickColor` properties, attributes, and Studio Settings.
- **Luau Scripting, IntelliSense & Live Debugger**:
  - Added 1:1 Roblox Studio-style Luau IntelliSense, inline script diagnostics, `F12` Go-to-Definition, and a live Luau debugger with breakpoints (including `StarterGui` / `StarterPlayerScripts` / `StarterCharacterScripts` / `StarterPack` runtime clone paths), stepping, and paused-line editor highlights.
- **Studio Import System**:
  - Added unified Ribbon/File import with Android SAF support for 3D meshes/models (with PBR `SurfaceAppearance` and 3D Import Settings), Animations (with Mixamo/Blender remapping), Images (`png`/`jpg`/`webp`/`bmp`/`tga`), Audio, and Scripts.
- **Desktop-Grade Android Keyboard & Mouse (KBM)**:
  - Implemented locked mouse pointer capture (`OnCapturedPointerListener`), raw relative look deltas, zero-delay RMB camera look, OTG/Bluetooth hardware keyboard shortcuts (`Ctrl+C/V/X/A/Z/Y/S/D/F/M`, `F5`, `Esc`), and automatic touch-control hiding when KBM is active.
- **Android Pre-Launch Bootstrapper & Crash Forensics**:
  - Added a pre-launch asset bootstrapper with offline recovery dialog and reliable Scoped Storage / MediaStore crash log export to Android `Downloads`.

### Key Fixes & Polish
- **Android Playtest & Input**:
  - Fixed KBM WASD spam keeping the character moving after releasing keys (fast-pathed non-IME hardware keys on the Java UI thread and removed Android `follow_local_input` main-thread stalls).
  - Fixed glitched in-game Chat `TextBox` typing where cursor clamping on slow worker frames inserted characters backwards (`iggen`/`hsw`).
  - Fixed Play-mode `ScreenGui` topbar overlap, `CoreGui` Escape Menu layering above `PlayerGui`, docked Play-mode `SettingsHub` vertical auto-scaling, and circular pill TopBar/Play buttons.
  - Fixed Play-button ANR with async Play startup, Play-starting progress dialog, and Issue #3 Play crash.
- **Cloud Places, Team Create & Plugins**:
  - Fixed Roblox Cloud / legacy `.rbxlx` place load failures (`Unexpected XML event StartElement(R11)`) via canonical `<CoordinateFrame>` XML normalization.
  - Fixed Team Create unsynchronized errors (`CFrame`, `Skybox`, `Video`, `Tags`, `ImageLabel`/`Content`) and real-time plugin DataModel sync.
- **Lighting, Rendering & Performance (Mali-G52 / Android)**:
  - Fixed Android `SSAO_FAST_APPLY` strength on Mali-G52 Vulkan, guarded `Clouds` when cloud assets are missing, aligned Lighting/PostFX defaults (`BloomEffect`, `DepthOfFieldEffect`, `SunRaysEffect`, `Atmosphere`, `SpotLight`/`SurfaceLight`), added parent-aware **Suggested** items in Explorer `+`, and redirected `Clouds` into `Workspace.Terrain`.
  - Reduced RAM usage (`PATCH_CACHE` optimizations) and removed artificial FPS throttling.
- **Properties & UI**:
  - Fixed ColorSequence/NumberSequence dialog vanishing on tap, `ColorDialog` Hue×Saturation dragging from black, Android property sliders on unset default properties, `UDim`/`UDim2` and `BrickColor` Attributes, and Edit-mode viewport safe-area clipping.
- **Licensing & Docs**:
  - Simplified repository licensing to **MIT-only** (`LICENSE-MIT`) and cleaned up documentation links.
