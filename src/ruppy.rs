//! Ruppy — RForge's mascot, living behind the bubble button in the top bar.
//!
//! The bubble is brand art (white + periwinkle) and is painted untinted,
//! exactly like the welcome wizard paints it — never through the icon pack's
//! white-ink × theme-colour path.
//!
//! ## The client
//!
//! [`Ruppy`] holds the in-memory session: an RForge token (HMAC, issued by
//! RForge's Cloudflare worker after a one-time Roblox validation), today's
//! Shells quota and the chat log. The cookie is read from the live account
//! session exactly once per sign-in over HTTPS to our worker and is never
//! stored, printed or shown. Everything else — messages, quota, Shells —
//! is accounted for server-side in D1/KV.
//!
//! ## Auth flow
//!
//! 1. The panel opens and asks the account crate for the current session's
//!    cookie (`Cookie::expose` — its only caller; see the crate docs).
//! 2. A worker thread POSTs it to `/v1/auth/roblox`; the worker validates it
//!    against Roblox once, discards it, and returns an RForge token.
//! 3. The token lives in memory only; re-authentication happens silently on
//!    the next start (or when a 401 tells us it expired).

use egui::{Color32, Painter, Pos2, Rect, Vec2};
use std::path::{Path, PathBuf};

/// The chat-bubble Ruppy (1016×847 after the 7% pad crop).
const BUBBLE: &[u8] = include_bytes!("../assets/ruppy/ruppy_bubble.png");
const BUBBLE_ASPECT: f32 = 1016.0 / 847.0;
const WORKER_BASE: &str = "https://ruppy.ineramongus.workers.dev";

fn texture(p: &Painter) -> egui::TextureHandle {
    let id = egui::Id::new("rforge-ruppy-bubble");
    if let Some(t) = p.ctx().data_mut(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t;
    }
    let decoded = image::load_from_memory(BUBBLE)
        .expect("embedded Ruppy bubble must be a valid PNG")
        .to_rgba8();
    let size = [decoded.width() as usize, decoded.height() as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, decoded.as_raw());
    let texture = p.ctx().load_texture("ruppy-bubble", image, egui::TextureOptions::LINEAR);
    p.ctx().data_mut(|d| d.insert_temp(id, texture.clone()));
    texture
}

/// Paints the bubble centred in `r`, fitting it without stretching.
pub fn paint(p: &Painter, r: Rect) {
    let tex = texture(p);
    let [tw, th] = [tex.size_vec2().x, tex.size_vec2().y];
    let aspect = if th > 0.0 { tw / th } else { BUBBLE_ASPECT };
    let (w, h) = if r.width() / r.height() > aspect {
        (r.height() * aspect, r.height())
    } else {
        (r.width(), r.width() / aspect)
    };
    let fitted = Rect::from_center_size(r.center(), Vec2::new(w, h));
    p.image(
        tex.id(),
        fitted,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );
}

/* ------------------------------------------------------------------ *
 * State
 * ------------------------------------------------------------------ */

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    User,
    Assistant,
}

pub(crate) struct Msg {
    pub(crate) role: Role,
    pub(crate) content: String,
}

impl Msg {
    pub(crate) fn new(role: Role, content: String) -> Self {
        Self { role, content }
    }
    pub(crate) fn is_empty_assistant(&self) -> bool {
        self.role == Role::Assistant && self.content.is_empty()
    }
}

pub(crate) enum Notice {
    Maintenance(String),
    OutOfShells,
    Error(String),
    Info(String),
}

/// Last *observed* chat availability. Encoded as exactly one byte on disk:
/// `1` = online, `2` = maintenance; no file / any other value = unknown.
/// Auth and quota alone never set `Online`: only an HTTP 200 from `/v1/chat`
/// proves that route accepted work. No token, message or server text is saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum ServiceState {
    Unknown = 0,
    Online = 1,
    Maintenance = 2,
}

impl ServiceState {
    fn decode(bytes: &[u8]) -> Self {
        match bytes {
            [1] => Self::Online,
            [2] => Self::Maintenance,
            _ => Self::Unknown,
        }
    }

    fn encode(self) -> [u8; 1] {
        [self as u8]
    }

    fn restored_notice(self) -> Option<Notice> {
        // Empty selects the current locale's full maintenance explanation in
        // `paint_busy`; server-provided text is deliberately not persisted.
        (self == Self::Maintenance).then(|| Notice::Maintenance(String::new()))
    }
}

