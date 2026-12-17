//! Touch-first precision cards on the ribbon: Nudge, Align, Text, Snap,
//! Device, Measure, Array, Mirror, Pose, Body scale and Accessory offset.
//!
//! Everything here speaks one visual language — a compact `Popup::menu`
//! card with big ± steppers, step chips and `DragValue` for exact entry —
//! so the same muscle memory works on the UI, Model and Avatar tabs. The
//! math lives in `src/precision_tools.rs` (unit-tested); the px rules are
//! the drag path's own, so a tap and a finger drag always agree.
//!
//! Long-press a ± to repeat (400 ms delay, 70 ms cadence): on a phone the
//! hold IS the fine scrubbing gesture.

use egui::{Align2, FontId, Id, Rect, RichText, Sense, Stroke, Vec2};
use glam::{EulerRot, Mat3, Quat};
use rbx_dom_weak::types::{Enum, Ref, UDim, UDim2, Variant};

use crate::app::Editor;
use crate::precision_tools as pt;
use crate::studio_ribbon::ribbon_button;
use crate::studio_ui::theme;
use rustudio_core::doc::is_a;
use rustudio_core::i18n::t;
use rustudio_core::math::Xform;

// ---------------------------------------------------------------- widgets

/// One `− value +` row: 30-pt targets, long-press repeat, and a `DragValue`
/// for typing an exact value. Returns the new value when it changed.
fn stepper_row(
    ui: &mut egui::Ui,
    salt: &str,
    label: &str,
    value: f64,
    step: f64,
    dec: usize,
    range: (f64, f64),
) -> Option<f64> {
    let pal = theme::current();
    let mut out = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        let (lr, _) = ui.allocate_exact_size(Vec2::new(44.0, 30.0), Sense::hover());
        ui.painter().text(
            lr.left_center(),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(11.5),
            pal.text_muted,
        );
        for (sym, dir) in [("\u{2212}", -1.0f64), ("+", 1.0f64)] {
            if let Some(v) = step_btn(ui, salt, sym, dir, value, step, range) {
                out = Some(v);
            }
        }
        // The middle: typed entry (absolute value).
        let mut v = value;
        let resp = ui.add_sized(
            Vec2::new(64.0, 30.0),
            egui::DragValue::new(&mut v)
                .speed((step * 0.5).max(0.01))
                .range(range.0..=range.1)
                .max_decimals(dec),
        );
        if resp.changed() {
            out = Some(v.clamp(range.0, range.1));
        }
    });
    out
}

/// A single ± cell with hover/press motion and the hold-to-repeat timer.
fn step_btn(
    ui: &mut egui::Ui,
    salt: &str,
    sym: &str,
    dir: f64,
    value: f64,
    step: f64,
    range: (f64, f64),
) -> Option<f64> {
    let pal = theme::current();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(34.0, 30.0), Sense::click());
    let h = crate::motion::hover(ui.ctx(), resp.id, resp.hovered());
    let down = resp.is_pointer_button_down_on();
    let pr = crate::motion::press(ui.ctx(), resp.id, down);
    let bg = if down {
        crate::motion::mix(pal.hover, pal.accent, pr * 0.3)
    } else if h > 0.0 {
        crate::motion::mix(pal.pill_bg, pal.hover, h)
    } else {
        pal.pill_bg
    };
    ui.painter().rect_filled(rect, 6.0, bg);
    ui.painter().rect_stroke(
        rect,
        6.0,
        Stroke::new(1.0, if resp.hovered() { pal.accent } else { pal.border }),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        sym,
        FontId::proportional(16.0),
        pal.text,
    );

    // Hold-to-repeat: (press time, next fire, fired-during-press flag).
    let key = Id::new(("precise_step", salt, dir > 0.0));
    let now = ui.input(|i| i.time);
    let mut fire = false;
    if down {
        let mut st = ui
            .data(|d| d.get_temp::<(f64, f64, u8)>(key))
            .unwrap_or((now, now + 0.4, 0));
        if st.1 <= now {
            fire = true;
            st.2 = 1;
            st.1 = now + 0.07;
        }
        ui.data_mut(|d| d.insert_temp(key, st));
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(50));
    } else {
        let held = ui
            .data(|d| d.get_temp::<(f64, f64, u8)>(key))
            .is_some_and(|s| s.2 == 1);
        ui.data_mut(|d| d.remove_temp::<(f64, f64, u8)>(key));
        if resp.clicked() && !held {
            fire = true;
        }
    }
    fire.then(|| (value + dir * step).clamp(range.0, range.1))
}

/// One selectable chip cell (step / axis / toggle). Returns true when tapped.
fn chip(ui: &mut egui::Ui, salt: &str, text: &str, active: bool, wide: f32) -> bool {
    let pal = theme::current();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(wide, 28.0), Sense::click());
    let h = crate::motion::hover(ui.ctx(), resp.id, resp.hovered());
    let bg = if active {
        pal.selection
    } else if h > 0.0 {
        crate::motion::mix(pal.pill_bg, pal.hover, h)
    } else {
        pal.pill_bg
    };
    ui.painter().rect_filled(rect, 6.0, bg);
    ui.painter().rect_stroke(
        rect,
        6.0,
        Stroke::new(1.0, if active { pal.accent } else { pal.border }),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(11.5),
        if active { pal.selection_text } else { pal.text },
    );
    let _ = salt;
    resp.clicked()
}

