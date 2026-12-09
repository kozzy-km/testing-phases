//! The Start Page: what Studio shows when no place is open. One scrolling
//! page holds everything: template cards for a new place, the experiences
//! recently opened from Roblox, My Experiences, Shared with Me, one section
//! per group, and the files opened from disk. The search box filters all of
//! it; the sidebar jumps to a section; headers collapse. Plus an open-by-ID
//! box. Picking
//! anything opens it and the editor takes over; File > Close Place comes
//! back here.
//!
//! Lists load on their own threads (as cloud_ui.rs does) through the same
//! CloudApi; opening goes through `Editor::open_cloud` / `PendingAction`, so
//! Team Create prompts, the download cache and offline reopen behave the
//! same as File > Open from Roblox.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};

use egui::{Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use rustudio_account::cloud::{fan_out, GroupInfo};
use rustudio_account::{parse_place_ref, CloudApi, CreatorKind, Experience, ExperienceSource};

use crate::app::{Editor, PendingAction};
use crate::cloud_ui::Paged;
use crate::studio_ui::theme;
use template_prefs::{Custom, Entry, TemplatePrefs};
use templates::{Kind, Source, TemplateInfo};

mod builtin;
mod group_cache;
pub mod template_prefs;
#[cfg(test)]
mod studio_diff;
pub mod templates;

type Listing = Option<Result<Vec<Experience>, String>>;

/// Lists carry the load generation they were asked in ([`StartPage::gen`]):
/// one from before a Refresh or account switch is dropped.
enum Msg {
    Page(u64, ExperienceSource, u32, Result<(Vec<Experience>, bool), String>),
    Groups(u64, Result<Vec<GroupInfo>, String>),
    Icon(u64, egui::ColorImage),
    /// Studio's template list (develop `v1/gametemplates`).
    Templates(Result<Vec<TemplateInfo>, String>),
    /// A template's decoded document (built off the UI thread) and how it was sourced.
    TemplatePlace(TemplateInfo, Result<rustudio_core::doc::Document, String>, String),
    /// One of the person's templates, read from its stored file.
    /// (key, name, the place file)
    CustomPlace(String, String, Result<Vec<u8>, String>),
    Done,
}

/// A place card bloomed into its detail surface, liquid-glass style.
/// Everything the expanded sheet needs is captured at open time, so it
/// animates independently of the grid and survives scroll position.
struct CardExpansion {
    /// The place to play / edit; None for entries that can't open.
    place_id: Option<u64>,
    universe_id: u64,
    name: String,
    creator: String,
    sub: String,
    team_create: bool,
    icon: Option<egui::TextureId>,
    /// The card's rect when it was tapped — the spring's origin.
    origin: Rect,
    opened_at: std::time::Instant,
    closing_at: Option<std::time::Instant>,
}

pub struct StartPage {
    pub visible: bool,
    /// The document that was open when the page came up: another one means
    /// something was opened, so the page goes away.
    pub doc_id: u64,
    /// Sections the person folded away (by key: recent, mine, shared,
    /// group:<id>, files).
    collapsed: HashSet<String>,
    /// Card sections opened past their first two rows ("Show all").
    expanded: HashSet<String>,
    /// A sidebar click: scroll that section's header into view.
    jump: Option<String>,
    /// Currently highlighted sidebar destination ("home", "recent", "files", "mine", "shared", "group:<id>").
    active_nav: String,
    search: String,
    url: String,
    url_error: Option<String>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    jobs: usize,
    /// Bumped by every (re)load of the lists.
    gen: u64,
    lists: HashMap<ExperienceSource, Paged>,
    groups: Option<Result<Vec<GroupInfo>, String>>,
    icons: HashMap<u64, egui::TextureHandle>,
    /// When each icon landed, for its fade-in from the skeleton.
    icon_fades: HashMap<u64, std::time::Instant>,
    icons_asked: HashSet<u64>,
    /// Whether the lists were loaded for a signed-in session yet.
    loaded_signed_in: bool,
    /// Studio's templates in its order: Roblox's list once it arrives,
    /// the measured one until then (or offline).
    templates: Vec<TemplateInfo>,
    templates_asked: bool,
    /// The Templates tab: None is All.
    template_tab: Option<Kind>,
    /// The template whose place is being fetched.
    opening: Option<String>,
    /// A fetched and decoded template place, for the editor to open.
    opened: Option<(TemplateInfo, Result<rustudio_core::doc::Document, String>, String)>,
    opened_custom: Option<(String, String, Result<Vec<u8>, String>)>,
    /// A template just opened: its preview is taken from the 3D view once
    /// the place has loaded (key, document, when it opened).
    tpl_capture: Option<(String, u64, std::time::Instant)>,
    /// A preview being saved off the UI thread: (key, the picture or why not).
    tpl_preview_rx: Option<Receiver<(String, Result<Option<PathBuf>, String>)>>,
    /// Hidden templates, the person's own and the order (templates.json).
    pub tpl: TemplatePrefs,
    /// The "My Templates" tab (template_tab is then ignored).
    tpl_mine: bool,
    /// A template being renamed: (key, text).
    tpl_rename: Option<(String, String)>,
    /// A Remove clicked once: the second click removes.
    tpl_remove: Option<String>,
    /// The last thing a template edit said (text, is an error).
    tpl_note: Option<(String, bool)>,
    /// Custom thumbnails by file.
    tpl_thumbs: HashMap<PathBuf, Option<egui::TextureHandle>>,
    /// The place card currently bloomed open, liquid-glass style.
    card_open: Option<CardExpansion>,
    /// When the banner's X was tapped; the rise-and-fade out plays, then the
    /// dismissal is persisted (keyed to the entry's `opened_at`).
    note_exit: Option<std::time::Instant>,
}

fn is_stale_default_place_name(name: &str, place_id: u64) -> bool {
    let trimmed = name.trim();
    trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("baseplate")
        || trimmed.contains("'s Place")
        || trimmed.contains("\u{2019}s Place")
        || trimmed == format!("Place {place_id}")
}

impl StartPage {
    /// Drops the lists of the previous account (account switch); they load
    /// again for the new one.
    pub fn forget_lists(&mut self) {
        self.lists.clear();
        self.groups = None;
        self.loaded_signed_in = false;
        self.gen += 1;
    }

    /// Updates any loaded Experience entries matching `universe_id` in place
    /// so Start Page lists reflect an experience rename immediately.
    pub fn rename_experience(&mut self, universe_id: u64, new_name: &str) {
        let trimmed = new_name.trim();
        if universe_id == 0 || trimmed.is_empty() {
            return;
        }
        for paged in self.lists.values_mut() {
            if let Some(Ok(list)) = &mut paged.list {
                for exp in list.iter_mut() {
                    if exp.id == universe_id {
                        exp.name = trimmed.to_string();
                    }
                }
            }
        }
    }

    /// Finds a freshly loaded experience name for `universe_id`.
    fn fresh_experience_name(&self, universe_id: u64) -> Option<&str> {
        if universe_id == 0 {
            return None;
        }
        for paged in self.lists.values() {
            if let Some(Ok(list)) = &paged.list {
                for exp in list {
                    if exp.id == universe_id {
                        let name = exp.name.trim();
                        if !name.is_empty() {
                            return Some(name);
                        }
                    }
                }
            }
        }
        None
    }

    /// Finds a freshly loaded experience name for `(universe_id, place_id)`
    /// when `place_id` is that experience's root place.
    fn fresh_root_experience_name(&self, universe_id: u64, place_id: u64) -> Option<&str> {
        if universe_id == 0 || place_id == 0 {
            return None;
        }
        for paged in self.lists.values() {
            if let Some(Ok(list)) = &paged.list {
                for exp in list {
                    if exp.id == universe_id && exp.root_place_id == Some(place_id) {
                        let name = exp.name.trim();
                        if !name.is_empty() {
                            return Some(name);
                        }
                    }
                }
            }
        }
        None
    }

    /// Resolves the best display name for a Recent card, preferring a freshly
    /// loaded experience name for root places over stale default place names.
    pub fn recent_display_name<'a>(&'a self, o: &'a rustudio_account::CloudOrigin) -> &'a str {
        if let Some(exp_name) = self.fresh_root_experience_name(o.universe_id, o.place_id) {
            if !is_stale_default_place_name(exp_name, o.place_id)
                && (is_stale_default_place_name(&o.name, o.place_id) || exp_name != o.name)
            {
                return exp_name;
            }
        }
        if o.root_place_id > 0
            && o.place_id == o.root_place_id
            && is_stale_default_place_name(&o.name, o.place_id)
            && !is_stale_default_place_name(&o.experience, o.place_id)
        {
            return o.experience.as_str();
        }
        if o.name.trim().is_empty() && !o.experience.trim().is_empty() {
            return o.experience.as_str();
        }
        o.name.as_str()
    }
}

impl Default for StartPage {
    fn default() -> Self {
        let (tx, rx) = channel();
        StartPage {
            visible: false,
            doc_id: 0,
            collapsed: HashSet::new(),
            expanded: HashSet::new(),
            jump: None,
            active_nav: "home".into(),
            search: String::new(),
            url: String::new(),
            url_error: None,
            tx,
            rx,
            jobs: 0,
            gen: 0,
            lists: HashMap::new(),
            groups: None,
            icons: HashMap::new(),
            icon_fades: HashMap::new(),
            icons_asked: HashSet::new(),
            loaded_signed_in: false,
            templates: templates::measured(),
            templates_asked: false,
            template_tab: None,
            opening: None,
            opened: None,
            opened_custom: None,
            tpl_capture: None,
            tpl_preview_rx: None,
            tpl: TemplatePrefs::load(),
            tpl_mine: false,
            tpl_rename: None,
            tpl_remove: None,
            tpl_note: None,
            tpl_thumbs: HashMap::new(),
            card_open: None,
            note_exit: None,
        }
    }
}

/// What a click on the page asks for (applied after drawing).
enum Do {
    Jump(String),
    Toggle(String),
    ShowAll(String),
    Template(TemplateInfo),
    TemplateTab(Option<Kind>),
    TemplateMine,
    TemplateCustom(Custom),
    TemplateHide(String, bool),
    TemplateMove(String, String, bool),
    TemplateAdd,
    TemplateRename(String, String),
    TemplateThumb(String),
    TemplateReplace(String),
    TemplateRemove(String),
    TemplateRestore,
    OpenFile(Option<PathBuf>),
    OpenFolder,
    Cloud(u64, bool),
    Forget(u64),
    ForgetFile(PathBuf),
    Refresh,
    More(ExperienceSource),
    Account,
    Settings,
    Copy(String),
    /// Open a local place/model file and share it via the system share sheet.
    ShareFile(PathBuf),
    /// Open a local place/model file and serve it over LAN with a QR.
    SendFileToPc(PathBuf),
}

const MIN_CARD_W: f32 = 162.0;
const MAX_CARD_W: f32 = 220.0;
const CARD_H: f32 = 168.0;
const GAP: f32 = 14.0;

// Start Page palette (deep slate chrome + elevated cards + vibrant blue accent).


impl StartPage {
    fn api(ed_client: Option<rustudio_core::assets::SharedClient>, ep: rustudio_account::Endpoints) -> Option<CloudApi> {
        let session = {
            let g = ed_client.as_ref()?.lock().ok()?;
            g.as_ref()?.session.downloader()
        };
        Some(CloudApi::new(session, ep, None))
    }

    fn spawn(
        &mut self,
        client: Option<rustudio_core::assets::SharedClient>,
        ep: rustudio_account::Endpoints,
        f: impl FnOnce(Option<CloudApi>, &Sender<Msg>) + Send + 'static,
    ) {
        self.jobs += 1;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            f(Self::api(client, ep), &tx);
            let _ = tx.send(Msg::Done);
        });
    }

    fn poll(&mut self, ctx: &egui::Context) -> Vec<Experience> {
        // Fade bookkeeping for icons that finished fading in long ago.
        self.icon_fades.retain(|_, t| t.elapsed().as_secs_f32() < 2.0);
        let mut arrived_experiences = Vec::new();
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Page(gen, src, page, r) => {
                    if gen != self.gen {
                        continue;
                    }
                    if let Ok((rows, _)) = &r {
                        arrived_experiences.extend(rows.iter().cloned());
                    }
                    if let Some(p) = self.lists.get_mut(&src) {
                        p.arrived(page, r);
                    }
                }
                Msg::Groups(gen, r) => {
                    if gen == self.gen {
                        self.groups_arrived(r);
                    }
                }
                Msg::Icon(u, img) => {
                    let t = ctx.load_texture(format!("start_icon_{u}"), img, egui::TextureOptions::LINEAR);
                    self.icons.insert(u, t);
                    self.icon_fades.insert(u, std::time::Instant::now());
                }
                Msg::Templates(Ok(list)) => self.templates = list,
                Msg::Templates(Err(_)) => {}
                Msg::TemplatePlace(t, doc, how) => {
                    self.opening = None;
                    self.opened = Some((t, doc, how));
                }
                Msg::CustomPlace(key, name, r) => {
                    self.opening = None;
                    self.opened_custom = Some((key, name, r));
                }
                Msg::Done => self.jobs = self.jobs.saturating_sub(1),
            }
        }
        arrived_experiences
    }

    /// The account's groups: each one's first page is already on its way
    /// (the same job asks for them, [`Editor::start_load_all`]).
    fn groups_arrived(&mut self, r: Result<Vec<GroupInfo>, String>) {
        match r {
            Ok(groups) => {
                let ids: HashSet<u64> = groups.iter().map(|g| g.id).collect();
                self.lists.retain(|s, _| !matches!(s, ExperienceSource::Group(g) if !ids.contains(g)));
                for g in &groups {
                    // A cached list stays until its page 0 replaces it.
                    self.lists.entry(ExperienceSource::Group(g.id)).or_insert_with(|| {
                        let mut p = Paged::fresh();
                        p.next_page();
                        p
                    });
                }
                self.groups = Some(Ok(groups));
            }
            Err(e) => {
                // Offline or refused: the last session's lists stay.
                let cached = self.lists.iter_mut().filter(|(s, _)| matches!(s, ExperienceSource::Group(_)));
                let mut any = false;
                for (_, p) in cached {
                    any = true;
                    p.arrived(0, Err(e.clone()));
                }
                if !any {
                    self.groups = Some(Err(e));
                }
            }
        }
    }

    fn busy(&self) -> bool {
        self.jobs > 0
    }

    /// What New Experience opens: Studio's default template
    /// (FStringStudioDefaultNewTemplatePlaceId, Baseplate).
    fn default_template(&self) -> TemplateInfo {
        let find = |l: &[TemplateInfo]| l.iter().find(|t| t.place_id == templates::DEFAULT_PLACE_ID).cloned();
        find(&self.templates).or_else(|| find(&templates::measured())).expect("Baseplate is in the measured list")
    }

    /// RUSTUDIO_START_PAGE=recent|mine|shared|files|group:<id>: start
    /// scrolled there.
    pub fn open_page(&mut self, name: &str) {
        if matches!(name, "home" | "recent" | "mine" | "shared" | "files") || group_id(name).is_some() {
            self.active_nav = name.to_string();
            self.jump = Some(name.to_string());
        }
    }
}

fn signed_out() -> String {
    "Sign in to Roblox to list your experiences.".into()
}

impl Editor {
    /// Shows the Start Page (startup with nothing to open, File > Close Place).
    pub fn show_start_page(&mut self) {
        self.start.visible = true;
        self.start.doc_id = self.game.doc.id;
        self.start.url_error = None;
    }

    /// Refreshes Start Page experience lists in the background if they have
    /// already been loaded for the signed-in account.
    pub fn refresh_start_page_lists(&mut self) {
        if self.start.loaded_signed_in && self.game.account.signed_in() {
            self.start_load_all();
        }
    }

    fn start_client(&self) -> (Option<rustudio_core::assets::SharedClient>, rustudio_account::Endpoints) {
        (self.game.account.shared_client(), self.cloud.endpoints.clone())
    }

    /// (Re)loads every list: My Experiences, Shared with Me, the groups.
    /// The groups and their lists from the last session show at once (a
    /// disk cache), then one job asks for the groups and each group's first
    /// page, GROUP_FANOUT at a time, each list showing as it arrives.
    fn start_load_all(&mut self) {
        let (client, ep) = self.start_client();
        let uid = self.game.account.user_id();
        let sp = &mut self.start;
        sp.gen += 1;
        let gen = sp.gen;
        sp.icons_asked.clear();
        sp.lists.clear();
        sp.groups = Some(Ok(Vec::new()));
        if let Some(cached) = uid.and_then(group_cache::load) {
            for g in &cached {
                sp.lists.insert(ExperienceSource::Group(g.id), Paged {
                    list: Some(Ok(g.experiences.clone())),
                    page: 0,
                    more: g.more,
                    loading: true,
                    refreshing: true,
                });
            }
            sp.groups = Some(Ok(cached.into_iter().map(|g| g.info()).collect()));
        }
        sp.spawn(client, ep, move |a, tx| {
            let groups = match a.ok_or_else(signed_out).and_then(|a| a.groups().map(|g| (a, g)).map_err(|e| e.0)) {
                Ok(v) => v,
                Err(e) => {
                    let _ = tx.send(Msg::Groups(gen, Err(e)));
                    return;
                }
            };
            let (a, groups) = groups;
            let _ = tx.send(Msg::Groups(gen, Ok(groups.clone())));
            let pages = fan_out(&groups, |g| {
                let src = ExperienceSource::Group(g.id);
                let r = a.experiences_page(src, 0, 25).map_err(|e| e.0);
                let _ = tx.send(Msg::Page(gen, src, 0, r.clone()));
                r
            });
            if let Some(uid) = uid {
                group_cache::save(uid, &groups, &pages);
            }
        });
        self.start_reset_list(ExperienceSource::Mine);
        self.start_reset_list(ExperienceSource::Shared);
    }

    fn start_reset_list(&mut self, src: ExperienceSource) {
        self.start.lists.insert(src, Paged::fresh());
        self.start_load_page(src);
    }

    fn start_load_page(&mut self, src: ExperienceSource) {
        let Some(page) = self.start.lists.get_mut(&src).and_then(Paged::next_page) else { return };
        let (client, ep) = self.start_client();
        let gen = self.start.gen;
        self.start.spawn(client, ep, move |a, tx| {
            let r = a.ok_or_else(signed_out).and_then(|a| a.experiences_page(src, page, 25).map_err(|e| e.0));
            let _ = tx.send(Msg::Page(gen, src, page, r));
        });
    }

