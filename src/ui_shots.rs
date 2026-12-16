//! `--ui-shots DIR`: pictures of rustudio's chrome for the side-by-side
//! comparison with Studio (checks/ui; tools/ui_compare.py makes the pairs):
//! each ribbon tab, each menu opened by a click on its title, the Explorer,
//! the test drop-down and the account menu. Each is DIR/<name>.png (the whole
//! window) with DIR/rects.json giving where to crop.

use std::path::PathBuf;

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput};

use crate::app::Editor;
use crate::studio_ui::{menu_rect_key, tab_rect_key, RibbonTab, MENUS};

#[derive(Clone, Copy)]
enum RuppyPreview {
    Chat,
    Approval,
    Question,
    Settings,
}

#[derive(Clone, Copy)]
pub(crate) enum FloatingPreview {
    Entrance,
    Collapse,
    Settled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScriptPreview {
    Editor,
    RunMenu,
    Console,
    Selection,
    Error,
    Find,
    Fullscreen,
    Travel,
}

enum Show {
    /// Offline Start Page / Profile states (`RUSTUDIO_UI_SHOTS=start`).
    Start(&'static str),
    Ruppy(RuppyPreview),
    Floating(FloatingPreview),
    LiveCollaborators,
    LiveDraft,
    /// Real Script Editor controls; bool = phone/portrait fullscreen set.
    Script(ScriptPreview, bool),
    Tab(RibbonTab),
    /// Open the adaptive section switcher and leave its 3x2 sheet visible.
    SectionPicker,
    /// Open the switcher and choose a real card with pointer events.
    SectionSelect(RibbonTab),
    Click(&'static str),
    Plain,
    View(&'static str, glam::Vec3),
    /// Select this object (Studio's reference set) and show its Properties.
    Props(&'static str),
    /// Run Studio's Output test script (print, warn, error) with timestamps.
    OutputRun,
    /// Open one of the Properties editors on Studio's RefPart: "brickcolor"
    /// (the palette popup), "color" (Select Color) or "slider" (Transparency).
    Editor(&'static str),
    /// The Terrain Editor panel with this tool picked.
    Terrain(crate::terrain_editor::Tool),
    /// RUSTUDIO_UI_SHOTS=plugins (src/plugin_host/ui_ribbon.rs): the
    /// Plugins tab once its icons have loaded, a toolbar button's tooltip,
    /// an open PluginMenu:ShowAsync popup, Customize Shortcuts.
    PluginsTab,
    PluginTip,
    PluginPopup,
    Shortcuts,
}

pub struct UiShots {
    dir: PathBuf,
    shots: Vec<(String, Show)>,
    i: usize,
    t: u32,
    queue: Vec<Event>,
    asked: bool,
    /// Exact press origin for a two-frame click inside a newly opened popup.
    press_pos: Option<Pos2>,
    rects: serde_json::Map<String, serde_json::Value>,
    view_baseline: Option<(rustudio_render::camera::Camera, Vec<rbx_dom_weak::types::Ref>)>,
    pub done: bool,
}

impl UiShots {
    pub fn new(dir: PathBuf) -> Self {
        // Focused Studio shell regression: every overlay is reached through
        // real pointer press/release events, at any `--window` size.
        if std::env::var("RUSTUDIO_UI_SHOTS").as_deref() == Ok("shell") {
            let _ = std::fs::create_dir_all(&dir);
            let shots = vec![
                ("studio-shell".into(), Show::Plain),
                ("studio-sections".into(), Show::SectionPicker),
                ("studio-section-model".into(), Show::SectionSelect(RibbonTab::Model)),
                ("studio-app-menu".into(), Show::Click("menu.File")),
                ("studio-test-menu".into(), Show::Click("menu.Test")),
                ("studio-account".into(), Show::Click("account")),
            ];
            return UiShots { dir, shots, i: 0, t: 0, queue: Vec::new(), asked: false, press_pos: None, rects: Default::default(), view_baseline: None, done: false };
        }
        if std::env::var("RUSTUDIO_UI_SHOTS").as_deref() == Ok("start") {
            let _ = std::fs::create_dir_all(&dir);
            let shots = ["home", "profile", "marketplace", "learn", "activity"]
                .into_iter()
                .map(|name| (format!("start-{name}"), Show::Start(name)))
                .collect();
            return UiShots { dir, shots, i: 0, t: 0, queue: Vec::new(), asked: false, press_pos: None, rects: Default::default(), view_baseline: None, done: false };
        }
        if std::env::var("RUSTUDIO_UI_SHOTS").as_deref()==Ok("live") {
            let _=std::fs::create_dir_all(&dir);
            return UiShots {dir,shots:vec![("live-collaborators".into(),Show::LiveCollaborators),("live-script-draft".into(),Show::LiveDraft)],i:0,t:0,queue:Vec::new(),asked:false, press_pos: None,rects:Default::default(),view_baseline: None, done:false};
        }
        if std::env::var("RUSTUDIO_UI_SHOTS").as_deref() == Ok("views") {
            let _ = std::fs::create_dir_all(&dir);
            let shots = [("top", glam::Vec3::Y), ("front", -glam::Vec3::Z),
                ("right", glam::Vec3::X), ("bottom", -glam::Vec3::Y),
                ("back", glam::Vec3::Z), ("left", -glam::Vec3::X)]
                .into_iter().map(|(n,d)| (format!("view-{n}"), Show::View(n,d))).collect();
            return UiShots { dir, shots, i:0, t:0, queue:Vec::new(), asked:false, press_pos: None,
                rects:Default::default(), view_baseline:None, done:false };
        }
        // RUSTUDIO_UI_SHOTS=props: the Properties panel for the objects
        // Studio's were captured with (run with a tall --window).
        if std::env::var("RUSTUDIO_UI_SHOTS").as_deref() == Ok("props") {
            let shots = ["Part", "Model", "Script", "ScreenGui", "Lighting"]
                .into_iter()
                .map(|n| (format!("props-{n}"), Show::Props(n)))
                .collect();
            let _ = std::fs::create_dir_all(&dir);
            return UiShots { dir, shots, i: 0, t: 0, queue: Vec::new(), asked: false, press_pos: None, rects: Default::default(), view_baseline: None, done: false };
        }
        // RUSTUDIO_UI_SHOTS=editors: the Properties editors (round 18).
        if std::env::var("RUSTUDIO_UI_SHOTS").as_deref() == Ok("editors") {
            let _ = std::fs::create_dir_all(&dir);
            let shots = ["brickcolor", "color", "slider", "material-enum", "ribbon-material", "ribbon-color"].into_iter().map(|n| (format!("edit-{n}"), Show::Editor(n))).collect();
            return UiShots { dir, shots, i: 0, t: 0, queue: Vec::new(), asked: false, press_pos: None, rects: Default::default(), view_baseline: None, done: false };
        }
        // RUSTUDIO_UI_SHOTS=terrain: the Terrain Editor with Draw, then Generate.
        if std::env::var("RUSTUDIO_UI_SHOTS").as_deref() == Ok("terrain") {
            let _ = std::fs::create_dir_all(&dir);
            use crate::terrain_editor::Tool;
            let shots = [
                ("create", Tool::Clear),
                ("import", Tool::Import),
                ("generate", Tool::Generate),
                ("clear", Tool::Clear),
                ("select", Tool::Select),
                ("transform", Tool::Transform),
                ("fill", Tool::Fill),
                ("sealevel", Tool::SeaLevel),
                ("draw", Tool::Draw),
                ("sculpt", Tool::Sculpt),
                ("smooth", Tool::Smooth),
                ("paint", Tool::Paint),
                ("flatten", Tool::Flatten),
            ]
                .into_iter()
                .map(|(n, t)| (format!("terrain-{n}"), Show::Terrain(t)))
                .collect();
            return UiShots { dir, shots, i: 0, t: 0, queue: Vec::new(), asked: false, press_pos: None, rects: Default::default(), view_baseline: None, done: false };
        }
        // RUSTUDIO_UI_SHOTS=plugins: plugin toolbars, menus, shortcuts.
        if std::env::var("RUSTUDIO_UI_SHOTS").as_deref() == Ok("plugins") {
            let _ = std::fs::create_dir_all(&dir);
            let shots = vec![
                ("plugins-tab".to_string(), Show::PluginsTab),
                ("plugins-menu".to_string(), Show::Click("menu.Plugins")),
                ("plugins-tip".to_string(), Show::PluginTip),
                ("plugins-popup".to_string(), Show::PluginPopup),
                ("plugins-shortcuts".to_string(), Show::Shortcuts),
            ];
            return UiShots { dir, shots, i: 0, t: 0, queue: Vec::new(), asked: false, press_pos: None, rects: Default::default(), view_baseline: None, done: false };
        }
        // RUSTUDIO_UI_SHOTS=ruppy: deterministic agent states, with all Ruppy
        // network entry points disabled by Ruppy::begin_ui_preview.
        if std::env::var("RUSTUDIO_UI_SHOTS").as_deref() == Ok("ruppy") {
            let _ = std::fs::create_dir_all(&dir);
            let shots = [
                ("ruppy-chat", RuppyPreview::Chat),
                ("ruppy-approval", RuppyPreview::Approval),
                ("ruppy-question", RuppyPreview::Question),
                ("ruppy-settings", RuppyPreview::Settings),
            ].into_iter().map(|(n, p)| (n.into(), Show::Ruppy(p))).collect();
            return UiShots { dir, shots, i: 0, t: 0, queue: Vec::new(), asked: false, press_pos: None, rects: Default::default(), view_baseline: None, done: false };
        }
        // RUSTUDIO_UI_SHOTS=floating: real in-viewport Explorer + Properties
        // during entrance, half-way through collapse, and settled expanded.
        if std::env::var("RUSTUDIO_UI_SHOTS").as_deref() == Ok("floating") {
            let _ = std::fs::create_dir_all(&dir);
            let shots = vec![
                ("floating-entrance".to_string(), Show::Floating(FloatingPreview::Entrance)),
                ("floating-collapse".to_string(), Show::Floating(FloatingPreview::Collapse)),
                ("floating-expanded".to_string(), Show::Floating(FloatingPreview::Settled)),
            ];
            return UiShots { dir, shots, i: 0, t: 0, queue: Vec::new(), asked: false, press_pos: None, rects: Default::default(), view_baseline: None, done: false };
        }
        // RUSTUDIO_UI_SHOTS=output: the Output after Studio's test script.
        if std::env::var("RUSTUDIO_UI_SHOTS").as_deref() == Ok("output") {
            let _ = std::fs::create_dir_all(&dir);
            let shots = vec![("output-run-ts".to_string(), Show::OutputRun)];
            return UiShots { dir, shots, i: 0, t: 0, queue: Vec::new(), asked: false, press_pos: None, rects: Default::default(), view_baseline: None, done: false };
        }
        if let Ok(mode) = std::env::var("RUSTUDIO_UI_SHOTS").as_deref() {
            if matches!(mode, "script" | "script-portrait") {
                let portrait = mode == "script-portrait";
                let previews: &[ScriptPreview] = if portrait {
                    &[ScriptPreview::Fullscreen, ScriptPreview::RunMenu, ScriptPreview::Console, ScriptPreview::Selection, ScriptPreview::Error, ScriptPreview::Find]
                } else {
                    &[ScriptPreview::Editor, ScriptPreview::RunMenu, ScriptPreview::Console, ScriptPreview::Selection, ScriptPreview::Error, ScriptPreview::Find, ScriptPreview::Fullscreen, ScriptPreview::Travel]
                };
                let shots = previews.iter().map(|preview| {
                    let name = format!("script-{preview:?}").to_lowercase();
                    (name, Show::Script(*preview, portrait))
                }).collect();
                let _ = std::fs::create_dir_all(&dir);
                return UiShots { dir, shots, i: 0, t: 0, queue: Vec::new(), asked: false, press_pos: None, rects: Default::default(), view_baseline: None, done: false };
            }
        }
        let mut shots: Vec<(String, Show)> = RibbonTab::ALL
            .iter()
            .map(|t| (format!("ribbon-{}", t.label()), Show::Tab(*t)))
            .collect();
        for (title, _) in MENUS {
            shots.push((format!("menu-{title}"), Show::Click(menu_rect_key(title))));
        }
        shots.push(("explorer".into(), Show::Plain));
        shots.push(("test-dropdown".into(), Show::Click("test.type")));
        shots.push(("account-menu".into(), Show::Click("account")));
        let _ = std::fs::create_dir_all(&dir);
        UiShots { dir, shots, i: 0, t: 0, queue: Vec::new(), asked: false, press_pos: None, rects: Default::default(), view_baseline: None, done: false }
    }

    pub(crate) fn is_start_preview(&self) -> bool {
        matches!(self.shots.first(), Some((_, Show::Start(_))))
    }

    pub fn inject(&mut self, raw: &mut RawInput) {
        // Check the set, not `shots.get(i)`: after the last PNG `i == len()` for
        // one closing frame, and falling back to wall time there would move
        // egui's clock backwards (emath's History asserts).
        if matches!(self.shots.first(), Some((_, Show::Floating(_) | Show::Start(_) | Show::Script(_, _)))) {
            // A fixed 60 Hz timeline captures the same point of the spring on
            // a fast GPU and on llvmpipe. Ten virtual seconds between shots
            // flush any previous shot's native egui animations.
            raw.time = Some(1_000.0 + self.i as f64 * 10.0 + self.t as f64 / 60.0);
            raw.predicted_dt = 1.0 / 60.0;
        }
        raw.events.extend(self.queue.drain(..));
        raw.focused = true;
    }

    /// Pre-dock action for `RustudioApp::frame`: floating tabs must leave the
    /// dock before `DockArea` paints, or their widget IDs cross layers in-pass.
    /// `t == 0` is armed by `ui_shots_tick` at the end of warm-up frame 30;
    /// pre-dock actions start on the following frame (`t == 1`).
    pub(crate) fn floating_tick(&self) -> Option<(u32, FloatingPreview)> {
        if self.done || self.t == 0 {
            return None;
        }
        match self.shots.get(self.i) {
            Some((_, Show::Floating(preview))) => Some((self.t, *preview)),
            _ => None,
        }
    }
}

impl Editor {
    /// Studio's reference objects (the capture's RefPart, RefModel with a
    /// part at (0, 10, 0), RefScript, RefGui; Lighting), made on first use.
    fn ui_shots_reference(&mut self, which: &str) -> Option<rbx_dom_weak::types::Ref> {
        use rbx_dom_weak::types::{CFrame, Matrix3, Variant, Vector3};
        use rbx_dom_weak::InstanceBuilder;
        let root = self.game.doc.dom.root_ref();
        let ws = self.game.doc.default_parent();
        let named = |ed: &Editor, parent: rbx_dom_weak::types::Ref, name: &str| {
            ed.game.doc.dom.get_by_ref(parent).and_then(|i| {
                i.children().iter().copied().find(|c| ed.game.doc.dom.get_by_ref(*c).is_some_and(|k| k.name == name))
            })
        };
        let at = |x: f32, y: f32, z: f32| Variant::CFrame(CFrame::new(Vector3::new(x, y, z), Matrix3::identity()));
        Some(match which {
            "Part" => match named(self, ws, "RefPart") {
                Some(r) => r,
                None => self.game.doc.insert(
                    ws,
                    InstanceBuilder::new("Part")
                        .with_name("RefPart")
                        .with_property("Anchored", true)
                        .with_property("CFrame", at(0.0, 6.0, -10.0)),
                ),
            },
            "Model" => match named(self, ws, "RefModel") {
                Some(r) => r,
                None => {
                    let m = self.game.doc.insert(ws, InstanceBuilder::new("Model").with_name("RefModel"));
                    self.game.doc.insert(m, InstanceBuilder::new("Part").with_name("Part").with_property("CFrame", at(0.0, 10.0, 0.0)));
                    m
                }
            },
            "Script" => {
                let sss = self.game.doc.find_child(root, "ServerScriptService")?;
                match named(self, sss, "RefScript") {
                    Some(r) => r,
                    None => self.game.doc.insert(sss, InstanceBuilder::new("Script").with_name("RefScript")),
                }
            }
            "ScreenGui" => {
                let sg = self.game.doc.find_child(root, "StarterGui")?;
                match named(self, sg, "RefGui") {
                    Some(r) => r,
                    None => self.game.doc.insert(sg, InstanceBuilder::new("ScreenGui").with_name("RefGui")),
                }
            }
            _ => self.game.doc.find_child(root, "Lighting")?,
        })
    }

    /// Create deterministic real Luau documents for the Script Editor set.
    /// Returns `(main, module, target)`.
    fn ui_shots_script_documents(&mut self, error: bool) -> (rbx_dom_weak::types::Ref, rbx_dom_weak::types::Ref, rbx_dom_weak::types::Ref) {
        use rbx_dom_weak::types::{Ref, Variant};
        use rbx_dom_weak::InstanceBuilder;
        use std::fmt::Write as _;

        fn ensure(ed: &mut Editor, parent: Ref, class: &str, name: &str, source: &str) -> Ref {
            let existing = ed.game.doc.dom.get_by_ref(parent).and_then(|inst| {
                inst.children().iter().copied().find(|&child| {
                    ed.game.doc.dom.get_by_ref(child).is_some_and(|i| i.name == name && i.class.as_str() == class)
                })
            });
            if let Some(r) = existing {
                let same = matches!(ed.game.doc.prop(r, "Source"), Some(Variant::String(ref current)) if current == source);
                if !same {
                    ed.game.doc.set_props(
                        "Update Script Editor preview",
                        vec![(r, "Source".into(), Variant::String(source.to_string()))],
                        None,
                    );
                    ed.scripts.bufs.remove(&r);
                }
                return r;
            }
            ed.game.doc.insert(
                parent,
                InstanceBuilder::new(class).with_name(name).with_property("Source", Variant::String(source.to_string())),
            )
        }

        let root = self.game.doc.dom.root_ref();
        let sss = self.game.doc.find_child(root, "ServerScriptService").expect("ServerScriptService");
        let replicated = self.game.doc.find_child(root, "ReplicatedStorage").expect("ReplicatedStorage");
        let module_source = "local PreviewMath = {}\n\nfunction PreviewMath.double(value: number): number\n    return value * 2\nend\n\nreturn PreviewMath\n";
        let module = ensure(self, replicated, "ModuleScript", "PreviewMath", module_source);
        let mut main_source = String::from(
            "-- RForge Script Editor · disposable Run preview\nlocal Players = game:GetService(\"Players\")\nlocal ReplicatedStorage = game:GetService(\"ReplicatedStorage\")\nlocal PreviewMath = require(ReplicatedStorage:FindFirstChild(\"PreviewMath\"))\n\nlocal CONFIG = {\n    defaultRadius = 12,\n    maxCheckpoints = 24,\n    accent = Color3.fromRGB(126, 146, 255),\n}\n\nlocal Checkpoint = {}\nCheckpoint.__index = Checkpoint\n\ntype Checkpoint = {\n    name: string,\n    radius: number,\n    enabled: boolean,\n}\n\nfunction Checkpoint.new(name: string, radius: number?)\n    local self = setmetatable({}, Checkpoint)\n    self.name = name\n    self.radius = radius or CONFIG.defaultRadius\n    self.enabled = true\n    return self\nend\n\nfunction Checkpoint:describe(): string\n    return string.format(\"%s · %d studs\", self.name, self.radius)\nend\n\n",
        );
        for index in 1..=16 {
            writeln!(
                main_source,
                "local function checkpoint_{index:02}(index: number): (string, number)\n    local checkpoint = Checkpoint.new(string.format(\"Checkpoint %02d\", index), 6 + index)\n    if checkpoint.radius > CONFIG.defaultRadius then\n        return checkpoint:describe(), checkpoint.radius\n    end\n    return checkpoint.name, CONFIG.defaultRadius\nend\n"
            ).unwrap();
        }
        main_source.push_str(
            "local checkpoints = {}\nfor index = 1, 3 do\n    local checkpoint = Checkpoint.new(string.format(\"Checkpoint %02d\", index), 8 + index)\n    table.insert(checkpoints, checkpoint)\nend\n\nprint(\"selection-ok\", 42)\n\n-- This mutation must exist only inside the disposable DataModel.\nlocal marker = Instance.new(\"Folder\")\nmarker.Name = \"DisposableRunMarker\"\nmarker.Parent = ReplicatedStorage\n\nprint(\"RForge preview ready\", PreviewMath.double(21), #checkpoints)\nwarn(\"Preview warning: synchronous Run has no live players\")\nreturn { status = \"ready\", answer = PreviewMath.double(21), count = #checkpoints }\n",
        );
        let main = ensure(self, sss, "Script", "RForgeScriptPreview", &main_source);
        let error_source = "-- Error diagnostic preview\nlocal function explode()\n    print(\"before failure\")\n    error(\"Checkpoint preview exploded\")\nend\n\nexplode()\n";
        let diagnostic = ensure(self, sss, "Script", "RForgeErrorPreview", error_source);
        let target = if error { diagnostic } else { main };
        (main, module, target)
    }

    fn ui_shots_script_ref(&self, error: bool) -> rbx_dom_weak::types::Ref {
        let name = if error { "RForgeErrorPreview" } else { "RForgeScriptPreview" };
        self.game.doc.dom.descendants().find(|inst| inst.name == name).map(|inst| inst.referent()).expect("Script preview document")
    }

    fn ui_shots_script_reset(&mut self, ctx: &egui::Context, preview: ScriptPreview, portrait: bool) -> (rbx_dom_weak::types::Ref, rbx_dom_weak::types::Ref) {
        let (main, module, target) = self.ui_shots_script_documents(matches!(preview, ScriptPreview::Error));
        self.ui_rects.retain(|key, _| !key.starts_with("script."));
        egui::Popup::close_all(ctx);
        self.set_script_maximized(None);
        crate::plugin_host::script_docs::open(module, None, true);
        self.open_script.push(module);
        self.open_script.push(target);
        crate::plugin_host::script_docs::set_active(Some(target));
        if portrait && !matches!(preview, ScriptPreview::Travel) {
            self.set_script_maximized(Some(target));
        }
        self.set_script_console_open(false);
        if matches!(preview, ScriptPreview::Console | ScriptPreview::Selection | ScriptPreview::Error) {
            self.game.log.clear();
            self.output_view.log_cleared();
        }
        let text = self.game.doc.prop(target, "Source").and_then(|v| match v {
            rbx_dom_weak::types::Variant::String(text) => Some(text),
            _ => None,
        }).unwrap_or_default();
        let editor_id = egui::Id::new(("script_text", target));
        let mut state = egui::TextEdit::load_state(ctx, editor_id).unwrap_or_default();
        let selection = match preview {
            ScriptPreview::RunMenu | ScriptPreview::Selection => text.find("print(\"selection-ok\", 42)").map(|at| (at, "print(\"selection-ok\", 42)".len())),
            ScriptPreview::Find => text.find("Checkpoint").map(|at| (at, "Checkpoint".len())),
            _ => None,
        };
        if let Some((start, len)) = selection {
            let lo = text[..start].chars().count();
            let hi = lo + text[start..start + len].chars().count();
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(lo),
                egui::text::CCursor::new(hi),
            )));
            // A real drag-selection owns TextEdit focus/IME. Without this,
            // egui 0.36 intentionally collapses an unfocused range on show.
            ctx.memory_mut(|m| m.request_focus(editor_id));
        } else {
            state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(0))));
        }
        state.store(ctx, editor_id);
        (main, target)
    }

