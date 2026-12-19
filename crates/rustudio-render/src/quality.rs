//! Frame-time driven viewport quality: Studio's automatic graphics level as
//! observed on Windows, mapped to this renderer's passes.

use rustudio_core::mech::{
    CHROME_SETTLE, COST_RATIO, MIN_STEP_GAP, RES_DOWN_STEP, RES_FIT_MAX_CUT, RES_FIT_MIN_SAMPLES,
    RES_FIT_POINTS, RES_FIT_SPREAD, RES_MAX, RES_MIN, RES_MIN_PX, RES_MIN_WEAK, RES_NO_GPU_MAX_MS,
    RES_OVER_FRAMES, RES_OVER_MS, RES_SEVERE_MS, RES_SETTLE, RES_SETTLE_SEVERE, RES_STALL_FRAMES,
    RES_TARGET_MS, RES_UNDER_FRAMES, RES_UNDER_MIN_FRAMES, RES_UNDER_MS, RES_UP_AIM_MS,
    RES_UP_MAX_GAIN, RES_UP_SOLVE_FRAMES, RES_UP_STEP,
};

/// One row per quality level. Every table below is sized by this and
/// `MAX_LEVEL` is derived from it, so a level cannot be added to one table and
/// not to the others -- which is how `row + 1` came to read past the end.
const LEVELS: usize = 21;
const MAX_LEVEL: u8 = LEVELS as u8;
const START_LEVEL: u8 = 5;
const HISTORY: usize = 32;
/// Entering a heavy scene (Play on Flat Terrain, a fresh place) is when the
/// governor used to be slowest: the window still held the *previous* scene's
/// cheap frames and 32 of them had to flush before any verdict — two seconds
/// of slideshow at 10 fps. For a short window after the change the governors
/// judge on eight fresh samples (the same count `wants_gpu` uses to arm the
/// GPU span) with a quarter of the over-target wait.
const PRIME_HISTORY: usize = 8;
const PRIME_OVER_FRAMES: u16 = 4;
const PRIME_FRAMES: u16 = 90;
/// A fresh-scene window also shortens the post-resize settle from
/// `RES_SETTLE` (45 frames — right for our own down-cuts, far too long while
/// the device is sliding under a scene it just entered).
const PRIME_SETTLE: u16 = 8;
// The Windows stepped profile is 34 ms through level 13, then
// ramps to the 19 ms endpoint at level 16.
const TARGET_MS: [f32; LEVELS] = [
    34., 34., 34., 34., 34., 34., 34., 34., 34., 34., 34., 34., 34., 29., 24., 19., 19., 19., 19.,
    19., 19.,
];
/// G3 (docs/PERF_AUDIT.md): the same 21 levels aimed at **60 fps** instead of
/// Studio's Windows frame times. Studio's table lets levels 1-13 sit at 34 ms
/// (~29 fps), which is a deliberate trade on a desktop; on a phone it means
/// `Automatic` is *satisfied* at 50 fps and may even step up. Here every level
/// owes 16.7 ms, so the controller keeps trading detail until it gets there.
const TARGET_MS_60: [f32; LEVELS] = [1000.0 / 60.0; LEVELS];

/// Which frame times the automatic controller is aiming at.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FrameTarget {
    /// Studio's own Windows profile: 34 ms through level 13, 19 ms at the top.
    /// The desktop default, kept bit-for-bit so the parity tests still describe
    /// Studio rather than us.
    Studio,
    /// 60 fps at every level. The Android default.
    Smooth60,
}

impl FrameTarget {
    /// The platform's default policy.
    pub fn for_platform() -> Self {
        if cfg!(target_os = "android") { Self::Smooth60 } else { Self::Studio }
    }

    fn table(self) -> &'static [f32; LEVELS] {
        match self { Self::Studio => &TARGET_MS, Self::Smooth60 => &TARGET_MS_60 }
    }

    /// The floor under the upshift threshold. Studio's endpoint is 19 ms, so
    /// `19 * 0.8 = 15.2` is raised to 17.5 to leave room for the present; a
    /// 60 fps policy needs a floor below its own target instead, or it would
    /// climb back at 17.5 ms (57 fps) and undo the work.
    fn up_floor(self) -> f32 {
        match self { Self::Studio => 17.5, Self::Smooth60 => 13.0 }
    }

    /// Frame time that triggers the fast (5-frame) downshift. Studio uses a
    /// generous 60 ms; at 60 fps that would be 16 fps, far too late.
    fn fast_ms(self) -> f32 {
        match self { Self::Studio => 60.0, Self::Smooth60 => 33.0 }
    }
}

const DRAW_DISTANCE: [f32; LEVELS] = [
    500., 800., 1200., 1600., 1600., 1600., 1600., 1600., 1600., 1600., 1600., 1600., 2200., 3000.,
    4000., 6000., 10000., 100000., 100000., 100000., 100000.,
];
const SPRITE_QUALITY: [u8; LEVELS] = [
    0, 0, 0, 0, 0, 0, 1, 2, 3, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17,
];

/// A bitset of the *visible feature classes* this level enables, projected
/// down to what actually costs frames differently: sun shadows appearing at
/// all, bloom, the two detail steps, the post-FX tiers, clouds, SSAO and
/// multisampling. Everything else (LOD radii, draw distance, particle
/// budgets) scales continuously and is deliberately not a cliff.
fn feature_signature(level: u8) -> u32 {
    let p = Profile::at(level);
    let mut sig = 0u32;
    // Shadow tile divisor: 0 (off), 4, 2 and 1 are all different feature
    // settings — the shared "shadows exist" bit would hide the Android 8
    // (4 -> 2) and desktop 6/14 (4 -> 2 -> 1) divisor steps.
    sig |= match p.shadow_tile_divisor() {
        0 => 0,
        4 => 1,
        2 => 2,
        _ => 3,
    } << 0;
    if p.bloom() {
        sig |= 1 << 1;
    }
    // detail() is 0 / 1 / 2; two bits.
    sig |= (p.detail() as u32) << 2;
    // post_fx_tier() is 0..=3; two bits.
    sig |= (p.post_fx_tier() as u32) << 4;
    if p.clouds() {
        sig |= 1 << 6;
    }
    if p.ssao() {
        sig |= 1 << 7;
    }
    // Multisampling level: crisp 2x and stalling 4x are different features.
    sig |= match p.samples() {
        1 => 0,
        2 => 1,
        _ => 2,
    } << 9;
    sig
}

/// The smallest level above `level` where the enabled feature classes
/// change, or [`MAX_LEVEL`] when there is none.
///
/// The evidence that bought the current level says nothing about the level
/// where the next feature switches on: the measured scenes on both desktop
/// and the Adreno 619 stay near their flat cost right up to the cliff (the
/// env probe costs a cubemap of raycasts only once detail() reaches 2,
/// clouds cost a drift pass only above 10, MSAA only at 17/19, SSAO only at
/// 20). A climb may land **on** such a level — the new feature is enabled
/// and measured on its own window — but never **over** it: the whole point
/// of the multi-step rule is to spend surplus headroom in one decision, and
/// spending it into an unmeasured feature is exactly the cliff a phone then
/// falls off.
pub fn next_feature_cliff(level: u8) -> u8 {
    if level >= MAX_LEVEL {
        return MAX_LEVEL;
    }
    for l in (level + 1)..=MAX_LEVEL {
        if feature_signature(l) != feature_signature(l - 1) {
            return l;
        }
    }
    MAX_LEVEL
}

#[derive(Clone, Copy, Debug)]
pub struct Profile(u8);

impl Profile {
    /// The profile of quality level `level` (1..=21).
    pub fn at(level: u8) -> Self {
        Self(level.clamp(1, MAX_LEVEL))
    }
    pub fn level(self) -> u8 {
        self.0
    }
    pub fn distance(self) -> f32 {
        DRAW_DISTANCE[usize::from(self.0 - 1)]
    }
    /// Small-part screen-size cull radius in viewport pixels.
    /// Studio 0.748: `max(0.05, low + (high - low) * min(level / 21, 1)) / 1080`
    /// where `0.05` is the floor clamp, `1.0` is the
    /// high-level pixel cutoff, and `low = 8.0` is the desktop profile override
    /// (`4.0` built-in default).
    pub fn lod_radius_pixels(self, height: u32) -> f32 {
        let cutoff = (8.0 + (1.0 - 8.0) * f32::from(self.0) / f32::from(MAX_LEVEL)).max(0.05);
        0.5 * cutoff * height as f32 / 1080.0
    }
    pub fn detail(self) -> f32 {
        match self.0 {
            1..=6 => 0.0,
            7..=14 => 1.0,
            _ => 2.0,
        }
    }
    pub fn samples(self) -> u32 {
        if cfg!(target_os = "android") {
            // Mobile tile-based GPUs (Mali/Adreno) stall heavily at 4x MSAA;
            // keep crisp 2x MSAA at top levels without frame-time spikes.
            match self.0 {
                1..=18 => 1,
                _ => 2,
            }
        } else {
            match self.0 {
                1..=16 => 1,
                17 => 2,
                _ => 4,
            }
        }
    }
    pub fn ssao(self) -> bool {
        self.0 >= 20
    }
    pub fn shadow_tile_divisor(self) -> u32 {
        if cfg!(target_os = "android") {
            match self.0 {
                1..=3 => 0,
                4..=7 => 4,
                8..=15 => 2,
                _ => 1,
            }
        } else {
            match self.0 {
                1..=3 => 0,
                4..=5 => 4,
                6..=13 => 2,
                _ => 1,
            }
        }
    }
    pub fn grass(self) -> usize {
        // (weak-GPU mode: off below level 4, where sun shadows start)
        if self.0 <= 3 && rustudio_core::rustudio_settings::weak_gpu() {
            2
        } else if self.0 <= 6 {
            1
        } else {
            0
        }
    }
    pub fn bloom(self) -> bool {
        self.0 >= 6
    }
    /// Studio post-FX quality tier:
    /// L1..7 = 0, L8..11 = 1, L12..15 = 2, L16..21 = 3.
    pub fn post_fx_tier(self) -> u8 {
        match self.0 {
            1..=7 => 0,
            8..=11 => 1,
            12..=15 => 2,
            _ => 3,
        }
    }
    pub fn clouds(self) -> bool {
        self.0 > 10
    }
    pub fn depth_of_field(self) -> bool {
        self.post_fx_tier() >= 3
    }
    pub fn sun_rays(self) -> bool {
        self.post_fx_tier() >= 3
    }
    pub fn particle_budget(self) -> usize {
        let sprite = usize::from(SPRITE_QUALITY[usize::from(self.0 - 1)]);
        rustudio_core::mech::FX_PARTICLES_MAX * (sprite + 3) / 20
    }
}

/// One line naming the features a level turns on — what the next frames will
/// actually draw. `Automatic` ignores the saved knobs, so this line, not the
/// settings header, is what a graphics report (black lines, glittering) has to
/// quote; it logs on every level change, which the governor only does a few
/// times a minute.
fn log_effective_level(from: u8, to: u8, why: &str) {
    let p = Profile::at(to);
    let shadows = match p.shadow_tile_divisor() {
        0 => "off".to_string(),
        d => format!("on (tile div {d})"),
    };
    let grass = match p.grass() {
        0 => "full",
        1 => "half",
        _ => "off",
    };
    log::info!(
        "quality: level {from} -> {to} ({why}): shadows={shadows}, grass={grass}, ssao={}, bloom={}, detail={}, aa={}, clouds={}, post_fx={}, dist={:.0}",
        if p.ssao() { "on" } else { "off" },
        if p.bloom() { "on" } else { "off" },
        p.detail(),
        p.samples(),
        if p.clouds() { "on" } else { "off" },
        p.post_fx_tier(),
        p.distance(),
    );
}

struct History {
    data: [f32; HISTORY],
    count: usize,
    next: usize,
}

impl Default for History {
    fn default() -> Self {
        Self {
            data: [0.0; HISTORY],
            count: 0,
            next: 0,
        }
    }
}

/// Frames of sustained headroom before handing pixels back.
///
/// `RES_UNDER_FRAMES` (150) was tuned for a frame sitting *just* under the climb
/// trigger. Deep headroom is a different question: at 7.15 ms against a 16.667 ms
/// target there is 2.3x room, and crawling 4 % every 195 frames (45 of settle +
/// 150 of wait) needs ~3500 frames to undo one excursion to the floor -- longer
/// than an interactive session goes without a UI animation resetting the window.
/// The detail profile is gated on being back at native, so the whole time the
/// preview sat at level 1.
///
/// The wait scales with the share of the climb budget the frame actually uses,
/// floored at `RES_UNDER_MIN_FRAMES` so one fast frame can never step.
fn under_wait(mean: f32) -> u16 {
    let share = (mean / RES_UNDER_MS).clamp(0.0, 1.0);
    let scaled = (f32::from(RES_UNDER_FRAMES) * share).round() as u16;
    scaled.clamp(RES_UNDER_MIN_FRAMES, RES_UNDER_FRAMES)
}

/// One counter per frame naming what the detail controller did or what stopped
/// it. `bench::add` costs one relaxed load when nobody is measuring, so this is
/// free on a phone with the Dev Log closed.
fn note_gate(name: &'static str) {
    rustudio_core::bench::add(name, 1.0, 1);
}

impl History {
    fn push(&mut self, value: f32) {
        self.data[self.next] = value;
        self.next = (self.next + 1) % HISTORY;
        self.count = (self.count + 1).min(HISTORY);
    }

    fn mean(&self) -> f32 {
        self.data[..self.count].iter().sum::<f32>() / self.count as f32
    }

    fn variance(&self) -> f32 {
        let average = self.mean();
        self.data[..self.count]
            .iter()
            .map(|value| (value - average).powi(2))
            .sum::<f32>()
            / self.count.saturating_sub(1).max(1) as f32
    }
}

pub struct Automatic {
    level: u8,
    target: FrameTarget,
    /// Resolution-first policy: detail may only fall when the resolution
    /// governor has nothing left to give, and may only climb once the viewport
    /// is back at native. Set by the caller each frame; both true by default.
    allow_down: bool,
    allow_up: bool,
    /// Frames of evidence to discard (chrome was moving).
    hold_for: u16,
    /// Frames until another step is allowed at all.
    step_gap: u16,
    times: History,
    averages: History,
    render_times: History,
    /// Real GPU scene spans, kept apart from the frame interval. `render_times`
    /// falls back to the frame interval, which is a safe *upper bound* for
    /// asking "can the GPU afford the next level?" but is no evidence at all
    /// for "was this frame the GPU's fault?".
    gpu_times: History,
    /// The scene's CPU cost, the second-choice evidence when the GPU was not
    /// timed. Same three-tier rule as `AdaptiveScale`.
    cpu_times: History,
    cpu_ms: f32,
    up_delay: u16,
    down_delay: u16,
    over_budget: u8,
    /// Fresh-scene window: frames left judging on `PRIME_HISTORY` samples
    /// instead of `HISTORY` (see `prime_for_scene`).
    primed: u16,
    /// Every observe() call whose sustained average missed the frame target:
    /// "this Play session ran over budget at least once" evidence for the
    /// Play-exit restore, and a cheap monotonic counter the editor can read
    /// from either side of the session boundary.
    over_target_total: u64,
    backoff: u16,
    last_up: bool,
    step_hill: [f32; LEVELS],
}

/// Weak-GPU mode's first level: the lowest, with HBAO, sun and light
/// shadows, clouds, depth of field, bloom and the scene probe off, and
/// (weak GPUs only) no grass, so the first frames stay far below a Windows
/// TDR (2 s) on an HD 4600 or WARP. Automatic raises it as frame times allow.
const WEAK_START_LEVEL: u8 = 1;

impl Default for Automatic {
    fn default() -> Self {
        Self::with_target(FrameTarget::for_platform())
    }
}

impl Automatic {
    /// The controller with an explicit frame-rate policy (tests, and a caller
    /// that wants Studio's Windows behaviour on a phone).
    pub fn with_target(target: FrameTarget) -> Self {
        Self {
            level: if rustudio_core::rustudio_settings::weak_gpu() { WEAK_START_LEVEL } else { START_LEVEL },
            target,
            allow_down: true,
            allow_up: true,
            hold_for: 0,
            step_gap: 0,
            times: History::default(),
            averages: History::default(),
            render_times: History::default(),
            gpu_times: History::default(),
            cpu_times: History::default(),
            cpu_ms: 0.0,
            up_delay: 100,
            down_delay: 100,
            over_budget: 0,
            primed: 0,
            over_target_total: 0,
            backoff: 1,
            last_up: false,
            step_hill: [1.0; LEVELS],
        }
    }

    /// Which directions the detail profile may move in this frame.
    ///
    /// The viewport calls this with `(resolution_exhausted, at_native)`: pixels
    /// are the first knob and the last one back. They are continuous, cheap to
    /// change and invisible in kind, while a detail step reallocates shadow and
    /// bloom targets and switches effects off. Letting both act at once is what
    /// walked a phone down to level 1 during ribbon animations.
    pub fn gate(&mut self, allow_down: bool, allow_up: bool) {
        self.allow_down = allow_down;
        self.allow_up = allow_up;
    }

    /// Discard the next `frames` frames of evidence and everything gathered so
    /// far. Used while the chrome is animating: those frames measure the
    /// animation, not the world.
    pub fn hold(&mut self, frames: u16) {
        self.hold_for = self.hold_for.max(frames);
        self.times = History::default();
        self.averages = History::default();
        self.render_times = History::default();
        self.gpu_times = History::default();
        self.cpu_times = History::default();
        self.over_budget = 0;
    }

    /// A scene change fired (entering Play, loading a new place): the window
    /// was full of the old scene's cheap frames and 32 of them had to flush
    /// before a level could fall — on Flat Terrain that was seconds below the
    /// frame rate the device affords. Drop the evidence, keep the level (and
    /// the upshift gates) exactly as they are, and judge the fresh scene on
    /// `PRIME_HISTORY` samples for a short window. Climbing is unaffected
    /// (up_delay stays put); the down-side gates that belong to the old
    /// scene — the settle delay and the step gap — are cleared with the
    /// evidence, because they describe a scene that is no longer on screen.
    pub fn prime_for_scene(&mut self) {
        self.hold_for = 0;
        self.times = History::default();
        self.averages = History::default();
        self.render_times = History::default();
        self.gpu_times = History::default();
        self.cpu_times = History::default();
        self.over_budget = 0;
        self.down_delay = 0;
        self.step_gap = 0;
        self.primed = PRIME_FRAMES;
    }

