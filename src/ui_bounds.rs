//! Screen bounds that do not move when the soft keyboard opens.
//!
//! On Android the keyboard is reported as a bottom safe-area inset
//! (`src/android/keyboard.rs`), so `ctx.content_rect()` loses the strip the
//! keyboard covers. That is right for laying out a panel, and wrong for
//! constraining a floating surface:
//!
//! * `egui::Window` clamps `Resize::max_size` to its constrain rect, and
//!   `Resize` **persists** `desired_size`. A window open when the keyboard
//!   appeared was therefore shrunk and *stayed* shrunk after the keyboard left.
//! * `Area::begin` clamps the size the same way, so the Insert Object popup
//!   collapsed to its minimum height and never came back.
//!
//! [`window_rect`] is the constrain rect floating surfaces should use: the
//! content rect with the keyboard's strip put back. Size comes from it, so a
//! surface keeps its size across the keyboard; position can still be clamped to
//! [`visible_rect`] (the keyboard-aware rect) so it stays reachable.
//!
//! Nothing here allocates, and with no keyboard up both rects are identical.

use egui::{Context, Rect};

/// How much of the bottom of the viewport the soft keyboard is covering, in
/// points. Zero when it is down.
///
/// The keyboard bridge only ever sets the bottom inset (cutout padding is drawn
/// by `src/app.rs` as panels), so the difference between the two rects is the
/// keyboard and nothing else.
pub fn keyboard_height(ctx: &Context) -> f32 {
    let full = ctx.viewport_rect();
    let content = ctx.content_rect();
    (full.max.y - content.max.y).max(0.0)
}

/// True while the soft keyboard is covering part of the screen.
pub fn keyboard_up(ctx: &Context) -> bool {
    keyboard_height(ctx) > 1.0
}

/// The rect to constrain floating windows and popups to: the content rect with
/// the keyboard's strip restored, so their size never depends on the keyboard.
pub fn window_rect(ctx: &Context) -> Rect {
    let content = ctx.content_rect();
    let full = ctx.viewport_rect();
    Rect::from_min_max(content.min, egui::pos2(content.max.x, full.max.y.max(content.max.y)))
}

/// The rect actually visible above the keyboard. Use it for *position*, never
/// for size: a surface should move to stay reachable, not shrink.
pub fn visible_rect(ctx: &Context) -> Rect {
    ctx.content_rect()
}

/// Clamp `pos` so a surface of `size` stays above the keyboard when it fits, and
/// otherwise stays on screen at its full size (part of it may sit behind the
/// keyboard, which is better than becoming unusably small).
pub fn place(ctx: &Context, pos: egui::Pos2, size: egui::Vec2, margin: f32) -> egui::Pos2 {
    let stable = window_rect(ctx).shrink(margin);
    let visible = visible_rect(ctx).shrink(margin);
    let mut p = pos;
    // Prefer the visible rect; fall back to the stable one when the surface is
    // taller than the space the keyboard leaves.
    let room = if size.y <= visible.height() { visible } else { stable };
    p.x = p.x.clamp(stable.min.x, (stable.max.x - size.x).max(stable.min.x));
    p.y = p.y.clamp(room.min.y, (room.max.y - size.y).max(room.min.y));
    p
}

/// A modal whose size does not depend on the soft keyboard.
///
/// `egui::Modal` is an `Area` with `constrain: true` and no explicit constrain
/// rect, so it defaults to `ctx.content_rect()` and clamps the size it persists
/// on its sizing pass. A modal that first appeared while the keyboard was up
/// stayed small afterwards. Everything else about the modal is untouched.
pub fn modal(ctx: &Context, id: egui::Id) -> egui::Modal {
    let mut m = egui::Modal::new(id);
    // Foreground is where regular windows live; `wants_to_be_on_top` lets any
    // tapped window bury a modal created earlier (egui sorts Foreground by
    // interaction order). Tooltips paint above every normal window, so the
    // modal is guaranteed visible and clickable.
    m.area = egui::Modal::default_area(id).order(egui::Order::Tooltip).constrain_to(window_rect(ctx));
    m
}

