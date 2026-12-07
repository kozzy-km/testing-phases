//! Liquid glass, painted.
//!
//! egui has no backdrop blur, so nothing on this page can "sample behind" the
//! way a system compositor does it. What *can* read as frosted glass is the
//! painted combination Apple uses on surfaces that cannot blur either:
//!
//! 1. a milky base fill (barely-there in dark mode, chalky in light mode),
//! 2. a fine value-noise mottle on top, clipped to the plate's shape — the
//!    single layer that separates "frosted" from "merely transparent",
//! 3. a specular pinline along the top edge with a soft lit band under it,
//! 4. an inner hairline, so the plate reads as cut glass with an edge.
//!
//! Everything here is one texture (built once per thread, 192², deterministic)
//! and four rect draws. No gaussian passes, no retained scene graph, and the
//! mottle is `LINEAR_REPEAT` so a large sheet can tile it without seams — the
//! lattice is periodic, so the repeat does not band.

use std::cell::RefCell;

use egui::{Color32, Context, CornerRadius, Pos2, Rect, Stroke};

thread_local! {
    static FROST: RefCell<Option<egui::TextureHandle>> = RefCell::new(None);
}

/// One lattice value, `i % g` / `j % g` so the noise is periodic and the
/// texture tiles seamlessly.
fn lattice(i: usize, j: usize, g: usize, seed: u64) -> f32 {
    let mut h = seed
        ^ (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (j as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 31;
    (h >> 40) as f32 / ((1u64 << 24) as f32)
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

fn octave(g: usize, seed: u64, x: f32, y: f32) -> f32 {
    let gx = x * g as f32;
    let gy = y * g as f32;
    let x0 = gx.floor() as usize;
    let y0 = gy.floor() as usize;
    let tx = smooth(gx - x0 as f32);
    let ty = smooth(gy - y0 as f32);
    let x1 = (x0 + 1) % g;
    let y1 = (y0 + 1) % g;
    let i00 = lattice(x0 % g, y0 % g, g, seed);
    let i10 = lattice(x1, y0 % g, g, seed);
    let i01 = lattice(x0 % g, y1, g, seed);
    let i11 = lattice(x1, y1, g, seed);
    let lo = i00 + (i10 - i00) * tx;
    let hi = i01 + (i11 - i01) * tx;
    lo + (hi - lo) * ty
}

/// 192² mottle: two periodic octaves of value noise. Deterministic, so the
/// plate looks identical frame to frame and across launches.
fn build_frost(ctx: &Context) -> egui::TextureHandle {
    const N: usize = 192;
    let mut px = vec![0u8; N * N * 4];
    for y in 0..N {
        for x in 0..N {
            let u = x as f32 / N as f32;
            let v = y as f32 / N as f32;
            let coarse = octave(16, 0xA5A5_1234_DEAD_BEEF, u, v);
            let fine = octave(48, 0x1357_2468_ACE0_1357, u, v);
            let mut n = coarse * 0.62 + fine * 0.38;
            // Pivot around mid-grey and stretch, so the mottle has soft,
            // defined blobs instead of a flat histogram of static.
            n = ((n - 0.5) * 1.45 + 0.5).clamp(0.0, 1.0);
            let a = (n.powf(1.55) * 255.0).clamp(0.0, 255.0) as u8;
            let i = (y * N + x) * 4;
            px[i] = 255;
            px[i + 1] = 255;
            px[i + 2] = 255;
            px[i + 3] = a;
        }
    }
    ctx.load_texture(
        "rforge_frost",
        egui::ColorImage::from_rgba_unmultiplied([N, N], &px),
        egui::TextureOptions::LINEAR_REPEAT,
    )
}

/// The shared mottle texture (one per thread, built on first use).
fn frost_texture(ctx: &Context) -> egui::TextureHandle {
    FROST.with(|f| {
        let mut f = f.borrow_mut();
        if f.is_none() {
            *f = Some(build_frost(ctx));
        }
        f.clone().expect("frost texture just built")
    })
}

/// How many points one tile of the mottle spans.
const TILE: f32 = 148.0;

/// Frost an already-painted plate: the mottle, the specular top pinline with
/// its lit band, and an inner hairline. `strength` scales all of it (1.0 is
/// the default read, below 1 fades toward plain translucency).
///
/// Call this *after* the plate's base fill but *before* its contents.
pub fn frost(ctx: &Context, p: &egui::Painter, rect: Rect, radius: u8, strength: f32) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 || strength <= 0.01 {
        return;
    }
    let pal = crate::studio_ui::theme::current();
    let dark = !pal.is_light;
    let tex = frost_texture(ctx);
    // Tile the mottle; the lattice is periodic, so no seam at the repeat.
    let uv = Rect::from_min_max(
        Pos2::new(0.0, 0.0),
        Pos2::new(rect.width() / TILE, rect.height() / TILE),
    );
    let mottle_alpha = ((if dark { 30 } else { 46 }) as f32 * strength).clamp(0.0, 255.0) as u8;
    p.add(
        egui::epaint::RectShape::filled(rect, CornerRadius::same(radius), Color32::from_white_alpha(mottle_alpha))
            .with_texture(tex.id(), uv),
    );
    // Specular top: a 1.5-point pinline, then a lit band dying out at 22%.
    let s = |a: u8| Color32::from_white_alpha((a as f32 * strength).clamp(0.0, 255.0) as u8);
    let pin = Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.min.y + 1.5));
    p.rect_filled(
        pin,
        CornerRadius { nw: radius, ne: radius, sw: 0, se: 0 },
        s(if dark { 74 } else { 132 }),
    );
    let band_h = (rect.height() * 0.22).max(9.0);
    let band = Rect::from_min_max(Pos2::new(rect.min.x, rect.min.y + 1.5), Pos2::new(rect.max.x, rect.min.y + band_h));
    p.rect_filled(
        band,
        CornerRadius { nw: radius.saturating_sub(1), ne: radius.saturating_sub(1), sw: 0, se: 0 },
        s(if dark { 15 } else { 42 }),
    );
    // Inner hairline — the edge that makes the plate read as glass, not film.
    p.rect_stroke(
        rect,
        CornerRadius::same(radius),
        Stroke::new(1.0, s(if dark { 26 } else { 118 })),
        egui::StrokeKind::Inside,
    );
}

/// A milky glass plate: base + frost, for surfaces with no painted body of
/// their own. `alpha` scales the milk (1.0 default).
pub fn plate(ctx: &Context, p: &egui::Painter, rect: Rect, radius: u8, alpha: f32) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 || alpha <= 0.01 {
        return;
    }
    let pal = crate::studio_ui::theme::current();
    let dark = !pal.is_light;
    let base = (if dark { 15.0 } else { 205.0 } * alpha.clamp(0.0, 1.0)).clamp(0.0, 255.0) as u8;
    p.rect_filled(rect, CornerRadius::same(radius), Color32::from_white_alpha(base));
    frost(ctx, p, rect, radius, alpha);
}

/// A soft dark septum at the very bottom of a dark plate — the counterweight
/// to the specular top, and what stops tall glass reading top-lit only.
pub fn base_shade(p: &egui::Painter, rect: Rect, radius: u8, strength: f32) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 || strength <= 0.01 {
        return;
    }
    let band_h = (rect.height() * 0.18).max(8.0);
    let band = Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - band_h), rect.max);
    let a = (20.0 * strength).clamp(0.0, 255.0) as u8;
    p.rect_filled(
        band,
        CornerRadius { nw: 0, ne: 0, sw: radius, se: radius },
        Color32::from_black_alpha(a),
    );
}

