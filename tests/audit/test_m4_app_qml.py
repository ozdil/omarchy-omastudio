"""Audit regression tests for M4 Desktop App & QML findings (O-02, O-03, O-06,
O-13/O-14, O-19, O-20, D-17, D-18, D-21, D-23).
"""

from __future__ import annotations

import ast
import importlib.util
import io
import json
import os
import re
import subprocess
import sys
import tempfile
import types
import unittest
from contextlib import redirect_stderr
from pathlib import Path
from typing import Any
from urllib.parse import quote, unquote, urlparse

REPO_ROOT = Path(__file__).resolve().parents[2]
QML_DIR = REPO_ROOT / "app" / "qml"
PREVIEW_PY = REPO_ROOT / "tools" / "i18n" / "preview.py"


def _snake_to_camel(name: str) -> str:
    parts = name.split("_")
    return parts[0] + "".join(p.capitalize() for p in parts[1:])


def _extract_js_function_body(src: str, header_regex: str) -> str:
    match = re.search(header_regex, src)
    assert match is not None, f"Pattern not found: {header_regex}"
    brace_start = src.index("{", match.end() - 1)
    depth = 0
    in_str: str | None = None
    i = brace_start
    n = len(src)
    while i < n:
        ch = src[i]
        if in_str is not None:
            if ch == "\\" and i + 1 < n:
                i += 2
                continue
            if ch == in_str:
                in_str = None
        elif ch == "/" and i + 1 < n and src[i + 1] == "/":
            nl = src.find("\n", i + 2)
            i = n if nl == -1 else nl + 1
            continue
        elif ch == "/" and i + 1 < n and src[i + 1] == "*":
            end = src.find("*/", i + 2)
            i = n if end == -1 else end + 2
            continue
        elif ch == "/" and i > brace_start and src[i - 1] in "(,=:[!&|?;\n ":
            # JS regex literal like /'/g
            j = i + 1
            while j < n and src[j] != "\n":
                if src[j] == "\\" and j + 1 < n:
                    j += 2
                    continue
                if src[j] == "/":
                    i = j + 1
                    break
                j += 1
            else:
                i += 1
            continue
        else:
            if ch in ("'", '"'):
                in_str = ch
            elif ch == "{":
                depth += 1
            elif ch == "}":
                depth -= 1
                if depth == 0:
                    return src[match.start() : i + 1]
        i += 1
    raise AssertionError(f"Unclosed block for pattern: {header_regex}")


def _extract_rust_block(src: str, header_regex: str) -> str:
    match = re.search(header_regex, src)
    assert match is not None, f"Pattern not found: {header_regex}"
    brace_start = src.index("{", match.end() - 1)
    depth = 0
    in_str = False
    i = brace_start
    n = len(src)
    while i < n:
        ch = src[i]
        if in_str:
            if ch == "\\" and i + 1 < n:
                i += 2
                continue
            if ch == '"':
                in_str = False
        elif ch == "/" and i + 1 < n and src[i + 1] == "/":
            nl = src.find("\n", i + 2)
            i = n if nl == -1 else nl + 1
            continue
        elif ch == "/" and i + 1 < n and src[i + 1] == "*":
            end = src.find("*/", i + 2)
            i = n if end == -1 else end + 2
            continue
        elif ch == '"':
            in_str = True
        elif ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
            if depth == 0:
                return src[match.start() : i + 1]
        i += 1
    raise AssertionError(f"Unclosed Rust block for pattern: {header_regex}")


