//! Native editor operations behind Ruppy's curated tools. No MCP listener or
//! MCP permission setting is consulted: this runs on the same UI-thread editor
//! operations, gated by Ruppy's own approval state.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

use rbx_dom_weak::types::{Ref, Variant};
use rbx_dom_weak::{ustr, InstanceBuilder};
use rbx_reflection::PropertyKind;
use rustudio_core::doc::{is_a, Document};
use crate::studio_ui::RunType;
use serde_json::{json, Value as J};
use sha2::{Digest, Sha256};

use super::protocol::{find as tool_def, Capability, ToolCall};
use super::{context, sandbox};
use crate::app::Editor;
use crate::mcp::server::ToolResult;
use crate::mcp::{tree, Step};

const MAX_SCRIPT_BYTES: usize = 256 * 1024;
const MAX_SCENE_NODES: usize = 300;
const MAX_SCENE_JSON_BYTES: usize = 640 * 1024;

#[derive(Clone, Debug)]
pub struct UndoToken {
    pub document_id: u64,
    pub revision: u64,
    pub label: String,
    pub live_broadcast: bool,
}

pub enum Execution {
    Done(J),
    Sandbox(sandbox::Running),
    Play(PlayTask),
}

#[derive(Debug)]
pub struct PlayTask {
    mode_run: bool,
    observe: Duration,
    keep_running: bool,
    stop_only: bool,
    stage: PlayStage,
    out_from: u64,
    document_id: u64,
    began: Instant,
    observe_began: Option<Instant>,
    deadline: Instant,
    rss_before: u64,
    rss_peak: u64,
    lua_heap_peak: u64,
    pub cancel: bool,
    start_timed_out: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlayStage {
    Starting,
    Observing,
    Stopping,
}

impl PlayTask {
    fn start(ed: &Editor, mode_run: bool, observe: Duration, keep_running: bool) -> Self {
        let rss = rustudio_core::platform::resident_bytes().unwrap_or(0);
        Self {
            mode_run,
            observe,
            keep_running,
            stop_only: false,
            stage: PlayStage::Starting,
            out_from: ed.mcp.output.next,
            document_id: ed.game.edit_document_id(),
            began: Instant::now(),
            observe_began: None,
            deadline: Instant::now() + Duration::from_secs(120),
            rss_before: rss,
            rss_peak: rss,
            lua_heap_peak: 0,
            cancel: false,
            start_timed_out: false,
        }
    }

    fn stop(ed: &Editor) -> Self {
        let rss = rustudio_core::platform::resident_bytes().unwrap_or(0);
        Self {
            mode_run: ed.mcp_mode() == "run",
            observe: Duration::ZERO,
            keep_running: false,
            stop_only: true,
            stage: PlayStage::Stopping,
            out_from: ed.mcp.output.next,
            document_id: ed.game.edit_document_id(),
            began: Instant::now(),
            observe_began: None,
            deadline: Instant::now() + Duration::from_secs(60),
            rss_before: rss,
            rss_peak: rss,
            lua_heap_peak: 0,
            cancel: false,
            start_timed_out: false,
        }
    }
}

fn req<'a>(args: &'a J, key: &str) -> Result<&'a str, String> {
    args.get(key).and_then(J::as_str).ok_or_else(|| format!("{key} must be a string"))
}

fn opt<'a>(args: &'a J, key: &str) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None | Some(J::Null) => Ok(None),
        Some(J::String(s)) => Ok(Some(s)),
        _ => Err(format!("{key} must be a string")),
    }
}

pub fn bounded(text: &str, max: usize) -> String {
    if text.len() <= max { return text.into() }
    let mut end = max;
    while end > 0 && !text.is_char_boundary(end) { end -= 1; }
    format!("{}…", &text[..end])
}