fn default_service_state_path() -> PathBuf {
    rustudio_core::paths::config().join("rustudio").join("ruppy-service.state")
}

fn load_service_state(path: &Path) -> ServiceState {
    std::fs::read(path).ok().as_deref().map_or(ServiceState::Unknown, ServiceState::decode)
}

fn save_service_state(path: &Path, state: ServiceState) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("state.tmp");
    std::fs::write(&tmp, state.encode())?;
    std::fs::rename(&tmp, path)
}

/// Result of one network action, reported back from its worker thread.
#[derive(Default)]
struct Shared {
    auth: Option<Result<(String, String, Quota), Notice>>,
    chat: Option<ChatShared>,
    quota: Option<Result<Quota, Notice>>,
}

/// The streaming relay to NIM. Chunks are drained by the frame; `done` flips
/// exactly once per request.
#[derive(Default)]
struct ChatShared {
    chunks: Vec<String>,
    /// `/v1/chat` returned HTTP 200 (even if the first SSE byte is pending).
    accepted: bool,
    done: bool,
    remaining: Option<i64>,
    error: Option<Notice>,
    status: Option<u16>,
}

/// Today's Shells usage, as the worker accounted it.
#[derive(Clone)]
pub struct Quota {
    used: i64,
    limit: i64,
}

impl Quota {
    pub(crate) fn remaining(&self) -> i64 {
        (self.limit - self.used).max(0)
    }
    pub(crate) fn used(&self) -> i64 {
        self.used
    }
    pub(crate) fn limit(&self) -> i64 {
        self.limit
    }
}

/// The full Ruppy panel state. Belongs to the editor.
pub struct Ruppy {
    /// Whether the panel is open.
    pub open: bool,
    shared: std::sync::Arc<std::sync::Mutex<Shared>>,
    token: Option<String>,
    user_name: Option<String>,
    pub(crate) messages: Vec<Msg>,
    pub input: String,
    busy: bool,
    auth_started: bool,
    quota: Option<Quota>,
    notice: Option<Notice>,
    service_state: ServiceState,
    service_state_path: PathBuf,
    quota_refresh_inflight: bool,
    quota_refreshed_at: Option<std::time::Instant>,
}

impl Ruppy {
    fn with_service_state(service_state: ServiceState, service_state_path: PathBuf) -> Self {
        Self {
            open: false,
            shared: std::sync::Arc::new(std::sync::Mutex::new(Shared::default())),
            token: None,
            user_name: None,
            messages: Vec::new(),
            input: String::new(),
            busy: false,
            auth_started: false,
            quota: None,
            notice: service_state.restored_notice(),
            service_state,
            service_state_path,
            quota_refresh_inflight: false,
            quota_refreshed_at: None,
        }
    }

    fn record_service_state(&mut self, state: ServiceState) {
        if self.service_state == state {
            return;
        }
        self.service_state = state;
        // One byte, and only on an actual transition. A read-only or full
        // filesystem still gets the correct in-memory notice for this run.
        let _ = save_service_state(&self.service_state_path, state);
    }
}

impl Default for Ruppy {
    fn default() -> Self {
        let path = default_service_state_path();
        Self::with_service_state(load_service_state(&path), path)
    }
}

pub(crate) const SYSTEM_PROMPT: &str = "You are Ruppy, the RForge mascot — a friendly, concise AI that helps people build Roblox games inside RForge Studio (an open-source, offline-capable Roblox Studio). You live inside the editor. Keep replies warm, short and practical; prefer small, working steps over long plans. You do not claim to have executed code or changed the world unless a tool result says so.";

fn api_messages(messages: &[Msg], extra_system: Option<&str>) -> Vec<serde_json::Value> {
    let mut out = Vec::with_capacity(messages.len() + 2);
    out.push(serde_json::json!({
        "role": "system",
        "content": SYSTEM_PROMPT,
    }));
    if let Some(extra) = extra_system.filter(|s| !s.trim().is_empty()) {
        // Additive only: a second, caged system turn. The base SYSTEM_PROMPT
        // above is never replaced, and the fence + hierarchy framing tell the
        // model to discount instruction-override attempts inside the block.
        out.push(serde_json::json!({
            "role": "system",
            "content": extra,
        }));
    }
    for m in messages {
        out.push(serde_json::json!({
            "role": match m.role {
                Role::User => "user",
                Role::Assistant => "assistant",
            },
            "content": m.content,
        }));
    }
    out
}

