//! Focused offline integration check (`RUSTUDIO_RUPPY_REGRESSION=1`) for the
//! native Ruppy executor against a real Editor/Document/Play session.

use std::time::{Duration, Instant};

use rbx_dom_weak::types::{Ref, Variant};
use rbx_dom_weak::ustr;
use serde_json::{json, Value as J};

use crate::app::Editor;
use crate::ruppy_tools::executor::{Execution, PlayTask, UndoToken};
use crate::ruppy_tools::protocol::ToolCall;
use crate::ruppy_tools::sandbox::Running;

const SCRIPT_PATH: &str = "game.ServerScriptService.RuppySelfTest";
const PART_PATH: &str = "game.Workspace.RuppyCasPart";
const ORIGINAL_SHA_SOURCE: &str = "local version = \"v1\"\nprint(\"ruppy-selftest-play\", version)\n";

#[derive(Default)]
pub(super) struct RuppyRegression {
    frame: u64,
    began: Option<Instant>,
    steps: Vec<J>,
    sandbox: Option<Running>,
    sandbox_revision: u64,
    play: Option<PlayTask>,
}

fn call(name: &str, arguments: J) -> ToolCall {
    ToolCall { id: format!("selftest-{name}"), name: name.into(), arguments }
}

fn synchronous(ed: &mut Editor, tool: ToolCall) -> (J, Option<UndoToken>) {
    match ed.ruppy_start_tool(&tool) {
        (Execution::Done(value), undo) => (value, undo),
        (Execution::Sandbox(_), _) => (json!({"ok":false,"error":"unexpected asynchronous sandbox"}), None),
        (Execution::Play(_), _) => {
            ed.stop_play();
            (json!({"ok":false,"error":"unexpected Play task"}), None)
        }
    }
}

fn child_named(ed: &Editor, parent: Ref, name: &str) -> Option<Ref> {
    ed.game.doc.dom.get_by_ref(parent).and_then(|p| {
        p.children().iter().copied().find(|r| {
            ed.game.doc.dom.get_by_ref(*r).is_some_and(|child| child.name == name)
        })
    })
}

fn script_sha(ed: &mut Editor) -> String {
    synchronous(ed, call("read_script", json!({"path":SCRIPT_PATH}))).0["sha256"]
        .as_str().unwrap_or("").to_string()
}

impl RuppyRegression {
    fn record(&mut self, name: &str, passed: bool, detail: J) {
        self.steps.push(json!({"step":name,"passed":passed,"detail":detail}));
    }

    fn transaction_checks(&mut self, ed: &mut Editor) {
        let (created, create_undo) = synchronous(ed, call("write_script", json!({
            "parent":"game.ServerScriptService", "class":"Script", "name":"RuppySelfTest",
            "source":ORIGINAL_SHA_SOURCE
        })));
        self.record("write_script_create", created["ok"] == true && create_undo.is_some(), created);
        let original_sha = script_sha(ed);
        let expected_original = crate::ruppy_tools::executor::sha256(ORIGINAL_SHA_SOURCE);
        self.record("read_script_sha256", original_sha == expected_original, json!({"sha256":original_sha}));

        let stale_revision = ed.game.doc.revision;
        let (conflict, conflict_undo) = synchronous(ed, call("patch_script", json!({
            "path":SCRIPT_PATH, "expected_sha256":"00",
            "patches":[{"find":"\"v1\"","replace":"\"v2\""}]
        })));
        let conflict_safe = conflict["ok"] == false && conflict_undo.is_none()
            && ed.game.doc.revision == stale_revision && script_sha(ed) == original_sha;
        self.record("patch_hash_conflict_is_atomic", conflict_safe, conflict);

        let (patched, patch_undo) = synchronous(ed, call("patch_script", json!({
            "path":SCRIPT_PATH, "expected_sha256":original_sha,
            "patches":[{"find":"\"v1\"","replace":"\"v2\"","expected_occurrences":1}]
        })));
        let patched_sha = patched["sha256"].as_str().unwrap_or("").to_string();
        self.record("patch_script_checked", patched["ok"] == true && patch_undo.is_some() && !patched_sha.is_empty(), patched);

        let undone = ed.ruppy_undo_tool(patch_undo.as_ref());
        let undo_ok = undone["ok"] == true && script_sha(ed) == original_sha;
        self.record("undo_matching_ruppy_patch", undo_ok, undone);

        // Re-apply so the bounded Run below exercises the patched source too.
        let (reapplied, _) = synchronous(ed, call("patch_script", json!({
            "path":SCRIPT_PATH, "expected_sha256":original_sha,
            "patches":[{"find":"\"v1\"","replace":"\"v2\""}]
        })));
        self.record("patch_after_undo", reapplied["ok"] == true, reapplied);

        let (scene, _) = synchronous(ed, call("apply_scene", json!({
            "parent":"game.Workspace", "mode":"create",
            "instances":[{"className":"Part","name":"RuppyCasPart","properties":{"Anchored":false,"Transparency":0.0}}]
        })));
        self.record("apply_scene_transaction", scene["ok"] == true, scene);
        let ws = ed.game.doc.default_parent();
        let Some(part) = child_named(ed, ws, "RuppyCasPart") else {
            self.record("property_revision_cas", false, json!({"error":"created part missing"}));
            return;
        };

        let stale = ed.game.doc.revision;
        ed.game.doc.set_props("Human before Ruppy", vec![(part, ustr("Anchored"), Variant::Bool(true))], None);
        let current = ed.game.doc.revision;
        let (stale_edit, _) = synchronous(ed, call("set_properties", json!({
            "path":PART_PATH, "expected_revision":stale, "properties":{"Transparency":0.25}
        })));
        let untouched = ed.game.doc.prop(part, "Transparency") == Some(Variant::Float32(0.0));
        self.record("stale_property_edit_aborts", current > stale && stale_edit["ok"] == false && untouched && ed.game.doc.revision == current, stale_edit);

        let (cas_edit, cas_undo) = synchronous(ed, call("set_properties", json!({
            "path":PART_PATH, "expected_revision":current, "properties":{"Transparency":0.25}
        })));
        self.record("current_revision_property_edit", cas_edit["ok"] == true && cas_undo.is_some(), cas_edit);

        ed.game.doc.set_props("Human after Ruppy", vec![(part, ustr("Anchored"), Variant::Bool(false))], None);
        let human_top = ed.game.doc.can_undo().map(str::to_string);
        let refused = ed.ruppy_undo_tool(cas_undo.as_ref());
        let safe = refused["ok"] == false && ed.game.doc.can_undo().map(str::to_string) == human_top
            && human_top.as_deref() == Some("Human after Ruppy");
        self.record("undo_never_consumes_human_edit", safe, refused);
    }