pub fn sha256(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn mcp_value(result: ToolResult) -> J {
    let text = result.summary();
    if result.is_error {
        return json!({"ok":false,"error":text});
    }
    match serde_json::from_str::<J>(&text) {
        Ok(J::Object(mut map)) => {
            map.insert("ok".into(), J::Bool(true));
            J::Object(map)
        }
        Ok(value) => json!({"ok":true,"result":value}),
        Err(_) => json!({"ok":true,"message":text}),
    }
}

fn immediate(step: Step) -> Result<J, String> {
    match step {
        Step::Done(result) => Ok(mcp_value(result)),
        Step::Wait(_, _) => Err("This native operation unexpectedly became asynchronous".into()),
    }
}

fn writable(ed: &Editor) -> Result<(), String> {
    if ed.game.play.is_some() || ed.game.is_starting_play() {
        return Err("Play is starting or running. Stop it before editing the saved place.".into());
    }
    if ed.place_loading() {
        return Err("The place is still loading; try again when it has opened.".into());
    }
    Ok(())
}

fn current_source(ed: &Editor, r: Ref) -> Result<String, String> {
    let doc_source = match ed.game.doc.prop(r, "Source") {
        Some(Variant::String(s)) => s,
        _ => String::new(),
    };
    if let Some(buf) = ed.scripts.bufs.get(&r) {
        if buf.text != doc_source {
            return Err("The open script tab has text not yet synchronised to the DataModel. Try again on the next frame before overwriting it.".into());
        }
    }
    Ok(doc_source)
}

fn check_script_source(source: &str, name: &str) -> Result<(), String> {
    if source.len() > MAX_SCRIPT_BYTES {
        return Err(format!("{} is {} bytes; the per-script limit is {MAX_SCRIPT_BYTES}", name, source.len()));
    }
    if let Some((line, message)) = rustudio_engine::runtime::check_syntax(source, name) {
        return Err(format!("{name}:{line}: {message}"));
    }
    Ok(())
}

fn sync_script_buffer(ed: &mut Editor, r: Ref, source: &str) {
    if let Some(buf) = ed.scripts.bufs.get_mut(&r) {
        buf.text = source.to_string();
        buf.error = None;
    }
}

fn finish_edit(ed: &mut Editor, checkpoint: usize, label: &str) -> UndoToken {
    ed.game.doc.fold_undo_since(checkpoint, label);
    UndoToken { document_id: ed.game.edit_document_id(), revision: ed.game.doc.revision, label: label.to_string(), live_broadcast: ed.live_team_create_ids().is_some() }
}

fn class_schema(args: &J) -> Result<J, String> {
    let class = req(args, "class")?;
    let db = rustudio_core::doc::db();
    let desc = db.classes.get(class).ok_or_else(|| format!("Unknown reflection class {class:?}"))?;
    let mut properties = BTreeMap::new();
    for current in db.superclasses_iter(desc) {
        for (key, prop) in &current.properties {
            let key: &str = key.as_ref();
            if !matches!(prop.kind, PropertyKind::Canonical { .. }) || properties.contains_key(key) {
                continue;
            }
            let default = rustudio_core::doc::class_default(class, prop.name.as_ref())
                .and_then(|v| rustudio_core::project_values::to_json(class, prop.name.as_ref(), &v));
            properties.insert(prop.name.to_string(), json!({
                "type": format!("{:?}", prop.data_type),
                "declared_by": current.name,
                "default": default,
            }));
        }
    }
    let enum_items = match opt(args, "enum_name")? {
        Some(name) => {
            let e = db.enums.get(name).ok_or_else(|| format!("Unknown enum {name:?}"))?;
            let mut items: Vec<_> = e.items.iter().map(|(name, value)| json!({"name":name,"value":value})).collect();
            items.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
            json!({"name":name,"items":items})
        }
        None => J::Null,
    };
    Ok(json!({
        "ok":true,"class":class,"superclass":desc.superclass,
        "creatable":rustudio_core::doc::is_script_creatable(class),
        "service":rustudio_core::doc::is_service(class),
        "properties":properties,"enum":enum_items,
        "value_format":"Rojo JSON: Vector3 [x,y,z], Color3 [r,g,b] in 0..1, CFrame 12 numbers or {position,orientation}, enum item name as string"
    }))
}

fn read_script(ed: &Editor, args: &J) -> Result<J, String> {
    let path = req(args, "path")?;
    let r = tree::resolve(&ed.game.doc, path)?;
    let class = ed.game.doc.class_of(r).ok_or("Instance is gone")?;
    if !is_a(class.as_str(), "LuaSourceContainer") {
        return Err(format!("{} is a {class}, not a script", tree::path(&ed.game.doc, r)));
    }
    let source = current_source(ed, r)?;
    let all_lines: Vec<&str> = source.split_inclusive('\n').collect();
    let start = args.get("start_line").and_then(J::as_u64).unwrap_or(1).max(1) as usize;
    let end = args.get("end_line").and_then(J::as_u64).map(|v| v as usize).unwrap_or(all_lines.len().max(1));
    if start > end || (start > all_lines.len() && !(all_lines.is_empty() && start == 1)) {
        return Err(format!("Invalid line range {start}..={end}; script has {} lines", source.lines().count()));
    }
    let excerpt = if all_lines.is_empty() { String::new() } else { all_lines[start - 1..end.min(all_lines.len())].concat() };
    if excerpt.len() > MAX_SCRIPT_BYTES
        || serde_json::to_vec(&excerpt).map(|v| v.len() > MAX_SCRIPT_BYTES).unwrap_or(true)
    {
        return Err("The requested excerpt exceeds the 256 KiB JSON-encoded read budget; request a smaller line range".into());
    }
    Ok(json!({
        "ok":true,"path":tree::path(&ed.game.doc,r),"id":tree::id(r),"class":class,
        "sha256":sha256(&source),"bytes":source.len(),"lines":source.lines().count(),
        "start_line":start,"end_line":end.min(all_lines.len()),"partial":start != 1 || end < all_lines.len(),
        "source":excerpt,
    }))
}

fn contains_identifier(line: &str, name: &str) -> bool {
    if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return false;
    }
    line.match_indices(name).any(|(at, _)| {
        let before = line[..at].chars().next_back();
        let after = line[at + name.len()..].chars().next();
        !before.is_some_and(|c| c.is_alphanumeric() || c == '_') && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
    })
}

fn find_references(ed: &Editor, args: &J) -> Result<J, String> {
    let target = tree::resolve(&ed.game.doc, req(args, "path")?)?;
    let inst = ed.game.doc.dom.get_by_ref(target).ok_or("Instance is gone")?;
    let name = inst.name.clone();
    let full = tree::path(&ed.game.doc, target);
    let short = full.strip_prefix("game.").unwrap_or(&full).to_string();
    let limit = args.get("limit").and_then(J::as_u64).unwrap_or(100).clamp(1, 200) as usize;
    let mut properties = Vec::new();
    let mut scripts = Vec::new();
    let mut omitted = 0usize;
    for other in ed.game.doc.dom.descendants() {
        let r = other.referent();
        let mut prop_names: Vec<_> = other.properties.iter().filter(|(_, v)| matches!(v, Variant::Ref(x) if *x == target)).map(|(k, _)| k.as_str()).collect();
        prop_names.sort_unstable();
        for prop in prop_names {
            if properties.len() < limit {
                properties.push(json!({"path":tree::path(&ed.game.doc,r),"property":prop}));
            } else { omitted += 1; }
        }
        if is_a(other.class.as_str(), "LuaSourceContainer") {
            if let Some(Variant::String(source)) = other.properties.get(&ustr("Source")) {
                for (index, line) in source.lines().enumerate() {
                    if line.contains(&full) || line.contains(&short) || contains_identifier(line, &name) {
                        if scripts.len() < limit {
                            scripts.push(json!({"path":tree::path(&ed.game.doc,r),"line":index+1,"text":bounded(line.trim(),240)}));
                        } else { omitted += 1; }
                    }
                }
            }
        }
    }
    Ok(json!({"ok":true,"target":full,"id":tree::id(target),"property_references":properties,"script_text_matches":scripts,"omitted":omitted,"note":"Script matches are lexical; review them before a destructive rename/delete."}))
}

