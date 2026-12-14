//! Dev Log: a bounded, in-app record of what the editor did, and a breakdown
//! of where the process's memory went.
//!
//! Why this exists: on a phone there is no console. `adb logcat` needs a cable
//! and a desktop, and the profiler needs a capture to be exported and opened
//! somewhere else. When something looks wrong — a stutter on a tab switch, a
//! jump in resident memory, a resolution that never climbs — the person holding
//! the device has no way to read what the app thinks it is doing. This is that
//! way: Settings → Dev Log, with copy buttons, so a report can be pasted
//! straight into a message.
//!
//! Two independent halves:
//!
//! * **The console** ([`push`]) is a ring of [`Entry`] with a hard cap on both
//!   count and total text bytes, so the log can never become the memory problem
//!   it is meant to diagnose. Oldest entries go first. [`set_paused`] freezes
//!   appending so a line can be read and copied without moving.
//! * **The memory breakdown** ([`set_bytes`]) is a registry of named byte
//!   counts that subsystems report as they allocate. [`mem_rows`] returns them
//!   in a fixed order next to the resident size, so the *unattributed* remainder
//!   is visible rather than hidden: a breakdown that always adds up to RSS
//!   would be lying.
//!
//! Nothing here is enabled by a flag: the caps make it cheap enough to always
//! keep, which is what makes it useful after something has already happened.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Instant;

/// Most entries kept. Older ones are dropped, and counted in [`dropped`].
pub const MAX_ENTRIES: usize = 4000;
/// Most text bytes kept, across all entries. The ring is bounded by whichever
/// of the two caps bites first, so a few huge lines cannot push everything
/// else out, and many small ones cannot grow without limit.
pub const MAX_TEXT_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

impl Level {
    pub fn label(self) -> &'static str {
        match self {
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
        }
    }
}

/// Which part of the app an entry came from. Keeps the console filterable
/// without parsing the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    General,
    Render,
    Ui,
    Memory,
    Script,
    Assets,
    Network,
    Input,
}

impl Area {
    pub const ALL: [Area; 8] = [
        Area::General,
        Area::Render,
        Area::Ui,
        Area::Memory,
        Area::Script,
        Area::Assets,
        Area::Network,
        Area::Input,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Area::General => "General",
            Area::Render => "Render",
            Area::Ui => "UI",
            Area::Memory => "Memory",
            Area::Script => "Script",
            Area::Assets => "Assets",
            Area::Network => "Network",
            Area::Input => "Input",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    /// Seconds since the first entry, so the timeline is monotonic.
    pub at: f64,
    pub level: Level,
    pub area: Area,
    pub text: String,
    /// How many times the same line arrived in a row after the first. A script
    /// erroring every frame must not evict the rest of the history, so repeats
    /// fold into the entry instead of pushing a new one.
    pub repeats: u32,
}

impl Entry {
    /// One console line, as it is shown and as it is copied.
    pub fn line(&self) -> String {
        let base = format!(
            "[{:>9.3}] {:<5} {:<7} {}",
            self.at,
            self.level.label(),
            self.area.label(),
            self.text
        );
        if self.repeats > 0 {
            format!("{base}  (x{})", self.repeats + 1)
        } else {
            base
        }
    }
}

struct Ring {
    entries: VecDeque<Entry>,
    text_bytes: usize,
    dropped: u64,
    paused: bool,
}

impl Ring {
    const fn new() -> Self {
        Self { entries: VecDeque::new(), text_bytes: 0, dropped: 0, paused: false }
    }

    fn push(&mut self, level: Level, area: Area, text: String) {
        if self.paused {
            return;
        }
        // The same line twice in a row folds into a repeat count. Without this
        // a per-frame script error fills the ring in a second and the events
        // that explain it are gone.
        if let Some(last) = self.entries.back_mut() {
            if last.level == level && last.area == area && last.text == text {
                last.repeats = last.repeats.saturating_add(1);
                return;
            }
        }
        self.text_bytes += text.len();
        self.entries.push_back(Entry { at: now(), level, area, text, repeats: 0 });
        while self.entries.len() > MAX_ENTRIES || self.text_bytes > MAX_TEXT_BYTES {
            match self.entries.pop_front() {
                Some(old) => {
                    self.text_bytes = self.text_bytes.saturating_sub(old.text.len());
                    self.dropped += 1;
                }
                None => break,
            }
        }
    }
}

static RING: Mutex<Ring> = Mutex::new(Ring::new());

fn start() -> &'static Instant {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now)
}

/// Seconds since the first Dev Log use. Monotonic, and cheap enough per entry.
pub fn now() -> f64 {
    start().elapsed().as_secs_f64()
}

pub fn push(level: Level, area: Area, text: impl Into<String>) {
    if let Ok(mut r) = RING.lock() {
        r.push(level, area, text.into());
    }
}

pub fn event(area: Area, text: impl Into<String>) {
    push(Level::Info, area, text);
}

pub fn warn(area: Area, text: impl Into<String>) {
    push(Level::Warn, area, text);
}

