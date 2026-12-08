//! Entrance and exit motion for the docked panels.
//!
//! The ribbon's Explorer / Properties / Output / Toolbox / Asset Manager
//! buttons used to add and remove a dock leaf between two frames: the panel
//! appeared at full opacity and vanished the same way, while the menus and
//! floating windows around them faded. This gives the docked panels the same
//! treatment.
//!
//! **Entrance** is an opacity ramp on the panel body: [`enter`] reports the
//! progress and [`opacity`] turns it into a multiplier the caller applies before
//! the panel draws. It costs nothing once settled and never moves a hit target.
//!
//! **Exit** keeps painting the panel for [`OUT`] seconds after it left the dock.
//! Two sources, in order of preference:
//!
//! 1. The paint snapshot `src/panel_cache.rs` already keeps for an inactive
//!    Explorer / Properties / Output. That is the panel's **real** last frame —
//!    rows, text, icons — so it dissolves instead of being replaced by a grey
//!    box. It is free: the snapshot exists anyway, and it is only read on close.
//! 2. For a panel with no snapshot, its chrome (body, title strip, border) in the
//!    current theme's colours. Three rects, no text layout and no font access.
//!
//! Ghosts are appended to the panel's own layer at the end of the frame, so they
//! sit above the dock content that re-flowed into the gap and below every
//! floating window.
//!
//! ## Cost
//!
//! Nothing is captured per frame for the exit: the snapshot is borrowed from the
//! cache that already exists. `tick` only asks for frames while a ghost is
//! alive, and with **Interface animations off** it keeps no state at all.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use egui::epaint::ClippedShape;
use egui::{Context, CornerRadius, LayerId, Rect, Stroke, StrokeKind, Ui, Vec2};

/// How long a panel takes to appear.
pub const IN: f32 = 0.24;
/// How long a closed panel keeps drawing while it fades.
pub const OUT: f32 = 0.20;
/// Opacity at the first frame of the entrance, so it is a ramp and not a blink.
const FLOOR: f32 = 0.10;
/// Height of the title strip in the chrome fallback.
const BAR_H: f32 = 24.0;

/// Where a panel was drawn.
#[derive(Clone, Copy)]
struct Place {
    rect: Rect,
    layer: LayerId,
}

struct Ghost {
    /// `None` means draw chrome from `place` instead of the panel's real paint.
    shapes: Option<Vec<ClippedShape>>,
    place: Place,
    at: Instant,
}

#[derive(Default)]
struct State {
    /// When each panel first appeared, for the entrance ramp.
    entered: HashMap<&'static str, Instant>,
    /// Where each panel was last drawn.
    places: HashMap<&'static str, Place>,
    /// Panels drawn last frame, to tell a departure from a first appearance.
    seen: HashSet<&'static str>,
    /// Panels drawn this frame.
    now: HashSet<&'static str>,
    ghosts: Vec<Ghost>,
}

static STATE: std::sync::OnceLock<std::sync::Mutex<State>> = std::sync::OnceLock::new();

/// Process-global storage for the panel animation state (was a thread_local
/// to stay off `pthread_key_create`; the UI runs on one thread and a poisoned
/// lock just skips a fade frame, so it recovers instead of panicking).
fn state() -> &'static std::sync::Mutex<State> {
    STATE.get_or_init(|| std::sync::Mutex::new(State::default()))
}

fn state_lock() -> std::sync::MutexGuard<'static, State> {
    #[cfg(test)]
    pfx_mark("state_lock: waiting");
    let g = state().lock().unwrap_or_else(|e| e.into_inner());
    #[cfg(test)]
    pfx_mark("state_lock: acquired");
    g
}

/// TEMPORARY diagnostic for the CI wedge: live, ordered trace of the phases
/// (only compiled into test builds). Prints the enclosing thread and a global
/// sequence number so the log tail shows the exact call that never returns.
#[cfg(test)]
fn pfx_mark(msg: &str) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    std::eprintln!("[pfx {n} {:?}] {msg}", std::thread::current().id());
}

