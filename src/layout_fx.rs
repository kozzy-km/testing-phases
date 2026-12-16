//! Smoothly animated sizes for chrome that is measured from its content.
//!
//! A `Panel::top` sized by its contents changes height the instant its contents
//! change. Switching the ribbon from Script to UI swaps a row of small buttons
//! for a taller one, so the whole header snapped to a new height and everything
//! below it jumped with it. The same happens to any bar whose height depends on
//! which tab or selection is showing.
//!
//! This keeps one smoothed height per key. The caller measures its natural
//! height each frame and reports it; the panel is drawn at the smoothed value,
//! which chases the target over about a fifth of a second. Growth and shrink are
//! both animated, and the content is clipped to the panel while it travels.
//!
//! With **Interface animations off** the reported height is used directly.

use std::collections::HashMap;
use std::time::Instant;

use egui::{Context, Id};

/// Time constant of the chase: smaller is snappier.
const TAU: f32 = 0.055;
/// Below this many points of difference the height is considered settled.
const EPS: f32 = 0.35;

/// H5: round a natural height up to the chrome grid, so two tabs whose rows
/// differ by a few points ask for the *same* bar height and the 3D viewport
/// never resizes between them. See `mech::CHROME_HEIGHT_STEP`.
fn quantize(natural: f32) -> f32 {
    if !natural.is_finite() || natural <= 0.0 {
        return natural;
    }
    let step = rustudio_core::mech::CHROME_HEIGHT_STEP;
    (natural / step).ceil() * step
}

#[derive(Clone, Copy)]
struct Size {
    shown: f32,
    at: Instant,
}

static SIZES: std::sync::OnceLock<std::sync::Mutex<HashMap<Id, Size>>> = std::sync::OnceLock::new();

/// Process-global storage for the chrome-size chase (was a thread_local to
/// stay off `pthread_key_create`; the UI runs on one thread and a poisoned
/// lock just means the panel draws at its current smoothed height, so it
/// recovers instead of panicking).
fn sizes_lock() -> std::sync::MutexGuard<'static, HashMap<Id, Size>> {
    SIZES.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// The height to draw at this frame, or `None` on the first frame so the panel
/// can measure itself naturally before anything is forced.
pub fn height(ctx: &Context, key: impl egui::AsId) -> Option<f32> {
    if !crate::motion::enabled() {
        return None;
    }
    let id = Id::new(("rforge_layout_h", key));
    {
        let mut map = sizes_lock();
        if map.len() > 64 {
            map.retain(|_, v| v.at.elapsed().as_secs() < 60);
        }
        map.get(&id).map(|v| v.shown)
    }
}

/// Report the height the content actually wants, in points, including the
/// panel's own margins. Advances the chase and asks for the next frame while it
/// is still travelling.
pub fn report_height(ctx: &Context, key: impl egui::AsId, natural: f32) {
    let natural = quantize(natural);
    let id = Id::new(("rforge_layout_h", key));
    let anim = crate::motion::enabled();
    let dt = ctx.input(|i| i.stable_dt).clamp(0.0, 0.05);
    let now = Instant::now();
    let settling = 'settling: {
        let mut map = sizes_lock();
        let entry = map.entry(id).or_insert(Size { shown: natural, at: now });
        entry.at = now;
        if !anim {
            entry.shown = natural;
            break 'settling false;
        }
        if (entry.shown - natural).abs() <= EPS {
            entry.shown = natural;
            break 'settling false;
        }
        entry.shown = crate::motion::chase(entry.shown, natural, dt, TAU);
        true
    };
    if settling {
        ctx.request_repaint();
        // A chrome height chase moves the dock but not the world: let the
        // viewport rest on its cached texture, and let docked panels use their
        // single-tessellation resize path rather than capturing every frame.
        crate::motion::mark_layout_anim(ctx);
    }
}