/// A row of step chips; returns the tapped value (caller stores it).
fn chip_row(ui: &mut egui::Ui, salt: &str, chips: &[f32], active: f32) -> Option<f32> {
    let mut out = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        for &c in chips {
            let label = if c.fract() == 0.0 {
                format!("{}", c as i64)
            } else {
                format!("{c}")
            };
            if chip(ui, salt, &label, (active - c).abs() < 1e-4, 40.0) {
                out = Some(c);
            }
        }
    });
    out
}

/// The chevron every ribbon popover paints on its button (as Anchor does).
fn popover_chevron(ui: &mut egui::Ui, resp: &egui::Response) {
    let arrow = Rect::from_min_size(
        resp.rect.right_top() + Vec2::new(-13.0, 18.0),
        Vec2::splat(12.0),
    );
    crate::plush::paint(ui.painter(), arrow, "chevron-down", theme::current().text_muted);
}

/// Section caption inside a card.
fn card_title(ui: &mut egui::Ui, text: &str) {
    let pal = theme::current();
    ui.label(RichText::new(text).size(12.5).strong().color(pal.text));
}

fn hint(ui: &mut egui::Ui, text: &str) {
    let pal = theme::current();
    ui.label(RichText::new(t(text)).size(11.0).color(pal.text_muted));
}

/// A big primary Apply / action button inside a card.
fn action_btn(ui: &mut egui::Ui, text: &str, enabled: bool) -> bool {
    let pal = theme::current();
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().min(214.0), 34.0),
        Sense::click(),
    );
    let h = crate::motion::hover(ui.ctx(), resp.id, resp.hovered() && enabled);
    let bg = if !enabled {
        pal.pill_bg
    } else if resp.is_pointer_button_down_on() {
        pal.accent_hover
    } else if h > 0.0 {
        crate::motion::mix(pal.accent, pal.accent_hover, h)
    } else {
        pal.accent
    };
    ui.painter().rect_filled(rect, 8.0, bg);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(12.5),
        if enabled { pal.text_on_accent } else { pal.text_dim },
    );
    enabled && resp.clicked()
}

// ---------------------------------------------------------------- helpers

impl Editor {
    /// Selected text objects (the Text card's targets).
    fn text_targets(&self) -> Vec<Ref> {
        self.game
            .doc
            .selection
            .iter()
            .copied()
            .filter(|&r| {
                self.game.doc.class_of(r).is_some_and(|c| {
                    matches!(c.as_str(), "TextLabel" | "TextButton" | "TextBox")
                })
            })
            .collect()
    }

    /// Collects descendants of `root` (root included) whose class is `class`.
    fn collect_class(&self, root: Ref, class: &str, out: &mut Vec<Ref>) {
        let Some(inst) = self.game.doc.dom.get_by_ref(root) else { return };
        if is_a(inst.class.as_str(), class) {
            out.push(root);
        }
        let kids = inst.children().to_vec();
        for k in kids {
            self.collect_class(k, class, out);
        }
    }

    /// The selected character's Humanoid (self or first descendant).
    fn find_humanoid(&self) -> Option<Ref> {
        for &r in &self.game.doc.selection {
            let mut found = Vec::new();
            self.collect_class(r, "Humanoid", &mut found);
            if let Some(h) = found.into_iter().next() {
                return Some(h);
            }
        }
        None
    }

    /// The Handle of each selected Accessory (or the selected Handle itself).
    fn accessory_handles(&self) -> Vec<Ref> {
        let mut out = Vec::new();
        for &r in &self.game.doc.selection {
            let Some(cls) = self.game.doc.class_of(r) else { continue };
            if is_a(cls.as_str(), "Accessory") {
                let mut parts = Vec::new();
                self.collect_class(r, "BasePart", &mut parts);
                let handle = parts
                    .iter()
                    .copied()
                    .find(|&p| {
                        self.game
                            .doc
                            .dom
                            .get_by_ref(p)
                            .is_some_and(|i| i.name.to_string() == "Handle")
                    })
                    .or_else(|| parts.first().copied());
                out.extend(handle);
            } else if is_a(cls.as_str(), "BasePart") {
                let parent = self.game.doc.dom.get_by_ref(r).map(|i| i.parent());
                let is_handle = parent
                    .filter(|&p| p != Ref::none())
                    .is_some_and(|p| {
                        self.game
                            .doc
                            .class_of(p)
                            .is_some_and(|c| is_a(c.as_str(), "Accessory"))
                    });
                if is_handle {
                    out.push(r);
                }
            }
        }
        out
    }

