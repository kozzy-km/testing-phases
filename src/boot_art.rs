//! Shared RForge launch identity and backdrop for the Android splash, the
//! first-launch download screen and onboarding. One painted surface makes the
//! three read as a continuous hand-off instead of unrelated blue/grey screens.
//! Pure painter arithmetic — no platform APIs, threads or widget-local state.

use egui::{Color32, Pos2, Rect, Stroke, Vec2};

/// Deep indigo ink: the top of the launch backdrop.
pub(crate) const INK_TOP: Color32 = Color32::from_rgb(0x1b, 0x19, 0x36);
/// Mid ink: cards and the launch canvas mass.
pub(crate) const INK_MID: Color32 = Color32::from_rgb(0x14, 0x13, 0x2c);
/// Deep ink: the bottom of the launch backdrop.
pub(crate) const INK_BOT: Color32 = Color32::from_rgb(0x0e, 0x0d, 0x21);
pub(crate) const CARD: Color32 = Color32::from_rgb(0x21, 0x1f, 0x3c);
pub(crate) const CARD_HI: Color32 = Color32::from_rgb(0x2a, 0x28, 0x48);
pub(crate) const LINE: Color32 = Color32::from_rgba_unmultiplied_const(0xb4, 0xb0, 0xe8, 0x26);
pub(crate) const TEXT: Color32 = Color32::from_rgb(0xf4, 0xf2, 0xfb);
pub(crate) const MUTED: Color32 = Color32::from_rgb(0xa9, 0xa6, 0xce);
pub(crate) const FAINT: Color32 = Color32::from_rgb(0x7a, 0x77, 0xa6);
/// Ruppy's periwinkle — the launch identity's interactive hue.
pub(crate) const ACCENT: Color32 = Color32::from_rgb(0xb9, 0xb5, 0xec);
pub(crate) const ACCENT_HI: Color32 = Color32::from_rgb(0xd9, 0xd6, 0xff);
pub(crate) const ACCENT_DEEP: Color32 = Color32::from_rgb(0x8f, 0x8b, 0xd8);
pub(crate) const ON_ACCENT: Color32 = Color32::from_rgb(0x1b, 0x1a, 0x36);

/// Launch chrome always uses the same dark indigo/periwinkle identity as
/// onboarding, regardless of which Studio theme a returning user selected.
/// Semantic success/warning/error colours still come from the active theme.
pub(crate) fn palette() -> crate::studio_ui::theme::ThemePalette {
    let mut p = crate::studio_ui::theme::current();
    p.is_light = false;
    p.canvas = INK_MID;
    p.bar = INK_BOT;
    p.chrome = INK_MID;
    p.panel = CARD;
    p.panel_alt = CARD_HI;
    p.card = CARD;
    p.card_hover = CARD_HI;
    p.input_bg = INK_BOT;
    p.pill_bg = CARD_HI;
    p.pill_hover = crate::motion::mix(CARD_HI, ACCENT_DEEP, 0.24);
    p.popup_bg = CARD;
    p.overlay_scrim = Color32::from_rgba_unmultiplied(0x05, 0x05, 0x12, 0xb0);
    p.border = Color32::from_rgba_unmultiplied(0xb4, 0xb0, 0xe8, 0x38);
    p.border_subtle = LINE;
    p.border_strong = Color32::from_rgba_unmultiplied(0xd9, 0xd6, 0xff, 0x70);
    p.divider = LINE;
    p.text = TEXT;
    p.text_muted = MUTED;
    p.text_dim = FAINT;
    p.text_on_accent = ON_ACCENT;
    p.accent = ACCENT;
    p.accent_hover = ACCENT_HI;
    p.accent_soft = Color32::from_rgba_unmultiplied(0xb9, 0xb5, 0xec, 0x24);
    p.accent_secondary = ACCENT_DEEP;
    p.accent_hero = ACCENT;
    p.info = ACCENT;
    p.selection = crate::motion::mix(INK_MID, ACCENT_DEEP, 0.34);
    p.selection_text = TEXT;
    p.tab_active = CARD_HI;
    p.tab_inactive = INK_MID;
    p.tab_hover = CARD_HI;
    p.hover = CARD_HI;
    p.scrollbar_bg = INK_MID;
    p.scrollbar_thumb = ACCENT_DEEP;
    p.checkbox_bg = INK_BOT;
    p.slider_track = crate::motion::mix(CARD, ACCENT_DEEP, 0.22);
    p.slider_fill = ACCENT;
    p
}

