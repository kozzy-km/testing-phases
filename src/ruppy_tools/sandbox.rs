//! Ruppy's synchronous, disposable Luau runner.
//!
//! This is deliberately not MCP's Command-Bar evaluator: the live Document is
//! never lent to this VM. A bounded copy runs on a worker thread at game-script
//! identity, with engine-enforced open-world/API restrictions, a separate heap
//! ceiling, a Rust-side Instance creation budget, and a Luau interrupt for both
//! cancellation and runaway loops. Game loops belong in `test_with_play`.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use mlua::{MultiValue, Table, Value, Variadic, VmState};
use rustudio_core::doc::Document;
use rustudio_engine::runtime::{security, RunMode, World};
use serde_json::{json, Map, Value as J};

pub const MAX_SOURCE_BYTES: usize = 256 * 1024;
pub const MAX_DESKTOP_INSTANCES: usize = 24_000;
pub const MAX_ANDROID_INSTANCES: usize = 10_000;
const MAX_CREATED_INSTANCES: usize = 2_000;
const MAX_OUTPUT_BYTES: usize = 48 * 1024;
const MAX_OUTPUT_LINES: usize = 200;
const MAX_INTERRUPT_TICKS: u64 = 80_000;
const MAX_RESULT_DEPTH: usize = 6;
const MAX_RESULT_ITEMS: usize = 100;
const MAX_RESULT_STRING: usize = 4 * 1024;
const MAX_RESULT_NODES: usize = 1_500;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub wall: Duration,
    pub heap_bytes: usize,
    pub max_document_instances: usize,
}

impl Limits {
    pub fn for_device(low_memory: bool) -> Self {
        let android = cfg!(target_os = "android");
        Self {
            wall: Duration::from_millis(if android || low_memory { 900 } else { 1_800 }),
            heap_bytes: if android || low_memory { 32 * 1024 * 1024 } else { 64 * 1024 * 1024 },
            max_document_instances: if android { MAX_ANDROID_INSTANCES } else { MAX_DESKTOP_INSTANCES },
        }
    }
}

/// Identity of a chunk from the copied place. `instance_path` stores child
/// indices from the DataModel root (not names, which siblings may share), so
/// `script` resolves to the exact copied Instance even though Play cloning
/// assigns fresh refs. `chunk_name` is the user-facing DataModel path used in
/// syntax errors and tracebacks.
#[derive(Clone, Debug, Default)]
pub struct ChunkContext {
    pub instance_path: Vec<usize>,
    pub chunk_name: String,
}

pub struct Running {
    pub cancel: Arc<AtomicBool>,
    pub finished: Arc<AtomicBool>,
    pub started: Instant,
    pub cancel_at: Instant,
    pub deadline: Instant,
    rx: mpsc::Receiver<J>,
}

impl Running {
    pub fn try_result(&self) -> Option<J> {
        self.rx.try_recv().ok()
    }
}

#[derive(Default)]
struct OutputCap {
    bytes: usize,
    lines: Vec<J>,
    truncated: bool,
}

impl OutputCap {
    fn push(&mut self, level: &str, text: String) {
        if self.truncated {
            return;
        }
        if self.lines.len() >= MAX_OUTPUT_LINES || self.bytes.saturating_add(text.len()) > MAX_OUTPUT_BYTES {
            self.truncated = true;
            self.lines.push(json!({"level": "warn", "text": "… sandbox output limit reached"}));
            return;
        }
        self.bytes += text.len();
        self.lines.push(json!({"level": level, "text": text}));
    }
}

static ACTIVE_WORKERS: AtomicUsize = AtomicUsize::new(0);

/// Validates cheap UI-side limits, clones the place and starts its isolated VM.
pub fn start(doc: &Document, code: &str, limits: Limits) -> Result<Running, String> {
    start_with_context(doc, code, limits, None)
}

