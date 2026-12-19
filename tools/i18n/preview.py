#!/usr/bin/env python3
"""Screenshots of the interface in each language, without the engine.

Loads app/qml with stand-ins for the OmaStudio.Host types (PySide6, not part of the
build: `pip install pyside6`) and writes one PNG per language, so translations that
overflow their buttons or panels can be spotted.

Usage: tools/i18n/preview.py OUT_DIR [code ...]   (default: every language)
"""

import os
import shutil
import stat
import subprocess
import sys
import tempfile
from pathlib import Path

from PySide6.QtCore import Property, QObject, QTimer, QUrl, Signal, Slot
from PySide6.QtGui import QGuiApplication
from PySide6.QtQml import QmlElement, QmlSingleton, QQmlApplicationEngine
from PySide6.QtQuick import QQuickItem, QQuickWindow

ROOT = Path(__file__).resolve().parents[2]
QML_IMPORT_NAME = "OmaStudio.Host"
QML_IMPORT_MAJOR_VERSION = 1
MAX_WATCHED_BYTES = 1 << 20
LANGS = sorted(p.stem.removeprefix("qml_") for p in (ROOT / "app" / "i18n").glob("qml_*.ts"))
STATE = {"lang": "en", "ui_state": ""}


def _normalize_abs_dir(raw: str) -> str | None:
    trimmed = raw.strip()
    if not trimmed or "\x00" in trimmed or not trimmed.startswith("/"):
        return None
    if ".." in Path(trimmed).parts:
        return None
    return trimmed.rstrip("/") or "/"


def _xdg_dir(env_name: str, fallback_rel: str) -> str:
    env_dir = _normalize_abs_dir(os.environ.get(env_name, ""))
    if env_dir is not None:
        return env_dir
    base = _normalize_abs_dir(os.environ.get("HOME", ""))
    if base is None:
        return ""
    rel = fallback_rel.strip("/")
    if not rel:
        return base
    return f"/{rel}" if base == "/" else f"{base}/{rel}"


def _read_bounded_text(path: str, limit: int = MAX_WATCHED_BYTES) -> str | None:
    if not path or "\x00" in path:
        return None
    flags = os.O_RDONLY | getattr(os, "O_NONBLOCK", 0) | getattr(os, "O_CLOEXEC", 0)
    try:
        fd = os.open(path, flags)
    except OSError:
        return None
    try:
        st = os.fstat(fd)
        if not stat.S_ISREG(st.st_mode):
            return None
        chunks: list[bytes] = []
        total = 0
        while total <= limit:
            chunk = os.read(fd, min(65536, (limit + 1) - total))
            if not chunk:
                break
            chunks.append(chunk)
            total += len(chunk)
        if total > limit:
            return None
        return b"".join(chunks).decode("utf-8", errors="replace")
    except OSError:
        return None
    finally:
        os.close(fd)


def _local_file_url(raw: str, home_dir: str) -> str:
    if not raw or "\x00" in raw:
        return ""
    if raw.startswith("~/"):
        base = _normalize_abs_dir(home_dir)
        if base is None:
            return ""
        rest = raw[2:]
        expanded = f"/{rest}" if base == "/" else f"{base}/{rest}"
    else:
        expanded = raw
    if not expanded.startswith("/"):
        return ""
    try:
        if not stat.S_ISREG(os.stat(expanded).st_mode):
            return ""
    except OSError:
        return ""
    normalized = f"/{expanded.lstrip('/')}" if expanded.startswith("//") else expanded
    encoded = bytes(QUrl.fromLocalFile(normalized).toEncoded())
    return encoded.decode("ascii") if encoded else ""


def validate_langs(requested: list[str]) -> list[str] | None:
    if not requested:
        return list(LANGS)
    known = set(LANGS)
    for code in requested:
        if code not in known:
            return None
    return list(requested)


