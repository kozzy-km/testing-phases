//! RForge's purple Home surface: fixed brand/search chrome, a real hero
//! carousel, Quick Access, recent work and a floating plush navigation dock.
//!
//! This module owns presentation and bounded overlay state only. Project data,
//! cloud loaders, template opening, account actions and Ruppy remain the ones
//! from `start_page.rs`, `account_ui.rs` and `ruppy_window.rs`. Embedded art is
//! decoded once into egui texture memory; all motion uses `start_fx` / egui
//! animation memory, never widget TLS or animation threads.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use egui::{Color32, Context, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Style, Vec2};
use rustudio_account::cloud::RecentPlace;

use super::{command_bar, cover_uv_src, elide, icon_fade, icon_thumb, paint_card, CardExpansion, Do};
use crate::app::Editor;
use crate::studio_ui::theme::{self, ThemePalette};

const HERO_PNG: &[u8] = include_bytes!("../../assets/home/rforge-hero.png");
const WAVES_PNG: &[u8] = include_bytes!("../../assets/home/rforge-waves.png");

const INK: Color32 = Color32::from_rgb(0x0d, 0x0b, 0x1b);
const SURFACE: Color32 = Color32::from_rgb(0x1a, 0x16, 0x33);
const SURFACE_HI: Color32 = Color32::from_rgb(0x25, 0x1f, 0x46);
const VIOLET: Color32 = Color32::from_rgb(0x9b, 0x7b, 0xff);
const LAVENDER: Color32 = Color32::from_rgb(0xba, 0xa7, 0xff);
const TEXT: Color32 = Color32::from_rgb(0xf6, 0xf3, 0xff);
const MUTED: Color32 = Color32::from_rgb(0xb6, 0xab, 0xd8);
const DIM: Color32 = Color32::from_rgb(0x7f, 0x74, 0xa5);
const GREEN: Color32 = Color32::from_rgb(0x43, 0xd7, 0x93);

/// The Home / Profile skin. It deliberately does not rewrite the saved editor
/// theme: Creator, Studio, Light, Christmas and imported XML themes keep their
/// identity once a place opens.
pub(crate) fn palette() -> ThemePalette {
    let mut p = theme::current();
    p.is_light = false;
    p.canvas = INK;
    p.bar = Color32::from_rgb(0x12, 0x0f, 0x25);
    p.chrome = Color32::from_rgb(0x15, 0x12, 0x2b);
    p.panel = SURFACE;
    p.panel_alt = Color32::from_rgb(0x21, 0x1c, 0x3f);
    p.card = SURFACE;
    p.card_hover = SURFACE_HI;
    p.input_bg = Color32::from_rgb(0x1d, 0x18, 0x39);
    p.pill_bg = Color32::from_rgb(0x27, 0x21, 0x48);
    p.pill_hover = Color32::from_rgb(0x34, 0x2b, 0x5b);
    p.popup_bg = Color32::from_rgb(0x19, 0x15, 0x32);
    p.overlay_scrim = Color32::from_rgba_unmultiplied(5, 4, 14, 190);
    p.border = Color32::from_rgb(0x3a, 0x31, 0x61);
    p.border_subtle = Color32::from_rgb(0x2a, 0x23, 0x48);
    p.border_strong = Color32::from_rgb(0x60, 0x50, 0x96);
    p.divider = Color32::from_rgb(0x2e, 0x27, 0x50);
    p.text = TEXT;
    p.text_muted = MUTED;
    p.text_dim = DIM;
    p.text_on_accent = Color32::from_rgb(0x18, 0x12, 0x2d);
    p.accent = LAVENDER;
    p.accent_hover = Color32::from_rgb(0xce, 0xbf, 0xff);
    p.accent_soft = Color32::from_rgba_unmultiplied(0x9b, 0x7b, 0xff, 38);
    p.accent_secondary = Color32::from_rgb(0x8c, 0x68, 0xee);
    p.accent_hero = VIOLET;
    p.success = GREEN;
    p.info = LAVENDER;
    p.selection = Color32::from_rgb(0x3c, 0x2d, 0x69);
    p.selection_text = TEXT;
    p.tab_active = Color32::from_rgb(0x32, 0x29, 0x55);
    p.tab_inactive = Color32::from_rgb(0x17, 0x13, 0x2d);
    p.tab_hover = Color32::from_rgb(0x2a, 0x23, 0x4b);
    p.hover = Color32::from_rgb(0x2b, 0x24, 0x4c);
    p.scrollbar_bg = INK;
    p.scrollbar_thumb = Color32::from_rgb(0x48, 0x3c, 0x72);
    p.checkbox_bg = SURFACE_HI;
    p.slider_track = Color32::from_rgb(0x36, 0x2d, 0x59);
    p.slider_fill = VIOLET;
    p.start_sidebar = p.bar;
    p.start_canvas = INK;
    p.start_card = SURFACE;
    p.start_card_hover = SURFACE_HI;
    p
}

/// Restores the editor's exact `Style` even on an early return. Generic egui
/// widgets on Home (menus, text edit, popups) therefore use the purple skin
/// without leaking it into Studio or mutating a saved theme.
pub(crate) struct StyleScope {
    ctx: Context,
    previous: Arc<Style>,
    previous_skin: bool,
}

impl Drop for StyleScope {
    fn drop(&mut self) {
        self.ctx.set_global_style(Arc::clone(&self.previous));
        self.ctx.data_mut(|d| d.insert_temp(egui::Id::new("rforge_home_skin_active"), self.previous_skin));
    }
}

pub(crate) fn style_scope(ctx: &Context) -> StyleScope {
    let previous = ctx.global_style();
    let mut next = (*previous).clone();
    next.visuals = theme::visuals_for(&palette());
    next.spacing.item_spacing = egui::vec2(8.0, 8.0);
    ctx.set_global_style(next);
    let previous_skin = ctx.data_mut(|d| {
        let id = egui::Id::new("rforge_home_skin_active");
        let old = d.get_temp::<bool>(id).unwrap_or(false);
        d.insert_temp(id, true);
        old
    });
    StyleScope { ctx: ctx.clone(), previous, previous_skin }
}

/// Palette for shared account chrome: purple while the Home style scope is
/// mounted, otherwise the user's actual editor theme.
pub(crate) fn palette_for(ctx: &Context) -> ThemePalette {
    let home = ctx.data(|d| d.get_temp::<bool>(egui::Id::new("rforge_home_skin_active")).unwrap_or(false));
    if home { palette() } else { theme::current() }
}

fn embedded(ctx: &Context, key: &'static str, bytes: &'static [u8]) -> egui::TextureHandle {
    let id = egui::Id::new(("rforge_start_home_art", key));
    if let Some(t) = ctx.data_mut(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t;
    }
    let decoded = image::load_from_memory(bytes)
        .expect("embedded RForge Home art must decode")
        .to_rgba8();
    let size = [decoded.width() as usize, decoded.height() as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, decoded.as_raw());
    let texture = ctx.load_texture(format!("start_home_{key}"), image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
    texture
}

/// Full-window waves, aspect-fitted to the width and anchored to the edges.
/// There is no clock here: the backdrop paints only when egui repaints.
pub(crate) fn paint_backdrop(ui: &egui::Ui) {
    let ctx = ui.ctx();
    let screen = ctx.content_rect();
    // egui 0.36's modern Panels paint in the root `LayerId::background()`.
    // A separate, unregistered Background layer is drained *after* that root
    // layer (vendor/egui/src/layers.rs), which would cover the whole page.
    // Painting first on the parent Ui keeps backdrop and chrome in one order.
    let p = ui.painter().clone();
    p.rect_filled(screen, CornerRadius::ZERO, INK);
    let waves = embedded(ctx, "waves", WAVES_PNG);
    let size = waves.size_vec2();
    let h = screen.width() * size.y / size.x.max(1.0);
    let bottom = Rect::from_min_max(
        Pos2::new(screen.min.x, screen.max.y - h + 2.0),
        Pos2::new(screen.max.x, screen.max.y + 2.0),
    );
    p.image(
        waves.id(),
        bottom,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        Color32::from_white_alpha(88),
    );
    // A quiet inverted echo at the top gives the room depth while keeping the
    // reading area behind the header and hero nearly line-free.
    let top_h = h * 0.66;
    let top = Rect::from_min_max(
        Pos2::new(screen.min.x, screen.min.y - 2.0),
        Pos2::new(screen.max.x, screen.min.y + top_h),
    );
    p.image(
        waves.id(),
        top,
        Rect::from_min_max(Pos2::new(1.0, 1.0), Pos2::ZERO),
        Color32::from_white_alpha(24),
    );
    crate::motion::radial_glow(
        &p,
        Pos2::new(screen.min.x + screen.width() * 0.13, screen.min.y),
        screen.width() * 0.34,
        VIOLET,
        0.055,
    );
}

/// The same supplied wave language inside the profile identity plate.
pub(crate) fn paint_identity_waves(p: &egui::Painter, r: Rect) {
    let tex = embedded(p.ctx(), "waves", WAVES_PNG);
    p.add(
        egui::epaint::RectShape::filled(r, CornerRadius::same(16), Color32::from_white_alpha(104))
            .with_texture(tex.id(), cover_uv_src(r, tex.size_vec2())),
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ComingSoonKind {
    Marketplace,
    Learn,
}

impl ComingSoonKind {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Marketplace => "Marketplace",
            Self::Learn => "Learn",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Marketplace => "store",
            Self::Learn => "school",
        }
    }

    fn body(self) -> &'static str {
        match self {
            Self::Marketplace => {
                "A curated place to discover models, plugins and building blocks for your experiences. We're crafting it with care."
            }
            Self::Learn => {
                "Guided lessons, practical Luau recipes and RForge workflows are on the way. Your next building session will have a place to grow."
            }
        }
    }

    fn tab_key(self) -> &'static str {
        match self {
            Self::Marketplace => "marketplace",
            Self::Learn => "learn",
        }
    }
}

pub(crate) struct ComingSoon {
    pub(crate) kind: ComingSoonKind,
    pub(crate) origin: Rect,
    pub(crate) opened_at: Instant,
    pub(crate) closing_at: Option<Instant>,
}

