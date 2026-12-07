//! First-launch setup: Ruppy's guided tour, four steps over the boot screen.
//!
//! Shown once, after the Bootstrapper has finished downloading assets and
//! sharing its exact painted background — the two screens read as one
//! continuous surface, and the hand-off between them is a rise-and-bloom, not
//! a cut. Everything else about the tour is Ruppy: the illustrations greet,
//! demonstrate and celebrate, with a speech bubble per step (the text types
//! itself in) and spring-and-slide choreography on every **Next**.
//!
//! 1. **Appearance** — the app's theme. Each card previews the *layout* in that
//!    palette, not just four colour dots, so the difference is legible at a
//!    glance. Applies immediately, wizard included.
//! 2. **Display** — interface size. The diagram is a device outline whose mock
//!    interface resizes live with the slider.
//! 3. **Controls** — the on-screen pointer, demonstrated on the diagram.
//! 4. **Account** — sign in to Roblox, or continue offline.
//!
//! **Back** / **Next** walk the steps (each Next is a full page turn with its
//! own spring choreography and a spark-burst on the button), **Skip setup**
//! leaves at any point, and finishing plays a short launch flourish — Ruppy
//! accompanying RForge's start — before the Start Page opens. Completing or
//! skipping persists `welcome_done`, so later launches go straight there.
//!
//! ## Cost
//!
//! Everything is painter arithmetic plus six pre-embedded illustration PNGs
//! (uploaded once, then plain textured quads). Transitions ask for full-rate
//! frames only while they are travelling; the two ambient diagrams ask for
//! 30 fps and only while their own step is on screen. With **Interface
//! animations off** it draws one pose and stops.

use std::time::Instant;