    fn start_icons(&mut self, ids: Vec<u64>) {
        let ids: Vec<u64> = ids.into_iter().filter(|i| self.start.icons_asked.insert(*i)).collect();
        if ids.is_empty() {
            return;
        }
        let (client, ep) = self.start_client();
        self.start.spawn(client, ep, move |a, tx| {
            let Some(a) = a else { return };
            let Ok(urls) = a.icon_urls(&ids) else { return };
            for (id, url) in urls {
                let Ok(bytes) = a.image(&url) else { continue };
                let Ok(img) = image::load_from_memory(&bytes) else { continue };
                let img = img.thumbnail(150, 150).to_rgba8();
                let size = [img.width() as usize, img.height() as usize];
                let _ = tx.send(Msg::Icon(id, egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw())));
            }
        });
    }

    /// Studio's template list and the templates' icons: both public, so
    /// they load signed out too.
    fn start_templates(&mut self) {
        self.start.templates_asked = true;
        let ep = self.cloud.endpoints.clone();
        let known: Vec<u64> = self.start.templates.iter().map(|t| t.universe_id).collect();
        for u in &known {
            self.start.icons_asked.insert(*u);
        }
        self.start.spawn(None, ep.clone(), move |_, tx| {
            let list = templates::fetch_list(&ep.develop);
            let mut ids = known.clone();
            if let Ok(l) = &list {
                ids.extend(l.iter().map(|t| t.universe_id).filter(|u| !known.contains(u)));
            }
            let _ = tx.send(Msg::Templates(list));
            for (id, png) in templates::fetch_icons(&ep.thumbnails, &ids) {
                let Ok(img) = image::load_from_memory(&png) else { continue };
                let img = img.thumbnail(256, 256).to_rgba8();
                let size = [img.width() as usize, img.height() as usize];
                let _ = tx.send(Msg::Icon(id, egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw())));
            }
        });
    }

    /// Opens a template as Studio does: its place file (downloaded with the
    /// session, else cached), else the built-in copy. Decoding runs inside the
    /// worker thread so the UI thread never stalls on large `.rbxl` files.
    fn start_open_template(&mut self, t: TemplateInfo) {
        if self.start.opening.is_some() {
            return;
        }
        self.start.opening = Some(t.name.clone());
        let (client, ep) = self.start_client();
        self.start.spawn(client, ep, move |a, tx| {
            let (doc, how) = match templates::fetch_place(a.as_ref(), t.place_id) {
                Ok((bytes, src)) => match templates::new_place(&t, Some(&bytes)) {
                    Ok(d) => (Ok(d), match src {
                        Source::Downloaded(v) => format!("downloaded version {v}"),
                        Source::Cached(v) => format!("cached version {v}"),
                        Source::BuiltIn => "built in".into(),
                    }),
                    Err(e) => (templates::new_place(&t, None), format!("built in; its place file didn't load: {e}")),
                },
                Err(why) => (templates::new_place(&t, None), format!("built in; {why}")),
            };
            let _ = tx.send(Msg::TemplatePlace(t, doc, how));
        });
    }

    /// A fetched and decoded template becomes the document.
    fn start_finish_template(&mut self) {
        let Some((t, doc, how)) = self.start.opened.take() else { return };
        match doc {
            Ok(doc) => {
                // The editor camera starts at the template's saved Camera,
                // as Studio's does (set_document).
                self.set_document(doc);
                self.info(format!("New place from the {} template ({how})", t.name));
            }
            Err(e) => self.error(format!("Couldn't open the {} template: {e} ({how})", t.name)),
        }
    }

    fn start_open_custom(&mut self, c: Custom) {
        if self.start.opening.is_some() {
            return;
        }
        self.start.opening = Some(c.name.clone());
        let (client, ep) = self.start_client();
        self.start.spawn(client, ep, move |_, tx| {
            let r = std::fs::read(&c.file).map_err(|e| format!("{}: {e}", c.file.display()));
            let _ = tx.send(Msg::CustomPlace(format!("c:{}", c.id), c.name, r));
        });
    }

    fn start_finish_custom(&mut self) {
        let Some((key, name, r)) = self.start.opened_custom.take() else { return };
        match r.and_then(|b| rustudio_core::doc::Document::from_place_bytes(&b, name.clone())) {
            Ok(doc) => {
                self.set_document(doc);
                self.start.tpl_capture = Some((key, self.game.doc.id, std::time::Instant::now()));
                self.info(format!("New place from your {name} template"));
            }
            Err(e) => self.start.tpl_note = Some((format!("Couldn't open {name}: {e}"), true)),
        }
    }

    /// Once a frame: a template opened a moment ago gets its preview, the 3D
    /// view as drawn once the place and its assets have loaded (through the
    /// place's saved camera, unless the person already moved it). One frame
    /// read back, nothing rendered for it.
    pub fn template_preview_tick(&mut self) {
        if let Some(rx) = &self.start.tpl_preview_rx {
            match rx.try_recv() {
                Ok((key, Ok(Some(path)))) => {
                    self.start.tpl.set_preview(&key, path);
                    self.start_save_templates();
                    self.start.tpl_preview_rx = None;
                }
                Ok(_) | Err(std::sync::mpsc::TryRecvError::Disconnected) => self.start.tpl_preview_rx = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        let Some((key, doc, at)) = self.start.tpl_capture.clone() else { return };
        if self.game.doc.id != doc || at.elapsed().as_secs() > 120 {
            // Closed, or Play started, or it never settled.
            self.start.tpl_capture = None;
            return;
        }
        let settled = at.elapsed().as_secs_f32() >= 2.0
            && self.game.play.is_none()
            && self.game.viewport_rect.is_positive()
            && !self.place_loading()
            && self.game.draw_cache.waiting.is_empty()
            && rustudio_core::assets::content_queue_size() == 0
            && !self.game.assets.busy()
            && !self.game.textures.decoding();
        if !settled {
            return;
        }
        self.start.tpl_capture = None;
        let frame = self.game.renderer.as_ref().zip(self.game.render_state.as_ref()).and_then(|(r, rs)| r.read_frame(rs));
        let Some((w, h, rgba)) = frame else { return };
        let Some(id) = key.strip_prefix("c:").map(str::to_string) else { return };
        let (tx, rx) = channel();
        self.start.tpl_preview_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send((key, template_prefs::save_preview(&id, w, h, rgba)));
        });
    }

    /// A file dialog for the template editor closed with a file.
    pub fn start_template_file(&mut self, purpose: &crate::file_dialog::Purpose, path: PathBuf) {
        use crate::file_dialog::Purpose;
        let r = match purpose {
            Purpose::TemplateAdd => self.start.tpl.add(&path).map(|key| {
                // Where the new card shows: All, with its name ready to edit.
                if self.start.template_tab.is_some() {
                    self.start.template_tab = None;
                }
                let name = self.start.tpl.custom.last().map(|c| c.name.clone()).unwrap_or_default();
                self.start.tpl_rename = Some((key, name.clone()));
                format!("Added {name}: name it, or press Enter to keep that name")
            }),
            Purpose::TemplateThumb(key) => self.start.tpl.set_thumb(key, &path).map(|_| "Thumbnail set".to_string()),
            Purpose::TemplateReplace(key) => self.start.tpl.replace_file(key, &path).map(|_| format!("Now opens a copy of {}", path.display())),
            _ => return,
        };
        self.start.tpl_note = Some(match r {
            Ok(m) => (m, false),
            Err(e) => (e, true),
        });
        self.start_save_templates();
    }

    fn start_save_templates(&mut self) {
        if let Err(e) = self.start.tpl.save() {
            self.start.tpl_note = Some((format!("Couldn't save the template list: {e}"), true));
        }
    }

    fn start_template_dialog(&mut self, purpose: crate::file_dialog::Purpose) {
        use crate::file_dialog::{Kind as DKind, Purpose};
        let d = match purpose {
            Purpose::TemplateThumb(_) => crate::file_dialog::Request::new().add_filter("Image", &["png", "jpg", "jpeg"]),
            _ => crate::file_dialog::Request::new().add_filter("Roblox place", &["rbxl", "rbxlx"]),
        };
        let d = match self.ui.recent.iter().find(|p| p.is_file()).and_then(|p| p.parent()) {
            Some(dir) => d.set_directory(dir),
            None => d,
        };
        self.dialogs.start(purpose, d, DKind::PickFile);
    }

    /// Draws the Start Page over the whole window. False once it has gone
    /// (something was opened): the editor draws this frame instead.
    pub fn start_page_ui(&mut self, ui: &mut egui::Ui) -> bool {
        if !self.start.visible {
            crate::start_fx::end();
            return false;
        }
        if self.game.doc.id != self.start.doc_id {
            self.start.visible = false;
            self.start.card_open = None;
            crate::start_fx::end();
            return false;
        }
        let ctx = ui.ctx().clone();
        self.game.account.restore();
        let arrived = self.start.poll(&ctx);
        if !arrived.is_empty() {
            let _ = self.cloud.cache.sync_experience_names(&arrived);
        }
        if let Some(Ok(groups)) = &self.start.groups {
            // Only groups that list something (the others stay hidden).
            let shown = groups.iter().map(|g| g.id).filter(|id| {
                !matches!(self.start.lists.get(&ExperienceSource::Group(*id)).and_then(|p| p.list.as_ref()), None | Some(Err(_)))
                    && !matches!(self.start.lists.get(&ExperienceSource::Group(*id)).and_then(|p| p.list.as_ref()), Some(Ok(v)) if v.is_empty())
            });
            crate::group_icons::request(&ctx, &self.cloud.endpoints.thumbnails, shown);
        }
        if !self.start.templates_asked {
            self.start_templates();
        }
        if self.start.opened_custom.is_some() {
            self.start_finish_custom();
        }
        if self.start.opened.is_some() {
            self.start_finish_template();
            if self.game.doc.id != self.start.doc_id {
                self.start.visible = false;
                return false;
            }
        }
        // Signing in (or the session check finishing) fills the lists.
        let signed = self.game.account.signed_in();
        if signed && !self.start.loaded_signed_in {
            self.start.loaded_signed_in = true;
            self.start_load_all();
        }
        let mut todo: Vec<Do> = Vec::new();
        // Ctrl+N / Ctrl+O / Ctrl+Shift+O, as in Studio's start page.
        if !ctx.egui_wants_keyboard_input() {
            ctx.input_mut(|i| {
                use egui::{Key, KeyboardShortcut, Modifiers};
                if i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::N)) {
                    todo.push(Do::Template(self.start.default_template()));
                }
                if i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::O)) {
                    todo.push(Do::OpenFile(None));
                }
                if i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::K)) {
                    // The command bar consumes this on the next paint.
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("rforge_focus_command"), true));
                }
            });
        }

        // One scale from the viewport's short side drives the chrome, the type
        // and the card grid, so the page adapts to density and size together
        // instead of a single width breakpoint (src/start_fx.rs).
        let m = crate::start_fx::begin(&ctx);
        let compact = m.compact;
        // No left rail: navigation lives in the bottom bar next to the
        // profile button instead, which keeps the page full-width and the
        // canvas clean. The bar is reserved before the central panel so it
        // can never be pushed below the viewport.
        egui::Panel::bottom("start_bottom_bar")
            .exact_size(m.bar_h)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(theme::current().start_sidebar).inner_margin(egui::Margin::same(0)))
            .show(ui, |ui| {
                self.start_bottom_bar(ui, &mut todo);
                let r = ui.max_rect();
                ui.painter().hline(r.x_range(), r.min.y, Stroke::new(1.0, theme::current().border));
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::current().start_canvas).inner_margin(egui::Margin::same(0)))
            .show(ui, |ui| self.start_body(ui, compact, &mut todo));
        self.start_continue_note(&ctx, &mut todo);

        for d in todo {
            match d {
                Do::Jump(k) => {
                    self.start.active_nav = k.clone();
                    self.start.collapsed.remove(&k);
                    self.start.jump = Some(k);
                }
                Do::Toggle(k) => {
                    if !self.start.collapsed.remove(&k) {
                        self.start.collapsed.insert(k);
                    }
                }
                Do::ShowAll(k) => {
                    if !self.start.expanded.remove(&k) {
                        self.start.expanded.insert(k);
                    }
                }
                Do::Refresh => self.start_load_all(),
                Do::More(src) => self.start_load_page(src),
                Do::Template(t) => self.start_open_template(t),
                Do::TemplateTab(k) => {
                    self.start.template_tab = k;
                    self.start.tpl_mine = false;
                }
                Do::TemplateMine => {
                    self.start.template_tab = None;
                    self.start.tpl_mine = true;
                }
                Do::TemplateCustom(c) => self.start_open_custom(c),
                Do::TemplateHide(k, hide) => {
                    self.start.tpl.set_hidden(&k, hide);
                    self.start_save_templates();
                }
                Do::TemplateMove(from, to, after) => {
                    let roblox = self.start.templates.clone();
                    self.start.tpl.move_entry(&roblox, &from, &to, after);
                    self.start_save_templates();
                }
                Do::TemplateAdd => self.start_template_dialog(crate::file_dialog::Purpose::TemplateAdd),
                Do::TemplateRename(k, name) => {
                    let name = name.trim().to_string();
                    if let (false, Some(c)) = (name.is_empty(), self.start.tpl.custom_mut(&k)) {
                        c.name = name;
                        self.start_save_templates();
                    }
                    self.start.tpl_rename = None;
                }
                Do::TemplateThumb(k) => self.start_template_dialog(crate::file_dialog::Purpose::TemplateThumb(k)),
                Do::TemplateReplace(k) => self.start_template_dialog(crate::file_dialog::Purpose::TemplateReplace(k)),
                Do::TemplateRemove(k) => {
                    if self.start.tpl_remove.as_deref() == Some(k.as_str()) {
                        let name = self.start.tpl.custom_mut(&k).map(|c| c.name.clone()).unwrap_or_default();
                        self.start.tpl.remove(&k);
                        self.start.tpl_remove = None;
                        self.start.tpl_note = Some((format!("Removed {name}"), false));
                        self.start_save_templates();
                    } else {
                        self.start.tpl_remove = Some(k);
                    }
                }
                Do::TemplateRestore => {
                    self.start.tpl.restore_defaults();
                    self.start.tpl_note = Some(("Roblox's templates are all back, in Roblox's order".into(), false));
                    self.start_save_templates();
                }
                Do::OpenFile(p) => self.request(PendingAction::Open(p)),
                Do::OpenFolder => self.request(PendingAction::OpenFolder),
                Do::Cloud(p, copy) => {
                    self.start.url_error = None;
                    self.open_cloud(p, None, copy);
                }
                Do::Forget(p) => {
                    let _ = self.cloud.cache.forget(p);
                }
                Do::ForgetFile(p) => {
                    self.ui.recent.retain(|r| *r != p);
                    crate::studio_ui::save_recent(&self.ui);
                }
                Do::Account => self.toggle_account_popover(),
                Do::Settings => self.ui.studio_settings.open_at("rustudio", false),
                Do::Copy(s) => ctx.copy_text(s),
                Do::ShareFile(p) => {
                    self.open_path(p);
                    self.handoff.share_file(&self.game.doc);
                }
                Do::SendFileToPc(p) => {
                    self.open_path(p);
                    self.handoff.send_to_pc(&self.game.doc);
                }
            }
        }
        if self.start.busy() || self.cloud.busy() || self.game.account.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        true
    }

    /// The command bar. The old hero banner (greeting, date, the crab)
    /// is gone: the page opens straight into one floating capsule, wide
    /// enough to be the instrument it is — no more full-width banner
    /// eating the top of the canvas. It filters everything on the page as
    /// you type, and turns into an "Open" button when what you pasted
    /// parses as a place link or ID.
    fn start_search_header(&mut self, ui: &mut egui::Ui, todo: &mut Vec<Do>) {
        let busy = self.start.busy() || self.cloud.busy();
        let m = crate::start_fx::metrics();
        let avail = ui.available_width();
        let compact = avail < 560.0;
        let scale = m.scale.clamp(0.85, 1.15);
        let bar_h = 44.0 * scale;
        let bar_w = if compact { avail } else { avail.min(690.0 * scale) };
        let offset = (avail - bar_w) * 0.5;
        // Slot 0: the bar arrives first of all, dropping in from above.
        let enter = crate::start_fx::entrance(ui.ctx(), 0);
        // Any keystroke that changes the query re-flows the grids below.
        crate::start_fx::search_changed(&self.start.search);

        let (row, _) = ui.allocate_exact_size(Vec2::new(avail, bar_h + 4.0), Sense::hover());
        if enter < 0.999 {
            ui.multiply_opacity(enter);
        }
        let bar_r = Rect::from_min_size(Pos2::new(row.min.x + offset, row.min.y + 2.0), Vec2::new(bar_w, bar_h));
        let (resp, place, refresh) = command_bar(ui, "start_command_input", &mut self.start.search, busy, bar_r);
        if resp.changed() {
            // Typing again clears the complaint from the last bad Enter.
            self.start.url_error = None;
        }
        if let Some(place_id) = place {
            todo.push(Do::Cloud(place_id, false));
        } else {
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if enter && !self.start.search.trim().is_empty() {
                let q = self.start.search.trim();
                // Only complain about the input when it was trying to be a
                // place at all — plain words are just a search.
                let maybe_place = q.chars().all(|c| c.is_ascii_digit())
                    || q.contains("roblox.com")
                    || q.contains("places/")
                    || q.contains("games/");
                match parse_place_ref(q) {
                    Ok(p) => todo.push(Do::Cloud(p.place_id, false)),
                    Err(_) if maybe_place => {
                        self.start.url_error = Some(rustudio_core::i18n::t("That doesn't look like a place link or ID").into_owned())
                    }
                    Err(_) => {}
                }
            }
        }
        if refresh {
            todo.push(Do::Refresh);
        }
    }

    /// The floating "pick up where you left off" banner: an Apple-style
    /// frosted notification pinned to the top-right of the canvas, with the
    /// place one tap away and an X to dismiss. Dismissal is remembered per
    /// recent entry (`opened_at`), so a *newer* entry re-arms the banner;
    /// the X plays a short rise-and-fade before it is gone.
    fn start_continue_note(&mut self, ctx: &egui::Context, todo: &mut Vec<Do>) {
        if !self.start.search.trim().is_empty() {
            return;
        }
        // Not over the bloomed place card.
        if self.start.card_open.is_some() {
            return;
        }
        let latest = self.cloud.cache.recent().into_iter().max_by_key(|r| r.opened_at);
        let at: u64 = latest.as_ref().map(|e| e.opened_at).unwrap_or(0);
        if rustudio_core::rustudio_settings::continue_note_dismissed_at() == Some(at) {
            return;
        }
        let now = unix_now();
        let pal = theme::current();
        // Exit: a quick rise and fade; the dismissal persists once it lands.
        let exit = self.start.note_exit.map(|e| (e.elapsed().as_secs_f32() / 0.18).clamp(0.0, 1.0));
        if exit == Some(1.0) {
            rustudio_core::rustudio_settings::set_continue_note_dismissed_at(at);
            self.start.note_exit = None;
            return;
        }
        if exit.is_some() {
            ctx.request_repaint();
        }
        let rise = exit.unwrap_or(0.0).powi(2);
        let pop = crate::start_fx::pop(ctx);
        let enter = pop.clamp(0.0, 1.0);
        let opacity = (enter * (1.0 - rise)).clamp(0.0, 1.0);
        let screen = ctx.content_rect();
        let note_w = if screen.width() < 480.0 { screen.width() - 28.0 } else { 384.0 };
        let note_h = 74.0f32;
        // The real thing slides down from the top edge — centred, not cornered.
        let top = screen.min.y + 14.0 - (1.0 - enter) * 82.0 - rise * 34.0;
        let pos = Pos2::new(screen.center().x - note_w * 0.5, top);
        egui::Area::new(egui::Id::new("start_continue_note"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                ui.set_width(note_w);
                ui.set_min_size(Vec2::new(note_w, note_h));
                ui.multiply_opacity(opacity);
                let (r, resp) = ui.allocate_exact_size(Vec2::new(note_w, note_h), Sense::click());
                let hov = crate::motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
                let press = crate::motion::press(ui.ctx(), resp.id.with("press"), resp.is_pointer_button_down_on());
                let p = ui.painter().clone();
                // One opaque slate, a specular top, a hairline — a real banner,
                // not a tint film laid over the page.
                p.add(egui::epaint::Shadow {
                    offset: [0, 12],
                    blur: 34,
                    spread: 0,
                    color: crate::motion::fade(Color32::BLACK, if pal.is_light { 0.38 } else { 0.62 }),
                }.as_shape(r, CornerRadius::same(20)));
                let plate = crate::motion::mix(pal.start_card, pal.card, 0.42);
                p.rect_filled(r, CornerRadius::same(20), plate);
                let spec = if pal.is_light { Color32::from_white_alpha(96) } else { Color32::from_white_alpha(30) };
                p.rect_filled(
                    Rect::from_min_max(r.min, Pos2::new(r.max.x, r.min.y + 2.0)),
                    CornerRadius { nw: 20, ne: 20, sw: 0, se: 0 },
                    spec,
                );
                p.rect_stroke(r, CornerRadius::same(20), Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
                if hov > 0.01 {
                    // A breath of light when the banner is hovered.
                    p.rect_filled(r, CornerRadius::same(20), Color32::from_white_alpha((14.0 * hov) as u8));
                }
                // Icon tile: accent, app-icon style.
                let side = 42.0f32;
                let tile = Rect::from_center_size(
                    Pos2::new(r.min.x + 13.0 + side * 0.5, r.center().y),
                    Vec2::splat(side),
                );
                p.rect_filled(tile, CornerRadius::same(12), crate::motion::mix(pal.accent, pal.accent_hover, 0.35 * hov));
                rustudio_engine::ti::paint(
                    &p,
                    tile.shrink(side * 0.27),
                    if latest.is_some() { "clock" } else { "sparkles" },
                    pal.text_on_accent,
                );
                // The copy column.
                let tx = tile.max.x + 12.0;
                let x_center = Pos2::new(r.max.x - 21.0, r.min.y + 19.0);
                overline(
                    ui,
                    Pos2::new(tx, r.min.y + 9.5),
                    &rustudio_core::i18n::t("RForge").to_uppercase(),
                    8.5,
                    1.8,
                    pal.text_muted,
                );
                match &latest {
                    Some(entry) => {
                        let ago_txt = ago(now, entry.opened_at).to_uppercase();
                        let ago_font = egui::FontId::monospace(8.5);
                        let ago_w = p.layout_no_wrap(ago_txt.clone(), ago_font.clone(), pal.text_dim).size().x;
                        p.text(
                            Pos2::new(r.max.x - 44.0 - ago_w, r.min.y + 14.0),
                            egui::Align2::LEFT_CENTER,
                            ago_txt,
                            ago_font,
                            pal.text_dim,
                        );
                        p.text(
                            Pos2::new(tx, r.min.y + 33.0),
                            egui::Align2::LEFT_CENTER,
                            rustudio_core::i18n::t("Pick up where you left off"),
                            crate::display::semibold(12.5),
                            pal.text,
                        );
                        let name = self.start.recent_display_name(&entry.origin).to_string();
                        let name = elide(&p, &name, &crate::display::regular(11.0), (r.max.x - tx - 12.0).max(40.0));
                        p.text(
                            Pos2::new(tx, r.min.y + 51.0),
                            egui::Align2::LEFT_CENTER,
                            name,
                            crate::display::regular(11.0),
                            pal.text_muted,
                        );
                    }
                    None => {
                        p.text(
                            Pos2::new(tx, r.min.y + 33.0),
                            egui::Align2::LEFT_CENTER,
                            rustudio_core::i18n::t("Start something new"),
                            crate::display::semibold(12.5),
                            pal.text,
                        );
                        p.text(
                            Pos2::new(tx, r.min.y + 51.0),
                            egui::Align2::LEFT_CENTER,
                            rustudio_core::i18n::t("A blank Baseplate, one tap away"),
                            crate::display::regular(11.0),
                            pal.text_muted,
                        );
                    }
                }
                // The X: a real target now — a 34-point hit with a 27-point
                // circle and a 13-point glyph, and it wins the click.
                let xr = Rect::from_center_size(x_center, Vec2::splat(34.0));
                let xresp = ui.interact(xr, egui::Id::new("start_continue_note_close"), Sense::click());
                let xhov = crate::motion::hover(ui.ctx(), xresp.id.with("hov"), xresp.hovered());
                let xside = 27.0 + 2.0 * xhov;
                p.rect_filled(
                    Rect::from_center_size(x_center, Vec2::splat(xside)),
                    CornerRadius::same((xside * 0.5) as u8),
                    crate::motion::mix(pal.pill_bg, pal.pill_hover, xhov),
                );
                rustudio_engine::ti::paint(
                    &p,
                    Rect::from_center_size(x_center, Vec2::splat(13.0)),
                    "x",
                    crate::motion::mix(pal.text_muted, pal.text, xhov),
                );
                if xresp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.hovered() && !xresp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if press > 0.01 {
                    // A deeper shade while the banner is held down.
                    p.rect_filled(r, CornerRadius::same(20), Color32::from_black_alpha((22.0 * press) as u8));
                }
                if xresp.clicked() {
                    if crate::motion::enabled() {
                        self.start.note_exit = Some(std::time::Instant::now());
                        ui.ctx().request_repaint();
                    } else {
                        rustudio_core::rustudio_settings::set_continue_note_dismissed_at(at);
                    }
                } else if resp.clicked() {
                    match &latest {
                        Some(entry) => todo.push(Do::Cloud(entry.origin.place_id, false)),
                        None => todo.push(Do::Template(self.start.default_template())),
                    }
                }
            });
    }

    /// The bottom bar, one quiet surface: the lockup at the far left, the
    /// primary action beside it, then the navigation tabs as icons — and the
    /// profile button at the far right, right next to them. Settings moved
    /// into the profile menu, so the bar is navigation only. The pill
    /// travels behind the active tab instead of blinking.
    fn start_bottom_bar(&mut self, ui: &mut egui::Ui, todo: &mut Vec<Do>) {
        let m = crate::start_fx::metrics();
        let pal = theme::current();
        let scale = m.scale;
        let h = m.bar_h;
        let compact = m.compact;
        let w = ui.available_width();
        // Entrance: the bar rises into place as the page arrives.
        let enter = crate::start_fx::entrance(ui.ctx(), 1);
        if enter < 0.999 {
            ui.multiply_opacity(enter);
        }
        let dy = (1.0 - enter) * 22.0;
        let (bar, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
        let bar = bar.translate(egui::vec2(0.0, dy));
        let cy = bar.center().y;
        let p = ui.painter().clone();
        // A whisper of light along the top edge, so the bar reads as glass
        // laid over the canvas rather than a slab stuck to it.
        p.rect_filled(
            Rect::from_min_size(bar.min, Vec2::new(bar.width(), 1.0)),
            CornerRadius::ZERO,
            Color32::from_white_alpha(if pal.is_light { 40 } else { 16 }),
        );

        // ---- Far left: the lockup ---------------------------------------
        let mut x = bar.min.x + (if compact { 8.0 } else { 14.0 }) * scale;
        let logo = 26.0 * scale;
        crate::icons::paint_monogram(&p, Rect::from_center_size(Pos2::new(x + logo * 0.5, cy), Vec2::splat(logo)), pal.text);
        x += logo + 8.0 * scale;
        if !compact {
            let name_font = crate::display::semibold(15.5 * scale);
            p.text(Pos2::new(x, cy + 0.5 * scale), egui::Align2::LEFT_CENTER, "RForge", name_font.clone(), pal.text);
            x += p.layout_no_wrap("RForge".to_string(), name_font, pal.text).size().x;
        }
        x += (if compact { 10.0 } else { 18.0 }) * scale;

        // ---- Primary action: New Experience -----------------------------
        let new_label = if compact { rustudio_core::i18n::t("New").into_owned() } else { rustudio_core::i18n::t("New Experience").into_owned() };
        let new_font = crate::display::semibold(12.5 * scale);
        let new_tw = p.layout_no_wrap(new_label.clone(), new_font.clone(), pal.text_on_accent).size().x;
        let new_w = new_tw + 44.0 * scale + 14.0;
        let new_h = 36.0 * scale.max(0.9);
        let new_r = Rect::from_min_size(Pos2::new(x, cy - new_h * 0.5), Vec2::new(new_w, new_h));
        let new_id = egui::Id::new("start_new_experience");
        let new_resp = ui.interact(new_r, new_id, Sense::click());
        let new_hov = crate::motion::hover(ui.ctx(), new_id.with("hov"), new_resp.hovered());
        let new_press = crate::motion::press(ui.ctx(), new_id.with("press"), new_resp.is_pointer_button_down_on());
        let new_r = crate::motion::scale(new_r, crate::motion::press_scale(new_press));
        p.add(egui::epaint::Shadow {
            offset: [0, 4],
            blur: (10.0 + 6.0 * new_hov) as u8,
            spread: 0,
            color: crate::motion::fade(pal.accent_hero, 0.30 + 0.25 * new_hov),
        }.as_shape(new_r, CornerRadius::same((new_h * 0.5) as u8)));
        p.rect_filled(
            new_r,
            CornerRadius::same((new_h * 0.5) as u8),
            crate::motion::mix(pal.accent_hero, Color32::WHITE, 0.10 * new_hov),
        );
        let ic = Rect::from_center_size(Pos2::new(new_r.min.x + 13.0 * scale + 6.0, new_r.center().y), Vec2::splat(16.0 * scale));
        rustudio_engine::ti::paint(&p, ic, "plus", pal.text_on_accent);
        p.text(
            Pos2::new(ic.max.x + 7.0 * scale, new_r.center().y),
            egui::Align2::LEFT_CENTER,
            new_label,
            new_font,
            pal.text_on_accent,
        );
        if new_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let new_resp = new_resp.on_hover_text(format!("A new Baseplate place ({})", crate::studio_ui::shortcut_label("Ctrl+N")));
        if new_resp.clicked() {
            todo.push(Do::Template(self.start.default_template()));
        }
        x = new_r.max.x + (if compact { 6.0 } else { 10.0 }) * scale;

        // ---- Open from File / Open Folder -------------------------------
        for (icon, label, hint, shortcut, action) in [
            ("file-text", "Open from File...", "Open a .rbxl/.rbxm from disk", Some(crate::studio_ui::shortcut_label("Ctrl+O")), Do::OpenFile(None)),
            ("folder", "Open Folder...", "A *.project.json folder (files are the truth)", None, Do::OpenFolder),
        ] {
            let side = (if compact { 32.0 } else { 34.0 }) * scale;
            let r = Rect::from_center_size(Pos2::new(x + side * 0.5, cy), Vec2::splat(side));
            let id = egui::Id::new(("start_open", icon));
            let resp = ui.interact(r, id, Sense::click());
            let hov = crate::motion::hover(ui.ctx(), id.with("hov"), resp.hovered());
            if hov > 0.01 {
                p.rect_filled(r, CornerRadius::same(9), crate::motion::fade(pal.pill_bg, 0.4 + 0.6 * hov));
            }
            rustudio_engine::ti::paint(&p, r.shrink(side * 0.28), icon, crate::motion::mix(pal.text_muted, pal.text, hov));
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let resp = match &shortcut {
                Some(s) => resp.on_hover_text(s.to_string()),
                None => resp.on_hover_text(hint),
            };
            if resp.clicked() {
                todo.push(action);
            }
            x = r.max.x + 4.0 * scale;
        }

        // ---- Far right: the profile button ------------------------------
        let signed = self.game.account.signed_in();
        let checking = matches!(self.game.account.state, crate::account_ui::SessionState::Checking(_));
        let profile = self.game.account.profile().cloned();
        let avatar = 35.0 * scale;
        let name_font = crate::display::semibold(11.5 * scale);
        let sub_font = crate::display::regular(9.0 * scale);
        let (name, sub) = match (&profile, signed) {
            (Some(pr), true) => (
                if pr.display_name.is_empty() { pr.name.clone() } else { pr.display_name.clone() },
                format!("@{}", pr.name),
            ),
            _ => (
                rustudio_core::i18n::t("Sign in").into_owned(),
                rustudio_core::i18n::t("Working offline").into_owned(),
            ),
        };
        let text_w = if compact {
            0.0
        } else {
            p.layout_no_wrap(name.clone(), name_font.clone(), pal.text)
                .size()
                .x
                .max(p.layout_no_wrap(sub.clone(), sub_font.clone(), pal.text_muted).size().x)
                .min(150.0 * scale)
        };
        let btn_w = (if compact { 52.0 } else { 16.0 + avatar + 10.0 + text_w.max(1.0) + 14.0 }) * scale.max(1.0).min(1.15);
        let pbtn = Rect::from_min_size(Pos2::new(bar.max.x - btn_w - (if compact { 8.0 } else { 14.0 }) * scale, bar.min.y + (bar.height() - 42.0 * scale) * 0.5), Vec2::new(btn_w, 42.0 * scale));
        let pbtn_id = egui::Id::new("start_profile_button");
        let presp = ui.interact(pbtn, pbtn_id, Sense::click());
        let phov = crate::motion::hover(ui.ctx(), pbtn_id.with("hov"), presp.hovered());
        // The plate: quiet by default, warmed on hover.
        p.rect_filled(pbtn, CornerRadius::same((21.0 * scale) as u8), crate::motion::fade(pal.pill_bg, phov * 0.9));
        let head = Rect::from_center_size(Pos2::new(pbtn.min.x + 11.0 * scale + avatar * 0.5, pbtn.center().y), Vec2::splat(avatar));
        match (&profile, signed) {
            (Some(pr), true) => {
                self.game.account.paint_head(ui, head, pr.id, &pr.name);
                p.circle_stroke(head.center(), avatar * 0.5 + 1.5, Stroke::new(1.5, crate::motion::fade(pal.accent, 0.55 + 0.35 * phov)));
                // Presence dot.
                let dot = Pos2::new(head.max.x - 1.5, head.max.y - 1.5);
                p.circle_filled(dot, 4.6 * scale, pal.success);
                p.circle_stroke(dot, 4.6 * scale, Stroke::new(2.0, pal.start_sidebar));
            }
            _ => {
                p.circle_filled(head.center(), avatar * 0.5, pal.pill_bg);
                p.circle_stroke(head.center(), avatar * 0.5, Stroke::new(1.0, crate::motion::mix(pal.border, pal.accent, 0.35 + 0.4 * phov)));
                rustudio_engine::ti::paint(&p, head.shrink(avatar * 0.26), "user", if checking { pal.warning } else { pal.text_muted });
            }
        }
        if !compact {
            let tx = head.max.x + 10.0 * scale;
            let max_w = (pbtn.max.x - tx - 10.0 * scale).max(20.0);
            p.text(
                Pos2::new(tx, pbtn.center().y - 7.5 * scale),
                egui::Align2::LEFT_CENTER,
                elide(&p, &name, &name_font, max_w),
                name_font,
                pal.text,
            );
            p.text(
                Pos2::new(tx, pbtn.center().y + 8.0 * scale),
                egui::Align2::LEFT_CENTER,
                elide(&p, &sub, &sub_font, max_w),
                sub_font,
                if signed { pal.text_muted } else { pal.accent },
            );
        }
        if presp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let presp = presp.on_hover_text(rustudio_core::i18n::t("Roblox account"));
        // The popover anchors to this button.
        self.ui_rects.insert("account", pbtn);
        if presp.clicked() {
            todo.push(Do::Account);
        }

        // ---- Navigation: icons, centred between the actions and the profile
        let tab = 40.0 * scale;
        let tab_h = (h - 12.0 * scale).max(30.0 * scale);
        let mut entries: Vec<(String, String, Option<&'static str>, bool)> = vec![
            ("home".into(), "Home".into(), Some("home"), false),
            ("recent".into(), "Recent".into(), Some("clock"), false),
            ("files".into(), "Recent Files".into(), Some("file-code"), false),
            ("mine".into(), "Mine".into(), Some("stack-2"), false),
            ("shared".into(), "Shared".into(), Some("users"), false),
        ];
        if let Some(Ok(groups)) = &self.start.groups {
            let mut taken = 0;
            for g in groups {
                if taken >= 4 {
                    break;
                }
                let has = self
                    .start
                    .lists
                    .get(&ExperienceSource::Group(g.id))
                    .map(|p| &p.list)
                    .is_none_or(|l| matches!(l, None | Some(Ok(_))) && !matches!(l, Some(Ok(v)) if v.is_empty()));
                if has {
                    taken += 1;
                    entries.push((format!("group:{}", g.id), g.name.clone(), None, true));
                }
            }
        }
        let group_gap = if entries.len() > 5 { 10.0 * scale } else { 0.0 };
        let total_nav = entries.len() as f32 * tab + group_gap;
        let left_edge = x;
        let right_edge = pbtn.min.x - 6.0 * scale;
        let mut nav_x = ((left_edge + right_edge) * 0.5 - total_nav * 0.5).clamp(left_edge, (right_edge - total_nav).max(left_edge));
        // First pass: lay the tab rects out so the pill knows its target.
        let mut tab_rects: Vec<Rect> = Vec::with_capacity(entries.len());
        let mut active_rect: Option<Rect> = None;
        let mut seen_group = false;
        for (key, _, _, indent) in entries.iter() {
            if *indent && !seen_group {
                seen_group = true;
                nav_x += group_gap;
            }
            let r = Rect::from_center_size(Pos2::new(nav_x + tab * 0.5, cy), Vec2::new(tab, tab_h));
            tab_rects.push(r);
            if self.start.active_nav == *key {
                active_rect = Some(r);
            }
            nav_x += tab;
        }
        // The traveling pill, painted behind the glyphs.
        if let Some(pill) = crate::start_fx::bar_pill(ui.ctx(), active_rect) {
            let pill_size = Vec2::new(pill.width().min(tab - 2.0 * scale), pill.height().min(tab_h));
            let pill_r = Rect::from_center_size(pill.center(), pill_size);
            p.rect_filled(pill_r, CornerRadius::same((pill_r.height() * 0.32) as u8), pal.accent_soft);
            // A bright whisker along the pill's bottom edge: the tab reads as selected.
            let whisker = Rect::from_center_size(
                Pos2::new(pill_r.center().x, pill_r.max.y - 3.0 * scale),
                Vec2::new(pill_r.width() * 0.42, 2.4 * scale),
            );
            p.rect_filled(whisker, CornerRadius::same(2), pal.accent);
        }
        // Second pass: the glyphs themselves.
        for ((key, label, icon_name, _), r) in entries.iter().zip(tab_rects.iter()) {
            let id = egui::Id::new(("start_tab", key));
            let resp = ui.interact(*r, id, Sense::click());
            let active = self.start.active_nav == *key;
            let hov = crate::motion::hover(ui.ctx(), id.with("hov"), resp.hovered());
            if !active && hov > 0.01 {
                p.rect_filled(*r, CornerRadius::same((r.height() * 0.32) as u8), crate::motion::fade(pal.pill_bg, 0.30 + 0.55 * hov));
            }
            let icon_color = if active {
                pal.accent
            } else if resp.hovered() {
                pal.text
            } else {
                pal.text_muted
            };
            if let Some(gid) = group_id(key) {
                crate::group_icons::paint(ui, Rect::from_center_size(r.center(), Vec2::splat(20.0 * scale)), gid);
            } else if let Some(icon) = icon_name {
                let ir = Rect::from_center_size(r.center(), Vec2::splat(19.0 * scale));
                rustudio_engine::ti::paint(&p, ir, icon, icon_color);
            }
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let resp = resp.on_hover_text(rustudio_core::i18n::t(label));
            if resp.clicked() {
                todo.push(Do::Jump(key.clone()));
            }
        }
    }

    fn start_body(&mut self, ui: &mut egui::Ui, compact: bool, todo: &mut Vec<Do>) {
        // A section change is an instant cut with a whisper of travel — no
        // opacity dip, nothing translucent anywhere on the canvas.
        let sec_dx = crate::start_fx::section(ui.ctx(), &self.start.active_nav.clone());
        // Navigation lives in the bottom bar next to the profile button, so
        // the canvas stays one clean surface. Opening a place by ID or URL
        // stays in the command bar, docked on the hero's bottom edge
        // (start_search_header).
        let pad_x = if compact { 16 } else { 24 };
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::current().start_canvas)
                    .inner_margin(egui::Margin {
                        left: pad_x + sec_dx as i8,
                        right: pad_x,
                        top: 18,
                        bottom: 0,
                    }),
            )
            .show(ui, |ui| {
                // A whisper of accent light pooling at the top of the canvas,
                // so the header sits in a lit room instead of on flat paint.
                let cr = ui.max_rect();
                crate::motion::radial_glow(
                    ui.painter(),
                    Pos2::new(cr.center().x, cr.top() - cr.height() * 0.85),
                    cr.width() * 0.72,
                    theme::current().accent_hero,
                    0.075,
                );
                self.start_search_header(ui, todo);
                if let Some(e) = self.cloud.open_error.clone().or(self.start.url_error.clone()) {
                    ui.add_space(8.0);
                    egui::Frame::new()
                        .fill(theme::current().warning.gamma_multiply(if theme::current().is_light { 0.14 } else { 0.22 }))
                        .stroke(Stroke::new(1.0, theme::current().warning.gamma_multiply(0.5)))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::symmetric(12, 6))
                        .show(ui, |ui| {
                            ui.label(RichText::new(e).size(12.5).color(theme::current().warning));
                        });
                }
                ui.add_space(12.0);
                // The card grid reads against the scroll viewport's edges:
                // cards shrink and fade as they approach them, and a gradient
                // mask over the very edge closes the loop (start_fx).
                let view = ui.available_rect_before_wrap();
                crate::start_fx::set_edge_viewport(view);
                let mask_h = (30.0 * crate::start_fx::metrics().scale).min(view.height() * 0.20);
                let out = egui::ScrollArea::vertical()
                    .id_salt("start_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let (top_anchor, _) = ui.allocate_exact_size(Vec2::new(1.0, 0.0), Sense::hover());
                        if self.start.jump.as_deref() == Some("home") {
                            self.start.jump = None;
                            ui.scroll_to_rect(top_anchor, Some(egui::Align::TOP));
                        }
                        self.start_home(ui, todo);
                    });
                // The edge mask: a gradient over the top and bottom of the
                // viewport, so cards dissolve into the canvas instead of
                // being cut off. Only where there is something to dissolve.
                let offset = out.state.offset.y;
                let remaining = (out.content_size.y - offset - view.height()).max(0.0);
                let edge = |ui: &egui::Ui, top: bool, alpha: f32| {
                    if alpha <= 0.01 {
                        return;
                    }
                    let r = if top {
                        Rect::from_min_max(view.min, Pos2::new(view.max.x, view.min.y + mask_h))
                    } else {
                        Rect::from_min_max(Pos2::new(view.min.x, view.max.y - mask_h), view.max)
                    };
                    let a = crate::motion::fade(theme::current().start_canvas, alpha);
                    let clear = Color32::TRANSPARENT;
                    let (from, to) = if top { (a, clear) } else { (clear, a) };
                    crate::motion::gradient(ui.painter(), r, from, to, false);
                };
                let ramp = |x: f32| {
                    let t = (x / 48.0).clamp(0.0, 1.0);
                    t * t * (3.0 - 2.0 * t)
                };
                edge(ui, true, 0.95 * ramp(offset));
                edge(ui, false, 0.95 * ramp(remaining));
                // The bloomed place card floats above everything else in the
                // canvas — the searchbar, the grid, the masks. The bottom bar
                // is a separate panel below and keeps working.
                let canvas = ui.max_rect();
                self.expanded_place_card(ui, canvas, todo);
            });
    }


    /// The liquid-glass place card. Tapping a place card blooms it from
    /// its own rect out into a large glass sheet — art on top, name on a
    /// lit plate, what it is underneath, and the two actions that matter:
    /// **Jugar** (launch Roblox to play) and **Editar** (open in RForge).
    /// While it is up, the whole canvas — searchbar included — sits behind
    /// a dimmed veil; the bottom bar stays fully usable.
    fn expanded_place_card(&mut self, ui: &mut egui::Ui, canvas: Rect, todo: &mut Vec<Do>) {
        let Some(mut e) = self.start.card_open.take() else { return };
        let pal = theme::current();
        let now = std::time::Instant::now();
        let open_t = now.saturating_duration_since(e.opened_at).as_secs_f32() / 0.40;
        let open_t = open_t.clamp(0.0, 1.0);
        let close_t = e.closing_at.map(|c| now.saturating_duration_since(c).as_secs_f32() / 0.22);
        let close_t = close_t.map(|t| t.clamp(0.0, 1.0));
        let spring = crate::motion::spring(open_t);
        // Spring-overshoot on the way in (t may exceed 1); a clean
        // accelerating collapse on the way out.
        let param = match close_t {
            Some(ct) => 1.0 - ct * ct,
            None => spring,
        };
        let scrim = match close_t {
            Some(ct) => (1.0 - ct) * 0.68,
            None => crate::motion::ease_out(open_t) * 0.68,
        };
        let closing = close_t.is_some();
        // The veil: the canvas — searchbar included — goes dark and quiet.
        // (The bottom bar is a separate panel and is untouched.)
        if scrim > 0.003 {
            ui.painter().rect_filled(canvas, 0.0, Color32::from_rgba_unmultiplied(5, 7, 12, (scrim * 255.0) as u8));
        }
        // Tapping the veil closes.
        let scrim_resp = ui.interact(canvas, egui::Id::new("place_expansion_scrim"), Sense::click());
        if !closing && scrim_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if !closing && (scrim_resp.clicked() || ui.ctx().input(|i| i.key_pressed(egui::Key::Escape))) {
            e.closing_at = Some(now);
        }
        // Where the sheet rests when open.
        let avail_w = (canvas.width() - 28.0).max(280.0);
        let avail_h = (canvas.height() - 20.0).max(220.0);
        let target = Rect::from_center_size(
            canvas.center(),
            Vec2::new(avail_w.min(600.0).max(360.0), avail_h.min(396.0).max(258.0)),
        );
        let rect = lerp_rect(e.origin, target, param.max(0.0));
        // The sheet is a click blocker: taps on it must not fall through
        // to the veil (which would close the card mid-tap). Buttons get
        // the final say below.
        let _block = ui.interact(rect, egui::Id::new("place_expansion_sheet"), Sense::click());
        let corner = (16.0 + 6.0 * param.clamp(0.0, 1.0)) as u8;
        // Interactions only once the sheet is nearly home.
        let interactive = !closing && open_t >= 0.6;

        let mut p = ui.painter().with_clip_rect(rect);
        // Deep shadow, so the sheet floats far off the canvas.
        let sh_a = (scrim / 0.68).clamp(0.0, 1.0);
        p.add(egui::epaint::Shadow {
            offset: [0, 18],
            blur: 46,
            spread: 0,
            color: crate::motion::fade(pal.overlay_scrim, 0.85 * sh_a),
        }.as_shape(rect, CornerRadius::same(corner)));
        // Body: dark glass — a lifted slate over the veil.
        let body = crate::motion::mix(pal.start_card, pal.card, 0.30);
        p.rect_filled(rect, CornerRadius::same(corner), body);
        // ---- Hero art, top 53% ----------------------------------------
        let hero_h = rect.height() * 0.53;
        let hero = Rect::from_min_size(rect.min, Vec2::new(rect.width(), hero_h));
        match e.icon {
            Some(t) => {
                p.add(egui::epaint::RectShape::filled(hero, CornerRadius { nw: corner, ne: corner, sw: 0, se: 0 }, Color32::WHITE).with_texture(t, cover_uv(hero)));
            }
            None => {
                p.rect_filled(hero, CornerRadius { nw: corner, ne: corner, sw: 0, se: 0 }, theme::current().panel_alt);
                let letter: String = e.name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
                p.text(hero.center(), egui::Align2::CENTER_CENTER, letter, crate::display::extrabold(88.0), Color32::from_white_alpha(64));
            }
        }
        // Fold the art into the body with a long gradient.
        crate::motion::gradient(&p, Rect::from_min_max(Pos2::new(hero.min.x, hero.max.y - 84.0), hero.max), Color32::from_black_alpha(0), body, false);
        // Name on the lit plate at the art's foot.
        let name_font = crate::display::extrabold(18.5);
        let name_elided = elide(&p, &e.name, &name_font, (hero.width() - 28.0).max(60.0));
        p.text(Pos2::new(hero.min.x + 16.0, hero.max.y - 30.0), egui::Align2::LEFT_CENTER, name_elided, name_font, Color32::WHITE);
        let creator_elided = elide(&p, &format!("by {}", e.creator), &crate::display::regular(11.5), (hero.width() - 28.0).max(60.0));
        p.text(Pos2::new(hero.min.x + 16.0, hero.max.y - 12.0), egui::Align2::LEFT_CENTER, creator_elided, crate::display::regular(11.5), Color32::from_white_alpha(205));
        // Team Create riding the top-left, like the grid's badge.
        if e.team_create {
            let b = Rect::from_min_size(hero.min + Vec2::new(12.0, 10.0), Vec2::new(96.0, 19.0));
            p.rect_filled(b, CornerRadius::same(9), Color32::from_black_alpha(150));
            rustudio_engine::ti::paint(&p, Rect::from_center_size(b.min + Vec2::new(11.0, 9.5), Vec2::splat(12.0)), "users", Color32::WHITE);
            p.text(b.min + Vec2::new(22.0, 9.5), egui::Align2::LEFT_CENTER, "Team Create", crate::display::semibold(10.0), Color32::WHITE);
        }
        // ---- Facts strip ------------------------------------------------
        let body_min_y = hero.max.y + 12.0;
        // One quiet line: when it was touched.
        let sub_font = crate::display::regular(12.0);
        let sub_elided = elide(&p, &e.sub, &sub_font, (rect.width() - 32.0).max(60.0));
        p.text(Pos2::new(rect.min.x + 16.0, body_min_y + 8.0), egui::Align2::LEFT_CENTER, sub_elided, sub_font, pal.text_muted);
        // ID chip: tap to copy the place id (or universe). Handler below.
        let chip_y = body_min_y + 30.0;
        let id_label = e.place_id.or(Some(e.universe_id));
        let chip_text = match e.place_id {
            Some(pid) => format!("place {pid}"),
            None => format!("universe {}", e.universe_id),
        };
        let chip_font = egui::FontId::monospace(10.5);
        let chip_w = ui.painter().layout_no_wrap(chip_text.clone(), chip_font.clone(), pal.text_dim).size().x + 28.0;
        let chip_r = Rect::from_min_size(Pos2::new(rect.min.x + 16.0, chip_y), Vec2::new(chip_w.min(rect.width() - 32.0), 20.0));
        p.rect_filled(chip_r, CornerRadius::same(10), pal.pill_bg);
        p.rect_stroke(chip_r, CornerRadius::same(10), Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
        rustudio_engine::ti::paint(&p, Rect::from_center_size(Pos2::new(chip_r.min.x + 10.0, chip_r.center().y), Vec2::splat(12.0)), "copy", pal.text_dim);
        p.text(Pos2::new(chip_r.min.x + 19.0, chip_r.center().y), egui::Align2::LEFT_CENTER, chip_text, chip_font, pal.text_dim);
        let chip_resp = ui.interact(chip_r, egui::Id::new("place_expansion_copy"), Sense::click());
        if interactive && chip_resp.clicked() {
            if let Some(id) = id_label {
                todo.push(Do::Copy(id.to_string()));
            }
        }
        if chip_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        // ---- Actions ----------------------------------------------------
        let act_h = 38.0;
        let act_y = rect.max.y - act_h - 15.0;
        let jug_w = 132.0;
        let edit_w = 132.0;
        let gap = 10.0;
        let row_w = jug_w + edit_w + gap;
        let mut ax = rect.center().x - row_w * 0.5;
        // Jugar.
        let jug_r = Rect::from_min_size(Pos2::new(ax, act_y), Vec2::new(jug_w, act_h));
        let jug_id = egui::Id::new("place_expansion_play");
        let jug_resp = ui.interact(jug_r, jug_id, Sense::click());
        let jug_hov = crate::motion::hover(ui.ctx(), jug_id.with("hov"), jug_resp.hovered());
        let jug_press = crate::motion::press(ui.ctx(), jug_id.with("press"), jug_resp.is_pointer_button_down_on());
        let jug_r2 = crate::motion::scale(jug_r, crate::motion::press_scale(jug_press));
        if e.place_id.is_some() {
            ui.painter().rect_filled(jug_r2, CornerRadius::same(12), crate::motion::mix(pal.accent_hero, Color32::WHITE, 0.10 * jug_hov));
            rustudio_engine::ti::paint(ui.painter(), Rect::from_center_size(Pos2::new(jug_r2.min.x + 21.0, jug_r2.center().y), Vec2::splat(16.0)), "player-play", pal.text_on_accent);
            ui.painter().text(jug_r2.center() + Vec2::new(6.0, 0.0), egui::Align2::CENTER_CENTER, "Jugar", crate::display::semibold(13.5), pal.text_on_accent);
            if interactive && jug_resp.clicked() {
                if let Some(pid) = e.place_id {
                    crate::browser::open_url(ui.ctx(), &format!("https://www.roblox.com/games/{pid}"));
                }
                e.closing_at = Some(now);
            }
        } else {
            ui.painter().rect_filled(jug_r2, CornerRadius::same(12), pal.pill_bg);
            ui.painter().text(jug_r2.center(), egui::Align2::CENTER_CENTER, "Jugar", crate::display::semibold(13.5), pal.text_dim);
        }
        if jug_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        ax += jug_w + gap;
        // Editar.
        let ed_r = Rect::from_min_size(Pos2::new(ax, act_y), Vec2::new(edit_w, act_h));
        let ed_id = egui::Id::new("place_expansion_edit");
        let ed_resp = ui.interact(ed_r, ed_id, Sense::click());
        let ed_hov = crate::motion::hover(ui.ctx(), ed_id.with("hov"), ed_resp.hovered());
        let ed_press = crate::motion::press(ui.ctx(), ed_id.with("press"), ed_resp.is_pointer_button_down_on());
        let ed_r2 = crate::motion::scale(ed_r, crate::motion::press_scale(ed_press));
        let ed_ok = e.place_id.is_some();
        ui.painter().rect_filled(ed_r2, CornerRadius::same(12), crate::motion::mix(pal.pill_bg, pal.pill_hover, ed_hov));
        ui.painter().rect_stroke(ed_r2, CornerRadius::same(12), Stroke::new(1.0, crate::motion::mix(pal.border, pal.border_strong, ed_hov)), egui::StrokeKind::Inside);
        let ed_fg = if ed_ok { pal.text } else { pal.text_dim };
        rustudio_engine::ti::paint(ui.painter(), Rect::from_center_size(Pos2::new(ed_r2.min.x + 19.0, ed_r2.center().y), Vec2::splat(15.0)), "edit", ed_fg);
        ui.painter().text(ed_r2.center() + Vec2::new(6.0, 0.0), egui::Align2::CENTER_CENTER, "Editar", crate::display::semibold(13.5), ed_fg);
        if interactive && ed_ok && ed_resp.clicked() {
            if let Some(pid) = e.place_id {
                todo.push(Do::Cloud(pid, false));
            }
            e.closing_at = Some(now);
        }
        if ed_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        // The chevron-up collapse affordance, riding the card's foot.
        let chev_r = Rect::from_center_size(Pos2::new(rect.center().x, rect.max.y - 6.5), Vec2::new(54.0, 11.0));
        let chev_id = egui::Id::new("place_expansion_close");
        let chev_resp = ui.interact(chev_r, chev_id, Sense::click());
        rustudio_engine::ti::paint(ui.painter(), Rect::from_center_size(chev_r.center(), Vec2::splat(12.0)), "chevron-up", if chev_resp.hovered() { pal.text } else { pal.text_muted });
        if interactive && chev_resp.clicked() {
            e.closing_at = Some(now);
        }
        if chev_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        // Sheet rim light.
        ui.painter().rect_stroke(rect, CornerRadius::same(corner), Stroke::new(1.0, crate::motion::mix(pal.border, pal.accent, 0.28)), egui::StrokeKind::Inside);

        // Done? The close collapse lands on the grid card.
        let finished = matches!(close_t, Some(ct) if ct >= 1.0);
        if !finished {
            if close_t.is_some() || open_t < 1.0 {
                ui.ctx().request_repaint();
            }
            self.start.card_open = Some(e);
        }
    }

    /// A foldable section header (click to fold). Returns whether it's open.
    fn fold_header(&mut self, ui: &mut egui::Ui, key: &str, title: &str, count: Option<String>, todo: &mut Vec<Do>) -> bool {
        let open = !self.start.collapsed.contains(key);
        let w = ui.available_width();
        let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::click());
        if self.start.jump.as_deref() == Some(key) {
            self.start.jump = None;
            ui.scroll_to_rect(r, Some(egui::Align::TOP));
        }
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(r, CornerRadius::same(8), theme::current().pill_bg);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let caret = if open { "caret-down-filled" } else { "caret-right-filled" };
        rustudio_engine::ti::paint(
            p,
            Rect::from_center_size(Pos2::new(r.min.x + 12.0, r.center().y), Vec2::splat(12.0)),
            caret,
            theme::current().text_muted,
        );
        let mut x = r.min.x + 26.0;
        if let Some(id) = group_id(key) {
            let side = 22.0;
            crate::group_icons::paint(ui, Rect::from_min_size(Pos2::new(x, r.center().y - side / 2.0), Vec2::splat(side)), id);
            x += side + 8.0;
        }
        let p = ui.painter();
        let font = crate::display::semibold(15.5);
        let tr = p.text(Pos2::new(x, r.center().y), egui::Align2::LEFT_CENTER, rustudio_core::i18n::t(title), font, theme::current().text);
        let mut line_start = tr.max.x + 14.0;
        if let Some(n) = count {
            // The count lives in a quiet chip, not bare text: it reads as a
            // value, and the rule after it gets a clean start.
            let chip_font = egui::FontId::monospace(10.5);
            let cw = p.layout_no_wrap(n.clone(), chip_font.clone(), theme::current().text_dim).size().x + 16.0;
            let chip = Rect::from_center_size(Pos2::new(tr.max.x + 8.0 + cw * 0.5, r.center().y), Vec2::new(cw, 18.0));
            p.rect_filled(chip, CornerRadius::same(9), theme::current().pill_bg);
            p.rect_stroke(chip, CornerRadius::same(9), Stroke::new(1.0, theme::current().border), egui::StrokeKind::Inside);
            p.text(chip.center(), egui::Align2::CENTER_CENTER, n, chip_font, theme::current().text_muted);
            line_start = chip.max.x + 12.0;
        }
        if line_start < r.max.x - 8.0 {
            p.line_segment(
                [Pos2::new(line_start, r.center().y), Pos2::new(r.max.x - 4.0, r.center().y)],
                Stroke::new(1.0, theme::current().divider),
            );
        }
        if resp.clicked() {
            todo.push(Do::Toggle(key.to_string()));
        }
        ui.add_space(8.0);
        open
    }

    /// How many of a listing's experiences pass the search (None while loading / failed).
    fn listing_count(&self, src: ExperienceSource) -> Option<usize> {
        match self.start.lists.get(&src).and_then(|p| p.list.as_ref()) {
            Some(Ok(v)) if !v.is_empty() => Some(v.iter().filter(|e| self.matches(&e.name)).count()),
            _ => None,
        }
    }

    fn matches(&self, text: &str) -> bool {
        let q = self.start.search.trim().to_lowercase();
        q.is_empty() || text.to_lowercase().contains(&q)
    }

    fn start_home(&mut self, ui: &mut egui::Ui, todo: &mut Vec<Do>) {
        let searching = !self.start.search.trim().is_empty();
        self.start_templates_section(ui, searching, todo);

        // Recently opened from Roblox (the download cache's list).
        let recent: Vec<_> = self
            .cloud
            .cache
            .recent()
            .into_iter()
            .filter(|r| {
                self.matches(self.start.recent_display_name(&r.origin))
                    || self.matches(&r.origin.name)
                    || self.matches(&r.origin.experience)
            })
            .collect();
        if !(searching && recent.is_empty()) && self.fold_header(ui, "recent", "Recent", Some(recent.len().to_string()), todo) {
            if recent.is_empty() {
                ui.label(
                    RichText::new(rustudio_core::i18n::t("Places you open from Roblox show up here.")).color(theme::current().text_muted),
                );
            } else {
                let missing: Vec<u64> = recent
                    .iter()
                    .map(|r| r.origin.universe_id)
                    .filter(|u| !self.start.icons_asked.contains(u))
                    .collect();
                if !missing.is_empty() && self.game.account.signed_in() {
                    self.start_icons(missing);
                }
                let now = unix_now();
                let shown = self.capped(ui, "recent", recent.len());
                grid(ui, shown, |ui, i, card_w| {
                    let o = &recent[i].origin;
                    let display_name = self.start.recent_display_name(o);
                    let exp_title = self
                        .start
                        .fresh_experience_name(o.universe_id)
                        .unwrap_or(o.experience.as_str());
                    let sub = format!("Opened {}", ago(now, recent[i].opened_at));
                    let icon = self.start.icons.get(&o.universe_id).map(|t| (t.id(), t.size_vec2()));
                    let fade = icon_fade(&self.start.icon_fades, o.universe_id);
                    let shimmer_time = ui.ctx().input(|i| i.time);
                    if icon.is_none() || fade < 1.0 {
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
                    }
                    let r = card(ui, card_w, &display_name, &sub, |p, rect| icon_thumb(p, rect, icon, &display_name, fade, shimmer_time));
                    let r = r.on_hover_text(format!(
                        "{} by {}\nplace {} · universe {}",
                        exp_title,
                        o.creator_label(),
                        o.place_id,
                        o.universe_id
                    ));
                    if r.clicked() {
                        let ic = self.start.icons.get(&o.universe_id).map(|t| t.id());
                        self.start.card_open = Some(CardExpansion {
                            place_id: Some(o.place_id),
                            universe_id: o.universe_id,
                            name: display_name.to_string(),
                            creator: o.creator_label(),
                            sub: sub.clone(),
                            team_create: false,
                            icon: ic,
                            origin: r.rect,
                            opened_at: std::time::Instant::now(),
                            closing_at: None,
                        });
                    }
                    r.context_menu(|ui| {
                        if ui.button(rustudio_core::i18n::t("Open")).clicked() {
                            todo.push(Do::Cloud(o.place_id, false));
                            ui.close();
                        }
                        if ui.button("Open a local copy").clicked() {
                            todo.push(Do::Cloud(o.place_id, true));
                            ui.close();
                        }
                        if ui.button("Copy place ID").clicked() {
                            todo.push(Do::Copy(o.place_id.to_string()));
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("Remove from Recent").clicked() {
                            todo.push(Do::Forget(o.place_id));
                            ui.close();
                        }
                    });
                });
                self.show_all_button(ui, "recent", recent.len(), shown, todo);
            }
            ui.add_space(8.0);
        }

        let files = self.ui.recent.iter().filter(|p| self.matches(&p.display().to_string())).count();
        if !(searching && files == 0) && self.fold_header(ui, "files", "Recent Files", Some(files.to_string()), todo) {
            self.start_files(ui, usize::MAX, todo);
            ui.add_space(8.0);
        }

        // My Experiences, Shared with Me, then each group.
        let mut lists: Vec<(String, String, ExperienceSource, String)> = vec![
            ("mine".into(), "My Experiences".into(), ExperienceSource::Mine, "This account owns no experiences.".into()),
            ("shared".into(), "Shared with Me".into(), ExperienceSource::Shared, "No experiences are shared with this account.".into()),
        ];
        let groups = match self.start.groups.clone() {
            Some(Ok(g)) => g,
            _ => Vec::new(),
        };
        for g in &groups {
            let src = ExperienceSource::Group(g.id);
            let l = self.start.lists.get(&src).and_then(|p| p.list.as_ref());
            // Groups with nothing this account can open (or whose first
            // page hasn't come yet), or whose list failed, stay out of the
            // way (see the nav note on can_edit).
            if matches!(l, Some(Ok(v)) if v.is_empty()) {
                continue;
            }
            if matches!(l, Some(Err(_))) {
                continue;
            }
            lists.push((format!("group:{}", g.id), g.name.clone(), src, "This group has no experiences.".into()));
        }
        for (key, title, src, empty) in lists {
            let more = self.start.lists.get(&src).is_some_and(|p| p.more);
            let count = self.listing_count(src);
            // A search only sees the pages loaded so far, so a list with
            // more stays, with its Show more.
            if searching && count.unwrap_or(0) == 0 && !more {
                continue;
            }
            let count = count.map(|n| if more { format!("{n}+") } else { n.to_string() });
            if self.fold_header(ui, &key, &title, count, todo) {
                self.experience_grid(ui, &key, src, &empty, todo);
                ui.add_space(8.0);
            }
        }
        if let Some(Err(e)) = &self.start.groups {
            if self.game.account.signed_in() {
                ui.label(RichText::new(format!("Groups: {e}")).small().color(theme::current().warning));
            }
        }

        ui.add_space(24.0);
    }

    /// "Open a Template", as Studio's Home page has it: Roblox's templates
    /// in its order with their icons and names, the first HOME_MAX with
    /// "See All" for the rest, and the Templates page's tabs (All, Blank,
    /// Gameplay, Themed). Plus rustudio's Edit mode: hide templates, drag
    /// them into another order, and add the person's own from place files
    /// ("My Templates"; template_prefs.rs).
    fn start_templates_section(&mut self, ui: &mut egui::Ui, searching: bool, todo: &mut Vec<Do>) {
        let tab = self.start.template_tab;
        let mine = self.start.tpl_mine;
        let entries = self.start.tpl.entries(&self.start.templates);
        let hidden_n = entries.iter().filter(|e| self.start.tpl.is_hidden(e)).count();
        let has_custom = !self.start.tpl.custom.is_empty();
        let list: Vec<Entry> = entries
            .into_iter()
            .filter(|e| {
                let in_tab = match e {
                    Entry::Roblox(t) => !mine && tab.is_none_or(|k| t.kind == k),
                    Entry::Custom(_) => tab.is_none(),
                };
                in_tab && !self.start.tpl.is_hidden(e) && self.matches(e.name())
            })
            .collect();
        if searching && list.is_empty() {
            return;
        }
        self.start_template_drops(ui);

        // The create block: the display heading, with Reset on the right once
        // something was hidden or moved.
        ui.horizontal(|ui| {
            ui.label(RichText::new(rustudio_core::i18n::t("Start from a template")).font(crate::display::extrabold(19.5)).color(theme::current().text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if (hidden_n > 0 || !self.start.tpl.order.is_empty())
                    && ui
                        .add(egui::Button::new(RichText::new("Reset").color(theme::current().text_muted)).frame(false))
                        .on_hover_text(format!("Bring back {} hidden template(s) and Roblox's order (your own templates stay)", hidden_n))
                        .clicked()
                {
                    todo.push(Do::TemplateRestore);
                }
            });
        });
        ui.add_space(3.0);
        if ui.ctx().input(|i| !i.raw.hovered_files.is_empty()) {
            egui::Frame::new()
                .fill(theme::current().accent_soft)
                .stroke(Stroke::new(1.0, theme::current().accent))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(rustudio_core::i18n::t("Drop a .rbxl or .rbxlx file to add it as a template")).color(theme::current().text));
                });
        } else {
            ui.label(
                RichText::new(rustudio_core::i18n::t("See what's possible on Roblox in popular genres with our ready-made experiences, or start from scratch."))
                    .size(12.5)
                    .color(theme::current().text_muted),
            );
        }
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for (k, label) in [(None, "All"), (Some(Kind::Generic), Kind::Generic.label()), (Some(Kind::Gameplay), Kind::Gameplay.label()), (Some(Kind::Theme), Kind::Theme.label())] {
                if filter_pill(ui, label, !mine && tab == k).clicked() {
                    todo.push(Do::TemplateTab(k));
                }
            }
            if has_custom && filter_pill(ui, "My Templates", mine).clicked() {
                todo.push(Do::TemplateMine);
            }
            if let Some(name) = &self.start.opening {
                ui.add_space(10.0);
                ui.spinner();
                ui.label(RichText::new(format!("Opening {name}…")).color(theme::current().text_muted));
            }
        });
        if let Some((note, err)) = &self.start.tpl_note {
            ui.add_space(4.0);
            ui.label(RichText::new(note).color(if *err { theme::current().warning } else { theme::current().text_muted }));
        }
        ui.add_space(8.0);
        let all = self.start.expanded.contains("templates") || searching || tab.is_some() || mine;
        let shown = if all { list.len() } else { list.len().min(templates::HOME_MAX) };
        // The Add card ends the list (not in Blank / Gameplay / Themed, nor
        // while searching).
        let add = !searching && tab.is_none();
        if list.is_empty() && !add {
            ui.label(RichText::new(rustudio_core::i18n::t("No Templates to display.")).color(theme::current().text_muted));
            ui.add_space(14.0);
            return;
        }
        grid(ui, shown + usize::from(add), |ui, i, card_w| {
            if i == shown {
                if add_card(ui, card_w).on_hover_text("Add a place file (.rbxl / .rbxlx) as a template, or drop one on the page").clicked() {
                    todo.push(Do::TemplateAdd);
                }
                return;
            }
            self.template_card(ui, card_w, &list[i], todo);
        });
        if !searching && tab.is_none() && !mine && list.len() > templates::HOME_MAX {
            let label = if all { "Show less".to_string() } else { "See All".to_string() };
            if pill_button(ui, &label, true) {
                todo.push(Do::ShowAll("templates".into()));
            }
        }
        ui.add_space(14.0);
    }

    /// Place files dropped on the Start Page become templates.
    fn start_template_drops(&mut self, ui: &egui::Ui) {
        let dropped: Vec<PathBuf> = ui.ctx().input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        for p in dropped {
            self.start_template_file(&crate::file_dialog::Purpose::TemplateAdd, p);
        }
    }

    /// A custom template's thumbnail, loaded once.
    fn template_thumb(&mut self, ctx: &egui::Context, path: &PathBuf) -> Option<(egui::TextureId, Vec2)> {
        self.start
            .tpl_thumbs
            .entry(path.clone())
            .or_insert_with(|| {
                let img = image::open(path).ok()?.to_rgba8();
                let size = [img.width() as usize, img.height() as usize];
                let ci = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
                Some(ctx.load_texture(format!("tpl_thumb_{}", path.display()), ci, egui::TextureOptions::LINEAR))
            })
            .as_ref()
            .map(|t| (t.id(), t.size_vec2()))
    }

    /// One template card: click opens it, drag reorders; on hover the eye
    /// hides it (custom ones also get a ⋯ menu). The title is a text box
    /// while renaming.
    fn template_card(&mut self, ui: &mut egui::Ui, card_w: f32, e: &Entry, todo: &mut Vec<Do>) {
        let key = e.key();
        let allow_dnd = !cfg!(target_os = "android") || rustudio_engine::touch_input::kbm_active();
        let sense = if allow_dnd { Sense::click_and_drag() } else { Sense::click() };
        let (r, resp) = ui.allocate_exact_size(Vec2::new(card_w, CARD_H * crate::start_fx::metrics().scale), sense);
        let icon_id = match e {
            Entry::Roblox(t) => Some(t.universe_id),
            Entry::Custom(_) => None,
        };
        let thumb = match e {
            Entry::Roblox(t) => self.start.icons.get(&t.universe_id).map(|x| (x.id(), x.size_vec2())),
            Entry::Custom(c) => c.thumb.clone().or(c.preview.clone()).and_then(|p| self.template_thumb(ui.ctx(), &p)),
        };
        // The baseplate's art fades in from the skeleton the moment it
        // lands; until then the card shimmers instead of showing letters.
        let fade = icon_id.map_or(1.0, |id| icon_fade(&self.start.icon_fades, id));
        let shimmer_time = ui.ctx().input(|i| i.time);
        if thumb.is_none() || fade < 1.0 {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
        }
        let sub = match e {
            Entry::Roblox(t) => rustudio_core::i18n::t(t.kind.label()).to_uppercase(),
            Entry::Custom(_) => rustudio_core::i18n::t("My Template").to_uppercase(),
        };
        let renaming = self.start.tpl_rename.as_ref().is_some_and(|(k, _)| *k == key);
        let dragging = allow_dnd && resp.dragged();
        // Over the card or its overlay buttons, nothing being carried.
        let carrying = egui::DragAndDrop::has_any_payload(ui.ctx());
        let hov = ui.rect_contains_pointer(r) && !dragging && !carrying;
        let title = if renaming { "" } else { e.name() };
        paint_card(ui, r, hov, title, "", Some(&sub), |p, tr| match e {
            Entry::Roblox(t) => icon_thumb(p, tr, thumb, &t.name, fade, shimmer_time),
            Entry::Custom(c) => custom_thumb(p, tr, thumb, c.thumb.is_none() && c.preview.is_some(), &c.name),
        });
        let p = ui.painter().with_clip_rect(r.expand(GAP));
        let tr = r;
        if dragging {
            // The card's slot while it's carried, and the card at the pointer.
            p.rect_filled(r, CornerRadius::same(10), theme::current().start_canvas);
            dashed_rect(&p, r.shrink(1.0), theme::current().accent);
            if let Some(at) = ui.ctx().pointer_interact_pos() {
                let gp = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("tpl_ghost")));
                let g = Rect::from_min_size(at + Vec2::new(10.0, 10.0), Vec2::new(150.0, 34.0));
                gp.rect_filled(g, CornerRadius::same(6), theme::current().tab_active);
                gp.rect_stroke(g, CornerRadius::same(6), Stroke::new(1.5, theme::current().accent), egui::StrokeKind::Inside);
                let font = egui::FontId::proportional(13.0);
                let name = elide(&gp, e.name(), &font, 130.0);
                gp.text(g.left_center() + Vec2::new(10.0, 0.0), egui::Align2::LEFT_CENTER, name, font, theme::current().text);
            }
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        if allow_dnd {
            resp.dnd_set_drag_payload(TplDrag(key.clone()));
            if let Some(d) = resp.dnd_hover_payload::<TplDrag>().filter(|d| d.0 != key) {
                let after = ui.ctx().pointer_interact_pos().is_some_and(|q| q.x > r.center().x);
                let x = if after { r.max.x + GAP / 2.0 } else { r.min.x - GAP / 2.0 };
                ui.painter().with_clip_rect(r.expand(GAP)).line_segment(
                    [Pos2::new(x, r.min.y + 4.0), Pos2::new(x, r.max.y - 4.0)],
                    Stroke::new(3.0, theme::current().accent),
                );
                if let Some(d2) = resp.dnd_release_payload::<TplDrag>() {
                    todo.push(Do::TemplateMove(d2.0.clone(), key.clone(), after));
                }
                drop(d);
            }
        }
        // The overlay buttons (top right of the thumbnail).
        let mut bx = tr.max.x - 30.0;
        let mut menu_btn: Option<egui::Response> = None;
        if hov {
            let eye = Rect::from_min_size(Pos2::new(bx, tr.min.y + 6.0), Vec2::splat(24.0));
            let er = ui.interact(eye, ui.id().with(("tpl_eye", &key)), Sense::click());
            let pal = theme::current();
            round_button_bg(ui.painter(), eye, er.hovered());
            paint_eye(ui.painter(), eye.center(), !er.hovered(), if er.hovered() { pal.text_on_accent } else { pal.text });
            if er.on_hover_text("Hide this template (Reset brings it back)").clicked() {
                todo.push(Do::TemplateHide(key.clone(), true));
            }
            bx -= 28.0;
        }
        let more_id = ui.id().with(("tpl_more", &key));
        let menu_open = egui::Popup::is_id_open(ui.ctx(), more_id.with("popup"));
        if matches!(e, Entry::Custom(_)) && (hov || menu_open) {
            let dots = Rect::from_min_size(Pos2::new(bx, tr.min.y + 6.0), Vec2::splat(24.0));
            let mr = ui.interact(dots, more_id, Sense::click());
            let pal = theme::current();
            round_button_bg(ui.painter(), dots, mr.hovered());
            let dot_col = if mr.hovered() { pal.text_on_accent } else { pal.text };
            for dx in [-5.0, 0.0, 5.0] {
                ui.painter().circle_filled(dots.center() + Vec2::new(dx, 0.0), 1.7, dot_col);
            }
            menu_btn = Some(mr);
        }
        // Renaming: the title is a text box.
        if renaming {
            let tbox = Rect::from_min_size(Pos2::new(r.min.x + 10.0, r.max.y - 36.0), Vec2::new(card_w - 20.0, 23.0));
            let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
            let (k, text) = self.start.tpl_rename.as_mut().unwrap();
            let k = k.clone();
            let te = ui.put(tbox, egui::TextEdit::singleline(text).font(egui::FontId::proportional(13.5)).margin(egui::Margin::symmetric(4, 2)));
            if !te.has_focus() && !te.lost_focus() && ui.memory(|m| m.focused().is_none()) {
                te.request_focus();
            }
            if te.lost_focus() {
                let name = if escape { e.name().to_string() } else { text.clone() };
                todo.push(Do::TemplateRename(k, name));
            }
        }
        if resp.clicked() {
            match e {
                Entry::Roblox(t) => todo.push(Do::Template(t.clone())),
                Entry::Custom(c) => todo.push(Do::TemplateCustom(c.clone())),
            }
        }
        let tip = match e {
            Entry::Roblox(t) => format!("{} template\nplace {} · universe {}", t.name, t.place_id, t.universe_id),
            Entry::Custom(c) => format!("{}\nfrom {}", c.name, c.source.display()),
        };
        let resp = if dragging || carrying { resp } else { resp.on_hover_text(tip) };
        let menu = |ui: &mut egui::Ui, todo: &mut Vec<Do>, start: &mut StartPage| {
            if ui.button(rustudio_core::i18n::t("Open")).clicked() {
                match e {
                    Entry::Roblox(t) => todo.push(Do::Template(t.clone())),
                    Entry::Custom(c) => todo.push(Do::TemplateCustom(c.clone())),
                }
                ui.close();
            }
            if let Entry::Custom(c) = e {
                if ui.button("Rename").clicked() {
                    start.tpl_rename = Some((key.clone(), c.name.clone()));
                    ui.close();
                }
                if ui.button("Set thumbnail…").clicked() {
                    todo.push(Do::TemplateThumb(key.clone()));
                    ui.close();
                }
                if ui.button("Replace place file…").clicked() {
                    todo.push(Do::TemplateReplace(key.clone()));
                    ui.close();
                }
                if ui.button("Copy original path").on_hover_text(c.source.display().to_string()).clicked() {
                    todo.push(Do::Copy(c.source.display().to_string()));
                    ui.close();
                }
                ui.separator();
                if ui.button(rustudio_core::i18n::t("Share file…")).clicked() {
                    todo.push(Do::ShareFile(c.file.clone()));
                    ui.close();
                }
                if ui.button(rustudio_core::i18n::t("Send to PC (QR)")).clicked() {
                    todo.push(Do::SendFileToPc(c.file.clone()));
                    ui.close();
                }
            }
            if let Entry::Roblox(t) = e {
                if ui.button("Copy place ID").clicked() {
                    todo.push(Do::Copy(t.place_id.to_string()));
                    ui.close();
                }
            }
            ui.separator();
            if ui.button("Hide").clicked() {
                todo.push(Do::TemplateHide(key.clone(), true));
                ui.close();
            }
            if matches!(e, Entry::Custom(_)) {
                let armed = start.tpl_remove.as_deref() == Some(key.as_str());
                let label = RichText::new(if armed { "Click again to remove" } else { "Remove…" }).color(theme::current().danger);
                if ui.button(label).clicked() {
                    todo.push(Do::TemplateRemove(key.clone()));
                    if armed {
                        ui.close();
                    }
                }
            }
        };
        if let Some(mr) = &menu_btn {
            egui::Popup::menu(mr).show(|ui| menu(ui, todo, &mut self.start));
        }
        resp.context_menu(|ui| menu(ui, todo, &mut self.start));
    }

    fn start_files(&mut self, ui: &mut egui::Ui, max: usize, todo: &mut Vec<Do>) {
        let files: Vec<PathBuf> = self
            .ui
            .recent
            .iter()
            .filter(|p| self.matches(&p.display().to_string()))
            // Home lists what still exists; Recent Files shows everything.
            .filter(|p| max == usize::MAX || p.exists())
            .take(max)
            .cloned()
            .collect();
        if files.is_empty() {
            ui.label(RichText::new(rustudio_core::i18n::t("Files and folders you open show up here.")).color(theme::current().text_muted));
            return;
        }
        let w = ui.available_width().min(900.0);
        for p in files {
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.display().to_string());
            let exists = p.exists();
            let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 46.0), Sense::click());
            let fill = if resp.hovered() { theme::current().start_card_hover } else { theme::current().start_card };
            let stroke_col = if resp.hovered() { theme::current().accent } else { theme::current().border };
            ui.painter().rect_filled(r, CornerRadius::same(8), fill);
            ui.painter().rect_stroke(r, CornerRadius::same(8), Stroke::new(1.0, stroke_col), egui::StrokeKind::Inside);
            if resp.hovered() && exists {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let kind = if p.is_dir() {
                "Folder"
            } else {
                p.extension().and_then(|e| e.to_str()).unwrap_or("")
            };
            let badge = Rect::from_min_size(r.min + Vec2::new(10.0, 7.0), Vec2::new(32.0, 32.0));
            ui.painter().rect_filled(badge, CornerRadius::same(9), theme::current().pill_bg);
            let glyph = if p.is_dir() { "folder" } else { "file-code" };
            rustudio_engine::ti::paint(ui.painter(), badge.shrink(8.0), glyph, theme::current().text_muted);
            let max_text_w = (r.max.x - (badge.max.x + 12.0) - 12.0).max(40.0);
            let name_font = crate::display::semibold(13.5);
            let name_elided = elide(ui.painter(), &name, &name_font, max_text_w);
            ui.painter().text(
                Pos2::new(badge.max.x + 12.0, r.min.y + 15.0),
                egui::Align2::LEFT_CENTER,
                name_elided,
                name_font,
                if exists { theme::current().text } else { theme::current().text_muted },
            );
            let sub = if exists {
                format!("{}  ·  {}", kind, p.parent().map(|d| d.display().to_string()).unwrap_or_default())
            } else {
                format!("missing  ·  {}", p.display())
            };
            let sub_font = crate::display::regular(11.5);
            let sub_elided = elide(ui.painter(), &sub, &sub_font, max_text_w);
            ui.painter().text(
                Pos2::new(badge.max.x + 12.0, r.min.y + 32.0),
                egui::Align2::LEFT_CENTER,
                sub_elided,
                sub_font,
                theme::current().text_muted,
            );
            ui.add_space(4.0);
            if resp.clicked() && exists {
                if p.is_dir() {
                    self.open_folder(p.clone(), true);
                } else {
                    todo.push(Do::OpenFile(Some(p.clone())));
                }
            }
            resp.context_menu(|ui| {
                if ui.add_enabled(exists, egui::Button::new(rustudio_core::i18n::t("Open"))).clicked() {
                    todo.push(Do::OpenFile(Some(p.clone())));
                    ui.close();
                }
                if ui.button("Copy path").clicked() {
                    todo.push(Do::Copy(p.display().to_string()));
                    ui.close();
                }
                ui.separator();
                if ui.button("Remove from Recent").clicked() {
                    todo.push(Do::ForgetFile(p.clone()));
                    ui.close();
                }
            });
        }
    }

    fn start_signed_out_or_loading(&self, ui: &mut egui::Ui, todo: &mut Vec<Do>) {
        if self.game.account.signed_in() {
            ui.label(RichText::new(rustudio_core::i18n::t("Loading…")).color(theme::current().text_muted));
        } else {
            ui.label(RichText::new(signed_out()).color(theme::current().text_muted));
            if ui.button("Sign in…").clicked() {
                todo.push(Do::Account);
            }
        }
    }

    /// How many cards a section shows: two rows, unless opened with
    /// "Show all" or a search is narrowing it.
    fn capped(&self, ui: &egui::Ui, key: &str, n: usize) -> usize {
        if self.start.expanded.contains(key) || !self.start.search.trim().is_empty() {
            return n;
        }
        n.min(per_row(ui) * 2)
    }

    /// "Show all (N)" under a capped section, "Show less" once opened.
    fn show_all_button(&self, ui: &mut egui::Ui, key: &str, n: usize, shown: usize, todo: &mut Vec<Do>) {
        let open = self.start.expanded.contains(key);
        if shown >= n && !open {
            return;
        }
        if open && n <= per_row(ui) * 2 {
            return;
        }
        let label = if open { "Show less".to_string() } else { format!("Show {} more", n - shown) };
        if pill_button(ui, &label, true) {
            todo.push(Do::ShowAll(key.to_string()));
        }
        ui.add_space(10.0);
    }

    /// Under an experience section: "Show N more" opens it past its first
    /// two rows; once everything loaded is shown, "Show more" asks Roblox for
    /// the next page (a click, not scrolling, so passing a long section on
    /// the way to the next one doesn't keep loading it).
    fn experience_buttons(&self, ui: &mut egui::Ui, key: &str, src: ExperienceSource, n: usize, shown: usize, todo: &mut Vec<Do>) {
        let (more, loading) = self.start.lists.get(&src).map_or((false, false), |p| (p.more, p.loading));
        let open = self.start.expanded.contains(key);
        let less = open && (n > per_row(ui) * 2 || more);
        if shown >= n && !more && !less {
            return;
        }
        ui.horizontal(|ui| {
            if shown < n {
                if pill_button(ui, &format!("Show {} more", n - shown), true) {
                    todo.push(Do::ShowAll(key.to_string()));
                }
            } else if more {
                let label = if loading { "Loading…" } else { "Show more" };
                if pill_button(ui, label, !loading) {
                    todo.push(Do::More(src));
                }
            }
            if less && pill_button(ui, "Show less", true) {
                todo.push(Do::ShowAll(key.to_string()));
            }
        });
        ui.add_space(10.0);
    }

    fn experience_grid(&mut self, ui: &mut egui::Ui, key: &str, src: ExperienceSource, empty: &str, todo: &mut Vec<Do>) {
        let list: Listing = self.start.lists.get(&src).and_then(|p| p.list.clone());
        let exps = match &list {
            None => {
                self.start_signed_out_or_loading(ui, todo);
                return;
            }
            Some(Err(e)) => {
                ui.label(RichText::new(e).color(theme::current().warning));
                if !self.game.account.signed_in() && ui.button("Sign in…").clicked() {
                    todo.push(Do::Account);
                }
                return;
            }
            Some(Ok(v)) => v,
        };
        if exps.is_empty() {
            let msg = if self.start.busy() { "Loading…" } else { empty };
            ui.label(RichText::new(msg).color(theme::current().text_muted));
            return;
        }
        let exps: Vec<&Experience> = exps.iter().filter(|e| self.matches(&e.name)).collect();
        let missing: Vec<u64> = exps.iter().map(|e| e.id).filter(|u| !self.start.icons_asked.contains(u)).collect();
        let shown = self.capped(ui, key, exps.len());
        let missing: Vec<u64> = missing.into_iter().filter(|u| exps[..shown].iter().any(|e| e.id == *u)).collect();
        if !missing.is_empty() {
            self.start_icons(missing);
        }
        grid(ui, shown, |ui, i, card_w| {
            let e = exps[i];
            let sub = if e.updated.is_empty() {
                creator(e)
            } else {
                format!("Updated {}", e.updated.get(..10).unwrap_or(&e.updated))
            };
            let icon = self.start.icons.get(&e.id).map(|t| (t.id(), t.size_vec2()));
            let fade = icon_fade(&self.start.icon_fades, e.id);
            let shimmer_time = ui.ctx().input(|i| i.time);
            if icon.is_none() || fade < 1.0 {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
            }
            let r = card(ui, card_w, &e.name, &sub, |p, rect| {
                icon_thumb(p, rect, icon, &e.name, fade, shimmer_time);
                if e.team_create == Some(true) {
                    let b = Rect::from_min_size(rect.min + Vec2::new(6.0, 6.0), Vec2::new(86.0, 18.0));
                    p.rect_filled(b, CornerRadius::same(3), Color32::from_black_alpha(180));
                    p.text(b.center(), egui::Align2::CENTER_CENTER, "Team Create", crate::display::semibold(10.5), Color32::WHITE);
                }
            });
            let r = r.on_hover_text(format!("{}\nby {} · universe {}", e.name, creator(e), e.id));
            if r.clicked() {
                let ic = self.start.icons.get(&e.id).map(|t| t.id());
                self.start.card_open = Some(CardExpansion {
                    place_id: e.root_place_id,
                    universe_id: e.id,
                    name: e.name.clone(),
                    creator: creator(e),
                    sub: sub.clone(),
                    team_create: e.team_create == Some(true),
                    icon: ic,
                    origin: r.rect,
                    opened_at: std::time::Instant::now(),
                    closing_at: None,
                });
            }
            r.context_menu(|ui| {
                if let Some(p) = e.root_place_id {
                    if ui.button(rustudio_core::i18n::t("Open")).clicked() {
                        todo.push(Do::Cloud(p, false));
                        ui.close();
                    }
                    if ui.button("Open a local copy").clicked() {
                        todo.push(Do::Cloud(p, true));
                        ui.close();
                    }
                    if ui.button("Copy start place ID").clicked() {
                        todo.push(Do::Copy(p.to_string()));
                        ui.close();
                    }
                }
                if ui.button("Copy universe ID").clicked() {
                    todo.push(Do::Copy(e.id.to_string()));
                    ui.close();
                }
            });
        });
        self.experience_buttons(ui, key, src, exps.len(), shown, todo);
    }
}