def _run_node(script: str) -> Any:
    proc = subprocess.run(
        ["node", "-e", script],
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        raise AssertionError(f"node exited {proc.returncode}:\nSTDOUT:\n{proc.stdout}\nSTDERR:\n{proc.stderr}")
    return json.loads(proc.stdout)


def _extract_rust_qml_type(rs_path: Path) -> tuple[str, bool, set[str], set[str], set[str]]:
    """Extract (qml_name, is_singleton, properties, signals, invokables) from a cxx-qt bridge file."""
    src = rs_path.read_text(encoding="utf-8")
    bridge_match = re.search(r'extern\s+"RustQt"\s*\{', src)
    assert bridge_match is not None, f'extern "RustQt" not found in {rs_path}'
    block = _extract_rust_block(src[bridge_match.start() :], r'extern\s+"RustQt"\s*\{')

    qml_elem = re.search(r'#\[qml_element(?:\s*=\s*"([^"]+)")?\]', block)
    assert qml_elem is not None, f"#[qml_element] not found in {rs_path}"
    type_match = re.search(r"\btype\s+([A-Za-z0-9_]+)\s*=", block)
    assert type_match is not None, f"type binding not found in {rs_path}"
    qml_name = qml_elem.group(1) or type_match.group(1)
    is_singleton = "#[qml_singleton]" in block

    properties: set[str] = set()
    signals: set[str] = set()
    for m in re.finditer(r"#\[qproperty\(([^)]+)\)\]", block):
        parts = [p.strip() for p in m.group(1).split(",")]
        prop_camel = _snake_to_camel(parts[1])
        properties.add(prop_camel)
        flags = set(parts[2:])
        # Either explicit NOTIFY or default READ/WRITE/NOTIFY (e.g. Process properties).
        if "CONSTANT" not in flags and ("NOTIFY" in flags or len(parts) == 2):
            signals.add(f"{prop_camel}Changed")

    for m in re.finditer(r"#\[qsignal\]\s*(?:///[^\n]*\n\s*)*fn\s+([a-z0-9_]+)\s*\(", block):
        signals.add(_snake_to_camel(m.group(1)))

    invokables: set[str] = set()
    for m in re.finditer(r"#\[qinvokable\]\s*(?:///[^\n]*\n\s*)*fn\s+([a-z0-9_]+)\s*\(", block):
        invokables.add(_snake_to_camel(m.group(1)))

    return qml_name, is_singleton, properties, signals, invokables


def _extract_cpp_qml_type(header_path: Path) -> tuple[str, str, set[str], set[str], set[str]]:
    """Extract (class_name, base_class, properties, signals, invokables) from a Qt header."""
    src = header_path.read_text(encoding="utf-8")
    cls_match = re.search(r"class\s+([A-Za-z0-9_]+)\s*:\s*public\s+([A-Za-z0-9_]+)", src)
    assert cls_match is not None, f"class declaration not found in {header_path}"
    cls_name, base_name = cls_match.group(1), cls_match.group(2)

    properties = set(re.findall(r"Q_PROPERTY\([^)]*?\s+([A-Za-z0-9_]+)\s+READ\b", src))
    invokables = set(re.findall(r"Q_INVOKABLE\s+[A-Za-z0-9_:<>\s*&]+?\b([A-Za-z0-9_]+)\s*\(", src))

    sig_match = re.search(r"signals\s*:(.*?)(?:\b(?:public|protected|private)\s*:|\};)", src, re.DOTALL)
    assert sig_match is not None, f"signals: section not found in {header_path}"
    signals = set(re.findall(r"\bvoid\s+([A-Za-z0-9_]+)\s*\(", sig_match.group(1)))

    return cls_name, base_name, properties, signals, invokables


def _extract_preview_py_classes(py_path: Path) -> dict[str, dict[str, Any]]:
    tree = ast.parse(py_path.read_text(encoding="utf-8"), filename=str(py_path))
    result: dict[str, dict[str, Any]] = {}
    for node in tree.body:
        if not isinstance(node, ast.ClassDef):
            continue
        decorators = [
            d.id if isinstance(d, ast.Name) else (d.func.id if isinstance(d, ast.Call) and isinstance(d.func, ast.Name) else "")
            for d in node.decorator_list
        ]
        bases = [b.id for b in node.bases if isinstance(b, ast.Name)]
        properties: set[str] = set()
        signals: set[str] = set()
        slots: set[str] = set()
        for stmt in node.body:
            if isinstance(stmt, ast.Assign) and isinstance(stmt.value, ast.Call):
                fn = stmt.value.func
                fn_name = fn.id if isinstance(fn, ast.Name) else ""
                for tgt in stmt.targets:
                    if isinstance(tgt, ast.Name):
                        if fn_name == "Property":
                            properties.add(tgt.id)
                        elif fn_name == "Signal":
                            signals.add(tgt.id)
            elif isinstance(stmt, ast.FunctionDef):
                for dec in stmt.decorator_list:
                    dec_name = (
                        dec.func.id
                        if isinstance(dec, ast.Call) and isinstance(dec.func, ast.Name)
                        else (dec.id if isinstance(dec, ast.Name) else "")
                    )
                    if dec_name == "Property":
                        properties.add(stmt.name)
                    elif dec_name == "Slot":
                        slots.add(stmt.name)
        result[node.name] = {
            "decorators": set(decorators),
            "bases": bases,
            "properties": properties,
            "signals": signals,
            "slots": slots,
        }
    return result


def _load_preview_module_with_fake_pyside6() -> tuple[Any, list[Any]]:
    """Load tools/i18n/preview.py in-memory using a minimal fake PySide6 without touching disk."""
    scheduled_callbacks: list[Any] = []

    class _BoundSignal:
        def __init__(self, name: str, owner: Any) -> None:
            self._name = name
            self._owner = owner
            self.calls: list[tuple[Any, ...]] = []

        def emit(self, *args: Any) -> None:
            self.calls.append(args)

    class _FakeSignal:
        def __init__(self, *types_: Any) -> None:
            self._types = types_
            self._name = ""

        def __set_name__(self, _owner: Any, name: str) -> None:
            self._name = name

        def __get__(self, obj: Any, _objtype: Any = None) -> Any:
            if obj is None:
                return self
            bag = obj.__dict__.setdefault("_signals", {})
            if self._name not in bag:
                bag[self._name] = _BoundSignal(self._name, obj)
            return bag[self._name]

    def _fake_property(*args: Any, **kwargs: Any) -> Any:
        # Supports both `@Property(type, ...)` decorator and `x = Property(type, fget, fset, ...)`
        if len(args) >= 2 and callable(args[1]):
            fget = args[1]
            fset = args[2] if len(args) >= 3 and callable(args[2]) else None
            return property(fget, fset)

        def _decorator(fn: Any) -> Any:
            return property(fn)

        return _decorator

    def _fake_slot(*_args: Any, **_kwargs: Any) -> Any:
        def _decorator(fn: Any) -> Any:
            return fn

        return _decorator

    class _FakeQObject:
        def __init__(self, parent: Any = None) -> None:
            self._parent = parent

    class _FakeQQuickItem(_FakeQObject):
        pass

    class _FakeQQuickWindow(_FakeQObject):
        @staticmethod
        def grabWindow(_win: Any) -> Any:
            raise RuntimeError("unused in unit test")

    class _FakeQTimer:
        @staticmethod
        def singleShot(_ms: int, cb: Any) -> None:
            scheduled_callbacks.append(cb)

    class _FakeQUrl:
        _scheme: str
        _host: str
        _path: str
        _valid: bool

        def __init__(self, raw: str | _FakeQUrl = "") -> None:
            if isinstance(raw, _FakeQUrl):
                self._scheme = raw._scheme
                self._host = raw._host
                self._path = raw._path
                self._valid = raw._valid
                return
            if not raw:
                self._scheme = ""
                self._host = ""
                self._path = ""
                self._valid = False
                return
            parsed = urlparse(raw)
            self._scheme = parsed.scheme
            self._host = parsed.hostname or ""
            self._path = unquote(parsed.path)
            self._valid = bool(parsed.scheme)

        @classmethod
        def fromLocalFile(cls, path: str) -> _FakeQUrl:
            u = cls()
            u._scheme = "file"
            u._host = ""
            u._path = path
            u._valid = bool(path)
            return u

        def isValid(self) -> bool:
            return self._valid

        def isLocalFile(self) -> bool:
            return self._scheme == "file"

        def host(self) -> str:
            return self._host

        def setHost(self, h: str) -> None:
            self._host = h

        def toLocalFile(self) -> str:
            if not self.isLocalFile():
                return ""
            if self._host:
                return f"//{self._host}{self._path}"
            return self._path

        def toEncoded(self) -> bytes:
            if not self._valid:
                return b""
            enc_path = quote(self._path, safe="/-._~!$&'()*+,;=:@")
            return f"{self._scheme}://{self._host}{enc_path}".encode("ascii")

    class _FakeQGuiApplication:
        def __init__(self, _argv: Any) -> None:
            pass

        def exec(self) -> int:
            return 0

        def quit(self) -> None:
            pass

    class _FakeQQmlApplicationEngine:
        def load(self, _path: str) -> None:
            pass

        def rootObjects(self) -> list[Any]:
            return []

        def setUiLanguage(self, _code: str) -> None:
            pass

    pyside6 = types.ModuleType("PySide6")
    qtcore = types.ModuleType("PySide6.QtCore")
    qtgui = types.ModuleType("PySide6.QtGui")
    qtqml = types.ModuleType("PySide6.QtQml")
    qtquick = types.ModuleType("PySide6.QtQuick")

    qtcore.Property = _fake_property  # type: ignore[attr-defined]
    qtcore.QObject = _FakeQObject  # type: ignore[attr-defined]
    qtcore.QTimer = _FakeQTimer  # type: ignore[attr-defined]
    qtcore.QUrl = _FakeQUrl  # type: ignore[attr-defined]
    qtcore.Signal = _FakeSignal  # type: ignore[attr-defined]
    qtcore.Slot = _fake_slot  # type: ignore[attr-defined]

    qtgui.QGuiApplication = _FakeQGuiApplication  # type: ignore[attr-defined]

    qtqml.QmlElement = lambda cls: cls  # type: ignore[attr-defined]
    qtqml.QmlSingleton = lambda cls: cls  # type: ignore[attr-defined]
    qtqml.QQmlApplicationEngine = _FakeQQmlApplicationEngine  # type: ignore[attr-defined]

    qtquick.QQuickItem = _FakeQQuickItem  # type: ignore[attr-defined]
    qtquick.QQuickWindow = _FakeQQuickWindow  # type: ignore[attr-defined]

    fake_modules = {
        "PySide6": pyside6,
        "PySide6.QtCore": qtcore,
        "PySide6.QtGui": qtgui,
        "PySide6.QtQml": qtqml,
        "PySide6.QtQuick": qtquick,
    }
    saved = {k: sys.modules.get(k) for k in fake_modules}
    old_dont_write = sys.dont_write_bytecode
    sys.dont_write_bytecode = True
    try:
        sys.modules.update(fake_modules)
        spec = importlib.util.spec_from_file_location("omastudio_preview_under_test", PREVIEW_PY)
        assert spec is not None and spec.loader is not None
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)
        return mod, scheduled_callbacks
    finally:
        sys.dont_write_bytecode = old_dont_write
        for k, v in saved.items():
            if v is None:
                sys.modules.pop(k, None)
            else:
                sys.modules[k] = v


