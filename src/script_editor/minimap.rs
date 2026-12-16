//! Syntax-shaped, cached minimap for the real source buffer.
//!
//! Bars are token spans rather than arbitrary grey lines: indentation,
//! comments, strings, keywords and declarations remain recognisable at a
//! glance. Short files stay at the top at a natural miniature line pitch
//! instead of being stretched vertically to fill the panel.

use std::collections::HashSet;

use egui::{Color32, Id, Rect, Sense, Stroke, Vec2};
use rbx_dom_weak::types::Ref;

use super::{find_matches_in_text, line_of_byte, tokenize, FindReplaceState, ScriptSymbol, Tok};
use crate::studio_ui::theme::ThemePalette;

const MAX_SAMPLED_LINES: usize = 1_600;
const NATURAL_ROW_PITCH: f32 = 3.5;
const MINIMAP_COLUMNS: f32 = 88.0;

#[derive(Clone, Debug)]
struct Segment {
    column: usize,
    len: usize,
    tok: Tok,
}

#[derive(Clone, Debug)]
struct Row {
    line: usize,
    preview: String,
    declaration: bool,
    error: bool,
    find_match: bool,
    segments: Vec<Segment>,
}

#[derive(Default)]
pub(super) struct MinimapCache {
    source: Option<String>,
    query: String,
    find_open: bool,
    match_case: bool,
    lines: usize,
    used_h: f32,
    rows: Vec<Row>,
}

impl MinimapCache {
    fn rebuild(
        &mut self,
        text: &str,
        symbols: &[ScriptSymbol],
        error_line: Option<usize>,
        find: &FindReplaceState,
        height: f32,
    ) {
        let declarations: HashSet<usize> = symbols.iter().map(|s| s.line).collect();
        let find_lines: HashSet<usize> = if find.open && !find.query.is_empty() {
            find_matches_in_text(text, &find.query, find.match_case)
                .into_iter()
                .map(|(range, _)| line_of_byte(text, range.start))
                .collect()
        } else {
            HashSet::new()
        };
        let source_lines: Vec<&str> = text.split('\n').collect();
        let mut line_starts = Vec::with_capacity(source_lines.len());
        let mut byte_offset = 0usize;
        for line in &source_lines {
            line_starts.push(byte_offset);
            byte_offset += line.len() + 1;
        }
        // Whole-document tokenization carries long comments/strings across
        // row boundaries; each miniature row clips those real spans.
        let tokens = tokenize(text);
        self.lines = source_lines.len().max(1);
        let track_h = (height - 16.0).max(1.0);
        let pitch = (track_h / self.lines as f32).min(NATURAL_ROW_PITCH);
        self.used_h = (self.lines as f32 * pitch).min(track_h).max(pitch);
        let stride = self.lines.div_ceil(MAX_SAMPLED_LINES).max(1);
        self.rows.clear();
        let mut index = 0usize;
        let mut token_cursor = 0usize;
        while index < source_lines.len() {
            // In a sampled bucket, prefer a non-empty source line so a large
            // file's overview does not disappear into its blank-line rhythm.
            let end = (index + stride).min(source_lines.len());
            let chosen = (index..end)
                .find(|&i| !source_lines[i].trim().is_empty())
                .unwrap_or(index);
            let line = source_lines[chosen].trim_end_matches('\r');
            if !line.trim().is_empty() {
                let mut column = 0usize;
                let mut segments: Vec<Segment> = Vec::new();
                let line_start = line_starts[chosen];
                let line_end = line_start + line.len();
                while tokens.get(token_cursor).is_some_and(|(range, _)| range.end <= line_start) {
                    token_cursor += 1;
                }
                // Sampled rows advance monotonically, so each token is skipped
                // at most once instead of rescanning the document per row.
                for (range, tok) in &tokens[token_cursor..] {
                    if range.start >= line_end {
                        break;
                    }
                    let start_byte = range.start.max(line_start);
                    let end_byte = range.end.min(line_end);
                    let slice = &text[start_byte..end_byte];
                    let len = slice.chars().count();
                    if *tok != Tok::Plain || !slice.trim().is_empty() {
                        let start = column.min(MINIMAP_COLUMNS as usize);
                        let kept = len.min(MINIMAP_COLUMNS as usize - start);
                        if kept > 0 {
                            if let Some(last) = segments.last_mut().filter(|last| {
                                last.tok == *tok && last.column + last.len == start
                            }) {
                                last.len += kept;
                            } else {
                                segments.push(Segment { column: start, len: kept, tok: *tok });
                            }
                        }
                    }
                    column += len;
                    if column >= MINIMAP_COLUMNS as usize {
                        break;
                    }
                }
                self.rows.push(Row {
                    line: chosen + 1,
                    preview: line.trim().chars().take(100).collect(),
                    declaration: (index..end).any(|i| declarations.contains(&(i + 1))),
                    error: error_line.is_some_and(|line| line > index && line <= end),
                    find_match: (index..end).any(|i| find_lines.contains(&(i + 1))),
                    segments,
                });
            }
            index = end;
        }
        self.source = Some(text.to_string());
        self.query = find.query.clone();
        self.find_open = find.open;
        self.match_case = find.match_case;
    }