/// Linear interpolation between two rects (per-edge lerp); `t` may
/// overshoot 1.0 for a springy expand.
fn lerp_rect(a: Rect, b: Rect, t: f32) -> Rect {
    Rect::from_min_max(
        Pos2::new(a.min.x + (b.min.x - a.min.x) * t, a.min.y + (b.min.y - a.min.y) * t),
        Pos2::new(a.max.x + (b.max.x - a.max.x) * t, a.max.y + (b.max.y - a.max.y) * t),
    )
}

fn creator(e: &Experience) -> String {
    format!("{}{}", if e.creator_type == CreatorKind::User { "@" } else { "" }, e.creator_name)
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn ago(now: u64, then: u64) -> String {
    let s = now.saturating_sub(then);
    match s {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", s / 60),
        3600..86_400 => format!("{} h ago", s / 3600),
        86_400..172_800 => "yesterday".into(),
        _ => format!("{} days ago", s / 86_400),
    }
}

/// The greeting copy: a tiny accent overline with one display line under
/// it. A free function (not a method) so the search closure can keep its
/// mutable borrow of the field.
/// Lays `n` cards out in rows that fill the width.
/// Cards per row at the current width.
/// A letterspaced whisper of a label — the RForge overline style.
fn overline(ui: &egui::Ui, top_left: Pos2, text: &str, size: f32, spacing: f32, color: Color32) {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        text,
        0.0,
        egui::TextFormat {
            font_id: crate::display::semibold(size),
            color,
            extra_letter_spacing: spacing,
            ..Default::default()
        },
    );
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(top_left, galley, Color32::WHITE);
}

