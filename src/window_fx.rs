//! Entrance and exit motion for the Studio's floating windows.
//!
//! `egui::Window` appears and disappears instantly. Most of the Studio's panels
//! (Find, Object Browser, Tag Editor, Settings, the tool windows) had no motion
//! at all, and the ones that did only animated *in*: closing one made it vanish
//! between two frames, which is what makes a UI feel cheap.
//!
//! The trick here is that closing does not stop drawing. When the owner says a
//! window is gone, this keeps rendering it for [`EXIT`] seconds with interaction
//! switched off and the opacity falling, so the **real content** fades out
//! instead of a grey ghost of its title bar. Only after that does it stop.
//!
//! ```ignore
//! // live = the owner's own "is open" flag
//! window_fx::show(ctx, ("tool", panel.key()), live, win, |ui| panel_ui(ui));
//! ```
//!
//! Everything is gated on `crate::motion`, so **Interface animations off** makes
//! both directions instant and allocates nothing.

use std::collections::HashMap;
use std::time::Instant;

use egui::{Context, Id, InnerResponse, Pos2, Rect, Ui, Window};

/// How long a closed window keeps drawing while it fades.
pub const EXIT: f32 = 0.22;
/// How far a window travels on its way in / out, in points.
const RISE: f32 = 9.0;
const SINK: f32 = 5.0;

struct State {
    /// When the window last went from absent to present.
    opened_at: Instant,
    /// Set the frame the owner said it closed.
    closing_at: Option<Instant>,
    /// The window's own position, without any animation offset. Kept separately
    /// so the offset can never feed back into it and drift the window away.
    base: Option<Pos2>,
    /// When this key was last asked about, so abandoned entries can be dropped.
    seen_at: Instant,
    /// The window's own egui id, remembered from the response so the next frame
    /// can tell whether a finger is dragging it.
    drag_id: Option<Id>,
}

static STATES: std::sync::OnceLock<std::sync::Mutex<HashMap<Id, State>>> = std::sync::OnceLock::new();

/// Process-global storage for the floating-window animation state (was a
/// thread_local to stay off `pthread_key_create`; the UI runs on one thread and
/// a poisoned lock just means one stale animation frame, so it recovers
/// instead of panicking).
fn states_lock() -> std::sync::MutexGuard<'static, HashMap<Id, State>> {
    STATES.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// What the caller should do with the window this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    /// Not shown at all.
    Absent,
    /// Present, possibly still animating in.
    Live,
    /// The owner closed it; drawing the fade-out. Interaction is off.
    Closing,
}

/// Advance the state machine for `key` and report what to draw.
///
/// Exposed separately from [`show`] because the Area-based popups (Insert
/// Object, the colour pickers) drive their own geometry and only need the
/// timing.
pub fn phase(ctx: &Context, key: impl egui::AsId, live: bool) -> (Phase, f32) {
    let id = Id::new(("rforge_window_fx", key));
    let now = Instant::now();
    let anim = crate::motion::enabled();
    {
        let mut map = states_lock();
        // Drop entries nothing has asked about for a while, so a long session
        // does not accumulate one record per window ever opened.
        if map.len() > 64 {
            map.retain(|_, s| now.duration_since(s.seen_at).as_secs() < 30);
        }
        if live {
            let s = map.entry(id).or_insert(State {
                opened_at: now,
                closing_at: None,
                base: None,
                seen_at: now,
                drag_id: None,
            });
            if s.closing_at.take().is_some() {
                // Reopened mid-fade: start the entrance again from scratch.
                s.opened_at = now;
                s.base = None;
            }
            s.seen_at = now;
            let t = crate::motion::progress(s.opened_at.elapsed().as_secs_f32(), crate::motion::WINDOW);
            if t < 1.0 {
                // egui is reactive: without this the entrance would advance only
                // when something else happened to schedule a frame.
                ctx.request_repaint();
                // The world is not changing while the surface springs in:
                // let the viewport reuse its cached scene texture instead of
                // re-rendering every frame.
                crate::motion::mark_ui_anim(ctx);
            }
            return (Phase::Live, t);
        }
        let Some(s) = map.get_mut(&id) else {
            return (Phase::Absent, 0.0);
        };
        s.seen_at = now;
        if !anim {
            map.remove(&id);
            return (Phase::Absent, 0.0);
        }
        let at = *s.closing_at.get_or_insert_with(Instant::now);
        let elapsed = at.elapsed().as_secs_f32();
        if elapsed >= EXIT {
            map.remove(&id);
            return (Phase::Absent, 0.0);
        }
        // The exit is the whole point of this module, and it is driven by an
        // Instant rather than egui's animation map, so it has to ask for its own
        // frames. Without this the fade froze at its first value and the surface
        // only vanished when the next touch happened to schedule a frame: the
        // "first tap does nothing, tapping anywhere closes it" bug.
        ctx.request_repaint();
        // The world is not changing while the surface fades out: let the
        // viewport reuse its cached scene texture instead of re-rendering
        // every frame.
        crate::motion::mark_ui_anim(ctx);
        (Phase::Closing, crate::motion::ease_out(elapsed / EXIT))
    }
}

