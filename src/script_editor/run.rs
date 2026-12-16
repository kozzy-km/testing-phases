//! Safe, synchronous execution for the Script Editor's split Run button.
//!
//! This deliberately reuses the bounded disposable-VM worker in
//! `ruppy_tools::sandbox`, never the Command-Bar evaluator: snippets may create
//! or mutate Instances, so lending them the live edit Document would make an
//! everyday Run button destructive. The inline console mirrors the same lines
//! to Studio Output and turns source diagnostics into caret jumps.

use std::sync::atomic::Ordering;
use std::time::Instant;

use egui::{Color32, FontId, Id, Rect, RichText, Sense, Stroke, Vec2};
use rbx_dom_weak::types::Ref;
use rustudio_core::log::Level;

use crate::app::Editor;
use crate::ruppy_tools::sandbox::{self, ChunkContext, Running};
use crate::studio_ui::theme::ThemePalette;

const MAX_CONSOLE_LINES: usize = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RunRequest {
    Script,
    Selection,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RunPhase {
    #[default]
    Idle,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug)]
pub(super) struct ConsoleLine {
    pub level: Level,
    pub text: String,
    pub line: Option<usize>,
}

struct ActiveRun {
    /// Immutable owner of this worker; console UI state may change later.
    script: Ref,
    title: String,
    chunk_name: String,
    worker: Running,
    cancel_requested: bool,
}

pub(super) struct ScriptRunState {
    pub open: bool,
    pub height: f32,
    pub phase: RunPhase,
    pub summary: Option<String>,
    pub title: String,
    /// Document whose source diagnostics the console lines refer to.
    pub subject: Option<Ref>,
    pub lines: Vec<ConsoleLine>,
    active: Option<ActiveRun>,
}

impl Default for ScriptRunState {
    fn default() -> Self {
        Self {
            open: false,
            height: 172.0,
            phase: RunPhase::Idle,
            summary: None,
            title: String::new(),
            subject: None,
            lines: Vec::new(),
            active: None,
        }
    }
}

impl ScriptRunState {
    pub fn is_running(&self) -> bool {
        self.active.is_some()
    }

}

/// Child-index path from the DataModel root. Unlike a full-name path this is
/// unambiguous when siblings share a Name, and survives `clone_for_play`'s ref
/// remapping because the copy preserves hierarchy order.
pub(super) fn instance_index_path(doc: &rustudio_core::doc::Document, target: Ref) -> Option<Vec<usize>> {
    let root = doc.dom.root_ref();
    let mut at = target;
    let mut reversed = Vec::new();
    while at != root {
        let inst = doc.dom.get_by_ref(at)?;
        let parent = inst.parent();
        let index = doc
            .dom
            .get_by_ref(parent)?
            .children()
            .iter()
            .position(|&r| r == at)?;
        reversed.push(index);
        at = parent;
    }
    reversed.reverse();
    Some(reversed)
}

fn char_to_byte(text: &str, char_index: usize) -> usize {
    text.char_indices()
        .nth(char_index)
        .map(|(i, _)| i)
        .unwrap_or(text.len())
}

/// Selected Luau plus enough blank lines to preserve original diagnostics.
pub(super) fn selected_source(text: &str, selection: Option<(usize, usize)>) -> Option<(String, usize)> {
    let total = text.chars().count();
    let (a, b) = selection?;
    let lo = a.min(b).min(total);
    let hi = a.max(b).min(total);
    if lo == hi {
        return None;
    }
    let start_byte = char_to_byte(text, lo);
    let end_byte = char_to_byte(text, hi);
    let selected = text.get(start_byte..end_byte)?;
    if selected.trim().is_empty() {
        return None;
    }
    let first_line = text[..start_byte].bytes().filter(|&b| b == b'\n').count() + 1;
    let mut source = "\n".repeat(first_line - 1);
    source.push_str(selected);
    Some((source, first_line))
}