/// The command bar: one field that filters the page as you type, and
/// becomes an accent "Open" pill when its contents parse as a place link
/// or ID. Docked on the hero's bottom edge; painted at `r`, which the
/// caller has sized and positioned. Returns the field's response, the
/// place to open if any, and whether refresh was asked.
/// The command bar, redesigned as one floating capsule: search glyph in
/// the accent, a hint that promises both jobs (search and paste), a pair
/// of real key caps teaching Ctrl+K, a ghost refresh, and — the moment
/// what you typed parses as a place — the capsule grows a single accent
/// "Open" action where the keys were.
fn command_bar(
    ui: &mut egui::Ui,
    id_salt: &str,
    value: &mut String,
    busy: bool,
    r: Rect,
) -> (egui::Response, Option<u64>, bool) {
    let pal = theme::current();
    let edit_id = ui.id().with(id_salt);
    let focused = ui.memory(|m| m.has_focus(edit_id));
    let ft = crate::motion::hover(ui.ctx(), edit_id.with("focus"), focused);
    let parse = parse_place_ref(value.as_str()).ok();
    let p = ui.painter().clone();
    let radius = r.height() * 0.5;
    // Focus: an accent glow pooled behind the capsule, quiet.
    if ft > 0.01 {
        crate::motion::radial_glow(&p, r.center(), r.width() * 0.5, pal.accent_hero, 0.10 * ft);
    }
    // Deep, soft shadow — the capsule floats above the canvas.
    p.add(egui::epaint::Shadow {
        offset: [0, 6],
        blur: 20,
        spread: 0,
        color: crate::motion::fade(pal.overlay_scrim, 0.55),
    }.as_shape(r, CornerRadius::same(radius as u8)));
    // Glass body: a diagonal, barely-there gradient.
    crate::motion::gradient(&p, r, crate::motion::mix(pal.input_bg, pal.card, 0.42), pal.input_bg, false);
    p.rect_stroke(
        r,
        CornerRadius::same(radius as u8),
        Stroke::new(1.0 + 0.7 * ft, crate::motion::mix(pal.border, pal.accent, 0.32 + 0.6 * ft)),
        egui::StrokeKind::Inside,
    );
    // A whisper of light along the top rim.
    p.rect_filled(
        Rect::from_min_max(r.min, Pos2::new(r.max.x, r.min.y + 1.5)),
        CornerRadius { nw: radius as u8, ne: radius as u8, sw: 0, se: 0 },
        Color32::from_white_alpha(if pal.is_light { 64 } else { 20 }),
    );
    // Leading glyph, bare in the accent — no disc, no circle.
    rustudio_engine::ti::paint(&p, Rect::from_center_size(Pos2::new(r.min.x + 21.0, r.center().y), Vec2::splat(18.0)), if parse.is_some() { "world" } else { "search" }, pal.accent);
    // Reserve the trailing slot.
    let right_pad = if busy {
        46.0
    } else if parse.is_some() {
        96.0
    } else if value.is_empty() {
        108.0
    } else {
        138.0
    };
    let text_rect = Rect::from_min_max(
        Pos2::new(r.min.x + 40.0, r.min.y + 3.0),
        Pos2::new((r.max.x - right_pad).max(r.min.x + 56.0), r.max.y - 3.0),
    );
    let resp = ui.put(
        text_rect,
        egui::TextEdit::singleline(value)
            .id(edit_id)
            .frame(egui::Frame::NONE)
            .font(egui::FontId::proportional(14.5))
            .text_color(pal.text)
            .hint_text(RichText::new(rustudio_core::i18n::t("Search or paste a place ID / URL…")).color(pal.text_dim))
            .vertical_align(egui::Align::Center),
    );
    // Ctrl+K, set by the page, focuses the bar this frame.
    let want = ui.ctx().data_mut(|d| d.remove_temp::<bool>(egui::Id::new("rforge_focus_command"))).unwrap_or(false);
    if want {
        resp.request_focus();
    }
    // Trailing slot.
    let mut place = None;
    let mut refresh = false;
    if busy {
        let sr = Rect::from_center_size(Pos2::new(r.max.x - 23.0, r.center().y), Vec2::splat(20.0));
        ui.put(sr, egui::Spinner::new().size(14.0).color(pal.text_muted));
    } else if let Some(parsed) = parse {
        // The capsule becomes the action: one accent pill at the right.
        let btn_w = 72.0;
        let br = Rect::from_center_size(Pos2::new(r.max.x - 12.0 - btn_w * 0.5, r.center().y), Vec2::new(btn_w, 30.0));
        let bresp = ui.interact(br, edit_id.with("open"), Sense::click());
        let hov = crate::motion::hover(ui.ctx(), bresp.id.with("hov"), bresp.hovered());
        let press = crate::motion::press(ui.ctx(), bresp.id.with("press"), bresp.is_pointer_button_down_on());
        let br = crate::motion::scale(br, crate::motion::press_scale(press));
        let p = ui.painter();
        p.rect_filled(br, CornerRadius::same(15), crate::motion::mix(pal.accent, pal.accent_hover, hov));
        p.text(br.center(), egui::Align2::CENTER_CENTER, rustudio_core::i18n::t("Open"), crate::display::semibold(13.0), pal.text_on_accent);
        if bresp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if bresp.clicked() {
            place = Some(parsed.place_id);
        }
    } else {
        let mut x = r.max.x - 10.0;
        // Refresh: a quiet ghost glyph.
        let rr = Rect::from_center_size(Pos2::new(x - 13.0, r.center().y), Vec2::splat(26.0));
        let rresp = ui.interact(rr, edit_id.with("refresh"), Sense::click());
        let hov = crate::motion::hover(ui.ctx(), rresp.id.with("hov"), rresp.hovered());
        let p = ui.painter();
        p.rect_filled(rr, CornerRadius::same(8), crate::motion::mix(pal.pill_bg, pal.pill_hover, hov));
        rustudio_engine::ti::paint(p, rr.shrink(6.0), "refresh", crate::motion::mix(pal.text_muted, pal.text, hov));
        if rresp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if rresp.on_hover_text(rustudio_core::i18n::t("Refresh")).clicked() {
            refresh = true;
        }
        x = rr.min.x - 8.0;
        // Key caps: two real little keys, not a chip.
        let cap_font = egui::FontId::monospace(9.5);
        let ctrl_w = 34.0;
        let k_w = 20.0;
        let cap_h = 19.0;
        let draw_cap = |p: &egui::Painter, right: f32, width: f32, label: &str| -> Rect {
            let cap_r = Rect::from_min_max(
                Pos2::new(right - width, r.center().y - cap_h * 0.5),
                Pos2::new(right, r.center().y + cap_h * 0.5),
            );
            // A real key: wider top, short body, hairline rim, glyph.
            p.rect_filled(cap_r, CornerRadius::same(5), pal.pill_bg);
            p.rect_stroke(cap_r, CornerRadius::same(5), Stroke::new(1.0, pal.border_strong), egui::StrokeKind::Inside);
            let top = Rect::from_min_max(cap_r.min, Pos2::new(cap_r.max.x, cap_r.min.y + 1.0));
            p.rect_filled(top, CornerRadius { nw: 5, ne: 5, sw: 0, se: 0 }, Color32::from_white_alpha(18));
            p.text(cap_r.center(), egui::Align2::CENTER_CENTER, label, cap_font.clone(), pal.text_muted);
            cap_r
        };
        let k_r = draw_cap(&p, x, k_w, "K");
        let ctrl_r = draw_cap(&p, k_r.min.x - 4.0, ctrl_w, "CTRL");
        x = ctrl_r.min.x - 8.0;
        // Clear, when there is something to clear.
        if !value.is_empty() {
            let cr = Rect::from_center_size(Pos2::new(x - 9.0, r.center().y), Vec2::splat(18.0));
            let cresp = ui.interact(cr, edit_id.with("clear"), Sense::click());
            rustudio_engine::ti::paint(
                ui.painter(),
                cr.shrink(3.0),
                "x",
                if cresp.hovered() { pal.text } else { pal.text_muted },
            );
            if cresp.clicked() {
                value.clear();
            }
            if cresp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
        }
    }
    (resp, place, refresh)
}

