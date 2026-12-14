//! Keep plugin work, a running playtest and Team Create going on the main
//! thread when the window stops receiving redraws (another workspace, minimized).
//! On macOS, App Nap can still delay event-loop wakeups while the app is hidden.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use eframe::{egui, App, CreationContext, EframeWinitApplication, NativeOptions, UserEvent};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::WindowId;

use crate::app::RustudioApp;

// Both eframe and the deadline callback access the app on the event-loop thread.
struct SharedApp(Rc<RefCell<RustudioApp>>);

thread_local! {
    static UI_MS: Cell<f64> = const { Cell::new(0.0) };
    static PLAY_ACTIVE: Cell<bool> = const { Cell::new(false) };
    static BREAKDOWN_LOG_AT: Cell<Option<Instant>> = const { Cell::new(None) };
    static PAINT_TIMING: Cell<Option<eframe::egui_wgpu::winit::PaintTimings>> = const { Cell::new(None) };
}

fn record_paint_timing(t: eframe::egui_wgpu::winit::PaintTimings) {
    if t.viewport_id != egui::ViewportId::ROOT {
        return;
    }
    PAINT_TIMING.with(|slot| slot.set(Some(t)));
    rustudio_core::bench::add("egui_paint_prepare", f64::from(t.prepare_ms), 1);
    rustudio_core::bench::add("egui_surface_acquire", f64::from(t.acquire_ms), 1);
    rustudio_core::bench::add("egui_encode", f64::from(t.encode_ms), 1);
    rustudio_core::bench::add("egui_queue_submit", f64::from(t.submit_ms), 1);
    rustudio_core::bench::add("egui_present", f64::from(t.present_ms), 1);
    rustudio_core::bench::add("egui_paint_total", f64::from(t.total_ms), 1);
}

impl App for SharedApp {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.0.borrow_mut().raw_input_hook(ctx, raw);
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.0.borrow_mut().logic(ctx, frame);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let root = ui.ctx().viewport_id() == egui::ViewportId::ROOT;
        if root {
            PLAY_ACTIVE.with(|active| active.set(self.0.borrow().ed.game.is_playing()));
        }
        let started = (root && rustudio_core::bench::spike_tracing()).then(Instant::now);
        self.0.borrow_mut().ui(ui, frame);
        if let Some(started) = started {
            UI_MS.with(|ms| ms.set(started.elapsed().as_secs_f64() * 1000.0));
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.0.borrow_mut().save(storage);
    }

    fn auto_save_interval(&self) -> Duration {
        self.0.borrow().auto_save_interval()
    }

    fn persist_egui_memory(&self) -> bool {
        self.0.borrow().persist_egui_memory()
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        self.0.borrow().clear_color(visuals)
    }

    fn on_exit(&mut self) {
        self.0.borrow_mut().on_exit();
    }
}

pub fn run(
    name: &str,
    mut options: NativeOptions,
    create: impl FnOnce(
        &CreationContext<'_>,
    ) -> Result<Box<RustudioApp>, Box<dyn std::error::Error + Send + Sync>>,
) -> eframe::Result {
    let mut builder = EventLoop::<UserEvent>::with_user_event();
    #[cfg(target_os = "android")]
    let mut builder = {
        use winit::platform::android::EventLoopBuilderExtAndroid as _;
        let android_app = options.android_app.take().ok_or_else(|| {
            eframe::Error::AppCreation("NativeOptions is missing required android_app".into())
        })?;
        builder.with_android_app(android_app)
    };
    if let Some(hook) = options.event_loop_builder.take() {
        hook(&mut builder);
    }
    let event_loop = builder.build()?;
    eframe::egui_wgpu::winit::set_paint_timing_hook(record_paint_timing);
    // Mailbox doesn't hold frames back to the refresh: pace them ourselves,
    // except on Wayland where egui-wgpu calls window.pre_present_notify() every
    // frame and winit already holds RedrawRequested until the compositor's
    // wl_surface.frame callback (the exact display refresh). A second timer on
    // top of wl_surface.frame drifts past vblank and drops frames to half rate.
    let pace_refresh = !is_wayland(&event_loop)
        && options.wgpu_options.surface.present_mode == eframe::egui_wgpu::wgpu::PresentMode::Mailbox;
    let app_handle = RefCell::new(None);
    let initialized = Cell::new(false);
    let eframe = eframe::create_native(
        name,
        options,
        Box::new(|cc| {
            let app = create(cc)?;
            initialized.set(true);
            let app = Rc::new(RefCell::new(*app));
            *app_handle.borrow_mut() = Some(Rc::downgrade(&app));
            Ok(Box::new(SharedApp(app)))
        }),
        &event_loop,
    );
    event_loop.run_app(&mut NativeLoop {
        eframe,
        app_handle: &app_handle,
        root_window: None,
        wheel_received: None,
        last_wheel: None,
        pace_refresh,
        refresh_mhz: None,
        pace_next: None,
        #[cfg(target_os = "android")]
        deferred_redraw: false,
        last_redraw_start: None,
        last_redraw_end: None,
        redraw_cadence_ms: 0.0,
        redraw_gap_ms: 0.0,
        previous_continuous_redraw: false,
        idle_since: None,
        redraw_wanted: None,
    })?;
    // create_native logs its initialization error before exiting the loop.
    // Preserve a failing exit status even though it only exposes winit's result.
    if !initialized.get() {
        return Err(eframe::Error::AppCreation(
            "eframe failed to initialize the editor".into(),
        ));
    }
    Ok(())
}

