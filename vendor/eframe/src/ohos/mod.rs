//! The eframe API on HarmonyOS: one XComponent surface, EGL + OpenGL ES for
//! drawing, and the ArkUI input callbacks for events.
//!
//! The desktop crate drives everything through winit; HarmonyOS exposes the
//! same capabilities through the native ability layer instead (a surface, a
//! per-frame callback, touch/mouse/key/IME events and the window geometry),
//! so this module implements the pieces apexdesk uses: the App trait, the
//! Frame it paints through, NativeOptions, and run_native.

mod egl;
mod input;
mod wgpu_backend;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use egl::GlContext;
use egui_glow::ShaderVersion;
use glow::HasContext as _;
use openharmony_ability::{Event, OpenHarmonyApp};
use openharmony_ability_plugin_cursor::CursorExt as _;
use openharmony_ability_plugin_ime::{ImeClient, ImeExt};
use wgpu_backend::WgpuBackend;

pub use egui;
pub use glow;

/// The graphics back end. Only OpenGL ES exists on HarmonyOS; Wgpu is kept
/// so the desktop code that names it still compiles, and it resolves to the
/// same renderer here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Renderer {
    #[default]
    Glow,
    Wgpu,
}

impl std::fmt::Display for Renderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Glow => "glow",
            Self::Wgpu => "wgpu",
        })
    }
}

/// A hook into the event loop's construction. HarmonyOS owns the loop, so
/// there is nothing to configure and the hook is never called.
pub struct EventLoopBuilder;

pub type EventLoopBuilderHook = Box<dyn FnOnce(&mut EventLoopBuilder) + 'static>;

/// Options for the OpenGL back end.
#[derive(Clone, Debug)]
pub struct GlowOptions {
    /// Wait for the compositor between frames.
    pub vsync: bool,
    pub multisampling: u16,
    pub depth_buffer: u8,
    pub stencil_buffer: u8,
    pub shader_version: Option<ShaderVersion>,
    pub dithering: bool,
}

impl Default for GlowOptions {
    fn default() -> Self {
        Self {
            vsync: true,
            multisampling: 0,
            depth_buffer: 0,
            stencil_buffer: 0,
            shader_version: None,
            dithering: true,
        }
    }
}

impl std::fmt::Debug for NativeOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeOptions")
            .field("renderer", &self.renderer)
            .field("viewport", &self.viewport)
            .finish_non_exhaustive()
    }
}

impl Clone for NativeOptions {
    fn clone(&self) -> Self {
        Self {
            viewport: self.viewport.clone(),
            renderer: self.renderer,
            event_loop_builder: None,
            glow_options: self.glow_options.clone(),
            multisampling: self.multisampling,
            depth_buffer: self.depth_buffer,
            stencil_buffer: self.stencil_buffer,
            run_and_return: self.run_and_return,
            centered: self.centered,
            persist_window: self.persist_window,
            dithering: self.dithering,
            vsync: self.vsync,
            high_performance_gpu: self.high_performance_gpu,
        }
    }
}

/// What the window is asked for. Only the fields apexdesk sets are here:
/// the size, the title and the icon are the HAP's own on HarmonyOS.
#[derive(Default)]
pub struct NativeOptions {
    pub viewport: egui::ViewportBuilder,
    pub renderer: Renderer,
    pub event_loop_builder: Option<EventLoopBuilderHook>,
    pub glow_options: GlowOptions,
    pub multisampling: u16,
    pub depth_buffer: u8,
    pub stencil_buffer: u8,
    pub run_and_return: bool,
    pub centered: bool,
    pub persist_window: bool,
    pub dithering: bool,
    pub vsync: bool,
    /// Whether wgpu may pick the high-performance GPU.
    pub high_performance_gpu: bool,
}

/// Per-frame information for App.
pub struct Frame {
    info: IntegrationInfo,
    storage: Option<Box<dyn Storage>>,
    gl: Option<Arc<glow::Context>>,
}

#[derive(Clone, Debug, Default)]
pub struct IntegrationInfo {
    /// Seconds of cpu usage of the previous frame, if it was measured.
    pub cpu_usage: Option<f32>,
}

impl Frame {
    /// A Frame for tests that run an App without a window.
    #[doc(hidden)]
    pub fn _new_kittest() -> Self {
        Self {
            info: IntegrationInfo::default(),
            storage: None,
            gl: None,
        }
    }

    pub fn info(&self) -> &IntegrationInfo {
        &self.info
    }

    pub fn storage(&self) -> Option<&dyn Storage> {
        self.storage.as_deref()
    }

    pub fn storage_mut(&mut self) -> Option<&mut (dyn Storage + 'static)> {
        self.storage.as_deref_mut()
    }

    pub fn gl(&self) -> Option<&Arc<glow::Context>> {
        self.gl.as_ref()
    }
}

/// State kept between runs, as eframe's persistence does on the desktop.
pub trait Storage {
    fn get_string(&self, key: &str) -> Option<String>;
    fn set_string(&mut self, key: &str, value: String);
    fn flush(&mut self);
}

/// What the app is given once, at startup.
pub struct CreationContext<'s> {
    pub egui_ctx: egui::Context,
    pub integration_info: IntegrationInfo,
    pub storage: Option<&'s dyn Storage>,
    pub gl: Option<Arc<glow::Context>>,
    pub get_proc_address:
        Option<Arc<dyn Fn(&std::ffi::CStr) -> *const std::ffi::c_void + Send + Sync>>,
}

/// The application the window runs.
pub trait App {
    /// Called before each Self::ui, and also while the window is hidden.
    fn logic(&mut self, ctx: &egui::Context, frame: &mut Frame) {
        let _ = (ctx, frame);
    }