pub fn error(area: Area, text: impl Into<String>) {
    push(Level::Error, area, text);
}

/// A snapshot of the console, oldest first. Cloned so the lock is not held
/// while the UI lays out text.
pub fn entries() -> Vec<Entry> {
    RING.lock().map(|r| r.entries.iter().cloned().collect()).unwrap_or_default()
}

pub fn clear() {
    if let Ok(mut r) = RING.lock() {
        r.entries.clear();
        r.text_bytes = 0;
        r.dropped = 0;
    }
}

/// Freeze appending, so a line can be read and copied while the app runs.
pub fn set_paused(paused: bool) {
    if let Ok(mut r) = RING.lock() {
        r.paused = paused;
    }
}

pub fn paused() -> bool {
    RING.lock().map(|r| r.paused).unwrap_or(false)
}

/// How many entries the caps have dropped since the last [`clear`].
pub fn dropped() -> u64 {
    RING.lock().map(|r| r.dropped).unwrap_or(0)
}

/// Text bytes currently held (the ring's own footprint, reported in the
/// breakdown so the instrument accounts for itself).
pub fn text_bytes() -> usize {
    RING.lock().map(|r| r.text_bytes).unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Memory breakdown
// ---------------------------------------------------------------------------

/// A named allocation the app can account for. The order here is the order the
/// breakdown shows, biggest-picture first.
/// Which ledger a pool belongs to.
///
/// GPU memory is not process RSS. A Vulkan buffer or texture the driver holds
/// need not be resident in this process at all, so subtracting GPU bytes from
/// RSS is arithmetic on two different quantities. Doing it anyway produced
/// "Unattributed 0.0 MB" on a capture whose rows summed to 531.0 MB against a
/// 290.7 MB RSS -- the remainder clamped to zero instead of admitting the
/// subtraction was wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemKind {
    /// Resident in this process: counts against RSS.
    Cpu,
    /// Device memory: its own total, never subtracted from RSS.
    Gpu,
}

pub const MEM_KEYS: &[(&str, &str, MemKind)] = &[
    ("Font atlas (CPU)", "The glyph atlas image kept in RAM by epaint.", MemKind::Cpu),
    ("Font atlas (GPU)", "The same atlas as a GPU texture.", MemKind::Gpu),
    ("Atlas prewarm pool", "GPU textures made ahead of an atlas doubling, not yet used.", MemKind::Gpu),
    ("3D render targets", "Scene colour, depth, MSAA and post-FX textures at the current scale.", MemKind::Gpu),
    ("Panel snapshots", "Retained paint of inactive docked panels (Explorer / Properties / Output).", MemKind::Cpu),
    ("Texture pixels (loose)", "Decoded image pixels held in RAM before upload, capped by the texture cache.", MemKind::Cpu),
    ("Meshes", "GPU vertex + index slabs holding every loaded mesh.", MemKind::Gpu),
    ("Part textures (GPU)", "Uploaded part textures with their mip chains, SurfaceAppearance maps and emissive masks.", MemKind::Gpu),
    ("Material arrays (GPU)", "Studio's material albedo, surface and emission arrays, every layer and mip.", MemKind::Gpu),
    ("Material packs (CPU)", "Material packs' retained colour previews and shader constants in RAM.", MemKind::Cpu),
    ("Terrain (GPU)", "Terrain surface vertex buffers in the chunk map.", MemKind::Gpu),
    ("Grass (GPU)", "Decoration-grass vertex buffers in the chunk map.", MemKind::Gpu),
    ("Recycled buffers (GPU)", "Buffers held for reuse on brush edits: allocated, in no map, drawn by nothing.", MemKind::Gpu),
    ("Instances (GPU)", "Per-frame and static instance buffers.", MemKind::Gpu),
    ("Document (instances)", "Instance records and their child/parent lists in the live tree (estimated from the structures).", MemKind::Cpu),
    ("Document (properties)", "Property keys and values in the live tree (estimated).", MemKind::Cpu),
    ("Document (undo & journal)", "Undo/redo commands, the change journal and removed instances kept for undo (estimated).", MemKind::Cpu),
    ("Play DataModels", "The saved edit document and the side the editor is not showing; 0 while not playing.", MemKind::Cpu),
    ("Luau heaps", "Play VM heaps (server + client); 0 while not playing.", MemKind::Cpu),
    ("Bytecode cache", "Compiled Luau bytecode payloads retained by source (32 MiB cap on Android); excludes small map overhead.", MemKind::Cpu),
    ("Output log", "The Output panel's retained lines.", MemKind::Cpu),
    ("Dev Log buffer", "This console's own capped text.", MemKind::Cpu),
];

