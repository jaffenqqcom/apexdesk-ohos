//! ApexDesk on HarmonyOS: the HAP's native module.
//!
//! ArkTS creates the ability, the native ability layer hands over an XComponent
//! surface and the input events, and this module starts the same program the
//! desktop builds: the settings, the recovery copies, and eframe's app loop,
//! whose HarmonyOS side lives in vendor/eframe.

use openharmony_ability::OpenHarmonyApp;
use openharmony_ability_derive::ability;

/// The native entry: ArkTS's NativeAbility calls it once, with the ability
/// layer already holding the window and the surface.
#[ability]
fn openharmony_app(app: OpenHarmonyApp) {
    // The ability layer owns the system log: the HAP's native module has no
    // captured stderr, so its `log` records have nowhere else to go.
    // Debug builds keep every record down to info; release builds keep only
    // warnings and errors so the device log is not flooded.
    let max_log_level = if cfg!(debug_assertions) {
        log::Level::Info
    } else {
        log::Level::Warn
    };
    openharmony_ability::init_logging(max_log_level);

    // The on-screen keyboard's text arrives as IME events (soft keyboard) and
    // as key events (hardware keyboard); the plugin routes the former.
    if let Err(e) = app.register_plugin(openharmony_ability_plugin_ime::ImeBridgePlugin) {
        log::warn!("[apex-ohos] the IME plugin could not be registered: {e}");
    }
    // The pointer's shape: egui names the icon it wants, and the back end asks
    // the system for the matching style.
    if let Err(e) = app.register_plugin(openharmony_ability_plugin_cursor::CursorBridgePlugin) {
        log::warn!("[apex-ohos] the cursor plugin could not be registered: {e}");
    }
    // The system's open, save and folder dialogs, which File > Open and Save use.
    if let Err(e) = app.register_plugin(openharmony_ability_plugin_filepicker::FilePickerBridgePlugin) {
        log::warn!("[apex-ohos] the file picker could not be registered: {e}");
    }
    // Files dropped on the window and files the system opens with this program
    // ("Open with"): both reach the frame as dropped files, which the program
    // opens the same way it does on the desktop.
    if let Err(e) = app.register_plugin(openharmony_ability_plugin_filedropin::FileDropInBridgePlugin) {
        log::warn!("[apex-ohos] the file drop plugin could not be registered: {e}");
    }
    if let Err(e) = app.register_plugin(openharmony_ability_plugin_filelaunch::FileLaunchBridgePlugin) {
        log::warn!("[apex-ohos] the open-with plugin could not be registered: {e}");
    }
    // External URLs (Help, Get Data pages, mail links) and files handed to the
    // program registered for their type: HarmonyOS has no `xdg-open`.
    if let Err(e) = app.register_plugin(openharmony_ability_plugin_url::UrlBridgePlugin) {
        log::warn!("[apex-ohos] the URL plugin could not be registered: {e}");
    }
    if let Err(e) = app.register_plugin(openharmony_ability_plugin_openbysys::OpenBySysBridgePlugin) {
        log::warn!("[apex-ohos] the open-by-system plugin could not be registered: {e}");
    }
    // The system's print dialog and Read Aloud.
    if let Err(e) = app.register_plugin(openharmony_ability_plugin_print::PrintBridgePlugin) {
        log::warn!("[apex-ohos] the print plugin could not be registered: {e}");
    }
    if let Err(e) = app.register_plugin(openharmony_ability_plugin_tts::SpeechBridgePlugin) {
        log::warn!("[apex-ohos] the speech plugin could not be registered: {e}");
    }
    openharmony_ability_plugin_filedropin::set_filedropin_callback(Box::new(|event| {
        if let openharmony_ability_plugin_filedropin::FileDropEventData::Drop { files, .. } = event {
            log::info!("[apex-ohos] drop with {} file(s)", files.len());
            for uri in files {
                // The URI grants read access only once the ability asks for it.
                let _ = openharmony_ability::activate_permission(&uri);
                match openharmony_ability::path_from_uri(&uri) {
                    Some(path) => eframe::push_dropped_file(path),
                    None => log::warn!("[apex-ohos] dropped URI is not a file: {uri}"),
                }
            }
        }
    }));
    openharmony_ability_plugin_filelaunch::set_filelaunch_callback(Box::new(|uris| {
        log::info!("[apex-ohos] open with: {} file(s)", uris.len());
        for uri in uris {
            // "Open with" hands over a URI; the read permission is separate.
            let _ = openharmony_ability::activate_permission(&uri);
            match openharmony_ability::path_from_uri(&uri) {
                Some(path) => eframe::push_dropped_file(path),
                None => log::warn!("[apex-ohos] opened URI is not a file: {uri}"),
            }
        }
    }));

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
    // The system keeps the folder grants the user gave across restarts, but a
    // new process has to activate them: `open_path` does that for a file before
    // reading it, and the folders named in the options need the same step.
    restore_folder_grants(&prefs);
    let files: Vec<std::path::PathBuf> = Vec::new();
    // The ability handed to this entry owns the window: hand it to the runner
    // (the global one is published later, once the session starts).
    files::init(app.clone());
    let result = eframe::run_native_with_app(app, "ApexDesk", crate::options(None, crate::renderer(&prefs), &prefs, false), Box::new(move |cc| {
        Ok(Box::new(crate::app::App::new(cc, files, None, started)))
    }));

    if let Err(e) = result {
        log::error!("[apex-ohos] the window could not start: {e}");
        crate::diag::warning(&format!("the window could not start: {e}"));
    }
}