    /// Paints one frame into the root ui, which covers the whole window.
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut Frame);

    /// Called on shutdown, to save state.
    fn save(&mut self, _storage: &mut dyn Storage) {}

    /// Called once on shutdown.
    fn on_exit(&mut self, _gl: Option<&glow::Context>) {}

    /// What the window shows where nothing is painted.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Rgba::TRANSPARENT.to_array()
    }

    /// Last chance to edit the frame's input before egui sees it.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, _raw: &mut egui::RawInput) {}
}

pub type AppCreator<'app> = Box<
    dyn 'app
        + FnOnce(
            &CreationContext<'_>,
        ) -> Result<Box<dyn 'app + App>, Box<dyn std::error::Error + Send + Sync>>,
>;

#[derive(Debug)]
pub enum Error {
    /// The asked-for graphics back end could not be started.
    OpenGL(String),
    Glutin(String),
    Wgpu(String),
    NoGlutinConfigs(egui::ViewportId, isize),
    /// The window could not be created.
    Winit(String),
    /// The app's constructor failed.
    AppCreation(Box<dyn std::error::Error + Send + Sync>),
    /// The native ability layer never handed over the surface.
    NoSurface,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OpenGL(m) | Self::Glutin(m) | Self::Wgpu(m) | Self::Winit(m) => f.write_str(m),
            Self::NoGlutinConfigs(id, n) => write!(f, "no OpenGL config for viewport {id:?} ({n})"),
            Self::AppCreation(e) => write!(f, "the app failed to start: {e}"),
            Self::NoSurface => f.write_str("the XComponent never delivered a surface"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Runs the app in the window the ability layer provides.
///
/// The native side calls back on its own thread: this registers the handler and
/// returns, and every event (surface creation, input, the per-frame tick) is
/// handled from there.
pub fn run_native<'app>(
    app_name: &str,
    options: NativeOptions,
    app_creator: AppCreator<'app>,
) -> Result<()> {
    let Some(native) = openharmony_ability::global_app() else {
        return Err(Error::Winit(
            "the HarmonyOS ability layer is not initialised".to_owned(),
        ));
    };
    run_native_with_app(native, app_name, options, app_creator)
}

/// The same, with the ability the entry was handed: it is the one that owns the
/// window, and it exists before any global is published.
pub fn run_native_with_app<'app>(
    native: OpenHarmonyApp,
    app_name: &str,
    options: NativeOptions,
    app_creator: AppCreator<'app>,
) -> Result<()> {
    let ctx = egui::Context::default();
    // A repaint asked for from another thread (a dialog's answer, a finished
    // export) has to reach the frame loop: the vsync callback only reads this.
    let repaint_requested = Arc::new(AtomicBool::new(false));
    let repaint_later_at: Arc<std::sync::Mutex<Option<Instant>>> =
        Arc::new(std::sync::Mutex::new(None));
    {
        let immediate = Arc::clone(&repaint_requested);
        let later = Arc::clone(&repaint_later_at);
        ctx.set_request_repaint_callback(move |info| {
            // A delayed request must not become an immediate one: the program
            // asks for one every frame (the autosave heartbeat), and redrawing
            // for it would keep the CPU at a frame per vsync while idle.
            if info.delay.is_zero() {
                immediate.store(true, Ordering::Relaxed);
            } else if let Ok(mut slot) = later.lock() {
                let when = Instant::now() + info.delay;
                *slot = Some(slot.map_or(when, |old| old.min(when)));
            }
        });
    }
    let cc = CreationContext {
        egui_ctx: ctx.clone(),
        integration_info: IntegrationInfo::default(),
        storage: None,
        gl: None,
        get_proc_address: None,
    };
    let app = app_creator(&cc).map_err(Error::AppCreation)?;

    log::info!("[apex-ohos] {app_name} starting: surface and input from the ability layer");
    // The IME plugin (and the other bridge plugins) reach the session through
    // this thread-local: without it every typed character is dropped with
    // "global OpenHarmonyApp unavailable".
    openharmony_ability::set_global_app(native.clone());
    let mut runner = Runner::new(
        native.clone(),
        ctx,
        app,
        options,
        repaint_requested,
        repaint_later_at,
    );
    native.run_loop(move |event| runner.handle(event));
    // The per-frame callback is what paces repaints: egui asks for the next
    // frame, the next vsync delivers it.
    native.enable_frame_callback();
    Ok(())
}

/// How long the soft keyboard stays up after the text focus flickers away.
/// Some self-drawn editors report focus on every other frame; closing the
/// session there would throw away the composition being typed.
const IME_GRACE: Duration = Duration::from_millis(1500);

/// How long to wait before asking for the keyboard again after the system
/// refused the session (the window had no focus yet). Without the pause a
/// refused attach would be retried every frame.
const IME_RETRY_DELAY: Duration = Duration::from_millis(500);

/// How far the system's scaled density has to move before the whole interface
/// is resized: a smaller change is invisible and not worth a re-layout.
const PPP_CHANGE_THRESHOLD: f32 = 0.01;

/// A repaint further away than this leaves the window idle: the compositor is
/// asked for fewer frames until something needs to be drawn again. It has to
/// exceed the caret's blink period, or the window would leave and re-enter the
/// idle rate on every blink.
const IDLE_FRAME_RATE_AFTER: Duration = Duration::from_secs(2);

/// The shortest gap between two frames an input event may trigger: a mouse
/// that reports faster than this must not outrun the display.
const MIN_FRAME_INTERVAL: Duration = Duration::from_millis(8);

