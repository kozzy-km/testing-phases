//! Animated filtering for search results.
//!
//! A live search that re-renders its matches instantly is correct but reads as a
//! flicker: rows teleport, and the eye loses the one it was following. This
//! gives every row a presence value instead:
//!
//! * a row that stops matching **collapses and fades** over [`OUT`],
//! * a row that starts matching **grows and fades in** over [`IN`], staggered by
//!   a few milliseconds per row so a fresh result set cascades,
//! * and because the caller allocates `row_height * presence`, the rows below
//!   slide up into the gap continuously rather than jumping.
//!
//! ```ignore
//! let rows = list_fx::rows(ctx, "insert_object", &keys);
//! for row in rows {
//!     let h = ROW_H * row.t;
//!     if h < 0.5 { continue; }
//!     // allocate h, draw with opacity row.t
//! }
//! ```
//!
//! Leaving rows are capped ([`MAX_LEAVING`]) so clearing a query that matched
//! hundreds of classes cannot spawn hundreds of simultaneous animations.
//! Everything is gated on `crate::motion`: with animations off, `rows` returns
//! exactly the current keys at full presence and allocates nothing.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

use egui::{Context, Id};

/// A row appearing.
pub const IN: f32 = 0.20;
/// A row leaving. Slightly quicker, so filtering feels responsive.
pub const OUT: f32 = 0.16;
/// Per-row delay for a fresh result set, capped at [`STAGGER_ROWS`].
const STAGGER: Duration = Duration::from_millis(9);
const STAGGER_ROWS: usize = 12;
/// Simultaneous leaving rows. Beyond this the rest just go.
pub const MAX_LEAVING: usize = 16;

/// One row to draw. `t` is its presence: 0 = gone, 1 = fully there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub key: u64,
    pub t: f32,
    /// True while the row is on its way out (no longer a match).
    pub leaving: bool,
}

#[derive(Default)]
struct ListState {
    /// When each present row started appearing.
    enter: HashMap<u64, Instant>,
    /// Rows on their way out: when they left, and where they were.
    leave: HashMap<u64, (Instant, usize)>,
    /// Last frame's order, so a leaving row keeps its place in the list.
    order: Vec<u64>,
    /// The first call seeds rows as already present: the container has its own
    /// entrance, and staggering every row on open would double it up.
    seeded: bool,
}

static LISTS: std::sync::OnceLock<std::sync::Mutex<HashMap<Id, ListState>>> = std::sync::OnceLock::new();

/// Process-global storage for the list animation state (was a thread_local to
/// stay off `pthread_key_create`; the UI runs on one thread and a poisoned
/// lock just means a stale animation frame, so it recovers instead of panicking).
fn lists_lock() -> std::sync::MutexGuard<'static, HashMap<Id, ListState>> {
    LISTS.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// A stable key for a string row (class name, property name, page name).
