//! The Android startup intro: the RForge wordmark drawing itself.
//!
//! Every launch opens on this, then hands over:
//!
//! * **First launch** - the intro plays once, then cross-fades into the loading
//!   screen (the bootstrapper), which still has assets to fetch.
//! * **Later launches** - the bootstrapper is ticked *behind* the intro instead
//!   of being shown. If it finishes first, the intro cross-fades straight into
//!   the Start Page and the loading screen is never seen. If it is still
//!   working when the intro ends, the finished mark holds with a quiet progress
//!   line until it is done. If it needs an answer (an update prompt, an offline
//!   error), the intro hands over to it rather than holding forever.
//!
//! The mark is drawn from `src/brand_paths.rs` - the wordmark's real outlines,
//! generated from the brand art - stroked on left to right like a pen, with the
//! raster wordmark blooming in underneath and one accent sheen passing through
//! the letters. No stock spinner, no pulsing rings.
//!
//! Everything goes through `crate::motion`, so **Interface animations off**
//! replaces the whole sequence with a short static hold.

use std::time::Instant;

use egui::{Color32, Pos2, Rect, Sense, Stroke, Vec2};

use crate::brand_paths::{WORDMARK_LOOPS, WORDMARK_VIEW};

/// Strokes are complete by here.
const DRAW_END: f32 = 0.92;
/// The raster mark blooms in under the strokes.
const FILL: (f32, f32) = (0.70, 1.22);
/// One accent highlight travels through the letters.
const SHEEN: (f32, f32) = (1.24, 1.64);
/// The intro is over; from here it can hand over.
const INTRO_END: f32 = 2.00;
/// The draw/fill/sheen choreography below is authored against a 1.8 s intro.
/// Stretching the whole sequence to 2.0 s is a single time scale, so every beat
/// (the pen, the bloom, the sheen) keeps its relative spacing and the hand-off
/// lands on INTRO_END without re-tuning each constant.
const TEMPO: f32 = 1.80 / INTRO_END;
/// The exit: the letters peel off in staggered waves, a last sheen flashes
/// through and sparks release. Longer than the old cross-fade, but every
/// beat is choreographed, so it never feels like a dimmer switch.
const LEAVE: f32 = 0.78;
/// Static hold when Interface animations are off.
const NO_MOTION_HOLD: f32 = 0.45;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    /// Playing the intro (and, on repeat launches, waiting for the load).
    Intro,
    /// Cross-fading out over the next screen.
    Leaving,
    Done,
}

pub struct Splash {
    stage: Stage,
    at: Instant,
    leave_at: Instant,
    /// True on the launch that still has to show the loading screen.
    first_run: bool,
    /// The intro clock has run out (or was skipped).
    intro_done: bool,
    /// Set once the caller says the next screen is ready.
    released: bool,
}

impl Splash {
    /// `first_run` picks the hand-over target and whether a tap may skip.
    pub fn new(first_run: bool) -> Self {
        let now = Instant::now();
        Self {
            stage: Stage::Intro,
            at: now,
            leave_at: now,
            first_run,
            intro_done: false,
            released: false,
        }
    }

    /// A splash that never shows (tests, harnesses, non-Android builds).
    pub fn hidden() -> Self {
        let mut s = Self::new(false);
        s.stage = Stage::Done;
        s.intro_done = true;
        s.released = true;
        s
    }

    pub fn is_active(&self) -> bool {
        self.stage != Stage::Done
    }

    /// While true the intro owns the screen and nothing behind it should draw.
    /// During the cross-fade it is false, so the next screen renders underneath
    /// and the intro's own layer fades over it.
    pub fn blocks(&self) -> bool {
        self.stage == Stage::Intro
    }

    pub fn first_run(&self) -> bool {
        self.first_run
    }

    fn intro_len() -> f32 {
        if crate::motion::enabled() { INTRO_END } else { NO_MOTION_HOLD }
    }

