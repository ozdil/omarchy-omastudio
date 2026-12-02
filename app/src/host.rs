//! `Host` singleton for QML: environment, the engine binary, the photo to open at
//! start and calls arriving on the control socket.

use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;

use crate::{ipc, language};

mod supported_extensions {
    include!("../../src/raw/supported_extensions.inc");
}

mod look_presets {
    include!("../../src/recipe/look_presets.inc");
}

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[cxx_qt::bridge]
pub mod qobject {
    // SAFETY: Qt C++ headers and helper functions match cxx-qt-lib and our C++ implementation
    // for the lifetime of the Qt application.
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qurl.h");
        type QUrl = cxx_qt_lib::QUrl;
        include!("viewport_rhi_bridge.h");
        fn clipboard_text_bounded(max_bytes: i32, exceeded: &mut bool) -> QString;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(QString, open_path, READ, CONSTANT)]
        #[qproperty(QString, home_dir, READ, CONSTANT)]
        #[qproperty(QString, xdg_state_dir, READ, CONSTANT)]
        #[qproperty(QString, xdg_config_dir, READ, CONSTANT)]
        #[qproperty(QString, engine_path, READ, CONSTANT)]
        #[qproperty(QString, version, READ, CONSTANT)]
        #[qproperty(QString, ui_language, READ, NOTIFY)]
        #[qproperty(QString, language_choice, READ, NOTIFY)]
        #[qproperty(QString, system_language, READ, NOTIFY)]
        #[qproperty(QString, omarchy_language_file, READ, CONSTANT)]
        #[qproperty(QString, format_locale, READ, NOTIFY)]
        #[qproperty(QString, omarchy_region_file, READ, CONSTANT)]
        #[qproperty(QString, available_languages, READ, CONSTANT)]
        #[qproperty(QString, raw_extensions, READ, CONSTANT)]
        #[qproperty(QString, image_extensions, READ, CONSTANT)]
        #[qproperty(bool, software_renderer, READ, CONSTANT)]
        #[qproperty(QString, display_color_space, READ, CONSTANT)]
        #[qproperty(bool, display_hdr_active, READ, CONSTANT)]
        #[qproperty(i32, display_max_luminance, READ, CONSTANT)]
        #[qproperty(i32, display_sdr_white_nits, READ, CONSTANT)]
        #[qproperty(bool, display_color_management, READ, CONSTANT)]
        type Host = super::HostRust;

        /// A control-socket call; answer it with `ipcReply(id, text)`. `args` is a
        /// JSON array.
        #[qsignal]
        fn ipc_call(self: Pin<&mut Host>, id: i32, method: QString, args: QString);

        #[qinvokable]
        fn ipc_reply(self: &Host, id: i32, text: &QString);

        /// Validates an IPC screenshot output path (`.png` only, no symlinks or `..`,
        /// inside an allowlisted runtime/cache/Pictures directory). Returns the canonical
        /// safe path, or `""` if rejected.
        #[qinvokable]
        fn validate_screenshot_path(self: &Host, path: &QString) -> QString;

        /// The local path of a `file://` URL from a file dialog, "" for anything else.
        #[qinvokable]
        fn local_path(self: &Host, url: &QUrl) -> QString;

        /// A `file://` URL for a local path ("~/" is the home folder), for a file
        /// dialog's starting folder; empty for anything that is not a folder.
        #[qinvokable]
        fn folder_url(self: &Host, path: &QString) -> QUrl;

        /// True when `path` refers to an existing directory on disk (used by drag-and-drop).
        #[qinvokable]
        fn is_directory(self: &Host, path: &QString) -> bool;

        /// Reads the system clipboard natively via Qt (`QClipboard`, Wayland & X11) bounded
        /// by `max_bytes`, returning JSON `{"text": "...", "exceeded": false}`.
        #[qinvokable]
        fn clipboard_text_bounded(self: &Host, max_bytes: i32) -> QString;

        /// Stores the interface language ("" follows the system) and updates
        /// `uiLanguage`; false when the choice could not be saved.
        #[qinvokable]
        fn set_ui_language(self: Pin<&mut Host>, code: &QString) -> bool;

        /// Reads the system language again (Omarchy's language file changed) and
        /// switches the interface when it follows the system.
        #[qinvokable]
        fn refresh_system_language(self: Pin<&mut Host>);

        /// Reads Omarchy's region format file (`51-omarchy-region`) and environment
        /// again and updates `formatLocale` when it changes.
        #[qinvokable]
        fn refresh_format_locale(self: Pin<&mut Host>);

        /// Interface state saved by `saveUiState` (panels, sections), "" when none.
        #[qinvokable]
        fn ui_state(self: &Host) -> QString;

        #[qinvokable]
        fn save_ui_state(self: &Host, json: &QString);

        /// Applies one of the 5 built-in look presets (matching `Recipe::fuji_classic_chrome`
        /// and friends in `src/recipe/mod.rs`) on top of `current_recipe_json`, resetting
        /// look-specific fields while keeping WB (unless overridden by the preset), exposure,
        /// crop and film simulation. Returns the updated recipe JSON, or `""` for unknown names.
        #[qinvokable]
        fn apply_look_preset(self: &Host, current_recipe_json: &QString, name: &QString) -> QString;
    }

    impl cxx_qt::Threading for Host {}
    impl cxx_qt::Initialize for Host {}
}

pub struct HostRust {
    open_path: QString,
    home_dir: QString,
    xdg_state_dir: QString,
    xdg_config_dir: QString,
    engine_path: QString,
    version: QString,
    ui_language: QString,
    language_choice: QString,
    system_language: QString,
    omarchy_language_file: QString,
    format_locale: QString,
    saw_region_file: bool,
    omarchy_region_file: QString,
    available_languages: QString,
    raw_extensions: QString,
    image_extensions: QString,
    software_renderer: bool,
    display_color_space: QString,
    display_hdr_active: bool,
    display_max_luminance: i32,
    display_sdr_white_nits: i32,
    display_color_management: bool,
}

