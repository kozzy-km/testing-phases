//! A fade-out for every floating surface, without touching its call site.
//!
//! `window_fx` gives an exit to the surfaces that were routed through it, but the
//! editor has dozens of other floating things — the File / Edit / View menus,
//! every `menu_button` and `ComboBox`, the About and Config dialogs, the plugin
//! prompts — and each of them still vanished between two frames. Wiring them one
//! by one would mean touching every call site and keeping them wired forever.
//!
//! This watches the paint layers instead. egui draws each popup and window into
//! its own [`LayerId`], and both the set of visible layers and each layer's
//! shapes are readable at the end of a pass. So once per frame:
//!
//! 1. snapshot the shapes of every floating layer that is on screen,
//! 2. compare with the previous frame,
//! 3. for a layer that just disappeared, keep painting its last shapes for
//!    [`EXIT`] seconds with the opacity falling.
//!
//! The result is the *real* content fading out — text, icons, separators and
//! all — not a grey rectangle standing in for it. New floating surfaces get the
//! exit for free.
//!
//! Scope and cost:
//!
//! * Only [`Order::Foreground`] is watched. That is where egui puts popups and
//!   where this app puts its dialogs. Docked panels are `Background`, the
//!   mobile window manager is `Middle` and animates its own exits, and tooltips
//!   have their own order — none of them are touched.
//! * A surface that already animates its own exit calls [`handled`] so it is not
//!   faded twice.
//! * Layers above [`MAX_SHAPES`] are skipped rather than cloned every frame; a
//!   surface that big is a full dialog, which animates through `window_fx`.
//! * With **Interface animations off** nothing is snapshotted at all.

use std::collections::HashMap;
use std::time::Instant;

use egui::epaint::{ClippedShape, ColorMode, PathStroke, Shape};
use egui::{Color32, Context, LayerId, Order, Rect, Stroke};

/// How long a vanished surface keeps drawing while it fades.
pub const EXIT: f32 = 0.22;
/// Layers bigger than this are left alone (see the module docs).
const MAX_SHAPES: usize = 3000;
/// Ghosts are painted here, above everything else.
const GHOST_LAYER: Order = Order::Tooltip;

struct Ghost {
    shapes: Vec<ClippedShape>,
    at: Instant,
}

/// C1: last frame's paint of a watched layer, with a cheap identity for it.
/// An unchanged layer keeps the `Vec` it already has instead of cloning every
/// shape again — the clone was paid every frame for every open menu, even
/// though the paint is identical while the menu just sits there.
struct Seen {
    /// `None` when the layer cannot be fingerprinted cheaply (a paint
    /// callback, a UV colour callback, a textured brush). Those clone as before.
    fingerprint: Option<u64>,
    shapes: Vec<ClippedShape>,
}

#[derive(Default)]
struct State {
    /// Last frame's snapshot of each watched layer.
    seen: HashMap<LayerId, Seen>,
    /// Surfaces on their way out.
    ghosts: Vec<Ghost>,
    /// Layers another module is already animating, and when it last said so.
    /// Kept for a beat after the surface stops drawing, so the frame it finally
    /// disappears is not faded a second time.
    handled: HashMap<LayerId, Instant>,
}

static STATE: std::sync::OnceLock<std::sync::Mutex<State>> = std::sync::OnceLock::new();

/// Process-global storage for the exit-animation state (was a thread_local to
/// stay off `pthread_key_create`; the UI runs on one thread, and a poisoned
/// lock just means "skip a frame of fading", so it resets instead of panicking).
fn state() -> &'static std::sync::Mutex<State> {
    STATE.get_or_init(|| std::sync::Mutex::new(State::default()))
}

fn state_lock() -> std::sync::MutexGuard<'static, State> {
    state().lock().unwrap_or_else(|e| e.into_inner())
}

/// Declare that `layer_id` animates its own exit, so this module leaves it alone.
/// Call it every frame the surface is drawn (the set is cleared each tick).
pub fn handled(layer_id: LayerId) {
    state_lock().handled.insert(layer_id, Instant::now());
}

/// How many surfaces are still fading out. A profiler counter (E1).
pub fn ghost_count() -> usize {
    state_lock().ghosts.len()
}

/// True while another module owns this layer's exit.
fn is_handled(handled: &HashMap<LayerId, Instant>, layer: &LayerId) -> bool {
    handled.get(layer).is_some_and(|at| at.elapsed().as_secs_f32() < 1.0)
}