    /// The bbox centre (x, y, z) of every BasePart under `roots` — the
    /// plane the Mirror card reflects through.
    fn parts_center(&self, roots: &[Ref]) -> Option<[f32; 3]> {
        let mut min = [f32::MAX; 3];
        let mut max = [f32::MIN; 3];
        let mut any = false;
        let mut parts = Vec::new();
        for &r in roots {
            self.collect_class(r, "BasePart", &mut parts);
        }
        for p in parts {
            if let Some(Variant::Vector3(v)) = self.game.doc.prop(p, "Position") {
                for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                    min[i] = min[i].min(c);
                    max[i] = max[i].max(c);
                }
                any = true;
            }
        }
        any.then(|| {
            [
                (min[0] + max[0]) * 0.5,
                (min[1] + max[1]) * 0.5,
                (min[2] + max[2]) * 0.5,
            ]
        })
    }

    /// Motor6D joints under the selection (the Pose card's list).
    fn pose_joints(&self) -> Vec<Ref> {
        let mut out = Vec::new();
        for &r in &self.game.doc.selection {
            self.collect_class(r, "Motor6D", &mut out);
        }
        out
    }

    /// The rect the 2D GUI is projected into (same rule the drag path uses).
    fn gui_viewport(&self) -> Rect {
        rustudio_engine::gui::Gui::active_screen_rect(self.game.viewport_rect, false)
    }

    /// One Nudge tap on GUI targets: move (`size = false`) or resize along
    /// `axis` (0 = X/W, 1 = Y/H) by `delta_px` screen px, undo-grouped.
    fn nudge_gui_axis(&mut self, targets: &[Ref], axis: usize, size: bool, delta_px: f32) {
        let prop = if size { "Size" } else { "Position" };
        let mut edits = Vec::new();
        for &r in targets {
            let Some(Variant::UDim2(u)) = self.game.doc.prop(r, prop) else { continue };
            let pr = self
                .game
                .gui
                .parent_rect_of(&self.game.doc, r, self.gui_viewport());
            let s = self.game.gui.ancestor_ui_scale(&self.game.doc, r).max(1e-3);
            let a = if axis == 0 { u.x } else { u.y };
            let parent_px = if axis == 0 { pr.width().max(1.0) } else { pr.height().max(1.0) };
            let na = pt::apply_udim_delta(a, delta_px, parent_px, s);
            let nu = if axis == 0 {
                UDim2::new(na, u.y)
            } else {
                UDim2::new(u.x, na)
            };
            edits.push((r, rbx_dom_weak::ustr(prop), Variant::UDim2(nu)));
        }
        if !edits.is_empty() {
            let label = if size { "Resize GUI" } else { "Nudge GUI" };
            self.game.doc.set_props(label, edits, None);
        }
    }

    /// Align / distribute the selected GuiObjects (screen px deltas → UDim).
    fn align_gui(&mut self, deltas: Vec<Vec2>, label: &str) {
        let boxes = self.selected_gui_aabbs(self.gui_viewport());
        let mut edits = Vec::new();
        for (r, d) in boxes.iter().map(|(r, _)| *r).zip(&deltas) {
            if d.x.abs() < 0.01 && d.y.abs() < 0.01 {
                continue;
            }
            let Some(Variant::UDim2(u)) = self.game.doc.prop(r, "Position") else { continue };
            let pr = self
                .game
                .gui
                .parent_rect_of(&self.game.doc, r, self.gui_viewport());
            let s = self.game.gui.ancestor_ui_scale(&self.game.doc, r).max(1e-3);
            edits.push((
                r,
                rbx_dom_weak::ustr("Position"),
                Variant::UDim2(UDim2::new(
                    pt::apply_udim_delta(u.x, d.x, pr.width().max(1.0), s),
                    pt::apply_udim_delta(u.y, d.y, pr.height().max(1.0), s),
                )),
            ));
        }
        if !edits.is_empty() {
            self.game.doc.set_props(label, edits, None);
        }
    }
}

// ---------------------------------------------------------------- UI tab