impl Editor {
    /// Fixed top chrome: RForge mark, the real filtering/open-by-ID command
    /// field, live activity and the account avatar anchoring the popover.
    pub(super) fn start_header(&mut self, ui: &mut egui::Ui, todo: &mut Vec<Do>) {
        let m = crate::start_fx::metrics();
        let s = m.scale;
        let pal = palette();
        let w = ui.available_width();
        let h = m.header_h;
        let enter = crate::start_fx::entrance(ui.ctx(), 0);
        let (row, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
        let mut p = ui.painter().clone();
        if enter < 0.999 {
            p.set_opacity(enter);
        }
        let pad = m.pad;
        let cy = row.center().y;
        let narrow = w < 650.0;
        let logo_side = 31.0 * s;
        let logo_r = Rect::from_center_size(Pos2::new(row.min.x + pad + logo_side * 0.5, cy), Vec2::splat(logo_side));
        crate::icons::paint_logo_tinted(&p, logo_r, LAVENDER);
        let mut after_brand = logo_r.max.x + 10.0 * s;
        if !narrow {
            let font = crate::display::extrabold(18.0 * s);
            p.text(Pos2::new(after_brand, cy + 0.5), egui::Align2::LEFT_CENTER, "RForge", font.clone(), TEXT);
            after_brand += p.layout_no_wrap("RForge".to_string(), font, TEXT).size().x;
        }

        let action_side = 38.0 * s;
        let avatar_side = 34.0 * s;
        let avatar_r = Rect::from_center_size(
            Pos2::new(row.max.x - pad - avatar_side * 0.5, cy),
            Vec2::splat(avatar_side),
        );
        let bell_hit_side = action_side.max(44.0);
        let avatar_hit_side = (avatar_side + 8.0 * s).max(44.0);
        let bell_r = Rect::from_center_size(
            Pos2::new(avatar_r.center().x - (bell_hit_side + avatar_hit_side) * 0.5 - 10.0 * s, cy),
            Vec2::splat(action_side),
        );
        let bell_hit = Rect::from_center_size(bell_r.center(), Vec2::splat(bell_hit_side));
        let avatar_hit = Rect::from_center_size(avatar_r.center(), Vec2::splat(avatar_hit_side));
        let search_min = after_brand + 18.0 * s;
        let search_max = bell_hit.min.x - 8.0 * s;
        let search_h = 39.0 * s;
        let search_r = Rect::from_min_size(
            Pos2::new(search_min, cy - search_h * 0.5),
            Vec2::new((search_max - search_min).max(90.0), search_h),
        );

        crate::start_fx::search_changed(&self.start.search);
        let busy = self.start.busy() || self.cloud.busy();
        let (resp, place, refresh) = command_bar(ui, "start_command_input", &mut self.start.search, busy, search_r);
        if resp.changed() {
            self.start.url_error = None;
        }
        if let Some(place_id) = place {
            todo.push(Do::Cloud(place_id, false));
        } else if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !self.start.search.trim().is_empty() {
            let q = self.start.search.trim();
            let maybe_place = q.chars().all(|c| c.is_ascii_digit())
                || q.contains("roblox.com")
                || q.contains("places/")
                || q.contains("games/");
            match rustudio_account::parse_place_ref(q) {
                Ok(parsed) => todo.push(Do::Cloud(parsed.place_id, false)),
                Err(_) if maybe_place => {
                    self.start.url_error = Some(rustudio_core::i18n::t("That doesn't look like a place link or ID").into_owned());
                }
                Err(_) => {}
            }
        }
        if refresh {
            todo.push(Do::Refresh);
        }

        // Activity bell: the badge means something genuinely needs attention.
        let bell_id = egui::Id::new("start_activity_button");
        let bell_resp = ui.interact(bell_hit, bell_id, Sense::click());
        let bell_hov = crate::motion::hover(ui.ctx(), bell_id.with("hov"), bell_resp.hovered());
        let bell_press = crate::motion::press(ui.ctx(), bell_id.with("press"), bell_resp.is_pointer_button_down_on());
        let bell_draw = crate::motion::scale(bell_r, crate::motion::press_scale(bell_press));
        let bell_fill = if self.start.notifications_open {
            pal.pill_hover
        } else {
            crate::motion::mix(SURFACE, SURFACE_HI, bell_hov)
        };
        p.rect_filled(bell_draw, CornerRadius::same((action_side * 0.36) as u8), bell_fill);
        p.rect_stroke(
            bell_draw,
            CornerRadius::same((action_side * 0.36) as u8),
            Stroke::new(1.0, crate::motion::mix(pal.border, LAVENDER, 0.24 * bell_hov)),
            egui::StrokeKind::Inside,
        );
        crate::plush::paint(&p, bell_draw.shrink(action_side * 0.29), "bell", crate::motion::mix(MUTED, TEXT, bell_hov));
        let attention = self.cloud.open_error.is_some() || self.start.url_error.is_some() || self.ruppy.notice().is_some();
        if attention {
            let dot = Pos2::new(bell_draw.max.x - 7.0 * s, bell_draw.min.y + 7.0 * s);
            p.circle_filled(dot, 3.8 * s, LAVENDER);
            p.circle_stroke(dot, 3.8 * s, Stroke::new(1.5 * s, SURFACE));
        }
        if bell_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        bell_resp.clone().on_hover_text(rustudio_core::i18n::t("Activity"));
        self.ui_rects.insert("start.bell", bell_r);
        if bell_resp.clicked() {
            todo.push(Do::ToggleNotifications);
        }

        // Account avatar and real session presence.
        let profile = self.game.account.profile().cloned();
        let signed = self.game.account.signed_in();
        let checking = matches!(self.game.account.state, crate::account_ui::SessionState::Checking(_));
        let divider_x = (bell_r.max.x + avatar_r.min.x) * 0.5;
        p.line_segment(
            [Pos2::new(divider_x, cy - 10.0 * s), Pos2::new(divider_x, cy + 10.0 * s)],
            Stroke::new(1.0, pal.border),
        );
        let avatar_id = egui::Id::new("start_profile_button");
        let hit = avatar_hit;
        let avatar_resp = ui.interact(hit, avatar_id, Sense::click());
        let avatar_hov = crate::motion::hover(ui.ctx(), avatar_id.with("hov"), avatar_resp.hovered());
        let avatar_press = crate::motion::press(ui.ctx(), avatar_id.with("press"), avatar_resp.is_pointer_button_down_on());
        let head = crate::motion::scale(avatar_r, crate::motion::press_scale(avatar_press));
        match (&profile, signed) {
            (Some(account), true) => {
                self.game.account.paint_head_tinted(ui, head, account.id, &account.name, pal.panel_alt, pal.text_dim);
                p.circle_stroke(head.center(), head.width() * 0.5 + 1.5 * s, Stroke::new(1.4 * s, crate::motion::fade(LAVENDER, 0.65 + 0.35 * avatar_hov)));
                let dot = Pos2::new(head.max.x - 2.0 * s, head.max.y - 2.0 * s);
                p.circle_filled(dot, 4.4 * s, GREEN);
                p.circle_stroke(dot, 4.4 * s, Stroke::new(1.8 * s, INK));
            }
            _ => {
                p.circle_filled(head.center(), head.width() * 0.5, SURFACE_HI);
                p.circle_stroke(head.center(), head.width() * 0.5, Stroke::new(1.0, crate::motion::mix(pal.border, LAVENDER, 0.35 + 0.45 * avatar_hov)));
                crate::plush::paint(&p, head.shrink(head.width() * 0.28), "user", if checking { pal.warning } else { LAVENDER });
            }
        }
        if avatar_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        avatar_resp.clone().on_hover_text(rustudio_core::i18n::t("Roblox account"));
        self.ui_rects.insert("account", hit);
        if avatar_resp.clicked() {
            todo.push(Do::Account);
        }

        // The expanded place sheet lives in the central panel, whereas Search
        // and Profile now live here. Put a matching veil and a final hit
        // blocker over this panel too so no click can tunnel through the sheet.
        if let Some(card) = &mut self.start.card_open {
            let elapsed = card.closing_at.unwrap_or(card.opened_at).elapsed().as_secs_f32();
            let openness = if card.closing_at.is_some() {
                1.0 - (elapsed / 0.22).clamp(0.0, 1.0)
            } else {
                crate::motion::ease_out((elapsed / 0.40).clamp(0.0, 1.0))
            };
            p.rect_filled(row, CornerRadius::ZERO, Color32::from_black_alpha((openness * 150.0) as u8));
            if ui.interact(row, egui::Id::new("start_header_card_blocker"), Sense::click()).clicked()
                && card.closing_at.is_none()
            {
                card.closing_at = Some(Instant::now());
            }
        }
    }

    /// Scrollable body. Search restores the comprehensive all-section result
    /// list; Studio focuses templates; Home places the new dashboard first and
    /// keeps every existing library section underneath it.
    pub(super) fn start_body(&mut self, ui: &mut egui::Ui, compact: bool, todo: &mut Vec<Do>) {
        let sec_dx = crate::start_fx::section(ui.ctx(), &self.start.active_nav.clone());
        let m = crate::start_fx::metrics();
        let pad_x = if compact { 18.0 * m.scale } else { 28.0 * m.scale };
        let outer = ui.available_rect_before_wrap();
        let content = Rect::from_min_max(
            Pos2::new(outer.min.x + pad_x + sec_dx, outer.min.y + 2.0),
            Pos2::new(outer.max.x - pad_x, outer.max.y),
        );
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(content).layout(egui::Layout::top_down(egui::Align::Min)));
        let ui = &mut child;
        let view = ui.available_rect_before_wrap();
        crate::start_fx::set_edge_viewport(view);
        let mask_h = (24.0 * m.scale).min(view.height() * 0.18);
        let out = egui::ScrollArea::vertical()
            .id_salt("start_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let (top_anchor, _) = ui.allocate_exact_size(Vec2::new(1.0, 0.0), Sense::hover());
                if self.start.jump.as_deref() == Some("home") {
                    self.start.jump = None;
                    ui.scroll_to_rect(top_anchor, Some(egui::Align::TOP));
                }
                if let Some(e) = self.cloud.open_error.clone().or(self.start.url_error.clone()) {
                    egui::Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(0xe0, 0x8a, 0x70, 30))
                        .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xf0, 0xa0, 0x80, 100)))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(egui::Margin::symmetric(12, 7))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(e).size(12.0).color(Color32::from_rgb(0xff, 0xc0, 0xa8)));
                        });
                    ui.add_space(8.0 * m.scale);
                }
                let searching = !self.start.search.trim().is_empty();
                if searching {
                    self.start_library(ui, true, true, todo);
                } else if self.start.active_nav == "templates" {
                    self.start_templates_section(ui, false, todo);
                } else {
                    self.start_dashboard(ui, todo);
                }
            });
        let offset = out.state.offset.y;
        let remaining = (out.content_size.y - offset - view.height()).max(0.0);
        let ramp = |x: f32| {
            let t = (x / 48.0).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let edge = |ui: &egui::Ui, top: bool, alpha: f32| {
            if alpha <= 0.01 {
                return;
            }
            let r = if top {
                Rect::from_min_max(view.min, Pos2::new(view.max.x, view.min.y + mask_h))
            } else {
                Rect::from_min_max(Pos2::new(view.min.x, view.max.y - mask_h), view.max)
            };
            let a = crate::motion::fade(INK, alpha);
            let (from, to) = if top { (a, Color32::TRANSPARENT) } else { (Color32::TRANSPARENT, a) };
            crate::motion::gradient(ui.painter(), r, from, to, false);
        };
        edge(ui, true, 0.88 * ramp(offset));
        edge(ui, false, 0.88 * ramp(remaining));
        self.expanded_place_card(ui, outer, todo);
    }

    fn start_dashboard(&mut self, ui: &mut egui::Ui, todo: &mut Vec<Do>) {
        self.start_hero(ui, todo);
        ui.add_space(12.0 * crate::start_fx::metrics().scale);
        self.start_quick_access(ui, todo);
        ui.add_space(12.0 * crate::start_fx::metrics().scale);
        self.start_recent_projects(ui, todo);
        self.start_library_strip(ui, todo);
        self.start_library(ui, false, false, todo);
    }

    fn start_hero(&mut self, ui: &mut egui::Ui, todo: &mut Vec<Do>) {
        let m = crate::start_fx::metrics();
        let s = m.scale;
        let w = ui.available_width();
        let h = hero_height(w, s, ui.ctx().content_rect().height());
        let (r, drag) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click_and_drag());
        let enter = crate::start_fx::entrance(ui.ctx(), 1);
        let p = ui.painter().clone();
        let radius = (22.0 * s).clamp(16.0, 26.0) as u8;
        let tex = embedded(ui.ctx(), "hero", HERO_PNG);
        let mut art = p.with_clip_rect(r);
        if enter < 0.999 {
            art.set_opacity(enter);
        }
        art.add(egui::epaint::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(4, 2, 16, 120),
        }.as_shape(r, CornerRadius::same(radius)));
        art.add(
            egui::epaint::RectShape::filled(r, CornerRadius::same(radius), Color32::WHITE)
                .with_texture(tex.id(), cover_uv_src(r, tex.size_vec2())),
        );
        art.rect_stroke(
            r,
            CornerRadius::same(radius),
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xb9, 0xa4, 0xff, 72)),
            egui::StrokeKind::Inside,
        );

        let slide = self.start.hero_slide % 4;
        let latest = self.cloud.cache.recent().into_iter().max_by_key(|e| e.opened_at);
        let (dx, alpha) = crate::start_fx::hero(ui.ctx(), slide);
        let tx = r.min.x + 28.0 * s + dx;
        let copy_top = (r.center().y - 53.0 * s)
            .max(r.min.y + 12.0 * s)
            .min(r.max.y - 105.0 * s);
        let copy_right = r.min.x + r.width() * 0.60;
        let max_text_w = (copy_right - tx - 8.0).max(130.0);
        let copy_alpha = (enter * alpha).clamp(0.0, 1.0);
        let col = |c: Color32| crate::motion::fade(c, copy_alpha);
        let tr = |text: &str| rustudio_core::i18n::t(text).into_owned();
        let (eyebrow, title, subtitle, action, icon) = match slide {
            0 => (
                tr("BUILD WITHOUT LIMITS"),
                tr("Create something extraordinary."),
                tr("Your next Roblox experience starts here."),
                tr("New Experience"),
                "plus",
            ),
            1 => (
                tr("YOUR BUILDING COPILOT"),
                tr("Build faster with Ruppy."),
                tr("Ask anything, from first script to final fix."),
                tr("Chat with Ruppy"),
                "chat-dots",
            ),
            2 => {
                let sub = latest.as_ref().map(|entry| {
                    let name = self.start.recent_display_name(&entry.origin);
                    rustudio_core::i18n::t("Continue {name} · {when}")
                        .replace("{name}", name)
                        .replace("{when}", &super::ago(super::unix_now(), entry.opened_at))
                }).unwrap_or_else(|| tr("Paste a Roblox place link or ID in Search."));
                (
                    tr("PICK UP THE THREAD"),
                    tr(if latest.is_some() { "Pick up where you left off." } else { "Open a Roblox place." }),
                    sub,
                    tr(if latest.is_some() { "Continue" } else { "Open a place" }),
                    if latest.is_some() { "player-play" } else { "world" },
                )
            }
            _ => (
                tr("YOUR WORK, ANYWHERE"),
                tr("Bring your ideas with you."),
                tr("Open a local place or a Rojo project folder."),
                tr("Open from File"),
                "file-text",
            ),
        };
        let over_font = crate::display::semibold((8.5 * s).max(8.0));
        let mut job = egui::text::LayoutJob::default();
        job.append(
            &eyebrow,
            0.0,
            egui::TextFormat {
                font_id: over_font,
                color: col(LAVENDER),
                extra_letter_spacing: 1.5 * s,
                ..Default::default()
            },
        );
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        art.galley(Pos2::new(tx, copy_top), galley, TEXT);
        let title_font = crate::display::extrabold((20.5 * s).clamp(16.0, 25.0));
        art.text(
            Pos2::new(tx, copy_top + 25.0 * s),
            egui::Align2::LEFT_CENTER,
            elide(&art, &title, &title_font, max_text_w),
            title_font,
            col(TEXT),
        );
        let sub_font = crate::display::regular((11.5 * s).max(10.0));
        art.text(
            Pos2::new(tx, copy_top + 47.0 * s),
            egui::Align2::LEFT_CENTER,
            elide(&art, &subtitle, &sub_font, max_text_w),
            sub_font,
            col(Color32::from_rgb(0xce, 0xc4, 0xeb)),
        );

        let btn_h = (30.0 * s).max(27.0);
        let btn_font = crate::display::semibold((11.5 * s).max(10.5));
        let tw = p.layout_no_wrap(action.clone(), btn_font.clone(), TEXT).size().x;
        let btn_w = tw + 44.0 * s;
        let btn_r = Rect::from_min_size(Pos2::new(tx, copy_top + 75.0 * s), Vec2::new(btn_w, btn_h));
        let primary_id = egui::Id::new(("start_hero_action", slide));
        let primary_hit = Rect::from_center_size(btn_r.center(), Vec2::new(btn_r.width().max(44.0), btn_r.height().max(44.0)));
        let primary = ui.interact(primary_hit, primary_id, Sense::click());
        let hov = crate::motion::hover(ui.ctx(), primary_id.with("hov"), primary.hovered());
        let press = crate::motion::press(ui.ctx(), primary_id.with("press"), primary.is_pointer_button_down_on());
        let br = crate::motion::scale(btn_r, crate::motion::press_scale(press));
        p.add(egui::epaint::Shadow {
            offset: [0, 4],
            blur: (10.0 + 6.0 * hov) as u8,
            spread: 0,
            color: crate::motion::fade(VIOLET, (0.30 + 0.22 * hov) * copy_alpha),
        }.as_shape(br, CornerRadius::same((btn_h * 0.5) as u8)));
        p.rect_filled(br, CornerRadius::same((btn_h * 0.5) as u8), col(crate::motion::mix(LAVENDER, Color32::WHITE, 0.14 * hov)));
        let ir = Rect::from_center_size(Pos2::new(br.min.x + 16.0 * s, br.center().y), Vec2::splat(14.0 * s));
        crate::plush::paint(&p, ir, icon, col(palette().text_on_accent));
        p.text(
            Pos2::new(ir.max.x + 7.0 * s, br.center().y),
            egui::Align2::LEFT_CENTER,
            action,
            btn_font,
            col(palette().text_on_accent),
        );
        if primary.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if primary.clicked() {
            match slide {
                0 => todo.push(Do::Template(self.start.default_template())),
                1 => todo.push(Do::Chat),
                2 => {
                    if let Some(entry) = &latest {
                        todo.push(Do::Cloud(entry.origin.place_id, false));
                    } else {
                        todo.push(Do::FocusSearch);
                    }
                }
                _ => todo.push(Do::OpenFile(None)),
            }
        }

        // The adjacent round arrow advances the same real carousel.
        let next_side = btn_h;
        let next_r = Rect::from_center_size(
            Pos2::new(btn_r.max.x + 10.0 * s + next_side * 0.5, btn_r.center().y),
            Vec2::splat(next_side),
        );
        let next_id = egui::Id::new("start_hero_next");
        let next_hit = Rect::from_center_size(next_r.center(), Vec2::splat(next_side.max(44.0)));
        let next = ui.interact(next_hit, next_id, Sense::click());
        let nhov = crate::motion::hover(ui.ctx(), next_id.with("hov"), next.hovered());
        p.circle_filled(next_r.center(), next_side * 0.5, col(crate::motion::mix(Color32::from_rgb(0x24, 0x1d, 0x45), Color32::from_rgb(0x3a, 0x2e, 0x64), nhov)));
        p.circle_stroke(next_r.center(), next_side * 0.5, Stroke::new(1.0, col(crate::motion::mix(palette().border, LAVENDER, 0.4 * nhov))));
        crate::plush::paint(&p, next_r.shrink(next_side * 0.24), "arrow-right", col(TEXT));
        if next.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        next.clone().on_hover_text(rustudio_core::i18n::t("Next highlight"));
        if next.clicked() {
            todo.push(Do::Hero((slide + 1) % 4));
        }
        if slide == 3 {
            let folder_r = Rect::from_center_size(
                Pos2::new(next_r.max.x + 7.0 * s + next_side * 0.5, next_r.center().y),
                Vec2::splat(next_side),
            );
            let folder = ui.interact(folder_r, egui::Id::new("start_hero_folder"), Sense::click());
            p.circle_filled(folder_r.center(), next_side * 0.5, col(if folder.hovered() { SURFACE_HI } else { SURFACE }));
            crate::plush::paint(&p, folder_r.shrink(next_side * 0.29), "folder", col(LAVENDER));
            if folder.clicked() {
                todo.push(Do::OpenFolder);
            }
            folder.on_hover_text(rustudio_core::i18n::t("Open Folder..."));
        }

        // Four tappable indicators, springy in width rather than blinking.
        let dot_gap = 13.0 * s;
        let dots_cx = if w < 520.0 { r.max.x - 48.0 * s } else { r.min.x + r.width() * 0.47 };
        let dots_y = r.max.y - 17.0 * s;
        for i in 0..4 {
            let x = dots_cx + (i as f32 - 1.5) * dot_gap;
            let active = i == slide;
            let width = crate::motion::spring_value(ui.ctx(), egui::Id::new(("start_hero_dot_w", i)), active, 0.20) * 8.0 * s + 6.0 * s;
            let dr = Rect::from_center_size(Pos2::new(x, dots_y), Vec2::new(width, 6.0 * s));
            let hit = Rect::from_center_size(dr.center(), Vec2::new((dot_gap - 1.0).max(12.0), 22.0 * s));
            let dot = ui.interact(hit, egui::Id::new(("start_hero_dot", i)), Sense::click());
            p.rect_filled(dr, CornerRadius::same(4), if active { LAVENDER } else if dot.hovered() { MUTED } else { Color32::from_rgb(0x58, 0x4b, 0x83) });
            if dot.clicked() {
                todo.push(Do::Hero(i));
            }
        }
        if drag.drag_stopped() {
            let dx = drag.drag_delta().x;
            if dx.abs() > 48.0 {
                todo.push(Do::Hero(if dx < 0.0 { (slide + 1) % 4 } else { (slide + 3) % 4 }));
            }
        }
    }

    fn start_quick_access(&mut self, ui: &mut egui::Ui, todo: &mut Vec<Do>) {
        let expanded = self.start.quick_expanded;
        let see = section_heading(ui, "quick_access", "Quick Access", if expanded { "Show less" } else { "See all" });
        if see.clicked() {
            todo.push(Do::ToggleQuick);
        }
        let mut cards = vec![
            QuickCard { key: "studio", icon: "cube", title: "Studio", sub: "Start building now.", action: QuickAction::Jump("templates") },
            QuickCard { key: "chat", icon: "chat-dots", title: "Chat with Ruppy", sub: "Get help, ask anything.", action: QuickAction::Chat },
            QuickCard { key: "marketplace", icon: "store", title: "Marketplace", sub: "Discover amazing assets.", action: QuickAction::Soon(ComingSoonKind::Marketplace) },
            QuickCard { key: "learn", icon: "school", title: "Learn", sub: "Grow your skills.", action: QuickAction::Soon(ComingSoonKind::Learn) },
        ];
        if expanded {
            cards.extend([
                QuickCard { key: "open", icon: "file-text", title: "Open a File", sub: "A .rbxl or .rbxm from this device.", action: QuickAction::OpenFile },
                QuickCard { key: "folder", icon: "folder", title: "Open a Folder", sub: "Open a Rojo project folder.", action: QuickAction::OpenFolder },
                QuickCard { key: "files", icon: "clock", title: "Recent Files", sub: "Pick up your local work.", action: QuickAction::Jump("files") },
                QuickCard { key: "mine", icon: "stack-2", title: "My Experiences", sub: "Everything this account owns.", action: QuickAction::Jump("mine") },
            ]);
        }
        home_grid(ui, cards.len(), |ui, i, card_w| {
            let card = &cards[i];
            let rect = quick_card(ui, card, card_w, i);
            if !rect.1.clicked() {
                return;
            }
            match card.action {
                QuickAction::Jump(key) => todo.push(Do::Jump(key.to_string())),
                QuickAction::Chat => todo.push(Do::Chat),
                QuickAction::Soon(kind) => todo.push(Do::ComingSoon(kind, rect.0)),
                QuickAction::OpenFile => todo.push(Do::OpenFile(None)),
                QuickAction::OpenFolder => todo.push(Do::OpenFolder),
            }
        });
    }

    fn start_recent_projects(&mut self, ui: &mut egui::Ui, todo: &mut Vec<Do>) {
        let m = crate::start_fx::metrics();
        let s = m.scale;
        let recent: Vec<RecentPlace> = self.cloud.cache.recent().into_iter().filter(|entry| {
            self.matches(self.start.recent_display_name(&entry.origin))
                || self.matches(&entry.origin.name)
                || self.matches(&entry.origin.experience)
        }).collect();
        let files: Vec<PathBuf> = self.ui.recent.iter().filter(|p| p.exists() && self.matches(&p.display().to_string())).cloned().collect();
        let open = self.start.expanded.contains("home_recent");
        let see = section_heading(ui, "recent_projects", "Your Recent Projects", if open { "Show less" } else { "See all" });
        if see.clicked() {
            if open || recent.len() + files.len() > home_columns(ui) - 1 {
                todo.push(Do::ShowAll("home_recent".into()));
            } else {
                // With only a handful of recents, See all opens the account's
                // complete cloud list below instead of toggling a no-op.
                todo.push(Do::Jump("mine".into()));
            }
        }
        let missing: Vec<u64> = recent.iter().map(|e| e.origin.universe_id).filter(|id| !self.start.icons_asked.contains(id)).collect();
        if !missing.is_empty() && self.game.account.signed_in() {
            self.start_icons(missing);
        }
        let limit = if open { usize::MAX } else { home_columns(ui) - 1 };
        let mut items: Vec<HomeProject> = recent.iter().take(limit).cloned().map(HomeProject::Cloud).collect();
        if items.len() < limit {
            items.extend(files.into_iter().take(limit - items.len()).map(HomeProject::File));
        }
        if items.is_empty() {
            let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0 * s), Sense::hover());
            ui.painter().text(
                Pos2::new(r.min.x + 2.0, r.center().y),
                egui::Align2::LEFT_CENTER,
                rustudio_core::i18n::t("Open a Roblox place or a local file and it will appear here."),
                crate::display::regular(11.5 * s),
                MUTED,
            );
        }
        let now = super::unix_now();
        home_grid(ui, items.len() + 1, |ui, i, card_w| {
            let card_h = (card_w / 1.64).clamp(104.0 * s, 166.0 * s);
            if i == items.len() {
                if new_project_card(ui, card_w, card_h).clicked() {
                    todo.push(Do::Template(self.start.default_template()));
                }
                return;
            }
            match &items[i] {
                HomeProject::Cloud(entry) => {
                    let o = &entry.origin;
                    let display_name = self.start.recent_display_name(o).to_string();
                    let exp_title = self.start.fresh_experience_name(o.universe_id).unwrap_or(o.experience.as_str()).to_string();
                    let sub = rustudio_core::i18n::t("Opened {when}").replace("{when}", &super::ago(now, entry.opened_at));
                    let icon = self.start.icons.get(&o.universe_id).map(|t| (t.id(), t.size_vec2()));
                    let fade = icon_fade(&self.start.icon_fades, o.universe_id);
                    let shimmer_time = ui.ctx().input(|i| i.time);
                    // Worker polls already repaint at a bounded 100 ms.
                    // Reserve 60 Hz for an arrived texture's 0.38 s fade;
                    // a failed icon becomes a static skeleton, not a clock.
                    if fade < 1.0 {
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
                    }
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::click());
                    paint_card(ui, r, resp.hovered(), resp.is_pointer_button_down_on(), &display_name, &sub, None, |p, rect| {
                        icon_thumb(p, rect, icon, &display_name, fade, shimmer_time);
                    });
                    let menu = project_dots(ui, r, ("home_cloud_menu", o.place_id));
                    let mut menu_hit = menu.clicked();
                    egui::Popup::menu(&menu).show(|ui| {
                        if ui.button(rustudio_core::i18n::t("Open in Studio")).clicked() {
                            todo.push(Do::Cloud(o.place_id, false));
                            ui.close();
                        }
                        if ui.button(rustudio_core::i18n::t("Open a local copy")).clicked() {
                            todo.push(Do::Cloud(o.place_id, true));
                            ui.close();
                        }
                        if ui.button(rustudio_core::i18n::t("Copy place ID")).clicked() {
                            todo.push(Do::Copy(o.place_id.to_string()));
                            ui.close();
                        }
                        ui.separator();
                        if ui.button(rustudio_core::i18n::t("Remove from Recent")).clicked() {
                            todo.push(Do::Forget(o.place_id));
                            ui.close();
                        }
                    });
                    menu_hit |= menu.hovered();
                    resp.clone().on_hover_text(format!("{} by {}\nplace {} · universe {}", exp_title, o.creator_label(), o.place_id, o.universe_id));
                    if resp.clicked() && !menu_hit {
                        let ic = self.start.icons.get(&o.universe_id).map(|t| t.id());
                        self.start.card_open = Some(CardExpansion {
                            place_id: Some(o.place_id),
                            universe_id: o.universe_id,
                            name: display_name,
                            creator: o.creator_label(),
                            sub,
                            team_create: o.team_create.unwrap_or(false),
                            icon: ic,
                            origin: r,
                            opened_at: Instant::now(),
                            closing_at: None,
                        });
                    }
                    resp.context_menu(|ui| {
                        if ui.button(rustudio_core::i18n::t("Open")).clicked() {
                            todo.push(Do::Cloud(o.place_id, false));
                            ui.close();
                        }
                        if ui.button(rustudio_core::i18n::t("Copy place ID")).clicked() {
                            todo.push(Do::Copy(o.place_id.to_string()));
                            ui.close();
                        }
                    });
                }
                HomeProject::File(path) => {
                    let title = path.file_stem().and_then(|n| n.to_str()).unwrap_or_else(|| path.file_name().and_then(|n| n.to_str()).unwrap_or("Local project")).to_string();
                    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("Rojo").to_uppercase();
                    let sub = format!("{} · {ext}", rustudio_core::i18n::t("On this device"));
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::click());
                    let icon = if path.is_dir() { "folders" } else { "file-code" };
                    paint_card(ui, r, resp.hovered(), resp.is_pointer_button_down_on(), &title, &sub, Some("LOCAL PROJECT"), |p, rect| {
                        p.rect_filled(rect, CornerRadius::same(16), SURFACE);
                        crate::motion::radial_glow(p, Pos2::new(rect.center().x, rect.min.y + rect.height() * 0.25), rect.width() * 0.65, VIOLET, 0.20);
                        let side = (rect.height() * 0.34).min(54.0 * s);
                        crate::plush::paint(p, Rect::from_center_size(Pos2::new(rect.center().x, rect.min.y + rect.height() * 0.32), Vec2::splat(side)), icon, LAVENDER);
                    });
                    let menu = project_dots(ui, r, ("home_file_menu", path.clone()));
                    egui::Popup::menu(&menu).show(|ui| {
                        if ui.button(rustudio_core::i18n::t("Open")).clicked() {
                            todo.push(Do::OpenFile(Some(path.clone())));
                            ui.close();
                        }
                        if ui.button(rustudio_core::i18n::t("Copy path")).clicked() {
                            todo.push(Do::Copy(path.display().to_string()));
                            ui.close();
                        }
                        ui.separator();
                        if ui.button(rustudio_core::i18n::t("Remove from Recent")).clicked() {
                            todo.push(Do::ForgetFile(path.clone()));
                            ui.close();
                        }
                    });
                    if resp.clicked() && !menu.hovered() && !menu.clicked() {
                        if path.is_dir() {
                            self.open_folder(path.clone(), true);
                        } else {
                            todo.push(Do::OpenFile(Some(path.clone())));
                        }
                    }
                }
            }
        });
    }

    fn start_library_strip(&mut self, ui: &mut egui::Ui, todo: &mut Vec<Do>) {
        let s = crate::start_fx::metrics().scale;
        ui.add_space(4.0 * s);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(7.0 * s, 6.0 * s);
            ui.label(RichText::new(rustudio_core::i18n::t("Library")).font(crate::display::semibold(11.5 * s)).color(DIM));
            for (key, label) in [("files", "Recent Files"), ("mine", "My Experiences"), ("shared", "Shared with Me")] {
                if super::filter_pill(ui, label, false).clicked() {
                    todo.push(Do::Jump(key.into()));
                }
            }
            if let Some(Ok(groups)) = &self.start.groups {
                for group in groups.iter().take(6) {
                    let has = self.start.lists.get(&rustudio_account::ExperienceSource::Group(group.id))
                        .is_some_and(|p| !matches!(&p.list, Some(Ok(v)) if v.is_empty()) && !matches!(&p.list, Some(Err(_))));
                    if has && super::filter_pill(ui, &group.name, false).clicked() {
                        todo.push(Do::Jump(format!("group:{}", group.id)));
                    }
                }
            }
        });
        ui.add_space(10.0 * s);
    }

    /// Floating plush dock: five RForge destinations, a traveling selected
    /// capsule, inner/outer rim light and real press/hover motion.
    pub(super) fn start_bottom_bar(&mut self, ui: &mut egui::Ui, todo: &mut Vec<Do>) {
        let m = crate::start_fx::metrics();
        let s = m.scale;
        let w = ui.available_width();
        let h = m.bar_h;
        let enter = crate::start_fx::entrance(ui.ctx(), 1);
        let (bar, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
        let dock_w = (w * 0.68).clamp(430.0 * s, 660.0 * s).min(w - 2.0 * m.pad).max(280.0);
        let dock_h = 56.0 * s;
        let dy = (1.0 - enter) * 24.0;
        let dock = Rect::from_center_size(
            Pos2::new(bar.center().x, bar.center().y + dy - 1.0 * s),
            Vec2::new(dock_w, dock_h),
        );
        let pal = palette();
        let mut p = ui.painter().clone();
        if enter < 0.999 {
            p.set_opacity(enter);
        }
        let radius = (dock_h * 0.5) as u8;
        crate::motion::radial_glow(&p, Pos2::new(dock.center().x, dock.max.y + 8.0 * s), dock.width() * 0.42, VIOLET, 0.10);
        p.add(egui::epaint::Shadow {
            offset: [0, 9],
            blur: 26,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(2, 1, 10, 175),
        }.as_shape(dock, CornerRadius::same(radius)));
        crate::motion::gradient(&p, dock, Color32::from_rgb(0x20, 0x1a, 0x3d), Color32::from_rgb(0x15, 0x11, 0x2b), false);
        p.rect_stroke(dock, CornerRadius::same(radius), Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xb4, 0x9c, 0xff, 68)), egui::StrokeKind::Inside);
        p.rect_stroke(dock.shrink(3.0 * s), CornerRadius::same((radius as f32 - 3.0 * s).max(8.0) as u8), Stroke::new(1.0, Color32::from_white_alpha(13)), egui::StrokeKind::Inside);
        p.rect_filled(
            Rect::from_min_max(Pos2::new(dock.min.x + radius as f32, dock.min.y + 1.0), Pos2::new(dock.max.x - radius as f32, dock.min.y + 2.0)),
            CornerRadius::same(1),
            Color32::from_white_alpha(28),
        );
        self.ui_rects.insert("start.dock", dock);

        let active = if let Some(soon) = &self.start.coming_soon {
            soon.kind.tab_key()
        } else if self.ruppy.open {
            "chat"
        } else if self.start.active_nav == "templates" {
            "studio"
        } else {
            "home"
        };
        let entries = [
            ("home", "Home", "home"),
            ("studio", "Studio", "cube"),
            ("chat", "Chat", "chat-dots"),
            ("marketplace", "Marketplace", "store"),
            ("learn", "Learn", "book-open"),
        ];
        let inner = dock.shrink(5.0 * s);
        let tab_w = inner.width() / entries.len() as f32;
        let mut active_rect = None;
        let mut rects = Vec::with_capacity(entries.len());
        for (i, (key, _, _)) in entries.iter().enumerate() {
            let r = Rect::from_min_size(Pos2::new(inner.min.x + i as f32 * tab_w, inner.min.y), Vec2::new(tab_w, inner.height()));
            rects.push(r);
            if *key == active {
                active_rect = Some(r.shrink2(egui::vec2(3.0 * s, 0.0)));
            }
        }
        if let Some(pill) = crate::start_fx::bar_pill(ui.ctx(), active_rect) {
            let pr = pill.shrink2(egui::vec2(0.0, 0.5 * s));
            let rr = (pr.height() * 0.48) as u8;
            p.add(egui::epaint::Shadow {
                offset: [0, 3],
                blur: 9,
                spread: 0,
                color: Color32::from_rgba_unmultiplied(4, 2, 16, 100),
            }.as_shape(pr, CornerRadius::same(rr)));
            p.rect_filled(pr, CornerRadius::same(rr), Color32::from_rgb(0x32, 0x29, 0x55));
            p.rect_stroke(pr, CornerRadius::same(rr), Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xb7, 0xa0, 0xff, 78)), egui::StrokeKind::Inside);
            p.rect_filled(
                Rect::from_min_max(Pos2::new(pr.min.x + 12.0 * s, pr.min.y + 1.0), Pos2::new(pr.max.x - 12.0 * s, pr.min.y + 2.0)),
                CornerRadius::same(1),
                Color32::from_white_alpha(24),
            );
            let whisker = Rect::from_center_size(Pos2::new(pr.center().x, pr.max.y - 2.0 * s), Vec2::new(pr.width() * 0.34, 2.4 * s));
            p.rect_filled(whisker, CornerRadius::same(2), LAVENDER);
        }
        for ((key, label, icon), r) in entries.iter().zip(rects) {
            let id = egui::Id::new(("start_dock_tab", *key));
            let hit = Rect::from_center_size(r.center(), Vec2::new(r.width(), r.height().max(48.0)));
            let resp = ui.interact(hit, id, Sense::click());
            let selected = *key == active;
            let hov = crate::motion::hover(ui.ctx(), id.with("hov"), resp.hovered());
            let press = crate::motion::press(ui.ctx(), id.with("press"), resp.is_pointer_button_down_on());
            if !selected && hov > 0.01 {
                p.rect_filled(r.shrink2(egui::vec2(4.0 * s, 1.0)), CornerRadius::same((r.height() * 0.44) as u8), crate::motion::fade(pal.pill_bg, hov * 0.55));
            }
            let draw = crate::motion::scale(r, crate::motion::press_scale(press));
            let lift = 1.5 * hov * s;
            let icon_col = if selected { LAVENDER } else { crate::motion::mix(DIM, TEXT, hov) };
            let text_col = if selected { TEXT } else { crate::motion::mix(MUTED, TEXT, hov) };
            crate::plush::paint(
                &p,
                Rect::from_center_size(Pos2::new(draw.center().x, draw.center().y - 8.0 * s - lift), Vec2::splat(19.0 * s)),
                icon,
                icon_col,
            );
            p.text(
                Pos2::new(draw.center().x, draw.center().y + 12.0 * s - lift * 0.35),
                egui::Align2::CENTER_CENTER,
                rustudio_core::i18n::t(label),
                crate::display::semibold((10.0 * s).max(8.8)),
                text_col,
            );
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let rect_key = match *key {
                "home" => "start.tab.home",
                "studio" => "start.tab.studio",
                "chat" => "start.tab.chat",
                "marketplace" => "start.tab.marketplace",
                "learn" => "start.tab.learn",
                _ => unreachable!(),
            };
            self.ui_rects.insert(rect_key, r);
            if resp.clicked() {
                match *key {
                    "home" => todo.push(Do::Jump("home".into())),
                    "studio" => todo.push(Do::Jump("templates".into())),
                    "chat" => todo.push(Do::Chat),
                    "marketplace" => todo.push(Do::ComingSoon(ComingSoonKind::Marketplace, r)),
                    "learn" => todo.push(Do::ComingSoon(ComingSoonKind::Learn, r)),
                    _ => {}
                }
            }
        }
    }

    /// Activity anchored to the bell. Every row reflects live local state;
    /// there are no fabricated notifications or unread counts.
    pub(super) fn start_notifications(&mut self, ctx: &Context, todo: &mut Vec<Do>) {
        if !self.start.notifications_open && self.start.notifications_exit.is_none() {
            return;
        }
        let Some(anchor) = self.ui_rects.get("start.bell").copied() else {
            return;
        };
        let screen = ctx.content_rect();
        let pal = palette();
        let target = activity_target(screen, anchor);
        let exit = self.start.notifications_exit.map(|at| (at.elapsed().as_secs_f32() / 0.16).clamp(0.0, 1.0));
        if exit == Some(1.0) {
            self.start.notifications_open = false;
            self.start.notifications_exit = None;
            self.start.notifications_at = None;
            return;
        }
        let opened = self.start.notifications_at.get_or_insert_with(Instant::now);
        let enter = crate::motion::spring((opened.elapsed().as_secs_f32() / 0.28).clamp(0.0, 1.0));
        let phase = exit.map_or(enter, |t| 1.0 - t * t);
        let alpha = exit.map_or(crate::motion::progress(opened.elapsed().as_secs_f32(), 0.18), |t| 1.0 - t).clamp(0.0, 1.0);
        if phase < 0.999 || exit.is_some() {
            ctx.request_repaint();
        }
        let origin = Rect::from_center_size(anchor.center(), Vec2::splat(28.0));
        let r = super::lerp_rect(origin, target, phase.clamp(0.0, 1.06));
        let interactive = exit.is_none() && enter > 0.72;
        egui::Area::new(egui::Id::new("start_activity_popover"))
            .order(egui::Order::Foreground)
            .fixed_pos(r.min)
            .show(ctx, |ui| {
                let (panel, _) = ui.allocate_exact_size(r.size(), Sense::hover());
                let mut p = ui.painter().clone();
                p.set_opacity(alpha);
                p.add(egui::epaint::Shadow {
                    offset: [0, 10],
                    blur: 28,
                    spread: 0,
                    color: Color32::from_rgba_unmultiplied(3, 2, 12, 165),
                }.as_shape(panel, CornerRadius::same(20)));
                p.rect_filled(panel, CornerRadius::same(20), crate::motion::fade(pal.popup_bg, 0.985));
                crate::motion::radial_glow(&p, panel.right_top(), panel.width() * 0.65, VIOLET, 0.14);
                p.rect_stroke(panel, CornerRadius::same(20), Stroke::new(1.0, crate::motion::mix(pal.border, LAVENDER, 0.28)), egui::StrokeKind::Inside);
                let _block = ui.interact(panel, egui::Id::new("start_activity_sheet"), Sense::click());
                p.text(panel.min + Vec2::new(18.0, 23.0), egui::Align2::LEFT_CENTER, rustudio_core::i18n::t("Activity"), crate::display::extrabold(16.0), TEXT);
                let close_r = Rect::from_center_size(panel.right_top() + Vec2::new(-23.0, 22.0), Vec2::splat(28.0));
                let close = ui.interact(close_r, egui::Id::new("start_activity_close"), Sense::click());
                p.circle_filled(close_r.center(), 13.0, if close.hovered() { pal.pill_hover } else { pal.pill_bg });
                crate::plush::paint(&p, close_r.shrink(8.0), "x", MUTED);
                p.line_segment([panel.min + Vec2::new(16.0, 44.0), Pos2::new(panel.max.x - 16.0, panel.min.y + 44.0)], Stroke::new(1.0, pal.divider));

                let busy = self.start.busy() || self.cloud.busy() || self.game.account.busy();
                let error = self.cloud.open_error.clone().or(self.start.url_error.clone());
                let ruppy_attention = self.ruppy.notice().is_some();
                let tr = |text: &str| rustudio_core::i18n::t(text).into_owned();
                let (icon, headline, detail, color) = if let Some(err) = error {
                    ("alert-triangle", tr("Something needs attention"), err, pal.warning)
                } else if ruppy_attention {
                    ("ruppy", tr("Ruppy needs your attention"), tr("Open Chat to review the latest update."), LAVENDER)
                } else if busy {
                    ("refresh", tr("Syncing your workspace"), tr("Projects and account details are updating."), LAVENDER)
                } else {
                    ("circle-check", tr("You're all caught up"), tr("Project and account activity will appear here."), GREEN)
                };
                let body_bottom = (panel.max.y - 60.0).min(panel.min.y + 124.0);
                let body = Rect::from_min_max(panel.min + Vec2::new(14.0, 52.0), Pos2::new(panel.max.x - 14.0, body_bottom));
                p.rect_filled(body, CornerRadius::same(13), pal.card);
                crate::plush::paint(&p, Rect::from_center_size(body.left_center() + Vec2::new(22.0, 0.0), Vec2::splat(24.0)), icon, color);
                let tx = body.min.x + 44.0;
                let tw = body.max.x - tx - 10.0;
                p.text(Pos2::new(tx, body.min.y + 23.0), egui::Align2::LEFT_CENTER, elide(&p, &headline, &crate::display::semibold(12.0), tw), crate::display::semibold(12.0), TEXT);
                let detail = elide(&p, &detail, &crate::display::regular(10.5), tw);
                p.text(Pos2::new(tx, body.min.y + 43.0), egui::Align2::LEFT_CENTER, detail, crate::display::regular(10.5), MUTED);

                let y = panel.max.y - 48.0;
                let gap = 8.0;
                let bw = (panel.width() - 28.0 - gap) * 0.5;
                let refresh_r = Rect::from_min_size(Pos2::new(panel.min.x + 14.0, y), Vec2::new(bw, 34.0));
                let chat_r = Rect::from_min_size(Pos2::new(refresh_r.max.x + gap, y), Vec2::new(bw, 34.0));
                if small_action(ui, refresh_r, "refresh", "Refresh", interactive).clicked() {
                    todo.push(Do::Refresh);
                    todo.push(Do::CloseNotifications);
                }
                if small_action(ui, chat_r, "chat-dots", "Open Chat", interactive).clicked() {
                    todo.push(Do::Chat);
                    todo.push(Do::CloseNotifications);
                }
                if interactive && close.clicked() {
                    todo.push(Do::CloseNotifications);
                }
                self.ui_rects.insert("start.activity", panel);
            });
        if exit.is_none() {
            let outside = ctx.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer.interact_pos().is_some_and(|pos| !target.contains(pos) && !anchor.contains(pos))
            });
            if outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                todo.push(Do::CloseNotifications);
            }
        }
    }

    /// Marketplace / Learn modal. It blooms from whichever entry point was
    /// tapped (Quick Access or dock), traps the scrim click, supports Escape,
    /// and plays a matching collapse before relinquishing input.
    pub(super) fn start_coming_soon(&mut self, ctx: &Context, todo: &mut Vec<Do>) {
        let Some(mut modal) = self.start.coming_soon.take() else {
            return;
        };
        let screen = ctx.content_rect();
        let open_t = (modal.opened_at.elapsed().as_secs_f32() / 0.34).clamp(0.0, 1.0);
        let close_t = modal.closing_at.map(|at| (at.elapsed().as_secs_f32() / 0.18).clamp(0.0, 1.0));
        if close_t == Some(1.0) {
            return;
        }
        let enter = crate::motion::spring(open_t);
        let phase = close_t.map_or(enter, |t| 1.0 - t * t);
        let scrim = close_t.map_or(crate::motion::ease_out(open_t), |t| 1.0 - t) * 0.68;
        let target = coming_soon_target(screen);
        let r = super::lerp_rect(modal.origin, target, phase.max(0.0));
        let interactive = close_t.is_none() && open_t >= 0.62;
        if close_t.is_some() || open_t < 1.0 {
            ctx.request_repaint();
        }
        let mut close = false;
        egui::Area::new(egui::Id::new("start_coming_soon"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (full, _) = ui.allocate_exact_size(screen.size(), Sense::hover());
                let p = ui.painter().clone();
                p.rect_filled(full, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(4, 2, 14, (scrim * 255.0) as u8));
                let radius = (12.0 + 14.0 * phase.clamp(0.0, 1.0)) as u8;
                p.add(egui::epaint::Shadow {
                    offset: [0, 18],
                    blur: 42,
                    spread: 0,
                    color: Color32::from_rgba_unmultiplied(2, 1, 10, (190.0 * scrim / 0.68) as u8),
                }.as_shape(r, CornerRadius::same(radius)));
                p.rect_filled(r, CornerRadius::same(radius), palette().popup_bg);
                let mut art = p.with_clip_rect(r);
                paint_identity_waves(&art, Rect::from_min_size(r.min, Vec2::new(r.width(), r.height() * 0.66)));
                art.rect_filled(r, CornerRadius::same(radius), Color32::from_rgba_unmultiplied(0x12, 0x0e, 0x28, 86));
                p.rect_stroke(r, CornerRadius::same(radius), Stroke::new(1.2, Color32::from_rgba_unmultiplied(0xb5, 0x9d, 0xff, 110)), egui::StrokeKind::Inside);
                let _block = ui.interact(r, egui::Id::new("start_coming_soon_sheet"), Sense::click());
                let content_alpha = crate::motion::progress((open_t - 0.18).max(0.0), 0.24) * close_t.map_or(1.0, |t| 1.0 - t);
                let mut cp = p.clone();
                cp.set_opacity(content_alpha);
                let short_sheet = r.height() < 250.0;
                let tile_side = if short_sheet { 44.0 } else { 58.0 };
                let tile = Rect::from_center_size(Pos2::new(r.center().x, r.min.y + if short_sheet { 38.0 } else { 55.0 }), Vec2::splat(tile_side));
                crate::motion::radial_glow(&cp, tile.center(), 70.0, VIOLET, 0.24);
                cp.rect_filled(tile, CornerRadius::same(if short_sheet { 14 } else { 18 }), Color32::from_rgb(0x31, 0x27, 0x59));
                cp.rect_stroke(tile, CornerRadius::same(if short_sheet { 14 } else { 18 }), Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xc1, 0xae, 0xff, 88)), egui::StrokeKind::Inside);
                crate::plush::paint(&cp, tile.shrink(if short_sheet { 10.0 } else { 13.0 }), modal.kind.icon(), LAVENDER);
                cp.text(
                    Pos2::new(r.center().x, r.min.y + if short_sheet { 74.0 } else { 106.0 }),
                    egui::Align2::CENTER_CENTER,
                    rustudio_core::i18n::t("Coming soon"),
                    crate::display::semibold(11.0),
                    LAVENDER,
                );
                let title = rustudio_core::i18n::t("{title} is on its way").replace("{title}", &rustudio_core::i18n::t(modal.kind.title()));
                cp.text(
                    Pos2::new(r.center().x, r.min.y + if short_sheet { 96.0 } else { 135.0 }),
                    egui::Align2::CENTER_CENTER,
                    title,
                    crate::display::extrabold(if short_sheet { 18.0 } else { 21.0 }),
                    TEXT,
                );
                let body_width = r.width() - if short_sheet { 36.0 } else { 58.0 };
                let body_font = crate::display::regular(if short_sheet { 11.0 } else { 12.0 });
                let galley = cp.layout(
                    rustudio_core::i18n::t(modal.kind.body()).into_owned(),
                    body_font,
                    MUTED,
                    body_width,
                );
                cp.galley(Pos2::new(r.center().x - body_width * 0.5, r.min.y + if short_sheet { 116.0 } else { 155.0 }), galley, MUTED);
                let btn_w = 132.0;
                let btn_h = if short_sheet { 32.0 } else { 36.0 };
                let btn_r = Rect::from_center_size(Pos2::new(r.center().x, r.max.y - if short_sheet { 23.0 } else { 29.0 }), Vec2::new(btn_w, btn_h));
                let id = egui::Id::new("start_coming_soon_done");
                let resp = ui.interact(btn_r, id, if interactive { Sense::click() } else { Sense::hover() });
                let hov = crate::motion::hover(ctx, id.with("hov"), interactive && resp.hovered());
                let press = crate::motion::press(ctx, id.with("press"), interactive && resp.is_pointer_button_down_on());
                let draw = crate::motion::scale(btn_r, crate::motion::press_scale(press));
                cp.rect_filled(draw, CornerRadius::same(18), crate::motion::mix(LAVENDER, Color32::WHITE, 0.14 * hov));
                cp.text(draw.center(), egui::Align2::CENTER_CENTER, rustudio_core::i18n::t("Got it"), crate::display::semibold(13.0), palette().text_on_accent);
                if interactive && resp.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if interactive && resp.clicked() {
                    close = true;
                }
                self.ui_rects.insert("start.coming_soon", r);
                self.ui_rects.insert("start.coming_soon.done", btn_r);
            });
        if close_t.is_none() {
            let outside = ctx.input(|i| {
                i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|pos| !r.contains(pos))
            });
            if close || outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                modal.closing_at = Some(Instant::now());
                ctx.request_repaint();
            }
        }
        self.start.coming_soon = Some(modal);
    }
}

