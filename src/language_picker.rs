//! First-launch language picker.
//!
//! Shown once, on the very first launch after install, before the Bootstrapper
//! and the Start Page. The person picks the language for the whole app — the
//! choice is persisted (`rustudio-core::i18n::set_and_persist`) and immediately
//! applies to every screen, including the Studio workspace. Tapping a row
//! previews that language live (the picker's own text switches), and
//! **Continue** confirms it. On later launches a language is already saved, so
//! this screen stays hidden.
//!
//! The layout mirrors `changelog_screen`: a fullscreen themed `Area` in the
//! foreground with a pointer-consuming backdrop, a centered column, a
//! scrollable card, and a pinned footer button.

use std::time::Instant;

use egui::{CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use rustudio_core::i18n::{self, Language};

use crate::studio_ui::theme;

const ANIM_DURATION_SECS: f32 = 0.24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanguageAction {
    None,
    Finished,
}

pub struct LanguagePicker {
    /// True until a language has been chosen and confirmed.
    active: bool,
    /// The highlighted row (previewed live; persisted only on Continue).
    selected: Language,
    search: String,
    shown_at: Option<Instant>,
}

impl Default for LanguagePicker {
    fn default() -> Self {
        Self::start()
    }
}

impl LanguagePicker {
    /// Builds the picker. Loads any persisted language into the active slot;
    /// if one exists the picker is inert (later launches), otherwise it shows.
    pub fn start() -> Self {
        let already_chosen = i18n::load_from_settings();
        Self {
            active: !already_chosen,
            selected: i18n::current(),
            search: String::new(),
            shown_at: None,
        }
    }

    /// An inert picker that never shows (tests / harness / forced language).
    pub fn hidden() -> Self {
        Self {
            active: false,
            selected: i18n::current(),
            search: String::new(),
            shown_at: None,
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Renders the fullscreen picker. Returns [`LanguageAction::Finished`]
    /// once the person taps **Continue** (the choice is already persisted).
    pub fn show(&mut self, ctx: &egui::Context) -> LanguageAction {
        if !self.active {
            return LanguageAction::None;
        }

        let now = Instant::now();
        let shown_at = *self.shown_at.get_or_insert(now);
        let raw_t = (now.saturating_duration_since(shown_at).as_secs_f32() / ANIM_DURATION_SECS)
            .clamp(0.0, 1.0);
        let anim = 1.0 - (1.0 - raw_t).powi(3);
        if raw_t < 1.0 {
            ctx.request_repaint();
            crate::motion::mark_ui_anim(ctx);
        }

        let pal = theme::current();
        let screen = ctx.content_rect();
        let mut action = LanguageAction::None;
        let slide_y = (1.0 - anim) * 16.0;

        egui::Area::new(egui::Id::new("first_launch_language_picker"))
            .fixed_pos(screen.min)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                ui.set_max_size(screen.size());

                // Fullscreen backdrop that consumes pointer events underneath.
                let bg = ui.allocate_rect(screen, Sense::click_and_drag());
                ui.painter().rect_filled(bg.rect, 0.0, pal.canvas);

                let col_w = (screen.width() - 32.0).clamp(280.0, 560.0);
                let top_pad = (screen.height() * 0.05).clamp(18.0, 44.0) + slide_y;
                let bottom_pad = (screen.height() * 0.04).clamp(16.0, 32.0);
                let col_x = screen.center().x - col_w * 0.5;
                let col_rect = Rect::from_min_max(
                    Pos2::new(col_x, screen.min.y + top_pad),
                    Pos2::new(
                        col_x + col_w,
                        (screen.max.y - bottom_pad).max(screen.min.y + top_pad + 240.0),
                    ),
                );

                ui.scope_builder(egui::UiBuilder::new().max_rect(col_rect), |ui| {
                    ui.set_width(col_w);
                    ui.multiply_opacity(anim);

                    // ---- Header: logo + title + subtitle ----
                    ui.vertical_centered(|ui| {
                        crate::icons::logo(ui, 46.0);
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(i18n::t("Choose your language"))
                                .size(23.0)
                                .strong()
                                .color(pal.text),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(i18n::t(
                                "Select the language for the entire app. You can change it later in Settings.",
                            ))
                            .size(12.5)
                            .color(pal.text_muted),
                        );
                    });

                    ui.add_space(14.0);

                    // ---- Search box ----
                    search_box(ui, &mut self.search, col_w, &pal);

                    ui.add_space(12.0);

                    // Reserve room for the pinned Continue footer.
                    let footer_h = 60.0;
                    let list_h = (ui.available_height() - footer_h).max(150.0);

                    // ---- Scrollable language list card ----
                    egui::Frame::new()
                        .fill(pal.card)
                        .stroke(Stroke::new(1.0, pal.border))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_width((col_w - 20.0).max(220.0));
                            ui.set_min_height((list_h - 16.0).max(120.0));
                            ui.set_max_height((list_h - 16.0).max(120.0));

                            let query = self.search.trim().to_lowercase();
                            let matches: Vec<Language> = Language::ALL
                                .into_iter()
                                .filter(|l| {
                                    query.is_empty()
                                        || l.native_name().to_lowercase().contains(&query)
                                        || l.english_name().to_lowercase().contains(&query)
                                        || l.code().contains(&query)
                                })
                                .collect();

                            egui::ScrollArea::vertical()
                                .id_salt("language_picker_scroll")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 6.0;
                                    if matches.is_empty() {
                                        ui.add_space(18.0);
                                        ui.vertical_centered(|ui| {
                                            ui.label(
                                                RichText::new(i18n::t("No results"))
                                                    .size(13.0)
                                                    .color(pal.text_muted),
                                            );
                                        });
                                    }
                                    for lang in matches {
                                        let row_w = ui.available_width();
                                        if language_row(ui, lang, self.selected == lang, row_w, &pal)
                                            .clicked()
                                        {
                                            self.selected = lang;
                                            // Live preview: switch the whole UI
                                            // (and this picker) to the language.
                                            i18n::set(lang);
                                        }
                                    }
                                    ui.add_space(4.0);
                                });
                        });

                    ui.add_space(14.0);

                    // ---- Pinned Continue button ----
                    if continue_button(ui, col_w, &pal).clicked() {
                        i18n::set_and_persist(self.selected);
                        self.active = false;
                        action = LanguageAction::Finished;
                    }
                });
            });

        action
    }
}

