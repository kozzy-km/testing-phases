//! RForge Studio's adaptive document header, command bubbles, section switcher
//! and grouped ribbon tools. Every action and shortcut still comes from the
//! offline Studio action table (checks/ui/studio/ribbon-*.png).

use egui::{Color32, Id, Rect, Sense, Vec2};

use crate::app::{Editor, Tool};
use crate::studio_ui::{run_type_key, tab_rect_key, RibbonTab, RunType};
use crate::studio_ui::theme;

/// The dragger settings drop-down's popup id (the `dragger_menu` action opens it).
pub(crate) const DRAGGER_MENU_ID: &str = "dragger_menu";
/// Model > Constraint drop-down's popup id (the `constraint_menu` action opens it).
pub(crate) const CONSTRAINT_MENU_ID: &str = "constraint_menu";

/// One raised tool-group capsule. A `Noop` is reserved before the group's
/// widgets and replaced once the group ends, so its fill and rim sit *behind*
/// those widgets without a second layout pass or any retained widget state.
#[derive(Default)]
struct ToolGroupFrame {
    slot: Option<egui::layers::ShapeIdx>,
    start_x: f32,
}

impl ToolGroupFrame {
    fn begin(&mut self, ui: &egui::Ui) {
        self.start_x = ui.cursor().min.x;
        self.slot = Some(ui.painter().add(egui::Shape::Noop));
    }

    fn finish(&mut self, ui: &egui::Ui) {
        let Some(slot) = self.slot.take() else { return };
        let end_x = ui.cursor().min.x - ui.spacing().item_spacing.x;
        // Empty plugin/custom groups leave their placeholder as a true Noop.
        if end_x - self.start_x < 12.0 {
            return;
        }
        let used = ui.min_rect();
        let rect = Rect::from_min_max(
            egui::pos2(self.start_x - 3.0, used.min.y - 2.0),
            egui::pos2(end_x + 3.0, used.max.y + 2.0),
        );
        let pal = theme::current();
        let fill = crate::motion::mix(pal.pill_bg, pal.card_hover, 0.22);
        ui.painter().set(
            slot,
            egui::Shape::Vec(vec![
                egui::Shape::rect_filled(rect, egui::CornerRadius::same(12), fill),
                egui::Shape::rect_stroke(
                    rect,
                    egui::CornerRadius::same(12),
                    egui::Stroke::new(1.0, pal.border_subtle),
                    egui::StrokeKind::Inside,
                ),
            ]),
        );
    }

    fn divider(&mut self, ui: &mut egui::Ui) {
        self.finish(ui);
        ui.add_space(8.0);
        self.begin(ui);
    }
}

/// Studio's ribbon button: a 24-px icon over an 11-px label.
pub fn ribbon_button(ui: &mut egui::Ui, icon: &str, label: &str, active: bool, enabled: bool) -> egui::Response {
    let pal = theme::current();
    let label_cow = rustudio_core::i18n::t(label);
    let label = label_cow.as_ref();
    let font = egui::FontId::proportional(11.5);
    let tw = ui.fonts_mut(|f| f.layout_no_wrap(label.into(), font.clone(), pal.text).size().x);
    let w = (tw + 12.0).max(50.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 52.0), sense);
    let p = ui.painter().clone();

    // Ribbon tools are the most-clicked controls in the Studio, so they get the
    // full feedback: the pill washes in, the icon lifts a couple of pixels on
    // hover and the whole button squeezes while held.
    let hover_t = crate::motion::hover(ui.ctx(), resp.id.with("rb_h"), enabled && resp.hovered());
    let press_t = crate::motion::press(ui.ctx(), resp.id.with("rb_p"), enabled && resp.is_pointer_button_down_on());
    let active_t = crate::motion::flip(ui.ctx(), resp.id.with("rb_a"), active, crate::motion::CARD);
    let squeeze = crate::motion::press_scale(press_t);

    let pill_r = crate::motion::scale(r.shrink(1.0), squeeze);
    if active_t > 0.01 {
        p.rect_filled(
            pill_r,
            10.0,
            crate::motion::fade(crate::motion::mix(pal.tab_active, pal.selection, 0.55), active_t),
        );
        p.rect_stroke(
            pill_r,
            10.0,
            egui::Stroke::new(
                1.0,
                crate::motion::fade(crate::motion::mix(pal.border_strong, pal.accent_secondary, 0.65), active_t),
            ),
            egui::StrokeKind::Inside,
        );
    }
    if enabled && hover_t > 0.01 {
        p.rect_filled(pill_r, 10.0, crate::motion::fade(pal.hover, hover_t));
    }
    // Press bloom, so a tap is visible even on a theme where `hover` is subtle.
    if press_t > 0.01 {
        p.rect_filled(pill_r, 10.0, crate::motion::fade(pal.accent_hero, 0.16 * press_t));
    }
    let col = if !enabled {
        pal.text_dim
    } else {
        pal.text
    };
    let icon_color = ribbon_icon_color(icon, &pal);
    let icon_color = if enabled { icon_color } else { icon_color.gamma_multiply(0.55) };
    let icon_r = Rect::from_center_size(r.center() - Vec2::new(0.0, 8.0), Vec2::splat(24.0));
    let icon_r = crate::motion::scale(crate::motion::lift(icon_r, hover_t, 2.0), squeeze);
    crate::plush::paint(&p, icon_r, icon, icon_color);
    let text_r = crate::motion::scale(
        Rect::from_center_size(egui::pos2(r.center().x, r.max.y - 7.0), Vec2::new(w, 14.0)),
        squeeze,
    );
    p.text(text_r.center(), egui::Align2::CENTER_CENTER, label, font, col);
    resp
}

/// Palette audited against ../checks/ui/studio/ribbon-{Home,Model,Avatar,UI,Script,Plugins}.png.
/// Neutral tools follow the active theme's foreground text; disabled icons retain their hue at reduced brightness.
fn ribbon_icon_color(icon: &str, pal: &theme::ThemePalette) -> Color32 {
    let rgb = match icon {
        "cube" | "circle-dot" | "link" | "link-plus" | "sparkles" => {
            if pal.is_light { [124, 58, 237] } else { [183, 135, 242] }
        }
        "mountain" | "arrows-maximize" => {
            if pal.is_light { [13, 148, 136] } else { [89, 210, 190] }
        }
        "user-plus" | "user-cog" | "accessible" | "hanger" | "shirt" | "checklist" |
        "movie" | "chart-line" => {
            if pal.is_light { [217, 119, 6] } else { [255, 160, 35] }
        }
        "app-window" | "square" | "typography" | "click" | "hand-click" | "forms" | "border-corner-rounded" |
        "layout-list" | "aspect-ratio" | "layout-grid" => {
            if pal.is_light { [219, 39, 119] } else { [229, 126, 174] }
        }
        "file-code" | "indent-increase" | "search" | "list-numbers" | "terminal-2" |
        "terminal" | "point" | "stack-2" | "chart-bar" | "activity" => {
            if pal.is_light { [101, 163, 13] } else { [190, 218, 86] }
        }
        _ => return pal.text,
    };
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}

/// A top-row icon button (Play, Pause, Stop, Notifications…).
fn top_icon(ui: &mut egui::Ui, icon: &str, color: Color32, enabled: bool) -> egui::Response {
    let pal = theme::current();
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (r, resp) = ui.allocate_exact_size(Vec2::new(crate::top_cluster::ICON_W, 30.0), sense);
    let p = ui.painter().clone();
    if enabled {
        // Header buttons carry three layers of feedback so a tap is unmistakable
        // on a phone: a wash that fades in, a plate that lifts under the glyph,
        // and a press that squeezes the glyph and flashes the accent.
        let h = crate::motion::hover(ui.ctx(), resp.id.with("mv_h"), resp.hovered());
        let down = resp.is_pointer_button_down_on();
        let a = crate::motion::press(ui.ctx(), resp.id.with("mv_p"), down);
        if h > 0.0 {
            let plate = crate::motion::lift(r, h, 1.5);
            p.rect_filled(plate, 8.0, crate::motion::fade(pal.hover, h));
            if h > 0.35 {
                p.rect_stroke(
                    plate,
                    8.0,
                    egui::Stroke::new(1.0, crate::motion::fade(pal.border_strong, (h - 0.35) / 0.65)),
                    egui::StrokeKind::Inside,
                );
            }
        }
        // Pressed: an accent tint blooms behind the glyph and fades back out.
        if a > 0.0 {
            p.rect_filled(r, 8.0, crate::motion::fade(pal.accent_soft, a));
        }
        let col = crate::motion::mix(color, pal.accent_hero, a * 0.85);
        let icon_r = crate::motion::scale(r.shrink2(Vec2::new(6.0, 4.0)), crate::motion::press_scale(a));
        crate::plush::paint(&p, icon_r, icon, col);
    } else {
        crate::plush::paint(&p, r.shrink2(Vec2::new(6.0, 4.0)), icon, color.gamma_multiply(0.35));
    }
    resp
}

/// One icon-only cluster button, with its status dot and count badge. The
/// tooltip carries the words the button no longer does, so nothing is lost by
/// dropping the labels — and the width stops depending on the language.
fn cluster_icon(ui: &mut egui::Ui, item: &crate::top_cluster::Item) -> egui::Response {
    if item.action == crate::top_cluster::TopAction::Ruppy {
        return ruppy_button(ui, &item.tip, item.enabled);
    }
    cluster_glyph(ui, item.action.icon(), &item.tip, item.dot, item.badge, item.enabled)
}

/// The Ruppy AI button — the one special action in the cluster. Same 28×24
/// chrome as its siblings plus a quiet resting wash and a thin accent ring
/// (siblings rest transparent), and the bubble art rides a hair larger, so it
/// reads as "this one opens Ruppy" without stealing the eye. Pressing opens
/// the Ruppy card.
fn ruppy_button(ui: &mut egui::Ui, tip: &str, enabled: bool) -> egui::Response {
    /// `c` with its alpha scaled by `t` (explicit, unlike `motion::fade`).
    fn with_alpha(c: Color32, t: f32) -> Color32 {
        let a = (c.a() as f32 * t.clamp(0.0, 1.0)).round() as u8;
        Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
    }

    let pal = theme::current();
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (r, resp) = ui.allocate_exact_size(Vec2::new(crate::top_cluster::ICON_W, 30.0), sense);
    let p = ui.painter().clone();
    if enabled {
        let h = crate::motion::hover(ui.ctx(), resp.id.with("ruppy_h"), resp.hovered());
        let down = resp.is_pointer_button_down_on();
        let a = crate::motion::press(ui.ctx(), resp.id.with("ruppy_p"), down);
        // Resting: a whisper of periwinkle and a thin accent ring.
        p.rect_filled(r.shrink(0.5), 8.0, with_alpha(pal.accent_hero, 0.10 + 0.14 * h));
        p.rect_stroke(
            r.shrink(0.5),
            6.0,
            egui::Stroke::new(1.2, with_alpha(pal.accent_hero, 0.42 + 0.48 * h)),
            egui::StrokeKind::Inside,
        );
        if h > 0.0 {
            let plate = crate::motion::lift(r, h, 1.5);
            p.rect_filled(plate, 8.0, crate::motion::fade(pal.hover, h * 0.7));
            p.rect_stroke(
                plate,
                6.0,
                egui::Stroke::new(1.0, crate::motion::fade(pal.border_strong, (h - 0.35).max(0.0) / 0.65)),
                egui::StrokeKind::Inside,
            );
        }
        if a > 0.0 {
            p.rect_filled(r, 8.0, crate::motion::fade(pal.accent_soft, a));
        }
        let icon_r = crate::motion::scale(r.shrink2(Vec2::new(3.0, 1.5)), crate::motion::press_scale(a));
        crate::ruppy::paint(&p, icon_r);
    } else {
        p.rect_stroke(r.shrink(0.5), 6.0, egui::Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
        crate::ruppy::paint(&p, r.shrink2(Vec2::new(3.0, 1.5)));
        p.rect_filled(r, 8.0, crate::motion::fade(pal.bar, 0.55));
    }
    resp.on_hover_text(tip.to_string())
}

/// The overflow button: the same footprint as an action, so folding one action
/// into the menu never makes the row wider than it was.
fn cluster_more_icon(ui: &mut egui::Ui, badge: usize, tip: &str) -> egui::Response {
    cluster_glyph(ui, "dots-vertical", tip, None, badge, true)
}

fn cluster_glyph(
    ui: &mut egui::Ui,
    icon: &str,
    tip: &str,
    dot: Option<Color32>,
    badge: usize,
    enabled: bool,
) -> egui::Response {
    let pal = theme::current();
    let resp = top_icon(ui, icon, pal.text, enabled);
    let r = resp.rect;
    if let Some(col) = dot {
        let c = egui::pos2(r.max.x - 5.0, r.max.y - 4.0);
        // A ring of the bar colour keeps the dot legible over the glyph.
        ui.painter().circle_filled(c, 3.6, pal.bar);
        ui.painter().circle_filled(c, 2.4, col);
    }
    if badge > 0 {
        let label = if badge > 99 { "99+".to_string() } else { badge.to_string() };
        let font = egui::FontId::proportional(9.0);
        let tw = ui.painter().layout_no_wrap(label.clone(), font.clone(), pal.text_on_accent).size().x;
        let bw = (tw + 6.0).max(12.0);
        let br = Rect::from_min_size(egui::pos2(r.max.x - bw, r.min.y - 1.0), Vec2::new(bw, 11.0));
        ui.painter().rect_filled(br, egui::CornerRadius::same(6), pal.accent_hero);
        ui.painter().text(br.center(), egui::Align2::CENTER_CENTER, label, font, pal.text_on_accent);
    }
    resp.on_hover_text(tip.to_string())
}

/// A row of the overflow menu: icon, the label the bar dropped, and the count.
fn cluster_menu_row(ui: &mut egui::Ui, item: &crate::top_cluster::Item) -> egui::Response {
    let pal = theme::current();
    let label = rustudio_core::i18n::t(item.action.label());
    let text = if item.badge > 0 { format!("{label} ({})", item.badge) } else { label.into_owned() };
    let font = egui::FontId::proportional(13.0);
    let tw = ui.painter().layout_no_wrap(text.clone(), font.clone(), pal.text).size().x;
    let w = (tw + 52.0).max(196.0);
    let sense = if item.enabled { Sense::click() } else { Sense::hover() };
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), sense);
    let hov = crate::motion::hover(ui.ctx(), resp.id.with("hov"), item.enabled && resp.hovered());
    if hov > 0.001 {
        ui.painter().rect_filled(r, egui::CornerRadius::same(7), crate::motion::fade(pal.hover, hov));
    }
    let ir = Rect::from_center_size(egui::pos2(r.min.x + 18.0, r.center().y), Vec2::splat(16.0));
    crate::plush::paint(
        ui.painter(),
        ir,
        item.action.icon(),
        if item.enabled { pal.text_muted } else { pal.text_dim },
    );
    if let Some(col) = item.dot {
        ui.painter().circle_filled(egui::pos2(r.min.x + 28.0, r.center().y - 6.0), 3.0, col);
    }
    ui.painter().text(
        egui::pos2(r.min.x + 36.0, r.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        font,
        if item.enabled { pal.text } else { pal.text_dim },
    );
    resp.on_hover_text(item.tip.clone())
}

