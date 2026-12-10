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
enum Role {
    User,
    Assistant,
}

struct Msg {
    role: Role,
    content: String,
}

enum Notice {
    Maintenance(String),
    OutOfShells,
    Error(String),
    Info(String),
}

#[derive(Clone)]
pub struct Quota {
    used: i64,
    limit: i64,
}

impl Quota {
    fn remaining(&self) -> i64 {
        (self.limit - self.used).max(0)
    }
}

/// Result of one network action, reported back from its worker thread.
#[derive(Default)]
struct Shared {
    auth: Option<Result<(String, String, Quota), Notice>>,
    chat: Option<ChatShared>,
}

/// The streaming relay to NIM. Chunks are drained by the frame; `done` flips
/// exactly once per request.
#[derive(Default)]
struct ChatShared {
    chunks: Vec<String>,
    done: bool,
    remaining: Option<i64>,
    error: Option<Notice>,
    status: Option<u16>,
}

/// The full Ruppy panel state. Belongs to the editor.
pub struct Ruppy {
    /// Whether the panel is open.
    pub open: bool,
    shared: std::sync::Arc<std::sync::Mutex<Shared>>,
    token: Option<String>,
    user_name: Option<String>,
    messages: Vec<Msg>,
    pub input: String,
    busy: bool,
    auth_started: bool,
    quota: Option<Quota>,
    notice: Option<Notice>,
}

impl Default for Ruppy {
    fn default() -> Self {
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
            notice: None,
        }
    }
}

const SYSTEM_PROMPT: &str = "You are Ruppy, the RForge mascot — a friendly, concise AI that helps people build Roblox games inside RForge Studio (an open-source, offline-capable Roblox Studio). You live inside the editor. Keep replies warm, short and practical; prefer small, working steps over long plans. You do not claim to have executed code or changed the world unless a tool result says so.";

fn api_messages(messages: &[Msg]) -> Vec<serde_json::Value> {
    let mut out = Vec::with_capacity(messages.len() + 1);
    out.push(serde_json::json!({
        "role": "system",
        "content": SYSTEM_PROMPT,
    }));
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
        _ => Notice::Error(format!("Ruppy is not available right now (HTTP {status}).")),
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
        let guard = client.lock().map_err(|_| Notice::Error("Session lock poisoned.".to_string()))?;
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
        .map_err(|e| Notice::Error(format!("Ruppy unreachable ({e})")))?;
    if status != 200 {
        return Err(match status {
            401 | 403 => Notice::Error(
                rustudio_core::i18n::t("Roblox rejected the session. Sign in again to use Ruppy.").into_owned().into(),
            ),
            503 => {
                let msg = serde_json::from_str::<serde_json::Value>(&text)
                    .ok()
                    .and_then(|v| v.get("message").and_then(|m| m.as_str()).map(str::to_owned))
                    .unwrap_or_else(|| "RForge is under maintenance. Try again later.".to_string());
                Notice::Maintenance(msg)
            }
            _ => Notice::Error(format!("Ruppy refused the sign-in (HTTP {status}).")),
        });
    }
    let v: serde_json::Value = serde_json::from_str(&text)
        .map_err(|_| Notice::Error("Ruppy answered with an unreadable payload.".to_string()))?;
    let token = v
        .get("token")
        .and_then(|t| t.as_str())
        .ok_or_else(|| Notice::Error("Ruppy answered without a token.".to_string()))?
        .to_string();
    let user = v.get("user").cloned().unwrap_or(serde_json::json!({}));
    let name = user
        .get("displayName")
        .and_then(|s| s.as_str())
        .or_else(|| user.get("name").and_then(|s| s.as_str()))
        .unwrap_or("player")
        .to_string();
    let (qs, qbody) = get_with_bearer(&format!("{WORKER_BASE}/v1/quota"), &token)
        .map_err(|e| Notice::Error(format!("Ruppy unreachable ({e})")))?;
    if qs != 200 {
        return Err(http_notice(qs, &qbody));
    }
    let quota = parse_quota(&qbody)
        .ok_or_else(|| Notice::Error("Ruppy answered with an unreadable quota.".to_string()))?;
    Ok((token, name, quota))
}

fn spawn_auth(shared: std::sync::Arc<std::sync::Mutex<Shared>>) {
    std::thread::spawn(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(auth_blocking))
            .unwrap_or(Err(Notice::Error("Ruppy sign-in crashed.".to_string())));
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
        chat.error = Some(Notice::Error("Ruppy had a problem.".to_string()));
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
                                    chat.error = Some(Notice::Error(format!("Connection dropped ({e}).")));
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
                    chat.error = Some(Notice::Error(format!("Ruppy unreachable ({e})")));
                    chat.done = true;
                }
            }
        }
    });
}

