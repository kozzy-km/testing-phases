//! First-launch setup: Ruppy's guided tour, one screen, one palette.
//!
//! Shown once, after the Bootstrapper has finished downloading assets and
//! before the Start Page. It used to read as a desktop control-panel wizard:
//! numbered rails, dense copy, tiny buttons, four hues competing at once. This
//! is the other thing — a phone-first introduction painted in the
//! illustrations' own palette, where every screen has one idea, one illustration
//! and one thumb-reachable action.
//!
//! - **Ruppy leads.** The illustrations are the content, not decoration: large,
//!   springing in on every step, bobbing gently while you decide, and speaking
//!   through a light chat bubble whose words arrive one by one.
//! - **One palette.** Deep indigo ink, periwinkle (Ruppy's own sparkles) for
//!   everything interactive, lavender-tinted near-whites for text. No per-theme
//!   chrome — the wizard previews themes inside the cards, so the frame around
//!   them never competes.
//! - **Epilogue everywhere.** Wordmark, copy, buttons and toggles are all
//!   Epilogue (text / medium / semibold / bold / extrabold), sized for a thumb,
//!   not a mouse.
//! - **Big targets.** The primary action is a full-width 58-point bar, Back is
//!   a 52-point circle, and every tappable row is at least 48 points tall.
//!
//! 1. **Appearance** — three previews, no fine print. Applies immediately.
//! 2. **Display** — interface size as a chunky segmented control + the Aa demo.
//! 3. **Controls** — one big pointer toggle, one sensitivity row. The rest lives
//!    in Settings, where it always has.
//! 4. **Account** — two full-width rows, not four bullet points each.
//!
//! **Back** walks the steps, **Skip setup** leaves at any point, and finishing
//! plays the launch flourish before the Start Page opens. Completing or
//! skipping persists `welcome_done`. Everything is painter arithmetic plus the
//! six embedded illustration PNGs; Interface animations off draws one pose and
//! stops.

use std::time::Instant;

use egui::{CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use rustudio_core::i18n::t;
use rustudio_core::rustudio_settings as rs;

use crate::motion;

/// Seconds of Ruppy's word-by-word reveal per word.
const WORD_STAGGER: f32 = 0.055;
const PAGE_SECS: f32 = 0.34;
/// Seconds of launch flourish between "Finish" and the Start Page.
const LAUNCH_SECS: f32 = 1.05;
/// The flourish's exit: the Start Page fades in under a dying veil.
const LEAVE_SECS: f32 = 0.45;
/// Indices into [`ruppy_textures`].
const R_WELCOME: usize = 0;
const R_CONFIGURATION: usize = 1;
const R_VERIFICATION: usize = 2;
const R_READY: usize = 3;
const R_NAVIGATION: usize = 4;
const R_LAUNCH: usize = 5;
const STEPS: usize = 4;
/// Idle cadence while the wizard is visible (bobbing art and sparkles).
const AMBIENT_MS: u64 = 33;
/// At or above this width the wizard becomes two columns: Ruppy and his
/// bubble on the left, the choice on the right.
const WIDE: f32 = 860.0;

// ------------------------------------------------------------- palette
//
// One family, sampled from the illustrations (body #EBE7FA, sparkles
// #B9B5EC, rocket ink #2A2B52). `from_rgb` / `from_rgba_unmultiplied_const`
// keep these compile-time constants.

/// Deep indigo ink: the top of the backdrop gradient.
const INK_TOP: egui::Color32 = egui::Color32::from_rgb(0x1b, 0x19, 0x36);
/// Mid ink: the overall mass of the backdrop.
const INK_MID: egui::Color32 = egui::Color32::from_rgb(0x14, 0x13, 0x2c);
/// Deep ink: the bottom of the backdrop.
const INK_BOT: egui::Color32 = egui::Color32::from_rgb(0x0e, 0x0d, 0x21);
/// Raised surface (cards, tiles).
const CARD: egui::Color32 = egui::Color32::from_rgb(0x21, 0x1f, 0x3c);
/// Raised surface, hovered or selected.
const CARD_HI: egui::Color32 = egui::Color32::from_rgb(0x2a, 0x28, 0x48);
/// Hairline rim on cards and tiles (periwinkle, faint).
const LINE: egui::Color32 = egui::Color32::from_rgba_unmultiplied_const(0xb4, 0xb0, 0xe8, 0x26);
/// The speech bubble: a light lavender plate, like Ruppy himself.
const BUBBLE_TOP: egui::Color32 = egui::Color32::from_rgb(0xf2, 0xee, 0xfc);
/// The bubble's lower edge.
const BUBBLE_BOT: egui::Color32 = egui::Color32::from_rgb(0xdd, 0xd9, 0xf1);
/// Ink for copy on the light bubble.
const BUBBLE_INK: egui::Color32 = egui::Color32::from_rgb(0x26, 0x25, 0x44);
/// Primary text (lavender-tinted near-white).
const TEXT: egui::Color32 = egui::Color32::from_rgb(0xf4, 0xf2, 0xfb);
/// Secondary text (lavender, never neutral gray).
const MUTED: egui::Color32 = egui::Color32::from_rgb(0xa9, 0xa6, 0xce);
/// Quiet text and captions.
const FAINT: egui::Color32 = egui::Color32::from_rgb(0x7a, 0x77, 0xa6);
/// Ruppy's periwinkle — the one interactive hue in the room.
const ACCENT: egui::Color32 = egui::Color32::from_rgb(0xb9, 0xb5, 0xec);
/// Highlight periwinkle (sparkles, glints).
const ACCENT_HI: egui::Color32 = egui::Color32::from_rgb(0xd9, 0xd6, 0xff);
/// Deep periwinkle (pressed states, gradient ends).
const ACCENT_DEEP: egui::Color32 = egui::Color32::from_rgb(0x8f, 0x8b, 0xd8);
/// Ink on top of an accent fill.
const ON_ACCENT: egui::Color32 = egui::Color32::from_rgb(0x1b, 0x1a, 0x36);
/// Soft contact shadow.
const SHADOW: egui::Color32 = egui::Color32::from_rgba_unmultiplied_const(0x05, 0x05, 0x12, 0x8c);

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
    palette: crate::studio_ui::theme::ThemePalette,
    /// Shown under the recommended entry.
    default: bool,
}