    fn sync(
        &mut self,
        text: &str,
        symbols: &[ScriptSymbol],
        error_line: Option<usize>,
        find: &FindReplaceState,
        height: f32,
    ) {
        let size_changed = (self.used_h - minimap_used_height(self.lines, height)).abs() > 0.5;
        if self.source.as_deref() != Some(text)
            || self.query != find.query
            || self.find_open != find.open
            || self.match_case != find.match_case
            || size_changed
        {
            self.rebuild(text, symbols, error_line, find, height);
        } else if let Some(error) = error_line {
            // Syntax state settles after the text cache; keep the marker live
            // without re-tokenising the source.
            for row in &mut self.rows {
                row.error = row.line == error;
            }
        } else if self.rows.iter().any(|r| r.error) {
            for row in &mut self.rows {
                row.error = false;
            }
        }
    }
}

fn minimap_used_height(lines: usize, height: f32) -> f32 {
    let lines = lines.max(1);
    let track_h = (height - 16.0).max(1.0);
    (lines as f32 * (track_h / lines as f32).min(NATURAL_ROW_PITCH))
        .min(track_h)
        .max(track_h / lines as f32)
}

#[derive(Clone, Copy, Debug)]
struct Viewport {
    track: Rect,
    thumb: Rect,
    max_offset: f32,
}

fn viewport_geometry(rect: Rect, content_h: f32, view_h: f32, offset: f32) -> Viewport {
    let track = Rect::from_min_max(
        egui::pos2(rect.right() - 9.0, rect.top() + 8.0),
        egui::pos2(rect.right() - 4.0, rect.bottom() - 8.0),
    );
    let max_offset = (content_h - view_h).max(0.0);
    let thumb_h = if max_offset > 1.0 {
        (track.height() * (view_h / content_h).clamp(0.02, 1.0)).clamp(24.0, track.height())
    } else {
        track.height()
    };
    let travel = (track.height() - thumb_h).max(0.0);
    let t = if max_offset > 1.0 { (offset / max_offset).clamp(0.0, 1.0) } else { 0.0 };
    let thumb = Rect::from_min_size(
        egui::pos2(track.left(), track.top() + travel * t),
        Vec2::new(track.width(), thumb_h),
    );
    Viewport { track, thumb, max_offset }
}