use egui::{CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use rustudio_core::i18n::t;
use rustudio_core::rustudio_settings as rs;

use crate::motion;
use crate::studio_ui::theme::{self, ThemePalette};

/// How long the step cross-fade takes.
const PAGE_SECS: f32 = 0.30;
/// Seconds of launch flourish between "Finish" and the Start Page.
const LAUNCH_SECS: f32 = 1.05;
/// Indices into [`ruppy_textures`].
const R_WELCOME: usize = 0;
const R_CONFIGURATION: usize = 1;
const R_VERIFICATION: usize = 2;
const R_READY: usize = 3;
const R_NAVIGATION: usize = 4;
const R_LAUNCH: usize = 5;
const STEPS: usize = 4;
/// Ambient diagram cadence. A slow demo does not need 60 fps, and this is the
/// difference between the wizard costing a full frame budget and half of one.
const AMBIENT_MS: u64 = 33;
/// Below this width the step rail moves from the side to a row under the header.
const WIDE: f32 = 760.0;

/// What the wizard needs to know about the Roblox session. Passed in rather
/// than read here so the wizard stays independent of the account module.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AccountStatus {
    pub signed_in: bool,
    /// A sign-in or session check is in flight.
    pub busy: bool,
    /// The account dialog is open on top of the wizard.
    pub dialog_open: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WelcomeAction {
    None,
    Finished,
    /// Open the Roblox account dialog. The wizard stays on its last step, so
    /// signing in returns here instead of dropping the person into the editor.
    SignIn,
}

/// One built-in theme offered on step 1.
struct ThemeChoice {
    id: &'static str,
    label: &'static str,
    palette: ThemePalette,
    /// Shown as a badge on the recommended entry.
    default: bool,
}

/// The themes the wizard offers, from the same list Settings uses.
///
/// `Dark` is deliberately absent: it is a near-duplicate of Creator for someone
/// choosing a look for the first time, and four clear options read better than
/// five overlapping ones. It stays available in Settings → Themes.
fn theme_choices() -> Vec<ThemeChoice> {
    theme::builtin_chooser_ids()
        .into_iter()
        .enumerate()
        .map(|(i, id)| {
            let (label, palette) = match id {
                "studio" => ("Studio", theme::studio_palette()),
                "light" => ("Light", theme::light_palette()),
                "christmas" => ("Christmas", theme::christmas_palette()),
                _ => ("Creator", theme::creator_palette()),
            };
            ThemeChoice { id, label, palette, default: i == 0 }
        })
        .collect()
}

pub struct Welcome {
    active: bool,
    page: usize,
    opened_at: Instant,
    /// When the current step appeared, for the spring "page turn" between steps.
    page_at: Instant,
    /// +1 when moving forward, -1 when moving back (slide direction).
    dir: f32,
    /// Step 2 draft: `None` means Auto (let the display DPI decide).
    scale_auto: bool,
    scale_pct: f32,
    /// Last theme generation seen, so the wizard's own widgets follow the choice.
    theme_gen: u64,
    /// Smoothed progress-bar fill.
    progress: f32,
    /// The six Ruppy illustrations, uploaded on first paint. Cheap to clone
    /// (`TextureHandle` is a refcount).
    ruppy: Option<[egui::TextureHandle; 6]>,
    /// Some while the launch flourish after "Finish" is playing.
    launch_at: Option<Instant>,
    /// Some while the spark-burst on the Next/Finish button is travelling.
    burst_at: Option<Instant>,
}

impl Default for Welcome {
    fn default() -> Self {
        Self::start()
    }
}

impl Welcome {
    /// Builds the wizard. Inert once it has been completed or skipped.
    pub fn start() -> Self {
        let now = Instant::now();
        let saved = rs::ui_scale();
        Self {
            active: !rs::welcome_done(),
            page: 0,
            opened_at: now,
            page_at: now,
            dir: 1.0,
            scale_auto: saved.is_none(),
            scale_pct: saved.map(|s| s * 100.0).unwrap_or(100.0),
            theme_gen: theme::generation(),
            progress: 0.0,
            ruppy: None,
            launch_at: None,
            burst_at: None,
        }
    }

    /// A wizard that never shows (tests, harnesses, forced runs).
    pub fn hidden() -> Self {
        let mut w = Self::start();
        w.active = false;
        w
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Writes the step-2 draft. The other steps already applied live.
    fn commit_scale(&self) {
        rs::set_ui_scale(if self.scale_auto {
            None
        } else {
            Some(self.scale_pct / 100.0)
        });
    }

    fn finish(&mut self) -> WelcomeAction {
        self.commit_scale();
        rs::set_welcome_done(true);
        self.active = false;
        WelcomeAction::Finished
    }

    /// The "Finish" path plays a short launch flourish first: Ruppy catches the
    /// rocket alongside RForge's start, then the Start Page opens. With
    /// Interface animations off the overlay's first frame resolves straight to
    /// [`Welcome::finish`].
    fn begin_launch(&mut self) {
        self.launch_at = Some(Instant::now());
    }

    /// The six Ruppy illustrations, uploaded once and kept for the process.
    fn ruppy_textures(&mut self, ctx: &egui::Context) -> [egui::TextureHandle; 6] {
        if let Some(t) = &self.ruppy {
            return t.clone();
        }
        const BYTES: [&[u8]; 6] = [
            include_bytes!("../assets/ruppy/ruppy_welcome.png"),
            include_bytes!("../assets/ruppy/ruppy_configuration.png"),
            include_bytes!("../assets/ruppy/ruppy_verification.png"),
            include_bytes!("../assets/ruppy/ruppy_ready.png"),
            include_bytes!("../assets/ruppy/ruppy_navigation.png"),
            include_bytes!("../assets/ruppy/ruppy_launch.png"),
        ];
        let textures: Vec<egui::TextureHandle> = BYTES
            .iter()
            .enumerate()
            .map(|(i, bytes)| {
                let decoded = image::load_from_memory(bytes)
                    .expect("embedded Ruppy illustration must decode")
                    .to_rgba8();
                let size = [decoded.width() as usize, decoded.height() as usize];
                let ci = egui::ColorImage::from_rgba_unmultiplied(size, decoded.as_raw());
                ctx.load_texture(format!("ruppy_{i}"), ci, egui::TextureOptions::LINEAR)
            })
            .collect();
        let arr: [egui::TextureHandle; 6] = match textures.try_into() {
            Ok(arr) => arr,
            Err(_) => panic!("six illustrations"),
        };
        self.ruppy = Some(arr.clone());
        arr
    }

    fn go(&mut self, page: usize) {
        self.commit_scale();
        self.dir = if page > self.page { 1.0 } else { -1.0 };
        self.page = page.min(STEPS - 1);
        self.page_at = Instant::now();
    }

    /// Renders the full-screen setup. Returns [`WelcomeAction::Finished`] once
    /// the person finishes or skips it, or [`WelcomeAction::SignIn`] when they
    /// ask for the account dialog.
    ///
    /// `account` is the live session state, so the last step can turn into a
    /// confirmation as soon as the login completes.
    pub fn show(&mut self, ctx: &egui::Context, account: AccountStatus) -> WelcomeAction {
        if !self.active {
            return WelcomeAction::None;
        }

        // The wizard previews the theme with its own widgets too, not just its
        // painted diagrams: egui's Style is separate from the palette, so it has
        // to be re-applied whenever the active theme changes.
        let gen = theme::generation();
        if gen != self.theme_gen {
            self.theme_gen = gen;
            theme::apply_to_egui(ctx);
        }

        let pal = theme::current();
        let screen = ctx.viewport_rect();
        let anim = motion::enabled();
        let open_elapsed = self.opened_at.elapsed().as_secs_f32();
        let enter = motion::progress(open_elapsed, motion::ENTER);
        let page_t = motion::progress(self.page_at.elapsed().as_secs_f32(), PAGE_SECS);
        let mut action = WelcomeAction::None;

        // Ruppy is the guide, on every step: loaded once and shared.
        let ruppy = self.ruppy_textures(ctx);

        // The launch flourish after "Finish": Ruppy catches the rocket for a
        // beat, then this returns `Finished` and the Start Page opens under
        // it. Input is swallowed by the blocker as everywhere else.
        if let Some(at) = self.launch_at {
            let elapsed = at.elapsed().as_secs_f32();
            let lt = if anim { (elapsed / LAUNCH_SECS).clamp(0.0, 1.0) } else { 1.0 };
            if lt >= 1.0 {
                self.launch_at = None;
                self.burst_at = None;
                return self.finish();
            }
            let order = if account.dialog_open { egui::Order::Middle } else { egui::Order::Foreground };
            egui::Area::new(egui::Id::new("rforge_welcome_launch"))
                .order(order)
                .fixed_pos(screen.min)
                .constrain_to(screen)
                .show(ctx, |ui| {
                    ui.set_min_size(screen.size());
                    ui.set_max_size(screen.size());
                    let _ = ui.interact(screen, ui.id().with("blocker"), Sense::click_and_drag());
                    let p = ui.painter().clone();
                    crate::android::bootstrapper::paint_background(&p, screen, &pal, open_elapsed + 40.0, anim);
                    // A warm core that keeps blooming through the beat.
                    let glow_r = screen.width().min(screen.height()) * (0.40 + 0.34 * lt);
                    motion::radial_glow(&p, screen.center(), glow_r, pal.accent_hero, 0.34);
                    // Ruppy, springing up to meet the start of it all.
                    let spring_t = (lt / 0.62).clamp(0.0, 1.0);
                    let scale = 0.52 + 0.48 * motion::spring(spring_t);
                    let rise = (1.0 - motion::ease_out(spring_t)) * 64.0;
                    let img_h = screen.height().clamp(300.0, 560.0) * 0.62;
                    paint_ruppy(
                        &p,
                        &ruppy[R_LAUNCH],
                        Pos2::new(screen.center().x, screen.center().y - screen.height() * 0.075 + rise),
                        Vec2::splat(img_h),
                        scale,
                        (lt / 0.18).clamp(0.0, 1.0),
                    );
                    // Thirteen sparks on a golden-angle spiral, travelling out
                    // and fading — the same "RForge has started" signal the
                    // boot screen sent, answered.
                    let spark_t = motion::ease_out(((lt - 0.08) / 0.72).clamp(0.0, 1.0));
                    for i in 0..13u32 {
                        let golden = i as f32 * 2.39996 + 0.7;
                        let dist = (0.16 + (i as f32 * 0.618) % 1.0) * spark_t * screen.height() * 0.42;
                        let dir = Vec2::new(golden.cos(), golden.sin());
                        let from = screen.center() + dir * dist * 0.55;
                        let to = screen.center() + dir * dist;
                        let a = (1.0 - spark_t).max(0.0) * 0.85;
                        if a > 0.02 {
                            p.line_segment(
                                [from, to],
                                Stroke::new(2.0, motion::fade(if i % 3 == 0 { pal.text } else { pal.accent_hero }, a)),
                            );
                        }
                    }
                    // The line under it all.
                    let text_t = motion::ease_out(((lt - 0.30) / 0.42).clamp(0.0, 1.0));
                    if text_t > 0.0 {
                        p.text(
                            Pos2::new(screen.center().x, screen.max.y - screen.height() * 0.155),
                            egui::Align2::CENTER_CENTER,
                            t("Let's build!"),
                            crate::display::extrabold(30.0),
                            motion::fade(pal.text, text_t),
                        );
                    }
                });
            ctx.request_repaint();
            return WelcomeAction::None;
        }

        let dt = ctx.input(|i| i.stable_dt).clamp(0.0, 0.05);
        let target = self.page as f32 / (STEPS - 1) as f32;
        self.progress = motion::chase(self.progress, target, dt, 0.07);

        // Frames: full rate only while something is travelling. The two diagram
        // steps keep a slow ambient tick; the static steps ask for nothing, so
        // the wizard is not a 60 fps loop sitting on a phone.
        if anim {
            // The page turn keeps frames until the guide's typewriter has had
            // time to finish typing, not just until the slide settles.
            let typing = self.page_at.elapsed().as_secs_f32() < 1.7;
            let launch_age = self.burst_at.map(|b| b.elapsed().as_secs_f32()).unwrap_or(1.0);
            if enter < 1.0 || page_t < 1.0 || (self.progress - target).abs() > 0.0005 || typing || launch_age < 0.6 {
                ctx.request_repaint();
            } else if matches!(self.page, 1 | 2) {
                ctx.request_repaint_after(std::time::Duration::from_millis(AMBIENT_MS));
            }
            if account.busy && self.page + 1 == STEPS {
                // The spinner is the only moving thing while a login is in
                // flight; 10 fps is plenty and costs a sixth of a frame budget.
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }

        // The account dialog is a Foreground popup: while it is open the
        // wizard drops to Middle so the real login UI is above it, then comes
        // back to the front when the dialog closes.
        let order = if account.dialog_open { egui::Order::Middle } else { egui::Order::Foreground };
        egui::Area::new(egui::Id::new("rforge_welcome"))
            .order(order)
            .fixed_pos(screen.min)
            .constrain_to(screen)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                ui.set_max_size(screen.size());
                // Own every pointer event: nothing behind the setup is reachable.
                // `interact`, not `allocate_rect`: the blocker must not push
                // the layout cursor to the bottom of the screen.
                let _ = ui.interact(screen, ui.id().with("blocker"), Sense::click_and_drag());

                let p = ui.painter().clone();
                // The download screen's own painted background — same gradient,
                // same warmth pooling under the hero, same vignette and dust —
                // so the wizard continues the surface instead of replacing it.
                crate::android::bootstrapper::paint_background(&p, screen, &pal, open_elapsed, anim);
                // The bloom ring: one warm pulse rolling out from the centre on
                // the way in. Together with the boot screen lifting off in
                // `show_leave`, the hand-off reads as RForge starting — not a
                // cross-fade.
                if anim && open_elapsed < 0.95 {
                    let bt = motion::ease_out((open_elapsed / 0.95).clamp(0.0, 1.0));
                    let max_r = screen.width().hypot(screen.height()) * 0.55;
                    let alpha = (1.0 - bt) * (1.0 - bt) * 0.52;
                    if alpha > 0.02 {
                        p.add(egui::Shape::Circle(egui::epaint::CircleShape::stroke(
                            screen.center(),
                            (bt * max_r).max(1.0),
                            Stroke::new(3.0 + 17.0 * (1.0 - bt), motion::fade(pal.accent_hero, alpha)),
                        )));
                    }
                }

                let wide = screen.width() >= WIDE;
                let pad = if screen.width() < 480.0 { 16.0 } else { 28.0 };
                let inner = screen.shrink2(Vec2::new(pad, pad * 0.7));

                ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                    ui.set_width(inner.width());
                    ui.set_max_width(inner.width());
                    ui.multiply_opacity(enter);
                    ui.spacing_mut().item_spacing.y = 0.0;

                    if self.header(ui, inner.width(), &pal) {
                        action = self.finish();
                        return;
                    }

                    if !wide {
                        ui.add_space(10.0);
                        step_dots(ui, self.page, inner.width(), &pal);
                        ui.add_space(6.0);
                    }

                    let footer_h = 62.0;
                    let body_h = (ui.available_height() - footer_h).max(0.0);
                    let body = Rect::from_min_size(ui.cursor().min, Vec2::new(inner.width(), body_h));

                    let (rail_r, right) = if wide {
                        let rw = 208.0;
                        (
                            Rect::from_min_size(body.min, Vec2::new(rw, body.height())),
                            Rect::from_min_max(
                                Pos2::new(body.min.x + rw + 24.0, body.min.y),
                                body.max,
                            ),
                        )
                    } else {
                        (Rect::NOTHING, body)
                    };

                    if wide {
                        let mut rail_ui = ui.new_child(
                            egui::UiBuilder::new().max_rect(rail_r).layout(egui::Layout::top_down(egui::Align::Min)),
                        );
                        rail_ui.set_clip_rect(rail_r);
                        step_rail(&mut rail_ui, self.page, self.progress, &pal);
                    }

                    // Ruppy presents the step: a guide band across the top of
                    // the content with a speech bubble. The art pops with a
                    // spring on every step turn, the text types itself in.
                    let page_elapsed = self.page_at.elapsed().as_secs_f32();
                    let guide_h = (right.height() * 0.34).clamp(76.0, 148.0);
                    let guide_r = Rect::from_min_size(right.min, Vec2::new(right.width(), guide_h));
                    let content_r = Rect::from_min_max(
                        Pos2::new(right.min.x, guide_r.max.y + 2.0),
                        right.max,
                    );
                    {
                        let g_p = ui.painter().clone();
                        let (line, img) = match self.page {
                            0 => (t("Hi! I'm Ruppy. Pick the look of RForge."), R_WELCOME),
                            1 => (t("Slide it — the mock shows exactly what changes."), R_CONFIGURATION),
                            2 => (t("This is how your finger steers the pointer."), R_NAVIGATION),
                            _ => {
                                if account.signed_in {
                                    (t("Verified! Everything is ready to go."), R_VERIFICATION)
                                } else {
                                    (t("Sign in to Roblox, or keep building offline."), R_READY)
                                }
                            }
                        };
                        paint_guide(
                            &g_p,
                            guide_r,
                            &pal,
                            &ruppy[img],
                            &line,
                            page_elapsed,
                            anim,
                        );
                    }

                    // The step itself, slid in with a little extra travel, so
                    // moving between steps reads as a surface being thrown
                    // across, not a swap.
                    let slide = (1.0 - motion::ease_out(page_t)) * 46.0 * self.dir;
                    let shifted = content_r.translate(Vec2::new(slide, 0.0));
                    let mut page_ui = ui.new_child(
                        egui::UiBuilder::new().max_rect(shifted).layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    page_ui.set_clip_rect(content_r);
                    page_ui.multiply_opacity(0.15 + 0.85 * page_t);
                    page_ui.spacing_mut().item_spacing.y = 8.0;

                    let mut act = WelcomeAction::None;
                    match self.page {
                        0 => self.page_theme(&mut page_ui, &pal),
                        1 => self.page_scale(&mut page_ui, &pal),
                        2 => self.page_pointer(&mut page_ui, &pal),
                        _ => act = self.page_account(&mut page_ui, &pal, account),
                    }
                    if act != WelcomeAction::None {
                        action = act;
                    }

                    let _ = ui.allocate_rect(body, Sense::hover());

                    // ---- footer, pinned to the bottom ----
                    let footer = Rect::from_min_max(
                        Pos2::new(inner.min.x, inner.max.y - footer_h),
                        inner.max,
                    );
                    let mut f_ui = ui.new_child(
                        egui::UiBuilder::new().max_rect(footer).layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    match self.footer(&mut f_ui, footer.width(), &pal, account.signed_in) {
                        Footer::None => {}
                        Footer::Back => self.go(self.page.saturating_sub(1)),
                        Footer::Next => {
                            self.burst_at = Some(Instant::now());
                            self.go(self.page + 1);
                        }
                        Footer::Finish => self.begin_launch(),
                    }
                    // Sparks off the button that was just pressed.
                    if let Some(at) = self.burst_at {
                        let age = at.elapsed().as_secs_f32();
                        if age < 0.6 {
                            let bw = if footer.width() < 420.0 { 150.0 } else { 190.0 };
                            paint_burst(
                                ui.painter(),
                                Pos2::new(inner.max.x - bw * 0.5 - 4.0, footer.center().y),
                                age,
                                &pal,
                            );
                        }
                    }
                });
            });

        action
    }

    // ------------------------------------------------------------------ chrome

    /// Ruppy's face, the wordmark and the escape hatch. True when Skip was pressed.
    fn header(&mut self, ui: &mut egui::Ui, w: f32, pal: &ThemePalette) -> bool {
        let mut skip = false;
        // The mark pops in with the rest of the entrance and then rests.
        let pop = motion::spring(motion::progress(self.opened_at.elapsed().as_secs_f32(), 0.62));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let size = 26.0 + 8.0 * pop;
            let (r, _) = ui.allocate_exact_size(Vec2::splat(size.max(1.0)), Sense::hover());
            let tex = self.ruppy_textures(ui.ctx())[R_READY].clone();
            paint_ruppy(
                ui.painter(),
                &tex,
                r.center(),
                Vec2::splat(size.max(1.0)),
                1.0,
                1.0,
            );
            ui.label(RichText::new(t("Set up RForge")).font(crate::display::semibold(17.0)).color(pal.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ghost_button(ui, &t("Skip setup"), pal) {
                    skip = true;
                }
                ui.add_space(12.0);
                if w > 420.0 {
                    ui.label(
                        RichText::new(format!("{} / {STEPS}", self.page + 1))
                            .size(12.0)
                            .strong()
                            .color(pal.text_muted),
                    );
                }
            });
        });
        ui.add_space(10.0);
        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.cursor().min.y,
            Stroke::new(1.0, pal.divider),
        );
        ui.add_space(12.0);
        skip
    }

    fn footer(&mut self, ui: &mut egui::Ui, w: f32, pal: &ThemePalette, signed_in: bool) -> Footer {
        let mut out = Footer::None;
        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.max_rect().min.y,
            Stroke::new(1.0, pal.divider),
        );
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if self.page > 0 && ghost_button(ui, &t("Back"), pal) {
                out = Footer::Back;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let last = self.page + 1 >= STEPS;
                // On the account step the two choices inside the page are the
                // real decision; the footer only offers the way onward.
                let label = if last {
                    if signed_in { t("Finish") } else { t("Continue offline") }
                } else {
                    t("Next")
                };
                let bw = if w < 420.0 { 150.0 } else { 190.0 };
                if hero_button(ui, &label, bw, pal) {
                    out = if last { Footer::Finish } else { Footer::Next };
                }
            });
        });
        out
    }

    // ------------------------------------------------------------------ step 1

    fn page_theme(&mut self, ui: &mut egui::Ui, pal: &ThemePalette) {
        let choices = theme_choices();
        let avail = ui.available_width();
        let cols = if avail >= 520.0 { 2 } else { 1 };
        let gap = 12.0;
        let cw = ((avail - gap * (cols as f32 - 1.0)) / cols as f32).max(160.0);
        egui::ScrollArea::vertical()
            .id_salt("welcome_theme_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = gap;
                for row in choices.chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for c in row {
                            let selected = theme::active_id().eq_ignore_ascii_case(c.id);
                            if theme_card(ui, c, selected, pal, cw).clicked() && !selected {
                                theme::set_active(c.id);
                                theme::apply_to_egui(ui.ctx());
                            }
                        }
                    });
                }
            });
    }

    // ------------------------------------------------------------------ step 2

    fn page_scale(&mut self, ui: &mut egui::Ui, pal: &ThemePalette) {
        ui.add_space(4.0);

        let avail = ui.available_width();
        let wide = avail >= 560.0;
        // A landscape phone can be 360 points tall: the diagram takes what is
        // actually there rather than a fixed height that would push the slider
        // below the fold.
        let diagram_h = (ui.available_height() * 0.45).clamp(64.0, if wide { 210.0 } else { 150.0 });
        let (rect, _) = ui.allocate_exact_size(Vec2::new(avail, diagram_h), Sense::hover());
        let shown = if self.scale_auto { 100.0 } else { self.scale_pct };
        paint_scale_demo(ui.painter(), rect, pal, shown / 100.0);
        ui.add_space(12.0);

        egui::ScrollArea::vertical()
            .id_salt("welcome_scale_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
            let auto_label = t("Auto (recommended)");
            if toggle_row(ui, &auto_label, self.scale_auto, pal) {
                self.scale_auto = !self.scale_auto;
            }
            ui.add_space(4.0);
            ui.label(
                RichText::new(t("Auto picks a size from your screen's pixel density."))
                    .size(11.5)
                    .color(pal.text_dim),
            );
            ui.add_space(10.0);

            ui.add_enabled_ui(!self.scale_auto, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t("Interface size")).size(12.5).color(pal.text_muted));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{}%", self.scale_pct.round() as u32))
                                .size(15.0)
                                .strong()
                                .color(if self.scale_auto { pal.text_dim } else { pal.accent_hero }),
                        );
                    });
                });
                ui.add(
                    egui::Slider::new(&mut self.scale_pct, 50.0..=200.0)
                        .show_value(false)
                        .step_by(5.0)
                        .integer(),
                );
                ui.add_space(6.0);
                chip_row(
                    ui,
                    &[("75", 75.0), ("100", 100.0), ("125", 125.0), ("150", 150.0)],
                    if self.scale_auto { None } else { Some(self.scale_pct) },
                    pal,
                    |v| {
                        self.scale_pct = v;
                        self.scale_auto = false;
                    },
                );
            });
            ui.add_space(10.0);
            note(ui, &t("Applies when you continue, so dragging never re-lays out this screen."), pal);
            });
    }

    // ------------------------------------------------------------------ step 3

    fn page_pointer(&mut self, ui: &mut egui::Ui, pal: &ThemePalette) {
        ui.add_space(4.0);

        let on = rs::virtual_mouse_enabled();
        let avail = ui.available_width();
        let wide = avail >= 560.0;
        let dh = (ui.available_height() * 0.40).clamp(56.0, if wide { 150.0 } else { 116.0 });
        let (rect, _) = ui.allocate_exact_size(Vec2::new(avail, dh), Sense::hover());
        let time = self.opened_at.elapsed().as_secs_f32();
        paint_pointer_demo(ui.painter(), rect, pal, time, on);
        ui.add_space(12.0);

        let main_label = t(rs::opt("virtual_mouse").label);
        if toggle_row(ui, &main_label, on, pal) {
            rs::set_virtual_mouse_enabled(!on);
        }
        ui.add_space(8.0);

        egui::ScrollArea::vertical()
            .id_salt("welcome_pointer_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_enabled_ui(on, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    choice_row(
                        ui,
                        &t("Sensitivity"),
                        &["0.5x", "0.75x", "1.0x", "1.25x", "1.5x", "2.0x"],
                        rs::virtual_mouse_sensitivity_id(),
                        pal,
                        |id| rs::set_virtual_mouse_sensitivity(id),
                    );
                    choice_row(
                        ui,
                        &t("Scroll speed"),
                        &["0.5x", "0.75x", "1.0x", "1.5x", "2.0x"],
                        rs::virtual_mouse_scroll_speed_id(),
                        pal,
                        |id| rs::set_virtual_mouse_scroll_speed(id),
                    );
                    ui.add_space(4.0);
                    for key in [
                        "virtual_mouse_tap_click",
                        "virtual_mouse_double_tap_drag",
                        "virtual_mouse_two_finger_rmb",
                        "virtual_mouse_natural_scroll",
                        "virtual_mouse_auto_hide",
                    ] {
                        let o = rs::opt(key);
                        let v = rs::shown(o) == rs::Shown::Bool(true);
                        if toggle_row(ui, &t(o.label), v, pal) {
                            rs::set_bool(key, !v);
                        }
                    }
                });
                if !on {
                    ui.add_space(8.0);
                    note(ui, &t("Turn on the pointer to adjust these."), pal);
                }
            });
    }

    // ------------------------------------------------------------------ step 4

    fn page_account(&mut self, ui: &mut egui::Ui, pal: &ThemePalette, account: AccountStatus) -> WelcomeAction {
        let mut action = WelcomeAction::None;
        if account.signed_in {
            ui.add_space(16.0);
            let avail = ui.available_width();
            let (r, _) = ui.allocate_exact_size(Vec2::new(avail, 96.0), Sense::hover());
            let p = ui.painter().clone();
            p.rect_filled(r, CornerRadius::same(14), pal.card);
            p.rect_stroke(r, CornerRadius::same(14), Stroke::new(1.0, pal.success), egui::StrokeKind::Inside);
            let badge = Rect::from_center_size(Pos2::new(r.min.x + 40.0, r.center().y), Vec2::splat(38.0));
            p.rect_filled(badge, CornerRadius::same(19), motion::fade(pal.success, 0.18));
            rustudio_engine::ti::paint(&p, badge.shrink(9.0), "circle-check", pal.success);
            p.text(
                Pos2::new(badge.max.x + 16.0, r.center().y - 9.0),
                egui::Align2::LEFT_CENTER,
                t("Roblox account connected"),
                FontId::proportional(14.5),
                pal.text,
            );
            p.text(
                Pos2::new(badge.max.x + 16.0, r.center().y + 11.0),
                egui::Align2::LEFT_CENTER,
                t("Press Finish to start building."),
                FontId::proportional(12.0),
                pal.text_muted,
            );
            return action;
        }

        ui.add_space(14.0);

        let avail = ui.available_width();
        let wide = avail >= 560.0;
        let gap = 12.0;
        let cw = if wide { (avail - gap) * 0.5 } else { avail };
        let ch = if wide { 214.0 } else { 168.0 };

        let online = [
            ("world-upload", t("Publish places to Roblox")),
            ("cloud", t("Open and save cloud experiences")),
            ("users-group", t("Team Create with other people")),
            ("photo", t("Your account's assets and toolbox")),
        ];
        let offline = [
            ("device-floppy", t("Build and save local .rbxl files")),
            ("qrcode", t("Send a file to your PC over Wi-Fi")),
            ("cloud-off", t("No publishing or cloud places")),
            ("lock", t("No Team Create or account assets")),
        ];

        egui::ScrollArea::vertical()
            .id_salt("welcome_account_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if wide {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        capability_card(ui, cw, ch, pal, &t("With a Roblox account"), true, &online);
                        capability_card(ui, cw, ch, pal, &t("Without signing in"), false, &offline);
                    });
                } else {
                    capability_card(ui, cw, ch, pal, &t("With a Roblox account"), true, &online);
                    ui.add_space(gap);
                    capability_card(ui, cw, ch, pal, &t("Without signing in"), false, &offline);
                }
                ui.add_space(14.0);
                let bw = avail.min(300.0);
                if account.busy {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(16.0).color(pal.accent_hero));
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(t("Waiting for Roblox…")).size(13.0).color(pal.text),
                        );
                    });
                    ui.add_space(8.0);
                    if ghost_button(ui, &t("Show the sign-in window"), pal) {
                        action = WelcomeAction::SignIn;
                    }
                } else if hero_button(ui, &t("Sign in to Roblox"), bw, pal) {
                    action = WelcomeAction::SignIn;
                }
                ui.add_space(8.0);
                if ghost_button(ui, &t("Continue without signing in"), pal) {
                    self.begin_launch();
                }
                ui.add_space(8.0);
                note(
                    ui,
                    &t("You can sign in at any time from the account button in the top bar."),
                    pal,
                );
            });
        action
    }
}