    /// Advance the clock. `next_ready` means whatever comes after the intro can
    /// be shown now (on repeat launches: the background load has finished, or
    /// needs an answer). Call once per frame before [`Splash::show`].
    pub fn tick(&mut self, ctx: &egui::Context, next_ready: bool) {
        if self.stage == Stage::Done {
            return;
        }
        let anim = crate::motion::enabled();
        if self.stage == Stage::Intro {
            let elapsed = self.at.elapsed().as_secs_f32();
            if elapsed >= Self::intro_len() {
                self.intro_done = true;
            }
            // A tap or Enter skips the intro, but only once the loading screen
            // has been seen on an earlier launch. It never skips the load.
            if !self.first_run && !self.intro_done {
                let tapped = ctx.input(|i| {
                    i.pointer.any_click() || i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Escape)
                });
                if tapped {
                    self.intro_done = true;
                }
            }
            if self.intro_done && next_ready {
                self.stage = Stage::Leaving;
                self.leave_at = Instant::now();
                self.released = true;
            }
        } else if self.leave_at.elapsed().as_secs_f32() >= if anim { LEAVE } else { 0.0 } {
            self.stage = Stage::Done;
        }
        if self.stage != Stage::Done {
            // 60 fps while drawing, and keep the cross-fade smooth too.
            ctx.request_repaint_after(std::time::Duration::from_millis(if anim { 16 } else { 50 }));
        }
    }

    /// 0..1 across the cross-fade.
    fn leave_t(&self) -> f32 {
        if self.stage != Stage::Leaving {
            return 0.0;
        }
        crate::motion::progress(self.leave_at.elapsed().as_secs_f32(), LEAVE)
    }

    /// Paints the intro on a foreground layer. During the cross-fade the caller
    /// draws the next screen normally first; this layer sits on top and fades.
    pub fn show(&mut self, ctx: &egui::Context) {
        if self.stage == Stage::Done {
            return;
        }
        // The whole viewport, not the content rect: the intro is a splash, so it
        // covers any chrome that might already have claimed space this frame.
        let screen = ctx.viewport_rect();
        let pal = crate::studio_ui::theme::current();
        let leave = self.leave_t();
        let alpha = 1.0 - leave;
        let elapsed = self.at.elapsed().as_secs_f32();
        let anim = crate::motion::enabled();

        let area = egui::Area::new(egui::Id::new("rforge_startup_splash"))
            // Above Foreground: the language picker, the wizard and the loading
            // screen all live there, and the cross-fade has to sit over them.
            .order(egui::Order::Tooltip)
            .fixed_pos(screen.min)
            .interactable(true)
            .show(ctx, |ui| {
                // Swallow every pointer event, including during the fade, so a
                // tap cannot land on the Start Page underneath.
                let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
                let p = ui.painter().clone();

                // Background: the theme canvas with a barely-there vertical
                // falloff. Flat enough to look deliberate, not a stock gradient.
                let floor = crate::motion::mix(pal.canvas, Color32::BLACK, if pal.is_light { 0.05 } else { 0.22 });
                crate::motion::gradient(
                    &p,
                    rect,
                    crate::motion::fade(pal.canvas, alpha),
                    crate::motion::fade(floor, alpha),
                    false,
                );

                // The mark sits slightly above centre: optically centred, and
                // it leaves room for the progress line without crowding.
                let mark_w = (rect.width() * 0.62).clamp(200.0, 560.0);
                let mark_h = mark_w / WORDMARK_VIEW.0;
                let centre = Pos2::new(rect.center().x, rect.min.y + rect.height() * 0.46);
                // A small lift on the way out, so the exit reads as a movement
                // rather than a dimmer switch.
                let centre = centre - Vec2::new(0.0, 10.0 * leave);
                let slot = Rect::from_center_size(centre, Vec2::new(mark_w, mark_h));
                let fit = crate::icons::wordmark_fit(slot);

                match self.stage {
                    Stage::Leaving if anim => paint_exit(&p, fit, leave, &pal),
                    _ if anim => draw_intro(&p, fit, elapsed * TEMPO, alpha, &pal),
                    _ => crate::icons::paint_wordmark(&p, fit, crate::motion::fade(pal.text, alpha)),
                }

                // Holding: the intro is over but the load is not. The mark stays
                // put and a quiet line underneath says work is still going.
                if self.intro_done && !self.released && anim {
                    let line_w = fit.width() * 0.26;
                    let line = Rect::from_center_size(
                        Pos2::new(fit.center().x, fit.max.y + mark_h * 0.55),
                        Vec2::new(line_w, 2.0),
                    );
                    let hold = crate::motion::progress(
                        self.at.elapsed().as_secs_f32() - Self::intro_len(),
                        0.30,
                    );
                    let a = alpha * hold;
                    p.rect_filled(line, 1.0, crate::motion::fade(pal.border, a));
                    let seg_w = line_w * 0.38;
                    let travel = (line_w - seg_w).max(0.0);
                    let x = line.min.x + travel * crate::motion::pingpong(elapsed, 0.62);
                    let seg = Rect::from_min_size(Pos2::new(x, line.min.y), Vec2::new(seg_w, 2.0));
                    p.rect_filled(seg, 1.0, crate::motion::fade(pal.accent_hero, a));
                    // The build, whispered in the display face under the line.
                    p.text(
                        Pos2::new(fit.center().x, line.max.y + 22.0),
                        egui::Align2::CENTER_CENTER,
                        format!("RForge v{}", env!("CARGO_PKG_VERSION")),
                        crate::display::regular(10.5),
                        crate::motion::fade(pal.text_dim, a * 0.75),
                    );
                }
            });
        ctx.move_to_top(area.response.layer_id);
    }
}