fn search_scripts(ed: &Editor, args: &J) -> Result<J, String> {
    let pattern = req(args, "pattern")?;
    if pattern.is_empty() { return Err("pattern must not be empty".into()) }
    let limit = args.get("limit").and_then(J::as_u64).unwrap_or(150).clamp(1, 300) as usize;
    let mut hits = Vec::new();
    let mut total = 0usize;
    for inst in ed.game.doc.dom.descendants().filter(|i| is_a(i.class.as_str(), "LuaSourceContainer")) {
        let Some(Variant::String(source)) = inst.properties.get(&ustr("Source")) else { continue };
        if !source.contains(pattern) { continue }
        let path = tree::path(&ed.game.doc, inst.referent());
        for (index, line) in source.lines().enumerate() {
            if line.contains(pattern) {
                total += 1;
                if hits.len() < limit {
                    hits.push(json!({"path":path,"line":index+1,"text":bounded(line.trim(),240)}));
                }
            }
        }
    }
    Ok(json!({"ok":true,"matches":hits,"total":total,"truncated":total>limit}))
}

fn write_script(ed: &mut Editor, args: &J) -> Result<(J, Option<UndoToken>), String> {
    writable(ed)?;
    let source = req(args, "source")?.to_string();
    let checkpoint = ed.game.doc.undo_len();
    if let Some(path) = opt(args, "path")? {
        let r = tree::resolve(&ed.game.doc, path)?;
        let class = ed.game.doc.class_of(r).ok_or("Script is gone")?;
        if !is_a(class.as_str(), "LuaSourceContainer") { return Err(format!("{path} is a {class}, not a script")) }
        let expected = opt(args, "expected_sha256")?.ok_or("expected_sha256 from read_script is required when replacing a script")?;
        let old = current_source(ed, r)?;
        let actual = sha256(&old);
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(format!("Edit conflict for {}: expected sha256 {expected}, current is {actual}. Read it again; nothing was changed.", tree::path(&ed.game.doc,r)));
        }
        let canonical = tree::path(&ed.game.doc, r);
        check_script_source(&source, &canonical)?;
        ed.game.doc.set_props("Ruppy script", vec![(r, ustr("Source"), Variant::String(source.clone()))], None);
        sync_script_buffer(ed, r, &source);
        let label = format!("Ruppy: write {}", canonical);
        let mut token = finish_edit(ed, checkpoint, &label);
        token.live_broadcast = false; // Source edits in Team Create are private drafts until committed.
        Ok((json!({"ok":true,"path":canonical,"sha256":sha256(&source),"lines":source.lines().count(),"undo_label":label}), Some(token)))
    } else {
        let parent_path = req(args, "parent")?;
        let class = req(args, "class")?;
        if !matches!(class, "Script" | "LocalScript" | "ModuleScript") { return Err("class must be Script, LocalScript or ModuleScript".into()) }
        let name = opt(args, "name")?.unwrap_or(class);
        validate_name(name)?;
        let parent = tree::resolve(&ed.game.doc, parent_path)?;
        if child_named(&ed.game.doc, parent, name)?.is_some() {
            return Err(format!("{} already has a child named {name:?}; read it and use write_script with path + expected_sha256", tree::path(&ed.game.doc,parent)));
        }
        check_script_source(&source, name)?;
        let edit_checkpoint = ed.game.doc.edit_checkpoint();
        let r = ed.game.doc.insert(parent, InstanceBuilder::new(class).with_name(name).with_property("Source", source.clone()));
        if ed.game.doc.dom.get_by_ref(r).map(|i| i.parent()) != Some(parent) {
            ed.game.doc.rollback_edit(edit_checkpoint);
            return Err("RForge refused that script parent".into());
        }
        let path = tree::path(&ed.game.doc, r);
        let label = format!("Ruppy: create {path}");
        let token = finish_edit(ed, checkpoint, &label);
        Ok((json!({"ok":true,"path":path,"id":tree::id(r),"sha256":sha256(&source),"lines":source.lines().count(),"undo_label":label}), Some(token)))
    }
}

