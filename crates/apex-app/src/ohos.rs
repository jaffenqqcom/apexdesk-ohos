//! ApexDesk on HarmonyOS: the HAP's native module.
//!
//! ArkTS creates the ability, the native ability layer hands over an XComponent
//! surface and the input events, and this module starts the same program the
//! desktop builds: the settings, the recovery copies, and eframe's app loop,
//! whose HarmonyOS side lives in vendor/eframe.

use openharmony_ability::OpenHarmonyApp;
use openharmony_ability_derive::ability;

/// Logs through hilog, the system's own log: the HAP's native module has no
/// captured stderr, so hilog is where device logs are read from.
struct Hilog;

#[link(name = "hilog_ndk.z")]
unsafe extern "C" {
    fn OH_LOG_Print(kind: i32, level: i32, domain: u32, tag: *const std::ffi::c_char, format: *const std::ffi::c_char, ...) -> i32;
}

/// The app's log domain (0x0000-0xFFFF are free for applications).
const DOMAIN: u32 = 0x0A17;
const LOG_APP: i32 = 0;

impl log::Log for Hilog {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let level = match record.level() {
            log::Level::Error => 6,
            log::Level::Warn => 5,
            log::Level::Info => 4,
            log::Level::Debug => 3,
            log::Level::Trace => 3,
        };
        let tag = std::ffi::CString::new(record.target().rsplit("::").next().unwrap_or(record.target())).unwrap_or_default();
        let message = std::ffi::CString::new(format!("{}", record.args())).unwrap_or_default();
        // SAFETY: both strings are NUL-terminated and live for the call; the
        // format takes one public string argument.
        unsafe {
            OH_LOG_Print(LOG_APP, level, DOMAIN, tag.as_ptr(), c"%{public}s".as_ptr(), message.as_ptr());
        }
    }

    fn flush(&self) {}
}

/// The native entry: ArkTS's NativeAbility calls it once, with the ability
/// layer already holding the window and the surface.
#[ability]
fn openharmony_app(app: OpenHarmonyApp) {
    let _ = log::set_logger(&Hilog);
    log::set_max_level(log::LevelFilter::Info);

    // The on-screen keyboard's text arrives as IME events (soft keyboard) and
    // as key events (hardware keyboard); the plugin routes the former.
    if let Err(e) = app.register_plugin(openharmony_ability_plugin_ime::ImeBridgePlugin) {
        log::warn!("[apex-ohos] the IME plugin could not be registered: {e}");
    }
    // The system's open, save and folder dialogs, which File > Open and Save use.
    if let Err(e) = app.register_plugin(openharmony_ability_plugin_filepicker::FilePickerBridgePlugin) {
        log::warn!("[apex-ohos] the file picker could not be registered: {e}");
    }

    // Where the app may write: the sandbox's own directories. Without them the
    // settings, recovery copies and temporary files would go to paths the HAP
    // cannot touch (/tmp, an unset $HOME).
    // SAFETY: at startup, before the program starts any thread.
    unsafe {
        if std::env::var_os("HOME").is_none()
            && let Some(dir) = app.home_directory().or_else(|| app.base_path())
        {
            std::env::set_var("HOME", dir);
        }
        if std::env::var_os("TMPDIR").is_none()
            && let Some(base) = app.base_path()
        {
            std::env::set_var("TMPDIR", std::path::Path::new(&base).join("cache"));
        }
    }

    // HarmonyOS sets no `LANG`, and the ability layer knows the system's
    // preferred locales. The interface language and the CJK face follow it.
    if let Some(list) = app.preferred_locales() {
        log::info!("[apex-ohos] preferred locales: {list}");
        if let Some(first) = list.split([',', ';', ':']).map(str::trim).find(|s| !s.is_empty()) {
            apex_i18n::set_system_locale(first);
            // The sandbox exports LANG=C (or nothing), and the interface reads
            // LANG before the system locale, so the ability's list wins instead.
            // SAFETY: at start-up, before the program spawns any thread.
            unsafe {
                std::env::set_var("LANG", first);
                std::env::remove_var("LC_ALL");
                std::env::remove_var("LC_MESSAGES");
            }
            log::info!("[apex-ohos] system locale set to {first}");
        }
    } else {
        log::warn!("[apex-ohos] the ability layer reported no preferred locales");
    }

    // The system's fonts are where CJK text comes from; a sandbox that cannot
    // read them would show every non-Latin glyph as a box.
    match std::fs::read_dir("/system/fonts") {
        Ok(entries) => log::info!("[apex-ohos] system fonts: {} entries", entries.count()),
        Err(e) => log::warn!("[apex-ohos] /system/fonts is not readable: {e}"),
    }

    let started = web_time::Instant::now();
    crate::safe_library_search();
    crate::system_locale();
    crate::settings::adopt_old_folder();
    // Cropped pictures written to web pages, e-books and Markdown are cut.
    apex_io::picture::set_decoder(|b| crate::images::decode(b).map(|d| (d.width, d.height, d.rgba.to_vec())));
    // Crash reports stay on this device (File > Diagnostics); a panic is also
    // said on hilog, where a device-side run can be read.
    crate::diag::install();
    {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let message = info
                .payload()
                .downcast_ref::<&str>()
                .map(|s| (*s).to_owned())
                .or_else(|| info.payload().downcast_ref::<String>().cloned())
                .unwrap_or_default();
            let at = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
            log::error!("[apex-ohos] panic at {at}: {message}");
            previous(info);
        }));
    }

    let prefs = crate::settings::Settings::load();
    let files: Vec<std::path::PathBuf> = Vec::new();
    // The ability handed to this entry owns the window: hand it to the runner
    // (the global one is published later, once the session starts).
    files::init(app.clone());
    let result = eframe::run_native_with_app(app, "ApexDesk", crate::options(None, eframe::Renderer::Glow, &prefs, false), Box::new(move |cc| {
        Ok(Box::new(crate::app::App::new(cc, files, None, started)))
    }));

    if let Err(e) = result {
        log::error!("[apex-ohos] the window could not start: {e}");
        crate::diag::warning(&format!("the window could not start: {e}"));
    }
}
/// The system's file dialogs: the picker the HAP's ArkTS side shows.
pub mod files {
    use std::path::PathBuf;
    use std::sync::mpsc;