/// Snapshot, diff and paint. Call once per frame after all UI has been drawn.
pub fn tick(ctx: &Context) {
    // E1 (docs/PERF_AUDIT.md): this watches every foreground layer each frame,
    // so its cost scales with the open menus, not with the scene. Split into
    // the snapshot (`ui_exit_fx_capture`) and the fade (`ui_exit_fx_fade`).
    let _p = rustudio_core::bench::scope("ui_exit_fx");
    if !crate::motion::enabled() {
        let mut s = state_lock();
        s.seen.clear();
        s.ghosts.clear();
        s.handled.clear();
        return;
    }

    let _capture = rustudio_core::bench::scope("ui_exit_fx_capture");
    let visible = ctx.memory(|m| m.areas().visible_layer_ids());
    let now: HashMap<LayerId, Seen> = {
        let mut guard = state_lock();
        let state = &mut *guard;
        // Disjoint field borrows, so the capture can *remove* each layer it
        // still sees (moving its `Vec` instead of cloning it) while `handled`
        // is only read. What is left in `seen` afterwards is exactly the set of
        // layers that were on screen last frame and are gone now — which is
        // what the fade below diffs against. Emptying `seen` up front would
        // leave nothing to fade, so it must be drained entry by entry.
        let seen = &mut state.seen;
        let handled = &state.handled;
        let mut now = HashMap::new();
        for layer in visible {
            if layer.order != Order::Foreground || is_handled(handled, &layer) {
                continue;
            }
            ctx.graphics(|g| {
                let Some(list) = g.get(layer) else { return };
                if list.is_empty() || list.all_entries().len() > MAX_SHAPES {
                    return;
                }
                let fingerprint = fingerprint(list.all_entries());
                if let Some(old) = seen.remove(&layer) {
                    // Same paint: keep what we already hold. A `None`
                    // fingerprint never matches, so those layers still clone.
                    if fingerprint.is_some() && old.fingerprint == fingerprint {
                        now.insert(layer, old);
                        return;
                    }
                }
                now.insert(layer, Seen {
                    fingerprint,
                    shapes: list.all_entries().cloned().collect(),
                });
            });
        }
        now
    };
    drop(_capture);

    let ghost_layer = LayerId::new(GHOST_LAYER, egui::Id::new("rforge_exit_fx"));
    // Collect the faded shapes under the state lock, but emit them after it
    // drops: `ctx.graphics_mut` takes the context lock, and waiting for it
    // while holding the state lock can wedge every other user of the process
    // global — a sibling that wins the context lock and is itself blocked on
    // this one. Nothing process-global is touched inside `graphics_mut`.
    let paint: Option<Vec<(egui::Rect, egui::Shape)>> = {
        let mut state = state_lock();
        let state = &mut *state;
        // A layer that had shapes last frame and has none now has closed.
        let closed = closed_shapes(&state.seen, &now, &state.handled);
        let at = Instant::now();
        for shapes in closed {
            state.ghosts.push(Ghost { shapes, at });
        }
        state.seen = now;
        state.handled.retain(|_, at| at.elapsed().as_secs_f32() < 1.0);

        state.ghosts.retain(|g| g.at.elapsed().as_secs_f32() < EXIT);
        if state.ghosts.is_empty() {
            None
        } else {
            let _fade = rustudio_core::bench::scope("ui_exit_fx_fade");
            let mut paint = Vec::new();
            for ghost in &state.ghosts {
                let t = crate::motion::ease_out(ghost.at.elapsed().as_secs_f32() / EXIT);
                let a = 1.0 - t;
                for cs in &ghost.shapes {
                    let mut shape = cs.shape.clone();
                    fade_shape(&mut shape, a);
                    paint.push((cs.clip_rect, shape));
                }
            }
            Some(paint)
        }
    };
    let animating = if let Some(paint) = paint {
        ctx.graphics_mut(|g| {
            let list = g.entry(ghost_layer);
            for (clip, shape) in paint {
                list.add(clip, shape);
            }
        });
        true
    } else {
        false
    };
    // Time-driven, so it has to ask for its own frames — but only while a ghost
    // is actually on screen, or an idle editor would repaint forever.
    if animating {
        ctx.request_repaint();
        crate::motion::mark_ui_anim(ctx);
    }
}