static MEM: Mutex<Vec<(&'static str, u64)>> = Mutex::new(Vec::new());

/// Report how many bytes `key` currently holds. Subsystems call this where
/// they allocate; the Dev Log only reads. Keys not in [`MEM_KEYS`] are kept
/// and shown after the known ones, so a new pool is visible without editing
/// this list.
/// The resident size's composition, from `/proc/self/status` (see
/// [`crate::platform::rss_split`]). Reported, **never subtracted**: it is a
/// breakdown of the same RSS the ledger already reads, so counting it as a
/// pool would double-count every byte.
static RSS_SPLIT: Mutex<Option<(u64, u64, u64)>> = Mutex::new(None);

pub fn set_rss_split(anon: u64, file: u64, shmem: u64) {
    if let Ok(mut s) = RSS_SPLIT.lock() {
        *s = Some((anon, file, shmem));
    }
}

pub fn rss_split() -> Option<(u64, u64, u64)> {
    RSS_SPLIT.lock().ok().and_then(|s| *s)
}

pub fn set_bytes(key: &'static str, bytes: u64) {
    let Ok(mut m) = MEM.lock() else { return };
    match m.iter_mut().find(|(k, _)| *k == key) {
        Some(row) => row.1 = bytes,
        None => m.push((key, bytes)),
    }
}

#[derive(Debug, Clone)]
pub struct MemRow {
    pub name: String,
    pub note: String,
    pub bytes: u64,
    /// Which ledger this row belongs to (see [`MemKind`]).
    pub kind: MemKind,
    /// False when no subsystem has reported this pool yet. H1's lesson: a
    /// figure the app cannot measure must not be printed as if it could, so
    /// these rows read "not measured" rather than a confident 0.0 MB.
    pub reported: bool,
}

/// The breakdown in display order, the resident size, and the part of **RSS**
/// no subsystem has accounted for.
///
/// Only [`MemKind::Cpu`] rows are subtracted from RSS. GPU rows are reported in
/// their own total ([`gpu_attributed_bytes`]) because device memory is a
/// different quantity; mixing them is what made the remainder clamp to zero.
/// The remainder is shown on purpose: it is the honest answer to "where did the
/// rest of the process go".
pub fn mem_rows() -> (Vec<MemRow>, u64, u64) {
    let reported = MEM.lock().map(|m| m.clone()).unwrap_or_default();
    let mut rows = Vec::new();
    let mut cpu = 0u64;
    for (key, note, kind) in MEM_KEYS {
        let found = reported.iter().find(|(k, _)| k == key);
        let bytes = found.map(|(_, b)| *b).unwrap_or(0);
        if *kind == MemKind::Cpu {
            cpu += bytes;
        }
        rows.push(MemRow {
            name: (*key).to_string(),
            note: (*note).to_string(),
            bytes,
            kind: *kind,
            reported: found.is_some(),
        });
    }
    for (key, bytes) in &reported {
        if MEM_KEYS.iter().any(|(k, _, _)| k == key) {
            continue;
        }
        // An unlisted pool is a subsystem's own report; those are RAM. A new
        // GPU pool has to be added to MEM_KEYS to be counted as device memory.
        cpu += bytes;
        rows.push(MemRow {
            name: (*key).to_string(),
            note: String::new(),
            bytes: *bytes,
            kind: MemKind::Cpu,
            reported: true,
        });
    }
    let rss = crate::platform::resident_bytes().unwrap_or(0);
    (rows, rss, rss.saturating_sub(cpu))
}

/// Bytes attributed to pools resident in this process.
pub fn cpu_attributed_bytes() -> u64 {
    mem_rows().0.iter().filter(|r| r.kind == MemKind::Cpu).map(|r| r.bytes).sum()
}

/// Bytes attributed to device memory. Its own total, not part of RSS.
pub fn gpu_attributed_bytes() -> u64 {
    mem_rows().0.iter().filter(|r| r.kind == MemKind::Gpu).map(|r| r.bytes).sum()
}

/// Bytes reported for one key, 0 if nothing has reported it yet.
pub fn bytes(key: &str) -> u64 {
    MEM.lock().ok().and_then(|m| m.iter().find(|(k, _)| *k == key).map(|(_, b)| *b)).unwrap_or(0)
}

/// Total bytes reported by subsystems (not RSS).
pub fn attributed_bytes() -> u64 {
    MEM.lock().map(|m| m.iter().map(|(_, b)| *b).sum()).unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Repaint attribution (a bounded tumbling window, independent of egui)
// ---------------------------------------------------------------------------

const REPAINT_WINDOW: std::time::Duration = std::time::Duration::from_secs(10);
const REPAINT_SITES_MAX: usize = 96;

struct RepaintSite {
    file: &'static str,
    line: u32,
    reason: String,
    count: u64,
}

#[derive(Default)]
struct RepaintTracker {
    since: Option<std::time::Instant>,
    passes: u64,
    immediate_passes: u64,
    requests: u64,
    sites: Vec<RepaintSite>,
    other_sites: u64,
}

impl RepaintTracker {
    fn record<'a>(
        &mut self,
        causes: impl IntoIterator<Item = (&'static str, u32, &'a str)>,
        immediate: bool,
        now: std::time::Instant,
    ) {
        if self.since.is_none_or(|start| now.duration_since(start) >= REPAINT_WINDOW) {
            *self = Self { since: Some(now), ..Self::default() };
        }
        self.passes += 1;
        self.immediate_passes += if immediate { 1 } else { 0 };
        for (file, line, reason) in causes {
            self.requests += 1;
            // Linear over at most 96 entries: repeated requests allocate no
            // String merely to look up a map key on the frame hot path.
            if let Some(site) = self.sites.iter_mut().find(|s| {
                s.line == line
                    && (std::ptr::eq(s.file, file) || s.file == file)
                    && s.reason.as_str() == reason
            }) {
                site.count += 1;
            } else if self.sites.len() < REPAINT_SITES_MAX {
                // Dynamic reasons must not create an unbounded key set.
                let reason = if reason.chars().count() > 120 {
                    format!("{}…", reason.chars().take(119).collect::<String>())
                } else {
                    reason.to_owned()
                };
                self.sites.push(RepaintSite { file, line, reason, count: 1 });
            } else {
                self.other_sites += 1;
            }
        }
    }

    fn rows(&self, now: std::time::Instant) -> RepaintSnapshot {
        let elapsed = self.since.map_or(0.0, |start| now.duration_since(start).as_secs_f64());
        let mut sites: Vec<_> = self
            .sites
            .iter()
            .map(|s| {
                let site = if s.reason.is_empty() {
                    format!("{}:{}", s.file, s.line)
                } else {
                    format!("{}:{} {}", s.file, s.line, s.reason)
                };
                (site, s.count)
            })
            .collect();
        if self.other_sites > 0 {
            sites.push(("(other call sites)".into(), self.other_sites));
        }
        sites.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        sites.truncate(32);
        RepaintSnapshot {
            elapsed_s: elapsed,
            passes: self.passes,
            immediate_passes: self.immediate_passes,
            requests: self.requests,
            sites,
        }
    }
}

static REPAINTS: Mutex<RepaintTracker> = Mutex::new(RepaintTracker {
    since: None,
    passes: 0,
    immediate_passes: 0,
    requests: 0,
    sites: Vec::new(),
    other_sites: 0,
});

#[derive(Clone, Debug)]
pub struct RepaintSnapshot {
    pub elapsed_s: f64,
    pub passes: u64,
    /// Passes whose predecessor requested another pass with effective delay 0.
    pub immediate_passes: u64,
    pub requests: u64,
    pub sites: Vec<(String, u64)>,
}

/// Attribute one UI pass's previous-pass repaint requests. `Context` already
/// collects these causes; this adds only aggregation, never another egui
/// repaint callback (eframe owns the sole callback used to wake winit).
pub fn note_repaint_causes<'a>(
    causes: impl IntoIterator<Item = (&'static str, u32, &'a str)>,
    immediate: bool,
) {
    if let Ok(mut r) = REPAINTS.lock() {
        r.record(causes, immediate, std::time::Instant::now());
    }
}

