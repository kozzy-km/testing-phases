//! Roblox account window (docs/AUTH.md): one sign-in, the session cookie from the
//! login keyring (imported once from ~/.config/rustudio/roblox-cookie).
//! Network and keyring work runs on background threads; results come back
//! over a channel and are polled each frame. The cookie never reaches this
//! module: it stays inside rustudio_account's Session.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use egui::{CornerRadius, Pos2, Rect, RichText, Stroke, Vec2};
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

#[path = "account_destination.rs"]
mod destination;
pub(crate) use destination::Picker;

impl Editor {
    pub fn account_window(&mut self, ctx: &egui::Context) {
        if self.game.account.open || self.cloud_upload_mode().is_some() {
            self.game.account.restore();
        }
        if self.game.account.take_changed() {
            self.cloud.forget_lists();
            self.start.forget_lists();
        }
        if self.game.account.signed_in() || self.game.account.open {
            self.game.account.heads(ctx);
            if let Some(id) = self.game.account.user_id() {
                let _ = poll_circular_headshot(ctx, id);
            }
        }
        if self.game.account.open {
            self.account_popover(ctx);
        }
        self.roblox_destination_window(ctx);
    }

    /// The account dropdown under the top-right account button.
    fn account_popover(&mut self, ctx: &egui::Context) {
        const W: f32 = 316.0;
        let button = self.ui_rects.get("account").copied();
        let screen = crate::ui_bounds::window_rect(ctx);
        // Anchor to the button itself and let egui pick the side that fits: the
        // Start Page's account button is at the *bottom* of the rail, so a
        // hard-coded "below the button" position pushed the dialog off screen.
        // With no button on screen (the first-launch setup), it opens in the
        // top-right corner instead.
        let anchor = button.unwrap_or_else(|| {
            let right = screen.max.x - 8.0;
            let left = (right - W).max(screen.min.x + 8.0);
            egui::Rect::from_min_max(
                egui::pos2(left, screen.min.y + 8.0),
                egui::pos2(right, screen.min.y + 8.0),
            )
        });
        let pal = theme::current();
        let frame = egui::Frame::new()
            .fill(pal.popup_bg)
            .stroke(egui::Stroke::new(1.0, pal.border))
            .corner_radius(14.0)
            .shadow(egui::epaint::Shadow {
                offset: [0, 6],
                blur: 18,
                spread: 0,
                color: egui::Color32::from_black_alpha(if pal.is_light { 45 } else { 110 }),
            });
        let shown = egui::Popup::new(
            egui::Id::new("account_popover"), ctx.clone(), anchor, egui::LayerId::background(),
        )
        .kind(egui::PopupKind::Menu)
        .gap(6.0)
        .frame(frame)
        .show(|ui| {
            ui.set_width(W);
            ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
            self.account_contents(ui);
        })
        .expect("account popup is open");
        // Click outside (not on the button, which toggles) or Esc closes it.
        let outside = ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer.interact_pos().is_some_and(|p| {
                    !shown.response.rect.contains(p) && !button.is_some_and(|b| b.contains(p))
                })
        });
        let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if outside || esc {
            self.game.account.open = false;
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

    fn account_contents(&mut self, ui: &mut egui::Ui) {
        enum Do {
            Switch(u64),
            Remove(u64),
            SignOut,
            Retry,
            BrowserSignIn,
        }
        let pal = theme::current();
        let mut todo: Option<Do> = None;
        let a = &mut self.game.account;
        let accounts = a.accounts();
        let signed = a.signed_in();
        let checking = matches!(a.state, SessionState::Checking(_));
        let active = a.active_id();
        let me = active.and_then(|id| accounts.iter().find(|x| x.id == id).cloned());
        let time = ui.ctx().input(|i| i.time);

        // ---- The identity plate ---------------------------------------
        // One card the whole sheet is anchored to: the face (or Ruppy), the
        // handle, and a status chip, on an accent-warmed gradient with a
        // glow pooling behind it.
        pad(ui, 8.0, 8.0, |ui| {
            let w = ui.available_width();
            let h = 74.0;
            let (r, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
            let p = ui.painter().clone();
            crate::motion::gradient(&p, r, crate::motion::mix(pal.card, pal.accent_soft, 0.55), pal.card, false);
            crate::motion::radial_glow(&p, Pos2::new(r.max.x - r.width() * 0.12, r.min.y + 4.0), r.width() * 0.55, pal.accent_hero, 0.20);
            p.rect_stroke(r, CornerRadius::same(14), Stroke::new(1.0, crate::motion::mix(pal.border, pal.accent, 0.30)), egui::StrokeKind::Inside);
            let cy = r.center().y;
            // The face, or Ruppy presiding over sign-in.
            let side = 54.0;
            let hr = Rect::from_center_size(Pos2::new(r.min.x + 12.0 + side * 0.5, cy), Vec2::splat(side));
            match (&me, signed || checking) {
                (Some(m), true) => {
                    a.paint_head(ui, hr, m.id, &m.name);
                    p.circle_stroke(hr.center(), side * 0.5 + 1.5, Stroke::new(2.0, crate::motion::fade(pal.accent, 0.8)));
                    if signed {
                        let dot = Pos2::new(hr.max.x - 3.0, hr.max.y - 3.0);
                        p.circle_filled(dot, 5.0, pal.success);
                        p.circle_stroke(dot, 5.0, Stroke::new(2.0, pal.card));
                    }
                }
                _ => {
                    let blink = if crate::motion::enabled() { crab_blink(time) } else { 0.0 };
                    crate::icons::paint_logo_blink(&p, hr, pal.text, blink);
                    if crate::motion::enabled() {
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
                    }
                }
            }
            let tx = hr.max.x + 10.0;
            let tw = (r.max.x - tx - 10.0).max(20.0);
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
            let name_font = egui::FontId::proportional(15.5);
            p.text(
                Pos2::new(tx, cy - 15.0),
                egui::Align2::LEFT_CENTER,
                fit_text(ui, &name, &name_font, tw),
                name_font,
                pal.text,
            );
            let sub_font = egui::FontId::proportional(11.5);
            p.text(
                Pos2::new(tx, cy + 1.0),
                egui::Align2::LEFT_CENTER,
                fit_text(ui, &sub, &sub_font, tw),
                sub_font,
                pal.text_muted,
            );
            // Line 3: the status chip, hand-painted so it sits flush with
            // the painted plate.
            let (chip_label, chip_color) = if signed {
                (t("Signed in").into_owned(), pal.success)
            } else if checking {
                (t("Signing in").into_owned(), pal.warning)
            } else {
                (t("Working offline").into_owned(), pal.text_dim)
            };
            paint_chip(&p, Pos2::new(tx, cy + 9.0), &chip_label, chip_color, &pal);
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
        if signed {
            pad(ui, 10.0, 8.0, |ui| {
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
                    if capsule_action(ui, "world", &t("Roblox profile"), w).clicked() {
                        if let Some(id) = active {
                            crate::browser::open_url(ui.ctx(), &format!("https://www.roblox.com/users/{id}/profile"));
                        }
                    }
                });
            });
            divider(ui);
        }

        if a.adding || (!signed && !checking && accounts.is_empty()) {
            // Add account: the browser flow first, the cookie as the quiet
            // fallback underneath.
            pad(ui, 14.0, 12.0, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(2.0);
                    ui.label(RichText::new(t("Add account")).size(13.0).strong().color(pal.text));
                });
                ui.add_space(8.0);
                let field = ui.add(
                    egui::TextEdit::singleline(&mut a.cookie_input)
                        .password(true)
                        .hint_text(t("Paste .ROBLOSECURITY cookie"))
                        .margin(egui::vec2(8.0, 6.0))
                        .desired_width(f32::INFINITY),
                );
                // (not back from a loss: a soft keyboard the user hid
                // releases the focus — android/keyboard.rs)
                // (nor during a browser sign-in: the code is what matters,
                // and the soft keyboard would cover it)
                if a.adding && a.quick.is_none() && a.cookie_input.is_empty() && !field.has_focus() && !field.lost_focus() && a.add_error.is_none() {
                    field.request_focus();
                }
                ui.add_space(6.0);
                ui.label(
                    RichText::new(t("From a browser signed in to roblox.com"))
                        .size(11.5)
                        .color(pal.text_muted),
                );
                if let Some(e) = &a.add_error {
                    ui.add_space(6.0);
                    ui.label(RichText::new(e).size(12.0).color(pal.danger));
                }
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
                    // The browser flow is the way in almost everyone takes, so
                    // it carries the accent; the cookie field below is the
                    // fallback and reads as secondary.
                    let browser = ui.add_enabled(
                        !a.busy(),
                        egui::Button::new(
                            RichText::new(t("Sign in with your browser"))
                                .size(13.5)
                                .strong()
                                .color(pal.text_on_accent),
                        )
                        .fill(if a.busy() { pal.pill_bg } else { pal.accent_hero })
                        .corner_radius(10.0)
                        .min_size(egui::vec2(ui.available_width(), 38.0)),
                    );
                    ui.add_space(4.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new(t("Shows a code to confirm on roblox.com, in the browser you're signed in to"))
                                .size(11.5)
                                .color(pal.text_muted),
                        );
                    });
                    if browser.clicked() {
                        todo = Some(Do::BrowserSignIn);
                    }
                }
                ui.add_space(10.0);
                let mut go = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let row = egui::vec2(ui.available_width(), 28.0);
                ui.allocate_ui_with_layout(row, egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let ready = !a.busy() && !a.cookie_input.trim().is_empty();
                    let label = if a.busy() { t("Signing in…") } else { t("Sign in") };
                    go |= ui
                        .add_enabled(
                            ready,
                            egui::Button::new(RichText::new(label).color(pal.text))
                                .fill(pal.card)
                                .stroke(egui::Stroke::new(1.0, pal.border))
                                .corner_radius(9.0)
                                .min_size(egui::vec2(84.0, 30.0)),
                        )
                        .clicked();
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
            });
        } else {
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
                    a.paint_head(ui, head, x.id, &x.name);
                    let tx = head.max.x + 10.0;
                    ui.painter().text(egui::pos2(tx, r.center().y - 7.5), egui::Align2::LEFT_CENTER, disp(x), egui::FontId::proportional(13.0), pal.text);
                    ui.painter().text(egui::pos2(tx, r.center().y + 8.5), egui::Align2::LEFT_CENTER, format!("@{}", x.name), egui::FontId::proportional(11.5), pal.text_muted);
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
                        rustudio_engine::ti::paint(ui.painter(), xr.shrink(4.0), "x", if xh.hovered() { pal.text } else { pal.text_muted });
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
            divider(ui);
            ui.add_space(4.0);
            if signed {
                if pop_row(ui, "logout", "Sign out", !a.busy()).clicked() {
                    todo = Some(Do::SignOut);
                }
            } else if pop_row(ui, "refresh", "Check the session again", !a.busy()).clicked() {
                todo = Some(Do::Retry);
            }
            ui.add_space(6.0);
        }

        // Footer: the account's facts as quiet chips, and the build's own
        // version whispered at the very bottom.
        if signed {
            divider(ui);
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
        }
        pad(ui, 14.0, 2.0, |ui| {
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(format!("RForge v{}", env!("CARGO_PKG_VERSION"))).size(9.0).color(pal.text_dim));
            });
            ui.add_space(2.0);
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
            None => {}
        }
    }

    /// Paints the top-right account profile circle with the signed-in user's
    /// circular avatar headshot (falling back to the default user icon).
    pub(crate) fn paint_account_avatar(&mut self, ui: &egui::Ui, r: egui::Rect) {
        let pal = theme::current();
        let signed = self.game.account.signed_in();
        let fill = if signed { pal.accent } else { pal.pill_bg };
        ui.painter().circle_filled(r.center(), r.width() * 0.5, fill);
        if let Some(id) = self.game.account.user_id() {
            if let Some(tex) = poll_circular_headshot(ui.ctx(), id)
                .or_else(|| self.game.account.head_texture(id).cloned())
            {
                egui::Image::new(&tex).corner_radius(r.width() * 0.5).paint_at(ui, r);
                return;
            }
        }
        let icon_col = if signed { pal.text_on_accent } else { pal.text };
        rustudio_engine::ti::paint(ui.painter(), r.shrink(5.0), "user", icon_col);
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
    let font = egui::FontId::proportional(10.5);
    let text_w = p.layout_no_wrap(label.to_string(), font.clone(), pal.text).size().x;
    let w = text_w + 22.0;
    let h = 17.0;
    let r = egui::Rect::from_min_size(top_left, egui::vec2(w, h));
    p.rect_filled(r, egui::CornerRadius::same(9), crate::motion::fade(color, 0.16));
    p.circle_filled(egui::pos2(r.min.x + 8.0, r.center().y), 2.6, color);
    p.text(egui::pos2(r.min.x + 14.0, r.center().y), egui::Align2::LEFT_CENTER, label, font, pal.text_muted);
}