// --------------------------------------------------------------------- text

enum Footer {
    None,
    Back,
    Next,
    Finish,
}

fn note(ui: &mut egui::Ui, text: &str, pal: &ThemePalette) {
    ui.add(
        egui::Label::new(RichText::new(text).size(11.5).color(pal.text_dim))
            .wrap(),
    );
}

// ----------------------------------------------------------------- Ruppy art

/// Draws one illustration, contain-fit inside `box_size`, centred on `center`,
/// scaled by `scale`, at `alpha`. Never exceeds the box, keeps the aspect.
fn paint_ruppy(
    p: &egui::Painter,
    tex: &egui::TextureHandle,
    center: Pos2,
    box_size: Vec2,
    scale: f32,
    alpha: f32,
) {
    if alpha <= 0.01 {
        return;
    }
    let size = tex.size_vec2();
    let aspect = (size.x / size.y.max(1.0)).max(0.05);
    let mut w = box_size.x;
    let mut h = w / aspect;
    if h > box_size.y {
        h = box_size.y;
        w = h * aspect;
    }
    w *= scale.max(0.05);
    h *= scale.max(0.05);
    let r = Rect::from_center_size(center, Vec2::new(w, h));
    p.image(
        tex.id(),
        r,
        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        motion::fade(egui::Color32::WHITE, alpha),
    );
}