pub fn repaint_snapshot() -> RepaintSnapshot {
    REPAINTS.lock().map(|r| r.rows(std::time::Instant::now())).unwrap_or(RepaintSnapshot {
        elapsed_s: 0.0,
        passes: 0,
        immediate_passes: 0,
        requests: 0,
        sites: Vec::new(),
    })
}

fn append_repaint_report(out: &mut String) {
    let r = repaint_snapshot();
    out.push_str(&format!(
        "\n-- Repaint attribution ({:.1} s window; {} UI passes, {} after an immediate request, {} requests) --\n",
        r.elapsed_s, r.passes, r.immediate_passes, r.requests
    ));
    if r.sites.is_empty() {
        out.push_str("(no repaint requests in this window)\n");
    } else {
        for (site, count) in r.sites {
            out.push_str(&format!("{count:>7}  {site}\n"));
        }
    }
}

// ---------------------------------------------------------------------------
// Device / build facts, and the copyable report
// ---------------------------------------------------------------------------

static DEVICE: Mutex<Vec<(&'static str, String)>> = Mutex::new(Vec::new());

/// Record a fact about this device or build once (GPU, driver, version…).
pub fn set_device(key: &'static str, value: impl Into<String>) {
    let Ok(mut d) = DEVICE.lock() else { return };
    let value = value.into();
    match d.iter_mut().find(|(k, _)| *k == key) {
        Some(row) => row.1 = value,
        None => d.push((key, value)),
    }
}

pub fn device_rows() -> Vec<(String, String)> {
    DEVICE
        .lock()
        .map(|d| d.iter().map(|(k, v)| ((*k).to_string(), v.clone())).collect())
        .unwrap_or_default()
}

/// Format bytes the way the rest of the app does (MB with one decimal).
pub fn fmt_bytes(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb >= 1024.0 {
        format!("{:.2} GB", mb / 1024.0)
    } else {
        format!("{mb:.1} MB")
    }
}

/// Everything the Dev Log knows, as one plain-text block: the thing the
/// "Copy full report" button puts on the clipboard.
pub fn report_text() -> String {
    let mut out = String::new();
    out.push_str("RForge Dev Log report\n");
    out.push_str("=====================\n\n");
    out.push_str("-- Device / build --\n");
    for (k, v) in device_rows() {
        out.push_str(&format!("{k}: {v}\n"));
    }
    out.push_str("\n-- Graphics --\n");
    out.push_str(&crate::rustudio_settings::graphics_report_line());
    out.push('\n');
    out.push_str("\n-- Memory --\n");
    let (rows, rss, rest) = mem_rows();
    out.push_str(&format!("Resident (RSS): {}\n", fmt_bytes(rss)));
    if let Some((anon, file, shmem)) = rss_split() {
        out.push_str(&format!(
            "  heap (anon) {} | mapped files {} | shared / dma-buf {}\n",
            fmt_bytes(anon),
            fmt_bytes(file),
            fmt_bytes(shmem)
        ));
        out.push_str(
            "  (a large shared/file figure beside the GPU total means device memory is resident here after all)\n",
        );
    }
    out.push_str("-- in this process (counts against RSS) --\n");
    for r in rows.iter().filter(|r| r.kind == MemKind::Cpu) {
        let figure = if r.reported { fmt_bytes(r.bytes) } else { "not measured".to_string() };
        out.push_str(&format!("{:<26} {:>12}\n", r.name, figure));
    }
    out.push_str(&format!("{:<26} {:>10}\n", "Unattributed", fmt_bytes(rest)));
    // Device memory is a separate quantity: a Vulkan allocation need not be
    // resident here, so it is totalled on its own and never subtracted from RSS.
    out.push_str("-- GPU / device memory (not part of RSS) --\n");
    for r in rows.iter().filter(|r| r.kind == MemKind::Gpu) {
        let figure = if r.reported { fmt_bytes(r.bytes) } else { "not measured".to_string() };
        out.push_str(&format!("{:<26} {:>12}\n", r.name, figure));
    }
    out.push_str(&format!("{:<26} {:>10}\n", "GPU total", fmt_bytes(gpu_attributed_bytes())));
    out.push_str("\n-- Timings (cumulative ms; only while the Dev Log page is open) --\n");
    let (timings, counters) = crate::bench::split_totals();
    for (name, ms, calls) in &timings {
        out.push_str(&crate::bench::format_total(name, *ms, *calls));
        out.push('\n');
    }
    if timings.is_empty() && counters.is_empty() {
        out.push_str("(none: section timing is off unless the Dev Log page is open)\n");
    }
    if !counters.is_empty() {
        out.push_str("\n-- Gauges (mean reading) and events (total; not milliseconds) --\n");
        for (name, total, calls) in &counters {
            out.push_str(&crate::bench::format_total(name, *total, *calls));
            out.push('\n');
        }
    }
    append_repaint_report(&mut out);
    out.push_str("\n-- Console --\n");
    for e in entries() {
        out.push_str(&e.line());
        out.push('\n');
    }
    let dropped = dropped();
    if dropped > 0 {
        out.push_str(&format!("({dropped} older entries dropped by the cap)\n"));
    }
    out
}

/// 1 Hz telemetry for Play: the Dev Log page lives inside Settings and cannot
/// be open while playing, so the rows that explain the play-time spike would
/// starve exactly when they matter. This type decides when a sample is worth a
/// console line (kept in the report even with the page closed) and what the
/// one summary line on Play end says. One statm read + one allocator query per
/// sample; the two-document walk is Play-only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PlayTelemetry {
    /// Samples taken since Play entered.
    pub samples: u64,
    /// Resident high-water mark, bytes.
    pub peak_resident: u64,
    /// Luau (server + client) heap high-water mark, bytes.
    pub peak_luau: u64,
    /// Extra Play DataModels high-water mark, bytes.
    pub peak_docs: u64,
    last_posted_resident: u64,
    last_posted_luau: u64,
}