pub fn key(s: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// The rows to draw for `keys` (the current matches, in display order).
pub fn rows(ctx: &Context, list_id: impl egui::AsId, keys: &[u64]) -> Vec<Row> {
    if !crate::motion::enabled() {
        return keys.iter().map(|&key| Row { key, t: 1.0, leaving: false }).collect();
    }
    let id = Id::new(("rforge_list_fx", list_id));
    let now = Instant::now();
    {
        let mut map = lists_lock();
        if map.len() > 24 {
            // Nothing has asked about these lately; drop them.
            map.retain(|_, s| {
                let fresh = s.enter.values().any(|at| now.duration_since(*at).as_secs() < 30)
                    || s.leave.values().any(|(at, _)| now.duration_since(*at).as_secs() < 30);
                fresh
            });
        }
        let st = map.entry(id).or_default();
        let first = !st.seeded;
        st.seeded = true;

        let current: std::collections::HashSet<u64> = keys.iter().copied().collect();

        // Rows that stopped matching start leaving, remembering their position.
        let mut newly_leaving: Vec<u64> = st
            .enter
            .keys()
            .filter(|k| !current.contains(k))
            .copied()
            .collect();
        // Stable order so the cap below is deterministic.
        newly_leaving.sort_unstable_by_key(|k| {
            st.order.iter().position(|o| o == k).unwrap_or(usize::MAX)
        });
        for k in newly_leaving {
            st.enter.remove(&k);
            let idx = st.order.iter().position(|o| *o == k).unwrap_or(st.order.len());
            st.leave.entry(k).or_insert((now, idx));
        }

        // Finish the ones whose fade is over, and cap the rest.
        st.leave.retain(|_, (at, _)| now.duration_since(*at).as_secs_f32() < OUT);
        if st.leave.len() > MAX_LEAVING {
            let mut by_pos: Vec<(u64, usize)> =
                st.leave.iter().map(|(k, (_, i))| (*k, *i)).collect();
            by_pos.sort_unstable_by_key(|(_, i)| *i);
            for (k, _) in by_pos.into_iter().skip(MAX_LEAVING) {
                st.leave.remove(&k);
            }
        }

        // New matches start appearing, a few milliseconds apart.
        for (i, &k) in keys.iter().enumerate() {
            if st.enter.contains_key(&k) {
                continue;
            }
            st.leave.remove(&k);
            let at = if first {
                now - Duration::from_secs_f32(IN)
            } else {
                now + STAGGER * i.min(STAGGER_ROWS) as u32
            };
            st.enter.insert(k, at);
        }

        // Assemble: the matches in order, with leaving rows put back where they
        // were so the rows below them slide rather than swap.
        let mut out: Vec<Row> = Vec::with_capacity(keys.len() + st.leave.len());
        let mut pending: Vec<(usize, u64, f32)> = st
            .leave
            .iter()
            .map(|(k, (at, i))| {
                let gone = crate::motion::progress(now.duration_since(*at).as_secs_f32(), OUT);
                (*i, *k, 1.0 - gone)
            })
            .collect();
        pending.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut pi = 0;
        for (i, &k) in keys.iter().enumerate() {
            while pi < pending.len() && pending[pi].0 <= i {
                let (_, lk, lt) = pending[pi];
                out.push(Row { key: lk, t: lt, leaving: true });
                pi += 1;
            }
            let at = st.enter[&k];
            let t = crate::motion::progress(now.saturating_duration_since(at).as_secs_f32(), IN);
            out.push(Row { key: k, t, leaving: false });
        }
        while pi < pending.len() {
            let (_, lk, lt) = pending[pi];
            out.push(Row { key: lk, t: lt, leaving: true });
            pi += 1;
        }
        st.order = keys.to_vec();
        if out.iter().any(|r| r.t < 1.0) {
            // Time-driven, so it needs its own frames (see window_fx::phase).
            ctx.request_repaint();
            // The world is not changing while the rows cascade: let the
            // viewport reuse its cached scene texture instead of re-rendering
            // every frame.
            crate::motion::mark_ui_anim(ctx);
        }
        out
    }
}

/// Forget a list entirely (its popup closed). Keeps the next open from
/// inheriting the previous query's leaving rows.
pub fn forget(list_id: impl egui::AsId) {
    let id = Id::new(("rforge_list_fx", list_id));
    lists_lock().remove(&id);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Context {
        Context::default()
    }

    #[test]
    fn first_call_seeds_every_row_as_present() {
        let _pin = crate::motion::test_support::pin(true);
        let c = ctx();
        let id = "seed_test";
        forget(id);
        let keys = vec![key("Part"), key("MeshPart"), key("Sound")];
        let r = rows(&c, id, &keys);
        assert_eq!(r.len(), 3);
        assert!(r.iter().all(|x| x.t == 1.0 && !x.leaving));
        forget(id);
    }

    #[test]
    fn a_row_that_stops_matching_leaves_instead_of_vanishing() {
        let _pin = crate::motion::test_support::pin(true);
        let c = ctx();
        let id = "leave_test";
        forget(id);
        let a = key("Part");
        let b = key("Sound");
        rows(&c, id, &[a, b]);
        let r = rows(&c, id, &[a]);
        assert_eq!(r.len(), 2, "the dropped row must still be drawn");
        let leaving: Vec<_> = r.iter().filter(|x| x.leaving).collect();
        assert_eq!(leaving.len(), 1);
        assert_eq!(leaving[0].key, b);
        assert!(leaving[0].t > 0.0 && leaving[0].t <= 1.0);
        // Its place in the list is preserved, so rows below slide up.
        assert_eq!(r[1].key, b);
        forget(id);
    }

    #[test]
    fn a_new_match_starts_from_zero() {
        let _pin = crate::motion::test_support::pin(true);
        let c = ctx();
        let id = "enter_test";
        forget(id);
        let a = key("Part");
        rows(&c, id, &[a]);
        let b = key("Sound");
        let r = rows(&c, id, &[a, b]);
        let new = r.iter().find(|x| x.key == b).unwrap();
        assert!(!new.leaving);
        assert!(new.t < 0.2, "a fresh match must animate in, got {}", new.t);
        forget(id);
    }

    #[test]
    fn leaving_rows_are_capped() {
        let _pin = crate::motion::test_support::pin(true);
        let c = ctx();
        let id = "cap_test";
        forget(id);
        let many: Vec<u64> = (0..200).map(|i| key(&format!("Class{i}"))).collect();
        rows(&c, id, &many);
        let r = rows(&c, id, &[]);
        assert!(r.len() <= MAX_LEAVING, "{} leaving rows", r.len());
        assert!(r.iter().all(|x| x.leaving));
        forget(id);
    }

    #[test]
    fn a_returning_row_is_not_drawn_twice() {
        let _pin = crate::motion::test_support::pin(true);
        let c = ctx();
        let id = "return_test";
        forget(id);
        let a = key("Part");
        let b = key("Sound");
        rows(&c, id, &[a, b]);
        rows(&c, id, &[a]);
        let r = rows(&c, id, &[a, b]);
        assert_eq!(r.iter().filter(|x| x.key == b).count(), 1);
        assert!(r.iter().all(|x| !x.leaving));
        forget(id);
    }

    #[test]
    fn motion_off_returns_exactly_the_matches() {
        let c = ctx();
        let id = "off_test";
        forget(id);
        let keys = vec![key("Part"), key("Sound")];
        {
            let _pin = crate::motion::test_support::pin(true);
            rows(&c, id, &keys);
        }
        let _pin = crate::motion::test_support::pin(false);
        let r = rows(&c, id, &[keys[0]]);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].t, 1.0);
        forget(id);
    }
}