/// The entrance progress for a panel, registering it as present this frame.
///
/// `key` is the panel's stable [`crate::app::Tab::key`]. The caller multiplies
/// its `Ui` opacity by [`opacity`] with the result; `src/panel_cache.rs` uses
/// [`entering`] to avoid replaying a full-opacity snapshot over the ramp.
pub fn enter(ui: &Ui, key: &'static str) -> f32 {
    #[cfg(test)]
    pfx_mark("enter: in");
    let place = Place { rect: ui.max_rect(), layer: ui.layer_id() };
    if !crate::motion::enabled() {
        let mut s = state_lock();
        s.now.insert(key);
        s.places.insert(key, place);
        return 1.0;
    }
    let now = Instant::now();
    let t = {
        let mut s = state_lock();
        s.now.insert(key);
        s.places.insert(key, place);
        let at = *s.entered.entry(key).or_insert(now);
        crate::motion::progress(at.elapsed().as_secs_f32(), IN)
    };
    #[cfg(test)]
    pfx_mark("enter: state done, before repaint");
    if t < 1.0 {
        // Time-driven, so it has to ask for its own frames (see docs/MOTION.md).
        ui.ctx().request_repaint();
        // The world is not changing while the panel fades in: let the viewport
        // reuse its cached scene texture instead of re-rendering every frame.
        crate::motion::mark_ui_anim(ui.ctx());
    }
    #[cfg(test)]
    pfx_mark("enter: done");
    t
}

/// Opacity for an entrance progress, so a caller that applies it itself agrees
/// with the ramp [`enter`] reports.
pub fn opacity(t: f32) -> f32 {
    FLOOR + (1.0 - FLOOR) * t.clamp(0.0, 1.0)
}

/// True while a panel is mid-entrance. The paint cache must not replay a
/// full-opacity snapshot over a panel that is still fading in.
pub fn entering(key: &'static str) -> bool {
    state_lock()
        .entered
        .get(key)
        .is_some_and(|at| crate::motion::settling(at.elapsed().as_secs_f32(), IN))
}

/// How many closed panels are still fading. A profiler counter (E1): a floating
/// panel that is wrongly read as closed shows up here as a count that never
/// falls, one new ghost per frame.
pub fn ghost_count() -> usize {
    state_lock().ghosts.len()
}

/// Forget a panel, so reopening it plays the ramp again.
pub fn forget(key: &'static str) {
    let mut s = state_lock();
    s.entered.remove(key);
    s.places.remove(key);
    s.now.remove(key);
    s.seen.remove(key);
}