const MB: u64 = 1024 * 1024;

impl PlayTelemetry {
    pub const fn new() -> Self {
        Self {
            samples: 0,
            peak_resident: 0,
            peak_luau: 0,
            peak_docs: 0,
            last_posted_resident: 0,
            last_posted_luau: 0,
        }
    }

    /// One 1 Hz sample. Returns `Some(line)` when the movement since the last
    /// posted line is worth a console line (a >= 128 MB resident jump or a
    /// >= 64 MB Luau heap jump); the first sample only arms the baseline.
    pub fn sample(&mut self, resident: u64, luau: u64, docs: u64) -> Option<String> {
        self.samples += 1;
        self.peak_resident = self.peak_resident.max(resident);
        self.peak_luau = self.peak_luau.max(luau);
        self.peak_docs = self.peak_docs.max(docs);
        if self.samples == 1 {
            self.last_posted_resident = resident;
            self.last_posted_luau = luau;
            return None;
        }
        let dr = resident.saturating_sub(self.last_posted_resident);
        let dl = luau.saturating_sub(self.last_posted_luau);
        if dr >= 128 * MB || dl >= 64 * MB {
            self.last_posted_resident = resident;
            self.last_posted_luau = luau;
            return Some(format!(
                "play: {} MB resident (+{} MB) | Luau {} MB (+{} MB) | extra DataModels {} MB",
                resident / MB,
                dr / MB,
                luau / MB,
                dl / MB,
                docs / MB
            ));
        }
        None
    }