    fn validate_script_shot(&self, ctx: &egui::Context, preview: ScriptPreview, portrait: bool) {
        let viewport = ctx.viewport_rect();
        let rect = |key: &str| -> egui::Rect {
            let r = *self.ui_rects.get(key).unwrap_or_else(|| panic!("{preview:?}: missing {key}"));
            assert!(viewport.contains_rect(r), "{preview:?}: {key} outside {viewport:?}: {r:?}");
            assert!(r.width() > 1.0 && r.height() > 1.0, "{preview:?}: collapsed {key}: {r:?}");
            r
        };
        let toolbar = rect("script.toolbar");
        let code = rect("script.code");
        let short_docked = viewport.height() < 500.0
            && matches!(
                preview,
                ScriptPreview::Editor
                    | ScriptPreview::RunMenu
                    | ScriptPreview::Console
                    | ScriptPreview::Selection
                    | ScriptPreview::Error
                    | ScriptPreview::Find
            );
        let folded_status = short_docked
            && matches!(preview, ScriptPreview::Console | ScriptPreview::Selection | ScriptPreview::Error | ScriptPreview::Find);
        let status = if folded_status {
            for key in ["script.status", "script.settings", "script.language"] {
                assert!(!self.ui_rects.contains_key(key), "{preview:?}: {key} must yield its lane to code");
            }
            None
        } else {
            let status = rect("script.status");
            rect("script.settings");
            rect("script.language");
            Some(status)
        };
        if short_docked {
            assert!(code.height() >= 28.0, "{preview:?}: short landscape leaves too little code: {code:?}");
            assert!(toolbar.height() <= 50.0, "{preview:?}: short landscape toolbar is not compact: {toolbar:?}");
        }
        let controls = ["script.run", "script.stop", "script.find", "script.more", "script.maximize"];
        for (index, key) in controls.iter().enumerate() {
            let r = rect(key);
            assert!(toolbar.contains_rect(r), "{preview:?}: {key} escapes toolbar");
            assert!(r.width() >= 34.0 && r.height() >= 34.0, "{preview:?}: undersized {key}: {r:?}");
            for other in controls.iter().skip(index + 1) {
                let b = rect(other);
                let overlap = r.intersect(b);
                assert!(overlap.width() <= 0.5 || overlap.height() <= 0.5, "{preview:?}: {key} overlaps {other}");
            }
        }
        assert!(rect("script.run.menu").width() >= 30.0, "split Run arrow target shrank");
        if let Some(status) = status {
            assert!(status.top() >= code.bottom() - 1.0, "status bar overlaps code");
        }
        let minimap = self.ui_rects.get("script.minimap").copied();
        if code.width() >= 500.0 {
            let mini = minimap.expect("wide code must keep its syntax minimap");
            assert!(code.contains_rect(mini), "minimap escapes code card");
            assert!(mini.width() >= 64.0 && mini.height() >= 40.0);
        } else {
            assert!(minimap.is_none(), "narrow phone must fold minimap before compressing code");
        }
        eprintln!("ui-shots {preview:?} layout toolbar={toolbar:?} code={code:?} status={status:?}");
        match preview {
            ScriptPreview::RunMenu => {
                let popup = rect("script.run.popup");
                for key in ["script.run.menu.script", "script.run.menu.selection", "script.run.menu.play"] {
                    assert!(popup.contains_rect(rect(key)), "{key} escapes Run popup");
                }
            }
            ScriptPreview::Find => {
                let card = rect("script.find.card");
                assert!(card.contains_rect(rect("script.find.query")));
                assert!(card.contains_rect(rect("script.find.replace")));
                // Desktop/tall docks keep Find inline above the code. A short
                // landscape dock may park it as a sheet in the lower Output
                // lane instead; either way it must never cover the TextEdit.
                let inline_above = card.bottom() <= code.top() + 1.0;
                let lane_sheet = short_docked && card.top() >= code.bottom() - 1.0 && card.height() >= 56.0;
                assert!(inline_above || lane_sheet, "Find card overlaps code: card={card:?} code={code:?}");
                if lane_sheet {
                    // `Area::anchor` ignores `fixed_pos`; a wrong offset parks
                    // the sheet on the window edge over Toolbox/Output while
                    // still satisfying every vertical assertion above.
                    assert!(
                        card.left() >= code.left() - 1.0 && card.right() <= code.right() + 1.0,
                        "Find lane sheet escapes the editor column: card={card:?} code={code:?}"
                    );
                }
            }
            ScriptPreview::Console | ScriptPreview::Selection | ScriptPreview::Error => {
                let console = rect("script.console");
                assert!(console.top() >= code.bottom() - 1.0, "Console overlaps code");
                assert!(console.height() >= if short_docked { 56.0 } else { 72.0 });
            }
            ScriptPreview::Fullscreen => {
                rect("script.tab");
                if portrait {
                    assert!(self.ui_rects.get("script.header").is_none(), "360pt header should yield to code");
                } else if viewport.height() >= 500.0 {
                    rect("script.header");
                }
            }
            ScriptPreview::Travel => assert!(!self.is_script_maximized(), "travel captured after hand-off"),
            ScriptPreview::Editor => {}
        }
    }