/// The themes the wizard offers, from the same list Settings uses.
///
/// `Dark` is a near-duplicate of Creator and stays in Settings; `Christmas`
/// is seasonal and would be the one loud card in a calm room — it stays in
/// Settings too. Three considered options beat four competing ones.
fn theme_choices() -> Vec<ThemeChoice> {
    crate::studio_ui::theme::builtin_chooser_ids()
        .into_iter()
        .filter(|id| *id != "christmas")
        .enumerate()
        .map(|(i, id)| {
            let (label, palette) = match id {
                "studio" => ("Studio", crate::studio_ui::theme::studio_palette()),
                "light" => ("Light", crate::studio_ui::theme::light_palette()),
                _ => ("Creator", crate::studio_ui::theme::creator_palette()),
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
    /// Smoothed progress-hairline fill.
    progress: f32,
    /// The six Ruppy illustrations, uploaded on first paint. Cheap to clone
    /// (`TextureHandle` is a refcount).
    ruppy: Option<[egui::TextureHandle; 6]>,
    /// Some while the launch flourish after "Finish" is playing.
    launch_at: Option<Instant>,
    /// Some while the spark-burst on the CTA is travelling.
    burst_at: Option<Instant>,
    /// Some while the flourish fades out over the Start Page. The wizard
    /// stops blocking the editor but keeps painting a dying veil until the
    /// fade is done (app draws it after the next screen).
    leaving: Option<Instant>,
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
            theme_gen: crate::studio_ui::theme::generation(),
            progress: 0.0,
            ruppy: None,
            launch_at: None,
            burst_at: None,
            leaving: None,
        }
    }

    /// A wizard that never shows (tests, harnesses, forced runs).
    pub fn hidden() -> Self {
        let mut w = Self::start();
        w.active = false;
        w
    }

    pub fn is_active(&self) -> bool {
        self.active && self.leaving.is_none()
    }

    /// True while the flourish is fading out over the Start Page: the
    /// wizard no longer owns the frame, only the veil.
    pub fn is_leaving(&self) -> bool {
        self.leaving.is_some()
    }

    /// Writes the step-2 draft. The other steps already applied live.
    fn commit_scale(&self) {
        rs::set_ui_scale(if self.scale_auto {
            None
        } else {
            Some(self.scale_pct / 100.0)
        });
    }

    /// Persist and hand over to the Start Page: the screen stays up for a
    /// few frames as a dying veil ([`Welcome::is_leaving`]) instead of
    /// popping out of existence.
    fn finish(&mut self) -> WelcomeAction {
        self.commit_scale();
        rs::set_welcome_done(true);
        self.launch_at = None;
        self.burst_at = None;
        self.leaving = Some(Instant::now());
        WelcomeAction::None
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
        let gen = crate::studio_ui::theme::generation();
        if gen != self.theme_gen {
            self.theme_gen = gen;
            crate::studio_ui::theme::apply_to_egui(ctx);
        }

        let screen = ctx.viewport_rect();
        let anim = motion::enabled();
        let open_elapsed = self.opened_at.elapsed().as_secs_f32();
        let enter = motion::progress(open_elapsed, motion::ENTER);
        let page_elapsed = self.page_at.elapsed().as_secs_f32();
        let page_t = motion::progress(page_elapsed, PAGE_SECS);
        // The step spring: overshoots a touch, which is what makes the page
        // turn feel physical instead of digital.
        let page_spring = if anim { motion::spring(page_t) } else { 1.0 };
        let mut action = WelcomeAction::None;

        let ruppy = self.ruppy_textures(ctx);

        // The exit: the flourish's last pose fades out over whatever comes
        // next (the Start Page). Called every frame; once the veil is gone
        // the wizard is truly over.
        if let Some(at) = self.leaving {
            let et = at.elapsed().as_secs_f32();
            let lt = if anim { (et / LEAVE_SECS).clamp(0.0, 1.0) } else { 1.0 };
            if lt >= 1.0 {
                self.leaving = None;
                self.active = false;
                return WelcomeAction::Finished;
            }
            let alpha = 1.0 - motion::ease_out(lt);
            let order = if account.dialog_open { egui::Order::Middle } else { egui::Order::Foreground };
            egui::Area::new(egui::Id::new("rforge_welcome_leave"))
                .order(order)
                .fixed_pos(screen.min)
                .constrain_to(screen)
                .show(ctx, |ui| {
                    ui.set_min_size(screen.size());
                    ui.set_max_size(screen.size());
                    let _ = ui.interact(screen, ui.id().with("blocker"), Sense::click_and_drag());
                    let mut p = ui.painter().clone();
                    p.set_opacity(alpha);
                    paint_backdrop(&p, screen, open_elapsed + 40.0, anim);
                    let glow_r = screen.width().min(screen.height()) * 0.74;
                    motion::radial_glow(&p, screen.center(), glow_r, ACCENT, 0.30);
                    let img_h = screen.height().clamp(300.0, 560.0) * 0.62;
                    paint_ruppy(
                        &p,
                        &ruppy[R_LAUNCH],
                        Pos2::new(screen.center().x, screen.center().y - screen.height() * 0.075),
                        Vec2::splat(img_h),
                        1.0,
                        1.0,
                    );
                    p.text(
                        Pos2::new(screen.center().x, screen.max.y - screen.height() * 0.155),
                        egui::Align2::CENTER_CENTER,
                        t("Let's build!"),
                        crate::display::extrabold(30.0),
                        motion::fade(TEXT, 1.0),
                    );
                });
            ctx.request_repaint();
            return WelcomeAction::None;
        }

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
                    paint_backdrop(&p, screen, open_elapsed + 40.0, anim);
                    let glow_r = screen.width().min(screen.height()) * (0.40 + 0.34 * lt);
                    motion::radial_glow(&p, screen.center(), glow_r, ACCENT, 0.30);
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
                    // and fading.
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
                                Stroke::new(2.0, motion::fade(if i % 3 == 0 { TEXT } else { ACCENT_HI }, a)),
                            );
                        }
                    }
                    let text_t = motion::ease_out(((lt - 0.30) / 0.42).clamp(0.0, 1.0));
                    if text_t > 0.0 {
                        p.text(
                            Pos2::new(screen.center().x, screen.max.y - screen.height() * 0.155),
                            egui::Align2::CENTER_CENTER,
                            t("Let's build!"),
                            crate::display::extrabold(30.0),
                            motion::fade(TEXT, text_t),
                        );
                    }
                });
            ctx.request_repaint();
            return WelcomeAction::None;
        }

        let dt = ctx.input(|i| i.stable_dt).clamp(0.0, 0.05);
        let target = (self.page + 1) as f32 / STEPS as f32;
        self.progress = motion::chase(self.progress, target, dt, 0.07);

        // Idle cadence: Ruppy bobs and the sparkles breathe at 30 fps; the
        // step turn itself asks for full rate. Interface animations off draws
        // one pose and stops.
        if anim {
            let typing = page_elapsed < 1.15;
            let launch_age = self.burst_at.map(|b| b.elapsed().as_secs_f32()).unwrap_or(1.0);
            if enter < 1.0 || page_t < 1.0 || (self.progress - target).abs() > 0.0005 || typing || launch_age < 0.6 {
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(AMBIENT_MS));
            }
            if account.busy && self.page + 1 == STEPS {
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
                let _ = ui.interact(screen, ui.id().with("blocker"), Sense::click_and_drag());

                let p = ui.painter().clone();
                paint_backdrop(&p, screen, open_elapsed, anim);
                // One ring of warm light rolling out on entry — RForge starting,
                // not a dialog appearing.
                if anim && open_elapsed < 0.95 {
                    let bt = motion::ease_out((open_elapsed / 0.95).clamp(0.0, 1.0));
                    let max_r = screen.width().hypot(screen.height()) * 0.55;
                    let alpha = (1.0 - bt) * (1.0 - bt) * 0.45;
                    if alpha > 0.02 {
                        p.add(egui::Shape::Circle(egui::epaint::CircleShape::stroke(
                            screen.center(),
                            (bt * max_r).max(1.0),
                            Stroke::new(3.0 + 15.0 * (1.0 - bt), motion::fade(ACCENT_HI, alpha)),
                        )));
                    }
                }

                let wide = screen.width() >= WIDE;
                let pad = if screen.width() < 480.0 { 18.0 } else { 28.0 };
                let inner = screen.shrink2(Vec2::new(pad, 0.0));
                let header_h = 58.0;
                let footer_h = 96.0;

                // ---- progress hairline, top edge of the surface ----
                let hair = Rect::from_min_size(
                    Pos2::new(screen.min.x, screen.min.y),
                    Vec2::new(screen.width(), 3.0),
                );
                p.rect_filled(hair, 0.0, LINE);
                let fill_w = screen.width() * self.progress.clamp(0.0, 1.0);
                if fill_w > 1.0 {
                    p.rect_filled(
                        Rect::from_min_size(hair.min, Vec2::new(fill_w, 3.0)),
                        0.0,
                        ACCENT,
                    );
                    // A glint riding the head of the fill.
                    p.circle_filled(Pos2::new(hair.min.x + fill_w, hair.center().y), 5.0, ACCENT_HI);
                }

                ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                    ui.multiply_opacity(enter);
                    ui.spacing_mut().item_spacing.y = 0.0;

                    // ============ header: mark, wordmark, step, skip ============
                    let header = Rect::from_min_size(
                        Pos2::new(inner.min.x, screen.min.y + 10.0),
                        Vec2::new(inner.width(), header_h),
                    );
                    let mut header_ui = ui.new_child(
                        egui::UiBuilder::new().max_rect(header).layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    if self.header(&mut header_ui, &ruppy[R_READY], open_elapsed, anim) {
                        action = self.finish();
                        return;
                    }

                    let body_top = header.max.y + 4.0;
                    let body_bottom = screen.min.y + screen.height() - footer_h;
                    let footer_top = body_bottom;

                    if wide {
                        // ============ two columns: Ruppy | choice ============
                        let left_w = (inner.width() * 0.42).clamp(300.0, 460.0);
                        let left = Rect::from_min_max(Pos2::new(inner.min.x, body_top), Pos2::new(inner.min.x + left_w, body_bottom));
                        let right = Rect::from_min_max(Pos2::new(left.max.x + 26.0, body_top), Pos2::new(inner.max.x, body_bottom));
                        // Hero: glow, Ruppy, bubble.
                        let bob = if anim { (open_elapsed * 1.5).sin() * 6.0 } else { 0.0 };
                        let hop = (1.0 - motion::ease_out(page_t)) * 18.0;
                        let ruppy_h = (left.height() * 0.52).clamp(150.0, 330.0);
                        let rc = Pos2::new(left.center().x, left.min.y + left.height() * 0.30 + bob - hop);
                        paint_hero_glow(&p, rc, ruppy_h, open_elapsed, anim);
                        paint_sparkles(&p, rc, ruppy_h, open_elapsed, anim);
                        let pop = if anim { 0.80 + 0.20 * page_spring } else { 1.0 };
                        paint_ruppy(&p, &ruppy[self.hero_index(account)], rc, Vec2::splat(ruppy_h), pop, 1.0);
                        // Bubble tucked under him, tail reaching up.
                        let bubble = Rect::from_min_max(
                            Pos2::new(left.min.x + 6.0, left.min.y + left.height() * 0.56),
                            Pos2::new(left.min.x + 6.0 + (left.width() * 0.88).clamp(240.0, 380.0), left.min.y + left.height() * 0.56 + 92.0),
                        );
                        paint_bubble(&p, bubble, ruppy_line(self.page, account.signed_in), page_elapsed, anim);
                        // Choice, vertically centred on the right.
                        let mut act = WelcomeAction::None;
                        let mut page_ui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(right)
                                .layout(egui::Layout::top_down(egui::Align::Min)),
                        );
                        page_ui.set_clip_rect(right);
                        page_ui.spacing_mut().item_spacing.y = 10.0;
                        // Vertically centre the choice against Ruppy's column.
                        let content_h = match self.page {
                            0 => 148.0,
                            1 => 240.0,
                            2 => if rs::virtual_mouse_enabled() { 210.0 } else { 110.0 },
                            _ => if account.signed_in { 120.0 } else { 210.0 },
                        };
                        page_ui.add_space(((right.height() - content_h) * 0.5).max(0.0));
                        match self.page {
                            0 => self.page_theme(&mut page_ui),
                            1 => self.page_scale(&mut page_ui),
                            2 => self.page_pointer(&mut page_ui),
                            _ => act = self.page_account(&mut page_ui, account),
                        }
                        if act != WelcomeAction::None {
                            action = act;
                        }
                    } else {
                        // ============ portrait: Ruppy above, choice below ============
                        let hero_h = ((body_bottom - body_top) * 0.42).clamp(150.0, 280.0);
                        let hero = Rect::from_min_max(Pos2::new(inner.min.x, body_top), Pos2::new(inner.max.x, body_top + hero_h));
                        let bob = if anim { (open_elapsed * 1.5).sin() * 5.0 } else { 0.0 };
                        let hop = (1.0 - motion::ease_out(page_t)) * 16.0;
                        let ruppy_h = hero_h * 0.94;
                        let rc = Pos2::new(hero.center().x + hero.width() * 0.14, hero.center().y + bob - hop);
                        paint_hero_glow(&p, rc, ruppy_h, open_elapsed, anim);
                        paint_sparkles(&p, rc, ruppy_h, open_elapsed, anim);
                        let pop = if anim { 0.80 + 0.20 * page_spring } else { 1.0 };
                        paint_ruppy(&p, &ruppy[self.hero_index(account)], rc, Vec2::splat(ruppy_h), pop, 1.0);
                        // Bubble straddling the hero/choice seam, tucked bottom-left.
                        let bubble_w = (hero.width() * 0.72).clamp(240.0, 340.0);
                        let bubble_h = 92.0;
                        let bubble = Rect::from_min_size(
                            Pos2::new(hero.min.x + 2.0, hero.max.y - bubble_h * 0.46),
                            Vec2::new(bubble_w, bubble_h),
                        );
                        paint_bubble(&p, bubble, ruppy_line(self.page, account.signed_in), page_elapsed, anim);
                        // Choice below the bubble.
                        let content_top = bubble.max.y + 8.0;
                        let content_r = Rect::from_min_max(Pos2::new(inner.min.x, content_top), Pos2::new(inner.max.x, body_bottom));
                        // Slide + fade, direction-aware; the spring gives the
                        // overshoot that makes it physical.
                        let slide = if anim { (1.0 - page_spring) * 52.0 * self.dir } else { 0.0 };
                        let shifted = content_r.translate(Vec2::new(slide, 0.0));
                        let mut page_ui = ui.new_child(
                            egui::UiBuilder::new().max_rect(shifted).layout(egui::Layout::top_down(egui::Align::Min)),
                        );
                        page_ui.set_clip_rect(content_r);
                        page_ui.multiply_opacity(if anim { motion::ease_out(page_t) } else { 1.0 });
                        page_ui.spacing_mut().item_spacing.y = 8.0;
                        let mut act = WelcomeAction::None;
                        match self.page {
                            0 => self.page_theme(&mut page_ui),
                            1 => self.page_scale(&mut page_ui),
                            2 => self.page_pointer(&mut page_ui),
                            _ => act = self.page_account(&mut page_ui, account),
                        }
                        if act != WelcomeAction::None {
                            action = act;
                        }
                    }

                    let _ = ui.allocate_rect(
                        Rect::from_min_max(Pos2::new(inner.min.x, body_top), Pos2::new(inner.max.x, body_bottom)),
                        Sense::hover(),
                    );

                    // ============ footer: back circle + one big action ============
                    let footer = Rect::from_min_max(
                        Pos2::new(inner.min.x, footer_top),
                        Pos2::new(inner.max.x, inner.max.y.max(screen.max.y) - 6.0),
                    );
                    let mut f_ui = ui.new_child(
                        egui::UiBuilder::new().max_rect(footer).layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    match self.footer(&mut f_ui) {
                        Footer::None => {}
                        Footer::Back => self.go(self.page.saturating_sub(1)),
                        Footer::Next => {
                            self.burst_at = Some(Instant::now());
                            self.go(self.page + 1);
                        }
                        Footer::Finish => self.begin_launch(),
                    }
                    if let Some(at) = self.burst_at {
                        let age = at.elapsed().as_secs_f32();
                        if age < 0.6 {
                            paint_burst(ui.painter(), footer.center(), age);
                        }
                    }
                });
            });

        action
    }

    fn hero_index(&self, account: AccountStatus) -> usize {
        match self.page {
            0 => R_WELCOME,
            1 => R_CONFIGURATION,
            2 => R_NAVIGATION,
            _ => {
                if account.signed_in {
                    R_VERIFICATION
                } else {
                    R_READY
                }
            }
        }
    }

    // ------------------------------------------------------------------ chrome

    /// Mark, wordmark, step count and the escape hatch. True when Skip was pressed.
    fn header(&mut self, ui: &mut egui::Ui, mark: &egui::TextureHandle, open_elapsed: f32, anim: bool) -> bool {
        let mut skip = false;
        // The mark pops in with the rest of the entrance, then rests.
        let pop = if anim { motion::spring(motion::progress(open_elapsed, 0.62)) } else { 1.0 };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let size = 26.0 + 8.0 * pop;
            let (r, _) = ui.allocate_exact_size(Vec2::splat(size.max(1.0)), Sense::hover());
            paint_ruppy(ui.painter(), mark, r.center(), Vec2::splat(size.max(1.0)), 1.0, 1.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(RichText::new(t("Set up RForge")).font(crate::display::semibold(16.0)).color(TEXT));
                ui.label(
                    RichText::new(format!("{} · {} of {STEPS}", step_labels()[self.page], self.page + 1))
                        .font(crate::display::medium(10.5))
                        .color(FAINT),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ghost_button(ui, &t("Skip setup"), false) {
                    skip = true;
                }
            });
        });
        skip
    }

    fn footer(&mut self, ui: &mut egui::Ui) -> Footer {
        let mut out = Footer::None;
        let h = 58.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            // Back: a quiet 52-point circle, no label. Gone on step one.
            if self.page > 0 {
                if circle_button(ui, "chevron-left", h) {
                    out = Footer::Back;
                }
            }
            let last = self.page + 1 >= STEPS;
            let label = if last { t("Start building") } else { t("Continue") };
            if cta_button(ui, &label, h) {
                out = if last { Footer::Finish } else { Footer::Next };
            }
        });
        out
    }

    // ------------------------------------------------------------------ step 1

    fn page_theme(&mut self, ui: &mut egui::Ui) {
        let choices = theme_choices();
        let avail = ui.available_width();
        let gap = 10.0;
        let cw = ((avail - gap * 2.0) / 3.0).clamp(96.0, 220.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for c in &choices {
                let selected = crate::studio_ui::theme::active_id().eq_ignore_ascii_case(c.id);
                if theme_card(ui, c, selected, cw).clicked() && !selected {
                    crate::studio_ui::theme::set_active(c.id);
                    crate::studio_ui::theme::apply_to_egui(ui.ctx());
                }
            }
        });
    }

    // ------------------------------------------------------------------ step 2

    fn page_scale(&mut self, ui: &mut egui::Ui) {
        // The tile: what the size means, at a glance — a giant Aa.
        let avail = ui.available_width();
        let tile_h = 96.0;
        let (tile, _) = ui.allocate_exact_size(Vec2::new(avail, tile_h), Sense::hover());
        {
            let p = ui.painter().clone();
            p.rect_filled(tile, CornerRadius::same(18), CARD);
            p.rect_stroke(tile, CornerRadius::same(18), Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
            let shown = if self.scale_auto { 100.0f32 } else { self.scale_pct };
            let aa_size = (30.0 * (shown / 100.0) * 2.1).clamp(26.0, 74.0);
            p.text(
                Pos2::new(tile.min.x + 22.0, tile.center().y),
                egui::Align2::LEFT_CENTER,
                "Aa",
                crate::display::extrabold(aa_size),
                ACCENT_HI,
            );
            p.text(
                Pos2::new(tile.max.x - 20.0, tile.center().y - 13.0),
                egui::Align2::RIGHT_CENTER,
                t("Interface size").to_uppercase(),
                crate::display::medium(9.5),
                FAINT,
            );
            p.text(
                Pos2::new(tile.max.x - 20.0, tile.center().y + 12.0),
                egui::Align2::RIGHT_CENTER,
                format!("{}%", shown.round() as u32),
                crate::display::bold(30.0),
                TEXT,
            );
        }
        ui.add_space(8.0);

        // One chunky segmented control — no slider, no 50 % detours.
        const SEGMENTS: [(&str, &str, f32); 3] = [
            ("Compact", "85", 0.85),
            ("Default", "100", 1.00),
            ("Large", "125", 1.25),
        ];
        let selected = if self.scale_auto {
            None
        } else {
            SEGMENTS
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    (self.scale_pct - a.2 * 100.0)
                        .abs()
                        .partial_cmp(&(self.scale_pct - b.2 * 100.0).abs())
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|(i, _)| i)
        };
        ui.add_enabled_ui(!self.scale_auto, |ui| {
            segmented(ui, &SEGMENTS, selected, |i| {
                self.scale_pct = SEGMENTS[i].2 * 100.0;
                self.scale_auto = false;
            });
        });
        ui.add_space(8.0);

        // The escape hatch for hesitant pickers.
        let (r, resp) = ui.allocate_exact_size(Vec2::new(avail, 52.0), Sense::click());
        let hover = motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
        if hover > 0.0 {
            ui.painter().rect_filled(r, CornerRadius::same(14), motion::fade(CARD_HI, hover));
        }
        ui.painter().text(
            Pos2::new(r.min.x + 12.0, r.center().y - 8.0),
            egui::Align2::LEFT_CENTER,
            t("Automatic"),
            crate::display::medium(15.0),
            if self.scale_auto { TEXT } else { MUTED },
        );
        ui.painter().text(
            Pos2::new(r.min.x + 12.0, r.center().y + 11.0),
            egui::Align2::LEFT_CENTER,
            t("Picks a size from your screen's density."),
            crate::display::medium(11.0),
            FAINT,
        );
        toggle_switch(ui, Rect::from_center_size(Pos2::new(r.max.x - 32.0, r.center().y), Vec2::new(54.0, 32.0)), self.scale_auto, resp.id);
        if resp.clicked() {
            self.scale_auto = !self.scale_auto;
        }
    }

    // ------------------------------------------------------------------ step 3

    fn page_pointer(&mut self, ui: &mut egui::Ui) {
        let on = rs::virtual_mouse_enabled();
        let avail = ui.available_width();

        // One big row: the icon in a tinted circle, the opt's own label, a switch.
        let (r, resp) = ui.allocate_exact_size(Vec2::new(avail, 96.0), Sense::click());
        let hover = motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
        {
            let p = ui.painter().clone();
            p.rect_filled(r, CornerRadius::same(18), motion::mix(CARD, CARD_HI, hover));
            p.rect_stroke(r, CornerRadius::same(18), Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
            let badge = Rect::from_center_size(Pos2::new(r.min.x + 44.0, r.center().y), Vec2::splat(52.0));
            p.rect_filled(badge, CornerRadius::same(26), motion::fade(ACCENT, 0.16));
            rustudio_engine::ti::paint(&p, badge.shrink(13.0), "pointer", ACCENT_HI);
            p.text(
                Pos2::new(badge.max.x + 14.0, r.center().y - 10.0),
                egui::Align2::LEFT_CENTER,
                t(rs::opt("virtual_mouse").label),
                crate::display::semibold(16.0),
                TEXT,
            );
            p.text(
                Pos2::new(badge.max.x + 14.0, r.center().y + 11.0),
                egui::Align2::LEFT_CENTER,
                t("Drag anywhere to steer it."),
                crate::display::medium(11.5),
                MUTED,
            );
        }
        toggle_switch(ui, Rect::from_center_size(Pos2::new(r.max.x - 38.0, r.center().y), Vec2::new(54.0, 32.0)), on, resp.id);
        if resp.clicked() {
            rs::set_virtual_mouse_enabled(!on);
        }

        // Sensitivity shows itself only when there is a pointer to steer.
        if on {
            ui.add_space(6.0);
            ui.label(
                RichText::new(t("Sensitivity").to_uppercase())
                    .font(crate::display::medium(9.5))
                    .color(FAINT),
            );
            ui.add_space(2.0);
            let current = rs::virtual_mouse_sensitivity_id();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for id in ["0.75x", "1.0x", "1.5x", "2.0x"] {
                    let selected = current == id;
                    if choice_chip(ui, id, selected).clicked() && !selected {
                        rs::set_virtual_mouse_sensitivity(id);
                    }
                }
            });
        }
    }

    // ------------------------------------------------------------------ step 4

    fn page_account(&mut self, ui: &mut egui::Ui, account: AccountStatus) -> WelcomeAction {
        let mut action = WelcomeAction::None;
        let avail = ui.available_width();

        if account.signed_in {
            // Connection confirmed — the account dialog returns here after login.
            let (r, _) = ui.allocate_exact_size(Vec2::new(avail, 108.0), Sense::hover());
            let p = ui.painter().clone();
            p.rect_filled(r, CornerRadius::same(18), CARD);
            p.rect_stroke(r, CornerRadius::same(18), Stroke::new(1.5, motion::fade(ACCENT, 0.6)), egui::StrokeKind::Inside);
            let badge = Rect::from_center_size(Pos2::new(r.min.x + 46.0, r.center().y), Vec2::splat(54.0));
            p.rect_filled(badge, CornerRadius::same(27), motion::fade(ACCENT, 0.16));
            rustudio_engine::ti::paint(&p, badge.shrink(12.0), "circle-check", ACCENT_HI);
            p.text(
                Pos2::new(badge.max.x + 14.0, r.center().y - 10.0),
                egui::Align2::LEFT_CENTER,
                t("Roblox account connected"),
                crate::display::semibold(16.5),
                TEXT,
            );
            p.text(
                Pos2::new(badge.max.x + 14.0, r.center().y + 11.0),
                egui::Align2::LEFT_CENTER,
                t("Cloud saves and publishing are on."),
                crate::display::medium(11.5),
                MUTED,
            );
            return action;
        }

        let row_h = 92.0;
        // ---- Sign in (the doorway, with the periwinkle emphasis) ----
        let (r, resp) = ui.allocate_exact_size(Vec2::new(avail, row_h), Sense::click());
        let hover = motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
        {
            let p = ui.painter().clone();
            p.rect_filled(r, CornerRadius::same(18), motion::mix(CARD, CARD_HI, hover));
            p.rect_stroke(r, CornerRadius::same(18), Stroke::new(1.5, motion::fade(ACCENT, 0.55 + 0.35 * hover)), egui::StrokeKind::Inside);
            let badge = Rect::from_center_size(Pos2::new(r.min.x + 46.0, r.center().y), Vec2::splat(52.0));
            p.rect_filled(badge, CornerRadius::same(26), motion::fade(ACCENT, 0.18));
            rustudio_engine::ti::paint(&p, badge.shrink(12.0), "cloud", ACCENT_HI);
            p.text(
                Pos2::new(badge.max.x + 14.0, r.center().y - 10.0),
                egui::Align2::LEFT_CENTER,
                t("Sign in to Roblox"),
                crate::display::semibold(17.0),
                TEXT,
            );
            p.text(
                Pos2::new(badge.max.x + 14.0, r.center().y + 11.0),
                egui::Align2::LEFT_CENTER,
                t("Publish, cloud saves and Team Create."),
                crate::display::medium(11.5),
                MUTED,
            );
            rustudio_engine::ti::paint(
                &p,
                Rect::from_center_size(Pos2::new(r.max.x - 22.0, r.center().y), Vec2::splat(18.0)),
                "chevron-right",
                ACCENT_HI,
            );
        }
        if resp.clicked() && !account.busy {
            action = WelcomeAction::SignIn;
        }
        ui.add_space(10.0);

        // ---- Keep it local (the quiet alternative) ----
        let (r, resp) = ui.allocate_exact_size(Vec2::new(avail, row_h), Sense::click());
        let hover = motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
        {
            let p = ui.painter().clone();
            p.rect_filled(r, CornerRadius::same(18), motion::mix(CARD, CARD_HI, hover));
            p.rect_stroke(r, CornerRadius::same(18), Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
            let badge = Rect::from_center_size(Pos2::new(r.min.x + 46.0, r.center().y), Vec2::splat(52.0));
            p.rect_filled(badge, CornerRadius::same(26), CARD_HI);
            rustudio_engine::ti::paint(&p, badge.shrink(12.0), "device-floppy", MUTED);
            p.text(
                Pos2::new(badge.max.x + 14.0, r.center().y - 10.0),
                egui::Align2::LEFT_CENTER,
                t("Continue offline"),
                crate::display::semibold(17.0),
                TEXT,
            );
            p.text(
                Pos2::new(badge.max.x + 14.0, r.center().y + 11.0),
                egui::Align2::LEFT_CENTER,
                t("Local .rbxl files — nothing leaves your device."),
                crate::display::medium(11.5),
                MUTED,
            );
            rustudio_engine::ti::paint(
                &p,
                Rect::from_center_size(Pos2::new(r.max.x - 22.0, r.center().y), Vec2::splat(18.0)),
                "chevron-right",
                FAINT,
            );
        }
        if resp.clicked() {
            self.begin_launch();
        }

        if account.busy {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(18.0).color(ACCENT));
                ui.add_space(8.0);
                ui.label(RichText::new(t("Waiting for Roblox…")).font(crate::display::medium(13.0)).color(TEXT));
            });
            ui.add_space(6.0);
            if ghost_button(ui, &t("Show the sign-in window"), true) {
                action = WelcomeAction::SignIn;
            }
        }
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