    /// The single line emitted when Play ends, with the high-water marks of
    /// the session: the answer to "where did the Play spike go?" leaves the
    /// console even when the page never opened.
    pub fn summary_line(&self) -> String {
        format!(
            "play ended: peaks over {} sample(s) - resident {} MB | Luau {} MB | extra DataModels {} MB",
            self.samples,
            self.peak_resident / MB,
            self.peak_luau / MB,
            self.peak_docs / MB
        )
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    /// The ring and the registries are process-global, so these tests share
    /// them. `reset` hands back the guard: holding it for the whole test is what
    /// keeps cargo's parallel test threads from interleaving.
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    pub(super) fn reset() -> std::sync::MutexGuard<'static, ()> {
        let guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        set_paused(false);
        if let Ok(mut s) = RSS_SPLIT.lock() {
            *s = None;
        }
        // MEM is process-global too: clear it or a test that replaces an
        // existing gauge sees order-dependent deltas under Cargo's scheduler.
        if let Ok(mut m) = MEM.lock() {
            m.clear();
        }
        guard
    }

    #[test]
    fn the_ring_drops_oldest_and_counts_them() {
        let _g = reset();
        for i in 0..(MAX_ENTRIES + 10) {
            event(Area::General, format!("line {i}"));
        }
        let e = entries();
        assert_eq!(e.len(), MAX_ENTRIES);
        assert_eq!(dropped(), 10);
        assert!(e[0].text.ends_with("10"), "oldest kept should be line 10: {}", e[0].text);
    }

    #[test]
    fn the_text_cap_bites_before_the_count_cap() {
        let _g = reset();
        // Distinct lines on purpose: identical consecutive ones fold into a
        // repeat count (the flood guard), which would never reach the cap.
        let big = "x".repeat(4096);
        for i in 0..(MAX_TEXT_BYTES / 4096 + 20) {
            event(Area::General, format!("{i} {big}"));
        }
        assert!(text_bytes() <= MAX_TEXT_BYTES, "{}", text_bytes());
        assert!(entries().len() < MAX_ENTRIES);
        assert!(dropped() > 0);
    }

    #[test]
    fn a_repeated_line_folds_instead_of_evicting_the_history() {
        let _g = reset();
        event(Area::General, "the thing that matters");
        for _ in 0..500 {
            error(Area::Script, "same error every frame");
        }
        let e = entries();
        assert_eq!(e.len(), 2, "the flood must not push the first line out");
        assert_eq!(e[0].text, "the thing that matters");
        assert_eq!(e[1].repeats, 499);
        assert!(e[1].line().ends_with("(x500)"), "{}", e[1].line());
        // A different line breaks the run and is kept on its own.
        event(Area::General, "something else");
        assert_eq!(entries().len(), 3);
    }

    #[test]
    fn pausing_freezes_the_console() {
        let _g = reset();
        event(Area::General, "before");
        set_paused(true);
        event(Area::General, "while paused");
        assert_eq!(entries().len(), 1);
        set_paused(false);
        event(Area::General, "after");
        assert_eq!(entries().len(), 2);
    }

    #[test]
    fn the_breakdown_shows_the_unattributed_remainder() {
        let _g = reset();
        set_bytes("Font atlas (CPU)", 32 * 1024 * 1024);
        let (rows, rss, rest) = mem_rows();
        let atlas = rows.iter().find(|r| r.name == "Font atlas (CPU)").unwrap();
        assert_eq!(atlas.bytes, 32 * 1024 * 1024);
        // RSS is whatever this test process uses; the remainder must never
        // underflow, and only CPU rows may be subtracted from it.
        assert_eq!(rest, rss.saturating_sub(cpu_attributed_bytes()));
        set_bytes("Font atlas (CPU)", 0);
    }

    #[test]
    fn a_pool_nothing_reports_is_not_shown_as_zero() {
        let _g = reset();
        let (rows, _, _) = mem_rows();
        let meshes = rows.iter().find(|r| r.name == "Meshes").unwrap();
        assert!(!meshes.reported, "nothing reports Meshes yet");
        assert_eq!(meshes.bytes, 0);
        assert!(report_text().contains("not measured"));
        set_bytes("Meshes", 4096);
        let (rows, _, _) = mem_rows();
        assert!(rows.iter().find(|r| r.name == "Meshes").unwrap().reported);
        set_bytes("Meshes", 0);
    }

    #[test]
    fn an_unknown_pool_is_still_shown() {
        let _g = reset();
        set_bytes("Test pool", 1234);
        let (rows, _, _) = mem_rows();
        assert!(rows.iter().any(|r| r.name == "Test pool" && r.bytes == 1234));
        set_bytes("Test pool", 0);
    }

    #[test]
    fn the_report_contains_every_section() {
        let _g = reset();
        set_device("Test device", "unit test");
        event(Area::Render, "a render event");
        let text = report_text();
        assert!(text.contains("-- Device / build --"));
        assert!(text.contains("-- Memory --"));
        assert!(text.contains("-- Timings (cumulative ms; only while the Dev Log page is open) --"));
        assert!(text.contains("-- Console --"));
        assert!(text.contains("a render event"));
        assert!(text.contains("Resident (RSS)"));
    }