/// The guide band that opens every step: Ruppy on the left, springing in with
/// a hop, and a speech bubble on the right whose text types itself in. This is
/// the "Ruppy is guiding you" the illustrations are for.
#[allow(clippy::too_many_arguments)]
fn paint_guide(
    p: &egui::Painter,
    band: Rect,
    pal: &ThemePalette,
    tex: &egui::TextureHandle,
    line: &str,
    page_elapsed: f32,
    anim: bool,
) {
    // Ruppy: spring pop + rise from below on every step turn.
    let t = if anim { (page_elapsed / 0.55).clamp(0.0, 1.0) } else { 1.0 };
    let spring = motion::spring(t);
    let scale = 0.52 + 0.48 * spring;
    let rise = (1.0 - motion::ease_out(t)) * 30.0;
    let img_box = band.height();
    let img_center = Pos2::new(band.min.x + img_box * 0.5, band.center().y + rise);

    // Bubble: appears a beat later, holds the line, types it in.
    let b_t = if anim { ((page_elapsed - 0.08) / 0.48).clamp(0.0, 1.0) } else { 1.0 };
    let b_a = motion::ease_out(b_t);
    let tail = 13.0;
    let gap = 6.0;
    let bubble = Rect::from_min_max(
        Pos2::new(band.min.x + img_box + tail + gap, band.min.y + 3.0),
        Pos2::new(band.max.x, band.max.y - 3.0),
    );
    if b_a > 0.01 && bubble.width() > 40.0 {
        let cy = bubble.center().y;
        // Tail first, then the plate over its seam.
        p.add(egui::Shape::convex_polygon(
            vec![
                Pos2::new(bubble.min.x - 0.5, cy - 8.0),
                Pos2::new(bubble.min.x - 0.5, cy + 8.0),
                Pos2::new(bubble.min.x - tail, cy),
            ],
            motion::fade(pal.card, b_a),
            egui::Stroke::NONE,
        ));
        p.rect_filled(bubble, CornerRadius::same(12), motion::fade(pal.card, b_a));
        p.rect_stroke(
            bubble,
            CornerRadius::same(12),
            Stroke::new(1.0, motion::fade(pal.border, b_a)),
            egui::StrokeKind::Inside,
        );
        // Typewriter reveal, deterministic from the step clock.
        let total = line.chars().count();
        let shown = if anim { ((page_elapsed.max(0.0) * 40.0) as usize).min(total) } else { total };
        let visible: String = line.chars().take(shown).collect();
        let font = FontId::proportional(13.5);
        let text_color = motion::fade(pal.text, b_a);
        let galley = p.layout(visible, font, text_color, (bubble.width() - 22.0).max(20.0));
        p.galley(
            Pos2::new(bubble.min.x + 11.0, bubble.center().y - galley.size().y * 0.5),
            galley,
            text_color,
        );
        // A caret while the sentence is still arriving.
        if anim && shown < total {
            let caret_a = ((page_elapsed * 3.2).sin() * 0.5 + 0.5) * 0.8 + 0.2;
            p.rect_filled(
                Rect::from_min_size(
                    Pos2::new(bubble.min.x + 11.0, bubble.max.y - 9.0),
                    Vec2::new(14.0, 2.0),
                ),
                CornerRadius::same(1),
                motion::fade(pal.accent_hero, caret_a * b_a),
            );
        }
    }

    // Ruppy last so the art sits on top of the burst and tail.
    paint_ruppy(p, tex, img_center, Vec2::splat(img_box), scale, (t / 0.30).clamp(0.0, 1.0));
}