/// [`start`] with an optional copied `script` Instance and diagnostic name.
/// Shared by Ruppy's `run_luau` tool and the Script Editor's Run commands.
pub fn start_with_context(
    doc: &Document,
    code: &str,
    limits: Limits,
    context: Option<ChunkContext>,
) -> Result<Running, String> {
    if code.trim().is_empty() {
        return Err("code must not be empty".into());
    }
    if code.len() > MAX_SOURCE_BYTES {
        return Err(format!("code is {} bytes; the sandbox limit is {MAX_SOURCE_BYTES}", code.len()));
    }
    let instances = doc.dom.descendants().count();
    if instances > limits.max_document_instances {
        return Err(format!(
            "This place has {instances} instances; the offline sandbox accepts at most {}. Use test_with_play, or test a smaller subtree.",
            limits.max_document_instances
        ));
    }
    let syntax_name = context
        .as_ref()
        .map(|c| c.chunk_name.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("isolated_luau");
    if let Some((line, message)) = rustudio_engine::runtime::check_syntax(code, syntax_name) {
        return Err(format!("{syntax_name}:{line}: {message}"));
    }
    ACTIVE_WORKERS.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
        .map_err(|_| "The previous sandbox VM is still stopping; try again in a moment".to_string())?;
    struct ActiveGuard;
    impl Drop for ActiveGuard {
        fn drop(&mut self) {
            ACTIVE_WORKERS.store(0, Ordering::Release);
        }
    }
    let mut copy = doc.clone_for_play("Isolated Luau".into());
    // An offline check must never inherit a local file target or Roblox
    // universe/place identity, even at GAME thread identity.
    copy.path = None;
    copy.cloud = None;
    let code = code.to_string();
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let finished = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    let worker_finished = finished.clone();
    if let Err(e) = std::thread::Builder::new()
        .name("isolated-luau".into())
        .stack_size(4 * 1024 * 1024)
        .spawn(move || {
            let active = ActiveGuard;
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                execute(copy, &code, limits, worker_cancel, context)
            }))
            .unwrap_or_else(|_| json!({"ok": false, "error": "The isolated Luau VM crashed; the open place was not touched."}));
            // Release the single-VM slot before publishing the result: an
            // immediate Run after completion must never race the guard's drop.
            drop(active);
            let _ = tx.send(result);
            worker_finished.store(true, Ordering::Release);
        })
    {
        ACTIVE_WORKERS.store(0, Ordering::Release);
        return Err(format!("Could not start the isolated Luau worker: {e}"));
    }
    let started = Instant::now();
    Ok(Running {
        cancel,
        finished,
        started,
        cancel_at: started + limits.wall,
        // VM setup and teardown have their own bounded grace period. A worker
        // that still has not answered is never borrowed from or reused.
        deadline: started + limits.wall + Duration::from_secs(2),
        rx,
    })
}

fn denied(lua: &mlua::Lua, what: &'static str) -> mlua::Result<mlua::Function> {
    lua.create_function(move |_, ()| -> mlua::Result<()> {
        Err(mlua::Error::RuntimeError(format!(
            "{what} is unavailable in the synchronous sandbox; use Play for scheduled game behaviour"
        )))
    })
}

fn resolve_instance_path(doc: &Document, path: &[usize]) -> Option<rbx_dom_weak::types::Ref> {
    let mut at = doc.dom.root_ref();
    for &child_index in path {
        at = *doc.dom.get_by_ref(at)?.children().get(child_index)?;
    }
    Some(at)
}