/// A full-width capsule action: icon and label centred as one group,
/// hover wash, press squeeze.
fn capsule_action(ui: &mut egui::Ui, icon: &str, label: &str, w: f32) -> egui::Response {
    let pal = theme::current();
    let h = 30.0;
    let label_cow = t(label);
    let label = label_cow.as_ref();
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
    let hov = crate::motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
    let press = crate::motion::press(ui.ctx(), resp.id.with("press"), resp.is_pointer_button_down_on());
    let r = crate::motion::scale(r, crate::motion::press_scale(press));
    let p = ui.painter();
    p.rect_filled(r, egui::CornerRadius::same(9), crate::motion::mix(pal.pill_bg, pal.pill_hover, hov));
    p.rect_stroke(
        r,
        egui::CornerRadius::same(9),
        egui::Stroke::new(1.0, crate::motion::mix(pal.border, pal.border_strong, hov)),
        egui::StrokeKind::Inside,
    );
    let font = egui::FontId::proportional(12.0);
    let lw = ui.painter().layout_no_wrap(label.to_string(), font.clone(), pal.text).size().x;
    let total = 14.0 + 6.0 + lw;
    let ix = r.center().x - total * 0.5;
    rustudio_engine::ti::paint(p, egui::Rect::from_center_size(egui::pos2(ix + 7.0, r.center().y), egui::vec2(14.0, 14.0)), icon, crate::motion::mix(pal.text_muted, pal.text, hov));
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
                .color(theme::current().text_dim),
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
    let pal = theme::current();
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 0.0, pal.divider);
}