    #[test]
    fn formatting_reads_like_the_rest_of_the_app() {
        let _g = reset();
        assert_eq!(fmt_bytes(0), "0.0 MB");
        assert_eq!(fmt_bytes(1024 * 1024), "1.0 MB");
        assert_eq!(fmt_bytes(192 * 1024 * 1024), "192.0 MB");
        assert_eq!(fmt_bytes(2 * 1024 * 1024 * 1024), "2.00 GB");
    }
}

/// GPU memory is not process RSS. Subtracting one from the other produced
/// "Unattributed 0.0 MB" on a capture whose rows summed to 531.0 MB against a
/// 290.7 MB RSS.
#[cfg(test)]
mod ledger_tests {
    use super::*;
    // The same lock the other dev_log tests hold: these registries are
    // process-global, so a second lock would let the two modules interleave.
    use super::tests::reset;

    /// The split explains the same RSS the ledger already reads. Subtracting it
    /// would count every byte twice and drive the remainder to zero -- the exact
    /// regression the two-ledger split fixed.
    #[test]
    fn the_rss_split_is_reported_but_never_subtracted() {
        let _g = reset();
        set_bytes("RSS split test pool", 4 * 1024 * 1024);
        let before = cpu_attributed_bytes();
        set_rss_split(300 * 1024 * 1024, 20 * 1024 * 1024, 150 * 1024 * 1024);
        assert_eq!(cpu_attributed_bytes(), before, "not a pool");
        let (_, rss, rest) = mem_rows();
        assert_eq!(rest, rss.saturating_sub(before), "the remainder is untouched");
        let text = report_text();
        assert!(text.contains("heap (anon)"), "{text}");
        assert!(text.contains("shared / dma-buf"), "{text}");
    }

    #[test]
    fn a_gpu_pool_does_not_shrink_the_rss_remainder() {
        let _g = reset();
        // Compare the attributed CPU total, not two absolute remainders: RSS is
        // read live on every `mem_rows()` call, so two calls apart it has moved
        // on its own and the comparison would be about that, not about the rule.
        let before = cpu_attributed_bytes();
        // 512 MB of device memory on a process whose RSS is far smaller.
        set_bytes("Grass (GPU)", 512 * 1024 * 1024);
        assert_eq!(cpu_attributed_bytes(), before, "device memory is not resident here");
        assert!(gpu_attributed_bytes() >= 512 * 1024 * 1024);
        // And within a single reading, the remainder is RSS minus CPU only.
        let (_, rss, rest) = mem_rows();
        assert_eq!(rest, rss.saturating_sub(before));
        set_bytes("Grass (GPU)", 0);
    }

    #[test]
    fn a_cpu_pool_does_shrink_it() {
        let _g = reset();
        let before = cpu_attributed_bytes();
        set_bytes("CPU delta test pool", 8 * 1024 * 1024);
        let cpu = cpu_attributed_bytes();
        assert_eq!(cpu, before + 8 * 1024 * 1024);
        let (_, rss, rest) = mem_rows();
        assert_eq!(rest, rss.saturating_sub(cpu));
        set_bytes("CPU delta test pool", 0);
    }

    #[test]
    fn the_phone_capture_no_longer_clamps_to_zero() {
        let _g = reset();
        // The Flat Place capture: 357 MB of grass plus the rest of the GPU
        // pools, against a 290.7 MB RSS.
        set_bytes("Grass (GPU)", 357 * 1024 * 1024);
        set_bytes("Material arrays (GPU)", 53 * 1024 * 1024);
        set_bytes("Font atlas (GPU)", 32 * 1024 * 1024);
        set_bytes("Atlas prewarm pool", 43 * 1024 * 1024);
        set_bytes("Font atlas (CPU)", 32 * 1024 * 1024);
        let (_, rss, rest) = mem_rows();
        assert!(gpu_attributed_bytes() > rss, "the GPU total exceeds RSS, legitimately");
        // The remainder is RSS minus the 32 MB CPU atlas only -- not zero.
        assert_eq!(rest, rss.saturating_sub(32 * 1024 * 1024));
        for k in ["Grass (GPU)", "Material arrays (GPU)", "Font atlas (GPU)", "Atlas prewarm pool", "Font atlas (CPU)"] {
            set_bytes(k, 0);
        }
    }

    #[test]
    fn every_known_pool_is_tagged_and_the_report_splits_them() {
        let _g = reset();
        let (rows, _, _) = mem_rows();
        assert_eq!(rows.iter().filter(|r| r.kind == MemKind::Gpu).count(), 10);
        assert!(rows.iter().any(|r| r.name == "Font atlas (CPU)" && r.kind == MemKind::Cpu));
        assert!(rows.iter().any(|r| r.name == "Font atlas (GPU)" && r.kind == MemKind::Gpu));
        let text = report_text();
        assert!(text.contains("in this process (counts against RSS)"));
        assert!(text.contains("GPU / device memory (not part of RSS)"));
        assert!(text.contains("GPU total"));
    }

