//! Roblox account window (docs/AUTH.md): one sign-in, the session cookie from the
//! login keyring (imported once from ~/.config/rustudio/roblox-cookie).
//! Network and keyring work runs on background threads; results come back
//! over a channel and are polled each frame. The cookie never reaches this
//! module: it stays inside rustudio_account's Session.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use egui::{Color32, CornerRadius, Pos2, Rect, RichText, Stroke, Vec2};
use rustudio_account::{CookieSource, SavedAccount};
use crate::studio_ui::theme;
use rustudio_core::i18n::t;

struct AvatarHeadshotCache {
    requested: HashSet<u64>,
    pending: Vec<(u64, egui::ColorImage)>,
    textures: HashMap<u64, egui::TextureHandle>,
}

fn avatar_headshot_cache() -> &'static Mutex<AvatarHeadshotCache> {
    static CACHE: OnceLock<Mutex<AvatarHeadshotCache>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(AvatarHeadshotCache {
            requested: HashSet::new(),
            pending: Vec::new(),
            textures: HashMap::new(),
        })
    })
}

fn request_circular_headshot(id: u64) {
    {
        let mut c = avatar_headshot_cache().lock().unwrap();
        if !c.requested.insert(id) {
            return;
        }
    }
    std::thread::spawn(move || {
        let url = format!(
            "https://thumbnails.roblox.com/v1/users/avatar-headshot?userIds={id}&size=150x150&format=Png&isCircular=true"
        );
        let agent = ureq::Agent::new_with_defaults();
        let Ok(mut resp) = agent.get(&url).call() else { return };
        let Ok(text) = resp.body_mut().read_to_string() else { return };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return };
        let Some(img_url) = v
            .get("data")
            .and_then(|d| d.as_array())
            .and_then(|a| a.first())
            .and_then(|t| t.get("imageUrl"))
            .and_then(|u| u.as_str())
        else {
            return;
        };
        let Ok(mut img_resp) = agent.get(img_url).call() else { return };
        if img_resp.status().as_u16() != 200 {
            return;
        }
        let Ok(bytes) = img_resp.body_mut().with_config().limit(4 << 20).read_to_vec() else { return };
        let Ok(img) = image::load_from_memory(&bytes) else { return };
        let rgba = img.thumbnail(150, 150).to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        let color_img = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
        if let Ok(mut c) = avatar_headshot_cache().lock() {
            c.pending.push((id, color_img));
        }
    });
}

fn poll_circular_headshot(ctx: &egui::Context, id: u64) -> Option<egui::TextureHandle> {
    let mut c = avatar_headshot_cache().lock().ok()?;
    for (pid, img) in std::mem::take(&mut c.pending) {
        let tex = ctx.load_texture(format!("account-circular-head-{pid}"), img, egui::TextureOptions::LINEAR);
        c.textures.insert(pid, tex);
    }
    if let Some(tex) = c.textures.get(&id) {
        return Some(tex.clone());
    }
    let need = !c.requested.contains(&id);
    drop(c);
    if need {
        request_circular_headshot(id);
    }
    None
}

fn copy_login_code(ctx: &egui::Context, code: &str) {
    #[cfg(target_os = "android")]
    crate::android::clipboard::set(code.to_string());
    ctx.copy_text(code.to_string());
}

use crate::app::Editor;
// Re-exported for the child module (account_destination.rs imports it via `super::`).
use crate::account::client_snapshot;
pub use crate::account::SessionState;

/// When the popover was opened, for its bubble entrance and row stagger.
/// Reset whenever the popover is found closed, so each open replays it.
static POPOVER_AT: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
/// When the popover started closing, for its collapse-back exit.
/// Set by [`begin_popover_close`]; cleared when the exit lands.
static POPOVER_CLOSING: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

fn popover_closing_now() -> Option<std::time::Instant> {
    (*POPOVER_CLOSING.lock().unwrap_or_else(|e| e.into_inner())).map(|t| t)
}

/// Begin the popover's exit (if not already leaving): it collapses back
/// into the account button over ~0.22 s — the mirror of its entrance.
fn begin_popover_close() {
    let mut closing = POPOVER_CLOSING.lock().unwrap_or_else(|e| e.into_inner());
    if closing.is_none() {
        *closing = Some(std::time::Instant::now());
    }
}

/// Seconds since the exit started, or `None` when not closing.
fn popover_closing_elapsed() -> Option<f32> {
    popover_closing_now().map(|t| t.elapsed().as_secs_f32())
}