struct Runner<'app> {
    native: OpenHarmonyApp,
    ctx: egui::Context,
    app: Box<dyn App + 'app>,
    options: NativeOptions,
    frame: Frame,
    started: Instant,
    gl: Option<GlContext>,
    glow: Option<Arc<glow::Context>>,
    painter: Option<egui_glow::Painter>,
    /// The wgpu back end, when the options asked for it and it started.
    wgpu: Option<WgpuBackend>,
    /// The surface's size in pixels.
    size: (u32, u32),
    /// Pixels per point, from the system's density.
    pixels_per_point: f32,
    /// Input collected since the last frame.
    events: Vec<egui::Event>,
    modifiers: egui::Modifiers,
    /// Where the pointer last was, in points.
    pointer: Option<egui::Pos2>,
    /// Whether a frame is owed to the screen.
    repaint: bool,
    /// When the program asked for the next repaint (`repaint_delay` of the
    /// previous frame). `None`: nothing is scheduled.
    repaint_at: Option<Instant>,
    /// Set when another thread asked for an immediate repaint.
    repaint_requested: Arc<AtomicBool>,
    /// When another thread asked for a delayed repaint.
    repaint_later_at: Arc<std::sync::Mutex<Option<Instant>>>,
    /// Whether the window is being refreshed at the idle rate.
    idle_frame_rate: bool,
    /// When the last frame was drawn: an input event draws at once instead of
    /// waiting for the next (idle-rate) vsync.
    last_frame: Instant,
    /// The system IME session, once the surface exists.
    ime: Option<ImeClient>,
    /// Whether the soft keyboard is up.
    ime_shown: bool,
    /// When the text focus was last lost, so a brief gap does not close the
    /// keyboard (self-drawn editors report focus intermittently).
    ime_lost: Option<Instant>,
    /// The cursor box last sent to the IME, in pixels.
    ime_rect: Option<[f64; 4]>,
    /// Set by the attach reply when the system refused the session, so the next
    /// frame knows the keyboard is not really up and can ask again.
    ime_attach_refused: Arc<AtomicBool>,
    /// When the keyboard may be asked for again after a refusal.
    ime_retry_at: Option<Instant>,
    /// Whether the ability's window holds the focus. The system drops the input
    /// session while it does not, and an attach made then is accepted but never
    /// shows a keyboard, so none is asked for while the window is away.
    window_focused: bool,
    /// Set when a session has just been bound: the cursor box sent before the
    /// binding was refused, so it has to be sent again or the candidate window
    /// stays where it opened.
    ime_reposition: Arc<AtomicBool>,
    /// The system's appearance, for egui's "follow the system" theme.
    system_dark: Option<bool>,
    /// Whether the ability's window is maximized, as the title bar shows it.
    maximized: bool,
    /// The pointer style last handed to the system, so a frame that does not
    /// change it costs no system call.
    cursor_style: Option<i32>,
    /// A close was asked for and the program has not answered yet: the next
    /// frame carries it as a close request, which the program may cancel.
    close_requested: bool,
}

/// Files dropped on the window (or handed to it by "Open with"), waiting for
/// the next frame: the bridge callbacks run outside the frame.
static DROPPED: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Queues a file the system handed to the window, to be opened on the next
/// frame as if it had been dropped on it.
pub fn push_dropped_file(path: std::path::PathBuf) {
    if let Ok(mut q) = DROPPED.lock() {
        q.push(path);
    }
}

#[derive(Debug)]
struct DroppedPath(std::path::PathBuf);

impl egui::DroppedFile for DroppedPath {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

/// Maps the ability's colour mode to egui's system theme: `None` leaves the
/// choice to the program (no system appearance reported yet).
fn system_dark(mode: openharmony_ability::ColorMode) -> Option<bool> {
    match mode {
        openharmony_ability::ColorMode::Dark => Some(true),
        openharmony_ability::ColorMode::Light => Some(false),
        _ => None,
    }
}

impl<'app> Runner<'app> {
    fn new(
        native: OpenHarmonyApp,
        ctx: egui::Context,
        app: Box<dyn App + 'app>,
        options: NativeOptions,
        repaint_requested: Arc<AtomicBool>,
        repaint_later_at: Arc<std::sync::Mutex<Option<Instant>>>,
    ) -> Self {
        let pixels_per_point = native.scale().max(1.0);
        let dark = system_dark(native.config().color_mode);
        log::info!(
            "[apex-ohos] system appearance: {dark:?} (color mode {:?})",
            native.config().color_mode
        );
        ctx.set_pixels_per_point(pixels_per_point);
        Self {
            native,
            ctx,
            app,
            options,
            frame: Frame {
                info: IntegrationInfo::default(),
                storage: None,
                gl: None,
            },
            started: Instant::now(),
            gl: None,
            glow: None,
            painter: None,
            wgpu: None,
            size: (0, 0),
            pixels_per_point,
            events: Vec::new(),
            modifiers: egui::Modifiers::default(),
            pointer: None,
            repaint: true,
            repaint_at: None,
            repaint_requested,
            repaint_later_at,
            idle_frame_rate: false,
            last_frame: Instant::now() - Duration::from_secs(1),
            ime: None,
            ime_shown: false,
            ime_lost: None,
            ime_rect: None,
            cursor_style: None,
            ime_attach_refused: Arc::new(AtomicBool::new(false)),
            ime_retry_at: None,
            window_focused: true,
            ime_reposition: Arc::new(AtomicBool::new(false)),
            system_dark: dark,
            maximized: openharmony_ability::is_main_window_maximized(),
            close_requested: false,
        }
    }