pub(super) fn diagnostic_line(message: &str, chunk_name: &str) -> Option<usize> {
    let needle = format!("{chunk_name}:");
    let at = message.find(&needle)? + needle.len();
    let digits: String = message[at..].chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

fn returned_json(values: &[serde_json::Value]) -> String {
    if values.is_empty() {
        return String::new();
    }
    values
        .iter()
        .map(|v| match v {
            serde_json::Value::String(s) => format!("{s:?}"),
            other => serde_json::to_string(other).unwrap_or_else(|_| "null".into()),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

impl Editor {
    pub(super) fn emit_script_console(
        &mut self,
        level: Level,
        text: impl Into<String>,
        line: Option<usize>,
        mirror_to_output: bool,
    ) {
        let text = text.into();
        if mirror_to_output {
            self.push_log(level, format!("[Script] {text}"));
        }
        let run = &mut self.scripts.run;
        run.lines.push(ConsoleLine { level, text, line });
        if run.lines.len() > MAX_CONSOLE_LINES {
            let excess = run.lines.len() - MAX_CONSOLE_LINES;
            run.lines.drain(..excess);
        }
    }

    pub(super) fn start_editor_run(
        &mut self,
        ctx: &egui::Context,
        script: Ref,
        editor_id: Id,
        request: RunRequest,
    ) {
        self.scripts.run.open = true;
        if self.scripts.run.is_running() {
            // Keep the active run's subject and diagnostics intact.
            self.emit_script_console(Level::Warn, "A script is already running. Stop it before starting another run.", None, true);
            return;
        }
        // Every accepted attempt is a fresh console session, including one
        // rejected by pre-flight validation. Old clickable lines must never
        // be reinterpreted against a different script.
        let title = self.script_title(script);
        {
            let run = &mut self.scripts.run;
            run.subject = Some(script);
            run.title = title.clone();
            run.phase = RunPhase::Idle;
            run.summary = None;
            run.lines.clear();
        }
        self.ui_rects.remove("script.console.diagnostic");
        if self.game.is_playing() || self.game.is_starting_play() {
            self.emit_script_console(Level::Warn, "Stop Play before an isolated script run, or use the viewport while Play is active.", None, true);
            return;
        }
        let Some(text) = self.scripts.bufs.get(&script).map(|b| b.text.clone()) else {
            self.emit_script_console(Level::Error, "This script is no longer open in the editor.", None, true);
            return;
        };
        let (source, selection_line) = match request {
            RunRequest::Script => {
                if text.trim().is_empty() {
                    self.emit_script_console(Level::Warn, "This script is empty — write some Luau first.", None, true);
                    return;
                }
                (text, None)
            }
            RunRequest::Selection => {
                let range = egui::TextEdit::load_state(ctx, editor_id)
                    .and_then(|st| st.cursor.char_range())
                    .map(|cr| (cr.primary.index.0, cr.secondary.index.0));
                match selected_source(&text, range) {
                    Some((source, line)) => (source, Some(line)),
                    None => {
                        self.emit_script_console(Level::Warn, "Select one or more lines of Luau to use Run selection.", None, true);
                        return;
                    }
                }
            }
        };
        let Some(instance_path) = instance_index_path(&self.game.doc, script) else {
            self.emit_script_console(Level::Error, "This script is no longer in the open DataModel.", None, true);
            return;
        };
        let chunk_name = self.full_name(script);
        let context = ChunkContext { instance_path, chunk_name: chunk_name.clone() };
        let limits = sandbox::Limits::for_device(rustudio_core::platform::low_memory());
        match sandbox::start_with_context(&self.game.doc, &source, limits, Some(context)) {
            Ok(worker) => {
                if let Some(buf) = self.scripts.bufs.get_mut(&script) {
                    buf.error = None;
                }
                let run = &mut self.scripts.run;
                run.phase = RunPhase::Running;
                run.summary = Some("Running in a disposable copy…".into());
                run.title = title.clone();
                run.active = Some(ActiveRun {
                    script,
                    title: title.clone(),
                    chunk_name,
                    worker,
                    cancel_requested: false,
                });
                let what = selection_line
                    .map(|line| format!("selection from line {line}"))
                    .unwrap_or_else(|| "script".into());
                self.emit_script_console(
                    Level::Info,
                    format!("Running {title} ({what}) — isolated copy; live-place changes are discarded."),
                    None,
                    true,
                );
                ctx.request_repaint_after(std::time::Duration::from_millis(40));
            }
            Err(error) => {
                let line = diagnostic_line(&error, &chunk_name);
                self.scripts.run.phase = RunPhase::Failed;
                self.scripts.run.summary = Some("Could not start".into());
                if let (Some(line), Some(buf)) = (line, self.scripts.bufs.get_mut(&script)) {
                    buf.error = Some((line, error.clone()));
                }
                self.emit_script_console(Level::Error, error, line, true);
            }
        }
    }

    pub(crate) fn editor_run_phase(&self) -> RunPhase {
        self.scripts.run.phase
    }

    pub(crate) fn set_script_console_open(&mut self, open: bool) {
        self.scripts.run.open = open;
    }

    pub(crate) fn editor_console_diagnostic(&self) -> Option<(Ref, usize)> {
        let line = self.scripts.run.lines.iter().rev().find_map(|line| line.line)?;
        Some((self.scripts.run.subject?, line))
    }

    pub(crate) fn stop_editor_run(&mut self) -> bool {
        let title = {
            let Some(active) = self.scripts.run.active.as_mut() else {
                return false;
            };
            if active.cancel_requested {
                return true;
            }
            active.cancel_requested = true;
            active.worker.cancel.store(true, Ordering::Release);
            active.title.clone()
        };
        self.scripts.run.summary = Some("Stopping…".into());
        self.emit_script_console(Level::Warn, format!("Stopping {title}…"), None, true);
        true
    }

    pub(crate) fn stop_run_or_play(&mut self) {
        let editor_running = self.stop_editor_run();
        // A cancelled editor worker remains in `active` until the next edit
        // poll. Never let that acknowledgement swallow Stop for a Play session
        // started while the worker was winding down. With no worker at all,
        // retain Shift+F5's edit-mode plugin/audio cleanup.
        if !editor_running || self.game.is_playing() || self.game.is_starting_play() {
            self.stop_play();
        }
    }

    /// Polled by the root app on both the docked and fullscreen branches.
    pub(crate) fn poll_editor_run(&mut self, ctx: &egui::Context) {
        if self.game.is_playing() || self.game.is_starting_play() {
            self.stop_editor_run();
        }
        let outcome: Option<Result<serde_json::Value, String>> = {
            let Some(active) = self.scripts.run.active.as_ref() else {
                return;
            };
            if Instant::now() >= active.worker.cancel_at {
                active.worker.cancel.store(true, Ordering::Release);
            }
            if let Some(value) = active.worker.try_result() {
                Some(Ok(value))
            } else if Instant::now() > active.worker.deadline {
                Some(Err("The isolated worker exceeded its safety deadline and was detached; the open place was not touched.".into()))
            } else if active.worker.finished.load(Ordering::Acquire) {
                // The worker stores `finished` after sending, so check the channel
                // once more before treating a disconnected worker as a crash.
                Some(active.worker.try_result().map(Ok).unwrap_or_else(|| {
                    Err("The isolated Luau worker ended without a result; the open place was not touched.".into())
                }))
            } else {
                None
            }
        };
        let Some(outcome) = outcome else {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            return;
        };
        let Some(active) = self.scripts.run.active.take() else {
            return;
        };
        let value = match outcome {
            Ok(value) => value,
            Err(error) => {
                let cancelled = active.cancel_requested;
                self.scripts.run.phase = if cancelled { RunPhase::Cancelled } else { RunPhase::Failed };
                self.scripts.run.summary = Some(if cancelled { "Cancelled".into() } else { "Worker stopped".into() });
                self.emit_script_console(if cancelled { Level::Warn } else { Level::Error }, error, None, true);
                ctx.request_repaint();
                return;
            }
        };
        let output = value.get("output").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        for line in output {
            let level = match line.get("level").and_then(|v| v.as_str()) {
                Some("error") => Level::Error,
                Some("warn") => Level::Warn,
                _ => Level::Info,
            };
            let text = line.get("text").and_then(|v| v.as_str()).unwrap_or_default();
            if text.is_empty() {
                continue;
            }
            let source_line = if matches!(level, Level::Error) {
                diagnostic_line(text, &active.chunk_name)
            } else {
                None
            };
            self.emit_script_console(level, text.to_string(), source_line, true);
        }
        let ok = value.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
        let elapsed = value.get("elapsed_ms").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if ok {
            let returned = value.get("returned").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let returned = returned_json(&returned);
            if !returned.is_empty() {
                self.emit_script_console(Level::Info, format!("↳ {returned}"), None, true);
            }
            self.scripts.run.phase = RunPhase::Succeeded;
            self.scripts.run.summary = Some(format!("Completed in {elapsed:.1} ms"));
            self.emit_script_console(
                Level::Info,
                format!("✓ {} finished in {elapsed:.1} ms · disposable copy discarded", active.title),
                None,
                false,
            );
        } else {
            let error = value
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("Unknown Luau error")
                .to_string();
            let cancelled = active.cancel_requested || error == "Cancelled by the user.";
            let line = diagnostic_line(&error, &active.chunk_name);
            self.scripts.run.phase = if cancelled { RunPhase::Cancelled } else { RunPhase::Failed };
            self.scripts.run.summary = Some(if cancelled { "Cancelled".into() } else { format!("Error after {elapsed:.1} ms") });
            if !cancelled {
                if let (Some(line), Some(buf)) = (line, self.scripts.bufs.get_mut(&active.script)) {
                    buf.error = Some((line, error.clone()));
                    // This source just passed the pre-flight parser; do not let
                    // its delayed syntax pass erase a runtime diagnostic.
                    buf.checked = Some(buf.text.clone());
                }
            }
            // Luau's runtime error is already present in `world.output` on
            // most failures. Do not print the identical final `error` twice:
            // besides the noise, a short Console needs its last visible row
            // to be the actionable diagnostic rather than a duplicate.
            let already_emitted = !cancelled
                && self.scripts.run.lines.last().is_some_and(|last| {
                    last.level == Level::Error && last.text == error && last.line == line
                });
            if !already_emitted {
                self.emit_script_console(if cancelled { Level::Warn } else { Level::Error }, error, line, true);
            }
        }
        ctx.request_repaint();
    }

    pub(super) fn script_console_ui(
        &mut self,
        ui: &mut egui::Ui,
        script: Ref,
        pal: &ThemePalette,
        maximized: bool,
        short_docked: bool,
    ) {
        if !self.scripts.run.open {
            self.ui_rects.remove("script.console");
            self.ui_rects.remove("script.console.diagnostic");
            return;
        }
        let dock_rect = ui.available_rect_before_wrap();
        let screen = ui.ctx().content_rect();
        let lower_lane = screen.bottom() - dock_rect.bottom() - 8.0;
        // Only one auxiliary sheet may own the lower lane: an open Find/
        // Replace card that cannot fit inline takes precedence and the Console
        // returns as soon as Find closes.
        let find_owns_lane = self
            .scripts
            .bufs
            .get(&script)
            .is_some_and(|b| super::find_short_sheet_anchor(ui, &b.find, short_docked).is_some());
        if short_docked && lower_lane >= 72.0 && !find_owns_lane {
            // The Studio dock already reserves a lower lane (usually Output).
            // Park the compact Console there as a foreground sheet instead of
            // squeezing the 114 pt central leaf into toolbar + Console + zero
            // code. Collapsing Output grows the central leaf and removes this
            // lane; the inline compact branch below takes over in that case.
            let default_h = lower_lane.min(132.0);
            let max_h = (screen.height() * 0.5).max(default_h);
            let sheet_id = Id::new(("script_console_sheet_height", script));
            let height = ui
                .ctx()
                .data(|d| d.get_temp::<f32>(sheet_id))
                .unwrap_or(default_h)
                .clamp(72.0, max_h);
            let width = dock_rect.width().min(screen.right() - dock_rect.left() - 4.0).max(120.0);
            let rect = Rect::from_min_size(
                egui::pos2(dock_rect.left(), screen.bottom() - 4.0 - height),
                Vec2::new(width, height),
            );
            egui::Area::new(Id::new(("script_run_console_sheet", script)))
                .order(egui::Order::Foreground)
                .fixed_pos(rect.min)
                .show(ui.ctx(), |ui| {
                    ui.painter().rect_filled(
                        rect.translate(Vec2::new(0.0, 3.0)),
                        egui::CornerRadius::same(14),
                        Color32::from_black_alpha(36),
                    );
                    ui.set_clip_rect(rect);
                    let _backdrop = ui.allocate_rect(rect, Sense::click());
                    console_card(self, ui, rect, script, pal, Some((sheet_id, max_h)));
                });
            self.ui_rects.insert("script.console", rect);
            return;
        }

        let available = ui.available_height();
        let min_h = if short_docked { 56.0 } else { 72.0 };
        // Keep the compact toolbar plus code and inter-card spacing below the
        // Console in short landscape. Fullscreen and desktop keep the old
        // proportional split and 172 pt preference.
        let toolbar_h = if cfg!(target_os = "android") { 50.0 } else { 44.0 };
        let code_reserve = if short_docked { toolbar_h + 34.0 } else { 0.0 };
        if available < min_h + code_reserve {
            self.ui_rects.remove("script.console");
            self.ui_rects.remove("script.console.diagnostic");
            return;
        }
        let mut max_h = (available * 0.46).clamp(min_h, 250.0);
        if short_docked {
            max_h = max_h.min(available - code_reserve);
        }
        let height = self.scripts.run.height.clamp(min_h, max_h);
        self.scripts.run.height = height;
        let side = if maximized { 14.0 } else { 3.0 };
        let panel = egui::Panel::bottom(Id::new(("script_run_console", script)))
            .exact_size(height)
            .frame(egui::Frame::new().inner_margin(egui::Margin { left: side as i8, right: side as i8, top: 2, bottom: 5 }))
            .show(ui, |ui| {
                let rect = ui.available_rect_before_wrap();
                console_card(self, ui, rect, script, pal, None);
            });
        self.ui_rects.insert("script.console", panel.response.rect);
    }
}

fn console_card(
    ed: &mut Editor,
    ui: &mut egui::Ui,
    rect: Rect,
    script: Ref,
    pal: &ThemePalette,
    sheet: Option<(Id, f32)>,
) {
    let handle_rect = Rect::from_min_max(
        egui::pos2(rect.left() + 28.0, rect.top() - 3.0),
        egui::pos2(rect.right() - 28.0, rect.top() + 5.0),
    );
    let handle = ui.interact(handle_rect, Id::new(("script_console_resize", script)), Sense::drag());
    if handle.hovered() || handle.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    if handle.dragged() {
        let dy = ui.ctx().input(|i| i.pointer.delta().y);
        if let Some((id, max_h)) = sheet {
            let current = ui.ctx().data(|d| d.get_temp::<f32>(id)).unwrap_or(rect.height());
            ui.ctx().data_mut(|d| d.insert_temp(id, (current - dy).clamp(72.0, max_h)));
        } else {
            ed.scripts.run.height = (ed.scripts.run.height - dy).clamp(96.0, 250.0);
        }
    }
    let p = ui.painter().clone();
    p.rect_filled(rect, egui::CornerRadius::same(14), pal.chrome);
    p.rect_stroke(rect, egui::CornerRadius::same(14), Stroke::new(1.0, pal.border_subtle), egui::StrokeKind::Inside);
    p.rect_filled(
        Rect::from_center_size(egui::pos2(rect.center().x, rect.top() + 3.0), Vec2::new(34.0, 3.0)),
        2.0,
        if handle.hovered() || handle.dragged() { pal.accent } else { pal.border_strong },
    );
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(10.0, 8.0))));
    child.set_clip_rect(rect);
    console_contents(ed, &mut child, script, pal);
}

fn console_icon(ui: &mut egui::Ui, id: &'static str, rect: Rect, icon: &str, tooltip: &str, color: Color32) -> bool {
    let response = ui.interact(rect, Id::new(id), Sense::click()).on_hover_text(tooltip);
    let hover = crate::motion::hover(ui.ctx(), response.id.with("hover"), response.hovered());
    let pal = crate::studio_ui::theme::current();
    ui.painter().rect_filled(rect, egui::CornerRadius::same(9), crate::motion::mix(pal.pill_bg, pal.pill_hover, hover));
    crate::plush::paint(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(16.0)), icon, color);
    response.clicked()
}