    #[test]
    fn an_unlisted_pool_is_counted_as_ram() {
        let _g = reset();
        set_bytes("Some new pool", 4096);
        let (rows, _, _) = mem_rows();
        let r = rows.iter().find(|r| r.name == "Some new pool").unwrap();
        assert_eq!(r.kind, MemKind::Cpu);
        set_bytes("Some new pool", 0);
    }
}

#[cfg(test)]
mod repaint_tests {
    use super::{RepaintTracker, REPAINT_WINDOW};
    use std::time::{Duration, Instant};

    #[test]
    fn repaint_sites_are_counted_sorted_and_windowed() {
        let t0 = Instant::now();
        let mut r = RepaintTracker::default();
        r.record([("src/a.rs", 10, "grass")], true, t0);
        r.record([("src/a.rs", 10, "grass"), ("src/b.rs", 20, "")], false, t0 + Duration::from_secs(1));
        let s = r.rows(t0 + Duration::from_secs(2));
        assert_eq!((s.passes, s.immediate_passes, s.requests), (2, 1, 3));
        assert_eq!(s.sites[0], ("src/a.rs:10 grass".into(), 2));
        assert_eq!(s.sites[1], ("src/b.rs:20".into(), 1));

        r.record([("src/c.rs", 30, "fresh")], false, t0 + REPAINT_WINDOW);
        let s = r.rows(t0 + REPAINT_WINDOW);
        assert_eq!((s.passes, s.requests), (1, 1));
        assert_eq!(s.sites, vec![("src/c.rs:30 fresh".into(), 1)]);
    }

    #[test]
    fn dynamic_reasons_and_site_count_stay_bounded() {
        let t0 = Instant::now();
        let mut r = RepaintTracker::default();
        for i in 0..200 {
            let reason = "x".repeat(200);
            r.record([("src/leak.rs", i, reason.as_str())], false, t0);
        }
        assert!(r.sites.len() <= super::REPAINT_SITES_MAX);
        assert!(r.sites.iter().all(|site| site.reason.chars().count() <= 120));
        assert!(r.other_sites > 0);
        assert_eq!(r.requests, 200);
    }
}

#[cfg(test)]
mod play_tests {
    //! The Play telemetry: line cadence and the summary line, without a
    //! document or a Play session in sight.

    use super::{PlayTelemetry, MB};

    #[test]
    fn the_first_sample_only_arms_the_baseline() {
        let mut t = PlayTelemetry::new();
        assert_eq!(t.sample(500 * MB, 40 * MB, 90 * MB), None);
        assert_eq!(t.samples, 1);
        assert_eq!(t.peak_resident, 500 * MB);
        assert_eq!(t.peak_luau, 40 * MB);
        assert_eq!(t.peak_docs, 90 * MB);
    }

    #[test]
    fn a_small_move_posts_nothing_but_keeps_the_peaks() {
        let mut t = PlayTelemetry::new();
        t.sample(500 * MB, 40 * MB, 90 * MB);
        assert_eq!(t.sample(560 * MB, 80 * MB, 100 * MB), None);
        assert_eq!(t.peak_resident, 560 * MB);
        assert_eq!(t.peak_luau, 80 * MB);
        assert_eq!(t.peak_docs, 100 * MB);
    }

    #[test]
    fn a_128_mb_resident_jump_posts_a_line_with_the_delta() {
        let mut t = PlayTelemetry::new();
        t.sample(500 * MB, 40 * MB, 90 * MB);
        let line = t
            .sample(700 * MB, 60 * MB, 120 * MB)
            .expect("a 200 MB jump is worth a line");
        assert!(line.contains("+200 MB"), "{line}");
        assert!(line.contains("| Luau 60 MB"), "{line}");
        // ... and the next small move stays quiet.
        assert_eq!(t.sample(720 * MB, 61 * MB, 121 * MB), None);
    }

    #[test]
    fn a_64_mb_luau_jump_posts_even_when_resident_is_quiet() {
        let mut t = PlayTelemetry::new();
        t.sample(500 * MB, 40 * MB, 90 * MB);
        let line = t
            .sample(540 * MB, 200 * MB, 90 * MB)
            .expect("a 160 MB Luau jump is worth a line");
        assert!(line.contains("+160 MB"), "{line}");
    }

    #[test]
    fn the_summary_reports_high_water_marks() {
        let mut t = PlayTelemetry::new();
        t.sample(280 * MB, 40 * MB, 90 * MB);
        t.sample(933 * MB, 210 * MB, 200 * MB);
        t.sample(1345 * MB, 480 * MB, 260 * MB);
        t.sample(512 * MB, 0, 0);
        let s = t.summary_line();
        assert!(s.contains("1345 MB"), "{s}");
        assert!(s.contains("480 MB"), "{s}");
        assert!(s.contains("260 MB"), "{s}");
        assert!(s.contains("4 sample(s)"), "{s}");
    }
}