    fn handle(&mut self, event: Event<'_>) {
        match event {
            Event::SurfaceCreate => self.create_surface(),
            Event::SurfaceDestroy => self.destroy_surface(),
            Event::WindowResize(size) => {
                self.size = (size.width.max(1) as u32, size.height.max(1) as u32);
                self.wake_frames();
            }
            Event::WindowRedraw(_) => {
                // `has_requested_repaint` is true for a delayed request too, so
                // it cannot pace frames: the delay of the last frame does.
                let asked = self.repaint_requested.swap(false, Ordering::Relaxed);
                let asked_later = match self.repaint_later_at.lock() {
                    Ok(mut slot) => {
                        let due = slot.is_some_and(|at| Instant::now() >= at);
                        if due {
                            *slot = None;
                        }
                        due
                    }
                    Err(e) => {
                        log::warn!("[apex-ohos] the delayed repaint slot is poisoned: {e}");
                        false
                    }
                };
                let due = self.repaint
                    || asked
                    || asked_later
                    || self.repaint_at.is_some_and(|at| Instant::now() >= at);
                if due {
                    self.run_frame();
                }
            }
            Event::Input(input) => {
                input::handle(
                    &mut self.events,
                    &mut self.modifiers,
                    &mut self.pointer,
                    &input,
                    self.pixels_per_point,
                );
                if !self.events.is_empty() {
                    self.wake_frames();
                    // An idle window gets its frames slowly: draw this one now
                    // so the first move after a pause is not a second late.
                    self.draw_if_due();
                }
            }
            Event::GainedFocus => {
                log::info!("[apex-ohos] window gained focus");
                let was_away = !self.window_focused;
                self.window_focused = true;
                self.ime_retry_at = None;
                if was_away {
                    // The session was dropped while the window was away; the
                    // keyboard has to be asked for again.
                    self.ime_shown = false;
                }
                self.wake_frames();
            }
            Event::LostFocus => {
                // The system drops the input session when the window loses focus,
                // and nothing tells the editor about it: the keyboard has to be
                // asked for again when the window comes back.
                log::info!(
                    "[apex-ohos] window lost focus; the keyboard will be bound again on return"
                );
                self.window_focused = false;
                self.ime_shown = false;
                self.ime_lost = None;
                self.ime_rect = None;
                self.ime_retry_at = None;
            }
            Event::ConfigChanged(config) => {
                self.system_dark = system_dark(config.color_mode);
                // Same source as the initial value: the scaled density folds in the system
                // font scale, whereas Configuration.screenDensity is only a DPI bucket and
                // drops it, which jumped the whole UI on every configuration update.
                let scaled = self.native.scale();
                let ppp = if scaled > 0.0 {
                    scaled
                } else {
                    self.pixels_per_point
                };
                if (ppp - self.pixels_per_point).abs() > PPP_CHANGE_THRESHOLD {
                    log::info!(
                        "[apex-ohos] pixels per point {} -> {} (screen density {:?}, font scale {})",
                        self.pixels_per_point,
                        ppp,
                        config.screen_density,
                        config.font_size_scale
                    );
                    self.pixels_per_point = ppp;
                    self.ctx.set_pixels_per_point(ppp);
                    self.wake_frames();
                } else {
                    log::debug!(
                        "[apex-ohos] configuration update kept pixels per point at {} (font scale {})",
                        self.pixels_per_point,
                        config.font_size_scale
                    );
                }
            }
            Event::Destroy | Event::WindowDestroy => self.shutdown(),
            _ => {}
        }
    }

    fn create_surface(&mut self) {
        let Some(window) = self.native.native_window() else {
            log::error!("[apex-ohos] SurfaceCreate without a native window");
            return;
        };
        let rect = self.native.content_rect();
        self.size = (rect.width.max(1) as u32, rect.height.max(1) as u32);

        // wgpu draws through the same EGL surface, from its own GLES back end.
        // A device that cannot start it falls back to glow instead of showing
        // an empty window.
        if self.options.renderer == Renderer::Wgpu {
            match WgpuBackend::new(
                window.raw(),
                self.size,
                self.options.high_performance_gpu,
                self.options.dithering,
            ) {
                Ok(backend) => {
                    self.wgpu = Some(backend);
                    self.session_ready();
                    return;
                }
                Err(e) => {
                    log::error!("[apex-ohos] the wgpu back end failed ({e}); using GLES/glow")
                }
            }
        }

        match GlContext::new(window.raw()) {
            Ok(gl) => {
                let glow = unsafe { glow::Context::from_loader_function_cstr(GlContext::loader) };
                let glow = Arc::new(glow);
                let (w, h) = gl.size();
                if w > 0 && h > 0 {
                    self.size = (w, h);
                }
                log::info!(
                    "[apex-ohos] GL ready: {} / {} ({}x{}, {:.2}x)",
                    unsafe { glow.get_parameter_string(glow::VERSION) },
                    unsafe { glow.get_parameter_string(glow::RENDERER) },
                    self.size.0,
                    self.size.1,
                    self.pixels_per_point
                );
                match egui_glow::Painter::new(
                    glow.clone(),
                    "",
                    Some(ShaderVersion::Es300),
                    self.options.dithering,
                ) {
                    Ok(painter) => {
                        self.painter = Some(painter);
                        self.glow = Some(glow);
                        self.gl = Some(gl);
                        self.session_ready();
                    }
                    Err(e) => log::error!("[apex-ohos] the GL painter failed: {e}"),
                }
            }
            Err(e) => log::error!("[apex-ohos] {e}"),
        }
    }

    /// Draws a frame now if the last one is old enough. The window may be at
    /// the idle rate, whose next callback is far away.
    fn draw_if_due(&mut self) {
        if self.last_frame.elapsed() >= MIN_FRAME_INTERVAL {
            self.run_frame();
        }
    }

    /// Something the user did needs a frame now: the compositor is asked for
    /// the full rate again, since an idle window runs at a lower one.
    fn wake_frames(&mut self) {
        if self.idle_frame_rate {
            self.idle_frame_rate = false;
            self.native.set_frame_rate(30, 120, 60);
            log::debug!("[apex-ohos] frame rate restored to 60 fps");
        }
        self.repaint = true;
    }

    /// What both back ends do once theirs is ready: the frame callback, the
    /// IME session and the first frame. The vsync callback only exists once the
    /// XComponent is mounted, which is what has just happened.
    fn session_ready(&mut self) {
        self.native.enable_frame_callback();
        match self.native.ime() {
            Ok(client) => self.ime = Some(client),
            Err(e) => log::warn!("[apex-ohos] the IME is unavailable: {e}"),
        }
        self.repaint = true;
        self.run_frame();
    }

    fn destroy_surface(&mut self) {
        self.wgpu = None;
        if let Some(mut painter) = self.painter.take() {
            painter.destroy();
        }
        self.painter = None;
        self.glow = None;
        self.gl = None;
    }