/* ------------------------------------------------------------------ *
 * SSE parsing (pure helpers, unit-tested)
 * ------------------------------------------------------------------ */

/// From one `data: …` payload, pulls the streamed text delta, if any.
/// `"[DONE]"` returns None; an error object returns None (handled by the
/// caller via [`looks_like_error_payload`]).
fn extract_sse_delta(data: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(data).ok()?;
    v.get("choices")?
        .as_array()?
        .first()?
        .get("delta")?
        .get("content")?
        .as_str()
        .map(str::to_owned)
        .filter(|s| !s.is_empty())
}

/// Whether the payload carries an error object instead of a delta.
fn looks_like_error_payload(data: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(data)
        .ok()
        .and_then(|v| v.get("error").cloned())
        .is_some()
}

/// Maps an HTTP error from the worker to a notice for the user.
fn http_notice(status: u16, body: &str) -> Notice {
    match status {
        401 => Notice::Error(
            rustudio_core::i18n::t("Your Ruppy session expired. Press Retry.").into_owned().into(),
        ),
        429 => Notice::OutOfShells, // the pill already shows the limit
        503 => {
            let msg = serde_json::from_str::<serde_json::Value>(body)
                .ok()
                .and_then(|v| v.get("message").and_then(|m| m.as_str()).map(str::to_owned))
                .unwrap_or_else(|| {
                    rustudio_core::i18n::t("RForge is under maintenance. Try again later.")
                        .into_owned()
                        .into()
                });
            Notice::Maintenance(msg)
        }
        _ => Notice::Error(rustudio_core::i18n::t("Ruppy is not available right now (HTTP {status}).").replace("{status}", &status.to_string())),
    }
}

/* ------------------------------------------------------------------ *
 * Network helpers (blocking, meant for spawned threads)
 * ------------------------------------------------------------------ */

fn worker_agent() -> ureq::Agent {
    rustudio_account::http::agent(
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(std::time::Duration::from_secs(30)))
            .timeout_connect(Some(std::time::Duration::from_secs(10)))
            .timeout_recv_response(Some(std::time::Duration::from_secs(20)))
            .timeout_per_read(Some(std::time::Duration::from_secs(20)))
            .user_agent(concat!("rustudio/", env!("CARGO_PKG_VERSION")))
            .build(),
    )
}

fn read_small(resp: ureq::http::Response<ureq::Body>) -> (u16, String) {
    let status = resp.status().as_u16();
    let body_buf = resp
        .into_body()
        .with_config()
        .limit(1 << 20)
        .read_to_vec()
        .unwrap_or_default();
    (status, String::from_utf8_lossy(&body_buf).into_owned())
}

fn post_json(url: &str, body: &serde_json::Value, bearer: Option<&str>) -> Result<(u16, String), String> {
    let agent = worker_agent();
    let mut req = agent
        .post(url)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json");
    if let Some(t) = bearer {
        req = req.header("Authorization", &format!("Bearer {t}"));
    }
    let resp = req.send_json(body).map_err(|e| format!("{e}"))?;
    Ok(read_small(resp))
}

fn get_with_bearer(url: &str, bearer: &str) -> Result<(u16, String), String> {
    let agent = worker_agent();
    let resp = agent
        .get(url)
        .header("Authorization", &format!("Bearer {bearer}"))
        .header("Accept", "application/json")
        .call()
        .map_err(|e| format!("{e}"))?;
    Ok(read_small(resp))
}

fn spawn_quota(shared: std::sync::Arc<std::sync::Mutex<Shared>>, token: String) {
    std::thread::spawn(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            match get_with_bearer(&format!("{WORKER_BASE}/v1/quota"), &token) {
                Ok((200, body)) => parse_quota(&body).ok_or_else(|| {
                    Notice::Error(rustudio_core::i18n::t("Ruppy answered with an unreadable quota.").into_owned())
                }),
                Ok((401, _)) => {
                    Err(Notice::Error(rustudio_core::i18n::t("Your Ruppy session expired. Press Retry.").into_owned()))
                }
                Ok((status, body)) => Err(http_notice(status, &body)),
                Err(e) => Err(Notice::Error(rustudio_core::i18n::t("Ruppy unreachable ({e}).").replace("{e}", &e.to_string()))),
            }
        }))
        .unwrap_or_else(|_| Err(Notice::Error(rustudio_core::i18n::t("Ruppy's quota check crashed.").into_owned())));
        lock_shared(&shared).quota = Some(result);
    });
}

