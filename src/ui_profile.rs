//! The editor chrome's own profiler counters — phase **E1** of
//! `docs/PERF_AUDIT.md`.
//!
//! ## Why this exists
//!
//! The engine side of a capture was already dense: physics, Luau, the renderer,
//! assets, audio and the game's GUI all report counts and scopes. The *editor*
//! did not. `Cat::Ui` had a handful of scopes (the dock, the three big panels,
//! the ribbon) and no counters at all, and the in-app floating windows drew
//! after the `dock_panels` scope had closed, so they appeared in no scope whatsoever.
//! A capture of a large place could therefore show "16 ms of UI" without any way
//! to say which part of the UI, or whether the panel paint cache was hitting.
//!
//! E1 adds no optimization. It makes the chrome measurable so the next phases
//! (A: per-frame edit work, B: large scenes, C: egui, D: Luau) are chosen from a
//! capture of a real place rather than from a guess. See `docs/PROFILING.md` for
//! the capture recipe and `docs/PERF_AUDIT.md` §E1 for the acceptance rule.
//!
//! ## What is reported
//!
//! Scopes (all `Cat::Ui`, so they group together in the timeline):
//!
//! | scope | where | what it covers |
//! |---|---|---|
//! | `dock_panels` | `app.rs` | the dock and its tabs (already existed) |
//! | `panel_replay` | `panel_cache.rs` | a cache **hit**: shapes replayed |
//! | `panel_capture` | `panel_cache.rs` | a cache **miss**: draw + re-tessellate |
//! | `panel_anim_draw` | `panel_cache.rs` | draw with no capture, chrome animating |
//! | `panel_windows` | `app.rs` | native pop-out OS windows |
//! | `ui_floating_windows` | `mobile_windows.rs` | the whole in-app floating pass |
//! | `ui_floating_body` | `mobile_windows.rs` | the hosted panels' own draw |
//! | `ui_floating_exit` | `mobile_windows.rs` | close / minimize dissolves |
//! | `panel_fx_tick` | `panel_fx.rs` | the per-frame open/closed diff |
//! | `panel_fx_ghosts` | `panel_fx.rs` | fading a closed panel's last paint |
//! | `ui_exit_fx` | `exit_fx.rs` | the layer-wide exit fader |
//! | `ui_exit_fx_capture` | `exit_fx.rs` | snapshotting the foreground layers |
//! | `ui_exit_fx_fade` | `exit_fx.rs` | fading the departing surfaces |
//! | `ui_counters` | here | this module's own sampling cost |
//!
//! Counters are the [`Census`] below. They are *sampled state*, not accumulated
//! tallies, so nothing has to be incremented on a hot path: with the profiler off
//! [`sample`] returns after one atomic load.
//!
//! ## Reading it
//!
//! * `panel ghosts` that never falls while a window is dragged is the
//!   floating-window bug this branch fixes: a panel counted as closed every
//!   frame. It should be 0 for a window that is merely moving.
//! * `panel snapshots` at 3 with `panel_replay` dominating `panel_capture` means
//!   the paint cache is working. The reverse on a stationary editor is a
//!   regression worth chasing before touching the renderer.
//! * `ui animating` at 1 explains cache misses: while the chrome moves, the dock
//!   geometry changes every frame and panels deliberately redraw (PR #11).

use egui::Context;
use egui_dock::DockState;
use rustudio_core::profiler::{counter, Cat};

use crate::app::Tab;
use crate::mobile_windows::MobileWindowManager;
use crate::panel_cache::Panels as PanelCache;
use crate::panels::Panels;

/// One frame's editor-chrome census. Pure: no profiler, no global state, so it
/// is host-testable without recording a capture.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Census {
    /// Tabs in the dock, all surfaces (a background tab counts: it is open).
    pub dock_tabs: usize,
    /// In-app floating windows, minimized ones included.
    pub floating: usize,
    /// Of those, the ones collapsed to a side rail.
    pub floating_minimized: usize,
    /// Native pop-out windows (desktop "pop out" — one OS window each).
    pub popped: usize,
    /// Panels with a retained paint snapshot (0..=3).
    pub snapshots: usize,
    /// Closed panels still fading (`panel_fx`).
    pub panel_ghosts: usize,
    /// Closed surfaces still fading (`exit_fx`).
    pub exit_ghosts: usize,
    /// The chrome animated this frame, so panel caches deliberately miss.
    pub animating: bool,
}

