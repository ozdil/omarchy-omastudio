import QtQuick
import QtQuick.Window
import OmaStudio.Host

// The application window. Calls on the control socket (`omastudio ipc <method>`,
// Omarchy agents, a second launch) arrive through Host.ipcCall and are answered
// with a line of text.
Window {
    id: win
    title: mainWin.activePhotoPath !== "" ? mainWin.activePhotoPath.split("/").pop() + " - OmaStudio" : "OmaStudio"
    width: 1440
    height: 920
    // Hyprland tiles windows narrower than this; the layout follows down to here
    minimumWidth: 720
    minimumHeight: 520
    // Shown from Rust (`viewport_rhi::configure_window_and_show`) after Vulkan RHI device
    // extensions are attached to `QQuickGraphicsConfiguration`.
    visible: false
    color: Theme.bgBase

    // Qt Quick Controls (tooltips, scroll bars, popups, sliders) in the Omarchy theme
    palette.window: Theme.bgBase
    palette.windowText: Theme.textMain
    palette.base: Theme.bgSurface
    palette.alternateBase: Theme.bgCard
    palette.text: Theme.textMain
    palette.button: Theme.bgCard
    palette.buttonText: Theme.textMain
    palette.brightText: Theme.textMain
    palette.highlight: Theme.accent
    palette.highlightedText: Theme.accentText
    palette.mid: Theme.border
    palette.dark: Theme.textDim
    palette.light: Theme.bgCardHover
    palette.midlight: Theme.borderLight
    palette.shadow: Theme.bgDark
    palette.placeholderText: Theme.textDim
    palette.toolTipBase: Theme.tooltipBg
    palette.toolTipText: Theme.tooltipText

    MainWindow {
        id: mainWin
        anchors.fill: parent
        // Arabic, Hebrew, Persian and Urdu lay the interface out right to left
        LayoutMirroring.enabled: I18n.rightToLeft
        LayoutMirroring.childrenInherit: true
    }

    // Loads the translation for the stored or system language
    Component.onCompleted: I18n.apply()

    // Flush UI state and let the engine daemon finish pending sidecar writes before closing
    onClosing: mainWin.shutdown()

    function present() {
        win.show();
        win.raise();
        win.requestActivate();
    }

    Connections {
        target: Host
        function onIpcCall(id, method, args) {
            var result;
            try {
                result = ipc.dispatch(id, method, JSON.parse(args));
            } catch (e) {
                result = "Error: " + e;
            }
            // A deferred call answers through Host.ipcReply itself
            if (result === ipc.later) return;
            Host.ipcReply(id, typeof result === "string" ? result : JSON.stringify(result));
        }
    }

    // The screenshot call. Grabbing needs a drawn frame; Hyprland stops drawing a
    // window whose workspace isn't shown, so the grab would never finish. The timer
    // answers with an error then instead of reporting a file that was never written.
    Timer {
        id: shot
        property int callId: -1
        property string out: ""
        interval: 3000

        function take(id, path) {
            if (callId >= 0) return "Error: a screenshot is already being taken";
            if (!win.visible) return "Error: window not visible";
            var safePath = Host.validateScreenshotPath(path);
            if (safePath === "") return "Error: screenshot path must be a .png inside an allowed folder";
            callId = id;
            out = safePath;
            if (!win.contentItem.grabToImage(function(r) { shot.finish(id, r); })) {
                callId = -1;
                return "Error: window not visible";
            }
            restart();
            return ipc.later;
        }

        function finish(id, r) {
            // A grab that arrives after the timeout was already answered
            if (id !== callId) return;
            stop();
            callId = -1;
            Host.ipcReply(id, Host.saveScreenshot(out, r) ? "OK" : "Error: could not write " + out);
        }

        onTriggered: {
            var id = callId;
            callId = -1;
            Host.ipcReply(id, "Error: the window is not being drawn (its workspace is hidden); "
                + "switch to its workspace or run `omastudio ipc show`, then try again");
        }
    }

    QtObject {
        id: ipc

        // Returned by a call that answers later, once its work is done
        readonly property string later: "\u0001later"

        function str(v) {
            return (v === undefined || v === null) ? "" : String(v);
        }

        function dispatch(id, method, a) {
            switch (method) {
            case "show":
                win.present();
                return "OK";
            case "toggle":
                if (win.visible) win.hide(); else win.present();
                return win.visible;
            case "openPhoto":
                if (str(a[0]).length === 0) return "Error: empty photo path";
                mainWin.loadPhoto(str(a[0]));
                win.present();
                return "OK";
            case "openFolder":
                // openFolder <dir>: lists a folder in the filmstrip
                if (str(a[0]).length === 0) return "Error: empty folder path";
                mainWin.openLocalFolder(str(a[0]));
                win.present();
                return "OK";
            case "applyRecipe":
                if (str(a[0]).length === 0) return "Error: empty recipe json";
                mainWin.pushUndoState();
                mainWin.patchRecipe(typeof a[0] === "object" ? a[0] : JSON.parse(a[0]));
                return "OK";
            case "optimizeSocial":
                if (str(a[0]).length === 0) return "Error: empty platform code";
                mainWin.triggerSocial(str(a[0]));
                return "OK";
            case "applyPreset":
                if (str(a[0]).length === 0) return "Error: empty preset name";
                if (!mainWin.applyPresetNamed(str(a[0])))
                    return "Error: unknown preset (Muted, Vivid, Warm portrait, Black and white, Teal and orange)";
                return "OK";
            case "setExposure":
                mainWin.setExposureEv(Number(a[0]));
                return "OK";
            case "setWarmth":
                mainWin.setWarmthKelvin(Number(a[0]));
                return "OK";
            case "reset":
                mainWin.resetRecipe();
                return "OK";
            case "showExport":
                if (mainWin.activePhotoPath === "") return "Error: no photo open";
                mainWin.showExportModal = true;
                return "OK";
            case "showCloud":
                mainWin.refreshCloud();
                mainWin.showCloudModal = true;
                win.present();
                return "OK";
            case "cloudAccounts":
                return mainWin.cloudAccounts;
            case "openCloud":
                // openCloud <account> [folder]: browse a connected account in the filmstrip
                if (str(a[0]).length === 0) return "Error: empty account";
                mainWin.openCloudFolder(str(a[0]), str(a[1]));
                return "OK";
            case "setRightTab":
                if (["adjust", "masks", "looks", "ai"].indexOf(str(a[0])) < 0) return "Error: unknown tab";
                mainWin.rightTab = str(a[0]);
                return "OK";
            case "setMode":
                // setMode essentials|pro: the panel set the top bar switches
                if (["essentials", "pro"].indexOf(str(a[0])) < 0) return "Error: mode is essentials or pro";
                mainWin.setProMode(str(a[0]) === "pro");
                return "OK";
            case "showSection":
                // showSection <key>: opens one section on its tab, folds the others, scrolls to it
                if (str(a[0]).length === 0) return "Error: empty section";
                mainWin.showSection(str(a[0]));
                return "OK";
            case "setView":
                // setView <peaking|compare|softProof|split> [on|off]: view aids
                var on = str(a[1]) !== "off";
                switch (str(a[0])) {
                case "peaking": mainWin.focusPeaking = on; break;
                case "compare": mainWin.compareMode = on; break;
                case "softProof": mainWin.softProof = on; break;
                case "split": mainWin.isSplitView = on; mainWin.requestRender(); break;
                default: return "Error: unknown view (peaking, compare, softProof, split)";
                }
                return "OK";
            case "showAbout":
                mainWin.showAboutModal = true;
                win.present();
                return "OK";
            case "toggleCrop":
                return mainWin.toggleCropMode();
            case "toggleSplit":
                return mainWin.toggleSplitView();
            case "applyLut":
                if (str(a[0]).length === 0) return "Error: empty lut name";
                mainWin.activeLutName = str(a[0]);
                var rawLut = (a.length > 1 && str(a[1]) !== "") ? Number(a[1]) : 1.0;
                mainWin.activeLutIntensity = isFinite(rawLut) ? Math.max(0.0, Math.min(1.0, rawLut)) : 1.0;
                mainWin.activeLutPath = "";
                mainWin.requestRender();
                return "OK";
            case "switchGradeVersion":
                if (str(a[0]).length === 0) return "Error: empty version";
                mainWin.switchGradeVersion(str(a[0]));
                return "OK";
            case "resize":
                // Window size in logical pixels, to check layouts at tiled sizes
                var w = Number(a[0]), h = Number(a[1]);
                if (!(w >= 320 && w <= 8192 && h >= 240 && h <= 8192)) return "Error: size out of range";
                win.minimumWidth = Math.min(win.minimumWidth, w);
                win.minimumHeight = Math.min(win.minimumHeight, h);
                win.width = w;
                win.height = h;
                return "OK";
            case "screenshot":
                // Saves the window as PNG and answers once the file is written
                if (str(a[0]).length === 0) return "Error: empty output path";
                return shot.take(id, str(a[0]));
            case "applyCameraRecipe":
                return mainWin.applyCameraRecipe(str(a[0]));
            case "fujiRecipes":
                return mainWin.fujiRecipeLibrary();
            case "applyFujiRecipe":
                if (str(a[0]).length === 0) return "Error: empty recipe name";
                return mainWin.applyFujiRecipe(str(a[0]));
            case "aiEdit":
                return mainWin.aiEdit(str(a[0]));
            case "aiMask":
                return mainWin.aiMask(str(a[0]));
            case "importXmp":
                return mainWin.importXmp();
            case "writeXmp":
                return mainWin.writeXmp(str(a[0]) === "force");
            case "setZoom":
                return mainWin.setViewZoom(a.length > 0 ? a[0] : "fit");
            case "reloadTheme":
                return Theme.reloadTheme();
            case "getTheme":
                return {
                    "name": Theme.themeName,
                    "isDark": Theme.isDarkTheme,
                    "bgBase": Theme.bgBase.toString(),
                    "bgDark": Theme.bgDark.toString(),
                    "bgSurface": Theme.bgSurface.toString(),
                    "accent": Theme.accent.toString(),
                    "accentGreen": Theme.accentGreen.toString(),
                    "textMain": Theme.textMain.toString()
                };
            case "getStatus":
                return {
                    "app": "OmaStudio",
                    "version": Host.version,
                    "activePhoto": mainWin.activePhotoPath,
                    "theme": Theme.themeName,
                    "themeMode": Theme.isDarkTheme ? "dark" : "light",
                    "isProMode": mainWin.isProMode,
                    "isSplitView": mainWin.isSplitView,
                    "windowVisible": win.visible,
                    "devicePixelRatio": win.screen ? win.screen.devicePixelRatio : 1,
                    "display": {
                        "colorSpace": Host.displayColorSpace,
                        "hdrActive": Host.displayHdrActive,
                        "maxLuminanceNits": Host.displayMaxLuminance,
                        "sdrWhiteNits": Host.displaySdrWhiteNits,
                        "waylandColorManagement": Host.displayColorManagement
                    },
                    "view": mainWin.viewState(),
                    "recipe": mainWin.buildRecipeObject()
                };
            default:
                return "Error: unknown method " + method;
            }
        }
    }
}