#[derive(Clone, Copy)]
enum QuickAction {
    Jump(&'static str),
    Chat,
    Soon(ComingSoonKind),
    OpenFile,
    OpenFolder,
}

struct QuickCard {
    key: &'static str,
    icon: &'static str,
    title: &'static str,
    sub: &'static str,
    action: QuickAction,
}

enum HomeProject {
    Cloud(RecentPlace),
    File(PathBuf),
}

fn hero_height(width: f32, scale: f32, viewport_height: f32) -> f32 {
    // Preserve the supplied 1561×374 art whenever vertical room allows it.
    // On a short phone, cap at 36% of the window so Quick Access's first row
    // remains readable above the floating dock instead of ending at its icons.
    let art = (width * 374.0 / 1561.0).clamp(126.0 * scale, 292.0 * scale);
    art.min((viewport_height * 0.36).max(126.0 * scale))
}

fn quick_card_height(width: f32, scale: f32) -> f32 {
    (width / 2.12).clamp(92.0 * scale, 124.0 * scale)
}

fn activity_target(screen: Rect, anchor: Rect) -> Rect {
    let w = (screen.width() - 20.0).clamp(260.0, 330.0);
    let h = (screen.height() - 16.0).clamp(160.0, 196.0);
    let min_x = screen.min.x + 10.0;
    let max_x = (screen.max.x - w - 10.0).max(min_x);
    let x = (anchor.max.x - w).clamp(min_x, max_x);
    let below = anchor.max.y + 9.0;
    let min_y = screen.min.y + 8.0;
    let max_y = (screen.max.y - h - 8.0).max(min_y);
    let y = if below + h <= screen.max.y - 8.0 {
        below.clamp(min_y, max_y)
    } else {
        (anchor.min.y - h - 9.0).clamp(min_y, max_y)
    };
    Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h))
}