/// A touch-friendly language row: native name over English name, with a check
/// badge when selected. Painted manually to match the app's custom widgets.
fn language_row(
    ui: &mut egui::Ui,
    lang: Language,
    selected: bool,
    width: f32,
    pal: &theme::ThemePalette,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 54.0), Sense::click());
    let hov = resp.hovered();
    let p = ui.painter();

    let fill = if selected {
        pal.accent_soft
    } else if hov {
        pal.card_hover
    } else {
        pal.card
    };
    p.rect_filled(rect, CornerRadius::same(9), fill);
    if selected {
        p.rect_stroke(
            rect,
            CornerRadius::same(9),
            Stroke::new(1.5, pal.accent),
            egui::StrokeKind::Inside,
        );
    } else if hov {
        p.rect_stroke(
            rect,
            CornerRadius::same(9),
            Stroke::new(1.0, pal.border),
            egui::StrokeKind::Inside,
        );
    }

    // Left accent dot / language glyph.
    let badge = Rect::from_center_size(Pos2::new(rect.min.x + 26.0, rect.center().y), Vec2::splat(26.0));
    p.rect_filled(
        badge,
        CornerRadius::same(13),
        if selected { pal.accent } else { pal.pill_bg },
    );
    crate::plush::paint(
        p,
        badge.shrink(5.0),
        "language",
        if selected { pal.text_on_accent } else { pal.text_muted },
    );

    let text_x = rect.min.x + 48.0;
    p.text(
        Pos2::new(text_x, rect.center().y - 9.0),
        egui::Align2::LEFT_CENTER,
        lang.native_name(),
        FontId::proportional(15.5),
        pal.text,
    );
    p.text(
        Pos2::new(text_x, rect.center().y + 10.0),
        egui::Align2::LEFT_CENTER,
        lang.english_name(),
        FontId::proportional(11.5),
        pal.text_muted,
    );

    // Right check badge when selected.
    if selected {
        let cr = Rect::from_center_size(
            Pos2::new(rect.max.x - 24.0, rect.center().y),
            Vec2::splat(20.0),
        );
        crate::plush::paint(p, cr, "circle-check-filled", pal.accent);
    }

    if hov {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn search_box(ui: &mut egui::Ui, value: &mut String, width: f32, pal: &theme::ThemePalette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 38.0), Sense::hover());
    // Clone the painter so it does not hold an immutable borrow of `ui` across
    // the mutable `ui.put` below (the focus ring is painted after the edit).
    let p = ui.painter().clone();
    p.rect_filled(rect, CornerRadius::same(9), pal.panel_alt);
    p.rect_stroke(
        rect,
        CornerRadius::same(9),
        Stroke::new(1.0, pal.border),
        egui::StrokeKind::Inside,
    );
    let ir = Rect::from_center_size(Pos2::new(rect.min.x + 18.0, rect.center().y), Vec2::splat(16.0));
    crate::plush::paint(&p, ir, "search", pal.text_muted);

    let edit_id = ui.id().with("language_search");
    let text_rect = Rect::from_min_max(
        Pos2::new(rect.min.x + 34.0, rect.min.y + 4.0),
        Pos2::new(rect.max.x - 12.0, rect.max.y - 4.0),
    );
    let resp = ui.put(
        text_rect,
        egui::TextEdit::singleline(value)
            .id(edit_id)
            .frame(egui::Frame::NONE)
            .font(FontId::proportional(13.5))
            .text_color(pal.text)
            .hint_text(RichText::new(i18n::t("Search languages…")).color(pal.text_dim))
            .vertical_align(egui::Align::Center),
    );
    if resp.has_focus() {
        p.rect_stroke(
            rect,
            CornerRadius::same(9),
            Stroke::new(1.5, pal.accent),
            egui::StrokeKind::Inside,
        );
    }
}

fn continue_button(ui: &mut egui::Ui, width: f32, pal: &theme::ThemePalette) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 46.0), Sense::click());
    let p = ui.painter();
    let fill = if resp.is_pointer_button_down_on() {
        pal.accent.gamma_multiply(0.85)
    } else if resp.hovered() {
        pal.accent_hover
    } else {
        pal.accent
    };
    p.rect_filled(rect, CornerRadius::same(10), fill);

    let label = i18n::t("Continue");
    let font = FontId::proportional(15.0);
    let galley = p.layout_no_wrap(label.into_owned(), font, pal.text_on_accent);
    let icon_sz = 17.0;
    let gap = 8.0;
    let total_w = galley.size().x + gap + icon_sz;
    let start_x = rect.center().x - total_w * 0.5;
    p.galley(
        Pos2::new(start_x, rect.center().y - galley.size().y * 0.5),
        galley,
        pal.text_on_accent,
    );
    let icon_rect = Rect::from_center_size(
        Pos2::new(start_x + total_w - icon_sz * 0.5, rect.center().y),
        Vec2::splat(icon_sz),
    );
    crate::plush::paint(p, icon_rect, "chevron-right", pal.text_on_accent);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}
