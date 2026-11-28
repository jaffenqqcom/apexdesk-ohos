//! HarmonyOS's own fonts, from its font configuration.
//!
//! The file names in `FACES` and in `cjk::script_files` are the ones Windows,
//! macOS and Linux use. HarmonyOS ships the same families under other names
//! (`HarmonyOS_Sans.ttf`, `NotoSans[wdth,wght].ttf`), so none of them match
//! and the interface fell back to the faces bundled with egui.
//!
//! `/system/etc/fontconfig.json` names what the file names do not: the
//! directories holding the fonts, the generic families ("HarmonyOS Sans",
//! "Noto Serif", "Noto Sans Mono") and the fallback family of every script.
//! The fonts carry those same family names in their `name` table, which is
//! what `read_faces` reads, so the two are joined by name instead of by
//! guessing at file names.
//!
//! Bold: the system's faces are variable fonts whose weight comes from the
//! `wght` axis, and it ships no static bold file. A second `FontData` over
//! the same bytes selects the weight (see `FontTweak::coords`).
//!
//! Only compiled for HarmonyOS.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use eframe::egui::epaint::text::VariationCoords;
use eframe::egui::{FontData, FontDefinitions, FontTweak};

use super::{Face, Family, slot};

/// The system's font configuration.
const CONFIG: &str = "/system/etc/fontconfig.json";

/// Weight of the bold instance made out of a variable font.
const BOLD_WEIGHT: f32 = 700.0;

/// What the configuration says about the system's fonts.
pub(crate) struct System {
    /// Directories the system keeps its fonts in.
    dirs: Vec<PathBuf>,
    /// Every font file found under them.
    paths: Vec<PathBuf>,
    /// The generic families, in the order the system prefers them.
    generic: Vec<String>,
    /// Script tag ("und-Arab", "und-Thai"...) to the families that cover it.
    fallback: HashMap<String, Vec<String>>,
    /// Lowercase family name to its faces, read from the fonts themselves.
    families: BTreeMap<String, Family>,
}

impl System {
    /// The generic family the system gives to sans, serif or mono text.
    fn family(&self, want: Face) -> Option<&Family> {
        let name = self.generic.iter().find(|n| is_kind(n, want))?.to_lowercase();
        if let Some(found) = self.families.get(&name) {
            return Some(found);
        }
        // A collection's faces carry a script suffix: the "Noto Serif" of the
        // configuration is "Noto Serif CJK JP" and its siblings in the file.
        self.families.iter().find(|(key, _)| key.starts_with(&name)).map(|(_, family)| family)
    }

    /// Regular faces of the families the configuration gives a script.
    fn script(&self, tag: &str) -> Vec<(PathBuf, u32)> {
        let Some(names) = self.fallback.get(tag) else { return Vec::new() };
        names
            .iter()
            .filter_map(|name| {
                let family = self.families.get(&name.to_lowercase())?;
                let (path, index, _, _) = family.faces.iter().flatten().next()?;
                Some((path.clone(), *index))
            })
            .collect()
    }
}

/// Whether a generic family name is the system's sans, serif or mono face.
fn is_kind(name: &str, want: Face) -> bool {
    let name = name.to_lowercase();
    match want {
        Face::Serif => name.contains("serif"),
        Face::Mono => name.contains("mono"),
        // The system's own text face: neither of the above, and not one of the
        // narrow or digits-only variants listed beside it.
        Face::Sans => {
            !name.contains("serif")
                && !name.contains("mono")
                && !name.contains("digit")
                && !name.contains("condensed")
        }
    }
}

/// The system's fonts, read once.
pub(crate) fn system() -> Option<&'static System> {
    static SYSTEM: OnceLock<Option<System>> = OnceLock::new();
    SYSTEM.get_or_init(load).as_ref()
}

/// Every font file the system has, for the fallback chains.
pub(crate) fn paths() -> Vec<PathBuf> {
    system().map(|s| s.paths.clone()).unwrap_or_default()
}

