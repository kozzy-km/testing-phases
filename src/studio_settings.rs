//! File > Studio Settings (Alt+S): Studio's native Qt settings dialog
//! (RobloxSettingsDialog) and the values behind settings().
//!
//! Studio 0.747 (Vinegar, checks/studio-settings/inventory.md) shows a
//! search box, a page list (Studio, Selection, Script Editor, Diagnostics,
//! Network, Physics, Rendering), each page a property grid of settings()
//! members grouped by category, and Reset all settings / Close. The pages,
//! labels, order and defaults are generated into studio_settings_schema.rs.
//!
//! One store for the process: the dialog edits it, settings().Studio and
//! friends read and write it from Luau (crates/rustudio-engine/src/domains/services.rs), and the
//! editor reads the wired ones where it used fixed numbers before (camera
//! speeds, selection / hover outline, script editor and Output fonts and
//! colours, script timeout, soft snap margin, physics sleep, main volume…).
//!
//! Kept in `$XDG_CONFIG_HOME/rustudio/studio-settings.json` (only values
//! that differ from the defaults), for runs a person drives
//! (`layout_store::enabled`); tests and harness runs use the defaults and
//! never write. `RUSTUDIO_STUDIO_SETTINGS=<file>` picks the file for any
//! run (the persistence test uses it).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::Instant;

use egui::{Color32, FontId, Pos2, Rect, Sense, Vec2};

#[path = "studio_settings_schema.rs"]
mod schema;
pub use schema::DEFS;

/// A row's value type, as the dialog edits it.
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    Bool,
    Int,
    Float,
    /// Enum name and its items (name, value, as the dialog spells it).
    Enum(&'static str, &'static [(&'static str, u32, &'static str)]),
    Color,
    Str,
    /// QFont: family and point size.
    Font,
    /// QDir: a folder.
    Dir,
    /// Shown greyed (Diagnostics' counts and version).
    ReadOnly,
}

/// A row's default.
#[derive(Clone, Copy, Debug)]
pub enum Dflt {
    B(bool),
    N(f64),
    E(u32),
    C(f64, f64, f64),
    S(&'static str),
    F(&'static str, f64),
    /// A folder under rustudio's data directory (Studio: %LOCALAPPDATA%\Roblox\<name>).
    Dir(&'static str),
    Live,
}

/// The settings rustudio acts on (camera, selection, Output, script editor,
/// plugins, audio, physics sleep, script timeout…). Every other row is
/// greyed out in the dialog. Read-only Diagnostics rows always count.
const HAS_EFFECT: &[(&str, &str)] = &[
    ("Studio", "Camera Speed"),
    ("Studio", "Camera Pan Speed"),
    ("Studio", "Camera Shift Speed"),
    ("Studio", "Camera Mouse Wheel Speed"),
    ("Studio", "Camera Zoom to Mouse Position"),
    ("Studio", "PluginsDir"),
    ("Studio", "ReloadLocalPluginsOnChange"),
    ("Studio", "Theme"),
    ("Studio", "Clear Output On Start"),
    ("Studio", "Output Font"),
    ("Studio", "Maximum Output Lines"),
    ("Studio", "ScriptTimeoutLength"),
    ("Studio", "Main Volume"),
    ("Studio", "Show Hidden Objects in Explorer"),
    ("Studio", "Show Core GUI in Explorer while Playing"),
    ("Studio", "Show Plugin GUI Service in Explorer"),
    ("Studio", "DraggerSoftSnapMarginFactor"),
    ("Studio", "Show Hover Over"),
    ("Studio", "Select Color"),
    ("Studio", "Hover Over Color"),
    ("Studio", "Selection Line Thickness"),
    ("Studio", "Hover Line Thickness"),
    ("Studio", "Font"),
    ("Studio", "Text Wrapping"),
    ("Studio", "Text Color"),
    ("Studio", "Background Color"),
    ("Studio", "Keyword Color"),
    ("Studio", "Built-in Function Color"),
    ("Studio", "String Color"),
    ("Studio", "Number Color"),
    ("Studio", "Comment Color"),
    ("Studio", "Operator Color"),
    ("Studio", "Auto-Recovery Enabled"),
    ("Studio", "Auto-Recovery Interval (Minutes)"),
    ("Studio", "DefaultInstancesDir"),
    ("Studio", "Show Diagnostics Bar"),
    ("Studio", "Show plus button on hover in Explorer"),
    ("Studio", "AutoUpdateEnabled"),
    ("Studio", "Tab Width"),
    ("Studio", "Indent Using Spaces"),
    ("Studio", "Script Editor Color Preset"),
    ("PhysicsSettings", "AllowSleep"),
    ("RenderSettings", "EditQualityLevel"),
    ("RenderSettings", "GraphicsMode"),
    ("RenderSettings", "FrameRateManager"),
];

pub fn has_effect(d: &Def) -> bool {
    matches!(d.kind, Kind::ReadOnly) || HAS_EFFECT.contains(&(d.class, d.prop))
}

pub struct Def {
    pub page: &'static str,
    pub cat: &'static str,
    pub label: &'static str,
    /// The settings() item's class and the member's name.
    pub class: &'static str,
    pub prop: &'static str,
    pub kind: Kind,
    pub dflt: Dflt,
}

/// The dialog's Roblox Studio pages in order.
pub const PAGES: &[&str] = &["Studio", "Selection", "Script Editor", "Diagnostics", "Network", "Physics", "Rendering"];

/// Dedicated Rustudio sub-pages displayed beneath the `RUSTUDIO` sidebar header.
pub const RUSTUDIO_THEMES_PAGE: usize = PAGES.len();
pub const RUSTUDIO_PERF_PAGE: usize = PAGES.len() + 1;
pub const RUSTUDIO_CONTROLS_PAGE: usize = PAGES.len() + 2;
pub const RUSTUDIO_PLUGINS_PAGE: usize = PAGES.len() + 3;
pub const RUSTUDIO_GENERAL_PAGE: usize = PAGES.len() + 4;
/// C: the in-app console, memory breakdown and timings (src/dev_log_panel.rs).
pub const RUSTUDIO_DEVLOG_PAGE: usize = PAGES.len() + 5;

/// Backwards-compatible alias for the first Rustudio settings page.
pub const RUSTUDIO_PAGE: usize = RUSTUDIO_THEMES_PAGE;
const RUSTUDIO_PAGE_NAME: &str = "rustudio";

fn rustudio_subpage_for_opt(o: &rustudio_core::rustudio_settings::Opt) -> usize {
    if o.cat == "Performance" {
        RUSTUDIO_PERF_PAGE
    } else if o.cat == "Plugins" || o.cat == "Play" || o.cat == "Physics" {
        RUSTUDIO_PLUGINS_PAGE
    } else if o.cat == "Auto-Save"
        || o.cat == "Updates"
        || o.cat == "Assets"
        || o.cat == "Data"
        || o.cat == "Projects"
    {
        RUSTUDIO_GENERAL_PAGE
    } else {
        // Interface controls: virtual mouse, joystick, view selector, floating windows, ui_scale, cutout
        RUSTUDIO_CONTROLS_PAGE
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Bool(bool),
    Num(f64),
    Enum(u32),
    Color([f32; 3]),
    Str(String),
    Font(String, f64),
}

impl Def {
    pub fn default_val(&self) -> Val {
        match self.dflt {
            Dflt::B(b) => Val::Bool(b),
            Dflt::N(n) => Val::Num(n),
            Dflt::E(e) => Val::Enum(e),
            Dflt::C(r, g, b) => Val::Color([r as f32, g as f32, b as f32]),
            Dflt::S(s) => Val::Str(s.to_string()),
            Dflt::F(f, pt) => Val::Font(f.to_string(), pt),
            Dflt::Dir(d) => Val::Str(default_dir(d)),
            Dflt::Live => Val::Str(String::new()),
        }
    }

    fn key(&self) -> String {
        format!("{}.{}", self.class, self.prop)
    }
}

fn default_dir(name: &str) -> String {
    rustudio_core::paths::data().join("rustudio").join(name).display().to_string()
}

/// Index of (class, member) in DEFS.
pub fn index(class: &str, prop: &str) -> Option<usize> {
    static IDX: OnceLock<HashMap<(&'static str, &'static str), usize>> = OnceLock::new();
    IDX.get_or_init(|| DEFS.iter().enumerate().map(|(i, d)| ((d.class, d.prop), i)).collect())
        .get(&(class, prop))
        .copied()
}

// ------------------------------------------------------------------ store

struct Store {
    vals: Vec<Val>,
    file: Option<PathBuf>,
    /// Changed since the last write, and when.
    dirty: Option<Instant>,
}

fn store() -> &'static RwLock<Store> {
    static S: OnceLock<RwLock<Store>> = OnceLock::new();
    S.get_or_init(|| {
        let file = std::env::var_os("RUSTUDIO_STUDIO_SETTINGS").map(PathBuf::from);
        let mut s = Store { vals: DEFS.iter().map(Def::default_val).collect(), file: None, dirty: None };
        if let Some(f) = file {
            load_into(&mut s, &f);
            s.file = Some(f);
        }
        RwLock::new(s)
    })
}

fn default_file() -> PathBuf {
    rustudio_core::paths::config().join("rustudio").join("studio-settings.json")
}

/// Startup: a run a person drives reads and keeps the user's settings
/// (RUSTUDIO_STUDIO_SETTINGS already chose a file otherwise).
pub fn init(persist: bool) {
    install_hooks();
    let mut s = store().write().unwrap();
    if s.file.is_none() && persist {
        let f = default_file();
        load_into(&mut s, &f);
        s.file = Some(f);
    }
    drop(s);
    apply_all();
}

/// The hooks the code below studio reads this store through, installed once:
/// the engine's settings() store and ScriptTimeoutLength
/// (crates/rustudio-engine/src/domains/settings_host.rs) and the flag reader physics and Play use
/// (`rustudio_settings::studio_flag`). Every start-up path that builds a
/// runtime calls this (through `init`; `#[cfg(test)]` code that builds one
/// without the app's start-up calls it too).
pub fn install_hooks() {
    // The engine's view of the store (settings() items and the runtime's
    // ScriptTimeoutLength, crates/rustudio-engine/src/domains/settings_host.rs): this is that hook.
    rustudio_engine::runtime::domains::settings_host::install(&HOST);
    // Physics and Play read Studio Settings from below the engine crate
    // through rustudio_settings (core): this is that reader.
    rustudio_core::rustudio_settings::install_studio_flag(|class, prop| match get(class, prop) {
        Some(Val::Bool(b)) => Some(b),
        _ => None,
    });
}

fn load_into(s: &mut Store, f: &std::path::Path) {
    let Ok(text) = std::fs::read_to_string(f) else { return };
    let map: serde_json::Map<String, serde_json::Value> = match serde_json::from_str(&text) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("RForge: ignoring {}: {e}", f.display());
            return;
        }
    };
    for (i, d) in DEFS.iter().enumerate() {
        if let Some(v) = map.get(&d.key()).and_then(|j| from_json(d, j)) {
            s.vals[i] = v;
        }
    }
}

fn to_json(d: &Def, v: &Val) -> serde_json::Value {
    use serde_json::json;
    match (v, d.kind) {
        (Val::Bool(b), _) => json!(b),
        (Val::Num(n), _) => json!(n),
        (Val::Enum(e), Kind::Enum(_, items)) => {
            json!(items.iter().find(|x| x.1 == *e).map(|x| x.0.to_string()).unwrap_or_else(|| e.to_string()))
        }
        (Val::Enum(e), _) => json!(e),
        (Val::Color(c), _) => json!(c),
        (Val::Str(s), _) => json!(s),
        (Val::Font(f, pt), _) => json!({ "family": f, "size": pt }),
    }
}

fn from_json(d: &Def, j: &serde_json::Value) -> Option<Val> {
    Some(match d.kind {
        Kind::Bool => Val::Bool(j.as_bool()?),
        Kind::Int | Kind::Float => Val::Num(j.as_f64().filter(|n| n.is_finite())?),
        Kind::Enum(_, items) => Val::Enum(items.iter().find(|x| Some(x.0) == j.as_str())?.1),
        Kind::Color => {
            let a = j.as_array()?;
            let c = |i: usize| a.get(i).and_then(|x| x.as_f64()).map(|x| x as f32);
            Val::Color([c(0)?, c(1)?, c(2)?])
        }
        Kind::Str | Kind::Dir => Val::Str(j.as_str()?.to_string()),
        Kind::Font => Val::Font(j.get("family")?.as_str()?.to_string(), j.get("size")?.as_f64()?),
        Kind::ReadOnly => return None,
    })
}

fn file_text(s: &Store) -> String {
    let mut map = serde_json::Map::new();
    for (i, d) in DEFS.iter().enumerate() {
        if s.vals[i] != d.default_val() {
            map.insert(d.key(), to_json(d, &s.vals[i]));
        }
    }
    serde_json::to_string_pretty(&serde_json::Value::Object(map)).unwrap_or_default()
}

/// Writes pending changes now (the dialog closing, the app quitting).
pub fn flush() {
    let (file, text) = {
        let mut s = store().write().unwrap();
        if s.dirty.take().is_none() {
            return;
        }
        let Some(f) = s.file.clone() else { return };
        (f, file_text(&s))
    };
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // Written beside it, then renamed: a crash mid-write keeps the old.
    let tmp = file.with_extension("json.tmp");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, &file);
    }
}

/// Each frame: writes changes half a second after the last one (a dragged
/// value doesn't rewrite the file every frame).
pub fn tick() {
    let due = store().read().unwrap().dirty.is_some_and(|t| t.elapsed().as_secs_f32() > 0.5);
    if due {
        flush();
    }
}

pub fn get(class: &str, prop: &str) -> Option<Val> {
    let i = index(class, prop)?;
    Some(store().read().unwrap().vals[i].clone())
}

/// Sets a value (the dialog, settings() from Luau). Returns whether it changed.
pub fn set(class: &str, prop: &str, v: Val) -> bool {
    let Some(i) = index(class, prop) else { return false };
    {
        let mut s = store().write().unwrap();
        if s.vals[i] == v {
            return false;
        }
        s.vals[i] = v;
        s.dirty = Some(Instant::now());
    }
    apply(i, true);
    true
}

/// Every setting back to its default (Reset all settings).
pub fn reset_all() {
    {
        let mut s = store().write().unwrap();
        s.vals = DEFS.iter().map(Def::default_val).collect();
        s.dirty = Some(Instant::now());
    }
    apply_all();
}

const SCRIPT_COLOR_PROPS: &[&str] = &[
    "Text Color",
    "Background Color",
    "Keyword Color",
    "Built-in Function Color",
    "String Color",
    "Number Color",
    "Comment Color",
    "Operator Color",
];

fn apply_script_color_preset(preset: u32) {
    // 0 = Roblox Default (Dark), 1 = Extra 1 (Light), 2 = Extra 2 (High-Contrast Dark)
    let palette: Option<[(&str, [f32; 3]); 8]> = match preset {
        0 => Some([
            ("Text Color", [0.80, 0.80, 0.80]),
            ("Background Color", [0.145, 0.145, 0.145]),
            ("Keyword Color", [0.973, 0.427, 0.486]),
            ("Built-in Function Color", [0.518, 0.839, 0.969]),
            ("String Color", [0.678, 0.945, 0.584]),
            ("Number Color", [1.0, 0.776, 0.0]),
            ("Comment Color", [0.40, 0.40, 0.40]),
            ("Operator Color", [0.80, 0.80, 0.80]),
        ]),
        1 => Some([
            ("Text Color", [0.12, 0.13, 0.16]),
            ("Background Color", [0.97, 0.97, 0.98]),
            ("Keyword Color", [0.0, 0.25, 0.72]),
            ("Built-in Function Color", [0.0, 0.46, 0.48]),
            ("String Color", [0.64, 0.10, 0.10]),
            ("Number Color", [0.04, 0.48, 0.20]),
            ("Comment Color", [0.42, 0.47, 0.52]),
            ("Operator Color", [0.22, 0.24, 0.28]),
        ]),
        2 => Some([
            ("Text Color", [0.94, 0.95, 0.98]),
            ("Background Color", [0.08, 0.09, 0.11]),
            ("Keyword Color", [1.0, 0.48, 0.62]),
            ("Built-in Function Color", [0.45, 0.88, 1.0]),
            ("String Color", [0.62, 0.96, 0.68]),
            ("Number Color", [1.0, 0.82, 0.30]),
            ("Comment Color", [0.54, 0.58, 0.66]),
            ("Operator Color", [0.88, 0.90, 0.96]),
        ]),
        _ => None,
    };
    let Some(entries) = palette else { return };
    let mut s = store().write().unwrap();
    for (prop, rgb) in entries {
        if let Some(idx) = index("Studio", prop) {
            s.vals[idx] = Val::Color(rgb);
        }
    }
    s.dirty = Some(Instant::now());
}

/// Whether an `EditQualityLevel` value should override the Graphics quality
/// preset. Studio's factory default ("Level 01") must not: nobody chose it, and
/// `quality_profile` reads this override *before* the preset, so pushing it on
/// load pinned the viewport at the lowest tier and made "Automatic" inert.
fn edit_quality_is_explicit(v: u32, default: &Val, user_edit: bool) -> bool {
    user_edit || Val::Enum(v) != *default
}

/// Pushes a value into the engine parts that keep their own copy.
fn apply(i: usize, user_edit: bool) {
    let d = &DEFS[i];
    match (d.class, d.prop) {
        ("Studio", "Main Volume") => {
            rustudio_engine::audio::set_studio_main(num("Studio", "Main Volume", 1.0) as f32);
        }
        ("RenderSettings", "EditQualityLevel") => {
            if let Some(Val::Enum(v)) = get("RenderSettings", "EditQualityLevel") {
                // Studio's factory default is "Level 01", and `apply_all` pushed
                // it on every load. `quality_profile` reads this override
                // *before* the Performance "Graphics quality" preset, so a
                // setting nobody touched pinned the viewport at the lowest
                // detail tier and silently won over the visible one: the
                // governor climbed to 21 (`q at max level` x527) while the
                // renderer drew level 1 (`quality level 1.00`, `tier low`
                // x1602). Only an explicit choice overrides the preset now;
                // the default leaves quality to the adaptive governor.
                let explicit = edit_quality_is_explicit(v, &d.default_val(), user_edit);
                rustudio_core::rustudio_settings::set_edit_quality_level(
                    explicit.then_some(v.min(21) as u8),
                );
            }
        }
        ("Studio", "Auto-Recovery Interval (Minutes)") if user_edit => {
            let mins = num("Studio", "Auto-Recovery Interval (Minutes)", 5.0).max(1.0);
            let secs = (mins * 60.0).round() as u64;
            rustudio_core::rustudio_settings::set_autosave_interval_secs(secs);
        }
        ("Studio", "Show Diagnostics Bar") if user_edit => {
            let on = flag("Studio", "Show Diagnostics Bar", false);
            rustudio_core::rustudio_settings::set_perf_overlay_enabled(on);
        }
        ("RenderSettings", "GraphicsMode") if user_edit => {
            if let Some(Val::Enum(v)) = get("RenderSettings", "GraphicsMode") {
                let api = match v {
                    6 => "vulkan",
                    4 => "gl",
                    _ => "auto",
                };
                rustudio_core::rustudio_settings::set_choice("graphics_api", api, "auto");
            }
        }
        ("RenderSettings", "FrameRateManager") if user_edit => {
            if let Some(Val::Enum(v)) = get("RenderSettings", "FrameRateManager") {
                let preset = match v {
                    2 => "high",
                    _ => "automatic",
                };
                rustudio_core::rustudio_settings::set_quality_preset(preset);
            }
        }
        ("Studio", "Script Editor Color Preset") if user_edit => {
            if let Some(Val::Enum(v)) = get("Studio", "Script Editor Color Preset") {
                apply_script_color_preset(v);
            }
        }
        ("Studio", prop) if user_edit && SCRIPT_COLOR_PROPS.contains(&prop) => {
            if let Some(pidx) = index("Studio", "Script Editor Color Preset") {
                let mut s = store().write().unwrap();
                if s.vals[pidx] != Val::Enum(3) {
                    s.vals[pidx] = Val::Enum(3);
                    s.dirty = Some(Instant::now());
                }
            }
        }
        _ => {}
    }
}

fn apply_all() {
    for i in 0..DEFS.len() {
        apply(i, false);
    }
}

// ------------------------------------------------------------------ typed reads (the wired settings)

pub fn num(class: &str, prop: &str, or: f64) -> f64 {
    match get(class, prop) {
        Some(Val::Num(n)) if n.is_finite() => n,
        _ => or,
    }
}

pub fn flag(class: &str, prop: &str, or: bool) -> bool {
    match get(class, prop) {
        Some(Val::Bool(b)) => b,
        _ => or,
    }
}

pub fn color(class: &str, prop: &str, or: Color32) -> Color32 {
    match get(class, prop) {
        Some(Val::Color(c)) => color32(c),
        _ => or,
    }
}

/// A QFont setting's size in egui points (Studio's 10 pt = rustudio's
/// 13 px text, the size the editor used before the setting existed).
pub fn font_px(class: &str, prop: &str) -> f32 {
    match get(class, prop) {
        Some(Val::Font(_, pt)) if pt.is_finite() && pt > 0.0 => (pt as f32 * 1.3).clamp(6.0, 72.0),
        _ => 13.0,
    }
}

pub fn studio(prop: &str, or: f64) -> f64 {
    num("Studio", prop, or)
}

/// Studio Settings > Camera > Camera Speed: fly studs/s (mech::FLY_SPEED at 1.5).
pub fn fly_speed() -> f32 {
    rustudio_core::mech::FLY_BASE_STEP * studio("Camera Speed", rustudio_core::mech::CAMERA_SPEED as f64) as f32 * rustudio_core::mech::FLY_TICK_HZ
}

/// Camera > Shift Speed: the wheel's studs per notch with Shift, and the
/// fly speed factor with Shift.
pub fn camera_shift_speed() -> f32 {
    studio("Camera Shift Speed", rustudio_core::mech::FLY_SHIFT_FACTOR as f64) as f32
}

/// Camera > Scroll Speed: studs per wheel notch.
pub fn camera_scroll_speed() -> f32 {
    studio("Camera Mouse Wheel Speed", rustudio_core::mech::WHEEL_STEP as f64) as f32
}

/// Camera > Scroll Towards Cursor Position.
pub fn camera_zoom_to_mouse() -> bool {
    flag("Studio", "Camera Zoom to Mouse Position", rustudio_core::mech::WHEEL_ZOOM_TO_MOUSE)
}

/// Camera > Pan Speed (a factor, default 1).
pub fn camera_pan_speed() -> f32 {
    studio("Camera Pan Speed", 1.0).max(0.0) as f32
}

/// The Camera page as the camera reads it (camera.rs takes a CameraPrefs:
/// the store is not reachable from the renderer).
pub fn camera_prefs() -> rustudio_render::camera::CameraPrefs {
    rustudio_render::camera::CameraPrefs {
        fly_speed: fly_speed(),
        shift_speed: camera_shift_speed(),
        scroll_speed: camera_scroll_speed(),
        zoom_to_mouse: camera_zoom_to_mouse(),
        pan_speed: camera_pan_speed(),
    }
}