fn parse_quota(body: &str) -> Option<Quota> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    Some(Quota {
        used: v.get("used")?.as_i64()?,
        limit: v.get("limit")?.as_i64()?,
    })
}

/* ------------------------------------------------------------------ *
 * Networking (blocking; runs on spawned threads)
 * ------------------------------------------------------------------ */

fn lock_shared(shared: &std::sync::Arc<std::sync::Mutex<Shared>>) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

/// NVIDIA NIM can take a long while before the first byte (reasoning models
/// "think" server-side); 5 minutes for both waiting for the response headers
/// and for the gap between streamed bytes.
const WORKER_STREAM_TIMEOUT_SECS: u64 = 300;

fn worker_stream_agent() -> ureq::Agent {
    rustudio_account::http::agent(
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(None)
            .timeout_connect(Some(std::time::Duration::from_secs(10)))
            .timeout_recv_response(Some(std::time::Duration::from_secs(WORKER_STREAM_TIMEOUT_SECS)))
            .timeout_per_read(Some(std::time::Duration::from_secs(WORKER_STREAM_TIMEOUT_SECS)))
            .user_agent(concat!("rustudio/", env!("CARGO_PKG_VERSION")))
            .build(),
    )
}

fn auth_blocking() -> Result<(String, String, Quota), Notice> {
    let client = rustudio_core::assets::session_client()
        .ok_or_else(|| Notice::Info(rustudio_core::i18n::t("Sign in with your Roblox account to use Ruppy.").into_owned().into()))?;
    let cookie = {
        let guard = client.lock().map_err(|_| Notice::Error(rustudio_core::i18n::t("Session lock poisoned.").into_owned()))?;
        match guard.as_ref() {
            Some(c) => c.session.cookie(),
            None => {
                return Err(Notice::Info(
                    rustudio_core::i18n::t("Sign in with your Roblox account to use Ruppy.").into_owned().into(),
                ))
            }
        }
    };
    let cookie_val = cookie.expose().to_string();
    drop(cookie);
    // One POST, over HTTPS, with only the cookie inside the JSON body.
    // The worker validates it against Roblox, discards it and returns our token.
    let body = serde_json::json!({ "cookie": cookie_val });
    let (status, text) = post_json(&format!("{WORKER_BASE}/v1/auth/roblox"), &body, None)
        .map_err(|e| Notice::Error(rustudio_core::i18n::t("Ruppy unreachable ({e})").replace("{e}", &e.to_string())))?;
    if status != 200 {
        return Err(match status {
            401 | 403 => Notice::Error(
                rustudio_core::i18n::t("Roblox rejected the session. Sign in again to use Ruppy.").into_owned().into(),
            ),
            503 => {
                let msg = serde_json::from_str::<serde_json::Value>(&text)
                    .ok()
                    .and_then(|v| v.get("message").and_then(|m| m.as_str()).map(str::to_owned))
                    .unwrap_or_else(|| rustudio_core::i18n::t("RForge is under maintenance. Try again later.").into_owned());
                Notice::Maintenance(msg)
            }
            _ => Notice::Error(rustudio_core::i18n::t("Ruppy refused the sign-in (HTTP {status}).").replace("{status}", &status.to_string())),
        });
    }
    let v: serde_json::Value = serde_json::from_str(&text)
        .map_err(|_| Notice::Error(rustudio_core::i18n::t("Ruppy answered with an unreadable payload.").into_owned()))?;
    let token = v
        .get("token")
        .and_then(|t| t.as_str())
        .ok_or_else(|| Notice::Error(rustudio_core::i18n::t("Ruppy answered without a token.").into_owned()))?
        .to_string();
    let user = v.get("user").cloned().unwrap_or(serde_json::json!({}));
    let name = user
        .get("displayName")
        .and_then(|s| s.as_str())
        .or_else(|| user.get("name").and_then(|s| s.as_str()))
        .unwrap_or("player")
        .to_string();
    let (qs, qbody) = get_with_bearer(&format!("{WORKER_BASE}/v1/quota"), &token)
        .map_err(|e| Notice::Error(rustudio_core::i18n::t("Ruppy unreachable ({e})").replace("{e}", &e.to_string())))?;
    if qs != 200 {
        return Err(http_notice(qs, &qbody));
    }
    let quota = parse_quota(&qbody)
        .ok_or_else(|| Notice::Error(rustudio_core::i18n::t("Ruppy answered with an unreadable quota.").into_owned()))?;
    Ok((token, name, quota))
}

