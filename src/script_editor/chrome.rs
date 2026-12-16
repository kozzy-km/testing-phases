//! Responsive Script Editor chrome: document tabs, split Run transport,
//! overflow menus and the reference-style status bar.
//!
//! Interactive hit rects are intentionally larger than — and independent of —
//! the square glyph boxes painted inside them. That separation is what keeps
//! phone icons round instead of stretching a glyph to fill a wide button.

use std::time::Instant;

use egui::{Color32, Context, FontId, Id, Rect, RichText, Sense, Stroke, Vec2};
use rbx_dom_weak::types::{Ref, Variant};

use super::run::RunRequest;
use super::{Editor, ScriptBuf};
use crate::studio_ui::theme::{self, ThemePalette};

#[derive(Clone, Copy, Debug)]
pub(super) enum ScriptChrome {
    Docked,
    Maximized,
    Travelling { fullscreen: f32 },
}

impl ScriptChrome {
    pub fn fullscreen(self) -> f32 {
        match self {
            Self::Docked => 0.0,
            Self::Maximized => 1.0,
            Self::Travelling { fullscreen } => fullscreen.clamp(0.0, 1.0),
        }
    }

    fn settled_fullscreen(self) -> bool {
        matches!(self, Self::Maximized)
    }

    fn travelling(self) -> bool {
        matches!(self, Self::Travelling { .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HistoryAction {
    Undo,
    Redo,
}

#[derive(Default)]
pub(super) struct ChromeAction {
    pub find: Option<bool>, // false = Find, true = Replace
    pub close_find: bool,
    pub format: bool,
    pub history: Option<HistoryAction>,
    pub run: Option<RunRequest>,
    pub play: bool,
    pub stop: bool,
    pub maximize: bool,
    pub portrait: bool,
    pub reload: bool,
    pub switch_to: Option<Ref>,
    pub close: Option<Ref>,
    pub new_script: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Undo,
    Redo,
    Run,
    Stop,
    Format,
    Find,
    Replace,
    More,
    Document,
    Console,
    Maximize,
}

#[derive(Clone, Copy)]
struct Placed {
    slot: Slot,
    rect: Rect,
    label: bool,
}

struct ToolbarLayout {
    placed: Vec<Placed>,
}

impl ToolbarLayout {
    fn get(&self, slot: Slot) -> Option<Placed> {
        self.placed.iter().copied().find(|p| p.slot == slot)
    }

    fn has(&self, slot: Slot) -> bool {
        self.get(slot).is_some()
    }
}

fn toolbar_layout(rect: Rect, touch: bool) -> ToolbarLayout {
    let w = rect.width();
    let roomy_touch = touch && w >= 320.0;
    let button_h = if roomy_touch { 44.0 } else if touch { 38.0 } else { 36.0 };
    let icon = if roomy_touch { 44.0 } else if touch { 38.0 } else { 34.0 };
    let pad = if w < 420.0 { 6.0 } else { 9.0 };
    let gap = 4.0;
    let wide = w >= 1_040.0;
    let find_label = w >= 820.0;
    let mut placed = Vec::new();
    let mut left = rect.left() + pad;
    let y = rect.center().y - button_h * 0.5;
    fn push_left(placed: &mut Vec<Placed>, left: &mut f32, y: f32, h: f32, gap: f32, slot: Slot, width: f32, label: bool) {
        let r = Rect::from_min_size(egui::pos2(*left, y), Vec2::new(width, h));
        placed.push(Placed { slot, rect: r, label });
        *left += width + gap;
    }
    if w >= if touch { 640.0 } else { 560.0 } {
        push_left(&mut placed, &mut left, y, button_h, gap, Slot::Undo, icon, false);
        push_left(&mut placed, &mut left, y, button_h, gap, Slot::Redo, icon, false);
        left += 9.0;
    }
    push_left(&mut placed, &mut left, y, button_h, gap, Slot::Run, if w >= 700.0 { 124.0 } else { 108.0 }, true);
    push_left(&mut placed, &mut left, y, button_h, gap, Slot::Stop, if wide { 78.0 } else { icon }, wide);
    if layout_has_undo(&placed) {
        left += 9.0;
    }
    if w >= 450.0 {
        push_left(&mut placed, &mut left, y, button_h, gap, Slot::Format, if wide { 96.0 } else { icon }, wide);
    }
    push_left(&mut placed, &mut left, y, button_h, gap, Slot::Find, if find_label { 80.0 } else { icon }, find_label);
    if w >= 620.0 {
        push_left(&mut placed, &mut left, y, button_h, gap, Slot::Replace, if wide { 96.0 } else { icon }, wide);
    }
    push_left(&mut placed, &mut left, y, button_h, gap, Slot::More, icon, false);

    let mut right = rect.right() - pad;
    fn push_right(placed: &mut Vec<Placed>, right: &mut f32, y: f32, h: f32, gap: f32, slot: Slot, width: f32, label: bool) {
        *right -= width;
        let r = Rect::from_min_size(egui::pos2(*right, y), Vec2::new(width, h));
        placed.push(Placed { slot, rect: r, label });
        *right -= gap;
    }
    push_right(&mut placed, &mut right, y, button_h, gap, Slot::Maximize, icon, false);
    if w >= if touch { 476.0 } else { 460.0 } {
        push_right(&mut placed, &mut right, y, button_h, gap, Slot::Document, if w >= 720.0 { 116.0 } else { icon }, w >= 720.0);
    }
    if w >= 430.0 {
        push_right(&mut placed, &mut right, y, button_h, gap, Slot::Console, icon, false);
    }
    ToolbarLayout { placed }
}

fn layout_has_undo(placed: &[Placed]) -> bool {
    placed.iter().any(|p| p.slot == Slot::Undo)
}

/// Always square and centred, even when the target is a wide labelled button.
pub(super) fn icon_box(target: Rect, glyph: f32) -> Rect {
    let side = glyph.min(target.width()).min(target.height()).max(0.0);
    Rect::from_center_size(target.center(), Vec2::splat(side))
}

fn popup_frame(pal: &ThemePalette) -> egui::Frame {
    egui::Frame::new()
        .fill(pal.popup_bg)
        .stroke(Stroke::new(1.0, pal.border_strong))
        .corner_radius(egui::CornerRadius::same(15))
        .inner_margin(egui::Margin::same(7))
        .shadow(egui::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: pal.overlay_scrim.gamma_multiply(0.55),
        })
}

fn menu_heading(ui: &mut egui::Ui, text: &str, pal: &ThemePalette) {
    ui.add_space(3.0);
    ui.label(RichText::new(text).size(9.5).strong().color(pal.text_dim));
    ui.add_space(2.0);
}

fn menu_action(
    ui: &mut egui::Ui,
    id: Id,
    icon: &str,
    title: &str,
    detail: &str,
    enabled: bool,
    width: f32,
) -> egui::Response {
    let pal = theme::current();
    let height = if detail.is_empty() { 36.0 } else { 48.0 };
    // Reserve layout without registering another interactive widget: the
    // explicit Id below exclusively owns hover, press and click.
    let (_, rect) = ui.allocate_space(Vec2::new(width, height));
    let response = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    let hover = enabled.then(|| crate::motion::hover(ui.ctx(), id.with("hover"), response.hovered())).unwrap_or(0.0);
    if hover > 0.001 {
        ui.painter().rect_filled(rect, egui::CornerRadius::same(10), crate::motion::mix(pal.pill_bg, pal.pill_hover, hover));
    }
    let color = if enabled { pal.accent_hover } else { pal.text_dim };
    crate::plush::paint(
        ui.painter(),
        Rect::from_center_size(egui::pos2(rect.left() + 20.0, rect.center().y), Vec2::splat(18.0)),
        icon,
        color,
    );
    let text_x = rect.left() + 39.0;
    if detail.is_empty() {
        ui.painter().text(
            egui::pos2(text_x, rect.center().y),
            egui::Align2::LEFT_CENTER,
            title,
            crate::display::medium(12.0),
            if enabled { pal.text } else { pal.text_dim },
        );
    } else {
        ui.painter().text(
            egui::pos2(text_x, rect.top() + 14.0),
            egui::Align2::LEFT_CENTER,
            title,
            crate::display::semibold(12.0),
            if enabled { pal.text } else { pal.text_dim },
        );
        ui.painter().text(
            egui::pos2(text_x, rect.top() + 33.0),
            egui::Align2::LEFT_CENTER,
            detail,
            crate::display::regular(10.0),
            pal.text_dim,
        );
    }
    if enabled { response } else { response.on_disabled_hover_text(detail) }
}

fn menu_toggle(ui: &mut egui::Ui, title: &str, value: &mut bool, width: f32) -> bool {
    let pal = theme::current();
    let before = *value;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::click());
    let hover = crate::motion::hover(ui.ctx(), response.id.with("hover"), response.hovered());
    if hover > 0.001 {
        ui.painter().rect_filled(rect, egui::CornerRadius::same(9), crate::motion::mix(pal.pill_bg, pal.pill_hover, hover));
    }
    let check = Rect::from_center_size(egui::pos2(rect.left() + 17.0, rect.center().y), Vec2::splat(17.0));
    ui.painter().rect_filled(
        check,
        egui::CornerRadius::same(6),
        if *value { pal.accent } else { pal.checkbox_bg },
    );
    if *value {
        crate::plush::paint(ui.painter(), check.shrink(3.0), "check", pal.text_on_accent);
    }
    ui.painter().text(
        egui::pos2(rect.left() + 34.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        crate::display::medium(12.0),
        pal.text,
    );
    if response.clicked() {
        *value = !*value;
        ui.close();
    }
    before != *value
}

fn tool_button(
    ui: &mut egui::Ui,
    key: &'static str,
    placed: Placed,
    icon: &str,
    label: &str,
    active: bool,
    enabled: bool,
    tooltip: &str,
    ed: &mut Editor,
) -> egui::Response {
    let pal = theme::current();
    let id = Id::new(("script_tool", key));
    let response = ui.interact(placed.rect, id, if enabled { Sense::click() } else { Sense::hover() });
    let hover = enabled.then(|| crate::motion::hover(ui.ctx(), id.with("hover"), response.hovered())).unwrap_or(0.0);
    let press = enabled.then(|| crate::motion::press(ui.ctx(), id.with("press"), response.is_pointer_button_down_on())).unwrap_or(0.0);
    let draw = crate::motion::scale(crate::motion::lift(placed.rect, hover, 0.8), crate::motion::press_scale(press * 0.45));
    let base = if active { pal.selection } else { pal.pill_bg };
    let fill = crate::motion::mix(base, if active { pal.tab_active } else { pal.pill_hover }, hover);
    ui.painter().rect_filled(draw, egui::CornerRadius::same(11), if enabled { fill } else { fill.gamma_multiply(0.52) });
    if active || hover > 0.02 {
        ui.painter().rect_stroke(
            draw,
            egui::CornerRadius::same(11),
            Stroke::new(1.0, crate::motion::mix(pal.border_subtle, pal.accent, if active { 0.55 } else { hover * 0.25 })),
            egui::StrokeKind::Inside,
        );
    }
    let color = if !enabled {
        pal.text_dim.gamma_multiply(0.72)
    } else if active {
        pal.accent_hover
    } else {
        pal.text_muted
    };
    let glyph_center = if placed.label {
        egui::pos2(draw.left() + 19.0, draw.center().y)
    } else {
        draw.center()
    };
    crate::plush::paint(ui.painter(), Rect::from_center_size(glyph_center, Vec2::splat(18.0)), icon, color);
    if placed.label {
        let font = crate::display::semibold(12.0);
        let text_color = if enabled { pal.text } else { pal.text_dim };
        if key == "document" {
            let p = ui.painter();
            let available = draw.width() - 57.0;
            let measure = |s: &str| p.layout_no_wrap(s.to_string(), font.clone(), text_color).size().x;
            let text = crate::app::elide_middle(label, available.max(20.0), &measure);
            p.text(egui::pos2(draw.left() + 34.0, draw.center().y), egui::Align2::LEFT_CENTER, text, font, text_color);
            crate::plush::paint(
                &p,
                Rect::from_center_size(egui::pos2(draw.right() - 14.0, draw.center().y), Vec2::splat(13.0)),
                "chevron-down",
                pal.text_muted,
            );
        } else {
            ui.painter().text(
                egui::pos2(draw.left() + 34.0, draw.center().y),
                egui::Align2::LEFT_CENTER,
                label,
                font,
                text_color,
            );
        }
    }
    let rect_key = match key {
        "undo" => "script.undo",
        "redo" => "script.redo",
        "stop" => "script.stop",
        "format" => "script.format",
        "find" => "script.find",
        "replace" => "script.replace",
        "more" => "script.more",
        "document" => "script.document",
        "console.toggle" => "script.console.toggle",
        "maximize" => "script.maximize",
        _ => unreachable!("static Script Editor tool key"),
    };
    ed.ui_rects.insert(rect_key, placed.rect);
    if enabled { response.on_hover_text(tooltip) } else { response.on_disabled_hover_text(tooltip) }
}

fn history_state(ctx: &Context, editor_id: Id, buf: &mut ScriptBuf) -> (bool, bool) {
    if buf.history_text.as_deref() == Some(buf.text.as_str()) {
        return (buf.can_undo, buf.can_redo);
    }
    let Some(state) = egui::TextEdit::load_state(ctx, editor_id) else {
        buf.can_undo = false;
        buf.can_redo = false;
        buf.history_text = Some(buf.text.clone());
        return (false, false);
    };
    let range = state
        .cursor
        .char_range()
        .unwrap_or_else(|| egui::text::CCursorRange::one(egui::text::CCursor::new(0)));
    let current = (range, buf.text.clone());
    let undoer = state.undoer();
    buf.can_undo = undoer.has_undo(&current);
    buf.can_redo = undoer.has_redo(&current);
    buf.history_text = Some(buf.text.clone());
    (buf.can_undo, buf.can_redo)
}

fn split_run_button(
    ui: &mut egui::Ui,
    ed: &mut Editor,
    placed: Placed,
    enabled: bool,
    running: bool,
    has_selection: bool,
) -> (Option<RunRequest>, bool, egui::Response) {
    let pal = theme::current();
    let arrow_w = if placed.rect.height() >= 44.0 { 38.0 } else { 32.0 };
    let main_rect = Rect::from_min_size(placed.rect.min, Vec2::new(placed.rect.width() - arrow_w, placed.rect.height()));
    let arrow_rect = Rect::from_min_size(egui::pos2(placed.rect.right() - arrow_w, placed.rect.top()), Vec2::new(arrow_w, placed.rect.height()));
    let main = ui.interact(main_rect, Id::new("script_run_main"), if enabled { Sense::click() } else { Sense::hover() });
    let arrow = ui.interact(arrow_rect, Id::new("script_run_arrow"), if enabled { Sense::click() } else { Sense::hover() });
    let popup_id = Id::new("script_run_menu");
    let open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    let mh = enabled.then(|| crate::motion::hover(ui.ctx(), main.id.with("hover"), main.hovered())).unwrap_or(0.0);
    let ah = enabled.then(|| crate::motion::hover(ui.ctx(), arrow.id.with("hover"), arrow.hovered())).unwrap_or(0.0);
    let press = crate::motion::press(ui.ctx(), main.id.with("press"), main.is_pointer_button_down_on());
    let draw = crate::motion::scale(crate::motion::lift(placed.rect, mh.max(ah), 1.0), crate::motion::press_scale(press * 0.35));
    let accent = crate::motion::mix(pal.accent_hero, pal.accent_hover, (mh * 0.55 + ah * 0.35).clamp(0.0, 1.0));
    let fill = if enabled { accent } else { pal.pill_bg.gamma_multiply(0.65) };
    ui.painter().rect_filled(draw, egui::CornerRadius::same(12), fill);
    ui.painter().rect_stroke(
        draw,
        egui::CornerRadius::same(12),
        Stroke::new(1.0, if enabled { pal.accent_secondary.gamma_multiply(0.65) } else { pal.border_subtle }),
        egui::StrokeKind::Inside,
    );
    if ah > 0.01 || open {
        let hover_rect = Rect::from_min_max(egui::pos2(draw.right() - arrow_w, draw.top() + 3.0), draw.max - Vec2::new(3.0, 3.0));
        ui.painter().rect_filled(hover_rect, egui::CornerRadius::same(9), pal.text_on_accent.gamma_multiply(if enabled { 0.10 + ah * 0.08 } else { 0.03 }));
    }
    let ink = if enabled { pal.text_on_accent } else { pal.text_dim };
    if running {
        let phase = ui.ctx().input(|i| i.time as f32 * 5.0).sin() * 0.5 + 0.5;
        ui.painter().circle_filled(egui::pos2(draw.left() + 18.0, draw.center().y), 5.0, ink.gamma_multiply(0.55 + phase * 0.4));
    } else {
        crate::plush::paint(ui.painter(), Rect::from_center_size(egui::pos2(draw.left() + 18.0, draw.center().y), Vec2::splat(18.0)), "player-play", ink);
    }
    ui.painter().text(
        egui::pos2(draw.left() + 34.0, draw.center().y),
        egui::Align2::LEFT_CENTER,
        if running { "Running" } else { "Run" },
        crate::display::bold(12.0),
        ink,
    );
    ui.painter().line_segment(
        [egui::pos2(draw.right() - arrow_w, draw.top() + 9.0), egui::pos2(draw.right() - arrow_w, draw.bottom() - 9.0)],
        Stroke::new(1.0, ink.gamma_multiply(0.24)),
    );
    crate::plush::paint(
        ui.painter(),
        Rect::from_center_size(egui::pos2(draw.right() - arrow_w * 0.5, draw.center().y), Vec2::splat(14.0)),
        "chevron-down",
        ink,
    );
    ed.ui_rects.insert("script.run".into(), main_rect);
    ed.ui_rects.insert("script.run.menu".into(), arrow_rect);
    let main_tip = if running { "An isolated run is active — use Stop to cancel it" } else { "Run this script on a disposable copy · Ctrl+Enter" };
    let main = if enabled { main.on_hover_text(main_tip) } else { main.on_disabled_hover_text(main_tip) };
    let arrow = if enabled {
        arrow.on_hover_text("Run options — script, selection or full experience")
    } else {
        arrow.on_disabled_hover_text("Stop the current run before starting another")
    };
    let mut requested = None;
    let mut play_requested = false;
    let width = (ui.ctx().content_rect().width() - 20.0).clamp(260.0, 326.0);
    egui::Popup::menu(&arrow)
        .id(popup_id)
        .frame(popup_frame(&pal))
        .gap(6.0)
        .show(|ui| {
            menu_heading(ui, "THIS DOCUMENT", &pal);
            let run_script = menu_action(ui, Id::new("script_menu_run_script"), "player-play", "Run script", "Disposable copy · Console · Ctrl+Enter", enabled && !running, width - 14.0);
            ed.ui_rects.insert("script.run.menu.script".into(), run_script.rect);
            if run_script.clicked() {
                requested = Some(RunRequest::Script);
                ui.close();
            }
            let selection_tip = if has_selection { "Selected Luau · Ctrl+Shift+Enter · keeps line numbers" } else { "Select some Luau in the editor first" };
            let response = menu_action(ui, Id::new("script_menu_run_selection"), "braces", "Run selection", selection_tip, enabled && !running && has_selection, width - 14.0);
            ed.ui_rects.insert("script.run.menu.selection".into(), response.rect);
            if response.clicked() {
                requested = Some(RunRequest::Selection);
                ui.close();
            }
            ui.add_space(2.0);
            ui.separator();
            menu_heading(ui, "EXPERIENCE", &pal);
            let play = menu_action(ui, Id::new("script_menu_play"), "player-play", "Play experience", "Full Client + Server playtest · F5", enabled && !running, width - 14.0);
            ed.ui_rects.insert("script.run.menu.play".into(), play.rect);
            if play.clicked() {
                play_requested = true;
                ui.close();
            }
            ui.add_space(2.0);
            ui.label(RichText::new("Isolated Run is synchronous: waits, players and game loops need Play.").size(10.0).color(pal.text_dim));
            ed.ui_rects.insert("script.run.popup".into(), ui.min_rect());
        });
    let requested = if main.clicked() { Some(RunRequest::Script) } else { requested };
    (requested, play_requested, arrow)
}

fn header_preview(ed: &mut Editor, ui: &mut egui::Ui, row: Rect, opacity: f32) {
    let pal = theme::current();
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(row));
    child.set_clip_rect(row);
    child.set_opacity(opacity);
    let p = child.painter().clone();
    let compact = row.width() < 620.0;
    let logo = Rect::from_center_size(egui::pos2(row.left() + 24.0, row.center().y), Vec2::splat(28.0));
    crate::icons::paint_logo_tinted(&p, logo, pal.accent);
    if !compact {
        p.text(egui::pos2(logo.right() + 9.0, row.center().y), egui::Align2::LEFT_CENTER, "RForge", crate::display::extrabold(16.0), pal.text);
    }
    let avatar = Rect::from_center_size(egui::pos2(row.right() - 24.0, row.center().y), Vec2::splat(32.0));
    ed.paint_account_avatar(&child, avatar);
    if row.width() >= 700.0 {
        let doc = Rect::from_center_size(egui::pos2(row.center().x, row.center().y), Vec2::new(250.0, 34.0));
        p.rect_filled(doc, egui::CornerRadius::same(255), pal.pill_bg);
        let title = ed.game.doc.title.clone();
        p.text(doc.center(), egui::Align2::CENTER_CENTER, title, crate::display::semibold(12.0), pal.text_muted);
    }
}

fn fullscreen_tabs(
    ed: &mut Editor,
    ui: &mut egui::Ui,
    rect: Rect,
    active: Ref,
    interactive: bool,
    opacity: f32,
    action: &mut ChromeAction,
) {
    let pal = theme::current();
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    child.set_clip_rect(rect);
    child.set_opacity(opacity);
    let refs = if interactive { ordered_open_scripts(ed, active) } else { vec![active] };
    let height = rect.height();
    let plus_side = if cfg!(target_os = "android") { 44.0 } else { 40.0 };
    let available_tabs = (rect.width() - plus_side - 8.0).max(80.0);
    let active_memory = Id::new("script_fullscreen_active_document");
    let active_token = format!("{active:?}:{}:{available_tabs:.0}", refs.len());
    let reveal_active = interactive
        && ui.ctx().data(|d| d.get_temp::<String>(active_memory)).as_deref() != Some(active_token.as_str());
    let font = crate::display::semibold(12.5);
    // A tab may never be wider than the visible strip: on a 360 pt phone the
    // old 330 pt cap made the active tab impossible to reveal completely.
    let max_tab_w = available_tabs.clamp(96.0, 330.0);
    let min_tab_w = 158.0_f32.min(max_tab_w);
    let widths: Vec<f32> = refs.iter().map(|&script| {
        let title = ed.full_name(script);
        let natural = child.fonts_mut(|f| f.layout_no_wrap(title, font.clone(), Color32::WHITE).size().x);
        (natural + 86.0).clamp(min_tab_w, max_tab_w)
    }).collect();
    let content_w = widths.iter().sum::<f32>() + 6.0 * widths.len().saturating_sub(1) as f32;
    let tabs_w = content_w.min(available_tabs);
    let tabs_rect = Rect::from_min_size(rect.min, Vec2::new(tabs_w, height));
    // Compute the reveal offset from this frame's widths. `scroll_to_rect`
    // clamps against the *previous* frame's content size, which is still the
    // single-tab travelling strip on the first settled frame, leaving the
    // active tab half-hidden forever.
    let reveal_offset = if reveal_active {
        refs.iter().position(|&r| r == active).map(|index| {
            let start = widths[..index].iter().sum::<f32>() + 6.0 * index as f32;
            (start + widths[index] * 0.5 - available_tabs * 0.5)
                .clamp(0.0, (content_w - available_tabs).max(0.0))
        })
    } else {
        None
    };
    // Clip scrolling to the strip left of the '+' button instead of letting
    // overflowing tabs slide underneath it.
    let mut tabs_child = child.new_child(egui::UiBuilder::new().max_rect(tabs_rect));
    tabs_child.set_clip_rect(tabs_rect);
    tabs_child.set_opacity(opacity);
    let mut scroll = egui::ScrollArea::horizontal()
        .id_salt("script_fullscreen_tabs")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .auto_shrink([false, false]);
    if let Some(offset) = reveal_offset {
        scroll = scroll.scroll_offset(Vec2::new(offset, 0.0));
    }
    scroll.show_viewport(&mut tabs_child, |ui, _viewport| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (script, width) in refs.into_iter().zip(widths) {
                    let is_active = script == active;
                    let title = ed.full_name(script);
                    let class = ed.game.doc.class_of(script).unwrap_or_else(|| "Script".into());
                    let clean = ed.scripts.bufs.get(&script).is_some_and(|b| b.error.is_none() && b.plugin_diags.is_empty());

                    let (tab_rect, response) = ui.allocate_exact_size(Vec2::new(width, height), if interactive { Sense::click() } else { Sense::hover() });
                    let hover = interactive.then(|| crate::motion::hover(ui.ctx(), response.id.with("hover"), response.hovered())).unwrap_or(0.0);
                    let fill = if is_active {
                        crate::motion::mix(pal.tab_active, pal.pill_hover, hover * 0.35)
                    } else {
                        crate::motion::mix(pal.pill_bg.gamma_multiply(0.65), pal.pill_hover, hover)
                    };
                    let radius = egui::CornerRadius { nw: 16, ne: 16, sw: 8, se: 8 };
                    ui.painter().rect_filled(tab_rect, radius, fill);
                    ui.painter().rect_stroke(tab_rect, radius, Stroke::new(1.0, if is_active { pal.accent_secondary.gamma_multiply(0.45) } else { pal.border_subtle }), egui::StrokeKind::Inside);
                    let icon_rect = Rect::from_center_size(egui::pos2(tab_rect.left() + 22.0, tab_rect.center().y), Vec2::splat(20.0));
                    crate::icons::paint_class_icon(ui.painter(), icon_rect, &class);
                    let close_side = if cfg!(target_os = "android") { 38.0 } else { 30.0 };
                    let close_rect = Rect::from_center_size(egui::pos2(tab_rect.right() - close_side * 0.5 - 4.0, tab_rect.center().y), Vec2::splat(close_side));
                    let text_right = close_rect.left() - 6.0;
                    let dot_x = text_right - 7.0;
                    let text_left = tab_rect.left() + 39.0;
                    let measure = |s: &str| ui.painter().layout_no_wrap(s.to_string(), font.clone(), pal.text).size().x;
                    let label = crate::app::elide_middle(&title, (dot_x - text_left - 8.0).max(28.0), &measure);
                    ui.painter().text(egui::pos2(text_left, tab_rect.center().y), egui::Align2::LEFT_CENTER, label, font.clone(), if is_active { pal.text } else { pal.text_muted });
                    ui.painter().circle_filled(egui::pos2(dot_x, tab_rect.center().y), 3.2, if clean { pal.success } else { pal.danger });
                    let close = ui.interact(close_rect, Id::new(("script_tab_close", script)), if interactive { Sense::click() } else { Sense::hover() });
                    if close.hovered() && interactive {
                        ui.painter().circle_filled(close_rect.center(), 12.0, pal.hover);
                    }
                    crate::plush::paint(ui.painter(), Rect::from_center_size(close_rect.center(), Vec2::splat(14.0)), "x", pal.text_muted);
                    if is_active {
                        ed.ui_rects.insert("script.tab".into(), tab_rect);
                        ed.ui_rects.insert("script.tab.close".into(), close_rect);
                    }
                    if response.clicked() && !is_active {
                        action.switch_to = Some(script);
                    }
                    if close.clicked() {
                        action.close = Some(script);
                    }
                }
            });
        });
    if interactive {
        ui.ctx().data_mut(|d| d.insert_temp(active_memory, active_token));
    }
    let plus_rect = Rect::from_center_size(
        egui::pos2(tabs_rect.right() + 8.0 + plus_side * 0.5, rect.top() + height * 0.5),
        Vec2::splat(plus_side),
    );
    let plus = ui.interact(plus_rect, Id::new("script_add_document"), if interactive { Sense::click() } else { Sense::hover() });
    let ph = interactive.then(|| crate::motion::hover(ui.ctx(), plus.id.with("hover"), plus.hovered())).unwrap_or(0.0);
    child.painter().rect_filled(plus_rect, egui::CornerRadius::same(14), crate::motion::mix(pal.pill_bg, pal.pill_hover, ph));
    child.painter().rect_stroke(plus_rect, egui::CornerRadius::same(14), Stroke::new(1.0, pal.border_subtle), egui::StrokeKind::Inside);
    crate::plush::paint(child.painter(), Rect::from_center_size(plus_rect.center(), Vec2::splat(18.0)), "plus", pal.text_muted);
    ed.ui_rects.insert("script.add".into(), plus_rect);
    let plus = plus.on_hover_text("New Script, LocalScript or ModuleScript");
    if interactive {
        egui::Popup::menu(&plus)
            .id(Id::new("script_add_menu"))
            .frame(popup_frame(&pal))
            .show(|ui| {
                let width = 252.0_f32.min(ui.ctx().content_rect().width() - 24.0);
                for (class, detail, icon) in [
                    ("Script", "ServerScriptService", "file-code"),
                    ("LocalScript", "StarterPlayerScripts", "device-mobile"),
                    ("ModuleScript", "Beside the current document", "braces"),
                ] {
                    if menu_action(ui, Id::new(("script_new", class)), icon, class, detail, true, width - 14.0).clicked() {
                        action.new_script = Some(class);
                        ui.close();
                    }
                }
            });
    }
}

