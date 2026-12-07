//! RForge brand marks, bundled primitive artwork, and Tabler class glyphs.
//!
//! Three marks, generated from `assets/brand/*.jpg` by `tools/brand/build_assets.py`:
//!
//! * **Isotype** (the crab) - the app icon, and the in-app mark.
//! * **Monogram** (RF) - the Start Page / main menu.
//! * **Wordmark** (RForge) - the boot screen and other wide hero slots.
//!
//! The in-app marks are white with alpha, so every caller tints them to the
//! active theme's text colour and the same asset reads correctly on both the
//! dark and light themes. The native window icon uses the opaque plate version
//! instead, because the OS wants a real square icon.

use egui::{Color32, Painter, Pos2, Rect, Sense, Vec2};

/// Opaque brand plate (crab on the Creator canvas), for the native window icon.
const LOGO_PNG: &[u8] = include_bytes!("../assets/icons/rforge-256.png");
/// Transparent white marks, tinted per theme at paint time.
const CRAB_PNG: &[u8] = include_bytes!("../assets/icons/rforge-crab.png");
const MONOGRAM_PNG: &[u8] = include_bytes!("../assets/icons/rforge-monogram.png");
const WORDMARK_PNG: &[u8] = include_bytes!("../assets/icons/rforge-wordmark.png");

/// Decodes one of the embedded marks once and caches its texture in egui temp
/// data. Textures are keyed by asset, so the three marks cost one upload each.
fn mark_texture(p: &Painter, key: &str, bytes: &[u8]) -> egui::TextureHandle {
    let id = egui::Id::new(("rforge-mark", key));
    if let Some(t) = p.ctx().data_mut(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t;
    }
    let decoded = image::load_from_memory(bytes)
        .expect("embedded RForge brand mark must be a valid PNG")
        .to_rgba8();
    // Cap the upload at 512 px on the long edge. The largest on-screen mark is
    // ~150 logical px, which is still oversampled at 3x DPI, and this keeps the
    // three marks under 1 MB of GPU memory each on a phone.
    let rgba = if decoded.width().max(decoded.height()) > 512 {
        let (w, h) = (decoded.width(), decoded.height());
        let k = 512.0 / w.max(h) as f32;
        image::imageops::resize(
            &decoded,
            ((w as f32 * k).round() as u32).max(1),
            ((h as f32 * k).round() as u32).max(1),
            image::imageops::FilterType::Lanczos3,
        )
    } else {
        decoded
    };
    let image = egui::ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    );
    let texture = p.ctx().load_texture(key, image, egui::TextureOptions::LINEAR);
    p.ctx().data_mut(|d| d.insert_temp(id, texture.clone()));
    texture
}

fn paint_mark(p: &Painter, r: Rect, key: &str, bytes: &[u8], tint: Color32) {
    let tex = mark_texture(p, key, bytes);
    p.image(
        tex.id(),
        r,
        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        tint,
    );
}

/// The two eye holes of the new isotype, measured from `rforge-crab.png`
/// (the eyes are transparent islands in the mark), in normalized texture
/// coordinates. Used to blink Ruppy: a lid painted in the ink colour slides
/// over each hole, which reads as closing the eye.
const EYE_RECTS: [(f32, f32, f32, f32); 2] = [
    (0.3867, 0.5156, 0.4629, 0.6211),
    (0.5352, 0.5156, 0.6133, 0.6211),
];