/// The spark-burst off the Next/Finish button: twelve-odd particles on the
/// golden-angle spiral, travelling out fast, easing out, dying young.
fn paint_burst(p: &egui::Painter, center: Pos2, age: f32, pal: &ThemePalette) {
    let t = (age / 0.55).clamp(0.0, 1.0);
    let eased = motion::ease_out(t);
    for i in 0..13u32 {
        let golden = i as f32 * 2.39996 + 0.35;
        let speed = 30.0 + ((i * 37 % 29) as f32);
        let dist = speed * eased;
        let a = (1.0 - t) * (1.0 - t) * 0.9;
        if a <= 0.02 {
            continue;
        }
        let dir = Vec2::new(golden.cos(), golden.sin());
        let r = (2.5 - 1.7 * t).max(0.6);
        let color = match i % 3 {
            0 => pal.text,
            1 => pal.accent_hero,
            _ => pal.accent_soft,
        };
        p.circle_filled(center + dir * dist, r, motion::fade(color, a));
    }
}

// --------------------------------------------------------------------- rail

/// The vertical step rail on a wide screen: numbered dots, labels, and a line
/// that fills as you advance.
fn step_rail(ui: &mut egui::Ui, page: usize, progress: f32, pal: &ThemePalette) {
    let labels = step_labels();
    let w = ui.available_width();
    // Four rows at 46 points would overflow a landscape phone's body, so the
    // rail compresses to the height it actually has.
    let row_h = ((ui.available_height() - 30.0) / STEPS as f32).clamp(26.0, 46.0);
    let total = row_h * STEPS as f32;
    let (r, _) = ui.allocate_exact_size(Vec2::new(w, total + 26.0), Sense::hover());
    let p = ui.painter().clone();
    let cx = r.min.x + 13.0;
    let top = r.min.y + 14.0;
    // Track and fill.
    p.line_segment(
        [Pos2::new(cx, top), Pos2::new(cx, top + row_h * (STEPS - 1) as f32)],
        Stroke::new(2.0, pal.border),
    );
    p.line_segment(
        [Pos2::new(cx, top), Pos2::new(cx, top + row_h * (STEPS - 1) as f32 * progress.clamp(0.0, 1.0))],
        Stroke::new(2.0, pal.accent_hero),
    );
    for (i, label) in labels.iter().enumerate() {
        let cy = top + i as f32 * row_h;
        let on = i == page;
        let done = i < page;
        let side = (row_h * if on { 0.58 } else { 0.46 }).clamp(15.0, 26.0);
        let dot = Rect::from_center_size(Pos2::new(cx, cy), Vec2::splat(side));
        let fill = if on {
            pal.accent_hero
        } else if done {
            motion::fade(pal.accent_hero, 0.30)
        } else {
            pal.panel
        };
        let radius = CornerRadius::same((side * 0.5) as u8);
        p.rect_filled(dot, radius, fill);
        p.rect_stroke(
            dot,
            radius,
            Stroke::new(1.5, if on || done { pal.accent_hero } else { pal.border_strong }),
            egui::StrokeKind::Inside,
        );
        if done {
            rustudio_engine::ti::paint(&p, dot.shrink(5.0), "check", pal.text_on_accent);
        } else {
            p.text(
                dot.center(),
                egui::Align2::CENTER_CENTER,
                format!("{}", i + 1),
                FontId::proportional(11.5),
                if on { pal.text_on_accent } else { pal.text_muted },
            );
        }
        p.text(
            Pos2::new(dot.max.x + 12.0, cy),
            egui::Align2::LEFT_CENTER,
            label.clone(),
            FontId::proportional(if on { 13.5 } else { 12.5 }),
            if on { pal.text } else { pal.text_muted },
        );
    }
}