/// Scroll offset for a click (centres the thumb) or drag (preserves where the
/// thumb was grabbed, so it never jumps under the pointer).
fn offset_at_pointer(pointer_y: f32, viewport: Viewport, grab: Option<f32>) -> f32 {
    if viewport.max_offset <= 1.0 {
        return 0.0;
    }
    let travel = (viewport.track.height() - viewport.thumb.height()).max(1.0);
    let y = match grab {
        Some(inside_thumb) => pointer_y - inside_thumb,
        None => pointer_y - viewport.thumb.height() * 0.5,
    };
    ((y - viewport.track.top()) / travel).clamp(0.0, 1.0) * viewport.max_offset
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct MinimapNav {
    pub offset: Option<f32>,
    pub line: Option<usize>,
}

fn token_color(tok: Tok, pal: &ThemePalette) -> Color32 {
    let sc = crate::studio_settings::script_colors();
    let color = match tok {
        Tok::Plain => pal.text_muted,
        Tok::Keyword => sc.keyword,
        Tok::Global => sc.builtin,
        Tok::Str => sc.string,
        Tok::Num => sc.number,
        Tok::Comment => sc.comment,
        Tok::Op => sc.operator,
    };
    color.gamma_multiply(if tok == Tok::Comment { 0.56 } else { 0.76 })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn minimap_panel(
    ui: &mut egui::Ui,
    script: Ref,
    width: f32,
    text: &str,
    cache: &mut MinimapCache,
    symbols: &[ScriptSymbol],
    find: &FindReplaceState,
    error_line: Option<usize>,
    active_line: Option<usize>,
    content_h: f32,
    view_h: f32,
    offset: f32,
    pal: &ThemePalette,
) -> MinimapNav {
    let height = ui.available_height().max(1.0);
    cache.sync(text, symbols, error_line, find, height);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click_and_drag());
    let p = ui.painter().clone();
    let bg = crate::motion::mix(pal.script_bg, pal.script_gutter, 0.62);
    p.rect_filled(rect, egui::CornerRadius { nw: 0, ne: 16, sw: 0, se: 16 }, bg);
    p.line_segment([rect.left_top(), rect.left_bottom()], Stroke::new(1.0, pal.border_subtle));

    let viewport = viewport_geometry(rect, content_h, view_h, offset);
    let track_h = viewport.track.height().max(1.0);
    let compressed = cache.used_h >= track_h - 0.5;
    let pitch = if compressed {
        track_h / cache.lines.max(1) as f32
    } else {
        NATURAL_ROW_PITCH
    };
    let code_left = rect.left() + 8.0;
    let code_right = viewport.track.left() - 7.0;
    let col_px = ((code_right - code_left).max(12.0)) / MINIMAP_COLUMNS;
    let bar_h = if compressed { pitch.clamp(1.0, 2.2) } else { 2.1 };

    // Viewport wash sits behind the code, like VS Code / the reference, while
    // the solid rail thumb gives a precise grab target on touch screens.
    let visible_rect = if viewport.max_offset > 1.0 {
        Rect::from_min_max(
            egui::pos2(rect.left() + 1.0, viewport.thumb.top()),
            egui::pos2(viewport.track.left() - 2.0, viewport.thumb.bottom()),
        )
    } else {
        Rect::from_min_size(
            egui::pos2(rect.left() + 1.0, viewport.track.top()),
            Vec2::new(viewport.track.left() - rect.left() - 3.0, cache.used_h),
        )
    };
    p.rect_filled(visible_rect, 4.0, pal.accent.gamma_multiply(0.075));

    for row in &cache.rows {
        let y = viewport.track.top() + (row.line.saturating_sub(1)) as f32 * pitch;
        if y > visible_rect.bottom() + pitch && !compressed {
            // Code below the viewport is still part of the overview; only stop
            // once it leaves the actual minimap surface.
            if y > rect.bottom() {
                break;
            }
        }
        if Some(row.line) == active_line {
            p.rect_filled(
                Rect::from_min_size(egui::pos2(rect.left() + 2.0, y - 1.0), Vec2::new(code_right - rect.left(), bar_h + 2.0)),
                2.0,
                pal.accent.gamma_multiply(0.18),
            );
        }
        if row.declaration {
            p.rect_filled(
                Rect::from_min_size(egui::pos2(rect.left() + 3.0, y), Vec2::new(2.0, bar_h + 0.5)),
                1.0,
                pal.accent,
            );
        }
        for segment in &row.segments {
            let x = code_left + segment.column as f32 * col_px;
            let w = (segment.len as f32 * col_px).max(1.0).min((code_right - x).max(0.0));
            if w < 0.5 {
                continue;
            }
            p.rect_filled(
                Rect::from_min_size(egui::pos2(x, y), Vec2::new(w, bar_h)),
                0.8,
                token_color(segment.tok, pal),
            );
        }
        if row.find_match {
            p.circle_filled(egui::pos2(code_right + 2.0, y + bar_h * 0.5), 1.8, pal.warning);
        }
        if row.error {
            p.rect_filled(
                Rect::from_min_size(egui::pos2(rect.left() + 2.0, y - 0.5), Vec2::new(code_right - rect.left() - 2.0, bar_h + 1.0)),
                1.0,
                pal.danger.gamma_multiply(0.36),
            );
            p.circle_filled(egui::pos2(code_right + 2.0, y + bar_h * 0.5), 2.2, pal.danger);
        }
    }

    if let Some(active) = active_line.filter(|&line| line >= 1 && line <= cache.lines) {
        let y = viewport.track.top() + (active - 1) as f32 * pitch;
        p.rect_filled(
            Rect::from_min_size(egui::pos2(rect.left() + 1.0, y), Vec2::new(2.0, bar_h + 1.0)),
            1.0,
            pal.accent_hover,
        );
    }

    let thumb_hit = viewport.thumb.expand(5.0);
    let thumb_active = response.dragged()
        || response.hovered() && ui.ctx().pointer_hover_pos().is_some_and(|pos| thumb_hit.contains(pos));
    if viewport.max_offset > 1.0 {
        p.rect_filled(viewport.track, 3.0, pal.pill_bg.gamma_multiply(0.7));
        p.rect_filled(
            viewport.thumb,
            3.0,
            if thumb_active { pal.accent_hover } else { pal.accent },
        );
    } else {
        // All rows are visible: the rail covers the code's real miniature
        // extent, not a fake scrollbar suggesting that a two-line file scrolls.
        let visible_thumb = Rect::from_min_size(viewport.track.min, Vec2::new(viewport.track.width(), cache.used_h.max(24.0).min(track_h)));
        p.rect_filled(visible_thumb, 3.0, pal.accent.gamma_multiply(0.82));
    }

    let drag_id = Id::new(("script_minimap_grab", script));
    if response.drag_started() {
        let grab = response
            .interact_pointer_pos()
            .filter(|pos| viewport.max_offset > 1.0 && thumb_hit.contains(*pos))
            .map(|pos| pos.y - viewport.thumb.top());
        ui.ctx().data_mut(|d| d.insert_temp(drag_id, grab.unwrap_or(-1.0)));
    }
    if response.drag_stopped() {
        ui.ctx().data_mut(|d| d.remove::<f32>(drag_id));
    }

    let line_at = |y: f32| {
        (((y - viewport.track.top()) / pitch).floor().max(0.0) as usize + 1).clamp(1, cache.lines.max(1))
    };
    let mut nav = MinimapNav::default();
    if response.dragged() && viewport.max_offset > 1.0 {
        if let Some(pos) = response.interact_pointer_pos() {
            let stored = ui.ctx().data(|d| d.get_temp::<f32>(drag_id)).unwrap_or(-1.0);
            let grab = (stored >= 0.0).then_some(stored);
            nav.offset = Some(offset_at_pointer(pos.y, viewport, grab));
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            nav.line = Some(line_at(pos.y));
            if viewport.max_offset > 1.0 {
                nav.offset = Some(offset_at_pointer(pos.y, viewport, None));
            }
        }
    }
    let hover_response = response.on_hover_ui(|ui| {
        let Some(y) = ui.ctx().pointer_hover_pos().map(|p| p.y) else { return };
        let line = line_at(y);
        let preview = cache
            .rows
            .iter()
            .min_by_key(|row| row.line.abs_diff(line))
            .map(|row| row.preview.as_str())
            .unwrap_or("");
        ui.label(egui::RichText::new(format!("Line {line} of {}", cache.lines)).strong());
        if !preview.is_empty() {
            ui.label(egui::RichText::new(preview).monospace());
        }
        ui.label(egui::RichText::new("Click to go to line · drag to scroll").small().weak());
    });
    if hover_response.hovered() && viewport.max_offset > 1.0 {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    nav
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio_ui::theme;

    #[test]
    fn short_files_keep_a_natural_top_aligned_pitch() {
        assert!(minimap_used_height(2, 400.0) < 10.0);
        assert!((minimap_used_height(500, 400.0) - 384.0).abs() < 0.01);
    }

    #[test]
    fn thumb_drag_preserves_grab_offset_and_clamps() {
        let rect = Rect::from_min_size(egui::pos2(900.0, 10.0), Vec2::new(100.0, 416.0));
        let vp = viewport_geometry(rect, 2_000.0, 400.0, 500.0);
        let grab = 7.0;
        let pointer = vp.thumb.top() + grab;
        let at_same_pointer = offset_at_pointer(pointer, vp, Some(grab));
        assert!((at_same_pointer - 500.0).abs() < 0.01, "{at_same_pointer}");
        assert_eq!(offset_at_pointer(-100.0, vp, None), 0.0);
        assert_eq!(offset_at_pointer(9_999.0, vp, None), 1_600.0);
    }

    #[test]
    fn cache_shapes_real_tokens_and_does_not_stretch_two_lines() {
        let pal = theme::current();
        let _ = pal;
        let text = "-- greeting\nprint(\"Hello world!\")\n";
        let find = FindReplaceState::default();
        let mut cache = MinimapCache::default();
        cache.sync(text, &[], None, &find, 400.0);
        assert_eq!(cache.lines, 3);
        assert!(cache.used_h < 12.0);
        assert_eq!(cache.rows.len(), 2);
        assert!(cache.rows[1].segments.iter().any(|s| s.tok == Tok::Global));
        assert!(cache.rows[1].segments.iter().any(|s| s.tok == Tok::Str));
    }

    #[test]
    fn long_comments_keep_their_token_identity_across_rows() {
        let text = "--[[\nlocal not_code = 1\n]]\nprint(\"ok\")";
        let find = FindReplaceState::default();
        let mut cache = MinimapCache::default();
        cache.sync(text, &[], None, &find, 400.0);
        assert!(cache.rows[1].segments.iter().all(|s| s.tok == Tok::Comment));
        assert!(cache.rows[3].segments.iter().any(|s| s.tok == Tok::Global));
    }
}
