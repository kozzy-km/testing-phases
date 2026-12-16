//! Keep the paint and hit-test data of inactive docked panels across viewport
//! redraws. A panel runs its normal widgets as soon as it needs input or has
//! something new to display.

use std::sync::Arc;

use egui::{Context, Event, Id, Rect, Style, Ui, UiSnapshot, Vec2};
use rbx_dom_weak::types::Ref;
use rustudio_core::doc::Mark;
use rustudio_engine::runtime::{RunMode, Side};

use crate::app::{Editor, Tab};

#[derive(Default)]
pub(crate) struct Panels {
    explorer: Option<Panel>,
    properties: Option<Panel>,
    output: Option<Panel>,
}

impl Panels {
    /// C: bytes the retained snapshots hold. The tessellated meshes are the
    /// bulk of it; galleys are `Arc`-shared with the live UI and are not counted
    /// here, so this is what the cache itself keeps alive.
    pub(crate) fn snapshot_bytes(&self) -> u64 {
        [&self.explorer, &self.properties, &self.output]
            .iter()
            .filter_map(|p| p.as_ref())
            .map(|p| paint_bytes(p.paint.shapes()))
            .sum()
    }

    /// How many panels have a retained snapshot: a profiler counter (E1).
    pub(crate) fn snapshot_count(&self) -> usize {
        [&self.explorer, &self.properties, &self.output]
            .iter()
            .filter(|p| p.is_some())
            .count()
    }
}

/// Bytes a retained snapshot's paint occupies: the `ClippedShape` vector plus
/// every mesh's vertices and indices. Nested `Vec` shapes are walked.
fn paint_bytes(shapes: &[egui::epaint::ClippedShape]) -> u64 {
    let mut total = (shapes.len() * std::mem::size_of::<egui::epaint::ClippedShape>()) as u64;
    for cs in shapes {
        shape_bytes(&cs.shape, &mut total);
    }
    total
}

fn shape_bytes(shape: &egui::epaint::Shape, total: &mut u64) {
    match shape {
        egui::epaint::Shape::Vec(shapes) => {
            *total += (shapes.len() * std::mem::size_of::<egui::epaint::Shape>()) as u64;
            for s in shapes {
                shape_bytes(s, total);
            }
        }
        egui::epaint::Shape::Mesh(m) => {
            *total += (m.vertices.len() * std::mem::size_of::<egui::epaint::Vertex>()
                + m.indices.len() * std::mem::size_of::<u32>()) as u64;
        }
        _ => {}
    }
}

struct Panel {
    state: State,
    geometry: Geometry,
    fonts: Fonts,
    style: Arc<Style>,
    content: Rect,
    paint: UiSnapshot,
    rows: usize,
}

#[derive(PartialEq)]
enum State {
    Explorer {
        doc: u64,
        tree: u64,
        selection: Vec<Ref>,
        expanded: u64,
        filter: String,
        play_view: Option<(RunMode, Side)>,
    },
    Properties {
        doc: u64,
        tree: u64,
        selection: Vec<Ref>,
        filter: String,
        /// Present only when the selection displays a viewport-derived value
        /// (`Camera.ViewportSize` / `LayerCollector.AbsoluteSize`).
        viewport: Option<Vec2>,
        title: String,
        journal: u64,
    },
    Output {
        lines: usize,
        generation: u64,
        row_height: f32,
    },
}

#[derive(PartialEq)]
struct Geometry {
    id: Id,
    layer: egui::LayerId,
    area: Rect,
    clip: Rect,
    enabled: bool,
    focus: Option<Id>,
}

struct Fonts {
    scale: f32,
    size: [usize; 2],
    fill: f32,
}

impl Fonts {
    fn current(ctx: &Context) -> Self {
        let (size, fill) = ctx.fonts(|f| (f.font_image_size(), f.font_atlas_fill_ratio()));
        Self {
            scale: ctx.pixels_per_point(),
            size,
            fill,
        }
    }

    fn reusable(&self, now: &Self) -> bool {
        self.scale == now.scale && self.size == now.size && self.fill <= now.fill
    }
}