/// The compact horizontal rail on a narrow screen.
fn step_dots(ui: &mut egui::Ui, page: usize, w: f32, pal: &ThemePalette) {
    let labels = step_labels();
    let (r, _) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::hover());
    let p = ui.painter().clone();
    let cell = w / STEPS as f32;
    for (i, label) in labels.iter().enumerate() {
        let cr = Rect::from_min_size(
            Pos2::new(r.min.x + i as f32 * cell + 2.0, r.min.y),
            Vec2::new(cell - 4.0, 34.0),
        );
        let on = i == page;
        let done = i < page;
        if on {
            p.rect_filled(cr, CornerRadius::same(9), pal.accent_soft);
        }
        let dot = Rect::from_center_size(Pos2::new(cr.center().x, cr.min.y + 12.0), Vec2::splat(16.0));
        p.rect_filled(
            dot,
            CornerRadius::same(8),
            if on { pal.accent_hero } else if done { motion::fade(pal.accent_hero, 0.30) } else { pal.panel },
        );
        if done {
            rustudio_engine::ti::paint(&p, dot.shrink(4.0), "check", pal.text_on_accent);
        } else {
            p.text(
                dot.center(),
                egui::Align2::CENTER_CENTER,
                format!("{}", i + 1),
                FontId::proportional(9.5),
                if on { pal.text_on_accent } else { pal.text_muted },
            );
        }
        p.text(
            Pos2::new(cr.center().x, cr.max.y - 7.0),
            egui::Align2::CENTER_CENTER,
            label.clone(),
            FontId::proportional(10.5),
            if on { pal.text } else { pal.text_dim },
        );
    }
}

fn step_labels() -> [std::borrow::Cow<'static, str>; STEPS] {
    [t("Appearance"), t("Display"), t("Controls"), t("Account")]
}

// -------------------------------------------------------------------- cards

/// A theme card: the name, a badge, and a small drawing of the app's *layout* in
/// that palette, so the choice is about how the app looks rather than four dots.
fn theme_card(
    ui: &mut egui::Ui,
    c: &ThemeChoice,
    selected: bool,
    pal: &ThemePalette,
    w: f32,
) -> egui::Response {
    let h = 132.0;
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let p = ui.painter().clone();
    let hover = motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
    let bg = motion::mix(pal.card, pal.card_hover, hover);
    p.rect_filled(r, CornerRadius::same(12), bg);
    p.rect_stroke(
        r,
        CornerRadius::same(12),
        Stroke::new(if selected { 2.0 } else { 1.0 }, if selected { pal.accent_hero } else { pal.border }),
        egui::StrokeKind::Inside,
    );

    // The preview: title bar, rail, three rows and an accent button, drawn in
    // the candidate palette so the difference is obvious side by side.
    let pv = Rect::from_min_size(r.min + Vec2::new(12.0, 12.0), Vec2::new(r.width() - 24.0, 74.0));
    let q = c.palette;
    p.rect_filled(pv, CornerRadius::same(7), q.canvas);
    let bar = Rect::from_min_size(pv.min, Vec2::new(pv.width(), 13.0));
    p.rect_filled(bar, CornerRadius::same(7), q.bar);
    p.rect_filled(
        Rect::from_min_max(Pos2::new(pv.min.x, bar.max.y - 4.0), Pos2::new(pv.max.x, bar.max.y)),
        0.0,
        q.bar,
    );
    for i in 0..3 {
        let d = Rect::from_center_size(Pos2::new(pv.min.x + 8.0 + i as f32 * 7.0, bar.center().y), Vec2::splat(3.5));
        p.circle_filled(d.center(), d.width() * 0.5, q.text_dim);
    }
    let rail = Rect::from_min_max(Pos2::new(pv.min.x, bar.max.y), Pos2::new(pv.min.x + pv.width() * 0.28, pv.max.y));
    p.rect_filled(rail, 0.0, q.start_sidebar);
    for i in 0..3 {
        let row = Rect::from_min_size(
            Pos2::new(rail.min.x + 5.0, rail.min.y + 7.0 + i as f32 * 12.0),
            Vec2::new(rail.width() - 10.0, 6.0),
        );
        p.rect_filled(row, CornerRadius::same(3), if i == 0 { q.accent_soft } else { q.pill_bg });
    }
    let body = Rect::from_min_max(Pos2::new(rail.max.x + 7.0, bar.max.y + 7.0), pv.max - Vec2::new(7.0, 7.0));
    for i in 0..3 {
        let row = Rect::from_min_size(
            Pos2::new(body.min.x, body.min.y + i as f32 * 13.0),
            Vec2::new(body.width() * (0.9 - i as f32 * 0.16), 7.0),
        );
        p.rect_filled(row, CornerRadius::same(3), q.panel_alt);
    }
    let btn = Rect::from_min_size(
        Pos2::new(body.max.x - 34.0, body.max.y - 12.0),
        Vec2::new(34.0, 12.0),
    );
    p.rect_filled(btn, CornerRadius::same(4), q.accent_hero);

    // Name and badge.
    let name_y = pv.max.y + 20.0;
    p.text(
        Pos2::new(r.min.x + 14.0, name_y),
        egui::Align2::LEFT_CENTER,
        c.label,
        FontId::proportional(14.0),
        pal.text,
    );
    if c.default {
        let badge = Rect::from_min_size(Pos2::new(r.min.x + 14.0, name_y + 12.0), Vec2::new(96.0, 17.0));
        p.rect_filled(badge, CornerRadius::same(8), motion::fade(pal.accent_hero, 0.18));
        p.text(
            badge.center(),
            egui::Align2::CENTER_CENTER,
            t("Recommended"),
            FontId::proportional(10.0),
            pal.accent_hero,
        );
    }
    if selected {
        let tick = Rect::from_center_size(Pos2::new(r.max.x - 22.0, r.min.y + 22.0), Vec2::splat(22.0));
        p.rect_filled(tick, CornerRadius::same(11), pal.accent_hero);
        rustudio_engine::ti::paint(&p, tick.shrink(5.0), "check", pal.text_on_accent);
    }
    resp
}

