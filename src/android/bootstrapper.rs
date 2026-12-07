//! Full-screen pre-launch bootstrapper for Android.
//!
//! Runs before the Home/Start Page opens so the user sees:
//! 1. GitHub release update check (and in-place APK download + installer launch).
//! 2. First-launch Roblox Studio built-in content download, fast-pathed cleanly
//!    when already cached so offline launches work without internet.
//! 3. Reflection API dump warmup, then a cross-fade into Home/Editor.
//!
//! The screen is Ruppy's home: the isotype springs in with a blink every few
//! seconds, drifting sparkles, a soft ground shadow, friendly one-liners
//! instead of download internals, and real app tips at the bottom.

use std::time::{Duration, Instant};

use egui::{Color32, CornerRadius, FontId, Pos2, Rect, RichText, Stroke, Vec2};
use rustudio_core::i18n::t;
use rustudio_core::studio_content::{self, DownloadUiStatus};

use crate::update::{UpdateStageKind, Updater};

const UPDATE_CHECK_SOFT_TIMEOUT: Duration = Duration::from_secs(5);
const API_LOAD_SOFT_TIMEOUT: Duration = Duration::from_secs(4);
const DONE_SETTLE_DELAY: Duration = Duration::from_millis(180);
/// How long the finished loading screen keeps drawing while it lifts off over
/// the wizard — the hand-off is a rise-and-bloom, not a plain dissolve.
const LEAVE: f32 = 0.62;

/// How fast the meter chases the real progress. Fast enough to feel live, slow
/// enough that a burst of packages reads as one smooth sweep instead of a jump.
const METER_TAU: f32 = 0.22;
#[derive(Debug, Clone, PartialEq, Eq)]
enum Phase {
    CheckingUpdates,
    UpdatePrompt,
    DownloadingUpdate,
    UpdateInstalled,
    UpdateFailed,
    CheckingAssets,
    DownloadingAssets,
    AssetsOffline(String),
    Finalizing(Instant),
    Done,
}

pub struct Bootstrapper {
    phase: Phase,
    started_at: Instant,
    phase_started: Instant,
    continued_offline: bool,
    assets_started: bool,
    /// Smoothed fraction the meter actually draws (see [`Bootstrapper::meter`]).
    shown_frac: f32,
    /// The loading screen's most recent painted frame. Kept only while motion is
    /// on, so the hand-off to the wizard can fade the *real* last screen out
    /// instead of cutting to the wizard between two frames.
    last_paint: Option<(egui::LayerId, Vec<egui::epaint::ClippedShape>)>,
    /// The cross-fade in progress: when it began and the shapes being faded.
    leave: Option<(Instant, Vec<egui::epaint::ClippedShape>)>,
}

impl Default for Bootstrapper {
    fn default() -> Self {
        Self::new()
    }
}

impl Bootstrapper {
    pub fn new() -> Self {
        let now = Instant::now();
        // The boot screen draws before `Editor::frame` ever runs, so pick up the
        // motion preference here too or the entrance would ignore a disabled setting.
        crate::motion::refresh();
        Self {
            phase: Phase::CheckingUpdates,
            started_at: now,
            phase_started: now,
            continued_offline: false,
            assets_started: false,
            shown_frac: 0.0,
            last_paint: None,
            leave: None,
        }
    }

    /// Advance the state machine without drawing anything.
    ///
    /// The startup intro runs the load behind itself on repeat launches, so the
    /// loading screen is only ever seen when it actually needs an answer.
    pub fn tick_background(&mut self, updater: &Updater) {
        if self.phase != Phase::Done {
            self.tick(updater);
        }
    }

    /// True when the bootstrapper is waiting on the user (an update prompt, a
    /// failed update, an offline asset error). The intro must hand over to it
    /// instead of holding the logo forever.
    pub fn needs_answer(&self) -> bool {
        matches!(
            self.phase,
            Phase::UpdatePrompt | Phase::UpdateFailed | Phase::AssetsOffline(_) | Phase::UpdateInstalled
        )
    }

    pub fn is_active(&self) -> bool {
        self.phase != Phase::Done
    }

    pub fn continued_offline(&self) -> bool {
        self.continued_offline
    }

    /// True while the finished loading screen is still fading out over whatever
    /// comes next (the wizard). The caller draws the next screen normally and
    /// then calls [`Bootstrapper::show_leave`] to lay the fading screen on top.
    pub fn is_leaving(&self) -> bool {
        self.leave.is_some()
    }