/// The directories alone, for a caller that only scans them.
pub(crate) fn dirs() -> Option<Vec<PathBuf>> {
    system().map(|s| s.dirs.clone())
}

fn load() -> Option<System> {
    let started = std::time::Instant::now();
    let bytes = match apex_fs::read(CONFIG) {
        Ok(bytes) => bytes,
        Err(e) => {
            log::warn!("[apex-ohos] {CONFIG} could not be read: {e}");
            return None;
        }
    };
    let json: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(json) => json,
        Err(e) => {
            log::warn!("[apex-ohos] {CONFIG} is not valid JSON: {e}");
            return None;
        }
    };
    let dirs: Vec<PathBuf> = json
        .get("fontdir")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|d| d.as_str()).map(PathBuf::from).collect())
        .unwrap_or_default();
    let generic: Vec<String> = json
        .get("generic")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|g| Some(g.get("family")?.as_str()?.to_owned())).collect())
        .unwrap_or_default();
    if dirs.is_empty() || generic.is_empty() {
        log::warn!("[apex-ohos] {CONFIG} names no font directory or no generic family");
        return None;
    }
    let mut fallback = HashMap::new();
    if let Some(blocks) = json.get("fallback") {
        collect_fallback(blocks, &mut fallback);
    }
    let mut paths = Vec::new();
    for dir in &dirs {
        super::scan(dir, 4, &mut paths);
    }
    let families = super::build_db(paths.clone());
    log::info!(
        "[apex-ohos] system fonts: {} families from {} file(s) in {} directory(ies) in {:.0} ms, generic {:?}",
        families.len(),
        paths.len(),
        dirs.len(),
        started.elapsed().as_secs_f64() * 1000.0,
        generic
    );
    Some(System { dirs, paths, generic, fallback, families })
}

/// Collects "script tag to family" from the nested `fallback` blocks, whose
/// entries are either {"und-Arab": "Family"} or a list around them.
fn collect_fallback(value: &serde_json::Value, out: &mut HashMap<String, Vec<String>>) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, item) in map {
                match item {
                    // The axis table of a family is not a script.
                    serde_json::Value::String(name) if key != "font-variations" => {
                        out.entry(key.clone()).or_default().push(name.clone());
                    }
                    serde_json::Value::Object(_) | serde_json::Value::Array(_) => {
                        collect_fallback(item, out);
                    }
                    _ => {}
                }
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                collect_fallback(item, out);
            }
        }
        _ => {}
    }
}

/// The faces of the system's sans, serif and mono families, registered in
/// `defs` under the names `FACES` uses, with a bold one each.
pub(crate) fn load_faces(defs: &mut FontDefinitions, names: &mut HashMap<(Face, bool), String>) {
    let Some(system) = system() else { return };
    for face in [Face::Sans, Face::Serif, Face::Mono] {
        let Some(family) = system.family(face) else {
            log::warn!("[apex-ohos] the system names no {face:?} family");
            continue;
        };
        let regular = family.faces[slot(false, false)]
            .as_ref()
            .or_else(|| family.faces.iter().flatten().next());
        let Some((path, index, _, _)) = regular else {
            log::warn!("[apex-ohos] the family {} has no regular face", family.name);
            continue;
        };
        let Some(bytes) = leaked(path) else { continue };
        let regular_name = format!("sys:{face:?}:{}#{index}", path.display());
        let mut data = FontData::from_static(bytes);
        data.index = *index;
        defs.font_data.insert(regular_name.clone(), std::sync::Arc::new(data));
        names.insert((face, false), regular_name);
        let bold_name = format!("sys:{face:?}:{}#{index}#bold", path.display());
        if let Some((bold_path, bold_index, _, _)) = family.faces[slot(true, false)].as_ref() {
            let Some(bold_bytes) = leaked(bold_path) else { continue };
            let mut data = FontData::from_static(bold_bytes);
            data.index = *bold_index;
            defs.font_data.insert(bold_name.clone(), std::sync::Arc::new(data));
            names.insert((face, true), bold_name);
        } else if let Some(weight) = bold_weight(bytes, *index) {
            // No bold file: the same variable font at the bold weight.
            let mut data = FontData::from_static(bytes).tweak(FontTweak {
                coords: VariationCoords::new([(b"wght", weight)]),
                ..Default::default()
            });
            data.index = *index;
            defs.font_data.insert(bold_name.clone(), std::sync::Arc::new(data));
            names.insert((face, true), bold_name);
        } else {
            log::info!("[apex-ohos] {} has no bold face and no weight axis", family.name);
        }
        log::info!("[apex-ohos] {face:?} text uses {} ({})", family.name, path.display());
    }
}