/// Gives `--ui-shots` a settled popover independent of host frame rate.
pub(crate) fn settle_popover_ui_preview(open: bool) {
    let at = open.then(|| std::time::Instant::now() - std::time::Duration::from_secs(2));
    *POPOVER_AT.lock().unwrap_or_else(|e| e.into_inner()) = at;
    *POPOVER_CLOSING.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Inner scroll height that keeps the popup frame between its anchor and the
/// nearest screen edge. `PopupKind::Popup` adds no implicit full-height menu
/// scroller, so this is the actual outer content bound as well.
fn account_popover_max_height(screen: Rect, anchor: Rect, opens_up: bool) -> f32 {
    const GAP: f32 = 10.0;
    const MARGIN: f32 = 8.0;
    let room = if opens_up { anchor.min.y - screen.min.y } else { screen.max.y - anchor.max.y } - GAP - MARGIN;
    room.clamp(96.0, (screen.height() - MARGIN * 2.0).max(96.0))
}

fn popover_elapsed(ctx: &egui::Context) -> Option<f32> {
    let mut at = POPOVER_AT.lock().unwrap_or_else(|e| e.into_inner());
    if at.is_none() {
        *at = Some(std::time::Instant::now());
    }
    at.map(|t| t.elapsed().as_secs_f32())
}

/// Per-block entrance for the popover's contents: a small stagger from the
/// moment the popover opened. Returns `(opacity, dy)`.
fn block_enter(elapsed: f32, index: usize) -> (f32, f32) {
    let delay = 0.055 + index as f32 * 0.042;
    let t = crate::motion::progress((elapsed - delay).max(0.0), 0.30);
    (t, (1.0 - t) * 9.0)
}

#[path = "account_destination.rs"]
mod destination;
pub(crate) use destination::Picker;

impl Editor {
    pub fn account_window(&mut self, ctx: &egui::Context) {
        let _home_style = self.start.visible.then(|| crate::start_page::home::style_scope(ctx));
        if self.game.account.open || self.cloud_upload_mode().is_some() {
            self.game.account.restore();
        }
        if self.game.account.take_changed() {
            self.cloud.forget_lists();
            self.start.forget_lists();
        }
        if self.game.account.signed_in() || self.game.account.open {
            self.game.account.heads(ctx);
            if !self.game.account.is_ui_preview() {
                if let Some(id) = self.game.account.user_id() {
                    let _ = poll_circular_headshot(ctx, id);
                }
            }
        }
        if !self.game.account.open && popover_closing_elapsed().is_none() {
            *POPOVER_AT.lock().unwrap_or_else(|e| e.into_inner()) = None;
            // Any mid-flight bubble transform belongs to the closed popup now.
            ctx.set_transform_layer(
                egui::LayerId::new(egui::Order::Foreground, egui::Id::new("account_popover")),
                egui::emath::TSTransform::IDENTITY,
            );
        }
        // An interactive sign-in just completed: the success beat owns the
        // screen — the profile stays closed until it lands, and then opens
        // with its own stagger.
        if self.game.account.success_at.is_some() {
            let finished = paint_signin_success(ctx, &self.game.account);
            if finished {
                self.game.account.success_at = None;
                self.game.account.open = true;
                *POPOVER_AT.lock().unwrap_or_else(|e| e.into_inner()) = None;
                *POPOVER_CLOSING.lock().unwrap_or_else(|e| e.into_inner()) = None;
            }
        } else if self.game.account.open || popover_closing_elapsed().is_some() {
            self.account_popover(ctx);
        }
        self.roblox_destination_window(ctx);
    }

    /// Toggle the popover from the account button: closed -> opens (with
    /// the bubble entrance), open -> collapses back out (with the exit),
    /// mid-exit -> called off (it springs back open).
    pub(crate) fn toggle_account_popover(&mut self) {
        if popover_closing_elapsed().is_some() {
            // Tapped the button while it was leaving: call it back.
            *POPOVER_CLOSING.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return;
        }
        if self.game.account.open {
            begin_popover_close();
        } else {
            self.game.account.open = true;
        }
    }

    /// The profile menu: a floating glass panel anchored to the account
    /// button — opening downward from Home's header or the editor's
    /// top-right avatar, and upward whenever a bottom anchor requires it — springing out of it (a bubble entrance),
    /// holding every account affordance — sign in, add account, sign out,
    /// ID, and Settings.
    fn account_popover(&mut self, ctx: &egui::Context) {
        let on_start = self.start.visible;
        let button = self.ui_rects.get("account").copied();
        let screen = crate::ui_bounds::window_rect(ctx);
        let preferred_w: f32 = if on_start { 344.0 } else { 316.0 };
        let w = preferred_w.min((screen.width() - 16.0).max(240.0));
        // Anchor to the button itself and right-align to it: the Start
        // Page and editor avatars sit at the top, so the menu opens
        // downward. With no button on screen (the first-launch
        // setup), it opens in the top-right corner instead.
        let anchor = button.unwrap_or_else(|| {
            let right = screen.max.x - 8.0;
            let left = (right - w).max(screen.min.x + 8.0);
            egui::Rect::from_min_max(
                egui::pos2(left, screen.min.y + 8.0),
                egui::pos2(right, screen.min.y + 8.0),
            )
        });
        // The bubble: the whole layer scales out of the button's near
        // corner (its top edge when anchored at the bottom bar, its bottom
        // edge under the ribbon). The layer transform also keeps
        // hit-testing honest while it is mid-spring.
        let opens_up = anchor.center().y > screen.center().y;
        let pivot = egui::pos2(anchor.max.x, if opens_up { anchor.min.y } else { anchor.max.y });
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("account_popover"));
        // The popover owns its own entrance/exit: keep exit_fx from cloning
        // its (opacity-animated, so per-frame different) shape list every
        // frame, and from fading the remnant a second time once it vanishes.
        crate::exit_fx::handled(layer);
        // Closing collapses the bubble back into the account button.
        let exit = popover_closing_elapsed().map(|e| (e / 0.22).clamp(0.0, 1.0));
        if let Some(t) = exit {
            if crate::motion::enabled() && t < 1.0 {
                // Accelerating collapse, mirrored back into the button.
                let s = 1.0 - 0.44 * t * t;
                let ts = egui::emath::TSTransform::from_translation(pivot.to_vec2())
                    * egui::emath::TSTransform::from_scaling(s)
                    * egui::emath::TSTransform::from_translation(-pivot.to_vec2());
                ctx.set_transform_layer(layer, ts);
                ctx.request_repaint();
                // The world is not changing while the popover collapses:
                // let the viewport reuse its cached scene texture instead of
                // re-rendering every frame (the same contract docked panels
                // get from panel_fx).
                crate::motion::mark_ui_anim(ctx);
            } else {
                ctx.set_transform_layer(layer, egui::emath::TSTransform::IDENTITY);
            }
        } else {
            let elapsed = popover_elapsed(ctx);
            if let Some(elapsed) = elapsed {
                let t = (elapsed / 0.34).clamp(0.0, 1.0);
                if t < 1.0 {
                    if crate::motion::enabled() {
                        let s = 0.58 + 0.42 * crate::motion::spring(t);
                        let ts = egui::emath::TSTransform::from_translation(pivot.to_vec2())
                            * egui::emath::TSTransform::from_scaling(s)
                            * egui::emath::TSTransform::from_translation(-pivot.to_vec2());
                        ctx.set_transform_layer(layer, ts);
                    } else {
                        ctx.set_transform_layer(layer, egui::emath::TSTransform::IDENTITY);
                    }
                    ctx.request_repaint();
                    // The world is not changing while the popover springs in:
                    // let the viewport reuse its cached scene texture instead
                    // of re-rendering every frame.
                    crate::motion::mark_ui_anim(ctx);
                } else {
                    ctx.set_transform_layer(layer, egui::emath::TSTransform::IDENTITY);
                }
            }
        }
        let pal = crate::start_page::home::palette_for(ctx);
        // Everything the sheet is made of fades with the collapse.
        let fade_k = exit.map(|t| 1.0 - 0.92 * t).unwrap_or(1.0);
        // Mini liquid glass: a faintly translucent slate plate over the
        // canvas with a bright top rim — depth without a blur pass.
        let glass = crate::motion::fade(crate::motion::fade(pal.popup_bg, if on_start { 0.975 } else { 0.95 }), fade_k);
        let rim = crate::motion::mix(pal.border, pal.accent, if on_start { 0.42 } else { 0.18 });
        let frame = egui::Frame::new()
            .fill(glass)
            .stroke(egui::Stroke::new(1.0, crate::motion::fade(rim, fade_k)))
            .corner_radius(if on_start { 22.0 } else { 16.0 })
            .shadow(egui::epaint::Shadow {
                offset: [0, 10],
                blur: 26,
                spread: 2,
                color: crate::motion::fade(egui::Color32::from_black_alpha(if pal.is_light { 55 } else { 130 }), fade_k),
            });
        let align = if opens_up { egui::RectAlign::TOP_END } else { egui::RectAlign::BOTTOM_END };
        let alternatives: &[egui::RectAlign] = if opens_up {
            &[egui::RectAlign::TOP_START, egui::RectAlign::BOTTOM_END, egui::RectAlign::BOTTOM_START]
        } else {
            &[egui::RectAlign::BOTTOM_START, egui::RectAlign::TOP_END, egui::RectAlign::TOP_START]
        };
        let gap = 10.0;
        let max_h = account_popover_max_height(screen, anchor, opens_up);
        let shown = egui::Popup::new(
            egui::Id::new("account_popover"), ctx.clone(), anchor, layer,
        )
        // `Menu` injects a second, full-window ScrollArea that ignores the
        // space consumed by the anchor. This surface already owns dismissal
        // and its bounded ScrollArea below.
        .kind(egui::PopupKind::Popup)
        .align(align)
        .align_alternatives(alternatives)
        .gap(gap)
        .frame(frame)
        .show(|ui| {
            if let Some(t) = exit {
                ui.multiply_opacity(1.0 - t);
                ui.disable();
            }
            // Area otherwise reuses its previous min_size as max_rect. Set
            // the available region every frame so auto_shrink can both grow
            // past egui's ~400 pt sizing-pass default and shrink to content.
            ui.set_max_height(max_h);
            ui.set_width(w);
            // The popover never outgrows the screen: on a landscape phone
            // the cookie form scrolls inside instead of running off the top.
            egui::ScrollArea::vertical()
                .id_salt("account_popover_scroll")
                .auto_shrink([true, true])
                .max_height(max_h)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                    self.account_contents(ui);
                })
                .inner;
        })
        .expect("account popup is open");
        self.ui_rects.insert("account.popover", shown.response.rect);
        // Click outside (not on the button, which toggles) or Esc closes it.
        if exit.is_none() {
            let outside = ctx.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer.interact_pos().is_some_and(|p| {
                        !shown.response.rect.contains(p) && !button.is_some_and(|b| b.contains(p))
                    })
            });
            let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
            if outside || esc {
                // Collapse back into the button — the mirror of the entrance.
                begin_popover_close();
            }
        }
        // The exit lands: close for real, reset the sign-in form.
        if let Some(t) = exit {
            if t >= 1.0 {
                self.game.account.open = false;
                *POPOVER_CLOSING.lock().unwrap_or_else(|e| e.into_inner()) = None;
                *POPOVER_AT.lock().unwrap_or_else(|e| e.into_inner()) = None;
                ctx.set_transform_layer(layer, egui::emath::TSTransform::IDENTITY);
                // A browser sign-in that is waiting goes on behind the closed
                // popup (the browser took the screen; a tap back here, or
                // Android's Back, mustn't throw the code away): its Cancel
                // button is the way to stop it.
                if self.game.account.quick.is_none() {
                    self.game.account.adding = false;
                    self.game.account.cookie_input.clear();
                    self.game.account.add_error = None;
                }
            }
        }
    }

    fn account_contents(&mut self, ui: &mut egui::Ui) {
        enum Do {
            Switch(u64),
            Remove(u64),
            SignOut,
            Retry,
            BrowserSignIn,
            Settings,
            Usage,
        }
        let pal = crate::start_page::home::palette_for(ui.ctx());
        let on_start = self.start.visible;
        let mut todo: Option<Do> = None;
        let a = &mut self.game.account;
        let accounts = a.accounts();
        let signed = a.signed_in();
        let checking = matches!(a.state, SessionState::Checking(_));
        let active = a.active_id();
        let me = active.and_then(|id| accounts.iter().find(|x| x.id == id).cloned());
        let time = ui.ctx().input(|i| i.time);
        // How far along the popover's entrance is (bubble + row stagger).
        let elapsed = popover_elapsed(ui.ctx()).unwrap_or(1.0);

        // ---- The glass skin ------------------------------------------
        // Three quiet touches on the panel itself: an accent glow pooled
        // top-left, a bright hairline along the top rim, and a soft
        // diagonal sheen. Painted first, so content sits on the glass.
        let glass_r = ui.max_rect();
        crate::motion::radial_glow(
            ui.painter(),
            Pos2::new(glass_r.min.x + glass_r.width() * 0.16, glass_r.min.y + glass_r.height() * 0.10),
            glass_r.width() * 0.52,
            pal.accent_hero,
            0.13,
        );
        let rim = Rect::from_min_size(
            Pos2::new(glass_r.min.x + 14.0, glass_r.min.y + 1.0),
            Vec2::new(glass_r.width() - 28.0, 1.5),
        );
        ui.painter().rect_filled(rim, CornerRadius::same(1), crate::motion::fade(Color32::WHITE, if pal.is_light { 0.5 } else { 0.28 }));
        // The diagonal sheen: a rotated slab, very quiet.
        let sheen = vec![
            Pos2::new(glass_r.max.x - glass_r.width() * 0.34, glass_r.min.y),
            Pos2::new(glass_r.max.x - glass_r.width() * 0.10, glass_r.min.y),
            Pos2::new(glass_r.max.x - glass_r.width() * 0.44, glass_r.max.y),
            Pos2::new(glass_r.max.x - glass_r.width() * 0.68, glass_r.max.y),
        ];
        ui.painter().add(egui::Shape::convex_polygon(sheen, Color32::from_white_alpha(if pal.is_light { 14 } else { 9 }), egui::Stroke::NONE));

        // ---- The identity plate ---------------------------------------
        // One card the whole sheet is anchored to: the face (or Ruppy), the
        // handle, and a status chip, on an accent-warmed gradient with a
        // glow pooling behind it.
        // Block 0: the identity plate.
        let (enter0, dy0) = block_enter(elapsed, 0);
        ui.scope(|ui| {
        ui.multiply_opacity(enter0);
        ui.add_space(dy0);
        pad(ui, if on_start { 10.0 } else { 8.0 }, if on_start { 10.0 } else { 8.0 }, |ui| {
            let w = ui.available_width();
            let h = if on_start { 102.0 } else { 74.0 };
            let (r, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
            let p = ui.painter().clone();
            if on_start {
                crate::start_page::home::paint_identity_waves(&p, r);
                p.rect_filled(r, CornerRadius::same(16), Color32::from_rgba_unmultiplied(0x12, 0x0e, 0x2a, 32));
                crate::plush::paint(&p, Rect::from_center_size(Pos2::new(r.max.x - 28.0, r.min.y + 26.0), Vec2::splat(22.0)), "sparkles", crate::motion::fade(pal.accent, 0.72));
            } else {
                crate::motion::gradient(&p, r, crate::motion::mix(pal.card, pal.accent_soft, 0.55), pal.card, false);
                crate::motion::radial_glow(&p, Pos2::new(r.max.x - r.width() * 0.12, r.min.y + 4.0), r.width() * 0.55, pal.accent_hero, 0.20);
            }
            p.rect_stroke(r, CornerRadius::same(if on_start { 16 } else { 14 }), Stroke::new(1.0, crate::motion::mix(pal.border, pal.accent, if on_start { 0.45 } else { 0.30 })), egui::StrokeKind::Inside);
            let cy = r.center().y;
            // The face, or Ruppy presiding over sign-in.
            let side = if on_start { 68.0 } else { 54.0 };
            let hr = Rect::from_center_size(Pos2::new(r.min.x + (if on_start { 17.0 } else { 12.0 }) + side * 0.5, cy), Vec2::splat(side));
            match (&me, signed || checking) {
                (Some(m), true) => {
                    if on_start {
                        p.circle_filled(hr.center(), side * 0.5 + 5.0, crate::motion::fade(pal.accent, 0.10));
                        p.circle_stroke(hr.center(), side * 0.5 + 5.0, Stroke::new(1.4, crate::motion::fade(pal.accent, 0.34)));
                    }
                    a.paint_head_tinted(ui, hr, m.id, &m.name, pal.panel_alt, pal.text_dim);
                    p.circle_stroke(hr.center(), side * 0.5 + 1.5, Stroke::new(if on_start { 2.6 } else { 2.0 }, crate::motion::fade(pal.accent, 0.92)));
                    if signed {
                        let dot = Pos2::new(hr.max.x - 2.0, hr.max.y - 2.0);
                        p.circle_filled(dot, if on_start { 6.5 } else { 5.0 }, pal.success);
                        p.circle_stroke(dot, if on_start { 6.5 } else { 5.0 }, Stroke::new(2.2, pal.card));
                    }
                }
                _ => {
                    let blink = if crate::motion::enabled() { crab_blink(time) } else { 0.0 };
                    crate::icons::paint_logo_blink(&p, hr, pal.text, blink);
                    if crate::motion::enabled() {
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
                        // The world is not changing between blinks.
                        crate::motion::mark_ui_anim(ui.ctx());
                    }
                }
            }
            let tx = hr.max.x + if on_start { 16.0 } else { 10.0 };
            let tw = (r.max.x - tx - 12.0).max(20.0);
            // Line 1: the name.
            let (name, sub) = match (&me, signed, checking) {
                (Some(m), true, _) => (
                    disp(m).to_string(),
                    format!("@{}", m.name),
                ),
                (_, _, true) => {
                    let who = match &a.state {
                        SessionState::Checking(Some(w)) => w.clone(),
                        _ => t("Signing in").into_owned(),
                    };
                    (who, t("Checking with Roblox…").into_owned())
                }
                _ => (
                    t("Sign in to RForge").into_owned(),
                    t("Sign in to open your places").into_owned(),
                ),
            };
            let name_font = crate::display::extrabold(if on_start { 20.0 } else { 15.5 });
            p.text(
                Pos2::new(tx, cy - if on_start { 27.0 } else { 15.0 }),
                egui::Align2::LEFT_CENTER,
                fit_text(ui, &name, &name_font, tw),
                name_font,
                pal.text,
            );
            let sub_font = crate::display::regular(if on_start { 12.5 } else { 11.5 });
            p.text(
                Pos2::new(tx, cy + if on_start { -5.0 } else { 1.0 }),
                egui::Align2::LEFT_CENTER,
                fit_text(ui, &sub, &sub_font, tw),
                sub_font,
                pal.text_muted,
            );
            // Line 3: the status chip, hand-painted so it sits flush with
            // the painted plate.
            let (chip_label, chip_color) = if signed {
                (if on_start { t("Online").into_owned() } else { t("Signed in").into_owned() }, pal.success)
            } else if checking {
                (t("Signing in").into_owned(), pal.warning)
            } else {
                (t("Working offline").into_owned(), pal.text_dim)
            };
            paint_chip(&p, Pos2::new(tx, cy + 9.0), &chip_label, chip_color, &pal);
        });
        });
        if let SessionState::SignedOut(why) = &a.state {
            if why != "signed out" && !why.starts_with("signed out (") {
                pad(ui, 14.0, 8.0, |ui| {
                    ui.label(RichText::new(why).size(12.0).color(pal.warning));
                });
            }
        }
        // The rule under the plate, full-bleed like a sheet divider.
        divider(ui);

        // ---- Signed in: two quick actions on the account ----------------
        // Block 1: quick actions / the account body.
        let (enter1, dy1) = block_enter(elapsed, 1);
        if signed {
            ui.scope(|ui| {
            ui.multiply_opacity(enter1);
            ui.add_space(dy1);
            pad(ui, if on_start { 12.0 } else { 10.0 }, if on_start { 10.0 } else { 8.0 }, |ui| {
                let w = (ui.available_width() - 8.0) * 0.5;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let copied = ui
                        .ctx()
                        .data_mut(|d| d.get_temp::<f64>(egui::Id::new("rforge_id_copied_at")))
                        .is_some_and(|t0| time - t0 < 1.6);
                    if copied {
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
                    }
                    if capsule_action(ui, if copied { "check" } else { "copy" }, &t("Copy ID"), w).clicked() {
                        if let Some(id) = active {
                            ui.ctx().copy_text(id.to_string());
                            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("rforge_id_copied_at"), time));
                        }
                    }
                    if capsule_action(ui, "roblox", &t("Roblox profile"), w).clicked() {
                        if let Some(id) = active {
                            crate::browser::open_url(ui.ctx(), &format!("https://www.roblox.com/users/{id}/profile"));
                        }
                    }
                });
            });
            });
            divider(ui);
        }

        if a.adding || (!signed && !checking && accounts.is_empty()) {
            // Add account: the browser flow first, the cookie as the quiet
            // fallback underneath.
            ui.scope(|ui| {
            ui.multiply_opacity(enter1);
            ui.add_space(dy1);
            pad(ui, 14.0, 12.0, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(2.0);
                    ui.label(RichText::new(t("Add account")).size(13.0).strong().color(pal.text));
                });
                ui.add_space(10.0);
                if let Some(q) = &mut a.quick {
                    let code = q.code.lock().unwrap().clone();
                    let note = q.note.lock().unwrap().clone();
                    egui::Frame::new()
                        .fill(pal.card)
                        .stroke(egui::Stroke::new(1.0, pal.accent))
                        .corner_radius(12.0)
                        .inner_margin(egui::Margin::symmetric(12, 12))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.vertical_centered(|ui| {
                                match &code {
                                    Some(c) => {
                                        ui.label(RichText::new(t("Enter this code on Roblox")).size(11.0).color(pal.text_muted));
                                        ui.add_space(8.0);
                                        // The code sits in its own dashed box:
                                        // a receipt you can read across the room.
                                        let cw = ui.available_width();
                                        let (cr, _) = ui.allocate_exact_size(egui::vec2(cw, 48.0), egui::Sense::hover());
                                        let p = ui.painter();
                                        let dash = egui::Stroke::new(1.3, crate::motion::mix(pal.accent, pal.border, 0.25));
                                        for edge in [[cr.left_top(), cr.right_top()], [cr.right_top(), cr.right_bottom()], [cr.right_bottom(), cr.left_bottom()], [cr.left_bottom(), cr.left_top()]] {
                                            p.extend(egui::Shape::dashed_line(&edge, dash, 7.0, 5.0));
                                        }
                                        ui.painter().text(
                                            cr.center(),
                                            egui::Align2::CENTER_CENTER,
                                            c,
                                            egui::FontId::monospace(24.0),
                                            pal.text,
                                        );
                                        if q.copied {
                                            ui.add_space(6.0);
                                            ui.label(
                                                RichText::new(t("Code copied to clipboard — just paste it on Roblox!"))
                                                    .size(11.5)
                                                    .color(pal.success),
                                            );
                                        }
                                        ui.add_space(10.0);
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 10.0;
                                            if capsule_action(ui, "copy", &t("Copy code"), 118.0).clicked() {
                                                copy_login_code(ui.ctx(), c);
                                                q.copied = true;
                                            }
                                            if ui.link(RichText::new(t("Open the page again")).size(11.5)).clicked() {
                                                copy_login_code(ui.ctx(), c);
                                                q.copied = true;
                                                q.opened = false;
                                            }
                                        });
                                    }
                                    None => {
                                        ui.add(egui::Spinner::new().size(14.0).color(pal.text_muted));
                                    }
                                }
                                ui.add_space(6.0);
                                ui.label(RichText::new(note).size(11.5).color(pal.text_muted));
                            });
                        });
                    if let Some(c) = code.as_deref().filter(|_| !q.opened) {
                        // Synchronously copy the device code to Android ClipboardManager
                        // BEFORE launching the browser so the user can paste immediately.
                        copy_login_code(ui.ctx(), c);
                        q.copied = true;
                        q.opened = true;
                        crate::browser::open_url(ui.ctx(), rustudio_account::quick_login::CONFIRM_URL);
                    }
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
                } else {
                    // The browser flow is the way in almost everyone takes:
                    // a two-line hero row with a world chip, carrying the
                    // accent and a glow. The cookie is the quiet fallback,
                    // folded away until asked for.
                    let browser = browser_signin_button(ui, !a.busy());
                    if browser.clicked() {
                        todo = Some(Do::BrowserSignIn);
                    }
                    ui.add_space(6.0);
                    let toggle = quiet_toggle(ui, a.cookie_open, "Or paste a .ROBLOSECURITY cookie");
                    if toggle.clicked() {
                        a.cookie_open = !a.cookie_open;
                    }
                    if let Some(e) = &a.add_error {
                        ui.add_space(4.0);
                        ui.label(RichText::new(e).size(12.0).color(pal.danger));
                    }
                    if a.cookie_open {
                        ui.add_space(6.0);
                        let field = ui.add(
                            egui::TextEdit::singleline(&mut a.cookie_input)
                                .password(true)
                                .hint_text(t("Paste .ROBLOSECURITY cookie"))
                                .margin(egui::vec2(8.0, 6.0))
                                .desired_width(f32::INFINITY),
                        );
                        // (not back from a loss: a soft keyboard the user hid
                        // releases the focus — android/keyboard.rs; nor during
                        // a browser sign-in: the code is what matters, and the
                        // soft keyboard would cover it)
                        if a.adding && a.quick.is_none() && a.cookie_input.is_empty() && !field.has_focus() && !field.lost_focus() && a.add_error.is_none() {
                            field.request_focus();
                        }
                        ui.label(
                            RichText::new(t("From a browser signed in to roblox.com"))
                                .size(11.0)
                                .color(pal.text_muted),
                        );
                        ui.add_space(8.0);
                        let mut go = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        let row = egui::vec2(ui.available_width(), 30.0);
                        ui.allocate_ui_with_layout(row, egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let ready = !a.busy() && !a.cookie_input.trim().is_empty();
                            let label = if a.busy() { t("Signing in…") } else { t("Sign in") };
                            go |= key_signin_button(ui, ready, label.as_ref(), &pal).clicked();
                            if (signed || !accounts.is_empty() || a.quick.is_some())
                                && ui
                                    .add(egui::Button::new(RichText::new(t("Cancel")).color(pal.text_muted)).fill(egui::Color32::TRANSPARENT).corner_radius(8.0).min_size(egui::vec2(64.0, 28.0)))
                                    .clicked()
                            {
                                if let Some(q) = &a.quick {
                                    q.cancel();
                                }
                                a.adding = false;
                                a.cookie_input.clear();
                                a.add_error = None;
                            }
                        });
                        if go && !a.busy() && !a.cookie_input.trim().is_empty() {
                            a.add_account();
                        }
                    }
                }
                // A Cancel lives under the code too, so a browser sign-in can
                // always be backed out of.
                if a.quick.is_some() {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(egui::Button::new(RichText::new(t("Cancel")).color(pal.text_muted)).fill(egui::Color32::TRANSPARENT).corner_radius(8.0).min_size(egui::vec2(64.0, 28.0)))
                                .clicked()
                            {
                                if let Some(q) = &a.quick {
                                    q.cancel();
                                }
                                a.adding = false;
                                a.cookie_input.clear();
                                a.add_error = None;
                            }
                        });
                    });
                }
            });
            });
        } else {
            ui.scope(|ui| {
            ui.multiply_opacity(enter1);
            ui.add_space(dy1);
            // Other accounts on this device: one tap switches.
            let others: Vec<&SavedAccount> =
                accounts.iter().filter(|x| Some(x.id) != active || !(signed || checking)).collect();
            if !others.is_empty() {
                overline_row(ui, &t("SWITCH ACCOUNT"));
                for x in &others {
                    let busy = a.busy();
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 44.0), egui::Sense::click());
                    let hov = crate::motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered() && !busy);
                    if hov > 0.01 {
                        ui.painter().rect_filled(r.shrink2(egui::vec2(6.0, 1.5)), 10.0, crate::motion::fade(pal.hover, hov));
                    }
                    let head = egui::Rect::from_min_size(egui::pos2(r.min.x + 14.0, r.center().y - 15.0), egui::vec2(30.0, 30.0));
                    a.paint_head_tinted(ui, head, x.id, &x.name, pal.panel_alt, pal.text_dim);
                    let tx = head.max.x + 10.0;
                    ui.painter().text(egui::pos2(tx, r.center().y - 7.5), egui::Align2::LEFT_CENTER, disp(x), crate::display::semibold(13.0), pal.text);
                    ui.painter().text(egui::pos2(tx, r.center().y + 8.5), egui::Align2::LEFT_CENTER, format!("@{}", x.name), crate::display::regular(11.5), pal.text_muted);
                    let xr = egui::Rect::from_center_size(egui::pos2(r.max.x - 24.0, r.center().y), egui::vec2(22.0, 22.0));
                    let mut on_x = false;
                    if a.confirm_remove == Some(x.id) {
                        let rr = egui::Rect::from_min_max(egui::pos2(r.max.x - 92.0, r.center().y - 12.0), egui::pos2(r.max.x - 14.0, r.center().y + 12.0));
                        let b = ui.put(rr, egui::Button::new(RichText::new(t("Remove")).size(12.0).color(pal.text_on_accent)).fill(pal.danger).corner_radius(6.0));
                        if b.clicked() {
                            todo = Some(Do::Remove(x.id));
                        }
                        on_x = true;
                    } else if resp.hovered() {
                        let xh = ui.interact(xr, ui.id().with(("remove", x.id)), egui::Sense::click());
                        if xh.hovered() {
                            ui.painter().rect_filled(xr, 6.0, pal.pill_hover);
                        }
                        crate::plush::paint(ui.painter(), xr.shrink(4.0), "x", if xh.hovered() { pal.text } else { pal.text_muted });
                        if xh.clicked() {
                            a.confirm_remove = Some(x.id);
                        }
                        on_x = xh.hovered();
                        xh.on_hover_text(t("Remove from this computer"));
                    }
                    if resp.clicked() && !on_x && !busy {
                        todo = Some(Do::Switch(x.id));
                    }
                }
                if let Some(e) = &a.add_error {
                    pad(ui, 16.0, 4.0, |ui| {
                        ui.label(RichText::new(e).size(12.0).color(pal.danger));
                    });
                }
            } else {
                ui.add_space(6.0);
            }
            ui.add_space(2.0);
            if pop_row(ui, "user-plus", "Add account", !a.busy()).clicked() {
                a.adding = true;
                a.add_error = None;
                a.confirm_remove = None;
            }
            ui.add_space(4.0);
            });
        }

        // Block 2: the Settings row — RForge's own door, always here,
        // whichever branch the account state took.
        let (enter2, dy2) = block_enter(elapsed, 2);
        let mut settings_clicked = false;
        ui.scope(|ui| {
            ui.multiply_opacity(enter2);
            ui.add_space(dy2);
            settings_clicked = pop_row(ui, "settings", "Settings", true).clicked();
        });
        if settings_clicked {
            todo = Some(Do::Settings);
        }
        // Block 2b: My Shells — the fuel gauge for Ruppy, one row below
        // Settings, same language as the rest of the sheet.
        let mut shells_clicked = false;
        ui.scope(|ui| {
            ui.multiply_opacity(enter2);
            ui.add_space(dy2 * 0.4);
            let remaining = self.ruppy.quota().map(|q| q.remaining());
            shells_clicked = shells_row(ui, remaining).clicked();
        });
        if shells_clicked {
            todo = Some(Do::Usage);
        }
        // The footer action row: sign out when in, re-check when out.
        if !a.adding {
            if signed {
                if pop_row(ui, "logout", "Sign out", !a.busy()).clicked() {
                    todo = Some(Do::SignOut);
                }
            } else if !checking {
                if pop_row(ui, "refresh", "Check the session again", !a.busy()).clicked() {
                    todo = Some(Do::Retry);
                }
            }
        }

        // Block 3: the account's facts as quiet chips, and the build's own
        // version whispered at the very bottom.
        let (enter3, dy3) = block_enter(elapsed, 3);
        if signed {
            divider(ui);
            ui.scope(|ui| {
            ui.multiply_opacity(enter3);
            ui.add_space(dy3);
            pad(ui, 14.0, 8.0, |ui| {
                let avatar = match a.avatar() {
                    Some(l) => if l.r15 { t("R15 avatar") } else { t("R6 avatar") },
                    None => t("default body"),
                };
                let place = match a.source {
                    Some(CookieSource::Keyring) | Some(CookieSource::File { imported: true }) => t("Saved in the system keyring"),
                    _ => t("Saved in a cookie file"),
                };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if let Some(id) = active {
                        let label = format!("ID {id}");
                        if fact_chip(ui, &label).on_hover_text(format!("{place}\n{}", t("Click to copy"))).clicked() {
                            ui.ctx().copy_text(id.to_string());
                        }
                    }
                    fact_chip(ui, &avatar);
                });
            });
            });
        }
        ui.scope(|ui| {
        ui.multiply_opacity(enter3);
        ui.add_space(dy3);
        pad(ui, 14.0, 2.0, |ui| {
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(format!("RForge v{}", env!("CARGO_PKG_VERSION"))).size(9.0).color(pal.text_dim));
            });
            ui.add_space(2.0);
        });
        });

        match todo {
            Some(Do::Switch(id)) => {
                a.confirm_remove = None;
                a.switch_to(id);
            }
            Some(Do::Remove(id)) => {
                a.confirm_remove = None;
                a.remove_account(id);
            }
            Some(Do::SignOut) => a.sign_out(),
            Some(Do::Retry) => a.sign_in(),
            Some(Do::BrowserSignIn) => a.browser_sign_in(),
            Some(Do::Settings) => {
                // The same surface as the old rail's gear: rustudio settings.
                // The popover collapses out behind the settings window.
                begin_popover_close();
                self.ui.studio_settings.open_at("rustudio", false);
            }
            Some(Do::Usage) => {
                // My Shells: the full-screen usage page. The popover collapses
                // out behind it exactly like it does for Settings.
                begin_popover_close();
                self.usage_screen.open_screen();
            }
            None => {}
        }
    }

    /// Paints the top-right account profile circle with the signed-in user's
    /// circular avatar headshot (falling back to the default user icon).
    pub(crate) fn paint_account_avatar(&mut self, ui: &egui::Ui, r: egui::Rect) {
        let pal = crate::start_page::home::palette_for(ui.ctx());
        let signed = self.game.account.signed_in();
        let fill = if signed { pal.accent } else { pal.pill_bg };
        ui.painter().circle_filled(r.center(), r.width() * 0.5, fill);
        if let Some(id) = self.game.account.user_id() {
            let circular = if self.game.account.is_ui_preview() {
                None
            } else {
                poll_circular_headshot(ui.ctx(), id)
            };
            if let Some(tex) = circular
                .or_else(|| self.game.account.head_texture(id).cloned())
            {
                egui::Image::new(&tex).corner_radius(r.width() * 0.5).paint_at(ui, r);
                return;
            }
        }
        let icon_col = if signed { pal.text_on_accent } else { pal.text };
        crate::plush::paint(ui.painter(), r.shrink(5.0), "user", icon_col);
    }

}