fn patch_script(ed: &mut Editor, args: &J) -> Result<(J, Option<UndoToken>), String> {
    writable(ed)?;
    let path = req(args, "path")?;
    let r = tree::resolve(&ed.game.doc, path)?;
    if !ed.game.doc.class_of(r).is_some_and(|c| is_a(c.as_str(), "LuaSourceContainer")) { return Err(format!("{path} is not a script")) }
    let expected = req(args, "expected_sha256")?;
    let old = current_source(ed, r)?;
    let actual = sha256(&old);
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(format!("Edit conflict: expected {expected}, current {actual}. Read the script again; nothing was changed."));
    }
    let patches = args.get("patches").and_then(J::as_array).ok_or("patches must be an array")?;
    if patches.is_empty() || patches.len() > 50 { return Err("patches must contain 1..50 entries".into()) }
    let mut next = old.clone();
    for (index, patch) in patches.iter().enumerate() {
        let find = req(patch, "find")?;
        let replace = req(patch, "replace")?;
        if find.is_empty() { return Err(format!("patch {} has an empty find", index+1)) }
        let wanted = patch.get("expected_occurrences").and_then(J::as_u64).unwrap_or(1);
        if !(1..=100).contains(&wanted) { return Err(format!("patch {} expected_occurrences must be 1..100", index+1)) }
        let count = next.match_indices(find).count() as u64;
        if count != wanted {
            return Err(format!("Patch {} expected {wanted} occurrence(s), found {count}. Nothing was changed.", index+1));
        }
        next = next.replace(find, replace);
        if next.len() > MAX_SCRIPT_BYTES { return Err("Patched source exceeds the per-script size limit".into()) }
    }
    let canonical = tree::path(&ed.game.doc, r);
    check_script_source(&next, &canonical)?;
    let checkpoint = ed.game.doc.undo_len();
    ed.game.doc.set_props("Ruppy patch", vec![(r, ustr("Source"), Variant::String(next.clone()))], None);
    sync_script_buffer(ed, r, &next);
    let label = format!("Ruppy: patch {canonical}");
    let mut token = finish_edit(ed, checkpoint, &label);
    token.live_broadcast = false;
    Ok((json!({"ok":true,"path":canonical,"patches":patches.len(),"sha256":sha256(&next),"lines":next.lines().count(),"undo_label":label}), Some(token)))
}

#[derive(Clone)]
struct SceneNode {
    class: String,
    name: String,
    props: Vec<(String, Variant)>,
    children: Vec<SceneNode>,
}

fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 200 || name.chars().any(|c| c.is_control()) {
        return Err("Instance names must be 1..200 bytes without control characters".into());
    }
    Ok(())
}

fn validate_scene_node(value: &J, at: &str, count: &mut usize) -> Result<SceneNode, String> {
    *count += 1;
    if *count > MAX_SCENE_NODES { return Err(format!("apply_scene is limited to {MAX_SCENE_NODES} nodes")) }
    let object = value.as_object().ok_or_else(|| format!("{at}: node must be an object"))?;
    for key in object.keys() {
        if !matches!(key.as_str(), "className" | "name" | "properties" | "children") {
            return Err(format!("{at}: unknown node field {key:?}"));
        }
    }
    let class = req(value, "className")?.to_string();
    if !rustudio_core::doc::is_script_creatable(&class) {
        return Err(format!("{at}: {class:?} is not a user-creatable non-service class; parent under an existing service instead"));
    }
    let name = opt(value, "name")?.unwrap_or_else(|| rustudio_core::doc::default_instance_name(&class)).to_string();
    validate_name(&name)?;
    let empty = serde_json::Map::new();
    let props_json = value.get("properties").and_then(J::as_object).unwrap_or(&empty);
    let (props, rename) = Editor::mcp_resolve_props(&class, props_json).map_err(|e| format!("{at}: {e}"))?;
    if let Some(rename) = rename {
        return Err(format!("{at}: put Name in the node name field, not properties ({rename})"));
    }
    if let Some((_, Variant::String(source))) = props.iter().find(|(key, _)| key == "Source") {
        if !is_a(&class, "LuaSourceContainer") { return Err(format!("{at}: Source on non-script {class}")) }
        check_script_source(source, &format!("{at}.{name}"))?;
    }
    let children_json = value.get("children").and_then(J::as_array).cloned().unwrap_or_default();
    let mut children = Vec::with_capacity(children_json.len());
    let mut names = HashSet::new();
    for (index, child) in children_json.iter().enumerate() {
        let node = validate_scene_node(child, &format!("{at}.{name}.children[{index}]"), count)?;
        if !names.insert(node.name.clone()) {
            return Err(format!("{at}.{name}: duplicate child name {:?} is ambiguous", node.name));
        }
        children.push(node);
    }
    Ok(SceneNode { class, name, props, children })
}

fn child_named(doc: &Document, parent: Ref, name: &str) -> Result<Option<Ref>, String> {
    let Some(inst) = doc.dom.get_by_ref(parent) else { return Err("Parent is gone".into()) };
    let matches: Vec<Ref> = inst.children().iter().copied().filter(|r| doc.dom.get_by_ref(*r).is_some_and(|i| i.name == name)).collect();
    if matches.len() > 1 {
        return Err(format!("{} has {} children named {name:?}; use their stable #ids so Ruppy never guesses", tree::path(doc, parent), matches.len()));
    }
    Ok(matches.first().copied())
}

fn apply_node(ed: &mut Editor, parent: Ref, node: &SceneNode, upsert: bool, changed_buffers: &mut Vec<(Ref, String)>, counts: &mut (usize, usize)) -> Result<Ref, String> {
    let existing = child_named(&ed.game.doc, parent, &node.name)?;
    let r = match existing {
        Some(r) => {
            if !upsert { return Err(format!("{} already contains {:?}; use mode upsert only when updating it is intended", tree::path(&ed.game.doc,parent), node.name)) }
            let class = ed.game.doc.class_of(r).ok_or("Instance is gone")?;
            if class.as_str() != node.class { return Err(format!("{} is a {class}, not {}; refusing to replace it implicitly", tree::path(&ed.game.doc,r), node.class)) }
            if !node.props.is_empty() {
                let edits: Vec<_> = node.props.iter().map(|(key, value)| (r, ustr(key), value.clone())).collect();
                ed.game.doc.set_props("Ruppy scene properties", edits, None);
                counts.1 += node.props.len();
                if let Some((_, Variant::String(source))) = node.props.iter().find(|(key, _)| key == "Source") {
                    changed_buffers.push((r, source.clone()));
                }
            }
            r
        }
        None => {
            let mut builder = InstanceBuilder::new(&node.class).with_name(&node.name);
            for (key, value) in &node.props { builder.add_property(ustr(key), value.clone()); }
            let r = ed.game.doc.insert(parent, builder);
            if ed.game.doc.dom.get_by_ref(r).map(|i| i.parent()) != Some(parent) {
                return Err(format!("RForge refused to parent {} under {}", node.name, tree::path(&ed.game.doc,parent)));
            }
            counts.0 += 1;
            r
        }
    };
    for child in &node.children {
        apply_node(ed, r, child, upsert, changed_buffers, counts)?;
    }
    Ok(r)
}