fn execute(
    doc: Document,
    code: &str,
    limits: Limits,
    cancel: Arc<AtomicBool>,
    context: Option<ChunkContext>,
) -> J {
    let script_ref = context
        .as_ref()
        .and_then(|c| resolve_instance_path(&doc, &c.instance_path));
    let chunk_name = context
        .as_ref()
        .map(|c| c.chunk_name.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("isolated_luau")
        .to_string();
    let rt = match crate::studio_hooks::new_runtime() {
        Ok(rt) => rt,
        Err(e) => return json!({"ok": false, "error": format!("Could not create isolated Luau VM: {e}")}),
    };
    // Native/JIT compilation is unnecessary for a short check and would add a
    // second execution path and unbounded compiler work to the sandbox.
    rt.lua.enable_jit(false);
    rt.enter(World::new(doc, RunMode::Run));
    let setup = rt.install_side().and_then(|_| rt.bind_globals());
    if let Err(e) = setup {
        let _ = rt.leave();
        return json!({"ok": false, "error": rustudio_engine::runtime::describe_error(&e)});
    }
    let lua = &rt.lua;
    let g = lua.globals();
    let output = Arc::new(Mutex::new(OutputCap::default()));
    // Studio's Output table expansion (rustudio_engine::TABLE_FMT, loaded as
    // `__rs_fmt` by bind_globals): formatting through tostring here would show
    // "table: 0x…" for every table while Play expands it.
    let fmt = match lua.globals().get::<mlua::Function>("__rs_fmt") {
        Ok(f) => f,
        Err(e) => {
            let _ = rt.leave();
            return json!({ "ok": false, "error": format!("Could not load the Output formatter: {e}") });
        }
    };
    for (name, level) in [("print", "print"), ("warn", "warn")] {
        let sink = output.clone();
        let fmt = fmt.clone();
        match lua.create_function(move |_lua, args: Variadic<Value>| {
            let mut parts = Vec::with_capacity(args.len());
            for value in args {
                let text = fmt.call::<String>(value)?;
                parts.push(truncate_utf8(text, MAX_RESULT_STRING));
            }
            sink.lock().unwrap_or_else(|e| e.into_inner()).push(level, parts.join(" "));
            Ok(())
        }) {
            Ok(f) => {
                let _ = g.raw_set(name, f);
            }
            Err(e) => {
                let _ = rt.leave();
                return json!({"ok": false, "error": e.to_string()});
            }
        }
    }
    for name in ["wait", "spawn", "delay", "Spawn", "Delay", "settings", "PluginManager", "DebuggerManager", "loadstring"] {
        if let Ok(f) = denied(lua, name) {
            let _ = g.raw_set(name, f);
        }
    }
    if let Ok(task) = lua.create_table() {
        for name in ["wait", "spawn", "defer", "delay", "cancel", "synchronize", "desynchronize"] {
            if let Ok(f) = denied(lua, name) {
                let _ = task.raw_set(name, f);
            }
        }
        let _ = g.raw_set("task", task);
    }
    // Instance ModuleScripts from the copied place remain useful; numeric asset
    // IDs and string-based external module paths are not offline-safe.
    if let Ok(original) = g.get::<mlua::Function>("require") {
        if let Ok(guarded) = lua.create_function(move |_, target: Value| {
            // The original require performs the authoritative ModuleScript
            // check; primitives (asset ids and external string paths) stop here.
            if !matches!(target, Value::UserData(_)) {
                return Err(mlua::Error::RuntimeError(
                    "The synchronous sandbox can only require a ModuleScript Instance from the copied place".into(),
                ));
            }
            original.call::<MultiValue>(target)
        }) {
            let _ = g.raw_set("require", guarded);
        }
    }

    security::SandboxPolicy::install(lua, MAX_CREATED_INSTANCES);
    if let Err(e) = rustudio_engine::runtime::install_sandbox_guards(lua) {
        let _ = rt.leave();
        return json!({"ok": false, "error": format!("Could not install sandbox method guards: {e}")});
    }
    // new_env reads the synchronized game table, not lua.globals() directly:
    // publish every denied/replaced global before executing the chunk. Unlike
    // harness_env, new_env also hides rustudio's __rs_* / web_get internals.
    if let Err(e) = rustudio_engine::globals_parity::sync(lua) {
        let _ = rt.leave();
        return json!({"ok": false, "error": format!("Could not seal sandbox globals: {e}")});
    }

    let base_memory = lua.used_memory();
    let heap_limit = base_memory.saturating_add(limits.heap_bytes);
    if let Err(e) = lua.set_memory_limit(heap_limit) {
        let _ = rt.leave();
        return json!({"ok": false, "error": format!("Luau heap limits are unavailable: {e}")});
    }
    let ticks = Rc::new(Cell::new(0u64));
    let peak = Rc::new(Cell::new(base_memory));
    let interrupt_ticks = ticks.clone();
    let interrupt_peak = peak.clone();
    let began = Instant::now();
    lua.set_interrupt(move |lua| {
        let n = interrupt_ticks.get().saturating_add(1);
        interrupt_ticks.set(n);
        if cancel.load(Ordering::Relaxed) {
            return Err(mlua::Error::RuntimeError("RUPPY_SANDBOX_CANCELLED".into()));
        }
        if began.elapsed() > limits.wall {
            return Err(mlua::Error::RuntimeError("RUPPY_SANDBOX_TIMEOUT".into()));
        }
        if n > MAX_INTERRUPT_TICKS {
            return Err(mlua::Error::RuntimeError("RUPPY_SANDBOX_INSTRUCTION_LIMIT".into()));
        }
        if n % 64 == 0 {
            interrupt_peak.set(interrupt_peak.get().max(lua.used_memory()));
        }
        Ok(VmState::Continue)
    });

    let env = security::with_main_identity(lua, security::GAME, || -> Result<(MultiValue, Table), String> {
        let script = script_ref.map(|r| rt.inst(r));
        let env = rustudio_engine::globals_parity::new_env(lua, script)
            .map_err(|e| rustudio_engine::runtime::describe_error(&e))?;
        let chunk = lua
            .load(code)
            .set_name(&format!("={chunk_name}"))
            .set_environment(env.clone());
        let f = chunk.into_function().map_err(|e| rustudio_engine::runtime::describe_error(&e))?;
        let values = security::with_main_identity(lua, security::GAME, || f.call::<MultiValue>(()))
            .map_err(|e| rustudio_engine::runtime::describe_error(&e))?;
        Ok((values, env))
    });
    peak.set(peak.get().max(lua.used_memory()));
    let elapsed_ms = began.elapsed().as_secs_f64() * 1000.0;
    let (values, _env) = match env {
        Ok(v) => v,
        Err(error) => {
            let (reason, stopped) = if error.contains("RUPPY_SANDBOX_CANCELLED") {
                ("Cancelled by the user.", true)
            } else if error.contains("RUPPY_SANDBOX_TIMEOUT") {
                ("Luau exceeded its wall-time budget.", true)
            } else if error.contains("RUPPY_SANDBOX_INSTRUCTION_LIMIT") {
                ("Luau exceeded its instruction budget.", true)
            } else if error.to_lowercase().contains("memory") {
                ("Luau exceeded its isolated heap budget.", true)
            } else {
                (error.as_str(), false)
            };
            let world = rt.leave();
            let out = collect_output(world, &output);
            return json!({
                "ok": false,
                "error": reason,
                "budget_stopped": stopped,
                "output": out,
                "elapsed_ms": (elapsed_ms * 10.0).round() / 10.0,
                "heap_bytes": peak.get().saturating_sub(base_memory),
                "live_document_modified": false,
            });
        }
    };
    // Instance return values still need the copied World for GetFullName; the
    // VM is left and dropped only after all return data has been serialised.
    let mut budget = ResultBudget::default();
    let returned: Vec<J> = values.iter().map(|v| value_json(lua, v, 0, &mut Vec::new(), &mut budget)).collect();
    peak.set(peak.get().max(lua.used_memory()));
    let encoded = serde_json::to_vec(&returned).unwrap_or_default();
    let result_truncated = budget.truncated;
    let world = rt.leave();
    let out = collect_output(world, &output);
    json!({
        "ok": true,
        "returned": returned,
        "output": out,
        "elapsed_ms": (elapsed_ms * 10.0).round() / 10.0,
        "heap_bytes": peak.get().saturating_sub(base_memory),
        "live_document_modified": false,
        "result_truncated": result_truncated,
        "note": if result_truncated || encoded.len() > 32 * 1024 { "Return data hit a depth/item/node limit; print smaller summaries for large tables." } else { "Synchronous run on a disposable copy; use Play for scheduled game behaviour." }
    })
}

fn collect_output(world: World, output: &Arc<Mutex<OutputCap>>) -> Vec<J> {
    let mut cap = output.lock().unwrap_or_else(|e| e.into_inner());
    for (level, text) in world.output {
        let name = match level {
            rustudio_core::log::Level::Error => "error",
            rustudio_core::log::Level::Warn => "warn",
            _ => "info",
        };
        cap.push(name, truncate_utf8(text, MAX_RESULT_STRING));
    }
    std::mem::take(&mut cap.lines)
}

#[derive(Default)]
struct ResultBudget {
    nodes: usize,
    truncated: bool,
}

fn truncate_utf8(mut text: String, max: usize) -> String {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    text.push('…');
    text
}

fn value_json(lua: &mlua::Lua, value: &Value, depth: usize, seen: &mut Vec<*const std::ffi::c_void>, budget: &mut ResultBudget) -> J {
    if budget.nodes >= MAX_RESULT_NODES {
        budget.truncated = true;
        return J::String("<result node limit>".into());
    }
    budget.nodes += 1;
    match value {
        Value::Nil => J::Null,
        Value::Boolean(v) => json!(v),
        Value::Integer(v) => json!(v),
        Value::Number(v) if v.is_finite() => json!(v),
        Value::Number(v) => json!(v.to_string()),
        Value::String(s) => json!(truncate_utf8(s.to_string_lossy(), MAX_RESULT_STRING)),
        Value::Table(table) => {
            let ptr = table.to_pointer();
            if depth >= MAX_RESULT_DEPTH || seen.contains(&ptr) {
                return J::String(if depth >= MAX_RESULT_DEPTH { "<nested table>" } else { "<cycle>" }.into());
            }
            seen.push(ptr);
            let len = table.raw_len();
            let mut entries = Vec::new();
            let mut sequence = true;
            let mut total = 0usize;
            for pair in table.clone().pairs::<Value, Value>() {
                let Ok((k, v)) = pair else { continue };
                total += 1;
                if !matches!(k, Value::Integer(i) if i >= 1 && i as usize <= len) {
                    sequence = false;
                }
                if entries.len() < MAX_RESULT_ITEMS {
                    entries.push((k, v));
                } else {
                    budget.truncated = true;
                    break;
                }
            }
            let out = if sequence && total == len && entries.len() == total {
                J::Array(entries.iter().map(|(_, v)| value_json(lua, v, depth + 1, seen, budget)).collect())
            } else {
                let mut map = Map::new();
                for (k, v) in &entries {
                    let key = match k {
                        Value::String(s) => truncate_utf8(s.to_string_lossy(), 128),
                        _ => display(lua, k),
                    };
                    map.insert(key, value_json(lua, v, depth + 1, seen, budget));
                }
                if total > entries.len() {
                    map.insert("<truncated_after>".into(), json!(entries.len()));
                }
                J::Object(map)
            };
            seen.pop();
            out
        }
        Value::UserData(_) => {
            let kind = lua.globals().get::<mlua::Function>("typeof").and_then(|f| f.call::<String>(value.clone())).unwrap_or_else(|_| "userdata".into());
            if kind == "Instance" {
                let full = lua.load("local v = ... return v:GetFullName()").into_function().and_then(|f| f.call::<String>(value.clone())).ok();
                json!(full.unwrap_or_else(|| display(lua, value)))
            } else {
                json!(format!("{kind}({})", display(lua, value)))
            }
        }
        _ => json!(display(lua, value)),
    }
}

fn display(lua: &mlua::Lua, value: &Value) -> String {
    match value {
        Value::String(s) => truncate_utf8(s.to_string_lossy(), MAX_RESULT_STRING),
        _ => lua.globals().get::<mlua::Function>("tostring")
            .and_then(|f| f.call::<String>(value.clone()))
            .map(|s| truncate_utf8(s, MAX_RESULT_STRING))
            .unwrap_or_else(|_| format!("{value:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn test_guard() -> std::sync::MutexGuard<'static, ()> {
        TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn run(doc: &Document, code: &str) -> J {
        let _guard = test_guard();
        let running = start(doc, code, Limits { wall: Duration::from_millis(250), heap_bytes: 8 * 1024 * 1024, max_document_instances: 1_000 }).unwrap();
        loop {
            if let Some(v) = running.try_result() {
                return v;
            }
            assert!(running.started.elapsed() < Duration::from_secs(8), "sandbox worker did not answer");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn print_expands_tables_in_the_console() {
        let doc = Document::new_place();
        let out = run(
            &doc,
            r#"
            print({1, 2, 3})
            print({ Name = "Wolf", Equip = true })
            warn({ ok = true })
        "#,
        );
        assert_eq!(out["ok"], true, "{out}");
        let lines = out["output"].as_array().expect("output lines");
        let has = |level: &str, text: &str| {
            lines.iter().any(|l| l["level"] == level && l["text"] == text)
        };
        assert!(has("print", "{1, 2, 3}"), "{lines:?}");
        assert!(has("print", r#"{Equip = true, Name = "Wolf"}"#), "{lines:?}");
        assert!(has("warn", "{ok = true}"), "{lines:?}");
    }

    #[test]
    fn sandbox_returns_values_and_never_mutates_the_live_place() {
        let doc = Document::new_place();
        let before = doc.revision;
        let before_count = doc.dom.descendants().count();
        let out = run(&doc, r#"
            local p = Instance.new("Part", workspace)
            p.Name = "Disposable"
            print("made", p.Name)
            return { answer = 42, part = p, nested = { true, "ok" } }
        "#);
        assert_eq!(out["ok"], true, "{out}");
        assert_eq!(out["returned"][0]["answer"], 42);
        assert_eq!(out["returned"][0]["part"], "Workspace.Disposable");
        assert_eq!(out["live_document_modified"], false);
        assert_eq!(doc.revision, before);
        assert_eq!(doc.dom.descendants().count(), before_count);
    }

    #[test]
    fn editor_chunk_binds_the_exact_copied_script_and_module_requires() {
        use rbx_dom_weak::InstanceBuilder;

        let _guard = test_guard();
        let mut doc = Document::new_place();
        let root = doc.dom.root_ref();
        let sss = doc.find_child(root, "ServerScriptService").unwrap();
        let sss_index = doc.dom.get_by_ref(root).unwrap().children().iter().position(|&r| r == sss).unwrap();
        let folder = doc.insert(sss, InstanceBuilder::new("Folder").with_name("Duplicate"));
        let folder_index = doc.dom.get_by_ref(sss).unwrap().children().iter().position(|&r| r == folder).unwrap();
        // A same-named earlier sibling proves resolution is by child-index path,
        // not the ambiguous GetFullName string.
        doc.insert(sss, InstanceBuilder::new("Folder").with_name("Duplicate"));
        let script = doc.insert(
            folder,
            InstanceBuilder::new("Script").with_name("Main").with_property(
                "Source",
                "return require(script.Parent.Util).answer, script:GetFullName()",
            ),
        );
        assert_eq!(doc.dom.get_by_ref(folder).unwrap().children()[0], script);
        doc.insert(
            folder,
            InstanceBuilder::new("ModuleScript").with_name("Util").with_property("Source", "return { answer = 42 }"),
        );
        let before = doc.revision;
        let running = start_with_context(
            &doc,
            "print('from', script.Name)\nlocal p = Instance.new('Folder', script.Parent)\nreturn require(script.Parent.Util).answer, script:GetFullName()",
            Limits::for_device(false),
            Some(ChunkContext {
                instance_path: vec![sss_index, folder_index, 0],
                chunk_name: "ServerScriptService.Duplicate.Main".into(),
            }),
        )
        .unwrap();
        let out = loop {
            if let Some(v) = running.try_result() {
                break v;
            }
            assert!(running.started.elapsed() < Duration::from_secs(8), "sandbox worker did not answer");
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(out["ok"], true, "{out}");
        assert_eq!(out["returned"], json!([42, "ServerScriptService.Duplicate.Main"]));
        assert!(out["output"].as_array().unwrap().iter().any(|l| l["text"] == "from Main"), "{out}");
        assert_eq!(doc.revision, before, "the live place must never gain the worker's Folder");
        assert!(doc.dom.get_by_ref(folder).unwrap().children().iter().all(|&r| {
            doc.dom.get_by_ref(r).is_some_and(|i| i.class.as_str() != "Folder")
        }));
    }

    #[test]
    fn infinite_loop_and_instance_storm_hit_hard_budgets() {
        let looped = run(&Document::new_place(), "while true do end");
        assert_eq!(looped["ok"], false);
        assert_eq!(looped["budget_stopped"], true, "{looped}");
        let storm = run(&Document::new_place(), "for i = 1, 100000 do Instance.new('Folder', workspace) end");
        assert_eq!(storm["ok"], false, "{storm}");
        assert!(storm["error"].as_str().unwrap().contains("instance budget"), "{storm}");
    }

    #[test]
    fn open_world_and_command_bar_capabilities_are_refused() {
        let http = run(&Document::new_place(), "return game:GetService('HttpService'):GetAsync('https://example.com')");
        assert_eq!(http["ok"], false);
        assert!(http["error"].as_str().unwrap().contains("offline sandbox"), "{http}");
        let command = run(&Document::new_place(), "return settings()");
        assert_eq!(command["ok"], false);
    }

    #[test]
    fn sandbox_uses_filtered_script_environment_and_denied_task_table() {
        let result = run(&Document::new_place(), r#"
            assert(__rs_new_signal == nil, "host internals leaked")
            assert(__rs_lua_methods == nil and web_get == nil, "host globals leaked")
            assert(not pcall(function() task.wait(0) end), "stale task.wait survived sync")
            assert(not pcall(function() require(123456) end), "numeric require survived sync")
            return "sealed"
        "#);
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(result["returned"], json!(["sealed"]));
    }

    #[test]
    fn cancellation_interrupts_a_running_chunk() {
        let _guard = test_guard();
        let running = start(&Document::new_place(), "while true do end", Limits::for_device(false)).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        running.cancel.store(true, Ordering::Release);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(out) = running.try_result() {
                assert_eq!(out["ok"], false);
                assert_eq!(out["error"], "Cancelled by the user.");
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn synchronous_waits_are_safe_and_pure_http_helpers_still_work() {
        let doc = Document::new_place();
        let immediate = run(&doc, r#"
            local HttpService = game:GetService("HttpService")
            local ws = game:WaitForChild("Workspace")
            local encoded = HttpService:JSONEncode({ ok = true, n = 3 })
            return ws.ClassName, encoded, #HttpService:GenerateGUID(false)
        "#);
        assert_eq!(immediate["ok"], true, "{immediate}");
        assert_eq!(immediate["returned"][0], "Workspace");
        assert!(immediate["returned"][1].as_str().unwrap().contains("\"ok\":true"));
        assert_eq!(immediate["returned"][2], 36);
        let missing = run(&doc, "return workspace:WaitForChild('NotThereYet')");
        assert_eq!(missing["ok"], false);
        assert!(missing["error"].as_str().unwrap().contains("would yield"), "{missing}");
        let waited = run(&doc, "return workspace.ChildAdded:Wait()");
        assert_eq!(waited["ok"], false);
        assert!(waited["error"].as_str().unwrap().contains("Signal:Wait"), "{waited}");
    }

    #[test]
    fn unrestricted_signal_wait_is_stopped_before_yielding() {
        let out = run(&Document::new_place(), "return workspace.Changed:Wait()");
        assert_eq!(out["ok"], false, "{out}");
        assert!(out["error"].as_str().unwrap().contains("synchronous sandbox"), "{out}");
    }

    #[test]
    fn clone_subtrees_share_the_instance_budget() {
        let out = run(&Document::new_place(), r#"
            local root = Instance.new("Folder")
            for i = 1, 1100 do Instance.new("Folder", root) end
            local copy = root:Clone()
            return copy
        "#);
        assert_eq!(out["ok"], false, "{out}");
        assert!(out["error"].as_str().unwrap().contains("instance budget"), "{out}");
    }

    fn assert_document_is_send<T: Send>() {}
    #[test]
    fn document_can_cross_to_the_disposable_worker() {
        assert_document_is_send::<Document>();
    }
}