impl Default for HostRust {
    fn default() -> Self {
        let home = std::env::var("HOME").unwrap_or_default();
        let xdg_state_dir = resolve_xdg_dir(
            std::env::var("XDG_STATE_HOME").ok().as_deref(),
            &home,
            ".local/state",
        );
        let xdg_config_dir = resolve_xdg_dir(
            std::env::var("XDG_CONFIG_HOME").ok().as_deref(),
            &home,
            ".config",
        );
        let raw_json = serde_json::to_string(supported_extensions::RAW_EXTENSIONS).unwrap_or_else(|_| "[]".into());
        let img_json = serde_json::to_string(supported_extensions::RASTER_EXTENSIONS).unwrap_or_else(|_| "[]".into());
        let software_renderer = std::env::var("QT_QUICK_BACKEND")
            .ok()
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("software"));
        let display = crate::wayland_color::detected();
        let (format_locale, saw_region_file) = language::format_locale_with_state(false);
        Self {
            open_path: QString::from(std::env::var("OMASTUDIO_OPEN_PATH").unwrap_or_default().as_str()),
            engine_path: QString::from(engine_path(&home).to_string_lossy().as_ref()),
            home_dir: QString::from(home.as_str()),
            xdg_state_dir: QString::from(xdg_state_dir.as_str()),
            xdg_config_dir: QString::from(xdg_config_dir.as_str()),
            version: QString::from(env!("CARGO_PKG_VERSION")),
            ui_language: QString::from(language::effective().as_str()),
            language_choice: QString::from(language::stored().as_str()),
            system_language: QString::from(language::system().as_str()),
            omarchy_language_file: QString::from(
                language::omarchy_file().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default().as_str(),
            ),
            format_locale: QString::from(format_locale.as_str()),
            saw_region_file,
            omarchy_region_file: QString::from(
                language::omarchy_region_file()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default()
                    .as_str(),
            ),
            available_languages: QString::from(language::AVAILABLE),
            raw_extensions: QString::from(raw_json.as_str()),
            image_extensions: QString::from(img_json.as_str()),
            software_renderer,
            display_color_space: QString::from(display.color_space.as_str()),
            display_hdr_active: display.hdr_active,
            display_max_luminance: display.max_luminance_nits as i32,
            display_sdr_white_nits: display.sdr_white_nits as i32,
            display_color_management: display.protocol_supported,
        }
    }
}

/// `OMASTUDIO_ENGINE`, else the engine next to this binary, else ~/.local/bin.
fn engine_path(home: &str) -> PathBuf {
    if let Some(p) = std::env::var_os("OMASTUDIO_ENGINE").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    let sibling = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|d| d.join("omastudio-engine")));
    if let Some(p) = sibling.filter(|p| p.is_file()) {
        return p;
    }
    let local = Path::new(home).join(".local/bin/omastudio-engine");
    if local.is_file() {
        return local;
    }
    PathBuf::from("/usr/bin/omastudio-engine")
}

impl cxx_qt::Initialize for qobject::Host {
    fn initialize(self: Pin<&mut Self>) {
        let qt = self.qt_thread();
        let served = ipc::serve(move |id, request| {
            let args = serde_json::to_string(&request.args).unwrap_or_else(|_| "[]".to_string());
            qt.queue(move |host: Pin<&mut qobject::Host>| {
                host.ipc_call(id, QString::from(request.method.as_str()), QString::from(args.as_str()));
            })
            .is_ok()
        });
        if let Err(e) = served {
            eprintln!("omastudio: control socket unavailable: {e}");
        }
    }
}

impl qobject::Host {
    pub fn ipc_reply(&self, id: i32, text: &QString) {
        ipc::reply(id, String::from(text));
    }

    pub fn validate_screenshot_path(&self, path: &QString) -> QString {
        let raw = String::from(path);
        match validate_screenshot_path_with_roots(&raw, &screenshot_allowed_roots()) {
            Some(safe) => QString::from(safe.to_string_lossy().as_ref()),
            None => QString::default(),
        }
    }

    pub fn local_path(&self, url: &cxx_qt_lib::QUrl) -> QString {
        url.to_local_file().unwrap_or_default()
    }

    pub fn folder_url(&self, path: &QString) -> cxx_qt_lib::QUrl {
        let path = String::from(path);
        let path = match path.strip_prefix("~/") {
            Some(rest) => Path::new(&String::from(&self.home_dir)).join(rest),
            None => PathBuf::from(path),
        };
        if path.is_absolute() && path.is_dir() {
            cxx_qt_lib::QUrl::from_local_file(&QString::from(path.to_string_lossy().as_ref()))
        } else {
            cxx_qt_lib::QUrl::default()
        }
    }

    pub fn is_directory(&self, path: &QString) -> bool {
        is_directory_path(&String::from(path))
    }

    pub fn clipboard_text_bounded(&self, max_bytes: i32) -> QString {
        let mut exceeded = false;
        let text = qobject::clipboard_text_bounded(max_bytes, &mut exceeded);
        let payload = serde_json::json!({
            "text": String::from(&text),
            "exceeded": exceeded,
        });
        QString::from(payload.to_string().as_str())
    }

    pub fn set_ui_language(mut self: Pin<&mut Self>, code: &QString) -> bool {
        let requested = String::from(code);
        let mut choice = if requested.is_empty() { String::new() } else { language::best_match(&requested).unwrap_or_default() };
        // Picking the system's own language keeps following the system
        if choice == language::system() {
            choice.clear();
        }
        let saved = language::store(&choice);
        if let Err(e) = &saved {
            eprintln!("omastudio: could not save the language: {e}");
        }
        let effective = if choice.is_empty() { language::system() } else { choice.clone() };
        let choice = QString::from(choice.as_str());
        if choice != self.language_choice {
            self.as_mut().rust_mut().get_mut().language_choice = choice;
            self.as_mut().language_choice_changed();
        }
        let effective = QString::from(effective.as_str());
        if effective != self.ui_language {
            self.as_mut().rust_mut().get_mut().ui_language = effective;
            self.as_mut().ui_language_changed();
        }
        saved.is_ok()
    }