fn coming_soon_target(screen: Rect) -> Rect {
    let w = (screen.width() - 24.0).clamp(280.0, 410.0);
    let h = (screen.height() - 24.0).clamp(220.0, 272.0);
    Rect::from_center_size(screen.center(), Vec2::new(w, h))
}

fn home_columns(ui: &egui::Ui) -> usize {
    if ui.available_width() < 590.0 { 2 } else { 4 }
}

fn home_grid(ui: &mut egui::Ui, n: usize, mut each: impl FnMut(&mut egui::Ui, usize, f32)) {
    let m = crate::start_fx::metrics();
    let cols = home_columns(ui);
    let gap = 12.0 * m.scale;
    let card_w = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).max(110.0);
    let mut i = 0;
    while i < n {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for _ in 0..cols {
                if i >= n {
                    break;
                }
                each(ui, i, card_w);
                i += 1;
            }
        });
        ui.add_space(gap);
    }
}

fn section_heading(ui: &mut egui::Ui, key: &'static str, title: &'static str, action: &'static str) -> egui::Response {
    let s = crate::start_fx::metrics().scale;
    let h = 28.0 * s;
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
    let mut p = ui.painter().clone();
    let enter = crate::start_fx::entrance(ui.ctx(), 2);
    p.set_opacity(enter);
    p.text(
        Pos2::new(r.min.x + 3.0 * s, r.center().y),
        egui::Align2::LEFT_CENTER,
        rustudio_core::i18n::t(title),
        crate::display::extrabold(17.5 * s),
        TEXT,
    );
    let font = crate::display::semibold(11.5 * s);
    let label = rustudio_core::i18n::t(action);
    let tw = p.layout_no_wrap(label.to_string(), font.clone(), LAVENDER).size().x;
    let ar = Rect::from_center_size(Pos2::new(r.max.x - (tw + 24.0 * s) * 0.5, r.center().y), Vec2::new(tw + 24.0 * s, h));
    let id = egui::Id::new(("start_section_see_all", key));
    let resp = ui.interact(ar, id, Sense::click());
    let hov = crate::motion::hover(ui.ctx(), id.with("hov"), resp.hovered());
    let col = crate::motion::mix(LAVENDER, TEXT, hov);
    p.text(Pos2::new(ar.min.x, ar.center().y), egui::Align2::LEFT_CENTER, label, font, col);
    crate::plush::paint(&p, Rect::from_center_size(Pos2::new(ar.max.x - 8.0 * s + 2.0 * hov, ar.center().y), Vec2::splat(13.0 * s)), "arrow-right", col);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn quick_card(ui: &mut egui::Ui, card: &QuickCard, w: f32, index: usize) -> (Rect, egui::Response) {
    let m = crate::start_fx::metrics();
    let s = m.scale;
    let h = quick_card_height(w, s);
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let id = egui::Id::new(("start_quick_card", card.key));
    let hov = crate::motion::hover(ui.ctx(), id.with("hov"), resp.hovered());
    let press = crate::motion::press(ui.ctx(), id.with("press"), resp.is_pointer_button_down_on());
    let arrive = crate::start_fx::card(ui.ctx(), index);
    let breathe = crate::start_fx::search_breathe(ui.ctx(), index);
    let mut draw = crate::motion::lift(r, hov, 2.5 * s);
    draw = crate::motion::scale(draw, (0.94 + 0.06 * breathe) * crate::motion::press_scale(press));
    draw = draw.translate(egui::vec2(0.0, 12.0 * (1.0 - arrive.min(1.0))));
    let mut p = ui.painter().with_clip_rect(r.expand(5.0));
    p.set_opacity((arrive * breathe).min(1.0));
    let corner = (17.0 * s) as u8;
    p.add(egui::epaint::Shadow {
        offset: [0, (3.0 + 4.0 * hov) as i8],
        blur: (10.0 + 10.0 * hov) as u8,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(3, 2, 12, (80.0 + 50.0 * hov) as u8),
    }.as_shape(draw, CornerRadius::same(corner)));
    crate::motion::gradient(
        &p,
        draw,
        crate::motion::mix(Color32::from_rgb(0x21, 0x1c, 0x40), Color32::from_rgb(0x2c, 0x24, 0x50), hov),
        Color32::from_rgb(0x18, 0x14, 0x31),
        false,
    );
    crate::motion::radial_glow(&p, Pos2::new(draw.min.x + 34.0 * s, draw.min.y + 24.0 * s), 56.0 * s, VIOLET, 0.11 + 0.08 * hov);
    p.rect_filled(Rect::from_min_max(draw.min + Vec2::new(14.0, 1.0), Pos2::new(draw.max.x - 14.0, draw.min.y + 1.6)), CornerRadius::same(1), Color32::from_white_alpha(18));
    let icon_side = 35.0 * s;
    let icon_top = 13.0 * s + (h - 92.0 * s).max(0.0) * 0.25;
    let icon_r = Rect::from_min_size(draw.min + Vec2::new(18.0 * s, icon_top - 1.5 * hov), Vec2::splat(icon_side));
    p.add(egui::epaint::Shadow {
        offset: [0, 3],
        blur: 7,
        spread: 0,
        color: crate::motion::fade(VIOLET, 0.28),
    }.as_shape(icon_r, CornerRadius::same(9)));
    crate::plush::paint(&p, icon_r, card.icon, LAVENDER);
    let tx = draw.min.x + 18.0 * s;
    let text_w = (draw.width() - 52.0 * s).max(50.0);
    p.text(
        Pos2::new(tx, draw.max.y - 31.0 * s),
        egui::Align2::LEFT_CENTER,
        elide(&p, rustudio_core::i18n::t(card.title).as_ref(), &crate::display::semibold(12.5 * s), text_w),
        crate::display::semibold(12.5 * s),
        TEXT,
    );
    p.text(
        Pos2::new(tx, draw.max.y - 13.0 * s),
        egui::Align2::LEFT_CENTER,
        elide(&p, rustudio_core::i18n::t(card.sub).as_ref(), &crate::display::regular((10.0 * s).max(8.8)), draw.width() - 26.0 * s),
        crate::display::regular((10.0 * s).max(8.8)),
        MUTED,
    );
    let arrow_c = Pos2::new(draw.max.x - 19.0 * s, draw.max.y - 23.0 * s + 1.0 * hov);
    p.circle_filled(arrow_c, 12.0 * s, crate::motion::mix(Color32::from_rgb(0x28, 0x21, 0x49), Color32::from_rgb(0x3c, 0x30, 0x68), hov));
    crate::plush::paint(&p, Rect::from_center_size(arrow_c + Vec2::new(1.5 * hov, 0.0), Vec2::splat(12.0 * s)), "arrow-right", crate::motion::mix(MUTED, TEXT, hov));
    p.rect_stroke(draw, CornerRadius::same(corner), Stroke::new(1.0 + 0.4 * hov, crate::motion::mix(palette().border, LAVENDER, 0.50 * hov)), egui::StrokeKind::Inside);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    (r, resp)
}

fn new_project_card(ui: &mut egui::Ui, w: f32, h: f32) -> egui::Response {
    let s = crate::start_fx::metrics().scale;
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let id = egui::Id::new("start_new_project_card");
    let hov = crate::motion::hover(ui.ctx(), id.with("hov"), resp.hovered());
    let press = crate::motion::press(ui.ctx(), id.with("press"), resp.is_pointer_button_down_on());
    let slot = crate::start_fx::next_card();
    let arrive = crate::start_fx::card(ui.ctx(), slot);
    let mut draw = crate::motion::lift(r, hov, 2.5 * s);
    draw = crate::motion::scale(draw, crate::motion::press_scale(press));
    draw = draw.translate(egui::vec2(0.0, 12.0 * (1.0 - arrive.min(1.0))));
    let mut p = ui.painter().with_clip_rect(r.expand(5.0));
    p.set_opacity(arrive.min(1.0));
    let corner = 16u8;
    p.add(egui::epaint::Shadow {
        offset: [0, 5],
        blur: (12.0 + 10.0 * hov) as u8,
        spread: 0,
        color: crate::motion::fade(VIOLET, 0.10 + 0.20 * hov),
    }.as_shape(draw, CornerRadius::same(corner)));
    p.rect_filled(draw, CornerRadius::same(corner), crate::motion::mix(SURFACE, SURFACE_HI, hov));
    crate::motion::radial_glow(&p, draw.center(), draw.width() * 0.58, VIOLET, 0.08 + 0.12 * hov);
    p.rect_stroke(draw, CornerRadius::same(corner), Stroke::new(1.0 + 0.4 * hov, crate::motion::mix(palette().border, LAVENDER, 0.20 + 0.60 * hov)), egui::StrokeKind::Inside);
    let c = Pos2::new(draw.center().x, draw.center().y - 13.0 * s);
    let arm = 12.0 * s * (1.0 + 0.08 * hov);
    p.line_segment([c - Vec2::new(arm, 0.0), c + Vec2::new(arm, 0.0)], Stroke::new(1.8 * s, LAVENDER));
    p.line_segment([c - Vec2::new(0.0, arm), c + Vec2::new(0.0, arm)], Stroke::new(1.8 * s, LAVENDER));
    p.text(Pos2::new(draw.center().x, c.y + 31.0 * s), egui::Align2::CENTER_CENTER, rustudio_core::i18n::t("New Project"), crate::display::semibold(12.5 * s), TEXT);
    p.text(Pos2::new(draw.center().x, c.y + 48.0 * s), egui::Align2::CENTER_CENTER, rustudio_core::i18n::t("Blank Baseplate"), crate::display::regular(10.0 * s), MUTED);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn project_dots(ui: &mut egui::Ui, card: Rect, salt: impl std::hash::Hash + std::fmt::Debug) -> egui::Response {
    let s = crate::start_fx::metrics().scale;
    let r = Rect::from_center_size(Pos2::new(card.max.x - 19.0 * s, card.max.y - 16.0 * s), Vec2::splat(27.0 * s));
    let resp = ui.interact(r, ui.id().with(salt), Sense::click());
    if resp.hovered() {
        ui.painter().circle_filled(r.center(), r.width() * 0.45, Color32::from_white_alpha(22));
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    crate::plush::paint(ui.painter(), r.shrink(6.0 * s), "dots", Color32::from_white_alpha(220));
    resp
}

fn small_action(ui: &mut egui::Ui, r: Rect, icon: &str, label: &str, enabled: bool) -> egui::Response {
    let resp = ui.interact(r, ui.id().with(("activity_action", label)), if enabled { Sense::click() } else { Sense::hover() });
    let hov = crate::motion::hover(ui.ctx(), resp.id.with("hov"), enabled && resp.hovered());
    let press = crate::motion::press(ui.ctx(), resp.id.with("press"), enabled && resp.is_pointer_button_down_on());
    let draw = crate::motion::scale(r, crate::motion::press_scale(press));
    let p = ui.painter();
    p.rect_filled(draw, CornerRadius::same(11), crate::motion::mix(SURFACE_HI, palette().pill_hover, hov));
    p.rect_stroke(draw, CornerRadius::same(11), Stroke::new(1.0, palette().border), egui::StrokeKind::Inside);
    let font = crate::display::semibold(11.0);
    let tw = p.layout_no_wrap(label.to_string(), font.clone(), TEXT).size().x;
    let x = draw.center().x - (tw + 20.0) * 0.5;
    crate::plush::paint(p, Rect::from_center_size(Pos2::new(x + 7.0, draw.center().y), Vec2::splat(14.0)), icon, LAVENDER);
    p.text(Pos2::new(x + 20.0, draw.center().y), egui::Align2::LEFT_CENTER, rustudio_core::i18n::t(label), font, if enabled { TEXT } else { DIM });
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coming_soon_destinations_have_real_copy_and_icons() {
        for kind in [ComingSoonKind::Marketplace, ComingSoonKind::Learn] {
            assert!(!kind.title().is_empty());
            assert!(kind.body().len() > 40);
            assert!(crate::plush::has(kind.icon()), "missing icon {}", kind.icon());
        }
    }

    #[test]
    fn scoped_home_skin_restores_style_and_nested_marker() {
        let ctx = Context::default();
        let original = ctx.global_style();
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("rforge_home_skin_active"), false));
        {
            let _outer = style_scope(&ctx);
            assert_eq!(palette_for(&ctx).start_canvas, INK);
            {
                let _inner = style_scope(&ctx);
                assert_eq!(palette_for(&ctx).start_canvas, INK);
            }
            assert_eq!(palette_for(&ctx).start_canvas, INK, "inner drop must preserve the outer scope");
        }
        assert!(Arc::ptr_eq(&original, &ctx.global_style()), "the exact editor Style must be restored");
        let active = ctx.data(|d| d.get_temp::<bool>(egui::Id::new("rforge_home_skin_active")).unwrap_or(false));
        assert!(!active, "the previous skin marker must be restored");
    }

    #[test]
    fn backdrop_is_painted_before_home_chrome_on_the_root_layer() {
        let ctx = Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 360.0));
        let marker = Color32::from_rgb(1, 2, 3);
        let output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            paint_backdrop(ui);
            // Modern panels share this root layer; this stands in for the
            // first opaque/text shape drawn by the header, body or dock.
            ui.painter().rect_filled(Rect::from_min_size(Pos2::new(20.0, 20.0), Vec2::splat(40.0)), CornerRadius::ZERO, marker);
        });
        let find_fill = |color| output.shapes.iter().position(|cs| matches!(&cs.shape, egui::Shape::Rect(r) if r.fill == color));
        let backdrop = find_fill(INK).expect("opaque Home backdrop");
        let chrome = find_fill(marker).expect("Home chrome marker");
        drop(find_fill);
        output.drop_without_applying_deltas();
        assert!(backdrop < chrome, "backdrop shape {backdrop} painted over Home chrome {chrome}");
    }

    #[test]
    fn home_copy_has_spanish_entries() {
        use rustudio_core::i18n::{translate, Language};
        for key in [
            "Quick Access",
            "Your Recent Projects",
            "Chat with Ruppy",
            "Create something extraordinary.",
            "Build faster with Ruppy.",
            "Opened {when}",
            "Continue {name} · {when}",
            "Activity",
            "You're all caught up",
            "{title} is on its way",
            "{n} today",
        ] {
            assert_ne!(translate(Language::Spanish, key), key, "missing Spanish entry for {key}");
        }
    }

    #[test]
    fn dashboard_cards_keep_the_reference_art_proportions() {
        // The linear band keeps the art's aspect ratio; wide and tiny
        // viewports clamp instead of swallowing the cards below the hero.
        assert!((hero_height(1080.0, 1.0, 900.0) - 1080.0 * 374.0 / 1561.0).abs() < 0.01);
        assert!((hero_height(1561.0, 1.0, 900.0) - 292.0).abs() < 0.01);
        assert!((hero_height(100.0, 0.78, 240.0) - 126.0 * 0.78).abs() < 0.01);
        assert!((hero_height(760.0, 0.78, 360.0) - 129.6).abs() < 0.01);
        assert!(hero_height(1000.0, 1.28, 660.0) > 235.0);
        assert!(quick_card_height(388.0, 1.28) >= 158.0);
        assert!(quick_card_height(180.0, 0.78) >= 72.0);
    }

    #[test]
    fn overlays_stay_inside_compact_landscape_bounds() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 240.0));
        let anchor = Rect::from_min_size(Pos2::new(270.0, 6.0), Vec2::splat(34.0));
        let activity = activity_target(screen, anchor);
        let coming = coming_soon_target(screen);
        assert!(screen.contains_rect(activity), "activity escaped screen: {activity:?}");
        assert!(screen.contains_rect(coming), "coming soon escaped screen: {coming:?}");
    }

    #[test]
    fn home_skin_keeps_dark_contrast_without_mutating_theme_choice() {
        let before = theme::active_id();
        let p = palette();
        assert!(!p.is_light);
        assert_eq!(p.start_canvas, INK);
        assert_ne!(p.accent_hero, Color32::from_rgb(0x00, 0xa2, 0xff));
        assert_eq!(theme::active_id(), before);
    }
}