/// One side of the account comparison: a heading and four labelled lines.
fn capability_card(
    ui: &mut egui::Ui,
    w: f32,
    h: f32,
    pal: &ThemePalette,
    title: &str,
    positive: bool,
    rows: &[(&str, std::borrow::Cow<'static, str>)],
) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    let p = ui.painter().clone();
    let tint = if positive { pal.accent_hero } else { pal.text_dim };
    p.rect_filled(r, CornerRadius::same(12), pal.card);
    p.rect_stroke(
        r,
        CornerRadius::same(12),
        Stroke::new(1.0, if positive { motion::fade(tint, 0.55) } else { pal.border }),
        egui::StrokeKind::Inside,
    );
    let head = Rect::from_center_size(Pos2::new(r.min.x + 26.0, r.min.y + 26.0), Vec2::splat(26.0));
    p.rect_filled(head, CornerRadius::same(13), motion::fade(tint, 0.16));
    rustudio_engine::ti::paint(
        &p,
        head.shrink(6.0),
        if positive { "cloud" } else { "cloud-off" },
        tint,
    );
    p.text(
        Pos2::new(head.max.x + 12.0, head.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        FontId::proportional(13.5),
        pal.text,
    );
    let row_h = ((h - 56.0) / rows.len() as f32).min(34.0);
    for (i, (icon, text)) in rows.iter().enumerate() {
        let cy = r.min.y + 54.0 + i as f32 * row_h + row_h * 0.5;
        let ic = Rect::from_center_size(Pos2::new(r.min.x + 26.0, cy), Vec2::splat(16.0));
        let col = if positive { pal.success } else { pal.text_dim };
        rustudio_engine::ti::paint(&p, ic, icon, col);
        p.text(
            Pos2::new(ic.max.x + 12.0, cy),
            egui::Align2::LEFT_CENTER,
            text.clone(),
            FontId::proportional(12.0),
            if positive { pal.text } else { pal.text_muted },
        );
    }
}

// ------------------------------------------------------------------ controls

fn toggle_row(ui: &mut egui::Ui, label: &str, on: bool, pal: &ThemePalette) -> bool {
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::click());
    let p = ui.painter().clone();
    let hover = motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
    p.rect_filled(r, CornerRadius::same(9), motion::fade(pal.hover, hover));
    p.text(
        Pos2::new(r.min.x + 10.0, r.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.5),
        pal.text,
    );
    let track = Rect::from_center_size(Pos2::new(r.max.x - 30.0, r.center().y), Vec2::new(40.0, 22.0));
    let sw = motion::flip(ui.ctx(), resp.id.with("sw"), on, motion::PRESS);
    p.rect_filled(
        track,
        CornerRadius::same(11),
        motion::mix(pal.slider_track, pal.accent_hero, sw),
    );
    let knob_x = track.min.x + 11.0 + (track.width() - 22.0) * sw;
    p.circle_filled(Pos2::new(knob_x, track.center().y), 8.5, pal.text_on_accent);
    resp.clicked()
}

fn choice_row(
    ui: &mut egui::Ui,
    label: &str,
    ids: &[&str],
    current: &str,
    pal: &ThemePalette,
    mut set: impl FnMut(&str),
) {
    ui.label(RichText::new(label).size(12.0).color(pal.text_muted));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
        for id in ids {
            let on = *id == current;
            if chip(ui, id, on, pal).clicked() && !on {
                set(id);
            }
        }
    });
}

fn chip_row(
    ui: &mut egui::Ui,
    items: &[(&str, f32)],
    current: Option<f32>,
    pal: &ThemePalette,
    mut set: impl FnMut(f32),
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for (label, v) in items {
            let on = current.is_some_and(|c| (c - v).abs() < 0.5);
            if chip(ui, label, on, pal).clicked() {
                set(*v);
            }
        }
    });
}

fn chip(ui: &mut egui::Ui, label: &str, on: bool, pal: &ThemePalette) -> egui::Response {
    let font = FontId::proportional(11.5);
    let tw = ui.fonts_mut(|f| f.layout_no_wrap(label.to_string(), font.clone(), pal.text).size().x);
    let (r, resp) = ui.allocate_exact_size(Vec2::new(tw + 20.0, 26.0), Sense::click());
    let p = ui.painter().clone();
    let hover = motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
    p.rect_filled(
        r,
        CornerRadius::same(13),
        if on { pal.accent_soft } else { motion::mix(pal.pill_bg, pal.pill_hover, hover) },
    );
    p.rect_stroke(
        r,
        CornerRadius::same(13),
        Stroke::new(1.0, if on { pal.accent_hero } else { pal.border }),
        egui::StrokeKind::Inside,
    );
    p.text(r.center(), egui::Align2::CENTER_CENTER, label, font, if on { pal.accent_hero } else { pal.text_muted });
    resp
}

fn ghost_button(ui: &mut egui::Ui, label: &str, pal: &ThemePalette) -> bool {
    let font = FontId::proportional(12.5);
    let tw = ui.fonts_mut(|f| f.layout_no_wrap(label.to_string(), font.clone(), pal.text).size().x);
    let (r, resp) = ui.allocate_exact_size(Vec2::new(tw + 22.0, 32.0), Sense::click());
    let p = ui.painter().clone();
    let hover = motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
    p.rect_filled(r, CornerRadius::same(9), motion::fade(pal.hover, hover));
    p.text(r.center(), egui::Align2::CENTER_CENTER, label, font, pal.text_muted);
    resp.clicked()
}

fn hero_button(ui: &mut egui::Ui, label: &str, width: f32, pal: &ThemePalette) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(width, 38.0), Sense::click());
    let p = ui.painter().clone();
    let hover = motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
    let press = motion::press(ui.ctx(), resp.id.with("prs"), resp.is_pointer_button_down_on());
    let rr = motion::scale_about(r, motion::press_scale(press), r.center());
    p.rect_filled(
        rr,
        CornerRadius::same(10),
        motion::mix(pal.accent_hero, pal.accent_hover, hover),
    );
    p.text(
        rr.center(),
        egui::Align2::CENTER_CENTER,
        label,
        crate::display::semibold(13.5),
        pal.text_on_accent,
    );
    resp.clicked()
}

// ------------------------------------------------------------------ diagrams

/// Step 2's diagram: a device outline whose mock interface resizes with the
/// slider, with the two extremes labelled. This is the whole point of the step
/// made visible — the old miniature of the editor did not say what changed.
fn paint_scale_demo(p: &egui::Painter, r: Rect, pal: &ThemePalette, scale: f32) {
    let s = scale.clamp(0.5, 2.0);
    // Two devices side by side: the reference at 100%, and the live one.
    let gap = 18.0;
    let dw = ((r.width() - gap) * 0.5).max(60.0);
    let dh = (r.height() - 26.0).max(50.0);
    for (i, (label, k)) in [(t("Reference"), 1.0_f32), (t("Your choice"), s)].into_iter().enumerate() {
        let d = Rect::from_min_size(
            Pos2::new(r.min.x + i as f32 * (dw + gap), r.min.y),
            Vec2::new(dw, dh),
        );
        p.rect_filled(d, CornerRadius::same(10), pal.panel);
        p.rect_stroke(
            d,
            CornerRadius::same(10),
            Stroke::new(if i == 1 { 2.0 } else { 1.0 }, if i == 1 { pal.accent_hero } else { pal.border }),
            egui::StrokeKind::Inside,
        );
        let inner = d.shrink(8.0);
        // A title bar, a rail and rows whose thickness scales with the choice.
        let bar_h = (7.0 * k).clamp(4.0, inner.height() * 0.35);
        let bar = Rect::from_min_size(inner.min, Vec2::new(inner.width(), bar_h));
        p.rect_filled(bar, CornerRadius::same(3), pal.bar);
        let rail_w = (inner.width() * 0.26 * k).clamp(10.0, inner.width() * 0.5);
        let rail = Rect::from_min_max(
            Pos2::new(inner.min.x, bar.max.y + 3.0),
            Pos2::new(inner.min.x + rail_w, inner.max.y),
        );
        p.rect_filled(rail, CornerRadius::same(3), pal.start_sidebar);
        let row_h = (6.0 * k).clamp(3.0, 16.0);
        let row_gap = (4.0 * k).clamp(2.0, 10.0);
        let x0 = rail.max.x + 5.0;
        let avail_w = (inner.max.x - x0).max(4.0);
        let mut y = bar.max.y + 5.0;
        let mut n = 0;
        while y + row_h <= inner.max.y && n < 12 {
            let w = avail_w * (0.92 - (n % 3) as f32 * 0.18);
            p.rect_filled(
                Rect::from_min_size(Pos2::new(x0, y), Vec2::new(w.max(3.0), row_h)),
                CornerRadius::same(2),
                if n == 0 { pal.accent_soft } else { pal.panel_alt },
            );
            y += row_h + row_gap;
            n += 1;
        }
        p.text(
            Pos2::new(d.center().x, d.max.y + 13.0),
            egui::Align2::CENTER_CENTER,
            label,
            FontId::proportional(11.0),
            if i == 1 { pal.accent_hero } else { pal.text_dim },
        );
    }
}