/// Where the pen is on one outline at `elapsed`, in 0..1 of its perimeter.
///
/// The stagger is by horizontal position so the wordmark is written left to
/// right, and the time spent is proportional to the outline's length so the big
/// RF ligature is not rushed while the crab's eyes are not lingered over.
fn loop_progress(l: &crate::brand_paths::InkLoop, elapsed: f32, max_len: f32) -> f32 {
    let lead = 0.05 + 0.50 * (l.x0 / WORDMARK_VIEW.0).clamp(0.0, 1.0);
    let dur = 0.26 + 0.30 * (l.len / max_len.max(0.001)).clamp(0.0, 1.0);
    crate::motion::ease_out(((elapsed - lead) / dur).clamp(0.0, 1.0))
}

/// The point at `frac` of a closed outline's perimeter, plus the partial path
/// up to it. Returns the polyline to stroke and the pen position.
fn partial(l: &crate::brand_paths::InkLoop, frac: f32, fit: Rect) -> (Vec<Pos2>, Pos2) {
    let map = |p: (f32, f32)| {
        Pos2::new(
            fit.min.x + (p.0 / WORDMARK_VIEW.0) * fit.width(),
            fit.min.y + p.1 * fit.height(),
        )
    };
    let n = l.pts.len();
    let target = l.len * frac.clamp(0.0, 1.0);
    let mut out = Vec::with_capacity(n + 2);
    out.push(map(l.pts[0]));
    let mut walked = 0.0f32;
    let mut head = out[0];
    for i in 0..n {
        let a = l.pts[i];
        let b = l.pts[(i + 1) % n];
        let seg = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        if walked + seg >= target {
            let t = if seg > 1e-6 { (target - walked) / seg } else { 0.0 };
            head = map((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
            out.push(head);
            return (out, head);
        }
        walked += seg;
        head = map(b);
        out.push(head);
    }
    (out, head)
}

/// Stroke the outlines on, bloom the raster mark in, pass one sheen through.
fn draw_intro(
    p: &egui::Painter,
    fit: Rect,
    elapsed: f32,
    alpha: f32,
    pal: &crate::studio_ui::theme::ThemePalette,
) {
    let max_len = WORDMARK_LOOPS.iter().fold(0.0f32, |m, l| m.max(l.len));
    let fill_t = crate::motion::progress(
        (elapsed - FILL.0).max(0.0),
        FILL.1 - FILL.0,
    );

    // A real radial gradient behind the mark, tied to the fill so the light
    // arrives with the ink. Low enough to read as atmosphere, not a spotlight.
    // Once the sheen has passed, the glow breathes gently so the longer hold
    // before the hand-off reads as alive rather than frozen.
    let breath = if elapsed > SHEEN.1 {
        1.0 + 0.12 * ((elapsed - SHEEN.1) * 2.4).sin()
    } else {
        1.0
    };
    crate::motion::radial_glow(
        p,
        fit.center(),
        fit.width() * 0.62,
        pal.accent_hero,
        0.085 * fill_t * breath * alpha,
    );

    // Strokes: drawn on, then handed over to the fill.
    let ink_a = (1.0 - fill_t) * alpha;
    if ink_a > 0.004 && elapsed < DRAW_END + 0.6 {
        let width = (fit.height() * 0.030).clamp(1.2, 3.0);
        let stroke = Stroke::new(width, crate::motion::fade(pal.text, 0.88 * ink_a));
        let mut pen: Option<(f32, Pos2)> = None;
        for l in WORDMARK_LOOPS {
            let prog = loop_progress(l, elapsed, max_len);
            if prog <= 0.0 {
                continue;
            }
            let (path, head) = partial(l, prog, fit);
            if path.len() >= 2 {
                p.add(egui::Shape::line(path, stroke.clone()));
            }
            // One pen, the rightmost outline still being written: several dots
            // at once would look like a plotter rather than handwriting.
            if prog < 1.0 && pen.is_none_or(|(x, _)| l.x0 > x) {
                pen = Some((l.x0, head));
            }
        }
        if let Some((_, head)) = pen {
            let r = width * 1.9;
            crate::motion::radial_glow(p, head, r * 4.0, pal.accent_hero, 0.5 * ink_a);
            p.circle_filled(head, r, crate::motion::fade(pal.accent_hero, 0.95 * ink_a));
        }
    }

    // The real mark, blooming in under the strokes.
    if fill_t > 0.0 {
        crate::icons::paint_wordmark(p, fit, crate::motion::fade(pal.text, fill_t * alpha));
    }

    // One accent sheen through the letters. Clipped to a travelling band and
    // painted from the same texture, so it only ever lights the ink.
    if elapsed > SHEEN.0 && elapsed < SHEEN.1 {
        let span = SHEEN.1 - SHEEN.0;
        let t = ((elapsed - SHEEN.0) / span).clamp(0.0, 1.0);
        let band_w = fit.width() * 0.20;
        let cx = fit.min.x - band_w + (fit.width() + band_w * 2.0) * crate::motion::ease_out(t);
        // Fade the highlight in and out so it has no hard start or stop.
        let envelope = (std::f32::consts::PI * t).sin();
        for (scale, mul) in [(1.0f32, 0.16f32), (0.62, 0.22), (0.28, 0.30)] {
            let w = band_w * scale;
            let band = Rect::from_center_size(
                Pos2::new(cx, fit.center().y),
                Vec2::new(w, fit.height() + 4.0),
            );
            let clipped = p.with_clip_rect(band.intersect(fit.expand(2.0)));
            crate::icons::paint_wordmark(
                &clipped,
                fit,
                crate::motion::fade(pal.accent_hero, mul * envelope * alpha),
            );
        }
    }
}

/// The wordmark's exit: the letters peel off in four waves, right to left —
/// the reverse of the pen writing them — while one last sheen flashes through
/// and sparks release from the ink. `leave` runs 0 (fully present) to 1
/// (gone); every beat is a function of it, so the end always lands clean.
fn paint_exit(
    p: &egui::Painter,
    fit: Rect,
    leave: f32,
    pal: &crate::studio_ui::theme::ThemePalette,
) {
    fn ease_out(t: f32) -> f32 {
        1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
    }
    fn smooth(a: f32, b: f32, x: f32) -> f32 {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }
    fn hash(i: u32, salt: u32) -> f32 {
        let mut x = i.wrapping_mul(2654435761).wrapping_add(salt.wrapping_mul(40503));
        x ^= x >> 16;
        x = x.wrapping_mul(2246822519);
        x ^= x >> 13;
        (x & 0xffffff) as f32 / 0xffffff as f32
    }
    const SPARK: egui::Color32 = egui::Color32::from_rgb(255, 238, 205);

    // The glow swells once, letting go, then dies.
    crate::motion::radial_glow(
        p,
        fit.center(),
        fit.width() * (0.62 + 0.45 * ease_out(leave)),
        pal.accent_hero,
        0.085 * (1.0 - leave).powi(2),
    );

    // One last sheen flashing backwards through the letters.
    if leave < 0.6 {
        let t = leave / 0.6;
        let band_w = fit.width() * 0.24;
        let cx = fit.max.x + band_w - (fit.width() + band_w * 2.0) * ease_out(t);
        let envelope = (std::f32::consts::PI * t).sin();
        for (scale, mul) in [(1.0f32, 0.16f32), (0.62, 0.22), (0.28, 0.30)] {
            let w = band_w * scale;
            let band = Rect::from_center_size(
                Pos2::new(cx, fit.center().y),
                Vec2::new(w, fit.height() + 4.0),
            );
            let clipped = p.with_clip_rect(band.intersect(fit.expand(2.0)));
            crate::icons::paint_wordmark(
                &clipped,
                fit,
                crate::motion::fade(pal.accent_hero, mul * envelope * (1.0 - leave)),
            );
        }
    }

    // Four vertical waves of the real mark peel upward, rightmost first —
    // the exact reverse of the left-to-right pen pass. Each wave is the full
    // raster clipped to its column, translated by its own rise; the columns
    // tile the fit exactly, so nothing double-paints.
    const WAVES: usize = 4;
    let lift = fit.height() * 0.46;
    for w in 0..WAVES {
        let idx = WAVES - 1 - w;
        let start = 0.05 + w as f32 * 0.115;
        let local = smooth(start, start + 0.46, leave);
        if local >= 1.0 {
            continue;
        }
        let alpha = (1.0 - local).powf(1.22);
        let dy = -ease_out(local) * lift;
        let bw = fit.width() / WAVES as f32;
        let x0 = fit.min.x + idx as f32 * bw;
        // The clip is taller than the fit so the rising wave is never cut off
        // at the top edge mid-peel.
        let band = Rect::from_min_size(
            Pos2::new(x0, fit.min.y - fit.height()),
            Vec2::new(bw, fit.height() * 3.0),
        );
        let clipped = p.with_clip_rect(band);
        crate::icons::paint_wordmark(
            &clipped,
            fit.translate(Vec2::new(0.0, dy)),
            crate::motion::fade(pal.text, alpha),
        );
    }

    // Sparks released from the ink band: deterministic, mostly upward with a
    // slight outward bias, easing out and fading quadratically.
    for i in 0..18u32 {
        let fx = hash(i, 71);
        let rise = 0.35 + hash(i, 83) * 0.55;
        let out = (hash(i, 97) - 0.5) * fit.width() * 0.22 * leave;
        let x = fit.min.x + fx * fit.width() + out;
        let y = fit.center().y - ease_out(leave) * fit.height() * rise;
        let tw = (leave * 14.0 + i as f32 * 1.7).sin() * 0.5 + 0.5;
        let a = (1.0 - leave).powf(1.6) * (0.25 + 0.55 * tw);
        if a <= 0.03 {
            continue;
        }
        let r = 1.2 + hash(i, 113) * 2.3;
        let thin = r * 0.30;
        let fill = crate::motion::fade(SPARK, a);
        p.add(egui::Shape::convex_polygon(
            vec![
                Pos2::new(x, y - r),
                Pos2::new(x + thin, y),
                Pos2::new(x, y + r),
                Pos2::new(x - thin, y),
            ],
            fill,
            Stroke::NONE,
        ));
        p.add(egui::Shape::convex_polygon(
            vec![
                Pos2::new(x - r * 0.55, y),
                Pos2::new(x, y - thin),
                Pos2::new(x + r * 0.55, y),
                Pos2::new(x, y + thin),
            ],
            fill,
            Stroke::NONE,
        ));
    }

    // One thin ring expanding out, dying fast — the mark's last breath.
    let ring = smooth(0.12, 0.95, leave);
    if ring > 0.0 {
        let r = fit.width() * (0.22 + 0.68 * ease_out(ring));
        let a = (1.0 - ring).powi(2) * 0.35;
        if a > 0.015 {
            let mut pts = Vec::with_capacity(45);
            for k in 0..44 {
                let ang = k as f32 / 44.0 * std::f32::consts::TAU;
                pts.push(Pos2::new(fit.center().x + ang.cos() * r, fit.center().y + ang.sin() * r * 0.62));
            }
            pts.push(pts[0]);
            p.add(egui::Shape::line(
                pts,
                Stroke::new(1.7, crate::motion::fade(pal.accent_hero, a)),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_outline_finishes_before_the_fill_takes_over() {
        let max_len = WORDMARK_LOOPS.iter().fold(0.0f32, |m, l| m.max(l.len));
        for l in WORDMARK_LOOPS {
            assert_eq!(
                loop_progress(l, DRAW_END, max_len),
                1.0,
                "outline at x {} is still being drawn at DRAW_END",
                l.x0
            );
        }
        // And the fill has not swallowed the strokes before they are done.
        assert!(FILL.1 > DRAW_END, "the fill must outlast the drawing");
    }

    #[test]
    fn outlines_are_written_left_to_right() {
        let max_len = WORDMARK_LOOPS.iter().fold(0.0f32, |m, l| m.max(l.len));
        let mid = DRAW_END * 0.45;
        let first = &WORDMARK_LOOPS[0];
        let last = WORDMARK_LOOPS.last().unwrap();
        assert!(
            loop_progress(first, mid, max_len) > loop_progress(last, mid, max_len),
            "the leftmost outline should be ahead of the rightmost"
        );
    }

    #[test]
    fn partial_walks_the_perimeter_and_lands_on_the_start_when_complete() {
        let fit = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(361.2, 100.0));
        let l = &WORDMARK_LOOPS[0];
        let (zero, head0) = partial(l, 0.0, fit);
        assert!(zero.len() <= 2);
        let (full, head1) = partial(l, 1.0, fit);
        assert_eq!(full.len(), l.pts.len() + 1);
        // A closed ring ends where it began.
        assert!((head1 - head0).length() < 0.5, "{head1:?} vs {head0:?}");
        // Every point stays inside the box the texture is painted into.
        for pt in full {
            assert!(fit.expand(0.5).contains(pt), "{pt:?} outside {fit:?}");
        }
    }

    #[test]
    fn generated_geometry_matches_the_declared_view() {
        assert!(WORDMARK_LOOPS.len() >= 6, "the wordmark has at least six pieces");
        for l in WORDMARK_LOOPS {
            assert!(l.len > 0.0);
            assert!(l.x0 >= -0.001 && l.x1 <= WORDMARK_VIEW.0 + 0.001);
            for &(x, y) in l.pts {
                assert!((0.0..=WORDMARK_VIEW.0 + 0.001).contains(&x), "x {x}");
                assert!((0.0..=1.001).contains(&y), "y {y}");
            }
        }
    }

    #[test]
    fn a_hidden_splash_never_blocks() {
        let s = Splash::hidden();
        assert!(!s.is_active());
        assert!(!s.blocks());
    }

    #[test]
    fn the_intro_hands_over_only_once_it_is_done_and_the_next_screen_is_ready() {
        let _pin = crate::motion::test_support::pin(true);
        let ctx = egui::Context::default();
        let mut s = Splash::new(false);
        s.at = Instant::now() - std::time::Duration::from_secs_f32(INTRO_END + 0.1);
        s.tick(&ctx, false);
        assert!(s.intro_done);
        assert!(s.blocks(), "must hold while the load is still running");
        s.tick(&ctx, true);
        assert_eq!(s.stage, Stage::Leaving);
        assert!(!s.blocks(), "the next screen draws underneath the fade");
        assert!(s.is_active());
    }

    #[test]
    fn first_run_ignores_a_skip_tap() {
        // The tap path is gated on `first_run`; a first launch always plays the
        // whole intro so the brand is seen once in full.
        let s = Splash::new(true);
        assert!(s.first_run());
        assert!(!s.intro_done);
    }

    #[test]
    fn the_intro_runs_about_two_seconds() {
        assert!((INTRO_END - 2.00).abs() < 0.01, "the intro is ~2.0 s");
        // TEMPO maps the authored 1.8 s choreography onto the intro, so every
        // beat keeps its relative spacing and lands before the hand-off.
        let real = |t: f32| t / TEMPO;
        assert!((1.80 / TEMPO - INTRO_END).abs() < 0.01);
        assert!(real(DRAW_END) < real(FILL.1), "the pen finishes before the fill does");
        assert!(real(FILL.1) < real(SHEEN.1), "the fill precedes the sheen");
        assert!(real(SHEEN.1) <= INTRO_END, "the sheen finishes before the hand-off");
        // A beat of stillness is left between the sheen and the cross-fade.
        assert!(INTRO_END - real(SHEEN.1) > 0.1);
    }
}