#[derive(Clone, Copy, Debug)]
struct StudioHeaderLayout {
    brand: Rect,
    document: Option<Rect>,
    bell_hit: Rect,
    bell_draw: Rect,
    avatar_hit: Rect,
    avatar_draw: Rect,
}

/// Pure responsive geometry for the Studio header, shared by painting and
/// tests. Every interactive lane is disjoint; the document simply elides more
/// as width shrinks and disappears only below a usable 72 pt capsule.
fn studio_header_layout(row: Rect, compact: bool) -> StudioHeaderLayout {
    let brand_w = if compact { 52.0 } else { 142.0 };
    let brand = Rect::from_center_size(
        egui::pos2(row.min.x + brand_w * 0.5, row.center().y),
        Vec2::new(brand_w, if compact { 36.0 } else { 40.0 }),
    );
    let hit_side = row.height().clamp(36.0, 44.0);
    let avatar_hit = Rect::from_center_size(
        egui::pos2(row.max.x - 22.0, row.center().y),
        Vec2::new(44.0, hit_side),
    );
    let avatar_draw = Rect::from_center_size(avatar_hit.center(), Vec2::splat(crate::top_cluster::AVATAR_W - 2.0));
    let bell_side = (hit_side - 2.0).max(36.0);
    let bell_hit = Rect::from_center_size(
        egui::pos2(avatar_hit.min.x - 6.0 - bell_side * 0.5, row.center().y),
        Vec2::splat(bell_side),
    );
    let bell_draw = Rect::from_center_size(bell_hit.center(), Vec2::splat(if compact { 34.0 } else { 38.0 }));
    let lane_min = brand.max.x + 12.0;
    let lane_max = bell_hit.min.x - 8.0;
    let lane_w = (lane_max - lane_min).max(0.0);
    let document = (lane_w >= 72.0).then(|| {
        Rect::from_center_size(
            egui::pos2((lane_min + lane_max) * 0.5, row.center().y),
            Vec2::new(lane_w.min(460.0), if compact { 34.0 } else { 38.0 }),
        )
    });
    StudioHeaderLayout { brand, document, bell_hit, bell_draw, avatar_hit, avatar_draw }
}

fn section_icon(tab: RibbonTab) -> &'static str {
    match tab {
        RibbonTab::Home => "smart-home",
        RibbonTab::Model => "cube",
        RibbonTab::Avatar => "user",
        RibbonTab::Ui => "layout-grid",
        RibbonTab::Script => "file-code",
        RibbonTab::Plugins => "puzzle",
    }
}

#[derive(Clone, Copy, Debug)]
struct StudioTopRowLayout {
    left: Rect,
    right: Rect,
    cluster: crate::top_cluster::Fit,
    compact: bool,
    tiny: bool,
    show_run_type: bool,
}

/// Pure split between scrollable command bubbles and the bounded connection
/// group. Keeping this separate from painting makes every phone/landscape
/// width host-testable without constructing an `Editor` or a GPU.
fn studio_top_row_layout(full: Rect, cluster_len: usize) -> StudioTopRowLayout {
    let compact = full.width() < 760.0;
    let tiny = full.width() < 480.0;
    let reserve_left = if tiny {
        (full.width() * 0.64).clamp(202.0, 290.0)
    } else if compact {
        430.0
    } else {
        610.0
    };
    let budget = (full.width() - reserve_left - crate::top_cluster::EDGE - 8.0).max(crate::top_cluster::ICON_W);
    let cluster = crate::top_cluster::fit(budget, cluster_len);
    let right_w = cluster.width + 8.0;
    let split_x = (full.max.x - right_w - crate::top_cluster::EDGE).max(full.min.x);
    StudioTopRowLayout {
        left: Rect::from_min_max(full.min, egui::pos2(split_x, full.max.y)),
        right: Rect::from_min_max(egui::pos2((split_x + crate::top_cluster::EDGE).min(full.max.x), full.min.y), full.max),
        cluster,
        compact,
        tiny,
        show_run_type: full.width() >= 340.0,
    }
}

fn section_card_width(viewport_width: f32) -> f32 {
    ((viewport_width - 56.0) / 3.0).clamp(48.0, 90.0)
}

/// Rounded container shared by transport, quick edit and connection actions.
fn command_bubble(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let pal = theme::current();
    egui::Frame::new()
        .fill(crate::motion::mix(pal.chrome, pal.pill_bg, 0.55))
        .stroke(egui::Stroke::new(1.0, pal.border_subtle))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::symmetric(3, 3))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(2.0, 0.0);
            add(ui);
        });
}

fn section_card(ui: &mut egui::Ui, tab: RibbonTab, active: bool, enter: f32, width: f32) -> egui::Response {
    let pal = theme::current();
    let (r, resp) = ui.allocate_exact_size(Vec2::new(width, 54.0), Sense::click());
    let h = crate::motion::hover(ui.ctx(), resp.id.with("hover"), resp.hovered());
    let a = crate::motion::press(ui.ctx(), resp.id.with("press"), resp.is_pointer_button_down_on());
    let on = crate::motion::flip(ui.ctx(), resp.id.with("active"), active, crate::motion::CARD);
    let squeeze = crate::motion::press_scale(a * 0.65) * (0.96 + 0.04 * enter);
    let draw = crate::motion::scale(crate::motion::lift(crate::motion::rise(r, enter, 5.0), h, 1.5), squeeze);
    let mut p = ui.painter().clone();
    if enter < 1.0 {
        p.set_opacity(enter);
    }
    let fill = crate::motion::mix(crate::motion::mix(pal.pill_bg, pal.selection, on), pal.pill_hover, h * (1.0 - on * 0.5));
    p.rect_filled(draw, egui::CornerRadius::same(12), fill);
    p.rect_stroke(
        draw,
        egui::CornerRadius::same(12),
        egui::Stroke::new(1.0, crate::motion::mix(pal.border_subtle, pal.accent_secondary, (on * 0.85 + h * 0.25).clamp(0.0, 1.0))),
        egui::StrokeKind::Inside,
    );
    let icon_col = crate::motion::mix(ribbon_icon_color(section_icon(tab), &pal), pal.accent_hover, on * 0.65);
    crate::plush::paint(
        &p,
        Rect::from_center_size(draw.center() - Vec2::new(0.0, 8.0), Vec2::splat(20.0)),
        section_icon(tab),
        icon_col,
    );
    p.text(
        draw.center() + Vec2::new(0.0, 15.0),
        egui::Align2::CENTER_CENTER,
        rustudio_core::i18n::t(tab.label()),
        crate::display::semibold(11.5),
        crate::motion::mix(pal.text_muted, pal.text, on.max(h)),
    );
    resp
}

fn tool_key(t: Tool) -> &'static str {
    match t {
        Tool::None => "tool.none",
        Tool::Transform => "tool.transform",
        Tool::Select => "tool.select",
        Tool::Move => "tool.move",
        Tool::Scale => "tool.scale",
        Tool::Rotate => "tool.rotate",
    }
}

impl Editor {
    /// RForge's document header: brand + compact app menu on the left, the
    /// active place in a capsule (never a search field), notifications and the
    /// account on the right. Absolute lanes keep every target disjoint at any
    /// interface scale; only the middle text elides.
    pub fn studio_header(&mut self, ui: &mut egui::Ui) {
        let pal = theme::current();
        let full = ui.max_rect();
        let compact = full.width() < 620.0 || ui.ctx().viewport_rect().height() < 500.0;
        let row_h = if compact { 40.0 } else { 46.0 };
        let (row, _) = ui.allocate_exact_size(Vec2::new(full.width(), row_h), Sense::hover());
        let p = ui.painter().clone();

        self.ui_rects.insert("studio.header", row);
        let lanes = studio_header_layout(row, compact);
        let brand_r = lanes.brand;
        let popup_id = Id::new("studio_app_menu_popup");
        let brand_open = egui::Popup::is_id_open(ui.ctx(), popup_id);
        let brand = ui.interact(brand_r, Id::new("studio_app_menu_button"), Sense::click());
        let bh = crate::motion::hover(ui.ctx(), brand.id.with("hover"), brand.hovered());
        let bp = crate::motion::press(ui.ctx(), brand.id.with("press"), brand.is_pointer_button_down_on());
        let bo = crate::motion::flip(ui.ctx(), brand.id.with("open"), brand_open, crate::motion::HOVER);
        let brand_draw = crate::motion::scale(crate::motion::lift(brand_r, bh, 1.0), crate::motion::press_scale(bp * 0.55));
        p.rect_filled(
            brand_draw,
            egui::CornerRadius::same(13),
            crate::motion::mix(crate::motion::mix(pal.pill_bg, pal.pill_hover, bh), pal.tab_active, bo * 0.55),
        );
        p.rect_stroke(
            brand_draw,
            egui::CornerRadius::same(13),
            egui::Stroke::new(1.0, crate::motion::mix(pal.border_subtle, pal.accent_secondary, bo * 0.75 + bh * 0.20)),
            egui::StrokeKind::Inside,
        );
        let logo_side = if compact { 26.0 } else { 29.0 };
        let logo_x = if compact { brand_draw.min.x + 7.0 } else { brand_draw.min.x + 9.0 };
        let logo_r = Rect::from_center_size(
            egui::pos2(logo_x + logo_side * 0.5, brand_draw.center().y),
            Vec2::splat(logo_side),
        );
        crate::icons::paint_logo_tinted(&p, logo_r, crate::motion::mix(pal.accent, pal.accent_hover, bh));
        if !compact {
            p.text(
                egui::pos2(logo_r.max.x + 9.0, brand_draw.center().y + 0.5),
                egui::Align2::LEFT_CENTER,
                "RForge",
                crate::display::extrabold(16.0),
                pal.text,
            );
        }
        let chev_center = if compact {
            egui::pos2(brand_draw.max.x - 7.0, brand_draw.max.y - 8.0)
        } else {
            egui::pos2(brand_draw.max.x - 14.0, brand_draw.center().y)
        };
        let chev_h = 5.0 * (1.0 - 2.0 * bo).abs().max(0.12);
        let chev_r = Rect::from_center_size(chev_center, Vec2::new(if compact { 9.0 } else { 12.0 }, chev_h * 2.0));
        crate::plush::paint(&p, chev_r, if bo > 0.5 { "chevron-up" } else { "chevron-down" }, pal.text_muted);
        self.ui_rects.insert("studio.app_menu", brand_r);
        let brand = brand.on_hover_text(rustudio_core::i18n::t("RForge menu — File, Edit, View, Settings and more"));
        self.studio_app_menu(&brand);

        // Account and activity occupy a fixed right lane. The bell remains
        // honest about its unfinished Studio action instead of faking a feed.
        let avatar_hit = lanes.avatar_hit;
        let avatar_draw = lanes.avatar_draw;
        let avatar = ui.interact(avatar_hit, Id::new("studio_header_account"), Sense::click());
        let ah = crate::motion::hover(ui.ctx(), avatar.id.with("hover"), avatar.hovered());
        if ah > 0.01 {
            p.circle_stroke(avatar_draw.center(), avatar_draw.width() * 0.5 + 3.0, egui::Stroke::new(1.2, crate::motion::fade(pal.accent, ah)));
        }
        self.paint_account_avatar(ui, avatar_draw);
        self.ui_rects.insert("account", avatar_hit);
        let avatar = avatar.on_hover_text(self.game.account.status_short());
        if avatar.clicked() {
            self.toggle_account_popover();
            self.game.account.adding = false;
        }

        let bell_hit = lanes.bell_hit;
        let bell_draw = lanes.bell_draw;
        let bell = ui.interact(bell_hit, Id::new("studio_header_notifications"), Sense::hover());
        let nh = crate::motion::hover(ui.ctx(), bell.id.with("hover"), bell.hovered());
        p.rect_filled(bell_draw, egui::CornerRadius::same(12), crate::motion::mix(pal.pill_bg, pal.pill_hover, nh));
        p.rect_stroke(
            bell_draw,
            egui::CornerRadius::same(12),
            egui::Stroke::new(1.0, crate::motion::mix(pal.border_subtle, pal.border_strong, nh)),
            egui::StrokeKind::Inside,
        );
        crate::plush::paint(&p, bell_draw.shrink(if compact { 9.0 } else { 10.0 }), "bell", pal.text_muted);
        self.ui_rects.insert("top.notifications", bell_hit);
        let _ = bell.on_hover_text(format!("{}: {}", rustudio_core::i18n::t("Notifications"), rustudio_core::i18n::t("not in RForge yet")));

        if let Some(doc_r) = lanes.document {
            let doc_w = doc_r.width();
            let doc = ui.interact(doc_r, Id::new("studio_document_capsule"), Sense::hover());
            let dh = crate::motion::hover(ui.ctx(), doc.id.with("hover"), doc.hovered());
            p.rect_filled(doc_r, egui::CornerRadius::same(255), crate::motion::mix(pal.pill_bg, pal.pill_hover, dh * 0.55));
            p.rect_stroke(
                doc_r,
                egui::CornerRadius::same(255),
                egui::Stroke::new(1.0, crate::motion::mix(pal.border_subtle, pal.border_strong, dh * 0.65)),
                egui::StrokeKind::Inside,
            );
            let (title, hover) = self.centered_title();
            let font = crate::display::semibold(13.0);
            let measure = |s: &str| p.layout_no_wrap(s.to_string(), font.clone(), pal.text).size().x;
            let text = crate::app::elide_middle(&title, (doc_w - 50.0).max(28.0), &measure);
            let icon_r = Rect::from_center_size(egui::pos2(doc_r.min.x + 20.0, doc_r.center().y), Vec2::splat(15.0));
            crate::plush::paint(&p, icon_r, "cube", pal.accent);
            p.text(
                egui::pos2(doc_r.center().x + 6.0, doc_r.center().y + 0.5),
                egui::Align2::CENTER_CENTER,
                text,
                font,
                pal.text,
            );
            // `centered_title` already carries Studio's unsaved `•`; do not
            // paint a second dot at the capsule's edge.
            self.ui_rects.insert("studio.document", doc_r);
            let _ = if let Some(hover) = hover {
                doc.on_hover_text(hover)
            } else {
                doc.on_hover_text(title)
            };
        }
    }