/// Which illustration Ruppy wears on this step.
fn ruppy_line(page: usize, signed_in: bool) -> std::borrow::Cow<'static, str> {
    match page {
        0 => t("Hi! I'm Ruppy. Pick the look of RForge."),
        1 => t("Pick the size that feels right."),
        2 => t("Flip it on — steer with your finger."),
        _ => {
            if signed_in {
                t("You're signed in — let's build!")
            } else {
                t("Sign in, or build offline.")
            }
        }
    }
}

fn step_labels() -> [std::borrow::Cow<'static, str>; STEPS] {
    [t("Appearance"), t("Display"), t("Controls"), t("Account")]
}

// ---------------------------------------------------------------- controls

/// A quiet text button (skip, secondary links). 44-point hit area.
fn ghost_button(ui: &mut egui::Ui, label: &str, accent: bool) -> bool {
    let h = 44.0;
    let font = crate::display::medium(12.5);
    let tw = ui.fonts_mut(|f| f.layout_no_wrap(label.to_string(), font.clone(), TEXT).size().x);
    let (r, resp) = ui.allocate_exact_size(Vec2::new(tw + 22.0, h), Sense::click());
    let hover = motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
    if hover > 0.02 {
        ui.painter().rect_filled(r.shrink2(Vec2::new(4.0, 8.0)), CornerRadius::same(12), motion::fade(CARD_HI, hover));
    }
    ui.painter().text(
        r.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font,
        if accent { ACCENT_HI } else { MUTED },
    );
    resp.clicked()
}