/// Read this frame's census. Cheap: counts over the open tabs and windows, which
/// are tens of items, plus two thread-local reads.
pub(crate) fn census(
    ctx: &Context,
    dock: &DockState<Tab>,
    panels: &Panels,
    floating: &MobileWindowManager,
    cache: &PanelCache,
) -> Census {
    Census {
        dock_tabs: dock.iter_all_tabs().count(),
        floating: floating.windows().len(),
        floating_minimized: floating.windows().iter().filter(|w| w.minimized).count(),
        popped: panels.popped.len(),
        snapshots: cache.snapshot_count(),
        panel_ghosts: crate::panel_fx::ghost_count(),
        exit_ghosts: crate::exit_fx::ghost_count(),
        animating: crate::motion::ui_anim_now(ctx),
    }
}

/// Publish the census as profiler counters. Call once per frame after the exit
/// faders have run, so the ghost counts are this frame's. A no-op — one atomic
/// load — while the profiler is not recording.
pub(crate) fn sample(
    ctx: &Context,
    dock: &DockState<Tab>,
    panels: &Panels,
    floating: &MobileWindowManager,
    cache: &PanelCache,
) {
    if !rustudio_core::profiler::active() {
        return;
    }
    let _p = rustudio_core::bench::scope("ui_counters");
    let c = census(ctx, dock, panels, floating, cache);
    counter("dock tabs", Cat::Ui, c.dock_tabs as f64);
    counter("floating windows", Cat::Ui, c.floating as f64);
    counter("floating windows minimized", Cat::Ui, c.floating_minimized as f64);
    counter("popped-out windows", Cat::Ui, c.popped as f64);
    counter("panel snapshots", Cat::Ui, c.snapshots as f64);
    counter("panel ghosts", Cat::Ui, c.panel_ghosts as f64);
    counter("exit ghosts", Cat::Ui, c.exit_ghosts as f64);
    counter("ui animating", Cat::Ui, if c.animating { 1.0 } else { 0.0 });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::default_dock;
    use egui::{Pos2, Rect, Vec2};

    fn bounds() -> Rect {
        Rect::from_min_size(Pos2::new(0.0, 40.0), Vec2::new(1280.0, 720.0))
    }

    /// Every scope E1 added must land in the UI category, or the timeline splits
    /// the chrome across lanes and the report's UI total is a lie.
    #[test]
    fn the_new_scopes_are_categorised_as_ui() {
        for name in [
            "panel_replay",
            "panel_capture",
            "panel_anim_draw",
            "panel_windows",
            "ui_floating_windows",
            "ui_floating_body",
            "ui_floating_exit",
            "panel_fx_tick",
            "panel_fx_ghosts",
            "ui_exit_fx",
            "ui_exit_fx_capture",
            "ui_exit_fx_fade",
            "ui_counters",
        ] {
            assert_eq!(Cat::from_name(name), Cat::Ui, "{name}");
        }
    }

    #[test]
    fn the_census_counts_docked_and_floating_panels_separately() {
        let ctx = Context::default();
        let mut dock = default_dock();
        let mut floating = MobileWindowManager::new();
        let panels = Panels::default();
        let cache = PanelCache::default();
        let docked = census(&ctx, &dock, &panels, &floating, &cache).dock_tabs;
        assert!(docked >= 4, "viewport, explorer, properties, output: {docked}");

        let path = dock.find_tab(&Tab::Explorer).expect("explorer is docked");
        dock.remove_tab(path);
        floating.open_or_focus(Tab::Explorer, "Explorer".into(), bounds());
        let c = census(&ctx, &dock, &panels, &floating, &cache);
        assert_eq!(c.dock_tabs, docked - 1, "the tab left the dock");
        assert_eq!(c.floating, 1, "and became a floating window");
        assert_eq!(c.floating_minimized, 0);
        assert_eq!(c.snapshots, 0, "a fresh cache holds nothing");
        assert_eq!(c.panel_ghosts, 0, "moving a window must not create ghosts");
        assert_eq!(c.exit_ghosts, 0);
        assert!(!c.animating);

        floating.windows_mut()[0].minimized = true;
        let c = census(&ctx, &dock, &panels, &floating, &cache);
        assert_eq!(c.floating, 1, "minimizing keeps the window open");
        assert_eq!(c.floating_minimized, 1);
    }

    #[test]
    fn sampling_with_the_profiler_off_is_a_no_op() {
        // No capture is running in this test binary, so this must not record,
        // panic or touch the profiler's pending buffer.
        assert!(!rustudio_core::profiler::active());
        let ctx = Context::default();
        sample(
            &ctx,
            &default_dock(),
            &Panels::default(),
            &MobileWindowManager::new(),
            &PanelCache::default(),
        );
    }
}
