//! rustudio: large textures made and cleared ahead of need on another
//! thread. Making a texture is cheap; on integrated GPUs the first use of a
//! large one (the driver allocating and zeroing its memory) costs the
//! submitting thread tens of milliseconds. A texture taken from here holds
//! transparent black (all zero) in every mip level, as a new texture does.

use std::sync::Mutex;

/// What a pooled texture is (2D, one layer, one sample).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub width: u32,
    pub height: u32,
    pub mip_levels: u32,
    pub format: wgpu::TextureFormat,
    /// The usages asked for (RENDER_ATTACHMENT is added for the clear).
    pub usage: wgpu::TextureUsages,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ticket {
    key: Key,
    serial: u64,
}

/// Pure lifecycle state, kept separate from `wgpu::Texture` so cancellation,
/// late worker completions and reset/re-prewarm behaviour are host-testable.
#[derive(Default)]
struct State {
    wanted: Vec<(Key, u64)>,
    ready: Vec<Ticket>,
    /// Includes cancelled jobs until their worker returns: those textures
    /// still occupy device memory and `pool_bytes` must not hide them.
    making: Vec<Ticket>,
    /// Keys handed out since the last `drop_except` that excluded them.
    served: Vec<Key>,
    next_serial: u64,
}

impl State {
    fn active(&self, ticket: Ticket) -> bool {
        self.wanted.iter().any(|(key, serial)| *key == ticket.key && *serial == ticket.serial)
    }

    fn begin(&mut self, key: Key, once: bool) -> Option<Ticket> {
        if self.ready.iter().any(|t| t.key == key)
            || self.making.iter().any(|t| t.key == key && self.active(*t))
            || (once && self.served.contains(&key))
        {
            return None;
        }
        self.next_serial = self.next_serial.wrapping_add(1);
        let ticket = Ticket { key, serial: self.next_serial };
        if let Some(row) = self.wanted.iter_mut().find(|(k, _)| *k == key) {
            row.1 = ticket.serial;
        } else {
            self.wanted.push((key, ticket.serial));
        }
        self.making.push(ticket);
        Some(ticket)
    }

    /// True when this completion is still wanted; false means drop the texture.
    fn finish(&mut self, ticket: Ticket) -> bool {
        self.making.retain(|t| *t != ticket);
        if !self.active(ticket) {
            return false;
        }
        self.ready.push(ticket);
        true
    }

    fn cancel(&mut self, ticket: Ticket) {
        self.making.retain(|t| *t != ticket);
        if self.active(ticket) {
            self.wanted.retain(|(key, _)| *key != ticket.key);
        }
    }

    fn take(&mut self, key: Key) -> Option<Ticket> {
        let i = self.ready.iter().position(|t| t.key == key)?;
        if !self.served.contains(&key) {
            self.served.push(key);
        }
        Some(self.ready.swap_remove(i))
    }

    fn forget_served(&mut self, key: Key) {
        self.served.retain(|k| *k != key);
        if !self.ready.iter().any(|t| t.key == key)
            && !self.making.iter().any(|t| t.key == key && self.active(*t))
        {
            self.wanted.retain(|(k, _)| *k != key);
        }
    }

    fn drop_except(&mut self, keep: &[Key]) -> Vec<Ticket> {
        // Invalidate both ready and in-flight generations. A worker that
        // finishes after this call fails `active` and drops its texture.
        self.wanted.retain(|(key, _)| keep.contains(key));
        // A served texture may have belonged to a renderer/document that was
        // reset. Once excluded, the same key is eligible for prewarm_once again.
        self.served.retain(|key| keep.contains(key));
        let mut gone = Vec::new();
        let mut kept = Vec::with_capacity(self.ready.len());
        for ticket in self.ready.drain(..) {
            if keep.contains(&ticket.key) { kept.push(ticket) } else { gone.push(ticket) }
        }
        self.ready = kept;
        gone
    }

    fn bytes(&self) -> u64 {
        self.ready.iter().chain(&self.making).map(|t| key_bytes(&t.key)).sum()
    }

    fn len(&self) -> usize {
        self.ready.len() + self.making.len()
    }
}

#[derive(Default)]
struct Pool {
    state: State,
    textures: Vec<(Ticket, wgpu::Texture)>,
}