/// The isotype with a blink. `blink` runs 0 (eyes open) to 1 (fully closed);
/// the caller drives the timing. The lids are painted in the same ink colour
/// the mark is tinted to, so on full close the eyes vanish into the face and
/// only the lid's soft edge draws. The mark's ink is otherwise identical to
/// [`paint_logo_tinted`].
pub fn paint_logo_blink(p: &Painter, r: Rect, tint: Color32, blink: f32) {
    paint_logo_tinted(p, r, tint);
    let blink = blink.clamp(0.0, 1.0);
    if blink <= 0.01 {
        return;
    }
    for (x0, y0, x1, y1) in EYE_RECTS {
        let ex = r.min.x + x0 * r.width();
        let ey = r.min.y + y0 * r.height();
        let ew = (x1 - x0) * r.width();
        let eh = (y1 - y0) * r.height();
        // The lid starts above the hole (it must overlap the ink surrounding
        // the eye, which is the same colour, so nothing dark peeks through)
        // and slides down to a full cover.
        let grow = ew * 0.28;
        let lid_w = ew + grow * 2.0;
        let lid_full_h = eh + grow * 2.0;
        let lid_h = lid_full_h * blink;
        let lid = Rect::from_min_size(
            Pos2::new(ex - grow, ey - grow),
            Vec2::new(lid_w, lid_h),
        );
        let radius = egui::CornerRadius::same((ew * 0.30) as u8);
        p.rect_filled(lid, radius, tint);
        // A soft "lash" edge on the lid's bottom rim once it is well on the
        // way down, so the close reads as a lid and not a rect wipe.
        if blink > 0.55 {
            let rim = Rect::from_min_size(
                Pos2::new(lid.min.x + lid.width() * 0.08, lid.max.y - lid.height().min(2.2)),
                Vec2::new(lid.width() * 0.84, 2.2),
            );
            p.rect_filled(
                rim,
                egui::CornerRadius::same(1),
                crate::motion::fade(Color32::BLACK, 0.35 * (blink - 0.55) / 0.45),
            );
        }
    }
}

/// The crab isotype, tinted to the theme's text colour.
pub fn paint_logo_tinted(p: &Painter, r: Rect, tint: Color32) {
    paint_mark(p, r, "rforge-crab", CRAB_PNG, tint);
}

/// The crab isotype in the active theme's text colour.
pub fn paint_logo(p: &Painter, r: Rect) {
    paint_logo_tinted(p, r, crate::studio_ui::theme::current().text);
}

pub fn logo(ui: &mut egui::Ui, size: f32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_logo(ui.painter(), r);
}

/// The RF monogram, for the Start Page and other main-menu slots.
pub fn paint_monogram(p: &Painter, r: Rect, tint: Color32) {
    paint_mark(p, r, "rforge-monogram", MONOGRAM_PNG, tint);
}

pub fn monogram(ui: &mut egui::Ui, size: f32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let tint = crate::studio_ui::theme::current().text;
    paint_monogram(ui.painter(), r, tint);
}

/// Aspect ratio (width / height) of the wordmark, so callers can size a slot
/// without guessing and without letterboxing it.
pub const WORDMARK_ASPECT: f32 = 925.0 / 256.0;

/// The rect the wordmark actually occupies inside `r` (centred, aspect kept).
/// Exposed so the startup splash can map its outline coordinates onto exactly
/// the same box the texture is painted into.
pub fn wordmark_fit(r: Rect) -> Rect {
    let mut w = r.width();
    let mut h = w / WORDMARK_ASPECT;
    if h > r.height() {
        h = r.height();
        w = h * WORDMARK_ASPECT;
    }
    Rect::from_center_size(r.center(), Vec2::new(w, h))
}

/// The RForge wordmark, fitted into `r` (centred, aspect preserved).
pub fn paint_wordmark(p: &Painter, r: Rect, tint: Color32) {
    paint_mark(p, wordmark_fit(r), "rforge-wordmark", WORDMARK_PNG, tint);
}

/// Allocates a wordmark slot `height` tall and as wide as the art needs.
pub fn wordmark(ui: &mut egui::Ui, height: f32) {
    let (r, _) = ui.allocate_exact_size(
        Vec2::new(height * WORDMARK_ASPECT, height),
        Sense::hover(),
    );
    let tint = crate::studio_ui::theme::current().text;
    paint_wordmark(ui.painter(), r, tint);
}

/// RGBA pixels of the opaque app icon, for the native window icon.
pub fn logo_rgba(size: u32) -> Vec<u8> {
    let image = image::load_from_memory(LOGO_PNG)
        .expect("embedded RForge app icon must be a valid PNG")
        .to_rgba8();
    image::imageops::resize(&image, size, size, image::imageops::FilterType::Lanczos3).into_raw()
}

/// Small icon for a class in the Explorer and dialogs: its own Tabler glyph
/// in its family's colour (src/class_icons.rs).
pub fn paint_class_icon(p: &Painter, r: Rect, class: &str) {
    if paint_part_icon(p, r, class, None) { return; }
    let (name, color) = crate::class_icons::icon_for(class);
    rustudio_engine::ti::paint(p, r.expand(1.0), name, color);
}