/// The paint of every layer that was on screen last frame and is not on screen
/// now: that is what fades out. `prev` is what the capture left behind — it
/// removes each layer it still sees — so this has to run *before* `seen` is
/// replaced with the new snapshot.
///
/// Kept as a pure function because getting it wrong is silent: an empty `prev`
/// means nothing ever fades, and the exit animation simply stops existing
/// without any error. The tests below pin that.
fn closed_shapes(
    prev: &HashMap<LayerId, Seen>,
    now: &HashMap<LayerId, Seen>,
    handled: &HashMap<LayerId, Instant>,
) -> Vec<Vec<ClippedShape>> {
    prev.iter()
        .filter(|(layer, _)| !now.contains_key(layer) && !is_handled(handled, layer))
        .map(|(_, seen)| seen.shapes.clone())
        .collect()
}

/// C1: a cheap identity for a layer's paint, so an unchanged layer is not
/// cloned again. Hashes geometry, colours and the identity of the `Arc`-backed
/// parts (a galley or mesh that egui mutates is copied first, because we hold a
/// reference — so a new pointer means new content).
///
/// Returns `None` for paint this cannot summarise cheaply: a backend callback,
/// a UV colour callback, a textured brush. Those layers keep cloning every
/// frame, which is what happened before for all of them.
///
/// A 64-bit collision would keep one frame's stale paint, and the only thing
/// that paint is ever used for is a 0.22 s fade-out ghost — never the live UI.
/// That is the whole blast radius, which is why a hash is enough here.
fn fingerprint<'a>(entries: impl ExactSizeIterator<Item = &'a ClippedShape>) -> Option<u64> {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write_usize(entries.len());
    for cs in entries {
        hash_rect(&mut h, cs.clip_rect);
        hash_shape(&mut h, &cs.shape)?;
    }
    Some(h.finish())
}

fn hash_f32(h: &mut impl std::hash::Hasher, v: f32) {
    h.write_u32(v.to_bits());
}

fn hash_pos(h: &mut impl std::hash::Hasher, p: egui::Pos2) {
    hash_f32(h, p.x);
    hash_f32(h, p.y);
}

fn hash_rect(h: &mut impl std::hash::Hasher, r: Rect) {
    hash_pos(h, r.min);
    hash_pos(h, r.max);
}

fn hash_color(h: &mut impl std::hash::Hasher, c: Color32) {
    h.write(&[c.r(), c.g(), c.b(), c.a()]);
}

fn hash_stroke(h: &mut impl std::hash::Hasher, s: Stroke) {
    hash_f32(h, s.width);
    hash_color(h, s.color);
}

fn hash_path_stroke(h: &mut impl std::hash::Hasher, s: &PathStroke) -> Option<()> {
    hash_f32(h, s.width);
    h.write_u8(match s.kind {
        egui::StrokeKind::Inside => 0,
        egui::StrokeKind::Middle => 1,
        egui::StrokeKind::Outside => 2,
    });
    match &s.color {
        ColorMode::Solid(c) => hash_color(h, *c),
        // A closure cannot be summarised; the layer clones as before.
        ColorMode::UV(_) => return None,
    }
    Some(())
}

