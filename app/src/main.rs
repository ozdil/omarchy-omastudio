//! OmaStudio desktop application: a native Qt 6 window for Wayland/Hyprland that
//! hosts the QML interface and drives `omastudio-engine`.
//!
//! ```text
//! omastudio-app [photo]                 open (or bring forward) the window
//! omastudio-app ipc <method> [args...]  call the running window, e.g. `ipc openPhoto F.RAF`
//! ```

mod history;
mod host;
mod hyprland;
mod ipc;
mod language;
mod preview_provider;
mod preview_shm;
mod process;
mod viewport_rhi;
mod watched_file;
mod wayland_color;

use std::path::Path;

use cxx_qt_lib::{QGuiApplication, QQmlApplicationEngine, QString, QUrl};

#[cxx::bridge]
mod quick_style_ffi {
    // SAFETY: `cxx-qt-lib/qstring.h` and `quick_style.h` match our C++ implementation
    // in `app/cpp/quick_style.cpp` and Qt 6's `QQuickStyle` static API.
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;

        include!("quick_style.h");
        fn set_quick_controls_style(style: &QString);
        fn quick_controls_style_name() -> QString;
    }
}

fn main() {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    match args.first().map(String::as_str) {
        Some("--version" | "-v") => println!("omastudio-app v{}", env!("CARGO_PKG_VERSION")),
        Some("--help" | "-h") => usage(),
        Some("ipc") => std::process::exit(ipc_command(&args[1..])),
        photo => {
            let photo = photo.map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.into()));
            // A window is already open: hand it the photo, or bring it forward
            let request = match &photo {
                Some(p) => ipc::Request { method: "openPhoto".into(), args: vec![p.to_string_lossy().into()] },
                None => ipc::Request { method: "show".into(), args: vec![] },
            };
            if ipc::call(&request).is_some() {
                return;
            }
            std::process::exit(run(photo.as_deref()));
        }
    }
}

fn usage() {
    println!("OmaStudio v{}: The Complete Medium Format RAW Editor for Omarchy", env!("CARGO_PKG_VERSION"));
    println!("\nUsage:");
    println!("  omastudio-app [photo]                 Open the editor, or bring the running one forward");
    println!("  omastudio-app ipc <method> [args...]  Call the running editor (openPhoto, applyRecipe, getStatus, ...)");
}

/// `ipc <method> [args...]`; arguments that parse as JSON (numbers, true/false,
/// objects) are passed as such, anything else as a string.
fn ipc_command(args: &[String]) -> i32 {
    let args = match args.first().map(String::as_str) {
        Some("call") => &args[1..],
        _ => args,
    };
    let Some((method, rest)) = args.split_first() else {
        eprintln!("Usage: omastudio-app ipc <method> [args...]");
        return 2;
    };
    let args = rest.iter().map(|a| serde_json::from_str(a).unwrap_or_else(|_| serde_json::Value::String(a.clone()))).collect();
    match ipc::call(&ipc::Request { method: method.clone(), args }) {
        Some(reply) => {
            println!("{reply}");
            i32::from(reply.starts_with("Error"))
        }
        None => {
            eprintln!("OmaStudio is not running");
            1
        }
    }
}

fn run(photo: Option<&Path>) -> i32 {
    // Native Wayland first (fractional scaling, Hyprland window rules), X11 only as
    // a fallback
    set_default_env("QT_QPA_PLATFORM", "wayland;xcb");
    // Pre-set Basic before Qt initializes so any component reading the environment
    // sees Basic; we also re-apply QQuickStyle::setStyle("Basic") immediately after
    // QGuiApplication::new() because Omarchy 4.6's qtengine 0.2.4 unconditionally
    // calls QQuickStyle::setStyle("Fusion") inside PlatformTheme::PlatformTheme().
    // SAFETY: single-threaded at this point, before QGuiApplication or any worker threads start.
    unsafe { std::env::set_var("QT_QUICK_CONTROLS_STYLE", "Basic") };
    // File and folder choosers through xdg-desktop-portal: the desktop's own dialog,
    // in its theme, with its bookmarks. A platform theme the session already sets
    // (Omarchy's qtengine, KDE's) is kept so qtengine -> xdgdesktopportal -> Folio works.
    set_default_env("QT_QPA_PLATFORMTHEME", "xdgdesktopportal");
    if let Some(p) = photo {
        // SAFETY: single-threaded at this point, before Qt starts
        unsafe { std::env::set_var("OMASTUDIO_OPEN_PATH", p) };
    }

    // Request Vulkan RHI prior to QGuiApplication unless overridden by QSG_RHI_BACKEND / software.
    viewport_rhi::configure_graphics_api();

    let mut app = QGuiApplication::new();
    if let Some(mut a) = app.as_mut() {
        a.as_mut().set_application_name(&QString::from("OmaStudio"));
        a.as_mut().set_organization_name(&QString::from("omastudio"));
        a.as_mut().set_application_version(&QString::from(env!("CARGO_PKG_VERSION")));
    }
    // The Wayland app id, which Hyprland window rules and the dock match against
    QGuiApplication::set_desktop_file_name(&QString::from("omastudio"));

    // Lock Qt Quick Controls to Basic after QGuiApplication::new() (after qtengine's
    // PlatformTheme constructor has run) and before QQmlApplicationEngine loads QML.
    enforce_basic_quick_style();

    let mut engine = QQmlApplicationEngine::new();
    if let Some(mut engine) = engine.as_mut() {
        preview_provider::register(engine.as_mut());
        engine.as_mut().load(&main_qml());
        // Apply per-window Vulkan external-memory / DMA-BUF / SYNC_FD extensions before showing.
        viewport_rhi::configure_window_and_show(engine.as_mut());
    }
    let code = app.as_mut().map_or(1, |a| a.exec());
    ipc::cleanup();
    code
}

