//! Ruppy AI — RForge's mascot, living behind the button where MCP used to
//! live in the top bar.
//!
//! Ruppy is brand art (a white chat bubble with periwinkle shading), so it is
//! painted untinted, exactly like the welcome wizard paints it — never run
//! through the icon pack's white-ink × theme-colour path.
//!
//! This release ships only the greeting: pressing the button opens a small
//! "coming soon" card. The full Ruppy behaviour lands in the next milestone.

use egui::{Color32, Painter, Pos2, Rect, Vec2};

/// The chat-bubble Ruppy (native aspect, 1016×847), tightly cropped.
const BUBBLE: &[u8] = include_bytes!("../assets/ruppy/ruppy_bubble.png");

/// `width / height` of the embedded asset (fixed at build time).
const BUBBLE_ASPECT: f32 = 1016.0 / 847.0;

fn texture(p: &Painter) -> egui::TextureHandle {
    let id = egui::Id::new("rforge-ruppy-bubble");
    if let Some(t) = p.ctx().data_mut(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t;
    }
    let decoded = image::load_from_memory(BUBBLE)
        .expect("embedded Ruppy bubble must be a valid PNG")
        .to_rgba8();
    let size = [decoded.width() as usize, decoded.height() as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, decoded.as_raw());
    let texture = p.ctx().load_texture("ruppy-bubble", image, egui::TextureOptions::LINEAR);
    p.ctx().data_mut(|d| d.insert_temp(id, texture.clone()));
    texture
}

/// Paints the bubble centred in `r`, fitting it without stretching.
pub fn paint(p: &Painter, r: Rect) {
    let tex = texture(p);
    // Fit the native aspect into r, like expanding `contain`.
    let [tw, th] = [tex.size_vec2().x, tex.size_vec2().y];
    let aspect = if th > 0.0 { tw / th } else { BUBBLE_ASPECT };
    let (w, h) = if r.width() / r.height() > aspect {
        (r.height() * aspect, r.height())
    } else {
        (r.width(), r.width() / aspect)
    };
    let fitted = Rect::from_center_size(r.center(), Vec2::new(w, h));
    p.image(
        tex.id(),
        fitted,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );
}

impl crate::app::Editor {
    /// The placeholder card the top-bar Ruppy button opens for this release.
    /// Anchored to the centre of the screen; closes from the ✕ or the button.
    pub fn ruppy_windows(&mut self, ctx: &egui::Context) {
        if !self.ruppy_open {
            return;
        }
        let pal = crate::studio_ui::theme::current();
        let mut open = self.ruppy_open;
        let mut got_it = false;
        let title = rustudio_core::i18n::t("Ruppy AI");
        egui::Window::new(title.as_ref())
            .id(egui::Id::new("ruppy.window"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 72.0))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .constrain_to(crate::ui_bounds::window_rect(ctx).shrink(8.0))
            .frame(
                egui::Frame::window(&ctx.global_style())
                    .fill(pal.chrome)
                    .stroke(egui::Stroke::new(1.0, pal.divider))
                    .corner_radius(10.0)
                    .inner_margin(egui::Margin::same(16)),
            )
            .show(ctx, |ui| {
                ui.set_width(248.0);
                ui.spacing_mut().item_spacing.y = 6.0;
                // The mascot, big enough to recognise, small enough to ignore.
                let (r, _) = ui.allocate_exact_size(Vec2::new(248.0, 96.0), egui::Sense::hover());
                let bubble = Rect::from_center_size(r.center(), Vec2::new(112.0, 84.0));
                paint(ui.painter(), bubble);
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new(rustudio_core::i18n::t("Coming soon"))
                            .strong()
                            .size(16.5)
                            .color(pal.text),
                    );
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new(rustudio_core::i18n::t(
                            "Ruppy, RForge's mascot, will live on this button — the full experience lands in the next release.",
                        ))
                        .size(12.0)
                        .color(pal.text_muted),
                    );
                    ui.add_space(8.0);
                    if ui
                        .add(egui::Button::new(egui::RichText::new(rustudio_core::i18n::t("Got it")).color(pal.text_on_accent))
                            .fill(pal.accent_hero)
                            .min_size(egui::vec2(96.0, 26.0)))
                        .clicked()
                    {
                        got_it = true;
                    }
                });
            });
        if got_it {
            open = false;
        }
        self.ruppy_open = open;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn embedded_bubble_decodes_at_a_sane_size() {
        let img = image::load_from_memory(super::BUBBLE).expect("embedded Ruppy bubble must decode");
        assert!(img.width() >= 256 && img.height() >= 256, "bubble asset too small");
        assert!((super::BUBBLE_ASPECT - img.width() as f32 / img.height() as f32).abs() < 0.01);
    }
}
