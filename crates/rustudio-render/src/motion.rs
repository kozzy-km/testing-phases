//! Camera motion, screen-space: the perceptual layer's sense organ.
//!
//! The frame-rate governors (`quality`) react to frame time. The perceptual
//! layer will react to *how fast the image is moving*: motion masks detail the
//! eye would otherwise catch, and an editor that is orbiting at 200°/s is not
//! a still scene whose pops and stair-steps should be graded. This module is
//! the input for that policy; see docs/PERF_AUDIT.md §20.
//!
//! It is deliberately CPU-only math on camera transforms the renderer already
//! has — no readback, no new buffers, nothing to synchronise.

use glam::Vec3;

/// One frame's worth of camera motion, all per second.
///
/// The first frame after a [`CameraMotion`] is created or [`CameraMotion::rebase`]
/// is called reports zeros: there is no baseline to diff against.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MotionSample {
    /// World units per second the camera travelled.
    pub translation_speed: f32,
    /// Radians per second the camera's facing rotated.
    pub angular_speed: f32,
}

impl MotionSample {
    /// How fast the whole frame smears for a given field of view and viewport
    /// height, in pixels per second. A rotating camera translates every pixel
    /// of the image at this rate regardless of depth, which is why it is the
    /// number motion-based policies should threshold first: a fast orbit
    /// hides pops everywhere, near and far alike.
    ///
    /// Returns zero for degenerate inputs (non-finite, zero viewport height,
    /// or a field of view outside (0, π)).
    pub fn smear_px(&self, vertical_fov: f32, viewport_height: f32) -> f32 {
        if !vertical_fov.is_finite() || !viewport_height.is_finite() {
            return 0.0;
        }
        if vertical_fov <= 0.0 || vertical_fov >= std::f32::consts::PI || viewport_height <= 0.0 {
            return 0.0;
        }
        if !self.angular_speed.is_finite() || self.angular_speed < 0.0 {
            return 0.0;
        }
        self.angular_speed * viewport_height / (2.0 * (vertical_fov * 0.5).tan())
    }
}

/// Tracks successive camera poses and reports per-frame motion. Cheap enough
/// for the frame loop: two vector subtracts and one `acos` per frame.
///
/// Teleports are not motion: a jump between frames larger than
/// [`TELEPORT_METERS`] (a Play start, a respawn, a snap to selection) or a
/// facing flip of more than [`TELEPORT_RADIANS`] is rebased to zero instead of
/// poisoning the one frame it covers.
#[derive(Default)]
pub struct CameraMotion {
    last_position: Option<Vec3>,
    last_forward: Option<Vec3>,
}

/// A single-frame translation larger than this is a jump, not a walk.
const TELEPORT_METERS: f32 = 50.0;
/// A single-frame facing flip larger than this is a snap, not a look.
const TELEPORT_RADIANS: f32 = std::f32::consts::FRAC_PI_2;

impl CameraMotion {
    /// Observe one pose of the camera. `dt` is the seconds since the previous
    /// observed pose; `dt <= 0` or non-finite input yields a zero sample.
    pub fn observe(&mut self, position: Vec3, forward: Vec3, dt: f32) -> MotionSample {
        if !dt.is_finite() || dt <= 0.0 || !position.is_finite() || !forward.is_finite() {
            return MotionSample::default();
        }
        let Some(last_position) = self.last_position else {
            self.last_position = Some(position);
            self.last_forward = Some(forward);
            return MotionSample::default();
        };
        let Some(last_forward) = self.last_forward else {
            self.last_position = Some(position);
            self.last_forward = Some(forward);
            return MotionSample::default();
        };
        // A teleport rebases the baseline instead of reading as fast motion.
        let jump = position.distance(last_position);
        if jump > TELEPORT_METERS {
            self.last_position = Some(position);
            self.last_forward = Some(forward);
            return MotionSample::default();
        }
        let dot = last_forward.normalize_or_zero().dot(forward.normalize_or_zero()).clamp(-1.0, 1.0);
        let turn = dot.acos();
        if turn > TELEPORT_RADIANS {
            self.last_position = Some(position);
            self.last_forward = Some(forward);
            return MotionSample::default();
        }
        self.last_position = Some(position);
        self.last_forward = Some(forward);
        MotionSample {
            translation_speed: jump / dt,
            angular_speed: turn / dt,
        }
    }