struct NativeLoop<'a> {
    eframe: EframeWinitApplication<'a>,
    app_handle: &'a RefCell<Option<Weak<RefCell<RustudioApp>>>>,
    root_window: Option<WindowId>,
    wheel_received: Option<Instant>,
    last_wheel: Option<Instant>,
    /// Mailbox presentation on platforms without compositor frame callbacks
    /// (X11, Windows, macOS): an Unlimited frame limit means the display's
    /// refresh rate, as Studio's own frame cap does, so the GPU never runs
    /// unbounded (FIFO did this pacing by blocking the main thread).
    pace_refresh: bool,
    /// (when read, mHz): the fastest connected display, re-read every 2 s.
    refresh_mhz: Option<(Instant, u32)>,
    /// Phase-locked next redraw deadline for software frame pacing (explicit
    /// 60/30 FPS cap, or Mailbox on non-Wayland platforms).
    pace_next: Option<Instant>,
    /// Android input can make eframe request RedrawRequested at `Instant::now`,
    /// outside UserEvent::RequestRepaint. Coalesce those early redraws until
    /// the real cap deadline without blocking the ALooper thread.
    #[cfg(target_os = "android")]
    deferred_redraw: bool,
    /// Per-redraw stall attribution (Android work spikes, plus continuous
    /// cadence in Play or while the Dev Log is open).
    last_redraw_start: Option<Instant>,
    last_redraw_end: Option<Instant>,
    redraw_cadence_ms: f64,
    redraw_gap_ms: f64,
    previous_continuous_redraw: bool,
    /// When the loop last went idle (--bench sleep accounting).
    idle_since: Option<Instant>,
    /// The earliest root redraw asked for and not yet drawn (hidden-window
    /// detection: app.rs tick_between_frames).
    redraw_wanted: Option<Instant>,
}

/// How long an asked-for redraw may stay undrawn before the window counts as hidden.
const HIDDEN_AFTER: Duration = Duration::from_millis(250);