fn defer_capture_for_layout(ctx: &Context, paint_opacity: f32) -> bool {
    paint_opacity >= 0.999 && crate::motion::layout_anim_now(ctx)
}

fn rigid_panel_move(previous: &Geometry, current: &Geometry) -> Option<Vec2> {
    // Paint belongs to its captured layer and widget tree. In particular a
    // docked → floating move crosses Background → Middle and must recapture;
    // focus/enabled changes likewise need live widget styling. Only the clip
    // and rect may travel on this path.
    if previous.id != current.id
        || previous.layer != current.layer
        || previous.enabled != current.enabled
        || previous.focus != current.focus
    {
        return None;
    }
    let delta = current.area.min - previous.area.min;
    ((current.area.width() - previous.area.width()).abs() < 0.5
        && delta.x.abs() <= 4096.0
        && delta.y.abs() <= 4096.0)
        .then_some(delta)
}

fn properties_viewport_size(
    doc: &rustudio_core::doc::Document,
    selection: &[Ref],
    viewport: Vec2,
) -> Option<Vec2> {
    selection
        .iter()
        .any(|&r| {
            doc.class_of(r).is_some_and(|class| {
                class == "Camera" || rustudio_core::doc::is_a(&class, "LayerCollector")
            })
        })
        .then_some(viewport)
}

impl Editor {
    pub(crate) fn docked_panel(
        &mut self,
        ui: &mut Ui,
        tab: Tab,
        draw: fn(&mut Self, &mut Ui),
        paint_opacity: f32,
    ) {
        let mut saved = std::mem::take(self.panel_slot(tab));
        let ctx = ui.ctx().clone();
        let area = ui.max_rect();
        let focus = ctx.memory(|m| m.focused()).filter(|&id| {
            crate::ui_bounds::peek_response(&ctx, id)
                .is_some_and(|response| area.contains(response.rect.center()))
        });
        let geometry = Geometry {
            id: ui.id(),
            layer: ui.layer_id(),
            area,
            clip: ui.clip_rect(),
            enabled: ui.is_enabled(),
            focus,
        };
        let editing_text =
            focus.is_some_and(|id| egui::text_edit::TextEditState::load(&ctx, id).is_some());
        if !editing_text && self.panel_inactive(&ctx, area, tab) {
            let fonts = Fonts::current(&ctx);
            if let Some(panel) = saved.as_mut() {
                if panel.geometry == geometry
                    && panel.fonts.reusable(&fonts)
                    && (Arc::ptr_eq(&panel.style, ui.style()) || panel.style == *ui.style())
                    && self.panel_unchanged(&mut panel.state)
                {
                    let _p = rustudio_core::bench::scope("panel_replay");
                    // Snapshots are neutral. Apply this frame's entrance alpha
                    // to the replay instead of rebuilding the panel each frame.
                    ctx.replay_ui_snapshot_faded(&panel.paint, paint_opacity);
                    ui.expand_to_include_rect(panel.content);
                    *self.panel_rows(tab) = panel.rows;
                    *self.panel_slot(tab) = saved;
                    return;
                }
                // A rigid move with the same layout width (the ribbon height
                // chase, or a floating spring's centred X + rising Y) reuses
                // the same paint and translates its hit targets too.
                let rigid_move = rigid_panel_move(&panel.geometry, &geometry);
                if rigid_move.is_some()
                    && panel.fonts.reusable(&fonts)
                    && (Arc::ptr_eq(&panel.style, ui.style()) || panel.style == *ui.style())
                    && self.panel_unchanged(&mut panel.state)
                {
                    let delta = rigid_move.unwrap();
                    let _p = rustudio_core::bench::scope("panel_replay_moved");
                    // A floating spring keeps its expanded layout size while
                    // its visible clip grows. Respect the live clip as well as the
                    // layout rect so retained paint never spills past the frame.
                    let clip = geometry.clip.intersect(area);
                    ctx.replay_ui_snapshot_offset_faded(&panel.paint, delta, clip, paint_opacity);
                    ui.expand_to_include_rect(panel.content.translate(delta));
                    *self.panel_rows(tab) = panel.rows;
                    *self.panel_slot(tab) = saved;
                    return;
                }
            }
            // During actual dock layout motion with no entrance fade, avoid a
            // second tessellation just to refresh a cache. Do not key this off
            // the global UI-animation bit: a hover or floating-window fade can
            // otherwise keep an old-geometry snapshot in this bypass for the
            // whole animation after a single reflow. An entrance is different:
            // capture its first frame once so every later ramp frame replays.
            if defer_capture_for_layout(&ctx, paint_opacity) {
                let _a = rustudio_core::bench::scope("panel_anim_draw");
                self.draw_panel_with_opacity(ui, draw, paint_opacity);
                *self.panel_slot(tab) = saved;
                return;
            }
            // E1 (docs/PERF_AUDIT.md): a miss tessellates once to retain a
            // neutral snapshot. `end_ui_snapshot_faded` fades only the paint
            // emitted for this frame, never the meshes stored for the next one.
            let _capture = rustudio_core::bench::scope("panel_capture");
            let style = ui.style().clone();
            let previous_opacity = ui.opacity();
            ui.set_opacity(1.0);
            let start = ctx.begin_ui_snapshot(ui.layer_id());
            draw(self, ui);
            let paint = if paint_opacity < 0.999 {
                ctx.end_ui_snapshot_faded(start, paint_opacity)
            } else {
                ctx.end_ui_snapshot(start)
            };
            ui.set_opacity(previous_opacity);
            if let Some(paint) = paint {
                *self.panel_slot(tab) = Some(Panel {
                    state: self.panel_state(tab),
                    geometry,
                    fonts: Fonts::current(&ctx),
                    style,
                    content: ui.min_rect(),
                    paint,
                    rows: *self.panel_rows(tab),
                });
            } else {
                *self.panel_slot(tab) = saved;
            }
        } else {
            self.draw_panel_with_opacity(ui, draw, paint_opacity);
        }
    }