pub(super) fn ordered_open_scripts(ed: &Editor, active: Ref) -> Vec<Ref> {
    let mut refs: Vec<Ref> = crate::plugin_host::script_docs::docs().into_iter().map(|d| d.script).collect();
    let mut buffered: Vec<Ref> = ed.scripts.bufs.keys().copied().filter(|r| !refs.contains(r)).collect();
    buffered.sort_by_key(|&r| ed.full_name(r));
    refs.extend(buffered);
    refs.retain(|&r| ed.game.doc.dom.get_by_ref(r).is_some() && !ed.close_script.contains(&r));
    if !refs.contains(&active) && ed.game.doc.dom.get_by_ref(active).is_some() {
        refs.push(active);
    }
    refs
}

fn document_menu_contents(
    ed: &mut Editor,
    ui: &mut egui::Ui,
    script: Ref,
    full_name: &str,
    width: f32,
    settled_fullscreen: bool,
    action: &mut ChromeAction,
) {
    let pal = theme::current();
    ui.label(RichText::new(full_name).monospace().size(11.0).color(pal.text_muted));
    ui.add_space(3.0);
    if menu_action(ui, Id::new("script_doc_explorer"), "list-tree", "Select in Explorer", "Reveal this Instance and leave fullscreen", true, width).clicked() {
        ed.select(vec![script]);
        ed.ui.panel_requests.push((crate::app::Tab::Explorer, Some(true)));
        if settled_fullscreen {
            ed.begin_script_fullscreen_exit(ui.ctx(), script);
        }
        ui.close();
    }
    if menu_action(ui, Id::new("script_doc_copy"), "copy", "Copy DataModel Path", full_name, true, width).clicked() {
        ui.ctx().copy_text(full_name.to_string());
        ui.close();
    }
    if menu_action(ui, Id::new("script_doc_reload"), "refresh", "Reload from DataModel", "Discard unsaved buffer edits", true, width).clicked() {
        action.reload = true;
        ui.close();
    }
    let others: Vec<(Ref, String)> = ordered_open_scripts(ed, script)
        .into_iter()
        .filter(|&r| r != script)
        .map(|r| (r, ed.full_name(r)))
        .collect();
    if !others.is_empty() {
        ui.separator();
        menu_heading(ui, "OPEN SCRIPTS", &pal);
        for (other, name) in others.into_iter().take(8) {
            if menu_action(ui, Id::new(("script_doc_switch", other)), "file-code", &name, "Switch document", true, width).clicked() {
                action.switch_to = Some(other);
                ui.close();
            }
        }
    }
}