class M4AppQmlAuditTests(unittest.TestCase):
    def test_o02_main_qml_uses_host_save_screenshot(self) -> None:
        main_qml = (QML_DIR / "Main.qml").read_text(encoding="utf-8")
        self.assertIn("Host.validateScreenshotPath(path)", main_qml)
        self.assertIn("Host.saveScreenshot(out, r)", main_qml)
        for qml in sorted(QML_DIR.glob("*.qml")):
            self.assertNotIn(
                ".saveToFile(",
                qml.read_text(encoding="utf-8"),
                f"Direct Qt saveToFile() must not be used in {qml.name}",
            )

    def test_o03_tooltip_dual_layer_and_i18n_parity(self) -> None:
        theme_src = (QML_DIR / "Theme.qml").read_text(encoding="utf-8")
        self.assertIn("property bool plainTextTooltips: false", theme_src)
        esc_fn = _extract_js_function_body(theme_src, r"function\s+escapeHtml\s*\([^)]*\)\s*\{")
        safe_fn = _extract_js_function_body(theme_src, r"function\s+safeToolTip\s*\([^)]*\)\s*\{")
        for line in (esc_fn + "\n" + safe_fn).splitlines():
            if re.search(r"\breturn\s", line):
                self.assertNotRegex(
                    line,
                    r"""["']""",
                    f"return line in Theme.qml must have zero string literals for i18n check.py: {line}",
                )

        # Live Node execution of extracted escapeHtml & safeToolTip
        node_script = (
            "const root = { plainTextTooltips: false };\n"
            + esc_fn
            + "\n"
            + safe_fn
            + "\n"
            + "root.escapeHtml = escapeHtml;\n"
            + "const payload = '<img src=\"https://x\"> & \\'b\\'';\n"
            + "const escaped = safeToolTip(payload);\n"
            + "root.plainTextTooltips = true;\n"
            + "const plain = safeToolTip(payload);\n"
            + "console.log(JSON.stringify({\n"
            + "  escaped, plain,\n"
            + "  nul: safeToolTip(null),\n"
            + "  undef: safeToolTip(undefined)\n"
            + "}));\n"
        )
        res = _run_node(node_script)
        self.assertEqual(res["escaped"], "&lt;img src=&quot;https://x&quot;&gt; &amp; &#39;b&#39;")
        self.assertEqual(res["plain"], '<img src="https://x"> & \'b\'')
        self.assertEqual(res["nul"], "")
        self.assertEqual(res["undef"], "")

        # Layer 1 in MainWindow.qml
        mw_src = (QML_DIR / "MainWindow.qml").read_text(encoding="utf-8")
        self.assertIn("var tt = ToolTip.toolTip;", mw_src)
        self.assertIn("ci.textFormat = Text.PlainText;", mw_src)
        self.assertIn("Theme.plainTextTooltips = (ci.textFormat === Text.PlainText);", mw_src)

        # Exhaustive scan of all ToolTip.text bindings across all QML files
        dynamic_files_expected = {
            "ExportDialog.qml": 3,
            "TopBar.qml": 1,
            "PanelSection.qml": 1,
            "CloudDialog.qml": 1,
            "OmaButton.qml": 1,
            "HistoryPanel.qml": 1,
        }
        static_files_expected = {
            "AboutDialog.qml": 1,
            "ExportDialog.qml": 1,
            "RightInspector.qml": 1,
            "ScopesView.qml": 2,
            "TopBar.qml": 1,
            "FilmSimulationPanel.qml": 1,
            "AiChatPanel.qml": 1,
        }
        safe_counts: dict[str, int] = {}
        static_counts: dict[str, int] = {}
        for qml in sorted(QML_DIR.glob("*.qml")):
            for line in qml.read_text(encoding="utf-8").splitlines():
                m = re.search(r"ToolTip\.text\s*:\s*(.+)", line)
                if not m:
                    continue
                rhs = m.group(1).strip()
                if rhs.startswith("Theme.safeToolTip("):
                    safe_counts[qml.name] = safe_counts.get(qml.name, 0) + 1
                else:
                    # Must be strictly static qsTr literal or static hardcoded array item
                    self.assertTrue(
                        rhs.startswith("qsTr(") or rhs in ("modelData.tip", "modelData.desc"),
                        f"Unwrapped dynamic ToolTip.text in {qml.name}: {rhs}",
                    )
                    static_counts[qml.name] = static_counts.get(qml.name, 0) + 1

        self.assertEqual(safe_counts, dynamic_files_expected)
        self.assertEqual(static_counts, static_files_expected)

        # Confirm i18n check passes >= 711 strings x 50 languages with 0 errors
        check = subprocess.run(
            [sys.executable, "-B", str(REPO_ROOT / "tools" / "i18n" / "check.py")],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(check.returncode, 0, f"i18n check failed:\n{check.stdout}\n{check.stderr}")
        m = re.search(r"\b(\d+) strings, 50 languages\b", check.stdout)
        self.assertIsNotNone(m, f"Unexpected check.py summary:\n{check.stdout}")
        assert m is not None
        self.assertGreaterEqual(int(m.group(1)), 711)
        self.assertIn(": OK", check.stdout)

    def test_o06_ai_assist_local_first_priority(self) -> None:
        src = (QML_DIR / "AiAssistPanel.qml").read_text(encoding="utf-8")
        status_block = _extract_js_function_body(src, r"readonly\s+property\s+string\s+statusText\s*:\s*\{")
        self.assertEqual(status_block.count('qsTr("%1 (automatic)")'), 1)

        # Strip property header so Node can execute the body inside a function
        body = status_block[status_block.index("{") :]
        node_script = (
            "function qsTr(s) { return { arg(x) { return s.replace('%1', String(x)); }, toString() { return s; } }; }\n"
            + "function evalStatus(providers) {\n"
            + "  const root = { choice: {}, omarchyAgent: '', providers, providerName: x => x, agentLabel: x => x };\n"
            + f"  const fn = () => {body};\n"
            + "  return String(fn());\n"
            + "}\n"
            + "console.log(JSON.stringify({\n"
            + "  localWins: evalStatus([\n"
            + "    { name: 'Anthropic', local: false, ready: true },\n"
            + "    { name: 'Ollama', local: true, ready: true }\n"
            + "  ]),\n"
            + "  cloudFallback: evalStatus([\n"
            + "    { name: 'Anthropic', local: false, ready: true },\n"
            + "    { name: 'Ollama', local: true, ready: false }\n"
            + "  ]),\n"
            + "  undefLocal: evalStatus([\n"
            + "    { name: 'Custom', ready: true }\n"
            + "  ]),\n"
            + "  empty: evalStatus([])\n"
            + "}));\n"
        )
        res = _run_node(node_script)
        self.assertEqual(res["localWins"], "Ollama (automatic)")
        self.assertEqual(res["cloudFallback"], "Anthropic (automatic)")
        self.assertEqual(res["undefLocal"], "Custom (automatic)")
        self.assertEqual(res["empty"], "No provider set up")

    def test_o13_o14_all_21_qml_cli_callers_use_dd_and_m3_parity(self) -> None:
        mw = (QML_DIR / "MainWindow.qml").read_text(encoding="utf-8")
        ai = (QML_DIR / "AiAssistPanel.qml").read_text(encoding="utf-8")
        fuji = (QML_DIR / "FujiPanel.qml").read_text(encoding="utf-8")
        layers = (QML_DIR / "LayersPanel.qml").read_text(encoding="utf-8")

        # All 10 positional sites in MainWindow.qml
        self.assertIn('root.fujiPanel.run("read", ["fuji-recipe", "--", p])', mw)
        self.assertIn('[root.resolveEnginePath(), "xmp", "import", "--", root.activePhotoPath]', mw)
        self.assertIn('var cmd = [root.resolveEnginePath(), "xmp", "export", "--recipe", "-"];', mw)
        self.assertIn('cmd.push("--", root.activePhotoPath);', mw)
        self.assertIn('[root.resolveEnginePath(), "cloud", "list", "--", account, path]', mw)
        self.assertIn('[root.resolveEnginePath(), "cloud", "fetch", "--", next.account, next.remote]', mw)
        self.assertIn('[root.resolveEnginePath(), "cloud", "upload", "--", root.cloudUploadAccount, file]', mw)
        self.assertIn('[root.resolveEnginePath(), "scan", "--", dir]', mw)
        self.assertRegex(
            mw,
            r'exportProc\.command\s*=\s*\[\s*root\.resolveEnginePath\(\),\s*"export",\s*"--recipe",\s*"-",\s*"--options",\s*optsJson,\s*"--",\s*root\.activePhotoPath\s*\]',
        )
        self.assertIn('var cmd = [root.resolveEnginePath(), "cloud", "connect"];', mw)
        self.assertIn('cmd.push("--", provider);', mw)
        self.assertIn('[root.resolveEnginePath(), "cloud", "disconnect", "--", acct]', mw)

        # Valued-flag-only catalog query must NOT insert "--"
        catalog_fn = _extract_js_function_body(mw, r"function\s+loadStudioCatalog\s*\([^)]*\)\s*\{")
        self.assertIn('cmd.push("query");', catalog_fn)
        self.assertIn('cmd.push("--search=" + q);', catalog_fn)
        self.assertIn('cmd.push("--rating=" + Math.round(rating));', catalog_fn)
        self.assertIn('cmd.push("--flag=" + fl);', catalog_fn)
        self.assertNotIn('"--"', catalog_fn)
        # notifyDesktop omarchy-notification-send must NOT have "--" (preserves E2E t2_c07)
        notify_fn = _extract_js_function_body(mw, r"function\s+notifyDesktop\s*\([^)]*\)\s*\{")
        self.assertIn("omarchy-notification-send", notify_fn)
        self.assertNotRegex(notify_fn, r'"omarchy-notification-send"[^;\n]*"--"')

        # All positional sites in AiAssistPanel.qml
        self.assertIn('var cmd = [root.enginePath, "ai", "edit"];', ai)
        self.assertIn('cmd.push("--prompt", promptInput.text, "--recipe", "-", "--", root.activePhotoPath);', ai)
        self.assertIn('[root.enginePath, "ai", "use", "--", "omarchy", agent]', ai)
        self.assertIn('[root.enginePath, "ai", "use", "--", "omarchy", "local"]', ai)
        self.assertIn('[root.enginePath, "ai", "key", "--", root.setupProvider]', ai)
        self.assertIn('var cmd = [root.enginePath, "ai", "use", "--", root.setupProvider];', ai)

        # 1 positional site in LayersPanel.qml
        self.assertIn('[root.enginePath, "ai-mask", "--kind", kind, "--", root.activePhotoPath]', layers)

        # All 6 positional sites in FujiPanel.qml
        self.assertIn('root.run("import", ["fuji-recipe", "save", "--", p])', fuji)
        self.assertIn('root.run("read", ["fuji-recipe", "--", root.activePhotoPath])', fuji)
        self.assertIn('root.run("save", ["fuji-recipe", "save", "--", root.activePhotoPath])', fuji)
        self.assertIn('var args = ["fuji-camera", "convert"];', fuji)
        self.assertIn('args.push("--", root.activePhotoPath);', fuji)
        self.assertIn('root.run("write", ["fuji-camera", "write-preset", "--", String(root.targetSlot), root.selectedRecipePath])', fuji)
        self.assertIn('root.run("shift", ["fuji-pixel-shift", "--"].concat(root.shiftFrames))', fuji)

        # Exhaustive check: zero other .qml files invoke engine subcommands with positional args
        engine_cmd_files: set[str] = set()
        for qml in sorted(QML_DIR.glob("*.qml")):
            txt = qml.read_text(encoding="utf-8")
            if re.search(r"(?:enginePath|resolveEnginePath)\b[^\n;]*(?:\.command\s*=|command\s*:)|(?:\.command\s*=|command\s*:)\s*\[[^\]]*(?:enginePath|resolveEnginePath)", txt):
                engine_cmd_files.add(qml.name)
        self.assertEqual(
            engine_cmd_files,
            {"AboutDialog.qml", "AiAssistPanel.qml", "FujiPanel.qml", "LayersPanel.qml", "MainWindow.qml"},
        )

        # Live M3 engine CLI parity checks when target/debug/omastudio-engine exists
        engine_bin = REPO_ROOT / "target" / "debug" / "omastudio-engine"
        if engine_bin.is_file():
            for argv in [
                ["scan", "--", "--nonexistent"],
                ["xmp", "import", "--", "--nonexistent.raf"],
                ["fuji-recipe", "--", "--nonexistent.raf"],
                ["cloud", "list", "--", "nonexistent", "--Archive"],
            ]:
                proc = subprocess.run(
                    [str(engine_bin), *argv],
                    capture_output=True,
                    text=True,
                    check=False,
                )
                combined = proc.stdout + proc.stderr
                self.assertNotIn(
                    "Unknown option",
                    combined,
                    f"M3 CLI rejected '--' positional args for {argv}: {combined}",
                )

    def test_o19_list_proc_generation_gating_and_disconnect_queue(self) -> None:
        mw = (QML_DIR / "MainWindow.qml").read_text(encoding="utf-8")
        self.assertIn("property int listRequestGen: 0", mw)
        self.assertIn("property int cloudListRequestGen: 0", mw)
        self.assertIn("property var cloudDisconnectQueue: []", mw)

        load_cat = _extract_js_function_body(mw, r"function\s+loadStudioCatalog\s*\([^)]*\)\s*\{")
        self.assertLess(load_cat.index("listProc.running = false;"), load_cat.index("listProc.requestGen = ++root.listRequestGen;"))
        self.assertLess(load_cat.index("listProc.requestGen = ++root.listRequestGen;"), load_cat.index("listProc.running = true;"))

        scan_fn = _extract_js_function_body(mw, r"function\s+scanLocalFolder\s*\([^)]*\)\s*\{")
        self.assertLess(scan_fn.index("listProc.running = false;"), scan_fn.index("listProc.requestGen = ++root.listRequestGen;"))
        self.assertLess(scan_fn.index("listProc.requestGen = ++root.listRequestGen;"), scan_fn.index("listProc.running = true;"))

        list_proc = _extract_js_function_body(mw, r"Process\s*\{\s*id:\s*listProc\b")
        self.assertIn("property int requestGen: 0", list_proc)
        self.assertLess(
            list_proc.index("if (listProc.requestGen !== root.listRequestGen) return;"),
            list_proc.index("root.isListingFolder = false;"),
        )

        open_cloud = _extract_js_function_body(mw, r"function\s+openCloudFolder\s*\([^)]*\)\s*\{")
        self.assertIn("listProc.running = false;", open_cloud)
        self.assertIn("root.listRequestGen++;", open_cloud)
        self.assertLess(
            open_cloud.index("cloudListProc.requestGen = ++root.cloudListRequestGen;"),
            open_cloud.index("cloudListProc.running = true;"),
        )

        leave_cloud = _extract_js_function_body(mw, r"function\s+leaveCloud\s*\([^)]*\)\s*\{")
        self.assertIn("root.cloudListRequestGen++;", leave_cloud)

        cloud_list_proc = _extract_js_function_body(mw, r"Process\s*\{\s*id:\s*cloudListProc\b")
        self.assertIn("property int requestGen: 0", cloud_list_proc)
        self.assertLess(
            cloud_list_proc.index("if (cloudListProc.requestGen !== root.cloudListRequestGen) return;"),
            cloud_list_proc.index("root.isListingFolder = false;"),
        )

        disc_fn = _extract_js_function_body(mw, r"function\s+disconnectCloudAccount\s*\([^)]*\)\s*\{")
        self.assertIn("cloudDisconnectProc.activeAccount === acct", disc_fn)
        self.assertIn("root.cloudDisconnectQueue.indexOf(acct) >= 0", disc_fn)
        self.assertIn("root.disconnectNextCloudAccount()", disc_fn)

        next_fn = _extract_js_function_body(mw, r"function\s+disconnectNextCloudAccount\s*\([^)]*\)\s*\{")
        self.assertIn("root.refreshCloud();", next_fn)
        self.assertIn("cloudDisconnectProc.activeAccount = acct;", next_fn)

        disc_proc = _extract_js_function_body(mw, r"Process\s*\{\s*id:\s*cloudDisconnectProc\b")
        self.assertIn('property string activeAccount: ""', disc_proc)
        self.assertIn("root.disconnectNextCloudAccount();", disc_proc)

    def test_o20_center_workspace_folder_drop_uses_open_local_folder(self) -> None:
        cw = (QML_DIR / "CenterWorkspace.qml").read_text(encoding="utf-8")
        drop_handler = _extract_js_function_body(cw, r"onFolderDropped\s*:\s*function\s*\([^)]*\)\s*\{")
        self.assertIn("centerColumn.host.openLocalFolder(folderPath);", drop_handler)
        self.assertNotIn("scanLocalFolder(", drop_handler)

        mw = (QML_DIR / "MainWindow.qml").read_text(encoding="utf-8")
        open_local = _extract_js_function_body(mw, r"function\s+openLocalFolder\s*\([^)]*\)\s*\{")
        self.assertIn("root.leaveCloud();", open_local)
        self.assertIn("filmstripBar.isCatalogMode = false;", open_local)

    def test_d17_d18_zero_raw_file_url_concat_and_safe_watermark(self) -> None:
        for qml in sorted(QML_DIR.glob("*.qml")):
            txt = qml.read_text(encoding="utf-8")
            self.assertNotRegex(
                txt,
                r'"file://"\s*\+',
                f'Raw "file://" + concatenation must not exist in {qml.name}',
            )

        viewport = (QML_DIR / "Viewport.qml").read_text(encoding="utf-8")
        on_dropped = _extract_js_function_body(viewport, r"onDropped\s*:\s*function\s*\([^)]*\)\s*\{")
        self.assertIn("var path = Host.localPath(drop.urls[0]);", on_dropped)
        self.assertNotIn("decodeURIComponent", on_dropped)
        self.assertNotIn('"file://"', on_dropped)

        for name in ("WatermarkOverlay.qml", "Filmstrip.qml", "Viewport.qml", "Navigator.qml", "MainWindow.qml"):
            txt = (QML_DIR / name).read_text(encoding="utf-8")
            self.assertIn("import OmaStudio.Host", txt, f"{name} must import OmaStudio.Host")
            self.assertIn("Host.localFileUrl(", txt, f"{name} must call Host.localFileUrl()")

        wm = (QML_DIR / "WatermarkOverlay.qml").read_text(encoding="utf-8")
        logo_block = _extract_js_function_body(wm, r"Image\s*\{\s*id:\s*logoImage\b")
        self.assertIn("root.shown", logo_block)
        self.assertIn('source: logoImage.visible ? Host.localFileUrl(root.logoPath) : ""', logo_block)
        self.assertIn("sourceSize: Qt.size(512, 512)", logo_block)
        self.assertIn("asynchronous: true", logo_block)

    def test_d21_qml_micro_fixes(self) -> None:
        curve = (QML_DIR / "CurveEditor.qml").read_text(encoding="utf-8")
        tangents_fn = _extract_js_function_body(curve, r"function\s+tangents\s*\([^)]*\)\s*\{")
        value_at_fn = _extract_js_function_body(curve, r"function\s+valueAt\s*\([^)]*\)\s*\{")
        self.assertIn("dx > 1e-6", tangents_fn)
        self.assertIn("!(h > 1e-6)", value_at_fn)
        self.assertIn("isFinite(y)", value_at_fn)

        curve_res = _run_node(
            tangents_fn
            + "\n"
            + value_at_fn
            + "\n"
            + "const dup = [[0, 0], [0.5, 0.2], [0.5, 0.8], [1, 1]];\n"
            + "const mDup = tangents(dup);\n"
            + "const rev = [[0, 0], [0.6, 0.7], [0.4, 0.3], [1, 1]];\n"
            + "const mRev = tangents(rev);\n"
            + "console.log(JSON.stringify({\n"
            + "  mDupFinite: mDup.every(Number.isFinite),\n"
            + "  vDup: valueAt(dup, mDup, 0.5),\n"
            + "  vRev: valueAt(rev, mRev, 0.5),\n"
            + "  vNan: valueAt([[0, 0], [1, 1]], [NaN, NaN], 0.5)\n"
            + "}));\n"
        )
        self.assertTrue(curve_res["mDupFinite"])
        self.assertTrue(0.0 <= curve_res["vDup"] <= 1.0)
        self.assertTrue(0.0 <= curve_res["vRev"] <= 1.0)
        self.assertEqual(curve_res["vNan"], 0)

        main_qml = (QML_DIR / "Main.qml").read_text(encoding="utf-8")
        lut_match = re.search(r'case\s+"applyLut"\s*:(.*?)return\s+"OK";', main_qml, re.DOTALL)
        assert lut_match is not None
        lut_block = lut_match.group(1)
        self.assertIn("isFinite(rawLut)", lut_block)
        lut_res = _run_node(
            "function str(v) { return (v === undefined || v === null) ? '' : String(v); }\n"
            + "function testLut(a) {\n"
            + "  const mainWin = { requestRender() {} };\n"
            + lut_block
            + "\n  return mainWin.activeLutIntensity;\n"
            + "}\n"
            + "console.log(JSON.stringify({\n"
            + "  inf: testLut(['x', Infinity]),\n"
            + "  neg: testLut(['x', -0.5]),\n"
            + "  high: testLut(['x', 2.5]),\n"
            + "  empty: testLut(['x', '']),\n"
            + "  nan: testLut(['x', 'abc']),\n"
            + "  half: testLut(['x', 0.5]),\n"
            + "  zero: testLut(['x', 0])\n"
            + "}));\n"
        )
        self.assertEqual(lut_res, {"inf": 1, "neg": 0, "high": 1, "empty": 1, "nan": 1, "half": 0.5, "zero": 0})

        cloud = (QML_DIR / "CloudDialog.qml").read_text(encoding="utf-8")
        self.assertIn("visible: root.isSafeSignInUrl(root.signInUrl)", cloud)
        self.assertIn("onClicked: if (root.isSafeSignInUrl(root.signInUrl)) Qt.openUrlExternally(root.signInUrl)", cloud)
        safe_url_fn = _extract_js_function_body(cloud, r"function\s+isSafeSignInUrl\s*\([^)]*\)\s*\{")
        url_res = _run_node(
            safe_url_fn
            + "\nconsole.log(JSON.stringify({\n"
            + "  https: isSafeSignInUrl('https://github.com/login/device'),\n"
            + "  loopback: isSafeSignInUrl('http://127.0.0.1:53682/auth'),\n"
            + "  localhost: isSafeSignInUrl('http://localhost:8080/cb'),\n"
            + "  httpRemote: isSafeSignInUrl('http://evil.example/login'),\n"
            + "  userinfo: isSafeSignInUrl('https://user@github.com/'),\n"
            + "  backslash: isSafeSignInUrl('https://github.com\\\\@evil.com'),\n"
            + "  js: isSafeSignInUrl('javascript:alert(1)'),\n"
            + "  space: isSafeSignInUrl('https://github.com/a b')\n"
            + "}));\n"
        )
        self.assertEqual(
            url_res,
            {
                "https": True,
                "loopback": True,
                "localhost": True,
                "httpRemote": False,
                "userinfo": False,
                "backslash": False,
                "js": False,
                "space": False,
            },
        )

        ai = (QML_DIR / "AiAssistPanel.qml").read_text(encoding="utf-8")
        self.assertIn("(p.models || []).join(\", \")", ai)

        for path in list((REPO_ROOT / "app").rglob("*")) + list((REPO_ROOT / "tests" / "e2e").rglob("*.py")):
            if path.is_file() and path.suffix in (".qml", ".rs", ".py", ".h", ".cpp"):
                self.assertNotIn(
                    "currentRenderPath",
                    path.read_text(encoding="utf-8"),
                    f"Dead property currentRenderPath still referenced in {path}",
                )

        wm_cfg = (QML_DIR / "WatermarkConfig.qml").read_text(encoding="utf-8")
        self.assertNotIn("wl-paste", wm_cfg)
        self.assertIn("Host.clipboardTextBounded", wm_cfg)

    def test_d23_preview_py_full_6_type_ast_parity_and_runtime(self) -> None:
        # 1. Executable permission bit
        mode = PREVIEW_PY.stat().st_mode
        self.assertEqual(mode & 0o111, 0o111, "tools/i18n/preview.py must be executable (chmod +x)")

        # 2. Full 6-type AST parity against Rust cxx-qt bridges + C++ viewport_rhi_item.h
        py_classes = _extract_preview_py_classes(PREVIEW_PY)
        rust_sources = [
            REPO_ROOT / "app" / "src" / "host.rs",
            REPO_ROOT / "app" / "src" / "hyprland.rs",
            REPO_ROOT / "app" / "src" / "process.rs",
            REPO_ROOT / "app" / "src" / "watched_file.rs",
            REPO_ROOT / "app" / "src" / "history.rs",
        ]
        seen_types: set[str] = set()
        for rs_path in rust_sources:
            qml_name, is_singleton, props, sigs, invs = _extract_rust_qml_type(rs_path)
            seen_types.add(qml_name)
            self.assertIn(qml_name, py_classes, f"{qml_name} missing from preview.py")
            info = py_classes[qml_name]
            self.assertIn("QmlElement", info["decorators"], f"{qml_name} missing @QmlElement")
            if is_singleton:
                self.assertIn("QmlSingleton", info["decorators"], f"{qml_name} missing @QmlSingleton")
            self.assertEqual(props - info["properties"], set(), f"{qml_name} missing properties")
            self.assertEqual(sigs - info["signals"], set(), f"{qml_name} missing signals")
            self.assertEqual(invs - info["slots"], set(), f"{qml_name} missing slots")

        cpp_name, _cpp_base, cpp_props, cpp_sigs, cpp_invs = _extract_cpp_qml_type(
            REPO_ROOT / "app" / "cpp" / "viewport_rhi_item.h"
        )
        seen_types.add(cpp_name)
        self.assertIn(cpp_name, py_classes)
        rhi_info = py_classes[cpp_name]
        self.assertIn("QmlElement", rhi_info["decorators"])
        self.assertIn("QQuickItem", rhi_info["bases"], "OmaRhiViewport MUST inherit QQuickItem")
        self.assertEqual(cpp_props - rhi_info["properties"], set())
        self.assertEqual(cpp_sigs - rhi_info["signals"], set())
        self.assertEqual(cpp_invs - rhi_info["slots"], set())
        self.assertEqual(
            seen_types,
            {"Host", "HyprlandEvents", "Process", "WatchedFile", "HistoryController", "OmaRhiViewport"},
        )

        # Compatibility with tests/e2e/helpers.py::extract_python_class_qt_members
        helpers_src = (REPO_ROOT / "tests" / "e2e" / "helpers.py").read_text(encoding="utf-8")
        self.assertIn("def extract_python_class_qt_members", helpers_src)
        for cls_name in seen_types:
            self.assertIn(cls_name, py_classes)

        # 3. Live in-memory runtime execution with fake PySide6
        mod, scheduled = _load_preview_module_with_fake_pyside6()
        with tempfile.TemporaryDirectory(prefix="omastudio_m4_preview_") as td:
            tmp = Path(td)

            # WatchedFile: regular, oversize (1 MiB + 1), FIFO (non-blocking), dir, invalid UTF-8
            wf = mod.WatchedFile()
            reg = tmp / "ok.txt"
            reg.write_text("hello world", encoding="utf-8")
            wf._path = str(reg)
            wf.reload()
            self.assertEqual(wf.text, "hello world")
            self.assertEqual(len(wf.loaded.calls), 1)
            self.assertEqual(len(wf.loadFailed.calls), 0)

            big = tmp / "big.bin"
            big.write_bytes(b"a" * ((1 << 20) + 1))
            wf._path = str(big)
            wf.reload()
            self.assertEqual(len(wf.loadFailed.calls), 1)

            fifo = tmp / "fifo"
            os.mkfifo(fifo, 0o600)
            wf._path = str(fifo)
            wf.reload()
            self.assertEqual(len(wf.loadFailed.calls), 2)

            wf._path = str(tmp)
            wf.reload()
            self.assertEqual(len(wf.loadFailed.calls), 3)

            bad_utf8 = tmp / "bad.bin"
            bad_utf8.write_bytes(b"ok\xff\xfe!")
            wf._path = str(bad_utf8)
            wf.reload()
            self.assertIn("\ufffd", wf.text)
            self.assertEqual(len(wf.loaded.calls), 2)

            # Host: localFileUrl & saveScreenshot
            host = mod.Host()
            special = tmp / "pic #1?a=b%20c.png"
            special.write_bytes(b"png")
            url = host.localFileUrl(str(special))
            self.assertTrue(url.startswith("file:///"))
            self.assertIn("%23", url)
            self.assertIn("%3F", url)
            self.assertIn("%2520", url)
            self.assertEqual(host.localFileUrl(str(tmp)), "")
            self.assertEqual(host.localFileUrl("relative/pic.png"), "")
            self.assertEqual(host.localFileUrl(f"{tmp}/bad\x00.png"), "")
            self.assertEqual(host.localFileUrl(str(fifo)), "")
            self.assertFalse(host.saveScreenshot(str(special), None))

            # OmaRhiViewport
            vp = mod.OmaRhiViewport()
            self.assertFalse(vp.available)
            vp.presentFrame(1, 100, 100, 0)
            self.assertEqual(len(vp.dmaBufFailed.calls), 1)

            # Process generation cancellation on stop
            proc = mod.Process()
            proc.command = ["/bin/echo", "hi"]
            scheduled.clear()
            proc.running = True
            self.assertTrue(proc.running)
            self.assertEqual(len(scheduled), 1)
            proc.running = False
            scheduled[0]()  # stale singleShot must be ignored
            self.assertEqual(len(proc.finished.calls), 0)

            # main() rejects invalid language codes with exit code 2 BEFORE creating out dir
            out_dir = tmp / "should_not_exist"
            old_argv = sys.argv
            try:
                for bad_code in ("../evil", "bogus", ""):
                    sys.argv = ["preview.py", str(out_dir), bad_code]
                    err_buf = io.StringIO()
                    with redirect_stderr(err_buf):
                        rc = mod.main()
                    self.assertEqual(rc, 2, f"Expected exit 2 for invalid lang {bad_code!r}")
                    self.assertFalse(out_dir.exists(), f"out dir must not be created for invalid lang {bad_code!r}")
            finally:
                sys.argv = old_argv

        # 4. ruff & mypy clean checks on preview.py
        ruff = subprocess.run(
            ["ruff", "check", "--no-cache", str(PREVIEW_PY)],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(ruff.returncode, 0, f"ruff failed on preview.py:\n{ruff.stdout}\n{ruff.stderr}")

        mypy = subprocess.run(
            ["mypy", "--ignore-missing-imports", "--cache-dir=/dev/null", str(PREVIEW_PY)],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(mypy.returncode, 0, f"mypy failed on preview.py:\n{mypy.stdout}\n{mypy.stderr}")

    def test_m6a05_viewport_rhi_pipeline_early_return_handles_resync_gen(self) -> None:
        cpp_src = (REPO_ROOT / "app" / "cpp" / "viewport_rhi_item.cpp").read_text(encoding="utf-8")
        early_return = _extract_js_function_body(
            cpp_src,
            r"if\s*\(\s*!m_rhi\s*\|\|\s*!m_pipeline\s*\|\|\s*!m_srb\s*\|\|\s*!m_ubo\s*\)\s*\{",
        )
        self.assertIn("if (m_pendingGen > 0)", early_return)
        self.assertIn("} else if (m_resyncGen > 0) {", early_return)
        self.assertIn("const qint64 resyncGen = m_resyncGen;", early_return)
        self.assertIn("m_resyncGen = 0;", early_return)
        self.assertIn("postImportResult(resyncGen, false, 0, 0, 0);", early_return)

    def test_ai_provider_choice_preserved_and_cloud_switch_confirmed(self) -> None:
        ai = (QML_DIR / "AiAssistPanel.qml").read_text(encoding="utf-8")
        chat = (QML_DIR / "AiChatPanel.qml").read_text(encoding="utf-8")
        modals = (QML_DIR / "ModalHost.qml").read_text(encoding="utf-8")
        mw = (QML_DIR / "MainWindow.qml").read_text(encoding="utf-8")
        shortcuts = (QML_DIR / "ShortcutRouter.qml").read_text(encoding="utf-8")

        # Structural wiring checks across QML components
        self.assertNotIn('setupProc.action = "follow"', ai)
        self.assertNotIn('[root.enginePath, "ai", "use", "--", "omarchy"]', ai)
        self.assertIn("root.assistant.requestChatEdit(text);", chat)
        self.assertIn("function onChatEditConfirmed(prompt)", chat)
        self.assertIn("showCloudAiConfirm", modals)
        self.assertIn("modals.host.aiAssist.cancelCloudEdit()", modals)
        self.assertIn("modals.host.aiAssist.confirmCloudEdit()", modals)
        self.assertIn("root.aiAssist.cloudConfirmVisible", mw)
        self.assertIn("router.host.aiAssist.cancelCloudEdit()", shortcuts)

        # Extract live JS functions from AiAssistPanel.qml and exercise all transition paths in Node.js
        fn_names = [
            "isCloudAgent",
            "hasExplicitProvider",
            "isFollowingOmarchy",
            "needsCloudConfirmation",
            "autoProviderId",
            "currentEditTarget",
            "startEdit",
            "runEdit",
            "requestChatEdit",
            "cancelCloudEdit",
            "confirmCloudEdit",
            "syncLocalOmarchyBaseline",
            "followOrNotifyOmarchyAgent",
            "agentChanged",
            "agentLabel",
        ]
        extracted = "\n".join(
            _extract_js_function_body(ai, rf"function\s+{name}\s*\([^)]*\)\s*\{{")
            for name in fn_names
        )
        node_script = (
            "function qsTr(s) { return { arg(x) { return s.replace('%1', String(x)); }, toString() { return s; } }; }\n"
            + "function makeHarness(initialChoice, initialAgent, choiceLoaded = true) {\n"
            + "  const promptInput = { text: '' };\n"
            + "  const editProc = { running: false, command: null, targetPhotoPath: '', recipeJson: '' };\n"
            + "  const setupProc = { running: false, action: '', silent: false, command: null, pendingPrompt: '', pendingSource: '', pendingAgent: '' };\n"
            + "  const listProc = { running: false };\n"
            + "  const log = { setupCalls: [], editCalls: [], notifications: [], chatConfirmed: [], refreshes: 0 };\n"
            + "  const root = {\n"
            + "    enginePath: '/usr/bin/omastudio-engine',\n"
            + "    activePhotoPath: '/photos/img.raf',\n"
            + "    recipeProvider: () => ({ exposure: 0 }),\n"
            + "    providers: [{ id: 'omarchy', ready: true, local: true }, { id: 'omarchy-local', ready: true, local: true }],\n"
            + "    choice: initialChoice,\n"
            + "    choiceLoaded,\n"
            + "    omarchyAgent: initialAgent,\n"
            + "    agentSeen: initialAgent !== '',\n"
            + "    pendingLocalAgentFollow: false,\n"
            + "    cloudConfirmAgent: '',\n"
            + "    confirmedCloudAgent: '',\n"
            + "    pendingTransitionCloudAgent: '',\n"
            + "    cloudConfirmVisible: false,\n"
            + "    pendingEditPrompt: '',\n"
            + "    pendingEditSource: '',\n"
            + "    pendingConfirmAgent: '',\n"
            + "    omarchyLocalReady: true,\n"
            + "    explanation: '',\n"
            + "    get omarchyAgentUsable() { return this.omarchyAgent === 'claude' || this.omarchyAgent === 'codex' || (this.omarchyAgent === 'local' && this.omarchyLocalReady); },\n"
            + "    refresh() { log.refreshes++; },\n"
            + "    notify(text, isError) { log.notifications.push({ text: String(text), isError: !!isError }); },\n"
            + "    chatEditConfirmed(p) { log.chatConfirmed.push(p); },\n"
            + "  };\n"
            + "  Object.defineProperty(editProc, 'running', {\n"
            + "    get() { return this._r || false; },\n"
            + "    set(v) { this._r = v; if (v) log.editCalls.push(this.command.slice()); }\n"
            + "  });\n"
            + "  Object.defineProperty(setupProc, 'running', {\n"
            + "    get() { return this._r || false; },\n"
            + "    set(v) { this._r = v; if (v) log.setupCalls.push({ action: this.action, command: this.command.slice() }); }\n"
            + "  });\n"
            + extracted
            + "\n"
            + "  for (const name of "
            + repr(fn_names)
            + ") { root[name] = eval(name); }\n"
            + "  return { root, promptInput, editProc, setupProc, log };\n"
            + "}\n"
            + "// 1. Explicit local provider (omarchy-local, ollama, lmstudio) is NEVER replaced by claude/codex\n"
            + "const explicitResults = {};\n"
            + "for (const prov of ['omarchy-local', 'ollama', 'lmstudio']) {\n"
            + "  const h = makeHarness({ provider: prov, model: 'qwen' }, 'local');\n"
            + "  h.root.agentChanged('claude');\n"
            + "  h.promptInput.text = 'warmer';\n"
            + "  h.root.runEdit();\n"
            + "  explicitResults[prov] = {\n"
            + "    providerAfter: h.root.choice.provider,\n"
            + "    setupCalls: h.log.setupCalls,\n"
            + "    confirmVisible: h.root.cloudConfirmVisible,\n"
            + "    editCmd: h.log.editCalls[0],\n"
            + "  };\n"
            + "}\n"
            + "// 2. Followed omarchy default transitioning local -> claude blocks Edit until confirmed\n"
            + "const h2 = makeHarness({ provider: 'omarchy', model: 'local' }, 'local');\n"
            + "h2.root.agentChanged('claude');\n"
            + "h2.promptInput.text = 'moody sunset';\n"
            + "h2.root.runEdit();\n"
            + "const blockedBeforeConfirm = { visible: h2.root.cloudConfirmVisible, edits: h2.log.editCalls.length, agent: h2.root.pendingConfirmAgent };\n"
            + "h2.root.cancelCloudEdit();\n"
            + "const afterCancel = { visible: h2.root.cloudConfirmVisible, edits: h2.log.editCalls.length, stillNeeds: h2.root.needsCloudConfirmation() };\n"
            + "h2.root.runEdit();\n"
            + "h2.root.confirmCloudEdit();\n"
            + "const afterConfirm = { visible: h2.root.cloudConfirmVisible, setupCalls: h2.log.setupCalls, confirmed: h2.root.confirmedCloudAgent };\n"
            + "// 2b. Switching claude -> codex AFTER first confirmation requires re-confirmation\n"
            + "h2.root.choice = { provider: 'omarchy', model: 'claude' };\n"
            + "h2.root.agentChanged('codex');\n"
            + "h2.root.runEdit();\n"
            + "const afterCloudSwap = { visible: h2.root.cloudConfirmVisible, agent: h2.root.pendingConfirmAgent, needs: h2.root.needsCloudConfirmation() };\n"
            + "// 3. Chat send is gated before committing chat bubble\n"
            + "const h3 = makeHarness({ provider: 'omarchy', model: 'local' }, 'local');\n"
            + "h3.root.agentChanged('codex');\n"
            + "h3.root.requestChatEdit('lift shadows');\n"
            + "const chatBlocked = { visible: h3.root.cloudConfirmVisible, chatConfirmed: h3.log.chatConfirmed.length, edits: h3.log.editCalls.length };\n"
            + "// 4. Offline restart local -> codex and claude -> codex both require confirmation immediately\n"
            + "const h4 = makeHarness({ provider: 'omarchy', model: 'local' }, '');\n"
            + "h4.root.agentChanged('codex');\n"
            + "const coldStartNeeds = h4.root.needsCloudConfirmation();\n"
            + "const h4b = makeHarness({ provider: 'omarchy', model: 'claude' }, '');\n"
            + "h4b.root.agentChanged('codex');\n"
            + "const coldCloudSwapNeeds = h4b.root.needsCloudConfirmation();\n"
            + "// 5. Automatic mode (unset choice) local -> claude gates Edit and binds --provider omarchy --model claude on confirm\n"
            + "const h5 = makeHarness({}, 'local');\n"
            + "h5.root.agentChanged('claude');\n"
            + "h5.promptInput.text = 'bright';\n"
            + "h5.root.runEdit();\n"
            + "const autoMode = { setupCalls: h5.log.setupCalls.length, visible: h5.root.cloudConfirmVisible, edits: h5.log.editCalls.length };\n"
            + "h5.root.confirmCloudEdit();\n"
            + "const autoConfirmEditCmd = h5.log.editCalls[0];\n"
            + "// 6. Reverting to local cancels an open confirmation modal and clears gate\n"
            + "const h6 = makeHarness({}, 'local');\n"
            + "h6.root.agentChanged('claude');\n"
            + "h6.root.runEdit();\n"
            + "h6.root.agentChanged('local');\n"
            + "const afterRevertLocal = { visible: h6.root.cloudConfirmVisible, needs: h6.root.needsCloudConfirmation() };\n"
            + "console.log(JSON.stringify({ explicitResults, blockedBeforeConfirm, afterCancel, afterConfirm, afterCloudSwap, chatBlocked, coldStartNeeds, coldCloudSwapNeeds, autoMode, autoConfirmEditCmd, afterRevertLocal }));\n"
        )
        res = _run_node(node_script)
        for prov in ("omarchy-local", "ollama", "lmstudio"):
            self.assertEqual(res["explicitResults"][prov]["providerAfter"], prov)
            self.assertEqual(res["explicitResults"][prov]["setupCalls"], [])
            self.assertFalse(res["explicitResults"][prov]["confirmVisible"])
            self.assertEqual(
                res["explicitResults"][prov]["editCmd"],
                ["/usr/bin/omastudio-engine", "ai", "edit", "--provider", prov, "--prompt", "warmer", "--recipe", "-", "--", "/photos/img.raf"],
            )

        self.assertEqual(res["blockedBeforeConfirm"], {"visible": True, "edits": 0, "agent": "claude"})
        self.assertEqual(res["afterCancel"], {"visible": False, "edits": 0, "stillNeeds": True})
        self.assertFalse(res["afterConfirm"]["visible"])
        self.assertEqual(res["afterConfirm"]["confirmed"], "claude")
        self.assertEqual(
            res["afterConfirm"]["setupCalls"],
            [{"action": "confirm-cloud", "command": ["/usr/bin/omastudio-engine", "ai", "use", "--", "omarchy", "claude"]}],
        )
        self.assertEqual(res["afterCloudSwap"], {"visible": True, "agent": "codex", "needs": True})
        self.assertEqual(res["chatBlocked"], {"visible": True, "chatConfirmed": 0, "edits": 0})
        self.assertTrue(res["coldStartNeeds"])
        self.assertTrue(res["coldCloudSwapNeeds"])
        self.assertEqual(res["autoMode"], {"setupCalls": 0, "visible": True, "edits": 0})
        self.assertEqual(
            res["autoConfirmEditCmd"],
            ["/usr/bin/omastudio-engine", "ai", "edit", "--provider", "omarchy", "--model", "claude", "--prompt", "bright", "--recipe", "-", "--", "/photos/img.raf"],
        )
        self.assertEqual(res["afterRevertLocal"], {"visible": False, "needs": False})
        self.assertIn('root.startEdit("omarchy", pAgent);', ai)
        self.assertIn('root.startEdit("omarchy", agent);', ai)

    def test_theme_adaptation_controls_icons_and_live_reload(self) -> None:
        theme_src = (QML_DIR / "Theme.qml").read_text(encoding="utf-8")
        # 1. Theme.qml watches icons.revision and reloads shell.toml + Hyprland on live theme switch
        self.assertIn("property string iconRevision:", theme_src)
        self.assertIn('joinPath(root.omarchyStateDir, "/icons/omastudio.svg")', theme_src)
        self.assertIn('joinPath(root.omarchyStateDir, "/icons.revision")', theme_src)
        theme_name_block = _extract_js_function_body(theme_src, r"property\s+WatchedFile\s+themeNameFile\s*:\s*WatchedFile\s*\{")
        self.assertIn("root.colorsFile.reload();", theme_name_block)
        self.assertIn("root.shellToml.reload();", theme_name_block)
        self.assertIn("root.iconsRevisionFile.reload();", theme_name_block)
        self.assertIn("root.refreshHyprland();", theme_name_block)
        reload_block = _extract_js_function_body(theme_src, r"function\s+reloadTheme\s*\(\)\s*\{")
        self.assertIn("root.iconsRevisionFile.reload();", reload_block)

        # 2. Live Node execution of Theme.qml::loadColors(raw):
        #    - auto-detects light/dark when `mode` is omitted
        #    - honors legacy Omarchy 4.6 aliases (dark_bg, lighter_bg, bright_fg, light_fg, dark_fg)
        #    - harmonizes accentHover with accent instead of jumping to bright_cyan
        load_fn = _extract_js_function_body(theme_src, r"function\s+loadColors\s*\(raw\)\s*\{")
        lum_fn = _extract_js_function_body(theme_src, r"function\s+luminance\s*\(c\)\s*\{")
        node_script = (
            "function parseHex(c) {\n"
            "  if (typeof c === 'object' && c !== null) return c;\n"
            "  const m = String(c).match(/^#([0-9a-f]{6})$/i);\n"
            "  if (!m) return { r: 0, g: 0, b: 0, a: 1, tag: String(c) };\n"
            "  const n = parseInt(m[1], 16);\n"
            "  return { r: ((n >> 16) & 255) / 255, g: ((n >> 8) & 255) / 255, b: (n & 255) / 255, a: 1, tag: String(c) };\n"
            "}\n"
            "const Qt = {\n"
            "  lighter(c, f) { const k = parseHex(c); return f === 1.0 ? k : { op: 'lighter', base: k.tag, f }; },\n"
            "  darker(c, f) { const k = parseHex(c); return { op: 'darker', base: k.tag, f }; },\n"
            "  rgba(r, g, b, a) { return { r, g, b, a }; }\n"
            "};\n"
            "function runLoad(raw) {\n"
            "  let lastLoadedRaw = '';\n"
            "  const root = { ensureContrast() {} };\n"
            + lum_fn
            + "\n  root.luminance = luminance;\n"
            + load_fn
            + "\n  loadColors(raw);\n  return root;\n}\n"
            "const lightNoMode = runLoad('background = \"#eff1f5\"\\nforeground = \"#4c4f69\"\\naccent = \"#1e66f5\"\\nbright_cyan = \"#04a5e5\"\\ndark_bg = \"#dce0e8\"\\nlighter_bg = \"#ffffff\"\\nbright_fg = \"#33364d\"\\nlight_fg = \"#5c5f77\"\\ndark_fg = \"#6c6f85\"\\n');\n"
            "const darkNoMode = runLoad('background = \"#1d2021\"\\nforeground = \"#ebdbb2\"\\naccent = \"#d79921\"\\nbright_cyan = \"#8ec07c\"\\ndarker_bg = \"#141617\"\\n');\n"
            "console.log(JSON.stringify({ lightNoMode, darkNoMode }));\n"
        )
        res = _run_node(node_script)
        self.assertFalse(res["lightNoMode"]["isDarkTheme"])
        self.assertEqual(res["lightNoMode"]["bgDark"], "#dce0e8")
        self.assertEqual(res["lightNoMode"]["bgSurface"], "#ffffff")
        self.assertEqual(res["lightNoMode"]["textMain"], "#33364d")
        self.assertEqual(res["lightNoMode"]["textMuted"], "#5c5f77")
        self.assertEqual(res["lightNoMode"]["textDim"], "#6c6f85")
        self.assertEqual(res["lightNoMode"]["accentHover"], {"op": "darker", "base": "#1e66f5", "f": 1.12})

        self.assertTrue(res["darkNoMode"]["isDarkTheme"])
        self.assertEqual(res["darkNoMode"]["bgDark"], "#141617")
        self.assertEqual(res["darkNoMode"]["accentHover"], {"op": "lighter", "base": "#d79921", "f": 1.15})

        # 3. AboutDialog uses live themed Omarchy icon (with fallback) instead of hardcoded static icon.svg
        about_src = (QML_DIR / "AboutDialog.qml").read_text(encoding="utf-8")
        self.assertNotIn('source: "icon.svg"', about_src)
        self.assertIn("Host.localFileUrl(Theme.themedAppIconPath)", about_src)
        self.assertIn("Theme.iconRevision", about_src)
        self.assertIn("cache: false", about_src)
        self.assertIn("Theme.onColor(okMouse.containsMouse ? Theme.accentHover : Theme.accent)", about_src)

        # 4. Global ToolTip background + font follow Theme tokens while keeping plain-text lock
        mw_src = (QML_DIR / "MainWindow.qml").read_text(encoding="utf-8")
        self.assertIn("id: themedTooltipBg", mw_src)
        self.assertIn("color: Theme.tooltipBg", mw_src)
        self.assertIn("border.color: Theme.tooltipBorder", mw_src)
        self.assertIn("tt.background = themedTooltipBg;", mw_src)
        self.assertIn("root.syncTooltipFont();", mw_src)

        # 5. All scrollbars across the app use OmaScrollBar (zero bare Qt Basic ScrollBar {})
        self.assertTrue((QML_DIR / "OmaScrollBar.qml").is_file())
        self.assertIn("OmaScrollBar 1.0 OmaScrollBar.qml", (QML_DIR / "qmldir").read_text(encoding="utf-8"))
        for name in (
            "LeftInspector.qml",
            "RightInspector.qml",
            "LanguageMenu.qml",
            "FilmSimulationPanel.qml",
            "CloudDialog.qml",
            "ExportDialog.qml",
            "AiChatPanel.qml",
        ):
            src = (QML_DIR / name).read_text(encoding="utf-8")
            self.assertIn("OmaScrollBar", src, f"{name} must use themed OmaScrollBar")
            self.assertNotRegex(src, r"ScrollBar\.vertical\s*:\s*ScrollBar\s*\{", f"Bare ScrollBar in {name}")

        # 6. Selection highlight, switch/toggle/CTA contrast, light-theme canvases, and motion consistency
        for name in ("BoundedTextInput.qml", "AiAssistPanel.qml", "CloudDialog.qml"):
            src = (QML_DIR / name).read_text(encoding="utf-8")
            self.assertIn("selectionColor: Theme.withAlpha(Theme.accent, Theme.selectionAlpha)", src, name)
            self.assertIn("selectedTextColor: Theme.textMain", src, name)

        sw_src = (QML_DIR / "CustomSwitch.qml").read_text(encoding="utf-8")
        self.assertNotIn('thumbColor: "#ffffff"', sw_src)
        self.assertIn("Theme.onColor(root.activeColor)", sw_src)

        self.assertIn("Theme.onColor(Theme.accentCyan)", (QML_DIR / "LayersPanel.qml").read_text(encoding="utf-8"))
        self.assertIn("Theme.onColor(root.aiBadgeColor)", (QML_DIR / "TopBar.qml").read_text(encoding="utf-8"))
        self.assertIn("color: Theme.urgent", (QML_DIR / "RightInspector.qml").read_text(encoding="utf-8"))
        self.assertIn("color: Theme.popupBg", (QML_DIR / "ToastBanner.qml").read_text(encoding="utf-8"))

        filmstrip_src = (QML_DIR / "Filmstrip.qml").read_text(encoding="utf-8")
        self.assertNotIn("duration: 1000", filmstrip_src)
        self.assertIn("duration: Theme.duration(1000)", filmstrip_src)
        self.assertIn("color: Theme.onColor(Theme.urgent)", filmstrip_src)

        fs_src = (QML_DIR / "FilmSimulationPanel.qml").read_text(encoding="utf-8")
        self.assertNotRegex(fs_src, r'"color"\s*:\s*"#[0-9a-fA-F]{6}"')

        cw_src = (QML_DIR / "ColorWheel.qml").read_text(encoding="utf-8")
        self.assertIn("radius: Theme.r(9)", cw_src)
        self.assertIn("color: Theme.onColor(Theme.bgCard)", cw_src)
        self.assertIn("function onTextMainChanged()", cw_src)

        ce_src = (QML_DIR / "CurveEditor.qml").read_text(encoding="utf-8")
        self.assertIn("Theme.isDarkTheme", ce_src)
        self.assertIn("target: Theme", ce_src)

        sv_src = (QML_DIR / "ScopesView.qml").read_text(encoding="utf-8")
        self.assertIn('dark ? "screen" : "source-over"', sv_src)
        self.assertIn("Theme.onColor(Theme.shadowClip)", sv_src)
        self.assertIn("Theme.onColor(Theme.highlightClip)", sv_src)
        self.assertIn("function onIsDarkThemeChanged()", sv_src)

        sb_src = (QML_DIR / "OmaScrollBar.qml").read_text(encoding="utf-8")
        self.assertIn("control.size < 1.0", sb_src)
        self.assertIn("leftScroll.mirrored ? 0 : leftScroll.width - width", (QML_DIR / "LeftInspector.qml").read_text(encoding="utf-8"))
        self.assertIn("adjustScroll.mirrored ? 0 : adjustScroll.width - width", (QML_DIR / "RightInspector.qml").read_text(encoding="utf-8"))
        vp_src = (QML_DIR / "Viewport.qml").read_text(encoding="utf-8")
        self.assertIn("Theme.onColor(root.surroundColor)", vp_src)


if __name__ == "__main__":
    unittest.main()