    pub fn refresh_system_language(mut self: Pin<&mut Self>) {
        let system = QString::from(language::system().as_str());
        if system == self.system_language {
            return;
        }
        self.as_mut().rust_mut().get_mut().system_language = system.clone();
        self.as_mut().system_language_changed();
        if self.language_choice.is_empty() && system != self.ui_language {
            self.as_mut().rust_mut().get_mut().ui_language = system;
            self.as_mut().ui_language_changed();
        }
    }

    pub fn refresh_format_locale(mut self: Pin<&mut Self>) {
        let saw_region_file = self.saw_region_file;
        let (next, next_saw) = language::format_locale_with_state(saw_region_file);
        let changed = {
            let rust = self.as_mut().rust_mut().get_mut();
            apply_format_locale_refresh(&mut rust.format_locale, &mut rust.saw_region_file, &next, next_saw)
        };
        if changed {
            self.as_mut().format_locale_changed();
        }
    }

    pub fn ui_state(&self) -> QString {
        let text = ui_state_path()
            .and_then(|path| read_private_file_bounded(&path, UI_STATE_MAX).ok())
            .unwrap_or_default();
        QString::from(text.as_str())
    }

    pub fn save_ui_state(&self, json: &QString) {
        let text = String::from(json);
        if text.len() as u64 > UI_STATE_MAX || serde_json::from_str::<serde_json::Value>(&text).is_err() {
            return;
        }
        let Some(path) = ui_state_path() else {
            return;
        };
        if let Err(e) = write_private_file_atomic(&path, text.as_bytes()) {
            eprintln!("omastudio: cannot save {}: {e}", path.display());
        }
    }

    pub fn apply_look_preset(&self, current_recipe_json: &QString, name: &QString) -> QString {
        let cur = String::from(current_recipe_json);
        let preset_name = String::from(name);
        match apply_look_preset_json(&cur, &preset_name) {
            Some(updated) => QString::from(updated.as_str()),
            None => QString::default(),
        }
    }
}

fn apply_format_locale_change(current: &mut QString, next: &str) -> bool {
    let next = QString::from(next);
    if next == *current {
        return false;
    }
    *current = next;
    true
}

fn apply_format_locale_refresh(
    current: &mut QString,
    saw_region_file: &mut bool,
    next: &str,
    next_saw: bool,
) -> bool {
    *saw_region_file = next_saw;
    apply_format_locale_change(current, next)
}

/// Applies one of the 5 shared look presets on top of `current_recipe_json`.
///
/// Resets look-related fields (tone, presence, parametric curve, HSL, grading wheels,
/// sharpening, vignette) to engine defaults before applying the preset so looks replace
/// rather than stack, while preserving exposure, crop, rotation, film simulation, and
/// (unless overridden by the preset) white balance.
fn apply_look_preset_json(current_recipe_json: &str, name: &str) -> Option<String> {
    let spec = look_presets::find_look_preset(name)?;
    let mut val: serde_json::Value = serde_json::from_str(current_recipe_json).ok()?;
    let obj = val.as_object_mut()?;

    let zero_keys = [
        "contrast",
        "highlights",
        "shadows",
        "whites",
        "blacks",
        "texture",
        "clarity",
        "dehaze",
        "vibrance",
        "saturation",
        "curve_highlights",
        "curve_lights",
        "curve_darks",
        "curve_shadows",
        "vignette",
        "lift_luma",
        "gamma_luma",
        "gain_luma",
        "offset_luma",
    ];
    for key in zero_keys {
        obj.insert(key.to_string(), serde_json::json!(0.0));
    }
    obj.insert("sharpness".to_string(), serde_json::json!(spec.sharpness));
    obj.insert("lift".to_string(), serde_json::json!(spec.lift));
    obj.insert("lift_luma".to_string(), serde_json::json!(spec.lift_luma));
    obj.insert("gamma".to_string(), serde_json::json!([0.0, 0.0, 0.0]));
    obj.insert("gain".to_string(), serde_json::json!(spec.gain));
    obj.insert("gain_luma".to_string(), serde_json::json!(spec.gain_luma));
    obj.insert("offset".to_string(), serde_json::json!([0.0, 0.0, 0.0]));
    obj.insert("hsl_hue".to_string(), serde_json::json!(spec.hsl_hue));
    obj.insert("hsl_sat".to_string(), serde_json::json!(spec.hsl_sat));
    obj.insert("hsl_lum".to_string(), serde_json::json!(spec.hsl_lum));

    if let Some(temp) = spec.wb_temperature {
        obj.insert("wb_temperature".to_string(), serde_json::json!(temp));
    }
    if let Some(tint) = spec.wb_tint {
        obj.insert("wb_tint".to_string(), serde_json::json!(tint));
    }
    obj.insert("contrast".to_string(), serde_json::json!(spec.contrast));
    obj.insert("highlights".to_string(), serde_json::json!(spec.highlights));
    obj.insert("shadows".to_string(), serde_json::json!(spec.shadows));
    obj.insert("whites".to_string(), serde_json::json!(spec.whites));
    obj.insert("blacks".to_string(), serde_json::json!(spec.blacks));
    obj.insert("texture".to_string(), serde_json::json!(spec.texture));
    obj.insert("clarity".to_string(), serde_json::json!(spec.clarity));
    obj.insert("vibrance".to_string(), serde_json::json!(spec.vibrance));
    obj.insert("saturation".to_string(), serde_json::json!(spec.saturation));
    obj.insert("vignette".to_string(), serde_json::json!(spec.vignette));
    obj.insert("preset_name".to_string(), serde_json::json!(spec.id));

    serde_json::to_string(&val).ok()
}