    /// Lift the last loading frame off over the next screen — the download
    /// screen rises away like a lid while a warm ring blooms out from the
    /// centre, so the download screen dissolving into the wizard reads as
    /// "RForge is starting", not a cut or a plain fade. A no-op unless a
    /// hand-off is in progress. The shapes are painted on a layer above the
    /// wizard. Call once per frame after the next screen has drawn.
    pub fn show_leave(&mut self, ctx: &egui::Context) {
        // Take the hand-off out so the shapes are owned while we paint them;
        // put it back if it is still running. This keeps the borrow checker happy
        // (no assignment to `self.leave` while its contents are borrowed).
        let Some((at, shapes)) = self.leave.take() else { return };
        let dur = if crate::motion::enabled() { LEAVE } else { 0.0 };
        let elapsed = at.elapsed().as_secs_f32();
        if elapsed >= dur {
            return;
        }
        let t = (elapsed / dur.max(0.001)).clamp(0.0, 1.0);
        let screen = ctx.viewport_rect();
        // The screen rises away and eases back: slow start, firm exit.
        let smooth = t * t * (3.0 - 2.0 * t);
        let rise = -0.115 * screen.height() * smooth;
        // Opacity falls late, so the lift reads before the screen departs.
        let a = (1.0 - t).powf(1.45);
        // Collect first, then paint: `ctx.graphics_mut` takes the context lock,
        // so nothing inside it may call back into the context.
        let mut paint: Vec<(egui::Rect, egui::epaint::Shape)> = Vec::with_capacity(shapes.len() + 2);
        for cs in &shapes {
            let mut shape = cs.shape.clone();
            shape.translate(egui::vec2(0.0, rise));
            crate::exit_fx::fade_shape(&mut shape, a);
            let clip = cs.clip_rect.translate(egui::vec2(0.0, rise));
            paint.push((clip, shape));
        }
        // The bloom ring: a warm accent stroke that races out from the middle
        // of the screen and thins as it goes. It sells the reveal that the
        // wizard underneath is opening, not merely fading in.
        let pal = crate::studio_ui::theme::current();
        let ring_t = crate::motion::ease_out(t);
        let max_r = screen.width().hypot(screen.height()) * 0.58;
        let ring_a = (1.0 - t) * (1.0 - t) * 0.62;
        if ring_a > 0.02 {
            let ring = egui::Shape::Circle(egui::epaint::CircleShape::stroke(
                screen.center(),
                (ring_t * max_r).max(1.0),
                egui::Stroke::new((26.0 * (1.0 - t) + 4.0).max(1.0), crate::motion::fade(pal.accent_hero, ring_a)),
            ));
            paint.push((screen, ring));
        }
        let ghost = egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("rforge_boot_leave"));
        ctx.graphics_mut(|g| {
            let list = g.entry(ghost);
            for (clip, shape) in paint {
                list.add(clip, shape);
            }
        });
        ctx.request_repaint();
        self.leave = Some((at, shapes));
    }

    fn enter(&mut self, next: Phase) {
        self.phase = next;
        self.phase_started = Instant::now();
    }

    fn advance_to_assets(&mut self) {
        if studio_content::is_fully_cached() {
            self.enter(Phase::Finalizing(Instant::now()));
            return;
        }
        self.enter(Phase::CheckingAssets);
    }

    fn start_asset_download(&mut self) {
        if !self.assets_started {
            self.assets_started = true;
            if crate::android::jni::network_available().unwrap_or(true) {
                studio_content::spawn_background_install_if_missing();
            } else {
                studio_content::set_offline_error(
                    "No internet connection detected. Connect to Wi-Fi or mobile data to download Roblox Studio's built-in assets (character rigs, player scripts, fonts, and textures) so you can use RForge offline later.",
                );
            }
        }
    }

    /// Drives the bootstrapper state machine and renders the full-screen
    /// Ruppy boot screen. Call before `start_page_ui` while `is_active()` is true.
    pub fn show(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, updater: &mut Updater) {
        self.tick(updater);
        if self.phase == Phase::Done {
            ctx.request_repaint();
            return;
        }

        // Keep animating smoothly while checking, downloading, or finalizing.
        // 60 fps for the sheen sweep and the hero pulse; half that when
        // the user turned Interface animations off, since only the numbers move.
        let frame_ms = if crate::motion::enabled() { 16 } else { 33 };
        ctx.request_repaint_after(Duration::from_millis(frame_ms));

        let snap = updater.snapshot();
        let asset_prog = studio_content::download_progress();
        let pal = crate::studio_ui::theme::current();

        let boot_panel = egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(pal.canvas))
            .show(ui, |ui| {
                let screen = ui.available_rect_before_wrap();
                let elapsed = self.started_at.elapsed().as_secs_f32();
                let boot_t = crate::motion::progress(elapsed, crate::motion::ENTER);
                let anim = crate::motion::enabled();

                // Full-screen canvas: the boot screen owns the whole viewport
                // instead of floating a card in the middle of it. A deep warm
                // falloff gives the panel depth, a vignette closes the edges,
                // and dust motes drift up through it — the screen reads as a
                // lit workshop at rest, not a download manager.
                let painter = ui.painter().clone();
                paint_background(&painter, screen, &pal, elapsed, anim);

                // Responsive hero. Ruppy scales with the viewport so it reads
                // as a splash on a tablet and still fits a small phone. The
                // block is centred against `block_h` so the wordmark, the
                // status line, the meter and the version line always land in
                // the same relationship on every screen size.
                let mark_h = (screen.height() * 0.26).clamp(96.0, 158.0);
                let word_h = (mark_h * 0.20).clamp(16.0, 30.0);
                let col_w = (screen.width() - 56.0).clamp(240.0, 460.0);
                let phase_h = match &self.phase {
                    Phase::UpdatePrompt | Phase::UpdateFailed | Phase::AssetsOffline(_) => 168.0f32,
                    _ => 116.0f32,
                };
                let block_h = mark_h + 14.0 + word_h + 22.0 + 30.0 + phase_h;
                let top_pad = ((screen.height() - block_h - 52.0) * 0.46).max(14.0);
                let hero = Pos2::new(screen.center().x, screen.min.y + top_pad + mark_h * 0.5);

                let busy = matches!(
                    self.phase,
                    Phase::CheckingUpdates
                        | Phase::CheckingAssets
                        | Phase::DownloadingUpdate
                        | Phase::DownloadingAssets
                        | Phase::Finalizing(_)
                );
                // One real radial gradient behind the mark, breathing slowly.
                // Stacked translucent circles used to sit here and read as
                // visible rings on a phone panel; a per-vertex alpha falloff has
                // no banding, so it looks like light rather than a stack of discs.
                let breath = if busy && anim { (elapsed * 1.1).sin() * 0.5 + 0.5 } else { 0.5 };
                crate::motion::radial_glow(
                    &painter,
                    hero,
                    mark_h * (1.55 + breath * 0.16),
                    pal.accent_hero,
                    (0.10 + breath * 0.03) * boot_t,
                );

                let inner = Rect::from_min_size(
                    Pos2::new(screen.center().x - col_w * 0.5, screen.min.y + top_pad),
                    Vec2::new(col_w, (screen.height() - top_pad - 46.0).max(120.0)),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                    ui.set_opacity(boot_t);
                    ui.vertical_centered(|ui| {
                        // Ruppy, alive. The entrance is a spring that overshoots
                        // once; the idle keeps a slow bob and a breath on the X,
                        // and the blink fires on a gentle period — drawn as a
                        // lid sliding over the measured eye holes of the isotype,
                        // so the face closes instead of wiping. A soft ground
                        // shadow counter-pulses against the bob underneath.
                        let enter = crate::motion::spring(boot_t);
                        let (bob_y, stretch, blink) = if anim {
                            let t = elapsed;
                            let bob_y = (t * 1.55).sin() * mark_h * 0.028;
                            let stretch = 1.0 + (t * 1.55).sin() * 0.020;
                            (bob_y, stretch, blink_at(t))
                        } else {
                            (0.0, 1.0, 0.0)
                        };
                        let side = mark_h * enter.max(0.05);
                        let size = Vec2::new(side * (2.0 - stretch).clamp(0.9, 1.1), side * stretch);
                        let (mark_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(mark_h), egui::Sense::hover());
                        let mark_rect = Rect::from_center_size(
                            mark_rect.center() + Vec2::new(0.0, bob_y),
                            size,
                        );
                        let p = ui.painter();
                        if anim {
                            let bob = (elapsed * 1.55).sin();
                            let squash = 1.0 - (bob + 1.0) * 0.5 * 0.16;
                            let rx = mark_h * 0.44 * squash;
                            let ry = mark_h * 0.052 * squash;
                            let cy = mark_rect.max.y + mark_h * 0.135;
                            // Two stacked discs fake a soft-edged shadow: a wide
                            // faint one and a tighter, darker core.
                            for (k, a) in [(1.5f32, 0.20f32), (1.0, 0.36)] {
                                p.add(egui::Shape::convex_polygon(
                                    disc(mark_rect.center().x, cy, rx * k, ry * k),
                                    Color32::from_black_alpha((a * boot_t * 255.0) as u8),
                                    Stroke::NONE,
                                ));
                            }
                        }
                        crate::icons::paint_logo_blink(p, mark_rect, pal.text, blink);

                        // Sparkles orbiting the hero: warm 4-point stars that
                        // rise through their cycle and fade in and out.
                        if anim {
                            paint_sparkles(p, hero + Vec2::new(0.0, bob_y), mark_h, elapsed, boot_t);
                        }

                        // Indeterminate phases get a rotating comet arc around
                        // the mark; once there is a real percentage the meter is
                        // the motion instead, so the ring steps aside.
                        let indeterminate = matches!(
                            self.phase,
                            Phase::CheckingUpdates | Phase::CheckingAssets
                        );
                        if indeterminate && anim {
                            let radius = mark_h * 0.74;
                            let spin = elapsed * 2.1;
                            let steps = 22;
                            let span = std::f32::consts::TAU * 0.34;
                            let width = (mark_h * 0.020).clamp(1.2, 2.4);
                            for s in 0..steps {
                                let f0 = s as f32 / steps as f32;
                                let f1 = (s + 1) as f32 / steps as f32;
                                let a0 = spin + span * f0;
                                let a1 = spin + span * f1;
                                // Head at f1, tail at f0.
                                let a = 0.62 * f1 * f1 * boot_t;
                                p.line_segment(
                                    [
                                        hero + Vec2::new(0.0, bob_y) + Vec2::new(a0.cos(), a0.sin()) * radius,
                                        hero + Vec2::new(0.0, bob_y) + Vec2::new(a1.cos(), a1.sin()) * radius,
                                    ],
                                    Stroke::new(width, crate::motion::fade(pal.accent_hero, a)),
                                );
                            }
                        }

                        ui.add_space(14.0);
                        let (word_rect, _) = ui.allocate_exact_size(
                            Vec2::new(col_w, word_h),
                            egui::Sense::hover(),
                        );
                        crate::icons::paint_wordmark(ui.painter(), word_rect, pal.text);
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("v{}  ·  {}", env!("CARGO_PKG_VERSION"), t("Android Edition")))
                                .font(crate::display::regular(10.0))
                                .color(pal.text_dim),
                        );
                        ui.add_space(16.0);

                        match self.phase.clone() {
                            Phase::CheckingUpdates => {
                                self.meter(ui, None);
                                ui.add_space(10.0);
                                ui.label(RichText::new(t("Waking up…")).font(crate::display::semibold(13.5)).color(pal.text));
                            }
                            Phase::UpdatePrompt => {
                                let fallback = t("new version");
                                let ver = snap.version.as_deref().unwrap_or(fallback.as_ref());
                                ui.label(
                                    RichText::new(format!("{}: {ver}", t("Update available")))
                                        .font(crate::display::semibold(15.0))
                                        .color(pal.text),
                                );
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(t("A newer RForge is ready to install."))
                                        .size(12.0)
                                        .color(pal.text_muted),
                                );
                                ui.add_space(16.0);
                                ui.horizontal(|ui| {
                                    let btn_w = ((ui.available_width() - 10.0) * 0.5).max(110.0);
                                    if primary_button(ui, &t("Update Now"), btn_w).clicked() {
                                        updater.start_install();
                                        self.enter(Phase::DownloadingUpdate);
                                    }
                                    ui.add_space(10.0);
                                    if secondary_button(ui, &t("Skip for Now"), btn_w).clicked() {
                                        updater.skip_update();
                                        self.advance_to_assets();
                                    }
                                });
                            }
                            Phase::DownloadingUpdate => {
                                let frac = (snap.bytes_total > 0)
                                    .then(|| (snap.bytes_done as f32 / snap.bytes_total as f32).clamp(0.0, 1.0));
                                self.meter(ui, frac);
                                ui.add_space(10.0);
                                let ver = snap.version.as_deref().unwrap_or("update");
                                ui.label(
                                    RichText::new(format!("{} {ver}…", t("Getting the latest release")))
                                        .font(crate::display::semibold(13.5))
                                        .color(pal.text),
                                );
                            }
                            Phase::UpdateInstalled => {
                                self.meter(ui, Some(1.0));
                                ui.add_space(10.0);
                                ui.label(
                                    RichText::new(t("Update ready to install"))
                                        .font(crate::display::semibold(14.5))
                                        .color(pal.text),
                                );
                                ui.label(
                                    RichText::new(t("Confirm the Android installer prompt to finish updating."))
                                        .size(11.5)
                                        .color(pal.text_muted),
                                );
                                ui.add_space(12.0);
                                ui.horizontal(|ui| {
                                    let btn_w = ((ui.available_width() - 10.0) * 0.5).max(110.0);
                                    if primary_button(ui, &t("Open Installer"), btn_w).clicked() {
                                        updater.retry_install_prompt();
                                    }
                                    ui.add_space(10.0);
                                    if secondary_button(ui, &t("Continue"), btn_w).clicked() {
                                        self.advance_to_assets();
                                    }
                                });
                            }
                            Phase::UpdateFailed => {
                                let err_fallback = t("Update download failed.");
                                let err = snap.error.as_deref().unwrap_or(err_fallback.as_ref());
                                ui.label(
                                    RichText::new(t("Could not install update"))
                                        .font(crate::display::semibold(15.0))
                                        .color(pal.danger),
                                );
                                ui.add_space(4.0);
                                ui.label(RichText::new(truncate_str(err, 110)).size(11.5).color(pal.text_muted));
                                ui.add_space(14.0);
                                ui.horizontal(|ui| {
                                    let btn_w = ((ui.available_width() - 10.0) * 0.5).max(110.0);
                                    if primary_button(ui, &t("Retry"), btn_w).clicked() {
                                        updater.start_install();
                                        self.enter(Phase::DownloadingUpdate);
                                    }
                                    ui.add_space(10.0);
                                    if secondary_button(ui, &t("Continue"), btn_w).clicked() {
                                        self.advance_to_assets();
                                    }
                                });
                            }
                            Phase::CheckingAssets => {
                                self.meter(ui, None);
                                ui.add_space(10.0);
                                ui.label(
                                    RichText::new(t("Setting things up…"))
                                        .font(crate::display::semibold(13.5))
                                        .color(pal.text),
                                );
                            }
                            Phase::DownloadingAssets => {
                                let byte_f = (asset_prog.bytes_total > 0).then(|| {
                                    (asset_prog.bytes_done as f32 / asset_prog.bytes_total as f32)
                                        .clamp(0.0, 1.0)
                                });
                                let frac = if asset_prog.packages_total > 0 {
                                    let pkg_f = asset_prog.packages_done as f32
                                        / asset_prog.packages_total as f32;
                                    Some((pkg_f.max(byte_f.unwrap_or(0.0) * 0.95)).clamp(0.03, 0.99))
                                } else {
                                    byte_f.map(|f| f.clamp(0.03, 0.99))
                                };
                                self.meter(ui, frac);
                                ui.add_space(10.0);
                                ui.label(
                                    RichText::new(t("Setting up your creative space…"))
                                        .font(crate::display::semibold(13.5))
                                        .color(pal.text),
                                );
                            }
                            Phase::AssetsOffline(err) => {
                                ui.label(
                                    RichText::new(t("One-time setup needs a connection"))
                                        .font(crate::display::semibold(14.5))
                                        .color(pal.output_warn),
                                );
                                ui.add_space(4.0);
                                ui.label(RichText::new(truncate_str(&err, 130)).size(11.5).color(pal.text_muted));
                                ui.add_space(14.0);
                                ui.horizontal(|ui| {
                                    let btn_w = ((ui.available_width() - 10.0) * 0.5).max(110.0);
                                    if primary_button(ui, &t("Retry Download"), btn_w).clicked() {
                                        self.assets_started = true;
                                        studio_content::retry_background_install();
                                        self.enter(Phase::DownloadingAssets);
                                    }
                                    ui.add_space(10.0);
                                    if secondary_button(ui, &t("Continue Offline"), btn_w).clicked() {
                                        self.continued_offline = true;
                                        self.enter(Phase::Finalizing(Instant::now()));
                                    }
                                });
                            }
                            Phase::Finalizing(_) => {
                                self.meter(ui, Some(1.0));
                                ui.add_space(10.0);
                                ui.label(RichText::new(t("Opening RForge…")).font(crate::display::semibold(13.5)).color(pal.text));
                                ui.label(
                                    RichText::new(t("Everything is ready"))
                                        .size(11.5)
                                        .color(pal.text_muted),
                                );
                            }
                            Phase::Done => {}
                        }
                    });
                });

                // The tip strip: a hairline and one friendly line at the very
                // bottom. It rotates every few seconds with a soft fade. Real,
                // checkable tips about the app — never marketing copy.
                paint_tip_strip(&painter, screen, &pal, elapsed, anim, boot_t);
            });

        // Keep the real painted frame so the hand-off can fade it out over the
        // wizard. Only the Finalizing phase leads to Done, so capturing there is
        // enough and costs nothing during the rest of the load.
        if crate::motion::enabled() && matches!(self.phase, Phase::Finalizing(_)) {
            let layer = boot_panel.response.layer_id;
            let shapes = ctx.graphics(|g| {
                g.get(layer).map(|l| l.all_entries().cloned().collect()).unwrap_or_default()
            });
            self.last_paint = Some((layer, shapes));
        }
    }

    /// Draws the boot progress meter, chasing the real fraction instead of
    /// snapping to it. Download counters arrive in bursts, so a raw bar would
    /// visibly jump; an exponential chase turns those bursts into one smooth
    /// sweep. With Interface animations off it draws the exact value at once.
    fn meter(&mut self, ui: &mut egui::Ui, target: Option<f32>) {
        let elapsed = self.started_at.elapsed().as_secs_f32();
        let shown = match target {
            Some(f) => {
                let f = f.clamp(0.0, 1.0);
                if crate::motion::enabled() {
                    let dt = ui.input(|i| i.stable_dt).clamp(0.0, 0.1);
                    self.shown_frac = crate::motion::chase(self.shown_frac, f, dt, METER_TAU);
                } else {
                    self.shown_frac = f;
                }
                Some(self.shown_frac)
            }
            // Indeterminate: nothing to chase, and the next real download
            // should start its sweep from zero.
            None => {
                self.shown_frac = 0.0;
                None
            }
        };
        paint_meter(ui, shown, elapsed);
    }

    fn tick(&mut self, updater: &Updater) {
        let snap = updater.snapshot();
        match &self.phase {
            Phase::CheckingUpdates => {
                let offline = !crate::android::jni::network_available().unwrap_or(true);
                if offline || updater.is_snoozed() {
                    self.advance_to_assets();
                    return;
                }
                match snap.stage {
                    UpdateStageKind::Available => self.enter(Phase::UpdatePrompt),
                    UpdateStageKind::Downloading => self.enter(Phase::DownloadingUpdate),
                    UpdateStageKind::Installed => self.enter(Phase::UpdateInstalled),
                    UpdateStageKind::Failed => self.enter(Phase::UpdateFailed),
                    UpdateStageKind::Current => self.advance_to_assets(),
                    UpdateStageKind::Checking => {
                        if self.phase_started.elapsed() >= UPDATE_CHECK_SOFT_TIMEOUT {
                            self.advance_to_assets();
                        }
                    }
                }
            }
            Phase::UpdatePrompt => match snap.stage {
                UpdateStageKind::Downloading => self.enter(Phase::DownloadingUpdate),
                UpdateStageKind::Installed => self.enter(Phase::UpdateInstalled),
                UpdateStageKind::Failed => self.enter(Phase::UpdateFailed),
                UpdateStageKind::Current => self.advance_to_assets(),
                _ => {}
            },
            Phase::DownloadingUpdate => match snap.stage {
                UpdateStageKind::Installed => self.enter(Phase::UpdateInstalled),
                UpdateStageKind::Failed => self.enter(Phase::UpdateFailed),
                UpdateStageKind::Current => self.advance_to_assets(),
                _ => {}
            },
            Phase::UpdateInstalled | Phase::UpdateFailed => {}
            Phase::CheckingAssets => {
                if studio_content::is_fully_cached() {
                    self.enter(Phase::Finalizing(Instant::now()));
                    return;
                }
                self.start_asset_download();
                self.enter(Phase::DownloadingAssets);
            }
            Phase::DownloadingAssets => {
                if studio_content::is_fully_cached() {
                    self.enter(Phase::Finalizing(Instant::now()));
                    return;
                }
                match studio_content::download_ui_status() {
                    DownloadUiStatus::Ready => self.enter(Phase::Finalizing(Instant::now())),
                    DownloadUiStatus::OfflineError(err) => self.enter(Phase::AssetsOffline(err)),
                    DownloadUiStatus::Idle => {
                        // Download thread finished or was disabled by env var.
                        if self.phase_started.elapsed() >= Duration::from_secs(2) {
                            self.enter(Phase::Finalizing(Instant::now()));
                        }
                    }
                    DownloadUiStatus::Downloading(_) => {}
                }
            }
            Phase::AssetsOffline(_) => {
                if studio_content::is_fully_cached() || matches!(studio_content::download_ui_status(), DownloadUiStatus::Ready) {
                    self.enter(Phase::Finalizing(Instant::now()));
                }
            }
            Phase::Finalizing(entered) => {
                let api_ready = rustudio_core::api::is_loaded();
                let elapsed = entered.elapsed();
                if (api_ready && elapsed >= DONE_SETTLE_DELAY) || elapsed >= API_LOAD_SOFT_TIMEOUT {
                    // Hand off with a cross-fade: keep the last painted loading
                    // frame and fade it out over the wizard instead of cutting.
                    if crate::motion::enabled() {
                        if let Some((_, shapes)) = self.last_paint.take() {
                            self.leave = Some((Instant::now(), shapes));
                        }
                    }
                    self.enter(Phase::Done);
                }
            }
            Phase::Done => {}
        }
    }
}