/* ------------------------------------------------------------------ *
 * The panel
 * ------------------------------------------------------------------ */

impl Msg {
    fn is_empty_assistant(&self) -> bool {
        self.role == Role::Assistant && self.content.is_empty()
    }
}

impl Ruppy {
    /// Drains everything the worker threads reported since the last frame.
    fn drain(&mut self) {
        let mut sh = lock_shared(&self.shared);
        if let Some(res) = sh.auth.take() {
            match res {
                Ok((token, name, quota)) => {
                    self.token = Some(token);
                    self.user_name = Some(name);
                    self.quota = Some(quota);
                    self.notice = None;
                }
                Err(n) => self.notice = Some(n),
            }
            self.auth_started = false;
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
    }

    fn try_send(&mut self) {
        let text = self.input.trim().to_string();
        if text.is_empty() || self.busy {
            return;
        }
        let Some(token) = self.token.clone() else {
            self.notice = Some(Notice::Info(
                rustudio_core::i18n::t("Still connecting to Ruppy…").into_owned().into(),
            ));
            return;
        };
        self.messages.push(Msg { role: Role::User, content: text });
        let history_start = self.messages.len().saturating_sub(24);
        let payload = serde_json::json!({
            "messages": api_messages(&self.messages[history_start..]),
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
    }
}

impl crate::app::Editor {
    /// The Ruppy panel: a compact, self-contained chat anchored to the
    /// top bar's Ruppy button. Signs in silently, streams replies from the
    /// worker, and shows today's Shells in the header.
    pub fn ruppy_panel(&mut self, ctx: &egui::Context) {
        if !self.ruppy.open {
            return;
        }
        self.ruppy.drain();
        if self.ruppy.token.is_none() && !self.ruppy.auth_started && self.ruppy.notice.is_none() {
            self.ruppy.auth_started = true;
            spawn_auth(self.ruppy.shared.clone());
        }
        if self.ruppy.busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }

        let pal = crate::studio_ui::theme::current();
        let mut open = true;
        let title = rustudio_core::i18n::t("Ruppy AI");
        egui::Window::new(title.as_ref())
            .id(egui::Id::new("ruppy.window"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 72.0))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .constrain_to(crate::ui_bounds::window_rect(ctx).shrink(8.0))
            .frame(
                egui::Frame::window(&ctx.global_style())
                    .fill(pal.chrome)
                    .stroke(egui::Stroke::new(1.0, pal.divider))
                    .corner_radius(10.0)
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ctx, |ui| {
                ui.set_width(384.0);
                ui.spacing_mut().item_spacing.y = 8.0;

                // ---- Header: mascot, name, Shells pill -------------------
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(46.0, 46.0), egui::Sense::hover());
                    paint(
                        ui.painter(),
                        Rect::from_center_size(r.center(), egui::vec2(46.0, 38.0)),
                    );
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new("Ruppy")
                                .strong()
                                .size(16.0)
                                .color(pal.text),
                        );
                        let sub = match &self.ruppy.user_name {
                            Some(name) => rustudio_core::i18n::t("Online as {name}").replace("{name}", name),
                            None => rustudio_core::i18n::t("Connecting…").into_owned(),
                        };
                        ui.label(egui::RichText::new(sub).size(11.0).color(pal.text_muted));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(q) = &self.ruppy.quota {
                            let remaining = q.remaining();
                            let pill = format!("{remaining} / {} Shells", q.limit);
                            let font = egui::FontId::proportional(11.0);
                            let galley = ui.painter().layout_no_wrap(pill, font, pal.accent);
                            let text_size = galley.size();
                            let pill_rect_size = egui::vec2(text_size.x + 20.0, text_size.y + 10.0);
                            let (r, resp) = ui.allocate_exact_size(pill_rect_size, egui::Sense::hover());
                            ui.painter()
                                .rect_filled(r, egui::CornerRadius::same((r.height() * 0.5) as u8), pal.accent_soft);
                            ui.painter().galley(
                                egui::pos2(r.center().x - text_size.x * 0.5, r.center().y - text_size.y * 0.5),
                                galley,
                                pal.accent,
                            );
                            resp.on_hover_text(rustudio_core::i18n::t(
                                "Free Shells per day. They refill at midnight UTC.",
                            ));
                        } else {
                            ui.spinner();
                        }
                    });
                });

                // ---- Messages -------------------------------------------
                egui::ScrollArea::vertical()
                    .id_salt("ruppy.messages")
                    .max_height(264.0)
                    .min_scrolled_height(264.0)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.set_width(384.0);
                        if self.ruppy.messages.is_empty() {
                            ui.add_space(24.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    egui::RichText::new(rustudio_core::i18n::t("How can I help with your game today?"))
                                        .size(12.5)
                                        .color(pal.text_dim),
                                );
                            });
                            ui.add_space(24.0);
                        }
                        for m in &self.ruppy.messages {
                            let is_user = m.role == Role::User;
                            let caption = if is_user { "You" } else { "Ruppy" };
                            let row = |ui: &mut egui::Ui| {
                                ui.vertical(|ui| {
                                    ui.label(
                                        egui::RichText::new(caption)
                                            .size(9.5)
                                            .color(pal.text_dim),
                                    );
                                    let frame = egui::Frame::default()
                                        .fill(if is_user { pal.pill_bg } else { pal.card })
                                        .stroke(egui::Stroke::new(1.0, pal.divider))
                                        .inner_margin(egui::Margin::same(8))
                                        .corner_radius(egui::CornerRadius::same(10));
                                    frame.show(ui, |ui| {
                                        ui.set_max_width(280.0);
                                        if m.is_empty_assistant() {
                                            let (r, _) = ui.allocate_exact_size(
                                                egui::vec2(64.0, 14.0),
                                                egui::Sense::hover(),
                                            );
                                            let t = ui.input(|i| i.time) as f32;
                                            for i in 0..3 {
                                                let phase = t * 2.4 - i as f32 * 0.4;
                                                let alpha = 0.3 + 0.7 * (phase.sin() * 0.5 + 0.5);
                                                ui.painter().circle_filled(
                                                    egui::pos2(r.left() + 8.0 + i as f32 * 14.0, r.center().y),
                                                    3.4,
                                                    pal.text_muted.gamma_multiply(alpha),
                                                );
                                            }
                                        } else {
                                            ui.label(
                                                egui::RichText::new(&m.content)
                                                    .size(12.5)
                                                    .color(pal.text),
                                            );
                                        }
                                    });
                                });
                            };
                            if is_user {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), row);
                            } else {
                                row(ui);
                            }
                            ui.add_space(2.0);
                        }
                    });

                // ---- Notice strip ----------------------------------------
                if let Some(notice) = &self.ruppy.notice {
                    let (text, color) = match notice {
                        Notice::Maintenance(m) => (m.clone(), pal.warning),
                        Notice::OutOfShells => (
                            rustudio_core::i18n::t("You're out of Shells for today. They refill at midnight UTC.")
                                .into_owned(),
                            pal.warning,
                        ),
                        Notice::Error(e) => (e.clone(), pal.warning),
                        Notice::Info(i) => (i.clone(), pal.accent),
                    };
                    egui::Frame::default()
                        .fill(color.gamma_multiply(0.14))
                        .inner_margin(egui::Margin::same(8))
                        .corner_radius(egui::CornerRadius::same(8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                                crate::plush::paint(ui.painter(), r, "alert-triangle", color);
                                ui.label(egui::RichText::new(text).size(11.0).color(color));
                            });
                        });
                    if self.ruppy.token.is_none() && !self.ruppy.auth_started {
                        if ui
                            .add(egui::Button::new(egui::RichText::new(rustudio_core::i18n::t("Retry")))
                                .min_size(egui::vec2(72.0, 24.0)))
                            .clicked()
                        {
                            self.ruppy.notice = None;
                            self.ruppy.auth_started = true;
                            spawn_auth(self.ruppy.shared.clone());
                        }
                    }
                }

                // ---- Input row -------------------------------------------
                ui.horizontal(|ui| {
                    let field_width = (ui.available_width() - 46.0).max(120.0);
                    let te = ui.add_sized(
                        [field_width, 32.0],
                        egui::TextEdit::singleline(&mut self.ruppy.input)
                            .hint_text(rustudio_core::i18n::t("Message Ruppy…"))
                            .margin(egui::Margin::symmetric(10, 7)),
                    );
                    let can_send = !self.ruppy.busy && !self.ruppy.input.trim().is_empty() && self.ruppy.token.is_some();
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(38.0, 32.0), egui::Sense::click());
                    let fill = if resp.hovered() && can_send {
                        pal.pill_hover
                    } else {
                        pal.accent_soft
                    };
                    ui.painter().rect_filled(r, egui::CornerRadius::same(8), fill);
                    let icon_rect = egui::Rect::from_center_size(r.center(), egui::vec2(17.0, 17.0));
                    crate::plush::paint(
                        ui.painter(),
                        icon_rect,
                        "arrow-right",
                        if can_send { pal.accent } else { pal.text_dim },
                    );
                    let enter = te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (resp.clicked() && can_send) || (enter && can_send) {
                        self.ruppy.try_send();
                        te.request_focus();
                    }
                });

                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new(rustudio_core::i18n::t("Ruppy can make mistakes — double-check its output."))
                            .size(9.5)
                            .color(pal.text_dim),
                    );
                });
            });
        if !open {
            self.ruppy.open = false;
        }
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