    /// One step of `--ui-shots` per frame.
    pub fn ui_shots_tick(&mut self, ctx: &egui::Context) {
        let Some(mut s) = self.harness.ui_shots.take() else {
            return;
        };
        ctx.request_repaint();
        if self.game.frame_no < 30 || s.done {
            self.harness.ui_shots = Some(s);
            return;
        }
        let Some((name, show)) = s.shots.get(s.i) else {
            let _ = std::fs::write(s.dir.join("rects.json"), serde_json::to_string_pretty(&s.rects).unwrap_or_default());
            s.done = true;
            if s.view_baseline.is_some() { self.game.doc.mark_saved_at(self.game.doc.revision); }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            self.harness.ui_shots = Some(s);
            return;
        };
        let name = name.clone();
        if let Show::Script(preview, portrait) = show {
            if s.t == 0 || s.t % 60 == 0 {
                eprintln!(
                    "ui-shots {name} (index {}, t={}, asked={}, maximized={}, {preview:?}, portrait={portrait})",
                    s.i, s.t, s.asked, self.is_script_maximized()
                );
            }
        }
        if matches!(show,Show::LiveCollaborators | Show::LiveDraft) && self.live_team_create_place().is_none() {
            if self.harness.run.started.elapsed().as_secs()>120 {self.error("Live UI capture could not join the test place");ctx.send_viewport_cmd(egui::ViewportCommand::Close);}
            self.harness.ui_shots=Some(s);return;
        }

        if matches!(show, Show::View(_, _)) && s.t == 5 && self.game.cam.view_transition.is_some() {
            ctx.request_repaint();
            self.harness.ui_shots = Some(s);
            return;
        }
        // Plugin shots wait (up to a minute) for the toolbars, their icons,
        // and an open popup.
        if s.t == 7 && self.harness.run.started.elapsed().as_secs() < 60 {
            let ready = match show {
                Show::PluginsTab | Show::PluginTip => {
                    !self.plugin_bar.model.groups.is_empty() && !self.plugin_bar.icons.busy()
                }
                Show::PluginPopup => !self.plugin_bar.model.menus.is_empty(),
                _ => true,
            };
            if !ready {
                self.ui.tab = crate::studio_ui::RibbonTab::Plugins;
                self.harness.ui_shots = Some(s);
                return;
            }
        }
        let click_at = |key: &str, ed: &Editor| ed.ui_rects.get(key).map(|r| r.center());
        match (s.t, show) {
            (0, Show::Start(destination)) => {
                self.begin_start_ui_preview(ctx, &s.dir, destination);
            }
            (0, Show::View(_, direction)) => {
                self.game.cam.select_view((*direction + if direction.y.abs() > 0.9 { glam::Vec3::Z * 0.3 } else { glam::Vec3::Y * 0.3 }).normalize());
                let target = self.ui_shots_reference("Part");
                self.select(target.into_iter().collect());
                s.view_baseline = Some((self.game.cam.clone(), self.game.doc.selection.clone()));
            }
            (2 | 3, Show::View(label, _)) => {
                let key = format!("view.{label}");
                let r = *self.ui_rects.get(key.as_str()).expect("selector must be laid out");
                assert!(self.game.viewport_rect.contains_rect(r), "selector outside viewport");
                assert!(r.width() >= 20.0 && r.height() >= 20.0);
                let p = r.center();
                s.queue.push(Event::PointerMoved(p));
                s.queue.push(Event::PointerButton { pos:p, button:PointerButton::Primary,
                    pressed:s.t == 2, modifiers:Modifiers::NONE });
            }
            (5, Show::View(label, direction)) => {
                let (before, selection) = s.view_baseline.as_ref().unwrap();
                assert_eq!(&self.game.doc.selection, selection, "selector leaked selection");
                assert!(self.drag.is_none() && self.marquee.is_none(), "selector leaked drag");
                assert_eq!(self.game.cam.focus, before.focus);
                assert!((self.game.cam.pos.distance(self.game.cam.focus) - before.pos.distance(before.focus)).abs() < 1e-4);
                assert!((self.game.cam.forward() + *direction).length() < 1e-5);
                assert!(self.game.cam.view().is_finite());
                assert_eq!(self.game.cam.fov_deg, before.fov_deg);
                std::fs::write(s.dir.join(format!("view-{label}.validation.json")),
                    serde_json::to_vec_pretty(&serde_json::json!({
                        "view": label, "selection_preserved": true, "no_drag_or_marquee": true,
                        "focus": self.game.cam.focus.to_array(), "distance": self.game.cam.pos.distance(self.game.cam.focus),
                        "forward": self.game.cam.forward().to_array(), "lens_preserved": true,
                        "button_inside_viewport": true
                    })).unwrap()).expect("write view validation");
                s.queue.push(Event::PointerMoved(self.game.viewport_rect.center()));
                eprintln!("VIEW VALIDATED {label}: selection preserved, no drag/marquee, focus {:?}, distance {}, forward {:?}", self.game.cam.focus, self.game.cam.pos.distance(self.game.cam.focus), self.game.cam.forward());
            }
            (0,Show::LiveCollaborators)=>self.cloud.live_collaborators_open=true,
            (0,Show::LiveDraft)=>{
                self.cloud.live_collaborators_open=false;
                let reference=self.game.doc.dom.descendants().find(|i|i.class.as_str()=="ModuleScript" && i.name=="rustudio_script_probe" && self.game.doc.dom.get_by_ref(i.parent()).is_some_and(|p|p.name=="rustudio_tc_test")).map(|i|i.referent());
                if let Some(reference)=reference {
                    self.open_script.push(reference);
                    self.game.doc.set_props("Test local script draft",vec![(reference,"Source".into(),rbx_dom_weak::types::Variant::String("-- rustudio private draft UI probe\nreturn 6\n".into()))],None);
                } else {self.error("The marked live script UI probe is unavailable");}
            }

            (0, Show::Ruppy(preview)) => {
                use crate::ruppy::{Msg, Role};
                use crate::ruppy_tools::protocol::ToolCall;
                use serde_json::json;
                self.ruppy.begin_ui_preview("Preview Builder");
                self.ruppy_window.begin_ui_preview(if matches!(preview, RuppyPreview::Settings) {
                    crate::ruppy_window::Tab::Settings
                } else {
                    crate::ruppy_window::Tab::Chats
                });
                match preview {
                    RuppyPreview::Chat => {
                        self.ruppy.messages.push(Msg::new(Role::User, "Add a server script that prints when the checkpoint is ready.".into()));
                        self.ruppy.messages.push(Msg::new(Role::Assistant, "I added **CheckpointServer** and checked its Luau syntax.\n\n```luau\nprint(\"Checkpoint ready\")\n```\n\nRun a bounded Play test when you're ready.".into()));
                    }
                    RuppyPreview::Approval => {
                        self.ruppy.messages.push(Msg::new(Role::User, "Remove the obsolete Baseplate.".into()));
                        let arguments = json!({"paths":["game.Workspace.Baseplate"],"expected_revision":self.game.doc.revision});
                        let raw_json = json!({"ruppy_tool":"delete_instances","arguments":arguments}).to_string();
                        let call = ToolCall { id: "preview-delete".into(), name: "delete_instances".into(), arguments };
                        self.ruppy.begin_ui_tool_preview(self.game.doc.id, call, &raw_json);
                        crate::ruppy_tools::tick(self, ctx);
                    }
                    RuppyPreview::Question => {
                        self.ruppy.messages.push(Msg::new(Role::User, "Make the checkpoint award something.".into()));
                        let arguments = json!({"question":"What should touching the checkpoint award?","options":[{"id":"coins","label":"10 coins","description":"Add to a leaderstats Coins value."},{"id":"speed","label":"Temporary speed","description":"Boost WalkSpeed for 5 seconds."}],"allow_custom":true});
                        let raw_json = json!({"ruppy_tool":"ask_user","arguments":arguments}).to_string();
                        let call = ToolCall { id: "preview-question".into(), name: "ask_user".into(), arguments };
                        self.ruppy.begin_ui_tool_preview(self.game.doc.id, call, &raw_json);
                        crate::ruppy_tools::tick(self, ctx);
                    }
                    RuppyPreview::Settings => {}
                }
                if !matches!(preview, RuppyPreview::Settings) {
                    self.ruppy_window.sync_ui_preview(&self.ruppy);
                }
            },
            (0, Show::Props(which)) => {
                let target = self.ui_shots_reference(which);
                self.ui.panel_requests.push((crate::app::Tab::Explorer, Some(false)));
                self.select(target.into_iter().collect());
            }
            (0, Show::Editor(_)) => {
                let target = self.ui_shots_reference("Part");
                self.ui.panel_requests.push((crate::app::Tab::Explorer, Some(false)));
                self.select(target.into_iter().collect());
            }
            (3, Show::Editor(which)) => match *which {
                "brickcolor" => {
                    let v = self.ui_rects.get("props.brickcolor").copied().unwrap_or(egui::Rect::NOTHING);
                    self.props.brick_popup = Some(crate::color_editors::BrickPopup::new("BrickColor", v.left_bottom() + egui::vec2(0.0, 1.0), self.game.frame_no));
                }
                "color" => {
                    let rgb = match self.game.doc.selection.first().and_then(|r| self.game.doc.prop(*r, "Color")) {
                        Some(rbx_dom_weak::types::Variant::Color3uint8(c)) => [c.r, c.g, c.b],
                        _ => [163, 162, 165],
                    };
                    self.open_color_dialog("Color", rgb);
                }
                "material-enum" => egui::Popup::open_id(ctx, egui::Id::new(("enum_popup", "Material"))),
                "ribbon-material" | "ribbon-color" => {
                    let k = if *which == "ribbon-material" { "home.material" } else { "home.color" };
                    if let Some(p) = click_at(k, self) {
                        s.queue.push(Event::PointerMoved(p));
                        s.queue.push(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
                    }
                }
                _ => self.props.active_row = Some("Transparency".into()),
            },
            (4, Show::Editor(which)) if which.starts_with("ribbon-") => {
                let k = if *which == "ribbon-material" { "home.material" } else { "home.color" };
                if let Some(p) = click_at(k, self) {
                    s.queue.push(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
                    s.queue.push(Event::PointerMoved(Pos2::new(p.x, p.y - 30.0)));
                }
            }
            (0, Show::OutputRun) => {
                let root = self.game.doc.dom.root_ref();
                if let Some(sss) = self.game.doc.find_child(root, "ServerScriptService") {
                    self.game.doc.insert(
                        sss,
                        rbx_dom_weak::InstanceBuilder::new("Script")
                            .with_name("RefScript")
                            .with_property("Source", "print(\"hello from a script\")\nwarn(\"careful\")\nerror(\"boom\")\n".to_string()),
                    );
                }
                self.game.log.clear();
                self.output_view.show_timestamp = true;
                self.start_run(crate::studio_ui::RunType::Run);
                self.game.log.retain(|l| l.text.contains("RefScript") || l.text.contains('\u{2063}'));
                self.output_view.log_cleared();
            }
            (5, Show::OutputRun) => {
                self.game.log.retain(|l| l.text.contains("RefScript") || l.text.contains('\u{2063}'));
                self.output_view.log_cleared();
            }
            (0, Show::Script(preview, portrait)) => {
                let _ = self.ui_shots_script_reset(ctx, *preview, *portrait);
            }
            (2, Show::Script(ScriptPreview::Console, _)) => {
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("ui_shots_script_revision"), self.game.doc.revision));
                let target = self.ui_shots_script_ref(false);
                ctx.memory_mut(|m| m.request_focus(egui::Id::new(("script_text", target))));
                s.queue.push(Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND });
            }
            (2, Show::Script(preview, portrait)) if !matches!(preview, ScriptPreview::Editor | ScriptPreview::Console) && !(*portrait && matches!(preview, ScriptPreview::Fullscreen)) => {
                let key = match preview {
                    ScriptPreview::Console | ScriptPreview::Selection | ScriptPreview::Error => {
                        ctx.data_mut(|d| d.insert_temp(egui::Id::new("ui_shots_script_revision"), self.game.doc.revision));
                        if matches!(preview, ScriptPreview::Selection) { "script.run.menu" } else { "script.run" }
                    }
                    ScriptPreview::RunMenu => "script.run.menu",
                    ScriptPreview::Find => if self.ui_rects.contains_key("script.replace") { "script.replace" } else { "script.more" },
                    ScriptPreview::Fullscreen | ScriptPreview::Travel => "script.maximize",
                    ScriptPreview::Editor => unreachable!(),
                };
                let p = click_at(key, self).unwrap_or_else(|| panic!("{preview:?}: {key} must be laid out"));
                s.press_pos = Some(p);
                s.queue.push(Event::PointerMoved(p));
                s.queue.push(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
            }
            (3, Show::Script(ScriptPreview::Console, _)) => {
                s.queue.push(Event::Key { key: egui::Key::Enter, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::COMMAND });
            }
            (3, Show::Script(preview, portrait)) if !matches!(preview, ScriptPreview::Editor | ScriptPreview::Console) && !(*portrait && matches!(preview, ScriptPreview::Fullscreen)) => {
                let p = s.press_pos.take().expect("Script toolbar press origin");
                s.queue.push(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
                s.queue.push(Event::PointerMoved(Pos2::new(p.x + 2.0, p.y)));
            }
            (5, Show::Script(ScriptPreview::RunMenu | ScriptPreview::Selection, _)) => {
                assert!(egui::Popup::is_id_open(ctx, egui::Id::new("script_run_menu")), "split Run popup did not open");
                let rect = *self.ui_rects.get("script.run.menu.selection").expect("Run selection row");
                assert!(rect.width() > 120.0 && rect.height() >= 40.0, "Run popup is still in its sizing pass: {rect:?}");
                let target = self.ui_shots_script_ref(false);
                let has_selection = egui::TextEdit::load_state(ctx, egui::Id::new(("script_text", target)))
                    .and_then(|state| state.cursor.char_range())
                    .is_some_and(|range| !range.is_empty());
                assert!(has_selection, "opening Run chrome surrendered TextEdit focus and collapsed its selection");
                if matches!(show, Show::Script(ScriptPreview::Selection, _)) {
                    let p = rect.center();
                    s.press_pos = Some(p);
                    s.queue.push(Event::PointerMoved(p));
                    s.queue.push(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
                }
            }
            (5, Show::Script(ScriptPreview::Find, _)) => {
                if egui::Popup::is_id_open(ctx, egui::Id::new("script_more_menu")) {
                    let r = click_at("script.more.replace", self).expect("Replace must move into More when hidden");
                    s.press_pos = Some(r);
                    s.queue.push(Event::PointerMoved(r));
                    s.queue.push(Event::PointerButton { pos: r, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
                }
            }
            (6, Show::Script(ScriptPreview::Selection | ScriptPreview::Find, _)) => {
                if let Some(p) = s.press_pos.take() {
                    s.queue.push(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
                    s.queue.push(Event::PointerMoved(Pos2::new(p.x + 2.0, p.y)));
                }
            }
            (6, Show::Script(ScriptPreview::Console | ScriptPreview::Error, _)) => {
                let wait_id = egui::Id::new("ui_shots_script_run_wait");
                if self.editor_run_phase() == crate::script_editor::RunPhase::Running {
                    let began = ctx.data(|d| d.get_temp::<std::time::Instant>(wait_id)).unwrap_or_else(|| {
                        let now = std::time::Instant::now();
                        ctx.data_mut(|d| d.insert_temp(wait_id, now));
                        now
                    });
                    assert!(began.elapsed().as_secs() < 20, "isolated Run did not finish");
                    self.harness.ui_shots = Some(s);
                    return;
                }
                ctx.data_mut(|d| d.remove::<std::time::Instant>(wait_id));
                let before = ctx.data(|d| d.get_temp::<u64>(egui::Id::new("ui_shots_script_revision"))).expect("Run revision baseline");
                assert_eq!(self.game.doc.revision, before, "isolated Run mutated the live Document");
                let root = self.game.doc.dom.root_ref();
                let replicated = self.game.doc.find_child(root, "ReplicatedStorage").unwrap();
                assert!(self.game.doc.find_child(replicated, "DisposableRunMarker").is_none(), "copied Instance leaked into the live place");
                if matches!(show, Show::Script(ScriptPreview::Console, _)) {
                    assert_eq!(self.editor_run_phase(), crate::script_editor::RunPhase::Succeeded);
                    for expected in ["RForge preview ready", "Preview warning", "↳", "ready"] {
                        assert!(self.game.log.iter().any(|line| line.text.contains(expected)), "Console missing {expected}");
                    }
                } else {
                    assert_eq!(self.editor_run_phase(), crate::script_editor::RunPhase::Failed);
                    assert!(self.game.log.iter().any(|line| line.text.contains("Checkpoint preview exploded")));
                    let (owner, source_line) = self.editor_console_diagnostic().expect("runtime error diagnostic");
                    assert_eq!(owner, self.ui_shots_script_ref(true));
                    assert_eq!(source_line, 4, "runtime error must link to source line 4");
                    let p = click_at("script.console.diagnostic", self).expect("clickable diagnostic rect");
                    s.press_pos = Some(p);
                    s.queue.push(Event::PointerMoved(p));
                    s.queue.push(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
                }
            }
            (7, Show::Script(ScriptPreview::Error, _)) => {
                let p = s.press_pos.take().expect("diagnostic press origin");
                s.queue.push(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
                s.queue.push(Event::PointerMoved(Pos2::new(p.x + 2.0, p.y)));
            }
            (8, Show::Script(ScriptPreview::Selection, _)) => {
                let wait_id = egui::Id::new("ui_shots_script_run_wait");
                if self.editor_run_phase() == crate::script_editor::RunPhase::Running {
                    let began = ctx.data(|d| d.get_temp::<std::time::Instant>(wait_id)).unwrap_or_else(|| {
                        let now = std::time::Instant::now();
                        ctx.data_mut(|d| d.insert_temp(wait_id, now));
                        now
                    });
                    assert!(began.elapsed().as_secs() < 20, "Run selection did not finish");
                    self.harness.ui_shots = Some(s);
                    return;
                }
                ctx.data_mut(|d| d.remove::<std::time::Instant>(wait_id));
                assert_eq!(self.editor_run_phase(), crate::script_editor::RunPhase::Succeeded);
                let console: Vec<&str> = self.game.log.iter().map(|line| line.text.as_str()).collect();
                assert!(
                    self.game.log.iter().any(|line| line.text.contains("selection-ok") && line.text.contains("42")),
                    "Run selection did not execute its print; live log: {console:#?}"
                );
                assert!(!self.game.log.iter().any(|line| line.text.contains("RForge preview ready")), "Run selection executed the whole script");
                let before = ctx.data(|d| d.get_temp::<u64>(egui::Id::new("ui_shots_script_revision"))).unwrap();
                assert_eq!(self.game.doc.revision, before, "Run selection mutated the live Document");
            }
            (8, Show::Script(ScriptPreview::Error, _)) => {
                let target = self.ui_shots_script_ref(true);
                // The inline Console is below the TextEdit: its click queues
                // `goto` this frame and the editor applies it on the next one.
                assert_eq!(
                    self.scripts.goto.get(&target).copied(),
                    Some(4),
                    "clicking Console diagnostic did not queue its source line"
                );
            }
            (8, Show::Script(ScriptPreview::Find, _)) => {
                assert!(self.ui_rects.contains_key("script.find.replace"), "Find/Replace card did not open from its button");
            }
            (4, Show::Script(ScriptPreview::Travel, _)) if !s.asked => {
                assert!(!self.is_script_maximized(), "fullscreen travel finished before its mid-frame capture");
                s.asked = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            (9, Show::Script(ScriptPreview::Console | ScriptPreview::Error, _)) if !s.asked => {
                if matches!(show, Show::Script(ScriptPreview::Error, _)) {
                    let target = self.ui_shots_script_ref(true);
                    let cursor = egui::TextEdit::load_state(ctx, egui::Id::new(("script_text", target)))
                        .and_then(|state| state.cursor.char_range()).expect("error click caret").primary.index.0;
                    let buf = self.scripts.bufs.get(&target).expect("error ScriptBuf");
                    assert_eq!(buf.error.as_ref().map(|error| error.0), Some(4), "runtime error lost its editor underline");
                    let line = buf.text.chars().take(cursor).filter(|&ch| ch == '\n').count() + 1;
                    assert_eq!(line, 4, "clicking Console diagnostic did not move the caret");
                }
                s.asked = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            (10, Show::Script(ScriptPreview::Editor | ScriptPreview::RunMenu, _)) if !s.asked => {
                s.asked = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            // Selection and Find close a native egui popup only ~50 ms before
            // the old t=9/10 capture, photographing its 200 ms fade over the
            // code. Let the fixed 60 Hz timeline reach a settled frame first;
            // all behavioural assertions for these scenes already ran at t=8.
            (24, Show::Script(ScriptPreview::Selection | ScriptPreview::Find, _)) if !s.asked => {
                s.asked = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            (32, Show::Script(ScriptPreview::Fullscreen, _)) if !s.asked => {
                if !self.is_script_maximized() {
                    let wait_id = egui::Id::new("ui_shots_script_fullscreen_wait");
                    let began = ctx.data(|d| d.get_temp::<std::time::Instant>(wait_id)).unwrap_or_else(|| {
                        let now = std::time::Instant::now();
                        ctx.data_mut(|d| d.insert_temp(wait_id, now));
                        now
                    });
                    assert!(began.elapsed().as_secs() < 5, "maximize button did not reach settled fullscreen");
                    self.harness.ui_shots = Some(s);
                    return;
                }
                ctx.data_mut(|d| d.remove::<std::time::Instant>(egui::Id::new("ui_shots_script_fullscreen_wait")));
                s.asked = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            (0, Show::Tab(t)) => self.ui.tab = *t,
            (0, Show::PluginsTab | Show::PluginPopup) => self.ui.tab = RibbonTab::Plugins,
            (0, Show::Shortcuts) => self.plugin_bar.shortcuts.open = true,
            (0, Show::PluginTip) => {
                self.ui.tab = RibbonTab::Plugins;
                std::env::set_var("RUSTUDIO_PLUGIN_TIPS", "1");
            }
            (2..=7, Show::PluginTip) => {
                if let Some((_, r)) = self.plugin_bar.rects.first() {
                    s.queue.push(Event::PointerMoved(r.center()));
                }
            }
            (0, Show::Terrain(tool)) => {
                self.ui.panel_requests.push((crate::app::Tab::TerrainEditor, Some(true)));
                self.terrain_ed.tab = if crate::terrain_editor::Tool::CREATE.contains(tool) { 0 } else { 1 };
                // "create": the Create tab with no tool picked.
                self.terrain_ed.tool = if name == "terrain-create" { None } else { Some(*tool) };
                // Region tools (round 25): a box on some hills.
                if tool.is_region() && self.terrain_ed.selection.is_none() {
                    self.terrain_ed.selection = Some(crate::terrain_editor::RegionBox::from_studs([0.0, 0.0, 0.0], [128.0, 64.0, 128.0]));
                    self.terrain_action("generate");
                    self.poll_terrain_job(true);
                    self.terrain_ed.selection = Some(crate::terrain_editor::RegionBox::from_studs([0.0, 16.0, 0.0], [40.0, 32.0, 32.0]));
                    self.game.cam.mode = rustudio_render::camera::CameraMode::Fly;
                    self.game.cam.basis = None;
                    self.game.cam.pos = glam::Vec3::new(50.0, 75.0, 90.0);
                    self.game.cam.focus = glam::Vec3::ZERO;
                    self.game.cam.yaw = 0.5;
                    self.game.cam.pitch = -0.55;
                }
            }
            (0, Show::SectionPicker | Show::SectionSelect(_)) => {
                let p = click_at("ribbon.sections", self).expect("section switcher must be laid out");
                s.queue.push(Event::PointerMoved(p));
                s.queue.push(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
            }
            (1, Show::SectionPicker | Show::SectionSelect(_)) => {
                let p = click_at("ribbon.sections", self).expect("section switcher must remain laid out");
                s.queue.push(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
            }
            (2, Show::SectionSelect(tab)) => {
                // Popup + Grid each have an invisible, non-interactive sizing
                // pass. Wait for the first visible layout before pressing.
                assert!(egui::Popup::is_id_open(ctx, egui::Id::new("studio_ribbon_sections_popup")), "section switcher did not open from its real button");
                assert!(self.ui_rects.contains_key(tab_rect_key(*tab)), "selected section card must be laid out");
            }
            (3, Show::SectionSelect(tab)) => {
                let p = click_at(tab_rect_key(*tab), self).expect("selected section card must be visible");
                s.press_pos = Some(p);
                s.queue.push(Event::PointerMoved(p));
                s.queue.push(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
            }
            (4, Show::SectionSelect(_)) => {
                let p = s.press_pos.take().expect("section card press origin");
                s.queue.push(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
                s.queue.push(Event::PointerMoved(Pos2::new(p.x + 2.0, p.y)));
            }
            (7, Show::SectionSelect(tab)) => {
                assert_eq!(self.ui.tab, *tab, "clicking the section card did not switch the ribbon");
                assert!(!egui::Popup::is_id_open(ctx, egui::Id::new("studio_ribbon_sections_popup")), "section switcher stayed open after selection");
            }
            (7, Show::SectionPicker) => {
                assert!(egui::Popup::is_id_open(ctx, egui::Id::new("studio_ribbon_sections_popup")), "section picker closed before capture");
                for tab in RibbonTab::ALL {
                    assert!(self.ui_rects.contains_key(tab_rect_key(tab)), "missing {:?} section card", tab);
                }
            }
            // Studio's desktop menu strip is now the RForge app-menu popup:
            // open its brand button first, then click the real submenu entry.
            (0, Show::Click(k)) if k.starts_with("menu.") => {
                if let Some(p) = click_at("studio.app_menu", self) {
                    s.queue.push(Event::PointerMoved(p));
                    s.queue.push(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
                }
            }
            (1, Show::Click(k)) if k.starts_with("menu.") => {
                if let Some(p) = click_at("studio.app_menu", self) {
                    s.queue.push(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
                }
            }
            (2, Show::Click(k)) if k.starts_with("menu.") => {
                assert!(egui::Popup::is_id_open(ctx, egui::Id::new("studio_app_menu_popup")), "RForge app menu did not open from the brand button");
                assert!(self.ui_rects.contains_key(k), "app menu entry must be laid out");
            }
            (3, Show::Click(k)) if k.starts_with("menu.") => {
                let p = click_at(k, self).expect("app menu entry must be visible");
                s.press_pos = Some(p);
                s.queue.push(Event::PointerMoved(p));
                s.queue.push(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
            }
            (4, Show::Click(k)) if k.starts_with("menu.") => {
                let p = s.press_pos.take().expect("app menu press origin");
                s.queue.push(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
                s.queue.push(Event::PointerMoved(Pos2::new(p.x + 2.0, p.y)));
            }
            (0, Show::Click(k)) => {
                if let Some(p) = click_at(k, self) {
                    s.queue.push(Event::PointerMoved(p));
                    s.queue.push(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
                }
            }
            (1, Show::Click(k)) => {
                if let Some(p) = click_at(k, self) {
                    s.queue.push(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
                    // Off the item, so nothing shows as hovered.
                    s.queue.push(Event::PointerMoved(Pos2::new(p.x + 2.0, p.y)));
                }
            }
            (20, Show::Ruppy(_)) if !s.asked => {
                s.asked = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            (t, Show::Floating(preview)) if !s.asked
                && t == (match *preview {
                    FloatingPreview::Entrance => 5,  // four frames after t=1 setup
                    FloatingPreview::Collapse => 14, // two frames after t=12 toggle (~48%)
                    FloatingPreview::Settled => 13,
                }) =>
            {
                s.asked = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            (30, Show::Start(_)) if !s.asked => {
                s.asked = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            (t, Show::SectionPicker) if !s.asked && t >= 8 && ctx.data(|d| {
                d.get_temp::<std::time::Instant>(egui::Id::new("studio_ribbon_sections_entered_at"))
                    .is_some_and(|at| at.elapsed().as_secs_f32() >= 0.36)
            }) => {
                s.asked = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            (t, Show::SectionSelect(_)) if !s.asked && t >= 8 && ctx.data(|d| {
                d.get_temp::<std::time::Instant>(egui::Id::new("ribbon_tab_swap_at"))
                    .is_some_and(|at| at.elapsed().as_secs_f32() >= 0.24)
            }) => {
                s.asked = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            (8, show) if !s.asked && !matches!(show, Show::SectionPicker | Show::SectionSelect(_) | Show::OutputRun | Show::Ruppy(_) | Show::Floating(_) | Show::Start(_) | Show::Script(_, _)) => {
                s.asked = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            (30, Show::OutputRun) if !s.asked => {
                s.asked = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            _ => {}
        }
        let shot = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = shot.filter(|_| s.asked) {
            if let Show::Script(preview, portrait) = show {
                self.validate_script_shot(ctx, *preview, *portrait);
            }
            let _ = crate::app::save_png(&image, &s.dir.join(format!("{name}.png")));
            let ppp = ctx.pixels_per_point();
            let rect_json = |r: egui::Rect| serde_json::json!([r.min.x * ppp, r.min.y * ppp, r.max.x * ppp, r.max.y * ppp]);
            let mut info = serde_json::Map::new();
            if let Show::Click(k) = show {
                if let Some(r) = self.ui_rects.get(*k) {
                    info.insert("anchor".into(), rect_json(*r));
                }
            }
            for k in [
                "test.type", "test.play", "test.stop", "account", "account.popover",
                "studio.header", "studio.app_menu", "studio.app_menu.popup", "studio.document", "studio.document.tab",
                "top.notifications", "ribbon.sections", "studio.sections.popup",
                "start.bell", "start.dock", "start.activity", "start.coming_soon",
                "explorer.search", "props.panel", "output.panel", "brick.popup", "color.dialog",
                "props.slider", "props.spin", "ruppy.window",
                "script.header", "script.tab", "script.toolbar", "script.run", "script.run.menu",
                "script.stop", "script.find", "script.more", "script.maximize", "script.code",
                "script.minimap", "script.console", "script.status", "script.settings", "script.language",
                "script.run.popup", "script.run.menu.script", "script.run.menu.selection", "script.run.menu.play",
                "script.more.menu", "script.more.replace", "script.find", "script.find.card", "script.find.query", "script.find.replace",
                "script.console.diagnostic", "script.add",
            ] {
                if let Some(r) = self.ui_rects.get(k) {
                    info.insert(k.into(), rect_json(*r));
                }
            }
            if matches!(show, Show::SectionPicker) {
                for tab in RibbonTab::ALL {
                    let key = tab_rect_key(tab);
                    if let Some(r) = self.ui_rects.get(key) {
                        info.insert(key.into(), rect_json(*r));
                    }
                }
            }
            let interaction_keys: &[&str] = match show {
                Show::Ruppy(RuppyPreview::Approval) => &["ruppy.approval.card", "ruppy.approval.summary", "ruppy.approval.actions"],
                Show::Ruppy(RuppyPreview::Question) => &["ruppy.question.card", "ruppy.question.prompt", "ruppy.question.option"],
                _ => &[],
            };
            for k in interaction_keys {
                if let Some(r) = self.ui_rects.get(*k) {
                    info.insert((*k).into(), rect_json(*r));
                }
            }
            info.insert("window".into(), serde_json::json!([image.size[0], image.size[1]]));
            if matches!(show, Show::PluginsTab | Show::PluginTip) {
                for (k, r) in &self.plugin_bar.rects {
                    info.insert(format!("plugin.{k}"), rect_json(*r));
                }
            }
            if matches!(show, Show::Click("menu.Plugins")) {
                for (k, r) in &self.plugin_bar.menu_rects {
                    info.insert(format!("plugins-menu.{k}"), rect_json(*r));
                }
            }
            for (k, r) in &self.plugin_bar.popup_rects {
                info.insert(format!("plugin-popup.{k}"), rect_json(*r));
            }
            s.rects.insert(name, serde_json::Value::Object(info));
            // Close whatever opened, next picture. The app menu contains a
            // nested menu, so close both levels deterministically.
            if matches!(show, Show::SectionPicker | Show::Script(_, _))
                || matches!(show, Show::Click(k) if k.starts_with("menu."))
            {
                egui::Popup::close_all(ctx);
            }
            s.queue.push(Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
            s.queue.push(Event::Key { key: egui::Key::Escape, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE });
            if matches!(show,Show::LiveDraft) {
                let reference=self.game.doc.dom.descendants().find(|i|i.class.as_str()=="ModuleScript" && i.name=="rustudio_script_probe" && self.game.doc.dom.get_by_ref(i.parent()).is_some_and(|p|p.name=="rustudio_tc_test")).map(|i|i.referent());
                if let Some(reference)=reference {self.discard_live_draft(reference);self.game.doc.mark_saved_at(self.game.doc.revision);}
            }
            s.i += 1;
            s.t = 0;
            s.asked = false;
            s.press_pos = None;
        } else {
            s.t += 1;
        }
        self.harness.ui_shots = Some(s);
    }
}