@QmlElement
@QmlSingleton
class Host(QObject):
    ipcCall = Signal(int, str, str)
    uiLanguageChanged = Signal()
    languageChoiceChanged = Signal()
    systemLanguageChanged = Signal()
    formatLocaleChanged = Signal()

    @Property(str, constant=True)
    def openPath(self):
        return ""

    @Property(str, constant=True)
    def homeDir(self):
        return str(Path.home())

    @Property(str, constant=True)
    def xdgStateDir(self):
        return _xdg_dir("XDG_STATE_HOME", ".local/state")

    @Property(str, constant=True)
    def xdgConfigDir(self):
        return _xdg_dir("XDG_CONFIG_HOME", ".config")

    @Property(str, constant=True)
    def enginePath(self):
        return "/nonexistent/omastudio-engine"

    @Property(str, constant=True)
    def version(self):
        return "preview"

    @Property(str, notify=uiLanguageChanged)
    def uiLanguage(self):
        return STATE["lang"]

    @Property(str, notify=languageChoiceChanged)
    def languageChoice(self):
        return STATE["lang"]

    @Property(str, notify=systemLanguageChanged)
    def systemLanguage(self):
        return "en"

    @Property(str, constant=True)
    def omarchyLanguageFile(self):
        return ""

    @Property(str, notify=formatLocaleChanged)
    def formatLocale(self):
        return ""

    @Property(str, constant=True)
    def omarchyRegionFile(self):
        return ""

    @Property(str, constant=True)
    def availableLanguages(self):
        return ",".join(LANGS)

    @Property(str, constant=True)
    def rawExtensions(self):
        return "[]"

    @Property(str, constant=True)
    def imageExtensions(self):
        return "[]"

    @Property(bool, constant=True)
    def softwareRenderer(self):
        return True

    @Property(str, constant=True)
    def displayColorSpace(self):
        return "srgb"

    @Property(bool, constant=True)
    def displayHdrActive(self):
        return False

    @Property(int, constant=True)
    def displayMaxLuminance(self):
        return 0

    @Property(int, constant=True)
    def displaySdrWhiteNits(self):
        return 80

    @Property(bool, constant=True)
    def displayColorManagement(self):
        return False

    @Slot(int, str)
    def ipcReply(self, _id, _text):
        pass

    @Slot(str, result=str)
    def validateScreenshotPath(self, path):
        return path if path.endswith(".png") else ""

    @Slot(str, "QVariant", result=bool)
    def saveScreenshot(self, _path, _grab_result):
        return False

    @Slot(QUrl, result=str)
    def localPath(self, url):
        if not url.isValid() or not url.isLocalFile():
            return ""
        host = url.host()
        if host and host.lower() != "localhost":
            return ""
        if host:
            normalized = QUrl(url)
            normalized.setHost("")
            path = normalized.toLocalFile()
        else:
            path = url.toLocalFile()
        return "" if "\x00" in path else path

    @Slot(str, result=str)
    def localFileUrl(self, path):
        return _local_file_url(path, os.environ.get("HOME", str(Path.home())))

    @Slot(str, result=bool)
    def isPngFile(self, path):
        if not path or "\x00" in path:
            return False
        if path.startswith("~/"):
            base = _normalize_abs_dir(os.environ.get("HOME", str(Path.home())))
            if base is None:
                return False
            expanded = f"/{path[2:]}" if base == "/" else f"{base}/{path[2:]}"
        else:
            expanded = path
        if not expanded.startswith("/"):
            return False
        flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0) | getattr(os, "O_CLOEXEC", 0)
        try:
            fd = os.open(expanded, flags)
        except OSError:
            return False
        try:
            st = os.fstat(fd)
            if not stat.S_ISREG(st.st_mode):
                return False
            return os.read(fd, 8) == b"\x89PNG\r\n\x1a\n"
        except OSError:
            return False
        finally:
            os.close(fd)

    @Slot(str, result=QUrl)
    def folderUrl(self, path):
        p = Path(path).expanduser()
        return QUrl.fromLocalFile(str(p)) if p.is_dir() else QUrl()

    @Slot(str, result=bool)
    def isDirectory(self, path):
        return bool(path) and "\x00" not in path and Path(path).is_dir()

    @Slot(int, result=str)
    def clipboardTextBounded(self, _max_bytes):
        return '{"text":"","exceeded":false}'

    @Slot(str, result=bool)
    def setUiLanguage(self, code):
        STATE["lang"] = code or "en"
        self.uiLanguageChanged.emit()
        self.languageChoiceChanged.emit()
        return True

    @Slot()
    def refreshSystemLanguage(self):
        pass

    @Slot()
    def refreshFormatLocale(self):
        pass

    @Slot(result=str)
    def uiState(self):
        return STATE["ui_state"]

    @Slot(str)
    def saveUiState(self, text):
        STATE["ui_state"] = text

    @Slot(str, str, result=str)
    def applyLookPreset(self, _current_recipe_json, _name):
        return ""


@QmlElement
class HyprlandEvents(QObject):
    connectedChanged = Signal()
    configReloaded = Signal()

    @Property(bool, notify=connectedChanged)
    def connected(self):
        return False


