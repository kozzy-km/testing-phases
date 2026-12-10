//! Studio's top row (run type, Play / Pause / Stop, the ribbon tabs, the
//! account) and the ribbon tabs' buttons, as in an offline Studio
//! (checks/ui/studio/ribbon-*.png).

use egui::{Color32, Id, Rect, Sense, Vec2};

use crate::app::{Editor, Tool};
use crate::studio_ui::{run_type_key, tab_rect_key, RibbonTab, RunType};
use crate::studio_ui::theme;

/// The dragger settings drop-down's popup id (the `dragger_menu` action opens it).
pub(crate) const DRAGGER_MENU_ID: &str = "dragger_menu";
/// Model > Constraint drop-down's popup id (the `constraint_menu` action opens it).
pub(crate) const CONSTRAINT_MENU_ID: &str = "constraint_menu";

fn divider(ui: &mut egui::Ui) {
    let pal = theme::current();
    ui.add_space(4.0);
    let (r, _) = ui.allocate_exact_size(Vec2::new(1.0, 46.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, pal.divider);
    ui.add_space(4.0);
}

/// Studio's ribbon button: a 24-px icon over an 11-px label.
pub fn ribbon_button(ui: &mut egui::Ui, icon: &str, label: &str, active: bool, enabled: bool) -> egui::Response {
    let pal = theme::current();
    let label_cow = rustudio_core::i18n::t(label);
    let label = label_cow.as_ref();
    let font = egui::FontId::proportional(11.5);
    let tw = ui.fonts_mut(|f| f.layout_no_wrap(label.into(), font.clone(), pal.text).size().x);
    let w = (tw + 10.0).max(48.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 50.0), sense);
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
        p.rect_filled(pill_r, 6.0, crate::motion::fade(pal.tab_active, active_t));
        p.rect_stroke(
            pill_r,
            6.0,
            egui::Stroke::new(1.0, crate::motion::fade(pal.border_strong, active_t)),
            egui::StrokeKind::Inside,
        );
    }
    if enabled && hover_t > 0.01 {
        p.rect_filled(pill_r, 6.0, crate::motion::fade(pal.hover, hover_t));
    }
    // Press bloom, so a tap is visible even on a theme where `hover` is subtle.
    if press_t > 0.01 {
        p.rect_filled(pill_r, 6.0, crate::motion::fade(pal.accent_hero, 0.16 * press_t));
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
    let (r, resp) = ui.allocate_exact_size(Vec2::new(28.0, 24.0), sense);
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
            p.rect_filled(plate, 6.0, crate::motion::fade(pal.hover, h));
            if h > 0.35 {
                p.rect_stroke(
                    plate,
                    6.0,
                    egui::Stroke::new(1.0, crate::motion::fade(pal.border_strong, (h - 0.35) / 0.65)),
                    egui::StrokeKind::Inside,
                );
            }
        }
        // Pressed: an accent tint blooms behind the glyph and fades back out.
        if a > 0.0 {
            p.rect_filled(r, 6.0, crate::motion::fade(pal.accent_soft, a));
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
    let (r, resp) = ui.allocate_exact_size(Vec2::new(crate::top_cluster::ICON_W, 24.0), sense);
    let p = ui.painter().clone();
    if enabled {
        let h = crate::motion::hover(ui.ctx(), resp.id.with("ruppy_h"), resp.hovered());
        let down = resp.is_pointer_button_down_on();
        let a = crate::motion::press(ui.ctx(), resp.id.with("ruppy_p"), down);
        // Resting: a whisper of periwinkle and a thin accent ring.
        p.rect_filled(r.shrink(0.5), 6.0, with_alpha(pal.accent_hero, 0.10 + 0.14 * h));
        p.rect_stroke(
            r.shrink(0.5),
            6.0,
            egui::Stroke::new(1.2, with_alpha(pal.accent_hero, 0.42 + 0.48 * h)),
            egui::StrokeKind::Inside,
        );
        if h > 0.0 {
            let plate = crate::motion::lift(r, h, 1.5);
            p.rect_filled(plate, 6.0, crate::motion::fade(pal.hover, h * 0.7));
            p.rect_stroke(
                plate,
                6.0,
                egui::Stroke::new(1.0, crate::motion::fade(pal.border_strong, (h - 0.35).max(0.0) / 0.65)),
                egui::StrokeKind::Inside,
            );
        }
        if a > 0.0 {
            p.rect_filled(r, 6.0, crate::motion::fade(pal.accent_soft, a));
        }
        let icon_r = crate::motion::scale(r.shrink2(Vec2::new(3.0, 1.5)), crate::motion::press_scale(a));
        crate::ruppy::paint(&p, icon_r);
    } else {
        p.rect_stroke(r.shrink(0.5), 6.0, egui::Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
        crate::ruppy::paint(&p, r.shrink2(Vec2::new(3.0, 1.5)));
        p.rect_filled(r, 6.0, crate::motion::fade(pal.bar, 0.55));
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
    /// Under the menus: run type, Play / Pause / Stop, the ribbon tabs in
    /// the middle, the account at the right (Studio's layout).
    pub fn studio_top_row(&mut self, ui: &mut egui::Ui) {
        let pal = theme::current();
        let mode = self.game.play.as_ref().map(|p| p.mode);
        let full = ui.max_rect();
        let mut chosen: Option<crate::top_cluster::TopAction> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(4.0, 0.0);
            let mut picked = None;
            let resp = egui::ComboBox::from_id_salt("run_type")
                .width(80.0)
                .selected_text(rustudio_core::i18n::t(self.ui.run_type.label()))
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
            let key = match self.ui.run_type {
                RunType::Test => " (F5)",
                RunType::Run => " (F8)",
                _ => "",
            };
            let tip = format!("{}{key}", rustudio_core::i18n::t(self.ui.run_type.label()));
            let resp = top_icon(ui, "player-play-filled", pal.accent, mode.is_none()).on_hover_text(tip);
            self.ui_rects.insert("test.play", resp.rect);
            if mode.is_none() && resp.clicked() {
                self.start_run(self.ui.run_type);
            }
            let resp = top_icon(ui, "player-pause-filled", pal.text, false).on_hover_text(format!("{}: {}", rustudio_core::i18n::t("Pause"), rustudio_core::i18n::t("not in RForge yet")));
            self.ui_rects.insert("test.pause", resp.rect);
            let resp = top_icon(ui, "player-stop-filled", pal.danger, mode.is_some())
                .on_hover_text(rustudio_core::i18n::t("Stop (Shift+F5)"));
            self.ui_rects.insert("test.stop", resp.rect);
            if mode.is_some() && resp.clicked() {
                self.stop_play();
            }
            let dev_emul = rustudio_engine::gui::Gui::device_emulator_enabled();
            let dev_enabled = mode.is_none();
            let dev_color = if dev_emul && dev_enabled { pal.accent } else { pal.text };
            let dev_resp = top_icon(ui, "device-mobile", dev_color, dev_enabled).on_hover_text(
                if dev_emul {
                    rustudio_core::i18n::t("Device Emulator: On (click to disable)")
                } else {
                    rustudio_core::i18n::t("Device Emulator: Preview mobile & desktop screen sizes")
                },
            );
            if dev_emul && dev_enabled {
                ui.painter().rect_stroke(
                    dev_resp.rect,
                    4.0,
                    egui::Stroke::new(1.5, pal.accent),
                    egui::StrokeKind::Inside,
                );
            }
            self.ui_rects.insert("test.device_simulator", dev_resp.rect);
            if dev_enabled && dev_resp.clicked() {
                rustudio_engine::gui::Gui::toggle_device_emulator();
            }
            let pm_enabled = mode.is_none();
            let pm_color = if self.plugin_mode && pm_enabled { pal.accent } else { pal.text };
            let pm_resp = top_icon(ui, "arrows-maximize", pm_color, pm_enabled).on_hover_text(
                if self.plugin_mode {
                    rustudio_core::i18n::t("Plugin Mode: On (click to return to Studio GUI)")
                } else {
                    rustudio_core::i18n::t("Plugin Mode: Fullscreen viewport & plugins (hides Studio GUI)")
                },
            );
            if self.plugin_mode && pm_enabled {
                ui.painter().rect_stroke(
                    pm_resp.rect,
                    4.0,
                    egui::Stroke::new(1.5, pal.accent),
                    egui::StrokeKind::Inside,
                );
            }
            self.ui_rects.insert("test.plugin_mode", pm_resp.rect);
            if pm_enabled && pm_resp.clicked() {
                self.plugin_mode = !self.plugin_mode;
            }

            // The right-hand cluster is planned *before* anything is placed:
            // it takes the points actually left after the run controls and the
            // tabs, and folds what does not fit into an overflow menu. The tabs
            // then reserve its real width instead of a hard-coded 360, which is
            // what used to let the two overlap (src/top_cluster.rs).
            let cluster = self.top_cluster_items();
            let left_x = ui.cursor().min.x;
            let base_min_left = (full.min.x + 190.0).max(left_x + 4.0);
            let prefer_tab = if full.width() < 1150.0 { 60.0 } else { 80.0 };
            let budget = full.max.x
                - base_min_left
                - (prefer_tab * 6.0 + 36.0)
                - crate::top_cluster::EDGE;
            let plan = crate::top_cluster::fit(budget, cluster.len());
            let max_right = full.max.x - plan.width - crate::top_cluster::EDGE;

            // The tabs, centred like Studio's, and narrowed if the row is tight
            // so they still fit between the run controls and the cluster.
            let region = (max_right - base_min_left).max(0.0);
            let tab_w = prefer_tab.min(((region - 36.0) / 6.0).max(24.0));
            let tabs_total = tab_w * 6.0 + 36.0;
            let ideal_x0 = full.center().x - tab_w * 7.0 / 2.0;
            let min_left = if cfg!(target_os = "android") {
                // Make room for Android quick-action buttons when width permits,
                // without ever pushing the ribbon tabs into the right-side buttons.
                let desired = left_x + 172.0;
                desired.min((max_right - tabs_total).max(base_min_left)).max(base_min_left)
            } else {
                base_min_left
            };
            let x0 = ideal_x0.min(max_right - tabs_total).max(min_left);

            // Android quick-action strip (Undo, Redo, Duplicate, Delete, Teleport/Focus)
            // strictly bounded to [left_x, x0 - 8] with horizontal scroll fallback so it
            // never overlaps tabs or breaks on large UI scales or small screens.
            if cfg!(target_os = "android") {
                let avail = (x0 - left_x - 8.0).max(0.0);
                if avail >= 28.0 {
                    let has_sel = !self.game.doc.selection.is_empty();
                    let can_undo = mode.is_none() && self.game.doc.can_undo().is_some();
                    let can_redo = mode.is_none() && self.game.doc.can_redo().is_some();
                    let can_edit_sel = mode.is_none() && has_sel;
                    let mut do_undo = false;
                    let mut do_redo = false;
                    let mut do_dup = false;
                    let mut do_del = false;
                    let mut do_focus = false;

                    ui.allocate_ui_with_layout(
                        Vec2::new(avail, 24.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                            egui::ScrollArea::horizontal()
                                .id_salt("android_top_quick_actions")
                                .max_width(avail)
                                .max_height(24.0)
                                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing = egui::vec2(2.0, 0.0);
                                        let (dr, _) = ui.allocate_exact_size(Vec2::new(1.0, 16.0), Sense::hover());
                                        ui.painter().rect_filled(dr, 0.0, pal.divider);
                                        ui.add_space(4.0);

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
                                        if top_icon(ui, "copy", pal.text, can_edit_sel)
                                            .on_hover_text(rustudio_core::i18n::t("Duplicate (Ctrl+D)"))
                                            .clicked()
                                            && can_edit_sel
                                        {
                                            do_dup = true;
                                        }
                                        if top_icon(ui, "trash", pal.danger, can_edit_sel)
                                            .on_hover_text(rustudio_core::i18n::t("Delete (Del)"))
                                            .clicked()
                                            && can_edit_sel
                                        {
                                            do_del = true;
                                        }
                                        if top_icon(ui, "focus-2", pal.accent, has_sel)
                                            .on_hover_text(rustudio_core::i18n::t("Teleport Camera to Selection (F)"))
                                            .clicked()
                                            && has_sel
                                        {
                                            do_focus = true;
                                        }
                                    });
                                });
                        },
                    );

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
            }
            let y = ui.min_rect().min.y;
            // One active pill that slides between tabs instead of jumping.
            let active_idx = RibbonTab::ALL.iter().position(|t| *t == self.ui.tab).unwrap_or(0);
            let pill_target = x0 + active_idx as f32 * tab_w;
            let pill_x = crate::motion::value(
                ui.ctx(),
                egui::Id::new("ribbon_active_pill"),
                pill_target,
                crate::motion::CARD,
            );
            // The pill sliding between tabs is a UI-only animation: let the 3D
            // viewport reuse its cached texture while it travels.
            if (pill_x - pill_target).abs() > 0.5 {
                crate::motion::mark_ui_anim(ui.ctx());
            }
            // Everything the strip draws is clipped to its own region, so even
            // a row too narrow for six tabs cannot spill onto the cluster.
            let tab_p = ui.painter().with_clip_rect(Rect::from_min_max(
                egui::pos2(min_left, full.min.y),
                egui::pos2(max_right, full.max.y),
            ));
            let pill = Rect::from_min_size(egui::pos2(pill_x, y), egui::vec2(tab_w - 4.0, 24.0));
            tab_p.rect_filled(pill, 6.0, pal.tab_active);
            tab_p.rect_stroke(pill, 6.0, egui::Stroke::new(1.0, pal.border_strong), egui::StrokeKind::Inside);
            // A soft top light on the pill, so it reads as a raised pillow
            // rather than a flat fill.
            tab_p.hline(
                (pill.min.x + 8.0)..=(pill.max.x - 8.0),
                pill.min.y + 1.5,
                egui::Stroke::new(1.5, crate::motion::fade(pal.accent_hero, 0.55)),
            );
            // Set while any tab's pop animation is still travelling, so the
            // 3D view reuses its cached texture instead of re-rendering.
            let mut tab_settling = false;
            for (i, t) in RibbonTab::ALL.into_iter().enumerate() {
                let r = Rect::from_min_size(egui::pos2(x0 + i as f32 * tab_w, y), egui::vec2(tab_w - 4.0, 24.0));
                let resp = ui.interact(r, egui::Id::new(("ribbon_tab", i)), Sense::click());
                let active = self.ui.tab == t;
                // The tab pops: its label swells with a soft spring on the
                // way in, settles back, and fades out when another tab wins.
                let on = crate::motion::spring_value(
                    ui.ctx(),
                    egui::Id::new(("ribbon_tab_pop", i)),
                    active,
                    crate::motion::CARD,
                );
                if (on - if active { 1.0 } else { 0.0 }).abs() > 0.02 {
                    tab_settling = true;
                }
                // Hover wash fades in over the sliding pill.
                let h = crate::motion::hover(ui.ctx(), resp.id.with("mv"), resp.hovered() && !active);
                if h > 0.0 {
                    tab_p.rect_filled(r, 6.0, crate::motion::fade(pal.tab_hover, h));
                }
                let col = crate::motion::mix(pal.text_muted, pal.text, on.max(h * 0.6));
                // The spring overshoots a touch past 1; that is the pop.
                let font = egui::FontId::proportional(12.4 + 1.6 * on.max(0.0));
                let lifted = r.center() - egui::Vec2::new(0.0, 0.8 * on.max(0.0));
                tab_p.text(lifted, egui::Align2::CENTER_CENTER, rustudio_core::i18n::t(t.label()), font, col);
                self.ui_rects.insert(tab_rect_key(t), r);
                if resp.clicked() {
                    self.ui.tab = t;
                }
            }
            if tab_settling {
                crate::motion::mark_ui_anim(ui.ctx());
            }
            let plus = Rect::from_min_size(egui::pos2(x0 + 6.0 * tab_w + 26.0, y), egui::vec2(24.0, 24.0));
            let font = egui::FontId::proportional(15.0);
            tab_p.text(plus.center(), egui::Align2::CENTER_CENTER, "+", font, pal.text_muted);
            ui.interact(plus, egui::Id::new("ribbon_tab_add"), Sense::hover())
                .on_hover_text(format!("{}: {}", rustudio_core::i18n::t("Custom tabs"), rustudio_core::i18n::t("not in RForge yet")));

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(crate::top_cluster::GAP, 0.0);
                // The account never folds away: it is how you sign in.
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(crate::top_cluster::AVATAR_W), Sense::click());
                self.paint_account_avatar(ui, r);
                self.ui_rects.insert("account", r);
                let resp = resp.on_hover_text(self.game.account.status_short());
                if resp.clicked() {
                    self.toggle_account_popover();
                    self.game.account.adding = false;
                }

                // The actions that fit, most important nearest the account.
                let first = plan.start(cluster.len());
                for item in cluster[first..].iter().rev() {
                    let resp = cluster_icon(ui, item);
                    self.register_cluster_rect(item.action, resp.rect);
                    if resp.clicked() && item.enabled {
                        chosen = Some(item.action);
                    }
                }

                // Everything else, behind one button of the same size.
                if plan.overflow {
                    let hidden = &cluster[..first];
                    let badge = hidden.iter().map(|i| i.badge).sum::<usize>();
                    let more = cluster_more_icon(ui, badge, &rustudio_core::i18n::t("More actions"));
                    // A folded File Sync or Ruppy still anchors to
                    // this button, so the menu never hides a working panel.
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
        });
        if let Some(action) = chosen {
            self.run_top_action(action, ui.ctx());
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
        let share_tip = if self.game.doc.cloud.is_some() {
            rustudio_core::i18n::t("Copy Roblox Experience link")
        } else {
            rustudio_core::i18n::t("Share / Collaborate")
        };
        vec![
            Item {
                enabled: false,
                ..Item::new(
                    TopAction::Notifications,
                    format!("{}: {}", rustudio_core::i18n::t("Notifications"), rustudio_core::i18n::t("not in RForge yet")),
                )
            },
            Item::new(TopAction::ShareLink, share_tip),
            Item::new(TopAction::SendToPc, rustudio_core::i18n::t("Send to PC (QR)")),
            Item::new(TopAction::ShareFile, rustudio_core::i18n::t("Share file…")),
            Item::new(TopAction::Collaborate, tc),
            // Ruppy is the special one: no status dot or count, the art carries it.
            Item::new(TopAction::Ruppy, rustudio_core::i18n::t("Ruppy AI — coming soon")),
            Item {
                dot: Some(fs_col),
                badge: fs_waiting,
                ..Item::new(TopAction::FileSync, format!("File Sync: {fs_text}"))
            },
        ]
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
            TopAction::ShareFile => self.handoff.share_file(&self.game.doc),
            TopAction::Collaborate => self.cloud.live_collaborators_open = true,
            TopAction::Ruppy => self.ruppy.open = !self.ruppy.open,
            TopAction::FileSync => self.file_sync.popover = !self.file_sync.popover,
        }
    }

    fn ribbon_tools(&mut self, ui: &mut egui::Ui, act: &mut Option<String>) {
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
        divider(ui);
        self.movement_mode_button(ui);
        self.snap_widget(ui);
        divider(ui);
    }

    /// The selected ribbon tab's buttons, grouped with dividers like Studio's.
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
            match self.ui.tab {
                RibbonTab::Home => {
                    self.ribbon_tools(ui, a);
                    self.part_button(ui, a);
                    let terrain_on = self.action_state("terrain_editor").1 == Some(true);
                    self.rb(ui, "mountain", "Terrain", "terrain_editor", terrain_on, a);
                    let char_on = self.action_state("character").1 == Some(true);
                    let r = self.rb(ui, "user-plus", "Character", "character", char_on, a);
                    self.ui_rects.insert("home.character", r);
                    self.rb(ui, "app-window", "GUI", "gui", false, a);
                    self.rb(ui, "file-code", "Script", "script", false, a);
                    self.import_button(ui, a);
                    divider(ui);
                    self.material_quick_button(ui, a);
                    self.color_quick_button(ui);
                    self.rb(ui, "box-multiple", "Group", "group", false, a);
                    let lock = self.action_state("lock").1 == Some(true);
                    self.rb(ui, "lock", "Lock", "lock", lock, a);
                    let anchored = self.action_state("anchor").1 == Some(true);
                    let r = self.rb(ui, "anchor", "Anchor", "anchor", anchored, a);
                    self.ui_rects.insert("home.anchor", r);
                    divider(ui);
                    let e = self.ui.panels_open.contains("Explorer");
                    self.rb(ui, "list-tree", "Explorer", "panel_explorer", e, a);
                    let p = self.ui.panels_open.contains("Properties");
                    self.rb(ui, "list-details", "Properties", "panel_properties", p, a);
                    let tb_on = self.action_state("toolbox").1 == Some(true);
                    self.rb(ui, "tools", "Toolbox", "toolbox", tb_on, a);
                    self.rb(ui, "folders", "Assets", "asset_manager", false, a);
                }
                RibbonTab::Model => {
                    self.ribbon_tools(ui, a);
                    let pivot_on = self.action_state("pivot").1 == Some(true);
                    self.rb(ui, "focus-centered", "Pivot", "pivot", pivot_on, a);
                    self.rb(ui, "restore", "Reset", "pivot_reset", false, a);
                    divider(ui);
                    self.part_button(ui, a);
                    let fx = ["ParticleEmitter", "Beam", "Trail", "Fire", "Smoke", "Sparkles", "Highlight"];
                    self.class_menu_button(ui, "sparkles", "Effect", "effect", &fx, a);
                    divider(ui);
                    self.attachment_button(ui, a);
                    self.constraint_button(ui, a);
                    let weld_on = self.action_state("weld").1 == Some(true);
                    self.rb(ui, "link-plus", "Weld", "weld", weld_on, a);
                    divider(ui);
                    self.material_quick_button(ui, a);
                    self.color_quick_button(ui);
                    let tex = ["Texture", "Decal", "SurfaceAppearance"];
                    self.class_menu_button(ui, "photo", "Texture", "texture_tool", &tex, a);
                    self.rb(ui, "box-multiple", "Group", "group", false, a);
                    let lock = self.action_state("lock").1 == Some(true);
                    self.rb(ui, "lock", "Lock", "lock", lock, a);
                    let anchored = self.action_state("anchor").1 == Some(true);
                    self.rb(ui, "anchor", "Anchor", "anchor", anchored, a);
                    divider(ui);
                    let align_on = self.action_state("align").1 == Some(true);
                    self.rb(ui, "layout-align-center", "Align", "align", align_on, a);
                }
                RibbonTab::Avatar => {
                    self.ribbon_tools(ui, a);
                    let open = self.ui.panels_open.contains("Avatar Settings");
                    let r = self.rb(ui, "user-cog", "Settings", "avatar_settings", open, a);
                    self.ui_rects.insert("avatar.settings", r);
                    divider(ui);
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
                    divider(ui);
                    let clip_on = self.action_state("clip_editor").1 == Some(true);
                    self.rb(ui, "movie", "Clip Editor", "clip_editor", clip_on, a);
                    let graph_on = self.action_state("graph_editor").1 == Some(true);
                    self.rb(ui, "chart-line", "Graph Editor", "graph_editor", graph_on, a);
                    let ruanim_on = self.action_state("ru_animator").1 == Some(true);
                    self.rb(ui, "sparkles", "RuANIMATOR", "ru_animator", ruanim_on, a);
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
                    divider(ui);
                    let ap = ["UICorner", "UIStroke", "UIShadow", "UIGradient", "UIPadding", "UIScale", "UIBlur"];
                    self.class_menu_button(ui, "border-corner-rounded", "Appearance", "ui_appearance", &ap, a);
                    let la = ["UIListLayout", "UIGridLayout", "UIPageLayout", "UITableLayout", "UIFlexItem"];
                    self.class_menu_button(ui, "layout-list", "Layout", "ui_layout", &la, a);
                    let co = ["UIAspectRatioConstraint", "UISizeConstraint", "UITextSizeConstraint"];
                    self.class_menu_button(ui, "aspect-ratio", "Constraint", "ui_constraint", &co, a);
                    let st = ["StyleSheet", "StyleRule", "StyleLink", "StyleDerive", "StyleQuery"];
                    self.class_menu_button(ui, "palette", "Styling", "ui_styling", &st, a);
                    divider(ui);
                    self.ui_anchor_button(ui);
                    divider(ui);
                    // The Interactive mode tool: only the UI tab owns it —
                    // the StarterGui is live while it is on (drag
                    // ScrollingFrames, press buttons, type in TextBoxes);
                    // the 2D editing overlay pauses too.
                    let inter_on = self.action_state("tool_interact").1 == Some(true);
                    let r = self.rb(ui, "hand-click", "Interact", "tool_interact", inter_on, a);
                    self.ui_rects.insert("tool_interact", r);
                    self.hud.toolbar_buttons += 1;
                    divider(ui);
                    let style_on = self.action_state("style_editor").1 == Some(true);
                    self.rb(ui, "brush", "Style Editor", "style_editor", style_on, a);
                }
                RibbonTab::Script => {
                    self.rb(ui, "chevron-left", "Back", "script_back", false, a);
                    self.rb(ui, "chevron-right", "Fwd", "script_fwd", false, a);
                    divider(ui);
                    self.rb(ui, "file-code", "Script", "script", false, a);
                    divider(ui);
                    self.rb(ui, "indent-increase", "Format", "format_document", false, a);
                    self.rb(ui, "search", "Find", "find_in_place", false, a);
                    self.rb(ui, "list-numbers", "Go to Line", "goto_line", false, a);
                    divider(ui);
                    self.rb(ui, "terminal-2", "Command", "command_bar", false, a);
                    let o = self.ui.panels_open.contains("Output");
                    self.rb(ui, "terminal", "Output", "panel_output", o, a);
                    divider(ui);
                    self.rb(ui, "point", "Breakpoints", "breakpoints", false, a);
                    self.rb(ui, "stack-2", "Call Stack", "call_stack", false, a);
                    self.rb(ui, "eye", "Watch", "watch", false, a);
                    divider(ui);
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
                    divider(ui);
                    self.plugins_ribbon(ui);
                }
            }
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
                    crate::motion::fade(theme::current().chrome, 1.0 - swap),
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
        let w = (tw + 10.0).max(48.0);
        let sense = if enabled { Sense::click() } else { Sense::hover() };
        let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 50.0), sense);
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
            p.rect_filled(pill_r, 6.0, crate::motion::fade(pal.tab_active, active_t));
            p.rect_stroke(
                pill_r,
                6.0,
                egui::Stroke::new(1.0, crate::motion::fade(pal.border_strong, active_t)),
                egui::StrokeKind::Inside,
            );
        }
        if enabled && hover_t > 0.01 {
            p.rect_filled(pill_r, 6.0, crate::motion::fade(pal.hover, hover_t * (1.0 - active_t)));
        }
        if press_t > 0.01 {
            p.rect_filled(pill_r, 6.0, crate::motion::fade(pal.accent_soft, press_t * 0.8));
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
            ui.painter().rect_filled(arrow_rect, 4.0, pal.hover);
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
                        ui.painter().rect_filled(row_r, 4.0, pal.hover);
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
        let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 50.0), sense);
        let p = ui.painter();
        if enabled && resp.hovered() {
            p.rect_filled(r, 6.0, pal.hover);
        }
        let content_cx = r.left() + (r.width() - chev_w) * 0.5;
        let icon_r = Rect::from_center_size(egui::pos2(content_cx, r.center().y - 8.0), Vec2::splat(24.0));
        let icon_color = ribbon_icon_color(icon, &pal);
        let icon_color = if enabled { icon_color } else { icon_color.gamma_multiply(0.55) };
        crate::plush::paint(p, icon_r, icon, icon_color);
        let text_col = if enabled { pal.text } else { pal.text_dim };
        p.text(egui::pos2(content_cx, r.max.y - 7.0), egui::Align2::CENTER_CENTER, label, font, text_col);
        let chev_col = if enabled { pal.text_muted } else { pal.text_dim };
        let chev = Rect::from_center_size(egui::pos2(r.right() - chev_w * 0.5, r.center().y - 4.0), Vec2::splat(11.0));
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
                        ui.painter().rect_filled(row_r, 4.0, pal.hover);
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
        ui.painter().rect_filled(r, 6.0, pal.input_bg);
        ui.painter().rect_stroke(r, 6.0, egui::Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
        for (i, (label, physical)) in [("Geometric", false), ("Physical", true)].into_iter().enumerate() {
            let half = Rect::from_min_size(r.min + Vec2::new(i as f32 * r.width() / 2.0, 0.0), Vec2::new(r.width() / 2.0, r.height()));
            let resp = ui.interact(half, egui::Id::new(("dragger_mode", i)), Sense::click());
            self.ui_rects.insert(if physical { "dragger.physical" } else { "dragger.geometric" }, half);
            let on = self.physical_drag == physical;
            if on {
                ui.painter().rect_filled(half.shrink(2.0), 4.0, pal.tab_active);
                ui.painter().rect_stroke(half.shrink(2.0), 4.0, egui::Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
            } else if resp.hovered() {
                ui.painter().rect_filled(half.shrink(2.0), 4.0, pal.hover);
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
    /// Every icon the top row and the ribbon name exists in the bundled set.
    #[test]
    fn icons_exist() {
        let all = include_str!("studio_ribbon.rs");
        // (the code above this test module, not the test's own strings)
        let src = &all[..all.find("#[cfg(test)]").unwrap_or(all.len())];
        let quoted: Vec<&str> = src.split('"').collect();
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