impl Editor {
    /// UI > Nudge: px steppers for Position and Size of the selection.
    pub fn ui_nudge_button(&mut self, ui: &mut egui::Ui) {
        let edit = self.game.play.is_none();
        let sel = self.selected_gui_objects();
        let resp = ribbon_button(ui, "ruler-2", "Nudge", false, edit);
        popover_chevron(ui, &resp);
        let resp = resp.on_hover_text(t("Precise px nudge for Position and Size"));
        if !edit {
            return;
        }
        egui::Popup::menu(&resp)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(214.0);
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                card_title(ui, "Nudge — px");
                if sel.is_empty() {
                    hint(ui, "Select a GuiObject to nudge.");
                    return;
                }
                if let Some(v) = chip_row(ui, "nudge_step", &[1.0, 2.0, 4.0, 8.0], self.ui.precision.nudge_px) {
                    self.ui.precision.nudge_px = v;
                }
                let step = self.ui.precision.nudge_px as f64;
                let r0 = sel[0];
                let pr = self
                    .game
                    .gui
                    .parent_rect_of(&self.game.doc, r0, self.gui_viewport());
                let s = self.game.gui.ancestor_ui_scale(&self.game.doc, r0).max(1e-3);
                let zero = UDim2::new(UDim::new(0.0, 0), UDim::new(0.0, 0));
                let (pos, size) = (
                    match self.game.doc.prop(r0, "Position") {
                        Some(Variant::UDim2(u)) => u,
                        _ => zero,
                    },
                    match self.game.doc.prop(r0, "Size") {
                        Some(Variant::UDim2(u)) => u,
                        _ => zero,
                    },
                );
                let rows = [
                    ("X", pt::udim_px(pos.x, pr.width().max(1.0), s), 0usize, false),
                    ("Y", pt::udim_px(pos.y, pr.height().max(1.0), s), 1, false),
                    ("W", pt::udim_px(size.x, pr.width().max(1.0), s), 0, true),
                    ("H", pt::udim_px(size.y, pr.height().max(1.0), s), 1, true),
                ];
                for (label, disp, axis, is_size) in rows {
                    if let Some(v) = stepper_row(ui, &format!("nudge_{label}"), label, disp as f64, step, 0, (-1_000_000.0, 1_000_000.0)) {
                        let delta = v as f32 - disp;
                        if delta.abs() >= 0.5 {
                            self.nudge_gui_axis(&sel, axis, is_size, delta);
                        }
                    }
                }
            });
    }

    /// UI > Align: align to the selection's union + equal-gap distribute.
    pub fn ui_align_button(&mut self, ui: &mut egui::Ui) {
        let edit = self.game.play.is_none();
        let sel = self.selected_gui_objects();
        let resp = ribbon_button(ui, "align-left", "Align", false, edit);
        popover_chevron(ui, &resp);
        let resp = resp.on_hover_text(t("Align and distribute selected GuiObjects"));
        if !edit {
            return;
        }
        egui::Popup::menu(&resp)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(214.0);
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                card_title(ui, "Align");
                let enough = sel.len() >= 2;
                if !enough {
                    hint(ui, "Select two or more GuiObjects.");
                }
                ui.add_enabled_ui(enough, |ui| {
                    for row in [0usize, 1] {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                            let items = if row == 0 { &pt::ALIGN_LABELS[..3] } else { &pt::ALIGN_LABELS[3..] };
                            for (code, align) in items {
                                if chip(ui, "align", code, false, 62.0) {
                                    let boxes = self.selected_gui_aabbs(self.gui_viewport());
                                    let rects: Vec<Rect> = boxes.iter().map(|(_, r)| *r).collect();
                                    let deltas = pt::align_deltas(&rects, *align);
                                    self.align_gui(deltas, "Align GuiObjects");
                                    ui.close();
                                }
                            }
                        });
                    }
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                        if chip(ui, "dist", "Dist H", false, 96.0) {
                            let boxes = self.selected_gui_aabbs(self.gui_viewport());
                            let rects: Vec<Rect> = boxes.iter().map(|(_, r)| *r).collect();
                            let deltas = pt::distribute_deltas(&rects, true);
                            self.align_gui(deltas, "Distribute GuiObjects");
                            ui.close();
                        }
                        if chip(ui, "dist", "Dist V", false, 96.0) {
                            let boxes = self.selected_gui_aabbs(self.gui_viewport());
                            let rects: Vec<Rect> = boxes.iter().map(|(_, r)| *r).collect();
                            let deltas = pt::distribute_deltas(&rects, false);
                            self.align_gui(deltas, "Distribute GuiObjects");
                            ui.close();
                        }
                    });
                });
            });
    }

    /// UI > Text: size stepper, alignment, wrap and font chips.
    pub fn ui_text_button(&mut self, ui: &mut egui::Ui) {
        const FONTS: [(&str, &str, u32); 8] = [
            ("Arial", "Arial", 1),
            ("Arial B", "ArialBold", 2),
            ("Sans", "SourceSans", 3),
            ("Sans B", "SourceSansBold", 4),
            ("Gotham", "Gotham", 17),
            ("Gotham M", "GothamMedium", 18),
            ("Gotham B", "GothamBold", 19),
            ("Fredoka", "FredokaOne", 26),
        ];
        const ALIGN: [(&str, u32); 3] = [("L", 0), ("C", 2), ("R", 1)];
        let edit = self.game.play.is_none();
        let targets = self.text_targets();
        let resp = ribbon_button(ui, "text-size", "Text", false, edit);
        popover_chevron(ui, &resp);
        let resp = resp.on_hover_text(t("Text size, alignment, wrap and font"));
        if !edit {
            return;
        }
        egui::Popup::menu(&resp)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(214.0);
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                card_title(ui, "Text");
                if targets.is_empty() {
                    hint(ui, "Select a TextLabel, TextButton or TextBox.");
                    return;
                }
                let t0 = targets[0];
                // Size stepper.
                let cur_size = match self.game.doc.prop(t0, "TextSize") {
                    Some(Variant::Int32(v)) => v as f64,
                    Some(Variant::Float32(v)) => v as f64,
                    Some(Variant::Float64(v)) => v,
                    _ => 14.0,
                };
                if let Some(v) = chip_row(ui, "text_step", &[1.0, 2.0, 4.0], self.ui.precision.text_size_step) {
                    self.ui.precision.text_size_step = v;
                }
                if let Some(v) = stepper_row(
                    ui,
                    "text_size",
                    "Size",
                    cur_size,
                    self.ui.precision.text_size_step as f64,
                    0,
                    (1.0, 400.0),
                ) {
                    let n = v.round() as i32;
                    if n != cur_size as i32 {
                        let edits = targets
                            .iter()
                            .map(|&r| (r, rbx_dom_weak::ustr("TextSize"), Variant::Int32(n)))
                            .collect();
                        self.game.doc.set_props("Text Size", edits, None);
                    }
                }
                // Alignment + wrap.
                let cur_align = match self.game.doc.prop(t0, "TextXAlignment") {
                    Some(Variant::Enum(e)) => e.to_u32(),
                    _ => 0,
                };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    for (code, ord) in ALIGN {
                        if chip(ui, "text_align", code, cur_align == ord, 40.0) {
                            let edits = targets
                                .iter()
                                .map(|&r| {
                                    (
                                        r,
                                        rbx_dom_weak::ustr("TextXAlignment"),
                                        Variant::Enum(Enum::from_u32(ord)),
                                    )
                                })
                                .collect();
                            self.game.doc.set_props("Text Alignment", edits, None);
                        }
                    }
                    let wrapped = matches!(
                        self.game.doc.prop(t0, "TextWrapped"),
                        Some(Variant::Bool(true))
                    );
                    if chip(ui, "text_wrap", "Wrap", wrapped, 58.0) {
                        let edits = targets
                            .iter()
                            .map(|&r| (r, rbx_dom_weak::ustr("TextWrapped"), Variant::Bool(!wrapped)))
                            .collect();
                        self.game.doc.set_props("Text Wrap", edits, None);
                    }
                });
                // Font grid.
                let cur_font = match self.game.doc.prop(t0, "Font") {
                    Some(Variant::Enum(e)) => e.to_u32(),
                    _ => u32::MAX,
                };
                for row in FONTS.chunks(4) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                        for (short, _full, ord) in row {
                            if chip(ui, "text_font", short, cur_font == *ord, 49.0) {
                                let edits = targets
                                    .iter()
                                    .map(|&r| {
                                        (r, rbx_dom_weak::ustr("Font"), Variant::Enum(Enum::from_u32(*ord)))
                                    })
                                    .collect();
                                self.game.doc.set_props("Text Font", edits, None);
                            }
                        }
                    });
                }
            });
    }

    /// UI > Snap: cycles the GUI px grid off → 2 → 4 → 8 → 16.
    pub fn ui_snap_button(&mut self, ui: &mut egui::Ui) {
        let edit = self.game.play.is_none();
        let g = self.ui.precision.gui_grid_px;
        let resp = ribbon_button(ui, "magnet", "Snap", g > 0, edit);
        let tip = if g > 0 {
            format!("GUI snap: {g} px — tap to change")
        } else {
            t("GUI snap off — tap to enable").to_string()
        };
        let resp = resp.on_hover_text(tip);
        if edit && resp.clicked() {
            self.ui.precision.gui_grid_px = match g {
                0 => 2,
                2 => 4,
                4 => 8,
                8 => 16,
                _ => 0,
            };
        }
    }

    /// UI > Device: cycles a device frame preview (aspect-fit + label).
    pub fn ui_device_button(&mut self, ui: &mut egui::Ui) {
        let edit = self.game.play.is_none();
        let cur = self.ui.precision.device;
        let resp = ribbon_button(ui, "device-mobile", "Device", cur.is_some(), edit);
        let tip = match cur {
            Some(i) => {
                let &(name, w, h) = &pt::DEVICES[i];
                format!("{name} {w}×{h} — tap for next")
            }
            None => t("Device preview off — tap for a device frame").to_string(),
        };
        let resp = resp.on_hover_text(tip);
        if edit && resp.clicked() {
            self.ui.precision.device = match cur {
                None => Some(0),
                Some(i) if i + 1 < pt::DEVICES.len() => Some(i + 1),
                Some(_) => None,
            };
        }
    }
}