/// Opacity for a phase, shared by callers that drive their own geometry (the
/// full-screen Settings dialog, the Area-based popups) instead of using [`show`].
pub fn opacity(phase: Phase, t: f32) -> f32 {
    match phase {
        Phase::Live => 0.12 + 0.88 * t.clamp(0.0, 1.0),
        Phase::Closing => 1.0 - t.clamp(0.0, 1.0),
        Phase::Absent => 0.0,
    }
}

/// The animation offset for a window this frame, given its un-offset position.
/// `None` while the window is being dragged, so the motion never fights a finger.
fn offset(ctx: &Context, id: Id, phase: Phase, t: f32) -> f32 {
    let dragging = states_lock()
        .get(&id)
        .and_then(|s| s.drag_id)
        .is_some_and(|wid| ctx.is_being_dragged(wid));
    if dragging {
        return 0.0;
    }
    match phase {
        Phase::Live => RISE * (1.0 - t),
        Phase::Closing => SINK * t,
        Phase::Absent => 0.0,
    }
}

/// Show `win` with an entrance and an exit animation.
///
/// `live` is the owner's own open flag. Keep calling this every frame even when
/// it is false: that is what lets the exit play. Returns `None` once the window
/// is genuinely gone.
pub fn show<R>(
    ctx: &Context,
    key: impl egui::AsId + Copy,
    live: bool,
    win: Window<'_>,
    contents: impl FnOnce(&mut Ui) -> R,
) -> Option<InnerResponse<R>> {
    let (ph, t) = phase(ctx, key, live);
    if ph == Phase::Absent {
        return None;
    }
    let id = Id::new(("rforge_window_fx", key));
    let mut opacity = 1.0f32;
    // Size must not depend on the soft keyboard: egui clamps a window to its
    // constrain rect and *persists* the result, so constraining to the
    // keyboard-shrunk content rect left windows permanently smaller
    // (src/ui_bounds.rs).
    let mut win = win.constrain_to(crate::ui_bounds::window_rect(ctx));
    match ph {
        Phase::Live => {
            if t < 1.0 {
                opacity = 0.12 + 0.88 * t;
            }
        }
        Phase::Closing => {
            opacity = 1.0 - t;
            // No clicks, no drags, no close button while it leaves.
            win = win.interactable(false);
        }
        Phase::Absent => unreachable!(),
    }

    // Position offset, applied against the remembered base so it cannot drift.
    let base = states_lock().get(&id).and_then(|s| s.base);
    let dy = offset(ctx, id, ph, t);
    if let Some(b) = base {
        if dy.abs() > 0.05 {
            win = win.current_pos(b + egui::vec2(0.0, dy));
        } else {
            win = win.current_pos(b);
        }
    }

    let resp = win.show(ctx, |ui| {
        if opacity < 1.0 {
            ui.multiply_opacity(opacity);
        }
        contents(ui)
    });

    if let Some(r) = &resp {
        // This module owns the exit; the layer-wide fader must not double it.
        crate::exit_fx::handled(r.response.layer_id);
        let rect: Rect = r.response.rect;
        {
            let mut map = states_lock();
            if let Some(s) = map.get_mut(&id) {
                s.drag_id = Some(r.response.id);
                // Only trust the rendered position as the base once no offset is
                // being applied, otherwise the offset would compound each frame.
                // A drag always wins: follow the finger even mid-entrance.
                let dragging = s.drag_id.is_some_and(|wid| ctx.is_being_dragged(wid));
                if dy.abs() <= 0.05 || s.base.is_none() || dragging {
                    s.base = Some(rect.min);
                }
            }
        }
    }
    // egui's Window::show nests an Option for the collapsed case: the outer one
    // is "not drawn at all", the inner one "drawn, but rolled up". Callers here
    // only care about the content, so flatten it.
    resp.and_then(|r| {
        r.inner.map(|inner| InnerResponse { inner, response: r.response })
    })
}