/// The blink: 0 eyes open, 1 lid closed. One quiet 360 ms close every ~4.7 s;
/// the sin^1.35 profile eases in and out so it reads as a lid, not a switch.
fn crab_blink(t: f64) -> f32 {
    const PERIOD: f64 = 4.7;
    const DUR: f64 = 0.36;
    let bt = t.rem_euclid(PERIOD);
    if bt >= DUR {
        return 0.0;
    }
    let x = (bt / DUR) as f32;
    (x * std::f32::consts::PI).sin().powf(1.35)
}

/// Elide `s` with a trailing … to fit `max` logical pixels.
fn fit_text(ui: &egui::Ui, s: &str, font: &egui::FontId, max: f32) -> String {
    let fits = |t: &str| ui.painter().layout_no_wrap(t.to_string(), font.clone(), egui::Color32::WHITE).size().x <= max;
    if fits(s) {
        return s.to_string();
    }
    for n in (1..s.chars().count()).rev() {
        let candidate: String = s.chars().take(n).collect::<String>() + "…";
        if fits(&candidate) {
            return candidate;
        }
    }
    "…".to_string()
}

/// A small rounded status chip with a coloured dot, painted absolutely —
/// used inside the identity plate, which owns its own pixels.
fn paint_chip(p: &egui::Painter, top_left: egui::Pos2, label: &str, color: egui::Color32, pal: &theme::ThemePalette) {
    let font = crate::display::semibold(11.0);
    let text_w = p.layout_no_wrap(label.to_string(), font.clone(), pal.text).size().x;
    let w = text_w + 25.0;
    let h = 20.0;
    let r = egui::Rect::from_min_size(top_left, egui::vec2(w, h));
    p.rect_filled(r, egui::CornerRadius::same(10), crate::motion::fade(color, 0.16));
    p.circle_filled(egui::pos2(r.min.x + 9.0, r.center().y), 3.4, color);
    p.text(egui::pos2(r.min.x + 16.0, r.center().y), egui::Align2::LEFT_CENTER, label, font, pal.text);
}