    /// The permanent ribbon tab strip is replaced by one adaptive section
    /// capsule. Its 3x2 card switcher works equally with mouse and touch.
    fn ribbon_section_switcher(&mut self, ui: &mut egui::Ui, compact: bool) {
        let pal = theme::current();
        let popup_id = Id::new("studio_ribbon_sections_popup");
        let open = egui::Popup::is_id_open(ui.ctx(), popup_id);
        let w = if compact { 96.0 } else { 120.0 };
        let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 32.0), Sense::click());
        let h = crate::motion::hover(ui.ctx(), resp.id.with("hover"), resp.hovered());
        let a = crate::motion::press(ui.ctx(), resp.id.with("press"), resp.is_pointer_button_down_on());
        let flip = crate::motion::flip(ui.ctx(), resp.id.with("open"), open, crate::motion::HOVER);
        let draw = crate::motion::scale(crate::motion::lift(r, h, 1.0), crate::motion::press_scale(a * 0.6));
        let p = ui.painter().clone();
        p.rect_filled(draw, egui::CornerRadius::same(11), crate::motion::mix(pal.tab_active, pal.card_hover, h * 0.7 + flip * 0.3));
        p.rect_stroke(
            draw,
            egui::CornerRadius::same(11),
            egui::Stroke::new(1.0, crate::motion::mix(pal.accent_secondary, pal.accent, 0.35 + 0.45 * flip)),
            egui::StrokeKind::Inside,
        );
        crate::plush::paint(&p, Rect::from_center_size(egui::pos2(draw.min.x + 16.0, draw.center().y), Vec2::splat(16.0)), section_icon(self.ui.tab), pal.accent_hover);
        p.text(
            egui::pos2(draw.min.x + 29.0, draw.center().y + 0.5),
            egui::Align2::LEFT_CENTER,
            rustudio_core::i18n::t(self.ui.tab.label()),
            crate::display::semibold(12.5),
            pal.text,
        );
        let ch = 5.0 * (1.0 - 2.0 * flip).abs().max(0.12);
        crate::plush::paint(
            &p,
            Rect::from_center_size(egui::pos2(draw.max.x - 13.0, draw.center().y), Vec2::new(11.0, ch * 2.0)),
            if flip > 0.5 { "chevron-up" } else { "chevron-down" },
            pal.text_muted,
        );
        self.ui_rects.insert("ribbon.sections", r);
        let resp = resp.on_hover_text(rustudio_core::i18n::t("Switch Studio tools"));

        let entered_at = Id::new("studio_ribbon_sections_entered_at");
        let mut picked = None;
        let frame = egui::Frame::new()
            .fill(pal.popup_bg)
            .stroke(egui::Stroke::new(1.0, pal.border_strong))
            .corner_radius(egui::CornerRadius::same(16))
            .inner_margin(egui::Margin::same(10))
            .shadow(egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: pal.overlay_scrim.gamma_multiply(0.55) });
        // 12 pt outer air, 10 pt frame margins and two 6 pt gaps. The popup
        // therefore fits even a 220–330 pt portrait viewport instead of
        // forcing a desktop-sized 302 pt sheet off the right edge.
        let card_w = section_card_width(ui.ctx().content_rect().width());
        let grid_w = card_w * 3.0 + 12.0;
        let popup = egui::Popup::menu(&resp)
            .id(popup_id)
            .frame(frame)
            .gap(7.0)
            .show(|ui| {
                let now = std::time::Instant::now();
                let at = ui.ctx().data_mut(|d| {
                    if let Some(at) = d.get_temp::<std::time::Instant>(entered_at) {
                        at
                    } else {
                        d.insert_temp(entered_at, now);
                        now
                    }
                });
                egui::Grid::new("studio_ribbon_sections_grid")
                    .num_columns(3)
                    .spacing(Vec2::splat(6.0))
                    .show(ui, |ui| {
                        for (i, tab) in RibbonTab::ALL.into_iter().enumerate() {
                            let t = crate::motion::progress((at.elapsed().as_secs_f32() - i as f32 * 0.018).max(0.0), crate::motion::CARD);
                            if t < 1.0 {
                                crate::motion::mark_ui_anim(ui.ctx());
                                ui.ctx().request_repaint();
                            }
                            let card = section_card(ui, tab, self.ui.tab == tab, t, card_w);
                            self.ui_rects.insert(tab_rect_key(tab), card.rect);
                            if card.clicked() {
                                picked = Some(tab);
                                ui.close();
                            }
                            if i % 3 == 2 {
                                ui.end_row();
                            }
                        }
                    });
                ui.add_space(4.0);
                let custom = ui.add_enabled(false, egui::Button::new(format!("+  {}", rustudio_core::i18n::t("Custom tabs"))).min_size(Vec2::new(grid_w, 28.0)));
                custom.on_disabled_hover_text(rustudio_core::i18n::t("not in RForge yet"));
            });
        if let Some(popup) = popup {
            self.ui_rects.insert("studio.sections.popup", popup.response.rect);
        }
        if !open && !resp.clicked() {
            ui.ctx().data_mut(|d| d.remove::<std::time::Instant>(entered_at));
        }
        if let Some(tab) = picked {
            self.ui.tab = tab;
        }
    }

    /// Run type, transport, section switcher and quick edit on the left;
    /// connection/share actions in their own bounded bubble on the right.
    pub fn studio_top_row(&mut self, ui: &mut egui::Ui) {
        let pal = theme::current();
        let mode = self.game.play.as_ref().map(|p| p.mode);
        let available = ui.max_rect();
        let (full, _) = ui.allocate_exact_size(Vec2::new(available.width(), 38.0), Sense::hover());
        let mut chosen: Option<crate::top_cluster::TopAction> = None;
        let cluster: Vec<_> = self
            .top_cluster_items()
            .into_iter()
            .filter(|i| i.action != crate::top_cluster::TopAction::Notifications)
            .collect();
        let layout = studio_top_row_layout(full, cluster.len());
        let StudioTopRowLayout { left: left_rect, right: right_rect, cluster: plan, compact, tiny, show_run_type } = layout;

        let mut left = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(left_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        left.set_clip_rect(left_rect.intersect(ui.clip_rect()));
        left.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
        left.spacing_mut().button_padding = Vec2::new(9.0, 5.0);
        egui::ScrollArea::horizontal()
            .id_salt("studio_command_bubbles_scroll")
            .auto_shrink([false, true])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(&mut left, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                    if show_run_type {
                        let mut picked = None;
                        let resp = egui::ComboBox::from_id_salt("run_type")
                            .width(if tiny { 58.0 } else { 80.0 })
                            .selected_text(if tiny {
                                match self.ui.run_type {
                                    RunType::TestHere => rustudio_core::i18n::t("Here"),
                                    RunType::ServerClients => rustudio_core::i18n::t("Server"),
                                    other => rustudio_core::i18n::t(other.label()),
                                }
                            } else {
                                rustudio_core::i18n::t(self.ui.run_type.label())
                            })
                            .show_ui(ui, |ui| {
                                for t in RunType::ALL {
                                    let b = egui::Button::selectable(self.ui.run_type == t, rustudio_core::i18n::t(t.label()));
                                    let r = ui.add_enabled(t.available(), b);
                                    self.ui_rects.insert(run_type_key(t), r.rect);
                                    if r.clicked() {
                                        picked = Some(t);
                                    }
                                }
                            })
                            .response;
                        self.ui_rects.insert("test.type", resp.rect);
                        if let Some(t) = picked {
                            self.ui.run_type = t;
                        }
                    }

                    command_bubble(ui, |ui| {
                        let key = match self.ui.run_type {
                            RunType::Test => " (F5)",
                            RunType::Run => " (F8)",
                            _ => "",
                        };
                        let tip = format!("{}{key}", rustudio_core::i18n::t(self.ui.run_type.label()));
                        let resp = top_icon(ui, "player-play-filled", pal.accent_hover, mode.is_none()).on_hover_text(tip);
                        self.ui_rects.insert("test.play", resp.rect);
                        if mode.is_none() && resp.clicked() {
                            self.start_run(self.ui.run_type);
                        }
                        if !tiny {
                            let resp = top_icon(ui, "player-pause-filled", pal.text, false).on_hover_text(format!(
                                "{}: {}",
                                rustudio_core::i18n::t("Pause"),
                                rustudio_core::i18n::t("not in RForge yet")
                            ));
                            self.ui_rects.insert("test.pause", resp.rect);
                        }
                        let resp = top_icon(ui, "player-stop-filled", pal.danger, mode.is_some())
                            .on_hover_text(rustudio_core::i18n::t("Stop (Shift+F5)"));
                        self.ui_rects.insert("test.stop", resp.rect);
                        if mode.is_some() && resp.clicked() {
                            self.stop_play();
                        }
                    });

                    self.ribbon_section_switcher(ui, compact);
                    self.quick_edit_commands(ui, compact);
                });
            });

        let mut right = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(right_rect)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        right.set_clip_rect(right_rect.intersect(ui.clip_rect()));
        command_bubble(&mut right, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(crate::top_cluster::GAP, 0.0);
            let first = plan.start(cluster.len());
            for item in cluster[first..].iter().rev() {
                let resp = cluster_icon(ui, item);
                self.register_cluster_rect(item.action, resp.rect);
                if resp.clicked() && item.enabled {
                    chosen = Some(item.action);
                }
            }
            if plan.overflow {
                let hidden = &cluster[..first];
                let badge = hidden.iter().map(|i| i.badge).sum::<usize>();
                let more = cluster_more_icon(ui, badge, &rustudio_core::i18n::t("More actions"));
                for item in hidden {
                    self.register_cluster_rect(item.action, more.rect);
                }
                let mut pick = None;
                egui::Popup::menu(&more)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
                    .show(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(4.0, 2.0);
                        for item in hidden {
                            if cluster_menu_row(ui, item).clicked() && item.enabled {
                                pick = Some(item.action);
                                ui.close();
                            }
                        }
                    });
                if pick.is_some() {
                    chosen = pick;
                }
            }
        });
        if let Some(action) = chosen {
            self.run_top_action(action, ui.ctx());
        }
    }

    fn quick_edit_commands(&mut self, ui: &mut egui::Ui, compact: bool) {
        let pal = theme::current();
        let has_sel = !self.game.doc.selection.is_empty();
        let edit = self.game.play.is_none();
        let can_undo = edit && self.game.doc.can_undo().is_some();
        let can_redo = edit && self.game.doc.can_redo().is_some();
        let can_edit_sel = edit && has_sel;
        let mut do_undo = false;
        let mut do_redo = false;
        let mut do_dup = false;
        let mut do_del = false;
        let mut do_focus = false;
        command_bubble(ui, |ui| {
            if top_icon(ui, "arrow-back-up", pal.text, can_undo)
                .on_hover_text(rustudio_core::i18n::t("Undo (Ctrl+Z)"))
                .clicked()
                && can_undo
            {
                do_undo = true;
            }
            if top_icon(ui, "arrow-forward-up", pal.text, can_redo)
                .on_hover_text(rustudio_core::i18n::t("Redo (Ctrl+Y)"))
                .clicked()
                && can_redo
            {
                do_redo = true;
            }
            if compact {
                let more = top_icon(ui, "dots", pal.text, true).on_hover_text(rustudio_core::i18n::t("Selection actions"));
                egui::Popup::menu(&more)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
                    .show(|ui| {
                        for (icon, label, enabled, action) in [
                            ("copy", "Duplicate (Ctrl+D)", can_edit_sel, 0),
                            ("trash", "Delete (Del)", can_edit_sel, 1),
                            ("focus-2", "Teleport Camera to Selection (F)", has_sel, 2),
                        ] {
                            let button = egui::Button::new(crate::app::tab_title_with_icon(icon, &rustudio_core::i18n::t(label), None))
                                .min_size(Vec2::new((ui.ctx().content_rect().width() - 36.0).clamp(150.0, 236.0), 34.0));
                            if ui.add_enabled(enabled, button).clicked() {
                                match action {
                                    0 => do_dup = true,
                                    1 => do_del = true,
                                    _ => do_focus = true,
                                }
                                ui.close();
                            }
                        }
                    });
            } else {
                do_dup |= top_icon(ui, "copy", pal.text, can_edit_sel)
                    .on_hover_text(rustudio_core::i18n::t("Duplicate (Ctrl+D)"))
                    .clicked()
                    && can_edit_sel;
                do_del |= top_icon(ui, "trash", pal.danger, can_edit_sel)
                    .on_hover_text(rustudio_core::i18n::t("Delete (Del)"))
                    .clicked()
                    && can_edit_sel;
                do_focus |= top_icon(ui, "focus-2", pal.accent, has_sel)
                    .on_hover_text(rustudio_core::i18n::t("Teleport Camera to Selection (F)"))
                    .clicked()
                    && has_sel;
            }
        });
        if do_undo {
            self.undo();
        }
        if do_redo {
            self.redo();
        }
        if do_dup {
            self.duplicate();
        }
        if do_del {
            self.delete();
        }
        if do_focus {
            self.focus_selection();
        }
    }

    /// This frame's cluster: tooltips, status dots and counts, in the order
    /// [`crate::top_cluster::ORDER`] declares (least important first).
    fn top_cluster_items(&self) -> Vec<crate::top_cluster::Item> {
        use crate::top_cluster::{Item, TopAction};
        let (fs_col, fs_text) = self.file_sync_status_text();
        let fs_waiting = self.file_sync.pending.as_ref().map(|p| p.lines.len()).unwrap_or(0);
        let tc = match (&self.game.doc.cloud, &self.cloud.status) {
            (Some(o), Some((u, s))) if *u == o.universe_id => self.describe_team_create_status(*u, s),
            _ => rustudio_core::i18n::t("Open a Team Create place to see its live collaborators").into_owned(),
        };
        let mut items = vec![Item {
            enabled: false,
            ..Item::new(
                TopAction::Notifications,
                format!("{}: {}", rustudio_core::i18n::t("Notifications"), rustudio_core::i18n::t("not in RForge yet")),
            )
        }];
        // Without a cloud place, "share link" runs the exact action of the
        // Collaborate button (open the live collaborators) — two buttons, one
        // job, which read as duplicated on the bar. The copy-link action only
        // exists once there is a link to copy.
        if self.game.doc.cloud.is_some() {
            items.push(Item::new(TopAction::ShareLink, rustudio_core::i18n::t("Copy Roblox Experience link")));
        }
        items.extend([
            Item::new(TopAction::SendToPc, rustudio_core::i18n::t("Send to PC (QR)")),
            Item::new(TopAction::ShareFile, rustudio_core::i18n::t("Share file…")),
            Item::new(TopAction::Collaborate, tc),
            // Ruppy is the special one: no status dot or count, the art carries it.
            Item::new(TopAction::Ruppy, rustudio_core::i18n::t("Ruppy AI")),
            Item {
                dot: Some(fs_col),
                badge: fs_waiting,
                ..Item::new(TopAction::FileSync, format!("File Sync: {fs_text}"))
            },
        ]);
        items
    }

    /// Where an action's button is this frame. File Sync anchors its popover to
    /// these, so a folded action registers the overflow button.
    fn register_cluster_rect(&mut self, action: crate::top_cluster::TopAction, r: Rect) {
        use crate::top_cluster::TopAction;
        let key = match action {
            TopAction::FileSync => "filesync.button",
            TopAction::Ruppy => "ruppy.button",
            TopAction::Collaborate => "top.collaborate",
            TopAction::ShareFile => "top.share_file",
            TopAction::SendToPc => "top.send_to_pc",
            TopAction::ShareLink => "top.share_link",
            TopAction::Notifications => "top.notifications",
        };
        self.ui_rects.insert(key, r);
    }

    /// What a cluster action does — the same thing whether it was on the bar or
    /// inside the overflow menu.
    fn run_top_action(&mut self, action: crate::top_cluster::TopAction, ctx: &egui::Context) {
        use crate::top_cluster::TopAction;
        match action {
            TopAction::Notifications => {}
            TopAction::ShareLink => {
                if let Some(cloud) = &self.game.doc.cloud {
                    let url = format!("https://www.roblox.com/games/{}", cloud.place_id);
                    ctx.copy_text(url.clone());
                    self.info(format!("{}: {url}", rustudio_core::i18n::t("Copied place link")));
                } else {
                    self.cloud.live_collaborators_open = true;
                }
            }
            TopAction::SendToPc => self.handoff.send_to_pc(&self.game.doc),
            TopAction::ShareFile => {
                self.handoff.share_file(&self.game.doc);
                // The system share sheet is the feedback; a Handoff modal
                // repeating it when the sheet closes read as unfinished.
                // Success becomes a toast, failures still get the modal.
                if let Some(notice) = self.handoff.take_notice() {
                    self.info(notice);
                }
            }
            TopAction::Collaborate => self.cloud.live_collaborators_open = true,
            TopAction::Ruppy => self.ruppy.open = !self.ruppy.open,
            TopAction::FileSync => self.file_sync.popover = !self.file_sync.popover,
        }
    }

    fn ribbon_tools(&mut self, ui: &mut egui::Ui, act: &mut Option<String>, groups: &mut ToolGroupFrame) {
        let roblox_draggers = self
            .builtin_tools
            .use_roblox(rustudio_core::rustudio_settings::BuiltinTool::Draggers);
        for (icon, label, a, tool) in [
            ("pointer", "Select", "tool_select", Tool::Select),
            ("arrows-move", "Move", "tool_move", Tool::Move),
            ("resize", "Scale", "tool_scale", Tool::Scale),
            ("rotate-clockwise-2", "Rotate", "tool_rotate", Tool::Rotate),
        ] {
            let on = if roblox_draggers {
                self.action_state(a).1 == Some(true)
            } else {
                self.tool == tool
            };
            let r = self.rb(ui, icon, label, a, on, act);
            self.ui_rects.insert(tool_key(tool), r);
            self.hud.toolbar_buttons += 1;
        }
        self.rb(ui, "transform", "Transform", "transform", self.tool == Tool::Transform, act);
        groups.divider(ui);
        self.movement_mode_button(ui);
        self.snap_widget(ui);
        groups.divider(ui);
    }

    /// The selected ribbon tab's buttons, grouped into soft tool capsules.
    /// Draws the ribbon and returns the height its content actually wants, in
    /// points, excluding the panel's own margins.
    ///
    /// Measured *inside* the scroll area, where the row is laid out at its natural
    /// height. Measuring the panel's content ui instead would report the height
    /// the panel was drawn at — the panel forces a minimum, and the scroll area
    /// shrinks to the space it is given — so the smoothed height in
    /// `src/layout_fx.rs` would chase its own output and never move.
    pub fn studio_ribbon(&mut self, ui: &mut egui::Ui) -> f32 {
        let ctx = ui.ctx().clone();
        let mut act: Option<String> = None;
        if self.ui.tab != RibbonTab::Plugins {
            self.plugins_tab_hidden();
        }
        let a = &mut act;
        let ribbon_row = egui::ScrollArea::horizontal()
            .id_salt(("studio_ribbon_scroll", self.ui.tab as u8))
            .auto_shrink([false, true])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(2.0, 0.0);
                    let mut groups = ToolGroupFrame::default();
                    groups.begin(ui);
                    match self.ui.tab {
                        RibbonTab::Home => {
                            self.ribbon_tools(ui, a, &mut groups);
                            self.part_button(ui, a);
                            let terrain_on = self.action_state("terrain_editor").1 == Some(true);
                            self.rb(ui, "mountain", "Terrain", "terrain_editor", terrain_on, a);
                            let char_on = self.action_state("character").1 == Some(true);
                            let r = self.rb(ui, "user-plus", "Character", "character", char_on, a);
                            self.ui_rects.insert("home.character", r);
                            self.rb(ui, "app-window", "GUI", "gui", false, a);
                            self.rb(ui, "file-code", "Script", "script", false, a);
                            self.import_button(ui, a);
                            groups.divider(ui);
                            self.material_quick_button(ui, a);
                            self.color_quick_button(ui);
                            self.rb(ui, "box-multiple", "Group", "group", false, a);
                            let lock = self.action_state("lock").1 == Some(true);
                            self.rb(ui, "lock", "Lock", "lock", lock, a);
                            let anchored = self.action_state("anchor").1 == Some(true);
                            let r = self.rb(ui, "anchor", "Anchor", "anchor", anchored, a);
                            self.ui_rects.insert("home.anchor", r);
                            groups.divider(ui);
                            let e = self.ui.panels_open.contains("Explorer");
                            self.rb(ui, "list-tree", "Explorer", "panel_explorer", e, a);
                            let p = self.ui.panels_open.contains("Properties");
                            self.rb(ui, "list-details", "Properties", "panel_properties", p, a);
                            let tb_on = self.action_state("toolbox").1 == Some(true);
                            self.rb(ui, "tools", "Toolbox", "toolbox", tb_on, a);
                            self.rb(ui, "folders", "Assets", "asset_manager", false, a);
                        }
                        RibbonTab::Model => {
                            self.ribbon_tools(ui, a, &mut groups);
                            let pivot_on = self.action_state("pivot").1 == Some(true);
                            self.rb(ui, "focus-centered", "Pivot", "pivot", pivot_on, a);
                            self.rb(ui, "restore", "Reset", "pivot_reset", false, a);
                            groups.divider(ui);
                            self.part_button(ui, a);
                            let fx = ["ParticleEmitter", "Beam", "Trail", "Fire", "Smoke", "Sparkles", "Highlight"];
                            self.class_menu_button(ui, "sparkles", "Effect", "effect", &fx, a);
                            groups.divider(ui);
                            self.attachment_button(ui, a);
                            self.constraint_button(ui, a);
                            let weld_on = self.action_state("weld").1 == Some(true);
                            self.rb(ui, "link-plus", "Weld", "weld", weld_on, a);
                            groups.divider(ui);
                            self.material_quick_button(ui, a);
                            self.color_quick_button(ui);
                            let tex = ["Texture", "Decal", "SurfaceAppearance"];
                            self.class_menu_button(ui, "photo", "Texture", "texture_tool", &tex, a);
                            self.rb(ui, "box-multiple", "Group", "group", false, a);
                            let lock = self.action_state("lock").1 == Some(true);
                            self.rb(ui, "lock", "Lock", "lock", lock, a);
                            let anchored = self.action_state("anchor").1 == Some(true);
                            self.rb(ui, "anchor", "Anchor", "anchor", anchored, a);
                            groups.divider(ui);
                            let align_on = self.action_state("align").1 == Some(true);
                            self.rb(ui, "layout-align-center", "Align", "align", align_on, a);
                            groups.divider(ui);
                            self.model_nudge_button(ui);
                            self.model_measure_button(ui);
                            self.model_array_button(ui);
                            self.model_mirror_button(ui);
                        }
                        RibbonTab::Avatar => {
                            self.ribbon_tools(ui, a, &mut groups);
                            let open = self.ui.panels_open.contains("Avatar Settings");
                            let r = self.rb(ui, "user-cog", "Settings", "avatar_settings", open, a);
                            self.ui_rects.insert("avatar.settings", r);
                            groups.divider(ui);
                            let char_on = self.action_state("character").1 == Some(true);
                            let r = self.rb(ui, "user-plus", "Character", "character", char_on, a);
                            self.ui_rects.insert("avatar.character", r);
                            let setup_on = self.action_state("avatar_setup").1 == Some(true);
                            self.rb(ui, "accessible", "Setup", "avatar_setup", setup_on, a);
                            let acc_on = self.action_state("accessory_editor").1 == Some(true);
                            self.rb(ui, "hanger", "Accessory", "accessory_editor", acc_on, a);
                            let adap_on = self.action_state("adaptive").1 == Some(true);
                            self.rb(ui, "shirt", "Adaptive…", "adaptive", adap_on, a);
                            let ugc_on = self.action_state("ugc_validation").1 == Some(true);
                            self.rb(ui, "checklist", "UGC Validati…", "ugc_validation", ugc_on, a);
                            groups.divider(ui);
                            let clip_on = self.action_state("clip_editor").1 == Some(true);
                            self.rb(ui, "movie", "Clip Editor", "clip_editor", clip_on, a);
                            let graph_on = self.action_state("graph_editor").1 == Some(true);
                            self.rb(ui, "chart-line", "Graph Editor", "graph_editor", graph_on, a);
                            let ruanim_on = self.action_state("ru_animator").1 == Some(true);
                            self.rb(ui, "sparkles", "RuANIMATOR", "ru_animator", ruanim_on, a);
                            groups.divider(ui);
                            self.avatar_pose_button(ui);
                            self.avatar_scale_button(ui);
                            self.avatar_offset_button(ui);
                        }
                        RibbonTab::Ui => {
                            let guis = ["ScreenGui", "BillboardGui", "SurfaceGui"];
                            self.class_split_button(ui, "app-window", "GUI", "gui", "ScreenGui", &guis, a);
                            let frames = ["Frame", "ScrollingFrame", "CanvasGroup", "ViewportFrame", "VideoFrame"];
                            self.class_split_button(ui, "square", "Frame", "ui_frame", "Frame", &frames, a);
                            let labels = ["TextLabel", "ImageLabel"];
                            self.class_split_button(ui, "typography", "Label", "ui_label", "TextLabel", &labels, a);
                            let buttons = ["TextButton", "ImageButton"];
                            self.class_split_button(ui, "click", "Button", "ui_button", "TextButton", &buttons, a);
                            let inputs = ["TextBox", "UIDragDetector", "Path2D"];
                            self.class_split_button(ui, "forms", "Input", "ui_input", "TextBox", &inputs, a);
                            groups.divider(ui);
                            let ap = ["UICorner", "UIStroke", "UIShadow", "UIGradient", "UIPadding", "UIScale", "UIBlur"];
                            self.class_menu_button(ui, "border-corner-rounded", "Appearance", "ui_appearance", &ap, a);
                            let la = ["UIListLayout", "UIGridLayout", "UIPageLayout", "UITableLayout", "UIFlexItem"];
                            self.class_menu_button(ui, "layout-list", "Layout", "ui_layout", &la, a);
                            let co = ["UIAspectRatioConstraint", "UISizeConstraint", "UITextSizeConstraint"];
                            self.class_menu_button(ui, "aspect-ratio", "Constraint", "ui_constraint", &co, a);
                            let st = ["StyleSheet", "StyleRule", "StyleLink", "StyleDerive", "StyleQuery"];
                            self.class_menu_button(ui, "palette", "Styling", "ui_styling", &st, a);
                            groups.divider(ui);
                            self.ui_anchor_button(ui);
                            groups.divider(ui);
                            self.ui_nudge_button(ui);
                            self.ui_align_button(ui);
                            self.ui_text_button(ui);
                            self.ui_snap_button(ui);
                            self.ui_device_button(ui);
                            groups.divider(ui);
                            // The Interactive mode tool: only the UI tab owns it —
                            // the StarterGui is live while it is on (drag
                            // ScrollingFrames, press buttons, type in TextBoxes);
                            // the 2D editing overlay pauses too.
                            let inter_on = self.action_state("tool_interact").1 == Some(true);
                            let r = self.rb(ui, "hand-click", "Interact", "tool_interact", inter_on, a);
                            self.ui_rects.insert("tool_interact", r);
                            self.hud.toolbar_buttons += 1;
                            groups.divider(ui);
                            let style_on = self.action_state("style_editor").1 == Some(true);
                            self.rb(ui, "brush", "Style Editor", "style_editor", style_on, a);
                        }
                        RibbonTab::Script => {
                            self.rb(ui, "chevron-left", "Back", "script_back", false, a);
                            self.rb(ui, "chevron-right", "Fwd", "script_fwd", false, a);
                            groups.divider(ui);
                            self.rb(ui, "file-code", "Script", "script", false, a);
                            groups.divider(ui);
                            self.rb(ui, "indent-increase", "Format", "format_document", false, a);
                            self.rb(ui, "search", "Find", "find_in_place", false, a);
                            self.rb(ui, "list-numbers", "Go to Line", "goto_line", false, a);
                            groups.divider(ui);
                            self.rb(ui, "terminal-2", "Command", "command_bar", false, a);
                            let o = self.ui.panels_open.contains("Output");
                            self.rb(ui, "terminal", "Output", "panel_output", o, a);
                            groups.divider(ui);
                            self.rb(ui, "point", "Breakpoints", "breakpoints", false, a);
                            self.rb(ui, "stack-2", "Call Stack", "call_stack", false, a);
                            self.rb(ui, "eye", "Watch", "watch", false, a);
                            groups.divider(ui);
                            self.rb(ui, "chart-bar", "Analysis", "script_analysis", false, a);
                            self.rb(ui, "activity", "Script Activity", "script_activity", false, a);
                        }
                        // Only plugin toolbars, as Studio's (Manage Plugins and
                        // Plugins Folder are in the Plugins menu): src/plugin_host/ui_ribbon.rs.
                        RibbonTab::Plugins => {
                            self.rb(ui, "file-import", "Import Plugin", "import_local_plugin", false, a);
                            let pm_enabled = self.game.play.is_none();
                            let pm_resp = ribbon_button(ui, "arrows-maximize", "Plugin Mode", self.plugin_mode, pm_enabled)
                                .on_hover_text(rustudio_core::i18n::t("Fullscreen viewport & plugins (hides Studio GUI)"));
                            self.ui_rects.insert("plugins.plugin_mode", pm_resp.rect);
                            if pm_enabled && pm_resp.clicked() {
                                self.plugin_mode = !self.plugin_mode;
                            }
                            groups.finish(ui);
                            ui.add_space(8.0);
                            self.plugins_ribbon(ui);
                        }
                    }
                    groups.finish(ui);
                });
                ui.min_rect().height()
            });
        // The row's own height plus the horizontal scroll bar's allowance when
        // this tab overflows: the bar allocates space below the content, and
        // leaving it out would clip it.
        let bar_h = if ribbon_row.content_size.x > ribbon_row.inner_rect.width() + 0.5 {
            ui.spacing().scroll.allocated_width()
        } else {
            0.0
        };
        let natural_h = ribbon_row.inner + bar_h;
        // A tab switch dissolves the new button set in over ~0.2 s instead of
        // popping it in flat on one frame. Computed here (after the row drew)
        // so the very frame the click lands on is already veiled — no flash
        // of the incoming tab before the dissolve starts.
        {
            let tab_tag = Id::new("ribbon_tab_swap_prev");
            let swap_at = Id::new("ribbon_tab_swap_at");
            let now_tab = self.ui.tab as u8;
            let prev_tab = ctx.data(|d| d.get_temp::<u8>(tab_tag));
            if prev_tab != Some(now_tab) {
                ctx.data_mut(|d| {
                    d.insert_temp(tab_tag, now_tab);
                    d.insert_temp(swap_at, std::time::Instant::now());
                });
            }
            let swap_t = ctx.data(|d| d.get_temp::<std::time::Instant>(swap_at));
            let swap = match swap_t {
                Some(at) => crate::motion::ease_out((at.elapsed().as_secs_f32() / 0.20).clamp(0.0, 1.0)),
                None => 1.0,
            };
            if swap < 1.0 {
                // Dissolve-in: the ribbon's own chrome-coloured veil, lifting
                // off as the new tab settles.
                ui.painter().rect_filled(
                    ribbon_row.inner_rect,
                    0.0,
                    crate::motion::fade(
                        crate::motion::mix(theme::current().panel, theme::current().card, 0.38),
                        1.0 - swap,
                    ),
                );
                crate::motion::mark_ui_anim(ui.ctx());
                ctx.request_repaint();
            }
        }
        self.ribbon_color_popup(&ctx);
        if let Some(a) = act {
            self.ui_action(&ctx, &a);
            if let Some(class) = a.strip_prefix("class:") {
                if let Some(&r) = self.game.doc.selection.first() {
                    if self.game.doc.class_of(r).as_deref() == Some(class) {
                        apply_gui_visible_defaults(&mut self.game.doc, r, class);
                    }
                }
            }
        }
        natural_h
    }

    /// Studio PNG icon URI when `action` is currently backed by a Roblox
    /// built-in plugin (so Home/Model/Avatar/UI draw Studio's real PNG icon
    /// with the Tabler icon as fallback, never a diamond placeholder).
    fn action_plugin_icon(&self, action: &str) -> Option<String> {
        use rustudio_core::rustudio_settings::BuiltinTool;
        if !self.builtin_tools.plugins_enabled {
            return None;
        }
        let btn = match action {
            "toolbox" if self.builtin_tools.use_roblox(BuiltinTool::Toolbox) => {
                self.builtin_plugin_button("Toolbox", None, None)
            }
            "terrain_editor" if self.builtin_tools.use_roblox(BuiltinTool::TerrainEditor) => {
                self.builtin_plugin_button("TerrainEditor", None, None)
            }
            "character" if self.builtin_tools.use_roblox(BuiltinTool::RigBuilder) => {
                self.builtin_plugin_button("RigGenerator", None, None)
            }
            "material" if self.builtin_tools.use_roblox(BuiltinTool::MaterialPicker) => {
                self.builtin_plugin_button("MaterialPicker", None, None)
            }
            "tool_select" if self.builtin_tools.use_roblox(BuiltinTool::Draggers) => {
                self.builtin_plugin_button("SelectDragger", None, None)
            }
            "tool_move" if self.builtin_tools.use_roblox(BuiltinTool::Draggers) => {
                self.builtin_plugin_button("MoveDragger", None, None)
            }
            "tool_scale" if self.builtin_tools.use_roblox(BuiltinTool::Draggers) => {
                self.builtin_plugin_button("ScaleDragger", None, None)
            }
            "tool_rotate" if self.builtin_tools.use_roblox(BuiltinTool::Draggers) => {
                self.builtin_plugin_button("RotateDragger", None, None)
            }
            "import_3d" => self.builtin_plugin_button("AssetImporter", Some("Mesh Importer"), Some("Import")),
            "pivot" => self.builtin_plugin_button("PivotEditor", Some("Pivot"), Some("EditPivot")),
            "pivot_reset" => self.builtin_plugin_button("PivotEditor", Some("Pivot"), Some("ClearPivot")),
            "attachment" => self.builtin_plugin_button("ConstraintTool", Some("Attachment"), Some("Place")),
            "weld" => self.builtin_plugin_button("ConstraintTool", Some("WeldConstraint"), Some("Place")),
            "align" => self.builtin_plugin_button("AlignmentTool", Some("Alignment"), Some("AlignTool")),
            "avatar_setup" => self.builtin_plugin_button("AvatarCompatibilityPreviewer", Some("AvatarPreviewer"), Some("previewAvatar")),
            "clip_editor" => self.builtin_plugin_button("AnimationClipEditor", Some("Animations"), Some("Animation Editor")),
            "style_editor" => self.builtin_plugin_button("StyleEditor", Some("StyleEditor"), Some("StyleEditorToolbarButton")),
            _ => None,
        }?;
        (!btn.icon.trim().is_empty()).then(|| btn.icon.clone())
    }

    /// Ribbon button that paints a Studio PNG icon (when available) over the
    /// standard ribbon cell, falling back to the Tabler icon while loading or
    /// when Studio textures aren't present.
    fn rb_icon(
        &mut self,
        ui: &mut egui::Ui,
        fallback_icon: &str,
        plugin_icon: Option<&str>,
        label: &str,
        active: bool,
        enabled: bool,
    ) -> egui::Response {
        let pal = theme::current();
        let label_cow = rustudio_core::i18n::t(label);
        let label = label_cow.as_ref();
        let font = egui::FontId::proportional(11.5);
        let tw = ui.fonts_mut(|f| f.layout_no_wrap(label.into(), font.clone(), pal.text).size().x);
        let w = (tw + 12.0).max(50.0);
        let sense = if enabled { Sense::click() } else { Sense::hover() };
        let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 52.0), sense);
        let ctx = ui.ctx().clone();
        let p = ui.painter().clone();
        // The same motion the Plugins tab's button has, for every ribbon tool:
        // the pill eases in on activation, the icon lifts on hover and the
        // whole cell squeezes while held.
        let hover_t = crate::motion::hover(ui.ctx(), resp.id.with("rb_h"), enabled && resp.hovered());
        let press_t = crate::motion::press(ui.ctx(), resp.id.with("rb_p"), enabled && resp.is_pointer_button_down_on());
        let active_t = crate::motion::flip(ui.ctx(), resp.id.with("rb_a"), active, crate::motion::CARD);
        let squeeze = crate::motion::press_scale(press_t);
        let pill_r = crate::motion::scale(r.shrink(1.0), squeeze);
        if active_t > 0.01 {
            p.rect_filled(
                pill_r,
                10.0,
                crate::motion::fade(crate::motion::mix(pal.tab_active, pal.selection, 0.55), active_t),
            );
            p.rect_stroke(
                pill_r,
                10.0,
                egui::Stroke::new(
                    1.0,
                    crate::motion::fade(crate::motion::mix(pal.border_strong, pal.accent_secondary, 0.65), active_t),
                ),
                egui::StrokeKind::Inside,
            );
        }
        if enabled && hover_t > 0.01 {
            p.rect_filled(pill_r, 10.0, crate::motion::fade(pal.hover, hover_t * (1.0 - active_t)));
        }
        if press_t > 0.01 {
            p.rect_filled(pill_r, 10.0, crate::motion::fade(pal.accent_soft, press_t * 0.8));
        }
        let col = if !enabled {
            pal.text_dim
        } else {
            pal.text
        };
        let tint = if enabled { Color32::WHITE } else { Color32::WHITE.gamma_multiply(0.45) };
        let icon_r0 = Rect::from_center_size(r.center() - Vec2::new(0.0, 8.0), Vec2::splat(24.0));
        let icon_r = crate::motion::scale(crate::motion::lift(icon_r0, hover_t, 2.0), squeeze);
        let painted = plugin_icon.is_some_and(|uri| self.paint_builtin_icon(&ctx, &p, icon_r, uri, tint));
        if !painted {
            let icon_color = ribbon_icon_color(fallback_icon, &pal);
            let icon_color = if enabled { icon_color } else { icon_color.gamma_multiply(0.55) };
            crate::plush::paint(&p, icon_r, fallback_icon, icon_color);
        }
        let text_r = crate::motion::scale(
            Rect::from_center_size(egui::pos2(r.center().x, r.max.y - 7.0), Vec2::new(w, 14.0)),
            squeeze,
        );
        p.text(text_r.center(), egui::Align2::CENTER_CENTER, label, font, col);
        resp
    }

    /// A ribbon button for an action; disabled ones say so. Returns its rect.
    pub(crate) fn rb(&mut self, ui: &mut egui::Ui, icon: &str, label: &str, action: &str, active: bool, act: &mut Option<String>) -> Rect {
        let (enabled, _) = self.action_state(action);
        let plugin_icon = self.action_plugin_icon(action);
        let resp = self.rb_icon(ui, icon, plugin_icon.as_deref(), label, active, enabled);
        let rect = resp.rect;
        if enabled {
            let resp = if action == "tool_interact" {
                resp.on_hover_text(rustudio_core::i18n::t(
                    "Interact with the Interface: the StarterGui is live — drag ScrollingFrames, press buttons, type in TextBoxes (not the property grid). The editing tools pause while it is on.",
                ))
            } else {
                resp
            };
            if resp.clicked() {
                *act = Some(action.to_string());
            }
        } else {
            let tip = match action {
                "tool_interact" => {
                    format!("{}: {}", rustudio_core::i18n::t(label), rustudio_core::i18n::t("stop Play to edit the interface"))
                }
                "toolbox" | "terrain_editor" | "character" | "material" | "tool_select" | "tool_move" | "tool_scale" | "tool_rotate"
                    if self.builtin_tools.plugins_enabled =>
                {
                    format!("{}: {}", rustudio_core::i18n::t(label), rustudio_core::i18n::t("Roblox's built-in plugin is unavailable"))
                }
                _ => format!("{}: {}", rustudio_core::i18n::t(label), rustudio_core::i18n::t("not in RForge yet")),
            };
            resp.on_hover_text(tip);
        }
        rect
    }

    /// Home > Import: unified split button for Import 3D, Roblox Model, Animation,
    /// Image, Audio, and Script (always available on desktop & Android).
    fn import_button(&mut self, ui: &mut egui::Ui, act: &mut Option<String>) {
        let active = self.builtin_tools.plugins_enabled && self.action_state("import_3d").1 == Some(true);
        let icon_uri = if self.builtin_tools.plugins_enabled {
            self.action_plugin_icon("import_3d")
        } else {
            None
        };
        let resp = self.rb_icon(ui, "file-import", icon_uri.as_deref(), "Import", active, true);
        self.ui_rects.insert("home.import", resp.rect);
        let arrow = Rect::from_min_size(resp.rect.right_top() + Vec2::new(-13.0, 18.0), Vec2::splat(12.0));
        crate::plush::paint(ui.painter(), arrow, "chevron-down", theme::current().text_muted);
        let ar = ui.interact(arrow, egui::Id::new("import_arrow"), Sense::click());
        if resp.clicked() && !ar.hovered() {
            *act = Some("import_3d".into());
        }
        egui::Popup::menu(&ar).show(|ui| {
            if ui.button(rustudio_core::i18n::t("Import 3D… (Ctrl+M)")).clicked() {
                *act = Some("import_3d".into());
                ui.close();
            }
            if ui.button(rustudio_core::i18n::t("Import Roblox Model…")).clicked() {
                *act = Some("import_model".into());
                ui.close();
            }
            ui.separator();
            if ui.button(rustudio_core::i18n::t("Import Animation…")).clicked() {
                *act = Some("import_animation".into());
                ui.close();
            }
            if ui.button(rustudio_core::i18n::t("Import Image…")).clicked() {
                *act = Some("import_image".into());
                ui.close();
            }
            if ui.button(rustudio_core::i18n::t("Import Audio…")).clicked() {
                *act = Some("import_audio".into());
                ui.close();
            }
            if ui.button(rustudio_core::i18n::t("Import Script…")).clicked() {
                *act = Some("import_script".into());
                ui.close();
            }
        });
    }

    /// Model > Attachment: native Attachment inserter when built-in plugins are
    /// OFF; Studio's ConstraintTool Attachment / Bone placer when ON.
    fn attachment_button(&mut self, ui: &mut egui::Ui, act: &mut Option<String>) {
        if !self.builtin_tools.plugins_enabled
            || self.builtin_plugin_button("ConstraintTool", Some("Attachment"), Some("Place")).is_none()
        {
            self.rb(ui, "circle-dot", "Attachment", "attachment", false, act);
            return;
        }
        let (enabled, active) = self.action_state("attachment");
        let bone_active = self.action_state("constraint:Bone").1 == Some(true);
        let active = active == Some(true) || bone_active;
        let icon_uri = if bone_active {
            self.builtin_plugin_button("ConstraintTool", Some("Bone"), Some("Place"))
                .map(|b| b.icon.clone())
        } else {
            self.action_plugin_icon("attachment")
        };
        let resp = self.rb_icon(ui, "circle-dot", icon_uri.as_deref(), "Attachment", active, enabled);
        self.ui_rects.insert("model.attachment", resp.rect);
        let arrow = Rect::from_min_size(resp.rect.right_top() + Vec2::new(-13.0, 18.0), Vec2::splat(12.0));
        crate::plush::paint(ui.painter(), arrow, "chevron-down", theme::current().text_muted);
        let ar = ui.interact(arrow, egui::Id::new("attachment_arrow"), Sense::click());
        if enabled && resp.clicked() && !ar.hovered() {
            *act = Some("attachment".into());
        }
        let ctx = ui.ctx().clone();
        egui::Popup::menu(&ar).show(|ui| {
            for &(tb, label) in crate::plugin_host::builtin_lazy::ATTACHMENT_MENU_ITEMS {
                let icon = self
                    .builtin_plugin_button("ConstraintTool", Some(tb), Some("Place"))
                    .map(|b| b.icon.clone())
                    .unwrap_or_default();
                let item_on = self.action_state(&format!("constraint:{tb}")).1 == Some(true);
                ui.horizontal(|ui| {
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                    let p = ui.painter().clone();
                    if !self.paint_builtin_icon(&ctx, &p, ir, &icon, Color32::WHITE) {
                        crate::plush::paint(&p, ir, "circle-dot", ribbon_icon_color("circle-dot", &theme::current()));
                    }
                    if ui.selectable_label(item_on, label).clicked() {
                        *act = Some(format!("constraint:{tb}"));
                        ui.close();
                    }
                });
            }
        });
    }

    /// Model > Constraint: Studio 0.748's ConstraintTool dropdown listing all
    /// mechanical & mover constraints with their Studio PNG icons.
    fn constraint_button(&mut self, ui: &mut egui::Ui, act: &mut Option<String>) {
        let (enabled, active) = self.action_state("constraint");
        let use_builtin = self.builtin_tools.plugins_enabled
            && self.builtin_plugin_button("ConstraintTool", None, None).is_some();
        if !use_builtin {
            let resp = self.rb_icon(ui, "link", None, "Constraint", false, enabled);
            self.ui_rects.insert("model.constraint", resp.rect);
            let arrow = Rect::from_min_size(resp.rect.right_top() + Vec2::new(-13.0, 18.0), Vec2::splat(12.0));
            crate::plush::paint(ui.painter(), arrow, "chevron-down", theme::current().text_muted);
            if !enabled {
                resp.on_hover_text(format!("{}: {}", rustudio_core::i18n::t("Constraint"), rustudio_core::i18n::t("select one or more parts first")));
                return;
            }
            const NATIVE_CONSTRAINTS: &[(&str, &str)] = &[
                ("WeldConstraint", "Weld"),
                ("HingeConstraint", "Hinge"),
                ("SpringConstraint", "Spring"),
                ("RopeConstraint", "Rope"),
                ("RodConstraint", "Rod"),
                ("BallSocketConstraint", "Ball in Socket"),
                ("PrismaticConstraint", "Prismatic"),
                ("CylindricalConstraint", "Cylindrical"),
                ("RigidConstraint", "Rigid"),
                ("AlignPosition", "Align Position"),
                ("AlignOrientation", "Align Orientation"),
                ("LinearVelocity", "Linear Velocity"),
                ("AngularVelocity", "Angular Velocity"),
                ("VectorForce", "Vector Force"),
                ("NoCollisionConstraint", "No Collision"),
            ];
            egui::Popup::menu(&resp)
                .id(egui::Id::new(CONSTRAINT_MENU_ID))
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.set_min_width(168.0);
                    for &(cls, label) in NATIVE_CONSTRAINTS {
                        if ui.selectable_label(false, rustudio_core::i18n::t(label)).clicked() {
                            *act = Some(format!("constraint:{cls}"));
                            ui.close();
                        }
                    }
                });
            return;
        }
        let active_icon = crate::plugin_host::builtin_lazy::CONSTRAINT_MENU_ITEMS
            .iter()
            .flatten()
            .find_map(|(tb, _)| {
                let b = self.builtin_plugin_button("ConstraintTool", Some(tb), Some("Place"))?;
                b.active.then(|| b.icon.clone())
            })
            .or_else(|| {
                self.builtin_plugin_button("ConstraintTool", Some("HingeConstraint"), Some("Place"))
                    .map(|b| b.icon.clone())
            });
        let resp = self.rb_icon(ui, "link", active_icon.as_deref(), "Constraint", active == Some(true), true);
        self.ui_rects.insert("model.constraint", resp.rect);
        let arrow = Rect::from_min_size(resp.rect.right_top() + Vec2::new(-13.0, 18.0), Vec2::splat(12.0));
        crate::plush::paint(ui.painter(), arrow, "chevron-down", theme::current().text_muted);
        let ctx = ui.ctx().clone();
        egui::Popup::menu(&resp)
            .id(egui::Id::new(CONSTRAINT_MENU_ID))
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_min_width(168.0);
                for entry in crate::plugin_host::builtin_lazy::CONSTRAINT_MENU_ITEMS {
                    let Some((tb, label)) = *entry else {
                        ui.separator();
                        continue;
                    };
                    let Some(btn) = self.builtin_plugin_button("ConstraintTool", Some(tb), Some("Place")).cloned() else {
                        continue;
                    };
                    ui.horizontal(|ui| {
                        let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                        let p = ui.painter().clone();
                        if !self.paint_builtin_icon(&ctx, &p, ir, &btn.icon, Color32::WHITE) {
                            crate::plush::paint(&p, ir, "link", ribbon_icon_color("link", &theme::current()));
                        }
                        if ui.selectable_label(btn.active, rustudio_core::i18n::t(label)).clicked() {
                            *act = Some(format!("constraint:{tb}"));
                            ui.close();
                        }
                    });
                }
            });
    }

    /// UI > Anchor: 9-point `AnchorPoint` preset grid plus one-tap
    /// Center in Parent and Fill Parent helpers for selected `GuiObject`s.
    fn ui_anchor_button(&mut self, ui: &mut egui::Ui) {
        enum AnchorAction {
            SetAnchor(f32, f32),
            CenterInParent,
            FillParent,
        }

        const PRESETS: [[(&str, &str, f32, f32); 3]; 3] = [
            [
                ("TL", "(0, 0)", 0.0, 0.0),
                ("TC", "(0.5, 0)", 0.5, 0.0),
                ("TR", "(1, 0)", 1.0, 0.0),
            ],
            [
                ("ML", "(0, 0.5)", 0.0, 0.5),
                ("C", "(0.5, 0.5)", 0.5, 0.5),
                ("MR", "(1, 0.5)", 1.0, 0.5),
            ],
            [
                ("BL", "(0, 1)", 0.0, 1.0),
                ("BC", "(0.5, 1)", 0.5, 1.0),
                ("BR", "(1, 1)", 1.0, 1.0),
            ],
        ];

        let edit = self.game.play.is_none();
        let selected = self.selected_gui_objects();
        let has_gui = edit && !selected.is_empty();
        let current_anchor = selected.first().map(|&r| {
            match self.game.doc.prop(r, "AnchorPoint") {
                Some(rbx_dom_weak::types::Variant::Vector2(v)) => (v.x, v.y),
                _ => (0.0, 0.0),
            }
        });

        let resp = ribbon_button(ui, "layout-grid", "Anchor", false, edit);
        let arrow = Rect::from_min_size(resp.rect.right_top() + Vec2::new(-13.0, 18.0), Vec2::splat(12.0));
        crate::plush::paint(ui.painter(), arrow, "chevron-down", theme::current().text_muted);
        let resp = resp.on_hover_text(if has_gui {
            rustudio_core::i18n::t("AnchorPoint & Alignment presets for selected GuiObjects")
        } else {
            rustudio_core::i18n::t("Select a GuiObject to set AnchorPoint or align to parent")
        });
        if !edit {
            return;
        }

        let pal = theme::current();
        let mut chosen: Option<AnchorAction> = None;
        egui::Popup::menu(&resp)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(188.0);
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                ui.label(egui::RichText::new("AnchorPoint").size(12.5).strong().color(pal.text));
                if !has_gui {
                    ui.label(
                        egui::RichText::new(rustudio_core::i18n::t("Select a GuiObject to apply presets."))
                            .size(11.0)
                            .color(pal.text_muted),
                    );
                }
                ui.add_enabled_ui(has_gui, |ui| {
                    for row in PRESETS {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                            for (code, coords, ax, ay) in row {
                                let active = current_anchor.is_some_and(|(cx, cy)| {
                                    (cx - ax).abs() < 0.01 && (cy - ay).abs() < 0.01
                                });
                                let sense = if has_gui { Sense::click() } else { Sense::hover() };
                                let (r, cell) = ui.allocate_exact_size(Vec2::new(58.0, 38.0), sense);
                                let bg = if active {
                                    pal.selection
                                } else if has_gui && cell.hovered() {
                                    pal.hover
                                } else {
                                    pal.pill_bg
                                };
                                let stroke_col = if active {
                                    pal.accent
                                } else {
                                    pal.border
                                };
                                ui.painter().rect_filled(r, 6.0, bg);
                                ui.painter().rect_stroke(
                                    r,
                                    6.0,
                                    egui::Stroke::new(1.0, stroke_col),
                                    egui::StrokeKind::Inside,
                                );
                                let text_col = if !has_gui {
                                    pal.text_dim
                                } else if active {
                                    pal.selection_text
                                } else {
                                    pal.text
                                };
                                ui.painter().text(
                                    egui::pos2(r.center().x, r.min.y + 13.0),
                                    egui::Align2::CENTER_CENTER,
                                    code,
                                    egui::FontId::proportional(12.0),
                                    text_col,
                                );
                                ui.painter().text(
                                    egui::pos2(r.center().x, r.max.y - 10.0),
                                    egui::Align2::CENTER_CENTER,
                                    coords,
                                    egui::FontId::proportional(9.5),
                                    if active { pal.selection_text } else { pal.text_muted },
                                );
                                if cell
                                    .on_hover_text(format!("{code} {coords}"))
                                    .clicked()
                                    && has_gui
                                {
                                    chosen = Some(AnchorAction::SetAnchor(ax, ay));
                                    ui.close();
                                }
                            }
                        });
                    }
                    ui.separator();
                    if ui
                        .add_sized(Vec2::new(186.0, 30.0), egui::Button::new(rustudio_core::i18n::t("Center in Parent")))
                        .on_hover_text("AnchorPoint = (0.5, 0.5), Position = (0.5, 0, 0.5, 0)")
                        .clicked()
                    {
                        chosen = Some(AnchorAction::CenterInParent);
                        ui.close();
                    }
                    if ui
                        .add_sized(Vec2::new(186.0, 30.0), egui::Button::new(rustudio_core::i18n::t("Fill Parent")))
                        .on_hover_text("AnchorPoint = (0, 0), Position = (0, 0, 0, 0), Size = (1, 0, 1, 0)")
                        .clicked()
                    {
                        chosen = Some(AnchorAction::FillParent);
                        ui.close();
                    }
                });
            });

        match chosen {
            Some(AnchorAction::SetAnchor(ax, ay)) => self.set_gui_anchor_point(ax, ay),
            Some(AnchorAction::CenterInParent) => self.center_gui_in_parent(),
            Some(AnchorAction::FillParent) => self.fill_gui_parent(),
            None => {}
        }
    }

    /// A 1-tap split ribbon button: tapping the main icon+label area immediately
    /// inserts `primary_class`, while tapping the `▾` chevron beside it opens
    /// the popup menu listing all `variants`.
    #[allow(clippy::too_many_arguments)]
    fn class_split_button(
        &mut self,
        ui: &mut egui::Ui,
        icon: &str,
        label: &str,
        id: &str,
        primary_class: &str,
        variants: &[&str],
        act: &mut Option<String>,
    ) {
        let pal = theme::current();
        let (enabled, _) = self.action_state(id);
        let resp = ribbon_button(ui, icon, label, false, enabled);
        let arrow_sense = if enabled { Sense::click() } else { Sense::hover() };
        let (arrow_rect, ar) = ui.allocate_exact_size(Vec2::new(18.0, resp.rect.height()), arrow_sense);
        if enabled && ar.hovered() {
            ui.painter().rect_filled(arrow_rect.shrink(1.0), 8.0, pal.hover);
        }
        let chevron_r = Rect::from_center_size(
            arrow_rect.center() - Vec2::new(0.0, 4.0),
            Vec2::splat(12.0),
        );
        let chevron_col = if enabled {
            pal.text_muted
        } else {
            pal.text_dim
        };
        crate::plush::paint(ui.painter(), chevron_r, "chevron-down", chevron_col);
        ui.add_space(2.0);

        if !enabled {
            let tip = format!("{}: {}", rustudio_core::i18n::t(label), rustudio_core::i18n::t("select where it goes first"));
            resp.on_hover_text(tip.as_str());
            ar.on_hover_text(tip);
            return;
        }

        if resp
            .on_hover_text(format!("{} {primary_class}", rustudio_core::i18n::t("Insert")))
            .clicked()
        {
            *act = Some(format!("class:{primary_class}"));
        }

        let ar = ar.on_hover_text(rustudio_core::i18n::t("More {label} classes…").replace("{label}", &rustudio_core::i18n::t(label)));
        egui::Popup::menu(&ar)
            .id(egui::Id::new(("class_split_menu", id)))
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_min_width(156.0);
                for c in variants {
                    let (row_r, row_resp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width().max(156.0), 28.0),
                        Sense::click(),
                    );
                    if row_resp.hovered() {
                        ui.painter().rect_filled(row_r.shrink(1.0), 8.0, pal.hover);
                    }
                    let icon_r = Rect::from_center_size(
                        egui::Pos2::new(row_r.left() + 14.0, row_r.center().y),
                        Vec2::splat(16.0),
                    );
                    ui.scope_builder(egui::UiBuilder::new().max_rect(icon_r), |ui| {
                        crate::icons::class_icon(ui, c, 16.0);
                    });
                    ui.painter().text(
                        egui::Pos2::new(row_r.left() + 28.0, row_r.center().y),
                        egui::Align2::LEFT_CENTER,
                        *c,
                        egui::FontId::proportional(13.0),
                        pal.text,
                    );
                    if row_resp.clicked() {
                        *act = Some(format!("class:{c}"));
                        ui.close();
                    }
                }
            });
    }

    /// A ribbon button whose drop-down inserts one of `classes` into the selection.
    fn class_menu_button(&mut self, ui: &mut egui::Ui, icon: &str, label: &str, action: &str, classes: &[&str], act: &mut Option<String>) {
        let pal = theme::current();
        let (enabled, _) = self.action_state(action);
        let label_cow = rustudio_core::i18n::t(label);
        let label = label_cow.as_ref();
        let font = egui::FontId::proportional(11.5);
        let tw = ui.fonts_mut(|f| f.layout_no_wrap(label.into(), font.clone(), pal.text).size().x);
        let chev_w = 14.0;
        let w = (tw + 10.0 + chev_w).max(58.0);
        let sense = if enabled { Sense::click() } else { Sense::hover() };
        let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 52.0), sense);
        let p = ui.painter();
        let h = crate::motion::hover(ui.ctx(), resp.id.with("hover"), enabled && resp.hovered());
        let a = crate::motion::press(ui.ctx(), resp.id.with("press"), enabled && resp.is_pointer_button_down_on());
        let squeeze = crate::motion::press_scale(a);
        let draw = crate::motion::scale(r.shrink(1.0), squeeze);
        if h > 0.0 {
            p.rect_filled(draw, 10.0, crate::motion::fade(pal.hover, h));
        }
        if a > 0.0 {
            p.rect_filled(draw, 10.0, crate::motion::fade(pal.accent_soft, a));
        }
        let content_cx = draw.left() + (draw.width() - chev_w) * 0.5;
        let icon_r = crate::motion::lift(Rect::from_center_size(egui::pos2(content_cx, draw.center().y - 8.0), Vec2::splat(24.0)), h, 2.0);
        let icon_color = ribbon_icon_color(icon, &pal);
        let icon_color = if enabled { icon_color } else { icon_color.gamma_multiply(0.55) };
        crate::plush::paint(p, icon_r, icon, icon_color);
        let text_col = if enabled { pal.text } else { pal.text_dim };
        p.text(egui::pos2(content_cx, draw.max.y - 7.0), egui::Align2::CENTER_CENTER, label, font, text_col);
        let chev_col = if enabled { pal.text_muted } else { pal.text_dim };
        let chev = Rect::from_center_size(egui::pos2(draw.right() - chev_w * 0.5, draw.center().y - 4.0), Vec2::splat(11.0));
        crate::plush::paint(p, chev, "chevron-down", chev_col);
        if !enabled {
            resp.on_hover_text(format!("{label}: {}", rustudio_core::i18n::t("select where it goes first")));
            return;
        }
        egui::Popup::menu(&resp)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_min_width(156.0);
                for c in classes {
                    let (row_r, row_resp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width().max(156.0), 28.0),
                        Sense::click(),
                    );
                    if row_resp.hovered() {
                        ui.painter().rect_filled(row_r.shrink(1.0), 8.0, pal.hover);
                    }
                    let icon_r = Rect::from_center_size(
                        egui::Pos2::new(row_r.left() + 14.0, row_r.center().y),
                        Vec2::splat(16.0),
                    );
                    ui.scope_builder(egui::UiBuilder::new().max_rect(icon_r), |ui| {
                        crate::icons::class_icon(ui, c, 16.0);
                    });
                    ui.painter().text(
                        egui::Pos2::new(row_r.left() + 28.0, row_r.center().y),
                        egui::Align2::LEFT_CENTER,
                        *c,
                        egui::FontId::proportional(13.0),
                        pal.text,
                    );
                    if row_resp.clicked() {
                        *act = Some(format!("class:{c}"));
                        ui.close();
                    }
                }
            });
    }

    /// Part: inserts a block; the arrow beside it lists the shapes (Studio).
    fn part_button(&mut self, ui: &mut egui::Ui, act: &mut Option<String>) {
        let enabled = self.action_state("part").0;
        let resp = ribbon_button(ui, "cube", "Part", false, enabled);
        self.ui_rects.insert("insert.part", resp.rect);
        self.hud.toolbar_buttons += 1;
        let arrow = Rect::from_min_size(resp.rect.right_top() + Vec2::new(-13.0, 18.0), Vec2::splat(12.0));
        crate::plush::paint(ui.painter(), arrow, "chevron-down", theme::current().text_muted);
        let ar = ui.interact(arrow, egui::Id::new("part_arrow"), Sense::click());
        if enabled && resp.clicked() && !ar.hovered() {
            *act = Some("part".into());
        }
        egui::Popup::menu(&ar).show(|ui| {
            for (label, a) in [
                ("Block", "part_block"),
                ("Sphere", "part_sphere"),
                ("Wedge", "part_wedge"),
                ("Corner Wedge", "part_corner"),
                ("Cylinder", "part_cylinder"),
            ] {
                if ui.button(rustudio_core::i18n::t(label)).clicked() {
                    *act = Some(a.into());
                    ui.close();
                }
            }
        });
    }

    /// The dragger settings drop-down, labelled with the movement mode
    /// (Studio's "Geometric ▾"): Dragger modes Geometric | Physical
    /// (DraggerService.DraggerMovementMode), Collisions (plugin.CollisionEnabled),
    /// Join Surfaces (plugin:GetJoinMode()), then Snap: Use Bounding Boxes
    /// (DraggerService.UseBoundingBoxes) and Snap to Parts (PartSnapEnabled).
    fn movement_mode_button(&mut self, ui: &mut egui::Ui) {
        let mode = if self.physical_drag { "Physical" } else { "Geometric" };
        let resp = ribbon_button(ui, if self.physical_drag { "atom-2" } else { "geometry" }, mode, false, true);
        self.ui_rects.insert("model.geometric", resp.rect);
        let arrow = Rect::from_min_size(resp.rect.right_top() + Vec2::new(-13.0, 18.0), Vec2::splat(12.0));
        crate::plush::paint(ui.painter(), arrow, "chevron-down", theme::current().text_muted);
        let resp = resp.on_hover_text(rustudio_core::i18n::t("Dragger settings: movement mode, collisions, joins and snapping"));
        egui::Popup::menu(&resp)
            .id(egui::Id::new(DRAGGER_MENU_ID))
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| self.dragger_menu(ui));
    }

    fn dragger_menu(&mut self, ui: &mut egui::Ui) {
        let pal = theme::current();
        ui.set_width(186.0);
        ui.spacing_mut().item_spacing.y = 6.0;
        let head = |ui: &mut egui::Ui, t: &str| {
            ui.label(egui::RichText::new(rustudio_core::i18n::t(t)).size(12.5).color(pal.text));
        };
        ui.add_space(2.0);
        head(ui, "Dragger modes");
        // Segmented Geometric | Physical toggle.
        let (r, _) = ui.allocate_exact_size(Vec2::new(186.0, 26.0), Sense::hover());
        ui.painter().rect_filled(r, 10.0, pal.input_bg);
        ui.painter().rect_stroke(r, 10.0, egui::Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
        for (i, (label, physical)) in [("Geometric", false), ("Physical", true)].into_iter().enumerate() {
            let half = Rect::from_min_size(r.min + Vec2::new(i as f32 * r.width() / 2.0, 0.0), Vec2::new(r.width() / 2.0, r.height()));
            let resp = ui.interact(half, egui::Id::new(("dragger_mode", i)), Sense::click());
            self.ui_rects.insert(if physical { "dragger.physical" } else { "dragger.geometric" }, half);
            let on = self.physical_drag == physical;
            if on {
                ui.painter().rect_filled(half.shrink(2.0), 8.0, pal.tab_active);
                ui.painter().rect_stroke(half.shrink(2.0), 8.0, egui::Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
            } else if resp.hovered() {
                ui.painter().rect_filled(half.shrink(2.0), 8.0, pal.hover);
            }
            ui.painter().text(half.center(), egui::Align2::CENTER_CENTER, rustudio_core::i18n::t(label), egui::FontId::proportional(13.0),
                if on { pal.text } else { pal.text_muted });
            if resp.clicked() {
                self.physical_drag = physical;
            }
        }
        ui.add_space(2.0);
        let r = ui.checkbox(&mut self.collisions, rustudio_core::i18n::t("Collisions"))
            .on_hover_text(rustudio_core::i18n::t("Physical drags and handle moves / scales stop where parts would overlap"));
        self.ui_rects.insert("dragger.collisions", r.rect);
        let r = ui.checkbox(&mut self.join_surfaces, rustudio_core::i18n::t("Join Surfaces"))
            .on_hover_text(rustudio_core::i18n::t("Dropped parts are welded to the parts they touch"));
        self.ui_rects.insert("dragger.join", r.rect);
        ui.add_space(2.0);
        head(ui, "Snap");
        let r = ui.checkbox(&mut self.use_bounding_boxes, rustudio_core::i18n::t("Use Bounding Boxes"))
            .on_hover_text(rustudio_core::i18n::t("Drop onto the bounding box of the part under the mouse instead of its shape"));
        self.ui_rects.insert("dragger.bbox", r.rect);
        let r = ui.checkbox(&mut self.part_snap, rustudio_core::i18n::t("Snap to Parts"))
            .on_hover_text(rustudio_core::i18n::t("Snap the dragged selection's edges and centre to the target's (Shift+C)"));
        self.ui_rects.insert("dragger.part_snap", r.rect);
        ui.add_space(2.0);
    }

    /// Studio's snap controls: a check box and an increment for moves, then
    /// for rotations. Studio turns a snap on when its increment is changed to
    /// more than zero.
    fn snap_widget(&mut self, ui: &mut egui::Ui) {
        ui.vertical(|ui| {
            ui.add_space(6.0);
            ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.game.snap_move, "").on_hover_text(rustudio_core::i18n::t("Snap moves to the grid"));
                let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                crate::plush::paint(ui.painter(), r, "arrows-move", theme::current().text_muted);
                let dv = egui::DragValue::new(&mut self.game.move_inc).range(0.01..=512.0).speed(0.1).suffix(" studs");
                if ui.add(dv).changed() && self.game.move_inc > 0.0 {
                    self.game.snap_move = true;
                }
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.game.snap_rotate, "").on_hover_text(rustudio_core::i18n::t("Snap rotation"));
                let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                crate::plush::paint(ui.painter(), r, "rotate", theme::current().text_muted);
                let dv = egui::DragValue::new(&mut self.game.rotate_inc).range(0.1..=180.0).speed(0.5).suffix("°");
                if ui.add(dv).changed() && self.game.rotate_inc > 0.0 {
                    self.game.snap_rotate = true;
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Pos2;

    #[test]
    fn studio_header_lanes_never_overlap_from_small_phones_to_desktop() {
        for (width, height) in [
            (220.0, 640.0),
            (280.0, 640.0),
            (320.0, 640.0),
            (360.0, 740.0),
            (480.0, 800.0),
            (740.0, 360.0),
            (1024.0, 768.0),
            (1568.0, 882.0),
            (2400.0, 1200.0),
        ] {
            {
                let compact = width < 620.0 || height < 500.0;
                let row = Rect::from_min_size(Pos2::new(11.0, 7.0), Vec2::new(width, if compact { 40.0 } else { 46.0 }));
                let lanes = studio_header_layout(row, compact);
                for r in [lanes.brand, lanes.bell_hit, lanes.avatar_hit] {
                    assert!(row.contains_rect(r), "width {width}, compact {compact}: {r:?} escaped {row:?}");
                }
                assert!(lanes.brand.max.x + 11.9 <= lanes.bell_hit.min.x);
                assert!(lanes.bell_hit.max.x < lanes.avatar_hit.min.x);
                if let Some(doc) = lanes.document {
                    assert!(row.contains_rect(doc));
                    assert!(lanes.brand.max.x < doc.min.x, "document hit brand at {width}");
                    assert!(doc.max.x < lanes.bell_hit.min.x, "document hit bell at {width}");
                    assert!(doc.width() >= 72.0 && doc.width() <= 460.0);
                } else {
                    assert!(width < 280.0, "document disappeared too early at {width}");
                }
            }
        }
    }

    #[test]
    fn command_bubbles_and_section_sheet_fit_narrow_to_desktop_widths() {
        for width in [180.0, 220.0, 256.0, 280.0, 320.0, 330.0, 360.0, 480.0, 740.0, 1024.0, 1568.0, 2400.0] {
            let full = Rect::from_min_size(Pos2::new(9.0, 52.0), Vec2::new(width, 38.0));
            let l = studio_top_row_layout(full, 6);
            assert!(full.contains_rect(l.left), "left escaped at {width}: {:?}", l.left);
            assert!(full.contains_rect(l.right), "right escaped at {width}: {:?}", l.right);
            assert!(!l.left.intersects(l.right), "lanes overlap at {width}");
            assert!(l.right.width() + 0.01 >= l.cluster.width + 6.0, "bubble clips cluster at {width}");
            assert_eq!(l.show_run_type, width >= 340.0);
            let card_w = section_card_width(width);
            let popup_w = card_w * 3.0 + 32.0;
            assert!((48.0..=90.0).contains(&card_w));
            assert!(popup_w <= width + 0.01, "section popup {popup_w} exceeds {width}");
        }
    }

    #[test]
    fn tool_group_placeholders_become_two_soft_capsules_behind_tools() {
        fn capsules(shape: &egui::Shape, out: &mut Vec<egui::epaint::RectShape>) {
            match shape {
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        capsules(shape, out);
                    }
                }
                egui::Shape::Rect(r) if r.corner_radius == egui::CornerRadius::same(12) => out.push(r.clone()),
                _ => {}
            }
        }
        let ctx = egui::Context::default();
        rustudio_engine::ti::install(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 120.0));
        // Match the ribbon's real visible root `Ui`. A new `Area` would spend
        // its only pass invisible while measuring, producing no shapes.
        let output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(2.0, 0.0);
                let mut groups = ToolGroupFrame::default();
                groups.begin(ui);
                let _ = ribbon_button(ui, "pointer", "Select", false, true);
                groups.divider(ui);
                let _ = ribbon_button(ui, "arrows-move", "Move", false, true);
                groups.finish(ui);
            });
        });
        let mut found = Vec::new();
        for clipped in &output.shapes {
            capsules(&clipped.shape, &mut found);
        }
        // Consume the icon font deltas before an assertion can unwind.
        output.drop_without_applying_deltas();
        assert_eq!(found.len(), 4, "two fills + two rims, got {found:?}");
        assert!(found.iter().all(|r| r.rect.width() >= 50.0 && r.rect.height() >= 52.0));
        assert!(found[0].rect.max.x < found[2].rect.min.x, "group capsules overlap");
    }

    #[test]
    fn section_card_receives_a_real_click_after_popup_and_grid_sizing() {
        let ctx = egui::Context::default();
        // `section_card` paints Plush/Tabler fallbacks and Epilogue semibold.
        rustudio_engine::ti::install(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 360.0));
        let popup_id = Id::new("test_visible_section_popup");
        let anchor = Rect::from_min_size(Pos2::new(20.0, 20.0), Vec2::new(120.0, 32.0));
        let mut rects = [Pos2::ZERO; 6];
        let mut picked = None;
        let mut anchor_clicked = false;
        let mut press_origin = None;
        for frame in 0..7u32 {
            let mut events = Vec::new();
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            match frame {
                // Frame 0 registers the root widget's hit-test geometry, just
                // as UiShots' 30 warm-up frames do before its first click.
                1 => {
                    events.push(egui::Event::PointerMoved(anchor.center()));
                    events.push(button(anchor.center(), true));
                }
                // Frame 2 opens and sizes the Popup Area and its Grid; frame 3
                // records their first visible layout, as in `UiShots`.
                2 => events.push(button(anchor.center(), false)),
                4 => {
                    assert!(anchor_clicked, "registered anchor did not receive its real click");
                    assert!(egui::Popup::is_id_open(&ctx, popup_id), "popup closed before card press");
                    assert!(rects.iter().all(|p| *p != Pos2::ZERO), "grid did not lay out every card: {rects:?}");
                    let p = rects[RibbonTab::Model as usize];
                    press_origin = Some(p);
                    events.push(egui::Event::PointerMoved(p));
                    events.push(button(p, true));
                }
                5 => events.push(button(press_origin.expect("card press origin"), false)),
                _ => {}
            }
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(100.0 + frame as f64 / 60.0),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = ui.allocate_rect(anchor, Sense::click());
                    anchor_clicked |= response.clicked();
                    egui::Popup::menu(&response).id(popup_id).show(|ui| {
                        egui::Grid::new("test_visible_sections_grid").num_columns(3).show(ui, |ui| {
                            for (i, tab) in RibbonTab::ALL.into_iter().enumerate() {
                                let card = section_card(ui, tab, tab == RibbonTab::Home, 1.0, 90.0);
                                rects[tab as usize] = card.rect.center();
                                if card.clicked() {
                                    picked = Some(tab);
                                    ui.close();
                                }
                                if i % 3 == 2 {
                                    ui.end_row();
                                }
                            }
                        });
                    });
                },
            )
            .drop_without_applying_deltas();
        }
        assert_eq!(picked, Some(RibbonTab::Model));
        assert!(!egui::Popup::is_id_open(&ctx, popup_id));
    }

    #[test]
    fn every_section_and_app_menu_icon_is_bundled() {
        for tab in RibbonTab::ALL {
            assert!(rustudio_engine::ti::has(section_icon(tab)), "missing section icon for {tab:?}");
        }
        for icon in ["folder", "edit", "eye", "puzzle", "player-play", "layout-grid", "help", "settings", "chevron-up"] {
            assert!(rustudio_engine::ti::has(icon), "missing compact chrome icon {icon}");
        }
    }

    /// Every icon the top row and the ribbon name exists in the bundled set.
    #[test]
    fn icons_exist() {
        let all = include_str!("studio_ribbon.rs");
        // (the code above this test module, not the test's own strings)
        let src = &all[..all.find("#[cfg(test)]").unwrap_or(all.len())];
        // The precision cards live in precision_ui.rs — scan them too so a
        // renamed Tabler icon fails here instead of on a phone.
        let cards = include_str!("precision_ui.rs");
        let cards = &cards[..cards.find("#[cfg(test)]").unwrap_or(cards.len())];
        let quoted: Vec<&str> = src.split('"').chain(cards.split('"')).collect();
        let mut missing = Vec::new();
        for w in quoted.windows(2) {
            let calls = ["rb(ui, ", "top_icon(ui, ", "class_menu_button(ui, ", "class_split_button(ui, ", "rb_class(ui, ", "ribbon_button(ui, "];
            if calls.iter().any(|p| w[0].ends_with(p)) && !rustudio_engine::ti::has(w[1]) {
                missing.push(w[1]);
            }
        }
        for i in ["pointer", "arrows-move", "resize", "rotate-clockwise-2", "user", "chevron-down", "rotate", "check"] {
            if !rustudio_engine::ti::has(i) {
                missing.push(i);
            }
        }
        assert!(missing.is_empty(), "icons not in Tabler: {missing:?}");
    }
}