@QmlElement
class Process(QObject):
    started = Signal()
    lineRead = Signal(str)
    stderrLine = Signal(str)
    finished = Signal(int, str)
    commandChanged = Signal()
    runningChanged = Signal()
    stdinEnabledChanged = Signal()
    splitLinesChanged = Signal()
    previewChannelChanged = Signal()
    maxOutputBytesChanged = Signal()
    timeoutMsChanged = Signal()

    def __init__(self, parent=None) -> None:
        super().__init__(parent)
        self._command: list[str] = []
        self._running = False
        self._stdin = False
        self._split = False
        self._preview_channel = False
        self._max = 0
        self._timeout_ms = 0
        self._gen = 0

    def _get_command(self):
        return self._command

    def _set_command(self, v):
        self._command = v
        self.commandChanged.emit()

    command = Property("QStringList", _get_command, _set_command, notify=commandChanged)

    def _get_running(self):
        return self._running

    def _set_running(self, v):
        # Nothing runs; every command finishes without output
        if v and not self._running:
            self._gen += 1
            gen = self._gen
            self._running = True
            self.runningChanged.emit()
            # The engine daemon stays up; other commands finish at once
            if "daemon" not in self._command:
                QTimer.singleShot(0, lambda g=gen: self._finish(g))
        elif not v and self._running:
            self._gen += 1
            self._running = False
            self.runningChanged.emit()

    def _finish(self, gen):
        if gen != self._gen or not self._running:
            return
        self._running = False
        self.runningChanged.emit()
        self.finished.emit(1, "")

    def _set_stdin(self, v):
        if self._stdin != bool(v):
            self._stdin = bool(v)
            self.stdinEnabledChanged.emit()

    def _set_split(self, v):
        if self._split != bool(v):
            self._split = bool(v)
            self.splitLinesChanged.emit()

    def _set_preview_channel(self, v):
        if self._preview_channel != bool(v):
            self._preview_channel = bool(v)
            self.previewChannelChanged.emit()

    def _set_max(self, v):
        if self._max != int(v):
            self._max = int(v)
            self.maxOutputBytesChanged.emit()

    def _set_timeout_ms(self, v):
        if self._timeout_ms != int(v):
            self._timeout_ms = int(v)
            self.timeoutMsChanged.emit()

    running = Property(bool, _get_running, _set_running, notify=runningChanged)
    stdinEnabled = Property(bool, lambda s: s._stdin, _set_stdin, notify=stdinEnabledChanged)
    splitLines = Property(bool, lambda s: s._split, _set_split, notify=splitLinesChanged)
    previewChannel = Property(bool, lambda s: s._preview_channel, _set_preview_channel, notify=previewChannelChanged)
    maxOutputBytes = Property(int, lambda s: s._max, _set_max, notify=maxOutputBytesChanged)
    timeoutMs = Property(int, lambda s: s._timeout_ms, _set_timeout_ms, notify=timeoutMsChanged)

    @Slot(str, result=bool)
    def write(self, _text):
        return True

    @Slot(int)
    def gracefulStop(self, _timeout_ms):
        if self._running:
            self._gen += 1
            self._running = False
            self.runningChanged.emit()


@QmlElement
class WatchedFile(QObject):
    pathChanged = Signal()
    textChanged = Signal()
    watchChanged = Signal()
    loaded = Signal()
    loadFailed = Signal()

    def __init__(self, parent=None):
        super().__init__(parent)
        self._path, self._text, self._watch = "", "", False

    def _set_path(self, v):
        self._path = v
        self.pathChanged.emit()
        QTimer.singleShot(0, self.reload)

    def _set_watch(self, v):
        self._watch = bool(v)
        self.watchChanged.emit()

    path = Property(str, lambda s: s._path, _set_path, notify=pathChanged)
    text = Property(str, lambda s: s._text, notify=textChanged)
    watch = Property(bool, lambda s: s._watch, _set_watch, notify=watchChanged)

    @Slot()
    def reload(self):
        data = _read_bounded_text(self._path)
        if data is None:
            self.loadFailed.emit()
            return
        self._text = data
        self.textChanged.emit()
        self.loaded.emit()


@QmlElement
class HistoryController(QObject):
    undoCountChanged = Signal()
    redoCountChanged = Signal()
    canUndoChanged = Signal()
    canRedoChanged = Signal()
    revisionChanged = Signal()

    @Property(int, notify=undoCountChanged)
    def undoCount(self):
        return 0

    @Property(int, notify=redoCountChanged)
    def redoCount(self):
        return 0

    @Property(bool, notify=canUndoChanged)
    def canUndo(self):
        return False

    @Property(bool, notify=canRedoChanged)
    def canRedo(self):
        return False

    @Property(int, notify=revisionChanged)
    def revision(self):
        return 0

    @Slot()
    def reset(self):
        pass

    @Slot(str)
    def setBaseline(self, _json):
        pass

    @Slot(str)
    def pushState(self, _json):
        pass

    @Slot(str, result=bool)
    def commitPending(self, _json):
        return False

    @Slot(str, result=str)
    def undo(self, _current_json):
        return ""

    @Slot(str, result=str)
    def redo(self, _current_json):
        return ""

    @Slot(int, str, result=str)
    def jumpTo(self, _target_index, _current_json):
        return ""

    @Slot(str, result=str)
    def diffDescriptors(self, _current_json):
        return "[]"