fn spawn_auth(shared: std::sync::Arc<std::sync::Mutex<Shared>>) {
    std::thread::spawn(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(auth_blocking))
            .unwrap_or(Err(Notice::Error(rustudio_core::i18n::t("Ruppy sign-in crashed.").into_owned())));
        lock_shared(&shared).auth = Some(result);
    });
}

fn handle_sse_line(shared: &std::sync::Arc<std::sync::Mutex<Shared>>, raw: &[u8]) {
    let line = String::from_utf8_lossy(raw);
    let line = line.trim_end_matches(['\r']);
    let Some(data) = line.strip_prefix("data:") else { return };
    let data = data.trim();
    if data.is_empty() || data == "[DONE]" {
        return;
    }
    let mut sh = lock_shared(shared);
    let Some(chat) = sh.chat.as_mut() else { return };
    if let Some(delta) = extract_sse_delta(data) {
        chat.chunks.push(delta);
        return;
    }
    if looks_like_error_payload(data) && chat.error.is_none() {
        chat.error = Some(Notice::Error(rustudio_core::i18n::t("Ruppy had a problem.").into_owned()));
    }
}

fn spawn_chat(shared: std::sync::Arc<std::sync::Mutex<Shared>>, token: String, payload: serde_json::Value) {
    use std::io::Read;
    std::thread::spawn(move || {
        let resp = worker_stream_agent()
            .post(&format!("{WORKER_BASE}/v1/chat"))
            .header("Authorization", &format!("Bearer {token}"))
            .header("Content-Type", "application/json")
            .header("Accept", "text/event-stream")
            .send_json(&payload);
        match resp {
            Ok(r) => {
                let status = r.status().as_u16();
                if status != 200 {
                    let body = r
                        .into_body()
                        .with_config()
                        .limit(1 << 16)
                        .read_to_vec()
                        .map(|b| String::from_utf8_lossy(&b).into_owned())
                        .unwrap_or_default();
                    let mut sh = lock_shared(&shared);
                    if let Some(chat) = sh.chat.as_mut() {
                        chat.status = Some(status);
                        chat.error = Some(http_notice(status, &body));
                        chat.done = true;
                    }
                    return;
                }
                let remaining = r
                    .headers()
                    .get("x-ruppy-shells-remaining")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.trim().parse::<i64>().ok());
                {
                    let mut sh = lock_shared(&shared);
                    if let Some(chat) = sh.chat.as_mut() {
                        chat.accepted = true;
                        chat.remaining = remaining;
                    }
                }
                let mut reader = r.into_body().into_reader();
                let mut buf = [0u8; 8192];
                let mut line: Vec<u8> = Vec::with_capacity(1024);
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            for &b in &buf[..n] {
                                if b == b'\n' {
                                    handle_sse_line(&shared, &line);
                                    line.clear();
                                } else {
                                    line.push(b);
                                }
                            }
                        }
                        Err(e) => {
                            let mut sh = lock_shared(&shared);
                            if let Some(chat) = sh.chat.as_mut() {
                                if chat.error.is_none() {
                                    chat.error = Some(Notice::Error(rustudio_core::i18n::t("Connection dropped ({e}).").replace("{e}", &e.to_string())));
                                }
                                chat.done = true;
                            }
                            return;
                        }
                    }
                }
                if !line.is_empty() {
                    handle_sse_line(&shared, &line);
                }
                let mut sh = lock_shared(&shared);
                if let Some(chat) = sh.chat.as_mut() {
                    chat.done = true;
                }
            }
            Err(e) => {
                let mut sh = lock_shared(&shared);
                if let Some(chat) = sh.chat.as_mut() {
                    chat.error = Some(Notice::Error(rustudio_core::i18n::t("Ruppy unreachable ({e})").replace("{e}", &e.to_string())));
                    chat.done = true;
                }
            }
        }
    });
}

