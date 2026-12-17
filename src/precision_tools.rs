//! Precise-input math for the touch-first Nudge / Align / Array / Mirror
//! cards (`src/precision_ui.rs`): px↔UDim conversion, the GUI px grid, 2D
//! align/distribute and axis mirroring, kept free of `Editor` so every rule
//! is unit-tested without a viewport.
//!
//! The px rules here are the same ones the 2D drag path uses
//! (`apply_udim_delta` moved out of `src/viewport.rs`), so a Nudge tap and a
//! finger drag always land on identical values.

use egui::{Rect, Vec2};
use rbx_dom_weak::types::UDim;

/// One grid step of the UI tab's Snap (0 / 2 / 4 / 8 / 16 px).
pub fn snap_px(v: f32, grid: f32) -> f32 {
    if grid <= 0.0 {
        v
    } else {
        (v / grid).round() * grid
    }
}

/// A screen-px delta → the `UDim` that moves the axis by exactly that many
/// screen px. A scale-only axis moves by `delta / parent` (whole fractions of
/// the parent), an offset axis by `delta / ui_scale` rounded to whole local
/// px — the rule the GUI drag has always used, now shared with the Nudge card.
pub fn apply_udim_delta(orig: UDim, delta_px: f32, parent_px: f32, ui_scale: f32) -> UDim {
    if orig.scale.abs() > 1e-4 && orig.offset == 0 && parent_px > 1.0 {
        UDim::new(orig.scale + delta_px / parent_px, 0)
    } else {
        let local_px = delta_px / ui_scale.max(1e-3);
        UDim::new(orig.scale, orig.offset + local_px.round() as i32)
    }
}

/// What a Nudge row shows for one axis: the visual position contribution in
/// screen px (the inverse of [`apply_udim_delta`]'s branch choice), so typing
/// a target px and applying `target − udim_px` lands exactly on it.
pub fn udim_px(u: UDim, parent_px: f32, ui_scale: f32) -> f32 {
    if u.scale.abs() > 1e-4 && u.offset == 0 && parent_px > 1.0 {
        u.scale * parent_px
    } else {
        u.offset as f32 * ui_scale
    }
}

/// Alignment targets for a multi-selection: deltas that move each box's edge
/// onto the union of the selection (align to the selection, as design tools do).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    CenterH,
    Right,
    Top,
    CenterV,
    Bottom,
}

pub const ALIGN_LABELS: [(&str, Align); 6] = [
    ("L", Align::Left),
    ("C", Align::CenterH),
    ("R", Align::Right),
    ("T", Align::Top),
    ("M", Align::CenterV),
    ("B", Align::Bottom),
];

/// Screen-px move for each box under `align` (same order as `boxes`).
pub fn align_deltas(boxes: &[Rect], align: Align) -> Vec<Vec2> {
    if boxes.is_empty() {
        return Vec::new();
    }
    let union = boxes.iter().copied().fold(boxes[0], |a, b| a.union(b));
    boxes
        .iter()
        .map(|b| match align {
            Align::Left => Vec2::new(union.min.x - b.min.x, 0.0),
            Align::CenterH => Vec2::new(union.center().x - b.center().x, 0.0),
            Align::Right => Vec2::new(union.max.x - b.max.x, 0.0),
            Align::Top => Vec2::new(0.0, union.min.y - b.min.y),
            Align::CenterV => Vec2::new(0.0, union.center().y - b.center().y),
            Align::Bottom => Vec2::new(0.0, union.max.y - b.max.y),
        })
        .collect()
}

/// Equal-gap distribution: the first and last boxes stay put, the ones
/// between them get equal white space (the "space between" behaviour touch
/// layouts need for lists and toolbars). Needs ≥ 3 boxes; fewer return zeros.
pub fn distribute_deltas(boxes: &[Rect], horizontal: bool) -> Vec<Vec2> {
    let n = boxes.len();
    if n < 3 {
        return vec![Vec2::ZERO; n];
    }
    let key = |b: &Rect| if horizontal { b.min.x } else { b.min.y };
    let size = |b: &Rect| {
        if horizontal {
            b.width()
        } else {
            b.height()
        }
    };
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| key(&boxes[a]).partial_cmp(&key(&boxes[b])).unwrap());
    let first = order[0];
    let last = order[n - 1];
    let span_end = if horizontal {
        boxes[last].max.x
    } else {
        boxes[last].max.y
    };
    let span_start = key(&boxes[first]);
    let total: f32 = order.iter().map(|&i| size(&boxes[i])).sum();
    let gap = (span_end - span_start - total) / (n as f32 - 1.0);
    let mut out = vec![Vec2::ZERO; n];
    let mut cursor = span_start;
    for (k, &i) in order.iter().enumerate() {
        if k > 0 && k < n - 1 {
            let target = cursor + gap;
            let delta = target - key(&boxes[i]);
            out[i] = if horizontal {
                Vec2::new(delta, 0.0)
            } else {
                Vec2::new(0.0, delta)
            };
            cursor = target + size(&boxes[i]);
        } else {
            cursor = key(&boxes[i]) + size(&boxes[i]);
        }
    }
    out
}

