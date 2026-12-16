//! Docked ↔ fullscreen Script Editor transition.
//!
//! The dock stays alive underneath while a single foreground editor travels
//! between the two real layout rects. The covered dock leaf is only a
//! placeholder, so the TextEdit ID, undoer, selection and Android IME never
//! have two owners in one frame.

use std::collections::HashMap;

use egui::{Color32, Context, Id, Rect, Sense, Vec2};
use rbx_dom_weak::types::Ref;

use super::{Editor, ScriptChrome};

pub(super) const FULLSCREEN_SECS: f32 = 0.24;

#[derive(Clone, Copy, Debug)]
struct Travelling {
    script: Ref,
    docked: Rect,
    workspace: Rect,
    started: f64,
    opening: bool,
    /// The click frame already painted the docked TextEdit; defer the overlay
    /// editor by one frame so an egui ID never has two owners in one frame.
    first_frame: bool,
}

#[derive(Default)]
pub(super) struct FullscreenState {
    travelling: Option<Travelling>,
    docked: HashMap<Ref, Rect>,
    last_workspace: Option<Rect>,
}

pub(super) fn outer_margin(width: f32) -> f32 {
    if width < 600.0 { 4.0 } else { 10.0 }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub(super) fn lerp_rect(a: Rect, b: Rect, t: f32) -> Rect {
    Rect::from_min_max(
        egui::pos2(lerp(a.min.x, b.min.x, t), lerp(a.min.y, b.min.y, t)),
        egui::pos2(lerp(a.max.x, b.max.x, t), lerp(a.max.y, b.max.y, t)),
    )
}

/// Fullness (0 = docked, 1 = fullscreen). Both directions use the same curve,
/// so reversing a toggle never changes easing family mid-flight.
fn fullness(elapsed: f32, opening: bool) -> f32 {
    let t = (elapsed / FULLSCREEN_SECS).clamp(0.0, 1.0);
    let eased = crate::motion::ease_out(t);
    if opening { eased } else { 1.0 - eased }
}

impl Editor {
    pub(super) fn note_docked_script_rect(&mut self, script: Ref, rect: Rect) {
        self.scripts.fullscreen.docked.insert(script, rect);
        if let Some(mut travel) = self.scripts.fullscreen.travelling {
            if !travel.opening && travel.script == script {
                travel.docked = rect;
                self.scripts.fullscreen.travelling = Some(travel);
            }
        }
    }

    pub(super) fn is_script_travelling(&self, script: Ref) -> bool {
        self.scripts.fullscreen.travelling.is_some_and(|t| t.script == script)
    }

    pub(super) fn begin_script_fullscreen_enter(&mut self, ctx: &Context, script: Ref, origin: Rect) {
        if !crate::motion::enabled() || ctx.viewport_id() != egui::ViewportId::ROOT {
            self.scripts.maximized = Some(script);
            return;
        }
        let now = ctx.input(|i| i.time);
        self.note_docked_script_rect(script, origin);
        // The target is supplied by RustudioApp (it owns Android's cutout and
        // navigation insets). A content-rect estimate covers the first frame;
        // the overlay receives the exact target every frame thereafter.
        let workspace = self.scripts.fullscreen.last_workspace.unwrap_or_else(|| ctx.content_rect());
        self.scripts.fullscreen.travelling = Some(Travelling {
            script,
            docked: origin,
            workspace,
            started: now,
            opening: true,
            first_frame: true,
        });
        crate::motion::mark_ui_anim(ctx);
        ctx.request_repaint();
    }

    pub(super) fn begin_script_fullscreen_exit(&mut self, ctx: &Context, script: Ref) {
        let workspace = self.scripts.fullscreen.last_workspace.unwrap_or_else(|| ctx.content_rect());
        let docked = self.scripts.fullscreen.docked.get(&script).copied().unwrap_or_else(|| {
            let size = Vec2::new(760.0, 480.0).min(workspace.size() * 0.8);
            Rect::from_center_size(workspace.center(), size)
        });
        self.scripts.maximized = None;
        // Focus the same document in the dock before the shrinking overlay
        // finishes; otherwise a tab switched while fullscreen could return to
        // a different script underneath it.
        self.open_script.push(script);
        if self.scripts.script_portrait {
            self.scripts.script_portrait = false;
            self.sync_orientation(true);
        }
        self.scripts.portrait_bar_keep_kb = false;
        self.scripts.portrait_bar_keep_kb_frames = 0;
        if crate::motion::enabled() && ctx.viewport_id() == egui::ViewportId::ROOT {
            self.scripts.fullscreen.travelling = Some(Travelling {
                script,
                docked,
                workspace,
                started: ctx.input(|i| i.time),
                opening: false,
                first_frame: false,
            });
            crate::motion::mark_ui_anim(ctx);
        } else {
            self.scripts.fullscreen.travelling = None;
        }
        ctx.request_repaint();
    }

    pub(crate) fn cancel_script_fullscreen_transition(&mut self) {
        self.scripts.fullscreen.travelling = None;
    }

    pub(super) fn close_fullscreen_document(&mut self, ctx: &Context, script: Ref) {
        crate::plugin_host::script_docs::close(script, true);
        if self.maximized_script() != Some(script) {
            self.close_script.push(script);
            ctx.request_repaint();
            return;
        }
        let refs = super::chrome::ordered_open_scripts(self, script);
        let next = refs.iter().position(|&r| r == script).and_then(|index| {
            refs.get(index + 1)
                .copied()
                .or_else(|| index.checked_sub(1).and_then(|prev| refs.get(prev).copied()))
        });
        self.close_script.push(script);
        match next {
            Some(next) => {
                self.scripts.maximized = Some(next);
                self.open_script.push(next);
                crate::plugin_host::script_docs::set_active(Some(next));
            }
            None => {
                self.scripts.maximized = None;
                self.cancel_script_fullscreen_transition();
                self.sync_orientation(false);
            }
        }
        ctx.request_repaint();
    }

    /// Settled fullscreen branch. `ui` is already inside the root safe-area
    /// panel prepared by `RustudioApp`.
    pub fn maximized_script_ui(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(script) = self.maximized_script() else {
            if self.game.play.is_none() {
                self.scripts.maximized = None;
            }
            return false;
        };
        let workspace = ui.available_rect_before_wrap();
        self.scripts.fullscreen.last_workspace = Some(workspace);
        let pal = crate::studio_ui::theme::current();
        // Deliberately flat: the editor is a reading surface, not a textured
        // hero page. Depth comes only from the raised toolbar/cards.
        ui.painter().rect_filled(workspace, 0.0, pal.canvas);
        let margin = outer_margin(workspace.width());
        let frame = workspace.shrink2(Vec2::splat(margin));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(frame));
        child.set_clip_rect(workspace);
        self.script_tab_ui_with_chrome(&mut child, script, ScriptChrome::Maximized);
        true
    }

    /// Draws the travelling frame over the still-live Studio dock.
    pub(crate) fn script_fullscreen_overlay(&mut self, ctx: &Context, target_workspace: Rect) {
        let Some(mut travel) = self.scripts.fullscreen.travelling else {
            return;
        };
        travel.workspace = target_workspace;
        self.scripts.fullscreen.last_workspace = Some(target_workspace);
        if self.game.is_playing()
            || self.game.is_starting_play()
            || self.game.doc.dom.get_by_ref(travel.script).is_none()
        {
            self.cancel_script_fullscreen_transition();
            self.scripts.maximized = None;
            return;
        }
        let now = ctx.input(|i| i.time);
        if travel.first_frame {
            travel.first_frame = false;
            travel.started = now;
            self.scripts.fullscreen.travelling = Some(travel);
            crate::motion::mark_ui_anim(ctx);
            ctx.request_repaint();
            return;
        }
        let elapsed = (now - travel.started).max(0.0) as f32;
        let t = fullness(elapsed, travel.opening);
        let done = elapsed >= FULLSCREEN_SECS || !crate::motion::enabled();
        let t = if done {
            if travel.opening { 1.0 } else { 0.0 }
        } else {
            t
        };
        let workspace = lerp_rect(travel.docked, travel.workspace, t);
        self.game.touch.zones.viewport = egui::Rect::NOTHING;
        let screen = ctx.content_rect();
        let pal = crate::studio_ui::theme::current();
        let script = travel.script;
        let opening = travel.opening;
        egui::Area::new(Id::new("script_fullscreen_travelling"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.set_clip_rect(screen);
                // Swallow stray shell clicks only during the short gesture;
                // child widgets are created after this backdrop and win hits.
                let _backdrop = ui.allocate_rect(screen, Sense::click_and_drag());
                let scrim = (92.0 * t).round() as u8;
                if scrim > 0 {
                    ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha(scrim));
                }
                if t > 0.02 && t < 0.995 {
                    ui.painter().rect_filled(
                        workspace.expand(7.0),
                        egui::CornerRadius::same(18),
                        Color32::from_black_alpha((34.0 * t) as u8),
                    );
                }
                ui.painter().rect_filled(workspace, egui::CornerRadius::same(((1.0 - t) * 12.0).round() as u8), pal.canvas);
                let margin = outer_margin(workspace.width()) * (0.45 + 0.55 * t);
                let frame = workspace.shrink2(Vec2::splat(margin));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(frame));
                child.set_clip_rect(workspace);
                self.script_tab_ui_with_chrome(
                    &mut child,
                    script,
                    ScriptChrome::Travelling { fullscreen: t },
                );
            });
        if done {
            self.scripts.fullscreen.travelling = None;
            if opening {
                self.scripts.maximized = Some(script);
            }
        } else {
            self.scripts.fullscreen.travelling = Some(travel);
            crate::motion::mark_ui_anim(ctx);
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn travelling_rect_hits_both_real_endpoints() {
        let dock = Rect::from_min_size(egui::pos2(330.0, 240.0), Vec2::new(560.0, 420.0));
        let full = Rect::from_min_size(egui::pos2(0.0, 24.0), Vec2::new(1280.0, 696.0));
        assert_eq!(lerp_rect(dock, full, 0.0), dock);
        assert_eq!(lerp_rect(dock, full, 1.0), full);
        let middle = lerp_rect(dock, full, 0.5);
        assert!(dock.contains_rect(middle) || full.contains_rect(middle));
        assert!(middle.width() > dock.width() && middle.width() < full.width());
        assert_eq!(fullness(0.0, true), 0.0);
        assert_eq!(fullness(0.0, false), 1.0);
        assert_eq!(fullness(FULLSCREEN_SECS, true), 1.0);
        assert_eq!(fullness(FULLSCREEN_SECS, false), 0.0);
    }
}