// ---------------------------------------------------------------- Model tab

impl Editor {
    /// Model > Nudge: studs/degrees steppers for Position, Size, Orientation.
    pub fn model_nudge_button(&mut self, ui: &mut egui::Ui) {
        let edit = self.game.play.is_none();
        let targets = self.selected_parts();
        let resp = ribbon_button(ui, "target", "Nudge", false, edit);
        popover_chevron(ui, &resp);
        let resp = resp.on_hover_text(t("Precise steppers for Position, Size and Rotation"));
        if !edit {
            return;
        }
        egui::Popup::menu(&resp)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                if targets.is_empty() {
                    ui.set_width(214.0);
                    card_title(ui, "Nudge");
                    hint(ui, "Select one or more parts.");
                    return;
                }
                self.model_nudge_card_ui(ui, targets);
            });
    }

    /// The shared studs/degrees card (Model > Nudge and Avatar > Offset).
    pub fn model_nudge_card_ui(&mut self, ui: &mut egui::Ui, targets: Vec<Ref>) {
        ui.set_width(214.0);
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        card_title(ui, "Nudge — studs / °");
        if let Some(v) = chip_row(ui, "step_pos", &[0.1, 0.25, 0.5, 1.0], self.ui.precision.step_pos) {
            self.ui.precision.step_pos = v;
        }
        let step = self.ui.precision.step_pos as f64;
        let dec = if step < 1.0 { 2 } else { 1 };
        let t0 = targets[0];
        let (pos, size, ori) = (
            match self.game.doc.prop(t0, "Position") {
                Some(Variant::Vector3(v)) => [v.x, v.y, v.z],
                _ => [0.0; 3],
            },
            match self.game.doc.prop(t0, "Size") {
                Some(Variant::Vector3(v)) => [v.x, v.y, v.z],
                _ => [0.0; 3],
            },
            match self.game.doc.prop(t0, "Orientation") {
                Some(Variant::Vector3(v)) => [v.x, v.y, v.z],
                _ => [0.0; 3],
            },
        );
        for (axis, label) in [(0usize, "X"), (1, "Y"), (2, "Z")] {
            let v = pos[axis];
            if let Some(nv) = stepper_row(
                ui,
                &format!("pos_{label}"),
                label,
                v as f64,
                step,
                dec,
                (-1_000_000.0, 1_000_000.0),
            ) {
                let delta = nv as f32 - v;
                if delta.abs() > f32::EPSILON {
                    let mut edits = Vec::new();
                    for &r in &targets {
                        if let Some(Variant::Vector3(p)) = self.game.doc.prop(r, "Position") {
                            let mut n = [p.x, p.y, p.z];
                            n[axis] += delta;
                            edits.push((
                                r,
                                rbx_dom_weak::ustr("Position"),
                                Variant::Vector3(rbx_dom_weak::types::Vector3::new(n[0], n[1], n[2])),
                            ));
                        }
                    }
                    if !edits.is_empty() {
                        self.game.doc.set_props("Nudge Position", edits, None);
                    }
                }
            }
        }
        card_title(ui, "Size");
        for (axis, label) in [(0usize, "W"), (1, "H"), (2, "D")] {
            let v = size[axis];
            if let Some(nv) = stepper_row(
                ui,
                &format!("size_{label}"),
                label,
                v as f64,
                step,
                dec,
                (0.0, 1_000_000.0),
            ) {
                let delta = nv as f32 - v;
                if delta.abs() > f32::EPSILON {
                    let mut edits = Vec::new();
                    for &r in &targets {
                        if let Some(Variant::Vector3(p)) = self.game.doc.prop(r, "Size") {
                            let mut n = [p.x, p.y, p.z];
                            n[axis] = (n[axis] + delta).max(0.05);
                            edits.push((
                                r,
                                rbx_dom_weak::ustr("Size"),
                                Variant::Vector3(rbx_dom_weak::types::Vector3::new(n[0], n[1], n[2])),
                            ));
                        }
                    }
                    if !edits.is_empty() {
                        self.game.doc.set_props("Resize Parts", edits, None);
                    }
                }
            }
        }
        if let Some(v) = chip_row(ui, "step_rot", &[1.0, 5.0, 15.0], self.ui.precision.step_rot) {
            self.ui.precision.step_rot = v;
        }
        card_title(ui, "Rotation");
        let rstep = self.ui.precision.step_rot as f64;
        for (axis, label) in [(0usize, "X"), (1, "Y"), (2, "Z")] {
            let v = ori[axis];
            if let Some(nv) = stepper_row(
                ui,
                &format!("rot_{label}"),
                label,
                v as f64,
                rstep,
                1,
                (-360.0, 360.0),
            ) {
                let delta = nv as f32 - v;
                if delta.abs() > f32::EPSILON {
                    let mut edits = Vec::new();
                    for &r in &targets {
                        if let Some(Variant::Vector3(o)) = self.game.doc.prop(r, "Orientation") {
                            let mut n = [o.x, o.y, o.z];
                            n[axis] = (n[axis] + delta + 180.0).rem_euclid(360.0) - 180.0;
                            edits.push((
                                r,
                                rbx_dom_weak::ustr("Orientation"),
                                Variant::Vector3(rbx_dom_weak::types::Vector3::new(n[0], n[1], n[2])),
                            ));
                        }
                    }
                    if !edits.is_empty() {
                        self.game.doc.set_props("Rotate Parts", edits, None);
                    }
                }
            }
        }
    }

    /// Model > Measure: tap two parts, the viewport draws the distance.
    pub fn model_measure_button(&mut self, ui: &mut egui::Ui) {
        let edit = self.game.play.is_none();
        let on = self.ui.precision.measure_on;
        let resp = ribbon_button(ui, "ruler-measure", "Measure", on, edit);
        let resp = resp.on_hover_text(t("Tap two parts to measure the distance between them"));
        if edit && resp.clicked() {
            self.ui.precision.measure_on = !on;
            if self.ui.precision.measure_on {
                self.ui.precision.measure = None;
            }
        }
    }

    /// Model > Array: duplicate N copies along an axis with spacing.
    pub fn model_array_button(&mut self, ui: &mut egui::Ui) {
        let edit = self.game.play.is_none();
        let targets = self.selected_parts();
        let resp = ribbon_button(ui, "copy", "Array", false, edit);
        popover_chevron(ui, &resp);
        let resp = resp.on_hover_text(t("Duplicate the selection along an axis"));
        if !edit {
            return;
        }
        egui::Popup::menu(&resp)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(214.0);
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                card_title(ui, "Array");
                if targets.is_empty() {
                    hint(ui, "Select one or more parts.");
                    return;
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    for (i, name) in pt::MIRROR_AXES.iter().enumerate() {
                        if chip(ui, "array_axis", name, self.ui.precision.array_axis == i, 62.0) {
                            self.ui.precision.array_axis = i;
                        }
                    }
                });
                if let Some(v) = stepper_row(
                    ui,
                    "array_count",
                    "Count",
                    self.ui.precision.array_count as f64,
                    1.0,
                    0,
                    (1.0, 64.0),
                ) {
                    self.ui.precision.array_count = v.round().clamp(1.0, 64.0) as u32;
                }
                if let Some(v) = stepper_row(
                    ui,
                    "array_gap",
                    "Gap",
                    self.ui.precision.array_spacing as f64,
                    0.5,
                    1,
                    (-1000.0, 1000.0),
                ) {
                    self.ui.precision.array_spacing = v as f32;
                }
                if action_btn(ui, "Create array", true) {
                    let mut off = [0.0f32; 3];
                    off[self.ui.precision.array_axis] = self.ui.precision.array_spacing;
                    let new = self
                        .game
                        .doc
                        .duplicate_array(&targets, off, self.ui.precision.array_count);
                    if !new.is_empty() {
                        self.select(new);
                    }
                    ui.close();
                }
            });
    }

    /// Model > Mirror: one copy reflected across the selection's centre.
    pub fn model_mirror_button(&mut self, ui: &mut egui::Ui) {
        let edit = self.game.play.is_none();
        let targets = self.selected_parts();
        let resp = ribbon_button(ui, "flip-horizontal", "Mirror", false, edit);
        popover_chevron(ui, &resp);
        let resp = resp.on_hover_text(t("Duplicate mirrored across the selection centre"));
        if !edit {
            return;
        }
        egui::Popup::menu(&resp)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(214.0);
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                card_title(ui, "Mirror");
                if targets.is_empty() {
                    hint(ui, "Select one or more parts.");
                    return;
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    for (i, name) in pt::MIRROR_AXES.iter().enumerate() {
                        if chip(ui, "mirror_axis", name, self.ui.precision.mirror_axis == i, 62.0) {
                            self.ui.precision.mirror_axis = i;
                        }
                    }
                });
                if action_btn(ui, "Duplicate mirrored", true) {
                    if let Some(center) = self.parts_center(&targets) {
                        let new = self.game.doc.duplicate_mirrored(&targets, self.ui.precision.mirror_axis, center);
                        if !new.is_empty() {
                            self.select(new);
                        }
                    }
                    ui.close();
                }
            });
    }
}