    fn draw_panel_with_opacity(&mut self, ui: &mut Ui, draw: fn(&mut Self, &mut Ui), opacity: f32) {
        let previous = ui.opacity();
        ui.set_opacity(opacity);
        draw(self, ui);
        ui.set_opacity(previous);
    }

    /// Hands a departing panel's retained paint to the exit fader, so a closed
    /// Explorer / Properties / Output dissolves with its real last frame instead
    /// of a grey stand-in. Returns `None` for a panel with no snapshot; the
    /// caller falls back to chrome. Called only when a panel left the dock.
    pub(crate) fn take_panel_paint(
        &mut self,
        key: &str,
    ) -> Option<(egui::LayerId, Vec<egui::epaint::ClippedShape>)> {
        let slot = match key {
            "explorer" => &mut self.panel_cache.explorer,
            "properties" => &mut self.panel_cache.properties,
            "output" => &mut self.panel_cache.output,
            _ => return None,
        };
        let panel = slot.take()?;
        // The exit fader changes alpha every frame. Source paint keeps text
        // galleys shared and avoids cloning the retained mesh vertices.
        Some((panel.paint.layer(), panel.paint.source_shapes().to_vec()))
    }

    fn panel_inactive(&self, ctx: &Context, area: Rect, tab: Tab) -> bool {
        // A pointer press, keyboard action, or active control can change
        // state even outside the panel. Scroll inertia and animations that
        // continue on their own prevent capture by requesting a repaint.
        !egui::Popup::is_any_open(ctx)
            && !crate::explorer::explorer_drag_active(ctx)
            && ctx.input(|i| {
                let area = area.expand(4.0);
                !i.pointer.latest_pos().is_some_and(|p| area.contains(p))
                    && !(i.pointer.any_down()
                        && i.pointer.press_origin().is_some_and(|p| area.contains(p)))
                    && i.events.iter().all(|event| {
                        matches!(
                            event,
                            Event::PointerMoved(_)
                                | Event::MouseMoved(_)
                                | Event::PointerGone
                                | Event::MouseWheel { .. }
                                | Event::Screenshot { .. }
                        )
                    })
            })
            && match tab {
                Tab::Explorer => {
                    self.explorer.renaming.is_none() && self.explorer.scroll_to.is_none()
                }
                Tab::Properties => !self.properties_interacting(),
                Tab::Output => true,
                _ => false,
            }
    }