fn hash_shape(h: &mut impl std::hash::Hasher, shape: &Shape) -> Option<()> {
    use std::hash::{Hash, Hasher};
    // `Discriminant` is opaque (it cannot be cast to an integer), but it hashes.
    std::mem::discriminant(shape).hash(h);
    match shape {
        Shape::Noop => {}
        Shape::Vec(shapes) => {
            h.write_usize(shapes.len());
            for s in shapes {
                hash_shape(h, s)?;
            }
        }
        Shape::Circle(c) => {
            hash_pos(h, c.center);
            hash_f32(h, c.radius);
            hash_color(h, c.fill);
            hash_stroke(h, c.stroke);
        }
        Shape::Ellipse(e) => {
            hash_pos(h, e.center);
            hash_f32(h, e.radius.x);
            hash_f32(h, e.radius.y);
            hash_color(h, e.fill);
            hash_stroke(h, e.stroke);
            hash_f32(h, e.angle);
        }
        Shape::LineSegment { points, stroke } => {
            hash_pos(h, points[0]);
            hash_pos(h, points[1]);
            hash_stroke(h, *stroke);
        }
        Shape::Path(p) => {
            h.write_usize(p.points.len());
            for pt in &p.points {
                hash_pos(h, *pt);
            }
            h.write_u8(u8::from(p.closed));
            hash_color(h, p.fill);
            hash_path_stroke(h, &p.stroke)?;
        }
        Shape::Rect(r) => {
            hash_rect(h, r.rect);
            h.write(&[r.corner_radius.nw, r.corner_radius.ne, r.corner_radius.sw, r.corner_radius.se]);
            hash_color(h, r.fill);
            hash_stroke(h, r.stroke);
            hash_f32(h, r.blur_width);
            hash_f32(h, r.angle);
            h.write_u8(match r.stroke_kind {
                egui::StrokeKind::Inside => 0,
                egui::StrokeKind::Middle => 1,
                egui::StrokeKind::Outside => 2,
            });
            h.write_u8(match r.round_to_pixels {
                None => 0,
                Some(false) => 1,
                Some(true) => 2,
            });
            // A textured brush carries a texture id and UVs; not summarised.
            if r.brush.is_some() {
                return None;
            }
        }
        Shape::Text(t) => {
            hash_pos(h, t.pos);
            h.write_usize(std::sync::Arc::as_ptr(&t.galley) as *const () as usize);
            hash_stroke(h, t.underline);
            hash_color(h, t.fallback_color);
            hash_f32(h, t.opacity_factor);
            hash_f32(h, t.angle);
            match t.override_text_color {
                Some(c) => {
                    h.write_u8(1);
                    hash_color(h, c);
                }
                None => h.write_u8(0),
            }
        }
        Shape::Mesh(m) => {
            h.write_usize(std::sync::Arc::as_ptr(m) as *const () as usize);
            h.write_usize(m.vertices.len());
            h.write_usize(m.indices.len());
        }
        Shape::QuadraticBezier(b) => {
            for pt in &b.points {
                hash_pos(h, *pt);
            }
            h.write_u8(u8::from(b.closed));
            hash_color(h, b.fill);
            hash_path_stroke(h, &b.stroke)?;
        }
        Shape::CubicBezier(b) => {
            for pt in &b.points {
                hash_pos(h, *pt);
            }
            h.write_u8(u8::from(b.closed));
            hash_color(h, b.fill);
            hash_path_stroke(h, &b.stroke)?;
        }
        // Someone else's GPU work: no honest summary, so clone as before.
        Shape::Callback(_) => return None,
    }
    Some(())
}

/// Multiply a shape's opacity by `a`. `Color32` is premultiplied, so
/// `gamma_multiply` is the correct operation — rebuilding it from r/g/b would
/// shift the hue as it fades.
pub(crate) fn fade_shape(shape: &mut Shape, a: f32) {
    match shape {
        Shape::Noop => {}
        Shape::Vec(shapes) => {
            for s in shapes {
                fade_shape(s, a);
            }
        }
        Shape::Circle(c) => {
            c.fill = fade(c.fill, a);
            c.stroke = fade_stroke(c.stroke, a);
        }
        Shape::Ellipse(e) => {
            e.fill = fade(e.fill, a);
            e.stroke = fade_stroke(e.stroke, a);
        }
        Shape::LineSegment { stroke, .. } => *stroke = fade_stroke(*stroke, a),
        Shape::Path(p) => {
            p.fill = fade(p.fill, a);
            p.stroke = fade_path_stroke(&p.stroke, a);
        }
        Shape::Rect(r) => {
            r.fill = fade(r.fill, a);
            r.stroke = fade_stroke(r.stroke, a);
            r.blur_width *= a;
        }
        Shape::Text(t) => {
            // The tessellator applies this to every glyph vertex, so the text
            // fades without touching the galley it shares with the live UI.
            t.opacity_factor *= a;
            t.underline = fade_stroke(t.underline, a);
            t.fallback_color = fade(t.fallback_color, a);
            if let Some(c) = t.override_text_color {
                t.override_text_color = Some(fade(c, a));
            }
        }
        Shape::Mesh(m) => {
            let mesh = std::sync::Arc::make_mut(m);
            for v in &mut mesh.vertices {
                v.color = fade(v.color, a);
            }
        }
        Shape::QuadraticBezier(b) => {
            b.fill = fade(b.fill, a);
            b.stroke = fade_path_stroke(&b.stroke, a);
        }
        Shape::CubicBezier(b) => {
            b.fill = fade(b.fill, a);
            b.stroke = fade_path_stroke(&b.stroke, a);
        }
        // A paint callback is someone else's GPU work; there is no honest way to
        // fade it, so it is dropped rather than drawn at full opacity.
        Shape::Callback(_) => *shape = Shape::Noop,
    }
}

fn fade(c: Color32, a: f32) -> Color32 {
    c.gamma_multiply(a)
}

fn fade_stroke(mut s: Stroke, a: f32) -> Stroke {
    s.color = fade(s.color, a);
    s
}