impl ApplicationHandler<UserEvent> for NativeLoop<'_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.eframe.resumed(event_loop);
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        self.root_window = None;
        self.wheel_received = None;
        self.last_wheel = None;
        self.pace_next = None;
        #[cfg(target_os = "android")]
        {
            self.deferred_redraw = false;
        }
        self.last_redraw_start = None;
        self.last_redraw_end = None;
        self.previous_continuous_redraw = false;
        PLAY_ACTIVE.with(|active| active.set(false));
        self.redraw_wanted = None;
        self.eframe.suspended(event_loop);
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        self.eframe.exiting(event_loop);
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        // --bench: how long the loop slept, and how much of that was a
        // deadline it set itself (the frame limit) rather than events.
        if let Some(at) = self.idle_since.take() {
            let ms = at.elapsed().as_secs_f64() * 1000.0;
            rustudio_core::bench::add(
                if matches!(cause, StartCause::ResumeTimeReached { .. }) { "loop_sleep_deadline" } else { "loop_sleep_events" },
                ms,
                1,
            );
        }
        self.eframe.new_events(event_loop, cause);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let redraw = matches!(event, WindowEvent::RedrawRequested);
        if redraw && self.root_window.is_none() {
            self.root_window = Some(id);
        }
        let root = self.root_window == Some(id);
        let wheel = root && matches!(event, WindowEvent::MouseWheel { .. });
        let trace_wheel = wheel && wheel_trace_enabled();
        let received = wheel.then(Instant::now);
        if trace_wheel {
            self.wheel_received = received;
        }
        // Wayland can defer request_redraw until a compositor callback.
        // Submit isolated wheel input now. Frequent wheel events use winit's
        // normal coalescing, and Play retains its simulation cadence.
        let idle_wheel = cfg!(target_os = "linux") && received.is_some_and(|now| {
            let isolated = self.last_wheel.replace(now).is_none_or(|last| now - last >= Duration::from_millis(60));
            isolated && self.app_handle.borrow().as_ref().and_then(Weak::upgrade).is_some_and(|app| {
                !app.borrow().ed.game.is_playing()
            })
        });
        let mut redraw_started = None;
        if root && redraw {
            let now = Instant::now();
            let period = self.pace_period(event_loop);
            #[cfg(target_os = "android")]
            {
                // eframe turns input requiring repaint into RepaintNext(now),
                // bypassing UserEvent pacing. Do not let each touch sample
                // move pace_next forward and produce 9-14 ms frames under a
                // 16.67 ms cap. The input event itself was already delivered.
                if let Some(due) = early_redraw_deadline(
                    now,
                    period,
                    self.pace_next,
                    self.last_ui_frame(),
                ) {
                    self.deferred_redraw = true;
                    event_loop.set_control_flow(ControlFlow::WaitUntil(due));
                    rustudio_core::bench::add("event: pace input coalesced", 1.0, 1);
                    return;
                }
                self.deferred_redraw = false;
            }
            let started = Instant::now();
            self.redraw_cadence_ms = self
                .last_redraw_start
                .replace(started)
                .map_or(0.0, |last| started.saturating_duration_since(last).as_secs_f64() * 1000.0);
            self.redraw_gap_ms = self.last_redraw_end.map_or(0.0, |last| {
                started.saturating_duration_since(last).as_secs_f64() * 1000.0
            });
            redraw_started = Some(started);
            UI_MS.with(|ms| ms.set(0.0));
            PAINT_TIMING.with(|slot| slot.set(None));
            self.pace_next = period.map(|period| {
                #[cfg(target_os = "android")]
                {
                    rustudio_core::bench::add(
                        "android_pace_period",
                        period.as_secs_f64() * 1000.0,
                        1,
                    );
                    if let Some(late) = self.pace_next.and_then(|due| now.checked_duration_since(due)) {
                        rustudio_core::bench::add(
                            "android_pace_reanchor",
                            late.as_secs_f64() * 1000.0,
                            1,
                        );
                    }
                }
                next_paced_deadline(self.pace_next, now, period)
            });
            // The display frame starts with the redraw (UI, paint, present);
            // app.rs leaves the boundary to this loop when it runs.
            NATIVE_FRAMES.store(true, std::sync::atomic::Ordering::Relaxed);
            rustudio_core::profiler::frame(rustudio_core::profiler::FrameKind::Render);
        }
        let _redraw = rustudio_core::bench::scope(if redraw { "native_redraw" } else { "loop_window_event" });
        self.eframe.window_event(event_loop, id, event);
        if idle_wheel && !event_loop.exiting() {
            self.eframe.window_event(event_loop, id, WindowEvent::RedrawRequested);
        }
        if let Some(started) = redraw_started {
            self.finish_redraw(started);
        }
        if root && (redraw || idle_wheel) {
            if let Some(received) = self.wheel_received.take() {
                eprintln!("[wheel] window event to present return {:.2} ms (immediate {idle_wheel})",
                    received.elapsed().as_secs_f64() * 1000.0);
            }
        }
    }

    fn device_event(&mut self, event_loop: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        let _s = rustudio_core::bench::scope("loop_device_event");
        self.eframe.device_event(event_loop, id, event);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, mut event: UserEvent) {
        let _s = rustudio_core::bench::scope("loop_user_event");
        // Schedule requested frames without sleeping in the UI thread.
        // Android also gates direct input redraws in window_event; desktop
        // window input and resize retain their immediate path.
        #[allow(irrefutable_let_patterns)]
        if let UserEvent::RequestRepaint { viewport_id, when, .. } = &mut event {
            if *viewport_id == egui::ViewportId::ROOT {
                *when = paced_repaint_deadline(
                    *when,
                    Instant::now(),
                    self.pace_period(event_loop),
                    self.pace_next,
                    self.last_ui_frame(),
                );
            }
        }
        #[allow(irrefutable_let_patterns)]
        if let UserEvent::RequestRepaint { viewport_id, when, .. } = &event {
            if *viewport_id == egui::ViewportId::ROOT {
                let served = |w: Instant| self.last_ui_frame().is_some_and(|l| l >= w);
                self.redraw_wanted = match self.redraw_wanted {
                    Some(w) if !served(w) => Some(w.min(*when)),
                    _ => Some(*when),
                };
            }
        }
        self.eframe.user_event(event_loop, event);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(target_os = "android")]
        let backgrounded = crate::android::lifecycle::is_backgrounded();
        #[cfg(target_os = "android")]
        let mut deferred_wait = None;
        #[cfg(target_os = "android")]
        if !backgrounded && self.deferred_redraw {
            // All input for this iteration has been processed. If eframe also
            // scheduled a repaint, winit delivered it above and cleared the
            // flag; otherwise inject exactly one frame at the cap deadline.
            deferred_wait = early_redraw_deadline(
                Instant::now(),
                self.pace_period(event_loop),
                self.pace_next,
                self.last_ui_frame(),
            );
            if deferred_wait.is_none() {
                self.deferred_redraw = false;
                if let Some(id) = self.root_window {
                    rustudio_core::bench::add("event: pace input injected", 1.0, 1);
                    self.window_event(event_loop, id, WindowEvent::RedrawRequested);
                }
            }
        }
        let s = rustudio_core::bench::scope("loop_about_to_wait");
        self.eframe.about_to_wait(event_loop);
        if event_loop.exiting() {
            return;
        }
        drop(s);
        self.idle_since = Some(Instant::now());
        #[cfg(target_os = "android")]
        if backgrounded {
            return;
        }
        #[cfg(target_os = "android")]
        if let Some(due) = deferred_wait {
            // eframe had no timer of its own (its input deadline was `now`),
            // so its about_to_wait restored Wait. Reinstate the real floor.
            event_loop.set_control_flow(ControlFlow::WaitUntil(due));
        }
        let _s = rustudio_core::bench::scope("loop_plugins_idle");
        // A redraw dispatched in this iteration has already ticked plugins.
        // If the compositor paused redraws, work from the deadline directly.
        let Some(app) = self.app_handle.borrow().as_ref().and_then(Weak::upgrade) else {
            return;
        };
        let now = Instant::now();
        // A redraw asked for that hasn't come: the compositor stopped
        // drawing the window (Wayland sends hidden surfaces no frame callbacks).
        let hidden = self.redraw_wanted.is_some_and(|w| {
            now >= w + HIDDEN_AFTER && app.borrow().last_ui_frame.is_none_or(|l| l < w)
        });
        let deadline = app.borrow_mut().tick_between_frames(now, hidden);
        // (checks again once the stall is long enough to count as hidden)
        let deadline = match self.redraw_wanted.filter(|_| !hidden) {
            Some(w) if app.borrow().last_ui_frame.is_none_or(|l| l < w) => {
                Some(deadline.map_or(w + HIDDEN_AFTER, |d| d.min(w + HIDDEN_AFTER)))
            }
            _ => deadline,
        };
        if let Some(deadline) = deadline {
            event_loop.set_control_flow(with_plugin_deadline(event_loop.control_flow(), deadline));
        }
    }
}