static POOL: Mutex<Pool> = Mutex::new(Pool {
    state: State {
        wanted: Vec::new(),
        ready: Vec::new(),
        making: Vec::new(),
        served: Vec::new(),
        next_serial: 0,
    },
    textures: Vec::new(),
});

fn pool() -> std::sync::MutexGuard<'static, Pool> {
    POOL.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts making a texture for `key` on a thread (once: nothing happens
/// while one is being made or waits).
pub fn prewarm(device: &wgpu::Device, queue: &wgpu::Queue, key: Key) {
    prewarm_inner(device, queue, key, false);
}

/// `prewarm`, unless a texture for `key` was already taken in the current
/// lifecycle. Excluding the key with [`drop_except`] starts a new lifecycle.
pub fn prewarm_once(device: &wgpu::Device, queue: &wgpu::Queue, key: Key) {
    prewarm_inner(device, queue, key, true);
}

fn prewarm_inner(device: &wgpu::Device, queue: &wgpu::Queue, key: Key, once: bool) {
    let ticket = {
        let mut p = pool();
        let Some(ticket) = p.state.begin(key, once) else { return };
        ticket
    };
    let (device, queue) = (device.clone(), queue.clone());
    let spawned = std::thread::Builder::new().name("gpu-prewarm".into()).spawn(move || {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("prewarmed"),
            size: wgpu::Extent3d { width: key.width, height: key.height, depth_or_array_layers: 1 },
            mip_level_count: key.mip_levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: key.format,
            usage: key.usage | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("prewarm clear") });
        for level in 0..key.mip_levels {
            let view = texture.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: level,
                mip_level_count: Some(1),
                ..Default::default()
            });
            enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("prewarm clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        queue.submit([enc.finish()]);
        let stale = {
            let mut p = pool();
            if p.state.finish(ticket) {
                p.textures.push((ticket, texture));
                None
            } else {
                Some(texture)
            }
        };
        if let Some(texture) = stale {
            drop_later(texture);
        }
    });
    if spawned.is_err() {
        pool().state.cancel(ticket);
    }
}

/// Bytes of GPU memory a texture for `key` occupies, mip chain included.
/// rustudio: the Dev Log's memory breakdown reports the pool (C3), because a
/// speculative allocation is invisible from the outside otherwise.
pub fn key_bytes(key: &Key) -> u64 {
    let bpp: u64 = match key.format {
        wgpu::TextureFormat::R8Unorm | wgpu::TextureFormat::R8Snorm => 1,
        wgpu::TextureFormat::Rgba16Float => 8,
        wgpu::TextureFormat::Rgba32Float => 16,
        _ => 4,
    };
    let (mut w, mut h) = (u64::from(key.width), u64::from(key.height));
    let mut total = 0u64;
    for _ in 0..key.mip_levels.max(1) {
        total += w.max(1) * h.max(1) * bpp;
        if w == 1 && h == 1 {
            break;
        }
        w = (w / 2).max(1);
        h = (h / 2).max(1);
    }
    total
}

/// GPU bytes the pool holds right now: textures ready to be taken plus textures
/// still being made (including cancelled work whose worker has not returned).
pub fn pool_bytes() -> u64 {
    pool().state.bytes()
}

/// How many textures the pool holds (ready + making).
pub fn pool_len() -> usize {
    pool().state.len()
}

/// A made texture for `key`, if one is ready.
pub fn take(key: Key) -> Option<wgpu::Texture> {
    let mut p = pool();
    let ticket = p.state.take(key)?;
    let i = p.textures.iter().position(|(t, _)| *t == ticket).expect("ready ticket has a texture");
    if std::env::var_os("RUSTUDIO_ATLAS_TRACE").is_some() {
        eprintln!("[prewarm] took {}x{} ({} levels)", key.width, key.height, key.mip_levels);
    }
    Some(p.textures.swap_remove(i).1)
}

/// The consumer evicted/destroyed its previously taken texture while the key
/// itself may still be needed. Allow `prewarm_once` to replace that copy.
pub fn forget_served(key: Key) {
    pool().state.forget_served(key);
}