impl Editor {
    pub(super) fn script_editor_chrome(
        &mut self,
        ui: &mut egui::Ui,
        script: Ref,
        editor_id: Id,
        class: &str,
        full_name: &str,
        chrome: ScriptChrome,
    ) -> ChromeAction {
        let mut action = ChromeAction::default();
        let pal = theme::current();
        let width = ui.available_width().max(1.0);
        let viewport = ui.ctx().viewport_rect();
        let touch = cfg!(target_os = "android");
        let blend = chrome.fullscreen();
        let settled = chrome.settled_fullscreen();
        let short_docked = matches!(chrome, ScriptChrome::Docked) && viewport.height() < 500.0;
        let show_header = blend > 0.0 && width >= 480.0 && viewport.height() >= 500.0;
        // Fullscreen owns the whole viewport (no Explorer/Ribbon/Output lane),
        // so even short landscape has room for the 36 pt document strip. Like
        // portrait, it drops only the Studio header: the tab is the visible
        // switch/close/diagnostic affordance and must not disappear with it.
        let show_tabs = blend > 0.0;

        if show_header {
            let compact = width < 620.0 || viewport.height() < 500.0;
            let row_h = if compact { 40.0 } else { 46.0 };
            let header_t = crate::motion::ease_out(((blend - 0.15) / 0.70).clamp(0.0, 1.0));
            let allocated_h = row_h * if settled { 1.0 } else { header_t };
            let (animated, _) = ui.allocate_exact_size(Vec2::new(width, allocated_h), Sense::hover());
            if settled {
                let full_row = Rect::from_min_size(animated.min, Vec2::new(width, row_h));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(full_row));
                self.studio_header(&mut child);
                self.ui_rects.insert("script.header".into(), full_row);
            } else if header_t > 0.01 {
                let full_row = Rect::from_min_size(animated.min, Vec2::new(width, row_h));
                header_preview(self, ui, full_row, header_t);
            }
        }