/// Step 3's diagram: a labelled touchpad on the left, a labelled screen on the
/// right, and a finger whose travel moves the cursor. Two named boxes and one
/// arrow explain the feature; the previous animation did not name anything.
fn paint_pointer_demo(p: &egui::Painter, r: Rect, pal: &ThemePalette, time: f32, on: bool) {
    let gap = 26.0;
    let bw = ((r.width() - gap) * 0.5).max(50.0);
    let bh = (r.height() - 24.0).max(40.0);
    let pad = Rect::from_min_size(r.min, Vec2::new(bw, bh));
    let scr = Rect::from_min_size(Pos2::new(r.min.x + bw + gap, r.min.y), Vec2::new(bw, bh));
    let dim = if on { 1.0 } else { 0.40 };

    for (b, name) in [(pad, t("Touchpad")), (scr, t("Screen"))] {
        p.rect_filled(b, CornerRadius::same(10), motion::fade(pal.panel, dim));
        p.rect_stroke(
            b,
            CornerRadius::same(10),
            Stroke::new(1.0, motion::fade(pal.border, dim)),
            egui::StrokeKind::Inside,
        );
        p.text(
            Pos2::new(b.center().x, b.max.y + 12.0),
            egui::Align2::CENTER_CENTER,
            name,
            FontId::proportional(11.0),
            motion::fade(pal.text_dim, dim),
        );
    }

    // Slow triangle wave, so the demo reads as a repeated gesture without a
    // state machine. Only drawn while this step is on screen.
    let phase = if motion::enabled() { motion::pingpong(time, 0.35) } else { 0.5 };
    let pi = pad.shrink(14.0);
    let finger = Pos2::new(pi.min.x + pi.width() * phase, pi.center().y);
    p.circle_filled(finger, 9.0, motion::fade(pal.accent_hero, 0.22 * dim));
    p.circle_filled(finger, 5.0, motion::fade(pal.accent_hero, dim));

    // The arrow between the boxes.
    let a0 = Pos2::new(pad.max.x + 5.0, pad.center().y);
    let a1 = Pos2::new(scr.min.x - 5.0, scr.center().y);
    let col = motion::fade(pal.text_dim, dim);
    p.line_segment([a0, a1], Stroke::new(1.5, col));
    p.add(egui::Shape::convex_polygon(
        vec![a1, Pos2::new(a1.x - 6.0, a1.y - 4.0), Pos2::new(a1.x - 6.0, a1.y + 4.0)],
        col,
        Stroke::NONE,
    ));

    // The cursor on the screen, mirroring the finger.
    let si = scr.shrink(14.0);
    let cur = Pos2::new(si.min.x + si.width() * phase, si.center().y);
    let arrow = vec![
        cur,
        Pos2::new(cur.x + 11.0, cur.y + 5.0),
        Pos2::new(cur.x + 5.0, cur.y + 6.0),
        Pos2::new(cur.x + 7.0, cur.y + 13.0),
        Pos2::new(cur.x + 3.5, cur.y + 14.0),
        Pos2::new(cur.x + 1.5, cur.y + 7.5),
        Pos2::new(cur.x, cur.y + 11.0),
    ];
    p.add(egui::Shape::convex_polygon(
        arrow,
        motion::fade(pal.text, dim),
        Stroke::new(1.0, motion::fade(pal.canvas, dim)),
    ));
    if !on {
        p.text(
            scr.center(),
            egui::Align2::CENTER_CENTER,
            t("Off"),
            FontId::proportional(12.0),
            pal.text_dim,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `commit_scale` writes the **process-wide** UI-scale setting, and `go`
    /// calls it too. Two tests that navigate and assert on that setting cannot
    /// run at the same time: the round-trip test used to lose the race and fail
    /// on CI (`main` 0ee5990) while nothing was wrong with the code. This lock
    /// is test-only; the wizard itself is driven by one thread in the app.
    static SCALE_SETTING: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn scale_guard() -> std::sync::MutexGuard<'static, ()> {
        SCALE_SETTING.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn hidden_wizard_never_shows() {
        let w = Welcome::hidden();
        assert!(!w.is_active());
    }

    #[test]
    fn embedded_ruppy_illustrations_decode() {
        // The wizard paints these with no network and no fallback: a bad or
        // missing asset would panic on the first frame of first-launch.
        for bytes in [
            &include_bytes!("../assets/ruppy/ruppy_welcome.png")[..],
            &include_bytes!("../assets/ruppy/ruppy_configuration.png")[..],
            &include_bytes!("../assets/ruppy/ruppy_verification.png")[..],
            &include_bytes!("../assets/ruppy/ruppy_ready.png")[..],
            &include_bytes!("../assets/ruppy/ruppy_navigation.png")[..],
            &include_bytes!("../assets/ruppy/ruppy_launch.png")[..],
        ] {
            let img = image::load_from_memory(bytes).expect("embedded Ruppy illustration must decode");
            assert!(img.width() > 64 && img.height() > 64);
        }
    }

    #[test]
    fn navigation_stays_inside_the_four_steps() {
        let _scale = scale_guard();
        let mut w = Welcome::hidden();
        w.go(2);
        assert_eq!(w.page, 2);
        assert!(w.dir > 0.0);
        // Past the end clamps to the last step instead of overflowing.
        w.go(9);
        assert_eq!(w.page, STEPS - 1);
        w.go(0);
        assert_eq!(w.page, 0);
        assert!(w.dir < 0.0);
    }

    #[test]
    fn scale_draft_round_trips_through_the_setting() {
        if std::env::var_os("RUSTUDIO_UI_SCALE").is_some() {
            return;
        }
        let _scale = scale_guard();
        let mut w = Welcome::hidden();
        w.scale_auto = false;
        w.scale_pct = 125.0;
        w.commit_scale();
        assert_eq!(rs::ui_scale(), Some(1.25));

        w.scale_auto = true;
        w.commit_scale();
        assert_eq!(rs::ui_scale(), None);
    }

    #[test]
    fn creator_is_the_only_recommended_theme_and_dark_is_gone() {
        let c = theme_choices();
        assert_eq!(c.iter().filter(|x| x.default).count(), 1);
        assert_eq!(c[0].id, "creator");
        assert!(
            !c.iter().any(|x| x.id == "dark"),
            "Dark is a near-duplicate of Creator and stays in Settings only"
        );
    }

    #[test]
    fn the_last_step_is_the_account_step() {
        assert_eq!(STEPS, 4);
        assert_eq!(step_labels()[STEPS - 1], t("Account"));
    }

    #[test]
    fn every_diagram_icon_exists_in_the_bundled_set() {
        for name in [
            "check",
            "circle-check",
            "cloud",
            "cloud-off",
            "world-upload",
            "users-group",
            "photo",
            "device-floppy",
            "qrcode",
            "lock",
        ] {
            assert!(rustudio_engine::ti::has(name), "missing icon: {name}");
        }
    }
}
