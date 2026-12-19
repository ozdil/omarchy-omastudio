//! `Host` singleton for QML: environment, the engine binary, the photo to open at
//! start and calls arriving on the control socket.

use std::ffi::{CString, OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QVariant};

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
        include!("cxx-qt-lib/qbytearray.h");
        type QByteArray = cxx_qt_lib::QByteArray;
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qurl.h");
        type QUrl = cxx_qt_lib::QUrl;
        include!("cxx-qt-lib/qvariant.h");
        type QVariant = cxx_qt_lib::QVariant;
        include!("viewport_rhi_bridge.h");
        fn clipboard_text_bounded(max_bytes: i32, exceeded: &mut bool) -> QString;
        fn encode_grab_result_png(grab_or_image: &QVariant) -> QByteArray;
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

        /// Encodes a `QQuickItemGrabResult` (or `QImage`) `QVariant` to PNG in memory and writes it
        /// atomically (`0600`, `openat`/`fstatat`/`renameat`, zero TOCTOU) after re-validating
        /// `path` against the allowlisted screenshot roots. Returns `true` on success.
        #[qinvokable]
        fn save_screenshot(self: &Host, path: &QString, grab_result: &QVariant) -> bool;

        /// The local path of a `file://` URL from a file dialog or drop, "" for anything else.
        #[qinvokable]
        fn local_path(self: &Host, url: &QUrl) -> QString;

        /// Returns a percent-encoded `file://` URL string (`QUrl::fromLocalFile().toEncoded()`)
        /// for an existing local regular file (`~/` expands via validated `homeDir`), or `""` for
        /// non-regular, missing, relative, or invalid paths.
        #[qinvokable]
        fn local_file_url(self: &Host, path: &QString) -> QString;

        /// True when `path` refers to a regular non-symlink file starting with the PNG signature.
        #[qinvokable]
        fn is_png_file(self: &Host, path: &QString) -> bool;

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
        let home = std::env::var("HOME")
            .ok()
            .and_then(|s| normalize_abs_dir(&s))
            .or_else(passwd_home_dir)
            .unwrap_or_else(|| "/nonexistent".to_string());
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

fn engine_path_with(
    env_override: Option<&OsStr>,
    sibling: Option<&Path>,
    home: &str,
) -> PathBuf {
    if let Some(p) = env_override.filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    if let Some(p) = sibling.filter(|p| p.is_file()) {
        return p.to_path_buf();
    }
    if let Some(home_dir) = normalize_abs_dir(home) {
        let local = Path::new(&home_dir).join(".local/bin/omastudio-engine");
        if local.is_file() {
            return local;
        }
    }
    PathBuf::from("/usr/bin/omastudio-engine")
}