fn console_contents(ed: &mut Editor, ui: &mut egui::Ui, script: Ref, pal: &ThemePalette) {
    let width = ui.available_width();
    let compact = ui.available_height() < 100.0;
    let header_h = if compact { 22.0 } else { 30.0 };
    let icon_size = if compact { 24.0 } else { 30.0 };
    let icon_step = if compact { 27.0 } else { 34.0 };
    let (header, _) = ui.allocate_exact_size(Vec2::new(width, header_h), Sense::hover());
    let p = ui.painter().clone();
    crate::plush::paint(
        &p,
        Rect::from_center_size(egui::pos2(header.left() + 10.0, header.center().y), Vec2::splat(if compact { 14.0 } else { 17.0 })),
        "terminal-2",
        pal.accent,
    );
    p.text(
        egui::pos2(header.left() + 25.0, header.center().y),
        egui::Align2::LEFT_CENTER,
        "Console",
        crate::display::semibold(12.0),
        pal.text,
    );
    let close_rect = Rect::from_center_size(egui::pos2(header.right() - icon_size * 0.5, header.center().y), Vec2::splat(icon_size));
    let clear_rect = Rect::from_center_size(egui::pos2(close_rect.left() - icon_step, header.center().y), Vec2::splat(icon_size));
    let copy_rect = Rect::from_center_size(egui::pos2(clear_rect.left() - icon_step, header.center().y), Vec2::splat(icon_size));
    let output_rect = Rect::from_center_size(egui::pos2(copy_rect.left() - icon_step, header.center().y), Vec2::splat(icon_size));
    let show_output = compact || width >= 520.0;
    let text_right = if show_output { output_rect.left() - 6.0 } else { copy_rect.left() - 8.0 };
    let status = ed.scripts.run.summary.clone().unwrap_or_else(|| "Ready".into());
    let status_color = match ed.scripts.run.phase {
        RunPhase::Running => pal.accent,
        RunPhase::Succeeded => pal.success,
        RunPhase::Failed => pal.danger,
        RunPhase::Cancelled => pal.warning,
        RunPhase::Idle => pal.text_muted,
    };
    let font = crate::display::medium(10.5);
    let measure = |s: &str| p.layout_no_wrap(s.to_string(), font.clone(), status_color).size().x;
    let label = format!("{}  ·  {status}", ed.scripts.run.title);
    let note_reserve = if width >= 960.0 { 238.0 } else { 0.0 };
    let label = crate::app::elide_middle(&label, (text_right - header.left() - 96.0 - note_reserve).max(24.0), &measure);
    p.text(egui::pos2(header.left() + 91.0, header.center().y), egui::Align2::LEFT_CENTER, label, font, status_color);
    if width >= 960.0 {
        p.text(
            egui::pos2(text_right, header.center().y),
            egui::Align2::RIGHT_CENTER,
            "Disposable copy · no live-place edits",
            crate::display::regular(10.0),
            pal.text_dim,
        );
    }
    if show_output
        && console_icon(ui, "script_console_output", output_rect, "layout-bottombar", "Open full Output panel", pal.text_muted)
    {
        if ed.maximized_script() == Some(script) {
            ed.begin_script_fullscreen_exit(ui.ctx(), script);
        }
        ed.ui.panel_requests.push((crate::app::Tab::Output, Some(true)));
    }
    let copy_all = console_icon(ui, "script_console_copy", copy_rect, "copy", "Copy console output", pal.text_muted);
    let clear = console_icon(ui, "script_console_clear", clear_rect, "trash", "Clear console", pal.text_muted);
    let close = console_icon(ui, "script_console_close", close_rect, "x", "Hide console", pal.text_muted);
    if copy_all && !ed.scripts.run.lines.is_empty() {
        let text = ed.scripts.run.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n");
        ui.ctx().copy_text(text);
    }
    if clear {
        ed.scripts.run.lines.clear();
        ed.ui_rects.remove("script.console.diagnostic");
        if !ed.scripts.run.is_running() {
            ed.scripts.run.summary = None;
            ed.scripts.run.phase = RunPhase::Idle;
        }
    }
    if close {
        ed.scripts.run.open = false;
    }
    ui.add_space(if compact { 1.0 } else { 3.0 });
    p.line_segment(
        [egui::pos2(header.left(), header.bottom() + 1.0), egui::pos2(header.right(), header.bottom() + 1.0)],
        Stroke::new(1.0, pal.border_subtle),
    );
    ui.add_space(if compact { 1.0 } else { 4.0 });
    if ed.scripts.run.lines.is_empty() {
        ui.centered_and_justified(|ui| {
            ui.label(RichText::new("Run this script or a selection — print, warn and errors appear here.").size(11.0).color(pal.text_dim));
        });
        return;
    }
    let mut jump = None;
    // Recompute the diagnostic hit target every frame: only a row whose centre
    // is inside the clip is clickable, and the newest one wins (matching
    // `editor_console_diagnostic`).
    ed.ui_rects.remove("script.console.diagnostic");
    if compact {
        // A short landscape sheet has room for only a couple of rows. Anchor
        // the newest row to the bottom immediately instead of relying on
        // `ScrollArea::stick_to_bottom`, which applies its offset one frame
        // after new output arrives (the same frame a finished Run is clicked).
        let mut diagnostic = None;
        let area = ui.available_rect_before_wrap();
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(area).layout(egui::Layout::bottom_up(egui::Align::Min)),
            |ui| {
                ui.set_clip_rect(area);
                ui.spacing_mut().item_spacing.y = 3.0;
                for line in ed.scripts.run.lines.iter().rev().take(120) {
                    if ui.available_height() < 15.0 {
                        break;
                    }
                    let (row_diag, clicked) = console_line(ui, line, true, pal);
                    if diagnostic.is_none() {
                        diagnostic = row_diag;
                    }
                    if clicked.is_some() {
                        jump = clicked;
                    }
                }
            },
        );
        if let Some(rect) = diagnostic {
            ed.ui_rects.insert("script.console.diagnostic", rect);
        }
    } else {
        let mut diagnostic = None;
        egui::ScrollArea::vertical()
            .id_salt(("script_console_lines", script))
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                for line in &ed.scripts.run.lines {
                    let (row_diag, clicked) = console_line(ui, line, false, pal);
                    if row_diag.is_some() {
                        diagnostic = row_diag;
                    }
                    if clicked.is_some() {
                        jump = clicked;
                    }
                }
            });
        if let Some(rect) = diagnostic {
            ed.ui_rects.insert("script.console.diagnostic", rect);
        }
    }
    if let Some(line) = jump {
        let target = ed.scripts.run.subject.unwrap_or(script);
        ed.open_script.push(target);
        crate::plugin_host::script_docs::set_active(Some(target));
        if ed.maximized_script().is_some() {
            ed.scripts.maximized = Some(target);
        }
        ed.scripts.goto.insert(target, line);
        ui.ctx().memory_mut(|m| m.request_focus(Id::new(("script_text", target))));
    }
}