    fn panel_unchanged(&self, state: &mut State) -> bool {
        let doc = &self.game.doc;
        match state {
            State::Explorer {
                doc: id,
                tree,
                selection,
                expanded,
                filter,
                play_view,
            } => {
                *id == doc.id
                    && *tree == doc.tree_revision
                    && *selection == doc.selection
                    && *filter == self.explorer.filter
                    && *expanded == crate::explorer::expanded_key(&self.explorer)
                    && *play_view == self.play_view()
            }
            State::Properties {
                doc: id,
                tree,
                selection,
                viewport,
                title,
                filter,
                journal,
            } => {
                if *id != doc.id || *selection != doc.selection || *filter != self.props.filter {
                    return false;
                }
                let Some(&first) = selection.first() else {
                    return true;
                };
                if *tree != doc.tree_revision
                    || *viewport != properties_viewport_size(doc, selection, self.game.viewport_rect.size())
                    || *title != doc.title
                {
                    return false;
                }
                let now = doc.journal_end();
                if *journal == now {
                    return true;
                }
                // Models can display the transform of a descendant or their
                // PrimaryPart. Other classes read values from the selection,
                // and resolve reference names using the tree revision above.
                if doc.class_of(first).is_some_and(|class| class == "Model")
                    || !doc.marks_since(*journal).is_some_and(|marks| {
                        !marks.iter().any(|mark| match *mark {
                            Mark::Prop(r, _) => selection.contains(&r),
                            Mark::Tree(_) => true,
                        })
                    })
                {
                    return false;
                }
                *journal = now;
                true
            }
            State::Output {
                lines,
                generation,
                row_height,
            } => {
                *lines == self.game.log.len()
                    && *generation == self.output_view.log_generation
                    && *row_height == crate::output_panel::line_h()
            }
        }
    }

    fn panel_state(&self, tab: Tab) -> State {
        let doc = &self.game.doc;
        match tab {
            Tab::Explorer => State::Explorer {
                doc: doc.id,
                tree: doc.tree_revision,
                selection: doc.selection.clone(),
                expanded: crate::explorer::expanded_key(&self.explorer),
                filter: self.explorer.filter.clone(),
                play_view: self.play_view(),
            },
            Tab::Properties => State::Properties {
                doc: doc.id,
                tree: doc.tree_revision,
                selection: doc.selection.clone(),
                filter: self.props.filter.clone(),
                viewport: properties_viewport_size(doc, &doc.selection, self.game.viewport_rect.size()),
                title: doc.title.clone(),
                journal: doc.journal_end(),
            },
            Tab::Output => State::Output {
                lines: self.game.log.len(),
                generation: self.output_view.log_generation,
                row_height: crate::output_panel::line_h(),
            },
            _ => unreachable!("only Explorer, Properties and Output are retained"),
        }
    }

    fn play_view(&self) -> Option<(RunMode, Side)> {
        self.game
            .play
            .as_ref()
            .map(|play| (play.mode, play.showing))
    }

    fn panel_slot(&mut self, tab: Tab) -> &mut Option<Panel> {
        match tab {
            Tab::Explorer => &mut self.panel_cache.explorer,
            Tab::Properties => &mut self.panel_cache.properties,
            Tab::Output => &mut self.panel_cache.output,
            _ => unreachable!("only Explorer, Properties and Output are retained"),
        }
    }