/// `OMASTUDIO_ENGINE`, else the engine next to this binary, else ~/.local/bin.
fn engine_path(home: &str) -> PathBuf {
    let env_override = std::env::var_os("OMASTUDIO_ENGINE");
    let sibling = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join("omastudio-engine")));
    engine_path_with(env_override.as_deref(), sibling.as_deref(), home)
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
        match validate_screenshot_path_with_root_specs(&raw, &screenshot_allowed_root_specs(), current_uid()) {
            Some(safe) => QString::from(safe.to_string_lossy().as_ref()),
            None => QString::default(),
        }
    }

    pub fn save_screenshot(&self, path: &QString, grab_result: &QVariant) -> bool {
        let png = qobject::encode_grab_result_png(grab_result);
        if png.is_empty() {
            return false;
        }
        let raw = String::from(path);
        write_screenshot_atomic_with_root_specs(
            &raw,
            png.as_slice(),
            &screenshot_allowed_root_specs(),
            current_uid(),
        )
        .is_ok()
    }

    pub fn local_path(&self, url: &cxx_qt_lib::QUrl) -> QString {
        local_path_from_url(url)
    }

    pub fn local_file_url(&self, path: &QString) -> QString {
        let raw = String::from(path);
        let home = String::from(&self.home_dir);
        local_file_url_with_home(&raw, &home)
    }

    pub fn is_png_file(&self, path: &QString) -> bool {
        let raw = String::from(path);
        let home = String::from(&self.home_dir);
        is_png_file_with_home(&raw, &home)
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
pub(crate) fn normalize_abs_dir(raw: &str) -> Option<String> {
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

fn local_path_from_url(url: &cxx_qt_lib::QUrl) -> QString {
    if !url.is_valid() || !url.is_local_file() {
        return QString::default();
    }
    let host = String::from(&url.host_or_default());
    let path = if host.is_empty() {
        url.to_local_file().unwrap_or_default()
    } else if host.eq_ignore_ascii_case("localhost") {
        // RFC 8089 / XDG `text/uri-list`: `file://localhost/path` names `/path`,
        // whereas Qt 6 `QUrl::toLocalFile()` prepends `//localhost` (UNC form).
        let mut normalized = url.clone();
        normalized.set_host(&QString::default());
        normalized.to_local_file().unwrap_or_default()
    } else {
        return QString::default();
    };
    if String::from(&path).contains('\0') {
        return QString::default();
    }
    path
}

fn local_file_url_with_home(raw: &str, home_dir: &str) -> QString {
    if raw.is_empty() || raw.contains('\0') {
        return QString::default();
    }
    let expanded = if let Some(rest) = raw.strip_prefix("~/") {
        let Some(home) = normalize_abs_dir(home_dir) else {
            return QString::default();
        };
        PathBuf::from(home).join(rest)
    } else {
        PathBuf::from(raw)
    };
    if !expanded.is_absolute() {
        return QString::default();
    }
    if !std::fs::metadata(&expanded).is_ok_and(|m| m.file_type().is_file()) {
        return QString::default();
    }
    let path_str = expanded.to_string_lossy();
    let normalized = if path_str.starts_with("//") {
        format!("/{}", path_str.trim_start_matches('/'))
    } else {
        path_str.into_owned()
    };
    let url = cxx_qt_lib::QUrl::from_local_file(&QString::from(normalized.as_str()));
    let encoded = url.to_encoded();
    match std::str::from_utf8(encoded.as_slice()) {
        Ok(s) if !s.is_empty() => QString::from(s),
        _ => QString::default(),
    }
}

fn is_png_file_with_home(raw: &str, home_dir: &str) -> bool {
    const PNG_SIG: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
    if raw.is_empty() || raw.contains('\0') {
        return false;
    }
    let expanded = if let Some(rest) = raw.strip_prefix("~/") {
        let Some(home) = normalize_abs_dir(home_dir) else {
            return false;
        };
        PathBuf::from(home).join(rest)
    } else {
        PathBuf::from(raw)
    };
    if !expanded.is_absolute() {
        return false;
    }
    let Ok(mut file) = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(&expanded)
    else {
        return false;
    };
    if !file.metadata().is_ok_and(|m| m.file_type().is_file()) {
        return false;
    }
    let mut header = [0u8; 8];
    file.read_exact(&mut header).is_ok() && header == PNG_SIG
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

fn current_uid() -> libc::uid_t {
    // SAFETY: libc::getuid is thread-safe and infallible on Unix.
    unsafe { libc::getuid() }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ScreenshotRoot {
    path: PathBuf,
    /// True for private app directories (`$XDG_RUNTIME_DIR/omastudio`, `$XDG_CACHE_HOME/omastudio`,
    /// `/dev/shm/omastudio-{uid}`), which require `mode & 0o077 == 0` (`<= 0700`).
    /// False for user picture directories (`$XDG_PICTURES_DIR`, `~/Pictures`), which require
    /// `mode & 0o022 == 0` (`<= 0755`, never group/world-writable, preserving desktop `0755`).
    require_private: bool,
}

impl ScreenshotRoot {
    const fn mode_mask(&self) -> libc::mode_t {
        if self.require_private { 0o077 } else { 0o022 }
    }
}

fn screenshot_allowed_root_specs_with(
    uid: libc::uid_t,
    xdg_runtime_dir: Option<&str>,
    xdg_cache_home: Option<&str>,
    xdg_pictures_dir: Option<&str>,
    home: &str,
) -> Vec<ScreenshotRoot> {
    let mut roots = Vec::new();
    let runtime = xdg_runtime_dir
        .and_then(normalize_abs_dir)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{uid}")));
    roots.push(ScreenshotRoot { path: runtime.join("omastudio"), require_private: true });

    let cache = resolve_xdg_dir(xdg_cache_home, home, ".cache");
    if !cache.is_empty() {
        roots.push(ScreenshotRoot {
            path: PathBuf::from(cache).join("omastudio"),
            require_private: true,
        });
    }

    // MCP `window_screenshot` stages PNG captures in the engine's private /dev/shm dir.
    roots.push(ScreenshotRoot {
        path: PathBuf::from(format!("/dev/shm/omastudio-{uid}")),
        require_private: true,
    });

    if let Some(pic) = xdg_pictures_dir.and_then(normalize_abs_dir) {
        roots.push(ScreenshotRoot { path: PathBuf::from(pic), require_private: false });
    }
    if let Some(home_dir) = normalize_abs_dir(home) {
        roots.push(ScreenshotRoot {
            path: PathBuf::from(home_dir).join("Pictures"),
            require_private: false,
        });
    }
    roots
}

fn screenshot_allowed_root_specs() -> Vec<ScreenshotRoot> {
    let home = std::env::var("HOME").unwrap_or_default();
    screenshot_allowed_root_specs_with(
        current_uid(),
        std::env::var("XDG_RUNTIME_DIR").ok().as_deref(),
        std::env::var("XDG_CACHE_HOME").ok().as_deref(),
        std::env::var("XDG_PICTURES_DIR").ok().as_deref(),
        &home,
    )
}

#[cfg(test)]
fn is_private_screenshot_root(root: &Path) -> bool {
    if root.starts_with("/dev/shm") {
        return true;
    }
    root.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n == "omastudio" || n.starts_with("omastudio-"))
}

#[cfg(test)]
fn screenshot_allowed_roots_with(
    uid: libc::uid_t,
    xdg_runtime_dir: Option<&str>,
    xdg_cache_home: Option<&str>,
    xdg_pictures_dir: Option<&str>,
    home: &str,
) -> Vec<PathBuf> {
    screenshot_allowed_root_specs_with(uid, xdg_runtime_dir, xdg_cache_home, xdg_pictures_dir, home)
        .into_iter()
        .map(|r| r.path)
        .collect()
}

#[cfg(test)]
fn validate_screenshot_path_with_roots(raw: &str, allowed_roots: &[PathBuf]) -> Option<PathBuf> {
    let specs: Vec<ScreenshotRoot> = allowed_roots
        .iter()
        .map(|p| ScreenshotRoot {
            path: p.clone(),
            require_private: is_private_screenshot_root(p),
        })
        .collect();
    validate_screenshot_path_with_root_specs(raw, &specs, current_uid())
}

fn check_dir_fd(fd: libc::c_int, expected_uid: libc::uid_t, mode_mask: libc::mode_t) -> bool {
    // SAFETY: `libc::stat` is plain old data initialized by `fstat`.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: `fd` is a valid open file descriptor.
    if unsafe { libc::fstat(fd, &mut st) } != 0 {
        return false;
    }
    (st.st_mode & libc::S_IFMT) == libc::S_IFDIR
        && st.st_uid == expected_uid
        && (st.st_mode & mode_mask) == 0
}

fn open_dir_nofollow(path: &Path) -> Option<OwnedFd> {
    let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: `c_path` is a valid NUL-terminated path; `O_NOFOLLOW | O_DIRECTORY` refuses symlinks.
    let fd = unsafe {
        libc::open(
            c_path.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return None;
    }
    // SAFETY: `fd` is a newly opened descriptor owned exclusively by the returned `OwnedFd`.
    Some(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn openat_dir_nofollow(dirfd: libc::c_int, seg: &OsStr) -> Option<OwnedFd> {
    let c_seg = CString::new(seg.as_bytes()).ok()?;
    // SAFETY: `dirfd` is an open directory fd and `c_seg` is a NUL-terminated path component.
    let fd = unsafe {
        libc::openat(
            dirfd,
            c_seg.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return None;
    }
    // SAFETY: `fd` is a newly opened descriptor owned exclusively by the returned `OwnedFd`.
    Some(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// Validates `raw` against `allowed_roots` and opens the final parent directory via `O_NOFOLLOW`
/// component-by-component from the matching validated root. Verifies every directory along the
/// chain (root through parent inclusive) is a real directory owned by `expected_uid` matching the
/// root's permission mask (`0o077` for private roots, `0o022` for picture roots), and verifies via
/// `fstatat(..., AT_SYMLINK_NOFOLLOW)` that any existing target is a regular file owned by
/// `expected_uid`.
fn open_validated_screenshot_dir(
    raw: &str,
    allowed_roots: &[ScreenshotRoot],
    expected_uid: libc::uid_t,
) -> Option<(OwnedFd, PathBuf, OsString)> {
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
    let c_file_name = CString::new(file_name.as_bytes()).ok()?;
    let parent = path.parent()?;

    for root in allowed_roots {
        let mode_mask = root.mode_mask();
        let Ok(root_meta) = std::fs::symlink_metadata(&root.path) else {
            continue;
        };
        if root_meta.file_type().is_symlink()
            || !root_meta.file_type().is_dir()
            || root_meta.uid() != expected_uid
            || (root_meta.mode() & mode_mask) != 0
        {
            continue;
        }
        let Ok(canon_root) = std::fs::canonicalize(&root.path) else {
            continue;
        };
        let Ok(rel) = parent
            .strip_prefix(&root.path)
            .or_else(|_| parent.strip_prefix(&canon_root))
        else {
            continue;
        };

        let Some(mut cur_fd) = open_dir_nofollow(&canon_root) else {
            continue;
        };
        if !check_dir_fd(cur_fd.as_raw_fd(), expected_uid, mode_mask) {
            continue;
        }

        let mut resolved_parent = canon_root;
        let mut walk_ok = true;
        for comp in rel.components() {
            match comp {
                Component::CurDir => {}
                Component::Normal(seg) => {
                    let Some(next_fd) = openat_dir_nofollow(cur_fd.as_raw_fd(), seg) else {
                        walk_ok = false;
                        break;
                    };
                    if !check_dir_fd(next_fd.as_raw_fd(), expected_uid, mode_mask) {
                        walk_ok = false;
                        break;
                    }
                    resolved_parent.push(seg);
                    cur_fd = next_fd;
                }
                _ => {
                    walk_ok = false;
                    break;
                }
            }
        }
        if !walk_ok {
            continue;
        }

        // Verify any pre-existing destination entry without following symlinks.
        // SAFETY: `libc::stat` is POD initialized by `fstatat`.
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        // SAFETY: `cur_fd` is a valid directory fd and `c_file_name` is NUL-terminated.
        let rc = unsafe {
            libc::fstatat(
                cur_fd.as_raw_fd(),
                c_file_name.as_ptr(),
                &mut st,
                libc::AT_SYMLINK_NOFOLLOW,
            )
        };
        if rc == 0 {
            if (st.st_mode & libc::S_IFMT) != libc::S_IFREG || st.st_uid != expected_uid {
                return None;
            }
        } else if io::Error::last_os_error().raw_os_error() != Some(libc::ENOENT) {
            return None;
        }

        return Some((cur_fd, resolved_parent.join(file_name), file_name.to_os_string()));
    }
    None
}

fn validate_screenshot_path_with_root_specs(
    raw: &str,
    allowed_roots: &[ScreenshotRoot],
    expected_uid: libc::uid_t,
) -> Option<PathBuf> {
    open_validated_screenshot_dir(raw, allowed_roots, expected_uid).map(|(_, target, _)| target)
}

fn write_screenshot_atomic_with_root_specs(
    raw: &str,
    png_bytes: &[u8],
    allowed_roots: &[ScreenshotRoot],
    expected_uid: libc::uid_t,
) -> io::Result<()> {
    if png_bytes.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty screenshot payload"));
    }
    let (parent_fd, _target, file_name) =
        open_validated_screenshot_dir(raw, allowed_roots, expected_uid).ok_or_else(|| {
            io::Error::new(io::ErrorKind::PermissionDenied, "invalid or unsafe screenshot path")
        })?;
    let c_file_name = CString::new(file_name.as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid file name"))?;

    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(".tmp.shot.{}.{seq}.omastudio", std::process::id());
    let c_tmp_name = CString::new(tmp_name.as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid temp name"))?;

    // SAFETY: `parent_fd` is a validated open directory fd and `c_tmp_name` is NUL-terminated.
    let raw_fd = unsafe {
        libc::openat(
            parent_fd.as_raw_fd(),
            c_tmp_name.as_ptr(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            0o600 as libc::mode_t,
        )
    };
    if raw_fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw_fd` was just exclusively created and is owned solely by `tmp_file`.
    let mut tmp_file = unsafe { File::from_raw_fd(raw_fd) };
    let write_res = tmp_file.write_all(png_bytes).and_then(|_| tmp_file.sync_all());
    drop(tmp_file);
    if let Err(e) = write_res {
        // SAFETY: `parent_fd` is valid and `c_tmp_name` is NUL-terminated.
        unsafe { libc::unlinkat(parent_fd.as_raw_fd(), c_tmp_name.as_ptr(), 0) };
        return Err(e);
    }

    // POSIX `renameat` atomically replaces the directory entry without following any destination
    // symlink, closing any TOCTOU window completely while never mutating `parent_fd` permissions.
    // SAFETY: `parent_fd` is valid and both C strings are single path components.
    let rc = unsafe {
        libc::renameat(
            parent_fd.as_raw_fd(),
            c_tmp_name.as_ptr(),
            parent_fd.as_raw_fd(),
            c_file_name.as_ptr(),
        )
    };
    if rc != 0 {
        let err = io::Error::last_os_error();
        // SAFETY: `parent_fd` is valid and `c_tmp_name` is NUL-terminated.
        unsafe { libc::unlinkat(parent_fd.as_raw_fd(), c_tmp_name.as_ptr(), 0) };
        return Err(err);
    }
    Ok(())
}

fn passwd_home_dir() -> Option<String> {
    use std::ffi::CStr;
    let uid = current_uid();
    let mut buf = vec![0u8; 4096];
    // SAFETY: passwd struct is plain old data initialized by getpwuid_r.
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    loop {
        // SAFETY: pwd, buf, and result are valid writable pointers for getpwuid_r.
        let rc = unsafe {
            libc::getpwuid_r(
                uid,
                &mut pwd,
                buf.as_mut_ptr().cast::<libc::c_char>(),
                buf.len(),
                &mut result,
            )
        };
        if rc == 0 {
            if result.is_null() || pwd.pw_dir.is_null() {
                return None;
            }
            // SAFETY: getpwuid_r populated pw_dir as a NUL-terminated C string inside buf.
            let s = unsafe { CStr::from_ptr(pwd.pw_dir) }.to_str().ok()?;
            return normalize_abs_dir(s);
        }
        if rc == libc::ERANGE && buf.len() < 64 * 1024 {
            buf.resize(buf.len() * 2, 0);
            continue;
        }
        return None;
    }
}

/// Reads a private regular file without following symlinks (`O_NOFOLLOW`) or blocking on
/// FIFOs (`O_NONBLOCK`), verifies `S_IFREG`, UID ownership, non-group/world-writable mode
/// (`(mode & 0o022) == 0`), and byte cap.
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
    if meta.uid() != current_uid() {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "target is not owned by current user"));
    }
    if (meta.mode() & 0o022) != 0 {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "target must not be group/world-writable"));
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1)).read_to_end(&mut buf)?;
    if buf.len() as u64 > max_bytes {
        return Err(io::Error::new(io::ErrorKind::OutOfMemory, "file exceeded maximum size"));
    }
    String::from_utf8(buf).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "file is not valid UTF-8"))
}

/// Atomically writes a private config file (`0700` dir, unique `O_CREAT|O_EXCL|O_NOFOLLOW` `0600` temp file,
/// `sync_all()`, and `rename()`), refusing to write through symlinks or foreign-owned directories.
pub(crate) fn write_private_file_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "parent traversal not permitted"));
    }
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "refusing to write through a symlink"));
    }
    let dir = path.parent().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing parent directory"))?;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let dir_meta = std::fs::symlink_metadata(dir)?;
    if dir_meta.file_type().is_symlink() || !dir_meta.file_type().is_dir() {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "refusing to write inside a symlinked directory"));
    }
    if dir_meta.uid() != current_uid() {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "refusing to write inside a foreign-owned directory"));
    }
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;

    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".tmp.{}.{seq}.omastudio", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&tmp)?;
    let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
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
        std::fs::set_permissions(&allowed_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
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

    #[test]
    fn screenshot_root_validation_enforces_symlink_uid_and_mode_rules() {
        let base = std::env::temp_dir().join(format!("omastudio-shot-root-sec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let priv_root = base.join("omastudio-1000");
        let pic_root = base.join("Pictures");
        let real_target = base.join("real_target");
        let sym_root = base.join("sym_root");
        std::fs::create_dir_all(&priv_root).unwrap();
        std::fs::create_dir_all(&pic_root).unwrap();
        std::fs::create_dir_all(&real_target).unwrap();
        std::os::unix::fs::symlink(&real_target, &sym_root).unwrap();

        let uid = current_uid();
        let foreign_uid = uid.wrapping_add(1);

        // Private root: 0700 accepted; 0755, 0777, symlink, foreign UID all rejected.
        std::fs::set_permissions(&priv_root, std::fs::Permissions::from_mode(0o700)).unwrap();
        let priv_specs = vec![ScreenshotRoot { path: priv_root.clone(), require_private: true }];
        let priv_shot = priv_root.join("ok.png");
        assert!(validate_screenshot_path_with_root_specs(&priv_shot.to_string_lossy(), &priv_specs, uid).is_some());
        assert!(validate_screenshot_path_with_root_specs(&priv_shot.to_string_lossy(), &priv_specs, foreign_uid).is_none());

        std::fs::set_permissions(&priv_root, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(validate_screenshot_path_with_root_specs(&priv_shot.to_string_lossy(), &priv_specs, uid).is_none());
        std::fs::set_permissions(&priv_root, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(validate_screenshot_path_with_root_specs(&priv_shot.to_string_lossy(), &priv_specs, uid).is_none());

        std::fs::set_permissions(&real_target, std::fs::Permissions::from_mode(0o700)).unwrap();
        let sym_specs = vec![ScreenshotRoot { path: sym_root.clone(), require_private: true }];
        assert!(validate_screenshot_path_with_root_specs(&sym_root.join("ok.png").to_string_lossy(), &sym_specs, uid).is_none());

        // Picture root: 0755 and 0700 accepted; 0775, 0777, symlinked subdir, 0777 subdir, foreign UID rejected.
        let pic_specs = vec![ScreenshotRoot { path: pic_root.clone(), require_private: false }];
        let pic_shot = pic_root.join("shot.png");
        std::fs::set_permissions(&pic_root, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(validate_screenshot_path_with_root_specs(&pic_shot.to_string_lossy(), &pic_specs, uid).is_some());
        assert!(validate_screenshot_path_with_root_specs(&pic_shot.to_string_lossy(), &pic_specs, foreign_uid).is_none());

        std::fs::set_permissions(&pic_root, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(validate_screenshot_path_with_root_specs(&pic_shot.to_string_lossy(), &pic_specs, uid).is_some());

        std::fs::set_permissions(&pic_root, std::fs::Permissions::from_mode(0o775)).unwrap();
        assert!(validate_screenshot_path_with_root_specs(&pic_shot.to_string_lossy(), &pic_specs, uid).is_none());
        std::fs::set_permissions(&pic_root, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(validate_screenshot_path_with_root_specs(&pic_shot.to_string_lossy(), &pic_specs, uid).is_none());

        // Restore 0755 on pic_root, test symlinked & world-writable subdirs inside pic_root.
        std::fs::set_permissions(&pic_root, std::fs::Permissions::from_mode(0o755)).unwrap();
        let sub_sym = pic_root.join("sub_sym");
        std::os::unix::fs::symlink(&real_target, &sub_sym).unwrap();
        assert!(validate_screenshot_path_with_root_specs(&sub_sym.join("shot.png").to_string_lossy(), &pic_specs, uid).is_none());

        let sub_bad = pic_root.join("sub_bad");
        std::fs::create_dir_all(&sub_bad).unwrap();
        std::fs::set_permissions(&sub_bad, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(validate_screenshot_path_with_root_specs(&sub_bad.join("shot.png").to_string_lossy(), &pic_specs, uid).is_none());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn write_screenshot_atomic_writes_0600_preserves_pictures_mode_and_blocks_symlinks() {
        let base = std::env::temp_dir().join(format!("omastudio-shot-write-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let pic_root = base.join("Pictures");
        let outside = base.join("outside");
        std::fs::create_dir_all(&pic_root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::set_permissions(&pic_root, std::fs::Permissions::from_mode(0o755)).unwrap();

        let uid = current_uid();
        let specs = vec![ScreenshotRoot { path: pic_root.clone(), require_private: false }];

        // Negative FFI guards for encode_grab_result_png (all return early before QImage::save("PNG")
        // so they never load Qt 6 QFactoryLoader image-format plugins on a multi-threaded libtest
        // worker without QCoreApplication; live QImage PNG encode/decode is verified on the main
        // thread under ASan+UBSan in tests/cpp/viewport_rhi_logic_test.cpp::test_encode_grab_result_png).
        assert!(qobject::encode_grab_result_png(&QVariant::default()).is_empty());
        assert!(qobject::encode_grab_result_png(&QVariant::from(&cxx_qt_lib::QImage::default())).is_empty());
        assert!(qobject::encode_grab_result_png(&QVariant::from(&QString::from("bad"))).is_empty());

        // Complete valid 1x1 RGBA (12, 34, 56, 255) PNG payload (signature + IHDR + IDAT + IEND).
        const SAMPLE_PNG: &[u8] = &[
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a,
            0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
            0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
            0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89,
            0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54,
            0x78, 0x9c, 0x63, 0xe0, 0x51, 0xb2, 0xf8, 0x0f,
            0x00, 0x02, 0x0a, 0x01, 0x66, 0x78, 0x68, 0x29, 0x33,
            0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44,
            0xae, 0x42, 0x60, 0x82,
        ];
        assert!(SAMPLE_PNG.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(SAMPLE_PNG.ends_with(b"IEND\xaeB`\x82"));

        // Atomic write creates 0600 file and preserves 0755 on Pictures root.
        let target = pic_root.join("capture.png");
        write_screenshot_atomic_with_root_specs(&target.to_string_lossy(), SAMPLE_PNG, &specs, uid).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), SAMPLE_PNG);
        assert_eq!(std::fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(&pic_root).unwrap().permissions().mode() & 0o777, 0o755);

        // Overwrite existing regular PNG atomically without leaving temp files behind.
        write_screenshot_atomic_with_root_specs(&target.to_string_lossy(), SAMPLE_PNG, &specs, uid).unwrap();
        assert_eq!(std::fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o600);
        let leftovers: Vec<_> = std::fs::read_dir(&pic_root)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(".tmp.shot."))
            .collect();
        assert!(leftovers.is_empty(), "leftover temp files: {leftovers:?}");

        // Symlink target is rejected and victim remains untouched.
        let victim = outside.join("victim.png");
        std::fs::write(&victim, b"do_not_overwrite").unwrap();
        let sym_target = pic_root.join("link.png");
        std::os::unix::fs::symlink(&victim, &sym_target).unwrap();
        let err = write_screenshot_atomic_with_root_specs(&sym_target.to_string_lossy(), SAMPLE_PNG, &specs, uid)
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(std::fs::read(&victim).unwrap(), b"do_not_overwrite");

        // Pre-existing FIFO and directory named *.png are rejected.
        let fifo = pic_root.join("pipe.png");
        let c_fifo = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // SAFETY: valid NUL-terminated path in private test dir.
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert_eq!(
            write_screenshot_atomic_with_root_specs(&fifo.to_string_lossy(), SAMPLE_PNG, &specs, uid)
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied
        );
        let dir_png = pic_root.join("dir.png");
        std::fs::create_dir_all(&dir_png).unwrap();
        assert_eq!(
            write_screenshot_atomic_with_root_specs(&dir_png.to_string_lossy(), SAMPLE_PNG, &specs, uid)
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied
        );

        // Empty payload is rejected.
        assert_eq!(
            write_screenshot_atomic_with_root_specs(&target.to_string_lossy(), b"", &specs, uid)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn local_path_from_url_handles_schemes_localhost_and_percent_escapes() {
        assert_eq!(String::from(&local_path_from_url(&cxx_qt_lib::QUrl::from("https://example.com/photo.jpg"))), "");
        assert_eq!(String::from(&local_path_from_url(&cxx_qt_lib::QUrl::from("http://127.0.0.1/photo.jpg"))), "");
        assert_eq!(String::from(&local_path_from_url(&cxx_qt_lib::QUrl::from("file:///tmp/photo.jpg"))), "/tmp/photo.jpg");
        assert_eq!(
            String::from(&local_path_from_url(&cxx_qt_lib::QUrl::from("file:///tmp/my%20photo%20%231%3Fv%3D2.raf"))),
            "/tmp/my photo #1?v=2.raf"
        );
        assert_eq!(
            String::from(&local_path_from_url(&cxx_qt_lib::QUrl::from("file://localhost/tmp/a.jpg"))),
            "/tmp/a.jpg"
        );
        assert_eq!(
            String::from(&local_path_from_url(&cxx_qt_lib::QUrl::from("file://LOCALHOST/tmp/a%20b.jpg"))),
            "/tmp/a b.jpg"
        );
        assert_eq!(
            String::from(&local_path_from_url(&cxx_qt_lib::QUrl::from("file://remote.example/tmp/a.jpg"))),
            ""
        );
        assert_eq!(
            String::from(&local_path_from_url(&cxx_qt_lib::QUrl::from("file:///tmp/%ZZ"))),
            "/tmp/%ZZ"
        );
        assert_eq!(
            String::from(&local_path_from_url(&cxx_qt_lib::QUrl::from("file:///tmp/bad%00name.jpg"))),
            ""
        );
    }

    #[test]
    fn local_file_url_encodes_special_chars_expands_tilde_and_rejects_non_regular() {
        let base = std::env::temp_dir().join(format!("omastudio-fileurl-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let special = base.join("shot #1?v=2%20test.png");
        std::fs::write(&special, b"png").unwrap();
        let encoded = String::from(&local_file_url_with_home(&special.to_string_lossy(), ""));
        assert!(encoded.starts_with("file:///"), "expected file:/// URL, got {encoded}");
        assert!(encoded.ends_with("shot%20%231%3Fv=2%2520test.png"), "unexpected encoding: {encoded}");
        assert!(!encoded.contains('#') && !encoded.contains('?'));

        // Round-trip back via local_path_from_url even with cache-busting ?v=9 appended.
        let with_query = format!("{encoded}?v=9");
        assert_eq!(
            String::from(&local_path_from_url(&cxx_qt_lib::QUrl::from(with_query.as_str()))),
            special.to_string_lossy()
        );

        // `~/` expansion with valid vs invalid home dir.
        let logo = base.join("logo.png");
        std::fs::write(&logo, b"logo").unwrap();
        let tilde_url = String::from(&local_file_url_with_home("~/logo.png", &base.to_string_lossy()));
        assert!(tilde_url.starts_with("file:///") && tilde_url.ends_with("/logo.png"));
        assert_eq!(String::from(&local_file_url_with_home("~/logo.png", "")), "");
        assert_eq!(String::from(&local_file_url_with_home("~/logo.png", "relative/home")), "");

        // Symlink to regular file is accepted; symlinks to special files/FIFOs and non-regular files are rejected.
        let good_link = base.join("good_link.png");
        std::os::unix::fs::symlink(&logo, &good_link).unwrap();
        assert!(String::from(&local_file_url_with_home(&good_link.to_string_lossy(), "")).starts_with("file:///"));

        let fifo = base.join("pipe.png");
        let c_fifo = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // SAFETY: valid NUL-terminated path in private test dir.
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        let fifo_link = base.join("fifo_link.png");
        std::os::unix::fs::symlink(&fifo, &fifo_link).unwrap();
        let dev_link = base.join("dev_link.png");
        std::os::unix::fs::symlink("/dev/zero", &dev_link).unwrap();

        for bad in [
            fifo.to_string_lossy().into_owned(),
            fifo_link.to_string_lossy().into_owned(),
            dev_link.to_string_lossy().into_owned(),
            "/dev/zero".to_string(),
            base.to_string_lossy().into_owned(),
            "relative/logo.png".to_string(),
            base.join("missing.png").to_string_lossy().into_owned(),
            String::new(),
            format!("{}/bad\0.png", base.display()),
        ] {
            assert_eq!(
                String::from(&local_file_url_with_home(&bad, &base.to_string_lossy())),
                "",
                "expected rejection for {bad:?}"
            );
        }

        // Doubled leading slash must collapse to single leading slash (not SMB host).
        let doubled = format!("/{}", logo.to_string_lossy());
        let doubled_url = String::from(&local_file_url_with_home(&doubled, ""));
        assert!(doubled_url.starts_with("file:///"), "doubled slash must not produce SMB host: {doubled_url}");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn engine_path_rejects_empty_relative_and_traversal_home() {
        let base = std::env::temp_dir().join(format!("omastudio-engine-path-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let bin_dir = base.join(".local/bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let home_engine = bin_dir.join("omastudio-engine");
        std::fs::write(&home_engine, b"stub").unwrap();
        let sibling_engine = base.join("sibling-engine");
        std::fs::write(&sibling_engine, b"stub").unwrap();

        assert_eq!(engine_path_with(None, None, &base.to_string_lossy()), home_engine);
        assert_eq!(
            engine_path_with(Some(OsStr::new("/opt/custom-engine")), Some(&sibling_engine), &base.to_string_lossy()),
            PathBuf::from("/opt/custom-engine")
        );
        assert_eq!(
            engine_path_with(None, Some(&sibling_engine), &base.to_string_lossy()),
            sibling_engine
        );
        for bad_home in ["", "   ", ".", "relative/home", "/tmp/a/../b"] {
            assert_eq!(
                engine_path_with(None, None, bad_home),
                PathBuf::from("/usr/bin/omastudio-engine"),
                "bad home {bad_home:?} must fall back to /usr/bin/omastudio-engine"
            );
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn is_png_file_validates_magic_bytes_and_rejects_symlinks() {
        let base = std::env::temp_dir().join(format!("omastudio-ispng-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let good = base.join("good.png");
        std::fs::write(&good, b"\x89PNG\r\n\x1a\nrest").unwrap();
        let fake = base.join("fake.png");
        std::fs::write(&fake, b"GIF89a123456").unwrap();
        let link = base.join("link.png");
        std::os::unix::fs::symlink(&good, &link).unwrap();

        assert!(is_png_file_with_home(&good.to_string_lossy(), ""));
        assert!(is_png_file_with_home("~/good.png", &base.to_string_lossy()));
        assert!(!is_png_file_with_home(&fake.to_string_lossy(), ""));
        assert!(!is_png_file_with_home(&link.to_string_lossy(), ""));
        assert!(!is_png_file_with_home("relative/good.png", ""));
        assert!(!is_png_file_with_home(&base.to_string_lossy(), ""));

        let _ = std::fs::remove_dir_all(&base);
    }
}
