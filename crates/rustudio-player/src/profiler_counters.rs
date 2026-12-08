//! The profiler's per-frame counters that live in the `Game` (instances,
//! assets, memory, the renderer's own tallies, audio). Engine-side counters
//! (physics, GUI, draws, network, Luau heaps) are set where they happen.

use std::sync::Mutex;
use std::time::Instant;

use rustudio_core::profiler::{self, counter, counter_unit, Cat, Unit};

use crate::game::Game;

struct Slow {
    at: Option<Instant>,
    /// (document id, tree revision) the instance counts were taken at.
    rev: (u64, u64),
    counted: Option<Instant>,
    instances: f64,
    parts: f64,
    rss: f64,
    /// Class → is a BasePart (the reflection lookup is the walk's cost).
    part_class: std::collections::HashMap<rbx_dom_weak::Ustr, bool>,
}

static SLOW: std::sync::LazyLock<Mutex<Slow>> = std::sync::LazyLock::new(|| {
    Mutex::new(Slow {
        at: None,
        rev: (0, 0),
        counted: None,
        instances: 0.0,
        parts: 0.0,
        rss: 0.0,
        part_class: Default::default(),
    })
});

/// Once per display frame, on the thread that draws (no-op while the
/// profiler is off). Costly counts are refreshed at most 4 times a second.
pub fn sample(game: &Game) {
    if !profiler::active() {
        return;
    }
    let _p = profiler::scope("profiler_counters", Cat::Other);
    let mut s = SLOW.lock().unwrap_or_else(|e| e.into_inner());
    let due = s.at.is_none_or(|t| t.elapsed().as_millis() >= 250);
    if due {
        s.at = Some(Instant::now());
        s.rss = rustudio_core::platform::resident_bytes().unwrap_or(0) as f64;
        // (a full walk: ~70 ns an instance, 4-5 ms for a 64k-instance place,
        // so at most every 5 s and only when the tree changed; the timeline
        // shows it as the profiler's own `profiler_count_instances`)
        let rev = (game.doc.id, game.doc.tree_revision);
        if rev != s.rev && s.counted.is_none_or(|t| t.elapsed().as_secs() >= 5) {
            let _c = profiler::scope("profiler_count_instances", Cat::Other);
            s.rev = rev;
            s.counted = Some(Instant::now());
            let d = &game.doc.dom;
            let (mut n, mut parts) = (0usize, 0usize);
            let mut last: Option<(rbx_dom_weak::Ustr, bool)> = None;
            for i in d.descendants_of(d.root_ref()) {
                n += 1;
                let part = match last {
                    Some((c, p)) if c == i.class => p,
                    _ => {
                        let p = *s.part_class.entry(i.class).or_insert_with(|| rustudio_core::doc::is_a(&i.class, "BasePart"));
                        last = Some((i.class, p));
                        p
                    }
                };
                parts += part as usize;
            }
            s.instances = n as f64;
            s.parts = parts as f64;
        }
    }
    counter("instances", Cat::Other, s.instances);
    counter("parts", Cat::Physics, s.parts);
    counter_unit("memory (resident)", Cat::Other, Unit::Bytes, s.rss);
    drop(s);

    // C: the memory breakdown, so a capture taken on a phone shows where the
    // resident size went without needing the Dev Log open at the time.
    // `Atlas prewarm pool` is the speculative one: textures made for an atlas
    // doubling that has not happened (C3 gates them on the atlas filling).
    use rustudio_core::dev_log as dl;
    for key in [
        "Font atlas (CPU)",
        "Font atlas (GPU)",
        "Atlas prewarm pool",
        "3D render targets",
        "Panel snapshots",
    ] {
        counter_unit(key, Cat::Other, Unit::Bytes, dl::bytes(key) as f64);
    }

    counter("asset downloads pending", Cat::Assets, game.assets.pending_count() as f64);
    let (decoding, textures) = game.textures.counts();
    counter("textures decoding", Cat::Assets, decoding as f64);
    counter("textures loaded", Cat::Assets, textures as f64);
    counter("meshes loaded", Cat::Assets, game.meshes.count() as f64);
    // G2: the adaptive resolution governor's multiplier. 1.0 means the viewport
    // is at the user's own setting; below it, the governor is holding the frame
    // rate by trimming pixels. Read it next to `render items` / `vp_render`.
    counter("3D adaptive scale", Cat::Render, game.adaptive_scale.factor() as f64);
    counter("3D adaptive floor", Cat::Render, game.adaptive_scale.floor() as f64);
    // I5: the pixel budget this device was measured to afford, and whether the
    // detail profile is currently allowed to fall (resolution exhausted).
    counter("3D pixel budget", Cat::Render, game.adaptive_scale.budget_px() as f64);
    counter("3D resolution exhausted", Cat::Render, f64::from(u8::from(game.adaptive_scale.exhausted())));
    counter("3D gpu timing armed", Cat::Render, f64::from(u8::from(game.adaptive_scale.wants_gpu())));
    // I6: down-shifts solved from two measured resolutions instead of crawled to
    // in 8 % steps. On the heavy grass place this should read 1-2, not 0.
    counter("3D resolution solves", Cat::Render, f64::from(game.adaptive_scale.solves()));
    // H2: climbs solved from measurement. Non-zero means the viewport took back
    // resolution it had been holding while already above the frame-rate target.
    counter("3D resolution up-solves", Cat::Render, f64::from(game.adaptive_scale.up_solves()));
    // G5/A4: how much of the grid pass survives the camera-aware build, and how
    // often the two geometry caches actually had to rebuild.
    counter("Grid lines drawn", Cat::Render, (game.grid_cache.len() / 2) as f64);
    counter("Grid rebuilds", Cat::Render, game.grid_cache.builds() as f64);
    counter("Wireframe rebuilds", Cat::Render, game.wire_cache.builds() as f64);
    counter(
        "3D target pixels",
        Cat::Render,
        (game.last_render_target[0] as f64) * (game.last_render_target[1] as f64),
    );
    if let Some(r) = game.renderer.as_ref() {
        let st = &r.stats;
        counter("render items", Cat::Render, st.items as f64);
        counter("render batches", Cat::Render, st.batches as f64);
        counter("render instances drawn", Cat::Render, st.drawn_instances as f64);
        counter("render batches culled", Cat::Render, st.culled_batches as f64);
    }
    if let Some(p) = game.play.as_ref() {
        counter("audio voices", Cat::Audio, p.game.audio_voices() as f64);
    }
    // what the capture is of (the window's header), and the GPU
    static SEEN: std::sync::OnceLock<std::sync::Mutex<(String, bool)>> = std::sync::OnceLock::new();
    let seen = &mut *SEEN.get_or_init(|| std::sync::Mutex::new((String::new(), false))).lock().unwrap_or_else(|e| e.into_inner());
    {
        let mode = match game.play.as_ref().map(|p| p.mode) {
            Some(m) => format!("{m:?}"),
            None => "Edit".to_string(),
        };
        let context = format!("{mode} · {}", game.doc.title);
        if seen.0 != context {
            profiler::set_context(&context);
            seen.0 = context;
        }
        if !seen.1 {
            if let Some(rs) = game.render_state.as_ref() {
                let info = rs.adapter.get_info();
                profiler::set_gpu_info(&format!("{} · {:?}", info.name, info.backend));
                seen.1 = true;
            }
        }
    }
}

/// A rate counter from a running total (bytes so far): adds what grew since
/// the last call. `last` keeps the total between calls.
pub fn rate_from_total(name: &'static str, cat: Cat, total: u64, last: &mut u64) {
    // (the first call only learns the total: what came before isn't this window's)
    let first = *last == 0;
    let d = total.saturating_sub(*last);
    *last = total;
    if first {
        return;
    }
    if d > 0 && profiler::active() {
        profiler::rate(name, cat, Unit::BytesPerSec, d as f64);
    }
}