    /// The scene's CPU cost for this frame: the evidence used when the GPU was
    /// not timed. Mirrors [`AdaptiveScale::set_context`].
    pub fn set_cpu_ms(&mut self, ms: f32) {
        if ms.is_finite() && ms >= 0.0 {
            self.cpu_ms = ms;
        }
    }

    /// Whether this frame's cost is the GPU's doing.
    ///
    /// The same three-tier rule `AdaptiveScale` uses: a real GPU span first, the
    /// scene's CPU cost second, and **nothing** third. `render_times` falls back
    /// to the whole frame interval, so reading `render_bound` off it made the
    /// answer unconditionally *true* whenever the queries were disarmed -- and
    /// `wants_gpu()` disarms them on exactly the healthy phone where the frame
    /// is fast. A transient CPU spike then walked the detail level down with no
    /// GPU evidence whatsoever, and each downstep multiplied the delay before
    /// it could climb back. That is how a phone rendering at 5.8 ms against a
    /// 16.7 ms budget sat pinned at level 1.
    fn render_bound(&self, average: f32) -> bool {
        let render_mean = if self.gpu_times.count > 0 {
            self.gpu_times.mean()
        } else if self.cpu_times.count > 0 {
            self.cpu_times.mean()
        } else {
            0.0
        };
        render_mean > average * 0.625
    }

    /// The viewport's entry point: like [`Self::observe`], but a frame that did
    /// not render the world is not evidence, and it arms a settling window so
    /// the first frames after the motion stops are not evidence either.
    pub fn observe_gated(&mut self, ms: f32, render_ms: Option<f32>, representative: bool) {
        if !representative {
            note_gate("count: q gate chrome");
            self.step_gap = self.step_gap.saturating_sub(1);
            self.hold(CHROME_SETTLE);
            return;
        }
        if self.hold_for > 0 {
            note_gate("count: q gate settle");
            self.hold_for -= 1;
            self.step_gap = self.step_gap.saturating_sub(1);
            return;
        }
        self.observe_inner(ms, render_ms, true, false);
    }

    /// The probe twin of [`Self::observe_gated`]: the frame renders for real
    /// so the evidence may push the level *down* — a static scene sitting
    /// above what this device affords is pulled down by it — but it may
    /// never hand detail back. An idle burst of one render every second
    /// cannot prove what the viewport will hold while actively editing, and
    /// climbing on it is what raised the level on a flat Baseplate and
    /// dropped the frame rate the moment the user touched the UI. Pixels
    /// and detail are re-earned from real frames only.
    pub fn observe_probe_gated(&mut self, ms: f32, render_ms: Option<f32>, representative: bool) {
        if !representative {
            note_gate("count: q gate chrome");
            self.step_gap = self.step_gap.saturating_sub(1);
            self.hold(CHROME_SETTLE);
            return;
        }
        if self.hold_for > 0 {
            note_gate("count: q gate settle");
            self.hold_for -= 1;
            self.step_gap = self.step_gap.saturating_sub(1);
            return;
        }
        self.observe_inner(ms, render_ms, false, false);
    }

    /// The still-scene twin of [`Self::observe_gated`]: the viewport rendered
    /// at its normal cadence, but it rendered the *same picture* as the last
    /// frame — a world whose doc journal and camera did not change. Re-
    /// measuring an identical cheap frame sixty times teaches the governor
    /// nothing a probe could not, yet unlike a probe it arrives at full
    /// cadence, so it must not be allowed to hand detail back either: it
    /// may pull the level down, never push it up. Twenty seconds of a
    /// beautifully steady flat Baseplate used to climb from the floor to
    /// the top this way — every rendered frame was cheap — and the climb
    /// switched on the cloud, the environment probe and MSAA in one step,
    /// dropping the frame rate the moment anyone moved the camera.
    pub fn observe_gated_static(&mut self, ms: f32, render_ms: Option<f32>, representative: bool) {
        if !representative {
            note_gate("count: q gate chrome");
            self.step_gap = self.step_gap.saturating_sub(1);
            self.hold(CHROME_SETTLE);
            return;
        }
        if self.hold_for > 0 {
            note_gate("count: q gate settle");
            self.hold_for -= 1;
            self.step_gap = self.step_gap.saturating_sub(1);
            return;
        }
        self.observe_inner(ms, render_ms, true, true);
    }

    pub fn profile(&self) -> Profile {
        static FIXED: std::sync::OnceLock<Option<u8>> = std::sync::OnceLock::new();
        let fixed = FIXED.get_or_init(|| {
            std::env::var("RUSTUDIO_AUTO_QUALITY_LEVEL")
                .ok()?
                .parse::<u8>()
                .ok()
                .filter(|level| (1..=MAX_LEVEL).contains(level))
        });
        Profile(fixed.unwrap_or(self.level))
    }

    /// Feed the interval between consecutive rendered frames in milliseconds.
    /// An edit viewport can sleep until input arrives, so idle gaps must not
    /// become render-pressure samples.
    pub fn observe(&mut self, ms: f32, render_ms: Option<f32>) {
        self.observe_inner(ms, render_ms, true, false);
    }

    fn observe_inner(&mut self, mut ms: f32, render_ms: Option<f32>, climb_ok: bool, static_frame: bool) {
        // An edit viewport sleeps between input events: a wake gap says
        // nothing about the scene. AdaptiveScale already applies this rule;
        // the detail governor did not, so the 300 ms idle cadence landed
        // in the window as if it were a real frame — the mean exploded, no
        // climb rule could fire, and a device the governor had stepped
        // down once stayed pinned while the viewport sat still on a flat
        // Baseplate. With a measured GPU/CPU span, judge by the span
        // alone; without one, a long gap carries no evidence (as before).
        let recast = ms > RES_NO_GPU_MAX_MS;
        if ms > RES_NO_GPU_MAX_MS {
            match render_ms {
                Some(cost) => ms = cost,
                None => return,
            }
        }
        // A slept gap re-priced at its span is a probe measurement: it may
        // pull the level down, never hand detail back (see AdaptiveScale). A
        // still-scene frame is the same measurement at full cadence: the
        // picture did not change, so it must not climb either.
        let climb_ok = climb_ok && !recast && !static_frame;
        if !ms.is_finite() || !(0.1..=500.0).contains(&ms) {
            self.times = History::default();
            self.averages = History::default();
            self.render_times = History::default();
            self.gpu_times = History::default();
            self.cpu_times = History::default();
            self.over_budget = 0;
            return;
        }
        // Fresh-scene window: after `prime_for_scene` this scene is judged
        // on what it proves on its own, not on the stale mean it is diluted
        // into. Decremented once per judged frame.
        let priming = self.primed > 0;
        if self.primed > 0 {
            self.primed -= 1;
        }
        self.times.push(ms);
        // Upper bound for the upshift question; the downshift gate below reads
        // only real evidence.
        self.render_times.push(render_ms.unwrap_or(ms));
        match render_ms {
            Some(gpu) => self.gpu_times.push(gpu),
            None => self.cpu_times.push(self.cpu_ms),
        }
        self.up_delay = self.up_delay.saturating_sub(1);
        self.down_delay = self.down_delay.saturating_sub(1);
        self.step_gap = self.step_gap.saturating_sub(1);

        let average = self.times.mean();
        if average > self.target.fast_ms() {
            self.over_target_total = self.over_target_total.saturating_add(1);
        }
        self.averages.push(average);
        let row = usize::from(self.level - 1);
        let targets = self.target.table();
        let render_average = self.render_times.mean();
        let render_bound = self.render_bound(average);
        if self.level > 1
            && self.allow_down
            && self.step_gap == 0
            && average > self.target.fast_ms()
            && render_bound
        {
            self.over_budget = self.over_budget.saturating_add(1);
            if self.over_budget == 5 {
                self.step(false, true);
                return;
            }
        } else {
            self.over_budget = 0;
        }
        // Split so the Dev Log can name the one that blocked, instead of leaving
        // "why is it stuck at level 1?" to inference.
        let detail_window = if priming { PRIME_HISTORY } else { HISTORY };
        if self.times.count < detail_window {
            note_gate("count: q gate history");
            return;
        }
        if self.down_delay != 0 && self.up_delay != 0 {
            note_gate("count: q gate cooldown");
            return;
        }
        if self.averages.variance() > 5.0 {
            note_gate("count: q gate variance");
            return;
        }
        if self.down_delay == 0
            && self.allow_down
            && self.step_gap == 0
            && self.level > 1
            && average > targets[row] + 2.0
            && render_bound
        {
            note_gate("event: q steps down");
            self.step(false, false);
            return;
        }
        // One row per level, so at MAX_LEVEL there is no row *above*: indexing
        // `row + 1` read 21 of 21 and panicked. It survived every test and every
        // capture because the governor never reached the top until the
        // deep-headroom recovery let it climb there -- the crash was on the
        // success path. Both readers below sit behind `level < MAX_LEVEL`, so
        // the value is never used at the ceiling; 0.0 is the sentinel that
        // fails safe, refusing to climb rather than climbing on a wrong bound.
        let up_threshold = if self.level < MAX_LEVEL {
            (targets[row + 1] * 0.8 - self.step_hill[row + 1]).max(self.target.up_floor())
        } else {
            0.0
        };
        if self.up_delay == 0
            && self.allow_up
            && climb_ok
            && self.step_gap == 0
            && self.level < MAX_LEVEL
            && render_average < up_threshold
        {
            // One level at a time wastes the headroom: 16 steps x 150 frames
            // is ~40 s of climbing for a device that could have run the top
            // level from the start, and every second of that is quality the
            // user paid for and did not get. With *half* the next level's
            // budget still spare, take the highest level whose own threshold
            // the measurement clears by that same margin. A marginal device
            // does not qualify and keeps climbing one careful level at a time,
            // so nothing here makes an unstable one overshoot. A climb may
            // never jump *over* a feature cliff (Profile::next_feature_cliff):
            // the evidence for the current level says nothing about the level
            // where bloom / clouds / the env probe / MSAA / SSAO switch on, so
            // the governor lands ON the cliff, measures it, and only then
            // climbs past — a multi-cliff leap was what fell the Adreno 619
            // off the level-21 cliff at 75 ms a frame right after a document
            // edit, with everything switched on at once.
            let mut target = self.level + 1;
            while target < MAX_LEVEL {
                let row_above = usize::from(target);
                let thr = (targets[row_above] * 0.8 - self.step_hill[row_above])
                    .max(self.target.up_floor());
                if render_average * 2.0 >= thr {
                    break;
                }
                target += 1;
            }
            // A measured surplus buys a bounded leap *within* one feature
            // plateau — never across the boundary where the next feature
            // switches on.
            target = target.min(next_feature_cliff(self.level));
            note_gate("event: q steps up");
            if target > self.level + 1 {
                note_gate("event: q big steps up");
            }
            self.step_by(i8::try_from(target - self.level).unwrap_or(1), false);
            return;
        }
        // Nothing moved. Record which condition said no, in the order they are
        // checked, so the next capture reads as a diagnosis. Probe and
        // re-priced slept-gap frames share the "q gate idle" bucket: both
        // may pull the level down, neither may hand detail back.
        note_gate(if static_frame {
            "count: q gate still scene"
        } else if !climb_ok {
            "count: q gate idle"
        } else if !self.allow_up {
            "count: q gate not native"
        } else if self.up_delay != 0 {
            "count: q gate up delay"
        } else if self.step_gap != 0 {
            "count: q gate step gap"
        } else if self.level >= MAX_LEVEL {
            "count: q at max level"
        } else if render_average >= up_threshold {
            "count: q gate threshold"
        } else {
            "count: q gate other"
        });
    }

    fn step(&mut self, up: bool, fast: bool) {
        self.step_by(if up { 1 } else { -1 }, fast);
    }

    /// Every frame so far whose sustained average missed the platform's fast
    /// frame time. Monotonic; the editor diffs it across a Play session to
    /// learn whether the session ran over budget.
    pub fn over_target_total(&self) -> u64 {
        self.over_target_total
    }

    /// The level the governor currently sits at (clamped at read time).
    pub fn level(&self) -> u8 {
        self.level
    }

    /// External reset to `level` (clamped to the profile's range), used when
    /// Play ends and the climb was earned under a view the editor will not
    /// have again (an empty sky is not the grass field). Deliberately bypasses
    /// the `allow_up`/`at_native` gates — this is not the governor climbing,
    /// it is handing back what Play started with — but it **never raises**
    /// the profile, and it resets the evidence windows like a step does, so
    /// the governor re-earns whatever happens next. Returns whether it moved.
    pub fn restore(&mut self, level: u8) -> bool {
        let level = level.clamp(1, MAX_LEVEL);
        if level >= self.level {
            return false;
        }
        log_effective_level(self.level, level, "play end");
        self.level = level;
        self.times = History::default();
        self.averages = History::default();
        self.render_times = History::default();
        self.gpu_times = History::default();
        self.cpu_times = History::default();
        self.over_budget = 0;
        self.down_delay = 100;
        self.step_gap = MIN_STEP_GAP;
        self.up_delay = 150;
        true
    }

    /// Move `delta` levels at once, clamped to the profile's range. A measured
    /// surplus buys several levels in one step; the single-step callers pass
    /// +-1 and behave exactly as before.
    fn step_by(&mut self, delta: i8, fast: bool) {
        let previous = self.level;
        let up = delta > 0;
        let next = (i16::from(previous) + i16::from(delta)).clamp(1, i16::from(MAX_LEVEL)) as u8;
        if std::env::var_os("RUSTUDIO_QUALITY_TRACE").is_some() {
            eprintln!(
                "render quality {} -> {next} (frame {:.2} ms, render {:.2} ms, fast={fast})",
                self.level, self.times.mean(), self.render_times.mean(),
            );
        }
        if next != previous {
            log_effective_level(previous, next, "governor");
        }
        self.level = next;
        self.times = History::default();
        self.averages = History::default();
        self.render_times = History::default();
        self.gpu_times = History::default();
        self.cpu_times = History::default();
        self.over_budget = 0;
        self.down_delay = 100;
        self.step_gap = MIN_STEP_GAP;
        // A ratcheted device has to be able to climb back in seconds, not
        // minutes: backoff reaches 10, which was 1500 frames (25 s at 60 fps)
        // of refusing to recover after a single downstep.
        self.up_delay = if up { 150 } else { 150 * self.backoff.min(4) };
        if self.level > 1 {
            if up == self.last_up || self.backoff >= 10 {
                self.backoff = self.backoff.saturating_sub(1).max(1);
            } else {
                if !up {
                    let hill = &mut self.step_hill[usize::from(previous - 1)];
                    *hill = (*hill + if fast { 0.5 } else { 1.0 }).min(8.0);
                }
                self.backoff += 1;
            }
        }
        self.last_up = up;
    }
}

// ------------------------------------------------------- adaptive 3D resolution (G2)
//
// Tuning lives in `rustudio_core::mech` (docs/MECHANICS.md, "Adaptive quality
// governor"), imported above; this file is the control logic.

/// Trades **pixels** for frame time, where `Automatic` above trades **detail**.
///
/// ## Why a second governor
///
/// `Automatic` follows Studio's Windows profile, whose target is 34 ms (about
/// 29 fps) through level 13. On a phone that is not the goal, and it is not the
/// knob that matters: minimizing the panels does not change the scene, it
/// changes the pixel count. Measured on an Adreno 619 (Moto G85 5G), the same
/// empty place ran **120 fps at ~0.43 Mpx** with Explorer and Properties docked
/// and **50 fps at ~1.54 Mpx** with them minimized — 3.6x the pixels for 2.4x
/// the frame time. A linear fit of those two points is ~3.8 ms fixed plus
/// ~10.5 ms per Mpx, which puts 60 fps at ~1.23 Mpx: a **9 % linear** reduction,
/// not a blurry one.
///
/// ## What it will not do
///
/// - It never exceeds the user's own *3D resolution* setting: that is a ceiling,
///   this is a multiplier under it.
/// - It only scales the 3D target. egui text, the ribbon and every panel stay at
///   the display's native resolution.
/// - It only acts on a **render-bound** frame. A CPU-bound one (Luau, physics, a
///   huge Explorer) would just get blurrier for nothing.
/// - A device that already holds the target at native resolution never moves off
///   1.0, so nothing is taken away from hardware that does not need it.
/// - Idle gaps, cached-texture frames and the frames right after a resize are
///   not samples: an edit viewport that slept until input arrived is not under
///   pressure.
///
/// ## Order of the two knobs (I1–I5)
///
/// Pixels are the first knob and the last one back: [`Self::exhausted`] tells
/// [`Automatic`] when detail may fall, and [`Self::at_native`] when it may climb
/// again. A detail step reallocates shadow tiles and the bloom pyramid, which is
/// exactly the stutter this ordering removes.
///
/// The governor also *learns* the pixel count this device affords
/// ([`Self::budget_px`]) under the scene on screen, so a viewport resize derives
/// its scale immediately instead of searching for it over ~2 s of sag. A
/// sustained change of scene complexity discards the evidence window
/// (`cost_shifted`); it never guesses a scale, because the measured loop already
/// prices the new scene into the budget.
pub struct AdaptiveScale {
    enabled: bool,
    /// How far this device is allowed to go (see `RES_MIN` / `RES_MIN_WEAK`).
    floor: f32,
    factor: f32,
    times: History,
    /// GPU scene spans, when the driver gives them. Sparse: only collected
    /// while `wants_gpu` says the governor needs the evidence (I2).
    gpu_times: History,
    /// CPU scene cost, the fallback evidence when there are no timestamps.
    cpu_times: History,
    settle: u16,
    over: u16,
    under: u16,
    /// Pixel count of the target the samples describe.
    px: u32,
    /// I5: pixels this device was measured to afford at the frame-rate target,
    /// under the scene cost below. Carried across a viewport resize so
    /// minimizing the panels does not cost two seconds of sag.
    budget_px: f32,
    /// The scene cost the current evidence window was gathered under. A drift
    /// reference, *not* a divisor: see `cost_shifted`.
    cost_ref: f32,
    /// Slow average of the scene's own cost proxy (drawn instances).
    cost: History,
    /// Viewport pixels at scale 1.0, i.e. before this governor's multiplier.
    native_px: u32,
    /// The untrimmed size the budget was last applied against. Telling a real
    /// resize from our own step is what keeps the budget from undoing a step:
    /// after a step the *rendered* pixel count changes but the viewport did not.
    native_px_seen: u32,
    /// Latest CPU scene cost, for the no-timestamp fallback.
    cpu_ms: f32,
    /// Over-target frames with no movement, for `exhausted`.
    stalled_for: u16,
    stalled: bool,
    /// I6: recent (`px`, GPU span, frame interval) measurements, oldest first.
    /// Two of them at different pixel counts price a pixel; see [`Self::estimate`].
    fit: [(u32, f32, f32); RES_FIT_POINTS],
    fit_len: usize,
    /// How many down-shifts were solved from measurement instead of taken as a
    /// fixed step. The on-device check that the fast ramp is actually firing.
    solves: u32,
    /// H2: sustained frames of *soft* headroom — inside the old dead band but
    /// below the upward aim point. The window that used to be stuck.
    up_soft: u16,
    /// H2: how many climbs were solved rather than crawled at 4 %.
    up_solves: u32,
    /// Frames left in the fresh-scene window (see `prime_for_scene`).
    primed: u16,
}