        let toolbar_h = if short_docked {
            if touch { 50.0 } else { 44.0 }
        } else if touch && width >= 320.0 {
            56.0
        } else if touch {
            50.0
        } else {
            52.0
        };
        // The strip is 44 pt tall (36 pt pill + 8 pt gap). Reserving only 36 pt
        // pushed the tabs 8 pt above `combined`: invisible under the desktop
        // Studio header, but above the viewport in headerless portrait/short
        // landscape fullscreen.
        let tab_strip = 44.0;
        let tab_extra = if show_tabs { tab_strip * if settled { 1.0 } else { blend } } else { 0.0 };
        let combined_h = toolbar_h + tab_extra;
        let (combined, _) = ui.allocate_exact_size(Vec2::new(width, combined_h), Sense::hover());
        let toolbar_rect = Rect::from_min_max(
            egui::pos2(combined.left(), combined.bottom() - toolbar_h),
            combined.max,
        );
        ui.painter().rect_filled(toolbar_rect, egui::CornerRadius::same(16), pal.chrome);
        ui.painter().rect_stroke(toolbar_rect, egui::CornerRadius::same(16), Stroke::new(1.0, pal.border_subtle), egui::StrokeKind::Inside);
        self.ui_rects.insert("script.toolbar".into(), toolbar_rect);

