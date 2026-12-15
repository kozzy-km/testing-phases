//! Layout metrics and motion for the Start Page.
//!
//! The Start Page is always landscape (the Android activity is
//! `sensorLandscape`), but "landscape" spans a 5-inch phone at ~740x360 points
//! and a tablet at 1280x800. A single `width < 860` breakpoint made everything
//! either phone-sized or desktop-sized, so on a tall tablet the cards were tiny
//! and on a short phone the chrome ate the content.
//!
//! [`Metrics`] derives one scale from the **short side** of the viewport — the
//! dimension landscape actually runs out of — and sizes the chrome, the type and
//! the card grid from it, then picks the column count that fits. Every size in
//! the page comes from here, so the layout adapts to density and screen size
//! together instead of guessing from width alone.
//!
//! The motion lives here too: the navigation pill slides between sections, a
//! section change cross-fades and slides, and cards arrive a few milliseconds
//! apart. All of it is gated on `crate::motion`.

use std::time::Instant;

use egui::{Context, Pos2, Rect};

/// Everything the Start Page sizes itself from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    /// Multiplier for chrome and type, from the viewport's short side.
    pub scale: f32,
    /// A narrow landscape screen: tighter chrome, fewer columns.
    pub compact: bool,
    /// Height reserved for the floating bottom navigation dock.
    pub bar_h: f32,
    /// Height of the fixed brand / search / account header.
    pub header_h: f32,
    pub pad: f32,
    pub gap: f32,
    pub card_w: f32,
    pub columns: usize,
    pub title: f32,
    pub body: f32,
    pub small: f32,
}

impl Metrics {
    /// Derive the layout for this frame's viewport.
    pub fn of(view: Rect) -> Metrics {
        let w = view.width().max(320.0);
        let h = view.height().max(240.0);
        // Landscape runs out of height first. 460 points is the design height;
        // below it everything shrinks together, above it grows, gently.
        let scale = (h / 460.0).clamp(0.78, 1.28);
        let compact = w < 900.0;
        let pad = (if compact { 14.0 } else { 22.0 }) * scale;
        let gap = 12.0 * scale;
        let avail = (w - pad * 2.0).max(160.0);
        // Aim for cards around 210 points wide, but never fewer than two
        // columns: a single column of templates wastes a landscape screen.
        let want = (avail / (210.0 * scale)).floor() as usize;
        let columns = want.clamp(2, 5);
        let card_w = ((avail - gap * (columns as f32 - 1.0)) / columns as f32).max(120.0);
        Metrics {
            scale,
            compact,
            bar_h: 72.0 * scale,
            header_h: 56.0 * scale,
            pad,
            gap,
            card_w,
            columns,
            title: 23.0 * scale,
            body: 13.5 * scale,
            small: 11.0 * scale,
        }
    }
}

#[derive(Default)]
struct Fx {
    metrics: Option<Metrics>,
    /// The bottom bar's traveling accent pill, horizontal this time: its
    /// current left edge, smoothed toward the active tab.
    pill_x: Option<f32>,
    pill_w: f32,
    /// The rect computed last frame, painted before the tabs so it sits
    /// behind their glyphs. Layout is stable frame to frame, so one frame of
    /// lag is invisible and keeps the paint order correct without a second
    /// layer.
    pill_draw: Option<Rect>,
    /// When the section last changed, and which one it is.
    section: String,
    section_at: Option<Instant>,
    /// When this page first drew, for the entrance and the card cascade.
    born: Option<Instant>,
    /// Cards drawn so far this frame, so each gets the next slot in the cascade.
    card_n: usize,
    /// The scroll viewport's rect, set by the body before the cards lay out.
    /// The edge fade and the depth scaling measure against it.
    edge_viewport: Option<Rect>,
    /// When the floating "pick up where you left off" banner first drew,
    /// for its spring drop-in. Reset by `end()`.
    pop_at: Option<Instant>,
    /// The last search string seen (trimmed, lowercased), and when it
    /// changed — drives the "breathe" re-flow of the grids.
    search_key: String,
    search_at: Option<Instant>,
    /// The hero carousel slide and its bounded transition clock.
    hero_slide: usize,
    hero_dir: f32,
    hero_at: Option<Instant>,
}