/// True while `key` is still on screen (live or fading). Useful for callers that
/// keep touch-blocking rects or a "window is open" count.
pub fn is_present(key: impl egui::AsId) -> bool {
    let id = Id::new(("rforge_window_fx", key));
    states_lock().contains_key(&id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Context {
        Context::default()
    }

    #[test]
    fn a_window_that_was_never_open_is_absent() {
        let _pin = crate::motion::test_support::pin(true);
        let c = ctx();
        assert_eq!(phase(&c, "never", false).0, Phase::Absent);
        assert!(!is_present("never"));
    }

    #[test]
    fn closing_keeps_drawing_then_stops() {
        let _pin = crate::motion::test_support::pin(true);
        let c = ctx();
        let key = "closing_keeps_drawing";
        assert_eq!(phase(&c, key, true).0, Phase::Live);
        assert!(is_present(key));
        let (ph, t) = phase(&c, key, false);
        assert_eq!(ph, Phase::Closing, "the exit must get a chance to play");
        assert!(t < 1.0);
        // Past the exit window it is really gone.
        {
            let id = Id::new(("rforge_window_fx", key));
            states_lock().get_mut(&id).unwrap().closing_at =
                Some(Instant::now() - std::time::Duration::from_secs_f32(EXIT + 0.05));
        }
        assert_eq!(phase(&c, key, false).0, Phase::Absent);
        assert!(!is_present(key), "the record must not leak");
    }

    #[test]
    fn reopening_mid_fade_restarts_the_entrance() {
        let _pin = crate::motion::test_support::pin(true);
        let c = ctx();
        let key = "reopening_mid_fade";
        phase(&c, key, true);
        phase(&c, key, false);
        let (ph, t) = phase(&c, key, true);
        assert_eq!(ph, Phase::Live);
        assert!(t < 0.5, "entrance should have restarted, got {t}");
        let id = Id::new(("rforge_window_fx", key));
        assert!(states_lock().get(&id).unwrap().closing_at.is_none());
    }

    #[test]
    fn motion_off_makes_closing_instant() {
        let _pin = crate::motion::test_support::pin(false);
        let c = ctx();
        let key = "motion_off_instant";
        phase(&c, key, true);
        assert_eq!(phase(&c, key, false).0, Phase::Absent);
        assert!(!is_present(key));
    }

    #[test]
    fn the_exit_is_shorter_than_the_entrance() {
        // Leaving should feel decisive; arriving may take a beat longer.
        assert!(EXIT < crate::motion::WINDOW);
        assert!(EXIT > 0.1, "too short to read as motion");
    }
}