/// Re-activates the persisted grant of every folder named in the options.
/// HarmonyOS keeps the grant across restarts but only activates it in the
/// process that asks, so a new process asks again before reading.
fn restore_folder_grants(settings: &crate::settings::Settings) {
    let folders = [
        &settings.templates_folder,
        &settings.building_blocks_folder,
        &settings.library_folder,
        &settings.dictionaries_folder,
        &settings.cert_roots,
    ];
    for folder in folders {
        let folder = folder.trim();
        if folder.is_empty() {
            continue;
        }
        log::info!("[apex-ohos] restoring the grant of {folder}");
        // The call answers the path it resolved; a folder the system refuses
        // comes back unchanged, which is what the debug record shows.
        let resolved = openharmony_ability::ensure_root_authorized(folder);
        log::debug!("[apex-ohos] the grant of {folder} resolves to {}", resolved.display());
    }
    for folder in &settings.trusted_locations {
        log::info!("[apex-ohos] restoring the grant of {}", folder.display());
        let resolved = openharmony_ability::ensure_root_authorized(&folder.to_string_lossy());
        log::debug!("[apex-ohos] the grant of {} resolves to {}", folder.display(), resolved.display());
    }
}

/// Opens a URL in the browser or the mail client, and an absolute path with the
/// program the system registered for its type. HarmonyOS has no `xdg-open`;
/// the two ability-layer plugins ask the system instead.
pub fn open_external(target: &str) -> bool {
    log::info!("[apex-ohos] opening {target} outside the program");
    let target = target.trim().to_owned();
    if target.is_empty() {
        return false;
    }
    let Some(app) = files::app() else {
        log::warn!("[apex-ohos] the ability layer is not available; {target} is not opened");
        return false;
    };
    let is_url = target.contains("://") || target.starts_with("mailto:");
    let absolute = std::path::Path::new(&target).is_absolute();
    if !is_url && !absolute {
        log::warn!("[apex-ohos] {target} is neither a URL nor an absolute path");
        return false;
    }
    // Off the frame's thread: the bridge answers on the UI thread, so waiting
    // for it here would deadlock the frame (and freeze the window).
    let spawned = std::thread::Builder::new().name("open-external".into()).spawn(move || {
        let result = if is_url {
            use openharmony_ability_plugin_url::UrlExt;
            let url = target.clone();
            files::run_future(async move { app.open_url(url).await })
        } else {
            use openharmony_ability_plugin_openbysys::OpenBySysExt;
            let path = target.clone();
            files::run_future(async move { app.open_file(path).await })
        };
        match result {
            Ok(()) => log::info!("[apex-ohos] the system opened {target}"),
            Err(e) => log::warn!("[apex-ohos] the system refused to open {target}: {e}"),
        }
    });
    match spawned {
        Ok(_) => true,
        Err(e) => {
            log::warn!("[apex-ohos] the open thread could not start: {e}");
            false
        }
    }
}