impl NativeLoop<'_> {
    fn finish_redraw(&mut self, started: Instant) {
        let ended = Instant::now();
        let redraw_ms = ended.saturating_duration_since(started).as_secs_f64() * 1000.0;
        let ui_ms = UI_MS.with(Cell::take);
        let paint = PAINT_TIMING.with(Cell::take).unwrap_or_default();
        let paint_ms = f64::from(paint.total_ms);
        let eframe_other = (redraw_ms - ui_ms - paint_ms).max(0.0);
        rustudio_core::bench::add("eframe_other", eframe_other, 1);

        let forced = rustudio_core::bench::sections_forced();
        let work_spike = rustudio_core::bench::spike_tracing() && redraw_ms >= 50.0;
        let continuous = forced || PLAY_ACTIVE.with(Cell::get);
        // Connect cadence only across two frames that both expected continuous
        // output. The sleep before opening Dev Log or pressing Play was
        // intentional idle; a blocked redraw is still reported on its own.
        let cadence_spike = continuous
            && self.previous_continuous_redraw
            && (self.redraw_cadence_ms >= 50.0 || self.redraw_gap_ms >= 50.0);
        if (work_spike || cadence_spike) && breakdown_log_permitted(ended) {
            let paint_other = (paint_ms
                - f64::from(paint.prepare_ms)
                - f64::from(paint.acquire_ms)
                - f64::from(paint.encode_ms)
                - f64::from(paint.submit_ms)
                - f64::from(paint.present_ms))
                .max(0.0);
            let kind = match (work_spike, cadence_spike) {
                (true, true) => "work+cadence",
                (true, false) => "work",
                (false, true) => "cadence",
                (false, false) => unreachable!(),
            };
            log::warn!(
                "frame breakdown ({kind}): cadence={:.2} ms redraw={:.2} gap={:.2} | ui={:.2} prepare={:.2} acquire={:.2} encode={:.2} submit={:.2} present={:.2} paint_other={:.2} eframe_other={:.2}",
                self.redraw_cadence_ms,
                redraw_ms,
                self.redraw_gap_ms,
                ui_ms,
                paint.prepare_ms,
                paint.acquire_ms,
                paint.encode_ms,
                paint.submit_ms,
                paint.present_ms,
                paint_other,
                eframe_other,
            );
        }
        self.last_redraw_end = Some(ended);
        self.previous_continuous_redraw = continuous;
    }

    fn pace_period(&mut self, event_loop: &ActiveEventLoop) -> Option<Duration> {
        let cap_mhz = rustudio_core::rustudio_settings::fps_limit().map_or(0, |f| (f * 1000.0).round() as u32);
        let mhz = if cap_mhz > 0 {
            cap_mhz
        } else if self.pace_refresh && eframe::egui_wgpu::winit::root_surface_uses_mailbox() {
            self.refresh_mhz(event_loop)
        } else {
            return None;
        };
        Some(frame_period(mhz))
    }

    fn refresh_mhz(&mut self, event_loop: &ActiveEventLoop) -> u32 {
        if let Some((at, mhz)) = self.refresh_mhz {
            if at.elapsed() < Duration::from_secs(2) {
                return mhz;
            }
        }
        let mhz = refresh_cap_mhz(event_loop.available_monitors().filter_map(|m| m.refresh_rate_millihertz()));
        self.refresh_mhz = Some((Instant::now(), mhz));
        mhz
    }

    fn last_ui_frame(&self) -> Option<Instant> {
        self.app_handle.borrow().as_ref().and_then(Weak::upgrade).and_then(|app| app.borrow().last_ui_frame)
    }
}