/// Applies Roblox Studio visible defaults to newly inserted GUI objects
/// (200x50 for text objects, 100x100 for frames/images/containers).
fn apply_gui_visible_defaults(doc: &mut rustudio_core::doc::Document, r: rbx_dom_weak::types::Ref, class: &str) {
    use rbx_dom_weak::types::{Color3, UDim, UDim2, Variant};
    use rbx_dom_weak::ustr;
    let size = match class {
        "TextLabel" | "TextButton" | "TextBox" => Some((200, 50)),
        "Frame" | "ImageLabel" | "ImageButton" | "ScrollingFrame" | "CanvasGroup" | "ViewportFrame" | "VideoFrame" => Some((100, 100)),
        _ => None,
    };
    let Some((w, h)) = size else { return };
    if let Some(inst) = doc.dom.get_by_ref_mut(r) {
        if !inst.properties.contains_key(&ustr("Size")) {
            inst.properties.insert(ustr("Size"), Variant::UDim2(UDim2::new(UDim::new(0.0, w), UDim::new(0.0, h))));
        }
        if !inst.properties.contains_key(&ustr("BackgroundColor3")) {
            inst.properties.insert(ustr("BackgroundColor3"), Variant::Color3(Color3::new(1.0, 1.0, 1.0)));
        }
    }
}