impl Default for AdaptiveScale {
    fn default() -> Self {
        Self::new(rustudio_core::rustudio_settings::adaptive_resolution())
    }
}

impl AdaptiveScale {
    pub fn new(enabled: bool) -> Self {
        Self::with_floor(enabled, RES_MIN)
    }

    /// The governor with an explicit floor, so a weak device can be given the
    /// deeper one without the caller knowing the constants.
    pub fn with_floor(enabled: bool, floor: f32) -> Self {
        Self {
            enabled,
            floor: floor.clamp(RES_MIN_WEAK, RES_MAX),
            factor: RES_MAX,
            times: History::default(),
            gpu_times: History::default(),
            cpu_times: History::default(),
            settle: 0,
            over: 0,
            under: 0,
            px: 0,
            budget_px: 0.0,
            cost_ref: 0.0,
            cost: History::default(),
            native_px: 0,
            native_px_seen: 0,
            cpu_ms: 0.0,
            stalled_for: 0,
            stalled: false,
            fit: [(0, 0.0, 0.0); RES_FIT_POINTS],
            fit_len: 0,
            solves: 0,
            up_soft: 0,
            up_solves: 0,
            primed: 0,
        }
    }

    /// Per-frame context the reduced [`Self::observe`] form does not carry:
    /// the viewport's untrimmed pixel count, the scene's cost proxy (drawn
    /// instances, 0 = unknown) and the scene's CPU cost. The viewport sets it
    /// before observing; tests that omit it get the reactive-only behaviour.
    pub fn set_context(&mut self, native_px: u32, scene_cost: f32, cpu_ms: f32) {
        self.native_px = native_px;
        self.cpu_ms = cpu_ms;
        if scene_cost > 0.0 && scene_cost.is_finite() {
            self.cost.push(scene_cost);
        }
    }

    /// I2: whether the scene's GPU span is worth measuring this frame.
    ///
    /// Timestamp queries are not free: `gpu_timing::end_frame` resolves them
    /// with a second `queue.submit`, maps a readback buffer and polls the
    /// device. Paying that on every frame is a real cost on a mobile driver,
    /// and it bought nothing while the viewport was already holding the target.
    /// So the queries are armed only when there is a decision to make.
    pub fn wants_gpu(&self) -> bool {
        self.enabled && self.times.count >= 8 && self.times.mean() > RES_OVER_MS
    }

    /// Whether the resolution knob has nothing left to give, so the detail
    /// profile may fall. True when it is off, pinned at the floor, or has been
    /// unable to move while over target (`RES_STALL_FRAMES`).
    pub fn exhausted(&self) -> bool {
        !self.enabled || self.stalled || self.factor <= self.floor + 1e-3
    }

    /// Whether the viewport is at the user's own resolution, so detail may
    /// climb back. Pixels are restored before effects are.
    pub fn at_native(&self) -> bool {
        self.factor >= RES_MAX - 1e-3
    }

    /// The learned pixel budget, for the profiler (0 = nothing learned yet).
    pub fn budget_px(&self) -> f32 {
        self.budget_px
    }

    /// The multiplier to apply to the 3D render scale (`RES_MIN..=1.0`).
    pub fn factor(&self) -> f32 {
        self.factor
    }

    /// Whether the governor is on. The caller uses it to ask for the scene's GPU
    /// span, which is the evidence that a slow frame is render-bound.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// The floor in force, for the profiler and the overlay.
    pub fn floor(&self) -> f32 {
        self.floor
    }

    /// I6: how many down-shifts were solved from two measurements rather than
    /// taken as a fixed 8 % step. Zero on a device that never needed to shrink.
    pub fn solves(&self) -> u32 {
        self.solves
    }

    /// H2: how many climbs were solved from two measurements instead of crawled
    /// at 4 %. Non-zero means the viewport recovered resolution it was holding
    /// back while already above the frame-rate target.
    pub fn up_solves(&self) -> u32 {
        self.up_solves
    }

    /// H2: the device class changed (weak-GPU mode is decided once the adapter
    /// is known, and `RUSTUDIO_LOWEND` can override it). Widening the floor
    /// changes nothing immediately; narrowing it hands pixels back at once.
    pub fn set_weak_gpu(&mut self, weak: bool) {
        let floor = if weak { RES_MIN_WEAK } else { RES_MIN };
        if (self.floor - floor).abs() > 1e-6 {
            self.floor = floor;
            if self.factor < floor {
                self.factor = floor;
                self.reset_window();
            }
        }
    }

    /// The user's setting changed. Turning it off hands every pixel back at once.
    pub fn set_enabled(&mut self, on: bool) {
        if self.enabled != on {
            self.enabled = on;
            self.factor = RES_MAX;
            self.px = 0;
            self.budget_px = 0.0;
            self.cost_ref = 0.0;
            self.cost = History::default();
            self.fit_len = 0;
            self.solves = 0;
            self.up_solves = 0;
            self.reset_window();
        }
    }

    /// A scene change fired (entering Play, loading a new place): drop the
    /// evidence gathered under the old scene and judge for a short window on
    /// `PRIME_HISTORY` fresh samples with `PRIME_OVER_FRAMES` over-target
    /// frames before each cut. The pixel budget this device learned is kept —
    /// a viewport that grew back re-applies it on the next frame (as before),
    /// and the measured loop re-learns whatever changed with the scene.
    pub fn prime_for_scene(&mut self) {
        self.times = History::default();
        self.gpu_times = History::default();
        self.cpu_times = History::default();
        self.cost = History::default();
        self.over = 0;
        self.under = 0;
        self.up_soft = 0;
        self.stalled_for = 0;
        self.settle = 0;
        self.primed = PRIME_FRAMES;
    }

    /// Feed one rendered frame.
    ///
    /// - `frame_ms`: interval between consecutive rendered frames.
    /// - `render_ms`: the scene's own CPU/GPU cost, `None` when unknown.
    /// - `px`: pixels of the target that produced this frame.
    /// - `representative`: false for a frame that reused a cached scene texture
    ///   or drew at a held size mid-animation — it did not render the world.
    /// Feed one rendered *still-scene* frame: the viewport rendered at its
    /// normal cadence, but the world it depicted is bit-identical to the
    /// previous frame's (same doc journal, same camera). Re-measuring an
    /// identical picture teaches the governor nothing a probe could not, so
    /// like a probe it may feed every DOWNWARD decision but never hand
    /// pixels back. Unlike a probe it does not block the viewport-resize
    /// budget carry: a window dragged across a still scene re-derives the
    /// scale from the measured budget immediately, instead of searching for
    /// it over ~2 s of sag. Pixels are re-earned from frames that really
    /// re-render a changed world only.
    pub fn observe_static(&mut self, frame_ms: f32, render_ms: Option<f32>, px: u32, representative: bool) {
        self.observe_climb(frame_ms, render_ms, px, representative, true, true)
    }

    pub fn observe(&mut self, frame_ms: f32, render_ms: Option<f32>, px: u32, representative: bool) {
        self.observe_climb(frame_ms, render_ms, px, representative, true, false)
    }

    /// Feed one rendered *probe* frame: the editor's controlled measurement,
    /// armed only while the viewport is idle and nothing would otherwise
    /// repaint. It prices the scene as it is, so it may feed every DOWNWARD
    /// decision — a device sitting above the floor it can hold is pulled
    /// down by it — but it may never hand pixels back: an idle burst of one
    /// render every second cannot prove what the viewport will hold while
    /// actively editing, and letting it climb graphics on a static scene is
    /// what raised the level on the flat Baseplate and then dropped the
    /// frame rate the moment the user touched the UI. Pixels are re-earned
    /// from real frames only.
    pub fn observe_probe(&mut self, frame_ms: f32, render_ms: Option<f32>, px: u32, representative: bool) {
        self.observe_climb(frame_ms, render_ms, px, representative, false, false)
    }

    fn observe_climb(&mut self, mut frame_ms: f32, render_ms: Option<f32>, px: u32, representative: bool, climb_ok: bool, static_frame: bool) {
        if !self.enabled {
            self.factor = RES_MAX;
            return;
        }
        // A frame that did not render the world is not evidence, and it must
        // also clear what we had: a ribbon animation is not a slow scene.
        if !representative {
            self.reset_window();
            return;
        }
        // Fresh-scene window: the frames right after a scene change are judged
        // on what they prove about *this* scene, not on the stale mean they
        // are diluted into. Decremented once per representative frame.
        let priming = self.primed > 0;
        if self.primed > 0 {
            self.primed -= 1;
        }
        // A different target size (panels minimized, window resized, or our own
        // last step took effect) describes a different pixel count. I5: instead
        // of starting the search again from scratch, carry the *pixel budget*
        // this device was measured to afford across the change.
        if px != self.px {
            self.px = px;
            // Only a change of the *viewport* re-derives the scale from the
            // budget. Our own step also changes `px`, and re-deriving there
            // would put the factor straight back where it came from.
            if self.native_px != 0 && self.native_px != self.native_px_seen {
                self.native_px_seen = self.native_px;
                // The budget carry re-derives the scale at once, which is a
                // climb: only real frames earn it, never a probe. A probe
                // may still take pixels away if the resized viewport can
                // no longer afford the scale it runs at.
                if climb_ok || static_frame {
                    self.apply_budget();
                } else if self.budget_px > 0.0 && self.native_px > 0 {
                    let want = (self.budget_px / self.native_px as f32).sqrt().clamp(self.floor, RES_MAX);
                    if want < self.factor {
                        self.factor = want;
                    }
                }
                self.stalled_for = 0;
                self.stalled = false;
            }
            if priming {
                // A scene change deserves a short re-measure, not the full
                // post-resize pause: judge the new scene as soon as it has
                // had a few frames to speak.
                self.reset_window_settle(PRIME_SETTLE);
            } else {
                self.reset_window();
            }
            return;
        }
        // A long interval is not a sample of the scene: an edit viewport that
        // slept until input arrived is idle, not struggling. The GPU span is
        // the only part of the frame that prices pixels, so with one present
        // the frame is re-cast at that cost before any verdict (an idle gap
        // never pinned the window over target — the frozen floor); without
        // one, a gap is never a sample, exactly as before.
        // The re-cast frame is the absence of work, though, not proof the
        // viewport holds more: at 300 ms of sleep between wakes it prices
        // ~3 ms of a static Baseplate and clears every climb gate there is —
        // the governor climbed pixels back on a scene it was not rendering
        // at cadence, then the first interaction paid for the climb. Probe
        // frames were already barred from handing pixels back for exactly
        // this reason; a slept gap is the same measurement and gets the same
        // rule: the evidence may trim, never grow.
        let recast = frame_ms > RES_NO_GPU_MAX_MS;
        if frame_ms > RES_NO_GPU_MAX_MS {
            match render_ms {
                Some(cost) => frame_ms = cost,
                None => return,
            }
        }
        let climb_ok = climb_ok && !recast && !static_frame;
        if !frame_ms.is_finite() || !(0.1..=500.0).contains(&frame_ms) {
            return;
        }
        if self.settle > 0 {
            self.settle -= 1;
            return;
        }
        self.times.push(frame_ms);
        if let Some(gpu) = render_ms {
            if gpu.is_finite() && gpu > 0.0 {
                self.gpu_times.push(gpu);
            }
        }
        if self.cpu_ms.is_finite() && self.cpu_ms > 0.0 {
            self.cpu_times.push(self.cpu_ms);
        }
        let window = if priming { PRIME_HISTORY } else { HISTORY };
        if self.times.count < window {
            return;
        }
        // I5's scene-cost term: rare by construction (a sustained 1.5x drift).
        // It does not guess a scale — it throws away evidence gathered under a
        // different scene so the next decision is made on post-change frames.
        if self.cost_shifted() {
            self.reset_window();
            return;
        }
        let mean = self.times.mean();
        // Real GPU spans when we have them; the scene's CPU cost otherwise.
        // Never the frame interval itself: that would make every idle gap and
        // every CPU-bound frame look render-bound.
        let render_mean = if self.gpu_times.count > 0 {
            self.gpu_times.mean()
        } else if self.cpu_times.count > 0 {
            self.cpu_times.mean()
        } else {
            0.0
        };
        let render_bound = render_mean > mean * 0.625;
        if mean > RES_OVER_MS {
            self.under = 0;
            self.up_soft = 0;
            self.over = self.over.saturating_add(1);
            let before = self.factor;
            if render_bound
                && self.over >= if priming { PRIME_OVER_FRAMES } else { RES_OVER_FRAMES }
                && self.factor > self.floor
                && self.px >= RES_MIN_PX
            {
                // I6: with enough real GPU spans, price a pixel from two
                // measurements and go straight there. Without them the fixed
                // step is the only thing the evidence supports.
                let next = if self.gpu_times.count >= RES_FIT_MIN_SAMPLES {
                    self.estimate(mean)
                } else {
                    self.factor * RES_DOWN_STEP
                };
                // I7: a window half again over the target is not a brush but
                // a miss — the realloc hitch still paces the cuts, but the
                // next may be decided sooner on a plunging frame rate.
                let settle = if mean > RES_SEVERE_MS { RES_SETTLE_SEVERE } else { RES_SETTLE };
                self.step_settle(next, settle);
            }
            // I2's safety valve: over target for a long time without moving
            // means this knob cannot help (no timestamp evidence, already at
            // the floor, or too few pixels). Let detail take over.
            if (self.factor - before).abs() < 1e-6 {
                self.stalled_for = self.stalled_for.saturating_add(1);
                if self.stalled_for >= RES_STALL_FRAMES {
                    self.stalled = true;
                }
            }
        } else if mean < RES_UNDER_MS {
            self.over = 0;
            self.under = if climb_ok { self.under.saturating_add(1) } else { 0 };
            self.up_soft = 0;
            if climb_ok {
                self.stalled_for = 0;
                self.stalled = false;
                self.learn_budget();
                // Deep headroom is where the phone actually lives (7.15 ms against
                // a 16.667 ms target), and it used to get the *slowest* path: a
                // fixed 4 % crawl every 150 frames, while the measured solve was
                // wired only to the narrow band just below the target. Backwards.
                // Solve when two measurements price a pixel; otherwise crawl, with
                // the wait scaled to how much of the climb budget is really in use.
                if self.under >= under_wait(mean) && self.factor < RES_MAX {
                    let next = if self.gpu_times.count >= RES_FIT_MIN_SAMPLES {
                        self.estimate_up(mean)
                    } else {
                        self.factor * RES_UP_STEP
                    };
                    self.step(next);
                }
            }
        } else if mean < RES_UP_AIM_MS && self.factor < RES_MAX {
            // H2: soft headroom. Above the old climb trigger but still below the
            // frame-rate target, so there is room to hand pixels back that the
            // old dead band simply refused to spend. A viewport that landed at
            // 71 fps used to stay there forever at 53 % scale.
            self.over = 0;
            self.under = 0;
            if climb_ok {
                self.stalled_for = 0;
                self.stalled = false;
                self.learn_budget();
                self.up_soft = self.up_soft.saturating_add(1);
                if self.up_soft >= RES_UP_SOLVE_FRAMES {
                    let next = if self.gpu_times.count >= RES_FIT_MIN_SAMPLES {
                        self.estimate_up(mean)
                    } else {
                        self.factor * RES_UP_STEP
                    };
                    self.step(next);
                }
            }
        } else {
            // Inside the dead band: this pixel count demonstrably works.
            self.over = 0;
            self.under = 0;
            self.up_soft = 0;
            if climb_ok {
                self.stalled_for = 0;
                self.stalled = false;
                self.learn_budget();
            }
        }
    }

    /// H2: the mirror of [`Self::estimate`], for handing pixels back.
    ///
    /// Same two measured points and the same pair of affine fits, but aiming at
    /// `RES_UP_AIM_MS` and keeping the **smaller** pixel count of the two
    /// answers. Downward the rule was "never cut deeper than the other model
    /// thinks is needed"; upward it is "never grow past what the other model
    /// thinks is safe". Both directions are conservative about the preview.
    ///
    /// The aim point sits below `RES_TARGET_MS`, which is where a downward solve
    /// lands, so the two directions cannot chase each other.
    /// I6/H2: solve for the resolution instead of crawling to it, from the
    /// deep-headroom band as well as the narrow one. See [`under_wait`].
    fn estimate_up(&mut self, mean: f32) -> f32 {
        let up = self.factor * RES_UP_STEP;
        let gpu = self.gpu_times.mean();
        let px = self.px;
        if self.fit_len == RES_FIT_POINTS {
            self.fit.copy_within(1.., 0);
            self.fit_len -= 1;
        }
        self.fit[self.fit_len] = (px, gpu, mean);
        self.fit_len += 1;
        let mut best: Option<(u32, f32, f32)> = None;
        for &(p0, g0, m0) in &self.fit[..self.fit_len] {
            let spread = px.abs_diff(p0);
            if (spread as f32) < RES_FIT_SPREAD * px.max(p0) as f32 {
                continue;
            }
            if best.is_none_or(|(b, _, _)| spread > px.abs_diff(b)) {
                best = Some((p0, g0, m0));
            }
        }
        let Some((p0, g0, m0)) = best else {
            return up;
        };
        let dpx = px as f32 - p0 as f32;
        let mut want = 0.0_f32;
        let per_px = (gpu - g0) / dpx;
        if per_px > 1e-9 {
            let fixed = gpu - per_px * px as f32;
            let overhead = (mean - gpu).max(0.0);
            let solved = (RES_UP_AIM_MS - overhead - fixed) / per_px;
            if solved > 0.0 {
                want = solved;
            }
        }
        let frame_per_px = (mean - m0) / dpx;
        if frame_per_px > 1e-9 {
            let fixed = mean - frame_per_px * px as f32;
            let solved = (RES_UP_AIM_MS - fixed) / frame_per_px;
            if solved > 0.0 && (want <= 0.0 || solved < want) {
                want = solved;
            }
        }
        if want <= 0.0 || self.native_px == 0 {
            return up;
        }
        let solved = (want / self.native_px as f32).sqrt();
        // At least a normal step, at most one bounded gain, never above native.
        let next = solved.max(up).min(self.factor * RES_UP_MAX_GAIN).min(RES_MAX);
        if next > up + 1e-6 {
            self.up_solves += 1;
        }
        next
    }