fn apply_scene(ed: &mut Editor, args: &J) -> Result<(J, Option<UndoToken>), String> {
    writable(ed)?;
    if serde_json::to_vec(args).map(|v| v.len() > MAX_SCENE_JSON_BYTES).unwrap_or(true) {
        return Err("apply_scene payload is too large; split independent systems into separate calls".into());
    }
    if let Some(expected) = args.get("expected_revision").and_then(J::as_u64) {
        if expected != ed.game.doc.revision {
            return Err(format!("Document changed since revision {expected} (now {}); re-inspect before applying. Nothing changed.", ed.game.doc.revision));
        }
    }
    let mode = opt(args, "mode")?.unwrap_or("create");
    let upsert = match mode { "create" => false, "upsert" => true, _ => return Err("mode must be create or upsert".into()) };
    if upsert && args.get("expected_revision").is_none() {
        return Err("mode upsert requires expected_revision from the live Studio context so concurrent user edits are not overwritten".into());
    }
    let parent = tree::resolve(&ed.game.doc, req(args, "parent")?)?;
    let list = args.get("instances").and_then(J::as_array).ok_or("instances must be an array")?;
    if list.is_empty() { return Err("instances must not be empty".into()) }
    let mut count = 0usize;
    let mut nodes = Vec::with_capacity(list.len());
    let mut names = HashSet::new();
    for (index, value) in list.iter().enumerate() {
        let node = validate_scene_node(value, &format!("instances[{index}]"), &mut count)?;
        if !names.insert(node.name.clone()) { return Err(format!("Duplicate root node name {:?}", node.name)) }
        nodes.push(node);
    }
    let max_total = if cfg!(target_os = "android") { 30_000 } else { 60_000 };
    if ed.game.doc.dom.descendants().count().saturating_add(count) > max_total {
        return Err(format!("This transaction would exceed the {max_total}-instance device safety ceiling"));
    }
    let checkpoint = ed.game.doc.edit_checkpoint();
    let undo_len = ed.game.doc.undo_len();
    let mut changed_buffers = Vec::new();
    let mut counts = (0usize, 0usize);
    let mut roots = Vec::new();
    let applied = (|| {
        for node in &nodes {
            let r = apply_node(ed, parent, node, upsert, &mut changed_buffers, &mut counts)?;
            roots.push(tree::path(&ed.game.doc, r));
        }
        Ok::<(), String>(())
    })();
    if let Err(error) = applied {
        ed.game.doc.rollback_edit(checkpoint);
        return Err(format!("Scene transaction rolled back completely: {error}"));
    }
    for (r, source) in changed_buffers { sync_script_buffer(ed, r, &source); }
    let parent_path = tree::path(&ed.game.doc, parent);
    let label = format!("Ruppy: build under {parent_path}");
    let token = finish_edit(ed, undo_len, &label);
    Ok((json!({"ok":true,"parent":parent_path,"roots":roots,"instances_created":counts.0,"properties_set":counts.1,"nodes_submitted":count,"undo_label":label,"revision":ed.game.doc.revision}), Some(token)))
}

/// Small exact changed-region diff for the approval card (not a fuzzy patch).
pub fn change_preview(old: &str, new: &str) -> String {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let mut prefix = 0usize;
    while prefix < a.len() && prefix < b.len() && a[prefix] == b[prefix] { prefix += 1; }
    let mut suffix = 0usize;
    while suffix < a.len().saturating_sub(prefix) && suffix < b.len().saturating_sub(prefix) && a[a.len()-1-suffix] == b[b.len()-1-suffix] { suffix += 1; }
    let a_end = a.len() - suffix;
    let b_end = b.len() - suffix;
    let mut out = format!("@@ -{},{} +{},{} @@\n", prefix + 1, a_end - prefix, prefix + 1, b_end - prefix);
    for line in &a[prefix..a_end] { out.push('-'); out.push_str(line); out.push('\n'); }
    for line in &b[prefix..b_end] { out.push('+'); out.push_str(line); out.push('\n'); }
    if a.is_empty() && b.is_empty() { out.push_str("(empty script)\n"); }
    bounded(&out, 32 * 1024)
}