/// A 52-point quiet circle holding one glyph (Back).
fn circle_button(ui: &mut egui::Ui, icon: &str, h: f32) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(h, h), Sense::click());
    let hover = motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
    ui.painter().rect_filled(r, CornerRadius::same((h * 0.5) as u8), motion::mix(CARD, CARD_HI, hover));
    ui.painter().rect_stroke(
        r,
        CornerRadius::same((h * 0.5) as u8),
        Stroke::new(1.0, LINE),
        egui::StrokeKind::Inside,
    );
    rustudio_engine::ti::paint(
        ui.painter(),
        Rect::from_center_size(r.center(), Vec2::splat(24.0)),
        icon,
        motion::mix(TEXT, ACCENT_HI, hover),
    );
    resp.clicked()
}

/// The one loud thing on the screen: full-width, thumb-tall, ink on Ruppy
/// periwinkle. Pressed, it gathers itself inward like a real button.
fn cta_button(ui: &mut egui::Ui, label: &str, h: f32) -> bool {
    let width = ui.available_width().max(60.0);
    let (r, resp) = ui.allocate_exact_size(Vec2::new(width, h), Sense::click());
    let hover = motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
    let press = motion::press(ui.ctx(), resp.id.with("prs"), resp.is_pointer_button_down_on());
    let rr = motion::scale_about(r, motion::press_scale(press), r.center());
    let p = ui.painter().clone();
    // Drop shadow, painted as a soft offset plate.
    p.rect_filled(rr.translate(Vec2::new(0.0, 3.0)), CornerRadius::same(17), SHADOW);
    p.rect_filled(rr, CornerRadius::same(17), motion::mix(ACCENT, ACCENT_HI, hover));
    // Top inner highlight — the plate catches the light.
    p.line_segment(
        [Pos2::new(rr.min.x + 14.0, rr.min.y + 1.5), Pos2::new(rr.max.x - 14.0, rr.min.y + 1.5)],
        Stroke::new(1.5, motion::fade(egui::Color32::WHITE, 0.45)),
    );
    p.text(
        rr.center(),
        egui::Align2::CENTER_CENTER,
        label,
        crate::display::bold(17.0),
        ON_ACCENT,
    );
    resp.clicked()
}