/// A full-width menu row: icon and label, hover highlight.
fn pop_row(ui: &mut egui::Ui, icon: &str, label: &str, enabled: bool) -> egui::Response {
    let pal = theme::current();
    let label_cow = t(label);
    let label = label_cow.as_ref();
    let sense = if enabled { egui::Sense::click() } else { egui::Sense::hover() };
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.0), sense);
    let hov = crate::motion::hover(ui.ctx(), resp.id.with("hov"), enabled && resp.hovered());
    if hov > 0.001 {
        ui.painter().rect_filled(
            r.shrink2(egui::vec2(6.0, 1.0)),
            egui::CornerRadius::same(8),
            crate::motion::fade(pal.hover, hov),
        );
    }
    let c = if enabled { pal.text } else { pal.text_dim };
    let ir = egui::Rect::from_center_size(egui::pos2(r.min.x + 30.0, r.center().y), egui::vec2(17.0, 17.0));
    rustudio_engine::ti::paint(ui.painter(), ir, icon, if enabled { pal.text_muted } else { pal.divider });
    ui.painter().text(egui::pos2(r.min.x + 52.0, r.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(13.0), c);
    resp.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default })
}


/// A quiet, clickable fact chip for the account footer.
fn fact_chip(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let pal = theme::current();
    let font = egui::FontId::proportional(11.0);
    let tw = ui.painter().layout_no_wrap(label.to_string(), font.clone(), pal.text).size().x;
    let (r, resp) = ui.allocate_exact_size(egui::vec2(tw + 18.0, 22.0), egui::Sense::click());
    let hov = crate::motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
    let p = ui.painter();
    p.rect_filled(r, egui::CornerRadius::same(11), crate::motion::mix(pal.pill_bg, pal.pill_hover, hov));
    p.text(r.center(), egui::Align2::CENTER_CENTER, label, font, pal.text_muted);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