pub fn approval_preview(ed: &Editor, call: &ToolCall) -> (String, String) {
    let a = &call.arguments;
    match call.name.as_str() {
        "write_script" => {
            let source = a.get("source").and_then(J::as_str).unwrap_or("");
            if let Some(path) = a.get("path").and_then(J::as_str) {
                let old = tree::resolve(&ed.game.doc, path).ok().and_then(|r| current_source(ed, r).ok()).unwrap_or_default();
                (format!("Replace script {path} ({} lines)", source.lines().count()), change_preview(&old, source))
            } else {
                let where_ = a.get("parent").and_then(J::as_str).unwrap_or("?");
                let name = a.get("name").and_then(J::as_str).unwrap_or("script");
                (format!("Create {}.{name} ({} lines)", where_, source.lines().count()), bounded(source, 32 * 1024))
            }
        }
        "patch_script" => {
            let path = a.get("path").and_then(J::as_str).unwrap_or("script");
            let old = tree::resolve(&ed.game.doc, path).ok().and_then(|r| current_source(ed, r).ok()).unwrap_or_default();
            let mut next = old.clone();
            if let Some(patches) = a.get("patches").and_then(J::as_array) {
                for p in patches {
                    if let (Some(find), Some(replace)) = (p.get("find").and_then(J::as_str), p.get("replace").and_then(J::as_str)) {
                        if !find.is_empty() { next = next.replace(find, replace); }
                    }
                }
            }
            (format!("Patch {path}"), change_preview(&old, &next))
        }
        "apply_scene" => {
            let mut count = 0usize;
            fn walk(v: &J, n: &mut usize) { *n += 1; for c in v.get("children").and_then(J::as_array).into_iter().flatten() { walk(c, n); } }
            for node in a.get("instances").and_then(J::as_array).into_iter().flatten() { walk(node, &mut count); }
            (format!("{} {count} scene node(s) under {}", if a.get("mode").and_then(J::as_str) == Some("upsert") { "Create/update" } else { "Create" }, a.get("parent").and_then(J::as_str).unwrap_or("?")), bounded(&serde_json::to_string_pretty(a).unwrap_or_default(), 32 * 1024))
        }
        "run_luau" => ("Run Luau on a disposable copy (offline, hard limits)".into(), bounded(a.get("code").and_then(J::as_str).unwrap_or(""), 32 * 1024)),
        "delete_instances" => ("Delete instances and their descendants (undoable)".into(), a.get("paths").and_then(J::as_array).into_iter().flatten().filter_map(J::as_str).collect::<Vec<_>>().join("\n")),
        _ => (format!("Run {}", call.name), bounded(&serde_json::to_string_pretty(a).unwrap_or_default(), 16 * 1024)),
    }
}