    use openharmony_ability::OpenHarmonyApp;
    use openharmony_ability_plugin_filepicker::{dialog_type, FileDialogFilter, FileDialogOptions, FilePickerExt};

    use crate::file_dialog::Kind;

    /// What the window asked for.
    pub struct Request {
        pub kind: Kind,
        pub title: String,
        pub file_name: String,
        pub exts: Vec<String>,
        pub dir: Option<PathBuf>,
    }

    /// The ability the entry was handed, for the calls the bridge makes later.
    static APP: std::sync::OnceLock<OpenHarmonyApp> = std::sync::OnceLock::new();

    /// Remembers the ability for the picker (the entry calls it once).
    pub fn init(app: OpenHarmonyApp) {
        let _ = APP.set(app);
    }

    /// Opens the picker without blocking the window; the answer travels down
    /// the channel (None when cancelled) and the next frame picks it up.
    pub fn ask(request: Request, tx: mpsc::Sender<Option<Vec<PathBuf>>>) {
        let Some(app) = APP.get().cloned().or_else(openharmony_ability::global_app) else {
            let _ = tx.send(None);
            return;
        };
        let options = options_of(&request);
        let spawned = std::thread::Builder::new().name("file picker".into()).spawn(move || {
            let paths = match block_on(app.show_file_dialog(options)) {
                Ok(response) => response.files.iter().filter_map(|uri| openharmony_ability::path_from_uri(uri)).collect::<Vec<_>>(),
                Err(e) => {
                    log::warn!("[apex-ohos] the file picker answered nothing: {e}");
                    Vec::new()
                }
            };
            let _ = tx.send((!paths.is_empty()).then_some(paths));
        });
        if let Err(e) = spawned {
            log::error!("[apex-ohos] the file picker thread could not start: {e}");
        }
    }

    /// The picker's own options for what the window asked.
    fn options_of(request: &Request) -> FileDialogOptions {
        let dialog = match request.kind {
            Kind::Pick | Kind::PickMany => dialog_type::OPEN_FILE,
            Kind::Folder => dialog_type::OPEN_FOLDER,
            Kind::Save => dialog_type::SAVE_FILE,
        };
        let mut options = FileDialogOptions::new(dialog).allow_many(matches!(request.kind, Kind::PickMany));
        if let Some(dir) = &request.dir {
            options = options.default_location(dir.to_string_lossy().into_owned());
        }
        if request.kind == Kind::Save && !request.file_name.is_empty() {
            options = options.default_file_name(request.file_name.clone());
        }
        if !request.exts.is_empty() {
            let pattern = request.exts.join(";");
            options = options.filters(vec![FileDialogFilter::new().name(request.title.clone()).pattern(pattern)]);
        }
        options
    }

    /// Runs a future to its end on this thread.
    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        use std::task::{Context, Poll, Wake, Waker};
        struct Unpark(std::thread::Thread);
        impl Wake for Unpark {
            fn wake(self: std::sync::Arc<Self>) {
                self.0.unpark();
            }
        }
        let waker = Waker::from(std::sync::Arc::new(Unpark(std::thread::current())));
        let mut cx = Context::from_waker(&waker);
        let mut future = std::pin::pin!(future);
        loop {
            match future.as_mut().poll(&mut cx) {
                Poll::Ready(value) => return value,
                Poll::Pending => std::thread::park(),
            }
        }
    }
}