/// Forget a key, so a bar that comes back measures itself fresh.
pub fn forget(key: impl egui::AsId) {
    let id = Id::new(("rforge_layout_h", key));
    sizes_lock().remove(&id);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// H5: two ribbon tabs whose rows differ by a few points must ask for the
    /// same bar height, because a one-pixel viewport resize makes
    /// `ensure_target` rebuild every scene texture and bind group.
    #[test]
    fn near_equal_heights_collapse_to_one_chrome_height() {
        let step = rustudio_core::mech::CHROME_HEIGHT_STEP;
        assert!(step > 1.0, "a one-point grid would collapse nothing");
        // A row of small buttons vs a slightly taller one.
        assert_eq!(quantize(61.0), quantize(63.5));
        // Rounding is *up*, so the bucket that maps to a grid line is the one
        // *below* it: (64 - step, 64]. 64 and 79 are deliberately in DIFFERENT
        // buckets -- that is the case H5 does not fix.
        assert_eq!(quantize(64.0 - step + 1.0), quantize(64.0));
        assert_ne!(quantize(64.0), quantize(64.0 + step - 1.0));
        // Rounding is *up*, so the content always fits inside the bar.
        assert!(quantize(65.0) >= 65.0);
        assert!(quantize(65.0) - 65.0 < step);
        // Exactly on the grid is left alone.
        assert_eq!(quantize(step * 4.0), step * 4.0);
        // A genuinely taller tab still gets its own height.
        assert!(quantize(61.0) < quantize(61.0 + step * 2.0));
    }

    #[test]
    fn quantizing_leaves_nonsense_heights_alone() {
        assert_eq!(quantize(0.0), 0.0);
        assert_eq!(quantize(-4.0), -4.0);
        assert!(quantize(f32::NAN).is_nan());
        assert_eq!(quantize(f32::INFINITY), f32::INFINITY);
    }

    /// The chase must settle on the quantized value, so a tab switch inside one
    /// bucket reports "settled" and never marks a UI-animation frame.
    #[test]
    fn a_switch_inside_one_bucket_does_not_animate() {
        let _pin = crate::motion::test_support::pin(true);
        let c = ctx();
        forget("h5_test_bar");
        report_height(&c, "h5_test_bar", 61.0);
        for _ in 0..200 {
            report_height(&c, "h5_test_bar", 61.0);
        }
        let settled = height(&c, "h5_test_bar").expect("a height after the first report");
        assert_eq!(settled, quantize(61.0));
        // The other tab's row is a couple of points taller: same bucket, so the
        // shown height does not move at all.
        report_height(&c, "h5_test_bar", 63.5);
        assert_eq!(height(&c, "h5_test_bar"), Some(settled));
        forget("h5_test_bar");
    }

    fn ctx() -> Context {
        let c = Context::default();
        c.begin_pass(egui::RawInput::default());
        c
    }

    #[test]
    fn the_first_frame_measures_itself() {
        let _pin = crate::motion::test_support::pin(true);
        let c = ctx();
        forget("first");
        assert_eq!(height(&c, "first"), None);
        report_height(&c, "first", 40.0);
        // H5: the bar is drawn on the chrome grid, rounded up so the content
        // still fits. See `quantize`.
        assert_eq!(height(&c, "first"), Some(quantize(40.0)));
        forget("first");
    }

    #[test]
    fn a_height_change_is_chased_not_snapped() {
        let _pin = crate::motion::test_support::pin(true);
        let c = ctx();
        forget("chase");
        report_height(&c, "chase", 40.0);
        report_height(&c, "chase", 64.0);
        let h = height(&c, "chase").unwrap();
        assert!(h > 40.0 && h < 64.0, "should be between, got {h}");
        forget("chase");
    }

    #[test]
    fn shrinking_is_animated_too() {
        let _pin = crate::motion::test_support::pin(true);
        let c = ctx();
        forget("shrink");
        report_height(&c, "shrink", 64.0);
        report_height(&c, "shrink", 40.0);
        let h = height(&c, "shrink").unwrap();
        assert!(h < 64.0 && h > 40.0, "should be between, got {h}");
        forget("shrink");
    }

    #[test]
    fn motion_off_uses_the_measured_height_at_once() {
        let c = ctx();
        forget("off");
        {
            let _pin = crate::motion::test_support::pin(true);
            report_height(&c, "off", 40.0);
        }
        {
            let _pin = crate::motion::test_support::pin(false);
            assert_eq!(height(&c, "off"), None, "no forced height at all");
            report_height(&c, "off", 64.0);
        }
        {
            let _pin = crate::motion::test_support::pin(true);
            assert_eq!(height(&c, "off"), Some(64.0));
        }
        forget("off");
    }
}