/// Paints one Console entry. Returns the diagnostic rect only when its centre
/// is actually clickable, plus any source-line jump queued by this row.
fn console_line(
    ui: &mut egui::Ui,
    line: &ConsoleLine,
    compact: bool,
    pal: &ThemePalette,
) -> (Option<Rect>, Option<usize>) {
    let (glyph, color) = match line.level {
        Level::Info => ("›", pal.output_info),
        Level::Warn => ("!", pal.output_warn),
        Level::Error => ("×", pal.output_error),
    };
    let text = format!("{glyph}  {}", line.text);
    let rich = RichText::new(text).monospace().size(11.5).color(color);
    let sense = if line.line.is_some() { Sense::click() } else { Sense::hover() };
    // One line per entry in short landscape; elided text remains available on
    // hover and through Copy all.
    let label = if compact { egui::Label::new(rich).truncate() } else { egui::Label::new(rich).wrap() };
    let response = ui.add(label.sense(sense));
    let Some(line_no) = line.line else {
        return (None, None);
    };
    let visible = ui.clip_rect().contains(response.rect.center()).then_some(response.rect);
    let response = response.on_hover_text(format!("Go to line {line_no}"));
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    (visible, response.clicked().then_some(line_no))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbx_dom_weak::InstanceBuilder;
    use rustudio_core::doc::Document;

    #[test]
    fn selection_preserves_original_line_numbers_and_utf8() {
        let text = "-- áé\nlocal x = 1\nprint(\"🙂\", x)\n";
        let lo = text[..text.find("print").unwrap()].chars().count();
        let hi = text[..text.find("\nprint").unwrap() + "\nprint(\"🙂\", x)".len()].chars().count();
        let (source, line) = selected_source(text, Some((hi, lo))).unwrap();
        assert_eq!(line, 3);
        assert_eq!(source, "\n\nprint(\"🙂\", x)");
        assert_eq!(diagnostic_line("ServerScriptService.Main:3: boom", "ServerScriptService.Main"), Some(3));
        assert!(selected_source(text, Some((lo, lo))).is_none());
    }

    #[test]
    fn child_index_paths_disambiguate_same_named_siblings() {
        let mut doc = Document::new_place();
        let root = doc.dom.root_ref();
        let sss = doc.find_child(root, "ServerScriptService").unwrap();
        let first = doc.insert(sss, InstanceBuilder::new("Script").with_name("Same"));
        let second = doc.insert(sss, InstanceBuilder::new("Script").with_name("Same"));
        let a = instance_index_path(&doc, first).unwrap();
        let b = instance_index_path(&doc, second).unwrap();
        assert_ne!(a, b);
        let copy = doc.clone_for_play("copy".into());
        let mut at = copy.dom.root_ref();
        for index in b {
            at = copy.dom.get_by_ref(at).unwrap().children()[index];
        }
        assert_ne!(at, second);
        assert_eq!(copy.dom.get_by_ref(at).unwrap().name, "Same");
    }
}