/// The hero sign-in: a two-line accent row — a world chip, then the label
/// and its one-line promise — with a glow under it and an arrow that
/// nudges on hover. This is the door almost everyone takes in.
fn browser_signin_button(ui: &mut egui::Ui, enabled: bool) -> egui::Response {
    let pal = crate::start_page::home::palette_for(ui.ctx());
    let h = 48.0;
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let hov = crate::motion::hover(ui.ctx(), resp.id.with("hov"), enabled && resp.hovered());
    let press = crate::motion::press(ui.ctx(), resp.id.with("press"), enabled && resp.is_pointer_button_down_on());
    let r = crate::motion::scale(r, crate::motion::press_scale(press));
    let p = ui.painter();
    if enabled {
        p.add(egui::epaint::Shadow {
            offset: [0, 5],
            blur: (12.0 + 8.0 * hov) as u8,
            spread: 0,
            color: crate::motion::fade(pal.accent_hero, 0.45 + 0.25 * hov),
        }.as_shape(r, egui::CornerRadius::same(12)));
    }
    let base = if enabled { crate::motion::mix(pal.accent_hero, Color32::WHITE, 0.12 * hov) } else { pal.pill_bg };
    p.rect_filled(r, egui::CornerRadius::same(12), base);
    // Leading world chip.
    let chip = Rect::from_center_size(Pos2::new(r.min.x + 15.0 + 15.0, r.center().y), Vec2::splat(30.0));
    p.circle_filled(chip.center(), 15.0, crate::motion::fade(if enabled { pal.text_on_accent } else { pal.text_dim }, 0.18));
    crate::plush::paint(p, chip.shrink(8.0), "world", if enabled { pal.text_on_accent } else { pal.text_dim });
    let tx = chip.max.x + 11.0;
    let fg = if enabled { pal.text_on_accent } else { pal.text_muted };
    p.text(Pos2::new(tx, r.center().y - 8.0), egui::Align2::LEFT_CENTER, t("Sign in with your browser"), crate::display::semibold(13.0), fg);
    p.text(
        Pos2::new(tx, r.center().y + 8.5),
        egui::Align2::LEFT_CENTER,
        t("Confirm a code on roblox.com"),
        egui::FontId::proportional(10.0),
        if enabled { Color32::from_white_alpha(205) } else { pal.text_dim },
    );
    // Trailing chevron, sliding a touch on hover.
    let ax = r.max.x - 16.0 - 4.0 * hov;
    crate::plush::paint(p, Rect::from_center_size(Pos2::new(ax, r.center().y), Vec2::splat(15.0)), "arrow-right", fg);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// The quiet toggle under the hero row: chevron + whisper label, unfolding
/// the .ROBLOSECURITY cookie fallback.
fn quiet_toggle(ui: &mut egui::Ui, open: bool, label: &str) -> egui::Response {
    let pal = crate::start_page::home::palette_for(ui.ctx());
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::click());
    let hov = crate::motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
    if hov > 0.02 {
        ui.painter().rect_filled(r, egui::CornerRadius::same(7), crate::motion::fade(pal.hover, hov));
    }
    let col = crate::motion::mix(pal.text_muted, pal.text, hov);
    crate::plush::paint(ui.painter(), Rect::from_center_size(Pos2::new(r.min.x + 8.0 + 6.5, r.center().y), Vec2::splat(13.0)), if open { "chevron-up" } else { "chevron-down" }, col);
    ui.painter().text(Pos2::new(r.min.x + 25.0, r.center().y), egui::Align2::LEFT_CENTER, t(label), egui::FontId::proportional(11.5), col);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// The cookie sign-in, redesigned: an outlined accent pill with a real key
/// glyph — it embosses what it does — instead of a plain bordered button.
fn key_signin_button(ui: &mut egui::Ui, enabled: bool, label: &str, pal: &theme::ThemePalette) -> egui::Response {
    let fg = if enabled { pal.accent } else { pal.text_dim };
    let (r, resp) = ui.allocate_exact_size(egui::vec2(104.0, 30.0), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let hov = crate::motion::hover(ui.ctx(), resp.id.with("hov"), enabled && resp.hovered());
    let press = crate::motion::press(ui.ctx(), resp.id.with("press"), enabled && resp.is_pointer_button_down_on());
    let r = crate::motion::scale(r, crate::motion::press_scale(press));
    let p = ui.painter();
    if enabled {
        p.rect_filled(r, egui::CornerRadius::same(9), crate::motion::fade(pal.accent, 0.10 + 0.10 * hov));
    } else {
        p.rect_filled(r, egui::CornerRadius::same(9), pal.card);
    }
    p.rect_stroke(
        r,
        egui::CornerRadius::same(9),
        egui::Stroke::new(1.0, if enabled { crate::motion::mix(pal.accent, pal.accent_hover, hov) } else { pal.border }),
        egui::StrokeKind::Inside,
    );
    let font = crate::display::semibold(12.5);
    let lw = ui.painter().layout_no_wrap(label.to_string(), font.clone(), fg).size().x;
    let total = 14.0 + 5.0 + lw;
    let ix = r.center().x - total * 0.5;
    crate::plush::paint(p, Rect::from_center_size(Pos2::new(ix + 7.0, r.center().y), Vec2::splat(13.0)), "key", fg);
    p.text(Pos2::new(ix + 14.0 + 5.0, r.center().y), egui::Align2::LEFT_CENTER, label, font, fg);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// A full-width capsule action: icon and label centred as one group,
/// hover wash, press squeeze.
fn capsule_action(ui: &mut egui::Ui, icon: &str, label: &str, w: f32) -> egui::Response {
    let pal = crate::start_page::home::palette_for(ui.ctx());
    let h = 38.0;
    let label_cow = t(label);
    let label = label_cow.as_ref();
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
    let hov = crate::motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
    let press = crate::motion::press(ui.ctx(), resp.id.with("press"), resp.is_pointer_button_down_on());
    let r = crate::motion::scale(r, crate::motion::press_scale(press));
    let p = ui.painter();
    p.rect_filled(r, egui::CornerRadius::same(12), crate::motion::mix(pal.pill_bg, pal.pill_hover, hov));
    p.rect_stroke(
        r,
        egui::CornerRadius::same(12),
        egui::Stroke::new(1.0, crate::motion::mix(pal.border, pal.accent, 0.18 + 0.45 * hov)),
        egui::StrokeKind::Inside,
    );
    let font = crate::display::semibold(12.5);
    let lw = ui.painter().layout_no_wrap(label.to_string(), font.clone(), pal.text).size().x;
    let total = 14.0 + 6.0 + lw;
    let ix = r.center().x - total * 0.5;
    crate::plush::paint(p, egui::Rect::from_center_size(egui::pos2(ix + 7.0, r.center().y), egui::vec2(14.0, 14.0)), icon, crate::motion::mix(pal.text_muted, pal.text, hov));
    p.text(
        egui::pos2(ix + 14.0 + 6.0, r.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font,
        crate::motion::mix(pal.text_muted, pal.text, hov),
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// The overlined label above a group of rows (SWITCH ACCOUNT), the same
/// system voice as the rail's JUMP TO / GROUPS.
fn overline_row(ui: &mut egui::Ui, label: &str) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        ui.add(egui::Label::new(
            RichText::new(label)
                .size(9.0)
                .strong()
                .extra_letter_spacing(1.6)
                .color(crate::start_page::home::palette_for(ui.ctx()).text_dim),
        ));
    });
    ui.add_space(6.0);
}

fn disp(a: &SavedAccount) -> &str {
    if a.display_name.is_empty() { &a.name } else { &a.display_name }
}

/// A section with side and vertical padding.
fn pad(ui: &mut egui::Ui, x: f32, y: f32, f: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().inner_margin(egui::Margin::symmetric(x as i8, y as i8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        f(ui);
    });
}

fn divider(ui: &mut egui::Ui) {
    let pal = crate::start_page::home::palette_for(ui.ctx());
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 0.0, pal.divider);
}


/// A full-width menu row: icon and label, hover highlight.
/// The My Shells row: the coin, the label, and today's remaining count on
/// the right. Mirrors pop_row's rhythm, with brand art instead of a glyph.
fn shells_row(ui: &mut egui::Ui, remaining: Option<i64>) -> egui::Response {
    let pal = crate::start_page::home::palette_for(ui.ctx());
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 44.0), egui::Sense::click());
    let hov = crate::motion::hover(ui.ctx(), resp.id.with("shells_hov"), resp.hovered());
    let press = crate::motion::press(ui.ctx(), resp.id.with("shells_press"), resp.is_pointer_button_down_on());
    let plate = Rect::from_min_size(egui::pos2(r.min.x + 10.0, r.min.y + 2.0), egui::vec2((r.width() - 20.0).max(40.0), 40.0));
    let draw = crate::motion::scale(plate, crate::motion::press_scale(press));
    let p = ui.painter();
    p.rect_filled(draw, egui::CornerRadius::same(12), crate::motion::mix(pal.card, pal.card_hover, hov));
    p.rect_stroke(draw, egui::CornerRadius::same(12), Stroke::new(1.0, crate::motion::mix(pal.border_subtle, pal.accent, 0.12 + 0.36 * hov)), egui::StrokeKind::Inside);
    let ir = egui::Rect::from_center_size(egui::pos2(draw.min.x + 24.0, draw.center().y), egui::vec2(25.0, 25.0));
    p.circle_filled(ir.center(), 15.0, crate::motion::fade(pal.accent, 0.10 + 0.08 * hov));
    crate::usage_screen::paint_coin(p, ui.ctx(), ir);
    p.text(
        egui::pos2(draw.min.x + 46.0, draw.center().y),
        egui::Align2::LEFT_CENTER,
        t("My Shells"),
        crate::display::regular(13.5),
        pal.text,
    );
    if let Some(remaining) = remaining {
        let font = crate::display::semibold(10.5);
        let label = t("{n} today").replace("{n}", &remaining.to_string());
        let tw = p.layout_no_wrap(label.clone(), font.clone(), pal.accent).size().x;
        let chip = egui::Rect::from_center_size(egui::pos2(draw.max.x - 12.0 - (tw + 18.0) * 0.5, draw.center().y), egui::vec2(tw + 18.0, 23.0));
        p.rect_filled(chip, egui::CornerRadius::same(12), crate::motion::mix(pal.accent_soft, pal.pill_hover, 0.35 * hov));
        p.rect_stroke(chip, egui::CornerRadius::same(12), Stroke::new(1.0, crate::motion::fade(pal.accent, 0.16)), egui::StrokeKind::Inside);
        p.text(chip.center(), egui::Align2::CENTER_CENTER, label, font, pal.accent);
    }
    ui.add_space(5.0);
    let resp = resp.on_hover_text(t("How many Shells Ruppy has left today — and how to get more."));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn pop_row(ui: &mut egui::Ui, icon: &str, label: &str, enabled: bool) -> egui::Response {
    let pal = crate::start_page::home::palette_for(ui.ctx());
    let label_cow = t(label);
    let label = label_cow.as_ref();
    let sense = if enabled { egui::Sense::click() } else { egui::Sense::hover() };
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 44.0), sense);
    let hov = crate::motion::hover(ui.ctx(), resp.id.with("hov"), enabled && resp.hovered());
    let press = crate::motion::press(ui.ctx(), resp.id.with("press"), enabled && resp.is_pointer_button_down_on());
    let plate = Rect::from_min_size(egui::pos2(r.min.x + 10.0, r.min.y + 2.0), egui::vec2((r.width() - 20.0).max(40.0), 40.0));
    let draw = crate::motion::scale(plate, crate::motion::press_scale(press));
    let p = ui.painter();
    p.rect_filled(draw, CornerRadius::same(12), crate::motion::mix(pal.card, pal.card_hover, if enabled { hov } else { 0.0 }));
    p.rect_stroke(draw, CornerRadius::same(12), Stroke::new(1.0, crate::motion::mix(pal.border_subtle, pal.accent, 0.12 + 0.36 * hov)), egui::StrokeKind::Inside);
    let c = if enabled { pal.text } else { pal.text_dim };
    let ir = egui::Rect::from_center_size(egui::pos2(draw.min.x + 24.0, draw.center().y), egui::vec2(19.0, 19.0));
    crate::plush::paint(p, ir, icon, if enabled { crate::motion::mix(pal.text_muted, pal.accent, 0.68 + 0.25 * hov) } else { pal.divider });
    p.text(egui::pos2(draw.min.x + 46.0, draw.center().y), egui::Align2::LEFT_CENTER, label, crate::display::regular(13.5), c);
    if enabled {
        let arrow_x = draw.max.x - 18.0 - 2.0 * hov;
        crate::plush::paint(p, Rect::from_center_size(egui::pos2(arrow_x, draw.center().y), Vec2::splat(13.0)), "chevron-right", crate::motion::mix(pal.text_dim, pal.accent, 0.45 + 0.45 * hov));
    }
    ui.add_space(5.0);
    resp.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default })
}


