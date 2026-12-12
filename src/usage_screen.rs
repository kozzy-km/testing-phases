//! My Shells — the full-screen Shells page, in the language of the welcome
//! wizard and Studio Settings: deep indigo ink, one periwinkle family, glow
//! instead of colour, and spring motion everywhere.
//!
//! Everything on the page comes from the live `/v1/quota` reading that the
//! Ruppy session already carries (see src/ruppy.rs) — used today, the limit,
//! what is left, and the midnight-UTC refill. There is no history endpoint,
//! so every number shown here is either that reading or plain arithmetic on
//! it. Nothing is invented, and there are no plans to upsell.

use std::time::Instant;

use egui::{Color32, RichText, Stroke, Vec2, pos2};

use crate::motion;

const INK_TOP: Color32 = Color32::from_rgb(0x1b, 0x19, 0x36);
const INK_BOT: Color32 = Color32::from_rgb(0x0e, 0x0d, 0x21);
const CARD: Color32 = Color32::from_rgb(0x21, 0x1f, 0x3c);
const CARD_HI: Color32 = Color32::from_rgb(0x2a, 0x28, 0x48);
const LINE: Color32 = Color32::from_rgba_unmultiplied_const(0xb4, 0xb0, 0xe8, 0x26);
const TEXT: Color32 = Color32::from_rgb(0xf4, 0xf2, 0xfb);
const MUTED: Color32 = Color32::from_rgb(0xa9, 0xa6, 0xce);
const FAINT: Color32 = Color32::from_rgb(0x7a, 0x77, 0xa6);
const ACCENT: Color32 = Color32::from_rgb(0xb9, 0xb5, 0xec);
const ACCENT_HI: Color32 = Color32::from_rgb(0xd9, 0xd6, 0xff);
const ACCENT_DEEP: Color32 = Color32::from_rgb(0x8f, 0x8b, 0xd8);
const ON_ACCENT: Color32 = Color32::from_rgb(0x1b, 0x1a, 0x36);

/// The coin, painted exactly like brand art — never tinted.
const COIN: &[u8] = include_bytes!("../assets/ruppy/shells_coin.png");


pub struct UsageScreen {
    pub open: bool,
    opened_at: Option<Instant>,
    /// When the last quota refresh was asked for, so opening the page twice
    /// in a burst does not hammer the worker.
    refreshed_at: Option<Instant>,
}

impl Default for UsageScreen {
    fn default() -> Self {
        Self { open: false, opened_at: None, refreshed_at: None }
    }
}

impl UsageScreen {
    pub fn toggle(&mut self) {
        self.open = !self.open;
        if self.open {
            self.opened_at = Some(Instant::now());
            self.refreshed_at = None; // the first frame asks the worker again
        }
    }

    /// Force the page open (from the Ruppy window's Shells pill and the
    /// profile menu). Replays the ring sweep every time.
    pub fn open_screen(&mut self) {
        self.open = true;
        self.opened_at = Some(Instant::now());
        self.refreshed_at = None;
    }

    pub fn close(&mut self) {
        self.open = false;
    }
}