    /// I6: solve for the resolution instead of crawling to it.
    ///
    /// Eight 8 % steps take ~20 s on a phone that opens a heavy place at 27 fps,
    /// and every one of those seconds is spent looking at a viewport that was
    /// going to shrink anyway. Two measurements at different pixel counts price
    /// a pixel, and the price answers the question directly.
    ///
    /// Two independent affine fits, and the **less aggressive** answer wins:
    ///
    /// - the **GPU span**, which a presentation cap (vsync, a 30 Hz panel, a
    ///   thermal limiter) never clips, with the non-GPU part of the frame
    ///   measured now and subtracted from the budget;
    /// - the **frame interval**, which absorbs any overhead that does grow with
    ///   pixels, but which a cap can flatten into a fake, too-small slope.
    ///
    /// Each is wrong in the opposite direction, so taking the larger pixel count
    /// means neither can cut deeper than the other thinks is needed. That is the
    /// whole safety argument: the estimate may be optimistic about what the
    /// device can keep, never pessimistic.
    ///
    /// Falls back to the fixed step whenever the evidence cannot support a fit:
    /// one point only, two points too close together, a flat or negative slope
    /// (pixels are not what costs), or a solve saying even zero pixels would miss
    /// the target. The climb back is deliberately *not* solved: giving pixels
    /// back stays the slow, measured direction it has always been.
    fn estimate(&mut self, mean: f32) -> f32 {
        let down = self.factor * RES_DOWN_STEP;
        let gpu = self.gpu_times.mean();
        let px = self.px;
        if self.fit_len == RES_FIT_POINTS {
            self.fit.copy_within(1.., 0);
            self.fit_len -= 1;
        }
        self.fit[self.fit_len] = (px, gpu, mean);
        self.fit_len += 1;
        // The widest separation is the best-conditioned slope.
        let mut best: Option<(u32, f32, f32)> = None;
        for &(p0, g0, m0) in &self.fit[..self.fit_len] {
            let spread = px.abs_diff(p0);
            if (spread as f32) < RES_FIT_SPREAD * px.max(p0) as f32 {
                continue;
            }
            if best.is_none_or(|(b, _, _)| spread > px.abs_diff(b)) {
                best = Some((p0, g0, m0));
            }
        }
        let Some((p0, g0, m0)) = best else {
            return down;
        };
        let dpx = px as f32 - p0 as f32;
        let mut want = 0.0_f32;
        let per_px = (gpu - g0) / dpx;
        if per_px > 1e-9 {
            let fixed = gpu - per_px * px as f32;
            let overhead = (mean - gpu).max(0.0);
            let solved = (RES_TARGET_MS - overhead - fixed) / per_px;
            if solved > 0.0 {
                want = solved;
            }
        }
        let frame_per_px = (mean - m0) / dpx;
        if frame_per_px > 1e-9 {
            let fixed = mean - frame_per_px * px as f32;
            let solved = (RES_TARGET_MS - fixed) / frame_per_px;
            if solved > want {
                want = solved;
            }
        }
        if want <= 0.0 || self.native_px == 0 {
            return down;
        }
        let solved = (want / self.native_px as f32).sqrt();
        // Never plunge past one halving, and never move less than a normal step.
        let next = solved.max(self.factor * RES_FIT_MAX_CUT).min(down);
        if next < down - 1e-6 {
            self.solves += 1;
        }
        next
    }

    /// Record the current pixel count as what this device affords, together
    /// with the scene cost it was achieved under. Only called when the frame
    /// rate is at or above the target, so a struggling frame never teaches the
    /// budget that its own inadequate resolution is fine.
    fn learn_budget(&mut self) {
        if self.px < RES_MIN_PX {
            return;
        }
        self.budget_px = self.px as f32;
        if self.cost_ref <= 0.0 && self.cost.count > 0 {
            self.cost_ref = self.cost.mean();
        }
    }

    /// I5: derive the scale from the learned budget instead of searching for it.
    ///
    /// A **resize** (minimizing Explorer/Properties, rotating the phone) does not
    /// change how many pixels this device can afford, only how many the rect
    /// asks for — so the new scale follows immediately rather than after ~2 s of
    /// sag. The scene-cost term lives in `cost_shifted`.
    fn apply_budget(&mut self) {
        if self.budget_px <= 0.0 || self.native_px == 0 {
            return;
        }
        let want = (self.budget_px / self.native_px as f32).sqrt();
        self.factor = want.clamp(self.floor, RES_MAX);
    }

    /// Whether the scene got substantially heavier or lighter than the one the
    /// current evidence describes, so that evidence should be dropped.
    ///
    /// Deliberately **not** a scale prediction. An earlier draft multiplied the
    /// budget by `old_cost / new_cost`, which is wrong twice over: the measured
    /// loop already prices the new scene into the budget, so the estimate
    /// double-corrected; and because the budget is re-learned on every calm
    /// frame, the reference chased the drift and the term never fired at all.
    /// What a complexity change genuinely calls for is *fresh evidence*, and
    /// that is all this does. The pixel budget stays complexity-aware because it
    /// is learned under whatever scene is on screen.
    fn cost_shifted(&mut self) -> bool {
        if self.cost.count < HISTORY || self.cost_ref <= 0.0 {
            return false;
        }
        let now = self.cost.mean();
        if now <= 0.0 {
            return false;
        }
        let ratio = self.cost_ref / now;
        if ratio <= COST_RATIO && ratio >= 1.0 / COST_RATIO {
            return false;
        }
        self.cost_ref = now;
        // I6: the priced pixel belonged to the old scene. Keep the budget (it is
        // re-learned on every calm frame) but never fit across the change.
        self.fit_len = 0;
        true
    }

    fn step(&mut self, next: f32) {
        self.step_settle(next, RES_SETTLE);
    }

    /// Down-cut with the settle chosen by severity (I7); the raise path keeps
    /// the full RES_SETTLE through `step`.
    fn step_settle(&mut self, next: f32, settle: u16) {
        self.factor = next.clamp(self.floor, RES_MAX);
        self.stalled_for = 0;
        self.stalled = false;
        self.reset_window_settle(settle);
    }

    fn reset_window(&mut self) {
        self.reset_window_settle(RES_SETTLE);
    }

