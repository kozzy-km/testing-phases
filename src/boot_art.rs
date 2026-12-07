//! The painted backdrop shared by the Bootstrapper's hand-off frame and the
//! first-launch wizard, so the two read as one continuous surface instead of
//! a cut. Pure painter arithmetic — gradients, a vignette and 22 slow dust
//! motes — with no platform APIs, so every target builds it.

use egui::{Color32, Pos2, Rect, Vec2};

/// Deterministic hash of a particle index, 0..1.
pub(crate) fn seeded(i: u32, salt: u32) -> f32 {
    let mut x = i.wrapping_mul(2654435761).wrapping_add(salt.wrapping_mul(40503));
    x ^= x >> 16;
    x = x.wrapping_mul(2246822519);
    x ^= x >> 13;
    (x & 0xffffff) as f32 / 0xffffff as f32
}

/// The blink: 0 eyes open, 1 lids closed. One gentle 360 ms close every ~4.7
/// seconds; the sin^1.35 profile eases in and out so it reads as a lid, not
/// a switch.
fn blink_at(t: f32) -> f32 {
    const PERIOD: f32 = 4.7;
    const DUR: f32 = 0.36;
    let bt = t.rem_euclid(PERIOD);
    if bt >= DUR {
        return 0.0;
    }
    let x = bt / DUR;
    (x * std::f32::consts::PI).sin().powf(1.35)
}

/// The workshop at rest: a deep falling gradient, a vignette that closes the
/// corners, and slow dust motes drifting up through the light.
/// The boot screen's painted background (canvas falloff, warmth pooling low,
/// vignette, rising dust motes). Shared with the first-launch wizard so the
/// download screen and the onboarding that follows it read as one surface.
pub(crate) fn paint_background(p: &egui::Painter, screen: Rect, pal: &crate::studio_ui::theme::ThemePalette, elapsed: f32, anim: bool) {
    let canvas = pal.canvas;
    let floor = crate::motion::mix(canvas, Color32::BLACK, if pal.is_light { 0.04 } else { 0.40 });
    let crown = crate::motion::mix(canvas, Color32::BLACK, if pal.is_light { 0.02 } else { 0.24 });
    // Overall vertical falloff.
    crate::motion::gradient(p, screen, crown, floor, false);
    // Warmth pooling low, under the hero: the brand's cream key light.
    let warm = crate::motion::mix(canvas, pal.accent_hero, if pal.is_light { 0.05 } else { 0.16 });
    let glow_rect = Rect::from_min_size(
        Pos2::new(screen.min.x, screen.min.y + screen.height() * 0.30),
        Vec2::new(screen.width(), screen.height() * 0.70),
    );
    crate::motion::gradient(p, glow_rect, Color32::TRANSPARENT, warm, false);
    // Vignette: dark corners, soft edges, painted as four alpha strips.
    let edge = if pal.is_light { 40 } else { 96 };
    let top = Rect::from_min_size(screen.min, Vec2::new(screen.width(), screen.height() * 0.16));
    crate::motion::gradient(p, top, Color32::from_black_alpha(edge), Color32::TRANSPARENT, false);
    let bottom = Rect::from_min_size(
        Pos2::new(screen.min.x, screen.max.y - screen.height() * 0.18),
        Vec2::new(screen.width(), screen.height() * 0.18),
    );
    crate::motion::gradient(p, bottom, Color32::TRANSPARENT, Color32::from_black_alpha(edge), false);
    if !anim {
        return;
    }
    // Dust motes: 22 slow specks rising through the glow.
    for i in 0..22u32 {
        let fx = seeded(i, 11);
        let fy = seeded(i, 23);
        let speed = 0.010 + seeded(i, 37) * 0.012;
        let cycle = (fy + elapsed * speed).fract();
        let y = screen.max.y - cycle * screen.height();
        let sway = (elapsed * 0.5 + i as f32 * 1.7).sin() * 18.0;
        let x = screen.min.x + fx * screen.width() + sway;
        let size = 0.8 + seeded(i, 51) * 1.9;
        let alpha = (cycle * std::f32::consts::PI).sin() * (0.05 + seeded(i, 67) * 0.07);
        p.circle_filled(Pos2::new(x, y), size, Color32::from_rgba_unmultiplied(255, 244, 226, (alpha * 255.0) as u8));
    }
}