const UI_STATE_MAX: u64 = 64 * 1024;

/// Normalizes an absolute directory path string: trims leading/trailing whitespace,
/// requires an absolute Unix path without NUL bytes or `..` traversal components,
/// and strips redundant trailing slashes while preserving `"/"`.
fn normalize_abs_dir(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let path = Path::new(trimmed);
    if trimmed.is_empty()
        || trimmed.contains('\0')
        || !path.is_absolute()
        || path.components().any(|c| matches!(c, Component::ParentDir))
    {
        return None;
    }
    let stripped = trimmed.trim_end_matches('/');
    Some(if stripped.is_empty() { "/".to_string() } else { stripped.to_string() })
}

/// Resolves an XDG base directory (`$XDG_STATE_HOME`, `$XDG_CONFIG_HOME`, etc.).
///
/// Per the XDG Base Directory specification, `env_val` is honored only when non-empty,
/// absolute, and free of `..` traversal components; otherwise falls back to
/// `<home>/<fallback_rel>` when `home` meets the same criteria, or `""` otherwise.
pub(crate) fn resolve_xdg_dir(env_val: Option<&str>, home: &str, fallback_rel: &str) -> String {
    if let Some(dir) = env_val.and_then(normalize_abs_dir) {
        return dir;
    }
    let Some(base) = normalize_abs_dir(home) else {
        return String::new();
    };
    let rel = fallback_rel.trim_matches('/');
    if rel.is_empty() {
        base
    } else if base == "/" {
        format!("/{rel}")
    } else {
        format!("{base}/{rel}")
    }
}

/// `$XDG_CONFIG_HOME/omastudio/ui-state.json`
fn ui_state_path_with(xdg_config_home: Option<&str>, home: &str) -> Option<PathBuf> {
    let config = resolve_xdg_dir(xdg_config_home, home, ".config");
    (!config.is_empty()).then(|| PathBuf::from(config).join("omastudio/ui-state.json"))
}

fn ui_state_path() -> Option<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_default();
    ui_state_path_with(std::env::var("XDG_CONFIG_HOME").ok().as_deref(), &home)
}

fn screenshot_allowed_roots_with(
    uid: libc::uid_t,
    xdg_runtime_dir: Option<&str>,
    xdg_cache_home: Option<&str>,
    xdg_pictures_dir: Option<&str>,
    home: &str,
) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let runtime = xdg_runtime_dir
        .and_then(normalize_abs_dir)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{uid}")));
    roots.push(runtime.join("omastudio"));

    let cache = resolve_xdg_dir(xdg_cache_home, home, ".cache");
    if !cache.is_empty() {
        roots.push(PathBuf::from(cache).join("omastudio"));
    }

    // MCP `window_screenshot` stages PNG captures in the engine's private /dev/shm dir.
    roots.push(PathBuf::from(format!("/dev/shm/omastudio-{uid}")));

    if let Some(pic) = xdg_pictures_dir.and_then(normalize_abs_dir) {
        roots.push(PathBuf::from(pic));
    }
    if let Some(home_dir) = normalize_abs_dir(home) {
        roots.push(PathBuf::from(home_dir).join("Pictures"));
    }
    roots
}

fn screenshot_allowed_roots() -> Vec<PathBuf> {
    // SAFETY: libc::getuid is thread-safe and infallible on Unix.
    let uid = unsafe { libc::getuid() };
    let home = std::env::var("HOME").unwrap_or_default();
    screenshot_allowed_roots_with(
        uid,
        std::env::var("XDG_RUNTIME_DIR").ok().as_deref(),
        std::env::var("XDG_CACHE_HOME").ok().as_deref(),
        std::env::var("XDG_PICTURES_DIR").ok().as_deref(),
        &home,
    )
}

/// Validates that `raw` is an absolute `.png` path with no `..` traversal, no symlinked
/// target file, and a canonicalized parent directory inside one of `allowed_roots`.
fn validate_screenshot_path_with_roots(raw: &str, allowed_roots: &[PathBuf]) -> Option<PathBuf> {
    if raw.is_empty() || raw.contains('\0') {
        return None;
    }
    let path = Path::new(raw);
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return None;
    }
    let ext = path.extension().and_then(|e| e.to_str())?;
    if !ext.eq_ignore_ascii_case("png") {
        return None;
    }
    let file_name = path.file_name()?;
    let parent = path.parent()?;
    // Parent must already exist and canonicalize inside an existing allowlisted root.
    let canon_parent = std::fs::canonicalize(parent).ok()?;
    if !canon_parent.is_dir() {
        return None;
    }
    let allowed = allowed_roots.iter().any(|root| {
        std::fs::canonicalize(root)
            .ok()
            .is_some_and(|canon_root| canon_parent.starts_with(&canon_root))
    });
    if !allowed {
        return None;
    }
    let target = canon_parent.join(file_name);
    if let Ok(meta) = std::fs::symlink_metadata(&target)
        && (meta.file_type().is_symlink() || !meta.file_type().is_file())
    {
        return None;
    }
    Some(target)
}

/// Reads a private regular file without following symlinks (`O_NOFOLLOW`) or blocking on
/// FIFOs (`O_NONBLOCK`), verifies `S_IFREG` via `fstat`, and enforces a hard byte cap.
pub(crate) fn read_private_file_bounded(path: &Path, max_bytes: u64) -> io::Result<String> {
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "parent traversal not permitted"));
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.file_type().is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "target is not a regular file"));
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1)).read_to_end(&mut buf)?;
    if buf.len() as u64 > max_bytes {
        return Err(io::Error::new(io::ErrorKind::OutOfMemory, "file exceeded maximum size"));
    }
    String::from_utf8(buf).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "file is not valid UTF-8"))
}