/// The boot download meter: a pill track with a glossy fill, diagonal flow
/// The boot progress meter: a quiet, slim line. A dark recessed track, a
/// two-tone gradient fill with a single soft sheen sweep, no glow plugs, no
/// stripes — the bar stays out of the way and the number stays legible.
///
/// `fraction == None` means "working, amount unknown", which gets a small
/// travelling pill with the same treatment. With Interface animations off it
/// draws the exact value at once and nothing decorative.
fn paint_meter(ui: &mut egui::Ui, fraction: Option<f32>, time: f32) {
    let pal = crate::studio_ui::theme::current();
    let anim = crate::motion::enabled();
    let w = ui.available_width().max(200.0);
    let bar_h = 8.0f32;
    let head_h = 22.0f32;
    let (block, _) = ui.allocate_exact_size(Vec2::new(w, head_h + bar_h), egui::Sense::hover());
    let rect = Rect::from_min_size(
        Pos2::new(block.min.x, block.min.y + head_h),
        Vec2::new(w, bar_h),
    );
    let radius = CornerRadius::same(4);
    let p = ui.painter().clone();

    // Recessed track: darker than the surroundings so the fill reads as
    // light lying in a slot, not a slab on top of the screen.
    let track = crate::motion::mix(pal.slider_track, Color32::BLACK, 0.30);
    p.rect_filled(rect, radius, track);
    p.rect_stroke(
        rect,
        radius,
        Stroke::new(1.0, crate::motion::fade(pal.border, 0.65)),
        egui::StrokeKind::Inside,
    );

    let gradient_fill = |p: &egui::Painter, r: Rect, strength: f32| {
        // Two stops, accent to accent_hover, left to right, so the head of
        // the fill is always the brighter edge without a separate glow.
        let a = crate::motion::mix(pal.accent, Color32::BLACK, 0.06);
        let b = crate::motion::mix(pal.accent_hover, Color32::WHITE, 0.05);
        crate::motion::gradient(p, r, a, b, true);
        // A whisper of light along the top inner edge for depth.
        let hi = Rect::from_min_size(r.min, Vec2::new(r.width(), r.height() * 0.42));
        p.rect_filled(hi, CornerRadius::same(4), crate::motion::fade(Color32::WHITE, 0.07 * strength));
    };

    let fill = match fraction {
        Some(f) => {
            let fw = (rect.width() * f.clamp(0.0, 1.0)).max(bar_h);
            Some(Rect::from_min_size(rect.min, Vec2::new(fw.min(rect.width()), bar_h)))
        }
        None => {
            let bw = rect.width() * 0.24;
            let travel = (rect.width() - bw).max(0.0);
            // Ping-pong with a smoothstep so the pill slows at each end.
            let eased = if anim { crate::motion::pingpong(time, 0.7) } else { 0.5 };
            Some(Rect::from_min_size(
                Pos2::new(rect.left() + travel * eased, rect.top()),
                Vec2::new(bw, bar_h),
            ))
        }
    };

    if let Some(fill) = fill {
        // Clip the gradient fill itself (egui gradients paint the whole rect),
        // keeping the rounded silhouette clean.
        let clipped = p.with_clip_rect(fill);
        gradient_fill(&clipped, fill, 1.0);

        if anim {
            // A single soft sheen travels the fill every couple of seconds.
            // One band, no stripes, never stronger than a candle.
            let inner = p.with_clip_rect(fill);
            let period = 2.6f32;
            let ph = (time % period) / period;
            let band_w = rect.width() * 0.18;
            let cx = fill.min.x - band_w + (fill.width() + band_w * 2.0) * crate::motion::ease_out(ph);
            let band = Rect::from_center_size(
                Pos2::new(cx, fill.center().y),
                Vec2::new(band_w, fill.height() + 1.0),
            );
            inner.rect_filled(band, egui::CornerRadius::same(4), crate::motion::fade(Color32::WHITE, 0.10));
        }
    }

    if let Some(f) = fraction {
        // The number, quiet and right-aligned above the bar.
        p.text(
            Pos2::new(block.max.x, block.min.y),
            egui::Align2::RIGHT_TOP,
            format!("{:.0}%", (f * 100.0).clamp(0.0, 100.0)),
            FontId::monospace(11.0),
            pal.text_dim,
        );
    }
}