fn main_qml_from_dir(qml_dir: Option<&str>) -> QUrl {
    match qml_dir {
        Some(dir) if !dir.is_empty() => {
            let path = Path::new(dir).join("Main.qml");
            let path_str = path.to_string_lossy();
            let normalized = if path_str.starts_with("//") {
                format!("/{}", path_str.trim_start_matches('/'))
            } else {
                path_str.into_owned()
            };
            QUrl::from_local_file(&QString::from(normalized.as_str()))
        }
        _ => QUrl::from("qrc:/omastudio/qml/Main.qml"),
    }
}

/// The interface compiled into the binary, or `$OMASTUDIO_QML_DIR/Main.qml` while
/// developing the QML.
fn main_qml() -> QUrl {
    let dir = std::env::var("OMASTUDIO_QML_DIR").ok();
    main_qml_from_dir(dir.as_deref())
}

fn set_default_env(name: &str, value: &str) {
    if std::env::var_os(name).is_none_or(|v| v.is_empty()) {
        // SAFETY: called before Qt or any other thread starts
        unsafe { std::env::set_var(name, value) };
    }
}

/// Enforces Qt Quick Controls 2 `"Basic"` style via `QQuickStyle::setStyle()` after
/// `QGuiApplication::new()`, overriding platform theme plugins (such as Omarchy 4.6's
/// `qtengine 0.2.4`) that force `"Fusion"` during QPA theme construction.
fn enforce_basic_quick_style() {
    quick_style_ffi::set_quick_controls_style(&QString::from("Basic"));
    let active = String::from(&quick_style_ffi::quick_controls_style_name());
    if active != "Basic" {
        eprintln!("warning: expected Qt Quick Controls style Basic, got {active}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforce_basic_quick_style_overrides_qtengine_fusion() {
        // Simulate Omarchy 4.6's qtengine 0.2.4 unconditionally calling
        // QQuickStyle::setStyle("Fusion") inside QGuiApplication::new().
        quick_style_ffi::set_quick_controls_style(&QString::from("Fusion"));
        assert_eq!(String::from(&quick_style_ffi::quick_controls_style_name()), "Fusion");

        enforce_basic_quick_style();
        assert_eq!(String::from(&quick_style_ffi::quick_controls_style_name()), "Basic");

        // Also verify another built-in style is overridden cleanly back to Basic.
        quick_style_ffi::set_quick_controls_style(&QString::from("Material"));
        assert_eq!(String::from(&quick_style_ffi::quick_controls_style_name()), "Material");

        enforce_basic_quick_style();
        assert_eq!(String::from(&quick_style_ffi::quick_controls_style_name()), "Basic");
    }

    #[test]
    fn main_qml_from_dir_encodes_special_url_characters_and_falls_back_to_qrc() {
        assert_eq!(
            String::from(&main_qml_from_dir(None).to_qstring()),
            "qrc:/omastudio/qml/Main.qml"
        );
        assert_eq!(
            String::from(&main_qml_from_dir(Some("")).to_qstring()),
            "qrc:/omastudio/qml/Main.qml"
        );

        let special = main_qml_from_dir(Some("/tmp/dev #1/50%?dir/qml/"));
        assert!(special.is_local_file());
        assert!(!special.has_fragment());
        assert!(!special.has_query());
        assert_eq!(
            String::from(&special.to_local_file().unwrap()),
            "/tmp/dev #1/50%?dir/qml/Main.qml"
        );
        assert_eq!(
            std::str::from_utf8(special.to_encoded().as_slice()).unwrap(),
            "file:///tmp/dev%20%231/50%25%3Fdir/qml/Main.qml"
        );

        let doubled = main_qml_from_dir(Some("//tmp/qml"));
        assert!(doubled.is_local_file());
        assert_eq!(
            String::from(&doubled.to_local_file().unwrap()),
            "/tmp/qml/Main.qml"
        );
    }
}