/// Atomically writes a private config file (`0700` dir, unique `O_CREAT|O_EXCL|O_NOFOLLOW` `0600` temp file,
/// `sync_all()`, and `rename()`), refusing to write through symlinks.
pub(crate) fn write_private_file_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "parent traversal not permitted"));
    }
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "refusing to write through a symlink"));
    }
    let dir = path.parent().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing parent directory"))?;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    if std::fs::symlink_metadata(dir)?.file_type().is_symlink() {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "refusing to write inside a symlinked directory"));
    }
    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));

    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".tmp.{}.{seq}.omastudio", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&tmp)?;
    let write_res = file.write_all(data).and_then(|_| file.sync_all());
    drop(file);
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

fn is_directory_path(path: &str) -> bool {
    !path.is_empty() && Path::new(path).is_dir()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshot_path_validator_enforces_png_allowlist_and_no_symlinks() {
        let base = std::env::temp_dir().join(format!("omastudio-shot-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let allowed_dir = base.join("allowed");
        let outside_dir = base.join("outside");
        std::fs::create_dir_all(&allowed_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();
        let roots = vec![allowed_dir.clone()];

        let ok = allowed_dir.join("capture.png");
        assert!(validate_screenshot_path_with_roots(&ok.to_string_lossy(), &roots).is_some());

        let wrong_ext = allowed_dir.join("capture.jpg");
        assert!(validate_screenshot_path_with_roots(&wrong_ext.to_string_lossy(), &roots).is_none());

        let outside = outside_dir.join("capture.png");
        assert!(validate_screenshot_path_with_roots(&outside.to_string_lossy(), &roots).is_none());

        let traversal = format!("{}/../outside/capture.png", allowed_dir.display());
        assert!(validate_screenshot_path_with_roots(&traversal, &roots).is_none());

        let target = outside_dir.join("victim.png");
        std::fs::write(&target, b"victim").unwrap();
        let symlink_out = allowed_dir.join("link.png");
        std::os::unix::fs::symlink(&target, &symlink_out).unwrap();
        assert!(validate_screenshot_path_with_roots(&symlink_out.to_string_lossy(), &roots).is_none());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn private_file_write_is_mode_0600_and_rejects_symlinks() {
        let base = std::env::temp_dir().join(format!("omastudio-host-priv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let cfg_dir = base.join("omastudio");
        let file = cfg_dir.join("ui-state.json");

        write_private_file_atomic(&file, br#"{"pro":true}"#).unwrap();
        assert_eq!(std::fs::metadata(&cfg_dir).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(read_private_file_bounded(&file, UI_STATE_MAX).unwrap(), r#"{"pro":true}"#);

        let link = cfg_dir.join("link.json");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(write_private_file_atomic(&link, b"{}").is_err());
        assert!(read_private_file_bounded(&link, UI_STATE_MAX).is_err());

        let escape_write = write_private_file_atomic(&cfg_dir.join("../escape.json"), b"{}");
        assert_eq!(escape_write.unwrap_err().kind(), io::ErrorKind::InvalidInput);
        let escape_read = read_private_file_bounded(&cfg_dir.join("../omastudio/ui-state.json"), UI_STATE_MAX);
        assert_eq!(escape_read.unwrap_err().kind(), io::ErrorKind::InvalidInput);

        let dotted_cfg = base.join("foo..bar");
        let dotted_ui = ui_state_path_with(Some(&dotted_cfg.to_string_lossy()), "").unwrap();
        write_private_file_atomic(&dotted_ui, br#"{"ok":true}"#).unwrap();
        assert_eq!(read_private_file_bounded(&dotted_ui, UI_STATE_MAX).unwrap(), r#"{"ok":true}"#);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn apply_look_preset_replaces_previous_look_and_preserves_exposure_and_wb() {
        let base = r#"{"exposure":1.25,"wb_temperature":6200.0,"wb_tint":3.0,"contrast":40.0,"vignette":-30.0,"film_simulation":"fuji_provia"}"#;
        let out = apply_look_preset_json(base, "muted").expect("alias resolves to Fuji Classic Chrome");
        let val: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(val["preset_name"], "Fuji Classic Chrome");
        assert_eq!(val["exposure"], 1.25);
        assert_eq!(val["wb_temperature"], 6200.0);
        assert_eq!(val["film_simulation"], "fuji_provia");
        assert_eq!(val["contrast"], 15.0);
        assert_eq!(val["vignette"], -12.0);
        assert_eq!(val["hsl_hue"][5], -8.0);
        assert_eq!(val["hsl_sat"][1], 10.0);
        assert_eq!(val["hsl_sat"][5], -20.0);

        // Switching to Kodak Portra resets previous vignette and sets Portra's warm WB
        let portra = apply_look_preset_json(&out, "Kodak Portra 400").unwrap();
        let pval: serde_json::Value = serde_json::from_str(&portra).unwrap();
        assert_eq!(pval["vignette"], 0.0);
        assert_eq!(pval["wb_temperature"], 5700.0);
        assert_eq!(pval["wb_tint"], 4.0);
        assert_eq!(pval["hsl_lum"][1], 12.0);

        assert!(apply_look_preset_json(base, "No Such Preset").is_none());
    }

    #[test]
    fn is_directory_path_distinguishes_directories_from_regular_files() {
        let base = std::env::temp_dir().join(format!("omastudio-isdir-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let file = base.join("notes.txt");
        std::fs::write(&file, b"hello").unwrap();

        assert!(is_directory_path(&base.to_string_lossy()));
        assert!(!is_directory_path(&file.to_string_lossy()));
        assert!(!is_directory_path(""));
        assert!(!is_directory_path(&base.join("missing").to_string_lossy()));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_xdg_dir_handles_absolute_whitespace_trailing_slashes_and_root() {
        assert_eq!(resolve_xdg_dir(Some("/custom/state"), "/home/tester", ".local/state"), "/custom/state");
        assert_eq!(resolve_xdg_dir(Some("/custom/config"), "/home/tester", ".config"), "/custom/config");
        assert_eq!(resolve_xdg_dir(Some("  /custom/state/  "), "/home/tester", ".local/state"), "/custom/state");
        assert_eq!(resolve_xdg_dir(Some("/custom/state/"), "/home/tester", ".local/state"), "/custom/state");
        assert_eq!(resolve_xdg_dir(Some("/custom/state///"), "/home/tester", ".local/state"), "/custom/state");
        assert_eq!(resolve_xdg_dir(Some("/"), "/home/tester", ".local/state"), "/");
        assert_eq!(resolve_xdg_dir(Some("///"), "/home/tester", ".config"), "/");
        assert_eq!(resolve_xdg_dir(Some("/srv/state"), "", ".local/state"), "/srv/state");
    }

    #[test]
    fn resolve_xdg_dir_rejects_unset_empty_relative_tilde_and_nul_env_values() {
        for invalid in [
            None,
            Some(""),
            Some("   "),
            Some("relative/path"),
            Some("./state"),
            Some("../state"),
            Some("~/state"),
            Some("  ./relative  "),
            Some("/bad\0state"),
        ] {
            assert_eq!(
                resolve_xdg_dir(invalid, "/home/tester", ".local/state"),
                "/home/tester/.local/state",
                "unexpected fallback for {invalid:?}"
            );
            assert_eq!(
                resolve_xdg_dir(invalid, "/home/tester", ".config"),
                "/home/tester/.config",
                "unexpected fallback for {invalid:?}"
            );
        }
    }

    #[test]
    fn resolve_xdg_dir_handles_home_edge_cases() {
        assert_eq!(resolve_xdg_dir(None, "/home/tester", ".local/state"), "/home/tester/.local/state");
        assert_eq!(resolve_xdg_dir(None, "/home/tester/", ".local/state"), "/home/tester/.local/state");
        assert_eq!(resolve_xdg_dir(None, "/home/tester///", ".config"), "/home/tester/.config");
        assert_eq!(resolve_xdg_dir(None, "/", ".local/state"), "/.local/state");
        assert_eq!(resolve_xdg_dir(None, "/", ".config"), "/.config");
        assert_eq!(resolve_xdg_dir(None, "///", ".config"), "/.config");
        assert_eq!(resolve_xdg_dir(None, "", ".local/state"), "");
        assert_eq!(resolve_xdg_dir(None, "   ", ".config"), "");
        assert_eq!(resolve_xdg_dir(None, "relative/home", ".local/state"), "");
        assert_eq!(resolve_xdg_dir(Some("relative/env"), "relative/home", ".config"), "");
        assert_eq!(resolve_xdg_dir(Some("/bad\0env"), "", ".config"), "");
    }

    #[test]
    fn ui_state_path_and_screenshot_roots_reject_relative_env_vars() {
        assert_eq!(
            ui_state_path_with(Some("/srv/xdg/config/"), "/home/tester"),
            Some(PathBuf::from("/srv/xdg/config/omastudio/ui-state.json"))
        );
        assert_eq!(
            ui_state_path_with(Some("relative/config"), "/home/tester/"),
            Some(PathBuf::from("/home/tester/.config/omastudio/ui-state.json"))
        );
        assert_eq!(ui_state_path_with(None, ""), None);
        assert_eq!(ui_state_path_with(Some("./cfg"), "relative/home"), None);

        let roots = screenshot_allowed_roots_with(
            1000,
            Some("./runtime"),
            Some("relative/cache"),
            Some("../pics"),
            "/home/tester/",
        );
        assert!(roots.iter().all(|p| p.is_absolute()));
        assert_eq!(roots[0], PathBuf::from("/run/user/1000/omastudio"));
        assert_eq!(roots[1], PathBuf::from("/home/tester/.cache/omastudio"));
        assert_eq!(roots[2], PathBuf::from("/dev/shm/omastudio-1000"));
        assert_eq!(roots[3], PathBuf::from("/home/tester/Pictures"));
        assert_eq!(roots.len(), 4);

        let custom = screenshot_allowed_roots_with(
            1000,
            Some("/run/custom/"),
            Some(" /var/cache/user "),
            Some("/mnt/photos/"),
            "",
        );
        assert_eq!(
            custom,
            vec![
                PathBuf::from("/run/custom/omastudio"),
                PathBuf::from("/var/cache/user/omastudio"),
                PathBuf::from("/dev/shm/omastudio-1000"),
                PathBuf::from("/mnt/photos"),
            ]
        );
    }

    #[test]
    fn resolve_xdg_dir_rejects_parent_dir_traversal_and_preserves_dots_in_names() {
        for traversal in [
            Some("/a/../b"),
            Some("/.."),
            Some("/../"),
            Some("/..///"),
            Some("/foo/.."),
            Some("/foo/../"),
            Some("  /a/../b/  "),
            Some("/a/./../b"),
        ] {
            assert_eq!(
                resolve_xdg_dir(traversal, "/home/tester", ".local/state"),
                "/home/tester/.local/state",
                "XDG_STATE_HOME traversal should fall back for {traversal:?}"
            );
            assert_eq!(
                resolve_xdg_dir(traversal, "/home/tester", ".config"),
                "/home/tester/.config",
                "XDG_CONFIG_HOME traversal should fall back for {traversal:?}"
            );
        }

        // Traversal in HOME yields "" when no valid XDG override is provided.
        assert_eq!(resolve_xdg_dir(None, "/home/u/../v", ".config"), "");
        assert_eq!(resolve_xdg_dir(None, "/home/u/../v", ".local/state"), "");
        assert_eq!(resolve_xdg_dir(None, "/..", ".config"), "");
        assert_eq!(resolve_xdg_dir(None, "/home/u/..", ".local/state"), "");
        assert_eq!(resolve_xdg_dir(Some("/a/../b"), "/home/u/../v", ".config"), "");

        // A valid XDG override still wins when HOME contains traversal.
        assert_eq!(resolve_xdg_dir(Some("/srv/xdg/config"), "/home/u/../v", ".config"), "/srv/xdg/config");
        assert_eq!(resolve_xdg_dir(Some("/srv/xdg/state"), "/home/u/../v", ".local/state"), "/srv/xdg/state");

        // Legitimate directory names containing ".." inside a component are NOT Component::ParentDir.
        assert_eq!(resolve_xdg_dir(Some("/home/u/..hidden"), "/home/tester", ".config"), "/home/u/..hidden");
        assert_eq!(resolve_xdg_dir(Some("/home/u/my..state/"), "/home/tester", ".local/state"), "/home/u/my..state");
        assert_eq!(resolve_xdg_dir(Some("/home/u/foo..bar"), "/home/tester", ".config"), "/home/u/foo..bar");
        assert_eq!(resolve_xdg_dir(Some("/home/u/dir.."), "/home/tester", ".local/state"), "/home/u/dir..");
        assert_eq!(resolve_xdg_dir(Some("/home/u/..."), "/home/tester", ".config"), "/home/u/...");
        assert_eq!(resolve_xdg_dir(None, "/home/u..1", ".config"), "/home/u..1/.config");
        assert_eq!(resolve_xdg_dir(None, "/home/..hidden", ".local/state"), "/home/..hidden/.local/state");
    }

    #[test]
    fn ui_state_path_and_screenshot_roots_reject_parent_dir_traversal() {
        // XDG_CONFIG_HOME traversal falls back to valid HOME.
        assert_eq!(
            ui_state_path_with(Some("/a/../b"), "/home/tester"),
            Some(PathBuf::from("/home/tester/.config/omastudio/ui-state.json"))
        );
        assert_eq!(
            ui_state_path_with(Some("/.."), "/home/tester"),
            Some(PathBuf::from("/home/tester/.config/omastudio/ui-state.json"))
        );
        assert_eq!(
            ui_state_path_with(Some("/foo/.."), "/home/tester"),
            Some(PathBuf::from("/home/tester/.config/omastudio/ui-state.json"))
        );

        // HOME traversal (with unset or traversing XDG_CONFIG_HOME) returns None so
        // ui_state() and save_ui_state() agree instead of failing inside write_private_file_atomic().
        assert_eq!(ui_state_path_with(None, "/home/u/../v"), None);
        assert_eq!(ui_state_path_with(Some("/a/../b"), "/home/u/../v"), None);
        assert_eq!(
            ui_state_path_with(Some("/srv/xdg/config"), "/home/u/../v"),
            Some(PathBuf::from("/srv/xdg/config/omastudio/ui-state.json"))
        );

        // Legitimate component containing ".." is accepted and satisfies write_private_file_atomic().
        let dotted = ui_state_path_with(Some("/home/u/foo..bar"), "/home/tester")
            .expect("component containing '..' inside name is valid");
        assert_eq!(dotted, PathBuf::from("/home/u/foo..bar/omastudio/ui-state.json"));
        assert!(!dotted.components().any(|c| matches!(c, Component::ParentDir)));

        // screenshot_allowed_roots_with rejects traversal in every XDG var and HOME.
        let fallback_roots = screenshot_allowed_roots_with(
            1000,
            Some("/run/user/1000/../0"),
            Some("/tmp/cache/../escape"),
            Some("/home/tester/Pictures/../etc"),
            "/home/tester",
        );
        assert_eq!(
            fallback_roots,
            vec![
                PathBuf::from("/run/user/1000/omastudio"),
                PathBuf::from("/home/tester/.cache/omastudio"),
                PathBuf::from("/dev/shm/omastudio-1000"),
                PathBuf::from("/home/tester/Pictures"),
            ]
        );
        assert!(fallback_roots.iter().all(|p| !p.components().any(|c| matches!(c, Component::ParentDir))));

        let bad_home_roots = screenshot_allowed_roots_with(
            1000,
            Some("/run/user/.."),
            None,
            Some("/.."),
            "/home/u/../v",
        );
        assert_eq!(
            bad_home_roots,
            vec![
                PathBuf::from("/run/user/1000/omastudio"),
                PathBuf::from("/dev/shm/omastudio-1000"),
            ]
        );

        // Legitimate names with ".." inside a component remain accepted as screenshot roots.
        let dotted_roots = screenshot_allowed_roots_with(
            1000,
            Some("/run/user/..1000"),
            Some("/var/cache/my..cache"),
            Some("/mnt/foo..bar/"),
            "/home/u..1",
        );
        assert_eq!(
            dotted_roots,
            vec![
                PathBuf::from("/run/user/..1000/omastudio"),
                PathBuf::from("/var/cache/my..cache/omastudio"),
                PathBuf::from("/dev/shm/omastudio-1000"),
                PathBuf::from("/mnt/foo..bar"),
                PathBuf::from("/home/u..1/Pictures"),
            ]
        );
    }

    #[test]
    fn read_private_file_bounded_rejects_fifo_dir_oversized_and_invalid_utf8() {
        let base = std::env::temp_dir().join(format!("omastudio-host-bounded-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        // Named pipe (FIFO) must fail immediately via O_NONBLOCK + S_IFREG check without hanging.
        let fifo = base.join("pipe");
        let c_fifo = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: `c_fifo` is a valid NUL-terminated C string path inside our private test dir.
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert_eq!(read_private_file_bounded(&fifo, 64).unwrap_err().kind(), io::ErrorKind::InvalidInput);

        // Directory is rejected as non-regular file.
        assert_eq!(read_private_file_bounded(&base, 64).unwrap_err().kind(), io::ErrorKind::InvalidInput);

        // Exact cap succeeds; 1 byte over returns OutOfMemory.
        let exact = base.join("exact.txt");
        std::fs::write(&exact, b"0123456789abcdef").unwrap();
        assert_eq!(read_private_file_bounded(&exact, 16).unwrap(), "0123456789abcdef");

        let over_ascii = base.join("over_ascii.txt");
        std::fs::write(&over_ascii, b"0123456789abcdefX").unwrap();
        assert_eq!(read_private_file_bounded(&over_ascii, 16).unwrap_err().kind(), io::ErrorKind::OutOfMemory);

        // Multi-byte UTF-8 sequence straddling max_bytes must return OutOfMemory (not InvalidData).
        let over_utf8 = base.join("over_utf8.txt");
        let mut split_bytes = vec![b'a'; 15];
        split_bytes.extend_from_slice("é".as_bytes()); // 15 + 2 = 17 bytes
        std::fs::write(&over_utf8, &split_bytes).unwrap();
        assert_eq!(read_private_file_bounded(&over_utf8, 16).unwrap_err().kind(), io::ErrorKind::OutOfMemory);

        // Bounded invalid UTF-8 returns InvalidData.
        let bad_utf8 = base.join("bad_utf8.bin");
        std::fs::write(&bad_utf8, [0xffu8, 0xfe, 0xfd]).unwrap();
        assert_eq!(read_private_file_bounded(&bad_utf8, 16).unwrap_err().kind(), io::ErrorKind::InvalidData);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn apply_format_locale_change_emits_only_on_change() {
        let mut current = QString::default();
        assert!(!apply_format_locale_change(&mut current, ""));
        assert_eq!(String::from(&current), "");

        assert!(apply_format_locale_change(&mut current, "en_GB"));
        assert_eq!(String::from(&current), "en_GB");

        assert!(!apply_format_locale_change(&mut current, "en_GB"));
        assert_eq!(String::from(&current), "en_GB");

        assert!(apply_format_locale_change(&mut current, "en_DK"));
        assert_eq!(String::from(&current), "en_DK");

        assert!(apply_format_locale_change(&mut current, ""));
        assert_eq!(String::from(&current), "");
    }

    #[test]
    fn apply_format_locale_refresh_reverts_to_empty_on_live_region_file_delete() {
        let base = std::env::temp_dir().join(format!("omastudio-host-region-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let region = base.join("51-omarchy-region");
        let launch_env = Some("en_GB.UTF-8");

        // Startup with 51-omarchy-region present.
        std::fs::write(&region, "export LC_TIME=en_GB.UTF-8\n").unwrap();
        let (init_loc, mut saw) = language::format_locale_for_refresh(Some(&region), false, launch_env, launch_env, None);
        let mut current = QString::from(init_loc.as_str());
        assert_eq!(String::from(&current), "en_GB");
        assert!(saw);

        // Initial WatchedFile onLoaded tick with unchanged content emits no spurious signal.
        let (next, next_saw) = language::format_locale_for_refresh(Some(&region), saw, launch_env, launch_env, None);
        assert!(!apply_format_locale_refresh(&mut current, &mut saw, &next, next_saw));
        assert_eq!(String::from(&current), "en_GB");
        assert!(saw);

        // Live edit to en_DK emits change.
        std::fs::write(&region, "export LC_TIME=en_DK.UTF-8\n").unwrap();
        let (next, next_saw) = language::format_locale_for_refresh(Some(&region), saw, launch_env, launch_env, None);
        assert!(apply_format_locale_refresh(&mut current, &mut saw, &next, next_saw));
        assert_eq!(String::from(&current), "en_DK");
        assert!(saw);

        // Live `omarchy region formats default` deletes the file -> reverts to "" and emits change.
        std::fs::remove_file(&region).unwrap();
        let (next, next_saw) = language::format_locale_for_refresh(Some(&region), saw, launch_env, launch_env, None);
        assert!(apply_format_locale_refresh(&mut current, &mut saw, &next, next_saw));
        assert_eq!(String::from(&current), "");
        assert!(saw);

        // Repeated missing-file refresh does not re-emit or resurrect stale env.
        let (next, next_saw) = language::format_locale_for_refresh(Some(&region), saw, launch_env, launch_env, None);
        assert!(!apply_format_locale_refresh(&mut current, &mut saw, &next, next_saw));
        assert_eq!(String::from(&current), "");
        assert!(saw);

        // Recreating 51-omarchy-region emits the new locale.
        std::fs::write(&region, "export LC_TIME=de_DE.UTF-8\n").unwrap();
        let (next, next_saw) = language::format_locale_for_refresh(Some(&region), saw, launch_env, launch_env, None);
        assert!(apply_format_locale_refresh(&mut current, &mut saw, &next, next_saw));
        assert_eq!(String::from(&current), "de_DE");
        assert!(saw);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn omarchy_region_file_matches_xdg_config_dir() {
        for (xdg, home, expected) in [
            (Some("/custom/cfg"), "/home/tester", Some("/custom/cfg/uwsm/env.d/51-omarchy-region")),
            (Some("  /custom/cfg///  "), "/home/tester", Some("/custom/cfg/uwsm/env.d/51-omarchy-region")),
            (None, "/home/tester", Some("/home/tester/.config/uwsm/env.d/51-omarchy-region")),
            (Some("relative/cfg"), "/home/tester/", Some("/home/tester/.config/uwsm/env.d/51-omarchy-region")),
            (Some("/a/../b"), "/home/tester", Some("/home/tester/.config/uwsm/env.d/51-omarchy-region")),
            (Some("/"), "/home/tester", Some("/uwsm/env.d/51-omarchy-region")),
            (None, "", None),
            (Some("/a/../b"), "/home/u/../v", None),
            (None, "relative/home", None),
        ] {
            let got = language::omarchy_region_file_with(xdg, home);
            assert_eq!(got, expected.map(PathBuf::from), "mismatch for xdg={xdg:?}, home={home:?}");
            let resolved_cfg = resolve_xdg_dir(xdg, home, ".config");
            let from_cfg = (!resolved_cfg.is_empty())
                .then(|| PathBuf::from(&resolved_cfg).join("uwsm/env.d/51-omarchy-region"));
            assert_eq!(got, from_cfg);
        }
    }
}