/// The system's print dialog, through the ability layer's print plugin: the file
/// goes over as an absolute path and the system shows its own print UI, so no
/// CUPS client is needed.
pub fn print_pdf(path: &std::path::Path) -> Result<(), String> {
    use openharmony_ability_plugin_print::PrintExt;
    let Some(app) = files::app() else {
        return Err("the ability layer is not available".into());
    };
    let path = path.to_string_lossy().into_owned();
    std::thread::Builder::new()
        .name("print-dialog".into())
        .spawn(move || {
            // The bridge copies the path, so the local one stays here to be
            // removed once the system print page has closed.
            let handed = path.clone();
            let result = files::run_future(async move { app.print_files(vec![handed]).await });
            // The page reads the file until it closes, so the temporary PDF is
            // removed after the call answers, not when it starts.
            if let Err(e) = apex_fs::remove_file(&path) {
                log::warn!("[apex-ohos] the printed PDF {path} could not be removed: {e}");
            }
            match result {
                Ok(accepted) => log::info!("[apex-ohos] the print dialog finished (accepted={accepted})"),
                Err(e) => log::warn!("[apex-ohos] the print dialog failed: {e}"),
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Read Aloud through the ability layer's speech plugin (Core Speech Kit on the
/// ArkTS side). The engine has no rate control, so `rate` is only kept for the
/// caller's signature.
pub fn speak_text(text: &str, lang: &str, _rate: f32) -> Result<(), String> {
    use openharmony_ability_plugin_tts::{SpeakRequest, SpeechExt};
    let Some(app) = files::app() else {
        return Err("the ability layer is not available".into());
    };
    let request = SpeakRequest { text: text.to_owned(), language: Some(lang.to_owned()) };
    let result = files::run_future(async move { app.speak(request).await });
    result.map(|_| ()).map_err(|e| e.to_string())
}

/// Stops the utterance in flight. Runs on its own thread: the answer is
/// delivered on the frame's thread, so waiting for it there would deadlock.
pub fn stop_speech() {
    use openharmony_ability_plugin_tts::SpeechExt;
    let Some(app) = files::app() else { return };
    let spawned = std::thread::Builder::new().name("speech-stop".into()).spawn(move || {
        let result = files::run_future(async move { app.stop_speaking().await });
        if let Err(e) = result {
            log::warn!("[apex-ohos] stopping the speech failed: {e}");
        }
    });
    if let Err(e) = spawned {
        log::warn!("[apex-ohos] the speech stop thread could not start: {e}");
    }
}

/// Re-activates the grants that let `path` open by path.
///
/// HarmonyOS forgets URI grants when the process ends. A file dropped on the
/// window, or opened with this program, is granted for the file itself, and the
/// ability layer re-activates that grant here. The picker grants the file only
/// and never the directory above it, so no second grant is asked for.
pub fn authorize_for(path: &std::path::Path) {
    let Some(file) = path.to_str() else {
        log::warn!("[apex-ohos] {path:?} is not valid UTF-8; its grant is left alone");
        return;
    };
    // The file keeps a persisted grant of its own since the session that opened
    // it: turning the path back into its URI and activating that grant is what
    // makes std::fs open it again.
    let _ = openharmony_ability::ensure_root_authorized(file);
    // The call answers the path itself whether or not the grant came back, so
    // the record says what was asked, not what happened: an open that then
    // fails reports the truth through its own error.
    log::info!("[apex-ohos] asked to re-activate the grant of {:?}", path.file_name());
}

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

    /// The ability the entry stored, for the calls made after start-up.
    pub fn app() -> Option<OpenHarmonyApp> {
        APP.get().cloned().or_else(openharmony_ability::global_app)
    }

    /// Runs a future to completion on the calling thread (a worker here).
    pub fn run_future<F: std::future::Future>(future: F) -> F::Output {
        block_on(future)
    }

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
        // Saving picks a folder: HarmonyOS grants a picked folder for path
        // access, while a picked file is granted only for URI access, which a
        // path-based create cannot use. The file name is made here, so callers
        // keep asking for a path without knowing any of that.
        let save_name = (request.kind == Kind::Save).then(|| request.file_name.clone());
        let spawned = std::thread::Builder::new().name("file picker".into()).spawn(move || {
            let paths = match block_on(app.show_file_dialog(options)) {
                Ok(response) => response.files.iter().filter_map(|uri| {
                    // Kept in the log so a refused write can be traced to the
                    // URI the picker handed over, not just its path.
                    let authorized = openharmony_ability::persist_permission(uri);
                    let path = openharmony_ability::path_from_uri(uri);
                    log::info!("[apex-ohos] picker uri={uri} persist={authorized} path={path:?}");
                    // The picker grants the file itself and never the directory
                    // above it, so a path-based read needs no second grant.
                    path
                }).collect::<Vec<_>>(),
                Err(e) => {
                    log::warn!("[apex-ohos] the file picker answered nothing: {e}");
                    Vec::new()
                }
            };
            let paths: Vec<PathBuf> = match save_name {
                Some(name) => paths.into_iter().map(|dir| unique_path(&dir, &name)).collect(),
                None => paths,
            };
            let _ = tx.send((!paths.is_empty()).then_some(paths));
        });
        if let Err(e) = spawned {
            log::error!("[apex-ohos] the file picker thread could not start: {e}");
        }
    }

    /// A path in `dir` for `name`, numbered when that name is already taken.
    pub fn unique_path(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
        let first = dir.join(name);
        if !first.exists() {
            return first;
        }
        let stem = std::path::Path::new(name).file_stem().and_then(|s| s.to_str()).unwrap_or(name);
        let ext = std::path::Path::new(name).extension().and_then(|s| s.to_str()).unwrap_or("");
        for n in 2..1000u32 {
            let candidate = if ext.is_empty() {
                dir.join(format!("{stem}-{n}"))
            } else {
                dir.join(format!("{stem}-{n}.{ext}"))
            };
            if !candidate.exists() {
                return candidate;
            }
        }
        first
    }

    /// The picker's own options for what the window asked.
    fn options_of(request: &Request) -> FileDialogOptions {
        let dialog = match request.kind {
            Kind::Pick | Kind::PickMany => dialog_type::OPEN_FILE,
            // Saving picks a folder; see `ask`.
            Kind::Folder | Kind::Save => dialog_type::OPEN_FOLDER,
        };
        let mut options = FileDialogOptions::new(dialog).allow_many(matches!(request.kind, Kind::PickMany));
        if let Some(dir) = &request.dir {
            options = options.default_location(dir.to_string_lossy().into_owned());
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