/// A selectable pill for the sensitivity row: big type, thumb-tall.
fn choice_chip(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    let font = crate::display::bold(14.0);
    let tw = ui.fonts_mut(|f| f.layout_no_wrap(label.to_string(), font.clone(), TEXT).size().x);
    let (r, resp) = ui.allocate_exact_size(Vec2::new(tw + 36.0, 44.0), Sense::click());
    let hover = motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
    let p = ui.painter().clone();
    if selected {
        p.rect_filled(r, CornerRadius::same(22), ACCENT);
    } else {
        p.rect_filled(r, CornerRadius::same(22), motion::mix(CARD, CARD_HI, hover));
        p.rect_stroke(r, CornerRadius::same(22), Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
    }
    p.text(
        r.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font,
        if selected { ON_ACCENT } else { TEXT },
    );
    resp
}

/// Three equal pills in a recessed track — the whole "interface size" question
/// as one gesture.
fn segmented(
    ui: &mut egui::Ui,
    items: &[(&str, &str, f32); 3],
    selected: Option<usize>,
    mut on_pick: impl FnMut(usize),
) {
    let h = 58.0;
    let (track, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(track, CornerRadius::same(17), INK_BOT);
    p.rect_stroke(track, CornerRadius::same(17), Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
    let gap = 6.0;
    let pw = (track.width() - gap * 4.0) / 3.0;
    for (i, (name, pct, _)) in items.iter().enumerate() {
        let cell = Rect::from_min_size(
            Pos2::new(track.min.x + gap + i as f32 * (pw + gap), track.min.y + gap),
            Vec2::new(pw, h - gap * 2.0),
        );
        let id = egui::Id::new(("rforge_seg", i));
        let resp = ui.interact(cell, id, Sense::click());
        let on = selected == Some(i);
        let hover = motion::hover(ui.ctx(), id.with("hov"), resp.hovered());
        // The selected pill slides in with a spring rather than blinking.
        let fill_t = motion::spring_value(ui.ctx(), id.with("fill"), on, 0.32);
        if fill_t > 0.02 {
            p.rect_filled(cell, CornerRadius::same(12), motion::fade(ACCENT, fill_t));
        } else if hover > 0.02 {
            p.rect_filled(cell, CornerRadius::same(12), motion::fade(CARD_HI, hover));
        }
        let ink = if fill_t > 0.5 { ON_ACCENT } else { MUTED };
        p.text(
            Pos2::new(cell.center().x, cell.center().y - 7.0),
            egui::Align2::CENTER_CENTER,
            t(name),
            crate::display::bold(13.5),
            ink,
        );
        p.text(
            Pos2::new(cell.center().x, cell.center().y + 11.0),
            egui::Align2::CENTER_CENTER,
            format!("{pct}%"),
            crate::display::medium(9.5),
            if fill_t > 0.5 { motion::fade(ON_ACCENT, 0.75) } else { FAINT },
        );
        if resp.clicked() {
            on_pick(i);
        }
    }
}

/// The big, unmistakable switch: 54×32, periwinkle when on.
fn toggle_switch(ui: &mut egui::Ui, track: Rect, on: bool, id: egui::Id) {
    let p = ui.painter().clone();
    let t = motion::flip(ui.ctx(), id, on, motion::PRESS);
    let radius = (track.height() * 0.5) as u8;
    p.rect_filled(track, CornerRadius::same(radius), motion::mix(INK_BOT, ACCENT, t));
    p.rect_stroke(track, CornerRadius::same(radius), Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
    let knob_r = track.height() * 0.36;
    let travel = track.width() - knob_r * 2.0 - 8.0;
    let cx = track.min.x + 4.0 + knob_r + travel * t;
    p.circle_filled(Pos2::new(cx + 1.0, track.center().y + 1.0), knob_r, SHADOW);
    p.circle_filled(Pos2::new(cx, track.center().y), knob_r, egui::Color32::WHITE);
}

// ------------------------------------------------------------- painters

/// Deep indigo sky: a vertical fall of ink with one slow-breathing corner of
/// periwinkle, so the backdrop feels like the illustration's own world.
fn paint_backdrop(p: &egui::Painter, rect: Rect, elapsed: f32, anim: bool) {
    motion::gradient(p, rect, INK_TOP, INK_BOT, false);
    let peak = if anim { 0.055 + 0.025 * (elapsed * 0.5).sin().abs() } else { 0.06 };
    motion::radial_glow(
        p,
        Pos2::new(rect.min.x + rect.width() * 0.88, rect.min.y + rect.height() * 0.10),
        rect.width() * 0.42,
        ACCENT,
        peak,
    );
    // A whisper of light along the very top edge — the surface is lit from above.
    p.line_segment(
        [rect.min + Vec2::new(0.0, 0.5), Pos2::new(rect.max.x, rect.min.y + 0.5)],
        Stroke::new(1.0, motion::fade(ACCENT_HI, 0.10)),
    );
}

/// The pool of light under and behind Ruppy — periwinkle, matching his sparkles.
fn paint_hero_glow(p: &egui::Painter, center: Pos2, base: f32, elapsed: f32, anim: bool) {
    let breathe = if anim { 1.0 + 0.07 * (elapsed * 1.35).sin() } else { 1.0 };
    motion::radial_glow(p, center, base * 0.95 * breathe, ACCENT, 0.30);
    motion::radial_glow(p, Pos2::new(center.x, center.y + base * 0.18), base * 0.52 * breathe, ACCENT_HI, 0.18);
}

/// Six four-point stars drifting around the hero, twinkling out of phase.
fn paint_sparkles(p: &egui::Painter, center: Pos2, base: f32, elapsed: f32, anim: bool) {
    const SPARKS: [(f32, f32, f32, f32, f32); 6] = [
        (-1.05, 0.46, 6.0, 0.0, 1.6),
        (-0.48, 0.66, 4.0, 1.3, 2.2),
        (-2.10, 0.55, 5.0, 2.1, 1.8),
        (0.62, 0.52, 5.2, 0.7, 2.0),
        (1.30, 0.38, 3.6, 1.8, 1.5),
        (2.45, 0.62, 3.2, 2.9, 2.4),
    ];
    for (ang, dist, size, phase, speed) in SPARKS {
        let tw = if anim { ((elapsed * speed + phase).sin() * 0.5 + 0.5) } else { 0.9 };
        let a = 0.10 + 0.80 * tw * tw;
        let d = base * dist;
        let pos = Pos2::new(center.x + ang.cos() * d, center.y + ang.sin() * d * 0.92);
        let s = size * (0.70 + 0.55 * tw);
        star4(p, pos, s, motion::fade(ACCENT_HI, a));
    }
}

/// A four-point sparkle: a squashed octagon, like the ones in the artwork.
fn star4(p: &egui::Painter, pos: Pos2, r: f32, color: egui::Color32) {
    if r <= 0.5 {
        return;
    }
    let k = r * 0.30;
    let pts = vec![
        Pos2::new(pos.x, pos.y - r),
        Pos2::new(pos.x + k, pos.y - k),
        Pos2::new(pos.x + r, pos.y),
        Pos2::new(pos.x + k, pos.y + k),
        Pos2::new(pos.x, pos.y + r),
        Pos2::new(pos.x - k, pos.y + k),
        Pos2::new(pos.x - r, pos.y),
        Pos2::new(pos.x - k, pos.y - k),
    ];
    p.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}

/// Ruppy himself, scaled about his center with alpha early-out.
fn paint_ruppy(p: &egui::Painter, tex: &egui::TextureHandle, center: Pos2, size: Vec2, scale: f32, alpha: f32) {
    if alpha <= 0.01 {
        return;
    }
    let size = size * scale.max(0.01);
    let r = Rect::from_center_size(center, size);
    p.image(
        tex.id(),
        r,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        motion::fade(egui::Color32::WHITE, alpha.clamp(0.0, 1.0)),
    );
}

/// The speech bubble: a light lavender plate, a small tail reaching up toward
/// Ruppy, and words that land one by one — the way a friend talks, not the
/// way a tooltip renders.
fn paint_bubble(p: &egui::Painter, rect: Rect, text: std::borrow::Cow<'_, str>, elapsed_since_step: f32, anim: bool) {
    let radius = CornerRadius::same(16);
    // Tail first so the plate covers its base.
    let tail_x = rect.min.x + rect.width() * 0.62;
    p.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(tail_x - 16.0, rect.min.y + 2.0),
            Pos2::new(tail_x + 16.0, rect.min.y + 2.0),
            Pos2::new(tail_x + 3.0, rect.min.y - 15.0),
        ],
        BUBBLE_TOP,
        Stroke::NONE,
    ));
    // Plate: the light lavender body with a top light-catch, rim of soft ink.
    p.rect_filled(rect, radius, BUBBLE_BOT);
    p.line_segment(
        [Pos2::new(rect.min.x + 12.0, rect.min.y + 1.2), Pos2::new(rect.max.x - 12.0, rect.min.y + 1.2)],
        Stroke::new(1.6, motion::fade(egui::Color32::WHITE, 0.55)),
    );
    p.rect_stroke(rect, radius, Stroke::new(1.0, motion::fade(ON_ACCENT, 0.12)), egui::StrokeKind::Inside);

    let font = crate::display::semibold(15.0);
    let avail_w = rect.width() - 34.0;
    let line_h = 22.0;
    let space_w = p.layout_no_wrap(" ".to_string(), font.clone(), BUBBLE_INK).size().x;
    let words: Vec<&str> = text.split_whitespace().collect();

    // Greedy wrap into lines of (word, width).
    let mut lines: Vec<Vec<(&str, f32)>> = Vec::new();
    let mut cur: Vec<(&str, f32)> = Vec::new();
    let mut cur_w = 0.0f32;
    for &word in &words {
        let ww = p.layout_no_wrap(word.to_string(), font.clone(), BUBBLE_INK).size().x;
        let extra = if cur.is_empty() { ww } else { space_w + ww };
        if cur_w + extra > avail_w && !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
            cur_w = 0.0;
        }
        cur_w += if cur.is_empty() { ww } else { space_w + ww };
        cur.push((word, ww));
    }
    if !cur.is_empty() {
        lines.push(cur);
    }

    let block_h = lines.len() as f32 * line_h;
    let mut y = rect.center().y - block_h * 0.5 + line_h * 0.5;
    let mut word_index = 0usize;
    for line in &lines {
        let line_w: f32 = line.iter().map(|(_, w)| w).sum::<f32>() + space_w * (line.len().saturating_sub(1)) as f32;
        let mut x = rect.center().x - line_w * 0.5;
        for (word, ww) in line {
            let t = if anim {
                motion::ease_out(((elapsed_since_step - word_index as f32 * WORD_STAGGER) / 0.30).clamp(0.0, 1.0))
            } else {
                1.0
            };
            let dy = (1.0 - t) * 5.0;
            if t > 0.005 {
                p.text(
                    Pos2::new(x, y + dy),
                    egui::Align2::LEFT_CENTER,
                    *word,
                    font.clone(),
                    motion::fade(BUBBLE_INK, t),
                );
            }
            x += ww + space_w;
            word_index += 1;
        }
        y += line_h;
    }
}

