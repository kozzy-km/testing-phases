//! The twelve RForge icon-pack glyphs (`assets/icons/pack/*.png`).
//!
//! Masters live as white ink on black; here they are used exactly like the
//! brand marks: the alpha channel carries the luminance of the original
//! render (so the soft 3D shading survives) and every caller tints the glyph
//! to the active theme through `plush::paint`.
//!
//! The pack replaces the plushy vector glyphs for these slots:
//!
//! | Pack asset     | Plushy name(s)                    | Where it shows |
//! |----------------|-----------------------------------|----------------|
//! | undo.png       | `arrow-back-up`                   | Undo buttons |
//! | redo.png       | `arrow-forward-up`                | Redo buttons |
//! | code.png       | `file-code`                       | Script / code actions (panels tab, ribbon Script buttons, Script class icons, recent files) |
//! | terminal.png   | `terminal`, `terminal-2`          | Output panel, Command bar, Dev Log rail |
//! | cursor.png     | `pointer`                         | Select tool and pointer settings |
//! | click.png      | `click`, `hand-click`             | Interact toggle, Button classes, tap-to-click |
//! | move.png       | `arrows-move`                     | Move tool, Handles class, move gizmo |
//! | text-cursor.png| `forms`                           | TextBox class, Input button (I-beam) |
//! | selection.png  | `arrows-maximize`                 | Maximize/fit slots (frame-selection corners) |
//! | resize.png     | `resize`                          | Scale tool |
//! | search.png     | `search`                          | Find/search everywhere |
//! | zoom-in.png    | `zoom-in`                         | Zoom buttons (was the Tabler fill, EB56) |

use egui::{Color32, Painter, Rect};

const UNDO: &[u8] = include_bytes!("../assets/icons/pack/undo.png");
const REDO: &[u8] = include_bytes!("../assets/icons/pack/redo.png");
const CODE: &[u8] = include_bytes!("../assets/icons/pack/code.png");
const TERMINAL: &[u8] = include_bytes!("../assets/icons/pack/terminal.png");
const CURSOR: &[u8] = include_bytes!("../assets/icons/pack/cursor.png");
const CLICK: &[u8] = include_bytes!("../assets/icons/pack/click.png");
const MOVE: &[u8] = include_bytes!("../assets/icons/pack/move.png");
const TEXT_CURSOR: &[u8] = include_bytes!("../assets/icons/pack/text-cursor.png");
const SELECTION: &[u8] = include_bytes!("../assets/icons/pack/selection.png");
const RESIZE: &[u8] = include_bytes!("../assets/icons/pack/resize.png");
const SEARCH: &[u8] = include_bytes!("../assets/icons/pack/search.png");
const ZOOM_IN: &[u8] = include_bytes!("../assets/icons/pack/zoom-in.png");

/// `(plushy name, asset bytes, cache key)`. `terminal` and `terminal-2` are
/// the same glyph; `click` and `hand-click` likewise.
const MAP: &[(&str, &[u8], &str)] = &[
    ("arrow-back-up", UNDO, "undo"),
    ("arrow-forward-up", REDO, "redo"),
    ("file-code", CODE, "code"),
    ("terminal", TERMINAL, "terminal"),
    ("terminal-2", TERMINAL, "terminal"),
    ("pointer", CURSOR, "cursor"),
    ("click", CLICK, "click"),
    ("hand-click", CLICK, "click"),
    ("arrows-move", MOVE, "move"),
    ("forms", TEXT_CURSOR, "text-cursor"),
    ("arrows-maximize", SELECTION, "selection"),
    ("resize", RESIZE, "resize"),
    ("search", SEARCH, "search"),
    ("zoom-in", ZOOM_IN, "zoom-in"),
];

/// Whether `plush::paint` routes `name` to the pack instead of the vector
/// glyphs (used to keep `drawn()`/`has()` consistent with what is drawn).
pub fn handles(name: &str) -> bool {
    MAP.iter().any(|entry| entry.0 == name)
}

/// `name`s this pack takes over from the plushy set / Tabler fallback.
pub const NAMES: &[&str] = &[
    "arrow-back-up",
    "arrow-forward-up",
    "file-code",
    "terminal",
    "terminal-2",
    "pointer",
    "click",
    "hand-click",
    "arrows-move",
    "forms",
    "arrows-maximize",
    "resize",
    "search",
    "zoom-in",
];

fn texture(p: &Painter, key: &str, bytes: &[u8]) -> egui::TextureHandle {
    let id = egui::Id::new(("rforge-pack-icon", key));
    if let Some(t) = p.ctx().data_mut(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t;
    }
    let decoded = image::load_from_memory(bytes)
        .expect("embedded RForge icon pack asset must be a valid PNG")
        .to_rgba8();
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

/// Paints the pack glyph for `name` into `r` if one exists. `tint` multiplies
/// the white ink (like the brand marks, one asset reads on both themes).
/// Returns false when this pack has no glyph for `name`.
pub fn paint(p: &Painter, r: Rect, name: &str, tint: Color32) -> bool {
    let Some(&(_, bytes, key)) = MAP.iter().find(|entry| entry.0 == name) else {
        return false;
    };
    let tex = texture(p, key, bytes);
    p.image(
        tex.id(),
        r,
        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        tint,
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_assets_decode_and_are_white_with_alpha() {
        for &(name, bytes, _) in MAP {
            let img = image::load_from_memory(bytes)
                .unwrap_or_else(|e| panic!("icon pack asset {name} must decode: {e}"))
                .to_rgba8();
            let mut opaque = 0u32;
            let mut clear = 0u32;
            for [r, g, b, a] in img.pixels().map(|p| p.0) {
                if a == 0 {
                    clear += 1;
                } else if a > 200 {
                    opaque += 1;
                    assert_eq!(
                        [r, g, b],
                        [255, 255, 255],
                        "icon pack asset {name} must be neutral white ink (found {r},{g},{b})"
                    );
                }
            }
            assert!(opaque > 100, "{name}: not enough ink ({opaque} opaque px)");
            assert!(clear > 0, "{name}: expected a transparent surround");
        }
    }

    #[test]
    fn every_mapped_name_roundtrips_through_handlers() {
        for &name in NAMES {
            assert!(handles(name), "{name} must be claimed by the pack");
        }
    }
}