fn filter_pill(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let label_cow = rustudio_core::i18n::t(label);
    let label = label_cow.as_ref();
    let font = crate::display::semibold(13.0);
    let text_w = ui.painter().layout_no_wrap(label.to_string(), font.clone(), theme::current().text_on_accent).size().x;
    let (r, resp) = ui.allocate_exact_size(Vec2::new(text_w + 24.0, 30.0), Sense::click());
    let p = ui.painter();
    if active {
        p.rect_filled(r, CornerRadius::same(15), theme::current().accent);
    } else if resp.hovered() {
        p.rect_filled(r, CornerRadius::same(15), theme::current().pill_bg);
    } else {
        p.rect_stroke(r, CornerRadius::same(15), Stroke::new(1.0, theme::current().border), egui::StrokeKind::Inside);
    }
    p.text(
        r.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font,
        if active { theme::current().text_on_accent } else if resp.hovered() { theme::current().text } else { theme::current().text_muted },
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn pill_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool {
    let pal = theme::current();
    let b = egui::Button::new(RichText::new(rustudio_core::i18n::t(label)).size(13.0).color(pal.text))
        .corner_radius(CornerRadius::same(8));
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = Vec2::new(14.0, 6.0);
        // Feed the colours through the widget visuals rather than `fill`/`stroke`
        // so egui interpolates them across hover/press with `animation_time`.
        let v = ui.visuals_mut();
        v.widgets.inactive.weak_bg_fill = pal.pill_bg;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, pal.border);
        v.widgets.hovered.weak_bg_fill = pal.pill_hover;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, pal.border_strong);
        v.widgets.active.weak_bg_fill = pal.pill_hover;
        v.widgets.active.bg_stroke = Stroke::new(1.0, pal.border_strong);
        ui.add_enabled(enabled, b).clicked()
    })
    .inner
}