    /// The largest one side of a texture may be, as the back end drawing the
    /// window reports it. egui assumes 2048 until told otherwise, and every
    /// texture above that is shrunk when loaded and then scaled up again when
    /// painted: a PDF page drawn at the zoom shown came out blurry.
    fn max_texture_side(&self) -> Option<usize> {
        if let Some(wgpu) = &self.wgpu {
            return Some(wgpu.max_texture_side());
        }
        self.painter
            .as_ref()
            .map(|painter| painter.max_texture_side())
    }

    fn run_frame(&mut self) {
        if self.wgpu.is_none() && (self.painter.is_none() || self.glow.is_none()) {
            return;
        }
        self.repaint = false;
        self.last_frame = Instant::now();

        let start = Instant::now();
        let size_points = egui::vec2(
            self.size.0 as f32 / self.pixels_per_point,
            self.size.1 as f32 / self.pixels_per_point,
        );
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size_points)),
            time: Some(self.started.elapsed().as_secs_f64()),
            focused: true,
            system_theme: self.system_dark.map(|dark| {
                if dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                }
            }),
            events: std::mem::take(&mut self.events),
            max_texture_side: self.max_texture_side(),
            ..Default::default()
        };
        if let Ok(mut queue) = DROPPED.lock() {
            if !queue.is_empty() {
                let files: Vec<egui::DroppedFileHandle> = queue
                    .drain(..)
                    .map(|p| std::sync::Arc::new(DroppedPath(p)) as egui::DroppedFileHandle)
                    .collect();
                log::info!("[apex-ohos] {} file(s) handed to the window", files.len());
                raw.dropped_files.extend(files);
            }
        }
        // The frame that carries a close request is also the one on which the
        // program answers it (with or without `CancelClose`), so the flag is
        // read here and cleared in the answer.
        let close_asked = self.close_requested;
        if let Some(info) = raw.viewports.get_mut(&egui::ViewportId::ROOT) {
            info.maximized = Some(self.maximized);
            info.fullscreen = Some(openharmony_ability::is_main_window_fullscreen());
            // A close request is a viewport event in this egui version, not a
            // flag; the program sees it through `close_requested()` either way.
            if close_asked {
                info.events.push(egui::ViewportEvent::Close);
            }
        }
        self.app.raw_input_hook(&self.ctx, &mut raw);

        let mut frame = Frame {
            info: self.frame.info.clone(),
            storage: None,
            gl: self.glow.clone(),
        };
        let ctx = self.ctx.clone();
        let app = &mut *self.app;
        let mut output = ctx.run_ui(raw, |ui| {
            app.logic(ui.ctx(), &mut frame);
            app.ui(ui, &mut frame);
        });

        // The pointer's shape: egui only names the icon it wants, the back
        // end has to tell the system. Asked once per change, not per frame.
        let style = pointer_style(output.platform_output.cursor_icon);
        if self.cursor_style != Some(style) {
            self.cursor_style = Some(style);
            let set =
                openharmony_ability::global_app().is_some_and(|app| app.set_cursor_style(style));
            if !set {
                log::warn!("[apex-ohos] the pointer style {style} was refused");
            }
        }

        // "Copy" reaches the integration as a command: egui never touches the
        // system clipboard itself.
        for command in &output.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                let content = openharmony_ability::ClipboardContent {
                    plain_text: text.clone(),
                    html: None,
                    images: Vec::new(),
                };
                if !openharmony_ability::write_content(&content) {
                    log::warn!("[apex-ohos] the clipboard refused the copied text");
                }
            }
            // A copied picture takes the same route, encoded as PNG: the
            // pasteboard's image record carries encoded bytes, not pixels.
            if let egui::OutputCommand::CopyImage(image) = command {
                let encoded = encode_png(image);
                if let Some(bytes) = encoded {
                    let content = openharmony_ability::ClipboardContent {
                        plain_text: String::new(),
                        html: None,
                        images: vec![openharmony_ability::ClipboardImage {
                            data: bytes,
                            mime_type: "image/png".to_owned(),
                        }],
                    };
                    if !openharmony_ability::write_content(&content) {
                        log::warn!("[apex-ohos] the clipboard refused the copied image");
                    }
                }
            }
            // "Open this link" is the program handing a URL to the system;
            // the browser is the system's business, not the window's.
            if let egui::OutputCommand::OpenUrl(open) = command {
                log::info!(
                    "[apex-ohos] the program asks for {:?} to be opened",
                    open.url
                );
                open_url(&open.url);
            }
        }
        // A screenshot has to be read from the frame just drawn, before the
        // buffers are swapped, so the request is taken here.
        let shot = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .and_then(|viewport| {
                viewport.commands.iter().find_map(|command| match command {
                    egui::ViewportCommand::Screenshot(user_data) => Some(user_data.clone()),
                    _ => None,
                })
            });
        if shot.is_some() && self.wgpu.is_some() {
            log::warn!(
                "[apex-ohos] a screenshot was asked for, but only the glow back end takes one"
            );
        }
        let clear = self.app.clear_color(&egui::Visuals::dark());
        // Both are moved into the painter: epaint asserts on dropping a
        // TexturesDelta whose deltas were never applied.
        let shapes = std::mem::take(&mut output.shapes);
        let clipped = ctx.tessellate(shapes, output.pixels_per_point);
        if let Some(wgpu) = self.wgpu.as_mut() {
            wgpu.paint(
                self.size,
                output.pixels_per_point,
                clear,
                &clipped,
                &mut output.textures_delta,
            );
        } else if let (Some(painter), Some(gl), Some(glc)) =
            (self.painter.as_mut(), self.glow.as_ref(), self.gl.as_ref())
        {
            unsafe {
                gl.clear_color(clear[0], clear[1], clear[2], clear[3]);
                gl.clear(glow::COLOR_BUFFER_BIT);
            }
            painter.paint_and_update_textures(
                [self.size.0, self.size.1],
                output.pixels_per_point,
                &clipped,
                &mut output.textures_delta,
            );
            if let Some(user_data) = shot {
                take_screenshot(gl, self.size, user_data, &mut self.events);
                self.repaint = true;
            }
            glc.swap_buffers();
        }

        // The window buttons of the frame ApexDesk draws: HarmonyOS applies
        // minimize and maximize to the ability's own window.
        if let Some(viewport) = output.viewport_output.get(&egui::ViewportId::ROOT) {
            for command in &viewport.commands {
                match command {
                    egui::ViewportCommand::Minimized(true) => {
                        log::info!("[apex-ohos] minimize the window");
                        let ok = openharmony_ability::minimize_main_window();
                        log::info!("[apex-ohos] minimize_main_window -> {ok}");
                    }
                    // The program repeats its request every frame while it sees
                    // the window restored; only a change of state is forwarded.
                    egui::ViewportCommand::Maximized(max) if self.maximized != *max => {
                        log::info!("[apex-ohos] maximize the window: {max}");
                        let ok = if *max {
                            openharmony_ability::maximize_main_window()
                        } else {
                            openharmony_ability::recover_main_window()
                        };
                        log::info!("[apex-ohos] window maximize set to {max} -> {ok}");
                        self.maximized = *max;
                        self.repaint = true;
                    }
                    egui::ViewportCommand::Maximized(_) => {}
                    // Full screen belongs to the system's window: the program
                    // only says whether it wants it.
                    egui::ViewportCommand::Fullscreen(full) => {
                        log::info!("[apex-ohos] full screen set to {full}");
                        let ok = openharmony_ability::set_main_window_fullscreen(*full);
                        log::info!("[apex-ohos] set_main_window_fullscreen({full}) -> {ok}");
                        self.repaint = true;
                    }
                    // A menu asks the integration for the clipboard's text:
                    // egui does not read the system clipboard by itself.
                    egui::ViewportCommand::RequestPaste => {
                        let text = openharmony_ability::read_content().plain_text;
                        log::info!(
                            "[apex-ohos] paste requested by the program: {} byte(s)",
                            text.len()
                        );
                        if !text.is_empty() {
                            self.events.push(egui::Event::Paste(text));
                            self.repaint = true;
                        }
                    }
                    _ => {}
                }
            }
        }
        // A close is a request, not an order: the program may hold unsaved
        // work and answers with `CancelClose`. Only a request it did not cancel
        // closes the window.
        let cancelled = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .is_some_and(|viewport| {
                viewport
                    .commands
                    .contains(&egui::ViewportCommand::CancelClose)
            });
        if close_asked {
            if cancelled {
                log::info!("[apex-ohos] the program cancelled the close");
                self.close_requested = false;
            } else {
                log::info!("[apex-ohos] the close request was not cancelled; closing");
                self.shutdown();
                return;
            }
        } else if output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .is_some_and(|viewport| viewport.commands.contains(&egui::ViewportCommand::Close))
        {
            // The window's own buttons reach this back end as a command, and
            // no system close request reaches the program here at all, so the
            // command becomes a request the program answers on the next frame.
            log::info!("[apex-ohos] the program asked to close; asking it to confirm");
            self.close_requested = true;
            self.repaint = true;
        }
        self.frame.info.cpu_usage = Some(start.elapsed().as_secs_f32());
        // Schedule the next frame from what the program asked for. A delayed
        // request (the autosave heartbeat, a tooltip) must not become a frame
        // per vsync: that would keep the CPU busy while nothing changes.
        let delay = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map_or(Duration::MAX, |viewport| viewport.repaint_delay);
        if delay.is_zero() {
            self.repaint = true;
            self.repaint_at = None;
        } else if delay == Duration::MAX {
            self.repaint = false;
            self.repaint_at = None;
        } else {
            self.repaint = false;
            self.repaint_at = Some(Instant::now() + delay);
        }

        // Nothing needs a frame for a while: drop the compositor to the idle
        // rate below instead of one frame per vsync. The per-frame callback is
        // what costs CPU on an idle window (nothing is drawn).
        let idle = delay == Duration::MAX || delay > IDLE_FRAME_RATE_AFTER;
        if idle != self.idle_frame_rate {
            self.idle_frame_rate = idle;
            if idle {
                // A much lower rate left the first move after a pause waiting
                // for the compositor; 20 fps keeps that to a frame time or two
                // while still cutting the idle cost by two thirds.
                self.native.set_frame_rate(20, 20, 20);
            } else {
                self.native.set_frame_rate(30, 120, 60);
            }
            log::info!(
                "[apex-ohos] frame rate set to {}",
                if idle { "20 fps (idle)" } else { "60 fps" }
            );
        }
        // The system refused the last attach (the window had no focus yet):
        // believe nothing about the keyboard and ask again after a pause.
        // A session that has just been bound never saw the cursor box sent
        // before it existed: send it again on this frame.
        if self.ime_reposition.swap(false, Ordering::Relaxed) {
            self.ime_rect = None;
        }
        if self.ime_attach_refused.swap(false, Ordering::Relaxed) {
            log::info!("[apex-ohos] the keyboard was refused; asking again in {IME_RETRY_DELAY:?}");
            self.ime_shown = false;
            self.ime_rect = None;
            self.ime_retry_at = Some(Instant::now() + IME_RETRY_DELAY);
        }
        let focused = ctx.egui_wants_keyboard_input();
        if focused {
            self.ime_lost = None;
        }
        // The candidate window follows the caret. When this frame reports no
        // caret, the one sent last time is reused: inventing a spot at the
        // surface origin would open the window far from the text on the first
        // keystroke, before the editor has laid its caret out.
        let last_caret = self.ime_rect.map(|c| {
            let ppp = self.pixels_per_point as f64;
            egui::Rect::from_min_size(
                egui::pos2((c[0] / ppp) as f32, (c[1] / ppp) as f32),
                egui::vec2((c[2] / ppp) as f32, (c[3] / ppp) as f32),
            )
        });
        let want = if let Some(ime) = output.platform_output.ime {
            Some(ime)
        } else if focused {
            // A widget that wants text keeps the keyboard up on frames where
            // egui sends no IME output of its own.
            last_caret.map(|cursor_rect| egui::output::IMEOutput {
                purpose: egui::IMEPurpose::Normal,
                rect: cursor_rect,
                cursor_rect,
                should_interrupt_composition: false,
            })
        } else if self.ime_shown {
            // Keep the keyboard up for a moment after the focus flickers away,
            // so a one-frame gap does not restart the session (which clears the
            // candidate window and drops the text being composed).
            let lost = *self.ime_lost.get_or_insert_with(Instant::now);
            if lost.elapsed() < IME_GRACE {
                let cursor_rect = last_caret.unwrap_or_else(|| {
                    egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(2.0, 20.0))
                });
                Some(egui::output::IMEOutput {
                    purpose: egui::IMEPurpose::Normal,
                    rect: egui::Rect::from_min_size(egui::Pos2::ZERO, size_points),
                    cursor_rect,
                    should_interrupt_composition: false,
                })
            } else {
                log::info!(
                    "[apex-ohos] text focus gone for {:?}; closing the keyboard",
                    lost.elapsed()
                );
                self.ime_lost = None;
                None
            }
        } else {
            None
        };
        self.sync_ime(want);
    }

    /// Shows, hides or moves the soft keyboard, following what the frame asked:
    /// a focused text box brings it up and its cursor box places the candidate
    /// window; losing focus takes it down.
    fn sync_ime(&mut self, want: Option<egui::output::IMEOutput>) {
        let Some(client) = self.ime.clone() else {
            if want.is_some() {
                log::warn!(
                    "[apex-ohos] text focus without an IME client: the keyboard cannot be shown"
                );
            }
            return;
        };
        match want {
            Some(ime) => {
                let due = self.ime_retry_at.is_none_or(|at| Instant::now() >= at);
                if self.window_focused && !self.ime_shown && due {
                    self.ime_shown = true;
                    self.ime_retry_at = None;
                    let refused = Arc::clone(&self.ime_attach_refused);
                    let reposition = Arc::clone(&self.ime_reposition);
                    spawn_ime(
                        move |client| async move {
                            match client.attach().await {
                                Ok(ack) => {
                                    log::info!(
                                        "[apex-ohos] keyboard attach acknowledged (accepted={})",
                                        ack.accepted
                                    );
                                    if ack.accepted {
                                        reposition.store(true, Ordering::Relaxed);
                                    } else {
                                        refused.store(true, Ordering::Relaxed);
                                    }
                                }
                                Err(e) => {
                                    log::warn!("[apex-ohos] the keyboard could not be shown: {e}");
                                    refused.store(true, Ordering::Relaxed);
                                }
                            }
                        },
                        client.clone(),
                    );
                }
                // The IME wants pixels relative to the XComponent surface.
                let ppp = self.pixels_per_point as f64;
                let r = ime.cursor_rect;
                let rect = [
                    r.min.x as f64 * ppp,
                    r.min.y as f64 * ppp,
                    r.width() as f64 * ppp,
                    r.height() as f64 * ppp,
                ];
                if self.ime_rect != Some(rect) {
                    self.ime_rect = Some(rect);
                    spawn_ime(
                        move |client| async move {
                            let [x, y, w, h] = rect;
                            if let Err(e) = client.update_cursor(x, y, w, h).await {
                                log::debug!("[apex-ohos] the IME cursor box was refused: {e}");
                            }
                        },
                        client,
                    );
                }
            }
            None => {
                if self.ime_shown {
                    self.ime_shown = false;
                    self.ime_rect = None;
                    spawn_ime(
                        move |client| async move {
                            match client.detach().await {
                                Ok(()) => log::info!("[apex-ohos] keyboard detached"),
                                Err(e) => {
                                    log::warn!("[apex-ohos] the keyboard could not be hidden: {e}")
                                }
                            }
                        },
                        client,
                    );
                }
            }
        }
    }

    fn shutdown(&mut self) {
        self.destroy_surface();
        self.app.on_exit(None);
        self.native.disable_frame_callback();
    }
}
/// Runs an IME request off the frame's thread: the bridge answers asynchronously
/// and nothing on screen waits for it.
fn spawn_ime<F, Fut>(request: F, client: ImeClient)
where
    F: FnOnce(ImeClient) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let spawned = std::thread::Builder::new()
        .name("ime".into())
        .spawn(move || {
            run_async(request(client));
        });
    if let Err(e) = spawned {
        log::warn!("[apex-ohos] the IME thread could not start: {e}");
    }
}