impl Editor {
    /// Starts a native call after Ruppy's permission gate has accepted it.
    pub(crate) fn ruppy_start_tool(&mut self, call: &ToolCall) -> (Execution, Option<UndoToken>) {
        self.mcp.output.sync(&self.game.log, self.game.log_drained);
        let a = &call.arguments;
        let name = call.name.as_str();
        if name == "run_luau" {
            if self.game.play.is_some() || self.game.is_starting_play() {
                return (Execution::Done(json!({"ok":false,"error":"Stop Play before starting another Luau VM; this avoids stacking heaps on constrained devices"})), None);
            }
            let result = req(a, "code").and_then(|code| {
                let limits = sandbox::Limits::for_device(rustudio_core::platform::low_memory());
                sandbox::start(&self.game.doc, code, limits)
            });
            return (match result { Ok(run) => Execution::Sandbox(run), Err(error) => Execution::Done(json!({"ok":false,"error":error})) }, None);
        }
        if name == "test_with_play" {
            if self.game.play.is_some() || self.game.is_starting_play() {
                return (Execution::Done(json!({"ok":false,"error":"A Play/Run session is already active. Observe it with read_output or explicitly stop_play first."})), None);
            }
            if self.place_loading() {
                return (Execution::Done(json!({"ok":false,"error":"Wait for the place to finish loading before Play"})), None);
            }
            let mode_run = match opt(a, "mode") {
                Ok(None | Some("play")) => false,
                Ok(Some("run")) => true,
                Ok(Some(_)) => return (Execution::Done(json!({"ok":false,"error":"mode must be play or run"})), None),
                Err(error) => return (Execution::Done(json!({"ok":false,"error":error})), None),
            };
            let seconds = a.get("observe_seconds").and_then(J::as_f64).unwrap_or(4.0);
            if !seconds.is_finite() || !(0.5..=10.0).contains(&seconds) {
                return (Execution::Done(json!({"ok":false,"error":"observe_seconds must be between 0.5 and 10"})), None);
            }
            let keep = a.get("keep_running").and_then(J::as_bool).unwrap_or(false);
            let task = PlayTask::start(self, mode_run, Duration::from_secs_f64(seconds), keep);
            self.start_run(if mode_run { RunType::Run } else { RunType::Test });
            return (Execution::Play(task), None);
        }
        if name == "stop_play" {
            if self.game.play.is_none() && !self.game.is_starting_play() {
                return (Execution::Done(json!({"ok":true,"stopped":false,"message":"Not playing"})), None);
            }
            let task = PlayTask::stop(self);
            self.stop_play();
            return (Execution::Play(task), None);
        }
        if name == "undo_ruppy_edit" {
            // The caller passes its token separately through ruppy_undo_tool;
            // this arm is a defensive error if dispatched without it.
            return (Execution::Done(json!({"ok":false,"error":"Missing Ruppy undo token"})), None);
        }
        let checkpoint = self.game.doc.undo_len();
        let is_edit = tool_def(name).is_some_and(|d| d.capability == Capability::Edit);
        if is_edit && name != "undo_ruppy_edit" {
            let required = matches!(name, "set_properties" | "move_instance" | "delete_instances");
            match a.get("expected_revision") {
                Some(value) => {
                    let Some(expected) = value.as_u64() else {
                        return (Execution::Done(json!({"ok":false,"error":"expected_revision must be a non-negative integer"})), None);
                    };
                    if expected != self.game.doc.revision {
                        return (Execution::Done(json!({"ok":false,"error":format!("Document changed since revision {expected} (now {}); inspect again before editing. Nothing changed.",self.game.doc.revision)})), None);
                    }
                }
                None if required => {
                    return (Execution::Done(json!({"ok":false,"error":"expected_revision from live Studio context is required for this overwriting/destructive edit"})), None);
                }
                None => {}
            }
        }
        let edit_checkpoint = is_edit.then(|| self.game.doc.edit_checkpoint());
        let direct: Option<Result<(J, Option<UndoToken>), String>> = match name {
            "get_class_schema" => Some(class_schema(a).map(|v| (v, None))),
            "read_script" => Some(read_script(self, a).map(|v| (v, None))),
            "find_references" => Some(find_references(self, a).map(|v| (v, None))),
            "search_scripts" => Some(search_scripts(self, a).map(|v| (v, None))),
            "get_performance" => Some(Ok((context::performance_json(self), None))),
            "check_luau" => Some((|| {
                let code = req(a, "code")?;
                check_script_source(code, opt(a, "name")?.unwrap_or("ruppy_check"))?;
                Ok((json!({"ok":true,"syntax":"valid","note":"Compile check only; runtime and full type errors require tests."}), None))
            })()),
            "write_script" => Some(write_script(self, a)),
            "patch_script" => Some(patch_script(self, a)),
            "apply_scene" => Some(apply_scene(self, a)),
            _ => None,
        };
        if let Some(result) = direct {
            return match result {
                Ok((value, token)) => (Execution::Done(value), token),
                Err(error) => {
                    if let Some(saved) = edit_checkpoint { self.game.doc.rollback_edit(saved); }
                    (Execution::Done(json!({"ok":false,"error":error})), None)
                }
            };
        }
        let mapped = match name {
            "inspect_tree" => Some(("get_tree", a.clone())),
            "read_instance" => Some(("get_properties", a.clone())),
            "read_output" => Some(("read_output", a.clone())),
            "get_selection" => Some(("get_selection", a.clone())),
            "get_camera" => Some(("get_camera", a.clone())),
            "set_properties" => Some(("set_properties", a.clone())),
            "clone_instance" => Some(("clone_instance", a.clone())),
            "move_instance" => Some(("move_instance", a.clone())),
            "delete_instances" => Some(("delete_instances", a.clone())),
            "set_selection" => Some(("set_selection", a.clone())),
            "focus_camera" => Some(("set_camera", a.clone())),
            _ => None,
        };
        let Some((native, mut args)) = mapped else {
            return (Execution::Done(json!({"ok":false,"error":format!("No native executor for {name}")})), None);
        };
        if let Some(object) = args.as_object_mut() { object.remove("expected_revision"); }
        if name == "set_properties" && a.get("properties").and_then(J::as_object).is_some_and(|p| p.contains_key("Source")) {
            return (Execution::Done(json!({"ok":false,"error":"Use write_script or patch_script for Source so its expected hash and Luau syntax are checked"})), None);
        }
        if name == "delete_instances" {
            let valid = a.get("paths").and_then(J::as_array).is_some_and(|p| !p.is_empty() && p.len() <= 100 && p.iter().all(|v| v.as_str().is_some()));
            if !valid {
                return (Execution::Done(json!({"ok":false,"error":"paths must contain 1..100 instance path strings"})), None);
            }
        }
        if name == "clone_instance" {
            if let Some(path) = a.get("path").and_then(J::as_str) {
                if let Ok(r) = tree::resolve(&self.game.doc, path) {
                    let count = self.game.doc.dom.descendants_of(r).count();
                    if count > 5_000 {
                        return (Execution::Done(json!({"ok":false,"error":format!("Refusing to clone a {count}-instance subtree in one call; build or clone smaller branches")})), None);
                    }
                }
            }
        }
        match immediate(self.mcp_call(native, &args)) {
            Ok(value) if value["ok"] == true && is_edit => {
                let label = format!("Ruppy: {name}");
                let token = finish_edit(self, checkpoint, &label);
                (Execution::Done(value), Some(token))
            }
            Ok(value) => {
                if let Some(saved) = edit_checkpoint { self.game.doc.rollback_edit(saved); }
                (Execution::Done(value), None)
            }
            Err(error) => {
                if let Some(saved) = edit_checkpoint { self.game.doc.rollback_edit(saved); }
                (Execution::Done(json!({"ok":false,"error":error})), None)
            }
        }
    }

    pub(crate) fn ruppy_undo_tool(&mut self, token: Option<&UndoToken>) -> J {
        if let Err(error) = writable(self) { return json!({"ok":false,"error":error}) }
        let Some(token) = token else { return json!({"ok":false,"error":"There is no Ruppy edit available to undo"}) };
        if token.document_id != self.game.edit_document_id() || token.revision != self.game.doc.revision || self.game.doc.can_undo() != Some(token.label.as_str()) {
            return json!({"ok":false,"error":"The document changed after Ruppy's edit. Refusing to undo a different action; inspect the place and make an explicit inverse edit instead."});
        }
        let label = self.game.doc.undo();
        json!({"ok":true,"undid":label,"message":"Only Ruppy's matching transaction was undone."})
    }