    fn reset_window_settle(&mut self, settle: u16) {
        self.times = History::default();
        self.gpu_times = History::default();
        self.cpu_times = History::default();
        self.over = 0;
        self.under = 0;
        self.up_soft = 0;
        self.settle = settle;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_severe_window_shortens_the_post_cut_settle() {
        const NATIVE_TEST: u32 = 2146 * 677;
        let mut g = AdaptiveScale::with_floor(true, RES_MIN);
        // ~100 ms frames: half again over the 16.67 ms target, GPU-bound. The
        // first frame only establishes the pixel count; we stop the moment the
        // step lands, so `settle` is its post-cut value.
        let mut steps = 0;
        for _ in 0..400 {
            let before = g.factor();
            g.observe(100.0, Some(80.0), NATIVE_TEST, true);
            if (g.factor() - before).abs() > 1e-6 {
                steps += 1;
                break;
            }
        }
        assert_eq!(steps, 1, "the governor must have cut once");
        assert_eq!(g.settle, RES_SETTLE_SEVERE, "a severe miss hands the next decision back sooner");
    }

    #[test]
    fn a_mild_window_keeps_the_full_settle() {
        const NATIVE_TEST: u32 = 2146 * 677;
        let mut g = AdaptiveScale::with_floor(true, RES_MIN);
        // ~20 ms frames: over the 17.33 ms band but nowhere near a miss.
        let mut steps = 0;
        for _ in 0..400 {
            let before = g.factor();
            g.observe(20.0, Some(15.0), NATIVE_TEST, true);
            if (g.factor() - before).abs() > 1e-6 {
                steps += 1;
                break;
            }
        }
        assert_eq!(steps, 1, "the governor must have cut once");
        assert_eq!(g.settle, RES_SETTLE);
    }

    #[test]
    fn idle_probes_never_hand_pixels_back() {
        const NATIVE_TEST: u32 = 2146 * 677;
        let mut g = AdaptiveScale::with_floor(true, RES_MIN);
        // Establish the pixel count, then cut on a severe window.
        g.observe(100.0, Some(80.0), NATIVE_TEST, true);
        for _ in 0..400 {
            let before = g.factor();
            g.observe(100.0, Some(80.0), NATIVE_TEST, true);
            if (g.factor() - before).abs() > 1e-6 {
                break;
            }
        }
        let cut = g.factor();
        assert!(cut < RES_MAX, "the severe window must have cut once");
        // Deep headroom from idle probe frames: the scale holds.
        for _ in 0..2000 {
            g.observe_probe(5.0, Some(5.0), NATIVE_TEST, true);
        }
        assert_eq!(g.factor(), cut, "a probe never hands pixels back");
        // Real (edit, moving) frames still earn the climb.
        let mut climbed = false;
        for _ in 0..4000 {
            let before = g.factor();
            g.observe(5.0, Some(5.0), NATIVE_TEST, true);
            if (g.factor() - before).abs() > 1e-6 {
                climbed = true;
                break;
            }
        }
        assert!(climbed, "real frames still earn the climb");
    }

    #[test]
    fn restore_hands_back_the_pre_play_level_without_raising() {
        let mut automatic = Automatic::default();
        let entry = automatic.level();
        // A climb earned during the session (e.g. looking at empty sky).
        automatic.level = entry + 4;
        assert!(automatic.restore(entry));
        assert_eq!(automatic.level(), entry);
        // Never raises: a target above the current level is refused.
        assert!(!automatic.restore(entry + 4));
        assert_eq!(automatic.level(), entry);
        // Same-level restore is a no-op.
        assert!(!automatic.restore(entry));
    }

    #[test]
    fn restore_resets_the_evidence_windows_like_a_step() {
        let mut automatic = Automatic::default();
        let entry = automatic.level();
        automatic.level = entry + 2;
        let over = automatic.over_target_total();
        for _ in 0..3 {
            automatic.observe(80.0, Some(80.0));
        }
        assert!(automatic.over_target_total() > over);
        assert!(automatic.restore(entry));
        assert_eq!(automatic.times.count, 0);
        assert_eq!(automatic.averages.count, 0);
        assert_eq!(automatic.over_budget, 0);
    }

    #[test]
    fn over_target_total_counts_only_over_budget_observations() {
        let mut smooth = Automatic::default();
        for _ in 0..10 {
            smooth.observe(5.0, Some(5.0));
        }
        assert_eq!(smooth.over_target_total(), 0);
        let mut hot = Automatic::default();
        for _ in 0..5 {
            hot.observe(90.0, Some(90.0));
        }
        assert!(hot.over_target_total() > 0);
    }

    #[test]
    fn fast_backoff_and_slow_recovery() {
        let mut automatic = Automatic::default();
        for _ in 0..5 {
            // Real GPU evidence: a downstep has to be the GPU's doing.
            automatic.observe(80.0, Some(80.0));
        }
        assert_eq!(automatic.level, START_LEVEL - 1);
        for _ in 0..149 {
            automatic.observe(16.0, None);
        }
        assert_eq!(automatic.level, START_LEVEL - 1);
        automatic.observe(16.0, None);
        assert_eq!(automatic.level, START_LEVEL);
    }

    #[test]
    fn non_render_work_does_not_trigger_a_normal_downshift() {
        let mut automatic = Automatic::default();
        for _ in 0..100 {
            automatic.observe(50.0, Some(12.0));
        }
        assert_ne!(automatic.level, START_LEVEL - 1);
    }

    #[test]
    fn sustained_non_render_work_does_not_trigger_fast_backoff() {
        let mut automatic = Automatic::default();
        for _ in 0..32 {
            automatic.observe(90.0, Some(14.0));
        }
        assert_eq!(automatic.level, START_LEVEL);
    }

    #[test]
    fn a_long_idle_gap_does_not_lower_quality() {
        let mut automatic = Automatic::default();
        for _ in 0..200 {
            automatic.observe(1000.0, None);
        }
        assert_eq!(automatic.level, START_LEVEL);
    }

    #[test]
    fn lower_levels_reduce_draw_distance_and_optional_passes() {
        assert_eq!(Profile(1).distance(), 500.0);
        assert!(!Profile(1).ssao());
        assert!(!Profile(1).clouds());
        assert_eq!(Profile(21).distance(), 100000.0);
        assert!(Profile(21).ssao());
        assert_eq!(
            Profile(21).particle_budget(),
            rustudio_core::mech::FX_PARTICLES_MAX
        );
    }

    #[test]
    fn small_part_cull_cutoff_matches_studio_endpoints() {
        // At 1080p, diameter cutoff interpolates linearly from 8.0 px (L0) to
        // 1.0 px (L21), with radius = half diameter.
        assert!((Profile::at(21).lod_radius_pixels(1080) - 0.5).abs() < 1e-5);
        assert!((Profile::at(8).lod_radius_pixels(1080) - (0.5 * (8.0 - 7.0 * 8.0 / 21.0))).abs() < 1e-5);
        assert!((Profile::at(1).lod_radius_pixels(1080) - (0.5 * (8.0 - 7.0 / 21.0))).abs() < 1e-5);
    }

    #[test]
    fn post_fx_tier_and_cutoffs_match_studio() {
        assert_eq!(Profile::at(1).post_fx_tier(), 0);
        assert_eq!(Profile::at(7).post_fx_tier(), 0);
        assert_eq!(Profile::at(8).post_fx_tier(), 1);
        assert_eq!(Profile::at(11).post_fx_tier(), 1);
        assert_eq!(Profile::at(12).post_fx_tier(), 2);
        assert_eq!(Profile::at(15).post_fx_tier(), 2);
        assert_eq!(Profile::at(16).post_fx_tier(), 3);
        assert_eq!(Profile::at(21).post_fx_tier(), 3);
        assert!(!Profile::at(5).bloom());
        assert!(Profile::at(6).bloom());
        assert!(!Profile::at(15).depth_of_field());
        assert!(Profile::at(16).depth_of_field());
        assert!(!Profile::at(15).sun_rays());
        assert!(Profile::at(16).sun_rays());
    }

    #[test]
    fn default_starts_at_normal_level_without_weak_gpu() {
        let automatic = Automatic::default();
        assert_eq!(automatic.level, START_LEVEL);
    }

    #[test]
    fn tiny_fluctuations_within_hysteresis_deadband_do_not_thrash() {
        let mut automatic = Automatic::default();
        // At START_LEVEL (5), TARGET_MS is 34 ms: downshift needs > 36 ms,
        // upshift needs < 34 * 0.8 - 1.0 = 26.2 ms. Fluctuations between
        // 28 ms and 35.5 ms must never step up or down.
        for i in 0..400 {
            let ms = if i % 2 == 0 { 28.0 } else { 35.5 };
            automatic.observe(ms, Some(ms));
        }
        assert_eq!(automatic.level, START_LEVEL);
    }

    #[test]
    fn cooldown_prevents_immediate_repeated_steps() {
        let mut automatic = Automatic::default();
        // Trigger a normal downshift after the initial 100-frame down_delay.
        for _ in 0..100 {
            automatic.observe(45.0, Some(45.0));
        }
        assert_eq!(automatic.level, START_LEVEL - 1);
        // Immediately continuing at 45 ms must wait the full 100-frame down_delay.
        for _ in 0..99 {
            automatic.observe(45.0, Some(45.0));
        }
        assert_eq!(automatic.level, START_LEVEL - 1);
        automatic.observe(45.0, Some(45.0));
        assert_eq!(automatic.level, START_LEVEL - 2);
    }

    #[test]
    fn oscillation_increases_backoff_and_step_hill() {
        let mut automatic = Automatic::default();
        // Step up once after the initial 100-frame up_delay.
        for _ in 0..100 {
            automatic.observe(16.0, None);
        }
        assert_eq!(automatic.level, START_LEVEL + 1);
        assert!(automatic.last_up);
        let initial_backoff = automatic.backoff;
        let initial_hill = automatic.step_hill[usize::from(START_LEVEL)];

        // Immediately push over budget to step back down after down_delay (100 frames).
        for _ in 0..100 {
            automatic.observe(45.0, Some(45.0));
        }
        assert_eq!(automatic.level, START_LEVEL);
        assert!(automatic.backoff > initial_backoff);
        assert!(automatic.step_hill[usize::from(START_LEVEL)] > initial_hill);

        // Wait the normal 150-frame up_delay: with backoff > 1, we must NOT have stepped up yet
        // (up_delay was set using previous backoff, and after this oscillation the next downshift
        // will multiply up_delay further; verify step_hill also tightens the upshift threshold).
        let tightened_threshold = (TARGET_MS[usize::from(START_LEVEL)] * 0.8
            - automatic.step_hill[usize::from(START_LEVEL)])
        .max(17.5);
        // Feed frames just above the tightened threshold (but below the un-penalized threshold).
        for _ in 0..200 {
            automatic.observe(tightened_threshold + 0.3, Some(tightened_threshold + 0.3));
        }
        assert_eq!(automatic.level, START_LEVEL);
    }

    /// The phone bug: a healthy device renders at 5.8 ms against a 16.7 ms
    /// budget, so `wants_gpu()` disarms the timestamp queries -- and the detail
    /// controller read the missing sample as "the GPU did it", letting any CPU
    /// spike walk the level down with no GPU evidence at all.
    #[test]
    fn a_slow_frame_with_no_gpu_evidence_does_not_lower_quality() {
        let mut automatic = Automatic::default();
        for _ in 0..400 {
            automatic.observe(50.0, None);
        }
        assert_eq!(automatic.level, START_LEVEL, "no evidence is not the GPU's fault");
    }

    #[test]
    fn the_two_governors_answer_missing_evidence_the_same_way() {
        // AdaptiveScale has always fallen back to 0.0 (not render-bound). The
        // detail controller used to fall back to the frame interval, which made
        // the answer unconditionally true. Same question, same answer now.
        let mut automatic = Automatic::default();
        for _ in 0..40 {
            automatic.observe(30.0, None);
        }
        assert!(!automatic.render_bound(30.0));
        let mut g = AdaptiveScale::new(true);
        for _ in 0..40 {
            g.observe(30.0, None, PX_LARGE, true);
        }
        // Neither has GPU evidence, so neither may blame the GPU: detail holds
        // its level and resolution holds native.
        assert!(!automatic.render_bound(30.0));
        assert_eq!(automatic.level, START_LEVEL);
        assert!(g.at_native(), "resolution did not move either");
    }

    #[test]
    fn the_cpu_scene_cost_is_the_second_choice_evidence() {
        let mut automatic = Automatic::default();
        automatic.set_cpu_ms(45.0);
        for _ in 0..100 {
            automatic.observe(50.0, None);
        }
        assert_eq!(automatic.level, START_LEVEL - 1, "a measured 45 ms scene is evidence");
    }

    #[test]
    fn a_real_gpu_span_outranks_the_cpu_cost() {
        let mut automatic = Automatic::default();
        automatic.set_cpu_ms(45.0);
        for _ in 0..100 {
            // The GPU says 6 ms: the frame is not the scene's fault, so the
            // level must not fall (it may climb -- 6 ms has room).
            automatic.observe(50.0, Some(6.0));
        }
        assert!(automatic.level >= START_LEVEL, "level {}", automatic.level);
    }

    #[test]
    fn a_fast_viewport_climbs_back_off_the_lowest_level() {
        let mut automatic = Automatic::default();
        automatic.level = 1;
        for _ in 0..200 {
            automatic.observe(6.0, Some(5.0));
        }
        assert!(automatic.level > 1, "5.8 ms against a 16.7 ms budget must climb");
    }

    #[test]
    fn the_recovery_delay_is_bounded() {
        let mut automatic = Automatic::default();
        automatic.backoff = 10;
        automatic.step(false, false);
        // 150 * 10 was 1500 frames -- 25 s at 60 fps of refusing to recover.
        assert!(automatic.up_delay <= 600, "up_delay {}", automatic.up_delay);
    }

    #[test]
    fn hold_clears_the_evidence_histories_too() {
        let mut automatic = Automatic::default();
        for _ in 0..40 {
            automatic.observe(50.0, Some(48.0));
        }
        assert!(automatic.gpu_times.count > 0);
        automatic.hold(CHROME_SETTLE);
        assert_eq!(automatic.gpu_times.count, 0);
        assert_eq!(automatic.cpu_times.count, 0);
    }

    #[test]
    fn the_headroom_wait_scales_and_never_reaches_zero() {
        // Just under the climb trigger: the full, deliberate wait.
        assert_eq!(under_wait(RES_UNDER_MS), RES_UNDER_FRAMES);
        assert_eq!(under_wait(RES_UNDER_MS + 5.0), RES_UNDER_FRAMES);
        // The phone's 7.15 ms against a 13.0 ms trigger: ~55 % of the budget.
        let deep = under_wait(7.15);
        assert!(deep < RES_UNDER_FRAMES / 2 + 20, "deep wait {deep}");
        assert!(deep >= RES_UNDER_MIN_FRAMES);
        // One absurdly fast frame must not be able to step on its own.
        assert_eq!(under_wait(0.1), RES_UNDER_MIN_FRAMES);
        assert_eq!(under_wait(0.0), RES_UNDER_MIN_FRAMES);
        assert!(RES_UNDER_MIN_FRAMES >= 20);
    }

    #[test]
    fn the_wait_is_monotonic_in_the_frame_time() {
        let mut last = 0;
        for i in 0..=20 {
            let ms = RES_UNDER_MS * i as f32 / 20.0;
            let w = under_wait(ms);
            assert!(w >= last, "wait went down as frames got slower at {ms}");
            last = w;
        }
    }

    /// A phone that renders at 6.6 ms against a 17.5 ms upshift floor has room
    /// for the top level now, not in 40 seconds. One level per 150 frames made
    /// the user wait through 16 steps of quality they had already paid for —
    /// but a leap that lands three features deep (clouds + env probe + MSAA
    /// in one decision) is an unmeasured feature, and the 619 fell off the
    /// level-21 cliff at 75 ms a frame the moment it did. The surplus is
    /// still spent fast, one *feature plateau* at a time.
    #[test]
    fn a_device_with_surplus_climbs_by_plateaus_never_over_a_cliff() {
        let mut automatic = Automatic::with_target(FrameTarget::Smooth60);
        let mut visited = vec![automatic.level()];
        for _ in 0..6000 {
            automatic.observe_gated(6.6, Some(6.0), true);
            if automatic.level() != *visited.last().unwrap() {
                visited.push(automatic.level());
            }
        }
        let expected: &[u8] = if cfg!(target_os = "android") {
            // Android: shadow divisor 4->2 at 8, 2->1 at 16; MSAA only at 19.
            &[5, 6, 7, 8, 11, 12, 15, 16, 19, 20, 21]
        } else {
            // Desktop: shadow divisor 4->2 at 6, 2->1 at 14; MSAA 2x at 17, 4x at 18.
            &[5, 6, 7, 8, 11, 12, 14, 15, 16, 17, 18, 20, 21]
        };
        assert_eq!(
            visited,
            expected,
            "a climb must land ON each feature cliff, never over one"
        );
    }

    #[test]
    fn next_feature_cliff_walks_the_feature_boundaries() {
        assert_eq!(next_feature_cliff(1), 4, "shadows appear at 4");
        assert_eq!(next_feature_cliff(4), 6, "bloom at 6 (and 4->2 divisor on desktop)");
        assert_eq!(next_feature_cliff(6), 7, "detail 1 at 7");
        assert_eq!(next_feature_cliff(7), 8, "post-FX tier 1 at 8 (and 4->2 divisor on Android)");
        assert_eq!(next_feature_cliff(8), 11, "clouds at 11");
        assert_eq!(next_feature_cliff(11), 12, "post-FX tier 2 at 12");
        if cfg!(target_os = "android") {
            assert_eq!(next_feature_cliff(12), 15, "detail 2 (env probe) at 15");
            assert_eq!(next_feature_cliff(15), 16, "post-FX tier 3 (DOF, sun rays) + divisor 2->1 at 16");
        } else {
            assert_eq!(next_feature_cliff(12), 14, "divisor 2->1 at 14");
            assert_eq!(next_feature_cliff(14), 15, "detail 2 (env probe) at 15");
            assert_eq!(next_feature_cliff(15), 16, "post-FX tier 3 (DOF, sun rays) at 16");
        }
        // Multisampling switches on at 17/18 (desktop 2x/4x) and 19 (Android 2x).
        let first_msaa = if cfg!(target_os = "android") { 19 } else { 17 };
        assert_eq!(next_feature_cliff(16), first_msaa);
        if !cfg!(target_os = "android") {
            assert_eq!(next_feature_cliff(17), 18, "MSAA 4x at 18 (desktop)");
            assert_eq!(next_feature_cliff(18), 20, "SSAO at 20");
        } else {
            assert_eq!(next_feature_cliff(19), 20, "SSAO at 20");
        }
        assert_eq!(next_feature_cliff(20), MAX_LEVEL);
        assert_eq!(next_feature_cliff(MAX_LEVEL), MAX_LEVEL);
    }

    /// The other half of the rule: a device just under the threshold must not
    /// leap. It climbs one level per step, so a borderline phone cannot
    /// overshoot into a stall it then has to back out of.
    #[test]
    fn a_marginal_device_still_climbs_one_level_at_a_time() {
        let mut automatic = Automatic::default();
        let floor = automatic.target.up_floor();
        let just_under = floor - 0.3;
        for _ in 0..100 {
            automatic.observe(just_under, Some(just_under));
        }
        assert_eq!(automatic.level, START_LEVEL + 1, "one level, not a leap");
        for _ in 0..200 {
            automatic.observe(just_under, Some(just_under));
        }
        assert_eq!(automatic.level, START_LEVEL + 2, "still one at a time");
    }

    /// The jump is clamped by the profile, not by arithmetic luck.
    #[test]
    fn a_big_step_never_leaves_the_level_range() {
        let mut automatic = Automatic::default();
        automatic.step_by(100, false);
        assert_eq!(automatic.level, MAX_LEVEL);
        automatic.step_by(-100, false);
        assert_eq!(automatic.level, 1);
    }

    /// The tables and MAX_LEVEL were independent constants, which is how a
    /// `row + 1` could walk off the end. They are tied together now; this pins
    /// it so adding a level to one table without the others fails here.
    #[test]
    fn every_level_table_has_one_row_per_level() {
        let n = usize::from(MAX_LEVEL);
        assert_eq!(TARGET_MS.len(), n);
        assert_eq!(TARGET_MS_60.len(), n);
        assert_eq!(DRAW_DISTANCE.len(), n);
        assert_eq!(SPRITE_QUALITY.len(), n);
        assert_eq!(Automatic::default().step_hill.len(), n);
    }

    /// The high levels are newly reachable on a phone, so every profile row is
    /// read here rather than only the two the controller tests visit.
    #[test]
    fn every_profile_level_reads_its_tables_safely() {
        for level in 1..=MAX_LEVEL {
            let p = Profile::at(level);
            assert_eq!(p.level(), level);
            assert!(p.distance() > 0.0, "level {level}");
            let _ = p.particle_budget();
            let _ = p.samples();
            let _ = p.shadow_tile_divisor();
            let _ = p.lod_radius_pixels(1080);
            let _ = p.grass();
            let _ = p.detail();
        }
        assert_eq!(Profile::at(0).level(), 1, "clamped below");
        assert_eq!(Profile::at(u8::MAX).level(), MAX_LEVEL, "clamped above");
    }

    /// The crash on the phone (moto g85, Adreno 619): `index out of bounds: the
    /// len is 21 but the index is 21` at the upshift threshold, twice, 10-15 s
    /// into a Baseplate. `targets` has one row per level and `row = level - 1`,
    /// so at MAX_LEVEL the row above does not exist. The `level < MAX_LEVEL`
    /// guard was there all along -- but the index was evaluated before it.
    ///
    /// Nothing caught it because nothing reached the ceiling: the governor was
    /// pinned at level 1 by the deep-headroom crawl. Fixing the recovery let a
    /// healthy phone climb to 21, and the success path panicked.
    #[test]
    fn observing_at_the_maximum_level_does_not_panic() {
        let mut automatic = Automatic::default();
        automatic.level = MAX_LEVEL;
        for _ in 0..600 {
            automatic.observe(1.0, Some(1.0));
        }
        assert_eq!(automatic.level, MAX_LEVEL, "the ceiling holds");
    }

    /// Every level, not just the two the other tests visit: the off-by-one was
    /// invisible at START_LEVEL and fatal one row past the last.
    #[test]
    fn every_level_is_safe_to_observe_at() {
        for level in 1..=MAX_LEVEL {
            let mut automatic = Automatic::default();
            automatic.level = level;
            for _ in 0..200 {
                automatic.observe(1.0, Some(1.0));
            }
            assert!(
                (1..=MAX_LEVEL).contains(&automatic.level),
                "level {level} left the range: {}",
                automatic.level
            );
        }
    }

    /// The whole climb the phone actually made, from the start level to the top
    /// and then a while sitting there. This is the regression test for the
    /// crash: it must reach MAX_LEVEL and keep running.
    #[test]
    fn a_fast_device_climbs_to_the_top_and_stays_there() {
        let mut automatic = Automatic::default();
        // 16 steps, each waiting out up_delay (150) and MIN_STEP_GAP.
        for _ in 0..6000 {
            automatic.observe(2.0, Some(2.0));
        }
        assert_eq!(automatic.level, MAX_LEVEL, "a 2 ms frame buys every level");
        for _ in 0..1000 {
            automatic.observe(2.0, Some(2.0));
        }
        assert_eq!(automatic.level, MAX_LEVEL);
    }

    /// The 60 fps policy has its own table and its own upshift floor; it walks
    /// the same row arithmetic, so it needs the same ceiling.
    #[test]
    fn the_sixty_fps_target_is_safe_at_the_ceiling_too() {
        let mut automatic = Automatic::with_target(FrameTarget::Smooth60);
        automatic.level = MAX_LEVEL;
        for _ in 0..400 {
            automatic.observe(1.0, Some(1.0));
        }
        assert_eq!(automatic.level, MAX_LEVEL);
    }

    // ---------------------------------------------- adaptive resolution (G2)

    /// The two measured points from the Moto G85 5G / Adreno 619 screenshots:
    /// Explorer + Properties docked vs minimized, same empty place.
    const PX_SMALL: u32 = 430_000;
    const PX_LARGE: u32 = 1_540_000;

    /// Feed `n` identical frames and return how many it took for the factor to
    /// move at all (`None` if it never did).
    fn frames_until_change(g: &mut AdaptiveScale, ms: f32, render: f32, px: u32, n: usize) -> Option<usize> {
        let start = g.factor();
        for i in 1..=n {
            g.observe(ms, Some(render), px, true);
            if (g.factor() - start).abs() > 1e-6 {
                return Some(i);
            }
        }
        None
    }

    #[test]
    fn resolution_bands_are_ordered_and_the_floor_keeps_half_the_scale() {
        assert!(RES_UNDER_MS < RES_TARGET_MS && RES_TARGET_MS < RES_OVER_MS);
        assert!(RES_MIN < RES_MAX && RES_MIN >= 0.5);
        assert!(RES_DOWN_STEP < 1.0 && RES_UP_STEP > 1.0);
        // Growing back must need more evidence than shrinking.
        assert!(RES_UNDER_FRAMES > RES_OVER_FRAMES);
    }

    #[test]
    fn a_viewport_that_already_holds_sixty_stays_at_native_resolution() {
        let mut g = AdaptiveScale::new(true);
        // The small-viewport case: 120 fps. Nothing may be taken away.
        for _ in 0..2000 {
            g.observe(8.3, Some(7.0), PX_SMALL, true);
        }
        assert_eq!(g.factor(), RES_MAX);
        // And a device that holds 60 fps at the *large* size keeps native too.
        let mut g = AdaptiveScale::new(true);
        for _ in 0..2000 {
            g.observe(16.0, Some(15.0), PX_LARGE, true);
        }
        assert_eq!(g.factor(), RES_MAX, "16 ms is inside the dead band: no quality loss");
    }

    #[test]
    fn the_measured_fifty_fps_viewport_shrinks_and_stops_above_the_floor() {
        let mut g = AdaptiveScale::new(true);
        // 20 ms = the 50 fps of the maximized viewport, render-bound.
        assert!(frames_until_change(&mut g, 20.0, 18.0, PX_LARGE, 400).is_some());
        assert!(g.factor() < RES_MAX);
        assert!(g.factor() >= RES_MIN);
        // One step is a 9 %-ish linear reduction, which the linear fit of the
        // two measurements puts right at the 60 fps point.
        assert!(g.factor() > 0.85, "one step should be mild, got {}", g.factor());
    }

    /// Entering a heavy scene (Play on Flat Terrain, 1.1M tris) used to sit
    /// behind 32 samples of the edit viewport's cheap frames: two seconds of
    /// slideshow while the mean caught up. After `prime_for_scene` the
    /// governor judges on eight fresh samples and a quarter of the over-
    /// target wait — the first cut lands in ~8 frames, not ~32.
    #[test]
    fn priming_for_a_scene_change_cuts_the_reaction_time() {
        let mut cold = AdaptiveScale::new(true);
        let cold_frames = frames_until_change(&mut cold, 25.0, 22.0, PX_LARGE, 400);
        assert!(cold_frames.is_some_and(|f| f >= HISTORY), "unprimed reaction took {cold_frames:?}");

        let mut warm = AdaptiveScale::new(true);
        warm.prime_for_scene();
        let warm_frames = frames_until_change(&mut warm, 25.0, 22.0, PX_LARGE, 400);
        assert!(warm_frames.is_some_and(|f| f <= PRIME_SETTLE as usize + PRIME_HISTORY + PRIME_OVER_FRAMES as usize + 1),
            "primed reaction took {warm_frames:?}");
    }

    /// The detail twin: a fresh governor carries a 100-frame down_delay and a
    /// 32-frame window, so entering Play on a heavy scene was punished long
    /// before the first level could fall. Priming clears both; the upshift
    /// gates are untouched.
    #[test]
    fn priming_the_detail_governor_shortens_the_history_gate() {
        let mut primed = Automatic::with_target(FrameTarget::Smooth60);
        primed.prime_for_scene();
        for _ in 0..PRIME_HISTORY {
            primed.observe_gated(25.0, Some(22.0), true);
        }
        assert_eq!(primed.level, START_LEVEL - 1, "the primed scene steps down on fresh evidence");

        let mut cold = Automatic::with_target(FrameTarget::Smooth60);
        for _ in 0..PRIME_HISTORY {
            cold.observe_gated(25.0, Some(22.0), true);
        }
        assert_eq!(cold.level, START_LEVEL, "the cold governor is stuck behind its window");
    }

    #[test]
    fn a_cpu_bound_frame_is_not_answered_with_fewer_pixels() {
        let mut g = AdaptiveScale::new(true);
        // 40 ms frame but only 6 ms of scene: Luau or physics is the cost.
        for _ in 0..2000 {
            g.observe(40.0, Some(6.0), PX_LARGE, true);
        }
        assert_eq!(g.factor(), RES_MAX, "blurring the viewport cannot fix a CPU-bound frame");
    }

    /// The trap this governor had to be written around: in Edit the app sleeps
    /// up to 300 ms between frames when nothing is pending (src/app.rs
    /// `finish_frame`), so a long interval alone is not pressure. The scene cost
    /// is what separates an idle viewport from a struggling one.
    #[test]
    fn an_idle_edit_viewports_long_gaps_are_not_pressure() {
        let mut g = AdaptiveScale::new(true);
        for _ in 0..3000 {
            g.observe(300.0, Some(4.0), PX_LARGE, true);
        }
        assert_eq!(g.factor(), RES_MAX, "3 fps of *idle* is not 3 fps of rendering");
        // Mixed: mostly idle with a few genuinely slow frames. Still no evidence.
        let mut g = AdaptiveScale::new(true);
        for i in 0..3000 {
            if i % 16 == 0 {
                g.observe(20.0, Some(18.0), PX_LARGE, true);
            } else {
                g.observe(300.0, Some(4.0), PX_LARGE, true);
            }
        }
        assert_eq!(g.factor(), RES_MAX);
    }

    #[test]
    fn headroom_hands_the_pixels_back() {
        let mut g = AdaptiveScale::new(true);
        for _ in 0..400 {
            g.observe(20.0, Some(18.0), PX_LARGE, true);
        }
        assert!(g.factor() < RES_MAX);
        // The scene got cheaper (or the panels came back): climb to native.
        for _ in 0..4000 {
            g.observe(8.3, Some(7.0), PX_LARGE, true);
        }
        assert_eq!(g.factor(), RES_MAX);
    }

    /// The phone's case, with an affine cost so there is a slope to price a
    /// pixel with: 1 ms fixed GPU + 4 ms across native pixels, 5.15 ms of
    /// non-GPU overhead. At the floor that is 7.15 ms/frame; at native 10.15 --
    /// so native is affordable and the governor has to find it.
    ///
    /// Before, the deep-headroom band crawled 4 % every 150 frames while the
    /// measured solve was wired only to the narrow band just under the target:
    /// ~4100 frames (~29 s) of uninterrupted representative frames to undo one
    /// excursion to the floor. Any UI animation resets the window, so on a phone
    /// in use it never finished -- and detail, gated on `at_native()`, sat at
    /// level 1 the whole time (`q gate not native` in 907 of 1049 frames).
    #[test]
    fn deep_headroom_solves_back_to_native_instead_of_crawling() {
        const OVERHEAD: f32 = 5.15;
        let costs = |px: u32| {
            let gpu = 1.0 + 4.0 * px as f32 / PX_LARGE as f32;
            (gpu + OVERHEAD, gpu)
        };
        let mut g = AdaptiveScale::new(true);
        // Drive it to the floor first.
        for _ in 0..4000 {
            g.set_context(PX_LARGE, 100.0, 1.0);
            g.observe(100.0, Some(95.0), PX_LARGE, true);
        }
        assert_eq!(g.factor(), RES_MIN);
        let mut frames = 0;
        for i in 1..=3000 {
            let px = (PX_LARGE as f32 * g.factor() * g.factor()) as u32;
            let (ms, gpu) = costs(px);
            g.set_context(PX_LARGE, 100.0, 1.0);
            g.observe(ms, Some(gpu), px, true);
            frames = i;
            if g.factor() >= RES_MAX - 1e-6 {
                break;
            }
        }
        assert_eq!(g.factor(), RES_MAX, "native is affordable and must be reached");
        assert!(frames < 1200, "took {frames} frames; the crawl needed ~4100");
        assert!(g.up_solves() > 0, "the solve must be the thing that got it there");
        // And it stops at native rather than overshooting into a slow frame.
        assert!(costs(PX_LARGE).0 < RES_TARGET_MS);
    }

    #[test]
    fn it_never_goes_below_the_floor_however_slow_the_frame() {
        let mut g = AdaptiveScale::new(true);
        for _ in 0..4000 {
            g.observe(100.0, Some(95.0), PX_LARGE, true);
        }
        assert_eq!(g.factor(), RES_MIN, "past the floor the detail profile is the knob, not pixels");
    }

    #[test]
    fn a_resize_restarts_the_evidence_instead_of_reacting_to_the_old_size() {
        let mut g = AdaptiveScale::new(true);
        for _ in 0..400 {
            g.observe(20.0, Some(18.0), PX_LARGE, true);
        }
        let shrunk = g.factor();
        assert!(shrunk < RES_MAX);
        // The panels came back: a new, much smaller target. The first frames
        // must not step again on the strength of the old samples.
        for _ in 0..60 {
            g.observe(20.0, Some(18.0), PX_SMALL, true);
        }
        assert_eq!(g.factor(), shrunk, "a new size needs its own evidence window");
    }

    #[test]
    fn cached_texture_idle_and_absurd_frames_are_not_samples() {
        let mut g = AdaptiveScale::new(true);
        g.observe(20.0, Some(18.0), PX_LARGE, true); // establishes px
        for _ in 0..3000 {
            // A UI-only animation frame reused the scene texture: not pressure.
            g.observe(90.0, Some(85.0), PX_LARGE, false);
        }
        assert_eq!(g.factor(), RES_MAX);
        for _ in 0..3000 {
            // An edit viewport that slept until input arrived.
            g.observe(900.0, Some(850.0), PX_LARGE, true);
            g.observe(0.0, Some(0.0), PX_LARGE, true);
            g.observe(f32::NAN, None, PX_LARGE, true);
        }
        assert_eq!(g.factor(), RES_MAX);
    }

    #[test]
    fn an_idle_gap_with_a_cheap_scene_is_not_evidence() {
        let mut g = AdaptiveScale::new(true);
        g.observe(20.0, Some(18.0), PX_LARGE, true); // establishes px
        for _ in 0..300 {
            // The edit viewport slept 300 ms between wakes; the scene itself
            // costs 8 ms at this resolution, so the gap is re-cast at that
            // cost and is nothing like a struggling viewport.
            g.observe(300.0, Some(8.0), PX_LARGE, true);
        }
        assert!(
            !g.exhausted(),
            "an idle gap with a cheap scene is not evidence of pressure"
        );
    }

    /// A slept gap re-priced at the scene's span prices the absence of
    /// work, not the viewport: it may trim, never hand pixels back. That
    /// is what raised resolution on a static Baseplate at idle and dropped
    /// the frame rate the moment the user touched the UI.
    #[test]
    fn an_idle_gap_recast_at_scene_cost_never_hands_pixels_back() {
        let mut g = AdaptiveScale::new(true);
        for _ in 0..400 {
            g.observe(20.0, Some(18.0), PX_LARGE, true);
        }
        let trimmed = g.factor();
        assert!(trimmed < RES_MAX, "setup did not trim");
        for _ in 0..4000 {
            g.observe(300.0, Some(4.0), PX_LARGE, true);
        }
        assert_eq!(g.factor(), trimmed, "an idle gap re-priced cheap handed pixels back");
        for _ in 0..4000 {
            g.observe(8.3, Some(7.0), PX_LARGE, true);
        }
        assert_eq!(g.factor(), RES_MAX, "cadence frames may climb back");
    }

    /// Still-scene frames (the viewport re-rendered the *same* world — same
    /// doc journal, same camera) are downward-only evidence at full cadence,
    /// just like a probe. Sixty cheap renders of an identical Baseplate are
    /// one measurement repeated, and letting them hand pixels back was how
    /// the governor climbed on a still map and then dropped the frame rate
    /// the moment the picture changed.
    #[test]
    fn a_still_scene_never_hands_pixels_back() {
        let mut g = AdaptiveScale::new(true);
        for _ in 0..400 {
            g.observe(20.0, Some(18.0), PX_LARGE, true);
        }
        let trimmed = g.factor();
        assert!(trimmed < RES_MAX, "setup did not trim");
        // Full-cadence, deep-headroom frames of the very same picture.
        for _ in 0..4000 {
            g.observe_static(8.3, Some(7.0), PX_LARGE, true);
        }
        assert_eq!(g.factor(), trimmed, "a still scene handed pixels back");
        // The same cost, but with a world that really changed, climbs again.
        for _ in 0..4000 {
            g.observe(8.3, Some(7.0), PX_LARGE, true);
        }
        assert_eq!(g.factor(), RES_MAX);
    }

    /// Pressure evidence still pulls a still scene down — a map that became
    /// heavy underfoot is noticed even if the camera never moved.
    #[test]
    fn a_still_scene_may_still_be_pulled_down() {
        let mut g = AdaptiveScale::new(true);
        for _ in 0..400 {
            g.observe(20.0, Some(18.0), PX_LARGE, true);
        }
        let trimmed = g.factor();
        // Even cheaper before the overload, so the cut below is attributable.
        for _ in 0..200 {
            g.observe_static(8.3, Some(7.0), PX_LARGE, true);
        }
        for _ in 0..400 {
            g.observe_static(40.0, Some(35.0), PX_LARGE, true);
        }
        assert!(g.factor() < trimmed, "an overloaded still scene was not pulled down");
    }

    /// A viewport resize across a still scene is not a climb: it re-derives
    /// the scale from the measured budget, which the still-scene rule must
    /// not block — or rotating the phone on a static map would strand the
    /// 3D view below native until the camera moved.
    #[test]
    fn a_resize_of_a_still_scene_still_carries_the_pixel_budget() {
        let mut g = AdaptiveScale::new(true);
        // A calm large-viewport phase teaches the governor its budget.
        g.set_context(PX_LARGE, 50.0, 8.0);
        for _ in 0..400 {
            g.observe(8.3, Some(7.0), PX_LARGE, true);
        }
        assert_eq!(g.factor(), RES_MAX);
        assert!(g.budget_px() > 0.0, "no budget learned to carry");
        // A heavy spell trims the scale; the budget survives the cut.
        for _ in 0..400 {
            g.observe(20.0, Some(18.0), PX_LARGE, true);
        }
        let trimmed = g.factor();
        assert!(trimmed < RES_MAX);
        // The viewport is resized smaller while the world sits still: the
        // still-scene frame must re-derive from the budget, not sit it out.
        g.set_context(PX_SMALL, 50.0, 8.0);
        g.observe_static(8.3, Some(7.0), PX_SMALL, true);
        // apply_budget: (budget / native).sqrt(), clamped to RES_MAX.
        let want = (g.budget_px() / PX_SMALL as f32).sqrt().clamp(RES_MIN, RES_MAX);
        assert!(
            (g.factor() - want).abs() < 1e-6,
            "resize did not follow the budget: {} (want {})",
            g.factor(),
            want
        );
    }

    /// The detail governor's twin: still-scene frames may pull the level
    /// down, never hand it back.
    #[test]
    fn a_still_scene_never_hands_detail_back() {
        let mut a = Automatic::default();
        a.level = 1;
        // 16 ms cadence frames: enough headroom to climb one level per
        // recovery wait, not enough to trip the multi-step rule.
        for _ in 0..2000 {
            a.observe_gated(16.0, Some(16.0), true);
        }
        let high = a.level;
        assert!(high > 1, "cadence frames must climb");
        assert!(high < MAX_LEVEL, "setup climbed too far to be a useful witness");
        // The same cheap frames, but the world did not change: no more detail.
        for _ in 0..4000 {
            a.observe_gated_static(6.0, Some(5.0), true);
        }
        assert_eq!(a.level, high, "a still scene handed detail back");
        // Pressure evidence still steps it down. The 32-frame window dilutes
        // a few bad frames, so give it enough heavy frames to read over the
        // Studio fast-down gate.
        for _ in 0..45 {
            a.observe_gated_static(90.0, Some(85.0), true);
        }
        assert!(a.level < high, "an overloaded still scene was not pulled down");
    }

    #[test]
    fn the_dead_band_does_not_thrash() {
        let mut g = AdaptiveScale::new(true);
        // 14 ms and 17 ms straddle 60 fps but both sit inside the dead band.
        for i in 0..4000 {
            let ms = if i % 2 == 0 { 14.0 } else { 17.0 };
            g.observe(ms, Some(ms - 1.0), PX_LARGE, true);
        }
        assert_eq!(g.factor(), RES_MAX);
    }

    #[test]
    fn shrinking_reacts_faster_than_growing() {
        let mut down = AdaptiveScale::new(true);
        let to_shrink = frames_until_change(&mut down, 20.0, 18.0, PX_LARGE, 600)
            .expect("a sustained 50 fps must shrink");
        let mut up = AdaptiveScale::new(true);
        for _ in 0..400 {
            up.observe(20.0, Some(18.0), PX_LARGE, true);
        }
        assert!(up.factor() < RES_MAX);
        let to_grow = frames_until_change(&mut up, 8.3, 7.0, PX_LARGE, 2000)
            .expect("sustained headroom must hand pixels back");
        assert!(to_shrink < to_grow, "shrink {to_shrink} frames, grow {to_grow}");
    }

    #[test]
    fn turning_it_off_hands_every_pixel_back_at_once() {
        let mut g = AdaptiveScale::new(true);
        for _ in 0..400 {
            g.observe(20.0, Some(18.0), PX_LARGE, true);
        }
        assert!(g.factor() < RES_MAX);
        g.set_enabled(false);
        assert_eq!(g.factor(), RES_MAX);
        for _ in 0..2000 {
            g.observe(100.0, Some(95.0), PX_LARGE, true);
        }
        assert_eq!(g.factor(), RES_MAX, "off means native, whatever the frame time");
        g.set_enabled(true);
        assert!(frames_until_change(&mut g, 20.0, 18.0, PX_LARGE, 400).is_some());
    }

    #[test]
    fn a_tiny_target_is_left_alone() {
        let mut g = AdaptiveScale::new(true);
        for _ in 0..2000 {
            g.observe(30.0, Some(28.0), 120_000, true);
        }
        assert_eq!(g.factor(), RES_MAX, "below RES_MIN_PX there is nothing worth reclaiming");
    }


    // ------------------------------------- H2: floor by device class

    #[test]
    fn a_capable_gpu_keeps_the_shallow_floor() {
        let mut g = AdaptiveScale::new(true);
        assert_eq!(g.floor(), RES_MIN);
        for _ in 0..4000 {
            g.observe(100.0, Some(95.0), PX_LARGE, true);
        }
        assert_eq!(g.factor(), RES_MIN);
    }

    #[test]
    fn a_weak_gpu_may_go_deeper_but_only_as_far_as_it_needs() {
        let mut g = AdaptiveScale::new(true);
        g.set_weak_gpu(true);
        assert_eq!(g.floor(), RES_MIN_WEAK);
        // A weak device that reaches the target part-way down stops there: the
        // deeper floor is headroom, not a destination. Feed it 20 ms until the
        // first step, then let it hold 60 fps.
        assert!(frames_until_change(&mut g, 20.0, 18.0, PX_LARGE, 400).is_some());
        let settled = g.factor();
        for _ in 0..2000 {
            g.observe(16.0, Some(15.0), PX_LARGE, true);
        }
        assert!(g.factor() >= settled, "it must not keep sinking once the target is met");
        assert!(g.factor() > RES_MIN_WEAK, "0.92 is enough here; the floor is untouched");
        // Sustained failure does reach the deeper floor.
        for _ in 0..6000 {
            g.observe(100.0, Some(95.0), PX_LARGE, true);
        }
        assert_eq!(g.factor(), RES_MIN_WEAK);
    }

    #[test]
    fn leaving_weak_mode_hands_back_the_pixels_below_the_shallow_floor() {
        let mut g = AdaptiveScale::new(true);
        g.set_weak_gpu(true);
        for _ in 0..6000 {
            g.observe(100.0, Some(95.0), PX_LARGE, true);
        }
        assert_eq!(g.factor(), RES_MIN_WEAK);
        // RUSTUDIO_LOWEND=0, or a driver that turned out to be capable.
        g.set_weak_gpu(false);
        assert_eq!(g.floor(), RES_MIN);
        assert_eq!(g.factor(), RES_MIN, "never stay below the floor now in force");
    }

    #[test]
    fn the_weak_floor_matches_the_powervr_pixel_cap() {
        // Not a new guess: 0.35 is the clamp the PowerVR path in game_view.rs
        // has always used for its 600k-pixel cap.
        assert!((RES_MIN_WEAK - 0.35).abs() < 1e-6);
        assert!(RES_MIN_WEAK < RES_MIN);
    }

    // ------------------------------------- G3: a 60 fps frame-rate policy

    #[test]
    fn the_studio_policy_is_unchanged_and_the_mobile_one_aims_at_sixty() {
        assert_eq!(FrameTarget::Studio.table()[0], 34.0);
        assert_eq!(FrameTarget::Studio.table()[13], 29.0);
        assert_eq!(FrameTarget::Studio.up_floor(), 17.5);
        assert_eq!(FrameTarget::Studio.fast_ms(), 60.0);
        for t in FrameTarget::Smooth60.table() {
            assert!((*t - 1000.0 / 60.0).abs() < 1e-4);
        }
        // The upshift floor must sit *below* the target, or the controller
        // would climb back above its own goal.
        assert!(FrameTarget::Smooth60.up_floor() < 1000.0 / 60.0);
        assert!(FrameTarget::Smooth60.fast_ms() < FrameTarget::Studio.fast_ms());
        // The desktop default stays Studio, so the parity tests above describe
        // Studio rather than us.
        assert_eq!(FrameTarget::for_platform(), if cfg!(target_os = "android") {
            FrameTarget::Smooth60
        } else {
            FrameTarget::Studio
        });
    }

    /// The user's measured 50 fps: Studio's policy is content at 20 ms through
    /// level 13, the 60 fps policy is not.
    #[test]
    fn twenty_milliseconds_satisfies_studio_but_not_the_sixty_fps_policy() {
        let mut studio = Automatic::with_target(FrameTarget::Studio);
        let start = studio.level;
        for _ in 0..600 {
            studio.observe(20.0, Some(18.0));
        }
        assert!(studio.level >= start, "Studio's 34 ms target is happy at 50 fps");

        let mut smooth = Automatic::with_target(FrameTarget::Smooth60);
        let start = smooth.level;
        for _ in 0..600 {
            smooth.observe(20.0, Some(18.0));
        }
        assert!(smooth.level < start, "60 fps policy must trade detail at 50 fps");
    }

    #[test]
    fn the_sixty_fps_policy_stops_trading_once_it_holds_sixty() {
        let mut smooth = Automatic::with_target(FrameTarget::Smooth60);
        // Long enough to cost one level, short enough not to bottom out: this
        // test is about stopping, not about reaching the floor.
        for _ in 0..150 {
            smooth.observe(20.0, Some(18.0));
        }
        let settled = smooth.level;
        assert!(settled < START_LEVEL && settled > 1, "one step, got {settled}");
        for _ in 0..2000 {
            smooth.observe(16.0, Some(15.0));
        }
        assert_eq!(smooth.level, settled, "no further downshifts inside the target");
    }

    #[test]
    fn the_sixty_fps_policy_does_not_climb_back_above_its_own_target() {
        // 25 ms is over the 60 fps target but under the mobile fast threshold,
        // so this walks down the normal path and stops with levels left.
        let mut smooth = Automatic::with_target(FrameTarget::Smooth60);
        for _ in 0..150 {
            smooth.observe(25.0, Some(23.0));
        }
        let low = smooth.level;
        assert!(low > 1, "the scene must not be stripped bare for this test");
        // 17 ms is under Studio's 17.5 upshift floor but over the 60 fps target:
        // the mobile policy must not spend that as headroom.
        for _ in 0..2000 {
            smooth.observe(17.0, Some(17.0));
        }
        assert_eq!(smooth.level, low, "17 ms is 59 fps, not headroom for 60");

        // The same state under Studio's policy does climb, which is exactly the
        // behaviour that made 50 fps look acceptable on a phone.
        let mut studio = Automatic::with_target(FrameTarget::Studio);
        studio.level = low;
        for _ in 0..2000 {
            studio.observe(17.0, Some(17.0));
        }
        assert!(studio.level > low, "Studio spends 17 ms as headroom; we do not");
    }

    #[test]
    fn the_fast_downshift_arrives_sooner_on_the_sixty_fps_policy() {
        // 40 ms: over the mobile fast threshold (33), under Studio's (60).
        let mut smooth = Automatic::with_target(FrameTarget::Smooth60);
        let start = smooth.level;
        for _ in 0..5 {
            smooth.observe(40.0, Some(38.0));
        }
        assert!(smooth.level < start, "5 badly-over frames must step down at once");
        let mut studio = Automatic::with_target(FrameTarget::Studio);
        let start = studio.level;
        for _ in 0..5 {
            studio.observe(40.0, Some(38.0));
        }
        assert_eq!(studio.level, start, "Studio waits for its own 60 ms threshold");
    }


    // ------------------------------------- I1/I4: chrome animations are not evidence

    /// The regression this block exists for: six clicks through the ribbon tabs,
    /// each an 8-frame burst at ~28 fps. Under the 60 fps policy every burst used
    /// to cost a detail level, walking the scene to level 1 and reallocating
    /// shadow and bloom targets mid-animation.
    #[test]
    fn ribbon_animations_never_cost_a_detail_level() {
        for target in [FrameTarget::Studio, FrameTarget::Smooth60] {
            let mut a = Automatic::with_target(target);
            for _ in 0..180 {
                a.observe_gated(16.0, Some(15.0), true);
            }
            for _ in 0..6 {
                for _ in 0..8 {
                    a.observe_gated(35.0, Some(30.0), false);
                }
                for _ in 0..110 {
                    a.observe_gated(16.0, Some(15.0), true);
                }
            }
            assert!(a.level >= START_LEVEL, "{target:?}: animation cost detail, level {}", a.level);
        }
    }

    #[test]
    fn the_frames_right_after_an_animation_are_not_evidence_either() {
        let mut a = Automatic::with_target(FrameTarget::Smooth60);
        for _ in 0..8 {
            a.observe_gated(35.0, Some(30.0), false);
        }
        // The first calm frame snaps the target to its real size: a one-off
        // reallocation. CHROME_SETTLE frames must pass before anything counts.
        for _ in 0..CHROME_SETTLE {
            a.observe_gated(40.0, Some(38.0), true);
        }
        assert_eq!(a.level, START_LEVEL, "the settling window was not honoured");
        assert_eq!(a.hold_for, 0);
    }

    /// The probe's deal, mirroring the resolution governor's: controlled
    /// renders on a static scene may pull the level down, never raise it.
    #[test]
    fn probes_never_hand_detail_back_but_may_take_it() {
        let mut a = Automatic::with_target(FrameTarget::Smooth60);
        for _ in 0..600 {
            a.observe_probe_gated(6.6, Some(6.0), true);
        }
        assert_eq!(a.level, START_LEVEL, "a probe frame handed detail back");
        for _ in 0..600 {
            a.observe_probe_gated(45.0, Some(45.0), true);
        }
        assert!(a.level < START_LEVEL, "a probe never pulled the level down");
    }

    #[test]
    fn the_fast_path_cannot_churn_render_targets() {
        let mut a = Automatic::with_target(FrameTarget::Smooth60);
        for _ in 0..200 {
            a.observe(90.0, Some(88.0));
        }
        // One step per MIN_STEP_GAP at most, plus the first one.
        let bound = 200 / usize::from(MIN_STEP_GAP) + 1;
        let steps = usize::from(START_LEVEL - a.level);
        assert!(steps <= bound, "{steps} detail changes in 200 frames (bound {bound})");
        // A sustained 90 ms (11 fps) does deserve the floor; what must not happen
        // is getting there in a handful of frames. One step in the first gap.
        let mut b = Automatic::with_target(FrameTarget::Smooth60);
        for _ in 0..MIN_STEP_GAP {
            b.observe(90.0, Some(88.0));
        }
        assert!(
            START_LEVEL - b.level <= 1,
            "{} steps inside a single gap",
            START_LEVEL - b.level
        );
    }

    // ------------------------------------- resolution first, detail after

    #[test]
    fn detail_waits_until_resolution_has_nothing_left() {
        let mut a = Automatic::with_target(FrameTarget::Smooth60);
        a.gate(false, true);
        for _ in 0..2000 {
            a.observe(30.0, Some(28.0));
        }
        assert_eq!(a.level, START_LEVEL, "pixels were still available; detail must not fall");
        a.gate(true, true);
        for _ in 0..600 {
            a.observe(30.0, Some(28.0));
        }
        assert!(a.level < START_LEVEL, "once pixels are exhausted detail takes over");
    }

    #[test]
    fn pixels_are_restored_before_effects_are() {
        let mut a = Automatic::with_target(FrameTarget::Smooth60);
        a.level = 3;
        a.gate(true, false);
        for _ in 0..2000 {
            a.observe(8.0, Some(7.0));
        }
        assert_eq!(a.level, 3, "detail climbed while the viewport was still trimmed");
        a.gate(true, true);
        for _ in 0..2000 {
            a.observe(8.0, Some(7.0));
        }
        assert!(a.level > 3, "at native, detail may climb back");
    }

    #[test]
    fn the_governor_reports_when_it_is_out_of_room() {
        // Healthy: pixels available, so detail must wait.
        let mut g = AdaptiveScale::new(true);
        for _ in 0..1200 {
            g.observe(16.0, Some(15.0), PX_LARGE, true);
        }
        assert!(!g.exhausted());
        assert!(g.at_native());
        // Pinned at the floor.
        let mut g = AdaptiveScale::new(true);
        for _ in 0..4000 {
            g.observe(100.0, Some(95.0), PX_LARGE, true);
        }
        assert!(g.exhausted());
        assert!(!g.at_native());
        // No render evidence at all: after RES_STALL_FRAMES it admits it cannot
        // help, so a driver without timestamp queries is not stuck.
        let mut g = AdaptiveScale::new(true);
        for _ in 0..1200 {
            g.observe(30.0, None, PX_LARGE, true);
        }
        assert!(g.exhausted(), "the stall valve must hand over to detail");
        // Off means the detail profile is the only knob, as before.
        let mut g = AdaptiveScale::new(false);
        assert!(g.exhausted() && g.at_native());
    }

    // ------------------------------------- I2: GPU queries only when needed

    #[test]
    fn timestamp_queries_are_not_armed_while_healthy_or_animating() {
        let mut g = AdaptiveScale::new(true);
        for _ in 0..400 {
            g.observe(16.0, Some(15.0), PX_LARGE, true);
        }
        assert!(!g.wants_gpu(), "holding the target needs no GPU evidence");
        for _ in 0..60 {
            g.observe(35.0, Some(30.0), PX_LARGE, false);
        }
        assert!(!g.wants_gpu(), "an animation is not a decision to make");
        // A whole calm session with periodic animations: zero armed frames, so
        // the extra queue submit / readback / poll is never paid.
        let mut g = AdaptiveScale::new(true);
        let mut armed = 0;
        for i in 0..1200 {
            let animating = (200..210).contains(&(i % 300));
            let ms = if animating { 35.0 } else { 16.0 };
            g.observe(ms, Some(ms - 5.0), PX_LARGE, !animating);
            armed += usize::from(g.wants_gpu());
        }
        assert_eq!(armed, 0);
        // Genuinely over target: armed, because now there is a decision.
        let mut g = AdaptiveScale::new(true);
        let mut armed = 0;
        for _ in 0..200 {
            g.observe(22.0, Some(20.0), PX_LARGE, true);
            armed += usize::from(g.wants_gpu());
        }
        assert!(armed > 0, "over target the governor must ask for evidence");
    }

    // ------------------------------------- I5: the pixel budget

    const NATIVE_SMALL: u32 = 430_000;
    const NATIVE_BIG: u32 = 1_540_000;

    #[test]
    fn minimizing_the_panels_applies_the_learned_budget_at_once() {
        let mut g = AdaptiveScale::new(true);
        for _ in 0..400 {
            g.set_context(NATIVE_SMALL, 1000.0, 5.0);
            g.observe(8.3, Some(7.0), NATIVE_SMALL, true);
        }
        assert!((g.budget_px() - NATIVE_SMALL as f32).abs() < 1.0);
        assert_eq!(g.factor(), RES_MAX, "it fits, so nothing was taken away");
        // The rect grows. The affordable pixel count did not.
        g.set_context(NATIVE_BIG, 1000.0, 5.0);
        g.observe(8.3, Some(7.0), NATIVE_BIG, true);
        let want = (NATIVE_SMALL as f32 / NATIVE_BIG as f32).sqrt();
        assert!((g.factor() - want).abs() < 1e-3, "got {}, want {want}", g.factor());
        // And the trimmed target holds the target, so it stays put.
        let px = (NATIVE_BIG as f32 * g.factor() * g.factor()) as u32;
        for _ in 0..600 {
            g.set_context(NATIVE_BIG, 1000.0, 5.0);
            g.observe(16.0, Some(15.0), px, true);
        }
        assert!((g.factor() - want).abs() < 1e-3);
    }

    #[test]
    fn the_budget_never_undoes_the_governors_own_step() {
        let mut g = AdaptiveScale::new(true);
        for _ in 0..400 {
            g.set_context(NATIVE_BIG, 1000.0, 5.0);
            g.observe(16.0, Some(15.0), NATIVE_BIG, true);
        }
        assert!((g.budget_px() - NATIVE_BIG as f32).abs() < 1.0);
        let mut px = NATIVE_BIG;
        let mut last = g.factor();
        for _ in 0..600 {
            g.set_context(NATIVE_BIG, 1000.0, 5.0);
            g.observe(22.0, Some(20.0), px, true);
            px = (NATIVE_BIG as f32 * g.factor() * g.factor()) as u32;
            assert!(g.factor() <= last + 1e-6, "the budget reverted a step");
            last = g.factor();
        }
        assert!(g.factor() < 0.95, "it should have trimmed");
    }

    #[test]
    fn camera_jitter_does_not_make_the_resolution_breathe() {
        let mut g = AdaptiveScale::new(true);
        for _ in 0..400 {
            g.set_context(NATIVE_BIG, 1000.0, 5.0);
            g.observe(16.0, Some(15.0), NATIVE_BIG, true);
        }
        let base = g.factor();
        for i in 0..600 {
            let cost = 1000.0 * if i % 2 == 0 { 0.7 } else { 1.3 };
            g.set_context(NATIVE_BIG, cost, 5.0);
            g.observe(16.0, Some(15.0), NATIVE_BIG, true);
        }
        assert!((g.factor() - base).abs() < 1e-6);
    }

    #[test]
    fn a_heavier_scene_is_priced_by_measurement_not_by_a_guess() {
        let mut light = AdaptiveScale::new(true);
        for _ in 0..400 {
            light.set_context(NATIVE_BIG, 1000.0, 5.0);
            light.observe(16.0, Some(15.0), NATIVE_BIG, true);
        }
        let light_budget = light.budget_px();
        let mut heavy = AdaptiveScale::new(true);
        for _ in 0..400 {
            heavy.set_context(NATIVE_BIG, 1000.0, 5.0);
            heavy.observe(16.0, Some(15.0), NATIVE_BIG, true);
        }
        let mut px = NATIVE_BIG;
        for _ in 0..1500 {
            heavy.set_context(NATIVE_BIG, 4000.0, 12.0);
            heavy.observe(24.0, Some(22.0), px, true);
            px = (NATIVE_BIG as f32 * heavy.factor() * heavy.factor()) as u32;
        }
        assert!(heavy.factor() < 0.95, "a 4x heavier scene must cost pixels");
        for _ in 0..600 {
            heavy.set_context(NATIVE_BIG, 4000.0, 12.0);
            heavy.observe(16.0, Some(15.0), px, true);
        }
        assert!(
            heavy.budget_px() < light_budget,
            "the budget learned under the heavy scene is what a later resize carries"
        );
    }

    #[test]
    fn a_sustained_cost_shift_drops_the_old_evidence_without_guessing_a_scale() {
        let mut g = AdaptiveScale::new(true);
        for _ in 0..400 {
            g.set_context(NATIVE_BIG, 1000.0, 5.0);
            g.observe(16.0, Some(15.0), NATIVE_BIG, true);
        }
        let base = g.factor();
        let before = g.cost_ref;
        for _ in 0..400 {
            g.set_context(NATIVE_BIG, 4000.0, 5.0);
            g.observe(16.0, Some(15.0), NATIVE_BIG, true);
        }
        assert!(g.cost_ref > before * 1.4, "the drift reference must rebase");
        // Frames were still fine here, so no scale may be invented from cost.
        assert!((g.factor() - base).abs() < 1e-6);
    }

    /// I6: the fast ramp. Every scenario here is a *cost curve*, not a constant
    /// frame time, because pricing a pixel is exactly what the estimate does —
    /// a synthetic constant cost has a flat slope and cannot exercise it.
    ///
    /// The curve is fitted to the two captures of the same app on the same
    /// Adreno 619 in the heavy grass place: 0.383 Mpx gave GPU 13.65 ms and a
    /// 16.61 ms frame, and 1.453 Mpx gave the reported "opens at 25-27 fps".
    mod ramp {
        use super::*;
        use crate::quality::HISTORY;
        use rustudio_core::mech::{
            RES_DOWN_STEP, RES_FIT_MAX_CUT, RES_MIN, RES_MIN_WEAK, RES_OVER_FRAMES, RES_OVER_MS,
            RES_SETTLE, RES_TARGET_MS, RES_UNDER_MS, RES_UP_AIM_MS, RES_UP_MAX_GAIN, RES_UP_STEP,
        };

        /// The phone's 3D viewport with every panel docked, at scale 1.0.
        const NATIVE: u32 = 2146 * 677;
        /// `gpu(px) = GPU_FIXED + GPU_PER_MPX * Mpx`: a fixed pass cost plus the
        /// per-pixel cost, which is what makes the place heavy.
        const GPU_FIXED: f32 = 4.93;
        const GPU_PER_MPX: f32 = 22.76;

        /// A scene as a cost curve, plus the two things that can lie to a fit:
        /// a presentation cap and an overhead that grows with pixels.
        struct Scene {
            gpu_fixed: f32,
            gpu_per_mpx: f32,
            /// Present/compose cost that does *not* scale with the target.
            overhead: f32,
            /// Make the overhead proportional to the GPU span instead. This is
            /// the hostile case for a span-only fit, and the reason the frame
            /// interval is fitted too.
            proportional: bool,
            cpu: f32,
            /// A hard presentation cap: vsync on a 30 Hz panel, a thermal
            /// limiter. It clips the frame interval but never the GPU span.
            cap: Option<f32>,
            /// Whether the driver gives timestamp queries at all.
            timestamps: bool,
        }

        impl Default for Scene {
            fn default() -> Self {
                Self {
                    gpu_fixed: GPU_FIXED,
                    gpu_per_mpx: GPU_PER_MPX,
                    overhead: 3.0,
                    proportional: false,
                    cpu: 5.73,
                    cap: None,
                    timestamps: true,
                }
            }
        }

        impl Scene {
            fn gpu(&self, px: u32) -> f32 {
                self.gpu_fixed + self.gpu_per_mpx * (px as f32 / 1e6)
            }

            fn frame(&self, px: u32) -> f32 {
                let gpu = self.gpu(px);
                let overhead = if self.proportional { 0.18 * gpu } else { self.overhead };
                let ms = (gpu + overhead).max(self.cpu);
                match self.cap {
                    Some(cap) => ms.min(cap),
                    None => ms,
                }
            }
        }

        struct Run {
            factor: f32,
            steps: usize,
            solves: u32,
            up_solves: u32,
            /// Seconds until the viewport first held at least 58 fps.
            settle_s: Option<f32>,
        }

        fn px_at(factor: f32) -> u32 {
            px_in(NATIVE, factor)
        }

        fn px_in(native: u32, factor: f32) -> u32 {
            (native as f32 * factor * factor) as u32
        }

        /// Drive the governor the way `game_view` does: the pixel count follows
        /// its own last decision, and time advances by the frame it cost.
        fn run(scene: &Scene, floor: f32, seconds: f32) -> Run {
            run_at(scene, floor, seconds, NATIVE, None)
        }

        /// Same, but against an explicit viewport size and an optional starting
        /// scale — H2 is about a viewport that already landed somewhere.
        fn run_at(scene: &Scene, floor: f32, seconds: f32, native: u32, start: Option<f32>) -> Run {
            let mut g = AdaptiveScale::with_floor(true, floor);
            if let Some(f) = start {
                g.factor = f;
            }
            let mut t = 0.0_f32;
            let mut steps = 0;
            let mut settle_s = None;
            let mut last = g.factor();
            while t < seconds {
                let px = px_in(native, g.factor());
                let ms = scene.frame(px);
                g.set_context(native, 1000.0, scene.cpu);
                let render = if scene.timestamps { Some(scene.gpu(px)) } else { None };
                g.observe(ms, render, px, true);
                t += ms / 1000.0;
                if (g.factor() - last).abs() > 1e-6 {
                    steps += 1;
                    last = g.factor();
                    if settle_s.is_none() && scene.frame(px_in(native, g.factor())) <= 1000.0 / 58.0 {
                        settle_s = Some(t);
                    }
                }
            }
            Run {
                factor: g.factor(),
                steps,
                solves: g.solves(),
                up_solves: g.up_solves(),
                settle_s,
            }
        }

        /// How many fixed 8 % steps it takes to reach `factor`, and the least
        /// number of frames each one costs. This is the crawl I6 replaces.
        fn crawl_steps_to(factor: f32) -> usize {
            let mut n = 0;
            while RES_DOWN_STEP.powi(n) > factor {
                n += 1;
            }
            n as usize
        }

        fn crawl_frames_per_step() -> u32 {
            u32::from(RES_SETTLE) + HISTORY as u32 + u32::from(RES_OVER_FRAMES)
        }

        #[test]
        fn the_heavy_place_reaches_sixty_in_two_steps_not_eight() {
            let scene = Scene::default();
            // The measured ideal: solve the curve for the target directly.
            let ideal_px = (RES_TARGET_MS - scene.overhead - GPU_FIXED) / (GPU_PER_MPX / 1e6);
            let ideal = (ideal_px / NATIVE as f32).sqrt();
            assert!((ideal - 0.514).abs() < 0.01, "the curve should model the capture: {ideal}");
            // Reaching it by hand takes eight steps, and each step is ~97 frames.
            assert_eq!(crawl_steps_to(ideal), 8);
            assert!(crawl_frames_per_step() >= 80, "~89 frames with the I7 cuts");

            let r = run(&scene, RES_MIN, 120.0);
            assert!(r.steps <= 3, "the ramp must be solved, not crawled: {} steps", r.steps);
            assert!(r.solves >= 1, "at least one step must come from measurement");
            assert!(
                r.factor >= ideal - 1e-3,
                "it must not land below the measured ideal: {} < {ideal}",
                r.factor
            );
            let settle = r.settle_s.expect("the heavy place must reach 58 fps");
            assert!(settle < 10.0, "20 s of sag is the bug: reached 58 fps at {settle} s");
        }

        #[test]
        fn a_place_that_already_holds_sixty_is_never_touched() {
            // A light place: 2 ms of fixed GPU work and 4 ms per megapixel.
            let scene = Scene { gpu_fixed: 2.0, gpu_per_mpx: 4.0, cpu: 5.0, ..Scene::default() };
            assert!(scene.frame(NATIVE) < RES_TARGET_MS);
            let r = run(&scene, RES_MIN, 120.0);
            assert_eq!(r.factor, RES_MAX, "nothing may be taken from a device that holds 60");
            assert_eq!(r.steps, 0);
            assert_eq!(r.solves, 0);
        }

        #[test]
        fn a_cpu_bound_place_is_never_answered_with_pixels() {
            // Luau or physics: 28 ms of CPU, almost no GPU work.
            let scene = Scene { gpu_fixed: 1.0, gpu_per_mpx: 2.0, cpu: 28.0, ..Scene::default() };
            let r = run(&scene, RES_MIN, 120.0);
            assert_eq!(r.factor, RES_MAX, "blurring the viewport cannot fix a CPU-bound frame");
            assert_eq!(r.solves, 0);
        }

        #[test]
        fn a_driver_without_timestamps_behaves_exactly_as_before() {
            let scene = Scene { timestamps: false, ..Scene::default() };
            let r = run(&scene, RES_MIN, 120.0);
            // No GPU evidence means no render-bound proof, so no step at all —
            // and above all no estimate invented from the frame interval.
            assert_eq!(r.factor, RES_MAX);
            assert_eq!(r.steps, 0);
            assert_eq!(r.solves, 0);
        }

        #[test]
        fn a_flat_gpu_cost_never_produces_a_jump() {
            // Every pixel count costs the same: pixels are not the problem, so
            // the slope is zero and the fixed step is all that may happen.
            let scene = Scene { gpu_per_mpx: 0.0, gpu_fixed: 30.0, ..Scene::default() };
            let r = run(&scene, RES_MIN, 120.0);
            assert_eq!(r.solves, 0, "a flat slope proves nothing about pixels");
            assert!(r.steps > 0, "the ordinary backoff must still work");
            let expected = RES_DOWN_STEP.powi(r.steps as i32).max(RES_MIN);
            assert!((r.factor - expected).abs() < 1e-4, "{} vs {expected}", r.factor);
        }

        #[test]
        fn a_presentation_cap_cannot_fabricate_a_cheaper_pixel() {
            // A 30 Hz panel clips the frame interval to 33.3 ms while the GPU
            // span keeps growing. Fitting the clipped interval alone invents a
            // too-small slope and over-cuts; the span fit is immune.
            let scene = Scene { cap: Some(1000.0 / 30.0), ..Scene::default() };
            let capped = run(&scene, RES_MIN, 120.0);
            let plain = run(&Scene::default(), RES_MIN, 120.0);
            assert!(
                capped.factor >= plain.factor - 2e-2,
                "a cap must not cost extra preview: {} vs {}",
                capped.factor,
                plain.factor
            );
            let settle = capped.settle_s.expect("it still has to reach 58 fps");
            assert!(settle < 12.0, "and still faster than the crawl: {settle} s");
        }

        #[test]
        fn overhead_that_grows_with_pixels_does_not_over_cut() {
            // The hostile case for a span-only fit: the non-GPU part of the
            // frame shrinks with the target, so subtracting today's overhead
            // from tomorrow's budget asks for too few pixels. The frame fit
            // absorbs it, and the larger of the two answers wins.
            let scene = Scene { proportional: true, ..Scene::default() };
            let r = run(&scene, RES_MIN, 120.0);
            let plain = run(&Scene::default(), RES_MIN, 120.0);
            assert!(
                r.factor >= plain.factor - 1e-3,
                "proportional overhead must not over-cut: {} vs {}",
                r.factor,
                plain.factor
            );
            assert!(r.steps <= 3, "and it must still be a solve: {} steps", r.steps);
        }

        #[test]
        fn the_first_decision_is_still_a_normal_step() {
            // One measurement cannot price a pixel. The very first down-shift
            // must remain the ordinary 8 %, with no solve claimed.
            let scene = Scene::default();
            let mut g = AdaptiveScale::new(true);
            let start = g.factor();
            for _ in 0..4000 {
                let px = px_at(g.factor());
                g.set_context(NATIVE, 1000.0, scene.cpu);
                g.observe(scene.frame(px), Some(scene.gpu(px)), px, true);
                if (g.factor() - start).abs() > 1e-6 {
                    break;
                }
            }
            assert!((g.factor() - RES_DOWN_STEP).abs() < 1e-6, "got {}", g.factor());
            assert_eq!(g.solves(), 0);
        }

        #[test]
        fn a_single_estimate_never_cuts_more_than_half_the_scale() {
            // A brutal place on a weak GPU: the solve wants far less than half,
            // and the halving guard is what stops it plunging in one decision.
            let scene = Scene { gpu_fixed: 6.0, gpu_per_mpx: 60.0, ..Scene::default() };
            let mut g = AdaptiveScale::with_floor(true, RES_MIN_WEAK);
            let mut steps = 0;
            let mut last = g.factor();
            for _ in 0..20_000 {
                let px = px_at(g.factor());
                g.set_context(NATIVE, 1000.0, scene.cpu);
                g.observe(scene.frame(px), Some(scene.gpu(px)), px, true);
                if (g.factor() - last).abs() > 1e-6 {
                    steps += 1;
                    if steps == 2 {
                        break;
                    }
                    last = g.factor();
                }
            }
            assert_eq!(steps, 2);
            let limit = RES_DOWN_STEP * RES_FIT_MAX_CUT;
            assert!(g.factor() >= limit - 1e-4, "one decision cut too far: {}", g.factor());
            assert!((g.factor() - limit).abs() < 1e-3, "the guard should be what bound it");
        }

        #[test]
        fn the_weak_floor_is_still_the_limit() {
            let scene = Scene { gpu_fixed: 6.0, gpu_per_mpx: 60.0, ..Scene::default() };
            let r = run(&scene, RES_MIN_WEAK, 600.0);
            assert!(r.factor >= RES_MIN_WEAK - 1e-6);
            assert!((r.factor - RES_MIN_WEAK).abs() < 1e-3, "it should reach the floor");
            // Same destination as the crawl, in a fraction of the steps.
            assert!(r.steps < crawl_steps_to(RES_MIN_WEAK));
            let shallow = run(&scene, RES_MIN, 600.0);
            assert!(shallow.factor >= RES_MIN - 1e-6, "a capable GPU keeps the shallow floor");
        }

        #[test]
        fn the_estimate_never_hands_pixels_back() {
            // The climb stays the slow, measured direction: exactly one 4 %
            // step per window, never a solve.
            let mut g = AdaptiveScale::new(true);
            g.factor = 0.6;
            let mut last = g.factor();
            let mut climbs = 0;
            for _ in 0..6000 {
                g.set_context(NATIVE, 1000.0, 5.0);
                g.observe(8.0, Some(6.0), px_at(g.factor()), true);
                if (g.factor() - last).abs() > 1e-6 {
                    let ratio = g.factor() / last;
                    // At most one 4 % step, and exactly that unless the climb
                    // ran into the native ceiling.
                    assert!(ratio > 1.0 && ratio <= RES_UP_STEP + 1e-4, "climb ratio {ratio}");
                    if g.factor() < RES_MAX - 1e-6 {
                        assert!((ratio - RES_UP_STEP).abs() < 1e-4, "climb ratio {ratio}");
                    }
                    climbs += 1;
                    last = g.factor();
                }
            }
            assert!(climbs > 0, "headroom must still hand pixels back");
            assert_eq!(g.solves(), 0, "solving is a shrink-only shortcut");
        }

        #[test]
        fn a_scene_change_drops_the_fitted_measurements() {
            let scene = Scene::default();
            let mut g = AdaptiveScale::new(true);
            for _ in 0..4000 {
                let px = px_at(g.factor());
                g.set_context(NATIVE, 1000.0, scene.cpu);
                g.observe(scene.frame(px), Some(scene.gpu(px)), px, true);
                if g.solves() > 0 {
                    break;
                }
            }
            assert!(g.solves() > 0, "the ramp should have fired");
            assert!(g.fit_len > 0);
            // Let it settle inside the dead band first: that is where the cost
            // reference the drift is measured against gets learned.
            for _ in 0..400 {
                let px = px_at(g.factor());
                g.set_context(NATIVE, 1000.0, scene.cpu);
                g.observe(scene.frame(px), Some(scene.gpu(px)), px, true);
            }
            assert!(g.cost_ref > 0.0, "the calm frames must teach the reference");
            // A 4x heavier scene: the priced pixel belonged to the old one.
            for _ in 0..400 {
                g.set_context(NATIVE, 4000.0, scene.cpu);
                g.observe(scene.frame(px_at(g.factor())), Some(scene.gpu(px_at(g.factor()))), px_at(g.factor()), true);
            }
            assert_eq!(g.fit_len, 0, "a fit must never span a scene change");
        }

        #[test]
        fn turning_it_off_forgets_the_measurements_and_the_counter() {
            let scene = Scene::default();
            let mut g = AdaptiveScale::new(true);
            for _ in 0..4000 {
                let px = px_at(g.factor());
                g.set_context(NATIVE, 1000.0, scene.cpu);
                g.observe(scene.frame(px), Some(scene.gpu(px)), px, true);
                if g.solves() > 0 {
                    break;
                }
            }
            assert!(g.solves() > 0);
            g.set_enabled(false);
            assert_eq!(g.factor(), RES_MAX);
            assert_eq!(g.fit_len, 0);
            assert_eq!(g.solves(), 0);
            g.set_enabled(true);
            assert_eq!(g.solves(), 0);
        }

        // ------------------------------------------- H2: soft headroom
        //
        // The dead band's lower edge is 78 % of the target (~77 fps), so a
        // viewport that landed between 60 and 77 fps could never climb. The
        // measured case: 71.3 fps at 53 % scale, 2.65 ms of the budget unused.

        /// The user's second capture: Explorer + Properties docked, 843x359 at
        /// 53 %, frame 14.02 ms. The fixed cost is calibrated so the curve passes
        /// exactly through that point.
        const NATIVE_PANELS: u32 = 1591 * 677;
        const CAPTURE_PX: u32 = 843 * 359;

        fn panels_scene() -> Scene {
            let fixed = 14.02 - 3.0 - GPU_PER_MPX * (CAPTURE_PX as f32 / 1e6);
            Scene { gpu_fixed: fixed, cpu: 6.55, ..Scene::default() }
        }

        #[test]
        fn soft_headroom_hands_back_the_pixels_it_was_hoarding() {
            let scene = panels_scene();
            let start = (CAPTURE_PX as f32 / NATIVE_PANELS as f32).sqrt();
            // The capture really is in the window the old code refused to spend.
            let ms = scene.frame(CAPTURE_PX);
            assert!((ms - 14.02).abs() < 0.02, "the curve must match the capture: {ms}");
            assert!(ms >= RES_UNDER_MS, "the old climb trigger could never fire here");
            assert!(ms < RES_UP_AIM_MS, "but there is real room against the target");

            let r = run_at(&scene, RES_MIN, 90.0, NATIVE_PANELS, Some(start));
            assert!(r.factor > start + 0.02, "it must recover resolution: {} from {start}", r.factor);
            assert!(r.up_solves >= 1, "at least one climb must come from measurement");
            let end = px_in(NATIVE_PANELS, r.factor);
            assert!(end > CAPTURE_PX, "more pixels than the capture");
            assert!(scene.frame(end) <= RES_TARGET_MS + 1e-3, "and still at least 60 fps");
            assert!(scene.frame(end) <= RES_OVER_MS, "inside the band, so it stops");
            assert!(r.factor <= RES_MAX);
            assert!(r.steps <= 4, "it must settle, not breathe: {} steps", r.steps);
        }

        #[test]
        fn the_up_aim_sits_below_where_a_down_solve_lands() {
            // This ordering is what stops the two directions ping-ponging: a
            // down-solve lands at RES_TARGET_MS, which is above the up trigger.
            assert!(RES_UP_AIM_MS < RES_TARGET_MS);
            assert!(RES_TARGET_MS < RES_OVER_MS);
            assert!(RES_UNDER_MS < RES_UP_AIM_MS);
            // And the heavy place, once settled, must not move again.
            let scene = Scene::default();
            let mut g = AdaptiveScale::new(true);
            for _ in 0..2000 {
                let px = px_at(g.factor());
                g.set_context(NATIVE, 1000.0, scene.cpu);
                g.observe(scene.frame(px), Some(scene.gpu(px)), px, true);
            }
            let settled = g.factor();
            let ups = g.up_solves();
            for _ in 0..4000 {
                let px = px_at(g.factor());
                g.set_context(NATIVE, 1000.0, scene.cpu);
                g.observe(scene.frame(px), Some(scene.gpu(px)), px, true);
            }
            assert!((g.factor() - settled).abs() < 1e-6, "the settled viewport breathed");
            assert_eq!(g.up_solves(), ups, "no climb may fire at the down-solve's landing point");
        }

        #[test]
        fn a_viewport_at_native_never_enters_the_soft_headroom_path() {
            let scene = Scene { gpu_fixed: 2.0, gpu_per_mpx: 4.0, cpu: 5.0, ..Scene::default() };
            let r = run(&scene, RES_MIN, 90.0);
            assert_eq!(r.factor, RES_MAX);
            assert_eq!(r.steps, 0);
            assert_eq!(r.up_solves, 0);
        }

        #[test]
        fn a_driver_without_timestamps_only_crawls_upward() {
            let scene = Scene { timestamps: false, ..panels_scene() };
            let start = (CAPTURE_PX as f32 / NATIVE_PANELS as f32).sqrt();
            let mut g = AdaptiveScale::with_floor(true, RES_MIN);
            g.factor = start;
            let mut last = g.factor();
            let mut climbs = 0;
            for _ in 0..20_000 {
                let px = px_in(NATIVE_PANELS, g.factor());
                g.set_context(NATIVE_PANELS, 1000.0, scene.cpu);
                g.observe(scene.frame(px), None, px, true);
                if (g.factor() - last).abs() > 1e-6 {
                    let ratio = g.factor() / last;
                    assert!(ratio <= RES_UP_STEP + 1e-4, "an unsolved climb grew {ratio}");
                    climbs += 1;
                    last = g.factor();
                }
            }
            assert_eq!(g.up_solves(), 0, "no GPU evidence means no upward estimate");
            assert!(climbs > 0, "the ordinary climb must still work");
        }

        #[test]
        fn one_measurement_never_solves_upward() {
            let scene = panels_scene();
            let start = (CAPTURE_PX as f32 / NATIVE_PANELS as f32).sqrt();
            let mut g = AdaptiveScale::with_floor(true, RES_MIN);
            g.factor = start;
            for _ in 0..20_000 {
                let px = px_in(NATIVE_PANELS, g.factor());
                g.set_context(NATIVE_PANELS, 1000.0, scene.cpu);
                g.observe(scene.frame(px), Some(scene.gpu(px)), px, true);
                if (g.factor() - start).abs() > 1e-6 {
                    break;
                }
            }
            assert!((g.factor() - start * RES_UP_STEP).abs() < 1e-5, "got {}", g.factor());
            assert_eq!(g.up_solves(), 0);
        }

        #[test]
        fn an_upward_estimate_never_grows_more_than_the_bound() {
            let scene = panels_scene();
            let mut g = AdaptiveScale::with_floor(true, RES_MIN_WEAK);
            g.factor = RES_MIN_WEAK;
            let mut last = g.factor();
            for _ in 0..40_000 {
                let px = px_in(NATIVE_PANELS, g.factor());
                g.set_context(NATIVE_PANELS, 1000.0, scene.cpu);
                g.observe(scene.frame(px), Some(scene.gpu(px)), px, true);
                if (g.factor() - last).abs() > 1e-6 {
                    let ratio = g.factor() / last;
                    assert!(ratio <= RES_UP_MAX_GAIN + 1e-4, "one climb grew {ratio}");
                    last = g.factor();
                }
            }
            assert!(g.factor() > RES_MIN_WEAK, "it should have climbed");
        }

        #[test]
        fn a_flat_curve_never_solves_upward() {
            // Every pixel count costs the same, so there is no slope to price.
            let scene = Scene { gpu_fixed: 11.0, gpu_per_mpx: 0.0, overhead: 3.0, ..Scene::default() };
            let mut g = AdaptiveScale::with_floor(true, RES_MIN);
            g.factor = 0.6;
            let mut last = g.factor();
            let mut climbs = 0;
            for _ in 0..20_000 {
                let px = px_in(NATIVE_PANELS, g.factor());
                g.set_context(NATIVE_PANELS, 1000.0, scene.cpu);
                g.observe(scene.frame(px), Some(scene.gpu(px)), px, true);
                if (g.factor() - last).abs() > 1e-6 {
                    climbs += 1;
                    last = g.factor();
                }
            }
            assert_eq!(g.up_solves(), 0, "a flat slope proves nothing about pixels");
            assert!(climbs > 0);
        }

        #[test]
        fn turning_it_off_forgets_the_up_counter_too() {
            let scene = panels_scene();
            let start = (CAPTURE_PX as f32 / NATIVE_PANELS as f32).sqrt();
            let mut g = AdaptiveScale::with_floor(true, RES_MIN);
            g.factor = start;
            for _ in 0..20_000 {
                let px = px_in(NATIVE_PANELS, g.factor());
                g.set_context(NATIVE_PANELS, 1000.0, scene.cpu);
                g.observe(scene.frame(px), Some(scene.gpu(px)), px, true);
                if g.up_solves() > 0 {
                    break;
                }
            }
            assert!(g.up_solves() > 0, "the climb should have fired");
            g.set_enabled(false);
            assert_eq!(g.factor(), RES_MAX);
            assert_eq!(g.up_solves(), 0);
            assert_eq!(g.up_soft, 0);
        }

        #[test]
        fn the_estimate_is_inert_without_a_viewport_to_price_against() {
            // No `set_context` means no native size, so there is nothing to
            // derive a scale from: the fixed step must be what happens.
            let mut g = AdaptiveScale::new(true);
            for _ in 0..4000 {
                g.observe(41.0, Some(38.0), NATIVE, true);
                if g.factor() < RES_MAX {
                    break;
                }
            }
            assert!((g.factor() - RES_DOWN_STEP).abs() < 1e-6);
            assert_eq!(g.solves(), 0);
        }
    }
}