/// Paint the coin untinted, aspect-fitted into `r`. Shared with the profile
/// menu's "My Shells" row so the artwork reads as one brand object.
pub(crate) fn paint_coin(p: &egui::Painter, ctx: &egui::Context, r: egui::Rect) {
    let tex = coin_texture(ctx);
    let [tw, th] = [tex.size_vec2().x, tex.size_vec2().y];
    let aspect = if th > 0.0 { tw / th } else { 1.0 };
    let (w, h) = if r.width() / r.height() > aspect {
        (r.height() * aspect, r.height())
    } else {
        (r.width(), r.width() / aspect)
    };
    let fitted = egui::Rect::from_center_size(r.center(), Vec2::new(w, h));
    p.image(
        tex.id(),
        fitted,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

fn coin_texture(ctx: &egui::Context) -> egui::TextureHandle {
    let id = egui::Id::new("rforge-shells-coin");
    if let Some(t) = ctx.data_mut(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t;
    }
    let decoded = image::load_from_memory(COIN)
        .expect("embedded Shells coin must be a valid PNG")
        .to_rgba8();
    let size = [decoded.width() as usize, decoded.height() as usize];
    let ci = egui::ColorImage::from_rgba_unmultiplied(size, decoded.as_raw());
    let tex = ctx.load_texture("shells-coin", ci, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

/// An arc between `from` and `to` radians (egui's y-down screen space),
/// approximated by a polyline. Used for the ring instead of a full circle.
fn arc(p: &egui::Painter, center: egui::Pos2, radius: f32, from: f32, to: f32, width: f32, color: Color32) {
    if (to - from).abs() < 0.002 {
        return;
    }
    let span = to - from;
    let steps = ((span.abs() / std::f32::consts::TAU) * 160.0).ceil().max(8.0) as usize;
    let pts: Vec<egui::Pos2> = (0..=steps)
        .map(|i| {
            let a = from + span * (i as f32 / steps as f32);
            pos2(center.x + radius * a.cos(), center.y + radius * a.sin())
        })
        .collect();
    p.add(egui::Shape::line(pts, Stroke::new(width, color)));
}

/// The ring: a track, a glowing value arc sweeping from the top, and the
/// coin in the middle. `t` (0..1) is the sweep's eased progress.
fn paint_ring(p: &egui::Painter, center: egui::Pos2, ring_r: f32, frac: f32, t: f32) {
    let start = -std::f32::consts::FRAC_PI_2;
    arc(p, center, ring_r, 0.0, std::f32::consts::TAU, ring_r * 0.115, CARD_HI);
    // Hairline rims to seat the track into the backdrop.
    arc(p, center, ring_r + ring_r * 0.068, 0.0, std::f32::consts::TAU, 1.0, LINE);
    arc(p, center, ring_r - ring_r * 0.068, 0.0, std::f32::consts::TAU, 1.0, LINE);
    let sweep = std::f32::consts::TAU * frac * t;
    if sweep > 0.0 {
        arc(p, center, ring_r, start, start + sweep, ring_r * 0.155, ACCENT_DEEP.gamma_multiply(0.35));
        arc(p, center, ring_r, start, start + sweep, ring_r * 0.115, ACCENT);
        arc(p, center, ring_r, start, start + sweep, ring_r * 0.055, ACCENT_HI);
        // A round cap riding the arc's head.
        let end = start + sweep;
        p.circle_filled(
            pos2(center.x + ring_r * end.cos(), center.y + ring_r * end.sin()),
            ring_r * 0.088,
            ACCENT_HI,
        );
        p.circle_filled(
            pos2(center.x + ring_r * end.cos(), center.y + ring_r * end.sin()),
            ring_r * 0.048,
            Color32::WHITE,
        );
    }
}

fn backdrop(p: &egui::Painter, rect: egui::Rect, elapsed: f32, anim: bool) {
    motion::gradient(p, rect, INK_TOP, INK_BOT, false);
    let peak = if anim { 0.075 + 0.03 * (elapsed * 0.5).sin().abs() } else { 0.08 };
    motion::radial_glow(p, pos2(rect.min.x + rect.width() * 0.85, rect.min.y + rect.height() * 0.08), rect.width() * 0.46, ACCENT, peak);
    motion::radial_glow(p, pos2(rect.min.x + rect.width() * 0.15, rect.min.y + rect.height() * 0.92), rect.width() * 0.40, ACCENT_DEEP, peak * 0.55);
    p.line_segment(
        [rect.min + Vec2::new(0.0, 0.5), pos2(rect.max.x, rect.min.y + 0.5)],
        Stroke::new(1.0, motion::fade(ACCENT_HI, 0.10)),
    );
}

const STAT_GAP: f32 = 8.0;
const STAT_INNER_PAD: f32 = 10.0;

/// Equal columns must be computed from the row's original width, not from the
/// shrinking `available_width()` after each sibling has allocated.
fn stat_column_width(row_width: f32) -> f32 {
    ((row_width - 2.0 * STAT_GAP) / 3.0).max(1.0)
}

/// Largest size (up to `preferred`) that keeps a single-line value inside the
/// chip. `Painter::fonts_mut` is the mutable font measurement entry point on
/// the egui version pinned by the workspace.
fn fitted_stat_font(ui: &egui::Ui, text: &str, width: f32, preferred: f32, bold: bool) -> egui::FontId {
    let available = (width - 2.0 * STAT_INNER_PAD).max(1.0);
    let measure = |size: f32| {
        let font = if bold { crate::display::extrabold(size) } else { crate::display::semibold(size) };
        let width = ui.painter().fonts_mut(|fonts| {
            fonts
                .layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE)
                .size()
                .x
        });
        (font, width)
    };
    let (font, measured) = measure(preferred);
    if measured <= available {
        return font;
    }
    let floor = if bold { 8.0 } else { 6.5 };
    measure((preferred * available / measured.max(1.0)).clamp(floor, preferred)).0
}

/// One "fact" chip in the stats row: overline caption + value.
fn stat_chip(ui: &mut egui::Ui, width: f32, label: &str, value: &str, tint: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(width, 56.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 14.0, CARD);
    ui.painter().rect_stroke(r, 14.0, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
    // A translated caption may be longer than English on a phone. Clip only
    // this chip's text, never the frame, and fit the value without wrapping.
    let p = ui.painter().with_clip_rect(r.shrink(2.0));
    p.text(
        pos2(r.center().x, r.min.y + 15.0),
        egui::Align2::CENTER_CENTER,
        label,
        fitted_stat_font(ui, label, width, 9.0, false),
        FAINT,
    );
    p.text(
        pos2(r.center().x, r.min.y + 37.0),
        egui::Align2::CENTER_CENTER,
        value,
        fitted_stat_font(ui, value, width, 17.0, true),
        tint,
    );
}

/// A titled block of rows, same card language as the wizard's choice tiles.
fn info_card(ui: &mut egui::Ui, title: &str, rows: &[(&str, &str)]) {
    egui::Frame::default()
        .fill(CARD)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(18.0)
        .inner_margin(egui::Margin::symmetric(18, 15))
        .show(ui, |ui| {
            ui.label(
                RichText::new(title)
                    .font(crate::display::extrabold(11.0))
                    .color(ACCENT_HI)
                    .extra_letter_spacing(1.6),
            );
            ui.add_space(10.0);
            for (i, (head, body)) in rows.iter().enumerate() {
                if i > 0 {
                    ui.add_space(12.0);
                }
                ui.horizontal_top(|ui| {
                    let (dot, _) = ui.allocate_exact_size(Vec2::new(16.0, 20.0), egui::Sense::hover());
                    ui.painter().circle_filled(pos2(dot.center().x, dot.center().y + 1.0), 3.2, ACCENT);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(*head).font(crate::display::semibold(12.5)).color(TEXT));
                        ui.label(RichText::new(*body).font(crate::display::regular(11.5)).color(MUTED));
                    });
                });
            }
        });
}

impl crate::app::Editor {
    /// My Shells — the full-screen usage page. Live quota only; derived
    /// arithmetic only; no plans, no invented history.
    pub fn usage_screen_ui(&mut self, ctx: &egui::Context) {
        let mut ui_state = std::mem::take(&mut self.usage_screen);
        let (phase, phase_t) = crate::window_fx::phase(ctx, "my_shells", ui_state.open);
        if phase == crate::window_fx::Phase::Absent {
            self.usage_screen = ui_state;
            return;
        }
        let live = phase == crate::window_fx::Phase::Live;
        ui_state.refreshed_at(&mut self.ruppy, live);
        let anim = motion::enabled();
        let opacity = crate::window_fx::opacity(phase, phase_t);
        ctx.move_to_top(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("my_shells")));

        let screen = crate::ui_bounds::window_rect(ctx);
        let mut win = egui::Window::new(rustudio_core::i18n::t("My Shells"))
            .id(egui::Id::new("my_shells"))
            .order(egui::Order::Foreground)
            .constrain_to(screen)
            .collapsible(false)
            .title_bar(false)
            .fixed_rect(screen)
            .frame(
                egui::Frame::window(&ctx.global_style())
                    .fill(INK_BOT)
                    .stroke(Stroke::NONE)
                    .inner_margin(egui::Margin::same(0))
                    .corner_radius(egui::CornerRadius::ZERO),
            );
        if !live {
            win = win.interactable(false);
        }
        let mut close = false;
        let mut open_ruppy = false;
        let resp = win.show(ctx, |ui| {
            if opacity < 1.0 {
                ui.multiply_opacity(opacity);
            }
            let rect = ui.max_rect();
            backdrop(ui.painter(), rect, ctx.input(|i| i.time) as f32, anim);
            let elapsed = ui_state.opened_at.map(|t| t.elapsed().as_secs_f32()).unwrap_or(10.0);
            let sweep = motion::progress(elapsed - 0.12, 1.15);
            if elapsed < 1.6 && anim {
                ctx.request_repaint();
                motion::mark_ui_anim(ctx);
            }

            // ---- Top bar: back, title, refresh --------------------------
            let bar = egui::Rect::from_min_size(rect.min, Vec2::new(rect.width(), 56.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(bar), |ui| {
                ui.horizontal_centered(|ui| {
                    ui.add_space(14.0);
                    let back = ui.allocate_exact_size(Vec2::new(38.0, 38.0), egui::Sense::click());
                    let (_, back_resp) = back;
                    let hov = motion::hover(ctx, back_resp.id.with("back_h"), back_resp.hovered());
                    ui.painter().rect_filled(back.0, 11.0, motion::mix(CARD, CARD_HI, hov));
                    ui.painter().rect_stroke(back.0, 11.0, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
                    crate::plush::paint(ui.painter(), back.0.shrink(11.0), "arrow-back-up", TEXT);
                    let back_resp = back_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    if back_resp.clicked() {
                        close = true;
                    }
                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(rustudio_core::i18n::t("My Shells")).font(crate::display::extrabold(16.5)).color(TEXT));
                        ui.label(RichText::new(rustudio_core::i18n::t("Ruppy's fuel, counted per UTC day")).font(crate::display::regular(10.5)).color(FAINT));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(14.0);
                        let refresh = ui.allocate_exact_size(Vec2::new(38.0, 38.0), egui::Sense::click());
                        let hov = motion::hover(ctx, refresh.1.id.with("refresh_h"), refresh.1.hovered());
                        ui.painter().rect_filled(refresh.0, 11.0, motion::mix(CARD, CARD_HI, hov));
                        ui.painter().rect_stroke(refresh.0, 11.0, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
                        crate::plush::paint(ui.painter(), refresh.0.shrink(11.5), "refresh", ACCENT_HI);
                        if refresh.1.clicked() {
                            ui_state.refreshed_at = None;
                            self.ruppy.refresh_quota(true);
                            ui_state.refreshed_at = Some(Instant::now());
                        }
                        let refresh_1 = refresh.1.on_hover_text(rustudio_core::i18n::t("Check the worker again"));
                        let _ = refresh_1.on_hover_cursor(egui::CursorIcon::PointingHand);
                    });
                });
            });

            let content = egui::Rect::from_min_max(
                pos2(rect.min.x, rect.min.y + 56.0),
                rect.max,
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("my_shells_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.set_max_width(520.0);
                            ui.add_space(10.0);
                            let quota = self.ruppy.quota();
                            let signed_in = self.game.account.signed_in();
                            match quota {
                                Some(q) => {
                                    let ring_r = (ui.available_width() * 0.30).clamp(96.0, 138.0);
                                    let diameter = ring_r * 2.0 + ring_r * 0.24;
                                    let (r, _) = ui.allocate_exact_size(Vec2::new(diameter, diameter), egui::Sense::hover());
                                    let ring_center = r.center();
                                    let frac = if q.limit() > 0 { (q.used() as f32 / q.limit() as f32).clamp(0.0, 1.0) } else { 0.0 };
                                    paint_ring(ui.painter(), ring_center, ring_r, frac, sweep);
                                    let coin = coin_texture(ui.ctx());
                                    let coin_d = ring_r * 1.16;
                                    let coin_rect = egui::Rect::from_center_size(ring_center, Vec2::new(coin_d, coin_d));
                                    ui.painter().image(
                                        coin.id(),
                                        coin_rect,
                                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                        Color32::WHITE,
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new(format!("{}", q.remaining()))
                                            .font(crate::display::extrabold(44.0))
                                            .color(TEXT),
                                    );
                                    let pct_used = 100.0 * frac * sweep.min(1.0);
                                    let shells_left = rustudio_core::i18n::t("{n} Shells left · {pct}% used today")
                                        .replace("{n}", &q.remaining().to_string())
                                        .replace("{pct}", &format!("{pct_used:.0}"));
                                    ui.label(
                                        RichText::new(shells_left)
                                            .font(crate::display::regular(12.5))
                                            .color(MUTED),
                                    );
                                    ui.add_space(14.0);
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = STAT_GAP;
                                        let chip_w = stat_column_width(ui.available_width());
                                        stat_chip(ui, chip_w, &rustudio_core::i18n::t("USED TODAY"), &q.used().to_string(), ACCENT_HI);
                                        stat_chip(ui, chip_w, &rustudio_core::i18n::t("REMAINING"), &q.remaining().to_string(), TEXT);
                                        stat_chip(ui, chip_w, &rustudio_core::i18n::t("REFILL"), "UTC 00:00", MUTED);
                                    });
                                    ui.add_space(6.0);
                                    ui.label(RichText::new(rustudio_core::i18n::t("They refill at midnight UTC")).font(crate::display::regular(10.0)).color(FAINT));
                                }
                                None => {
                                    ui.add_space(18.0);
                                    let coin = coin_texture(ui.ctx());
                                    let (r, _) = ui.allocate_exact_size(Vec2::new(132.0, 132.0), egui::Sense::hover());
                                    ui.painter().image(coin.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::from_white_alpha(150));
                                    ui.add_space(10.0);
                                    if signed_in {
                                        ui.label(RichText::new(rustudio_core::i18n::t("Counting your Shells…")).font(crate::display::semibold(16.0)).color(TEXT));
                                        ui.label(RichText::new(rustudio_core::i18n::t("Connecting to the worker…")).font(crate::display::regular(12.0)).color(MUTED));
                                    } else {
                                        ui.label(RichText::new(rustudio_core::i18n::t("Sign in to see your Shells")).font(crate::display::semibold(16.0)).color(TEXT));
                                        ui.label(RichText::new(rustudio_core::i18n::t("Open the profile menu and sign in with your Roblox account.")).font(crate::display::regular(12.0)).color(MUTED));
                                    }
                                }
                            }
                            ui.add_space(16.0);
                            let how_title = rustudio_core::i18n::t("HOW SHELLS WORK").into_owned();
                            let how_rows: [(String, String); 3] = [
                                (rustudio_core::i18n::t("Shells are Ruppy's fuel").into_owned(), rustudio_core::i18n::t("Every message to Ruppy spends a few Shells from today's batch.").into_owned()),
                                (rustudio_core::i18n::t("They refill at midnight UTC").into_owned(), rustudio_core::i18n::t("The counter resets once a day, for every account, automatically.").into_owned()),
                                (rustudio_core::i18n::t("They are free").into_owned(), rustudio_core::i18n::t("Shells cannot be bought, traded or earned into a larger balance.").into_owned()),
                            ];
                            let how_refs: Vec<(&str, &str)> = how_rows.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
                            info_card(ui, &how_title, &how_refs);
                            ui.add_space(12.0);
                            let more_title = rustudio_core::i18n::t("HOW TO GET MORE").into_owned();
                            let more_rows: [(String, String); 3] = [
                                (rustudio_core::i18n::t("Just sign in").into_owned(), rustudio_core::i18n::t("Every weekday the worker hands every account a fresh batch — nothing to claim.").into_owned()),
                                (rustudio_core::i18n::t("Watch for in-Studio news").into_owned(), rustudio_core::i18n::t("Bonus Shell events are announced inside Studio when they happen.").into_owned()),
                                (rustudio_core::i18n::t("Bring your own key").into_owned(), rustudio_core::i18n::t("Add your own provider key in Ruppy's \u{201c}My Key\u{201d} tab and chat without spending Shells at all.").into_owned()),
                            ];
                            let more_refs: Vec<(&str, &str)> = more_rows.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
                            info_card(ui, &more_title, &more_refs);
                            ui.add_space(12.0);
                            egui::Frame::default()
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::new(1.0, LINE))
                                .corner_radius(18.0)
                                .inner_margin(egui::Margin::symmetric(18, 13))
                                .show(ui, |ui| {
                                    ui.horizontal_top(|ui| {
                                        let (r, _) = ui.allocate_exact_size(Vec2::new(18.0, 18.0), egui::Sense::hover());
                                        crate::plush::paint(ui.painter(), r, "info-circle", FAINT);
                                        ui.vertical(|ui| {
                                            ui.label(RichText::new(rustudio_core::i18n::t("Nothing here is a purchase.")).font(crate::display::semibold(12.0)).color(MUTED));
                                            ui.label(RichText::new(rustudio_core::i18n::t("RForge is free and open source; Ruppy runs on donated capacity, and Shells are how that capacity is shared fairly.")).font(crate::display::regular(11.0)).color(FAINT));
                                        });
                                    });
                                });
                            ui.add_space(16.0);
                            let cta = ui.add_sized(
                                Vec2::new(220.0, 44.0),
                                egui::Button::new(RichText::new(rustudio_core::i18n::t("Open Ruppy")).font(crate::display::extrabold(13.0)).color(ON_ACCENT))
                                    .fill(ACCENT)
                                    .corner_radius(12.0),
                            );
                            if cta.clicked() {
                                open_ruppy = true;
                            }
                            ui.add_space(28.0);
                        });
                    });
            });
        });
        if let Some(r) = &resp {
            crate::exit_fx::handled(r.response.layer_id);
        }
        if live && close {
            ui_state.open = false;
            ui_state.opened_at = None;
        }
        if open_ruppy {
            ui_state.open = false;
            ui_state.opened_at = None;
            self.ruppy.open = true;
        }
        self.usage_screen = ui_state;
    }
}