// ---------------------------------------------------------------- Avatar tab

impl Editor {
    /// Avatar > Pose: per-joint rotation steppers on Motor6D.Transform.
    pub fn avatar_pose_button(&mut self, ui: &mut egui::Ui) {
        let edit = self.game.play.is_none();
        let joints = self.pose_joints();
        let resp = ribbon_button(ui, "walk", "Pose", false, edit);
        popover_chevron(ui, &resp);
        let resp = resp.on_hover_text(t("Rotate a character's joints numerically"));
        if !edit {
            return;
        }
        egui::Popup::menu(&resp)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(214.0);
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                card_title(ui, "Pose");
                if joints.is_empty() {
                    hint(ui, "Select a character to list its joints.");
                    return;
                }
                // Keep a stale selection honest.
                if self
                    .ui
                    .precision
                    .pose_joint
                    .is_some_and(|j| !joints.contains(&j))
                {
                    self.ui.precision.pose_joint = None;
                }
                egui::ScrollArea::vertical()
                    .id_salt("pose_joints")
                    .max_height(132.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for &j in &joints {
                            let name = self
                                .game
                                .doc
                                .dom
                                .get_by_ref(j)
                                .map(|i| i.name.to_string())
                                .unwrap_or_else(|| "Joint".into());
                            let on = self.ui.precision.pose_joint == Some(j);
                            if chip(ui, "pose_joint", &name, on, 190.0) {
                                self.ui.precision.pose_joint = Some(j);
                            }
                        }
                    });
                let Some(j) = self.ui.precision.pose_joint else { return };
                let cur = match self.game.doc.prop(j, "Transform") {
                    Some(Variant::CFrame(cf)) => Xform::from_cframe(&cf),
                    _ => Xform { pos: glam::Vec3::ZERO, rot: Mat3::IDENTITY },
                };
                let q = Quat::from_mat3(&cur.rot);
                let (ex, ey, ez) = q.to_euler(EulerRot::XYZ);
                let mut euler = [ex.to_degrees(), ey.to_degrees(), ez.to_degrees()];
                let step = self.ui.precision.step_rot as f64;
                if let Some(v) = chip_row(ui, "pose_step", &[1.0, 5.0, 15.0], self.ui.precision.step_rot) {
                    self.ui.precision.step_rot = v;
                }
                let mut changed = false;
                for (axis, label) in [(0usize, "X"), (1, "Y"), (2, "Z")] {
                    if let Some(nv) = stepper_row(
                        ui,
                        &format!("pose_{label}"),
                        label,
                        euler[axis] as f64,
                        step,
                        1,
                        (-180.0, 180.0),
                    ) {
                        euler[axis] = nv as f32;
                        changed = true;
                    }
                }
                if changed {
                    let nq = Quat::from_euler(
                        EulerRot::XYZ,
                        euler[0].to_radians(),
                        euler[1].to_radians(),
                        euler[2].to_radians(),
                    );
                    let next = Xform {
                        pos: cur.pos,
                        rot: Mat3::from_quat(nq),
                    };
                    self.game.doc.set_props(
                        "Pose Joint",
                        vec![(
                            j,
                            rbx_dom_weak::ustr("Transform"),
                            Variant::CFrame(next.to_cframe()),
                        )],
                        None,
                    );
                }
                if action_btn(ui, "Reset joint", true) {
                    let id = Xform {
                        pos: glam::Vec3::ZERO,
                        rot: Mat3::IDENTITY,
                    };
                    self.game.doc.set_props(
                        "Reset Pose",
                        vec![(
                            j,
                            rbx_dom_weak::ustr("Transform"),
                            Variant::CFrame(id.to_cframe()),
                        )],
                        None,
                    );
                }
            });
    }

    /// Avatar > Body scale: the Humanoid's four NumberValue scales.
    pub fn avatar_scale_button(&mut self, ui: &mut egui::Ui) {
        const SCALES: [(&str, &str); 4] = [
            ("H", "BodyHeightScale"),
            ("W", "BodyWidthScale"),
            ("D", "BodyDepthScale"),
            ("Head", "HeadScale"),
        ];
        let edit = self.game.play.is_none();
        let humanoid = self.find_humanoid();
        let resp = ribbon_button(ui, "scale", "Scale", false, edit);
        popover_chevron(ui, &resp);
        let resp = resp.on_hover_text(t("Body height, width, depth and head scale"));
        if !edit {
            return;
        }
        egui::Popup::menu(&resp)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(214.0);
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                card_title(ui, "Body scale");
                let Some(h) = humanoid else {
                    hint(ui, "Select a character with a Humanoid.");
                    return;
                };
                for (label, child) in SCALES {
                    let cur = self.scale_value(h, child).unwrap_or(1.0);
                    if let Some(v) = stepper_row(ui, child, label, cur, 0.01, 2, (0.25, 4.0)) {
                        self.set_scale_value(h, child, v);
                    }
                }
            });
    }

    /// Avatar > Offset: the Nudge card aimed at the Accessory's Handle.
    pub fn avatar_offset_button(&mut self, ui: &mut egui::Ui) {
        let edit = self.game.play.is_none();
        let handles = self.accessory_handles();
        let resp = ribbon_button(ui, "hanger", "Offset", false, edit);
        popover_chevron(ui, &resp);
        let resp = resp.on_hover_text(t("Nudge the selected Accessory's Handle"));
        if !edit {
            return;
        }
        egui::Popup::menu(&resp)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                if handles.is_empty() {
                    ui.set_width(214.0);
                    card_title(ui, "Accessory offset");
                    hint(ui, "Select an Accessory (or its Handle).");
                    return;
                }
                self.model_nudge_card_ui(ui, handles);
            });
    }

    /// Current value of a Humanoid's scale NumberValue (None = not created).
    fn scale_value(&self, humanoid: Ref, child: &str) -> Option<f64> {
        let inst = self.game.doc.dom.get_by_ref(humanoid)?;
        for &c in inst.children() {
            let ci = self.game.doc.dom.get_by_ref(c)?;
            if ci.name.to_string() != child {
                continue;
            }
            return match ci.properties.get(&rbx_dom_weak::ustr("Value")) {
                Some(Variant::Float64(v)) => Some(*v),
                Some(Variant::Float32(v)) => Some(*v as f64),
                Some(Variant::Int32(v)) => Some(*v as f64),
                _ => None,
            };
        }
        None
    }

    /// Writes a scale value, creating the NumberValue on first use (one
    /// undo step either way).
    fn set_scale_value(&mut self, humanoid: Ref, child: &str, v: f64) {
        if let Some(c) = self.find_scale_child(humanoid, child) {
            self.game.doc.set_props(
                "Set Body Scale",
                vec![(c, rbx_dom_weak::ustr("Value"), Variant::Float64(v))],
                None,
            );
        } else {
            self.game.doc.insert(
                humanoid,
                rbx_dom_weak::InstanceBuilder::new("NumberValue")
                    .with_name(child)
                    .with_property("Value", Variant::Float64(v)),
            );
        }
    }

    fn find_scale_child(&self, humanoid: Ref, child: &str) -> Option<Ref> {
        let inst = self.game.doc.dom.get_by_ref(humanoid)?;
        inst.children()
            .iter()
            .copied()
            .find(|&c| {
                self.game
                    .doc
                    .dom
                    .get_by_ref(c)
                    .is_some_and(|i| i.name.to_string() == child)
            })
    }
}