/// Reflection axis for Mirror (0 = X, 1 = Y, 2 = Z).
pub const MIRROR_AXES: [&str; 3] = ["X", "Y", "Z"];

// The reflection math lives in rustudio-core so `Document::duplicate_mirrored`
// (one undo step for the whole Mirror) and this card share it exactly.
pub use rustudio_core::math::{mirror_orientation, mirror_pos};

/// Device frames for the UI tab's Device preview (label, width, height).
pub const DEVICES: [(&str, u32, u32); 4] = [
    ("Phone portrait", 1080, 2400),
    ("Phone landscape", 2400, 1080),
    ("Tablet", 1600, 2560),
    ("HD", 1280, 720),
];

/// The aspect-fit frame for `device` inside `viewport` (centred, padded).
pub fn device_frame(viewport: Rect, device: usize) -> Option<Rect> {
    let &(_, w, h) = DEVICES.get(device)?;
    if viewport.width() < 40.0 || viewport.height() < 40.0 {
        return None;
    }
    let aspect = w as f32 / h as f32;
    let avail = viewport.shrink(10.0);
    let (fw, fh) = if avail.width() / avail.height() > aspect {
        (avail.height() * aspect, avail.height())
    } else {
        (avail.width(), avail.width() / aspect)
    };
    Some(Rect::from_center_size(viewport.center(), Vec2::new(fw, fh)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    fn r(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1))
    }

    #[test]
    fn udim_delta_matches_the_drag_rules() {
        // Offset axis: whole local px, scaled by ui_scale.
        let u = apply_udim_delta(UDim::new(0.0, 10), 5.0, 800.0, 1.0);
        assert_eq!((u.scale, u.offset), (0.0, 15));
        let u = apply_udim_delta(UDim::new(0.0, 10), 5.0, 800.0, 2.0);
        assert_eq!((u.scale, u.offset), (0.0, 13)); // 10 + round(5/2)
        // Scale-only axis: fractions of the parent.
        let u = apply_udim_delta(UDim::new(0.5, 0), 10.0, 200.0, 1.0);
        assert!((u.scale - 0.55).abs() < 1e-6 && u.offset == 0);
        // Mixed axis behaves as an offset axis (same as the drag).
        let u = apply_udim_delta(UDim::new(0.25, 8), 4.0, 400.0, 1.0);
        assert!((u.scale - 0.25).abs() < 1e-6 && u.offset == 12);
    }

    #[test]
    fn udim_px_round_trips_through_a_nudge() {
        for (u, parent, ui) in [
            (UDim::new(0.0, 12), 800.0, 1.5),
            (UDim::new(0.3, 0), 640.0, 1.0),
            (UDim::new(0.0, -7), 500.0, 2.0),
        ] {
            let px = udim_px(u, parent, ui);
            let target = px + 9.0;
            let moved = apply_udim_delta(u, target - px, parent, ui);
            let after = udim_px(moved, parent, ui);
            assert!((after - target).abs() <= ui.max(1.0) + 0.5, "{u:?} → {after} vs {target}");
        }
    }

    #[test]
    fn snap_px_keeps_whole_steps_and_passes_zero_grid() {
        assert_eq!(snap_px(3.6, 4.0), 4.0);
        assert_eq!(snap_px(-1.0, 4.0), 0.0);
        assert_eq!(snap_px(7.5, 0.0), 7.5); // off
        assert_eq!(snap_px(1.24, 2.0), 2.0);
    }

    #[test]
    fn align_moves_edges_onto_the_selection_union() {
        let boxes = [r(0.0, 0.0, 10.0, 10.0), r(20.0, 5.0, 30.0, 15.0)];
        let d = align_deltas(&boxes, Align::Left);
        assert_eq!(d[0], Vec2::ZERO);
        assert_eq!(d[1], Vec2::new(-20.0, 0.0));
        let d = align_deltas(&boxes, Align::Right);
        assert_eq!(d[0], Vec2::new(20.0, 0.0));
        assert_eq!(d[1], Vec2::ZERO);
        let d = align_deltas(&boxes, Align::CenterH);
        assert_eq!(d[0], Vec2::new(10.0, 0.0));
        assert_eq!(d[1], Vec2::new(-10.0, 0.0));
        let d = align_deltas(&boxes, Align::Top);
        assert_eq!(d[1], Vec2::new(0.0, -5.0));
        let d = align_deltas(&boxes, Align::Bottom);
        assert_eq!(d[0], Vec2::new(0.0, 5.0));
        let d = align_deltas(&boxes, Align::CenterV);
        assert_eq!(d[0], Vec2::new(0.0, 2.5));
        assert_eq!(d[1], Vec2::new(0.0, -2.5));
    }

    #[test]
    fn distribute_spaces_equal_gaps_and_pins_the_ends() {
        let boxes = [r(0.0, 0.0, 10.0, 10.0), r(20.0, 0.0, 30.0, 10.0), r(100.0, 0.0, 110.0, 10.0)];
        let d = distribute_deltas(&boxes, true);
        assert_eq!(d[0], Vec2::ZERO);
        assert_eq!(d[2], Vec2::ZERO);
        // span 0..110, sizes 30 → free 80 → gap 40 → second starts at 50.
        assert_eq!(d[1], Vec2::new(30.0, 0.0));
        // Vertical behaves the same on y (same sizes, same gap).
        let boxes = [r(0.0, 0.0, 10.0, 10.0), r(0.0, 20.0, 10.0, 30.0), r(0.0, 100.0, 10.0, 110.0)];
        let d = distribute_deltas(&boxes, false);
        assert_eq!(d[1], Vec2::new(0.0, 30.0));
        // Two boxes have nothing to distribute.
        let d = distribute_deltas(&boxes[..2], true);
        assert_eq!(d, vec![Vec2::ZERO; 2]);
    }

    #[test]
    fn mirror_twice_returns_the_original() {
        let c = Vec3::new(3.0, -2.0, 7.0);
        for p in [Vec3::ZERO, Vec3::new(1.0, 2.0, 3.0), c] {
            for axis in 0..3 {
                let m = mirror_pos(mirror_pos(p, axis, c), axis, c);
                assert!((m - p).length() < 1e-5, "pos roundtrip axis {axis}: {m} vs {p}");
            }
        }
        for ori in [[30.0, 40.0, 50.0], [0.0, 0.0, 0.0], [-12.5, 7.5, 179.0], [90.0, 0.0, 0.0]] {
            for axis in 0..3 {
                let twice = mirror_orientation(mirror_orientation(ori, axis), axis);
                for i in 0..3 {
                    let a = ((ori[i] - twice[i] + 180.0).rem_euclid(360.0) - 180.0).abs();
                    assert!(a < 0.05, "ori roundtrip axis {axis}: {ori:?} → {twice:?}");
                }
            }
        }
    }

    #[test]
    fn mirror_flips_the_right_axis_only() {
        // Across the Y plane through the origin: y negates, x and z stay —
        // the plane a "Mirror across Y" duplicates through.
        let m = mirror_pos(Vec3::new(2.0, 5.0, -3.0), 1, Vec3::ZERO);
        assert!((m - Vec3::new(2.0, -5.0, -3.0)).length() < 1e-6);
        // A yaw of 90° mirrored across X becomes yaw −90°.
        let o = mirror_orientation([0.0, 90.0, 0.0], 0);
        assert!((o[1] + 90.0).abs() < 0.05, "{o:?}");
    }

    #[test]
    fn device_frame_fits_the_requested_aspect() {
        let vp = r(0.0, 0.0, 1000.0, 600.0);
        let f = device_frame(vp, 0).unwrap(); // 1080×2400 portrait
        let want = 1080.0 / 2400.0;
        assert!((f.width() / f.height() - want).abs() < 1e-4);
        assert!(vp.contains_rect(f));
        let f = device_frame(vp, 1).unwrap(); // landscape
        let want = 2400.0 / 1080.0;
        assert!((f.width() / f.height() - want).abs() < 1e-4);
        assert!(device_frame(vp, 99).is_none());
    }
}