/// Inspect a widget's response without treating the current click as a focus
/// change. Despite its name, `Context::read_response` routes through
/// `get_response`: with the default `SurrenderFocusOn::Clicks`, merely asking
/// for the focused TextEdit's geometry during an outside click surrenders its
/// focus. Dock geometry and Ribbon hit queries are observers, not click
/// handlers, and some run before the central Script Editor is drawn.
pub fn peek_response(ctx: &Context, id: egui::Id) -> Option<egui::Response> {
    let previous = ctx.options_mut(|options| {
        std::mem::replace(
            &mut options.input_options.surrender_focus_on,
            egui::SurrenderFocusOn::Never,
        )
    });
    let response = ctx.read_response(id);
    ctx.options_mut(|options| options.input_options.surrender_focus_on = previous);
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Pos2, RawInput, Rect, Vec2};

    /// A context whose viewport is 800x400 with `kb` points of keyboard.
    fn ctx(kb: f32) -> Context {
        let c = Context::default();
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 400.0))),
            safe_area_insets: Some(egui::SafeAreaInsets(egui::epaint::MarginF32 {
                left: 0.0,
                right: 0.0,
                top: 0.0,
                bottom: kb,
            })),
            ..Default::default()
        };
        c.begin_pass(raw);
        c
    }

    #[test]
    fn the_window_rect_ignores_the_keyboard() {
        let down = ctx(0.0);
        let up = ctx(160.0);
        assert_eq!(window_rect(&down), window_rect(&up));
        assert_eq!(window_rect(&up).height(), 400.0);
        // The visible rect *does* shrink; that is the point of having two.
        assert_eq!(visible_rect(&up).height(), 240.0);
    }

    #[test]
    fn keyboard_height_reads_the_inset() {
        assert_eq!(keyboard_height(&ctx(0.0)), 0.0);
        assert_eq!(keyboard_height(&ctx(160.0)), 160.0);
        assert!(!keyboard_up(&ctx(0.0)));
        assert!(keyboard_up(&ctx(160.0)));
    }

    #[test]
    fn a_surface_that_fits_moves_above_the_keyboard() {
        let c = ctx(160.0);
        let size = Vec2::new(240.0, 120.0);
        let p = place(&c, Pos2::new(100.0, 330.0), size, 8.0);
        assert!(p.y + size.y <= visible_rect(&c).max.y - 8.0 + 0.01, "got {p:?}");
    }

    #[test]
    fn a_surface_taller_than_the_gap_keeps_its_size_on_screen() {
        let c = ctx(300.0);
        let size = Vec2::new(240.0, 320.0);
        let p = place(&c, Pos2::new(100.0, 300.0), size, 8.0);
        // It cannot fit above the keyboard, so it is placed against the full
        // screen instead of being squashed into the 100 points left.
        assert!(p.y >= window_rect(&c).min.y + 8.0 - 0.01);
        assert!(p.y + size.y <= window_rect(&c).max.y - 8.0 + 0.01, "got {p:?}");
    }

    #[test]
    fn placement_never_pushs_a_surface_off_the_left_or_top() {
        let c = ctx(160.0);
        let p = place(&c, Pos2::new(-500.0, -500.0), Vec2::new(240.0, 120.0), 8.0);
        assert!(p.x >= 8.0 && p.y >= 8.0, "got {p:?}");
    }

    #[test]
    fn peeking_a_response_does_not_surrender_focus() {
        fn focused_widget() -> (Context, egui::Id) {
            let ctx = Context::default();
            let mut focused = None;
            ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 400.0))),
                    ..Default::default()
                },
                |ui| {
                    let response = ui.button("focused widget");
                    focused = Some(response.id);
                    response.request_focus();
                },
            )
            .drop_without_applying_deltas();
            (ctx, focused.expect("button id"))
        }
        fn outside_click() -> RawInput {
            let pos = Pos2::new(700.0, 350.0);
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 400.0))),
                events: vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            }
        }

        let (direct, direct_id) = focused_widget();
        direct.run_ui(outside_click(), |_| {
            assert!(direct.memory(|m| m.has_focus(direct_id)));
            assert!(direct.read_response(direct_id).is_some());
            assert!(
                !direct.memory(|m| m.has_focus(direct_id)),
                "fixture must exercise egui's read_response focus side effect"
            );
        })
        .drop_without_applying_deltas();

        let (peeked, peeked_id) = focused_widget();
        peeked.run_ui(outside_click(), |_| {
            assert!(peeked.memory(|m| m.has_focus(peeked_id)));
            assert!(peek_response(&peeked, peeked_id).is_some());
            assert!(peeked.memory(|m| m.has_focus(peeked_id)));
            assert!(peeked.options(|o| o.input_options.surrender_focus_on == egui::SurrenderFocusOn::Clicks));
        })
        .drop_without_applying_deltas();
    }
}