        let layout = toolbar_layout(toolbar_rect, touch);
        let interactive = !chrome.travelling();
        let (can_undo, can_redo) = if let Some(buf) = self.scripts.bufs.get_mut(&script) {
            history_state(ui.ctx(), editor_id, buf)
        } else {
            (false, false)
        };
        if let Some(p) = layout.get(Slot::Undo) {
            if tool_button(ui, "undo", p, "arrow-back-up", "", false, can_undo && interactive, "Undo · Ctrl+Z", self).clicked() {
                action.history = Some(HistoryAction::Undo);
            }
        }
        if let Some(p) = layout.get(Slot::Redo) {
            if tool_button(ui, "redo", p, "arrow-forward-up", "", false, can_redo && interactive, "Redo · Ctrl+Y", self).clicked() {
                action.history = Some(HistoryAction::Redo);
            }
        }

        let playing = self.game.is_playing() || self.game.is_starting_play();
        let running = self.scripts.run.is_running();
        let selection = egui::TextEdit::load_state(ui.ctx(), editor_id)
            .and_then(|st| st.cursor.char_range())
            .is_some_and(|cr| !cr.is_empty());
        if let Some(p) = layout.get(Slot::Run) {
            let (run, play, _) = split_run_button(ui, self, p, !playing && !running && interactive, running, selection);
            if run.is_some() {
                action.run = run;
            }
            if play {
                action.play = true;
            }
        }
        if let Some(p) = layout.get(Slot::Stop) {
            let stop_enabled = (playing || running) && interactive;
            if tool_button(ui, "stop", p, "player-stop", "Stop", playing || running, stop_enabled, "Stop the active script run or Play session", self).clicked() {
                action.stop = true;
            }
        }
        if let Some(p) = layout.get(Slot::Format) {
            if tool_button(ui, "format", p, "sparkles", "Format", false, interactive, "Format Document", self).clicked() {
                action.format = true;
            }
        }
        let find_open = self.scripts.bufs.get(&script).is_some_and(|b| b.find.open);
        let replace_open = self.scripts.bufs.get(&script).is_some_and(|b| b.find.open && b.find.show_replace);
        if let Some(p) = layout.get(Slot::Find) {
            if tool_button(ui, "find", p, "search", "Find", find_open && !replace_open, interactive, "Find in script · Ctrl+F", self).clicked() {
                if find_open && !replace_open { action.close_find = true; } else { action.find = Some(false); }
            }
        }
        if let Some(p) = layout.get(Slot::Replace) {
            if tool_button(ui, "replace", p, "replace", "Replace", replace_open, interactive, "Find and Replace · Ctrl+H", self).clicked() {
                if replace_open { action.close_find = true; } else { action.find = Some(true); }
            }
        }