/// Script Editor > Theme: the colours the editor's highlighter uses.
pub struct ScriptColors {
    pub text: Color32,
    pub background: Color32,
    pub keyword: Color32,
    pub builtin: Color32,
    pub string: Color32,
    pub number: Color32,
    pub comment: Color32,
    pub operator: Color32,
}

pub fn script_colors() -> ScriptColors {
    let s = store().read().unwrap();
    let c = |prop: &str| match index("Studio", prop).map(|i| &s.vals[i]) {
        Some(Val::Color(c)) => color32(*c),
        _ => crate::studio_ui::theme::current().text_muted,
    };
    ScriptColors {
        text: c("Text Color"),
        background: c("Background Color"),
        keyword: c("Keyword Color"),
        builtin: c("Built-in Function Color"),
        string: c("String Color"),
        number: c("Number Color"),
        comment: c("Comment Color"),
        operator: c("Operator Color"),
    }
}

/// Selection > Selection Line Thickness (2 = mech::SELECTION_OUTLINE_PX).
pub fn selection_outline_px() -> f32 {
    (rustudio_core::mech::SELECTION_OUTLINE_PX * studio("Selection Line Thickness", 2.0) as f32 / 2.0).clamp(0.0, 32.0)
}

/// Selection > Hover Line Thickness (4 = mech::HOVER_OUTLINE_PX).
pub fn hover_outline_px() -> f32 {
    (rustudio_core::mech::HOVER_OUTLINE_PX * studio("Hover Line Thickness", 4.0) as f32 / 4.0).clamp(0.0, 32.0)
}

/// Studio shows Color3 as floor(c × 255).
fn byte(c: f32) -> u8 {
    (c.clamp(0.0, 1.0) * 255.0 + 1e-4).floor() as u8
}

fn color32(c: [f32; 3]) -> Color32 {
    Color32::from_rgb(byte(c[0]), byte(c[1]), byte(c[2]))
}

// ------------------------------------------------------------------ live values (Diagnostics)

/// Diagnostics' read-only rows: InstanceCount, PlayerCount, DataModel, JobCount.
static LIVE: RwLock<[i64; 4]> = RwLock::new([0, 0, 1, 0]);

pub fn set_live(v: [i64; 4]) {
    *LIVE.write().unwrap() = v;
}

pub fn live(prop: &str) -> Option<i64> {
    let l = *LIVE.read().unwrap();
    Some(match prop {
        "InstanceCount" => l[0],
        "PlayerCount" => l[1],
        "DataModel" => l[2],
        "JobCount" => l[3],
        _ => return None,
    })
}

pub fn version() -> String {
    format!("{} (RForge)", env!("CARGO_PKG_VERSION"))
}

/// What a row shows in its value column.
pub fn shown(d: &Def, v: &Val) -> String {
    match (v, d.kind) {
        (_, Kind::ReadOnly) => match d.prop {
            "RobloxVersion" => version(),
            p => live(p).unwrap_or(0).to_string(),
        },
        (Val::Bool(b), _) => b.to_string(),
        (Val::Num(n), Kind::Int) => format!("{}", n.round() as i64),
        (Val::Num(n), _) => fmt_num(*n),
        (Val::Enum(e), Kind::Enum(_, items)) => {
            items.iter().find(|x| x.1 == *e).map(|x| x.2.to_string()).unwrap_or_else(|| e.to_string())
        }
        (Val::Enum(e), _) => e.to_string(),
        (Val::Color(c), _) => format!("[{}, {}, {}]", byte(c[0]), byte(c[1]), byte(c[2])),
        (Val::Str(s), _) => s.clone(),
        (Val::Font(f, pt), _) => format!("{f} : {}pt, Normal", fmt_num(*pt)),
    }
}

/// Qt's %g-like number: 1.5, 0.2, 15, 0.04.
fn fmt_num(n: f64) -> String {
    let s = format!("{:.6}", n);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_string() }
}

/// Parses what was typed into a row (None: keep the old value).
pub fn parse(d: &Def, text: &str) -> Option<Val> {
    let t = text.trim();
    Some(match d.kind {
        Kind::Int => Val::Num(t.parse::<f64>().ok().filter(|n| n.is_finite())?.round()),
        Kind::Float => Val::Num(t.parse::<f64>().ok().filter(|n| n.is_finite())?),
        Kind::Color => {
            let n: Vec<f32> = t
                .trim_matches(|c| c == '[' || c == ']')
                .split(',')
                .filter_map(|x| x.trim().parse::<f32>().ok())
                .collect();
            if n.len() != 3 {
                return None;
            }
            Val::Color([n[0] / 255.0, n[1] / 255.0, n[2] / 255.0].map(|x| x.clamp(0.0, 1.0)))
        }
        Kind::Str | Kind::Dir => Val::Str(text.to_string()),
        Kind::Font => {
            // "Family : 12pt, Normal" or just a size.
            let (fam, rest) = t.split_once(':').unwrap_or(("", t));
            let pt: f64 = rest.trim().trim_end_matches(", Normal").trim_end_matches("pt").trim().parse().ok()?;
            let fam = if fam.trim().is_empty() { "Fira Mono" } else { fam.trim() };
            Val::Font(fam.to_string(), pt.clamp(1.0, 96.0))
        }
        _ => return None,
    })
}

// ------------------------------------------------------------------ the dialog
//
// The Settings page is full-screen and speaks the onboarding palette (see
// src/welcome.rs): deep indigo ink, Ruppy's periwinkle for everything
// interactive, Epilogue for type. Expert options live behind ⚠ Avanzado.

const ROW_H: f32 = 28.0;
const FONT: f32 = 12.0;

/// Deep indigo ink: the top of the backdrop gradient.
const INK_TOP: Color32 = Color32::from_rgb(0x1b, 0x19, 0x36);
/// Mid ink: the overall mass of the backdrop.
/// Deep ink: the bottom of the backdrop.
const INK_BOT: Color32 = Color32::from_rgb(0x0e, 0x0d, 0x21);
/// Raised surface (cards, tiles).
const CARD: Color32 = Color32::from_rgb(0x21, 0x1f, 0x3c);
/// Raised surface, hovered or selected.
const CARD_HI: Color32 = Color32::from_rgb(0x2a, 0x28, 0x48);
/// Hairline rim on cards and tiles (periwinkle, faint).
const LINE: Color32 = Color32::from_rgba_unmultiplied_const(0xb4, 0xb0, 0xe8, 0x26);
/// Primary text (lavender-tinted near-white).
const TEXT: Color32 = Color32::from_rgb(0xf4, 0xf2, 0xfb);
/// Secondary text (lavender, never neutral gray).
const MUTED: Color32 = Color32::from_rgb(0xa9, 0xa6, 0xce);
/// Quiet text and captions.
const FAINT: Color32 = Color32::from_rgb(0x7a, 0x77, 0xa6);
/// Ruppy's periwinkle — the one interactive hue in the room.
const ACCENT: Color32 = Color32::from_rgb(0xb9, 0xb5, 0xec);
/// Highlight periwinkle (sparkles, glints).
const ACCENT_HI: Color32 = Color32::from_rgb(0xd9, 0xd6, 0xff);
/// Deep periwinkle (pressed states, gradient ends).
const ACCENT_DEEP: Color32 = Color32::from_rgb(0x8f, 0x8b, 0xd8);
/// Ink on top of an accent fill.
const ON_ACCENT: Color32 = Color32::from_rgb(0x1b, 0x1a, 0x36);
/// Warm warning amber (the advanced-settings warning).
const WARN: Color32 = Color32::from_rgb(0xf2, 0xc1, 0x6d);
/// Soft contact shadow.
const SHADOW: Color32 = Color32::from_rgba_unmultiplied_const(0x05, 0x05, 0x12, 0x8c);

/// The common (non-expert) pages; the DEFS and rustudio sub-page indices are
/// untouched so deep links and the self-test see the same ids as before.
pub const SECTION_GRAPHICS: usize = RUSTUDIO_DEVLOG_PAGE + 1;
pub const SECTION_INTERFACE: usize = RUSTUDIO_DEVLOG_PAGE + 2;
pub const SECTION_CONTROLS: usize = RUSTUDIO_DEVLOG_PAGE + 3;

pub struct Dialog {
    pub open: bool,
    pub page: usize,
    pub search: String,
    /// Collapsed categories (page, category).
    collapsed: std::collections::HashSet<(usize, &'static str)>,
    /// The row being typed into and its text.
    editing: Option<(usize, String)>,
    confirm_reset: bool,
    /// Fill the window (captures, and the only mode now: Settings is
    /// full-screen by design). Kept for the capture tests and callers.
    pub fill: bool,
    /// The dialog's rect last frame (captures, tests).
    pub rect: Option<Rect>,
    /// Scroll the grid here once (captures: "Script Editor/700").
    scroll_to: Option<f32>,
    /// What was clickable last frame and where (the self-test clicks these).
    pub hits: Vec<(Hit, Rect)>,
    /// Scroll this row (DEFS index) into view once, as a person scrolls to
    /// it (the self-test, when the window is too short for the page).
    pub reveal: Option<usize>,
    /// Show Roblox-only Luau `settings()` rows that don't affect rustudio directly.
    pub show_inactive: bool,
    /// The Dev Log page's own state (console filters, active tab).
    dev_log: crate::dev_log_panel::DevLogPanel,
    /// The language picker popup is up.
    lang_open: bool,
    /// When the last preset was applied (the toast plays off this).
    preset_at: Option<Instant>,
    /// Which preset the toast names.
    preset_applied: Option<rustudio_core::rustudio_settings::QualityPreset>,
    /// The preset the compatibility check flagged and the user has not
    /// confirmed yet, with the reason (the warning modal is up).
    preset_warn: Option<(rustudio_core::rustudio_settings::QualityPreset, PresetWarn)>,
    /// The "restart your device session to apply graphics changes" modal is up.
    restart_prompt: Option<rustudio_core::rustudio_settings::QualityPreset>,
    /// The user confirmed "Restart now"; the app polls this after drawing the
    /// window and issues its restart action.
    restart_requested: bool,
    /// Enter animation clock, reset when the screen opens.
    opened_at: Instant,
    /// Per-page fade clock, reset when the section changes.
    page_at: Instant,
    /// True between the first live frame and close (drives opened_at reset).
    was_live: bool,
}

impl Default for Dialog {
    fn default() -> Self {
        Self {
            open: false,
            // The common user lands on Graphics & quality, not on a wall of
            // Expert rows.
            page: SECTION_GRAPHICS,
            search: String::new(),
            collapsed: std::collections::HashSet::new(),
            editing: None,
            confirm_reset: false,
            fill: false,
            rect: None,
            scroll_to: None,
            hits: Vec::new(),
            reveal: None,
            show_inactive: false,
            dev_log: crate::dev_log_panel::DevLogPanel::default(),
            lang_open: false,
            preset_at: None,
            preset_applied: None,
            preset_warn: None,
            restart_prompt: None,
            restart_requested: false,
            opened_at: Instant::now(),
            page_at: Instant::now(),
            was_live: false,
        }
    }
}

// ------------------------------------------------------------------ shared paint helpers

/// Deterministic star field (no randomness: the same sky every frame).
fn star_hash(i: u32, salt: u32) -> f32 {
    let mut x = (i + 1).wrapping_mul(2654435761) ^ salt.wrapping_mul(40503);
    x ^= x >> 13;
    x = x.wrapping_mul(1274126177);
    x ^= x >> 16;
    (x as f32 / u32::MAX as f32).clamp(0.0, 1.0)
}

fn paint_backdrop(p: &egui::Painter, r: Rect, elapsed: f32, anim: bool) {
    crate::motion::gradient(p, r, INK_TOP, INK_BOT, false);
    // Two crowns of light: periwinkle from the top-right, deep periwinkle
    // bleeding in from below-left. Breathing is slow and only when animating.
    let breathe = if anim { 0.13 + 0.03 * (elapsed * 0.45).sin() } else { 0.13 };
    crate::motion::radial_glow(p, Pos2::new(r.max.x - r.width() * 0.20, r.min.y + r.height() * 0.10), r.height() * 0.72, ACCENT, breathe);
    crate::motion::radial_glow(p, Pos2::new(r.min.x + r.width() * 0.12, r.max.y + r.height() * 0.28), r.height() * 0.62, ACCENT_DEEP, 0.10);
    for i in 0..26u32 {
        let x = star_hash(i, 1) * r.width();
        let y = star_hash(i, 2) * r.height() * 0.66;
        let rad = 0.6 + star_hash(i, 3) * 1.4;
        let a = (0.10 + 0.30 * star_hash(i, 4) * 255.0) as u8;
        p.circle_filled(Pos2::new(r.min.x + x, r.min.y + y), rad, Color32::from_rgba_unmultiplied(0xd9, 0xd6, 0xff, a));
    }
    // A ring rolling out on entry — RForge starting, not a dialog appearing.
    if anim && elapsed < 0.9 {
        let bt = crate::motion::ease_out(crate::motion::progress(elapsed, 0.9));
        let max_r = r.width().hypot(r.height()) * 0.55;
        let alpha = (1.0 - bt) * (1.0 - bt) * 0.4;
        if alpha > 0.02 {
            p.circle_stroke(
                r.center(),
                (bt * max_r).max(1.0),
                egui::Stroke::new(3.0 + 14.0 * (1.0 - bt), crate::motion::fade(ACCENT_HI, alpha)),
            );
        }
    }
}

/// A quiet round icon button (header actions).
fn icon_button(ui: &mut egui::Ui, r: Rect, id: &str, icon: &str, tint: Color32) -> bool {
    let id = egui::Id::new(id);
    let resp = ui.interact(r, id, Sense::click());
    let hover = crate::motion::hover(ui.ctx(), id.with("hov"), resp.hovered());
    let press = crate::motion::press(ui.ctx(), id.with("prs"), resp.is_pointer_button_down_on());
    let rr = crate::motion::scale_about(r, crate::motion::press_scale(press), r.center());
    let p = ui.painter().clone();
    p.rect_filled(rr, egui::CornerRadius::same(20), crate::motion::mix(CARD, CARD_HI, hover));
    p.rect_stroke(
        rr,
        egui::CornerRadius::same(20),
        egui::Stroke::new(1.0, crate::motion::mix(LINE, ACCENT, hover * 0.65)),
        egui::StrokeKind::Inside,
    );
    crate::plush::paint(
        &p,
        Rect::from_center_size(rr.center(), Vec2::splat(20.0)),
        icon,
        crate::motion::mix(tint, ACCENT_HI, hover),
    );
    resp.clicked()
}

/// One entry in the left rail. Returns true when clicked. `badge` draws the
/// amber "!" that marks the un-acknowledged advanced section.
fn rail_button(
    ui: &mut egui::Ui,
    rail: Rect,
    y: f32,
    item_h: f32,
    labeled: bool,
    key: &str,
    icon: &str,
    label: &str,
    selected: bool,
    badge: bool,
) -> bool {
    let r = Rect::from_min_size(Pos2::new(rail.min.x, y), Vec2::new(rail.width(), item_h));
    let id = egui::Id::new(("rail_btn", key));
    let resp = ui.interact(r, id, Sense::click());
    let hover = crate::motion::hover(ui.ctx(), id.with("hov"), resp.hovered());
    let p = ui.painter().clone();
    let radius = egui::CornerRadius::same(15);
    if selected {
        p.rect_filled(r, radius, ACCENT);
        // Top inner highlight — the plate catches the light.
        p.line_segment(
            [Pos2::new(r.min.x + 14.0, r.min.y + 1.5), Pos2::new(r.max.x - 14.0, r.min.y + 1.5)],
            egui::Stroke::new(1.5, Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 0x55)),
        );
    } else if hover > 0.02 {
        p.rect_filled(r, radius, crate::motion::fade(CARD_HI, 0.25 + 0.75 * hover));
    }
    let ink = if selected { ON_ACCENT } else { crate::motion::mix(MUTED, TEXT, hover) };
    if labeled {
        let icon_r = Rect::from_center_size(Pos2::new(r.min.x + 27.0, r.center().y), Vec2::splat(22.0));
        crate::plush::paint(&p, icon_r, icon, ink);
        p.text(
            Pos2::new(r.min.x + 47.0, r.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            crate::display::semibold(13.5),
            ink,
        );
        if badge {
            let d = Rect::from_center_size(Pos2::new(r.max.x - 18.0, r.center().y), Vec2::splat(19.0));
            p.circle_filled(d.center(), 9.5, WARN);
            p.text(d.center(), egui::Align2::CENTER_CENTER, "!", crate::display::extrabold(11.0), ON_ACCENT);
        }
    } else {
        let icon_r = Rect::from_center_size(Pos2::new(r.center().x, r.center().y - 8.0), Vec2::splat(23.0));
        crate::plush::paint(&p, icon_r, icon, ink);
        p.text(
            Pos2::new(r.center().x, r.max.y - 15.0),
            egui::Align2::CENTER_CENTER,
            label,
            crate::display::semibold(8.5),
            ink,
        );
        if badge {
            let d = Rect::from_center_size(Pos2::new(r.max.x - 14.0, r.min.y + 13.0), Vec2::splat(15.0));
            p.circle_filled(d.center(), 7.5, WARN);
            p.text(d.center(), egui::Align2::CENTER_CENTER, "!", crate::display::extrabold(9.0), ON_ACCENT);
        }
    }
    resp.clicked()
}

/// The big, unmistakable switch: 54×32, periwinkle when on.
fn paint_switch(ui: &mut egui::Ui, track: Rect, on: bool, id: egui::Id) {
    let p = ui.painter().clone();
    let t = crate::motion::flip(ui.ctx(), id.with("flip"), on, crate::motion::PRESS);
    let radius = (track.height() * 0.5) as u8;
    p.rect_filled(track, egui::CornerRadius::same(radius), crate::motion::mix(CARD_HI, ACCENT, t));
    p.rect_stroke(
        track,
        egui::CornerRadius::same(radius),
        egui::Stroke::new(1.0, crate::motion::mix(FAINT, ACCENT_HI, t)),
        egui::StrokeKind::Inside,
    );
    let knob_x = egui::lerp((track.min.x + 18.0)..=(track.max.x - 18.0), t);
    let knob = Rect::from_center_size(Pos2::new(knob_x, track.center().y), Vec2::splat(23.0));
    p.rect_filled(knob, egui::CornerRadius::same(12), TEXT);
}

/// A 64-point settings row: icon disc, title, caption, switch. The whole row
/// toggles, for thumbs.
fn toggle_row(ui: &mut egui::Ui, key: &str, icon: &str, title: &str, caption: &str, on: bool) -> bool {
    let w = ui.available_width();
    let h = 64.0;
    let (r0, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let id = egui::Id::new(("toggle_row", key));
    let hover = crate::motion::hover(ui.ctx(), id.with("hov"), resp.hovered());
    let press = crate::motion::press(ui.ctx(), id.with("prs"), resp.is_pointer_button_down_on());
    let r = crate::motion::scale_about(r0, crate::motion::press_scale(press), r0.center());
    let p = ui.painter().clone();
    p.rect_filled(r, egui::CornerRadius::same(16), crate::motion::mix(CARD, CARD_HI, hover));
    p.rect_stroke(r, egui::CornerRadius::same(16), egui::Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
    let disc = Rect::from_center_size(Pos2::new(r.min.x + 32.0, r.center().y), Vec2::splat(40.0));
    p.circle_filled(disc.center(), 20.0, if on { crate::motion::mix(ACCENT_DEEP, ACCENT, 0.35 + 0.4 * hover) } else { CARD_HI });
    crate::plush::paint(&p, disc.shrink(9.0), icon, if on { ON_ACCENT } else { ACCENT });
    let text_x = disc.max.x + 12.0;
    p.text(
        Pos2::new(text_x, r.min.y + 21.0),
        egui::Align2::LEFT_CENTER,
        title,
        crate::display::semibold(13.0),
        TEXT,
    );
    if !caption.is_empty() {
        let mut job = egui::text::LayoutJob {
            wrap: egui::text::TextWrapping::wrap_at_width((r.max.x - text_x - 88.0).max(60.0)),
            ..Default::default()
        };
        job.append(
            caption,
            0.0,
            egui::TextFormat { font_id: crate::display::medium(9.5), color: MUTED, ..Default::default() },
        );
        let g = ui.fonts_mut(|f| f.layout_job(job));
        p.galley(Pos2::new(text_x, r.min.y + 33.0), g, MUTED);
    }
    let track = Rect::from_center_size(Pos2::new(r.max.x - 36.0, r.center().y), Vec2::new(54.0, 31.0));
    paint_switch(ui, track, on, id);
    resp.clicked()
}

/// Section eyebrow (small caps periwinkle label).
fn section_label(ui: &mut egui::Ui, text: &str) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0), Sense::hover());
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &text.to_uppercase(),
        0.0,
        egui::TextFormat {
            font_id: crate::display::bold(10.0),
            color: FAINT,
            extra_letter_spacing: 1.5,
            ..Default::default()
        },
    );
    let g = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(Pos2::new(r.min.x + 2.0, r.center().y - g.size().y * 0.5), g, FAINT);
}

/// The 5 graphics presets, in the order the Graphics page shows them.
struct PresetCard {
    preset: rustudio_core::rustudio_settings::QualityPreset,
    icon: &'static str,
    name_key: &'static str,
    desc_key: &'static str,
    recommended: bool,
}

const PRESET_CARDS: &[PresetCard] = &[
    PresetCard { preset: rustudio_core::rustudio_settings::QualityPreset::Intelligent, icon: "sparkles", name_key: "Intelligent", desc_key: "Adaptive quality that reads your device and your place", recommended: true },
    PresetCard { preset: rustudio_core::rustudio_settings::QualityPreset::High, icon: "bolt", name_key: "High", desc_key: "Everything on — best on powerful PCs and tablets", recommended: false },
    PresetCard { preset: rustudio_core::rustudio_settings::QualityPreset::Medium, icon: "scale", name_key: "Medium", desc_key: "A balance of detail and frame rate", recommended: false },
    PresetCard { preset: rustudio_core::rustudio_settings::QualityPreset::Low, icon: "leaf", name_key: "Low", desc_key: "Smooth on modest phones, lighter textures", recommended: false },
    PresetCard { preset: rustudio_core::rustudio_settings::QualityPreset::UltraLow, icon: "rocket", name_key: "Ultra Low", desc_key: "Maximum FPS — textures, shadows and effects drop hard", recommended: false },
];

/// Why the compatibility check flagged a preset. `WeakGpu`: the device was
/// classified as limited at startup (driver-reported class — software
/// adapter, OpenGL ES, PowerVR, pre-Skylake Intel, downlevel limits).
/// `AtLimit`: the live frame-time telemetry the governor already collects
/// says the device is holding reduced 3D resolution or a lowered automatic
/// level to keep frame rate.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PresetWarn {
    WeakGpu,
    AtLimit,
}