    fn panel_rows(&mut self, tab: Tab) -> &mut usize {
        match tab {
            Tab::Explorer => &mut self.hud.explorer_rows,
            Tab::Properties => &mut self.hud.property_rows,
            Tab::Output => &mut self.hud.output_lines,
            _ => unreachable!("only Explorer, Properties and Output are retained"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replay_geometry(order: egui::Order, area: Rect) -> Geometry {
        Geometry {
            id: Id::new("panel_body"),
            layer: egui::LayerId::new(order, Id::new("panel_host")),
            area,
            clip: area,
            enabled: true,
            focus: None,
        }
    }

    #[test]
    fn rigid_move_replay_accepts_only_same_layer_diagonal_motion_at_equal_width() {
        let old_rect = Rect::from_min_size(egui::pos2(20.0, 80.0), egui::vec2(412.0, 300.0));
        let moved_rect = Rect::from_min_size(egui::pos2(27.5, 65.0), egui::vec2(412.0, 479.0));
        let old = replay_geometry(egui::Order::Middle, old_rect);
        let mut moved = replay_geometry(egui::Order::Middle, moved_rect);
        moved.clip = Rect::from_min_size(moved_rect.min, egui::vec2(300.0, 120.0));
        assert_eq!(rigid_panel_move(&old, &moved), Some(egui::vec2(7.5, -15.0)));

        let resized = replay_geometry(
            egui::Order::Middle,
            Rect::from_min_size(moved_rect.min, egui::vec2(409.0, 479.0)),
        );
        assert_eq!(rigid_panel_move(&old, &resized), None, "a real width change must relayout text");
        let docked = replay_geometry(egui::Order::Background, moved_rect);
        assert_eq!(rigid_panel_move(&old, &docked), None, "Background paint cannot replay on Middle");
        let mut disabled = replay_geometry(egui::Order::Middle, moved_rect);
        disabled.enabled = false;
        assert_eq!(rigid_panel_move(&old, &disabled), None);
        let mut focused = replay_geometry(egui::Order::Middle, moved_rect);
        focused.focus = Some(Id::new("focused_widget"));
        assert_eq!(rigid_panel_move(&old, &focused), None);
    }

    #[test]
    fn unrelated_ui_motion_does_not_defer_a_stationary_panel_capture() {
        let _pin = crate::motion::test_support::pin(true);
        let ctx = Context::default();
        crate::motion::mark_ui_anim(&ctx);
        assert!(
            !defer_capture_for_layout(&ctx, 1.0),
            "a hover or floating fade must not preserve old panel geometry"
        );
        crate::motion::mark_layout_anim(&ctx);
        assert!(defer_capture_for_layout(&ctx, 1.0), "real dock motion still avoids double tessellation");
        assert!(!defer_capture_for_layout(&ctx, 0.5), "an entrance captures its first neutral frame");
    }

    #[test]
    fn idle_snapshot_preserves_hit_targets_until_the_first_click() {
        let ctx = Context::default();
        let target = Rect::from_min_size(egui::pos2(40.0, 40.0), egui::vec2(80.0, 24.0));
        let mut cache = None;
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let start = ctx.begin_ui_snapshot(ui.layer_id());
            ui.put(target, egui::Button::new("Select"));
            cache = ctx.end_ui_snapshot(start);
        })
        .textures_delta
        .clear();
        let cache = cache.expect("inactive button should be captured");
        ctx.run_ui(egui::RawInput::default(), |_| {
            ctx.replay_ui_snapshot_faded(&cache, 0.4);
        })
        .drop_without_applying_deltas();

        let pos = target.center();
        let events = [
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let mut clicked = false;
        ctx.run_ui(
            egui::RawInput {
                events: events.to_vec(),
                ..Default::default()
            },
            |ui| {
                clicked |= ui.put(target, egui::Button::new("Select")).clicked();
            },
        )
        .textures_delta
        .clear();
        assert!(clicked);
    }

    #[test]
    fn entrance_capture_stays_neutral_while_each_replay_gets_current_alpha() {
        let ctx = Context::default();
        rustudio_engine::ti::install(&ctx);
        let rect = Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(120.0, 40.0));
        let mut cache = None;
        let first = ctx.run_ui(Default::default(), |ui| {
            let start = ctx.begin_ui_snapshot(ui.layer_id());
            ui.painter().rect_filled(rect, 4.0, egui::Color32::WHITE);
            cache = ctx.end_ui_snapshot_faded(start, 0.25);
        });
        let first_alpha = first.shapes.iter().find_map(|cs| match &cs.shape {
            egui::epaint::Shape::Rect(r) => Some(r.fill.a()),
            _ => None,
        });
        assert_eq!(first_alpha, Some(64), "the visible first frame is faded");
        first.drop_without_applying_deltas();
        let cache = cache.expect("inactive entrance frame should be captured");
        let mut retained_peak = 0;
        for clipped in cache.shapes() {
            if let egui::epaint::Shape::Mesh(mesh) = &clipped.shape {
                // Rounded-rect feathering legitimately has alpha=0 rim
                // vertices; the opaque interior is what exposes double fade.
                retained_peak = retained_peak.max(mesh.vertices.iter().map(|v| v.color.a()).max().unwrap_or(0));
            }
        }
        assert_eq!(retained_peak, 255, "retained mesh interior must stay neutral");

        let second = ctx.run_ui(Default::default(), |_| {
            ctx.replay_ui_snapshot_faded(&cache, 0.5);
        });
        let replay_alpha = second.shapes.iter().find_map(|cs| match &cs.shape {
            egui::epaint::Shape::Rect(r) => Some(r.fill.a()),
            _ => None,
        });
        assert!(
            replay_alpha.is_some_and(|a| (127..=128).contains(&a)),
            "source replay must fade once without cloning retained meshes"
        );
        second.drop_without_applying_deltas();
    }

    #[test]
    fn faded_text_keeps_its_cached_galley_and_applies_placeholder_alpha_once() {
        let ctx = Context::default();
        rustudio_engine::ti::install(&ctx);
        let mut cached = None;
        let output = ctx.run_ui(Default::default(), |ui| {
            let galley = ui.painter().layout_no_wrap(
                "Explorer and Properties text".into(),
                egui::FontId::proportional(14.0),
                egui::Color32::PLACEHOLDER,
            );
            cached = Some(galley.clone());
            let mut painter = ui.painter().clone();
            painter.multiply_opacity(0.5);
            painter.galley(egui::Pos2::ZERO, galley, egui::Color32::WHITE);
        });
        let cached = cached.expect("galley laid out");
        let text = output.shapes.iter().find_map(|cs| match &cs.shape {
            egui::epaint::Shape::Text(text) => Some(text),
            _ => None,
        }).expect("text shape emitted");
        assert!(Arc::ptr_eq(&cached, &text.galley), "a fade must not clone cached glyph meshes");
        assert_eq!(text.opacity_factor, 0.5);
        assert_eq!(text.fallback_color, egui::Color32::WHITE);
        let primitives = ctx.tessellate(output.shapes.clone(), output.pixels_per_point);
        let mut alphas = Vec::new();
        for p in primitives {
            if let egui::epaint::Primitive::Mesh(mesh) = p.primitive {
                alphas.extend(mesh.vertices.iter().map(|v| v.color.a()));
            }
        }
        assert!(!alphas.is_empty());
        assert!(alphas.into_iter().all(|a| a == 128), "placeholder text must fade exactly once");
        output.drop_without_applying_deltas();
    }

    #[test]
    fn properties_tracks_viewport_size_only_for_viewport_backed_values() {
        let mut doc = rustudio_core::doc::Document::new_place();
        let ws = doc.workspace().expect("workspace");
        let part = doc.insert(ws, rbx_dom_weak::InstanceBuilder::new("Part"));
        let camera = doc.insert(ws, rbx_dom_weak::InstanceBuilder::new("Camera"));
        let screen = doc.insert(ws, rbx_dom_weak::InstanceBuilder::new("ScreenGui"));
        let size = Vec2::new(800.0, 600.0);
        assert_eq!(properties_viewport_size(&doc, &[ws, part], size), None);
        assert_eq!(properties_viewport_size(&doc, &[camera], size), Some(size));
        assert_eq!(properties_viewport_size(&doc, &[screen], size), Some(size));
    }
}