    /// Polls a bounded Play test (or its cancellation cleanup). The Output
    /// cursor was captured before Start, so unrelated older logs are excluded.
    pub(crate) fn ruppy_poll_play(&mut self, task: &mut PlayTask) -> Option<J> {
        let rss = rustudio_core::platform::resident_bytes().unwrap_or(0);
        task.rss_peak = task.rss_peak.max(rss);
        task.lua_heap_peak = task.lua_heap_peak.max(self.game.play_heap_bytes());
        if self.game.edit_document_id() != task.document_id {
            return Some(json!({"ok":false,"error":"The open document changed during Ruppy's Play task; automatic control was released."}));
        }
        match task.stage {
            PlayStage::Starting => {
                if task.cancel {
                    self.stop_play();
                    task.stage = PlayStage::Stopping;
                    task.deadline = Instant::now() + Duration::from_secs(60);
                } else if self.game.play.is_some() && !self.place_loading() {
                    task.stage = PlayStage::Observing;
                    task.observe_began = Some(Instant::now());
                } else if Instant::now() >= task.deadline {
                    self.stop_play();
                    task.stage = PlayStage::Stopping;
                    task.start_timed_out = true;
                    task.deadline = Instant::now() + Duration::from_secs(30);
                }
                None
            }
            PlayStage::Observing => {
                let elapsed = task.observe_began.map(|t| t.elapsed()).unwrap_or_default();
                if self.game.play.is_none() {
                    return Some(self.ruppy_play_report(task, true, "Play ended before the observation window completed"));
                }
                if task.cancel || elapsed >= task.observe {
                    if task.keep_running && !task.cancel {
                        return Some(self.ruppy_play_report(task, false, "Observation finished; Play left running by explicit request"));
                    }
                    self.stop_play();
                    task.stage = PlayStage::Stopping;
                    task.deadline = Instant::now() + Duration::from_secs(60);
                }
                None
            }
            PlayStage::Stopping => {
                if self.game.play.is_none() && !self.game.is_starting_play() {
                    let note = if task.cancel { "Cancelled; Edit mode restored" } else if task.stop_only { "Play stopped; Edit mode restored" } else if Instant::now() >= task.deadline { "Play start timed out; stopped again" } else { "Observation finished; Edit mode restored" };
                    Some(self.ruppy_play_report(task, false, note))
                } else if Instant::now() >= task.deadline {
                    Some(json!({"ok":false,"error":"Play did not stop within 60 seconds; use Studio's Stop button","output":self.ruppy_scoped_output(task.out_from)}))
                } else {
                    None
                }
            }
        }
    }

    fn ruppy_scoped_output(&self, from: u64) -> J {
        let mut bytes = 0usize;
        let mut rows = Vec::new();
        let mut errors = 0usize;
        let mut warnings = 0usize;
        let all: Vec<_> = self.mcp.output.since(from).collect();
        for line in &all {
            if line.kind == "error" { errors += 1; }
            if line.kind == "warn" { warnings += 1; }
        }
        let skipped = all.len().saturating_sub(300);
        let mut byte_truncated = false;
        for line in all.into_iter().skip(skipped) {
            let text = bounded(&line.text, 1_200);
            if bytes.saturating_add(text.len()) > 64 * 1024 { byte_truncated = true; break }
            bytes += text.len();
            rows.push(json!({"seq":line.seq,"at":line.at,"level":line.kind,"text":text}));
        }
        json!({"from":from,"next":self.mcp.output.next,"skipped_oldest":skipped,"byte_truncated":byte_truncated,"errors":errors,"warnings":warnings,"lines":rows})
    }

    fn ruppy_play_report(&self, task: &PlayTask, early_exit: bool, note: &str) -> J {
        let output = self.ruppy_scoped_output(task.out_from);
        let observed_ms = task.observe_began.map(|t| t.elapsed().as_millis() as u64).unwrap_or(0);
        let errors = output["errors"].as_u64().unwrap_or(0);
        let mib = |b: u64| ((b as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0;
        let note = if task.start_timed_out { "Play did not start within 120 seconds; automatic Stop restored Edit mode" } else { note };
        json!({
            "ok":!early_exit && !task.start_timed_out,
            "mode":if task.mode_run { "run" } else { "play" },
            "observed_ms":observed_ms,
            "stopped":task.stage == PlayStage::Stopping && self.game.play.is_none() && !self.game.is_starting_play(),
            "early_exit":early_exit,
            "errors_logged":errors,
            "warnings_logged":output["warnings"],
            "verdict":if task.start_timed_out { "play_start_timeout" } else if early_exit { "play_ended_early" } else if errors > 0 { "errors_logged_fix_and_retest" } else { "no_errors_in_window_not_a_proof_of_full_correctness" },
            "note":note,
            "output":output,
            "memory":{
                "rss_before_mib":mib(task.rss_before),
                "rss_peak_mib":mib(task.rss_peak),
                "rss_after_mib":mib(rustudio_core::platform::resident_bytes().unwrap_or(0)),
                "play_lua_heap_peak_mib":mib(task.lua_heap_peak),
                "low_memory_pressure":rustudio_core::platform::low_memory()
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_diff_keeps_common_lines_out_and_reports_replacement() {
        let diff = change_preview("a\nb\nc\n", "a\nB\nc\n");
        assert!(diff.contains("-b\n+B\n"), "{diff}");
        assert!(!diff.contains("-a\n"), "{diff}");
    }

    #[test]
    fn identifiers_do_not_match_substrings() {
        assert!(contains_identifier("local Door = workspace.Door", "Door"));
        assert!(!contains_identifier("local Doorbell = 1", "Door"));
    }

    #[test]
    fn scene_validation_rejects_bad_source_before_any_edit() {
        let mut count = 0;
        let bad = json!({"className":"Script","name":"Main","properties":{"Source":"local ="}});
        assert!(validate_scene_node(&bad, "root", &mut count).is_err());
        let service = json!({"className":"Workspace"});
        assert!(validate_scene_node(&service, "root", &mut count).is_err());
    }
}