/// Drops ready textures not in `keep`, invalidates in-flight jobs not in
/// `keep`, and lets excluded `served` keys be prewarmed again later.
pub fn drop_except(keep: &[Key]) {
    let gone = {
        let mut p = pool();
        let tickets = p.state.drop_except(keep);
        let mut gone = Vec::with_capacity(tickets.len());
        for ticket in tickets {
            if let Some(i) = p.textures.iter().position(|(t, _)| *t == ticket) {
                gone.push(p.textures.swap_remove(i).1);
            }
        }
        gone
    };
    drop_later(gone);
}

/// Drops `value` (textures, views, bind groups no longer used) on a thread:
/// freeing a large texture's memory can cost an integrated GPU's driver
/// tens of milliseconds.
pub fn drop_later<T: Send + 'static>(value: T) {
    type Job = Box<dyn Send>;
    static DROPPER: Mutex<Option<std::sync::mpsc::Sender<Job>>> = Mutex::new(None);
    let mut d = DROPPER.lock().unwrap_or_else(|e| e.into_inner());
    if d.is_none() {
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        if std::thread::Builder::new().name("gpu-drop".into()).spawn(move || for job in rx { drop(job) }).is_ok() {
            *d = Some(tx);
        }
    }
    match d.as_ref() {
        Some(tx) => {
            if let Err(e) = tx.send(Box::new(value)) {
                drop(e);
            }
        }
        None => drop(value),
    }
}

/// Destroys `textures` (and drops `rest`) on the drop thread: `destroy`
/// frees the memory there, instead of when wgpu next collects resources on
/// the thread that submits. Only for textures nothing will draw with again.
pub fn destroy_later<T: Send + 'static>(textures: Vec<wgpu::Texture>, rest: T) {
    struct Destroy(Vec<wgpu::Texture>);
    impl Drop for Destroy {
        fn drop(&mut self) {
            for t in &self.0 {
                t.destroy();
            }
        }
    }
    drop_later((Destroy(textures), rest));
}

#[cfg(test)]
mod tests {
    use super::{key_bytes, Key, State};
    use wgpu::{TextureFormat as F, TextureUsages as U};

    fn key(height: u32) -> Key {
        Key { width: 1024, height, mip_levels: 2, format: F::Rgba8UnormSrgb, usage: U::TEXTURE_BINDING }
    }

    #[test]
    fn a_cancelled_worker_cannot_repopulate_ready_or_block_a_new_generation() {
        let k = key(512);
        let mut s = State::default();
        let old = s.begin(k, false).unwrap();
        assert!(s.drop_except(&[]).is_empty());
        assert_eq!(s.len(), 1, "the cancelled GPU allocation is still in flight");
        assert!(!s.finish(old), "late completion is stale");
        assert!(s.take(k).is_none());

        let old = s.begin(k, false).unwrap();
        s.drop_except(&[]);
        let new = s.begin(k, false).expect("cancelled old job must not block the new one");
        assert_ne!(old.serial, new.serial);
        assert!(!s.finish(old));
        assert!(s.finish(new));
        assert_eq!(s.take(k), Some(new));
    }

    #[test]
    fn excluding_a_served_key_allows_prewarm_once_after_a_reset() {
        let k = key(1024);
        let mut s = State::default();
        let first = s.begin(k, true).unwrap();
        assert!(s.begin(k, true).is_none(), "duplicate while making");
        assert!(s.finish(first));
        assert_eq!(s.take(k), Some(first));
        assert!(s.begin(k, true).is_none(), "once while served");

        s.forget_served(k);
        let replacement = s.begin(k, true).expect("consumer eviction clears served");
        assert!(s.finish(replacement));
        assert_eq!(s.take(k), Some(replacement));
        assert!(s.begin(k, true).is_none());

        s.drop_except(&[]);
        let second = s.begin(k, true).expect("reset clears served for excluded keys");
        assert!(s.finish(second));
        assert_eq!(s.take(k), Some(second));
    }

    #[test]
    fn drop_except_keeps_current_lifecycle_and_reports_mip_bytes() {
        let a = key(256);
        let b = key(512);
        let mut s = State::default();
        for k in [a, b] {
            let t = s.begin(k, false).unwrap();
            assert!(s.finish(t));
        }
        let gone = s.drop_except(&[a]);
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0].key, b);
        assert_eq!(s.take(a).map(|t| t.key), Some(a));
        assert_eq!(key_bytes(&a), 1024 * 256 * 4 + 512 * 128 * 4);
    }
}