fn primary_button(ui: &mut egui::Ui, label: &str, width: f32) -> egui::Response {
    let pal = crate::studio_ui::theme::current();
    let btn = egui::Button::new(RichText::new(label).size(13.0).strong().color(pal.text_on_accent))
        .fill(pal.accent_hero)
        .corner_radius(CornerRadius::same(12))
        .min_size(Vec2::new(width, 40.0));
    let resp = ui.add(btn);
    if resp.hovered() {
        ui.painter().rect_filled(
            resp.rect,
            CornerRadius::same(12),
            Color32::from_rgba_unmultiplied(pal.accent_hover.r(), pal.accent_hover.g(), pal.accent_hover.b(), 30),
        );
    }
    resp
}

fn secondary_button(ui: &mut egui::Ui, label: &str, width: f32) -> egui::Response {
    let pal = crate::studio_ui::theme::current();
    let btn = egui::Button::new(RichText::new(label).size(13.0).color(pal.text))
        .fill(pal.pill_bg)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(12))
        .min_size(Vec2::new(width, 40.0));
    ui.add(btn)
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

/// A 26-gon disc, for soft ellipses (the ground shadow under Ruppy).
fn disc(cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<Pos2> {
    (0..26)
        .map(|i| {
            let a = i as f32 / 26.0 * std::f32::consts::TAU;
            Pos2::new(cx + a.cos() * rx, cy + a.sin() * ry)
        })
        .collect()
}

/// Deterministic hash of a particle index, 0..1.
fn seeded(i: u32, salt: u32) -> f32 {
    let mut x = i.wrapping_mul(2654435761).wrapping_add(salt.wrapping_mul(40503));
    x ^= x >> 16;
    x = x.wrapping_mul(2246822519);
    x ^= x >> 13;
    (x & 0xffffff) as f32 / 0xffffff as f32
}

/// The blink: 0 eyes open, 1 lids closed. One gentle 360 ms close every ~4.7
/// seconds; the sin^1.35 profile eases in and out so it reads as a lid, not
/// a switch.
fn blink_at(t: f32) -> f32 {
    const PERIOD: f32 = 4.7;
    const DUR: f32 = 0.36;
    let bt = t.rem_euclid(PERIOD);
    if bt >= DUR {
        return 0.0;
    }
    let x = bt / DUR;
    (x * std::f32::consts::PI).sin().powf(1.35)
}

/// The workshop at rest: a deep falling gradient, a vignette that closes the
/// corners, and slow dust motes drifting up through the light.
/// The boot screen's painted background (canvas falloff, warmth pooling low,
/// vignette, rising dust motes). Shared with the first-launch wizard so the
/// download screen and the onboarding that follows it read as one surface.
pub(crate) fn paint_background(p: &egui::Painter, screen: Rect, pal: &crate::studio_ui::theme::ThemePalette, elapsed: f32, anim: bool) {
    let canvas = pal.canvas;
    let floor = crate::motion::mix(canvas, Color32::BLACK, if pal.is_light { 0.04 } else { 0.40 });
    let crown = crate::motion::mix(canvas, Color32::BLACK, if pal.is_light { 0.02 } else { 0.24 });
    // Overall vertical falloff.
    crate::motion::gradient(p, screen, crown, floor, false);
    // Warmth pooling low, under the hero: the brand's cream key light.
    let warm = crate::motion::mix(canvas, pal.accent_hero, if pal.is_light { 0.05 } else { 0.16 });
    let glow_rect = Rect::from_min_size(
        Pos2::new(screen.min.x, screen.min.y + screen.height() * 0.30),
        Vec2::new(screen.width(), screen.height() * 0.70),
    );
    crate::motion::gradient(p, glow_rect, Color32::TRANSPARENT, warm, false);
    // Vignette: dark corners, soft edges, painted as four alpha strips.
    let edge = if pal.is_light { 40 } else { 96 };
    let top = Rect::from_min_size(screen.min, Vec2::new(screen.width(), screen.height() * 0.16));
    crate::motion::gradient(p, top, Color32::from_black_alpha(edge), Color32::TRANSPARENT, false);
    let bottom = Rect::from_min_size(
        Pos2::new(screen.min.x, screen.max.y - screen.height() * 0.18),
        Vec2::new(screen.width(), screen.height() * 0.18),
    );
    crate::motion::gradient(p, bottom, Color32::TRANSPARENT, Color32::from_black_alpha(edge), false);
    if !anim {
        return;
    }
    // Dust motes: 22 slow specks rising through the glow.
    for i in 0..22u32 {
        let fx = seeded(i, 11);
        let fy = seeded(i, 23);
        let speed = 0.010 + seeded(i, 37) * 0.012;
        let cycle = (fy + elapsed * speed).fract();
        let y = screen.max.y - cycle * screen.height();
        let sway = (elapsed * 0.5 + i as f32 * 1.7).sin() * 18.0;
        let x = screen.min.x + fx * screen.width() + sway;
        let size = 0.8 + seeded(i, 51) * 1.9;
        let alpha = (cycle * std::f32::consts::PI).sin() * (0.05 + seeded(i, 67) * 0.07);
        p.circle_filled(Pos2::new(x, y), size, Color32::from_rgba_unmultiplied(255, 244, 226, (alpha * 255.0) as u8));
    }
}

/// Warm 4-point stars rising and fading around the hero: two crossed convex
/// diamonds each, deterministic from the seed so they never pop.
fn paint_sparkles(p: &egui::Painter, center: Pos2, mark_h: f32, elapsed: f32, alpha_mul: f32) {
    const STAR: egui::Color32 = Color32::from_rgb(255, 238, 205);
    for i in 0..12u32 {
        let fx = seeded(i, 101);
        let fy = seeded(i, 113);
        let speed = 0.14 + seeded(i, 127) * 0.16;
        let cycle = (fy + elapsed * speed).fract();
        let y = center.y + (0.5 - cycle) * mark_h * 1.6;
        let sway = (elapsed * 0.8 + i as f32 * 2.3).sin() * mark_h * 0.07;
        let x = center.x + (fx - 0.5) * mark_h * 2.3 + sway;
        let size = mark_h * (0.018 + seeded(i, 149) * 0.030) * (0.7 + 0.6 * (cycle * std::f32::consts::PI).sin());
        let alpha = (cycle * std::f32::consts::PI).sin().powf(1.4) * 0.62 * alpha_mul;
        if alpha <= 0.02 || size <= 0.5 {
            continue;
        }
        let fill = crate::motion::fade(STAR, alpha);
        let r = size;
        let thin = size * 0.30;
        // Vertical plate.
        p.add(egui::Shape::convex_polygon(
            vec![
                Pos2::new(x, y - r),
                Pos2::new(x + thin, y),
                Pos2::new(x, y + r),
                Pos2::new(x - thin, y),
            ],
            fill,
            Stroke::NONE,
        ));
        // Horizontal plate.
        p.add(egui::Shape::convex_polygon(
            vec![
                Pos2::new(x - r * 0.55, y),
                Pos2::new(x, y - thin),
                Pos2::new(x + r * 0.55, y),
                Pos2::new(x, y + thin),
            ],
            fill,
            Stroke::NONE,
        ));
    }
}

/// One hairline and one friendly line pinned to the very bottom of the
/// screen. Neighbours fade through each other every few seconds. These are
/// real, checkable tips about the app — never marketing.
fn paint_tip_strip(p: &egui::Painter, screen: Rect, pal: &crate::studio_ui::theme::ThemePalette, elapsed: f32, anim: bool, alpha_mul: f32) {
    const TIPS: [&str; 8] = [
        "Tip: press F with a part selected to frame it.",
        "Tip: Ctrl+S saves your place at any time.",
        "Tip: Ctrl+Z undoes anything — even a delete.",
        "Tip: search the Explorer to find anything fast.",
        "Tip: press Play to try your place at any time.",
        "Tip: replay the welcome tour from Settings whenever you want.",
        "Tip: pick up where you left off from Recents.",
        "Tip: autosave has your back — Ctrl+S is always there too.",
    ];
    let strip_h = 44.0f32;
    let y0 = screen.max.y - strip_h;
    p.rect_filled(
        Rect::from_min_size(Pos2::new(screen.min.x + 20.0, y0), Vec2::new(screen.width() - 40.0, 1.0)),
        egui::CornerRadius::same(0),
        crate::motion::fade(pal.border, 0.85 * alpha_mul),
    );
    let (text, alpha) = if anim {
        const PERIOD: f32 = 6.0;
        let idx = (elapsed / PERIOD) as usize % TIPS.len();
        let local = elapsed.rem_euclid(PERIOD);
        let smooth = |edge0: f32, edge1: f32, x: f32| {
            let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let a = smooth(0.0, 0.45, local) * (1.0 - smooth(PERIOD - 0.55, PERIOD, local));
        (TIPS[idx], a)
    } else {
        (TIPS[0], 1.0)
    };
    p.text(
        Pos2::new(screen.center().x, y0 + strip_h * 0.56),
        egui::Align2::CENTER_CENTER,
        t(text),
        crate::display::regular(11.5),
        crate::motion::fade(pal.text_muted, (0.35 + 0.65 * alpha) * alpha_mul),
    );
}