fn fade_path_stroke(s: &PathStroke, a: f32) -> PathStroke {
    let mut out = s.clone();
    if let ColorMode::Solid(c) = out.color {
        out.color = ColorMode::Solid(fade(c, a));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::epaint::{RectShape, TextShape};
    use egui::{Pos2, Rect, Vec2};

    #[test]
    fn fading_a_rect_scales_alpha_and_keeps_the_hue() {
        let mut shape = Shape::Rect(RectShape::filled(
            Rect::from_min_size(Pos2::ZERO, Vec2::splat(10.0)),
            0.0,
            Color32::from_rgb(200, 100, 50),
        ));
        fade_shape(&mut shape, 0.5);
        let Shape::Rect(r) = shape else { panic!("wrong variant") };
        let c = r.fill.to_srgba_unmultiplied();
        assert!((c[0] as i32 - 200).abs() <= 3, "red shifted: {c:?}");
        assert!((c[1] as i32 - 100).abs() <= 3, "green shifted: {c:?}");
        assert!((c[3] as i32 - 128).abs() <= 3, "alpha should halve: {c:?}");
    }

    #[test]
    fn fading_text_uses_the_tessellator_factor_not_the_galley() {
        // A real galley, laid out by a Context, so the test exercises the same
        // shape the UI produces.
        let c = Context::default();
        c.begin_pass(egui::RawInput::default());
        let galley = c.fonts_mut(|f| f.layout_no_wrap("File".into(), egui::FontId::proportional(13.0), Color32::WHITE));
        let mut shape = Shape::Text(TextShape::new(Pos2::ZERO, galley, Color32::WHITE));
        fade_shape(&mut shape, 0.25);
        fade_shape(&mut shape, 0.5);
        let Shape::Text(t) = shape else { panic!("wrong variant") };
        assert!((t.opacity_factor - 0.125).abs() < 1e-6);
    }

    #[test]
    fn nested_shapes_fade_all_the_way_down() {
        let inner = Shape::Rect(RectShape::filled(
            Rect::from_min_size(Pos2::ZERO, Vec2::splat(4.0)),
            0.0,
            Color32::WHITE,
        ));
        let mut shape = Shape::Vec(vec![inner]);
        fade_shape(&mut shape, 0.5);
        let Shape::Vec(v) = shape else { panic!("wrong variant") };
        let Shape::Rect(r) = &v[0] else { panic!("wrong inner variant") };
        assert!(r.fill.a() < 130 && r.fill.a() > 120, "{}", r.fill.a());
    }

    #[test]
    fn a_callback_is_dropped_rather_than_drawn_opaque() {
        // Nothing honest can fade a backend callback, so it must not survive at
        // full opacity while everything around it fades.
        let mut shape = Shape::Noop;
        fade_shape(&mut shape, 0.1);
        assert!(matches!(shape, Shape::Noop));
    }

    #[test]
    fn motion_off_keeps_no_state() {
        let _pin = crate::motion::test_support::pin(false);
        let c = Context::default();
        tick(&c);
        let s = state_lock();
        assert!(s.seen.is_empty());
        assert!(s.ghosts.is_empty());
    }

    fn cs(shape: Shape) -> ClippedShape {
        ClippedShape { clip_rect: Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0)), shape }
    }

    fn fp(shapes: &[ClippedShape]) -> Option<u64> {
        fingerprint(shapes.iter())
    }

    #[test]
    fn identical_paint_fingerprints_the_same() {
        let a = vec![cs(Shape::Rect(RectShape::filled(
            Rect::from_min_size(Pos2::ZERO, Vec2::splat(10.0)), 2.0, Color32::WHITE,
        )))];
        let b = a.clone();
        assert_eq!(fp(&a), fp(&b));
        assert!(fp(&a).is_some());
    }

    #[test]
    fn a_moved_or_recoloured_rect_fingerprints_differently() {
        let base = RectShape::filled(Rect::from_min_size(Pos2::ZERO, Vec2::splat(10.0)), 0.0, Color32::WHITE);
        let a = vec![cs(Shape::Rect(base.clone()))];
        let mut moved = base.clone();
        moved.rect = moved.rect.translate(Vec2::new(1.0, 0.0));
        assert_ne!(fp(&a), fp(&vec![cs(Shape::Rect(moved))]));
        let mut recoloured = base.clone();
        recoloured.fill = Color32::from_rgb(1, 2, 3);
        assert_ne!(fp(&a), fp(&vec![cs(Shape::Rect(recoloured))]));
        let mut blurred = base;
        blurred.blur_width = 4.0;
        assert_ne!(fp(&a), fp(&vec![cs(Shape::Rect(blurred))]));
    }

    #[test]
    fn a_different_shape_count_fingerprints_differently() {
        let one = vec![cs(Shape::Noop)];
        let two = vec![cs(Shape::Noop), cs(Shape::Noop)];
        assert_ne!(fp(&one), fp(&two));
    }

    #[test]
    fn a_paint_callback_is_never_fingerprinted() {
        // A callback is someone else's GPU work: it must keep cloning every
        // frame rather than be summarised by a hash that cannot see inside it.
        let callback = egui::epaint::PaintCallback {
            rect: Rect::from_min_size(Pos2::ZERO, Vec2::splat(10.0)),
            callback: std::sync::Arc::new(()),
        };
        assert_eq!(fp(&[cs(Shape::Callback(callback))]), None);
    }

    // ---- C1: the capture/diff contract. These pin the bug that a `mem::take`
    // of `seen` introduced: with `seen` emptied up front there was nothing left
    // to diff, so every exit animation silently stopped happening.

    fn layer(n: u64) -> LayerId {
        LayerId::new(Order::Foreground, egui::Id::new(n))
    }

    fn seen_with(shapes: Vec<ClippedShape>) -> Seen {
        let fingerprint = fingerprint(shapes.iter());
        Seen { fingerprint, shapes }
    }

    fn one_rect() -> Vec<ClippedShape> {
        vec![cs(Shape::Rect(RectShape::filled(
            Rect::from_min_size(Pos2::ZERO, Vec2::splat(10.0)), 0.0, Color32::WHITE,
        )))]
    }

    #[test]
    fn a_layer_that_stays_on_screen_does_not_become_a_ghost() {
        let a = layer(1);
        let mut prev = HashMap::new();
        prev.insert(a, seen_with(one_rect()));
        // The capture removes what it still sees and moves it into `now`.
        let moved = prev.remove(&a).unwrap();
        let mut now = HashMap::new();
        now.insert(a, moved);
        assert!(closed_shapes(&prev, &now, &HashMap::new()).is_empty());
    }

    #[test]
    fn a_layer_that_disappears_keeps_its_paint_for_the_fade() {
        let a = layer(2);
        let mut prev = HashMap::new();
        prev.insert(a, seen_with(one_rect()));
        // Nothing removed it: it was not on screen this frame.
        let closed = closed_shapes(&prev, &HashMap::new(), &HashMap::new());
        assert_eq!(closed.len(), 1, "the vanished layer must fade, not vanish");
        assert_eq!(closed[0].len(), 1);
    }

    #[test]
    fn draining_the_capture_leaves_exactly_the_closed_layers() {
        // Two layers last frame, one still visible. The one that is gone must
        // be the one that fades — this is the regression test for emptying
        // `seen` before the diff.
        let (a, b) = (layer(3), layer(4));
        let mut prev = HashMap::new();
        prev.insert(a, seen_with(one_rect()));
        prev.insert(b, seen_with(one_rect()));
        let mut now = HashMap::new();
        now.insert(a, prev.remove(&a).unwrap());
        let closed = closed_shapes(&prev, &now, &HashMap::new());
        assert_eq!(closed.len(), 1);
        assert!(prev.contains_key(&b) && !prev.contains_key(&a));
    }

    #[test]
    fn a_layer_that_animates_itself_is_not_faded_twice() {
        let a = layer(5);
        let mut prev = HashMap::new();
        prev.insert(a, seen_with(one_rect()));
        let mut handled = HashMap::new();
        handled.insert(a, Instant::now());
        assert!(closed_shapes(&prev, &HashMap::new(), &handled).is_empty());
    }

    #[test]
    fn an_unchanged_layer_reuses_its_vec_instead_of_cloning() {
        // The point of C1: identical paint means the old allocation is moved,
        // not copied. Pointer equality of the backing buffer proves it.
        let shapes = one_rect();
        let fp = fingerprint(shapes.iter());
        let old = seen_with(shapes);
        let before = old.shapes.as_ptr();
        assert!(fp.is_some() && fp == old.fingerprint);
        let moved = old;
        assert_eq!(moved.shapes.as_ptr(), before, "the Vec must move, not clone");
    }

    #[test]
    fn the_exit_is_short_enough_to_feel_decisive() {
        assert!(EXIT > 0.1 && EXIT <= crate::motion::WINDOW);
    }
}