fn is_wayland(event_loop: &EventLoop<UserEvent>) -> bool {
    #[cfg(target_os = "linux")]
    {
        use winit::platform::wayland::EventLoopExtWayland;
        event_loop.is_wayland()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = event_loop;
        false
    }
}

/// The redraw cap for mailbox presentation on non-Wayland platforms: the
/// fastest display's refresh rate in millihertz (a window can move to it),
/// 60 Hz when none reports one.
fn refresh_cap_mhz(millihertz: impl Iterator<Item = u32>) -> u32 {
    millihertz.filter(|m| *m >= 24_000).max().unwrap_or(60_000)
}

fn frame_period(millihertz: u32) -> Duration {
    Duration::from_nanos(1_000_000_000_000u64 / u64::from(millihertz.max(1)))
}

/// Next redraw deadline. Desktop mailbox pacing keeps its phase across a
/// slightly late wakeup so OS timer slack does not accumulate. Android uses
/// immediate presentation, where there is no compositor phase to rejoin:
/// re-anchoring after *any* late start avoids a short compensating frame.
fn next_paced_deadline(prev: Option<Instant>, now: Instant, period: Duration) -> Instant {
    next_paced_deadline_with_policy(prev, now, period, !cfg!(target_os = "android"))
}

fn next_paced_deadline_with_policy(
    prev: Option<Instant>,
    now: Instant,
    period: Duration,
    keep_phase: bool,
) -> Instant {
    match prev {
        Some(due) if keep_phase && now >= due && now.saturating_duration_since(due) < period => {
            due + period
        }
        _ => now + period,
    }
}