/// Diff this frame's panels against the dock, fade the ones that left, and paint
/// the ghosts. Call once per frame after the dock has drawn.
///
/// `live` is every tab key still in the dock: a panel that merely lost its tab
/// group's focus is not closing and must keep its cache. `snapshot` hands over
/// the paint `src/panel_cache.rs` had retained for a departing panel, if any.
pub fn tick(
    ctx: &Context,
    live: &HashSet<&'static str>,
    mut snapshot: impl FnMut(&'static str) -> Option<(LayerId, Vec<ClippedShape>)>,
) {
    // E1 (docs/PERF_AUDIT.md): the exit fader runs at the end of every frame,
    // outside the dock's scope. `panel_fx_tick` is the diff, `panel_fx_ghosts`
    // the clone + fade + paint of the departing panels.
    let _p = rustudio_core::bench::scope("panel_fx_tick");
    if !crate::motion::enabled() {
        *state_lock() = State::default();
        return;
    }
    let at = Instant::now();
    // Drawn last frame and no longer docked: closed. Anything still docked
    // but not drawn (a background tab in its group) keeps cache and entrance.
    // The diff runs under the lock, but the caller's `snapshot` does not: it
    // must never deadlock against this mutex (under RefCell it could panic,
    // which was equally loud but recoverable on some paths).
    let gone: Vec<(&'static str, Place)> = {
        let mut s = state_lock();
        let gone = s.seen.iter().copied().filter(|key| !live.contains(key)).collect::<Vec<_>>();
        let mut out = Vec::with_capacity(gone.len());
        for key in gone {
            let Some(place) = s.places.remove(&key) else { continue };
            s.entered.remove(&key);
            out.push((key, place));
        }
        out
    };
    #[cfg(test)]
    pfx_mark("tick: gone diff done");
    for (key, mut place) in gone {
        // Trust the snapshot's layer: that is where the panel drew.
        let shapes = snapshot(key).map(|(layer, shapes)| {
            place.layer = layer;
            shapes
        });
        state_lock().ghosts.push(Ghost { shapes, place, at });
    }
    #[cfg(test)]
    pfx_mark("tick: before theme pal");
    let pal = crate::studio_ui::theme::current();
    #[cfg(test)]
    pfx_mark("tick: theme pal read");
    // Collect the faded shapes under the state lock, but emit them after it
    // drops: `ctx.graphics_mut` takes the context lock, and waiting for it
    // while holding the state lock can wedge every other user of the process
    // global — a sibling that wins the context lock and is itself blocked on
    // this one. Nothing process-global is touched inside `graphics_mut`.
    let paint: Option<Vec<(LayerId, Rect, egui::Shape)>> = {
        let mut s = state_lock();
        // A panel that left the dock without ever being drawn has nothing to fade.
        s.places.retain(|key, _| live.contains(key));
        s.entered.retain(|key, _| live.contains(key));
        s.seen = std::mem::take(&mut s.now);
        s.ghosts.retain(|g| g.at.elapsed().as_secs_f32() < OUT);
        if s.ghosts.is_empty() {
            None
        } else {
            let _g = rustudio_core::bench::scope("panel_fx_ghosts");
            // Collect first, then paint: nothing inside `graphics_mut` may call
            // back into the context.
            let mut paint: Vec<(LayerId, Rect, egui::Shape)> = Vec::new();
            for ghost in &s.ghosts {
                let t = crate::motion::ease_out(ghost.at.elapsed().as_secs_f32() / OUT);
                let a = 1.0 - t;
                let r = ghost.place.rect;
                match &ghost.shapes {
                    Some(shapes) => {
                        for cs in shapes {
                            let mut shape = cs.shape.clone();
                            crate::exit_fx::fade_shape(&mut shape, a);
                            paint.push((ghost.place.layer, cs.clip_rect, shape));
                        }
                    }
                    None => {
                        let radius = CornerRadius::same(4);
                        paint.push((
                            ghost.place.layer,
                            r,
                            egui::Shape::rect_filled(r, radius, crate::motion::fade(pal.panel, a)),
                        ));
                        let bar = Rect::from_min_size(r.min, Vec2::new(r.width(), BAR_H.min(r.height())));
                        paint.push((
                            ghost.place.layer,
                            r,
                            egui::Shape::rect_filled(bar, radius, crate::motion::fade(pal.bar, a)),
                        ));
                        paint.push((
                            ghost.place.layer,
                            r,
                            egui::Shape::rect_stroke(
                                r,
                                radius,
                                Stroke::new(1.0, crate::motion::fade(pal.border, a)),
                                StrokeKind::Inside,
                            ),
                        ));
                    }
                }
            }
            Some(paint)
        }
    };
    let animating = if let Some(paint) = paint {
        ctx.graphics_mut(|g| {
            for (layer, clip, shape) in paint {
                g.entry(layer).add(clip, shape);
            }
        });
        true
    } else {
        false
    };
    if animating {
        ctx.request_repaint();
        crate::motion::mark_ui_anim(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Color32, Pos2};

    fn ctx() -> Context {
        Context::default()
    }

    fn live(keys: &[&'static str]) -> HashSet<&'static str> {
        keys.iter().copied().collect()
    }

    fn reset() {
        *state_lock() = State::default();
    }

    #[test]
    fn a_panel_fades_in_rather_than_appearing_whole() {
        let _pin = crate::motion::test_support::pin(true);
        let c = ctx();
        reset();
        c.run_ui(egui::RawInput::default(), |ui| {
            let t = enter(ui, "explorer");
            assert!(t < 1.0, "the first frame must not be fully opaque, got {t}");
            assert!(entering("explorer"));
        })
        .drop_without_applying_deltas();
        reset();
    }

    #[test]
    fn motion_off_is_immediate_and_keeps_no_state() {
        let _pin = crate::motion::test_support::pin(false);
        let c = ctx();
        reset();
        c.run_ui(egui::RawInput::default(), |ui| {
            assert_eq!(enter(ui, "output"), 1.0);
        })
        .drop_without_applying_deltas();
        tick(&c, &live(&[]), |_| None);
        let s = state_lock();
        assert!(s.entered.is_empty());
        assert!(s.ghosts.is_empty());
        reset();
    }

    #[test]
    fn a_background_tab_is_not_treated_as_closed() {
        let _pin = crate::motion::test_support::pin(true);
        let c = ctx();
        reset();
        // Drawn once, then not drawn — but still docked, so it is a tab switch.
        c.run_ui(egui::RawInput::default(), |ui| {
            enter(ui, "toolbox");
        })
        .drop_without_applying_deltas();
        tick(&c, &live(&["toolbox"]), |_| panic!("a docked panel must keep its cache"));
        assert!(state_lock().ghosts.is_empty(), "no ghost for a tab switch");
        reset();
    }

    #[test]
    fn a_closed_panel_gets_one_ghost_and_then_stops() {
        let _pin = crate::motion::test_support::pin(true);
        let c = ctx();
        reset();
        c.run_ui(egui::RawInput::default(), |ui| {
            enter(ui, "asset_manager");
        })
        .drop_without_applying_deltas();
        // One tick with the panel still docked commits it as "seen"; the next
        // one, with it gone from the dock, is what closes it.
        tick(&c, &live(&["asset_manager"]), |_| None);
        tick(&c, &live(&[]), |_| None);
        assert_eq!(state_lock().ghosts.len(), 1);
        // Past the exit it is gone, and the record does not leak.
        state_lock().ghosts[0].at =
            Instant::now() - std::time::Duration::from_secs_f32(OUT + 0.05);
        tick(&c, &live(&[]), |_| None);
        let s = state_lock();
        assert!(s.ghosts.is_empty());
        assert!(s.places.is_empty());
        reset();
    }

    #[test]
    fn the_real_snapshot_is_preferred_over_chrome() {
        let _pin = crate::motion::test_support::pin(true);
        let c = ctx();
        reset();
        let mut layer = None;
        c.run_ui(egui::RawInput::default(), |ui| {
            enter(ui, "explorer");
            layer = Some(ui.layer_id());
        })
        .drop_without_applying_deltas();
        let layer = layer.expect("the panel drew a layer");
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(8.0));
        let shape = ClippedShape { clip_rect: rect, shape: egui::Shape::rect_filled(rect, 0.0, Color32::WHITE) };
        tick(&c, &live(&["explorer"]), |_| None);
        // `FnMut`, so the shape is cloned rather than moved out of the capture.
        tick(&c, &live(&[]), |key| {
            assert_eq!(key, "explorer");
            Some((layer, vec![shape.clone()]))
        });
        let s = state_lock();
        assert_eq!(s.ghosts.len(), 1);
        assert!(s.ghosts[0].shapes.is_some(), "the panel's own paint must be used");
        reset();
    }

    #[test]
    fn the_exit_is_shorter_than_the_entrance() {
        assert!(OUT < IN, "leaving should feel decisive");
        assert!(OUT > 0.1, "too short to read as motion");
    }

    /// A panel dragged into a floating window keeps drawing every frame while
    /// its key stays in `live` (`app::live_panel_keys` counts floating windows,
    /// not just the dock). It must finish its entrance and never be ghosted.
    #[test]
    fn a_floating_panel_finishes_its_entrance_and_never_ghosts() {
        let _pin = crate::motion::test_support::pin(true);
        let c = ctx();
        reset();
        let open = live(&["explorer"]);
        for frame in 0..8 {
            c.run_ui(egui::RawInput::default(), |ui| {
                enter(ui, "explorer");
            })
            .drop_without_applying_deltas();
            tick(&c, &open, |_| panic!("a floating panel must keep its cache"));
            let s = state_lock();
            assert!(s.ghosts.is_empty(), "frame {frame}: a floating panel is not closing");
            assert!(
                s.entered.contains_key("explorer"),
                "frame {frame}: the entrance ramp must not restart"
            );
        }
        // Let the ramp's time pass: the body ends fully opaque rather than stuck
        // near FLOOR, which is what made a floating Explorer look empty.
        state_lock().entered.insert(
            "explorer",
            Instant::now() - std::time::Duration::from_secs_f32(IN + 0.05),
        );
        let mut t = 0.0;
        c.run_ui(egui::RawInput::default(), |ui| {
            t = enter(ui, "explorer");
        })
        .drop_without_applying_deltas();
        assert!(opacity(t) > 0.99, "a settled floating panel is opaque, got {}", opacity(t));
        assert!(!entering("explorer"));
        reset();
    }

    /// The failure mode the fix removes, kept as a contract test: a key missing
    /// from `live` is *closed*, so redrawing it every frame stacks one ghost per
    /// frame — the "multiplied" trailing copies seen while dragging a window.
    /// The cure belongs in the `live` set, not in suppressing ghosts here.
    #[test]
    fn a_key_missing_from_live_ghosts_once_per_frame() {
        let _pin = crate::motion::test_support::pin(true);
        let c = ctx();
        reset();
        let frames = 6;
        for _ in 0..frames {
            c.run_ui(egui::RawInput::default(), |ui| {
                enter(ui, "explorer");
            })
            .drop_without_applying_deltas();
            tick(&c, &live(&[]), |_| None);
            // This test is about accumulation, not expiry (covered above), so
            // keep every ghost young however slow the host running it is.
            let mut s = state_lock();
            for g in &mut s.ghosts {
                g.at = Instant::now();
            }
        }
        let s = state_lock();
        assert_eq!(
            s.ghosts.len(),
            frames - 1,
            "the first frame has no previous paint to fade"
        );
        reset();
    }
}