/// Opens a URL with the system's link opener.
///
/// The bridge answers on the UI thread, so waiting for it here would freeze
/// the frame; the call runs on a thread of its own, the same way the program
/// opens its own links.
fn open_url(url: &str) {
    let Some(app) = openharmony_ability::global_app() else {
        log::warn!("[apex-ohos] the ability layer is not available; {url} is not opened");
        return;
    };
    let url = url.to_owned();
    let spawned = std::thread::Builder::new()
        .name("open-url".into())
        .spawn(move || {
            use openharmony_ability_plugin_url::UrlExt;
            let target = url.clone();
            match run_async(async move { app.open_url(target).await }) {
                Ok(()) => log::info!("[apex-ohos] the system opened {url}"),
                Err(e) => log::warn!("[apex-ohos] the system refused to open {url}: {e}"),
            }
        });
    if let Err(e) = spawned {
        log::warn!("[apex-ohos] the open-url thread could not start: {e}");
    }
}

/// Runs a future to its end on the calling thread (a worker here).
fn run_async<F: std::future::Future>(future: F) -> F::Output {
    use std::task::{Context, Poll, Wake, Waker};
    struct Unpark(std::thread::Thread);
    impl Wake for Unpark {
        fn wake(self: std::sync::Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(std::sync::Arc::new(Unpark(std::thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(value) => return value,
            Poll::Pending => std::thread::park(),
        }
    }
}

/// Encodes a copied picture as PNG, the encoding the pasteboard's image
/// record carries.
fn encode_png(image: &egui::ColorImage) -> Option<Vec<u8>> {
    let (width, height) = (image.width(), image.height());
    if width == 0 || height == 0 {
        log::warn!("[apex-ohos] a {width}x{height} picture cannot be copied");
        return None;
    }
    let rgba: Vec<u8> = image
        .pixels
        .iter()
        .flat_map(|color| color.to_srgba_unmultiplied())
        .collect();
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width as u32, height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = match encoder.write_header() {
            Ok(writer) => writer,
            Err(e) => {
                log::warn!("[apex-ohos] the PNG header could not be written: {e}");
                return None;
            }
        };
        if let Err(e) = writer.write_image_data(&rgba) {
            log::warn!("[apex-ohos] the PNG data could not be written: {e}");
            return None;
        }
    }
    Some(out)
}

/// Reads the frame just drawn into a `Screenshot` event.
///
/// egui asks for one and the back end has to hand back the pixels. They must be
/// read before the buffers are swapped, while the frame is still the back one;
/// OpenGL's rows start at the bottom, egui's image starts at the top.
fn take_screenshot(
    gl: &glow::Context,
    size: (u32, u32),
    user_data: egui::UserData,
    events: &mut Vec<egui::Event>,
) {
    let (width, height) = size;
    let (w, h) = (width as usize, height as usize);
    let mut pixels = vec![0u8; w * h * 4];
    unsafe {
        gl.read_pixels(
            0,
            0,
            width as i32,
            height as i32,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelPackData::Slice(Some(&mut pixels)),
        );
    }
    let stride = w * 4;
    let mut top_down = vec![0u8; pixels.len()];
    for y in 0..h {
        let from = y * stride;
        let to = (h - 1 - y) * stride;
        top_down[to..to + stride].copy_from_slice(&pixels[from..from + stride]);
    }
    let image = egui::ColorImage::from_rgba_unmultiplied([w, h], &top_down);
    events.push(egui::Event::Screenshot {
        viewport_id: egui::ViewportId::ROOT,
        user_data,
        image: std::sync::Arc::new(image),
    });
}

/// The OHOS `Input_PointerStyle` for an egui cursor icon.
///
/// The two sets are not one to one: several icons share a style, and the
/// shapes OHOS has no counterpart for (a custom context menu, a text alias)
/// fall back to the arrow. A missing arm here is a compile error, so an egui
/// upgrade that adds an icon cannot be missed.
fn pointer_style(icon: egui::CursorIcon) -> i32 {
    use egui::CursorIcon as Icon;
    // Input_PointerStyle values, from oh_pointer_style.h.
    const DEFAULT: i32 = 0;
    const EAST: i32 = 1;
    const WEST: i32 = 2;
    const SOUTH: i32 = 3;
    const NORTH: i32 = 4;
    const WEST_EAST: i32 = 5;
    const NORTH_SOUTH: i32 = 6;
    const NORTH_EAST: i32 = 7;
    const NORTH_WEST: i32 = 8;
    const SOUTH_EAST: i32 = 9;
    const SOUTH_WEST: i32 = 10;
    const NORTH_EAST_SOUTH_WEST: i32 = 11;
    const NORTH_WEST_SOUTH_EAST: i32 = 12;
    const CROSS: i32 = 13;
    const CURSOR_COPY: i32 = 14;
    const CURSOR_FORBID: i32 = 15;
    const HAND_GRABBING: i32 = 17;
    const HAND_OPEN: i32 = 18;
    const HAND_POINTING: i32 = 19;
    const HELP: i32 = 20;
    const MOVE: i32 = 21;
    const RESIZE_LEFT_RIGHT: i32 = 22;
    const RESIZE_UP_DOWN: i32 = 23;
    const TEXT_CURSOR: i32 = 26;
    const ZOOM_IN: i32 = 27;
    const ZOOM_OUT: i32 = 28;
    const HORIZONTAL_TEXT_CURSOR: i32 = 39;
    const LOADING: i32 = 42;
    match icon {
        Icon::Default | Icon::None | Icon::ContextMenu | Icon::Alias => DEFAULT,
        Icon::Help => HELP,
        Icon::PointingHand => HAND_POINTING,
        Icon::Progress | Icon::Wait => LOADING,
        Icon::Cell | Icon::Crosshair => CROSS,
        Icon::Text => TEXT_CURSOR,
        Icon::VerticalText => HORIZONTAL_TEXT_CURSOR,
        Icon::Copy => CURSOR_COPY,
        Icon::Move | Icon::AllScroll => MOVE,
        Icon::NoDrop | Icon::NotAllowed => CURSOR_FORBID,
        Icon::Grab => HAND_OPEN,
        Icon::Grabbing => HAND_GRABBING,
        Icon::ResizeHorizontal => WEST_EAST,
        Icon::ResizeVertical => NORTH_SOUTH,
        Icon::ResizeNeSw => NORTH_EAST_SOUTH_WEST,
        Icon::ResizeNwSe => NORTH_WEST_SOUTH_EAST,
        Icon::ResizeEast => EAST,
        Icon::ResizeWest => WEST,
        Icon::ResizeSouth => SOUTH,
        Icon::ResizeNorth => NORTH,
        Icon::ResizeNorthEast => NORTH_EAST,
        Icon::ResizeNorthWest => NORTH_WEST,
        Icon::ResizeSouthEast => SOUTH_EAST,
        Icon::ResizeSouthWest => SOUTH_WEST,
        Icon::ResizeColumn => RESIZE_LEFT_RIGHT,
        Icon::ResizeRow => RESIZE_UP_DOWN,
        Icon::ZoomIn => ZOOM_IN,
        Icon::ZoomOut => ZOOM_OUT,
    }
}