/// A quiet, clickable fact chip for the account footer.
fn fact_chip(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let pal = crate::start_page::home::palette_for(ui.ctx());
    let font = crate::display::regular(11.0);
    let tw = ui.painter().layout_no_wrap(label.to_string(), font.clone(), pal.text).size().x;
    let (r, resp) = ui.allocate_exact_size(egui::vec2(tw + 18.0, 22.0), egui::Sense::click());
    let hov = crate::motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
    let p = ui.painter();
    p.rect_filled(r, egui::CornerRadius::same(11), crate::motion::mix(pal.pill_bg, pal.pill_hover, hov));
    p.text(r.center(), egui::Align2::CENTER_CENTER, label, font, pal.text_muted);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The success beat after an interactive sign-in (browser code, pasted
/// cookie, switch, retry): a scrim draws down, a ring strokes itself in,
/// a check lands inside it, an accent blooms once underneath — then
/// "Welcome back" rises in Epilogue and the beat hands over to the
/// profile popover, which opens with its own stagger. Any tap ends it
/// early. Returns `true` when the overlay is finished and the popover
/// should open.
fn paint_signin_success(ctx: &egui::Context, account: &crate::account::Account) -> bool {
    let pal = crate::start_page::home::palette_for(ctx);
    let screen = crate::ui_bounds::window_rect(ctx);
    let Some(at) = account.success_at else {
        return true;
    };
    let el = at.elapsed().as_secs_f32();
    let anim = crate::motion::enabled();
    let dur = if anim { 1.7_f32 } else { 0.85 };
    // A tap, Enter or Esc skips the beat (and opens the profile).
    let skip = ctx.input(|i| {
        i.pointer.any_pressed() || i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Escape)
    });
    if skip {
        return true;
    }
    let finished = el >= dur;
    let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("rforge_signin_success"));
    let p = ctx.layer_painter(layer);
    // The scrim breathes in, holds, and breathes out at the very end.
    let fade_in = crate::motion::ease_out((el / 0.20).clamp(0.0, 1.0));
    let fade_out = crate::motion::ease_out(((dur - el) / 0.32).clamp(0.0, 1.0));
    let scrim = 0.55 * fade_in.min(fade_out);
    p.rect_filled(screen, 0.0, Color32::from_black_alpha((scrim * 255.0) as u8));

    let unit = screen.height().min(screen.width());
    let center = Pos2::new(screen.center().x, screen.center().y - unit * 0.045);
    let ring_r = unit * 0.103;
    let stroke_w = (unit * 0.0125).clamp(2.6, 4.2);
    // One soft bloom under everything, cresting mid-draw.
    let bloom_t = crate::motion::ease_out(((el - 0.06) / 0.85).clamp(0.0, 1.0));
    let bloom = (bloom_t * std::f32::consts::PI).sin();
    crate::motion::radial_glow(&p, center, ring_r * 3.2, pal.accent_hero, 0.14 + 0.15 * bloom);
    // The track: a faint full circle the arc is drawn over.
    p.circle_stroke(center, ring_r, Stroke::new(stroke_w, crate::motion::fade(pal.accent_hero, 0.16)));
    // The arc: sweeps from the top, easing out.
    let ring_t = if anim { crate::motion::progress((el - 0.09).max(0.0), 0.66) } else { 1.0 };
    if ring_t > 0.0 {
        let segments = 44;
        let full = std::f32::consts::TAU;
        let sweep = full * ring_t;
        let start = -std::f32::consts::FRAC_PI_2;
        for s in 0..segments {
            let a0 = start + sweep * (s as f32 / segments as f32);
            let a1 = start + sweep * ((s + 1) as f32 / segments as f32);
            p.line_segment(
                [
                    Pos2::new(center.x + a0.cos() * ring_r, center.y + a0.sin() * ring_r),
                    Pos2::new(center.x + a1.cos() * ring_r, center.y + a1.sin() * ring_r),
                ],
                Stroke::new(stroke_w, pal.accent_hero),
            );
        }
    }
    // The check: two strokes, drawn in order, round cap feel via overlap.
    let check_t = if anim { crate::motion::progress((el - 0.52).max(0.0), 0.36) } else { 1.0 };
    if check_t > 0.0 {
        let a = Pos2::new(center.x - ring_r * 0.46, center.y + ring_r * 0.04);
        let b = Pos2::new(center.x - ring_r * 0.13, center.y + ring_r * 0.37);
        let c = Pos2::new(center.x + ring_r * 0.52, center.y - ring_r * 0.36);
        let check_w = (unit * 0.021).clamp(3.4, 6.0);
        let check_col = pal.text;
        let seg1 = (check_t / 0.42).clamp(0.0, 1.0);
        let seg2 = ((check_t - 0.40) / 0.60).clamp(0.0, 1.0);
        if seg1 > 0.0 {
            let end = a + (b - a) * crate::motion::ease_out(seg1);
            p.line_segment([a, end], Stroke::new(check_w, check_col));
        }
        if seg2 > 0.0 {
            let end = b + (c - b) * crate::motion::ease_out(seg2);
            p.line_segment([b, end], Stroke::new(check_w, check_col));
        }
    }
    // The words rise in last.
    let text_t = if anim { crate::motion::ease_out(((el - 0.60) / 0.34).clamp(0.0, 1.0)) } else { 1.0 };
    if text_t > 0.0 {
        let rise = (1.0 - text_t) * 10.0;
        let title_size = (unit * 0.060).clamp(17.0, 26.0);
        let title_y = center.y + ring_r + 26.0 + rise;
        p.text(
            Pos2::new(center.x, title_y),
            egui::Align2::CENTER_CENTER,
            t("Welcome back"),
            crate::display::extrabold(title_size),
            crate::motion::fade(pal.text, text_t),
        );
        let sub_y = title_y + title_size * 0.78 + 12.0;
        let sub = match account.names() {
            Some((handle, _)) => format!("@{} · {}", handle, t("Signed in")),
            None => t("Signed in").into_owned(),
        };
        p.text(
            Pos2::new(center.x, sub_y),
            egui::Align2::CENTER_CENTER,
            sub,
            crate::display::regular(12.5),
            crate::motion::fade(pal.text_muted, text_t),
        );
    }
    if !finished {
        ctx.request_repaint();
    }
    finished
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_popover_height_respects_top_and_bottom_anchors() {
        for h in [360.0, 660.0, 900.0] {
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, h));
            let top = Rect::from_min_size(Pos2::new(744.0, 6.0), Vec2::splat(44.0));
            let top_h = account_popover_max_height(screen, top, false);
            assert!(top.max.y + 10.0 + top_h <= screen.max.y - 8.0 + 0.01);
            let bottom = Rect::from_min_size(Pos2::new(744.0, h - 58.0), Vec2::splat(44.0));
            let bottom_h = account_popover_max_height(screen, bottom, true);
            assert!(bottom.min.y - 10.0 - bottom_h >= screen.min.y + 8.0 - 0.01);
        }
    }

    #[test]
    fn account_popup_grows_past_sizing_default_and_still_scrolls_on_phone() {
        for (screen_h, expected_h) in [(900.0, 460.0), (360.0, 292.0)] {
            let ctx = egui::Context::default();
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, screen_h));
            let anchor = Rect::from_min_size(Pos2::new(744.0, 6.0), Vec2::splat(44.0));
            let max_h = account_popover_max_height(screen, anchor, false);
            let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("test_account_popup"));
            let mut measured = 0.0;
            for frame in 0..3 {
                let output = ctx.run(egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(frame as f64 * 0.1),
                    ..Default::default()
                }, |ctx| {
                    let shown = egui::Popup::new(egui::Id::new("test_account_popup"), ctx.clone(), anchor, layer)
                        .kind(egui::PopupKind::Popup)
                        .align(egui::RectAlign::BOTTOM_END)
                        .align_alternatives(&[])
                        .gap(10.0)
                        .frame(egui::Frame::new())
                        .show(|ui| {
                            ui.set_max_height(max_h);
                            ui.set_width(344.0);
                            egui::ScrollArea::vertical()
                                .auto_shrink([true, true])
                                .max_height(max_h)
                                .show(|ui| {
                                    ui.allocate_exact_size(Vec2::new(320.0, 460.0), egui::Sense::hover());
                                });
                        })
                        .unwrap();
                    measured = shown.response.rect.height();
                    assert!(screen.contains_rect(shown.response.rect), "{:?}", shown.response.rect);
                });
                output.drop_without_applying_deltas();
            }
            assert!((measured - expected_h).abs() < 1.0, "{screen_h}: measured {measured}, expected {expected_h}");
        }
    }
}