/// Sparks flying out of the CTA on a step change — one quick radial breath.
fn paint_burst(p: &egui::Painter, pos: Pos2, age: f32) {
    let t = (age / 0.55).clamp(0.0, 1.0);
    let e = motion::ease_out(t);
    let alpha = (1.0 - t) * 0.85;
    if alpha <= 0.02 {
        return;
    }
    const N: usize = 12;
    for i in 0..N {
        let ang = i as f32 * (std::f32::consts::TAU / N as f32) + 0.35;
        let dir = Vec2::new(ang.cos(), ang.sin());
        let inner = pos + dir * (20.0 + 150.0 * e);
        let outer = pos + dir * (34.0 + 150.0 * e + 12.0 * (1.0 - e));
        let color = if i % 3 == 0 { TEXT } else { ACCENT_HI };
        p.line_segment([inner, outer], Stroke::new(2.2, motion::fade(color, alpha)));
    }
}

/// One theme option: a live miniature of the editor painted in that theme,
/// the name in Epilogue, and the Recommended pill on the default. Selection is
/// periwinkle — nothing else in the wizard competes with it.
fn theme_card(ui: &mut egui::Ui, c: &ThemeChoice, selected: bool, w: f32) -> egui::Response {
    let h = 132.0;
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let hover = motion::hover(ui.ctx(), resp.id.with("hov"), resp.hovered());
    let p = ui.painter().clone();
    let rr = CornerRadius::same(14);

    if selected {
        motion::radial_glow(&p, r.center(), r.width().max(r.height()) * 0.95, ACCENT, 0.20);
    }
    p.rect_filled(r, rr, motion::mix(CARD, CARD_HI, hover));
    p.rect_stroke(
        r,
        rr,
        Stroke::new(if selected { 2.0 } else { 1.0 }, if selected { ACCENT } else { LINE }),
        egui::StrokeKind::Inside,
    );

    // The preview: title bar with traffic dots, sidebar, three code lines and a
    // hero button — drawn in the candidate palette so the cards read at a glance.
    let pv = Rect::from_min_size(r.min + Vec2::new(11.0, 11.0), Vec2::new(r.width() - 22.0, 62.0));
    let q = &c.palette;
    p.rect_filled(pv, CornerRadius::same(6), q.canvas);
    let bar = Rect::from_min_size(pv.min, Vec2::new(pv.width(), 11.0));
    p.rect_filled(bar, CornerRadius::same(6), q.bar);
    p.rect_filled(
        Rect::from_min_max(Pos2::new(pv.min.x, bar.max.y - 3.0), Pos2::new(pv.max.x, bar.max.y)),
        0.0,
        q.bar,
    );
    for i in 0..3 {
        p.circle_filled(Pos2::new(pv.min.x + 7.0 + i as f32 * 6.0, bar.center().y), 1.6, q.text_dim);
    }
    let rail_w = pv.width() * 0.26;
    let rail = Rect::from_min_max(Pos2::new(pv.min.x, bar.max.y), Pos2::new(pv.min.x + rail_w, pv.max.y));
    p.rect_filled(rail, 0.0, q.start_sidebar);
    for i in 0..3 {
        let row = Rect::from_min_size(
            Pos2::new(rail.min.x + 4.0, rail.min.y + 5.0 + i as f32 * 9.0),
            Vec2::new(rail.width() - 8.0, 4.0),
        );
        p.rect_filled(row, CornerRadius::same(2), if i == 0 { q.accent_soft } else { q.pill_bg });
    }
    let body = Rect::from_min_max(Pos2::new(rail.max.x + 5.0, bar.max.y + 5.0), pv.max - Vec2::new(5.0, 5.0));
    for i in 0..3 {
        let row = Rect::from_min_size(
            Pos2::new(body.min.x, body.min.y + i as f32 * 9.5),
            Vec2::new(body.width() * (0.92 - i as f32 * 0.18), 5.0),
        );
        p.rect_filled(row, CornerRadius::same(2), q.panel_alt);
    }
    let btn = Rect::from_min_size(Pos2::new(body.max.x - 30.0, body.max.y - 9.0), Vec2::new(30.0, 9.0));
    p.rect_filled(btn, CornerRadius::same(3), q.accent_hero);

    // Name.
    p.text(
        Pos2::new(r.min.x + 13.0, pv.max.y + 17.0),
        egui::Align2::LEFT_CENTER,
        c.label,
        crate::display::bold(14.0),
        TEXT,
    );
    if c.default {
        p.text(
            Pos2::new(r.min.x + 13.0, pv.max.y + 33.0),
            egui::Align2::LEFT_CENTER,
            t("Recommended").to_uppercase(),
            crate::display::medium(8.0),
            ACCENT_HI,
        );
    }

    // Selected: a periwinkle check in the corner.
    if selected {
        let tick = Rect::from_center_size(Pos2::new(r.max.x - 16.0, r.min.y + 16.0), Vec2::splat(21.0));
        p.circle_filled(tick.center(), 10.5, ACCENT);
        rustudio_engine::ti::paint(&p, tick.shrink(3.0), "check", ON_ACCENT);
    }
    resp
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
            "device-floppy",
            "chevron-left",
            "chevron-right",
            "pointer",
        ] {
            assert!(rustudio_engine::ti::has(name), "missing icon: {name}");
        }
    }
}