    fn start_sandbox(&mut self, ed: &mut Editor) {
        self.sandbox_revision = ed.game.doc.revision;
        let tool = call("run_luau", json!({"code":r#"
            assert(game.Workspace:FindFirstChild("RuppySandboxOnly") == nil)
            local folder = Instance.new("Folder", game.Workspace)
            folder.Name = "RuppySandboxOnly"
            return 42, game.Workspace:FindFirstChild("RuppySandboxOnly") ~= nil
        "#}));
        match ed.ruppy_start_tool(&tool) {
            (Execution::Sandbox(running), _) => self.sandbox = Some(running),
            (Execution::Done(value), _) => self.record("sandbox_disposable_copy", false, value),
            (Execution::Play(_), _) => self.record("sandbox_disposable_copy", false, json!({"error":"unexpected Play"})),
        }
    }

    fn start_play(&mut self, ed: &mut Editor) {
        let document_id = ed.game.edit_document_id();
        ed.ruppy.agent.begin(1, document_id);
        ed.ruppy.agent.last_undo = ed.game.doc.can_undo().map(|label| UndoToken {
            document_id, revision: ed.game.doc.revision, label: label.to_string(), live_broadcast: false,
        });
        let tool = call("test_with_play", json!({"mode":"run","observe_seconds":0.5}));
        match ed.ruppy_start_tool(&tool) {
            (Execution::Play(task), _) => self.play = Some(task),
            (Execution::Done(value), _) => self.record("bounded_play_cleanup", false, value),
            (Execution::Sandbox(_), _) => self.record("bounded_play_cleanup", false, json!({"error":"unexpected sandbox"})),
        }
    }

    fn report(&self, timed_out: bool) -> J {
        let passed = !timed_out && self.steps.len() == 12 && self.steps.iter().all(|s| s["passed"] == true);
        json!({
            "test":"ruppy_agent", "passed":passed, "timed_out":timed_out,
            "elapsed_ms":self.began.map(|t| t.elapsed().as_millis()).unwrap_or(0),
            "steps":self.steps.clone()
        })
    }

    pub(super) fn tick(&mut self, ed: &mut Editor, ctx: &egui::Context) -> Option<J> {
        self.frame += 1;
        let began = *self.began.get_or_insert_with(Instant::now);
        ctx.request_repaint_after(Duration::from_millis(10));
        if began.elapsed() > Duration::from_secs(45) {
            if self.play.is_some() { ed.stop_play(); }
            self.play = None;
            self.sandbox = None;
            return Some(self.report(true));
        }
        if self.frame < 3 { return None; }
        if self.frame == 3 {
            ed.ruppy.begin_ui_preview("SelfTest Offline");
            ed.ruppy.open = false;
            self.transaction_checks(ed);
            self.start_sandbox(ed);
            if self.sandbox.is_none() { return Some(self.report(false)); }
            return None;
        }
        if let Some(running) = &self.sandbox {
            if let Some(out) = running.try_result() {
                let ws = ed.game.doc.default_parent();
                let live_absent = child_named(ed, ws, "RuppySandboxOnly").is_none();
                let passed = out["ok"] == true && out["returned"] == json!([42, true])
                    && out["live_document_modified"] == false && live_absent
                    && ed.game.doc.revision == self.sandbox_revision;
                self.record("sandbox_disposable_copy", passed, out);
                self.sandbox = None;
                self.start_play(ed);
                if self.play.is_none() { return Some(self.report(false)); }
            }
            return None;
        }
        if let Some(task) = &mut self.play {
            if let Some(mut out) = ed.ruppy_poll_play(task) {
                let saw_marker = out["output"]["lines"].as_array().is_some_and(|lines| {
                    lines.iter().any(|line| line["text"].as_str().is_some_and(|text| text.contains("ruppy-selftest-play") && text.contains("v2")))
                });
                let document_id = ed.game.edit_document_id();
                let turn_survived = ed.ruppy.agent.turn.is_some() && !ed.ruppy.agent.turn_document_changed(document_id);
                let undo_survived = ed.ruppy.agent.last_undo.as_ref().is_some_and(|u| u.document_id == document_id);
                ed.ruppy.agent.turn = None;
                ed.ruppy.agent.reset_chat();
                out["agent_turn_survived_play"] = json!(turn_survived);
                out["undo_token_survived_play"] = json!(undo_survived);
                let passed = out["ok"] == true && out["stopped"] == true && out["errors_logged"] == 0
                    && saw_marker && turn_survived && undo_survived && ed.game.play.is_none() && !ed.game.is_starting_play();
                self.record("bounded_play_cleanup", passed, out);
                self.play = None;
                return Some(self.report(false));
            }
            return None;
        }
        Some(self.report(false))
    }
}