    /// Forget the tracked baseline. Call when the camera is reset by anything
    /// other than the user's own input (Play starting, a tab spawn, a bookmark).
    pub fn rebase(&mut self) {
        self.last_position = None;
        self.last_forward = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    fn observe_n(motion: &mut CameraMotion, poses: &[(Vec3, Vec3)], dt: f32) -> MotionSample {
        let mut sample = MotionSample::default();
        for &(p, f) in poses {
            sample = motion.observe(p, f, dt);
        }
        sample
    }

    #[test]
    fn the_first_frame_has_no_baseline() {
        let mut m = CameraMotion::default();
        let s = m.observe(Vec3::ZERO, Vec3::new(0.0, 0.0, -1.0), DT);
        assert_eq!(s, MotionSample::default());
    }

    #[test]
    fn linear_motion_reports_units_per_second() {
        let mut m = CameraMotion::default();
        m.observe(Vec3::ZERO, Vec3::new(0.0, 0.0, -1.0), DT);
        let s = observe_n(&mut m, &[(Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, -1.0))], 1.0);
        assert!((s.translation_speed - 1.0).abs() < 1e-6, "one metre in one second: {}", s.translation_speed);
        assert_eq!(s.angular_speed, 0.0);
    }

    #[test]
    fn rotation_reports_radians_per_second() {
        let mut m = CameraMotion::default();
        m.observe(Vec3::ZERO, Vec3::new(0.0, 0.0, -1.0), DT);
        let quarter = Vec3::new(std::f32::consts::FRAC_PI_2.cos(), 0.0, -std::f32::consts::FRAC_PI_2.sin());
        let s = m.observe(Vec3::ZERO, quarter, 0.5);
        assert!((s.angular_speed - std::f32::consts::FRAC_PI_2).abs() < 1e-5, "90° in half a second: {}", s.angular_speed);
        assert_eq!(s.translation_speed, 0.0);
    }

    #[test]
    fn a_stationary_camera_reports_zero() {
        let mut m = CameraMotion::default();
        m.observe(Vec3::new(3.0, 4.0, 5.0), Vec3::new(0.0, 1.0, 0.0), DT);
        let s = m.observe(Vec3::new(3.0, 4.0, 5.0), Vec3::new(0.0, 1.0, 0.0), DT);
        assert_eq!(s, MotionSample::default());
    }

    #[test]
    fn zero_dt_is_a_zero_sample_not_a_nan() {
        let mut m = CameraMotion::default();
        m.observe(Vec3::ZERO, Vec3::new(0.0, 0.0, -1.0), DT);
        let s = m.observe(Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, -1.0), 0.0);
        assert_eq!(s, MotionSample::default());
        assert!(s.smear_px(std::f32::consts::FRAC_PI_2, 1080.0).is_finite());
    }

    #[test]
    fn nan_poses_are_a_zero_sample() {
        let mut m = CameraMotion::default();
        m.observe(Vec3::ZERO, Vec3::new(0.0, 0.0, -1.0), DT);
        assert_eq!(m.observe(Vec3::new(f32::NAN, 0.0, 0.0), Vec3::new(0.0, 0.0, -1.0), DT), MotionSample::default());
        assert_eq!(m.observe(Vec3::ZERO, Vec3::new(f32::NAN, 0.0, 0.0), DT), MotionSample::default());
    }

    #[test]
    fn a_teleport_does_not_smear() {
        let mut m = CameraMotion::default();
        m.observe(Vec3::ZERO, Vec3::new(0.0, 0.0, -1.0), DT);
        let far = m.observe(Vec3::new(1000.0, 0.0, 0.0), Vec3::new(0.0, 0.0, -1.0), DT);
        assert_eq!(far, MotionSample::default());
        // and the baseline moved with the teleport
        let next = m.observe(Vec3::new(1000.0, 0.0, 0.0), Vec3::new(0.0, 0.0, -1.0), DT);
        assert_eq!(next, MotionSample::default());
        // a 180° snap is not a look either
        let flip = m.observe(Vec3::new(1000.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0), DT);
        assert_eq!(flip, MotionSample::default());
    }

    #[test]
    fn smear_px_matches_a_known_case() {
        // 2 rad/s orbit, 90° vertical fov, 1080 px tall viewport:
        // 2 * 1080 / (2 * tan(45°)) = 1080 px/s.
        let s = MotionSample { translation_speed: 0.0, angular_speed: 2.0 };
        let px = s.smear_px(std::f32::consts::FRAC_PI_2, 1080.0);
        assert!((px - 1080.0).abs() < 1.0, "expected ~1080 px/s, got {px}");
        // Degenerate inputs answer zero, not infinity.
        assert_eq!(s.smear_px(0.0, 1080.0), 0.0);
        assert_eq!(s.smear_px(std::f32::consts::PI, 1080.0), 0.0);
        assert_eq!(s.smear_px(std::f32::consts::FRAC_PI_2, 0.0), 0.0);
    }
}