@QmlElement
class OmaRhiViewport(QQuickItem):
    dmaBufActiveChanged = Signal()
    frameMetricsChanged = Signal()
    dmaBufFailed = Signal()
    zoomScaleChanged = Signal()

    def __init__(self, parent=None):
        super().__init__(parent)
        self._zoom_scale = 1.0

    @Property(bool, constant=True)
    def available(self):
        return False

    @Property(bool, notify=dmaBufActiveChanged)
    def dmaBufActive(self):
        return False

    @Property(int, notify=frameMetricsChanged)
    def frameWidth(self):
        return 0

    @Property(int, notify=frameMetricsChanged)
    def frameHeight(self):
        return 0

    @Property(int, notify=frameMetricsChanged)
    def colorSpace(self):
        return 0

    def _set_zoom_scale(self, value):
        val = float(value) if value is not None else 1.0
        if val != self._zoom_scale:
            self._zoom_scale = val
            self.zoomScaleChanged.emit()

    zoomScale = Property(float, lambda s: s._zoom_scale, _set_zoom_scale, notify=zoomScaleChanged)

    @Slot(int, int, int, int)
    def presentFrame(self, _generation, _width, _height, _color_space):
        self.dmaBufFailed.emit()

    @Slot()
    def clearFrame(self):
        pass


def main():
    if len(sys.argv) < 2:
        print(__doc__)
        return 2
    langs = validate_langs(sys.argv[2:])
    if langs is None:
        bad = [c for c in sys.argv[2:] if c not in LANGS]
        print(
            f"Error: unknown language code(s): {', '.join(bad)} (allowed: {', '.join(LANGS)})",
            file=sys.stderr,
        )
        return 2
    out = Path(sys.argv[1]).resolve()
    out.mkdir(parents=True, exist_ok=True)
    lrelease = os.environ.get("LRELEASE") or shutil.which("pyside6-lrelease") or shutil.which("lrelease")
    if not lrelease:
        print(
            "Error: lrelease not found. Install qt6-tools or PySide6 (or set LRELEASE).",
            file=sys.stderr,
        )
        return 1

    os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
    os.environ.setdefault("QT_QUICK_BACKEND", "software")
    os.environ.setdefault("QT_QUICK_CONTROLS_STYLE", "Basic")

    with tempfile.TemporaryDirectory(prefix="omastudio_i18n_preview_") as tmp_dir:
        tmp = Path(tmp_dir)
        qml = tmp / "qml"
        shutil.copytree(ROOT / "app" / "qml", qml)
        (qml / "i18n").mkdir()
        for ts in (ROOT / "app" / "i18n").glob("qml_*.ts"):
            # Mirror app/build.rs (QTBUG-124898): alias qml_pt.ts -> qml_pt_PT.qm so bare
            # qml_pt.qm does not shadow qml_pt_BR.qm on Qt < 6.7.2.
            qm_stem = "qml_pt_PT" if ts.stem == "qml_pt" else ts.stem
            subprocess.run(
                [
                    lrelease,
                    "-silent",
                    "-nounfinished",
                    "-removeidentical",
                    str(ts),
                    "-qm",
                    str(qml / "i18n" / (qm_stem + ".qm")),
                ],
                check=True,
            )

        app = QGuiApplication(sys.argv)
        # Start in the first language so messages shown during startup are translated too
        STATE["lang"] = langs[0]
        engine = QQmlApplicationEngine()
        engine.load(str(qml / "Main.qml"))
        if not engine.rootObjects():
            return 1
        win = engine.rootObjects()[0]
        pending = list(langs)

        def shoot():
            if not pending:
                app.quit()
                return
            code = pending.pop(0)
            STATE["lang"] = code
            engine.setUiLanguage("pt_PT" if code == "pt" else code)
            # Let bindings and layouts settle before grabbing
            QTimer.singleShot(
                400,
                lambda: (QQuickWindow.grabWindow(win).save(str(out / f"{code}.png")), shoot()),
            )

        QTimer.singleShot(500, shoot)
        app.exec()

    print(f"wrote {len(langs)} screenshot(s) to {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