        // Overflow owns every control hidden by the responsive layout.
        if let Some(p) = layout.get(Slot::More) {
            let more = tool_button(ui, "more", p, "dots", "", false, interactive, "More editor actions and view options", self);
            let layout_ref = &layout;
            let mut wrap = crate::studio_settings::flag("Studio", "Text Wrapping", false);
            let mut minimap = self.scripts.minimap_open;
            let mut outline = self.scripts.outline_open;
            let mut console = self.scripts.run.open;
            let popup_width = (ui.ctx().content_rect().width() - 20.0).clamp(250.0, 304.0);
            egui::Popup::menu(&more)
                .id(Id::new("script_more_menu"))
                .frame(popup_frame(&pal))
                .gap(6.0)
                .show(|ui| {
                    let max_h = (ui.ctx().content_rect().height() * 0.68).clamp(180.0, 430.0);
                    egui::ScrollArea::vertical().max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
                        menu_heading(ui, "EDIT", &pal);
                        if !layout_ref.has(Slot::Undo) {
                            if menu_action(ui, Id::new("script_more_undo"), "arrow-back-up", "Undo", "Ctrl+Z", can_undo, popup_width - 14.0).clicked() {
                                action.history = Some(HistoryAction::Undo); ui.close();
                            }
                            if menu_action(ui, Id::new("script_more_redo"), "arrow-forward-up", "Redo", "Ctrl+Y", can_redo, popup_width - 14.0).clicked() {
                                action.history = Some(HistoryAction::Redo); ui.close();
                            }
                        }
                        if !layout_ref.has(Slot::Format)
                            && menu_action(ui, Id::new("script_more_format"), "sparkles", "Format Document", "Indent blocks and tables", true, popup_width - 14.0).clicked()
                        {
                            action.format = true; ui.close();
                        }
                        if !layout_ref.has(Slot::Replace) {
                            let replace = menu_action(ui, Id::new("script_more_replace"), "replace", "Replace", "Find and Replace · Ctrl+H", true, popup_width - 14.0);
                            self.ui_rects.insert("script.more.replace".into(), replace.rect);
                            if replace.clicked() {
                                action.find = Some(true); ui.close();
                            }
                        }
                        if menu_action(ui, Id::new("script_more_goto"), "list-details", "Go to Line", "Ctrl+G", true, popup_width - 14.0).clicked() {
                            self.scripts.open_goto_line(script); ui.close();
                        }
                        if menu_action(ui, Id::new("script_more_comment"), "code", "Toggle Comment", "Ctrl+/", true, popup_width - 14.0).clicked() {
                            self.scripts.toggle_comment(script); ui.close();
                        }
                        if !layout_ref.has(Slot::Document) {
                            ui.separator();
                            menu_heading(ui, "DOCUMENT", &pal);
                            document_menu_contents(self, ui, script, full_name, popup_width - 14.0, settled, &mut action);
                        }
                        if !show_tabs {
                            ui.separator();
                            menu_heading(ui, "NEW DOCUMENT", &pal);
                            for (class, icon) in [("Script", "file-code"), ("LocalScript", "device-mobile"), ("ModuleScript", "braces")] {
                                if menu_action(ui, Id::new(("script_more_new", class)), icon, class, "Create and open", true, popup_width - 14.0).clicked() {
                                    action.new_script = Some(class);
                                    ui.close();
                                }
                            }
                        }
                        ui.separator();
                        menu_heading(ui, "VIEW", &pal);
                        if !layout_ref.has(Slot::Console) && menu_toggle(ui, "Console", &mut console, popup_width - 14.0) {
                            self.scripts.run.open = console;
                        }
                        let minimap_title = if width < 500.0 { "Minimap (opens at 500+ pt)" } else { "Minimap" };
                        if menu_toggle(ui, minimap_title, &mut minimap, popup_width - 14.0) {
                            self.scripts.minimap_open = minimap;
                        }
                        if menu_toggle(ui, "Symbol Outline", &mut outline, popup_width - 14.0) {
                            self.scripts.outline_open = outline;
                        }
                        if menu_toggle(ui, "Text Wrapping", &mut wrap, popup_width - 14.0) {
                            crate::studio_settings::set("Studio", "Text Wrapping", crate::studio_settings::Val::Bool(wrap));
                        }
                        if cfg!(target_os = "android")
                            && menu_action(ui, Id::new("script_more_rotate"), "rotate", if self.scripts.script_portrait { "Switch to Landscape" } else { "Switch to Portrait" }, "Orientation while editing", true, popup_width - 14.0).clicked()
                        {
                            action.portrait = true; ui.close();
                        }
                        ui.separator();
                        if menu_action(ui, Id::new("script_more_settings"), "settings", "Script Editor Settings", "Font, colours and indentation", true, popup_width - 14.0).clicked() {
                            self.ui.studio_settings.open_at("Script Editor", cfg!(target_os = "android")); ui.close();
                        }
                    });
                    self.ui_rects.insert("script.more.menu".into(), ui.min_rect());
                });
        }

        if let Some(p) = layout.get(Slot::Document) {
            let doc = tool_button(ui, "document", p, "file-code", class, false, interactive, "Document actions and open scripts", self);
            let popup_width = (ui.ctx().content_rect().width() - 20.0).clamp(250.0, 312.0);
            egui::Popup::menu(&doc)
                .id(Id::new("script_document_menu"))
                .frame(popup_frame(&pal))
                .gap(6.0)
                .show(|ui| {
                    document_menu_contents(self, ui, script, full_name, popup_width - 14.0, settled, &mut action);
                });
        }
        if let Some(p) = layout.get(Slot::Console) {
            let has_output = !self.scripts.run.lines.is_empty() || running;
            if tool_button(ui, "console.toggle", p, "terminal-2", "", self.scripts.run.open, interactive, if self.scripts.run.open { "Hide script Console" } else { "Show script Console" }, self).clicked() {
                self.scripts.run.open = !self.scripts.run.open;
            } else if has_output {
                ui.painter().circle_filled(egui::pos2(p.rect.right() - 7.0, p.rect.top() + 7.0), 2.8, if self.scripts.run.phase == super::run::RunPhase::Failed { pal.danger } else { pal.accent });
            }
        }
        if let Some(p) = layout.get(Slot::Maximize) {
            let maximized = blend > 0.5;
            if tool_button(ui, "maximize", p, if maximized { "arrows-minimize" } else { "arrows-maximize" }, "", maximized, interactive, if maximized { "Exit fullscreen" } else { "Maximize Script Editor" }, self).clicked() {
                action.maximize = true;
            }
        }

        // Quiet vertical separators at the same groups as the reference.
        if layout.has(Slot::Undo) {
            let p = ui.painter();
            if let (Some(redo), Some(run)) = (layout.get(Slot::Redo), layout.get(Slot::Run)) {
                let x = (redo.rect.right() + run.rect.left()) * 0.5;
                p.line_segment([egui::pos2(x, toolbar_rect.top() + 14.0), egui::pos2(x, toolbar_rect.bottom() - 14.0)], Stroke::new(1.0, pal.border_subtle));
            }
            let after_transport = layout.get(Slot::Format).or_else(|| layout.get(Slot::Find));
            if let (Some(stop), Some(next)) = (layout.get(Slot::Stop), after_transport) {
                let x = (stop.rect.right() + next.rect.left()) * 0.5;
                p.line_segment([egui::pos2(x, toolbar_rect.top() + 14.0), egui::pos2(x, toolbar_rect.bottom() - 14.0)], Stroke::new(1.0, pal.border_subtle));
            }
        }

        if show_tabs {
            let tab_t = if settled { 1.0 } else { crate::motion::ease_out(((blend - 0.08) / 0.72).clamp(0.0, 1.0)) };
            if tab_t > 0.01 {
                let tabs_rect = Rect::from_min_size(
                    egui::pos2(combined.left() + 8.0, toolbar_rect.top() - tab_strip * tab_t),
                    Vec2::new((combined.width() - 16.0).max(80.0), tab_strip),
                );
                fullscreen_tabs(self, ui, tabs_rect, script, settled, tab_t, &mut action);
            }
        }
        action
    }

    pub(super) fn create_editor_script(&mut self, current: Ref, class: &str, fullscreen: bool) {
        use rbx_dom_weak::InstanceBuilder;
        let root = self.game.doc.dom.root_ref();
        let parent = match class {
            "LocalScript" => self
                .game
                .doc
                .find_child(root, "StarterPlayer")
                .and_then(|sp| self.game.doc.find_child(sp, "StarterPlayerScripts"))
                .unwrap_or_else(|| self.service("StarterGui")),
            "ModuleScript" => self
                .game
                .doc
                .dom
                .get_by_ref(current)
                .map(|i| i.parent())
                .filter(|&p| p != root)
                .unwrap_or_else(|| self.service("ReplicatedStorage")),
            _ => self.service("ServerScriptService"),
        };
        let siblings = self.game.doc.dom.get_by_ref(parent).map(|i| i.children().to_vec()).unwrap_or_default();
        let mut name = class.to_string();
        let mut suffix = 2usize;
        while siblings.iter().any(|&r| self.game.doc.dom.get_by_ref(r).is_some_and(|i| i.name == name)) {
            name = format!("{class}{suffix}");
            suffix += 1;
        }
        let source = match class {
            "ModuleScript" => "local Module = {}\n\nreturn Module\n",
            "LocalScript" => "-- Runs on the client\nprint(\"Hello from the client!\")\n",
            _ => "print(\"Hello world!\")\n",
        };
        let created = self.game.doc.insert(
            parent,
            InstanceBuilder::new(class).with_name(name).with_property("Source", Variant::String(source.into())),
        );
        self.select(vec![created]);
        self.ensure_script_buf(created);
        self.open_script.push(created);
        if fullscreen {
            self.scripts.maximized = Some(created);
            crate::plugin_host::script_docs::set_active(Some(created));
        }
    }

    pub(super) fn status_bar_ui(
        &mut self,
        ui: &mut egui::Ui,
        script: Ref,
        editor_id: Id,
        pal: &ThemePalette,
        maximized: bool,
    ) {
        let cursor = egui::TextEdit::load_state(ui.ctx(), editor_id).and_then(|st| st.cursor.char_range());
        let (line, column, total_lines, error, plugin_count, plugin_first) = {
            let Some(buf) = self.scripts.bufs.get(&script) else { return };
            let (line, column) = caret_line_column(&buf.text, cursor.map(|cr| cr.primary.index.0).unwrap_or(0));
            (
                line,
                column,
                buf.text.split('\n').count().max(1),
                buf.error.clone(),
                buf.plugin_diags.len(),
                buf.plugin_diags.first().map(|d| d.0.max(1) as usize),
            )
        };
        let selected = cursor
            .map(|cr| cr.primary.index.0.abs_diff(cr.secondary.index.0))
            .filter(|&n| n > 0);
        let short = ui.ctx().viewport_rect().height() < 500.0;
        let height = if short { 29.0 } else { 35.0 };
        let side: i8 = if maximized { 10 } else { 3 };
        let mut goto = None;
        let mut open_settings = false;
        let panel = egui::Panel::bottom(Id::new(("script_status_bar", script)))
            .exact_size(height)
            .frame(egui::Frame::new().inner_margin(egui::Margin { left: side, right: side, top: 3, bottom: 2 }))
            .show(ui, |ui| {
                let rect = ui.available_rect_before_wrap();
                let p = ui.painter().clone();
                p.rect_filled(rect, egui::CornerRadius::same(13), pal.chrome);
                p.rect_stroke(rect, egui::CornerRadius::same(13), Stroke::new(1.0, pal.border_subtle), egui::StrokeKind::Inside);
                let pill_h = (rect.height() - 6.0).max(22.0);
                let language_rect = Rect::from_center_size(egui::pos2(rect.right() - 43.0, rect.center().y), Vec2::new(76.0, pill_h));
                let gear_rect = Rect::from_center_size(egui::pos2(language_rect.left() - 21.0, rect.center().y), Vec2::splat(pill_h));
                let console_rect = (rect.width() >= 640.0 && (!self.scripts.run.lines.is_empty() || self.scripts.run.is_running())).then(|| {
                    Rect::from_center_size(egui::pos2(gear_rect.left() - 54.0, rect.center().y), Vec2::new(96.0, pill_h))
                });
                let health_w = if error.is_some() || plugin_count > 0 { 104.0 } else { 98.0 };
                let health_rect = Rect::from_min_size(egui::pos2(rect.left() + 5.0, rect.center().y - pill_h * 0.5), Vec2::new(health_w, pill_h));
                let has_problem = error.is_some() || plugin_count > 0;
                let health_color = if has_problem { pal.danger } else { pal.success };
                p.rect_filled(health_rect, egui::CornerRadius::same(255), health_color.gamma_multiply(0.08));
                crate::plush::paint(
                    &p,
                    Rect::from_center_size(egui::pos2(health_rect.left() + 16.0, health_rect.center().y), Vec2::splat(17.0)),
                    if has_problem { "alert-triangle" } else { "circle-check" },
                    health_color,
                );
                let health_text = if error.is_some() {
                    "1 error".to_string()
                } else if plugin_count > 0 {
                    format!("{plugin_count} problem{}", if plugin_count == 1 { "" } else { "s" })
                } else {
                    "No errors".into()
                };
                p.text(egui::pos2(health_rect.left() + 30.0, health_rect.center().y), egui::Align2::LEFT_CENTER, health_text, crate::display::semibold(11.0), health_color);
                if has_problem {
                    let response = ui.interact(health_rect, Id::new(("script_status_problem", script)), Sense::click())
                        .on_hover_text("Go to the first diagnostic");
                    if response.clicked() {
                        goto = error.as_ref().map(|e| e.0).or(plugin_first);
                    }
                }
                let pos_x = health_rect.right() + 14.0;
                p.line_segment([egui::pos2(pos_x - 7.0, rect.top() + 6.0), egui::pos2(pos_x - 7.0, rect.bottom() - 6.0)], Stroke::new(1.0, pal.border));
                let mut facts = format!("Ln {line}, Col {column}");
                let facts_font = FontId::monospace(10.5);
                let facts_right = console_rect.map(|r| r.left()).unwrap_or(gear_rect.left()) - 12.0;
                let fits = |text: &str| {
                    pos_x + p.layout_no_wrap(text.to_string(), facts_font.clone(), pal.text_muted).size().x <= facts_right
                };
                if rect.width() >= 400.0 {
                    let candidate = format!("{facts}  ·  {total_lines} lines");
                    if fits(&candidate) {
                        facts = candidate;
                    }
                }
                if let Some(count) = selected.filter(|_| rect.width() >= 620.0) {
                    let candidate = format!("{facts}  ·  {count} selected");
                    if fits(&candidate) {
                        facts = candidate;
                    }
                }
                if !fits(&facts) {
                    facts = format!("{line}:{column}");
                }
                p.text(egui::pos2(pos_x, rect.center().y), egui::Align2::LEFT_CENTER, facts, facts_font, pal.text_muted);
                if let Some(console_rect) = console_rect {
                    let response = ui.interact(console_rect, Id::new(("script_status_console", script)), Sense::click()).on_hover_text("Toggle script Console");
                    let fill = if self.scripts.run.open { pal.selection } else { pal.pill_bg };
                    p.rect_filled(console_rect, egui::CornerRadius::same(255), fill);
                    let status = match self.scripts.run.phase {
                        super::run::RunPhase::Running => "Running…",
                        super::run::RunPhase::Succeeded => "Completed",
                        super::run::RunPhase::Failed => "Run error",
                        super::run::RunPhase::Cancelled => "Cancelled",
                        super::run::RunPhase::Idle => "Console",
                    };
                    let color = match self.scripts.run.phase {
                        super::run::RunPhase::Failed => pal.danger,
                        super::run::RunPhase::Succeeded => pal.success,
                        super::run::RunPhase::Running => pal.accent_hover,
                        _ => pal.text_muted,
                    };
                    p.text(console_rect.center(), egui::Align2::CENTER_CENTER, status, crate::display::medium(10.0), color);
                    if response.clicked() {
                        self.scripts.run.open = !self.scripts.run.open;
                    }
                }
                let gear = ui.interact(gear_rect, Id::new(("script_status_settings", script)), Sense::click()).on_hover_text("Script Editor Settings");
                let gh = crate::motion::hover(ui.ctx(), gear.id.with("hover"), gear.hovered());
                p.rect_filled(gear_rect, egui::CornerRadius::same(10), crate::motion::mix(pal.pill_bg, pal.pill_hover, gh));
                crate::plush::paint(&p, Rect::from_center_size(gear_rect.center(), Vec2::splat(17.0)), "settings", pal.text_muted);
                open_settings = gear.clicked();
                let language = ui.interact(language_rect, Id::new(("script_status_language", script)), Sense::click()).on_hover_text("Luau language and indentation options");
                let lh = crate::motion::hover(ui.ctx(), language.id.with("hover"), language.hovered());
                p.rect_filled(language_rect, egui::CornerRadius::same(11), crate::motion::mix(pal.accent, pal.accent_hover, lh));
                p.text(egui::pos2(language_rect.center().x - 7.0, language_rect.center().y), egui::Align2::CENTER_CENTER, "Lua", crate::display::bold(11.5), pal.text_on_accent);
                crate::plush::paint(&p, Rect::from_center_size(egui::pos2(language_rect.right() - 14.0, language_rect.center().y), Vec2::splat(13.0)), "chevron-down", pal.text_on_accent);
                egui::Popup::menu(&language)
                    .id(Id::new(("script_language_menu", script)))
                    .frame(popup_frame(pal))
                    .gap(6.0)
                    .show(|ui| {
                        let width = 254.0_f32.min(ui.ctx().content_rect().width() - 24.0);
                        menu_heading(ui, "LUAU INDENTATION", pal);
                        let mut spaces = crate::studio_settings::flag("Studio", "Indent Using Spaces", false);
                        if menu_toggle(ui, "Indent using spaces", &mut spaces, width - 14.0) {
                            crate::studio_settings::set("Studio", "Indent Using Spaces", crate::studio_settings::Val::Bool(spaces));
                        }
                        let tab_width = (crate::studio_settings::num("Studio", "Tab Width", 4.0).round() as i32).clamp(1, 16);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Tab width").size(11.5).color(pal.text_muted));
                            for n in [2, 4, 8] {
                                if ui.selectable_label(tab_width == n, n.to_string()).clicked() {
                                    crate::studio_settings::set("Studio", "Tab Width", crate::studio_settings::Val::Num(n as f64));
                                }
                            }
                        });
                        let mut wrap = crate::studio_settings::flag("Studio", "Text Wrapping", false);
                        if menu_toggle(ui, "Text wrapping", &mut wrap, width - 14.0) {
                            crate::studio_settings::set("Studio", "Text Wrapping", crate::studio_settings::Val::Bool(wrap));
                        }
                        ui.separator();
                        menu_heading(ui, "AUTOCOMPLETE", pal);
                        let mut ac = crate::studio_settings::flag("Studio", "Enable Autocomplete", true);
                        if menu_toggle(ui, "Enable autocomplete", &mut ac, width - 14.0) {
                            crate::studio_settings::set("Studio", "Enable Autocomplete", crate::studio_settings::Val::Bool(ac));
                        }
                        let mut on_type = crate::studio_settings::flag("Studio", "EnableOnTypeAutocomplete", true);
                        if menu_toggle(ui, "On-type suggestions", &mut on_type, width - 14.0) {
                            crate::studio_settings::set("Studio", "EnableOnTypeAutocomplete", crate::studio_settings::Val::Bool(on_type));
                        }
                        ui.separator();
                        if menu_action(ui, Id::new("script_language_settings"), "settings", "Script Editor Settings", "Font, colours and Luau defaults", true, width - 14.0).clicked() {
                            open_settings = true;
                            ui.close();
                        }
                    });
                self.ui_rects.insert("script.settings".into(), gear_rect);
                self.ui_rects.insert("script.language".into(), language_rect);
            });
        self.ui_rects.insert("script.status".into(), panel.response.rect);
        if let Some(line) = goto {
            self.scripts.goto.insert(script, line);
        }
        if open_settings {
            self.ui.studio_settings.open_at("Script Editor", cfg!(target_os = "android"));
        }
    }
}