/// The compatibility reading for `p`: `None` when the device should be fine,
/// otherwise the reason to show. Reads only atomics the app maintains every
/// frame anyway (`bench::governor_gauges`) plus the weak-GPU flag set once at
/// startup — two cheap loads, once per tap, never per frame. Intelligent and
/// the low presets never warn (they take load off, or adapt).
fn preset_compat_warning(p: rustudio_core::rustudio_settings::QualityPreset) -> Option<PresetWarn> {
    use rustudio_core::rustudio_settings::QualityPreset;
    // The 21-level the preset would pin (game_view's quality_profile mapping).
    let fixed = match p {
        QualityPreset::Intelligent | QualityPreset::UltraLow | QualityPreset::Low => return None,
        QualityPreset::Medium => 10,
        QualityPreset::High => 21,
    };
    if rustudio_core::rustudio_settings::weak_gpu() {
        return Some(PresetWarn::WeakGpu);
    }
    if let Some((level, res)) = rustudio_core::bench::governor_gauges() {
        // level 0 = the governor is not driving (fixed pin); judge by scale.
        let under_level = level > 0 && level < fixed;
        if under_level || res < 100 {
            return Some(PresetWarn::AtLimit);
        }
    }
    None
}

const SENSITIVITIES: &[(&str, &str)] = &[
    ("0.5x", "0.5x"),
    ("0.75x", "0.75x"),
    ("1.0x", "1.0x"),
    ("1.25x", "1.25x"),
    ("1.5x", "1.5x"),
    ("2.0x", "2.0x"),
];

/// A centered single-column scroller, phone-first.
fn column(ui: &mut egui::Ui, max_w: f32, f: impl FnOnce(&mut egui::Ui)) {
    let avail = ui.available_rect_before_wrap();
    let w = avail.width().min(max_w);
    let col = Rect::from_min_size(Pos2::new(avail.center().x - w * 0.5, avail.min.y), Vec2::new(w, avail.height()));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(col).layout(egui::Layout::top_down(egui::Align::Min)));
    child.set_clip_rect(col);
    f(&mut child);
}