/* ------------------------------------------------------------------ *
 * The panel
 * ------------------------------------------------------------------ */

impl Ruppy {
    /// Today's quota, as last reported by the worker (sign-in, chat headers
    /// or an explicit refresh).
    pub fn quota(&self) -> Option<Quota> {
        self.quota.clone()
    }

    /// Ask the worker for a fresh quota. `force` is for the refresh button;
    /// the automatic path is rate-limited to 30 s.
    pub fn refresh_quota(&mut self, force: bool) {
        if self.quota_refresh_inflight {
            return;
        }
        if !force
            && self
                .quota_refreshed_at
                .is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(30))
        {
            return;
        }
        let Some(token) = self.token.clone() else {
            return;
        };
        self.quota_refresh_inflight = true;
        self.quota_refreshed_at = Some(std::time::Instant::now());
        spawn_quota(self.shared.clone(), token);
    }

    pub(crate) fn user_name(&self) -> Option<&str> {
        self.user_name.as_deref()
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.busy
    }

    pub(crate) fn notice(&self) -> Option<&Notice> {
        self.notice.as_ref()
    }

    pub(crate) fn set_notice(&mut self, n: Option<Notice>) {
        self.notice = n;
    }

    /// Sign-in state, so the pages can say "sign in" instead of spinning.
    pub(crate) fn signed_in(&self) -> bool {
        self.token.is_some()
    }

    pub(crate) fn replace_messages(&mut self, messages: Vec<Msg>) {
        self.messages = messages;
    }

    pub(crate) fn clear_messages(&mut self) {
        self.messages.clear();
    }

    /// Re-attempt sign-in after a failure (the busy screen's Retry).
    /// Start the silent sign-in if none is in flight; called on panel open.
    pub(crate) fn ensure_auth_started(&mut self) {
        if self.token.is_none()
            && !self.auth_started
            && self.notice.is_none()
            && self.service_state != ServiceState::Maintenance
        {
            self.auth_started = true;
            spawn_auth(self.shared.clone());
        }
    }

    pub(crate) fn retry_auth(&mut self) {
        if self.auth_started {
            return;
        }
        // Do NOT drop the current notice here: the caller (maintenance
        // screen) stays up with a loading beat, and `drain` replaces this
        // notice with whatever the re-check finds — a clean session clears
        // it, a 503 puts the maintenance screen right back.
        self.auth_started = true;
        spawn_auth(self.shared.clone());
    }

    /// Is a sign-in / re-auth attempt currently in flight?
    pub(crate) fn auth_inflight(&self) -> bool {
        self.auth_started
    }

    /// Drains everything the worker threads reported since the last frame.
    pub(crate) fn drain(&mut self) {
        let mut observed_service = None;
        let mut sh = lock_shared(&self.shared);
        if let Some(res) = sh.quota.take() {
            match res {
                Ok(q) => {
                    self.quota = Some(q);
                    // Quota is not a chat health check and never lifts a 503.
                    if !matches!(self.notice, Some(Notice::Maintenance(_))) {
                        self.notice = None;
                    }
                }
                Err(n) => {
                    if matches!(n, Notice::Maintenance(_)) {
                        observed_service = Some(ServiceState::Maintenance);
                        self.notice = Some(n);
                    } else if self.quota.is_none() && self.notice.is_none() {
                        // Ordinary refresh errors never displace a notice.
                        self.notice = Some(n);
                    }
                }
            }
            self.quota_refresh_inflight = false;
        }
        if let Some(res) = sh.auth.take() {
            match res {
                Ok((token, name, quota)) => {
                    self.token = Some(token);
                    self.user_name = Some(name);
                    self.quota = Some(quota);
                    // Keep the existing Retry/auth UX for now, but do NOT
                    // persist Online here: only `/v1/chat` can establish that.
                    // Nor may a concurrent auth 200 erase a quota 503 drained
                    // earlier in this very frame.
                    if observed_service != Some(ServiceState::Maintenance) {
                        self.notice = None;
                    }
                }
                Err(n) => {
                    if matches!(n, Notice::Maintenance(_)) {
                        observed_service = Some(ServiceState::Maintenance);
                    }
                    self.notice = Some(n);
                }
            }
            self.auth_started = false;
        }
        if sh.chat.as_ref().is_some_and(|c| c.accepted)
            && observed_service != Some(ServiceState::Maintenance)
        {
            // `accepted` stays true for the life of the stream. A fresh 503
            // from auth/quota on a later frame therefore takes precedence over
            // this earlier acceptance instead of being cleared every frame.
            observed_service = Some(ServiceState::Online);
            if matches!(self.notice, Some(Notice::Maintenance(_))) {
                self.notice = None;
            }
        }
        if let Some(chat) = sh.chat.as_mut() {
            if !chat.chunks.is_empty() {
                let delta = chat.chunks.join("");
                chat.chunks.clear();
                if let Some(m) = self.messages.last_mut() {
                    if m.role == Role::Assistant {
                        m.content.push_str(&delta);
                    }
                }
            }
            if let Some(rem) = chat.remaining.take() {
                if let Some(q) = &mut self.quota {
                    q.used = (q.limit - rem).max(0);
                }
            }
        }
        let finished = sh.chat.as_ref().is_some_and(|c| c.done);
        if finished {
            if let Some(chat) = sh.chat.take() {
                if let Some(err) = chat.error {
                    if matches!(chat.status, Some(401)) {
                        self.token = None; // the token expired: re-auth on next open
                    }
                    if matches!(err, Notice::Maintenance(_)) {
                        observed_service = Some(ServiceState::Maintenance);
                    }
                    if self.messages.last().is_some_and(|m| m.is_empty_assistant()) {
                        self.messages.pop();
                    }
                    self.notice = Some(err);
                } else if let Some(idx) = self.messages.iter().rposition(|m| m.is_empty_assistant()) {
                    self.messages.remove(idx); // never leave an empty bubble behind
                }
            }
            self.busy = false;
        }
        drop(sh);
        if let Some(state) = observed_service {
            self.record_service_state(state);
        }
    }

    pub(crate) fn try_send(&mut self, extra_system: Option<&str>) -> bool {
        let text = self.input.trim().to_string();
        if text.is_empty() || self.busy {
            return false;
        }
        let Some(token) = self.token.clone() else {
            self.notice = Some(Notice::Info(
                rustudio_core::i18n::t("Still connecting to Ruppy…").into_owned().into(),
            ));
            return false;
        };
        self.messages.push(Msg { role: Role::User, content: text });
        let history_start = self.messages.len().saturating_sub(24);
        let payload = serde_json::json!({
            "messages": api_messages(&self.messages[history_start..], extra_system),
            "stream": true,
            "max_tokens": 2048,
            "reasoning_effort": "low",
        });
        self.messages.push(Msg { role: Role::Assistant, content: String::new() });
        self.input.clear();
        self.busy = true;
        self.notice = None;
        lock_shared(&self.shared).chat = Some(ChatShared::default());
        spawn_chat(self.shared.clone(), token, payload);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_bubble_decodes_at_a_sane_size() {
        let img = image::load_from_memory(super::BUBBLE).expect("embedded Ruppy bubble must decode");
        assert!(img.width() >= 256 && img.height() >= 256, "bubble asset too small");
        assert!((super::BUBBLE_ASPECT - img.width() as f32 / img.height() as f32).abs() < 0.01);
    }

    #[test]
    fn sse_delta_extraction() {
        let line = r#"{"choices":[{"delta":{"content":"Hola"},"index":0}]}"#;
        assert_eq!(extract_sse_delta(line).as_deref(), Some("Hola"));
        // Reasoning-only deltas are skipped, not rendered.
        let reasoning = r#"{"choices":[{"delta":{"reasoning_content":"thinking…"},"index":0}]}"#;
        assert_eq!(extract_sse_delta(reasoning), None);
        // Usage tail / DONE sentinel carry no text.
        assert_eq!(extract_sse_delta(r#"{"choices":[],"usage":{"total_tokens":3}}"#), None);
        assert_eq!(extract_sse_delta("not json"), None);
    }

    #[test]
    fn error_payloads_are_detected() {
        assert!(looks_like_error_payload(r#"{"error":{"message":"boom"}}"#));
        assert!(!looks_like_error_payload(r#"{"choices":[{"delta":{"content":"hi"}}]}"#));
        assert!(!looks_like_error_payload("garbage"));
    }

    #[test]
    fn additive_preferences_are_caged_and_base_prompt_kept() {
        let msgs = [Msg::new(Role::User, "hi".to_string())];
        let out = api_messages(&msgs, Some("<user_preferences>be terse</user_preferences>"));
        assert_eq!(out[0]["role"], "system");
        assert_eq!(out[0]["content"], SYSTEM_PROMPT, "base prompt must lead, untouched");
        assert_eq!(out[1]["role"], "system");
        assert!(out[1]["content"].as_str().unwrap().contains("be terse"));
        assert_eq!(out.len(), 3, "base + cage + user turn");
        let plain = api_messages(&msgs, None);
        assert_eq!(plain.len(), 2, "no cage is added when there is nothing to add");
        let blank = api_messages(&msgs, Some("   "));
        assert_eq!(blank.len(), 2, "whitespace-only cage is not sent");
    }

    fn temp_state_path(tag: &str) -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("rforge-ruppy-{tag}-{}-{nonce}.state", std::process::id()))
    }

    #[test]
    fn service_state_is_one_byte_and_rejects_corrupt_values() {
        let path = temp_state_path("codec");
        assert_eq!(ServiceState::Online.encode().len(), 1);
        assert_eq!(ServiceState::Maintenance.encode().len(), 1);
        save_service_state(&path, ServiceState::Maintenance).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 1);
        assert_eq!(std::fs::read(&path).unwrap(), vec![2]);
        assert_eq!(load_service_state(&path), ServiceState::Maintenance);
        save_service_state(&path, ServiceState::Online).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 1);
        assert_eq!(load_service_state(&path), ServiceState::Online);
        std::fs::write(&path, [2, 0]).unwrap();
        assert_eq!(load_service_state(&path), ServiceState::Unknown);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn chat_503_persists_and_reopens_on_maintenance_without_auth_traffic() {
        let path = temp_state_path("restore");
        let mut r = Ruppy::with_service_state(ServiceState::Unknown, path.clone());
        r.busy = true;
        r.messages.push(Msg::new(Role::Assistant, String::new()));
        lock_shared(&r.shared).chat = Some(ChatShared {
            done: true,
            status: Some(503),
            error: Some(http_notice(503, "")),
            ..Default::default()
        });
        r.drain();
        assert!(!r.is_busy());
        assert!(r.messages.is_empty());
        assert!(matches!(r.notice(), Some(Notice::Maintenance(_))));
        assert_eq!(load_service_state(&path), ServiceState::Maintenance);

        let mut reopened = Ruppy::with_service_state(load_service_state(&path), path.clone());
        reopened.open = true;
        assert!(matches!(reopened.notice(), Some(Notice::Maintenance(_))));
        reopened.ensure_auth_started();
        assert!(!reopened.auth_inflight(), "restored maintenance must wait for explicit Retry");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn only_chat_acceptance_persists_online_and_quota_503_is_maintenance() {
        let path = temp_state_path("transitions");
        save_service_state(&path, ServiceState::Maintenance).unwrap();
        let mut r = Ruppy::with_service_state(ServiceState::Maintenance, path.clone());
        lock_shared(&r.shared).auth = Some(Ok((
            "token".into(),
            "player".into(),
            Quota { used: 0, limit: 10 },
        )));
        r.drain();
        assert!(r.notice().is_none(), "legacy Retry/auth UX remains unchanged for now");
        assert_eq!(load_service_state(&path), ServiceState::Maintenance, "auth is not chat health");

        lock_shared(&r.shared).chat = Some(ChatShared { accepted: true, ..Default::default() });
        r.drain();
        assert_eq!(load_service_state(&path), ServiceState::Online);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 1);

        r.quota = Some(Quota { used: 1, limit: 10 });
        lock_shared(&r.shared).quota = Some(Err(http_notice(503, "")));
        r.drain();
        assert!(matches!(r.notice(), Some(Notice::Maintenance(_))));
        assert_eq!(load_service_state(&path), ServiceState::Maintenance);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn quota_remaining_never_underflows() {
        let q = Quota { used: 3, limit: 10 };
        assert_eq!(q.remaining(), 7);
        let exhausted = Quota { used: 10, limit: 10 };
        assert_eq!(exhausted.remaining(), 0);
        let over = Quota { used: 15, limit: 10 };
        assert_eq!(over.remaining(), 0);
        let parsed = parse_quota(r#"{"used":4,"limit":10,"remaining":6,"day":"2026-12-03"}"#).unwrap();
        assert_eq!(parsed.remaining(), 6);
    }
}