impl UsageScreen {
    fn refreshed_at(&mut self, ruppy: &mut crate::ruppy::Ruppy, live: bool) {
        if !live {
            return;
        }
        if self.refreshed_at.is_none() {
            ruppy.refresh_quota(false);
            self.refreshed_at = Some(Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_columns_share_the_original_row_width() {
        for row in [220.0, 300.0, 412.0, 640.0] {
            let chip = stat_column_width(row);
            assert!((3.0 * chip + 2.0 * STAT_GAP - row).abs() < 0.001);
        }
    }

    #[test]
    fn refill_value_fits_real_phone_column_widths() {
        let ctx = egui::Context::default();
        rustudio_engine::ti::install(&ctx);
        ctx.run_ui(Default::default(), |ui| {
            for row in [220.0, 260.0, 300.0, 360.0, 520.0] {
                let width = stat_column_width(row);
                let font = fitted_stat_font(ui, "UTC 00:00", width, 17.0, true);
                let text_w = ui.painter().fonts_mut(|fonts| {
                    fonts.layout_no_wrap("UTC 00:00".to_string(), font, Color32::WHITE).size().x
                });
                assert!(
                    text_w <= width - 2.0 * STAT_INNER_PAD + 0.5,
                    "row={row}, chip={width}, text={text_w}"
                );
            }
        })
        .drop_without_applying_deltas();
    }
}