static FX: std::sync::OnceLock<std::sync::Mutex<Fx>> = std::sync::OnceLock::new();

/// Process-global storage for the Start Page motion state (was a thread_local
/// to stay off `pthread_key_create`; the UI runs on one thread and a poisoned
/// lock just means a frame of stale animation, so it recovers instead of panicking).
fn fx_lock() -> std::sync::MutexGuard<'static, Fx> {
    FX.get_or_init(|| std::sync::Mutex::new(Fx::default()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Publish this frame's metrics and return them.
pub fn begin(ctx: &Context) -> Metrics {
    let m = Metrics::of(ctx.content_rect());
    {
        let mut f = fx_lock();
        f.metrics = Some(m);
        f.card_n = 0;
        if f.born.is_none() {
            f.born = Some(Instant::now());
        }
    };
    m
}

/// This frame's metrics, or a sane default if the page has not begun.
pub fn metrics() -> Metrics {
    fx_lock().metrics.unwrap_or_else(|| Metrics::of(Rect::from_min_size(Pos2::ZERO, egui::vec2(1000.0, 460.0))))
}

/// Settles wall-clock entrance springs for the offline `--ui-shots` Start
/// Page fixture. Frame-count warm-up alone is not deterministic on fast GPUs.
pub(crate) fn settle_ui_preview() {
    let settled = Instant::now() - std::time::Duration::from_secs(5);
    let mut f = fx_lock();
    f.born = Some(settled);
    f.section = "home".into();
    f.section_at = Some(settled);
    f.pop_at = Some(settled);
    f.search_at = None;
    f.hero_slide = 0;
    f.hero_at = None;
}

/// Reset when the Start Page closes, so reopening replays the arrival.
pub fn end() {
    {
        let mut f = fx_lock();
        *f = Fx::default();
    };
}

/// The height of the scroll viewport cards measure against, or a sensible
/// default if unset. Stored in logical points; call before painting cards.
pub fn set_edge_viewport(r: Rect) {
    fx_lock().edge_viewport = Some(r);
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Depth scaling for a card whose vertical centre sits at `y` (global
/// points): the middle of the viewport reads as "closest" and the edges
/// recede — main cards a touch larger than life, far cards a touch smaller
/// and fainter. Returns `(scale, alpha)`; both are 1 near the middle.
pub fn edge_depth(y: f32) -> (f32, f32) {
    let view = fx_lock().edge_viewport;
    let Some(v) = view else {
        return (1.0, 1.0);
    };
    let half = (v.height() * 0.5).max(1.0);
    let d = ((y - v.center().y).abs() / half).clamp(0.0, 1.0);
    // A whisper of depth, not a carousel: the band starts later and the
    // amount is halved, so scrolling reads as continuous instead of the
    // cards pumping in and out at the edges.
    let t = smoothstep(0.66, 1.0, d);
    (1.028 - 0.088 * t, 1.0 - 0.22 * t)
}

/// Slot-staggered entrance progress for a major element of the page, driven
/// by the same clock as the card cascade: 0 at its delay, 1 when settled.
/// `slot` spaces the elements out (0 = first in, higher = later).
pub fn entrance(ctx: &Context, slot: u32) -> f32 {
    if !crate::motion::enabled() {
        return 1.0;
    }
    let born = fx_lock().born;
    let Some(born) = born else {
        return 1.0;
    };
    let delay = 0.04 + slot as f32 * 0.075;
    let t = ((born.elapsed().as_secs_f32() - delay) / 0.40).clamp(0.0, 1.0);
    if t < 1.0 {
        ctx.request_repaint();
    }
    crate::motion::ease_out(t)
}

/// The banner's drop-in: its own clock (the shared `born` is spent on the
/// page entrance), spring curve, a short lead. Replays when the page closes
/// and reopens (`end()` resets it).
pub fn pop(ctx: &Context) -> f32 {
    if !crate::motion::enabled() {
        return 1.0;
    }
    {
        let mut f = fx_lock();
        if f.pop_at.is_none() {
            f.pop_at = Some(Instant::now());
        }
        let Some(at) = f.pop_at else {
            return 1.0;
        };
        let t = ((at.elapsed().as_secs_f32() - 0.28) / 0.34).clamp(0.0, 1.0);
        if t < 1.0 {
            ctx.request_repaint();
        } else {
            return 1.0;
        }
        crate::motion::spring(t)
    }
}

/// The traveling accent pill behind the active bottom-bar tab.
///
/// `target` is the active tab's rect this frame. The pill travels to it
/// horizontally instead of teleporting, which is what makes switching
/// sections read as one continuous surface rather than two separate
/// highlights.
pub fn bar_pill(ctx: &Context, target: Option<Rect>) -> Option<Rect> {
    let anim = crate::motion::enabled();
    let dt = ctx.input(|i| i.stable_dt).clamp(0.0, 0.05);
    {
        let mut f = fx_lock();
        let Some(t) = target else {
            // No active tab on screen (e.g. mid-transition): keep the pill
            // where it was so it does not jump when the tab comes back.
            return None;
        };
        f.pill_w = t.width();
        let x = match (f.pill_x, anim) {
            (Some(x), true) => {
                // Exponential approach, frame-rate independent.
                let k = 1.0 - (-dt / 0.055).exp();
                let next = x + (t.min.x - x) * k;
                if (next - t.min.x).abs() < 0.4 { t.min.x } else { next }
            }
            _ => t.min.x,
        };
        if (x - t.min.x).abs() > 0.05 {
            ctx.request_repaint();
        }
        f.pill_x = Some(x);
        let r = Rect::from_min_size(Pos2::new(x, t.min.y), egui::vec2(f.pill_w, t.height()));
        f.pill_draw = Some(r);
        Some(r)
    }
}

/// The pill rect to paint this frame, behind the tabs.
pub fn pill_to_paint() -> Option<Rect> {
    fx_lock().pill_draw
}

/// Hero carousel transition: `(horizontal_offset, opacity)` for the incoming
/// copy. Only a slide change requests frames; a settled carousel never spins
/// a repaint loop. State lives in the same bounded process-global store as the
/// rest of the Start Page motion (no TLS keys and no animation threads).
pub fn hero(ctx: &Context, slide: usize) -> (f32, f32) {
    if !crate::motion::enabled() {
        let mut f = fx_lock();
        f.hero_slide = slide;
        f.hero_at = None;
        return (0.0, 1.0);
    }
    let mut f = fx_lock();
    if f.hero_slide != slide {
        f.hero_dir = if slide > f.hero_slide { 1.0 } else { -1.0 };
        f.hero_slide = slide;
        f.hero_at = Some(Instant::now());
    }
    let Some(at) = f.hero_at else {
        return (0.0, 1.0);
    };
    let t = crate::motion::progress(at.elapsed().as_secs_f32(), 0.30);
    if t < 1.0 {
        ctx.request_repaint();
        (f.hero_dir * 22.0 * (1.0 - t), t)
    } else {
        f.hero_at = None;
        (0.0, 1.0)
    }
}

/// Horizontal offset for the section body, after a section change.
///
/// The cross-fade is gone: on egui an opacity dip punches straight through
/// to whatever is painted behind, which read on screen as the whole canvas
/// washing out gray for a beat. A tab switch is now an instant content cut
/// with a whisper of travel — the bottom bar's pill does the talking.
/// The page's entrance clock is deliberately NOT reset here, so tapping a
/// tab no longer replays the whole arrival.
pub fn section(ctx: &Context, key: &str) -> f32 {
    if !crate::motion::enabled() {
        {
            let mut f = fx_lock();
            f.section = key.to_string();
            f.section_at = None;
        };
        return 0.0;
    }
    {
        let mut f = fx_lock();
        if f.section != key {
            f.section = key.to_string();
            f.section_at = Some(Instant::now());
        }
        let Some(at) = f.section_at else {
            return 0.0;
        };
        let t = crate::motion::progress(at.elapsed().as_secs_f32(), 0.16);
        ctx.request_repaint();
        if t >= 1.0 {
            f.section_at = None;
            return 0.0;
        }
        12.0 * (1.0 - t)
    }
}

/// Publish the current search query. Called every frame; when the trimmed
/// query actually changed, the grids get a short "breathe" so results re-flow
/// instead of snapping from one filter to the next.
pub fn search_changed(query: &str) {
    let key = query.trim().to_lowercase();
    {
        let mut f = fx_lock();
        if f.search_key == key {
            return;
        }
        f.search_key = key;
        f.search_at = if crate::motion::enabled() { Some(Instant::now()) } else { None };
    };
}

/// A card's "breathe" while the search filter changes: it dips smaller and
/// dimmer and springs back as the results settle, staggered a hair per slot,
/// so filtering reads as one fluid re-flow rather than cards vanishing and
/// re-appearing. 1.0 at rest.
pub fn search_breathe(ctx: &Context, index: usize) -> f32 {
    if !crate::motion::enabled() {
        return 1.0;
    }
    {
        let f = fx_lock();
        let Some(at) = f.search_at else { return 1.0 };
        let elapsed = at.elapsed().as_secs_f32();
        if elapsed > 0.5 {
            return 1.0;
        }
        ctx.request_repaint();
        let lead = (index as f32 * 0.016).min(0.15);
        let t = ((elapsed - lead) / 0.30).clamp(0.0, 1.0);
        0.58 + 0.42 * crate::motion::spring(t)
    }
}

/// The next card's slot in this frame's cascade. Cards are drawn in order, so a
/// counter is enough and stays stable while the grid is scrolled.
///
/// The index is de-linearized a little (early cards lead, later cards
/// follow in a tighter pack) so the wave reads organic, not metronomic.
pub fn next_card() -> usize {
    {
        let mut f = fx_lock();
        let i = f.card_n;
        f.card_n += 1;
        i
    }
}

/// A card's arrival, staggered by its index so a grid cascades in.
///
/// Cards rise and bloom one by one on a spring curve: the cascade leads
/// with the first row and packs the rest behind it, which reads organic
/// and alive instead of a uniform wave.
pub fn card(ctx: &Context, index: usize) -> f32 {
    if !crate::motion::enabled() {
        return 1.0;
    }
    {
        let f = fx_lock();
        let Some(born) = f.born else { return 1.0 };
        // A slower, more deliberate wave; the last card settles by ~0.8s.
        let elapsed = born.elapsed().as_secs_f32();
        if elapsed < 0.85 {
            ctx.request_repaint();
        }
        // Ease the index itself: quick lead, tight tail pack.
        let eased_index = (index as f32).powf(1.22).round() as usize;
        let lead = 0.34 * (eased_index as f32 / 11.0).clamp(0.0, 1.0);
        let t = ((elapsed - 0.05 - lead * 0.55) / 0.42).clamp(0.0, 1.0);
        crate::motion::spring(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(w: f32, h: f32) -> Rect {
        Rect::from_min_size(Pos2::ZERO, egui::vec2(w, h))
    }

    #[test]
    fn a_short_landscape_phone_scales_down_not_off() {
        let phone = Metrics::of(view(740.0, 360.0));
        let tablet = Metrics::of(view(1280.0, 800.0));
        assert!(phone.scale < tablet.scale);
        assert!(phone.scale >= 0.78, "must stay readable");
        assert!(phone.bar_h < tablet.bar_h);
        assert!(phone.header_h < tablet.header_h);
        assert!(phone.bar_h + phone.pad * 2.0 < 740.0 * 0.5);
    }

    #[test]
    fn columns_fit_the_space_that_is_left() {
        for (w, h) in [(740.0, 360.0), (960.0, 440.0), (1280.0, 800.0), (1920.0, 1080.0)] {
            let m = Metrics::of(view(w, h));
            assert!(m.columns >= 2, "one column wastes a landscape screen");
            let used = m.card_w * m.columns as f32 + m.gap * (m.columns as f32 - 1.0);
            let avail = w - m.pad * 2.0;
            assert!(used <= avail + 1.0, "{w}x{h}: {used} > {avail}");
            assert!(m.card_w >= 120.0);
        }
    }

    #[test]
    fn a_tiny_viewport_still_produces_a_usable_layout() {
        let m = Metrics::of(view(100.0, 80.0));
        assert!(m.scale >= 0.78);
        assert!(m.card_w >= 120.0);
        assert!(m.columns >= 2);
        assert!(m.title > m.body && m.body > m.small);
    }

    #[test]
    fn type_scale_follows_the_layout_scale() {
        let small = Metrics::of(view(740.0, 360.0));
        let big = Metrics::of(view(1600.0, 1000.0));
        assert!(small.title < big.title);
        assert!(small.bar_h < big.bar_h);
    }

    #[test]
    fn the_pill_travels_instead_of_teleporting() {
        let _pin = crate::motion::test_support::pin(true);
        let c = Context::default();
        end();
        let first = Rect::from_min_size(Pos2::new(100.0, 320.0), egui::vec2(40.0, 40.0));
        let second = Rect::from_min_size(Pos2::new(300.0, 320.0), egui::vec2(40.0, 40.0));
        let a = bar_pill(&c, Some(first)).unwrap();
        assert_eq!(a.min.x, 100.0, "the first frame seeds the pill");
        let b = bar_pill(&c, Some(second)).unwrap();
        assert!(b.min.x > 100.0 && b.min.x < 300.0, "must be between, got {}", b.min.x);
        end();
    }

    #[test]
    fn motion_off_snaps_the_pill_and_the_section() {
        let _pin = crate::motion::test_support::pin(false);
        let c = Context::default();
        end();
        let r = Rect::from_min_size(Pos2::new(140.0, 320.0), egui::vec2(40.0, 40.0));
        assert_eq!(bar_pill(&c, Some(r)).unwrap().min.x, 140.0);
        assert_eq!(section(&c, "home"), 0.0);
        assert_eq!(section(&c, "recent"), 0.0);
        assert_eq!(card(&c, 7), 1.0);
        assert_eq!(search_breathe(&c, 0), 1.0);
        end();
    }

    #[test]
    fn search_breathe_dips_on_a_query_change() {
        let _pin = crate::motion::test_support::pin(true);
        let c = Context::default();
        end();
        assert_eq!(search_breathe(&c, 0), 1.0, "no search ever ran");
        search_changed("base");
        assert!(search_breathe(&c, 0) < 0.75, "a new query dips the grid");
        end();
    }

    #[test]
    fn edge_depth_pulls_the_extremes_back() {
        end();
        set_edge_viewport(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 400.0)));
        let (mid_s, mid_a) = edge_depth(200.0);
        assert!((mid_s - 1.028).abs() < 0.001 && (mid_a - 1.0).abs() < 0.001);
        let (far_s, far_a) = edge_depth(0.0);
        assert!(far_s < mid_s && far_s > 0.80, "far cards shrink, got {far_s}");
        assert!(far_a < mid_a);
        end();
    }
}