pub fn class_icon(ui: &mut egui::Ui, class: &str, size: f32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_class_icon(ui.painter(), r, class);
}

/// Shape-dependent Part artwork, also used for dedicated primitive classes.
pub fn paint_part_icon(p: &Painter, r: Rect, class: &str, shape: Option<u32>) -> bool {
    let Some((name, bytes)) = part_artwork(class, shape) else { return false; };
    let id = egui::Id::new(("primitive-icon", name));
    let texture = p.ctx().data_mut(|data| data.get_temp::<egui::TextureHandle>(id))
        .unwrap_or_else(|| {
            let rgba = image::load_from_memory(bytes).expect("embedded primitive icon").to_rgba8();
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
            let texture = p.ctx().load_texture(name, image, egui::TextureOptions::LINEAR);
            p.ctx().data_mut(|data| data.insert_temp(id, texture.clone()));
            texture
        });
    p.image(texture.id(), r, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
    true
}

fn part_artwork(class: &str, shape: Option<u32>) -> Option<(&'static str, &'static [u8])> {
    Some(match (class, shape) {
        ("WedgePart", _) | ("Part", Some(3)) => ("Wedge", include_bytes!("../assets/icons/parts/WedgePart.png")),
        ("CornerWedgePart", _) | ("Part", Some(4)) => ("CornerWedge", include_bytes!("../assets/icons/parts/CornerWedgePart.png")),
        ("TrussPart", _) => ("Truss", include_bytes!("../assets/icons/parts/TrussPart.png")),
        ("Part", Some(0)) => ("Sphere", include_bytes!("../assets/icons/parts/Sphere.png")),
        ("Part", Some(2)) => ("Cylinder", include_bytes!("../assets/icons/parts/Cylinder.png")),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(bytes: &[u8]) -> image::RgbaImage {
        image::load_from_memory(bytes)
            .expect("embedded RForge brand art must decode as a valid PNG")
            .to_rgba8()
    }

    #[test]
    fn marks_are_white_with_alpha_so_they_can_be_tinted() {
        // The in-app marks are tinted per theme, which only works if the ink is
        // white and the background is transparent. A mark that ships with baked
        // in colour would be invisible on one of the two themes.
        for (name, bytes) in [
            ("crab", CRAB_PNG),
            ("monogram", MONOGRAM_PNG),
            ("wordmark", WORDMARK_PNG),
        ] {
            let img = decode(bytes);
            let mut opaque = 0u32;
            let mut clear = 0u32;
            for px in img.pixels() {
                let [r, g, b, a] = px.0;
                if a == 0 {
                    clear += 1;
                } else if a > 200 {
                    opaque += 1;
                    // Neutral and bright: the ink must carry no hue of its own,
                    // or the tint would come out wrong. A few edge pixels are
                    // slightly grey from the JPEG source, so this checks
                    // neutrality rather than exact white.
                    let spread = r.max(g).max(b) - r.min(g).min(b);
                    assert!(spread <= 8, "{name} ink carries a hue: {r},{g},{b}");
                    assert!(r.min(g).min(b) > 200, "{name} ink is too dark: {r},{g},{b}");
                }
            }
            assert!(clear > 0, "{name} must have a transparent background");
            assert!(opaque > 0, "{name} must have solid ink");
        }
    }

    #[test]
    fn app_icon_is_opaque_on_its_plate() {
        // The OS icon cannot be tinted, so it must be a real opaque square.
        let img = decode(LOGO_PNG);
        assert_eq!(img.dimensions(), (256, 256));
        assert!(
            img.pixels().all(|p| p.0[3] == 255),
            "the app icon must have no transparent pixels"
        );
    }

    #[test]
    fn wordmark_aspect_matches_the_art() {
        // Callers size their slot from WORDMARK_ASPECT; if it drifts from the
        // real image the wordmark gets letterboxed or stretched.
        let img = decode(WORDMARK_PNG);
        let real = img.width() as f32 / img.height() as f32;
        assert!(
            (real - WORDMARK_ASPECT).abs() < 0.02,
            "declared {WORDMARK_ASPECT}, actual {real}"
        );
    }

    #[test]
    fn logo_rgba_resizes_to_the_requested_square() {
        for size in [16u32, 64, 128] {
            let raw = logo_rgba(size);
            assert_eq!(raw.len(), (size * size * 4) as usize);
        }
    }
}