/// The weight to ask of a variable font's `wght` axis, if it has one.
pub(crate) fn bold_weight(bytes: &[u8], index: u32) -> Option<f32> {
    use skrifa::MetadataProvider as _;
    use skrifa::Tag;
    let font = skrifa::FontRef::from_index(bytes, index).ok()?;
    let axis = font.axes().iter().find(|a| a.tag() == Tag::new(b"wght"))?;
    Some(BOLD_WEIGHT.clamp(axis.min_value(), axis.max_value()))
}

/// Regular faces of the families the configuration gives a script.
pub(crate) fn script_faces(tag: &str) -> Vec<(PathBuf, u32)> {
    system().map(|s| s.script(tag)).unwrap_or_default()
}

/// The bytes of a font file, kept for the life of the process so that a
/// regular and a bold instance of a variable font share them.
pub(crate) fn leaked(path: &Path) -> Option<&'static [u8]> {
    static FILES: OnceLock<Mutex<HashMap<PathBuf, &'static [u8]>>> = OnceLock::new();
    let files = FILES.get_or_init(|| Mutex::new(HashMap::new()));
    let mut files = match files.lock() {
        Ok(files) => files,
        Err(e) => {
            log::warn!("[apex-ohos] the loaded font files are poisoned: {e}");
            return None;
        }
    };
    if let Some(bytes) = files.get(path) {
        return Some(bytes);
    }
    let bytes = match apex_fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) => {
            log::warn!("[apex-ohos] the font {} could not be read: {e}", path.display());
            return None;
        }
    };
    let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
    files.insert(path.to_path_buf(), bytes);
    Some(bytes)
}

/// A bold instance of a face whose file has a weight axis, registered in
/// `defs` once and returned by name. A family with no bold file of its own
/// (the system's are variable fonts) uses it for its bold text.
pub(crate) fn bold_instance(defs: &mut FontDefinitions, path: &Path, index: u32) -> Option<String> {
    let name = format!("bold:{}#{index}", path.display());
    if defs.font_data.contains_key(&name) {
        return Some(name);
    }
    let bytes = leaked(path)?;
    let weight = bold_weight(bytes, index)?;
    let mut data = FontData::from_static(bytes).tweak(FontTweak {
        coords: VariationCoords::new([(b"wght", weight)]),
        ..Default::default()
    });
    data.index = index;
    defs.font_data.insert(name.clone(), std::sync::Arc::new(data));
    log::debug!("[apex-ohos] bold instance of {} at weight {weight}", path.display());
    Some(name)
}

/// A copy of an already loaded face that draws its glyphs thicker, for a bold
/// weight the font has no face and no weight axis for (the CJK system fonts).
pub(crate) fn synthetic_bold(defs: &mut FontDefinitions, base: Option<&String>) -> Option<String> {
    let base = base?;
    let name = format!("{base}#synthetic-bold");
    if defs.font_data.contains_key(&name) {
        return Some(name);
    }
    let data = defs.font_data.get(base)?.clone();
    let mut data = (*data).clone();
    // The marker coordinate epaint strokes the outline for; no font has such
    // an axis, so the glyphs and their metrics stay as they were.
    data.tweak.coords = VariationCoords::new([(b"sbld", 1.0)]);
    defs.font_data.insert(name.clone(), std::sync::Arc::new(data));
    log::debug!("[apex-ohos] synthetic bold of {base}");
    Some(name)
}