fn per_row(ui: &egui::Ui) -> usize {
    let m = crate::start_fx::metrics();
    let avail = ui.available_width().max(MIN_CARD_W);
    let fits = (((avail + m.gap) / (MIN_CARD_W * m.scale + m.gap)).floor() as usize).max(2);
    // Never more columns than the layout planned for, and never one: a single
    // column of cards wastes a landscape screen.
    fits.min(m.columns).max(2)
}

fn grid(ui: &mut egui::Ui, n: usize, mut each: impl FnMut(&mut egui::Ui, usize, f32)) {
    let m = crate::start_fx::metrics();
    let cols = per_row(ui);
    let avail = ui.available_width().max(MIN_CARD_W);
    let card_w = (((avail + m.gap) / cols as f32) - m.gap).floor().clamp(MIN_CARD_W * m.scale, MAX_CARD_W * m.scale);
    let mut i = 0;
    while i < n {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = m.gap;
            for _ in 0..cols {
                if i >= n {
                    break;
                }
                each(ui, i, card_w);
                i += 1;
            }
        });
        ui.add_space(m.gap);
    }
}

/// A card: thumbnail (drawn by `thumb`), title and one dim line.
fn card(ui: &mut egui::Ui, card_w: f32, title: &str, sub: &str, thumb: impl FnOnce(&egui::Painter, Rect)) -> egui::Response {
    let m = crate::start_fx::metrics();
    let (r, resp) = ui.allocate_exact_size(Vec2::new(card_w, CARD_H * m.scale), Sense::click());
    paint_card(ui, r, resp.hovered(), title, sub, None, thumb);
    resp
}