/// One preset card on the Graphics page. True when tapped.
fn preset_card(ui: &mut egui::Ui, def: &PresetCard, selected: bool, w: f32) -> bool {
    use rustudio_core::i18n::t;
    let h = 84.0;
    let (r0, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let id = egui::Id::new(("preset_card", def.name_key));
    let anim = crate::motion::enabled();
    let hover = crate::motion::hover(ui.ctx(), id.with("hov"), resp.hovered());
    let press = crate::motion::press(ui.ctx(), id.with("prs"), resp.is_pointer_button_down_on());
    let r = crate::motion::scale_about(crate::motion::lift(r0, hover, 2.5), crate::motion::press_scale(press), r0.center());
    let p = ui.painter().clone();
    if hover > 0.02 || selected {
        p.rect_filled(r.translate(Vec2::new(0.0, 3.0)), egui::CornerRadius::same(18), SHADOW);
    }
    let fill = if selected { crate::motion::mix(CARD, ACCENT_DEEP, 0.30) } else { crate::motion::mix(CARD, CARD_HI, hover) };
    p.rect_filled(r, egui::CornerRadius::same(18), fill);
    p.rect_stroke(
        r,
        egui::CornerRadius::same(18),
        if selected { egui::Stroke::new(2.0, ACCENT) } else { egui::Stroke::new(1.0, LINE) },
        egui::StrokeKind::Inside,
    );
    let disc = Rect::from_center_size(Pos2::new(r.min.x + 40.0, r.center().y), Vec2::splat(54.0));
    p.circle_filled(disc.center(), 27.0, if selected { ACCENT } else { CARD_HI });
    crate::plush::paint(&p, disc.shrink(13.0), def.icon, if selected { ON_ACCENT } else { ACCENT });
    let tx = disc.max.x + 13.0;
    let name = t(def.name_key).into_owned();
    let name_font = crate::display::semibold(16.0);
    let name_w = ui.fonts_mut(|f| f.layout_no_wrap(name.clone(), name_font.clone(), TEXT).size().x);
    let name_y = r.min.y + 23.0;
    p.text(Pos2::new(tx, name_y), egui::Align2::LEFT_CENTER, name, name_font, TEXT);
    if def.recommended {
        let rt = t("Recommended").into_owned();
        let rfont = crate::display::extrabold(8.0);
        let rtw = ui.fonts_mut(|f| f.layout_no_wrap(rt.clone(), rfont.clone(), ACCENT_HI).size().x);
        let pill = Rect::from_min_size(Pos2::new(tx + name_w + 9.0, name_y - 8.5), Vec2::new(rtw + 12.0, 17.0));
        p.rect_filled(pill, egui::CornerRadius::same(9), Color32::from_rgba_unmultiplied(0xb9, 0xb5, 0xec, 0x24));
        p.text(pill.center(), egui::Align2::CENTER_CENTER, rt, rfont, ACCENT_HI);
    }
    let desc = t(def.desc_key).into_owned();
    let mut job = egui::text::LayoutJob {
        wrap: egui::text::TextWrapping::wrap_at_width((r.max.x - tx - 64.0).max(80.0)),
        ..Default::default()
    };
    job.append(
        &desc,
        0.0,
        egui::TextFormat { font_id: crate::display::medium(10.5), color: MUTED, ..Default::default() },
    );
    let g = ui.fonts_mut(|f| f.layout_job(job));
    p.galley(Pos2::new(tx, r.min.y + 34.0), g, MUTED);
    // Radio, springing in when selected.
    let radio = Rect::from_center_size(Pos2::new(r.max.x - 27.0, r.center().y), Vec2::splat(26.0));
    if selected {
        let chk_t = if anim { crate::motion::spring_value(ui.ctx(), id.with("chk"), true, 0.45) } else { 1.0 };
        p.circle_filled(radio.center(), 13.0, ACCENT);
        crate::plush::paint(&p, Rect::from_center_size(radio.center(), Vec2::splat(15.0 * chk_t.clamp(0.15, 1.3))), "check", ON_ACCENT);
    } else {
        p.circle_stroke(radio.center(), 10.5, egui::Stroke::new(1.5, FAINT));
    }
    resp.clicked()
}

/// One theme mini-card (the Interface page's swatch cards).
fn theme_mini_card(
    ui: &mut egui::Ui,
    id: &'static str,
    name: &'static str,
    badge: Option<&'static str>,
    pal: &crate::studio_ui::theme::ThemePalette,
    selected: bool,
    w: f32,
    h: f32,
) -> bool {
    use rustudio_core::i18n::t;
    let (r0, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let id = egui::Id::new(("theme_mini", id));
    let hover = crate::motion::hover(ui.ctx(), id.with("hov"), resp.hovered());
    let r = crate::motion::lift(r0, hover, 2.5);
    let p = ui.painter().clone();
    p.rect_filled(r, egui::CornerRadius::same(16), CARD);
    // A mini window preview, drawn from the palette itself.
    let pv = Rect::from_min_max(Pos2::new(r.min.x + 8.0, r.min.y + 8.0), Pos2::new(r.max.x - 8.0, r.min.y + 54.0));
    p.rect_filled(pv, egui::CornerRadius::same(10), pal.canvas);
    let bar = Rect::from_min_max(pv.min, Pos2::new(pv.max.x, pv.min.y + 11.0));
    p.rect_filled(bar, egui::CornerRadius { nw: 10, ne: 10, sw: 0, se: 0 }, pal.panel);
    for (i, c) in [pal.accent, pal.accent_secondary, pal.text].iter().enumerate() {
        p.circle_filled(Pos2::new(pv.min.x + 10.0 + i as f32 * 9.0, bar.center().y), 2.6, *c);
    }
    p.rect_filled(Rect::from_min_size(Pos2::new(pv.min.x + 8.0, pv.min.y + 17.0), Vec2::new(26.0, 10.0)), egui::CornerRadius::same(3), pal.accent);
    p.rect_filled(Rect::from_min_size(Pos2::new(pv.min.x + 8.0, pv.min.y + 32.0), Vec2::new(52.0, 5.0)), egui::CornerRadius::same(2), pal.text.gamma_multiply(0.85));
    p.rect_filled(Rect::from_min_size(Pos2::new(pv.min.x + 8.0, pv.min.y + 41.0), Vec2::new(38.0, 5.0)), egui::CornerRadius::same(2), pal.text.gamma_multiply(0.55));
    let ny = r.max.y - 15.0;
    p.text(Pos2::new(r.min.x + 12.0, ny), egui::Align2::LEFT_CENTER, t(name), crate::display::semibold(11.5), TEXT);
    if let Some(b) = badge {
        let font = crate::display::extrabold(8.0);
        let tw = ui.fonts_mut(|f| f.layout_no_wrap(b.to_string(), font.clone(), pal.canvas).size().x);
        let br = Rect::from_min_size(Pos2::new(r.max.x - 10.0 - tw - 10.0, ny - 8.0), Vec2::new(tw + 10.0, 16.0));
        p.rect_filled(br, egui::CornerRadius::same(8), pal.accent_secondary);
        p.text(br.center(), egui::Align2::CENTER_CENTER, b, font, pal.canvas);
    }
    if selected {
        p.rect_stroke(r, egui::CornerRadius::same(16), egui::Stroke::new(2.0, ACCENT), egui::StrokeKind::Inside);
        let cr = Rect::from_center_size(Pos2::new(r.max.x - 7.0, r.min.y + 7.0), Vec2::splat(20.0));
        p.circle_filled(cr.center(), 10.0, ACCENT);
        crate::plush::paint(&p, cr.shrink(4.5), "check", ON_ACCENT);
    } else {
        p.rect_stroke(r, egui::CornerRadius::same(16), egui::Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
    }
    resp.clicked()
}

/// The UI-scale track: five cells, one gesture.
fn segmented5(ui: &mut egui::Ui, items: [&str; 5], selected: usize, mut on_pick: impl FnMut(usize)) {
    let h = 52.0;
    let (track, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(track, egui::CornerRadius::same(15), INK_BOT);
    p.rect_stroke(track, egui::CornerRadius::same(15), egui::Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
    let gap = 5.0;
    let pw = (track.width() - gap * 6.0) / 5.0;
    for (i, label) in items.iter().enumerate() {
        let cell = Rect::from_min_size(
            Pos2::new(track.min.x + gap + i as f32 * (pw + gap), track.min.y + gap),
            Vec2::new(pw, h - gap * 2.0),
        );
        let id = egui::Id::new(("settings_scale_seg", i));
        let resp = ui.interact(cell, id, Sense::click());
        let on = selected == i;
        let hover = crate::motion::hover(ui.ctx(), id.with("hov"), resp.hovered());
        let fill_t = crate::motion::spring_value(ui.ctx(), id.with("fill"), on, 0.32);
        if fill_t > 0.02 {
            p.rect_filled(cell, egui::CornerRadius::same(11), crate::motion::fade(ACCENT, fill_t));
        } else if hover > 0.02 {
            p.rect_filled(cell, egui::CornerRadius::same(11), crate::motion::fade(CARD_HI, hover));
        }
        let ink = if fill_t > 0.5 { ON_ACCENT } else { MUTED };
        p.text(cell.center(), egui::Align2::CENTER_CENTER, *label, crate::display::bold(13.0), ink);
        if resp.clicked() {
            on_pick(i);
        }
    }
}

/// Quiet bordered action for the warning popup ("Go back").
fn ghost_button_warn(ui: &mut egui::Ui, label: &str, w: f32) -> bool {
    let h = 50.0;
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let hover = crate::motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
    let p = ui.painter().clone();
    if hover > 0.02 {
        p.rect_filled(r, egui::CornerRadius::same(16), crate::motion::fade(CARD_HI, hover));
    }
    p.rect_stroke(r, egui::CornerRadius::same(16), egui::Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
    p.text(r.center(), egui::Align2::CENTER_CENTER, label, crate::display::semibold(13.0), crate::motion::mix(MUTED, TEXT, hover));
    resp.clicked()
}

/// The one loud thing in the warning popup ("I understand, continue").
fn warn_accent_button(ui: &mut egui::Ui, label: &str, w: f32) -> bool {
    let h = 50.0;
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let press = crate::motion::press(ui.ctx(), resp.id.with("prs"), resp.is_pointer_button_down_on());
    let rr = crate::motion::scale_about(r, crate::motion::press_scale(press), r.center());
    let hover = crate::motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
    let p = ui.painter().clone();
    p.rect_filled(rr.translate(Vec2::new(0.0, 3.0)), egui::CornerRadius::same(16), SHADOW);
    p.rect_filled(rr, egui::CornerRadius::same(16), crate::motion::mix(ACCENT, ACCENT_HI, hover));
    p.line_segment(
        [Pos2::new(rr.min.x + 12.0, rr.min.y + 1.5), Pos2::new(rr.max.x - 12.0, rr.min.y + 1.5)],
        egui::Stroke::new(1.5, Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 0x55)),
    );
    p.text(rr.center(), egui::Align2::CENTER_CENTER, label, crate::display::bold(13.0), ON_ACCENT);
    resp.clicked()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Page(usize),
    /// A row's value cell (DEFS index).
    Value(usize),
    /// A rustudio option's value cell (rustudio_settings::OPTS index).
    Opt(usize),
    Close,
}

impl Dialog {
    /// Where `h` was drawn last frame.
    pub fn hit(&self, h: Hit) -> Option<Rect> {
        self.hits.iter().find(|(x, _)| *x == h).map(|(_, r)| *r)
    }
}

impl Dialog {
    /// Opens on `page` ("Physics"; "Studio/600": scrolled 600 px down;
    /// "Studio?speed": searching for "speed"; "rustudio", "themes", "performance",
    /// "controls", "plugins", "general"). The common sections are "graphics",
    /// "interface" and "controls"; "advanced" lands on the expert pages.
    /// A programmatic jump only navigates — expert mode itself is gated by the
    /// enable toggle on the Advanced page, never by how we got there.
    pub fn open_at(&mut self, page: &str, fill: bool) {
        self.open = true;
        self.fill = fill;
        self.opened_at = Instant::now();
        self.page_at = Instant::now();
        self.lang_open = false;
        let (page, query) = page.split_once('?').unwrap_or((page, ""));
        self.search = query.to_string();
        let (page, scroll) = page.split_once('/').unwrap_or((page, ""));
        self.scroll_to = scroll.parse().ok();
        if let Some(i) = PAGES.iter().position(|p| p.eq_ignore_ascii_case(page)) {
            self.page = i;
        } else if page.eq_ignore_ascii_case("themes") {
            self.page = RUSTUDIO_THEMES_PAGE;
        } else if page.eq_ignore_ascii_case("devlog") || page.eq_ignore_ascii_case("dev log") {
            self.page = RUSTUDIO_DEVLOG_PAGE;
        } else if page.eq_ignore_ascii_case("performance") {
            self.page = RUSTUDIO_PERF_PAGE;
        } else if page.eq_ignore_ascii_case("controls") || page.eq_ignore_ascii_case("controls & input") {
            self.page = SECTION_CONTROLS;
        } else if page.eq_ignore_ascii_case("plugins") || page.eq_ignore_ascii_case("plugins & tools") {
            self.page = RUSTUDIO_PLUGINS_PAGE;
        } else if page.eq_ignore_ascii_case("general") || page.eq_ignore_ascii_case("general & sync") {
            self.page = RUSTUDIO_GENERAL_PAGE;
        } else if page.eq_ignore_ascii_case(RUSTUDIO_PAGE_NAME) {
            self.page = SECTION_GRAPHICS;
        } else if page.eq_ignore_ascii_case("graphics") || page.eq_ignore_ascii_case("graficos") || page.eq_ignore_ascii_case("presets") {
            self.page = SECTION_GRAPHICS;
        } else if page.eq_ignore_ascii_case("interface") || page.eq_ignore_ascii_case("interfaz") {
            self.page = SECTION_INTERFACE;
        } else if page.eq_ignore_ascii_case("controles") {
            self.page = SECTION_CONTROLS;
        } else if page.eq_ignore_ascii_case("advanced") || page.eq_ignore_ascii_case("avanzado") {
            self.page = 0;
        }
    }

    fn matches(&self, d: &Def) -> bool {
        let q = self.search.trim().to_lowercase();
        if q.is_empty() {
            self.show_inactive || has_effect(d)
        } else {
            d.label.to_lowercase().contains(&q)
        }
    }

    fn matches_opt(&self, o: &rustudio_core::rustudio_settings::Opt) -> bool {
        let q = self.search.trim().to_lowercase();
        q.is_empty()
            || o.cat.to_lowercase().contains(&q)
            || o.label.to_lowercase().contains(&q)
            || RUSTUDIO_PAGE_NAME.contains(&q)
    }

    pub fn ui(&mut self, ctx: &egui::Context) {
        // The dialog fades in and out. `phase` keeps reporting `Closing` for a
        // beat after `open` goes false, which is what lets the exit play.
        let (phase, phase_t) = crate::window_fx::phase(ctx, "studio_settings_dialog", self.open);
        if phase == crate::window_fx::Phase::Absent {
            self.was_live = false;
            rustudio_player::game_view::set_viewport_occluded(ctx, false);
            return;
        }
        let live = phase == crate::window_fx::Phase::Live;
        if live && !self.was_live {
            self.opened_at = Instant::now();
            self.page_at = Instant::now();
        }
        self.was_live = live;
        // Keep the full-screen page above every other Foreground surface for
        // its whole life, exit fade included — a tap on it (or on whatever
        // floats above it) must never drop it beneath the editor UI.
        ctx.move_to_top(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("studio_settings_dialog")));
        let opacity = crate::window_fx::opacity(phase, phase_t);
        // The page is an opaque full-screen surface once its fade finishes.
        // Keep the last Edit scene texture underneath it, but let the world
        // draw through the translucent enter/exit fade and never occlude Play.
        rustudio_player::game_view::set_viewport_occluded(ctx, self.open && opacity >= 0.999);
        let anim = crate::motion::enabled();
        let open_elapsed = self.opened_at.elapsed().as_secs_f32();
        if anim && open_elapsed < 1.15 {
            ctx.request_repaint();
            // The backdrop keeps travelling after window_fx's shorter opacity
            // ramp. It covers the viewport but does not change the 3D world.
            crate::motion::mark_ui_anim(ctx);
        }
        // Sized against the keyboard-free rect, so opening the search field's
        // keyboard cannot shrink the page and leave it shrunk. Full-screen by
        // design — this is a page, not a floating dialog.
        let screen = crate::ui_bounds::window_rect(ctx);
        let mut win = egui::Window::new("Studio Settings")
            .id(egui::Id::new("studio_settings_dialog"))
            .order(egui::Order::Foreground)
            .constrain_to(screen)
            .collapsible(false)
            .title_bar(false)
            .fixed_rect(screen)
            .frame(
                egui::Frame::window(&ctx.global_style())
                    .fill(INK_BOT)
                    .stroke(egui::Stroke::NONE)
                    .inner_margin(egui::Margin::same(0))
                    .corner_radius(egui::CornerRadius::ZERO),
            );
        if !live {
            // No clicks, no drags and no close button while it leaves.
            win = win.interactable(false);
        }
        let mut close = false;
        let resp = win.show(ctx, |ui| {
            if opacity < 1.0 {
                ui.multiply_opacity(opacity);
            }
            close = self.body(ui);
        });
        if let Some(r) = &resp {
            crate::exit_fx::handled(r.response.layer_id);
            if live && !egui::Popup::is_any_open(ctx) {
                ctx.move_to_top(r.response.layer_id);
            }
        }
        self.rect = resp.map(|r| r.response.rect);
        if live && close {
            self.open = false;
            self.editing = None;
            self.lang_open = false;
            self.search.clear();
            flush();
            rustudio_core::rustudio_settings::flush();
        }
    }

    /// The full-screen Settings page; true when the person asked to close it.
    fn body(&mut self, ui: &mut egui::Ui) -> bool {
        use rustudio_core::i18n::t;
        let anim = crate::motion::enabled();
        let open_elapsed = self.opened_at.elapsed().as_secs_f32();
        let page_elapsed = self.page_at.elapsed().as_secs_f32();
        self.hits.clear();
        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());
        let enter = if anim { crate::motion::ease_out(crate::motion::progress(open_elapsed, 0.55)) } else { 1.0 };
        // Tab transition: a 0.34s fade + rise (out-cubic). `progress` already
        // eases; the old extra ease_out double-curved it and 0.28s read as a
        // flicker, not a motion. The clip rect below keeps the rising page
        // from painting over the rail or the header.
        let page_dur = 0.34;
        let page_enter = if anim { crate::motion::progress(page_elapsed, page_dur) } else { 1.0 };
        let page_dy = (1.0 - page_enter) * 22.0;
        if anim && page_elapsed < page_dur + 0.02 {
            ui.ctx().request_repaint();
            crate::motion::mark_ui_anim(ui.ctx());
        }

        let p = ui.painter().clone();
        paint_backdrop(&p, full, open_elapsed, anim);
        let mut close = false;

        // ---------------- header: mark, wordmark, reset, close ----------------
        let header_h = if full.height() < 520.0 { 56.0 } else { 66.0 };
        let header = Rect::from_min_size(full.min, Vec2::new(full.width(), header_h));
        let pop = if anim { crate::motion::spring(crate::motion::progress(open_elapsed, 0.6)) } else { 1.0 };
        let mark_size = 30.0 * (0.82 + 0.18 * pop.min(1.2));
        crate::icons::paint_logo(&p, Rect::from_center_size(Pos2::new(header.min.x + 36.0, header.center().y), Vec2::splat(mark_size)));
        {
            let mut job = egui::text::LayoutJob::default();
            job.append(
                "RFORGE",
                0.0,
                egui::TextFormat {
                    font_id: crate::display::extrabold(8.5),
                    color: ACCENT,
                    extra_letter_spacing: 2.6,
                    ..Default::default()
                },
            );
            let g = ui.fonts_mut(|f| f.layout_job(job));
            p.galley(Pos2::new(header.min.x + 58.0, header.center().y - 17.5), g, ACCENT);
        }
        p.text(
            Pos2::new(header.min.x + 58.0, header.center().y + 2.5),
            egui::Align2::LEFT_CENTER,
            t("Settings"),
            crate::display::extrabold(19.0),
            crate::motion::fade(TEXT, enter),
        );
        let btn = 44.0;
        let x_r = Rect::from_center_size(Pos2::new(header.max.x - 16.0 - btn / 2.0, header.center().y), Vec2::splat(btn));
        let reset_r = Rect::from_center_size(Pos2::new(x_r.min.x - 12.0 - btn / 2.0, header.center().y), Vec2::splat(btn));
        self.hits.push((Hit::Close, x_r));
        if icon_button(ui, reset_r, "studio_settings_reset_btn", "rotate-2", MUTED) {
            self.confirm_reset = true;
        }
        if icon_button(ui, x_r, "studio_settings_close_btn", "x", TEXT) {
            close = true;
        }
        p.hline(full.min.x + 16.0..=full.max.x - 16.0, header.max.y, egui::Stroke::new(1.0, LINE));

        // ---------------- rail ----------------
        let rail_w = if full.width() >= 1080.0 { 224.0 } else if full.width() >= 880.0 { 188.0 } else { 74.0 };
        let labeled = rail_w > 100.0;
        let rail_top = header.max.y + 8.0;
        let rail = Rect::from_min_max(Pos2::new(full.min.x + 10.0, rail_top), Pos2::new(full.min.x + 10.0 + rail_w, full.max.y - 10.0));
        let item_h = if labeled { 52.0 } else { 62.0 };
        let is_devlog = self.page == RUSTUDIO_DEVLOG_PAGE;
        let adv = Self::is_expert_page(self.page);
        let mut ry = rail.min.y;
        let mut next = |ry: &mut f32| {
            let y = *ry;
            *ry += item_h + 5.0;
            y
        };
        if rail_button(ui, rail, next(&mut ry), item_h, labeled, "graphics", "gauge", &t("Graphics"), self.page == SECTION_GRAPHICS, false) {
            self.set_section(SECTION_GRAPHICS);
        }
        if rail_button(ui, rail, next(&mut ry), item_h, labeled, "interface", "palette", &t("Interface"), self.page == SECTION_INTERFACE, false) {
            self.set_section(SECTION_INTERFACE);
        }
        if rail_button(ui, rail, next(&mut ry), item_h, labeled, "controls", "hand-finger", &t("Controls"), self.page == SECTION_CONTROLS, false) {
            self.set_section(SECTION_CONTROLS);
        }
        ry += 9.0;
        p.hline(rail.min.x + 14.0..=rail.max.x - 14.0, ry, egui::Stroke::new(1.0, LINE));
        ry += 9.0;
        let adv_enabled = rustudio_core::rustudio_settings::advanced_settings_enabled();
        if rail_button(ui, rail, next(&mut ry), item_h, labeled, "advanced", "adjustments-alt", &t("Advanced"), adv, !adv_enabled) {
            // The warning lives on the page, right above the enable toggle —
            // navigating is always safe, enabling is the deliberate act.
            self.set_section(0);
        }
        if rail_button(ui, rail, next(&mut ry), item_h, labeled, "devlog", "terminal", &t("Dev Log"), is_devlog, false) {
            self.set_section(RUSTUDIO_DEVLOG_PAGE);
        }

        // ---------------- content ----------------
        let content = Rect::from_min_max(Pos2::new(rail.max.x + 10.0, rail_top), Pos2::new(full.max.x - 10.0, full.max.y - 10.0));
        let slide = content.translate(Vec2::new(0.0, page_dy));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(slide).layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_clip_rect(content);
        child.multiply_opacity(enter * page_enter);
        match self.page {
            SECTION_GRAPHICS => self.graphics_page(&mut child),
            SECTION_INTERFACE => self.interface_page(&mut child),
            SECTION_CONTROLS => self.controls_page(&mut child),
            RUSTUDIO_DEVLOG_PAGE => {
                section_label(&mut child, &t("Dev Log"));
                child.add_space(4.0);
                self.dev_log.page(&mut child);
            }
            _ => self.advanced_page(&mut child),
        }

        // ---------------- preset toast ----------------
        if let Some(at) = self.preset_at {
            let age = at.elapsed().as_secs_f32();
            if age > 2.6 {
                self.preset_at = None;
                self.preset_applied = None;
            } else {
                let a = if age < 0.16 { age / 0.16 } else if age > 2.05 { ((2.6 - age) / 0.55).clamp(0.0, 1.0) } else { 1.0 };
                let rise = (1.0 - crate::motion::ease_out((age / 0.3).clamp(0.0, 1.0))) * 18.0;
                let name = self
                    .preset_applied
                    .map(|p| t(rustudio_core::rustudio_settings::quality_preset_name_key(p)).into_owned())
                    .unwrap_or_default();
                let text = format!("{} — {}", t("Preset applied"), name);
                let font = crate::display::semibold(13.0);
                let tw = ui.fonts_mut(|f| f.layout_no_wrap(text.clone(), font.clone(), TEXT).size().x);
                let w = (tw + 74.0).min(full.width() - 48.0).max(180.0);
                let r = Rect::from_center_size(Pos2::new(full.center().x, full.max.y - 34.0 + rise), Vec2::new(w, 42.0));
                let p = ui.painter().clone();
                p.rect_filled(r.translate(Vec2::new(0.0, 2.5)), egui::CornerRadius::same(21), SHADOW);
                p.rect_filled(r, egui::CornerRadius::same(21), crate::motion::fade(CARD_HI, a));
                p.rect_stroke(r, egui::CornerRadius::same(21), egui::Stroke::new(1.0, crate::motion::fade(ACCENT, a)), egui::StrokeKind::Inside);
                crate::plush::paint(&p, Rect::from_center_size(Pos2::new(r.min.x + 22.0, r.center().y), Vec2::splat(17.0)), "sparkles", crate::motion::fade(ACCENT_HI, a));
                p.text(Pos2::new(r.min.x + 40.0, r.center().y), egui::Align2::LEFT_CENTER, text, font, crate::motion::fade(TEXT, a));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(40));
            }
        }

        // ---------------- overlays ----------------
        if self.lang_open {
            let mut picked = None;
            let mut dismiss = false;
            crate::ui_bounds::modal(ui.ctx(), egui::Id::new("settings_language")).show(ui.ctx(), |ui| {
                ui.set_width((full.width() - 72.0).min(340.0));
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(t("Language")).font(crate::display::extrabold(16.0)).color(TEXT));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (xr, xresp) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
                        crate::plush::paint(ui.painter(), xr.shrink(5.0), "x", if xresp.hovered() { TEXT } else { MUTED });
                        if xresp.clicked() {
                            dismiss = true;
                        }
                    });
                });
                ui.add_space(4.0);
                let max_h = (full.height() * 0.55).clamp(180.0, 380.0);
                egui::ScrollArea::vertical().max_height(max_h).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    for lang in rustudio_core::i18n::Language::ALL {
                        let selected = rustudio_core::i18n::current() == lang;
                        let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::click());
                        let p = ui.painter().clone();
                        if selected {
                            p.rect_filled(r, egui::CornerRadius::same(12), Color32::from_rgba_unmultiplied(0xb9, 0xb5, 0xec, 0x1c));
                        } else if resp.hovered() {
                            p.rect_filled(r, egui::CornerRadius::same(12), CARD_HI);
                        }
                        p.text(
                            Pos2::new(r.min.x + 14.0, r.center().y),
                            egui::Align2::LEFT_CENTER,
                            lang.native_name(),
                            crate::display::semibold(13.0),
                            TEXT,
                        );
                        if selected {
                            crate::plush::paint(&p, Rect::from_center_size(Pos2::new(r.max.x - 18.0, r.center().y), Vec2::splat(15.0)), "check", ACCENT);
                        }
                        if resp.clicked() {
                            picked = Some(lang);
                        }
                    }
                });
            });
            if let Some(lang) = picked {
                rustudio_core::i18n::set_and_persist(lang);
                self.lang_open = false;
            } else if dismiss {
                self.lang_open = false;
            }
        }
        if self.confirm_reset {
            self.reset_confirm(ui.ctx());
        }
        let warn_shown = self.preset_warn.is_some();
        if warn_shown {
            self.preset_warn_modal(ui.ctx());
        } else if self.restart_prompt.is_some() {
            // Defer the restart prompt one frame past the compatibility
            // warning so the two never stack on screen.
            self.restart_prompt_modal(ui.ctx());
        }
        close
    }

    /// Switches to another section (resets the per-page fade clock).
    pub(crate) fn set_section(&mut self, page: usize) {
        if self.page != page {
            self.page = page;
            self.page_at = Instant::now();
            self.editing = None;
        }
    }

    /// Applies `p`: pins its knobs (persisted immediately by the settings
    /// store), plays the toast, and — when the preset actually changed —
    /// raises the restart-required prompt. Click eligibility (compat check)
    /// is the caller's job.
    fn apply_preset(&mut self, p: rustudio_core::rustudio_settings::QualityPreset) {
        let changed = rustudio_core::rustudio_settings::active_quality_preset() != Some(p);
        rustudio_core::rustudio_settings::apply_quality_preset(p);
        self.preset_applied = Some(p);
        self.preset_at = Some(Instant::now());
        if changed {
            self.restart_prompt = Some(p);
        }
    }

    /// The app polls this after drawing the window; `true` once, when the
    /// user pressed "Restart now" in the graphics-changes prompt.
    pub(crate) fn take_restart_request(&mut self) -> bool {
        std::mem::take(&mut self.restart_requested)
    }

    /// Whether `page` is one of the expert (DEFS / rustudio sub-) pages.
    fn is_expert_page(page: usize) -> bool {
        page != SECTION_GRAPHICS && page != SECTION_INTERFACE && page != SECTION_CONTROLS && page != RUSTUDIO_DEVLOG_PAGE
    }

    // ------------------------------------------------------------------ page: Graphics

    fn graphics_page(&mut self, ui: &mut egui::Ui) {
        use rustudio_core::i18n::t;
        use rustudio_core::rustudio_settings as rs;
        column(ui, 640.0, |ui| {
            egui::ScrollArea::vertical().id_salt("section_graphics").show(ui, |ui| {
                let w = ui.available_width();
                let active = rs::active_quality_preset();
                // Expert mode is on: the preset cards and the overlay switch go
                // read-only (dimmed, clicks ignored) so managed and raw control
                // never fight over the same knobs. The header stays readable.
                let locked = rs::advanced_settings_enabled();
                let lock_opa = ui.opacity();
                ui.add_space(2.0);
                // Eyebrow + active-preset pill, then the title and its sub.
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    section_label(ui, "RForge");
                    if let Some(p) = active {
                        let name = t(rs::quality_preset_name_key(p)).into_owned();
                        let font = crate::display::bold(9.0);
                        let tw = ui.fonts_mut(|f| f.layout_no_wrap(name.clone(), font.clone(), ACCENT_HI).size().x);
                        let (pr, _) = ui.allocate_exact_size(Vec2::new(tw + 30.0, 17.0), Sense::hover());
                        let pp = ui.painter().clone();
                        pp.rect_filled(pr, egui::CornerRadius::same(9), Color32::from_rgba_unmultiplied(0xb9, 0xb5, 0xec, 0x1c));
                        pp.text(Pos2::new(pr.center().x + 5.0, pr.center().y), egui::Align2::CENTER_CENTER, name, font, ACCENT_HI);
                        crate::plush::paint(&pp, Rect::from_center_size(Pos2::new(pr.min.x + 9.0, pr.center().y), Vec2::splat(11.0)), "sparkles", ACCENT);
                    } else {
                        let font = crate::display::bold(9.0);
                        let name = t("Custom").into_owned();
                        let tw = ui.fonts_mut(|f| f.layout_no_wrap(name.clone(), font.clone(), MUTED).size().x);
                        let (pr, _) = ui.allocate_exact_size(Vec2::new(tw + 16.0, 17.0), Sense::hover());
                        ui.painter().rect_filled(pr, egui::CornerRadius::same(9), CARD_HI);
                        ui.painter().text(pr.center(), egui::Align2::CENTER_CENTER, name, font, MUTED);
                    }
                });
                ui.label(egui::RichText::new(t("Graphics")).font(crate::display::extrabold(27.0)).color(TEXT).line_height(Some(30.0)));
                ui.label(egui::RichText::new(t("Pick a preset — RForge handles the rest.")).font(crate::display::medium(11.5)).color(MUTED));
                ui.add_space(12.0);
                if locked {
                    ui.multiply_opacity(0.42);
                }
                for def in PRESET_CARDS {
                    let selected = active == Some(def.preset);
                    if !locked && preset_card(ui, def, selected, w) {
                        match preset_compat_warning(def.preset) {
                            Some(warn) => self.preset_warn = Some((def.preset, warn)),
                            None => self.apply_preset(def.preset),
                        }
                        ui.ctx().request_repaint();
                    } else if locked {
                        // Draw the card dimmed; its click goes nowhere.
                        let _ = preset_card(ui, def, selected, w);
                    }
                    ui.add_space(9.0);
                }
                ui.add_space(2.0);
                if !locked && toggle_row(
                    ui,
                    "perf_overlay",
                    "bolt",
                    &t("Performance overlay"),
                    &t("FPS, frame-time and GPU info, top-left of the viewport"),
                    rs::perf_overlay_enabled(),
                ) {
                    rs::set_perf_overlay_enabled(!rs::perf_overlay_enabled());
                } else if locked {
                    let _ = toggle_row(
                        ui,
                        "perf_overlay",
                        "bolt",
                        &t("Performance overlay"),
                        &t("FPS, frame-time and GPU info, top-left of the viewport"),
                        rs::perf_overlay_enabled(),
                    );
                }
                if locked {
                    ui.set_opacity(lock_opa);
                }
                ui.add_space(14.0);
                if locked {
                    // The locked notice: what is happening and where the switch is.
                    let note = t("Advanced settings are on, and the Graphics page is locked until they are turned off.").into_owned();
                    let nf = crate::display::medium(10.5);
                    let bw = 132.0;
                    let nw = (w - 96.0 - bw - 10.0).max(120.0);
                    let mut job = egui::text::LayoutJob {
                        wrap: egui::text::TextWrapping::wrap_at_width(nw),
                        ..Default::default()
                    };
                    job.append(
                        &note,
                        0.0,
                        egui::TextFormat { font_id: nf, color: MUTED, ..Default::default() },
                    );
                    let g = ui.fonts_mut(|f| f.layout_job(job));
                    let gh = g.size().y;
                    let hh = gh.max(30.0) + 4.0;
                    let (nr, _) = ui.allocate_exact_size(Vec2::new(w, hh), Sense::hover());
                    let p = ui.painter().clone();
                    crate::plush::paint(&p, Rect::from_center_size(Pos2::new(nr.min.x + 12.0, nr.center().y), Vec2::splat(16.0)), "lock", FAINT);
                    p.galley(Pos2::new(nr.min.x + 28.0, nr.center().y - gh / 2.0), g, MUTED);
                    let br = Rect::from_center_size(Pos2::new(nr.max.x - bw / 2.0, nr.center().y), Vec2::new(bw, 30.0));
                    let bresp = ui.interact(br, egui::Id::new("graphics_locked_open_advanced"), Sense::click());
                    let bhov = crate::motion::hover(ui.ctx(), bresp.id.with("hov"), bresp.hovered());
                    p.rect_filled(br, egui::CornerRadius::same(15), crate::motion::fade(CARD_HI, 0.4 + 0.6 * bhov));
                    p.rect_stroke(br, egui::CornerRadius::same(15), egui::Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
                    p.text(br.center(), egui::Align2::CENTER_CENTER, t("Advanced"), crate::display::bold(11.0), TEXT);
                    if bresp.clicked() {
                        self.set_section(0);
                    }
                } else {
                // The quiet exit to the expert room.
                let hint = t("For full control, tap").into_owned();
                ui.horizontal(|ui| {
                    let hf = crate::display::medium(11.0);
                    let hw = ui.fonts_mut(|f| f.layout_no_wrap(hint.clone(), hf.clone(), FAINT).size().x);
                    let bf = crate::display::bold(11.5);
                    let btxt = t("Advanced settings").into_owned();
                    let bw = ui.fonts_mut(|f| f.layout_no_wrap(btxt.clone(), bf.clone(), WARN).size().x) + 56.0;
                    let total = hw + 6.0 + bw;
                    ui.add_space(((w - total) * 0.5).max(0.0));
                    let (hr, _) = ui.allocate_exact_size(Vec2::new(hw, 32.0), Sense::hover());
                    ui.painter().text(Pos2::new(hr.min.x, hr.center().y), egui::Align2::LEFT_CENTER, hint, hf, FAINT);
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(bw, 32.0), Sense::click());
                    let id = resp.id.with("graphics_advanced_hint");
                    let hover = crate::motion::hover(ui.ctx(), id.with("hov"), resp.hovered());
                    let p = ui.painter().clone();
                    p.rect_filled(r, egui::CornerRadius::same(13), crate::motion::fade(WARN, 0.10 + 0.10 * hover));
                    p.rect_stroke(r, egui::CornerRadius::same(13), egui::Stroke::new(1.0, crate::motion::fade(WARN, 0.35 + 0.4 * hover)), egui::StrokeKind::Inside);
                    crate::plush::paint(&p, Rect::from_center_size(Pos2::new(r.min.x + 13.0, r.center().y), Vec2::splat(12.0)), "adjustments-alt", WARN);
                    p.text(Pos2::new(r.min.x + 25.0, r.center().y), egui::Align2::LEFT_CENTER, btxt, bf, WARN);
                    if resp.clicked() {
                        self.set_section(0);
                    }
                });
                }
                ui.add_space(10.0);
            });
        });
    }

    // ------------------------------------------------------------------ page: Interface

    fn interface_page(&mut self, ui: &mut egui::Ui) {
        use rustudio_core::i18n::t;
        use rustudio_core::rustudio_settings as rs;
        column(ui, 640.0, |ui| {
            egui::ScrollArea::vertical().id_salt("section_interface").show(ui, |ui| {
                ui.add_space(2.0);
                section_label(ui, "RForge");
                ui.label(egui::RichText::new(t("Interface")).font(crate::display::extrabold(27.0)).color(TEXT).line_height(Some(30.0)));
                ui.label(egui::RichText::new(t("Theme")).font(crate::display::bold(11.0)).color(ACCENT));
                ui.add_space(6.0);
                // --- Themes (the seasonal one appears in December) ---
                let active_id = crate::studio_ui::theme::active_id();
                let show_christmas = crate::studio_ui::theme::is_christmas_season() || active_id.eq_ignore_ascii_case("christmas");
                let mut builtins: Vec<(&str, &str, Option<&str>, crate::studio_ui::theme::ThemePalette)> = vec![
                    ("creator", "Creator", Some("DEFAULT"), crate::studio_ui::theme::creator_palette()),
                    ("studio", "Studio", None, crate::studio_ui::theme::studio_palette()),
                    ("light", "Light", None, crate::studio_ui::theme::light_palette()),
                    ("dark", "Dark", None, crate::studio_ui::theme::dark_palette()),
                ];
                if show_christmas {
                    let badge = if crate::studio_ui::theme::is_christmas_season() { Some("NEW!") } else { None };
                    builtins.push(("christmas", "Christmas", badge, crate::studio_ui::theme::christmas_palette()));
                }
                let card_w = 118.0;
                let card_h = 96.0;
                let gap = 10.0;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(gap, gap);
                    for (id, name, badge, pal) in builtins {
                        let selected = active_id.eq_ignore_ascii_case(id);
                        if theme_mini_card(ui, id, name, badge, &pal, selected, card_w, card_h) && !selected {
                            crate::studio_ui::theme::set_active(id);
                            crate::studio_ui::theme::apply_to_egui(ui.ctx());
                            clear_theme_status();
                        }
                    }
                    // Bring your own XML, for the person who wants it.
                    let (ir, iresp) = ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::click());
                    let ihov = crate::motion::hover(ui.ctx(), iresp.id.with("hov"), iresp.hovered());
                    let ip = ui.painter().clone();
                    ip.rect_filled(ir, egui::CornerRadius::same(16), crate::motion::mix(CARD, CARD_HI, ihov));
                    ip.rect_stroke(ir, egui::CornerRadius::same(16), egui::Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
                    crate::plush::paint(&ip, Rect::from_center_size(Pos2::new(ir.center().x, ir.center().y - 10.0), Vec2::splat(24.0)), "plus", crate::motion::mix(MUTED, ACCENT_HI, ihov));
                    ip.text(Pos2::new(ir.center().x, ir.center().y + 14.0), egui::Align2::CENTER_CENTER, t("Import XML"), crate::display::semibold(10.5), crate::motion::mix(MUTED, TEXT, ihov));
                    if iresp.clicked() {
                        push_theme_ui_action(ThemeUiAction::ImportXmlTheme);
                    }
                });
                ui.add_space(16.0);
                // --- Interface size: one gesture ---
                section_label(ui, &t("Interface size"));
                ui.add_space(4.0);
                let current = rs::ui_scale();
                // A size that matches no preset highlights none of them: 5
                // means "custom", so the row never claims 100% while the
                // applied scale is something else.
                let selected = match current {
                    None => 0usize,
                    Some(z) if (z - 0.85).abs() <= 0.03 => 1,
                    Some(z) if (z - 1.00).abs() <= 0.03 => 2,
                    Some(z) if (z - 1.25).abs() <= 0.03 => 3,
                    Some(z) if (z - 1.50).abs() <= 0.03 => 4,
                    Some(_) => 5,
                };
                segmented5(ui, ["Auto", "85%", "100%", "125%", "150%"], selected, |i| {
                    let scale = match i {
                        0 => None,
                        1 => Some(0.85),
                        2 => Some(1.0),
                        3 => Some(1.25),
                        _ => Some(1.5),
                    };
                    rs::set_ui_scale(scale);
                });
                // Exact size: drag for a sweep, type for the number the
                // storage accepts (50–200%). Touching either pins the scale
                // (Auto gives way until Auto is tapped again), and the slider
                // reads what is actually applied — Auto's own zoom included.
                ui.add_space(6.0);
                let mut pct = (ui.ctx().zoom_factor() * 100.0).round().clamp(50.0, 200.0);
                ui.horizontal(|ui| {
                    let slide = ui.add(
                        egui::Slider::new(&mut pct, 50.0..=200.0)
                            .step_by(5.0)
                            .suffix("%")
                            .text(t("Custom")),
                    );
                    let typed = ui.add(
                        egui::DragValue::new(&mut pct)
                            .range(50.0..=200.0)
                            .speed(1.0)
                            .suffix("%"),
                    );
                    if slide.changed() || typed.changed() {
                        rs::set_ui_scale(Some((pct / 100.0).clamp(0.50, 2.00)));
                    }
                });
                ui.add_space(16.0);
                // --- Motion & windows ---
                section_label(ui, &t("Interface"));
                ui.add_space(4.0);
                if toggle_row(
                    ui,
                    "ui_animations",
                    "sparkles",
                    &t("Interface animations"),
                    &t("Smooth transitions; an idle screen costs nothing"),
                    rs::ui_animations(),
                ) {
                    rs::set_ui_animations(!rs::ui_animations());
                }
                ui.add_space(8.0);
                if toggle_row(
                    ui,
                    "floating_windows",
                    "layout-grid",
                    &t("Floating tool windows"),
                    &t("Explorer, Properties and more, floating over the viewport"),
                    rs::mobile_floating_windows(),
                ) {
                    rs::set_mobile_floating_windows(!rs::mobile_floating_windows());
                }
                ui.add_space(8.0);
                if toggle_row(
                    ui,
                    "view_selector",
                    "cube",
                    &t("Viewport orientation cube"),
                    &t("The 3D orientation widget, top-right of the viewport"),
                    rs::show_view_selector(),
                ) {
                    rs::set_show_view_selector(!rs::show_view_selector());
                }
                ui.add_space(16.0);
                // --- Language ---
                section_label(ui, &t("Language"));
                ui.add_space(4.0);
                let w = ui.available_width();
                let (r0, resp) = ui.allocate_exact_size(Vec2::new(w, 62.0), Sense::click());
                let hover = crate::motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
                let p = ui.painter().clone();
                p.rect_filled(r0, egui::CornerRadius::same(16), crate::motion::mix(CARD, CARD_HI, hover));
                p.rect_stroke(r0, egui::CornerRadius::same(16), egui::Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
                let disc = Rect::from_center_size(Pos2::new(r0.min.x + 32.0, r0.center().y), Vec2::splat(40.0));
                p.circle_filled(disc.center(), 20.0, CARD_HI);
                crate::plush::paint(&p, disc.shrink(9.0), "globe", ACCENT);
                p.text(Pos2::new(disc.max.x + 12.0, r0.min.y + 21.0), egui::Align2::LEFT_CENTER, t("Language"), crate::display::semibold(13.0), TEXT);
                p.text(Pos2::new(disc.max.x + 12.0, r0.min.y + 41.0), egui::Align2::LEFT_CENTER, rustudio_core::i18n::current().native_name(), crate::display::medium(10.0), MUTED);
                crate::plush::paint(&p, Rect::from_center_size(Pos2::new(r0.max.x - 22.0, r0.center().y), Vec2::splat(16.0)), "chevron-right", crate::motion::mix(MUTED, ACCENT_HI, hover));
                if resp.clicked() {
                    self.lang_open = true;
                }
                ui.add_space(16.0);
                // --- Replay the tour ---
                ui.horizontal(|ui| {
                    let font = crate::display::medium(11.0);
                    let label = t("Repeat the welcome tour").into_owned();
                    let tw = ui.fonts_mut(|f| f.layout_no_wrap(label.clone(), font.clone(), MUTED).size().x);
                    let bw = tw + 44.0;
                    ui.add_space(((ui.available_width() - bw) * 0.5).max(0.0));
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(bw, 34.0), Sense::click());
                    let hov = crate::motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
                    let p = ui.painter().clone();
                    p.rect_filled(r, egui::CornerRadius::same(17), crate::motion::fade(CARD_HI, hov * 0.8));
                    crate::plush::paint(&p, Rect::from_center_size(Pos2::new(r.min.x + 17.0, r.center().y), Vec2::splat(15.0)), "rotate-2", crate::motion::mix(MUTED, ACCENT_HI, hov));
                    p.text(Pos2::new(r.min.x + 30.0, r.center().y), egui::Align2::LEFT_CENTER, label, font, crate::motion::mix(MUTED, TEXT, hov));
                    if resp.clicked() {
                        rustudio_core::rustudio_settings::set_welcome_done(false);
                        rustudio_core::rustudio_settings::request_welcome_replay();
                        self.open = false;
                    }
                });
                ui.add_space(12.0);
            });
        });
    }

    // ------------------------------------------------------------------ page: Controls

    fn controls_page(&mut self, ui: &mut egui::Ui) {
        use rustudio_core::i18n::t;
        use rustudio_core::rustudio_settings as rs;
        column(ui, 640.0, |ui| {
            egui::ScrollArea::vertical().id_salt("section_controls").show(ui, |ui| {
                let master = rs::virtual_mouse_enabled();
                ui.add_space(2.0);
                section_label(ui, "RForge");
                ui.label(egui::RichText::new(t("Controls")).font(crate::display::extrabold(27.0)).color(TEXT).line_height(Some(30.0)));
                ui.add_space(4.0);
                if toggle_row(
                    ui,
                    "virtual_mouse",
                    "pointer",
                    &t("Virtual mouse pointer"),
                    &t("A draggable on-screen touchpad with a virtual cursor"),
                    master,
                ) {
                    rs::set_virtual_mouse_enabled(!master);
                }
                ui.add_space(12.0);
                // The touchpad cluster: dimmed (but visible) while the master
                // switch is off.
                let dim = if master { 1.0 } else { 0.42 };
                // Scope instead of allocate_ui_with_layout: only the height the
                // cluster actually uses is reserved, so the joystick row below
                // keeps its place.
                ui.scope(|mut child| {
                child.multiply_opacity(dim);
                section_label(child, &t("Virtual mouse sensitivity"));
                child.add_space(6.0);
                child.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for &(id, label) in SENSITIVITIES {
                        let sel = rs::virtual_mouse_sensitivity_id() == id;
                        let font = crate::display::bold(12.5);
                        let tw = ui.fonts_mut(|f| f.layout_no_wrap(label.to_string(), font.clone(), TEXT).size().x);
                        let w = (tw + 30.0).max(54.0);
                        let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 38.0), Sense::click());
                        let hov = crate::motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
                        let p = ui.painter().clone();
                        if sel {
                            p.rect_filled(r, egui::CornerRadius::same(19), ACCENT);
                        } else {
                            p.rect_filled(r, egui::CornerRadius::same(19), crate::motion::mix(CARD, CARD_HI, hov));
                            p.rect_stroke(r, egui::CornerRadius::same(19), egui::Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
                        }
                        p.text(r.center(), egui::Align2::CENTER_CENTER, label, font, if sel { ON_ACCENT } else { TEXT });
                        if master && resp.clicked() {
                            rs::set_virtual_mouse_sensitivity(id);
                        }
                    }
                });
                child.add_space(10.0);
                let toggles: [(&str, &str, &str); 5] = [
                    ("vmouse_autohide", "eye-off", "Auto-hide virtual mouse"),
                    ("vmouse_tapclick", "click", "Virtual mouse tap to click"),
                    ("vmouse_doubletap", "hand-finger", "Virtual mouse double-tap drag"),
                    ("vmouse_twormb", "pointer-2", "Virtual mouse two-finger right-click"),
                    ("vmouse_natural", "arrows-up-down", "Virtual mouse natural scrolling"),
                ];
                let captions: [&str; 5] = [
                    "Hides the touchpad while a real mouse or keyboard is active",
                    "Single-finger tap sends a left click",
                    "Tap, then press and hold to drag with the left mouse button",
                    "Tap with two fingers to send a right click",
                    "Reverses two-finger scroll direction",
                ];
                let getters: [fn() -> bool; 5] = [
                    rs::virtual_mouse_auto_hide,
                    rs::virtual_mouse_tap_click,
                    rs::virtual_mouse_double_tap_drag,
                    rs::virtual_mouse_two_finger_rmb,
                    rs::virtual_mouse_natural_scroll,
                ];
                let setters: [fn(bool); 5] = [
                    rs::set_virtual_mouse_auto_hide,
                    rs::set_virtual_mouse_tap_click,
                    rs::set_virtual_mouse_double_tap_drag,
                    rs::set_virtual_mouse_two_finger_rmb,
                    rs::set_virtual_mouse_natural_scroll,
                ];
                for (i, (key, icon, title)) in toggles.iter().enumerate() {
                    let on = getters[i]();
                    if master && toggle_row(&mut child, key, icon, &t(title), &t(captions[i]), on) {
                        setters[i](!on);
                    } else if !master {
                        let _ = toggle_row(&mut child, key, icon, &t(title), &t(captions[i]), on);
                    }
                    child.add_space(7.0);
                }
                // Opacity, as a − / + stepper (no drag precision needed on glass).
                let pct = rs::virtual_mouse_opacity_pct();
                let ow = child.available_width();
                let (or_, _) = child.allocate_exact_size(Vec2::new(ow, 60.0), Sense::hover());
                let op = child.painter().clone();
                op.rect_filled(or_, egui::CornerRadius::same(16), CARD);
                op.rect_stroke(or_, egui::CornerRadius::same(16), egui::Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
                op.text(
                    Pos2::new(or_.min.x + 16.0, or_.min.y + 19.0),
                    egui::Align2::LEFT_CENTER,
                    t("Virtual mouse opacity"),
                    crate::display::semibold(13.0),
                    TEXT,
                );
                op.text(
                    Pos2::new(or_.min.x + 16.0, or_.min.y + 39.0),
                    egui::Align2::LEFT_CENTER,
                    format!("{pct}%"),
                    crate::display::medium(10.5),
                    MUTED,
                );
                let btn = 40.0;
                let plus_r = Rect::from_center_size(Pos2::new(or_.max.x - 18.0 - btn / 2.0, or_.center().y), Vec2::splat(btn));
                let minus_r = Rect::from_center_size(Pos2::new(plus_r.min.x - 10.0 - btn, or_.center().y), Vec2::splat(btn));
                let minus = icon_button(&mut child, minus_r, "vmouse_opacity_minus", "minus", MUTED);
                let plus = icon_button(&mut child, plus_r, "vmouse_opacity_plus", "plus", MUTED);
                if master {
                    if minus && pct > 25 {
                        rs::set_virtual_mouse_opacity_pct(pct.saturating_sub(5).max(25));
                    }
                    if plus && pct < 100 {
                        rs::set_virtual_mouse_opacity_pct((pct + 5).min(100));
                    }
                }
                });
                ui.add_space(14.0);
                // Joystick — the other thumb.
                if toggle_row(
                    ui,
                    "editor_joystick",
                    "hand-finger",
                    &t("On-screen movement joystick"),
                    &t("A left-side touch thumbstick to steer the camera"),
                    rs::joystick_enabled(),
                ) {
                    rs::set_joystick_enabled(!rs::joystick_enabled());
                }
                ui.add_space(12.0);
                // Reset the touchpad layout.
                ui.horizontal(|ui| {
                    let font = crate::display::medium(11.0);
                    let label = t("Reset Position & Size").into_owned();
                    let tw = ui.fonts_mut(|f| f.layout_no_wrap(label.clone(), font.clone(), MUTED).size().x);
                    let bw = tw + 44.0;
                    ui.add_space(((ui.available_width() - bw) * 0.5).max(0.0));
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(bw, 34.0), Sense::click());
                    let hov = crate::motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
                    let p = ui.painter().clone();
                    p.rect_filled(r, egui::CornerRadius::same(17), crate::motion::fade(CARD_HI, hov * 0.8));
                    crate::plush::paint(&p, Rect::from_center_size(Pos2::new(r.min.x + 17.0, r.center().y), Vec2::splat(15.0)), "rotate-2", crate::motion::mix(MUTED, ACCENT_HI, hov));
                    p.text(Pos2::new(r.min.x + 30.0, r.center().y), egui::Align2::LEFT_CENTER, label, font, crate::motion::mix(MUTED, TEXT, hov));
                    if resp.clicked() {
                        rs::request_virtual_mouse_reset();
                    }
                });
                ui.add_space(12.0);
            });
        });
    }

    // ------------------------------------------------------------------ page: Advanced (the expert room)

    fn advanced_page(&mut self, ui: &mut egui::Ui) {
        use rustudio_core::i18n::t;
        use rustudio_core::rustudio_settings as rs;
        let w = ui.available_width();
        // --- The standing warning: what this room is ---
        let wide_banner = w >= 600.0;
        let banner_h = if wide_banner { 76.0 } else { 134.0 };
        let (br, _) = ui.allocate_exact_size(Vec2::new(w, banner_h), Sense::hover());
        let p = ui.painter().clone();
        let warn_fill = Color32::from_rgba_unmultiplied(0xf2, 0xc1, 0x6d, 0x12);
        let warn_line = Color32::from_rgba_unmultiplied(0xf2, 0xc1, 0x6d, 0x45);
        p.rect_filled(br, egui::CornerRadius::same(14), warn_fill);
        p.rect_stroke(br, egui::CornerRadius::same(14), egui::Stroke::new(1.0, warn_line), egui::StrokeKind::Inside);
        let icon_y = if wide_banner { br.center().y } else { br.min.y + 30.0 };
        let ic = Rect::from_center_size(Pos2::new(br.min.x + 30.0, icon_y), Vec2::splat(38.0));
        p.circle_filled(ic.center(), 19.0, Color32::from_rgba_unmultiplied(0xf2, 0xc1, 0x6d, 0x2c));
        crate::plush::paint(&p, ic.shrink(8.0), "alert-triangle", WARN);
        let text_x = br.min.x + 56.0;
        let bb_text = t("Back to Intelligent preset").into_owned();
        let bb_font = crate::display::bold(10.5);
        let bb_tw = ui.fonts_mut(|f| f.layout_no_wrap(bb_text.clone(), bb_font.clone(), ACCENT_HI).size().x);
        let bb_w = bb_tw + 48.0;
        let text_w = if wide_banner { br.width() - 56.0 - bb_w - 16.0 } else { br.width() - 56.0 - 10.0 };
        p.text(
            Pos2::new(text_x, br.min.y + if wide_banner { 18.0 } else { 12.0 }),
            egui::Align2::LEFT_CENTER,
            t("Advanced settings"),
            crate::display::semibold(12.5),
            TEXT,
        );
        let mut job = egui::text::LayoutJob {
            wrap: egui::text::TextWrapping::wrap_at_width(text_w.max(80.0)),
            ..Default::default()
        };
        job.append(
            &t("Touching these options can significantly affect Studio's performance and your device's battery."),
            0.0,
            egui::TextFormat { font_id: crate::display::medium(10.0), color: MUTED, ..Default::default() },
        );
        let g = ui.fonts_mut(|f| f.layout_job(job));
        p.galley(Pos2::new(text_x, br.min.y + if wide_banner { 35.0 } else { 29.0 }), g, MUTED);
        let bb = Rect::from_center_size(
            if wide_banner {
                Pos2::new(br.max.x - 12.0 - bb_w / 2.0, br.center().y)
            } else {
                Pos2::new(br.min.x + 16.0 + bb_w / 2.0, br.max.y - 23.0)
            },
            Vec2::new(bb_w, 34.0),
        );
        let bb_id = egui::Id::new("back_to_intelligent");
        let bb_resp = ui.interact(bb, bb_id, Sense::click());
        let bb_hov = crate::motion::hover(ui.ctx(), bb_id.with("hov"), bb_resp.hovered());
        p.rect_filled(bb, egui::CornerRadius::same(17), crate::motion::fade(ACCENT, 0.10 + 0.14 * bb_hov));
        p.rect_stroke(bb, egui::CornerRadius::same(17), egui::Stroke::new(1.0, crate::motion::fade(ACCENT, 0.45 + 0.35 * bb_hov)), egui::StrokeKind::Inside);
        crate::plush::paint(&p, Rect::from_center_size(Pos2::new(bb.min.x + 15.0, bb.center().y), Vec2::splat(14.0)), "sparkles", ACCENT_HI);
        p.text(Pos2::new(bb.min.x + 26.0, bb.center().y), egui::Align2::LEFT_CENTER, bb_text, bb_font, ACCENT_HI);
        if bb_resp.clicked() {
            // Back to the managed preset: advanced mode goes off with it, so
            // the Graphics page unlocks — one responsibility, one switch.
            rustudio_core::rustudio_settings::set_advanced_settings_enabled(false);
            self.apply_preset(rustudio_core::rustudio_settings::QualityPreset::Intelligent);
            self.set_section(SECTION_GRAPHICS);
        }
        ui.add_space(8.0);
        // --- The responsibility toggle: expert mode is opt-in, and this is the
        //     switch. Off: everything below locks. On: the Graphics page does.
        let adv_on = rs::advanced_settings_enabled();
        if toggle_row(
            ui,
            "advanced_enabled",
            "adjustments-alt",
            &t("Advanced settings"),
            &t("Accept the responsibility and unlock expert controls"),
            adv_on,
        ) {
            rs::set_advanced_settings_enabled(!adv_on);
            ui.ctx().request_repaint();
        }
        ui.add_space(6.0);
        if adv_on {
            // --- Sub-navigation chips (Studio pages + the rustudio pages + Themes) ---
            const CHIP_PAGES: &[(usize, &str)] = &[
                (0, "Studio"),
                (1, "Selection"),
                (2, "Script Editor"),
                (3, "Diagnostics"),
                (4, "Network"),
                (5, "Physics"),
                (6, "Rendering"),
                (RUSTUDIO_THEMES_PAGE, "Themes"),
                (RUSTUDIO_PERF_PAGE, "Performance"),
                (RUSTUDIO_CONTROLS_PAGE, "Controls & Input"),
                (RUSTUDIO_PLUGINS_PAGE, "Plugins & Tools"),
                (RUSTUDIO_GENERAL_PAGE, "General & Sync"),
            ];
            egui::ScrollArea::horizontal().id_salt("advanced_chips").max_height(40.0).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for &(i, key) in CHIP_PAGES {
                        let label = t(key).into_owned();
                        let font = crate::display::semibold(11.5);
                        let tw = ui.fonts_mut(|f| f.layout_no_wrap(label.clone(), font.clone(), TEXT).size().x);
                        let (r, resp) = ui.allocate_exact_size(Vec2::new(tw + 26.0, 32.0), Sense::click());
                        self.hits.push((Hit::Page(i), r));
                        let sel = self.page == i;
                        let p = ui.painter().clone();
                        let hov = crate::motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
                        if sel {
                            p.rect_filled(r, egui::CornerRadius::same(16), ACCENT);
                        } else {
                            p.rect_filled(r, egui::CornerRadius::same(16), crate::motion::mix(CARD, CARD_HI, hov));
                            p.rect_stroke(r, egui::CornerRadius::same(16), egui::Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
                        }
                        p.text(r.center(), egui::Align2::CENTER_CENTER, label, font, if sel { ON_ACCENT } else { TEXT });
                        if resp.clicked() && !sel {
                            self.set_section(i);
                        }
                    }
                });
            });
            ui.add_space(6.0);
            // --- Search (the expert filter) + Show all, one row ---
            let row_h = 38.0;
            let (row_r, _) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::hover());
            let sr = Rect::from_min_size(Pos2::new(row_r.min.x, row_r.min.y + 2.0), Vec2::new((w - 156.0).max(140.0), 34.0));
            let p = ui.painter().clone();
            p.rect_filled(sr, egui::CornerRadius::same(10), CARD);
            p.rect_stroke(sr, egui::CornerRadius::same(10), egui::Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
            crate::plush::paint(&p, Rect::from_center_size(Pos2::new(sr.min.x + 15.0, sr.center().y), Vec2::splat(14.0)), "search", FAINT);
            let te = Rect::from_min_max(Pos2::new(sr.min.x + 29.0, sr.min.y + 4.0), Pos2::new(sr.max.x - 26.0, sr.max.y - 4.0));
            let mut search = self.search.clone();
            ui.put(
                te,
                egui::TextEdit::singleline(&mut search)
                    .id(egui::Id::new("studio_settings_search"))
                    .hint_text(egui::RichText::new(t("Search settings...")).color(FAINT))
                    .frame(egui::Frame::NONE)
                    .font(FontId::proportional(FONT))
                    .text_color(TEXT),
            );
            if !search.is_empty() {
                let xr = Rect::from_center_size(Pos2::new(sr.max.x - 14.0, sr.center().y), Vec2::splat(14.0));
                let x = ui.interact(xr, egui::Id::new("studio_settings_search_x"), Sense::click());
                crate::plush::paint(&p, xr, "x", if x.hovered() { TEXT } else { FAINT });
                if x.clicked() {
                    search.clear();
                }
            }
            if search != self.search {
                self.search = search;
                self.editing = None;
            }
            let toggle_r = Rect::from_min_max(Pos2::new(sr.max.x + 10.0, row_r.min.y), Pos2::new(row_r.max.x, row_r.max.y));
            ui.put(
                toggle_r,
                egui::Checkbox::new(
                    &mut self.show_inactive,
                    egui::RichText::new(t("Show all (Luau settings())")).size(9.5).color(MUTED),
                ),
            );
            ui.add_space(2.0);
            // --- The expert rows ---
            let mut area = egui::ScrollArea::vertical()
                .id_salt(("studio_settings_grid", self.page, self.search.clone()))
                .auto_shrink([false, false]);
            if let Some(y) = self.scroll_to.take() {
                area = area.vertical_scroll_offset(y);
            }
            area.show(ui, |ui| self.grid(ui));
        } else {
            // Locked teaser — the toggle above is the only key.
            let (tr, _) = ui.allocate_exact_size(Vec2::new(w, 190.0), Sense::hover());
            let p = ui.painter().clone();
            p.rect_filled(tr, egui::CornerRadius::same(16), CARD);
            p.rect_stroke(tr, egui::CornerRadius::same(16), egui::Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
            let disc = Rect::from_center_size(Pos2::new(tr.center().x, tr.min.y + 62.0), Vec2::splat(56.0));
            p.circle_filled(disc.center(), 28.0, CARD_HI);
            crate::plush::paint(&p, disc.shrink(12.0), "lock", MUTED);
            p.text(
                Pos2::new(tr.center().x, tr.min.y + 118.0),
                egui::Align2::CENTER_CENTER,
                t("Enable Advanced settings above to unlock expert controls."),
                crate::display::medium(11.5),
                MUTED,
            );
        }
    }

    fn reset_confirm(&mut self, ctx: &egui::Context) {
        let mut cancel = false;
        let mut do_reset = false;
        crate::ui_bounds::modal(ctx, egui::Id::new("studio_settings_reset_confirm")).show(ctx, |ui| {
            ui.set_width((crate::ui_bounds::window_rect(ctx).width() - 72.0).min(360.0));
            ui.vertical(|ui| {
                ui.label(egui::RichText::new(rustudio_core::i18n::t("Reset all settings")).font(crate::display::extrabold(16.0)).color(TEXT));
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(rustudio_core::i18n::t("Reset every setting to its factory default?"))
                        .font(crate::display::medium(11.5))
                        .color(MUTED),
                );
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if ghost_button_warn(ui, &rustudio_core::i18n::t("Cancel"), 110.0) {
                        cancel = true;
                    }
                    let w = ui.available_width().max(140.0);
                    if warn_accent_button(ui, &rustudio_core::i18n::t("Reset all settings"), w) {
                        do_reset = true;
                    }
                });
            });
        });
        if do_reset {
            reset_all();
            rustudio_core::rustudio_settings::reset_all();
            self.editing = None;
            self.confirm_reset = false;
        } else if cancel {
            self.confirm_reset = false;
        }
    }

    /// The compatibility modal: the device (by driver class, or by live
    /// frame-time telemetry) is not expected to hold this preset. The user
    /// can still apply it — RForge warns, it does not forbid.
    fn preset_warn_modal(&mut self, ctx: &egui::Context) {
        use rustudio_core::i18n::t;
        let Some((preset, warn)) = self.preset_warn else { return };
        let mut cancel = false;
        let mut apply = false;
        crate::ui_bounds::modal(ctx, egui::Id::new("studio_settings_preset_warn")).show(ctx, |ui| {
            ui.set_width((crate::ui_bounds::window_rect(ctx).width() - 72.0).min(400.0));
            ui.vertical(|ui| {
                // Wrapped (not a plain horizontal): the title must break onto
                // the next line on narrow phones, never clip.
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let (ic, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                    ui.painter().circle_filled(ic.center(), 20.0, Color32::from_rgba_unmultiplied(0xd9, 0x8a, 0x5a, 0x24));
                    crate::plush::paint(ui.painter(), ic.shrink(8.0), "alert-triangle", WARN);
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new(t("This preset may be too heavy for this device"))
                            .font(crate::display::extrabold(15.0))
                            .color(TEXT),
                    );
                });
                ui.add_space(8.0);
                let body = match warn {
                    PresetWarn::WeakGpu => t("Your GPU was detected as limited (software rendering, OpenGL ES, PowerVR, older Intel, or downlevel limits). This preset pins a fixed, demanding quality level and may not hold a smooth frame rate. Intelligent adapts itself, and Ultra Low and Low are built for this hardware."),
                    PresetWarn::AtLimit => t("Your device is at its frame-rate limit right now (reduced 3D resolution or a lowered automatic level). This preset pins higher fixed settings at full render resolution and may not hold a smooth frame rate."),
                };
                ui.label(egui::RichText::new(body).font(crate::display::medium(11.5)).color(MUTED));
                // The preset this is about, as a chip.
                if let Some(def) = PRESET_CARDS.iter().find(|d| d.preset == preset) {
                    ui.add_space(10.0);
                    let name = t(def.name_key).into_owned();
                    let font = crate::display::bold(11.0);
                    let tw = ui.fonts_mut(|f| f.layout_no_wrap(name.clone(), font.clone(), ACCENT_HI).size().x);
                    let cw = tw + 48.0;
                    let (r, _) = ui.allocate_exact_size(Vec2::new(cw, 26.0), Sense::hover());
                    let p = ui.painter().clone();
                    p.rect_filled(r, egui::CornerRadius::same(13), Color32::from_rgba_unmultiplied(0xb9, 0xb5, 0xec, 0x1c));
                    crate::plush::paint(&p, Rect::from_center_size(Pos2::new(r.min.x + 14.0, r.center().y), Vec2::splat(13.0)), def.icon, ACCENT_HI);
                    p.text(Pos2::new(r.min.x + 25.0, r.center().y), egui::Align2::LEFT_CENTER, name, font, ACCENT_HI);
                }
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if ghost_button_warn(ui, &t("Cancel"), 110.0) {
                        cancel = true;
                    }
                    let w = ui.available_width().max(140.0);
                    if warn_accent_button(ui, &t("Apply anyway"), w) {
                        apply = true;
                    }
                });
            });
        });
        if apply {
            self.apply_preset(preset);
            self.preset_warn = None;
        } else if cancel {
            self.preset_warn = None;
        }
    }

    /// The graphics-changes prompt: the preset is already saved to disk; a
    /// restart applies it everywhere. "Later" just closes — the settings
    /// store flushed on apply, so the choice persists either way.
    fn restart_prompt_modal(&mut self, ctx: &egui::Context) {
        use rustudio_core::i18n::t;
        let Some(preset) = self.restart_prompt else { return };
        let mut later = false;
        let mut restart = false;
        crate::ui_bounds::modal(ctx, egui::Id::new("studio_settings_preset_restart")).show(ctx, |ui| {
            ui.set_width((crate::ui_bounds::window_rect(ctx).width() - 72.0).min(400.0));
            ui.vertical(|ui| {
                // Wrapped (not a plain horizontal): the title must break onto
                // the next line on narrow phones, never clip.
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let (ic, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                    ui.painter().circle_filled(ic.center(), 20.0, Color32::from_rgba_unmultiplied(0xb9, 0xb5, 0xec, 0x1c));
                    crate::plush::paint(ui.painter(), ic.shrink(9.0), "reload", ACCENT_HI);
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new(t("Restart required"))
                            .font(crate::display::extrabold(16.0))
                            .color(TEXT),
                    );
                });
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(t("Graphics settings were saved. Restart RForge to fully apply them."))
                        .font(crate::display::medium(11.5))
                        .color(MUTED),
                );
                if let Some(def) = PRESET_CARDS.iter().find(|d| d.preset == preset) {
                    ui.add_space(10.0);
                    let name = t(def.name_key).into_owned();
                    let font = crate::display::bold(11.0);
                    let tw = ui.fonts_mut(|f| f.layout_no_wrap(name.clone(), font.clone(), ACCENT_HI).size().x);
                    let cw = tw + 48.0;
                    let (r, _) = ui.allocate_exact_size(Vec2::new(cw, 26.0), Sense::hover());
                    let p = ui.painter().clone();
                    p.rect_filled(r, egui::CornerRadius::same(13), Color32::from_rgba_unmultiplied(0xb9, 0xb5, 0xec, 0x1c));
                    crate::plush::paint(&p, Rect::from_center_size(Pos2::new(r.min.x + 14.0, r.center().y), Vec2::splat(13.0)), def.icon, ACCENT_HI);
                    p.text(Pos2::new(r.min.x + 25.0, r.center().y), egui::Align2::LEFT_CENTER, name, font, ACCENT_HI);
                }
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if ghost_button_warn(ui, &t("Later"), 110.0) {
                        later = true;
                    }
                    let w = ui.available_width().max(140.0);
                    if warn_accent_button(ui, &t("Restart now"), w) {
                        restart = true;
                    }
                });
            });
        });
        if restart {
            self.restart_requested = true;
            self.restart_prompt = None;
        } else if later {
            self.restart_prompt = None;
        }
    }

    /// The page's property grid (or dedicated Themes page).
    fn grid(&mut self, ui: &mut egui::Ui) {
        if self.page == RUSTUDIO_THEMES_PAGE {
            return self.themes_page(ui);
        }
        if self.page == RUSTUDIO_DEVLOG_PAGE {
            return self.dev_log.page(ui);
        }
        if self.page >= PAGES.len() {
            return self.rustudio_grid(ui, self.page);
        }
        let t = crate::studio_ui::theme::current();
        let page = PAGES[self.page];
        if page == "Rendering" {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(rustudio_core::i18n::t("3D Render Scale, Anti-Aliasing, Quality Presets & Performance Overlay:")).small().color(t.text_muted));
                if ui.button(rustudio_core::i18n::t("Open RForge Performance →")).clicked() {
                    self.page = RUSTUDIO_PERF_PAGE;
                }
            });
            ui.add_space(4.0);
        }
        let rows: Vec<usize> = (0..DEFS.len()).filter(|&i| DEFS[i].page == page && self.matches(&DEFS[i])).collect();
        let w = ui.available_width();
        let font = FontId::proportional(FONT);
        // The value column starts after the page's widest label (Qt sizes
        // the first column to its contents).
        let label_w = rows
            .iter()
            .map(|&i| ui.fonts_mut(|f| f.layout_no_wrap(rustudio_core::i18n::t(DEFS[i].label).into_owned(), font.clone(), t.text).size().x))
            .fold(0.0f32, f32::max);
        let col = (22.0 + label_w + 18.0).min((w * 0.54).max(160.0));
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let mut cat = "";
        for &i in &rows {
            let d = &DEFS[i];
            if d.cat != cat {
                if !cat.is_empty() {
                    ui.add_space(6.0);
                }
                cat = d.cat;
                let (r, resp) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::click());
                let open = !self.collapsed.contains(&(self.page, cat));
                paint_category(ui, r, &rustudio_core::i18n::t(cat), open);
                if resp.clicked() {
                    if open {
                        self.collapsed.insert((self.page, cat));
                    } else {
                        self.collapsed.remove(&(self.page, cat));
                    }
                }
            }
            if self.collapsed.contains(&(self.page, d.cat)) {
                continue;
            }
            self.row(ui, i, w, col);
        }
    }

    fn row(&mut self, ui: &mut egui::Ui, i: usize, w: f32, col: f32) {
        let top = ui.cursor().min;
        self.row_inner(ui, i, w, col);
        if !has_effect(&DEFS[i]) {
            let t = crate::studio_ui::theme::current();
            let r = Rect::from_min_size(top, Vec2::new(w, ROW_H - 1.0));
            let veil = if t.is_light {
                Color32::from_rgba_unmultiplied(t.panel.r(), t.panel.g(), t.panel.b(), 145)
            } else {
                Color32::from_rgba_unmultiplied(t.canvas.r(), t.canvas.g(), t.canvas.b(), 110)
            };
            ui.painter().rect_filled(r, 0.0, veil);
            ui.interact(r, egui::Id::new(("studio_settings_noeffect", i)), Sense::hover())
                .on_hover_text(rustudio_core::i18n::t("No effect in RForge yet (scripts can still read it through settings())"));
        }
    }

    fn row_inner(&mut self, ui: &mut egui::Ui, i: usize, w: f32, col: f32) {
        let t = crate::studio_ui::theme::current();
        let d = &DEFS[i];
        let (r, resp) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::click());
        let inner = Rect::from_min_max(r.min, Pos2::new(r.max.x, r.max.y - 1.0));
        let p = ui.painter().clone();
        p.rect_filled(inner, 0.0, if resp.hovered() { t.hover } else { t.panel_alt });
        // The column divider.
        p.vline(r.min.x + col - 4.0, inner.y_range(), egui::Stroke::new(1.0, t.border_subtle));
        let ro = matches!(d.kind, Kind::ReadOnly);
        let tc = if ro { t.text_dim } else { t.text };
        let font = FontId::proportional(FONT);
        let label_rect = Rect::from_min_max(
            Pos2::new(r.min.x + 22.0, inner.min.y),
            Pos2::new((r.min.x + 22.0 + (col - 28.0).max(1.0)).min(r.min.x + col - 6.0), inner.max.y),
        );
        paint_clipped_label(ui, &p, label_rect, &rustudio_core::i18n::t(d.label), font.clone(), tc);
        let v = store().read().unwrap().vals[i].clone();
        let vx = r.min.x + col;
        let vr = Rect::from_min_max(Pos2::new(vx, inner.min.y), inner.max);
        let vresp = ui.interact(vr, egui::Id::new(("studio_settings_value", i)), Sense::click());
        if self.reveal == Some(i) {
            self.reveal = None;
            let in_content = r.min.y - ui.min_rect().min.y;
            self.scroll_to = Some((in_content - ui.clip_rect().height() / 3.0).max(0.0));
        }
        if ui.clip_rect().intersects(vr) {
            self.hits.push((Hit::Value(i), vr.intersect(ui.clip_rect())));
        }
        match (d.kind, &v) {
            (Kind::Bool, Val::Bool(b)) => {
                let br = Rect::from_center_size(Pos2::new(vx + 10.0, r.center().y), Vec2::splat(16.0));
                if *b {
                    p.rect_filled(br, 3.0, t.accent);
                    crate::plush::paint(&p, br.shrink(2.0), "check", t.text_on_accent);
                } else {
                    p.rect_filled(br, 3.0, t.checkbox_bg);
                    p.rect_stroke(br, 3.0, egui::Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
                }
                // The whole row toggles, not just the value column: on a phone
                // the natural tap lands on the label, and a settings row that
                // ignores it reads as not clickable. One `if`, so a tap on the
                // value still fires exactly once.
                if vresp.clicked() || resp.clicked() {
                    set(d.class, d.prop, Val::Bool(!b));
                }
            }
            (Kind::Enum(_, items), Val::Enum(e)) => {
                p.text(Pos2::new(vx + 3.0, r.center().y), egui::Align2::LEFT_CENTER, shown(d, &v), font.clone(), tc);
                let id = egui::Id::new(("studio_settings_enum", i));
                // Whole-row tap opens the picker (see the Bool arm above).
                if vresp.clicked() || resp.clicked() {
                    egui::Popup::open_id(ui.ctx(), id);
                }
                let width = vr.width().clamp(140.0, 320.0);
                let mut picked = None;
                egui::Popup::new(id, ui.ctx().clone(), egui::PopupAnchor::Position(vr.left_bottom()), ui.layer_id())
                    .kind(egui::PopupKind::Menu)
                    .open_memory(None)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
                    .width(width)
                    .frame(
                        egui::Frame::popup(ui.style())
                            .fill(t.popup_bg)
                            .stroke(egui::Stroke::new(1.0, t.border))
                            .inner_margin(egui::Margin::same(3))
                            .corner_radius(6),
                    )
                    .show(|ui| {
                        ui.set_width(width - 6.0);
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        egui::ScrollArea::vertical().max_height(21.0 * 12.0).auto_shrink([false, true]).show(ui, |ui| {
                            for (_, n, s) in items.iter() {
                                let (ir, iresp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 21.0), Sense::click());
                                if *n == *e {
                                    ui.painter().rect_filled(ir, 4.0, t.selection);
                                } else if iresp.hovered() {
                                    ui.painter().rect_filled(ir, 4.0, t.hover);
                                }
                                let itc = if *n == *e { t.selection_text } else { t.text };
                                ui.painter().text(Pos2::new(ir.min.x + 6.0, ir.center().y), egui::Align2::LEFT_CENTER, *s, FontId::proportional(FONT), itc);
                                if iresp.clicked() {
                                    picked = Some(*n);
                                }
                            }
                        });
                    });
                if let Some(n) = picked {
                    set(d.class, d.prop, Val::Enum(n));
                }
            }
            (Kind::ReadOnly, _) => {
                p.text(Pos2::new(vx + 3.0, r.center().y), egui::Align2::LEFT_CENTER, shown(d, &v), font.clone(), t.text_dim);
            }
            (Kind::Color, Val::Color(cv)) => {
                let sw = Rect::from_center_size(Pos2::new(vx + 8.0, r.center().y), Vec2::splat(12.0));
                let mut srgb = color32(*cv);
                p.rect_filled(sw, 2.0, srgb);
                p.rect_stroke(sw, 2.0, egui::Stroke::new(1.0, t.border_strong), egui::StrokeKind::Inside);
                let sw_hit = sw.expand(4.0);
                let sw_resp = ui
                    .interact(sw_hit, egui::Id::new(("studio_settings_swatch", i)), Sense::click())
                    .on_hover_text("Pick color");
                let pop_id = egui::Id::new(("studio_settings_color_popup", i));
                if sw_resp.clicked() {
                    self.editing = None;
                    egui::Popup::toggle_id(ui.ctx(), pop_id);
                }
                let mut picked: Option<[f32; 3]> = None;
                egui::Popup::new(
                    pop_id,
                    ui.ctx().clone(),
                    egui::PopupAnchor::Position(sw.left_bottom() + Vec2::new(0.0, 2.0)),
                    ui.layer_id(),
                )
                .kind(egui::PopupKind::Popup)
                .open_memory(None)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .frame(egui::Frame::popup(ui.style()).fill(t.popup_bg).stroke(egui::Stroke::new(1.0, t.border)).inner_margin(egui::Margin::same(8)))
                .show(|ui| {
                    if egui::color_picker::color_picker_color32(
                        ui,
                        &mut srgb,
                        egui::color_picker::Alpha::Opaque,
                    ) {
                        picked = Some([
                            srgb.r() as f32 / 255.0,
                            srgb.g() as f32 / 255.0,
                            srgb.b() as f32 / 255.0,
                        ]);
                    }
                });
                if let Some(rgb) = picked {
                    set(d.class, d.prop, Val::Color(rgb));
                }
                let tx = vx + 19.0;
                let editing = self.editing.as_ref().is_some_and(|(e, _)| *e == i);
                if editing {
                    let er = Rect::from_min_max(
                        Pos2::new(tx - 2.0, inner.min.y + 3.0),
                        Pos2::new(inner.max.x - 2.0, inner.max.y - 3.0),
                    );
                    let mut text = self.editing.as_ref().map(|(_, t)| t.clone()).unwrap_or_default();
                    let id = egui::Id::new(("studio_settings_edit", i));
                    let te = ui.put(
                        er,
                        egui::TextEdit::singleline(&mut text)
                            .id(id)
                            .font(font.clone())
                            .margin(egui::Margin::symmetric(2, 1)),
                    );
                    if !te.has_focus() && !te.lost_focus() {
                        te.request_focus();
                    }
                    let enter = ui.input(|inp| inp.key_pressed(egui::Key::Enter));
                    let esc = ui.input(|inp| inp.key_pressed(egui::Key::Escape));
                    if esc {
                        self.editing = None;
                    } else if te.lost_focus() || enter {
                        if let Some(nv) = parse(d, &text) {
                            set(d.class, d.prop, nv);
                        }
                        self.editing = None;
                    } else {
                        self.editing = Some((i, text));
                    }
                } else {
                    p.text(Pos2::new(tx, r.center().y), egui::Align2::LEFT_CENTER, shown(d, &v), font.clone(), tc);
                    // Whole-row tap edits (see the Bool arm); the swatch keeps
                    // its own popup.
                    if (vresp.clicked() || resp.clicked()) && !sw_resp.hovered() {
                        self.editing = Some((i, shown(d, &v)));
                    }
                }
            }
            _ => {
                let mut tx = vx + 3.0;
                if let Val::Color(cv) = &v {
                    let sw = Rect::from_center_size(Pos2::new(vx + 8.0, r.center().y), Vec2::splat(10.0));
                    p.rect_filled(sw, 0.0, color32(*cv));
                    tx = vx + 19.0;
                }
                let editing = self.editing.as_ref().is_some_and(|(e, _)| *e == i);
                if editing {
                    let er = Rect::from_min_max(Pos2::new(tx - 2.0, inner.min.y + 3.0), Pos2::new(inner.max.x - 2.0, inner.max.y - 3.0));
                    let mut text = self.editing.as_ref().map(|(_, t)| t.clone()).unwrap_or_default();
                    let id = egui::Id::new(("studio_settings_edit", i));
                    let te = ui.put(
                        er,
                        egui::TextEdit::singleline(&mut text).id(id).font(font.clone()).margin(egui::Margin::symmetric(2, 1)),
                    );
                    if !te.has_focus() && !te.lost_focus() {
                        te.request_focus();
                    }
                    let enter = ui.input(|inp| inp.key_pressed(egui::Key::Enter));
                    let esc = ui.input(|inp| inp.key_pressed(egui::Key::Escape));
                    if esc {
                        self.editing = None;
                    } else if te.lost_focus() || enter {
                        if let Some(nv) = parse(d, &text) {
                            set(d.class, d.prop, nv);
                        }
                        self.editing = None;
                    } else {
                        self.editing = Some((i, text));
                    }
                } else {
                    p.text(Pos2::new(tx, r.center().y), egui::Align2::LEFT_CENTER, shown(d, &v), font.clone(), tc);
                    // Whole-row tap opens the editor (see the Bool arm).
                    if vresp.clicked() || resp.clicked() {
                        let start = match &v {
                            Val::Num(_) | Val::Color(_) | Val::Font(..) => shown(d, &v),
                            Val::Str(s) => s.clone(),
                            _ => String::new(),
                        };
                        self.editing = Some((i, start));
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ Theme UI bridges

/// Actions queued by the Themes page inside Studio Settings -> RUSTUDIO -> Themes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeUiAction {
    ImportXmlTheme,
    ExportXmlThemeDocs,
}

fn theme_ui_action_lock() -> &'static Mutex<Option<ThemeUiAction>> {
    static ACTION: OnceLock<Mutex<Option<ThemeUiAction>>> = OnceLock::new();
    ACTION.get_or_init(|| Mutex::new(None))
}

fn theme_status_lock() -> &'static Mutex<Option<(String, bool)>> {
    static STATUS: OnceLock<Mutex<Option<(String, bool)>>> = OnceLock::new();
    STATUS.get_or_init(|| Mutex::new(None))
}

/// Takes the next queued Theme UI action (Import / Export XML docs), if any.
pub fn take_theme_ui_action() -> Option<ThemeUiAction> {
    theme_ui_action_lock().lock().ok().and_then(|mut g| g.take())
}

fn push_theme_ui_action(action: ThemeUiAction) {
    if let Ok(mut g) = theme_ui_action_lock().lock() {
        *g = Some(action);
    }
}

/// Sets a status or error banner shown at the top of Studio Settings -> Themes.
pub fn set_theme_status(message: impl Into<String>, is_error: bool) {
    if let Ok(mut g) = theme_status_lock().lock() {
        *g = Some((message.into(), is_error));
    }
}

fn get_theme_status() -> Option<(String, bool)> {
    theme_status_lock().lock().ok().and_then(|g| g.clone())
}

fn clear_theme_status() {
    if let Ok(mut g) = theme_status_lock().lock() {
        *g = None;
    }
}

const DESC_FONT: f32 = 11.0;

// ------------------------------------------------------------------ Rustudio Pages

impl Dialog {
    /// Dedicated Themes page: Import/Export XML action bar, Built-in Themes grid
    /// (Creator [default], Studio, Light, Dark, seasonal Christmas), and Imported
    /// custom XML themes. `Dark` is a full navy-slate palette — it sits beside
    /// Light in every chooser, Settings and the setup wizard alike.
    fn themes_page(&mut self, ui: &mut egui::Ui) {
        use crate::studio_ui::theme;
        let t = theme::current();
        let active_id = theme::active_id();

        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 10.0);

                // Header + XML action bar
                ui.label(
                    egui::RichText::new(rustudio_core::i18n::t("Themes"))
                        .font(FontId::new(16.0, egui::FontFamily::Name("bold".into())))
                        .color(t.text),
                );
                ui.label(
                    egui::RichText::new(rustudio_core::i18n::t("Switch between built-in palettes or import your own custom XML theme."))
                        .size(12.0)
                        .color(t.text_muted),
                );

                ui.horizontal_wrapped(|ui| {
                    let import_btn = egui::Button::new(
                        egui::RichText::new(rustudio_core::i18n::t("Import XML Theme File"))
                            .size(12.0)
                            .color(t.text_on_accent),
                    )
                    .fill(t.accent)
                    .stroke(egui::Stroke::new(1.0, t.accent))
                    .corner_radius(6.0)
                    .min_size(Vec2::new(0.0, 30.0));
                    if ui.add(import_btn).clicked() {
                        push_theme_ui_action(ThemeUiAction::ImportXmlTheme);
                    }

                    let export_btn = egui::Button::new(
                        egui::RichText::new(rustudio_core::i18n::t("Export XML Documentation"))
                            .size(12.0)
                            .color(t.text),
                    )
                    .fill(t.pill_bg)
                    .stroke(egui::Stroke::new(1.0, t.border))
                    .corner_radius(6.0)
                    .min_size(Vec2::new(0.0, 30.0));
                    if ui.add(export_btn).clicked() {
                        push_theme_ui_action(ThemeUiAction::ExportXmlThemeDocs);
                    }
                });

                // Status / error banner
                if let Some((msg, is_err)) = get_theme_status() {
                    let accent = if is_err { t.danger } else { t.success };
                    egui::Frame::new()
                        .fill(accent.gamma_multiply(0.16))
                        .stroke(egui::Stroke::new(1.0, accent.gamma_multiply(0.6)))
                        .corner_radius(6.0)
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&msg).size(12.0).color(t.text),
                                    )
                                    .wrap(),
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let (xr, xresp) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
                                    crate::plush::paint(
                                        ui.painter(),
                                        xr.shrink(2.0),
                                        "x",
                                        if xresp.hovered() { t.text } else { t.text_muted },
                                    );
                                    if xresp.clicked() {
                                        clear_theme_status();
                                    }
                                });
                            });
                        });
                }

                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new(rustudio_core::i18n::t("BUILT-IN THEMES"))
                        .font(FontId::new(10.5, egui::FontFamily::Name("bold".into())))
                        .color(t.text_dim),
                );

                // Built-in cards
                let show_christmas = theme::is_christmas_season() || active_id.eq_ignore_ascii_case("christmas");
                let mut builtins: Vec<(&str, &str, Option<&str>, theme::ThemePalette)> = vec![
                    ("creator", "Creator", Some("DEFAULT"), theme::creator_palette()),
                    ("studio", "Studio", None, theme::studio_palette()),
                    ("light", "Light", None, theme::light_palette()),
                    ("dark", "Dark", None, theme::dark_palette()),
                ];
                if show_christmas {
                    let badge = if theme::is_christmas_season() { Some("NEW!") } else { None };
                    builtins.push(("christmas", "Christmas", badge, theme::christmas_palette()));
                }

                let avail_w = ui.available_width().max(200.0);
                let card_gap = 10.0;
                let cols = if avail_w >= 540.0 { 3 } else if avail_w >= 340.0 { 2 } else { 1 };
                let card_w = ((avail_w - card_gap * (cols as f32 - 1.0)) / cols as f32).floor();

                for chunk in builtins.chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(card_gap, 0.0);
                        for &(id, name, badge, pal) in chunk {
                            let selected = active_id.eq_ignore_ascii_case(id);
                            let (r0, resp) = ui.allocate_exact_size(Vec2::new(card_w, 86.0), Sense::click());
                            let hv = crate::motion::hover(ui.ctx(), resp.id.with("mv"), resp.hovered());
                            let r = crate::motion::lift(r0, hv, 2.0);
                            let p = ui.painter().with_clip_rect(r0.expand(3.0));
                            let bg = crate::motion::mix(t.card, t.card_hover, hv);
                            let stroke = if selected {
                                egui::Stroke::new(2.0, t.accent)
                            } else {
                                egui::Stroke::new(1.0, crate::motion::mix(t.border, t.border_strong, hv))
                            };
                            p.rect_filled(r, 8.0, bg);
                            p.rect_stroke(r, 8.0, stroke, egui::StrokeKind::Inside);

                            // Title + badge + active check
                            let title_pos = Pos2::new(r.min.x + 12.0, r.min.y + 18.0);
                            let title_rect = p.text(
                                title_pos,
                                egui::Align2::LEFT_CENTER,
                                rustudio_core::i18n::t(name),
                                FontId::new(13.5, egui::FontFamily::Name("bold".into())),
                                t.text,
                            );
                            if let Some(b_key) = badge {
                                let b_text = rustudio_core::i18n::t(b_key);
                                let bf = FontId::new(9.5, egui::FontFamily::Name("bold".into()));
                                let bw = ui.fonts_mut(|f| f.layout_no_wrap(b_text.to_string(), bf.clone(), t.text_on_accent).size().x) + 10.0;
                                let br = Rect::from_min_size(
                                    Pos2::new(title_rect.max.x + 7.0, title_pos.y - 8.5),
                                    Vec2::new(bw, 17.0),
                                );
                                p.rect_filled(br, 4.0, pal.accent_secondary);
                                p.text(br.center(), egui::Align2::CENTER_CENTER, b_text.as_ref(), bf, pal.canvas);
                            }
                            if selected {
                                let cr = Rect::from_center_size(Pos2::new(r.max.x - 18.0, r.min.y + 18.0), Vec2::splat(18.0));
                                p.circle_filled(cr.center(), 9.0, t.accent);
                                crate::plush::paint(&p, cr.shrink(3.5), "check", t.text_on_accent);
                            }

                            // Swatch strip (canvas, panel, accent, text)
                            let swatches = [pal.canvas, pal.panel, pal.accent, pal.text];
                            for (si, col) in swatches.iter().enumerate() {
                                let cx = r.min.x + 20.0 + si as f32 * 24.0;
                                let cy = r.max.y - 24.0;
                                p.circle_filled(Pos2::new(cx, cy), 8.5, *col);
                                p.circle_stroke(Pos2::new(cx, cy), 8.5, egui::Stroke::new(1.0, t.border_strong));
                            }

                            if resp.clicked() {
                                theme::set_active(id);
                                theme::apply_to_egui(ui.ctx());
                                clear_theme_status();
                            }
                        }
                    });
                }

                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(rustudio_core::i18n::t("IMPORTED"))
                        .font(FontId::new(10.5, egui::FontFamily::Name("bold".into())))
                        .color(t.text_dim),
                );

                let imported = theme::list_imported_themes();
                if imported.is_empty() {
                    egui::Frame::new()
                        .fill(t.panel_alt)
                        .stroke(egui::Stroke::new(1.0, t.border_subtle))
                        .corner_radius(8.0)
                        .inner_margin(egui::Margin::symmetric(12, 12))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(rustudio_core::i18n::t("No custom XML themes imported yet."))
                                    .size(12.5)
                                    .strong()
                                    .color(t.text_muted),
                            );
                            ui.label(
                                egui::RichText::new(rustudio_core::i18n::t("Click \"Export XML Documentation\" to generate a commented template covering every color token, customize it, then click \"Import XML Theme File\"."))
                                    .size(11.5)
                                    .color(t.text_dim),
                            );
                        });
                } else {
                    let mut delete_id: Option<String> = None;
                    for ct in &imported {
                        let selected = active_id.eq_ignore_ascii_case(&ct.id);
                        let (r, resp) = ui.allocate_exact_size(Vec2::new(avail_w, 60.0), Sense::click());
                        let p = ui.painter();
                        let bg = if resp.hovered() { t.card_hover } else { t.card };
                        let stroke = if selected {
                            egui::Stroke::new(2.0, t.accent)
                        } else if resp.hovered() {
                            egui::Stroke::new(1.0, t.border_strong)
                        } else {
                            egui::Stroke::new(1.0, t.border)
                        };
                        p.rect_filled(r, 8.0, bg);
                        p.rect_stroke(r, 8.0, stroke, egui::StrokeKind::Inside);

                        // Delete button on the right
                        let del_r = Rect::from_center_size(Pos2::new(r.max.x - 22.0, r.center().y), Vec2::splat(26.0));
                        let del_resp = ui
                            .interact(del_r, egui::Id::new(("theme_delete", &ct.id)), Sense::click())
                            .on_hover_text("Delete imported theme");
                        if del_resp.hovered() {
                            p.rect_filled(del_r, 5.0, t.danger.gamma_multiply(0.2));
                        }
                        crate::plush::paint(
                            p,
                            del_r.shrink(5.0),
                            "trash",
                            if del_resp.hovered() { t.danger } else { t.text_muted },
                        );

                        // Active checkmark left of delete
                        if selected {
                            let cr = Rect::from_center_size(Pos2::new(del_r.min.x - 16.0, r.center().y), Vec2::splat(18.0));
                            p.circle_filled(cr.center(), 9.0, t.accent);
                            crate::plush::paint(p, cr.shrink(3.5), "check", t.text_on_accent);
                        }

                        // Name & author/base subtitle
                        let sub = if ct.author.is_empty() {
                            rustudio_core::i18n::t("Base: {base}").replace("{base}", &ct.base)
                        } else {
                            rustudio_core::i18n::t("By {author}  ·  Base: {base}")
                                .replace("{author}", &ct.author)
                                .replace("{base}", &ct.base)
                        };
                        p.text(
                            Pos2::new(r.min.x + 12.0, r.min.y + 19.0),
                            egui::Align2::LEFT_CENTER,
                            &ct.name,
                            FontId::new(13.0, egui::FontFamily::Name("bold".into())),
                            t.text,
                        );
                        p.text(
                            Pos2::new(r.min.x + 12.0, r.min.y + 38.0),
                            egui::Align2::LEFT_CENTER,
                            sub,
                            FontId::proportional(11.0),
                            t.text_muted,
                        );

                        // Swatches to the left of the action icons
                        let swatches = [ct.palette.canvas, ct.palette.panel, ct.palette.accent, ct.palette.text];
                        let sw_right = del_r.min.x - if selected { 42.0 } else { 18.0 };
                        for (si, col) in swatches.iter().enumerate() {
                            let cx = sw_right - (3 - si) as f32 * 20.0;
                            p.circle_filled(Pos2::new(cx, r.center().y), 7.0, *col);
                            p.circle_stroke(Pos2::new(cx, r.center().y), 7.0, egui::Stroke::new(1.0, t.border_strong));
                        }

                        if del_resp.clicked() {
                            delete_id = Some(ct.id.clone());
                        } else if resp.clicked() {
                            theme::set_active(&ct.id);
                            theme::apply_to_egui(ui.ctx());
                            clear_theme_status();
                        }
                    }
                    if let Some(id) = delete_id {
                        match theme::delete_imported_theme(&id) {
                            Ok(()) => {
                                theme::apply_to_egui(ui.ctx());
                                set_theme_status(rustudio_core::i18n::t("Deleted imported theme."), false);
                            }
                            Err(e) => set_theme_status(rustudio_core::i18n::t("Delete failed: {error}").replace("{error}", &e), true),
                        }
                    }
                }
            });
    }

    /// rustudio's own options filtered to one sub-page.
    fn rustudio_grid(&mut self, ui: &mut egui::Ui, subpage: usize) {
        use rustudio_core::rustudio_settings::{self as rs, OptKind, Shown, OPTS};
        let t = crate::studio_ui::theme::current();
        let rows: Vec<usize> = (0..OPTS.len())
            .filter(|&i| rustudio_subpage_for_opt(&OPTS[i]) == subpage && self.matches_opt(&OPTS[i]))
            .collect();
        let w = ui.available_width();
        let font = FontId::proportional(FONT);
        let label_w = rows
            .iter()
            .map(|&i| ui.fonts_mut(|f| f.layout_no_wrap(rustudio_core::i18n::t(OPTS[i].label).into_owned(), font.clone(), t.text).size().x))
            .fold(0.0f32, f32::max);
        let col = (22.0 + label_w + 18.0).min((w * 0.54).max(160.0));
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let mut cat = "";
        for &i in &rows {
            let o = &OPTS[i];
            if o.cat != cat {
                if !cat.is_empty() {
                    ui.add_space(6.0);
                }
                cat = o.cat;
                let (r, resp) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::click());
                let open = !self.collapsed.contains(&(self.page, cat));
                paint_category(ui, r, &rustudio_core::i18n::t(cat), open);
                if resp.clicked() {
                    if open {
                        self.collapsed.insert((self.page, cat));
                    } else {
                        self.collapsed.remove(&(self.page, cat));
                    }
                }
            }
            if self.collapsed.contains(&(self.page, o.cat)) {
                continue;
            }
            let env = rs::overridden_by(o);
            let inactive = rs::inactive(o);
            let locked = env.is_some();
            let disabled = locked || inactive.is_some();
            let mut note = rustudio_core::i18n::t(o.desc).into_owned();
            if let Some(e) = env {
                note = rustudio_core::i18n::t("Set by {env} (the environment wins over this setting). {note}")
                    .replace("{env}", &e)
                    .replace("{note}", &note);
            } else if let Some(reason) = inactive {
                note = format!("{reason} {note}");
            }
            let mut desc_job = egui::text::LayoutJob {
                wrap: egui::text::TextWrapping::wrap_at_width((w - 22.0 - 8.0).max(80.0)),
                ..Default::default()
            };
            if rs::restart_pending(o) {
                desc_job.append(
                    &rustudio_core::i18n::t("[Restart required] "),
                    0.0,
                    egui::TextFormat {
                        font_id: FontId::proportional(DESC_FONT),
                        color: t.warning,
                        ..Default::default()
                    },
                );
            }
            desc_job.append(
                &note,
                0.0,
                egui::TextFormat {
                    font_id: FontId::proportional(DESC_FONT),
                    color: t.text_muted,
                    ..Default::default()
                },
            );
            let galley = ui.fonts_mut(|f| f.layout_job(desc_job));
            let top_h = if matches!(o.kind, OptKind::IntRange { .. } | OptKind::Action { .. }) {
                ROW_H.max(30.0)
            } else {
                ROW_H
            };
            let h = top_h + galley.size().y + 12.0;
            let (r, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
            let inner = Rect::from_min_max(r.min, Pos2::new(r.max.x, r.max.y - 1.0));
            let p = ui.painter().clone();
            p.rect_filled(inner, 0.0, if resp.hovered() { t.hover } else { t.panel_alt });
            let top = Rect::from_min_size(r.min, Vec2::new(w, top_h));
            p.vline(r.min.x + col - 4.0, top.y_range(), egui::Stroke::new(1.0, t.border_subtle));
            let dim = disabled;
            let tc = if dim { t.text_dim } else { t.text };
            let label_rect = Rect::from_min_max(
                Pos2::new(r.min.x + 22.0, top.min.y),
                Pos2::new((r.min.x + 22.0 + (col - 28.0).max(1.0)).min(r.min.x + col - 6.0), top.max.y),
            );
            paint_clipped_label(ui, &p, label_rect, &rustudio_core::i18n::t(o.label), font.clone(), tc);
            p.galley(Pos2::new(r.min.x + 22.0, top.max.y + 4.0), galley, t.text_muted);
            let vx = r.min.x + col;
            let vr = Rect::from_min_max(Pos2::new(vx, top.min.y), Pos2::new(top.max.x, top.max.y - 1.0));
            let vresp = ui.interact(
                vr,
                egui::Id::new(("rustudio_option_value", i)),
                if disabled || matches!(o.kind, OptKind::IntRange { .. } | OptKind::Action { .. }) {
                    Sense::hover()
                } else {
                    Sense::click()
                },
            );
            if ui.clip_rect().intersects(vr) {
                self.hits.push((Hit::Opt(i), vr.intersect(ui.clip_rect())));
            }
            match (o.kind, rs::shown(o)) {
                (OptKind::Bool, Shown::Bool(b)) => {
                    let br = Rect::from_center_size(Pos2::new(vx + 10.0, top.center().y), Vec2::splat(16.0));
                    let on = if dim { t.text_dim } else { t.accent };
                    if b {
                        p.rect_filled(br, 3.0, on);
                        crate::plush::paint(&p, br.shrink(2.0), "check", t.text_on_accent);
                    } else {
                        p.rect_filled(br, 3.0, t.checkbox_bg);
                        p.rect_stroke(br, 3.0, egui::Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
                    }
                    if vresp.clicked() {
                        rs::set_bool(o.key, !b);
                    }
                }
                (OptKind::Choice(items), Shown::Choice(_)) if o.key == "fps" => {
                    let ei = DEFS.len() + i;
                    let fmt = |f: f32| if f.fract() == 0.0 { format!("{}", f as u32) } else { format!("{f}") };
                    let current = rs::fps_limit();
                    let arrow = Rect::from_min_max(Pos2::new(top.max.x - 20.0, top.min.y + 1.0), Pos2::new(top.max.x - 2.0, top.max.y - 2.0));
                    let id = egui::Id::new(("rustudio_option_choice", i));
                    let editing = self.editing.as_ref().is_some_and(|(e, _)| *e == ei);
                    if editing && !disabled {
                        let er = Rect::from_min_max(Pos2::new(vx + 1.0, top.min.y + 1.0), Pos2::new(arrow.min.x - 2.0, top.max.y - 2.0));
                        let mut text = self.editing.as_ref().map(|(_, t)| t.clone()).unwrap_or_default();
                        let te = ui.put(
                            er,
                            egui::TextEdit::singleline(&mut text)
                                .id(egui::Id::new(("rustudio_option_edit", i)))
                                .hint_text("FPS (empty: Unlimited)")
                                .font(font.clone())
                                .margin(egui::Margin::symmetric(2, 1)),
                        );
                        if !te.has_focus() && !te.lost_focus() {
                            te.request_focus();
                        }
                        let enter = ui.input(|inp| inp.key_pressed(egui::Key::Enter));
                        let esc = ui.input(|inp| inp.key_pressed(egui::Key::Escape));
                        if esc {
                            self.editing = None;
                        } else if te.lost_focus() || enter {
                            let tr = text.trim();
                            if tr.is_empty()
                                || tr.eq_ignore_ascii_case("unlimited")
                                || tr.eq_ignore_ascii_case(&rustudio_core::i18n::t("Unlimited"))
                            {
                                rs::set_choice(o.key, "unlimited", items[0].0);
                            } else if let Some(f) = rs::parse_fps(tr) {
                                rs::set_choice(o.key, &fmt(f), items[0].0);
                            }
                            self.editing = None;
                        } else {
                            self.editing = Some((ei, text));
                        }
                    } else {
                        let label = current.map_or_else(
                            || rustudio_core::i18n::t("Unlimited").into_owned(),
                            |f| rustudio_core::i18n::t("{fps} FPS").replace("{fps}", &fmt(f)),
                        );
                        p.text(Pos2::new(vx + 3.0, top.center().y), egui::Align2::LEFT_CENTER, label, font.clone(), tc);
                        let on_arrow = ui.input(|inp| inp.pointer.interact_pos()).is_some_and(|q| arrow.contains(q));
                        if vresp.clicked() && !on_arrow && !disabled {
                            self.editing = Some((ei, current.map(fmt).unwrap_or_default()));
                        }
                        if vresp.clicked() && on_arrow && !disabled {
                            egui::Popup::open_id(ui.ctx(), id);
                        }
                    }
                    crate::plush::paint(&p, arrow.shrink(3.0), "caret-down-filled", if disabled { t.text_dim } else { tc });
                    let width = vr.width().clamp(140.0, 320.0);
                    let mut picked = None;
                    egui::Popup::new(id, ui.ctx().clone(), egui::PopupAnchor::Position(vr.left_bottom()), ui.layer_id())
                        .kind(egui::PopupKind::Menu)
                        .open_memory(None)
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
                        .width(width)
                        .frame(
                            egui::Frame::popup(ui.style())
                                .fill(t.popup_bg)
                                .stroke(egui::Stroke::new(1.0, t.border))
                                .inner_margin(egui::Margin::same(3))
                                .corner_radius(6),
                        )
                        .show(|ui| {
                            ui.set_width(width - 6.0);
                            ui.spacing_mut().item_spacing = Vec2::ZERO;
                            for (n, (v, s)) in items.iter().enumerate() {
                                let sel = rs::parse_fps(v) == current;
                                let (ir, iresp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 21.0), Sense::click());
                                if sel {
                                    ui.painter().rect_filled(ir, 4.0, t.selection);
                                } else if iresp.hovered() {
                                    ui.painter().rect_filled(ir, 4.0, t.hover);
                                }
                                let itc = if sel { t.selection_text } else { t.text };
                                ui.painter().text(Pos2::new(ir.min.x + 6.0, ir.center().y), egui::Align2::LEFT_CENTER, *s, FontId::proportional(FONT), itc);
                                if iresp.clicked() {
                                    picked = Some(n);
                                }
                            }
                        });
                    if let Some(n) = picked {
                        rs::set_choice(o.key, items[n].0, items[0].0);
                        self.editing = None;
                    }
                }
                (OptKind::Choice(items), Shown::Choice(sel)) => {
                    let screen = ui.ctx().content_rect();
                    let native_ppp = ui.ctx().native_pixels_per_point().unwrap_or(1.0).max(0.5);
                    let longer_px = screen.width().max(screen.height()) * ui.ctx().pixels_per_point();
                    let min_comfortable_scale = (longer_px / (native_ppp * 1100.0)).clamp(0.75, 1.60) * 0.72;
                    let fmt_item = |val: &str, label: &str| -> String {
                        // The choice's display text is a user-facing string, so it
                        // goes through the catalog like the label does. Numeric
                        // entries (percentages, scales) are not in the catalog and
                        // fall back to themselves.
                        let label = rustudio_core::i18n::t(label).into_owned();
                        if o.key == "ui_scale" && val != "auto" {
                            if let Ok(pct) = val.parse::<f32>() {
                                if (pct / 100.0) < min_comfortable_scale {
                                    return rustudio_core::i18n::t("{label} (too small for your screen)").replace("{label}", &label);
                                }
                            }
                        }
                        label
                    };
                    let text = items
                        .get(sel)
                        .map(|x| fmt_item(x.0, x.1))
                        .unwrap_or_else(|| {
                            if o.key == "ui_scale" {
                                rs::ui_scale().map_or_else(
                                    || rustudio_core::i18n::t("Auto").into_owned(),
                                    |s| rustudio_core::i18n::t("{percent}% (Custom)")
                                        .replace("{percent}", &format!("{:.0}", s * 100.0)),
                                )
                            } else {
                                String::new()
                            }
                        });
                    p.text(Pos2::new(vx + 3.0, top.center().y), egui::Align2::LEFT_CENTER, &text, font.clone(), tc);
                    let id = egui::Id::new(("rustudio_option_choice", i));
                    if vresp.clicked() {
                        egui::Popup::open_id(ui.ctx(), id);
                    }
                    let width = vr.width().clamp(210.0, 340.0);
                    let mut picked = None;
                    egui::Popup::new(id, ui.ctx().clone(), egui::PopupAnchor::Position(vr.left_bottom()), ui.layer_id())
                        .kind(egui::PopupKind::Menu)
                        .open_memory(None)
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
                        .width(width)
                        .frame(
                            egui::Frame::popup(ui.style())
                                .fill(t.popup_bg)
                                .stroke(egui::Stroke::new(1.0, t.border))
                                .inner_margin(egui::Margin::same(3))
                                .corner_radius(6),
                        )
                        .show(|ui| {
                            ui.set_width(width - 6.0);
                            ui.spacing_mut().item_spacing = Vec2::ZERO;
                            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                                for (n, (val, s)) in items.iter().enumerate() {
                                    let label = fmt_item(val, s);
                                    let (ir, iresp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 21.0), Sense::click());
                                    if n == sel {
                                        ui.painter().rect_filled(ir, 4.0, t.selection);
                                    } else if iresp.hovered() {
                                        ui.painter().rect_filled(ir, 4.0, t.hover);
                                    }
                                    let itc = if n == sel { t.selection_text } else { t.text };
                                    ui.painter().text(Pos2::new(ir.min.x + 6.0, ir.center().y), egui::Align2::LEFT_CENTER, &label, FontId::proportional(FONT), itc);
                                    if iresp.clicked() {
                                        picked = Some(n);
                                    }
                                }
                            });
                        });
                    if let Some(n) = picked {
                        rs::set_choice(o.key, items[n].0, items[0].0);
                    }
                }
                (OptKind::Path, Shown::Path(path)) => {
                    let ei = DEFS.len() + i;
                    let editing = self.editing.as_ref().is_some_and(|(e, _)| *e == ei);
                    if editing && !disabled {
                        let er = Rect::from_min_max(Pos2::new(vx + 1.0, top.min.y + 1.0), Pos2::new(top.max.x - 2.0, top.max.y - 2.0));
                        let mut text = self.editing.as_ref().map(|(_, t)| t.clone()).unwrap_or_default();
                        let te = ui.put(
                            er,
                            egui::TextEdit::singleline(&mut text)
                                .id(egui::Id::new(("rustudio_option_edit", i)))
                                .font(font.clone())
                                .margin(egui::Margin::symmetric(2, 1)),
                        );
                        if !te.has_focus() && !te.lost_focus() {
                            te.request_focus();
                        }
                        let enter = ui.input(|inp| inp.key_pressed(egui::Key::Enter));
                        let esc = ui.input(|inp| inp.key_pressed(egui::Key::Escape));
                        if esc {
                            self.editing = None;
                        } else if te.lost_focus() || enter {
                            rs::set_path(o.key, &text);
                            self.editing = None;
                        } else {
                            self.editing = Some((ei, text));
                        }
                    } else {
                        let (lbl, col) = if path.is_empty() { (rustudio_core::i18n::t("(off)").into_owned(), t.text_dim) } else { (path.clone(), tc) };
                        p.text(Pos2::new(vx + 3.0, top.center().y), egui::Align2::LEFT_CENTER, lbl, font.clone(), col);
                        if vresp.clicked() {
                            self.editing = Some((ei, path));
                        }
                    }
                }
                (OptKind::IntRange { min, max, suffix }, Shown::Int(val)) => {
                    if disabled {
                        p.text(
                            Pos2::new(vx + 3.0, top.center().y),
                            egui::Align2::LEFT_CENTER,
                            format!("{val}{suffix}"),
                            font.clone(),
                            tc,
                        );
                    } else {
                        let er = Rect::from_min_max(
                            Pos2::new(vx + 2.0, top.min.y + 3.0),
                            Pos2::new((vx + 110.0).min(top.max.x - 4.0), top.max.y - 3.0),
                        );
                        let mut cur = val.clamp(min, max);
                        let resp = ui.put(
                            er,
                            egui::DragValue::new(&mut cur)
                                .range(min..=max)
                                .speed(0.25)
                                .suffix(suffix),
                        );
                        if resp.changed() {
                            rs::set_int(o.key, cur);
                        }
                    }
                }
                (OptKind::Action { button }, Shown::Action) => {
                    let btn_w = ui
                        .fonts_mut(|f| f.layout_no_wrap(button.to_string(), font.clone(), tc).size().x)
                        + 18.0;
                    let br = Rect::from_min_max(
                        Pos2::new(vx + 2.0, top.min.y + 3.0),
                        Pos2::new((vx + 2.0 + btn_w).min(top.max.x - 4.0), top.max.y - 3.0),
                    );
                    let bresp = ui.interact(
                        br,
                        egui::Id::new(("rustudio_option_action", i)),
                        if disabled { Sense::hover() } else { Sense::click() },
                    );
                    let fill = if disabled {
                        t.panel_alt
                    } else if bresp.hovered() {
                        t.pill_hover
                    } else {
                        t.pill_bg
                    };
                    p.rect_filled(br, 5.0, fill);
                    p.rect_stroke(br, 5.0, egui::Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
                    p.text(br.center(), egui::Align2::CENTER_CENTER, button, font.clone(), tc);
                    if !disabled && bresp.clicked() && o.key == "virtual_mouse_reset_layout" {
                        rs::request_virtual_mouse_reset();
                    }
                    if !disabled && bresp.clicked() && o.key == "welcome_replay" {
                        rs::set_welcome_done(false);
                        rs::request_welcome_replay();
                    }
                }
                _ => {}
            }
        }
    }
}