/// Clamp an egui-requested wakeup to the redraw grid without sleeping the UI
/// thread. `None` is an explicit Unlimited/uncapped choice and is left alone.
fn paced_repaint_deadline(
    requested: Instant,
    now: Instant,
    period: Option<Duration>,
    pace_next: Option<Instant>,
    last_frame: Option<Instant>,
) -> Instant {
    redraw_floor(now, period, pace_next, last_frame)
        .map_or(requested, |floor| requested.max(floor))
}

fn redraw_floor(
    now: Instant,
    period: Option<Duration>,
    pace_next: Option<Instant>,
    last_frame: Option<Instant>,
) -> Option<Instant> {
    let period = period?;
    pace_next
        .map(|due| due.min(now + period))
        .or_else(|| last_frame.map(|last| last + period))
}

/// A direct input redraw is early only while a real pacing floor is still in
/// the future. Unlimited and the first frame have no floor.
fn early_redraw_deadline(
    now: Instant,
    period: Option<Duration>,
    pace_next: Option<Instant>,
    last_frame: Option<Instant>,
) -> Option<Instant> {
    redraw_floor(now, period, pace_next, last_frame).filter(|due| now < *due)
}

fn breakdown_log_permitted(now: Instant) -> bool {
    BREAKDOWN_LOG_AT.with(|last| {
        if last.get().is_some_and(|at| now.saturating_duration_since(at) < Duration::from_millis(250)) {
            return false;
        }
        last.set(Some(now));
        true
    })
}

fn wheel_trace_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("RUSTUDIO_INPUT_TRACE").is_some())
}