fn caret_line_column(text: &str, cursor: usize) -> (usize, usize) {
    let mut line = 1usize;
    let mut column = 1usize;
    for (index, ch) in text.chars().enumerate() {
        if index >= cursor {
            break;
        }
        if ch == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    (line, column)
}

/// Apply a TextEdit-local undo/redo without confusing it with a DataModel
/// undo. Returns the restored source and cursor so the normal document sync
/// records one matching Source edit.
pub(super) fn apply_history(ctx: &Context, editor_id: Id, buf: &mut ScriptBuf, action: HistoryAction) -> bool {
    let Some(mut state) = egui::TextEdit::load_state(ctx, editor_id) else { return false };
    let range = state
        .cursor
        .char_range()
        .unwrap_or_else(|| egui::text::CCursorRange::one(egui::text::CCursor::new(buf.text.chars().count())));
    let current = (range, buf.text.clone());
    let mut undoer = state.undoer();
    let restored = match action {
        HistoryAction::Undo => undoer.undo(&current),
        HistoryAction::Redo => undoer.redo(&current),
    }
    .cloned();
    let Some((range, text)) = restored else { return false };
    buf.text = text;
    buf.edited = Instant::now();
    buf.checked = None;
    buf.ac.open = false;
    buf.history_text = None;
    state.cursor.set_char_range(Some(range));
    state.set_undoer(undoer);
    state.store(ctx, editor_id);
    ctx.memory_mut(|m| m.request_focus(editor_id));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbar_lanes_fit_and_never_overlap_from_phone_to_desktop() {
        let mut widths: Vec<f32> = (300..=1440).step_by(5).map(|w| w as f32).collect();
        widths.extend([319.0, 449.0, 459.0, 460.0, 475.0, 476.0, 559.0, 619.0, 639.0, 640.0, 699.0, 719.0, 720.0, 819.0, 820.0, 1039.0, 1040.0]);
        for touch in [false, true] {
            for width in widths.iter().copied() {
                let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), Vec2::new(width, 56.0));
                let layout = toolbar_layout(rect, touch);
                assert!(layout.has(Slot::Run) && layout.has(Slot::Stop) && layout.has(Slot::Find) && layout.has(Slot::More) && layout.has(Slot::Maximize));
                for placed in &layout.placed {
                    assert!(rect.contains_rect(placed.rect), "{width} {touch}: {:?}", placed.slot);
                    assert!(placed.rect.width() >= 34.0, "{width}: {:?}", placed.slot);
                    if touch && width >= 320.0 {
                        assert!(placed.rect.width() >= 44.0 || placed.slot == Slot::Run, "{width}: {:?}", placed.slot);
                        assert!(placed.rect.height() >= 44.0, "{width}: {:?}", placed.slot);
                    }
                }
                for (i, a) in layout.placed.iter().enumerate() {
                    for b in layout.placed.iter().skip(i + 1) {
                        let overlap = a.rect.intersect(b.rect);
                        assert!(overlap.width() <= 0.01 || overlap.height() <= 0.01, "{width} {touch}: {:?} overlaps {:?}", a.slot, b.slot);
                    }
                }
            }
        }
    }

    #[test]
    fn glyph_boxes_stay_square_inside_wide_touch_targets() {
        for size in [Vec2::new(42.0, 34.0), Vec2::new(108.0, 38.0), Vec2::new(30.0, 48.0)] {
            let target = Rect::from_min_size(egui::pos2(10.0, 20.0), size);
            let icon = icon_box(target, 18.0);
            assert_eq!(icon.width(), icon.height());
            assert!(target.contains_rect(icon));
            assert!((icon.center() - target.center()).length() < 0.01);
        }
    }

    #[test]
    fn caret_columns_count_unicode_characters_not_bytes() {
        assert_eq!(caret_line_column("local 🙂 = 1\nprint()", 11), (1, 12));
        assert_eq!(caret_line_column("-- 🙂\nprint()", 10), (2, 6));
    }
}