/// Paints a single-line label clipped and ellipsized to `rect`'s width so it
/// never bleeds across a column divider.
fn paint_clipped_label(
    ui: &egui::Ui,
    p: &egui::Painter,
    rect: Rect,
    text: &str,
    font: FontId,
    color: Color32,
) -> Rect {
    let max_w = rect.width().max(1.0);
    let mut job = egui::text::LayoutJob::single_section(
        text.to_string(),
        egui::TextFormat {
            font_id: font,
            color,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w);
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let size = galley.size();
    let pos = Pos2::new(rect.min.x, rect.center().y - size.y * 0.5);
    let clip = rect.intersect(p.clip_rect());
    p.with_clip_rect(clip).galley(pos, galley, color);
    Rect::from_min_size(pos, size)
}

/// A grid category header: the caret and the spaced bold name.
fn paint_category(ui: &egui::Ui, r: Rect, cat: &str, open: bool) {
    let t = crate::studio_ui::theme::current();
    let p = ui.painter();
    let tri = Rect::from_center_size(Pos2::new(r.min.x + 9.0, r.center().y), Vec2::splat(12.0));
    crate::plush::paint(p, tri, if open { "caret-down-filled" } else { "caret-right-filled" }, t.text_muted);
    let mut job = egui::text::LayoutJob::default();
    job.append(
        cat,
        0.0,
        egui::TextFormat {
            font_id: FontId::new(FONT, egui::FontFamily::Name("bold".into())),
            color: t.text,
            extra_letter_spacing: 1.5,
            ..Default::default()
        },
    );
    let g = ui.fonts_mut(|f| f.layout_job(job));
    p.galley(Pos2::new(r.min.x + 22.0, r.center().y - g.size().y / 2.0), g, t.text);
}

// ------------------------------------------------------------------ Luau (settings())

/// Reads settings().<item>.<member> for a row in the store: None for
/// members the dialog doesn't have (the generic path answers those).
pub fn lua_get(lua: &mlua::Lua, class: &str, key: &str) -> mlua::Result<Option<mlua::Value>> {
    use mlua::Value;
    let Some(i) = index(class, key) else { return Ok(None) };
    let d = &DEFS[i];
    let v = store().read().unwrap().vals[i].clone();
    let rt_err = |m: String| mlua::Error::RuntimeError(m);
    Ok(Some(match (d.kind, v) {
        (Kind::ReadOnly, _) => match key {
            "RobloxVersion" => Value::String(lua.create_string(version())?),
            k => Value::Integer(live(k).unwrap_or(0)),
        },
        // Qt types have no Luau form (Studio: "Unable to get property Font, type QFont").
        (Kind::Font, _) => return Err(rt_err(format!("Unable to get property {key}, type QFont"))),
        (Kind::Dir, _) => return Err(rt_err(format!("Unable to get property {key}, type QDir"))),
        (Kind::Bool, Val::Bool(b)) => Value::Boolean(b),
        (Kind::Int, Val::Num(n)) => Value::Integer(n.round() as i64),
        (Kind::Float, Val::Num(n)) => Value::Number(n),
        // Theme is a StudioTheme object and DisplayLanguage a string in
        // Studio; rustudio has neither object, so they're left unanswered.
        (Kind::Enum(en, _), Val::Enum(_)) if en == "StudioTheme" || en == "Language" => return Ok(None),
        (Kind::Enum(en, _), Val::Enum(e)) => match rustudio_engine::ltypes::LEnumItem::from_value(en, e) {
            Some(item) => rustudio_engine::ltypes::enum_value(lua, item)?,
            None => return Ok(None),
        },
        (Kind::Color, Val::Color(c)) => Value::UserData(lua.create_userdata(rustudio_engine::ltypes::LColor3(c))?),
        (Kind::Str, Val::Str(s)) => Value::String(lua.create_string(s)?),
        _ => return Ok(None),
    }))
}

/// settings().<item>.<member> = value: Ok(Some(changed)) when the store took
/// it (changed: the stored value differs), None for a member without a row.
pub fn lua_set(class: &str, key: &str, value: &mlua::Value) -> mlua::Result<Option<bool>> {
    use mlua::Value;
    let Some(i) = index(class, key) else { return Ok(None) };
    let d = &DEFS[i];
    let bad = |want: &str| {
        mlua::Error::RuntimeError(format!("Unable to assign property {key}. {want} expected, got {}", value.type_name()))
    };
    let num = |v: &Value| -> Option<f64> {
        match v {
            Value::Integer(n) => Some(*n as f64),
            Value::Number(n) => Some(*n),
            // Studio converts a string; one that isn't a number reads as 0.
            Value::String(s) => Some(s.to_str().ok()?.trim().parse::<f64>().unwrap_or(0.0)),
            _ => None,
        }
    };
    let nv = match d.kind {
        Kind::ReadOnly => {
            return Err(mlua::Error::RuntimeError(format!("Unable to assign property {key}. Property is read only")));
        }
        Kind::Font | Kind::Dir => return Ok(None),
        // Studio takes any value for a bool setting (truthiness) and reads
        // anything that isn't a number or a numeric string as 0 for a number
        // one (api-walk: write-table ok's bool rule).
        Kind::Bool => Val::Bool(!matches!(value, Value::Nil | Value::Boolean(false))),
        Kind::Int => Val::Num(num(value).unwrap_or(0.0).trunc()),
        Kind::Float => Val::Num(num(value).unwrap_or(0.0)),
        Kind::Str => match value {
            Value::String(s) => Val::Str(s.to_str()?.to_string()),
            Value::Integer(_) | Value::Number(_) => Val::Str(num(value).map(|n| n.to_string()).unwrap_or_default()),
            _ => return Err(bad("string")),
        },
        Kind::Enum(en, items) => {
            if en == "StudioTheme" || en == "Language" {
                return Ok(None);
            }
            let e = enum_from_lua(value, en, items).ok_or_else(|| match value {
                Value::UserData(_) | Value::Integer(_) | Value::Number(_) | Value::String(_) => bad(&format!("Enum.{en}")),
                _ => bad("EnumItem, number, or string"),
            })?;
            if !items.iter().any(|x| x.1 == e) {
                return Err(bad(&format!("Enum.{en}")));
            }
            Val::Enum(e)
        }
        Kind::Color => match value {
            Value::UserData(u) if u.borrow::<rustudio_engine::ltypes::LColor3>().is_ok() => Val::Color(u.borrow::<rustudio_engine::ltypes::LColor3>()?.0),
            _ => return Err(bad("Color3")),
        },
    };
    let changed = set(class, key, nv);
    Ok(Some(changed))
}

/// The store as the engine sees it (crates/rustudio-engine/src/domains/settings_host.rs): the hook
/// `init` installs, for the settings() items the `services` domain answers
/// and the runtime's ScriptTimeoutLength. One for the process.
struct Host;

static HOST: Host = Host;

impl rustudio_engine::runtime::domains::settings_host::StudioSettingsHost for Host {
    fn lua_get(&self, lua: &mlua::Lua, class: &str, key: &str) -> mlua::Result<Option<mlua::Value>> {
        lua_get(lua, class, key)
    }

    fn lua_set(&self, class: &str, key: &str, value: &mlua::Value) -> mlua::Result<Option<bool>> {
        lua_set(class, key, value)
    }

    fn num(&self, class: &str, prop: &str, or: f64) -> f64 {
        num(class, prop, or)
    }
}

/// An EnumItem of `en`, its number, or an item's name.
fn enum_from_lua(v: &mlua::Value, en: &str, items: &[(&str, u32, &str)]) -> Option<u32> {
    match v {
        mlua::Value::UserData(u) => {
            let e = u.borrow::<rustudio_engine::ltypes::LEnumItem>().ok()?;
            (e.enum_type == en).then_some(e.value)
        }
        mlua::Value::Integer(n) => u32::try_from(*n).ok(),
        mlua::Value::Number(n) if n.fract() == 0.0 && *n >= 0.0 => Some(*n as u32),
        mlua::Value::String(s) => {
            let s = s.to_str().ok()?;
            items.iter().find(|x| x.0 == &*s).map(|x| x.1)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    /// These tests write the process-wide settings store and the engine's own
    /// copies of those values, so they must not interleave with each other.
    static SETTINGS_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn settings_guard() -> std::sync::MutexGuard<'static, ()> {
        SETTINGS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The bug behind `quality level 1.00` / `tier low` x1602 while the governor
    /// reported `q at max level` x527: a Studio default nobody touched was
    /// pushed on load and won over the visible Graphics quality preset.
    #[test]
    fn the_factory_quality_level_does_not_override_the_preset() {
        let i = index("RenderSettings", "EditQualityLevel").unwrap();
        let d = &DEFS[i];
        let default = d.default_val();
        let Val::Enum(v) = default else { panic!("EditQualityLevel is an enum") };
        assert_eq!(shown(d, &default), "Level 01", "Studio's factory default");
        assert!(
            !edit_quality_is_explicit(v, &default, false),
            "loading the default must leave quality adaptive"
        );
        assert!(
            edit_quality_is_explicit(v, &default, true),
            "the user picking that same level is a choice"
        );
        assert!(edit_quality_is_explicit(0, &default, false), "Automatic");
        assert!(edit_quality_is_explicit(5, &default, false), "Level 05");
    }

    /// The wiring, not just the predicate: loading the default clears the
    /// override so `quality_profile` falls through to the preset.
    #[test]
    fn loading_the_default_clears_the_override() {
        let _g = settings_guard();
        let i = index("RenderSettings", "EditQualityLevel").unwrap();
        let previous = rustudio_core::rustudio_settings::edit_quality_level();
        apply(i, false);
        assert_eq!(
            rustudio_core::rustudio_settings::edit_quality_level(),
            None,
            "the adaptive preset must win"
        );
        apply(i, true);
        assert_eq!(
            rustudio_core::rustudio_settings::edit_quality_level(),
            Some(1),
            "an explicit pick still pins the level"
        );
        rustudio_core::rustudio_settings::set_edit_quality_level(previous);
    }

    #[test]
    fn has_effect_names_exist() {
        for (c, p) in super::HAS_EFFECT {
            assert!(super::index(c, p).is_some(), "{c}.{p}");
        }
    }

    use super::*;

    #[test]
    fn schema_is_consistent() {
        // One row per member; every page listed; the dialog's counts.
        let mut seen = std::collections::HashSet::new();
        for d in DEFS {
            assert!(seen.insert((d.class, d.prop)), "{}.{} twice", d.class, d.prop);
            assert!(PAGES.contains(&d.page), "{}", d.page);
            assert!(rustudio_engine::runtime::domains::settings_host::is_item_class(d.class), "{}", d.class);
        }
        let count = |p: &str| DEFS.iter().filter(|d| d.page == p).count();
        assert_eq!(count("Selection"), 25);
        assert_eq!(count("Diagnostics"), 8);
        assert_eq!(count("Network"), 13);
        assert_eq!(count("Rendering"), 11);
        // Studio's defaults as Vinegar answered them.
        assert_eq!(DEFS[index("Studio", "Camera Speed").unwrap()].default_val(), Val::Num(1.5));
        assert_eq!(shown(&DEFS[index("Studio", "Select Color").unwrap()], &DEFS[index("Studio", "Select Color").unwrap()].default_val()), "[25, 153, 255]");
        assert_eq!(shown(&DEFS[index("Studio", "Hover Over Color").unwrap()], &DEFS[index("Studio", "Hover Over Color").unwrap()].default_val()), "[178, 229, 255]");
        let d = &DEFS[index("Studio", "Output Font").unwrap()];
        assert_eq!(shown(d, &d.default_val()), "Fira Mono : 10pt, Normal");
        let d = &DEFS[index("RenderSettings", "EditQualityLevel").unwrap()];
        assert_eq!(shown(d, &d.default_val()), "Level 01");
        let d = &DEFS[index("PhysicsSettings", "PhysicsEnvironmentalThrottle").unwrap()];
        assert_eq!(shown(d, &d.default_val()), "Default Auto");
        let d = &DEFS[index("Studio", "Line Thickness").unwrap()];
        assert_eq!(shown(d, &d.default_val()), "0.04");
    }

    #[test]
    fn json_round_trip() {
        for d in DEFS {
            if matches!(d.kind, Kind::ReadOnly) {
                continue;
            }
            let v = d.default_val();
            assert_eq!(from_json(d, &to_json(d, &v)).as_ref(), Some(&v), "{}", d.label);
        }
    }

    #[test]
    fn explicit_allow_sleep_false_keeps_dynamic_body_awake() {
        use rustudio_core::doc::Document;
        use rustudio_physics::physics::Physics;

        // The overrides are process-global. Run each case in a fresh store.
        if let Ok(expected) = std::env::var("RUSTUDIO_TEST_EXPECT_AWAKE") {
            crate::studio_hooks::install();
            let mut doc = Document::new_place();
            let ws = doc.workspace().unwrap();
            doc.set_prop_live(ws, rbx_dom_weak::ustr("Gravity"), rbx_dom_weak::types::Variant::Float32(0.0));
            doc.dom.insert(ws, rbx_dom_weak::InstanceBuilder::new("Part")
                .with_property("Anchored", false)
                .with_property("CFrame", rbx_dom_weak::types::CFrame::new(
                    rbx_dom_weak::types::Vector3::new(0.0, 20.0, 0.0),
                    rbx_dom_weak::types::Matrix3::identity(),
                )));
            let mut physics = Physics::new(&mut doc);
            assert_eq!(physics.awake(), 1);
            for _ in 0..720 {
                physics.step(&mut doc, 1.0 / 240.0);
            }
            assert_eq!(physics.awake(), expected.parse::<usize>().unwrap());
            return;
        }

        let path = std::env::temp_dir().join(format!("rustudio-sleep-{}.json", std::process::id()));
        for (allow_sleep, awake) in [(false, "1"), (true, "0")] {
            std::fs::write(&path, format!(r#"{{"PhysicsSettings.AllowSleep":{allow_sleep}}}"#)).unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "studio_settings::tests::explicit_allow_sleep_false_keeps_dynamic_body_awake"])
                .env("RUSTUDIO_STUDIO_SETTINGS", &path)
                .env("RUSTUDIO_SOLVER", "rapier")
                .env("RUSTUDIO_TEST_EXPECT_AWAKE", awake)
                .output().unwrap();
            let _ = std::fs::remove_file(&path);
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        }
    }

    /// settings() as Studio has it (Vinegar 0.747, checks/studio-settings/
    /// inventory.md): Instances, PluginSecurity members readable from the
    /// command bar, RobloxScript ones refused, writes reaching the store and
    /// firing Changed, read-only and QFont members refused, game scripts
    /// kept out of settings() altogether.
    #[test]
    fn luau_settings_reads_and_writes_the_store() {
        use rustudio_engine::runtime::security::{with_main_identity, COMMAND, GAME};
        let rt = crate::studio_hooks::new_runtime().unwrap();
        let mut w = rustudio_engine::runtime::World::new(rustudio_core::doc::Document::new_place(), rustudio_engine::runtime::RunMode::Run);
        w.side = rustudio_engine::runtime::Side::Server;
        rt.enter(w);
        rt.bind_globals().unwrap();
        let run = |id: u8, code: &str| -> String {
            with_main_identity(&rt.lua, id, || rt.lua.load(code).set_name("=harness").eval::<String>())
                .unwrap_or_else(|e| format!("ERR {e}"))
        };
        let out = run(
            COMMAND,
            r#"local s = settings()
            local kids = {}
            for _, c in s:GetChildren() do table.insert(kids, c.ClassName .. "=" .. c.Name) end
            return table.concat({s.Name, s.ClassName, s.Studio.ClassName, s:GetService("PhysicsSettings").Name,
                table.concat(kids, ","), tostring(s.Studio["Camera Speed"]), tostring(s.Studio["Select Color"]),
                tostring(s.Rendering.EditQualityLevel), tostring(s.Physics.AllowSleep),
                select(2, pcall(function() return s.Studio["Camera Pan Speed"] end)),
                select(2, pcall(function() return s.Studio.Font end)),
                select(2, pcall(function() s.Diagnostics.InstanceCount = 3 end))}, " | ")"#,
        );
        let parts: Vec<&str> = out.split(" | ").collect();
        assert_eq!(parts.len(), 12, "{out}");
        assert_eq!(&parts[..4], ["Global Settings", "GlobalSettings", "Studio", "Physics"], "{out}");
        assert_eq!(
            parts[4],
            "GameSettings=Game Options,LuaSettings=Lua,DebugSettings=Diagnostics,PhysicsSettings=Physics,\
             Studio=Studio,NetworkSettings=Network,RenderSettings=Rendering,TaskScheduler=Task Scheduler"
        );
        assert_eq!(parts[5], "1.5", "{out}");
        assert!(parts[6].starts_with("0.1, 0.6"), "{out}");
        assert_eq!(parts[7], "Enum.QualityLevel.Level01", "{out}");
        assert_eq!(parts[8], "true", "{out}");
        assert!(parts[9].contains("lacking capability RobloxScript"), "{out}");
        assert!(parts[10].contains("Unable to get property Font, type QFont"), "{out}");
        assert!(parts[11].contains("read only"), "{out}");

        // Writes reach the store (rows nothing else in the tests reads) and
        // fire Changed; the store's value comes back.
        let out = run(
            COMMAND,
            r#"local st = settings().Studio
            SEEN = {}
            st.Changed:Connect(function(p) table.insert(SEEN, p) end)
            st["Tab Width"] = 2
            st["Show Whitespace"] = true
            st["Whitespace Color"] = Color3.fromRGB(255, 0, 0)
            st["Auto Indent Rule"] = Enum.AutoIndentRule.Relative
            local bad = select(2, pcall(function() st["Auto Indent Rule"] = Enum.QualityLevel.Level01 end))
            return table.concat({st["Tab Width"], tostring(st["Show Whitespace"]), tostring(st["Whitespace Color"]),
                tostring(st["Auto Indent Rule"]), tostring(bad)}, " | ")"#,
        );
        assert_eq!(get("Studio", "Tab Width"), Some(Val::Num(2.0)), "{out}");
        assert_eq!(get("Studio", "Show Whitespace"), Some(Val::Bool(true)), "{out}");
        assert_eq!(get("Studio", "Whitespace Color"), Some(Val::Color([1.0, 0.0, 0.0])), "{out}");
        assert_eq!(get("Studio", "Auto Indent Rule"), Some(Val::Enum(2)), "{out}");
        assert!(out.starts_with("2 | true | 1, 0, 0 | Enum.AutoIndentRule.Relative | "), "{out}");
        for _ in 0..3 {
            rt.step(1.0 / 60.0);
        }
        let seen = run(COMMAND, "return table.concat(SEEN, \",\")");
        assert_eq!(seen, "Tab Width,Show Whitespace,Whitespace Color,Auto Indent Rule");
        for (p, d) in [("Tab Width", Val::Num(4.0)), ("Show Whitespace", Val::Bool(false)), ("Auto Indent Rule", Val::Enum(1))] {
            set("Studio", p, d);
        }
        let i = index("Studio", "Whitespace Color").unwrap();
        set("Studio", "Whitespace Color", DEFS[i].default_val());

        // Game scripts can't reach settings() at all.
        let out = run(GAME, "return tostring(select(2, pcall(settings)))");
        assert!(out.contains("lacking capability Plugin"), "{out}");
    }

    #[test]
    fn parses_typed_values() {
        let d = &DEFS[index("Studio", "Select Color").unwrap()];
        assert_eq!(parse(d, "[255, 0, 51]"), Some(Val::Color([1.0, 0.0, 0.2])));
        assert_eq!(parse(d, "nope"), None);
        let d = &DEFS[index("Studio", "Font").unwrap()];
        assert_eq!(parse(d, "Fira Mono : 14pt, Normal"), Some(Val::Font("Fira Mono".into(), 14.0)));
        let d = &DEFS[index("Studio", "Tab Width").unwrap()];
        assert_eq!(parse(d, " 2 "), Some(Val::Num(2.0)));
    }

    #[test]
    fn script_color_preset_and_custom_transition() {
        let _g = settings_guard();
        // Apply Light preset (1)
        set("Studio", "Script Editor Color Preset", Val::Enum(1));
        let light_bg = script_colors().background;
        assert!(light_bg.r() > 230 && light_bg.g() > 230 && light_bg.b() > 230);

        // Manually editing a color switches preset back to Custom (3)
        set("Studio", "Background Color", Val::Color([0.1, 0.1, 0.1]));
        assert_eq!(get("Studio", "Script Editor Color Preset"), Some(Val::Enum(3)));

        // Restore defaults
        reset_all();
    }

    #[test]
    fn newly_wired_settings_sync_to_rustudio_settings() {
        let _g = settings_guard();
        set("Studio", "Show Diagnostics Bar", Val::Bool(true));
        assert!(rustudio_core::rustudio_settings::perf_overlay_enabled());
        set("Studio", "Show Diagnostics Bar", Val::Bool(false));
        assert!(!rustudio_core::rustudio_settings::perf_overlay_enabled());

        set("RenderSettings", "GraphicsMode", Val::Enum(6)); // Vulkan
        assert_eq!(rustudio_core::rustudio_settings::graphics_api_choice(), "vulkan");
        set("RenderSettings", "GraphicsMode", Val::Enum(1)); // Automatic
        assert_eq!(rustudio_core::rustudio_settings::graphics_api_choice(), "auto");

        set("Studio", "Auto-Recovery Interval (Minutes)", Val::Num(2.0));
        assert_eq!(rustudio_core::rustudio_settings::autosave_interval_secs(), 120);
        rustudio_core::rustudio_settings::set_autosave_interval_secs(
            rustudio_core::rustudio_settings::AUTOSAVE_INTERVAL_DEFAULT_SECS,
        );
        reset_all();
    }

    #[test]
    fn every_rustudio_opt_maps_to_a_subpage() {
        let valid = [
            RUSTUDIO_PERF_PAGE,
            RUSTUDIO_CONTROLS_PAGE,
            RUSTUDIO_PLUGINS_PAGE,
            RUSTUDIO_GENERAL_PAGE,
        ];
        for o in rustudio_core::rustudio_settings::OPTS {
            let p = rustudio_subpage_for_opt(o);
            assert!(valid.contains(&p), "option {} mapped to unexpected page {}", o.key, p);
        }
    }
}