/// A poster card: the art owns the whole card and a bottom scrim carries a
/// tag, a strong title and one dim line — one visual language for templates,
/// recent places and experiences.
fn paint_card(ui: &egui::Ui, r: Rect, hov: bool, title: &str, sub: &str, tag: Option<&str>, thumb: impl FnOnce(&egui::Painter, Rect)) {
    let pal = theme::current();
    // Hover: the card lifts, its surface warms and a soft shadow grows. The
    // hit rect stays `r`, so the lift never moves the target under the pointer.
    let t = crate::motion::hover(ui.ctx(), egui::Id::new(("rforge_card_mv", title)), hov);
    // Arrival: the card rises into place and fades up, staggered behind the
    // one before it, so a grid cascades instead of popping in.
    let slot = crate::start_fx::next_card();
    let arrive = crate::start_fx::card(ui.ctx(), slot);
    // Fluid re-flow while the search filter changes: a soft dip-and-spring
    // layered on the arrival, so the grid breathes instead of snapping.
    let breathe = crate::start_fx::search_breathe(ui.ctx(), slot);
    // Depth: cards recede towards the scroll viewport's edges — a touch
    // larger than life in the middle, a touch smaller and fainter far away.
    let (dscale, dalpha) = crate::start_fx::edge_depth(r.center().y);
    let mut cr = crate::motion::lift(r, t, 2.5);
    let breathe_scale = 0.88 + 0.12 * breathe;
    if (dscale - 1.0).abs() > 0.001 || (breathe_scale - 1.0).abs() > 0.001 {
        cr = Rect::from_center_size(cr.center(), cr.size() * (dscale * breathe_scale));
    }
    if arrive < 0.999 {
        cr = cr.translate(egui::vec2(0.0, 15.0 * (1.0 - arrive.min(1.0))));
    }
    let mut p = ui.painter().with_clip_rect(cr.expand(3.0));
    let opacity = (arrive * dalpha * breathe).min(1.0);
    if opacity < 0.999 {
        p.set_opacity(opacity);
    }
    let m = crate::start_fx::metrics();
    if t > 0.0 {
        let shadow = egui::epaint::Shadow {
            offset: [0, (2.0 + 5.0 * t) as i8],
            blur: (8.0 + 12.0 * t) as u8,
            spread: 0,
            color: crate::motion::fade(pal.overlay_scrim, t),
        };
        p.add(shadow.as_shape(cr, CornerRadius::same(16)));
    }
    thumb(&p, cr);
    // The frosted name plate: a deep, soft-focus scrim over the foot of the
    // art with a hairline light seam where the glass meets the image, so
    // the type sits on blurred light, not on a hard band.
    let scrim_top = cr.max.y - cr.height() * 0.52;
    crate::motion::gradient(
        &p,
        Rect::from_min_max(Pos2::new(cr.min.x, scrim_top), cr.max),
        Color32::from_black_alpha(0),
        Color32::from_black_alpha(216),
        false,
    );
    // A second, tighter plate right at the foot sells the blur: near-black,
    // lifted off the bottom of the card by a hair.
    let plate_h = 46.0 * m.scale * dscale;
    p.rect_filled(
        Rect::from_min_max(
            Pos2::new(cr.min.x, cr.max.y - plate_h),
            cr.max,
        ),
        CornerRadius { nw: 0, ne: 0, sw: 16, se: 16 },
        Color32::from_black_alpha(64),
    );
    p.rect_filled(
        Rect::from_min_max(
            Pos2::new(cr.min.x + 10.0, cr.max.y - plate_h),
            Pos2::new(cr.max.x - 10.0, cr.max.y - plate_h + 1.0),
        ),
        CornerRadius::ZERO,
        Color32::from_white_alpha(26),
    );
    // A whisper of light along the top edge: the card sits in glass.
    p.rect_filled(
        Rect::from_min_max(cr.min, Pos2::new(cr.max.x, cr.min.y + 1.5)),
        CornerRadius { nw: 16, ne: 16, sw: 0, se: 0 },
        Color32::from_white_alpha(22),
    );
    // Tag, as a letterspaced whisper of a label.
    if let Some(tag) = tag {
        let tag_font = crate::display::semibold(8.5 * m.scale * dscale);
        let mut job = egui::text::LayoutJob::default();
        job.append(
            tag,
            0.0,
            egui::TextFormat { font_id: tag_font, color: Color32::from_white_alpha(190), extra_letter_spacing: 1.5, ..Default::default() },
        );
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        p.galley(egui::pos2(cr.min.x + 13.0, cr.max.y - 47.0 * m.scale), galley, Color32::WHITE);
    }
    let font = crate::display::semibold(m.body * dscale);
    let title_elided = elide(&p, title, &font, (cr.width() - 52.0).max(20.0));
    p.text(Pos2::new(cr.min.x + 13.0, cr.max.y - 27.5 * m.scale), egui::Align2::LEFT_CENTER, title_elided, font, Color32::WHITE);
    let small = crate::display::regular((m.small - 0.5).max(9.0) * dscale);
    let sub_elided = elide(&p, sub, &small, (cr.width() - 52.0).max(20.0));
    p.text(Pos2::new(cr.min.x + 13.0, cr.max.y - 10.5 * m.scale), egui::Align2::LEFT_CENTER, sub_elided, small, Color32::from_white_alpha(214));
    // The "open" affordance: a small chevron riding the bottom-right, only
    // while hovered — the card is a doorway, not just a button.
    if t > 0.02 {
        rustudio_engine::ti::paint(
            &p,
            Rect::from_center_size(Pos2::new(cr.max.x - 18.0, cr.max.y - 16.0 * m.scale), Vec2::splat(13.0 * m.scale)),
            "chevron-down",
            Color32::from_white_alpha((150.0 * t) as u8),
        );
    }
    p.rect_stroke(
        cr,
        CornerRadius::same(16),
        Stroke::new(1.0 + 0.75 * t, crate::motion::mix(pal.border, pal.accent, t)),
        egui::StrokeKind::Inside,
    );
    if hov {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

/// What a template card carries while it's dragged: its key.
struct TplDrag(String);

/// The dashed "Add template" card at the end of the list in Edit mode.
fn add_card(ui: &mut egui::Ui, card_w: f32) -> egui::Response {
    let m = crate::start_fx::metrics();
    let (r, resp) = ui.allocate_exact_size(Vec2::new(card_w, CARD_H * m.scale), Sense::click());
    let p = ui.painter().with_clip_rect(r.expand(2.0));
    let hov = resp.hovered();
    p.rect_filled(r, CornerRadius::same(16), if hov { theme::current().start_card_hover } else { theme::current().start_card.gamma_multiply(0.7) });
    if hov {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    dashed_rect(&p, r.shrink(1.0), if hov { theme::current().accent } else { theme::current().border });
    let c = Pos2::new(r.center().x, r.center().y - 16.0);
    p.circle_filled(c, 21.0, if hov { theme::current().accent } else { theme::current().pill_bg });
    let col = if hov { theme::current().text_on_accent } else { theme::current().text };
    p.line_segment([c - Vec2::new(7.5, 0.0), c + Vec2::new(7.5, 0.0)], Stroke::new(2.0, col));
    p.line_segment([c - Vec2::new(0.0, 7.5), c + Vec2::new(0.0, 7.5)], Stroke::new(2.0, col));
    p.text(Pos2::new(r.center().x, c.y + 34.0), egui::Align2::CENTER_CENTER, "Add template", crate::display::semibold(m.body), theme::current().text);
    p.text(
        Pos2::new(r.center().x, c.y + 53.0),
        egui::Align2::CENTER_CENTER,
        "From a place file…",
        crate::display::regular(11.5),
        theme::current().text_muted,
    );
    resp
}

fn dashed_rect(p: &egui::Painter, r: Rect, col: Color32) {
    let s = Stroke::new(1.5, col);
    let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    for w in corners.windows(2) {
        p.extend(egui::Shape::dashed_line(&[w[0], w[1]], s, 6.0, 4.0));
    }
}

/// Theme-aware round backing of a button drawn over a thumbnail.
fn round_button_bg(p: &egui::Painter, r: Rect, hov: bool) {
    let pal = theme::current();
    let radius = r.width() / 2.0;
    if hov {
        p.circle_filled(r.center(), radius, pal.accent);
    } else {
        p.circle_filled(r.center(), radius, pal.popup_bg.gamma_multiply(0.92));
        p.circle_stroke(r.center(), radius, Stroke::new(1.0, pal.border));
    }
}

/// An eye (open), or one struck through (hidden).
fn paint_eye(p: &egui::Painter, c: Pos2, open: bool, col: Color32) {
    let n = 12;
    let lid = |sign: f32| -> Vec<Pos2> {
        (0..=n)
            .map(|i| {
                let t = i as f32 / n as f32 * 2.0 - 1.0;
                c + Vec2::new(t * 7.0, sign * 4.2 * (1.0 - t * t))
            })
            .collect()
    };
    let s = Stroke::new(1.4, col);
    p.add(egui::Shape::line(lid(-1.0), s));
    p.add(egui::Shape::line(lid(1.0), s));
    p.circle_filled(c, 2.1, col);
    if !open {
        p.line_segment([c + Vec2::new(-6.5, -6.0), c + Vec2::new(6.5, 6.0)], Stroke::new(1.6, col));
    }
}

/// One of the person's templates: the picture they set (a square, like
/// Roblox's icons), else its preview (the whole thumbnail: the 3D view the
/// last time it was opened), else a tile with its initials in a colour
/// from its name.
/// UVs that make a square texture *cover* a landscape (or portrait) rect
/// without stretching it: the excess axis is cropped evenly.
/// Cover-crop a square source (Roblox's 256² universe icons) into `r`.
/// Kept for the call sites with no size handy; see [`cover_uv_src`].
fn cover_uv(r: Rect) -> egui::Rect {
    cover_uv_src(r, Vec2::new(1.0, 1.0))
}

/// Cover-crop a texture of known aspect into `r`, never stretching: one
/// uniform scale covers the rect, the excess is centre-cropped.
fn cover_uv_src(r: Rect, src: Vec2) -> egui::Rect {
    let sw = src.x.max(1.0);
    let sh = src.y.max(1.0);
    let dw = r.width().max(1.0);
    let dh = r.height().max(1.0);
    let k = (dw / sw).max(dh / sh);
    let vw = (dw / k / sw).min(1.0);
    let vh = (dh / k / sh).min(1.0);
    let u = (1.0 - vw) * 0.5;
    let v = (1.0 - vh) * 0.5;
    egui::Rect::from_min_max(Pos2::new(u, v), Pos2::new(u + vw, v + vh))
}

fn custom_thumb(p: &egui::Painter, r: Rect, tex: Option<(egui::TextureId, Vec2)>, full: bool, name: &str) {
    if let (Some((t, size)), true) = (tex, full) {
        p.add(egui::epaint::RectShape::filled(r, CornerRadius::same(16), Color32::WHITE).with_texture(t, cover_uv_src(r, size)));
        return;
    }
    p.rect_filled(r, CornerRadius::same(16), theme::current().panel_alt);
    let side = (r.height() * 0.44).min(r.width() - 34.0).max(46.0);
    let ir = Rect::from_center_size(Pos2::new(r.center().x, r.center().y - r.height() * 0.14), Vec2::splat(side));
    if let Some((t, size)) = tex {
        p.add(egui::epaint::RectShape::filled(ir, CornerRadius::same(12), Color32::WHITE).with_texture(t, cover_uv_src(ir, size)));
        return;
    }
    let h = name.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    let hue = (h % 360) as f32 / 360.0;
    let base: Color32 = egui::ecolor::Hsva::new(hue, 0.55, 0.62, 1.0).into();
    p.rect_filled(ir, CornerRadius::same(12), base);
    // A lighter top half reads as a soft gradient.
    let top = Rect::from_min_max(ir.min, Pos2::new(ir.max.x, ir.center().y));
    p.rect_filled(top, CornerRadius { nw: 12, ne: 12, sw: 0, se: 0 }, Color32::from_white_alpha(22));
    let initials: String = name
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .flat_map(|c| c.to_uppercase())
        .collect();
    p.text(ir.center(), egui::Align2::CENTER_CENTER, initials, egui::FontId::proportional(30.0), Color32::WHITE);
}

fn elide(p: &egui::Painter, s: &str, font: &egui::FontId, max: f32) -> String {
    let width = |t: &str| p.layout_no_wrap(t.to_string(), font.clone(), Color32::WHITE).size().x;
    if width(s) <= max {
        return s.to_string();
    }
    let mut out: String = s.to_string();
    while !out.is_empty() && width(&format!("{out}…")) > max {
        out.pop();
    }
    format!("{out}…")
}

/// The group of a "group:<id>" list key.
fn group_id(key: &str) -> Option<u64> {
    key.strip_prefix("group:")?.parse().ok()
}

/// The experience's art, full-bleed: the card IS the picture. A square
/// thumbnail cover-crops to the card's shape (no stretching), over a soft
/// glow, fading up as the art lands; until it does, a shimmer sweeps the
/// frame instead of a letter. The darkened name plate is painted by
/// `paint_card` on top.
fn icon_thumb(p: &egui::Painter, r: Rect, icon: Option<(egui::TextureId, Vec2)>, _name: &str, fade: f32, time: f64) {
    p.rect_filled(r, CornerRadius::same(16), theme::current().panel_alt);
    crate::motion::radial_glow(p, Pos2::new(r.center().x, r.min.y + r.height() * 0.38), r.width() * 0.78, Color32::WHITE, 0.05);
    match icon {
        Some((t, size)) => {
            // The art lands: fade it up from the skeleton rather than
            // popping the card over in one frame (the shape tint carries
            // the fade: this painter is shared, not mutable).
            let tint = if fade < 0.999 {
                egui::Color32::from_white_alpha((fade.clamp(0.0, 1.0) * 255.0) as u8)
            } else {
                Color32::WHITE
            };
            p.add(egui::epaint::RectShape::filled(r, CornerRadius::same(16), tint).with_texture(t, cover_uv_src(r, size)));
        }
        None => skeleton_shimmer(p, r, time),
    }
}

/// Time since the icon landed, eased over ~0.38 s — 1.0 once it has fully
/// faded in, or immediately for custom art that was never loading.
fn icon_fade(fades: &std::collections::HashMap<u64, std::time::Instant>, id: u64) -> f32 {
    fades
        .get(&id)
        .copied()
        .map(|t| crate::motion::progress(t.elapsed().as_secs_f32(), 0.38))
        .unwrap_or(1.0)
}

/// The placeholder while a baseplate's thumbnail is still in flight: a
/// brand-lit band sweeping across the card, so it reads as loading instead
/// of as a missing asset or a broken initial.
fn skeleton_shimmer(p: &egui::Painter, r: Rect, time: f64) {
    // ~1.6 s per sweep; the band re-enters only once it has fully exited,
    // so the wrap is never seen.
    let period = 1.6;
    let t = ((time % period) / period) as f32;
    let band_w = (r.width() * 0.42).max(60.0);
    let travel = r.width() + 2.0 * band_w;
    let x = r.min.x - band_w + t * travel;
    let clip = p.with_clip_rect(r);
    let band = Rect::from_min_max(Pos2::new(x, r.min.y), Pos2::new(x + band_w, r.max.y));
    clip.rect_filled(band, CornerRadius::same(16), Color32::from_white_alpha(17));
    let core = Rect::from_min_max(
        Pos2::new(x + band_w * 0.30, r.min.y),
        Pos2::new(x + band_w * 0.70, r.max.y),
    );
    clip.rect_filled(core, CornerRadius::same(16), Color32::from_white_alpha(15));
}

#[cfg(test)]
mod tests {
    use super::*;

    use super::templates::{self, TemplateInfo};
    use rustudio_core::doc::Document;

    fn info(place_id: u64) -> TemplateInfo {
        templates::measured().into_iter().find(|t| t.place_id == place_id).unwrap()
    }

    fn builtin(place_id: u64) -> Document {
        templates::new_place(&info(place_id), None).unwrap()
    }

    fn exp(id: u64) -> Experience {
        Experience {
            id,
            name: format!("e{id}"),
            root_place_id: Some(id + 1),
            creator_type: CreatorKind::Group,
            creator_id: 9,
            creator_name: "g".into(),
            updated: String::new(),
            team_create: None,
        }
    }

    fn group(id: u64) -> GroupInfo {
        GroupInfo { id, name: format!("g{id}"), role: "r".into(), can_edit: None }
    }

    fn rows(sp: &StartPage, g: u64) -> Option<Vec<u64>> {
        match &sp.lists.get(&ExperienceSource::Group(g))?.list {
            Some(Ok(v)) => Some(v.iter().map(|e| e.id).collect()),
            _ => None,
        }
    }

    /// The groups come first, then each group's page as it arrives; a
    /// cached list shows until its page replaces it; replies from an older
    /// load are dropped.
    #[test]
    fn group_lists_fill_as_pages_arrive() {
        let mut sp = StartPage { gen: 2, ..Default::default() };
        // Group 1 from the disk cache.
        sp.lists.insert(
            ExperienceSource::Group(1),
            Paged { list: Some(Ok(vec![exp(10)])), page: 0, more: false, loading: true, refreshing: true },
        );
        sp.groups = Some(Ok(vec![group(1)]));
        sp.groups_arrived(Ok(vec![group(1), group(2), group(3)]));
        assert_eq!(rows(&sp, 1), Some(vec![10]));
        assert_eq!(rows(&sp, 2), Some(vec![]));
        assert!(sp.lists[&ExperienceSource::Group(2)].loading);
        let ctx = egui::Context::default();
        sp.tx.send(Msg::Page(1, ExperienceSource::Group(2), 0, Ok((vec![exp(99)], false)))).unwrap();
        sp.tx.send(Msg::Page(2, ExperienceSource::Group(2), 0, Ok((vec![exp(20)], true)))).unwrap();
        sp.tx.send(Msg::Page(2, ExperienceSource::Group(1), 0, Ok((vec![exp(11), exp(12)], false)))).unwrap();
        sp.poll(&ctx);
        assert_eq!(rows(&sp, 1), Some(vec![11, 12]));
        assert_eq!(rows(&sp, 2), Some(vec![20]));
        let p = &sp.lists[&ExperienceSource::Group(2)];
        assert!(!p.loading && p.more && p.page == 1);
        // A group the account left goes; a failed refresh keeps the cache.
        sp.lists.get_mut(&ExperienceSource::Group(1)).unwrap().refreshing = true;
        sp.lists.get_mut(&ExperienceSource::Group(1)).unwrap().loading = true;
        sp.lists.get_mut(&ExperienceSource::Group(1)).unwrap().page = 0;
        sp.groups_arrived(Ok(vec![group(1), group(3)]));
        assert_eq!(rows(&sp, 2), None);
        sp.tx.send(Msg::Page(2, ExperienceSource::Group(1), 0, Err("HTTP 429".into()))).unwrap();
        sp.poll(&ctx);
        assert_eq!(rows(&sp, 1), Some(vec![11, 12]));
    }

    #[test]
    fn recent_display_name_prefers_fresh_experience_name_over_stale_default() {
        let mut sp = StartPage::default();
        sp.lists.insert(
            ExperienceSource::Mine,
            Paged {
                list: Some(Ok(vec![Experience {
                    id: 500,
                    name: "Dungeon Crawler".into(),
                    root_place_id: Some(501),
                    creator_id: 1,
                    creator_type: rustudio_account::CreatorKind::User,
                    creator_name: "goy_dev".into(),
                    updated: String::new(),
                    team_create: None,
                }])),
                page: 1,
                more: false,
                loading: false,
                refreshing: false,
            },
        );
        let stale_root = rustudio_account::CloudOrigin {
            universe_id: 500,
            place_id: 501,
            version: 1,
            name: "goy_dev's Place: 12022".into(),
            experience: "Baseplate".into(),
            root_place_id: 501,
            creator_id: 1,
            creator_type: rustudio_account::CreatorKind::User,
            creator_name: "goy_dev".into(),
            team_create: None,
            local_copy: false,
        };
        assert_eq!(sp.recent_display_name(&stale_root), "Dungeon Crawler");

        sp.rename_experience(500, "Dungeon Crawler 2");
        assert_eq!(sp.recent_display_name(&stale_root), "Dungeon Crawler 2");
        assert_eq!(sp.fresh_experience_name(500), Some("Dungeon Crawler 2"));

        // Subplace keeps its own name while tooltip/experience resolves fresh experience name.
        let subplace = rustudio_account::CloudOrigin {
            universe_id: 500,
            place_id: 502,
            version: 1,
            name: "Boss Room".into(),
            experience: "Baseplate".into(),
            root_place_id: 501,
            creator_id: 1,
            creator_type: rustudio_account::CreatorKind::User,
            creator_name: "goy_dev".into(),
            team_create: None,
            local_copy: false,
        };
        assert_eq!(sp.recent_display_name(&subplace), "Boss Room");
        assert_eq!(sp.fresh_experience_name(500), Some("Dungeon Crawler 2"));
    }

    #[test]
    fn poll_returns_fresh_pages_for_recent_cache_sync_and_drops_stale_gen() {
        let mut sp = StartPage { gen: 3, ..Default::default() };
        sp.lists.insert(ExperienceSource::Mine, Paged::fresh());
        sp.lists.get_mut(&ExperienceSource::Mine).unwrap().next_page();
        let ctx = egui::Context::default();

        // Stale generation message must be ignored.
        sp.tx
            .send(Msg::Page(
                2,
                ExperienceSource::Mine,
                0,
                Ok((
                    vec![Experience {
                        id: 600,
                        name: "Old Name".into(),
                        root_place_id: Some(601),
                        creator_id: 1,
                        creator_type: CreatorKind::User,
                        creator_name: "goy_dev".into(),
                        updated: String::new(),
                        team_create: None,
                    }],
                    false,
                )),
            ))
            .unwrap();
        // Current generation message is returned for persisting into PlaceCache.
        sp.tx
            .send(Msg::Page(
                3,
                ExperienceSource::Mine,
                0,
                Ok((
                    vec![Experience {
                        id: 600,
                        name: "Fresh Name".into(),
                        root_place_id: Some(601),
                        creator_id: 1,
                        creator_type: CreatorKind::User,
                        creator_name: "goy_dev".into(),
                        updated: String::new(),
                        team_create: None,
                    }],
                    false,
                )),
            ))
            .unwrap();

        let arrived = sp.poll(&ctx);
        assert_eq!(arrived.len(), 1);
        assert_eq!(arrived[0].name, "Fresh Name");

        let root = std::env::temp_dir().join(format!(
            "rustudio-start-page-sync-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let cache = rustudio_account::PlaceCache { root: root.clone() };
        cache
            .remember(&rustudio_account::CloudOrigin {
                universe_id: 600,
                place_id: 601,
                version: 1,
                name: "goy_dev's Place: 113020".into(),
                experience: "Baseplate".into(),
                root_place_id: 601,
                creator_id: 1,
                creator_type: CreatorKind::User,
                creator_name: "goy_dev".into(),
                team_create: None,
                local_copy: false,
            })
            .unwrap();
        assert!(cache.sync_experience_names(&arrived).unwrap());
        let recent = cache.recent();
        assert_eq!(recent[0].origin.name, "Fresh Name");
        assert_eq!(recent[0].origin.experience, "Fresh Name");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Checks `doc` against values read from Studio's DataModel after it
    /// opened the template (offline Studio, 2026-11-11): (path of names,
    /// property, value as studio_diff::norm writes it).
    fn check(doc: &Document, want: &[(&str, &str, &str)]) {
        let mut bad = Vec::new();
        for (path, prop, value) in want {
            let mut r = doc.dom.root_ref();
            for step in path.split('/') {
                r = match doc.dom.get_by_ref(r).unwrap().children().iter().copied().find(|c| doc.dom.get_by_ref(*c).unwrap().name == step) {
                    Some(c) => c,
                    None => panic!("{path}: no {step}"),
                };
            }
            let got = doc.prop(r, prop).map(|v| super::studio_diff::norm(doc, &v)).unwrap_or_else(|| "<none>".into());
            if got != *value {
                bad.push(format!("{path}.{prop}: Studio {value}, RForge {got}"));
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    /// What all three blank templates share (Studio's values).
    const COMMON: &[(&str, &str, &str)] = &[
        ("Workspace", "CurrentCamera", "ref Camera"),
        ("Workspace", "Gravity", "196.2"),
        ("Workspace", "FallenPartsDestroyHeight", "-500"),
        ("Workspace", "StreamingEnabled", "true"),
        ("Workspace", "StreamingTargetRadius", "1024"),
        ("Workspace", "StreamingMinRadius", "64"),
        ("Workspace", "SignalBehavior", "enum 2"),
        ("Workspace/Camera", "FieldOfView", "70"),
        ("Workspace/Terrain", "WaterColor", "rgb 12 84 92"),
        ("Workspace/Terrain", "WaterReflectance", "1"),
        ("Workspace/Terrain", "WaterTransparency", "0.3"),
        ("Workspace/Terrain", "WaterWaveSize", "0.15"),
        ("Workspace/Terrain", "WaterWaveSpeed", "10"),
        ("Workspace/Terrain", "GrassLength", "0.7"),
        ("SoundService", "DistanceFactor", "3.33"),
        ("SoundService", "RespectFilteringEnabled", "true"),
        ("SoundService", "DefaultListenerLocation", "enum 3"),
        ("SoundService", "RolloffScale", "1"),
        ("StarterPlayer", "CharacterWalkSpeed", "16"),
        ("StarterPlayer", "CharacterJumpHeight", "7.2"),
        ("StarterPlayer", "CharacterJumpPower", "50"),
        ("StarterPlayer", "CharacterBreakJointsOnDeath", "false"),
        ("StarterPlayer", "CameraMinZoomDistance", "0.5"),
        ("StarterPlayer", "LoadCharacterAppearance", "true"),
        ("Players", "CharacterAutoLoads", "true"),
        ("TextChatService", "ChatVersion", "enum 1"),
        ("TextChatService", "CreateDefaultTextChannels", "true"),
        ("TextChatService/BubbleChatConfiguration", "TextSize", "20"),
        ("TextChatService/ChatWindowConfiguration", "TextSize", "18"),
        ("MaterialService", "Use2022MaterialsXml", "true"),
        ("Lighting", "Technology", "enum 3"),
        ("Lighting", "LightingStyle", "enum 1"),
        ("Lighting", "PrioritizeLightingQuality", "true"),
        ("Lighting", "ShadowSoftness", "0.2"),
        ("Lighting", "GlobalShadows", "true"),
        ("Lighting", "FogEnd", "100000"),
        ("Lighting", "FogColor", "rgb 192 192 192"),
        ("Lighting", "Outlines", "false"),
        ("Lighting", "ExposureCompensation", "0"),
    ];

    #[test]
    fn baseplate_is_studios() {
        let d = builtin(templates::DEFAULT_PLACE_ID);
        assert!(!d.dirty());
        assert_eq!(d.title, "Baseplate");
        check(&d, COMMON);
        check(
            &d,
            &[
                ("Workspace/Camera", "CFrame", "cf -19.6961 14.0916 -19.3039 | -0.7062 0.313 -0.6351 0 0.897 0.442 0.7081 0.3121 -0.6334"),
                ("Workspace/Baseplate", "Size", "v3 2048 16 2048"),
                ("Workspace/Baseplate", "CFrame", "cf 0 -8 0 | 1 0 0 0 1 0 0 0 1"),
                ("Workspace/Baseplate", "Color", "rgb 91 91 91"),
                ("Workspace/Baseplate", "Material", "enum 256"),
                ("Workspace/Baseplate", "TopSurface", "enum 0"),
                ("Workspace/Baseplate", "Locked", "true"),
                ("Workspace/Baseplate", "Anchored", "true"),
                ("Workspace/Baseplate/Texture", "Texture", "content \"rbxassetid://6372755229\""),
                ("Workspace/Baseplate/Texture", "Face", "enum 1"),
                ("Workspace/Baseplate/Texture", "StudsPerTileU", "8"),
                ("Workspace/Baseplate/Texture", "StudsPerTileV", "8"),
                ("Workspace/Baseplate/Texture", "Transparency", "0.8"),
                ("Workspace/Baseplate/Texture", "Color3", "rgb 0 0 0"),
                ("Workspace/SpawnLocation", "Size", "v3 12 1 12"),
                ("Workspace/SpawnLocation", "CFrame", "cf 0 0.5 0 | 1 0 0 0 1 0 0 0 1"),
                ("Workspace/SpawnLocation", "Color", "rgb 163 162 165"),
                ("Workspace/SpawnLocation", "Duration", "0"),
                ("Workspace/SpawnLocation", "Neutral", "true"),
                ("Workspace/SpawnLocation/Decal", "Texture", "content \"rbxasset://textures/SpawnLocation.png\""),
                ("Workspace/SpawnLocation/Decal", "Face", "enum 1"),
                ("Workspace/Terrain", "Decoration", "true"),
                ("Lighting", "Ambient", "rgb 70 70 70"),
                ("Lighting", "OutdoorAmbient", "rgb 70 70 70"),
                ("Lighting", "Brightness", "3"),
                ("Lighting", "TimeOfDay", "\"14:30:00\""),
                ("Lighting", "GeographicLatitude", "0"),
                ("Lighting", "EnvironmentDiffuseScale", "1"),
                ("Lighting", "EnvironmentSpecularScale", "1"),
                ("Lighting/Sky", "SkyboxBk", "content \"rbxassetid://6444884337\""),
                ("Lighting/Sky", "SkyboxDn", "content \"rbxassetid://6444884785\""),
                ("Lighting/Sky", "SkyboxUp", "content \"rbxassetid://6412503613\""),
                ("Lighting/Sky", "SunTextureId", "content \"rbxassetid://6196665106\""),
                ("Lighting/Sky", "MoonTextureId", "content \"rbxassetid://6444320592\""),
                ("Lighting/Sky", "SunAngularSize", "11"),
                ("Lighting/Sky", "MoonAngularSize", "11"),
                ("Lighting/Sky", "StarCount", "3000"),
                ("Lighting/Sky", "CelestialBodiesShown", "true"),
                ("Lighting/Atmosphere", "Density", "0.3"),
                ("Lighting/Atmosphere", "Offset", "0.25"),
                ("Lighting/Atmosphere", "Color", "rgb 199 199 199"),
                ("Lighting/Atmosphere", "Decay", "rgb 106 112 125"),
                ("Lighting/Atmosphere", "Glare", "0"),
                ("Lighting/Atmosphere", "Haze", "0"),
                ("Lighting/Bloom", "Intensity", "1"),
                ("Lighting/Bloom", "Size", "24"),
                ("Lighting/Bloom", "Threshold", "2"),
                ("Lighting/Bloom", "Enabled", "true"),
                ("Lighting/DepthOfField", "Enabled", "false"),
                ("Lighting/DepthOfField", "FarIntensity", "0.1"),
                ("Lighting/DepthOfField", "FocusDistance", "0.05"),
                ("Lighting/DepthOfField", "InFocusRadius", "30"),
                ("Lighting/DepthOfField", "NearIntensity", "0.75"),
                ("Lighting/SunRays", "Intensity", "0.01"),
                ("Lighting/SunRays", "Spread", "0.1"),
                ("Lighting/SunRays", "Enabled", "true"),
                ("Players", "MaxPlayers", "30"),
                ("Players", "PreferredPlayers", "30"),
                ("Players", "RespawnTime", "3"),
                ("Chat", "BubbleChatEnabled", "true"),
                ("Chat", "LoadDefaultChat", "true"),
                ("StarterPlayer", "CameraMaxZoomDistance", "128"),
                ("StarterPlayer", "CharacterUseJumpPower", "false"),
                ("StarterGui", "ScreenOrientation", "enum 4"),
            ],
        );
    }

    #[test]
    fn classic_baseplate_is_studios() {
        let d = builtin(templates::CLASSIC_BASEPLATE_PLACE_ID);
        assert_eq!(d.title, "Classic Baseplate");
        check(&d, COMMON);
        check(
            &d,
            &[
                ("Workspace/Baseplate", "Size", "v3 512 20 512"),
                ("Workspace/Baseplate", "CFrame", "cf 0 -10 0 | 1 0 0 0 1 0 0 0 1"),
                ("Workspace/Baseplate", "Color", "rgb 99 95 98"),
                ("Workspace/Baseplate", "TopSurface", "enum 3"),
                ("Workspace/Baseplate", "BottomSurface", "enum 4"),
                ("Workspace/Terrain", "Decoration", "false"),
                ("Lighting", "Ambient", "rgb 138 138 138"),
                ("Lighting", "OutdoorAmbient", "rgb 128 128 128"),
                ("Lighting", "Brightness", "2"),
                ("Lighting", "TimeOfDay", "\"14:00:00\""),
                ("Lighting", "GeographicLatitude", "41.7333"),
                ("Lighting", "EnvironmentDiffuseScale", "0"),
                ("Players", "MaxPlayers", "12"),
                ("Players", "RespawnTime", "5"),
                ("Chat", "BubbleChatEnabled", "false"),
                ("StarterPlayer", "CharacterUseJumpPower", "true"),
            ],
        );
        let ws = d.workspace().unwrap();
        let names: Vec<_> = d.dom.get_by_ref(ws).unwrap().children().iter().map(|r| d.dom.get_by_ref(*r).unwrap().name.clone()).collect();
        assert_eq!(names, ["Camera", "Baseplate", "Terrain"]);
        let l = d.find_child(d.dom.root_ref(), "Lighting").unwrap();
        assert!(d.dom.get_by_ref(l).unwrap().children().is_empty(), "Classic Baseplate's Lighting has no Sky or effects");
    }

    #[test]
    fn flat_terrain_is_studios() {
        let d = builtin(templates::FLAT_TERRAIN_PLACE_ID);
        assert_eq!(d.title, "Flat Terrain");
        check(&d, COMMON);
        check(
            &d,
            &[
                ("Workspace/Camera", "CFrame", "cf 58.4535 31.6316 -219.4025 | -0.113 0.2674 -0.9569 0 0.9631 0.2691 0.9936 0.0304 -0.1088"),
                ("Workspace/Terrain", "Decoration", "true"),
                ("Workspace/Terrain", "AcquisitionMethod", "enum 2"),
                ("Lighting", "Brightness", "3"),
                ("Lighting", "TimeOfDay", "\"14:30:00\""),
                ("Lighting/Atmosphere", "Density", "0.3"),
                ("Players", "MaxPlayers", "12"),
                ("Players", "PreferredPlayers", "1"),
                ("StarterPlayer", "CameraMaxZoomDistance", "400"),
            ],
        );
        let ws = d.workspace().unwrap();
        let names: Vec<_> = d.dom.get_by_ref(ws).unwrap().children().iter().map(|r| d.dom.get_by_ref(*r).unwrap().name.clone()).collect();
        assert_eq!(names, ["Camera", "Terrain"]);
        // Studio's ground: solid Grass, voxels x/z -256..255, y -14..1.
        let v = rustudio_core::terrain::Voxels::from_dom(&d.dom).unwrap().unwrap();
        assert_eq!(v.bounds(), Some(([-256, -14, -256], [255, 1, 255])));
        assert_eq!(v.count(), 512 * 16 * 512);
        let grass = rustudio_core::terrain::material_index("Grass").unwrap();
        for p in [[-256, -14, -256], [255, 1, 255], [0, 1, 0], [100, -7, -200]] {
            assert_eq!(v.get_raw(p), (grass, 255, 0), "{p:?}");
        }
        assert_eq!(v.get_raw([0, 2, 0]).0, 0);
    }

    #[test]
    fn template_list_is_studios() {
        let names: Vec<_> = templates::measured().into_iter().map(|t| t.name).collect();
        assert_eq!(
            names,
            [
                "Baseplate", "Classic Baseplate", "Flat Terrain", "Platformer", "Laser Tag", "Boneheads", "UGC Homestore", "FPS System",
                "Racing", "Classic Obby", "Village", "Castle", "Suburban", "Pirate Island", "Starting Place", "Modern City"
            ]
        );
        let reply = r#"{"data":[{"gameTemplateType":"Generic","hasTutorials":false,"universe":{"id":28220420,"name":"Baseplate","rootPlaceId":95206881}},
            {"gameTemplateType":"Theme","hasTutorials":false,"universe":{"id":202770430,"name":"Village","rootPlaceId":520390648}},
            {"gameTemplateType":"Gameplay","universe":{"id":5557500170,"name":"Racing","rootPlaceId":16078915506}}]}"#;
        let l = templates::parse_list(reply).unwrap();
        assert_eq!(l, vec![info(95206881), info(520390648), info(16078915506)]);
        assert!(templates::parse_list(r#"{"data":[]}"#).is_err());
        // Only the blank three are built in.
        assert!(templates::new_place(&info(520390648), None).is_err());
    }

    #[test]
    fn template_place_file_opens_named_after_the_template() {
        let bp = builtin(templates::DEFAULT_PLACE_ID);
        let bytes = bp.encode_all(false).unwrap();
        let d = templates::new_place(&info(templates::DEFAULT_PLACE_ID), Some(&bytes)).unwrap();
        assert_eq!(d.title, "Baseplate");
        assert!(d.path.is_none() && d.cloud.is_none() && !d.dirty());
        check(&d, COMMON);

        // The template files as Roblox serves them: Lighting saved before
        // the lighting-style migration (ShadowMap, LightingStyle Realistic,
        // no marks). Studio opens them Soft and marked.
        let mut old = builtin(templates::DEFAULT_PLACE_ID);
        let l = old.find_child(old.dom.root_ref(), "Lighting").unwrap();
        let i = old.dom.get_by_ref_mut(l).unwrap();
        i.properties.remove(&rbx_dom_weak::ustr("Attributes"));
        i.properties.insert(rbx_dom_weak::ustr("LightingStyle"), rbx_dom_weak::types::Variant::Enum(rbx_dom_weak::types::Enum::from_u32(0)));
        let d = templates::new_place(&info(templates::DEFAULT_PLACE_ID), Some(&old.encode_all(false).unwrap())).unwrap();
        check(&d, &[("Lighting", "LightingStyle", "enum 1"), ("Lighting", "Technology", "enum 3")]);
        let l = d.find_child(d.dom.root_ref(), "Lighting").unwrap();
        match d.prop(l, "Attributes") {
            Some(rbx_dom_weak::types::Variant::Attributes(a)) => {
                assert_eq!(a.get("RBX_LightingTechnologyUnifiedMigration"), Some(&rbx_dom_weak::types::Variant::Bool(true)));
                assert_eq!(a.get("RBX_OriginalTechnologyOnFileLoad"), Some(&rbx_dom_weak::types::Variant::Int32(3)));
            }
            other => panic!("Lighting attributes: {other:?}"),
        }
    }

    /// RUSTUDIO_GEN_BUILTIN=<dir of studio-<placeId>.rbxlx dumps> cargo test
    /// generate_builtin_templates -- --ignored: rewrites start_page/builtin.rs.
    #[test]
    #[ignore]
    fn generate_builtin_templates() {
        let dir = std::path::PathBuf::from(std::env::var("RUSTUDIO_GEN_BUILTIN").expect("RUSTUDIO_GEN_BUILTIN"));
        let load = |id: u64| Document::open(&dir.join(format!("studio-{id}.rbxlx"))).unwrap();
        let (base, classic, flat) = (load(95206881), load(6560363541), load(95206192));
        let src = super::studio_diff::generate(&base, &[("CLASSIC_BASEPLATE", &classic), ("FLAT_TERRAIN", &flat)]);
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/src/start_page/builtin.rs"), src).unwrap();
    }

    /// RUSTUDIO_TEMPLATE_WRITE=<dir> cargo test write_builtin_templates --
    /// --ignored: the built-in templates as <placeId>.rbxl (screenshots).
    #[test]
    #[ignore]
    fn write_builtin_templates() {
        let dir = std::path::PathBuf::from(std::env::var("RUSTUDIO_TEMPLATE_WRITE").expect("RUSTUDIO_TEMPLATE_WRITE"));
        for id in [templates::DEFAULT_PLACE_ID, templates::CLASSIC_BASEPLATE_PLACE_ID, templates::FLAT_TERRAIN_PLACE_ID] {
            std::fs::write(dir.join(format!("{id}.rbxl")), builtin(id).encode_all(false).unwrap()).unwrap();
        }
        std::fs::write(dir.join("old-new-place.rbxl"), Document::new_place().encode_all(false).unwrap()).unwrap();
    }

    /// RUSTUDIO_TEMPLATE_DUMP=<Studio's .rbxlx of a template>
    /// RUSTUDIO_TEMPLATE=<name> cargo test studio_template_diff -- --ignored --nocapture
    #[test]
    #[ignore]
    fn studio_template_diff() {
        let path = std::env::var("RUSTUDIO_TEMPLATE_DUMP").expect("RUSTUDIO_TEMPLATE_DUMP");
        let name = std::env::var("RUSTUDIO_TEMPLATE").unwrap_or_else(|_| "Baseplate".into());
        let t = templates::measured().into_iter().find(|t| t.name == name).expect("template name");
        let studio = Document::open(std::path::Path::new(&path)).unwrap();
        // RUSTUDIO_TEMPLATE_OURS=<file>: how rustudio loads that file instead.
        let ours = match std::env::var("RUSTUDIO_TEMPLATE_OURS") {
            Ok(f) => Document::open(std::path::Path::new(&f)).unwrap(),
            Err(_) => templates::new_place(&t, None).unwrap(),
        };
        let (d, n) = super::studio_diff::diff(&studio, &ours, &[]);
        for (p, k, s, o) in &d {
            println!("DIFF {p} . {k}\n     studio {s}\n     ours   {o}");
        }
        println!("{} differences in {n} properties compared", d.len());
        if std::env::var("RUSTUDIO_TEMPLATE_VOXELS").is_ok() {
            for (label, doc) in [("studio", &studio), ("ours", &ours)] {
                let Some(t) = doc.workspace().and_then(|w| doc.find_child(w, "Terrain")) else { continue };
                if let Some(rbx_dom_weak::types::Variant::BinaryString(b)) = doc.prop(t, "SmoothGrid") {
                    for (y, m) in super::studio_diff::voxel_layers(b.as_ref()) {
                        println!("{label} y={y} {m:?}");
                    }
                }
            }
        }
    }
}