/// Deterministic hash of a particle index, 0..1.
pub(crate) fn seeded(i: u32, salt: u32) -> f32 {
    let mut x = i.wrapping_mul(2654435761).wrapping_add(salt.wrapping_mul(40503));
    x ^= x >> 16;
    x = x.wrapping_mul(2246822519);
    x ^= x >> 13;
    (x & 0xffffff) as f32 / 0xffffff as f32
}

/// The shared launch backdrop at full opacity.
pub(crate) fn paint_background(p: &egui::Painter, screen: Rect, elapsed: f32, anim: bool) {
    paint_background_faded(p, screen, elapsed, anim, 1.0);
}

/// Deep indigo sky with one breathing periwinkle corner and slow lavender dust.
/// `alpha` lets the startup splash cross-fade the *entire* surface, including
/// its glow and motes, without exposing a flat grey frame underneath.
pub(crate) fn paint_background_faded(
    p: &egui::Painter,
    screen: Rect,
    elapsed: f32,
    anim: bool,
    alpha: f32,
) {
    let alpha = alpha.clamp(0.0, 1.0);
    let fade = |c: Color32| crate::motion::fade(c, alpha);
    crate::motion::gradient(p, screen, fade(INK_TOP), fade(INK_BOT), false);
    let peak = if anim { 0.055 + 0.025 * (elapsed * 0.5).sin().abs() } else { 0.06 };
    crate::motion::radial_glow(
        p,
        Pos2::new(screen.min.x + screen.width() * 0.88, screen.min.y + screen.height() * 0.10),
        screen.width() * 0.42,
        ACCENT,
        peak * alpha,
    );
    // A whisper of top light: the same lit edge used by onboarding.
    p.line_segment(
        [screen.min + Vec2::new(0.0, 0.5), Pos2::new(screen.max.x, screen.min.y + 0.5)],
        Stroke::new(1.0, crate::motion::fade(ACCENT_HI, 0.10 * alpha)),
    );
    if !anim || alpha <= 0.001 {
        return;
    }
    // Sparse, slow motes. They share onboarding's lavender ink rather than the
    // old warm cream/blue workshop palette, and stop completely at rest.
    for i in 0..18u32 {
        let fx = seeded(i, 11);
        let fy = seeded(i, 23);
        let speed = 0.010 + seeded(i, 37) * 0.012;
        let cycle = (fy + elapsed * speed).fract();
        let y = screen.max.y - cycle * screen.height();
        let sway = (elapsed * 0.5 + i as f32 * 1.7).sin() * 18.0;
        let x = screen.min.x + fx * screen.width() + sway;
        let size = 0.8 + seeded(i, 51) * 1.7;
        let a = (cycle * std::f32::consts::PI).sin() * (0.035 + seeded(i, 67) * 0.055) * alpha;
        p.circle_filled(Pos2::new(x, y), size, crate::motion::fade(ACCENT_HI, a));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_identity_uses_onboarding_indigo_and_periwinkle() {
        let p = palette();
        assert!(!p.is_light);
        assert_eq!(p.canvas, INK_MID);
        assert_eq!(p.accent_hero, ACCENT);
        assert_eq!(p.slider_fill, ACCENT);
        assert!(p.accent_hero.r() > 160 && p.accent_hero.g() > 150, "launch accent regressed to saturated blue: {:?}", p.accent_hero);
        // WCAG relative luminance linearizes sRGB first; averaging the encoded
        // channels understates dark-indigo contrast substantially.
        let channel = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        let luminance = |c: Color32| 0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b());
        let contrast = (luminance(TEXT) + 0.05) / (luminance(INK_TOP) + 0.05);
        assert!(contrast >= 12.0, "launch text WCAG contrast {contrast}:1");
    }

    #[test]
    fn faded_backdrop_reaches_a_fully_transparent_handoff() {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 360.0));
        ctx.begin_pass(egui::RawInput { screen_rect: Some(screen), ..Default::default() });
        let layer = egui::LayerId::new(egui::Order::Background, egui::Id::new("test_launch_backdrop"));
        let painter = ctx.layer_painter(layer);
        paint_background_faded(&painter, screen, 1.0, true, 0.0);
        let output = ctx.end_pass();
        for shape in &output.shapes {
            match &shape.shape {
                egui::Shape::Mesh(mesh) => assert!(mesh.vertices.iter().all(|v| v.color.a() == 0)),
                egui::Shape::Circle(c) => assert_eq!(c.fill.a(), 0),
                egui::Shape::LineSegment { stroke, .. } => assert_eq!(stroke.color.a(), 0),
                other => panic!("unexpected launch backdrop shape: {other:?}"),
            }
        }
        output.drop_without_applying_deltas();
    }
}