fn with_plugin_deadline(flow: ControlFlow, deadline: Instant) -> ControlFlow {
    match flow {
        ControlFlow::Wait => ControlFlow::WaitUntil(deadline),
        ControlFlow::WaitUntil(repaint) => ControlFlow::WaitUntil(deadline.min(repaint)),
        ControlFlow::Poll => ControlFlow::Poll,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mailbox_redraws_are_capped_at_the_fastest_display() {
        assert_eq!(refresh_cap_mhz([59_951, 143_998].into_iter()), 143_998);
        assert_eq!(refresh_cap_mhz(std::iter::empty()), 60_000);
        assert_eq!(refresh_cap_mhz([0].into_iter()), 60_000);
        assert_eq!(frame_period(144_000), Duration::from_nanos(6_944_444));
        assert_eq!(frame_period(143_912), Duration::from_nanos(6_948_690));
    }

    #[test]
    fn paced_deadline_keeps_grid_without_catchup_burst() {
        let t0 = Instant::now();
        let period = frame_period(144_000);
        let d1 = next_paced_deadline(None, t0, period);
        assert_eq!(d1, t0 + period);
        // Slightly late wakeup stays on the grid instead of drifting forward.
        let d2 = next_paced_deadline(Some(d1), d1 + Duration::from_micros(300), period);
        assert_eq!(d2, t0 + period * 2);
        // Idle gap (> 1 period late) re-anchors instead of bursting.
        let after_idle = d2 + period * 3;
        assert_eq!(next_paced_deadline(Some(d2), after_idle, period), after_idle + period);
        // Early input-driven redraw re-anchors forward from now.
        let early = d2 - Duration::from_millis(2);
        assert_eq!(next_paced_deadline(Some(d2), early, period), early + period);
    }

    #[test]
    fn android_policy_reanchors_after_an_overrun_instead_of_shortening_the_next_frame() {
        let t0 = Instant::now();
        let period = Duration::from_nanos(16_666_667);
        let first_due = next_paced_deadline_with_policy(None, t0, period, false);
        // CPU + present overran the 60 Hz budget by 3.4 ms. A phase-locked
        // grid would start the following frame only 13.27 ms later; Android
        // must wait a full period from the late start instead.
        let late_start = first_due + Duration::from_micros(3_400);
        let next = next_paced_deadline_with_policy(Some(first_due), late_start, period, false);
        assert_eq!(next, late_start + period);
        assert_eq!(
            next_paced_deadline_with_policy(Some(first_due), late_start, period, true),
            first_due + period,
            "desktop keeps its existing phase-locked policy"
        );
    }

    #[test]
    fn explicit_frame_cap_paces_immediate_egui_requests_but_unlimited_does_not() {
        let t0 = Instant::now();
        let period = frame_period(60_000);
        let due = t0 + period;
        // egui's 16 ms request_repaint_after becomes immediate at ~60 Hz after
        // predicted_dt is subtracted; the scheduler still holds the 60 Hz grid.
        assert_eq!(paced_repaint_deadline(t0, t0, Some(period), Some(due), None), due);
        assert_eq!(paced_repaint_deadline(t0, t0, Some(period), None, Some(t0)), due);
        // A genuinely later delayed repaint is never pulled earlier.
        let later = t0 + Duration::from_millis(40);
        assert_eq!(paced_repaint_deadline(later, t0, Some(period), Some(due), None), later);
        // Explicit Unlimited remains genuinely uncapped.
        assert_eq!(paced_repaint_deadline(t0, t0, None, Some(due), Some(t0)), t0);
        // No previous frame yet: startup/input redraw is not delayed.
        assert_eq!(paced_repaint_deadline(t0, t0, Some(period), None, None), t0);
    }

    #[test]
    fn stall_breakdown_logging_is_rate_limited_without_sleeping() {
        let t0 = Instant::now();
        BREAKDOWN_LOG_AT.with(|slot| slot.set(None));
        assert!(breakdown_log_permitted(t0));
        assert!(!breakdown_log_permitted(t0 + Duration::from_millis(249)));
        assert!(breakdown_log_permitted(t0 + Duration::from_millis(250)));
        BREAKDOWN_LOG_AT.with(|slot| slot.set(None));
    }

    #[test]
    fn direct_input_redraws_wait_for_the_existing_android_cap_floor() {
        let t0 = Instant::now();
        let period = frame_period(60_000);
        let due = t0 + period;
        // A touch sample 8 ms after the previous frame must not start a new
        // frame or push pace_next forward; it joins the existing deadline.
        assert_eq!(
            early_redraw_deadline(t0 + Duration::from_millis(8), Some(period), Some(due), Some(t0)),
            Some(due)
        );
        assert_eq!(early_redraw_deadline(due, Some(period), Some(due), Some(t0)), None);
        assert_eq!(
            early_redraw_deadline(due + period, Some(period), Some(due), Some(t0)),
            None
        );
        // Toggling from Unlimited uses the last frame as the initial floor;
        // Unlimited itself and the very first frame remain immediate.
        assert_eq!(
            early_redraw_deadline(t0 + Duration::from_millis(4), Some(period), None, Some(t0)),
            Some(due)
        );
        assert_eq!(early_redraw_deadline(t0, None, Some(due), Some(t0)), None);
        assert_eq!(early_redraw_deadline(t0, Some(period), None, None), None);
    }

    #[test]
    fn plugin_deadline_wakes_a_sleeping_event_loop_without_delaying_redraws() {
        let now = Instant::now();
        let deadline = now + Duration::from_millis(100);
        let later = deadline + Duration::from_millis(1);
        assert_eq!(
            with_plugin_deadline(ControlFlow::Wait, deadline),
            ControlFlow::WaitUntil(deadline)
        );
        assert_eq!(
            with_plugin_deadline(ControlFlow::WaitUntil(later), deadline),
            ControlFlow::WaitUntil(deadline)
        );
        assert_eq!(
            with_plugin_deadline(ControlFlow::WaitUntil(now), deadline),
            ControlFlow::WaitUntil(now)
        );
        assert_eq!(
            with_plugin_deadline(ControlFlow::Poll, deadline),
            ControlFlow::Poll
        );
    }
}

/// Set once the windowed loop marks the display frames itself.
pub static NATIVE_FRAMES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
