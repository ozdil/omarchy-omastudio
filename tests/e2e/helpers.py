"""Shared opaque-box E2E test helpers, sandboxes, mocks, and validators.

Zero external pip dependencies — Python 3 standard library ONLY.
All generated stub/shim scripts use `#!/usr/bin/python3` so they execute cleanly
under `/usr/bin/env -i` without pyenv shim failures.
"""

from __future__ import annotations

import ast
import dataclasses
import http.server
import json
import math
import os
import platform
import re
import shlex
import shutil
import signal
import socketserver
import stat
import struct
import subprocess
import tempfile
import threading
import xml.etree.ElementTree as ET
import zlib
from pathlib import Path
from typing import Any, Callable

REPO_ROOT = Path(__file__).resolve().parents[2]
QM_MAGIC = bytes.fromhex("3cb86418caef9c95cd211cbf60a1bddd")

# ---------------------------------------------------------------------------
# Test registration
# ---------------------------------------------------------------------------


@dataclasses.dataclass(frozen=True)
class TestCase:
    id: str
    tier: int
    area: str
    features: tuple[str, ...]
    description: str
    fn: Callable[[], None]


_REGISTRY: list[TestCase] = []
_ENGINE_BIN_OVERRIDE: str | None = None


def set_engine_bin_override(path: str | None) -> None:
    global _ENGINE_BIN_OVERRIDE
    _ENGINE_BIN_OVERRIDE = path


def e2e_test(
    *,
    tier: int,
    area: str,
    features: tuple[str, ...] | list[str],
    desc: str,
) -> Callable[[Callable[[], None]], Callable[[], None]]:
    """Register an opaque-box E2E test function in the tier registry."""

    def decorator(fn: Callable[[], None]) -> Callable[[], None]:
        tc = TestCase(
            id=fn.__name__,
            tier=tier,
            area=area,
            features=tuple(features),
            description=desc,
            fn=fn,
        )
        _REGISTRY.append(tc)
        return fn

    return decorator


def registered_tests(tier: int | None = None) -> list[TestCase]:
    if tier is None:
        return list(_REGISTRY)
    return [t for t in _REGISTRY if t.tier == tier]


# ---------------------------------------------------------------------------
# Canonical Omarchy v4.6.0-rc2 specification tables
# ---------------------------------------------------------------------------

UPSTREAM_OMARCHY_PLATFORMS = frozenset({
    "x86",
    "aarch64",
    "aarch64-apple",
    "aarch64-qualcomm",
    "aarch64-n1x",
    "aarch64-gb10",
})

ENGINE_PLATFORMS = frozenset({
    "x86_64",
    "aarch64",
    "aarch64-apple",
    "aarch64-qualcomm-x1",
    "aarch64-qualcomm-x2",
    "aarch64-qualcomm",
    "aarch64-n1x",
    "aarch64-gb10",
})

OMARCHY_TO_QT_MAP: dict[str, str] = {
    "ar": "ar",
    "bg": "bg",
    "bn": "bn",
    "ca": "ca",
    "cs": "cs",
    "da": "da",
    "de": "de",
    "el": "el",
    "en": "en",
    "es-MX": "es",
    "et": "et",
    "fa": "fa",
    "fi": "fi",
    "fil": "fil",
    "fr": "fr",
    "ga": "ga",
    "he": "he",
    "hi": "hi",
    "hr": "hr",
    "hu": "hu",
    "id": "id",
    "is": "is",
    "it": "it",
    "ja": "ja",
    "ko": "ko",
    "lt": "lt",
    "lv": "lv",
    "ms": "ms",
    "nl": "nl",
    "no": "nb",
    "pl": "pl",
    "pt": "pt",
    "pt-BR": "pt_BR",
    "ro": "ro",
    "ru": "ru",
    "si": "si",
    "sk": "sk",
    "sl": "sl",
    "sr": "sr",
    "sv": "sv",
    "sw": "sw",
    "ta": "ta",
    "th": "th",
    "tr": "tr",
    "uk": "uk",
    "ur": "ur",
    "uz": "uz",
    "vi": "vi",
    "zh-CN": "zh_CN",
    "zh-TW": "zh_TW",
}

OMARCHY_50_LOCALES: frozenset[str] = frozenset(OMARCHY_TO_QT_MAP.keys())
QT_50_LOCALES: frozenset[str] = frozenset(OMARCHY_TO_QT_MAP.values())
NEW_20_QT_LOCALES: frozenset[str] = frozenset({
    "bg", "bn", "ca", "et", "fil", "ga", "hr", "is", "lt", "lv",
    "ms", "pt", "si", "sk", "sl", "sr", "sw", "ta", "ur", "uz",
})
RTL_LOCALES: frozenset[str] = frozenset({"ar", "fa", "he", "ur"})

# Exact Qt6 plural form cardinality per Qt locale code (ga allows {3, 5} for Qt 6.4 vs CLDR)
QT6_PLURAL_COUNTS: dict[str, set[int]] = {
    "ar": {6},
    "bg": {2},
    "bn": {2},
    "ca": {2},
    "cs": {3},
    "da": {2},
    "de": {2},
    "el": {2},
    "en": {2},
    "es": {2},
    "et": {2},
    "fa": {1},
    "fi": {2},
    "fil": {2},
    "fr": {2},
    "ga": {3, 5},
    "he": {2},
    "hi": {2},
    "hr": {3},
    "hu": {1},
    "id": {1},
    "is": {2},
    "it": {2},
    "ja": {1},
    "ko": {1},
    "lt": {3},
    "lv": {3},
    "ms": {1},
    "nb": {2},
    "nl": {2},
    "pl": {3},
    "pt": {2},
    "pt_BR": {2},
    "ro": {3},
    "ru": {3},
    "si": {2},
    "sk": {3},
    "sl": {4},
    "sr": {3},
    "sv": {2},
    "sw": {2},
    "ta": {2},
    "th": {1},
    "tr": {1},
    "uk": {3},
    "ur": {2},
    "uz": {2},
    "vi": {1},
    "zh_CN": {1},
    "zh_TW": {1},
}

EXPECTED_CHECK_PY_SCRIPTS: dict[str, str] = {
    "ar": r"[\u0600-\u06FF]",
    "bg": r"[\u0400-\u04FF]",
    "bn": r"[\u0980-\u09FF]",
    "el": r"[\u0370-\u03FF]",
    "fa": r"[\u0600-\u06FF]",
    "he": r"[\u0590-\u05FF]",
    "hi": r"[\u0900-\u097F]",
    "ja": r"[\u3040-\u30FF\u4E00-\u9FFF]",
    "ko": r"[\uAC00-\uD7AF]",
    "ru": r"[\u0400-\u04FF]",
    "si": r"[\u0D80-\u0DFF]",
    "sr": r"[\u0400-\u04FF]",
    "ta": r"[\u0B80-\u0BFF]",
    "th": r"[\u0E00-\u0E7F]",
    "uk": r"[\u0400-\u04FF]",
    "ur": r"[\u0600-\u06FF]",
    "zh_CN": r"[\u4E00-\u9FFF]",
    "zh_TW": r"[\u4E00-\u9FFF]",
}

NEW_6_NON_LATIN_SCRIPTS: dict[str, str] = {
    "bg": r"[\u0400-\u04FF]",
    "bn": r"[\u0980-\u09FF]",
    "si": r"[\u0D80-\u0DFF]",
    "sr": r"[\u0400-\u04FF]",
    "ta": r"[\u0B80-\u0BFF]",
    "ur": r"[\u0600-\u06FF]",
}

PAPERCRAFT_TOKENS: tuple[str, ...] = (
    "icon_main",
    "icon_main_end",
    "icon_mark",
    "icon_paper",
    "icon_body",
    "icon_edge",
    "icon_ink",
    "icon_shadow",
    "icon_contrast",
    "icon_red",
    "icon_orange",
)

PAPERCRAFT_PALETTES: dict[str, dict[str, str]] = {
    "tokyo_night_dark": {
        "icon_main": "#7aa2f7",
        "icon_main_end": "#91b0f6",
        "icon_mark": "#bb9af7",
        "icon_paper": "#c0caf5",
        "icon_body": "#1a1b26",
        "icon_edge": "#414868",
        "icon_ink": "#565f89",
        "icon_shadow": "#0f1017",
        "icon_contrast": "#0f1017",
        "icon_red": "#f7768e",
        "icon_orange": "#ff9e64",
    },
    "catppuccin_latte_light": {
        "icon_main": "#1e66f5",
        "icon_main_end": "#5c8cf4",
        "icon_mark": "#8839ef",
        "icon_paper": "#eff1f5",
        "icon_body": "#dce0e8",
        "icon_edge": "#9ca0b0",
        "icon_ink": "#6c6f85",
        "icon_shadow": "#acb0be",
        "icon_contrast": "#4c4f69",
        "icon_red": "#d20f39",
        "icon_orange": "#fe640b",
    },
}

# ---------------------------------------------------------------------------
# Tool / binary discovery helpers
# ---------------------------------------------------------------------------


def resolve_engine_bin(override: str | None = None) -> Path:
    explicit_source: str | None = None
    explicit_val: str | None = None
    if override is not None:
        explicit_source = "override"
        explicit_val = override
    elif _ENGINE_BIN_OVERRIDE is not None:
        explicit_source = "--engine-bin"
        explicit_val = _ENGINE_BIN_OVERRIDE
    else:
        env_bin = os.environ.get("OMASTUDIO_ENGINE_BIN")
        if env_bin is not None and env_bin != "":
            explicit_source = "OMASTUDIO_ENGINE_BIN"
            explicit_val = env_bin

    if explicit_val is not None:
        cand = Path(explicit_val)
        if explicit_val.strip() and cand.is_file() and os.access(cand, os.X_OK):
            return cand.resolve()
        raise AssertionError(
            f"Explicit omastudio-engine override ({explicit_source}={explicit_val!r}) "
            f"not found or not executable"
        )

    candidates = [
        REPO_ROOT / "target" / "debug" / "omastudio-engine",
        REPO_ROOT / "target" / "release" / "omastudio-engine",
    ]
    for cand in candidates:
        if cand.is_file() and os.access(cand, os.X_OK):
            return cand.resolve()
    raise AssertionError(
        "omastudio-engine binary not found or not executable; checked: "
        + ", ".join(str(c) for c in candidates)
    )


def detect_lavapipe_icd() -> Path:
    arch = platform.machine()
    candidates = [
        Path("/usr/share/vulkan/icd.d/lvp_icd.json"),
        Path(f"/usr/share/vulkan/icd.d/lvp_icd.{arch}.json"),
    ]
    for cand in candidates:
        if cand.is_file():
            return cand
    raise AssertionError(
        "Mesa Lavapipe Vulkan ICD not found; checked: "
        + ", ".join(str(c) for c in candidates)
    )


def find_lrelease() -> Path:
    env_lr = os.environ.get("LRELEASE")
    if env_lr and Path(env_lr).is_file() and os.access(env_lr, os.X_OK):
        return Path(env_lr)
    direct = Path("/usr/lib/qt6/bin/lrelease")
    if direct.is_file() and os.access(direct, os.X_OK):
        return direct
    for qmake in ("qmake6", "qmake"):
        qm = shutil.which(qmake)
        if qm:
            for prop in ("QT_HOST_BINS", "QT_HOST_LIBEXECS", "QT_INSTALL_BINS"):
                try:
                    out = subprocess.check_output(
                        [qm, "-query", prop], text=True, stderr=subprocess.DEVNULL, timeout=5
                    ).strip()
                except Exception:
                    continue
                if out:
                    cand = Path(out) / "lrelease"
                    if cand.is_file() and os.access(cand, os.X_OK):
                        return cand
    for name in ("lrelease-qt6", "lrelease6", "lrelease"):
        found = shutil.which(name)
        if found:
            return Path(found)
    raise AssertionError("Qt6 lrelease tool not found on host")


# ---------------------------------------------------------------------------
# Isolated environment & omastudio-engine CLI runner
# ---------------------------------------------------------------------------


def base_isolated_env(
    home: Path,
    *,
    xdg_config: Path | None = None,
    xdg_state: Path | None = None,
    xdg_cache: Path | None = None,
    xdg_data: Path | None = None,
    xdg_runtime: Path | None = None,
    extra: dict[str, str | None] | None = None,
) -> dict[str, str]:
    """Build a minimal isolated env free of host API keys, D-Bus, and Omarchy overrides."""
    env: dict[str, str] = {
        "PATH": "/usr/bin:/bin",
        "HOME": str(home),
        "USER": os.environ.get("USER", "omastudio_e2e"),
        "LANG": "C.UTF-8",
        "LC_ALL": "C.UTF-8",
        "XDG_CONFIG_HOME": str(xdg_config or (home / ".config")),
        "XDG_STATE_HOME": str(xdg_state or (home / ".local" / "state")),
        "XDG_CACHE_HOME": str(xdg_cache or (home / ".cache")),
        "XDG_DATA_HOME": str(xdg_data or (home / ".local" / "share")),
        "XDG_RUNTIME_DIR": str(xdg_runtime or (home / ".runtime")),
    }
    if extra:
        for k, v in extra.items():
            if v is None:
                env.pop(k, None)
            else:
                env[k] = v
    return env


def _run_with_pg_timeout(
    cmd: list[str],
    *,
    cwd: str | None = None,
    env: dict[str, str] | None = None,
    stdin_text: str | None = None,
    timeout: int = 30,
) -> subprocess.CompletedProcess[str]:
    """Run cmd in its own process group; SIGKILL entire group and reap on timeout."""
    proc = subprocess.Popen(
        cmd,
        cwd=cwd,
        env=env,
        stdin=subprocess.PIPE if stdin_text is not None else subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        start_new_session=True,
    )
    try:
        stdout, stderr = proc.communicate(input=stdin_text, timeout=timeout)
    except subprocess.TimeoutExpired as exc:
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        except OSError:
            proc.kill()
        try:
            out_tail, err_tail = proc.communicate(timeout=5)
        except Exception:
            proc.kill()
            proc.wait()
            out_tail, err_tail = "", ""
        exc.output = out_tail
        exc.stderr = err_tail
        raise
    except BaseException:
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except OSError:
            proc.kill()
        proc.wait()
        raise
    return subprocess.CompletedProcess(cmd, proc.returncode, stdout, stderr)


def run_engine_json(
    args: list[str],
    *,
    env: dict[str, str] | None = None,
    cwd: Path | None = None,
    stdin_text: str | None = None,
    timeout: int = 30,
    engine_bin: str | None = None,
) -> tuple[dict[str, Any], subprocess.CompletedProcess[str]]:
    """Invoke omastudio-engine, assert rc==0, and parse the JSON response envelope."""
    binary = resolve_engine_bin(engine_bin)
    try:
        proc = _run_with_pg_timeout(
            [str(binary), *args],
            cwd=str(cwd) if cwd is not None else None,
            env=env,
            stdin_text=stdin_text,
            timeout=timeout,
        )
    except subprocess.TimeoutExpired as exc:
        raise AssertionError(
            f"omastudio-engine {args} timed out after {timeout}s"
        ) from exc

    assert proc.returncode == 0, (
        f"omastudio-engine {args} exited {proc.returncode} (expected 0)\n"
        f"stdout: {proc.stdout[:500]}\nstderr: {proc.stderr[:500]}"
    )

    lines = [ln for ln in proc.stdout.splitlines() if ln.strip()]
    assert lines, (
        f"omastudio-engine {args} produced empty stdout (stderr={proc.stderr[:300]!r})"
    )
    raw = lines[-1]
    try:
        payload = json.loads(raw)
    except json.JSONDecodeError as exc:
        raise AssertionError(
            f"omastudio-engine {args} emitted invalid JSON: {exc}\nraw={raw[:500]!r}"
        ) from exc

    assert isinstance(payload, dict), f"Expected JSON object envelope, got {type(payload).__name__}"
    assert isinstance(payload.get("success"), bool), f"Missing boolean 'success' in envelope: {payload}"
    assert "data" in payload and "error" in payload, f"Malformed envelope keys: {sorted(payload.keys())}"
    return payload, proc


# ---------------------------------------------------------------------------
# Synthetic image fixtures (100% Python stdlib, regular files)
# ---------------------------------------------------------------------------


def make_synthetic_ppm(path: Path, width: int = 16, height: int = 16) -> Path:
    """Write a minimal valid binary P6 PPM regular file."""
    path.parent.mkdir(parents=True, exist_ok=True)
    header = f"P6\n{width} {height}\n255\n".encode("ascii")
    pixels = bytearray()
    for y in range(height):
        for x in range(width):
            pixels.extend(((x * 16) % 256, (y * 16) % 256, ((x + y) * 8) % 256))
    path.write_bytes(header + bytes(pixels))
    return path


def make_synthetic_png(path: Path, width: int = 16, height: int = 16) -> Path:
    """Write a minimal valid 8-bit RGB PNG regular file using stdlib struct + zlib."""

    def chunk(ctype: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(ctype + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + ctype + data + struct.pack(">I", crc)

    path.parent.mkdir(parents=True, exist_ok=True)
    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    raw_rows = bytearray()
    for y in range(height):
        raw_rows.append(0)  # filter type 0 (None)
        for x in range(width):
            raw_rows.extend(((x * 16) % 256, (y * 16) % 256, 128))
    compressed = zlib.compress(bytes(raw_rows), level=6)
    png_bytes = (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", compressed)
        + chunk(b"IEND", b"")
    )
    path.write_bytes(png_bytes)
    return path


# ---------------------------------------------------------------------------
# Mock OpenAI HTTP server (ephemeral 127.0.0.1:0, daemon thread, clean teardown)
# ---------------------------------------------------------------------------

DEFAULT_EDIT_REPLY: dict[str, Any] = {
    "exposure": 0.35,
    "contrast": 12.0,
    "highlights": -15.0,
    "shadows": 20.0,
    "wb_temperature": 5800.0,
    "wb_tint": 4.0,
    "vibrance": 10.0,
    "saturation": 5.0,
    "film_simulation": "fuji_classic_chrome",
    "explanation": "Lifted shadows and added gentle warm golden-hour balance.",
}


def make_openai_chat_response(edit_obj: dict[str, Any] | None = None) -> dict[str, Any]:
    content = json.dumps(edit_obj if edit_obj is not None else DEFAULT_EDIT_REPLY)
    return {
        "id": "chatcmpl-omastudio-e2e",
        "object": "chat.completion",
        "choices": [
            {
                "index": 0,
                "message": {"role": "assistant", "content": content},
                "finish_reason": "stop",
            }
        ],
    }


class _ReusableThreadingHTTPServer(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True
    allow_reuse_address = True


class MockOpenAiServer:
    """Context manager serving OpenAI-compatible endpoints on 127.0.0.1:0."""

    def __init__(
        self,
        responses: list[tuple[int, dict[str, Any]]] | None = None,
        models: list[str] | None = None,
    ) -> None:
        self._responses: list[tuple[int, dict[str, Any]]] = list(responses) if responses else [
            (200, make_openai_chat_response())
        ]
        self._models = list(models) if models is not None else ["qwen3.8-27b-gufo"]
        self._lock = threading.Lock()
        self.requests: list[dict[str, Any]] = []
        self._server: _ReusableThreadingHTTPServer | None = None
        self._thread: threading.Thread | None = None
        self.port: int = 0

    @property
    def base_url(self) -> str:
        return f"http://127.0.0.1:{self.port}"

    @property
    def v1_url(self) -> str:
        return f"http://127.0.0.1:{self.port}/v1"

    def __enter__(self) -> "MockOpenAiServer":
        parent = self

        class Handler(http.server.BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, format: str, *args: Any) -> None:  # noqa: A002
                pass

            def _record(self, method: str, raw_body: bytes) -> None:
                parsed: Any = None
                if raw_body:
                    try:
                        parsed = json.loads(raw_body.decode("utf-8", errors="replace"))
                    except json.JSONDecodeError:
                        parsed = None
                hdrs = {k.lower(): v for k, v in self.headers.items()}
                with parent._lock:
                    parent.requests.append({
                        "method": method,
                        "path": self.path,
                        "headers": hdrs,
                        "raw_body": raw_body.decode("utf-8", errors="replace"),
                        "json_body": parsed,
                    })

            def _send_json(self, code: int, body: dict[str, Any]) -> None:
                encoded = json.dumps(body).encode("utf-8")
                self.send_response(code)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(encoded)))
                self.send_header("Connection", "close")
                self.end_headers()
                self.wfile.write(encoded)

            def do_GET(self) -> None:  # noqa: N802
                self._record("GET", b"")
                if self.path.endswith("/models"):
                    self._send_json(
                        200,
                        {"data": [{"id": m, "object": "model"} for m in parent._models]},
                    )
                else:
                    self._send_json(200, {"status": "ok"})

            def do_POST(self) -> None:  # noqa: N802
                length = int(self.headers.get("Content-Length", "0") or "0")
                raw = self.rfile.read(length) if length > 0 else b""
                self._record("POST", raw)
                with parent._lock:
                    if len(parent._responses) > 1:
                        status_code, body = parent._responses.pop(0)
                    else:
                        status_code, body = parent._responses[0]
                self._send_json(status_code, body)

        self._server = _ReusableThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.port = int(self._server.server_address[1])
        self._thread = threading.Thread(
            target=self._server.serve_forever,
            kwargs={"poll_interval": 0.05},
            daemon=True,
        )
        self._thread.start()
        return self

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        if self._server is not None:
            try:
                self._server.shutdown()
            finally:
                self._server.server_close()
        if self._thread is not None:
            self._thread.join(timeout=5)


# ---------------------------------------------------------------------------
# Spy shims (#!/usr/bin/python3, baked-in absolute log paths, env -i immune)
# ---------------------------------------------------------------------------


def read_jsonl(path: Path) -> list[dict[str, Any]]:
    if not path.is_file():
        return []
    entries: list[dict[str, Any]] = []
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.strip():
            entries.append(json.loads(line))
    return entries


def install_curl_spy(
    bin_dir: Path,
    log_path: Path,
    *,
    url_rewrites: dict[str, str] | None = None,
    block_ports: tuple[int, ...] = (11434, 1234),
) -> Path:
    """Install a #!/usr/bin/python3 curl spy shim capturing exact argv + stdin."""
    bin_dir.mkdir(parents=True, exist_ok=True)
    log_path.parent.mkdir(parents=True, exist_ok=True)
    script_path = bin_dir / "curl"
    rewrites_lit = json.dumps(url_rewrites or {})
    blocked_lit = json.dumps(list(block_ports))
    log_lit = json.dumps(os.path.abspath(str(log_path)))

    code = f"""#!/usr/bin/python3
import json, os, subprocess, sys

LOG_PATH = {log_lit}
REWRITES = {rewrites_lit}
BLOCKED_PORTS = {blocked_lit}

_OUTPUT_FLAGS = (
    "-o", "--output",
    "-D", "--dump-header",
    "-c", "--cookie-jar",
    "-w", "--write-out",
)
argv = sys.argv[1:]
reads_stdin = False
for idx, tok in enumerate(argv):
    prev_tok = argv[idx - 1] if idx > 0 else ""
    next_tok = argv[idx + 1] if idx + 1 < len(argv) else ""
    if tok == "-" and prev_tok in _OUTPUT_FLAGS:
        continue
    if tok.endswith("=-") and tok.split("=", 1)[0] in _OUTPUT_FLAGS:
        continue
    if (
        tok in ("-", "@-", "-K-")
        or tok.endswith("=-")
        or tok.endswith("@-")
        or (tok in ("-K", "--config") and next_tok == "-")
    ):
        reads_stdin = True
        break

stdin_bytes = b""
if reads_stdin and not sys.stdin.isatty():
    try:
        stdin_bytes = sys.stdin.buffer.read()
    except Exception:
        stdin_bytes = b""
stdin_text = stdin_bytes.decode("utf-8", errors="replace")

# Log untouched argv & stdin BEFORE any rewriting (never resurrect deleted temp dirs)
log_dir = os.path.dirname(LOG_PATH)
if log_dir and os.path.isdir(log_dir):
    try:
        with open(LOG_PATH, "a", encoding="utf-8") as fh:
            fh.write(json.dumps({{"argv": argv, "stdin": stdin_text}}) + "\\n")
    except FileNotFoundError:
        pass

# Block accidental host Ollama/LM Studio interference
for port in BLOCKED_PORTS:
    markers = (f"127.0.0.1:{{port}}", f"localhost:{{port}}", f"[::1]:{{port}}")
    if any(m in a for a in argv for m in markers) or any(m in stdin_text for m in markers):
        sys.stderr.write(f"curl spy blocked host port {{port}}\\n")
        sys.exit(7)

# Optional Tailscale https:// -> local mock http://127.0.0.1:<port> rewrite
fwd_argv = list(argv)
fwd_stdin = stdin_text
for src, dst in REWRITES.items():
    fwd_argv = [a.replace(src, dst) for a in fwd_argv]
    fwd_stdin = fwd_stdin.replace(src, dst)

if reads_stdin:
    proc = subprocess.run(
        ["/usr/bin/curl", *fwd_argv],
        input=fwd_stdin.encode("utf-8"),
        capture_output=True,
        check=False,
    )
else:
    proc = subprocess.run(
        ["/usr/bin/curl", *fwd_argv],
        stdin=subprocess.DEVNULL,
        capture_output=True,
        check=False,
    )
sys.stdout.buffer.write(proc.stdout)
sys.stderr.buffer.write(proc.stderr)
sys.exit(proc.returncode)
"""
    script_path.write_text(code, encoding="utf-8")
    script_path.chmod(0o755)
    return script_path


def install_agent_spy(
    target_dir: Path,
    name: str,
    log_path: Path,
    *,
    mode: str = "claude",
    response_recipe: dict[str, Any] | None = None,
) -> Path:
    """Install a #!/usr/bin/python3 headless agent spy (claude/codex/grok)."""
    target_dir.mkdir(parents=True, exist_ok=True)
    log_path.parent.mkdir(parents=True, exist_ok=True)
    script_path = target_dir / name
    log_lit = json.dumps(os.path.abspath(str(log_path)))
    mode_lit = json.dumps(mode)
    name_lit = json.dumps(name)
    recipe_lit = json.dumps(response_recipe if response_recipe is not None else DEFAULT_EDIT_REPLY)

    code = f"""#!/usr/bin/python3
import json, os, sys

LOG_PATH = {log_lit}
MODE = {mode_lit}
NAME = {name_lit}
RECIPE = {recipe_lit}

argv = sys.argv[1:]
cwd = os.getcwd()
entry = {{
    "name": NAME,
    "mode": MODE,
    "argv": argv,
    "cwd": cwd,
    "has_photo": os.path.isfile(os.path.join(cwd, "photo.jpg")),
    "env": dict(os.environ),
}}
log_dir = os.path.dirname(LOG_PATH)
if log_dir and os.path.isdir(log_dir):
    try:
        with open(LOG_PATH, "a", encoding="utf-8") as fh:
            fh.write(json.dumps(entry) + "\\n")
    except FileNotFoundError:
        pass

result_json = json.dumps(RECIPE)
if MODE == "claude":
    print(json.dumps({{"is_error": False, "result": result_json}}))
elif MODE == "codex":
    out_file = "answer.txt"
    for i, arg in enumerate(argv):
        if arg == "--output-last-message" and i + 1 < len(argv):
            out_file = argv[i + 1]
    with open(out_file, "w", encoding="utf-8") as fh:
        fh.write(result_json)
else:
    print(result_json)
"""
    script_path.write_text(code, encoding="utf-8")
    script_path.chmod(0o755)
    return script_path


# ---------------------------------------------------------------------------
# Upstream validators: omarchy-plugin-validate (10 rules) & notification-send
# ---------------------------------------------------------------------------

_PLUGIN_ID_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]*$")
_KIND_TO_ENTRYPOINT: dict[str, str] = {
    "bar": "bar",
    "bar-widget": "barWidget",
    "menu": "menu",
    "overlay": "overlay",
    "panel": "panel",
    "service": "service",
}
_VALID_BAR_SECTIONS = frozenset({"left", "centerBegin", "center", "centerEnd", "tray", "right"})


def validate_plugin_dir(plugin_dir: Path, *, allow_root_symlink: bool = False) -> tuple[bool, list[str]]:
    """Implement all 10 exact upstream omarchy-plugin-validate rules (omacom/omarchy@v4.6.0-rc2)."""
    errors: list[str] = []
    if not plugin_dir.exists():
        return False, [f"Plugin directory does not exist: {plugin_dir}"]
    if not allow_root_symlink and plugin_dir.is_symlink():
        errors.append(f"Plugin root directory must not be a symlink: {plugin_dir}")
    if not plugin_dir.is_dir():
        return False, [f"Plugin path is not a directory: {plugin_dir}"]

    # Rule 9: zero symlinks anywhere inside plugin_dir (outside .git)
    for root, dirs, files in os.walk(plugin_dir, followlinks=False):
        if ".git" in dirs:
            dirs.remove(".git")
        root_p = Path(root)
        for name in list(dirs) + list(files):
            p = root_p / name
            if p.is_symlink():
                errors.append(f"Symlink prohibited inside plugin directory: {p.relative_to(plugin_dir)}")

    manifest_path = plugin_dir / "manifest.json"
    if not manifest_path.exists() or manifest_path.is_symlink() or not manifest_path.is_file():
        errors.append("manifest.json missing or not a regular file")
        return False, errors

    try:
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        errors.append(f"manifest.json invalid JSON: {exc}")
        return False, errors

    if not isinstance(manifest, dict):
        errors.append("manifest.json root must be a JSON object")
        return False, errors

    # Rule 2: schemaVersion MUST be strict JSON integer 1
    sv = manifest.get("schemaVersion")
    if type(sv) is not int or sv != 1:
        errors.append(f"schemaVersion must be integer 1, got {sv!r} ({type(sv).__name__})")

    # Rule 3: required top-level fields
    for req in ("id", "name", "version", "kinds", "entryPoints"):
        if req not in manifest or manifest[req] in (None, "", [], {}):
            errors.append(f"Missing or empty required field: {req}")

    for field in ("name", "version"):
        val = manifest.get(field)
        if not isinstance(val, str) or not val.strip():
            errors.append(f"{field} must be a non-empty trimmed string, got {val!r}")

    # Rule 4: id validation + reserved omarchy.* rejection
    pid = manifest.get("id")
    if not isinstance(pid, str) or not pid:
        errors.append("id must be a non-empty string")
    else:
        if (
            not _PLUGIN_ID_RE.match(pid)
            or ".." in pid
            or pid.startswith("omarchy.")
            or pid in {".", "__proto__", "constructor", "prototype"}
            or "/" in pid
            or any(ord(c) < 0x20 for c in pid)
        ):
            errors.append(f"Invalid or reserved plugin id: {pid!r}")

    # Rule 5: kinds non-empty array
    kinds = manifest.get("kinds")
    if not isinstance(kinds, list) or not kinds or not all(isinstance(k, str) and k for k in kinds):
        errors.append("kinds must be a non-empty array of strings")
        kinds = []

    # Rule 6 & 7: entryPoints object, relative regular files, kind-to-entryPoint mapping
    eps = manifest.get("entryPoints")
    if not isinstance(eps, dict) or not eps:
        errors.append("entryPoints must be a non-empty object")
        eps = {}
    else:
        resolved_root = plugin_dir.resolve()
        for ep_key, ep_val in eps.items():
            if not isinstance(ep_val, str) or not ep_val:
                errors.append(f"entryPoints.{ep_key} must be a non-empty string")
                continue
            if (
                ep_val.startswith("/")
                or "\\" in ep_val
                or ".." in Path(ep_val).parts
                or ".." in ep_val
                or any(ord(c) < 0x20 for c in ep_val)
            ):
                errors.append(f"entryPoints.{ep_key} has unsafe path: {ep_val!r}")
                continue
            ep_path = plugin_dir / ep_val
            if ep_path.is_symlink() or not ep_path.is_file():
                errors.append(f"entryPoints.{ep_key} does not exist as regular file: {ep_val}")
            else:
                try:
                    ep_path.resolve().relative_to(resolved_root)
                except ValueError:
                    errors.append(f"entryPoints.{ep_key} escapes plugin root: {ep_val}")

        for k in kinds:
            if k in _KIND_TO_ENTRYPOINT:
                expected_ep = _KIND_TO_ENTRYPOINT[k]
                if expected_ep not in eps:
                    errors.append(f"kind {k!r} requires entryPoints.{expected_ep}")

    # Rule 8: barWidget.defaultSection
    bw = manifest.get("barWidget")
    if bw is not None:
        if not isinstance(bw, dict):
            errors.append("barWidget must be an object when present")
        elif "defaultSection" in bw:
            sec = bw["defaultSection"]
            if not isinstance(sec, str) or sec not in _VALID_BAR_SECTIONS:
                errors.append(f"barWidget.defaultSection invalid: {sec!r}")

    return (len(errors) == 0), errors


def validate_notification_argv(argv: list[str]) -> tuple[bool, str]:
    """Validate argv against exact upstream omarchy-notification-send multi-action rules."""
    i = 0
    n = len(argv)
    opts_with_val = {
        "--app-name", "-g", "--glyph", "-u", "--urgency",
        "-i", "--icon", "-t", "--expire-time", "-r", "--replace-id", "--image",
    }
    long_opts_with_val = {o for o in opts_with_val if o.startswith("--")}
    flag_opts = {"-p", "--print-id", "--transient", "--sticky"}
    positionals: list[str] = []

    def _validate_opt_val(opt: str, val: str) -> tuple[bool, str]:
        if opt in {"-u", "--urgency"} and val not in {"low", "normal", "critical"}:
            return False, f"Invalid urgency {val!r}"
        if opt in {"-r", "--replace-id"} and not re.fullmatch(r"[0-9]+", val):
            return False, f"Invalid {opt} value (numeric id expected): {val!r}"
        if opt in {"-t", "--expire-time"} and not re.fullmatch(r"-?[0-9]+", val):
            return False, f"Invalid {opt} value (milliseconds expected): {val!r}"
        return True, ""

    while i < n and argv[i] not in {"--exec", "--action", "--with"}:
        tok = argv[i]
        if tok in opts_with_val:
            if i + 1 >= n:
                return False, f"Option {tok} requires an argument"
            ok_v, err_v = _validate_opt_val(tok, argv[i + 1])
            if not ok_v:
                return False, err_v
            i += 2
        elif "=" in tok and tok.split("=", 1)[0] in long_opts_with_val:
            opt, val = tok.split("=", 1)
            ok_v, err_v = _validate_opt_val(opt, val)
            if not ok_v:
                return False, err_v
            i += 1
        elif tok in flag_opts:
            i += 1
        elif tok.startswith("-"):
            # Upstream omarchy-notification-send has NO '--' delimiter; reject '--' & unknown flags
            return False, f"Unknown option {tok!r}"
        else:
            positionals.append(tok)
            i += 1

    if len(positionals) < 1 or not positionals[0]:
        return False, "Missing notification headline"
    if len(positionals) > 2:
        return False, f"Too many positional arguments before action/exec: {positionals}"

    has_exec = False
    actions: list[tuple[str, list[str]]] = []
    has_with = False

    while i < n:
        tok = argv[i]
        if tok == "--exec":
            if actions or has_with:
                return False, "--exec and --action cannot be combined: the card click runs the first action."
            if has_exec:
                return False, "Duplicate --exec"
            has_exec = True
            i += 1
            words: list[str] = []
            while i < n and argv[i] not in {"--action", "--with", "--exec"}:
                words.append(argv[i])
                i += 1
            if not words or not words[0] or not words[0].strip():
                return False, "--exec requires a program"
            if any(ch.isspace() for ch in words[0]):
                return False, f"--exec program must not be a multi-word quoted string: {words[0]!r}"
        elif tok == "--action":
            if has_exec:
                return False, "--exec and --action cannot be combined: the card click runs the first action."
            if has_with:
                return False, "--action cannot follow --with"
            if len(actions) >= 3:
                return False, "Maximum 3 --action clauses allowed"
            i += 1
            if i + 1 >= n:
                return False, "--action requires <label> <program> [words...]"
            label = argv[i]
            prog = argv[i + 1]
            if not label or not label.strip() or label in {"--action", "--with", "--exec"}:
                return False, f"Invalid --action label: {label!r}"
            if not prog or not prog.strip() or prog in {"--action", "--with", "--exec"}:
                return False, f"Invalid --action program: {prog!r}"
            if any(ch.isspace() for ch in prog):
                return False, f"--action program must not be a single quoted command string: {prog!r}"
            i += 2
            words = [prog]
            while i < n and argv[i] not in {"--action", "--with", "--exec"}:
                words.append(argv[i])
                i += 1
            actions.append((label, words))
        elif tok == "--with":
            if not actions or has_exec:
                return False, "--with requires at least one --action and cannot be used with --exec"
            if has_with:
                return False, "Duplicate --with"
            has_with = True
            i += 1
            with_words: list[str] = []
            while i < n and argv[i] not in {"--action", "--with", "--exec"}:
                with_words.append(argv[i])
                i += 1
            if not with_words:
                return False, "--with requires at least one argument"
        else:
            return False, f"Unexpected trailing token: {tok!r}"

    return True, ""


# ---------------------------------------------------------------------------
# Papercraft 11-token SVG template renderer & validator
# ---------------------------------------------------------------------------

_HEX_RE = re.compile(r"^#?([0-9a-fA-F]{6})$")
_TOKEN_RE = re.compile(r"\{\{\s*([^}]+?)\s*\}\}")


def _hex_to_rgb(hex_color: str) -> tuple[int, int, int]:
    m = _HEX_RE.match(hex_color.strip())
    assert m, f"Invalid hex color: {hex_color!r}"
    h = m.group(1)
    return int(h[0:2], 16), int(h[2:4], 16), int(h[4:6], 16)


def _mix_colors(a: str, b: str, pct: float) -> str:
    assert math.isfinite(pct) and 0.0 <= pct <= 100.0, f"Invalid mix percentage: {pct!r}"
    ra, ga, ba = _hex_to_rgb(a)
    rb, gb, bb = _hex_to_rgb(b)
    w = pct / 100.0
    # Matches upstream bin/omarchy-theme-set-templates mix(a, b, N%): N% of a + (100-N)% of b
    r = round(ra * w + rb * (1.0 - w))
    g = round(ga * w + gb * (1.0 - w))
    bl = round(ba * w + bb * (1.0 - w))
    return f"#{r:02x}{g:02x}{bl:02x}"


def canonical_svg_xml(svg_text: str) -> str:
    """Return comment-free, attribute-sorted canonical XML for rendered SVG comparison."""
    try:
        return ET.canonicalize(svg_text, with_comments=False)
    except ET.ParseError as exc:
        raise AssertionError(f"Rendered SVG is not valid XML: {exc}") from exc


def render_papercraft_svg(tpl_path: Path, palette: dict[str, str]) -> str:
    """Render an Omarchy 4.6 Papercraft .svg.tpl and assert strict SVG & token contracts."""
    assert tpl_path.is_file() and not tpl_path.is_symlink(), (
        f"Papercraft template missing or is a symlink: {tpl_path}"
    )
    raw = tpl_path.read_text(encoding="utf-8")
    used_palette_values: set[str] = set()

    def resolve_color(name: str) -> tuple[str, bool]:
        if name in palette:
            val = palette[name]
            assert isinstance(val, str), (
                f"Papercraft palette token {name!r} must be a hex string, got {type(val).__name__}"
            )
            m_hex = _HEX_RE.match(val.strip())
            assert m_hex, (
                f"Invalid hex color for Papercraft palette token {name!r}: {val!r}"
            )
            return f"#{m_hex.group(1).lower()}", True
        m_lit = _HEX_RE.match(name)
        if m_lit:
            return f"#{m_lit.group(1).lower()}", False
        raise AssertionError(f"Unknown Papercraft palette token {name!r} in {tpl_path.name}")

    def replace(m: re.Match[str]) -> str:
        expr = m.group(1).strip()
        parts = expr.split()
        if len(parts) == 1:
            tok = parts[0]
            if tok.endswith("_strip"):
                color, from_pal = resolve_color(tok[:-6])
                out = color.lstrip("#")
            elif tok.endswith("_rgb"):
                color, from_pal = resolve_color(tok[:-4])
                r, g, b = _hex_to_rgb(color)
                out = f"{r},{g},{b}"
            else:
                out, from_pal = resolve_color(tok)
            if from_pal:
                used_palette_values.add(out.lower())
            return out
        if len(parts) == 4 and parts[0] in {"mix", "mix_strip", "mix_rgb"} and parts[3].endswith("%"):
            try:
                pct = float(parts[3][:-1])
            except ValueError as exc:
                raise AssertionError(
                    f"Invalid mix percentage {parts[3]!r} in {{{{ {expr} }}}} ({tpl_path.name})"
                ) from exc
            assert math.isfinite(pct) and 0.0 <= pct <= 100.0, (
                f"Mix percentage out of range [0%, 100%] ({parts[3]!r}) in {{{{ {expr} }}}} ({tpl_path.name})"
            )
            col_a, pal_a = resolve_color(parts[1])
            col_b, pal_b = resolve_color(parts[2])
            mixed = _mix_colors(col_a, col_b, pct)
            if parts[0] == "mix_strip":
                out = mixed.lstrip("#")
            elif parts[0] == "mix_rgb":
                r, g, b = _hex_to_rgb(mixed)
                out = f"{r},{g},{b}"
            else:
                out = mixed
            if pal_a or pal_b:
                used_palette_values.add(out.lower())
            return out
        raise AssertionError(f"Unsupported Papercraft template expression {{{{ {expr} }}}} in {tpl_path.name}")

    rendered = _TOKEN_RE.sub(replace, raw)
    assert "{{" not in rendered and "}}" not in rendered, (
        f"Unresolved template tokens left in rendered {tpl_path.name}"
    )

    try:
        root = ET.fromstring(rendered)
    except ET.ParseError as exc:
        raise AssertionError(f"Rendered {tpl_path.name} is not valid XML: {exc}") from exc

    assert root.tag == "{http://www.w3.org/2000/svg}svg", f"Unexpected SVG root tag: {root.tag}"
    assert root.attrib.get("width") == "512", f"Expected width='512', got {root.attrib.get('width')!r}"
    assert root.attrib.get("height") == "512", f"Expected height='512', got {root.attrib.get('height')!r}"
    assert root.attrib.get("viewBox") == "0 0 512 512", (
        f"Expected viewBox='0 0 512 512', got {root.attrib.get('viewBox')!r}"
    )

    titles = [el for el in root.iter() if el.tag.endswith("}title") or el.tag == "title"]
    assert titles and any((t.text or "").strip() for t in titles), (
        f"Papercraft SVG {tpl_path.name} missing non-empty <title>"
    )

    blurs = [el for el in root.iter() if el.tag.endswith("feGaussianBlur")]
    assert not blurs, f"Papercraft SVG {tpl_path.name} must use hard drop shadows (zero <feGaussianBlur>)"

    attr_values = [v.lower() for el in root.iter() for v in el.attrib.values()]
    assert used_palette_values and any(
        val in attr for val in used_palette_values for attr in attr_values
    ), (
        f"Papercraft SVG {tpl_path.name} does not apply any resolved palette color "
        f"in actual SVG element attributes (comment-only or hardcoded SVG)"
    )
    return rendered


# ---------------------------------------------------------------------------
# Zero-Wayland LauncherSandbox (real omastudio script execution, NO Cargo.toml)
# ---------------------------------------------------------------------------


def _write_exec(path: Path, content: str) -> Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")
    path.chmod(0o755)
    return path


class LauncherSandbox:
    """Isolated 0700 sandbox executing real `omastudio` scripts without Wayland or Cargo builds."""

    def __init__(
        self,
        *,
        packaged: bool = False,
        real_engine: bool = False,
        install_app_stub: bool = True,
        enable_fail_count: int = 0,
    ) -> None:
        self.packaged = packaged
        self.real_engine = real_engine
        self.install_app_stub = install_app_stub
        self.enable_fail_count = enable_fail_count
        self._tmp: tempfile.TemporaryDirectory[str] | None = None
        self.root: Path = Path()
        self.home: Path = Path()
        self.xdg_config: Path = Path()
        self.xdg_state: Path = Path()
        self.xdg_cache: Path = Path()
        self.xdg_data: Path = Path()
        self.xdg_runtime: Path = Path()
        self.bin_dir: Path = Path()
        self.share_dir: Path = Path()
        self.omarchy_bin: Path = Path()
        self.shim_log: Path = Path()
        self.app_log: Path = Path()

    def __enter__(self) -> "LauncherSandbox":
        self._tmp = tempfile.TemporaryDirectory(prefix="omastudio_e2e_")
        try:
            self.root = Path(self._tmp.name)
            os.chmod(self.root, 0o700)

            self.home = self.root / "home"
            self.xdg_config = self.root / "xdg_config"
            self.xdg_state = self.root / "xdg_state"
            self.xdg_cache = self.root / "xdg_cache"
            self.xdg_data = self.root / "xdg_data"
            self.xdg_runtime = self.root / "xdg_runtime"
            for d in (
                self.home,
                self.xdg_config,
                self.xdg_state,
                self.xdg_cache,
                self.xdg_data,
                self.xdg_runtime,
            ):
                d.mkdir(parents=True, exist_ok=True)
                os.chmod(d, 0o700)

            if self.packaged:
                self.bin_dir = self.root / "pkg" / "bin"
                self.share_dir = self.root / "pkg" / "share" / "omastudio"
            else:
                self.bin_dir = self.root / "install"
                self.share_dir = self.bin_dir
            self.bin_dir.mkdir(parents=True, exist_ok=True)
            self.share_dir.mkdir(parents=True, exist_ok=True)

            # COPY real launcher scripts (never symlink — omastudio uses realpath)
            for name in ("omastudio", "omastudio-dashboard", "omastudio-status"):
                src = REPO_ROOT / name
                if src.is_file():
                    dst = self.bin_dir / name
                    shutil.copy2(src, dst)
                    dst.chmod(0o755)

            # COPY omarchy-plugin/ and skill/ cleanly (no Cargo.toml anywhere!)
            for asset in ("omarchy-plugin", "skill"):
                src = REPO_ROOT / asset
                if src.is_dir():
                    shutil.copytree(src, self.share_dir / asset, symlinks=False)

            # Stub omastudio-app (logs every invocation to app_calls.jsonl AND prints to stdout)
            self.app_log = self.root / "app_calls.jsonl"
            if self.install_app_stub:
                app_log_lit = json.dumps(str(self.app_log))
                _write_exec(
                    self.bin_dir / "omastudio-app",
                    f"""#!/usr/bin/python3
import json, os, sys

LOG_PATH = {app_log_lit}
payload = {{"stub": "app", "argv": sys.argv, "env": dict(os.environ)}}
line = json.dumps(payload)
log_dir = os.path.dirname(LOG_PATH)
if log_dir and os.path.isdir(log_dir):
    try:
        with open(LOG_PATH, "a", encoding="utf-8") as fh:
            fh.write(line + "\\n")
    except FileNotFoundError:
        pass
print(line)
""",
                )

            # Stub or real-engine wrapper for omastudio-engine
            if self.real_engine:
                eng = resolve_engine_bin()
                _write_exec(
                    self.bin_dir / "omastudio-engine",
                    f"#!/bin/sh\nexec {json.dumps(str(eng))} \"$@\"\n",
                )
            else:
                _write_exec(
                    self.bin_dir / "omastudio-engine",
                    "#!/usr/bin/python3\n"
                    "import json, os, sys\n"
                    'print(json.dumps({"stub": "engine", "argv": sys.argv, "env": dict(os.environ)}))\n',
                )

            # Fake Omarchy shims in $HOME/.local/share/omarchy/bin
            self.omarchy_bin = self.home / ".local" / "share" / "omarchy" / "bin"
            self.omarchy_bin.mkdir(parents=True, exist_ok=True)
            self.shim_log = self.root / "shim_calls.jsonl"
            self._install_omarchy_shims()
            return self
        except BaseException:
            self.__exit__(None, None, None)
            raise

    def _install_omarchy_shims(self) -> None:
        log_lit = json.dumps(str(self.shim_log))
        helpers_dir_lit = json.dumps(str(Path(__file__).resolve().parent))
        counter_file_lit = json.dumps(str(self.root / "enable_counter.txt"))

        # 1. omarchy-plugin-validate (exact 10 upstream rules; root symlink forbidden)
        _write_exec(
            self.omarchy_bin / "omarchy-plugin-validate",
            f"""#!/usr/bin/python3
import json, os, sys
from pathlib import Path
sys.dont_write_bytecode = True
sys.path.insert(0, {helpers_dir_lit})
from helpers import validate_plugin_dir

LOG_PATH = {log_lit}
target = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("")
ok, errs = validate_plugin_dir(target, allow_root_symlink=False)
log_dir = os.path.dirname(LOG_PATH)
if log_dir and os.path.isdir(log_dir):
    try:
        with open(LOG_PATH, "a", encoding="utf-8") as fh:
            fh.write(json.dumps({{"tool": "omarchy-plugin-validate", "argv": sys.argv[1:], "ok": ok, "errors": errs}}) + "\\n")
    except FileNotFoundError:
        pass
if not ok:
    for e in errs:
        sys.stderr.write(e + "\\n")
    sys.exit(1)
sys.exit(0)
""",
        )

        # 2. omarchy-shell
        _write_exec(
            self.omarchy_bin / "omarchy-shell",
            f"""#!/usr/bin/python3
import json, os, sys
LOG_PATH = {log_lit}
log_dir = os.path.dirname(LOG_PATH)
if log_dir and os.path.isdir(log_dir):
    try:
        with open(LOG_PATH, "a", encoding="utf-8") as fh:
            fh.write(json.dumps({{"tool": "omarchy-shell", "argv": sys.argv[1:]}}) + "\\n")
    except FileNotFoundError:
        pass
sys.exit(0)
""",
        )

        # 3. omarchy-plugin-list
        _write_exec(
            self.omarchy_bin / "omarchy-plugin-list",
            f"""#!/usr/bin/python3
import json, os, sys
from pathlib import Path
LOG_PATH = {log_lit}
log_dir = os.path.dirname(LOG_PATH)
if log_dir and os.path.isdir(log_dir):
    try:
        with open(LOG_PATH, "a", encoding="utf-8") as fh:
            fh.write(json.dumps({{"tool": "omarchy-plugin-list", "argv": sys.argv[1:]}}) + "\\n")
    except FileNotFoundError:
        pass
cfg = Path(os.environ.get("XDG_CONFIG_HOME") or (Path(os.environ["HOME"]) / ".config"))
pdir = cfg / "omarchy" / "plugins" / "ozdil.omastudio"
items = [{{"id": "ozdil.omastudio", "enabled": True}}] if pdir.exists() else []
if "--json" in sys.argv:
    print(json.dumps(items))
else:
    for it in items:
        print(it["id"])
sys.exit(0)
""",
        )

        # 4. omarchy-plugin-enable (optional initial retry failures)
        _write_exec(
            self.omarchy_bin / "omarchy-plugin-enable",
            f"""#!/usr/bin/python3
import json, os, sys
from pathlib import Path
LOG_PATH = {log_lit}
cnt_path = Path({counter_file_lit})
n = int(cnt_path.read_text().strip()) if cnt_path.exists() else 0
n += 1
if cnt_path.parent.is_dir():
    try:
        cnt_path.write_text(str(n))
    except FileNotFoundError:
        pass
fail_first = {int(self.enable_fail_count)}
rc = 1 if n <= fail_first else 0
log_dir = os.path.dirname(LOG_PATH)
if log_dir and os.path.isdir(log_dir):
    try:
        with open(LOG_PATH, "a", encoding="utf-8") as fh:
            fh.write(json.dumps({{"tool": "omarchy-plugin-enable", "argv": sys.argv[1:], "attempt": n, "rc": rc}}) + "\\n")
    except FileNotFoundError:
        pass
sys.exit(rc)
""",
        )

        # 5. omarchy-plugin-disable
        _write_exec(
            self.omarchy_bin / "omarchy-plugin-disable",
            f"""#!/usr/bin/python3
import json, os, sys
LOG_PATH = {log_lit}
log_dir = os.path.dirname(LOG_PATH)
if log_dir and os.path.isdir(log_dir):
    try:
        with open(LOG_PATH, "a", encoding="utf-8") as fh:
            fh.write(json.dumps({{"tool": "omarchy-plugin-disable", "argv": sys.argv[1:]}}) + "\\n")
    except FileNotFoundError:
        pass
sys.exit(0)
""",
        )

        # 6. omarchy-notification-send (strict upstream multi-action validator)
        _write_exec(
            self.omarchy_bin / "omarchy-notification-send",
            f"""#!/usr/bin/python3
import json, os, sys
sys.dont_write_bytecode = True
sys.path.insert(0, {helpers_dir_lit})
from helpers import validate_notification_argv

LOG_PATH = {log_lit}
ok, reason = validate_notification_argv(sys.argv[1:])
log_dir = os.path.dirname(LOG_PATH)
if log_dir and os.path.isdir(log_dir):
    try:
        with open(LOG_PATH, "a", encoding="utf-8") as fh:
            fh.write(json.dumps({{"tool": "omarchy-notification-send", "argv": sys.argv[1:], "ok": ok, "reason": reason}}) + "\\n")
    except FileNotFoundError:
        pass
if not ok:
    sys.stderr.write(reason + "\\n")
    sys.exit(1)
if "-p" in sys.argv[1:] or "--print-id" in sys.argv[1:]:
    print("42")
sys.exit(0)
""",
        )

    def env(self, overrides: dict[str, str | None] | None = None) -> dict[str, str]:
        return base_isolated_env(
            self.home,
            xdg_config=self.xdg_config,
            xdg_state=self.xdg_state,
            xdg_cache=self.xdg_cache,
            xdg_data=self.xdg_data,
            xdg_runtime=self.xdg_runtime,
            extra=overrides,
        )

    def run(
        self,
        args: list[str],
        *,
        env_overrides: dict[str, str | None] | None = None,
        script: str = "omastudio",
        stdin_text: str | None = None,
        timeout: int = 30,
    ) -> subprocess.CompletedProcess[str]:
        exe = self.bin_dir / script
        assert exe.is_file(), f"Sandbox script missing: {exe}"
        try:
            return _run_with_pg_timeout(
                [str(exe), *args],
                env=self.env(env_overrides),
                stdin_text=stdin_text,
                timeout=timeout,
            )
        except subprocess.TimeoutExpired as exc:
            raise AssertionError(f"Sandbox {script} {args} timed out after {timeout}s") from exc

    def run_stub_json(
        self,
        args: list[str],
        *,
        env_overrides: dict[str, str | None] | None = None,
        script: str = "omastudio",
    ) -> dict[str, Any]:
        proc = self.run(args, env_overrides=env_overrides, script=script)
        assert proc.returncode == 0, (
            f"{script} {args} exited {proc.returncode}\n"
            f"stdout: {proc.stdout[:500]}\nstderr: {proc.stderr[:500]}"
        )
        lines = [ln for ln in proc.stdout.splitlines() if ln.strip()]
        assert lines, f"{script} {args} emitted empty stdout (stderr={proc.stderr[:300]!r})"
        try:
            return json.loads(lines[-1])
        except json.JSONDecodeError as exc:
            raise AssertionError(
                f"{script} {args} did not output stub JSON: {exc}\nstdout={proc.stdout[:500]!r}"
            ) from exc

    def shim_calls(self, tool: str | None = None) -> list[dict[str, Any]]:
        calls = read_jsonl(self.shim_log)
        if tool is None:
            return calls
        return [c for c in calls if c.get("tool") == tool]

    def app_calls(self) -> list[dict[str, Any]]:
        return read_jsonl(self.app_log)

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        if self._tmp is not None:
            tmp = self._tmp
            self._tmp = None
            tmp.cleanup()


# ---------------------------------------------------------------------------
# Cached cargo targeted test probe helper (never passes on 0 tests!)
# ---------------------------------------------------------------------------

_CARGO_CACHE: dict[tuple[str, tuple[tuple[str, str], ...]], dict[str, Any]] = {}
_CARGO_TIMEOUT_COUNTS: dict[tuple[str, tuple[tuple[str, str], ...]], int] = {}
_CARGO_DEFAULT_TIMEOUT = 600
_CARGO_FATAL_STDERR_RE = re.compile(
    r"(?:^error: could not compile |^error: failed to run custom build command for |^error: linking with |\(signal:\s*\d+)",
    re.MULTILINE,
)
_CARGO_STRIP_PREFIXES: tuple[str, ...] = (
    "OMASTUDIO_",
    "OMARCHY_",
    "WGPU_",
    "VK_",
    "QT_",
    "QSG_",
    "LC_",
)
_CARGO_STRIP_EXACT: frozenset[str] = frozenset({
    "DBUS_SESSION_BUS_ADDRESS",
    "LANGUAGE",
    "XDG_CONFIG_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "XDG_DATA_HOME",
    "ORT_DYLIB_PATH",
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "GROK_HOME",
    "CARGO_TERM_COLOR",
    "CLICOLOR_FORCE",
    "FORCE_COLOR",
})
_LEGACY_LIBRAW_NEEDED: bool | None = None
_TEST_RESULT_RE = re.compile(
    r"test result:\s+(ok|FAILED)\.\s+(\d+)\s+passed;\s+(\d+)\s+failed;\s+(\d+)\s+ignored;"
)
_TEST_LINE_RE = re.compile(r"^test\s+(\S+)\s+\.\.\.\s+(ok|FAILED|ignored)\b", re.MULTILINE)


def _needs_legacy_libraw() -> bool:
    global _LEGACY_LIBRAW_NEEDED
    if _LEGACY_LIBRAW_NEEDED is not None:
        return _LEGACY_LIBRAW_NEEDED
    try:
        out = subprocess.check_output(
            ["pkg-config", "--modversion", "libraw"],
            text=True,
            stderr=subprocess.DEVNULL,
            timeout=5,
        ).strip()
        parts = [int(p) for p in re.findall(r"\d+", out)[:2]]
        _LEGACY_LIBRAW_NEEDED = len(parts) >= 2 and (parts[0], parts[1]) < (0, 22)
    except Exception:
        _LEGACY_LIBRAW_NEEDED = False
    return _LEGACY_LIBRAW_NEEDED


_STANDARD_CPU_PROBES: tuple[str, ...] = (
    "hw::",
    "ml::",
    "viewport_rhi::",
    "preview_shm::",
    "language::",
    "host::",
    "paths::",
)


def _build_cargo_env(extra_env: dict[str, str] | None = None) -> dict[str, str]:
    env: dict[str, str] = {}
    for k, v in os.environ.items():
        if k == "OMASTUDIO_ALLOW_LEGACY_LIBRAW":
            env[k] = v
            continue
        if k in _CARGO_STRIP_EXACT or k.endswith("_API_KEY"):
            continue
        if any(k.startswith(p) for p in _CARGO_STRIP_PREFIXES):
            continue
        env[k] = v
    env["LC_ALL"] = "C.UTF-8"
    env["LANG"] = "C.UTF-8"
    env["CARGO_TERM_COLOR"] = "never"
    if _needs_legacy_libraw() and "OMASTUDIO_ALLOW_LEGACY_LIBRAW" not in env:
        env["OMASTUDIO_ALLOW_LEGACY_LIBRAW"] = "1"
    if extra_env:
        env.update(extra_env)
    return env


def _matches_test_filter(test_name: str, filter_expr: str) -> bool:
    return test_name.startswith(filter_expr) or f"::{filter_expr}" in test_name


def run_cargo_test_filter(
    filter_expr: str,
    *,
    extra_env: dict[str, str] | None = None,
    min_passed: int = 1,
    timeout: int = _CARGO_DEFAULT_TIMEOUT,
) -> dict[str, Any]:
    """Run `cargo test --locked --workspace --no-fail-fast -- <filter_expr>` cached per invocation.

    Standard CPU probes (`hw::`, `ml::`, `viewport_rhi::`, `preview_shm::`, `language::`,
    `host::`, `paths::`) share ONE cached workspace invocation and strictly verify per-prefix
    pass/fail counts (never vacuously passing on 0 tests, isolating failures per prefix, and
    rejecting aborts/SIGSEGV/compile errors).
    Any build/test failure raises AssertionError (FAIL), never an unhandled ERROR.
    """
    env_items = tuple(sorted((extra_env or {}).items()))
    batched = (extra_env is None) and (filter_expr in _STANDARD_CPU_PROBES)
    cmd_filters = list(_STANDARD_CPU_PROBES) if batched else filter_expr.split()
    cache_key = ("__STANDARD_CPU_BATCH__" if batched else filter_expr, env_items)

    if cache_key not in _CARGO_CACHE:
        env = _build_cargo_env(extra_env)
        cmd = ["cargo", "test", "--locked", "--workspace", "--no-fail-fast", "--", *cmd_filters]
        try:
            proc = _run_with_pg_timeout(cmd, cwd=str(REPO_ROOT), env=env, timeout=timeout)
        except subprocess.TimeoutExpired as exc:
            out_s = (exc.output or "") if isinstance(exc.output, str) else ""
            err_s = (exc.stderr or "") if isinstance(exc.stderr, str) else ""
            entry = {
                "returncode": -1,
                "result_lines": 0,
                "passed": 0,
                "failed": 0,
                "ignored": 0,
                "tests": [],
                "stdout": out_s,
                "stderr": f"cargo test timed out after {timeout}s\n{err_s}",
            }
            # Never poison cache on short timeouts or 1st transient lock-contention timeout;
            # cache only after 2 consecutive full-timeout deadlocks to bound CI runtime.
            if timeout >= _CARGO_DEFAULT_TIMEOUT:
                _CARGO_TIMEOUT_COUNTS[cache_key] = _CARGO_TIMEOUT_COUNTS.get(cache_key, 0) + 1
                if _CARGO_TIMEOUT_COUNTS[cache_key] >= 2:
                    _CARGO_CACHE[cache_key] = entry
            raise AssertionError(
                f"cargo test -- {filter_expr} timed out after {timeout}s\n"
                f"stderr tail:\n{err_s[-800:]}\nstdout tail:\n{out_s[-800:]}"
            ) from exc

        _CARGO_TIMEOUT_COUNTS.pop(cache_key, None)
        combined = proc.stdout + "\n" + proc.stderr
        passed = 0
        failed = 0
        ignored = 0
        result_lines = 0
        for m in _TEST_RESULT_RE.finditer(combined):
            result_lines += 1
            passed += int(m.group(2))
            failed += int(m.group(3))
            ignored += int(m.group(4))
        tests = [(m.group(1), m.group(2)) for m in _TEST_LINE_RE.finditer(combined)]
        _CARGO_CACHE[cache_key] = {
            "returncode": proc.returncode,
            "result_lines": result_lines,
            "passed": passed,
            "failed": failed,
            "ignored": ignored,
            "tests": tests,
            "stdout": proc.stdout,
            "stderr": proc.stderr,
        }

    res = _CARGO_CACHE[cache_key]
    # Reject compilation failure, timeout, signal crash (SIGSEGV/SIGABRT), or 2nd-crate compile failure
    if res["returncode"] != 0 and (
        res["result_lines"] == 0
        or res["failed"] == 0
        or bool(_CARGO_FATAL_STDERR_RE.search(res["stderr"]))
    ):
        raise AssertionError(
            f"cargo test -- {filter_expr} failed to compile or crashed/aborted "
            f"(rc={res['returncode']}, total_failed={res['failed']}, result_lines={res['result_lines']})\n"
            f"stderr tail:\n{res['stderr'][-800:]}\n"
            f"stdout tail:\n{res['stdout'][-800:]}"
        )

    if batched:
        matched_passed = sum(
            1 for name, st in res["tests"] if _matches_test_filter(name, filter_expr) and st == "ok"
        )
        matched_failed = sum(
            1 for name, st in res["tests"] if _matches_test_filter(name, filter_expr) and st == "FAILED"
        )
        assert matched_failed == 0, (
            f"cargo test -- {filter_expr} had {matched_failed} failed test(s)\n"
            f"stdout tail:\n{res['stdout'][-800:]}"
        )
        assert matched_passed >= min_passed, (
            f"cargo test -- {filter_expr} ran only {matched_passed} passed test(s) "
            f"(expected >= {min_passed}; feature/tests likely not yet implemented)"
        )
        return {
            **res,
            "matched_passed": matched_passed,
            "matched_failed": matched_failed,
        }

    assert res["returncode"] == 0, (
        f"cargo test -- {filter_expr} exited {res['returncode']}\n"
        f"stderr tail:\n{res['stderr'][-800:]}\n"
        f"stdout tail:\n{res['stdout'][-800:]}"
    )
    assert res["failed"] == 0, (
        f"cargo test -- {filter_expr} had {res['failed']} failed test(s)\n"
        f"stdout tail:\n{res['stdout'][-800:]}"
    )
    assert res["passed"] >= min_passed, (
        f"cargo test -- {filter_expr} ran only {res['passed']} passed test(s) "
        f"(expected >= {min_passed}; feature/tests likely not yet implemented)"
    )
    return res


# ---------------------------------------------------------------------------
# Pure-stdlib GitHub Workflow YAML & PKGBUILD parsers (no PyYAML required)
# ---------------------------------------------------------------------------


def parse_workflow_jobs(yaml_text: str) -> dict[str, str]:
    """Split top-level `jobs:` block into {job_id: raw_job_yaml_text} using indentation."""
    lines = yaml_text.splitlines()
    jobs: dict[str, list[str]] = {}
    in_jobs = False
    current_job: str | None = None

    for line in lines:
        if not in_jobs:
            if re.match(r"^jobs:\s*(?:#.*)?$", line):
                in_jobs = True
            continue
        if line and not line[0].isspace() and not line.startswith("#"):
            break
        m_job = re.match(r"^  ([A-Za-z0-9_-]+):\s*(?:#.*)?$", line)
        if m_job:
            current_job = m_job.group(1)
            jobs[current_job] = [line]
        elif current_job is not None:
            jobs[current_job].append(line)

    return {k: "\n".join(v) for k, v in jobs.items()}


def extract_workflow_uses(yaml_text: str) -> list[str]:
    """Return every `uses: <ref>` value in a GitHub Actions workflow."""
    refs: list[str] = []
    for line in yaml_text.splitlines():
        stripped = line.lstrip()
        if stripped.startswith("#"):
            continue
        m = re.match(r"^(?:-\s+)?uses:\s*([^\s#]+)", stripped)
        if m:
            refs.append(m.group(1).strip("'\""))
    return refs


_BASH_COMMENT_PREV = frozenset(" \t\r\n;()&|")  # intentionally excludes '{' so ${#arr[@]} is never treated as a comment


def extract_pkgbuild_function(text: str, func_name: str) -> str:
    """Extract a bash function body (e.g. `package() { ... }`) ignoring comments and quotes."""
    m = re.search(rf"^(?:function\s+)?{re.escape(func_name)}\s*\(\)\s*\{{", text, re.MULTILINE)
    assert m, f"Function {func_name}() not found in PKGBUILD"
    start = m.end()
    depth = 1
    pos = start
    n = len(text)
    in_sq = False
    in_dq = False
    while pos < n and depth > 0:
        ch = text[pos]
        if in_sq:
            if ch == "'":
                in_sq = False
            pos += 1
        elif in_dq:
            if ch == "\\" and pos + 1 < n:
                pos += 2
                continue
            if ch == '"':
                in_dq = False
            pos += 1
        elif ch == "\\" and pos + 1 < n:
            pos += 2
        elif ch == "'":
            in_sq = True
            pos += 1
        elif ch == '"':
            in_dq = True
            pos += 1
        elif ch == "#" and (pos == 0 or text[pos - 1] in _BASH_COMMENT_PREV):
            while pos < n and text[pos] != "\n":
                pos += 1
        elif ch == "{":
            depth += 1
            pos += 1
        elif ch == "}":
            depth -= 1
            pos += 1
        else:
            pos += 1
    assert depth == 0, f"Unclosed braces in PKGBUILD {func_name}()"
    return text[start : pos - 1]


def extract_pkgbuild_optdepends(text: str) -> list[str]:
    """Extract quoted entries from PKGBUILD optdepends=(...)."""
    m = re.search(r"^optdepends=\((.*?)\n\)", text, re.MULTILINE | re.DOTALL)
    assert m, "optdepends=(...) block not found in PKGBUILD"
    return [a or b for a, b in re.findall(r"'([^']+)'|\"([^\"]+)\"", m.group(1))]


def compile_and_verify_qm(ts_path: Path, out_dir: Path, lrelease: Path | None = None) -> bytes:
    """Compile a Qt .ts file via lrelease and verify 16-byte .qm magic header."""
    lr = lrelease or find_lrelease()
    qm_path = out_dir / f"{ts_path.stem}.qm"
    proc = subprocess.run(
        [str(lr), "-silent", "-nounfinished", "-removeidentical", str(ts_path), "-qm", str(qm_path)],
        text=True,
        capture_output=True,
        timeout=30,
        check=False,
    )
    assert proc.returncode == 0, (
        f"lrelease failed for {ts_path.name} (rc={proc.returncode}): {proc.stderr[:400]}"
    )
    assert qm_path.is_file(), f"lrelease did not produce {qm_path}"
    data = qm_path.read_bytes()
    assert len(data) >= 16 and data[:16] == QM_MAGIC, (
        f"Invalid .qm magic header for {ts_path.name}: {data[:16].hex()!r}"
    )
    return data


def verify_ts_plural_counts(ts_path: Path, qt_code: str) -> int:
    """Assert zero unfinished/vanished/obsolete entries and valid Qt6 <numerusform> counts."""
    allowed = QT6_PLURAL_COUNTS[qt_code]
    try:
        root = ET.parse(ts_path).getroot()
    except ET.ParseError as exc:
        raise AssertionError(f"Malformed XML in {ts_path.name}: {exc}") from exc

    plural_messages = 0
    for msg in root.iter("message"):
        tr = msg.find("translation")
        assert tr is not None, (
            f"{ts_path.name}: missing <translation> on '{msg.findtext('source')}'"
        )
        tr_type = tr.get("type")
        assert tr_type not in ("unfinished", "vanished", "obsolete"), (
            f"{ts_path.name}: message '{msg.findtext('source')}' has disallowed translation type={tr_type!r}"
        )
        if msg.get("numerus") != "yes":
            continue
        plural_messages += 1
        forms = list(tr.iter("numerusform"))
        assert len(forms) in allowed, (
            f"{ts_path.name}: plural '{msg.findtext('source')}' has {len(forms)} <numerusform> "
            f"elements, expected one of {sorted(allowed)} for locale {qt_code!r}"
        )
        assert all((f.text or "").strip() for f in forms), (
            f"{ts_path.name}: empty <numerusform> on '{msg.findtext('source')}'"
        )
    assert plural_messages >= 8, (
        f"{ts_path.name}: expected >= 8 plural messages, found {plural_messages}"
    )
    return plural_messages


_JS_REGEX_PREV_KEYWORDS = frozenset({
    "return", "case", "throw", "typeof", "void", "delete",
    "in", "instanceof", "new", "of", "else", "do", "yield", "await",
})
_JS_REGEX_PREV_CHARS = frozenset("=([{,:;!?&|^~*%<>")  # '+' and '-' handled separately for ++/--


def _js_can_start_regex(out: list[str]) -> bool:
    idx = len(out) - 1
    while idx >= 0 and out[idx].isspace():
        idx -= 1
    if idx < 0:
        return True
    ch = out[idx]
    if ch in _JS_REGEX_PREV_CHARS:
        return True
    if ch in ("+", "-"):
        return not (idx > 0 and out[idx - 1] == ch)
    if ch.isalnum() or ch in ("_", "$"):
        end = idx + 1
        while idx >= 0 and (out[idx].isalnum() or out[idx] in ("_", "$")):
            idx -= 1
        word = "".join(out[idx + 1 : end])
        return word in _JS_REGEX_PREV_KEYWORDS
    return False


def strip_qml_comments(text: str) -> str:
    """Remove // and /* */ comments while preserving JS strings, backtick templates, and regex literals."""
    out: list[str] = []
    i = 0
    n = len(text)
    in_str: str | None = None
    tpl_brace_stack: list[int] = []
    while i < n:
        ch = text[i]
        if in_str == "`":
            out.append(ch)
            if ch == "\\" and i + 1 < n:
                out.append(text[i + 1])
                i += 2
                continue
            if ch == "$" and i + 1 < n and text[i + 1] == "{":
                out.append("{")
                tpl_brace_stack.append(1)
                in_str = None
                i += 2
                continue
            if ch == "`":
                in_str = None
            i += 1
        elif in_str is not None:
            out.append(ch)
            if ch == "\\" and i + 1 < n:
                out.append(text[i + 1])
                i += 2
                continue
            # Single/double-quoted JS strings cannot span unescaped newlines
            if ch == in_str or ch in ("\n", "\r"):
                in_str = None
            i += 1
        elif ch in ('"', "'", "`"):
            in_str = ch
            out.append(ch)
            i += 1
        elif ch == "{" and tpl_brace_stack:
            tpl_brace_stack[-1] += 1
            out.append(ch)
            i += 1
        elif ch == "}" and tpl_brace_stack:
            tpl_brace_stack[-1] -= 1
            out.append(ch)
            i += 1
            if tpl_brace_stack[-1] == 0:
                tpl_brace_stack.pop()
                in_str = "`"
        elif ch == "/" and i + 1 < n and text[i + 1] == "/":
            while i < n and text[i] != "\n":
                i += 1
        elif ch == "/" and i + 1 < n and text[i + 1] == "*":
            i += 2
            newlines = 0
            while i + 1 < n and not (text[i] == "*" and text[i + 1] == "/"):
                if text[i] == "\n":
                    newlines += 1
                i += 1
            i += 2 if i + 1 < n else 1
            out.append("\n" * newlines if newlines else " ")
        elif ch == "/" and _js_can_start_regex(out):
            out.append(ch)
            i += 1
            in_class = False
            while i < n:
                rc = text[i]
                out.append(rc)
                if rc == "\\" and i + 1 < n:
                    out.append(text[i + 1])
                    i += 2
                    continue
                if rc in ("\n", "\r"):
                    i += 1
                    break
                if rc == "[" and not in_class:
                    in_class = True
                elif rc == "]" and in_class:
                    in_class = False
                elif rc == "/" and not in_class:
                    i += 1
                    break
                i += 1
        else:
            out.append(ch)
            i += 1
    return "".join(out)


_RUST_CHAR_RE = re.compile(
    r"'(?:\\(?:[nrt0\\'\"abfv]|x[0-9A-Fa-f]{2}|u\{[0-9A-Fa-f_]{1,6}\})|[^'\\\r\n])'"
)
_RUST_IDENT_CHAR = re.compile(r"[A-Za-z0-9_]")


def strip_rust_comments(text: str) -> str:
    """Remove Rust // and nested /* */ comments while preserving strings, raw strings, char literals, and lifetimes."""
    out: list[str] = []
    i = 0
    n = len(text)
    while i < n:
        ch = text[i]
        # Line comment: //, ///, //!
        if ch == "/" and i + 1 < n and text[i + 1] == "/":
            while i < n and text[i] != "\n":
                i += 1
            continue
        # Nested block comment: /* ... /* ... */ ... */
        if ch == "/" and i + 1 < n and text[i + 1] == "*":
            depth = 1
            newlines = 0
            i += 2
            while i < n and depth > 0:
                if text[i] == "/" and i + 1 < n and text[i + 1] == "*":
                    depth += 1
                    i += 2
                elif text[i] == "*" and i + 1 < n and text[i + 1] == "/":
                    depth -= 1
                    i += 2
                else:
                    if text[i] == "\n":
                        newlines += 1
                    i += 1
            out.append("\n" * newlines if newlines else " ")
            continue
        # Raw string literal: r"...", r#"..."#, br#"..."#, cr#"..."# (does not match r#ident)
        raw_start = -1
        if ch == "r" and (i == 0 or not _RUST_IDENT_CHAR.match(text[i - 1])):
            raw_start = i + 1
        elif ch in ("b", "c") and i + 1 < n and text[i + 1] == "r" and (
            i == 0 or not _RUST_IDENT_CHAR.match(text[i - 1])
        ):
            raw_start = i + 2
        if raw_start != -1:
            j = raw_start
            while j < n and text[j] == "#":
                j += 1
            if j < n and text[j] == '"':
                hashes = j - raw_start
                close_seq = '"' + ("#" * hashes)
                end_idx = text.find(close_seq, j + 1)
                if end_idx == -1:
                    out.append(text[i:])
                    break
                end_pos = end_idx + len(close_seq)
                out.append(text[i:end_pos])
                i = end_pos
                continue
        # Normal / byte / C string literal: "..."
        if ch == '"':
            out.append(ch)
            i += 1
            while i < n:
                sc = text[i]
                out.append(sc)
                if sc == "\\" and i + 1 < n:
                    out.append(text[i + 1])
                    i += 2
                    continue
                i += 1
                if sc == '"':
                    break
            continue
        # Char literal ('"', '\'', '\x22', '\u{22}') vs lifetime/label ('a, 'static, '_)
        if ch == "'":
            m_char = _RUST_CHAR_RE.match(text, i)
            if m_char:
                out.append(m_char.group(0))
                i = m_char.end()
                continue
            out.append(ch)
            i += 1
            continue
        out.append(ch)
        i += 1
    return "".join(out)


def extract_js_function(text: str, func_name: str) -> str:
    """Extract full brace-balanced body of `function <func_name>(...)[: RetType] { ... }` from QML/JS."""
    cleaned = strip_qml_comments(text)
    m = re.search(
        rf"\bfunction\s+{re.escape(func_name)}\s*\([^)]*\)\s*(?::\s*[A-Za-z0-9_.<>\[\]|\s]+)?\s*\{{",
        cleaned,
    )
    assert m, f"function {func_name}() not found"
    pos = m.end()
    depth = 1
    in_str: str | None = None
    tpl_brace_stack: list[int] = []
    seen: list[str] = ["{"]
    n = len(cleaned)
    while pos < n and depth > 0:
        ch = cleaned[pos]
        if in_str == "`":
            seen.append(ch)
            if ch == "\\" and pos + 1 < n:
                seen.append(cleaned[pos + 1])
                pos += 2
                continue
            if ch == "$" and pos + 1 < n and cleaned[pos + 1] == "{":
                seen.append("{")
                tpl_brace_stack.append(1)
                in_str = None
                pos += 2
                continue
            if ch == "`":
                in_str = None
            pos += 1
        elif in_str is not None:
            seen.append(ch)
            if ch == "\\" and pos + 1 < n:
                seen.append(cleaned[pos + 1])
                pos += 2
                continue
            if ch == in_str or ch in ("\n", "\r"):
                in_str = None
            pos += 1
        elif ch in ('"', "'", "`"):
            in_str = ch
            seen.append(ch)
            pos += 1
        elif ch == "/" and _js_can_start_regex(seen):
            seen.append(ch)
            pos += 1
            in_class = False
            while pos < n:
                rc = cleaned[pos]
                seen.append(rc)
                if rc == "\\" and pos + 1 < n:
                    seen.append(cleaned[pos + 1])
                    pos += 2
                    continue
                if rc in ("\n", "\r"):
                    pos += 1
                    break
                if rc == "[" and not in_class:
                    in_class = True
                elif rc == "]" and in_class:
                    in_class = False
                elif rc == "/" and not in_class:
                    pos += 1
                    break
                pos += 1
        elif ch == "{":
            if tpl_brace_stack:
                tpl_brace_stack[-1] += 1
            else:
                depth += 1
            seen.append(ch)
            pos += 1
        elif ch == "}":
            if tpl_brace_stack:
                tpl_brace_stack[-1] -= 1
                seen.append(ch)
                pos += 1
                if tpl_brace_stack[-1] == 0:
                    tpl_brace_stack.pop()
                    in_str = "`"
            else:
                depth -= 1
                seen.append(ch)
                pos += 1
        else:
            seen.append(ch)
            pos += 1
    assert depth == 0, f"Unclosed braces in function {func_name}()"
    return cleaned[m.end() : pos - 1]


def write_status_json(
    state_dir: Path,
    models: dict[str, dict[str, Any]],
    *,
    last: str | None = None,
    best: str | None = None,
) -> Path:
    """Write an upstream-accurate omarchy-local-ai status.json."""
    target = state_dir / "omarchy" / "agent-local" / "status.json"
    target.parent.mkdir(parents=True, exist_ok=True)
    doc = {
        "models": models,
        "share_error": "",
        "last": last,
        "ram_total_gib": 64.0,
        "best": best or last,
        "link": {"state": "none"},
    }
    target.write_text(json.dumps(doc, indent=2), encoding="utf-8")
    return target


def write_network_json(
    state_dir: Path,
    models: dict[str, dict[str, Any]],
    *,
    hosts: dict[str, dict[str, Any]] | None = None,
) -> Path:
    """Write an upstream-accurate omarchy-local-ai Tailscale network.json (no sub_state)."""
    target = state_dir / "omarchy" / "agent-local" / "network.json"
    target.parent.mkdir(parents=True, exist_ok=True)
    doc = {
        "schema": 1,
        "updated_ms": 1796000000000,
        "tailnet": True,
        "can_share": True,
        "self": "workstation",
        "hosts": hosts or {},
        "models": models,
    }
    target.write_text(json.dumps(doc, indent=2), encoding="utf-8")
    return target


def write_secret_file(path: Path, secret: str) -> Path:
    """Write a 0600 key/config regular file.

    The file is created with mode 0600 from the start (no window where the
    fixture key is readable by others) and the mode is re-applied in case the
    file already existed with wider permissions.
    """
    path.parent.mkdir(parents=True, exist_ok=True)
    mode = stat.S_IRUSR | stat.S_IWUSR
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC | os.O_NOFOLLOW, mode)
    with os.fdopen(fd, "w", encoding="utf-8") as fh:
        os.fchmod(fh.fileno(), mode)
        fh.write(secret)
    return path


def local_model_entry(
    recipe: str,
    endpoint: str,
    *,
    kind: str = "text",
    unit: str = "active",
    sub_state: str = "running",
    port: int = 11435,
    name: str | None = None,
) -> dict[str, Any]:
    return {
        "recipe": recipe,
        "kind": kind,
        "memory_kind": "ram",
        "edit": False,
        "name": name or recipe,
        "vendor": "qwen",
        "runtime": "gufo",
        "ctx": 65536 if kind == "text" else None,
        "unit": unit,
        "sub_state": sub_state,
        "result": "success",
        "port": port,
        "endpoint": endpoint,
        "shared": False,
        "fits": True,
        "fit_reason": "",
        "error": "",
    }


def remote_model_entry(
    host: str,
    recipe: str,
    endpoint: str,
    *,
    dns: str | None = None,
    paired: bool = True,
    offline: str = "",
    unit: str = "active",
    kind: str | None = "text",
) -> dict[str, Any]:
    entry: dict[str, Any] = {
        "id": f"{host}/{recipe}",
        "host": host,
        "dns": dns or f"{host}.tail12345.ts.net",
        "paired": paired,
        "endpoint": endpoint,
        "offline": offline,
        "recipe": recipe,
        "name": recipe,
        "vendor": "qwen",
        "edit": False,
        "ctx": 65536,
        "max_tokens": 16384,
        "input": ["text", "image"],
        "unit": unit,
        "error": "",
        "fits": True,
    }
    if kind is not None:
        entry["kind"] = kind
    # Intentionally NO "sub_state" field — matches upstream network.json verbatim!
    return entry


def parse_i18n_native_names(qml_text: str) -> dict[str, str]:
    """Parse `nativeNames: ({ "code": "Name", ... })` from app/qml/I18n.qml."""
    cleaned = strip_qml_comments(qml_text)
    m = re.search(r"nativeNames\s*:\s*\(\s*\{(.*?)\}\s*\)", cleaned, re.DOTALL)
    assert m, "nativeNames map not found in app/qml/I18n.qml"
    pairs = re.findall(r"""(['"])([^'"]+)\1\s*:\s*(['"])([^'"]+)\3""", m.group(1))
    return {k: v for _, k, _, v in pairs}


def assert_notify_desktop_contract(mw_raw: str) -> str:
    """Assert mutation-proof Folio & Omaview dual --action contract on MainWindow.qml::notifyDesktop()."""
    body = extract_js_function(mw_raw, "notifyDesktop")
    assert "omarchy-notification-send" in body, "notifyDesktop() must invoke omarchy-notification-send"
    assert "notify-send" in body, "notify-send fallback must remain intact"
    assert "--exec" not in body, "notifyDesktop() must NOT combine --exec with --action"
    assert "--with" not in body, "notifyDesktop() must NOT use --with across distinct file & dir paths"
    assert not re.search(r"""["']xdg-open\s+""", body), (
        "notifyDesktop() must pass 'xdg-open' and path as separate argv words, never concatenated!"
    )
    m_photo = re.search(
        r"""["']--action["']\s*,\s*qsTr\(\s*["']Open photo["']\s*\)\s*,\s*["']xdg-open["']\s*,\s*[A-Za-z_][A-Za-z0-9_.]*""",
        body,
    )
    m_folder = re.search(
        r"""["']--action["']\s*,\s*qsTr\(\s*["']Open folder["']\s*\)\s*,\s*["']xdg-open["']\s*,\s*[A-Za-z_][A-Za-z0-9_.]*""",
        body,
    )
    assert m_photo, 'notifyDesktop() must build separate-argv ["--action", qsTr("Open photo"), "xdg-open", <file>]'
    assert m_folder, 'notifyDesktop() must build separate-argv ["--action", qsTr("Open folder"), "xdg-open", <dir>]'
    assert m_photo.start() < m_folder.start(), (
        '"Open photo" must precede "Open folder" so clicking the notification card opens the photo in Omaview'
    )
    action_flags = re.findall(r"""["']--action["']""", body)
    assert 2 <= len(action_flags) <= 3, (
        f"Expected 2..3 --action flags in notifyDesktop(), found {len(action_flags)}"
    )
    assert re.search(r"""\.startsWith\(\s*["']/["']\s*\)""", body), (
        "notifyDesktop() must guard paths with .startsWith('/') before passing to --action"
    )
    m_cmd = re.search(r"""\[[^\]]*["']omarchy-notification-send["'][^\]]*\]""", body)
    assert m_cmd, "notifyDesktop() missing omarchy-notification-send command array"
    assert not re.search(r"""["']--["']""", m_cmd.group(0)), (
        "omarchy-notification-send has no '--' delimiter; must not pass '--' in cmd array"
    )
    return body


def extract_qml_property_expr(qml_text: str, prop_name: str) -> str:
    """Extract the binding expression or `{ ... }` block of a QML property (comments stripped)."""
    cleaned = strip_qml_comments(qml_text)
    m = re.search(rf"\b(?:readonly\s+)?property\s+\w+\s+{re.escape(prop_name)}\s*:", cleaned)
    assert m, f"QML property {prop_name!r} not found"
    pos = m.end()
    n = len(cleaned)
    while pos < n and cleaned[pos] in " \t":
        pos += 1
    if pos < n and cleaned[pos] == "{":
        depth = 0
        in_str: str | None = None
        tpl_brace_stack: list[int] = []
        seen: list[str] = []
        start = pos
        while pos < n:
            ch = cleaned[pos]
            if in_str == "`":
                seen.append(ch)
                if ch == "\\" and pos + 1 < n:
                    seen.append(cleaned[pos + 1])
                    pos += 2
                    continue
                if ch == "$" and pos + 1 < n and cleaned[pos + 1] == "{":
                    seen.append("{")
                    tpl_brace_stack.append(1)
                    in_str = None
                    pos += 2
                    continue
                if ch == "`":
                    in_str = None
                pos += 1
            elif in_str is not None:
                seen.append(ch)
                if ch == "\\" and pos + 1 < n:
                    seen.append(cleaned[pos + 1])
                    pos += 2
                    continue
                if ch == in_str or ch in ("\n", "\r"):
                    in_str = None
                pos += 1
            elif ch in ('"', "'", "`"):
                in_str = ch
                seen.append(ch)
                pos += 1
            elif ch == "/" and _js_can_start_regex(seen):
                seen.append(ch)
                pos += 1
                in_class = False
                while pos < n:
                    rc = cleaned[pos]
                    seen.append(rc)
                    if rc == "\\" and pos + 1 < n:
                        seen.append(cleaned[pos + 1])
                        pos += 2
                        continue
                    if rc in ("\n", "\r"):
                        pos += 1
                        break
                    if rc == "[" and not in_class:
                        in_class = True
                    elif rc == "]" and in_class:
                        in_class = False
                    elif rc == "/" and not in_class:
                        pos += 1
                        break
                    pos += 1
            elif ch == "{":
                if tpl_brace_stack:
                    tpl_brace_stack[-1] += 1
                else:
                    depth += 1
                seen.append(ch)
                pos += 1
            elif ch == "}":
                if tpl_brace_stack:
                    tpl_brace_stack[-1] -= 1
                    seen.append(ch)
                    pos += 1
                    if tpl_brace_stack[-1] == 0:
                        tpl_brace_stack.pop()
                        in_str = "`"
                else:
                    depth -= 1
                    seen.append(ch)
                    if depth == 0:
                        return cleaned[start : pos + 1].strip()
                    pos += 1
            else:
                seen.append(ch)
                pos += 1
        raise AssertionError(f"Unclosed block for QML property {prop_name!r}")

    lines = cleaned[pos:].splitlines()
    buf: list[str] = []
    depth = 0
    seen_expr: list[str] = []
    for idx, line in enumerate(lines):
        buf.append(line)
        in_str = None
        i = 0
        while i < len(line):
            ch = line[i]
            if in_str:
                seen_expr.append(ch)
                if ch == "\\" and i + 1 < len(line):
                    seen_expr.append(line[i + 1])
                    i += 2
                    continue
                if ch == in_str:
                    in_str = None
                i += 1
            elif ch in ('"', "'", "`"):
                in_str = ch
                seen_expr.append(ch)
                i += 1
            elif ch == "/" and _js_can_start_regex(seen_expr):
                seen_expr.append(ch)
                i += 1
                in_class = False
                while i < len(line):
                    rc = line[i]
                    seen_expr.append(rc)
                    if rc == "\\" and i + 1 < len(line):
                        seen_expr.append(line[i + 1])
                        i += 2
                        continue
                    if rc == "[" and not in_class:
                        in_class = True
                    elif rc == "]" and in_class:
                        in_class = False
                    elif rc == "/" and not in_class:
                        i += 1
                        break
                    i += 1
            elif ch in "([{":
                depth += 1
                seen_expr.append(ch)
                i += 1
            elif ch in ")]}":
                depth = max(0, depth - 1)
                seen_expr.append(ch)
                i += 1
            else:
                seen_expr.append(ch)
                i += 1
        seen_expr.append("\n")
        s = line.strip()
        if not s:
            continue
        ends_cont = s.endswith(("||", "&&", "?", ":", ",", "+", "(", "[", "{"))
        next_s = next((ln.strip() for ln in lines[idx + 1 :] if ln.strip()), "")
        starts_cont = next_s.startswith(("||", "&&", "?", ":", "."))
        if depth == 0 and not ends_cont and not starts_cont:
            break
    return "\n".join(buf).strip()


def parse_python_dict_literal(path: Path, var_name: str) -> dict[Any, Any]:
    """Parse a top-level dict literal `var_name = {...}` via ast.parse + ast.literal_eval."""
    src = path.read_text(encoding="utf-8")
    try:
        tree = ast.parse(src, filename=str(path))
    except SyntaxError as exc:
        raise AssertionError(f"SyntaxError parsing {path}: {exc}") from exc

    target_value: ast.AST | None = None
    for node in tree.body:
        if isinstance(node, ast.Assign):
            for tgt in node.targets:
                if isinstance(tgt, ast.Name) and tgt.id == var_name:
                    target_value = node.value
        elif isinstance(node, ast.AnnAssign):
            if isinstance(node.target, ast.Name) and node.target.id == var_name and node.value is not None:
                target_value = node.value

    assert target_value is not None, f"Top-level dict assignment {var_name!r} not found in {path}"
    try:
        val = ast.literal_eval(target_value)
    except (ValueError, SyntaxError) as exc:
        raise AssertionError(f"{var_name!r} in {path} is not a static dict literal: {exc}") from exc
    assert isinstance(val, dict), f"{var_name!r} in {path} is {type(val).__name__}, expected dict"
    return val


def extract_python_class_qt_members(path: Path, class_name: str) -> dict[str, str]:
    """Return {member_name: 'def' | 'Property'} for methods and Property(...) attrs on class_name via AST."""
    src = path.read_text(encoding="utf-8")
    try:
        tree = ast.parse(src, filename=str(path))
    except SyntaxError as exc:
        raise AssertionError(f"SyntaxError parsing {path}: {exc}") from exc

    cls_node = next(
        (n for n in tree.body if isinstance(n, ast.ClassDef) and n.name == class_name),
        None,
    )
    assert cls_node is not None, f"class {class_name} not found in {path}"

    def _is_property_call(expr: ast.AST | None) -> bool:
        if not isinstance(expr, ast.Call):
            return False
        fn = expr.func
        return (isinstance(fn, ast.Name) and fn.id == "Property") or (
            isinstance(fn, ast.Attribute) and fn.attr == "Property"
        )

    members: dict[str, str] = {}
    for stmt in cls_node.body:
        if isinstance(stmt, ast.FunctionDef):
            members[stmt.name] = "def"
        elif isinstance(stmt, ast.Assign) and _is_property_call(stmt.value):
            for tgt in stmt.targets:
                if isinstance(tgt, ast.Name):
                    members[tgt.id] = "Property"
        elif isinstance(stmt, ast.AnnAssign) and _is_property_call(stmt.value):
            if isinstance(stmt.target, ast.Name):
                members[stmt.target.id] = "Property"
    return members


def strip_hash_comments(text: str) -> str:
    """Strip `# ...` comments outside single/double quotes (safe for TOML, Bash, YAML)."""
    out_lines: list[str] = []
    for line in text.splitlines():
        in_str: str | None = None
        i = 0
        n = len(line)
        cut = n
        while i < n:
            ch = line[i]
            if in_str:
                if in_str == '"' and ch == "\\" and i + 1 < n:
                    i += 2
                    continue
                if ch == in_str:
                    in_str = None
            elif ch in ('"', "'"):
                in_str = ch
            elif ch == "#" and (i == 0 or line[i - 1].isspace()):
                cut = i
                break
            i += 1
        out_lines.append(line[:cut])
    return "\n".join(out_lines)


def strip_markdown_fenced_blocks(text: str) -> str:
    """Remove ``` and ~~~ fenced code blocks from Markdown text."""
    out: list[str] = []
    fence_char: str | None = None
    fence_len = 0
    for line in text.splitlines():
        m = re.match(r"^[ \t]{0,3}(`{3,}|~{3,})", line)
        if fence_char is None:
            if m:
                fence_char = m.group(1)[0]
                fence_len = len(m.group(1))
                continue
            out.append(line)
        else:
            if re.match(rf"^[ \t]{{0,3}}{re.escape(fence_char)}{{{fence_len},}}[ \t]*$", line):
                fence_char = None
                fence_len = 0
    return "\n".join(out)


def extract_install_cp_sources(block: str) -> list[str]:
    """Extract repo-relative source path/glob tokens from `install`/`cp` lines via shlex."""
    joined = re.sub(r"\\\n[ \t]*", " ", block)
    sources: list[str] = []
    for raw_line in joined.splitlines():
        s = raw_line.strip()
        if not s or s.startswith("#"):
            continue
        try:
            lexer = shlex.shlex(s, posix=True, punctuation_chars=";&|")
            lexer.whitespace_split = True
            lexer.commenters = "#"
            all_tokens = list(lexer)
        except ValueError:
            continue

        cmds: list[list[str]] = []
        cur: list[str] = []
        for t in all_tokens:
            if t in (";", "&&", "||", "|", "&"):
                if cur:
                    cmds.append(cur)
                    cur = []
            else:
                cur.append(t)
        if cur:
            cmds.append(cur)

        for tokens in cmds:
            if not tokens or tokens[0] not in ("install", "cp"):
                continue
            cmd = tokens[0]
            val_short = set("mtoSgZ") if cmd == "install" else set("tS")
            val_long = (
                {"--target-directory", "--mode", "--owner", "--group", "--suffix", "--context"}
                if cmd == "install"
                else {"--target-directory", "--suffix"}
            )
            has_target_dir = False
            is_dir_only = False
            positionals: list[str] = []
            end_opts = False
            i = 1
            while i < len(tokens):
                tok = tokens[i]
                if end_opts:
                    positionals.append(tok)
                    i += 1
                    continue
                if tok == "--":
                    end_opts = True
                    i += 1
                    continue
                if tok.startswith("--"):
                    if cmd == "install" and tok == "--directory":
                        is_dir_only = True
                    elif tok == "--target-directory":
                        has_target_dir = True
                        i += 2
                        continue
                    elif tok.startswith("--target-directory="):
                        has_target_dir = True
                    elif tok in val_long:
                        i += 2
                        continue
                    i += 1
                    continue
                if tok.startswith("-") and len(tok) > 1:
                    consume_next = False
                    for idx_c, ch in enumerate(tok[1:]):
                        if cmd == "install" and ch == "d":
                            is_dir_only = True
                        if ch in val_short:
                            if ch == "t":
                                has_target_dir = True
                            if idx_c == len(tok[1:]) - 1:
                                consume_next = True
                            break
                    i += 2 if consume_next else 1
                    continue
                positionals.append(tok)
                i += 1
            if is_dir_only:
                continue
            src_tokens = positionals if has_target_dir else positionals[:-1]
            for tok in src_tokens:
                if "$" in tok or tok.startswith(("dist/", "/", "target/")):
                    continue
                sources.append(tok[2:] if tok.startswith("./") else tok)
    return sources


GLASSY_WINDOW_RE = re.compile(
    r"""o\.window\(\s*(['"])\^omastudio\$\1\s*,\s*\{([^}]*)\}\s*\)""",
    re.DOTALL,
)
_GLASSY_OPACITY_RE = re.compile(
    r"""\bopacity\s*=\s*(['"])1\.0\s+override\s+1\.0\s+override\s+1\.0\s+override\1"""
)
_GLASSY_NO_BLUR_RE = re.compile(r"\bno_blur\s*=\s*true\b")
_HYPRLAND_LUA_RE = re.compile(r"\bhyprland\.lua\b", re.IGNORECASE)
_GLASSY_FORBIDDEN_FILE_RE = re.compile(r"\blooknfeel\.lua\b", re.IGNORECASE)
_TOGGLES_REF_RE = re.compile(r"\bdefault\.hypr\.toggles\b", re.IGNORECASE)
_LUA_TOGGLES_REQUIRE_RE = re.compile(
    r"""\brequire\s*(?:\(\s*(['"])default\.hypr\.toggles\1\s*\)|(['"])default\.hypr\.toggles\2)"""
)
_MD_ATX_HEADING_RE = re.compile(r"^[ \t]{0,3}#{1,6}(?:[ \t]+|$)")
_MD_SETEXT_RE = re.compile(r"^[ \t]{0,3}(?:={2,}|-{2,})[ \t]*$")
_MD_HR_RE = re.compile(r"^[ \t]{0,3}(?:(?:-[ \t]*){3,}|(?:\*[ \t]*){3,}|(?:_[ \t]*){3,})$")
_HTML_COMMENT_RE = re.compile(r"<!--.*?-->", re.DOTALL)


def _strip_md_quote_prefix(line: str) -> str:
    return re.sub(r"^(?:[ \t]*>[ \t]*)+", "", line).strip()


def _split_blockquote_prefix(line: str, max_depth: int | None = None) -> tuple[int, str]:
    depth = 0
    rest = line
    while max_depth is None or depth < max_depth:
        m = re.match(r"^[ \t]*>[ \t]?(.*)$", rest)
        if not m:
            break
        depth += 1
        rest = m.group(1)
    return depth, rest


def _is_setext_underline(lines: list[str], idx: int) -> bool:
    if idx <= 0 or not _MD_SETEXT_RE.match(lines[idx]):
        return False
    prev = lines[idx - 1]
    return bool(prev.strip()) and not _MD_ATX_HEADING_RE.match(prev) and not _MD_HR_RE.match(prev)


def _scan_lua_code(code: str) -> tuple[str, list[str]]:
    """Return (comment_stripped_code_same_len, extracted_comment_texts).

    Preserves exact string length & newlines in stripped code so match offsets stay identical.
    Extracts Lua `-- ...` / `--[=[ ... ]=]` comments plus full-line `# ...` / `// ...` headers.
    """
    out: list[str] = []
    comments: list[str] = []
    i = 0
    n = len(code)
    at_line_start = True

    while i < n:
        ch = code[i]
        if ch == "\n":
            out.append("\n")
            at_line_start = True
            i += 1
            continue

        if at_line_start and ch in (" ", "\t"):
            out.append(ch)
            i += 1
            continue

        if at_line_start and (ch == "#" or code[i : i + 2] == "//"):
            nl = code.find("\n", i)
            end = n if nl == -1 else nl
            seg = code[i:end]
            comments.append(seg)
            out.append(" " * len(seg))
            i = end
            at_line_start = False
            continue

        at_line_start = False

        if ch in ("'", '"'):
            quote = ch
            out.append(ch)
            i += 1
            while i < n:
                c = code[i]
                out.append(c)
                if c == "\\" and i + 1 < n:
                    out.append(code[i + 1])
                    i += 2
                    continue
                i += 1
                if c == quote:
                    break
            continue

        if ch == "[":
            ml = re.match(r"\[(=*)\[", code[i:])
            if ml:
                close_seq = "]" + ml.group(1) + "]"
                end_pos = code.find(close_seq, i + len(ml.group(0)))
                end = n if end_pos == -1 else end_pos + len(close_seq)
                out.append(code[i:end])
                i = end
                continue

        if code[i : i + 2] == "--":
            ml = re.match(r"\[(=*)\[", code[i + 2 :])
            if ml:
                close_seq = "]" + ml.group(1) + "]"
                end_pos = code.find(close_seq, i + 2 + len(ml.group(0)))
                end = n if end_pos == -1 else end_pos + len(close_seq)
            else:
                nl = code.find("\n", i)
                end = n if nl == -1 else nl
            seg = code[i:end]
            comments.append(seg)
            out.append("".join("\n" if c == "\n" else " " for c in seg))
            i = end
            continue

        out.append(ch)
        i += 1

    return "".join(out), comments


def _validate_glassy_rule_match(m: re.Match[str], doc_name: str) -> None:
    stripped_body, _ = _scan_lua_code(m.group(2))
    if not _GLASSY_OPACITY_RE.search(stripped_body):
        raise AssertionError(
            f'{doc_name} o.window("^omastudio$", ...) rule must specify '
            f'opacity = "1.0 override 1.0 override 1.0 override": {m.group(0)!r}'
        )
    if not _GLASSY_NO_BLUR_RE.search(stripped_body):
        raise AssertionError(
            f'{doc_name} o.window("^omastudio$", ...) rule must specify '
            f"no_blur = true: {m.group(0)!r}"
        )


_MD_LINE_LEAD_RE = re.compile(r"(?:[ \t]*>[ \t]?)*[ \t]*")
_LUA_LONG_OPEN_RE = re.compile(r"\[(=*)\[")
_INLINE_LUA_COMMENT_WIN_RE = re.compile(r"--[ \t]*o\.window\b")


def _strip_html_comments_preserve_lines(doc: str) -> str:
    """Strip HTML <!-- ... --> comments while preserving newline count for exact line numbers."""
    return _HTML_COMMENT_RE.sub(lambda m: "\n" * m.group(0).count("\n"), doc)


def _mask_outside_lua_comments(text: str) -> str:
    """Mask Lua comments in outside-of-fence Markdown while preserving length & newlines."""
    out: list[str] = []
    i = 0
    n = len(text)
    at_line_start = True

    while i < n:
        ch = text[i]
        if ch == "\n":
            out.append("\n")
            at_line_start = True
            i += 1
            continue

        if at_line_start:
            m_lead = _MD_LINE_LEAD_RE.match(text, i)
            if m_lead and m_lead.end() > i:
                lead = m_lead.group(0)
                out.append(lead)
                i = m_lead.end()
                if i >= n:
                    break
                ch = text[i]
                if ch == "\n":
                    continue

            if text[i : i + 2] == "--":
                ml = _LUA_LONG_OPEN_RE.match(text, i + 2)
                if ml:
                    close_seq = "]" + ml.group(1) + "]"
                    end_pos = text.find(close_seq, ml.end())
                    end = n if end_pos == -1 else end_pos + len(close_seq)
                else:
                    nl = text.find("\n", i)
                    end = n if nl == -1 else nl
                seg = text[i:end]
                out.append("".join("\n" if c == "\n" else " " for c in seg))
                i = end
                at_line_start = False
                continue

            if ch == "#" or text[i : i + 2] == "//":
                nl = text.find("\n", i)
                end = n if nl == -1 else nl
                out.append(" " * (end - i))
                i = end
                at_line_start = False
                continue

            at_line_start = False

        if ch == "`":
            j = i
            while j < n and text[j] == "`":
                j += 1
            k = j - i
            delim = "`" * k
            blank = text.find("\n\n", j)
            limit = n if blank == -1 else blank
            search_from = j
            close_pos = -1
            while search_from < limit:
                pos = text.find(delim, search_from, limit)
                if pos == -1:
                    break
                before_ok = pos == j or text[pos - 1] != "`"
                after_ok = pos + k == n or text[pos + k] != "`"
                if before_ok and after_ok:
                    close_pos = pos
                    break
                run_end = pos + k
                while run_end < limit and text[run_end] == "`":
                    run_end += 1
                search_from = run_end
            if close_pos != -1:
                inner = text[j:close_pos]
                stripped_inner, _ = _scan_lua_code(inner)
                out.append(delim)
                out.append(stripped_inner)
                out.append(delim)
                i = close_pos + k
                continue
            out.append(delim)
            i = j
            continue

        if text[i : i + 2] == "--":
            ml = _LUA_LONG_OPEN_RE.match(text, i + 2)
            if ml:
                close_seq = "]" + ml.group(1) + "]"
                end_pos = text.find(close_seq, ml.end())
                if end_pos != -1:
                    end = end_pos + len(close_seq)
                    seg = text[i:end]
                    out.append("".join("\n" if c == "\n" else " " for c in seg))
                    i = end
                    continue
            if _INLINE_LUA_COMMENT_WIN_RE.match(text, i):
                nl = text.find("\n", i)
                end = n if nl == -1 else nl
                out.append(" " * (end - i))
                i = end
                continue

        out.append(ch)
        i += 1

    return "".join(out)


def _outside_line_runs(n_lines: int, fenced_lines: set[int]) -> list[tuple[int, int]]:
    runs: list[tuple[int, int]] = []
    run_start: int | None = None
    for idx in range(n_lines):
        if idx not in fenced_lines:
            if run_start is None:
                run_start = idx
        else:
            if run_start is not None:
                runs.append((run_start, idx - 1))
                run_start = None
    if run_start is not None:
        runs.append((run_start, n_lines - 1))
    return runs


def _iter_active_glassy_matches(doc: str) -> list[re.Match[str]]:
    """Return all active (non-HTML-commented, non-Lua-commented) Glassy o.window matches."""
    doc_visible = _strip_html_comments_preserve_lines(doc)
    lines = doc_visible.splitlines()
    blocks = _parse_markdown_fenced_blocks(lines)
    fenced_lines: set[int] = set()
    for blk in blocks:
        fenced_lines.update(range(blk["start_line"], blk["end_line"] + 1))

    matches: list[re.Match[str]] = []
    for blk in blocks:
        stripped_code, _ = _scan_lua_code(blk["body"])
        matches.extend(GLASSY_WINDOW_RE.finditer(stripped_code))
    for seg_start, seg_end in _outside_line_runs(len(lines), fenced_lines):
        seg_text = "\n".join(lines[seg_start : seg_end + 1])
        seg_active = _mask_outside_lua_comments(seg_text)
        matches.extend(GLASSY_WINDOW_RE.finditer(seg_active))
    return matches


def assert_valid_glassy_rule(doc: str, doc_name: str) -> None:
    """Assert doc contains >= 1 active o.window('^omastudio$', { ... }) and every active rule specifies 1.0 override x3 and no_blur = true."""
    matches = _iter_active_glassy_matches(doc)
    assert matches, f'{doc_name} missing Glassy override rule o.window("^omastudio$", {{ ... }})'
    for m in matches:
        _validate_glassy_rule_match(m, doc_name)


def _parse_markdown_fenced_blocks(lines: list[str]) -> list[dict]:
    """Parse Markdown ``` and ~~~ fenced code blocks (supporting indented/blockquoted fences)."""
    blocks: list[dict] = []
    cur: dict | None = None
    i = 0
    n = len(lines)
    while i < n:
        line = lines[i]
        if cur is None:
            qdepth, content = _split_blockquote_prefix(line)
            m = re.match(r"^[ \t]*(`{3,}|~{3,})(.*)$", content)
            if m:
                fence = m.group(1)
                fchar = fence[0]
                info = m.group(2)
                if not (fchar == "`" and "`" in info):
                    cur = {
                        "fence_char": fchar,
                        "fence_len": len(fence),
                        "quote_depth": qdepth,
                        "info": info.strip(),
                        "start_line": i,
                        "end_line": i,
                        "body_lines": [],
                    }
                    i += 1
                    continue
            i += 1
            continue

        qdepth, _ = _split_blockquote_prefix(line)
        if cur["quote_depth"] > 0 and qdepth < cur["quote_depth"]:
            cur["end_line"] = i - 1
            cur["body"] = "\n".join(cur["body_lines"])
            blocks.append(cur)
            cur = None
            continue

        _, body_line = _split_blockquote_prefix(line, max_depth=cur["quote_depth"])
        if re.match(
            rf"^[ \t]*{re.escape(cur['fence_char'])}{{{cur['fence_len']},}}[ \t]*$",
            body_line,
        ):
            cur["end_line"] = i
            cur["body"] = "\n".join(cur["body_lines"])
            blocks.append(cur)
            cur = None
            i += 1
            continue

        cur["body_lines"].append(body_line)
        i += 1

    if cur is not None:
        cur["end_line"] = n - 1
        cur["body"] = "\n".join(cur["body_lines"])
        blocks.append(cur)
    return blocks


def _preceding_section_lines(
    lines: list[str], before_idx: int, fenced_lines: set[int]
) -> list[str]:
    collected: list[str] = []
    idx = before_idx - 1
    while idx >= 0:
        if idx in fenced_lines:
            break
        ln = lines[idx]
        if _is_setext_underline(lines, idx):
            collected.append(ln)
            if (idx - 1) not in fenced_lines:
                collected.append(lines[idx - 1])
            break
        if _MD_HR_RE.match(ln):
            break
        collected.append(ln)
        if _MD_ATX_HEADING_RE.match(ln):
            break
        idx -= 1
    collected.reverse()
    return collected


def _following_note_lines(
    lines: list[str], after_idx: int, fenced_lines: set[int]
) -> list[str]:
    collected: list[str] = []
    seen_text = False
    for idx in range(after_idx + 1, len(lines)):
        if idx in fenced_lines:
            break
        ln = lines[idx]
        if _MD_ATX_HEADING_RE.match(ln) or _MD_HR_RE.match(ln):
            break
        if idx + 1 < len(lines) and _is_setext_underline(lines, idx + 1):
            break
        if not ln.strip():
            if seen_text:
                break
            continue
        seen_text = True
        collected.append(ln)
    return collected


def _last_nonblank_before(
    lines: list[str], before_idx: int, fenced_lines: set[int]
) -> int | None:
    for idx in range(before_idx - 1, -1, -1):
        if idx in fenced_lines:
            return None
        if _is_setext_underline(lines, idx):
            return (idx - 1) if (idx - 1) not in fenced_lines else None
        if _MD_HR_RE.match(lines[idx]):
            return None
        if lines[idx].strip():
            return idx
    return None


def _is_wrapped_continuation_of(lines: list[str], idx: int, qdepth: int) -> bool:
    """Return True if lines[idx] is a hard-wrapped continuation of lines[idx - 1] at the same quote depth."""
    if idx <= 0:
        return False
    cur_qdepth, cur_content = _split_blockquote_prefix(lines[idx])
    cur_s = cur_content.strip()
    if cur_qdepth != qdepth or not cur_s or re.match(r"^(?:[-*+]\s+|\d+[.)]\s+)", cur_s):
        return False
    prev_raw = lines[idx - 1]
    prev_qdepth, prev_content = _split_blockquote_prefix(prev_raw)
    prev_s = prev_content.strip()
    return (
        prev_qdepth == qdepth
        and bool(prev_s)
        and not re.match(r"^(?:#|--|//)", prev_s)
        and not _MD_HR_RE.match(prev_raw)
        and not _is_setext_underline(lines, idx - 1)
        and not prev_s.endswith((".", "!", "?", ":", ";"))
    )


def _is_looknfeel_code_label(lines: list[str], idx: int) -> bool:
    """Pure structural check: is lines[idx] a heading, comment header, bold label,
    colon-terminated code-block caption, or bare path targeting looknfeel.lua
    (without naming hyprland.lua or default.hypr.toggles)? Zero bilingual prose-NLP regexes.
    """
    raw = lines[idx]
    if not _GLASSY_FORBIDDEN_FILE_RE.search(raw):
        return False
    if _HYPRLAND_LUA_RE.search(raw):
        return False
    if _TOGGLES_REF_RE.search(raw):
        return False

    qdepth, s_raw = _split_blockquote_prefix(raw)
    s = s_raw.strip()
    if not s:
        return False

    if re.match(r"^(?:#|--|//)", s) or (
        idx + 1 < len(lines) and _is_setext_underline(lines, idx + 1)
    ):
        return True

    item = re.sub(r"^(?:[-*+]\s+|\d+[.)]\s+)", "", s).strip()

    m_emph = re.match(r"^(\*\*|__|[*_])(.+?)\1\s*(:?)$", item)
    if m_emph:
        inner = m_emph.group(2).strip()
        has_colon = bool(m_emph.group(3)) or inner.endswith(":")
        if has_colon:
            return True
        if not inner.endswith((".", "!", "?")) and len(inner.split()) <= 5:
            return True

    # Wrapped paragraph continuation whose earlier line(s) in the same unwrapped sentence
    # already reference hyprland.lua or default.hypr.toggles (e.g. hard-wrapped 2-line intro
    # ending with `(not looknfeel.lua):`).
    if _is_wrapped_continuation_of(lines, idx, qdepth):
        p = idx - 1
        while True:
            if _HYPRLAND_LUA_RE.search(lines[p]) or _TOGGLES_REF_RE.search(lines[p]):
                return False
            if not _is_wrapped_continuation_of(lines, p, qdepth):
                break
            p -= 1

    if item.endswith(":"):
        core = item[:-1].strip()
        toks = core.split()
        if len(toks) <= 8 or any(_GLASSY_FORBIDDEN_FILE_RE.search(t) for t in toks[-3:]):
            return True

    if _is_wrapped_continuation_of(lines, idx, qdepth):
        return False

    if (
        re.search(r"\blooknfeel\.lua[`*_]*$", item, re.IGNORECASE)
        and not re.search(r"\blooknfeel\.lua[`*_]*[.!?]$", item, re.IGNORECASE)
        and len(item.split()) <= 4
    ):
        return True

    return False


def assert_glassy_doc_structure(
    doc: str, doc_name: str, *, require_rule: bool
) -> None:
    """Pure Markdown & Code-Block Structural Ownership validator for Glassy docs (zero NLP)."""
    doc_visible = _strip_html_comments_preserve_lines(doc)
    lines = doc_visible.splitlines()
    blocks = _parse_markdown_fenced_blocks(lines)
    fenced_lines: set[int] = set()
    for blk in blocks:
        fenced_lines.update(range(blk["start_line"], blk["end_line"] + 1))

    total_matches = 0

    # Pass 1: Every fenced code block containing active (non-commented) o.window("^omastudio$", ...)
    for blk in blocks:
        body = blk["body"]
        stripped_code, comments = _scan_lua_code(body)
        matches = list(GLASSY_WINDOW_RE.finditer(stripped_code))
        if not matches:
            continue
        total_matches += len(matches)

        for m in matches:
            _validate_glassy_rule_match(m, doc_name)

        # Rule A: Neither fence info string nor any comment inside the code block may mention looknfeel.lua
        if _GLASSY_FORBIDDEN_FILE_RE.search(blk["info"]):
            raise AssertionError(
                f"{doc_name} Glassy code block (line {blk['start_line'] + 1}) fence info "
                f"mentions looknfeel.lua: {blk['info']!r}"
            )
        bad_comments = [c.strip() for c in comments if _GLASSY_FORBIDDEN_FILE_RE.search(c)]
        if bad_comments:
            raise AssertionError(
                f"{doc_name} Glassy code block (line {blk['start_line'] + 1}) contains "
                f"looknfeel.lua comment(s): {bad_comments}"
            )

        # Active require("default.hypr.toggles") inside the code block must precede o.window
        first_win_start = matches[0].start()
        for req_m in _LUA_TOGGLES_REQUIRE_RE.finditer(stripped_code):
            if req_m.start() > first_win_start:
                raise AssertionError(
                    f'{doc_name} Glassy code block (line {blk["start_line"] + 1}) calls '
                    f'require("default.hypr.toggles") AFTER o.window("^omastudio$", ...)'
                )

        # Rule B: Introducing Markdown section context (+ code before first active o.window)
        preceding_md = "\n".join(_preceding_section_lines(lines, blk["start_line"], fenced_lines))
        following_md = "\n".join(_following_note_lines(lines, blk["end_line"], fenced_lines))
        code_before = body[:first_win_start]
        before_ctx = preceding_md + "\n" + code_before
        toggles_ctx = before_ctx + "\n" + following_md

        if not _HYPRLAND_LUA_RE.search(before_ctx):
            raise AssertionError(
                f"{doc_name} Glassy code block (line {blk['start_line'] + 1}) is not "
                f"introduced with target file hyprland.lua"
            )
        if not _TOGGLES_REF_RE.search(toggles_ctx):
            raise AssertionError(
                f"{doc_name} Glassy code block (line {blk['start_line'] + 1}) is missing "
                f'require("default.hypr.toggles") / default.hypr.toggles load-order context'
            )

        # Rule C: Immediately preceding non-blank line must not be a looknfeel.lua heading/label
        label_idx = _last_nonblank_before(lines, blk["start_line"], fenced_lines)
        if label_idx is not None and _is_looknfeel_code_label(lines, label_idx):
            raise AssertionError(
                f"{doc_name} Glassy code block (line {blk['start_line'] + 1}) is preceded by "
                f"a looknfeel.lua heading/label: {lines[label_idx].strip()!r}"
            )

    # Pass 2: Any active unfenced o.window("^omastudio$", ...) occurrences (indented/bare/inline)
    outside_runs = _outside_line_runs(len(lines), fenced_lines)

    def _is_unfenced_code_line(ln: str) -> bool:
        _, c = _split_blockquote_prefix(ln)
        return bool(re.match(r"^(?: {4,}|\t|[ \t]*(?:--|//))", c))

    for seg_start, seg_end in outside_runs:
        seg_text = "\n".join(lines[seg_start : seg_end + 1])
        seg_active = _mask_outside_lua_comments(seg_text)
        for m in GLASSY_WINDOW_RE.finditer(seg_active):
            total_matches += 1
            _validate_glassy_rule_match(m, doc_name)

            m_start_line = seg_start + seg_active[: m.start()].count("\n")
            m_end_line = seg_start + seg_active[: m.end()].count("\n")

            line_start_off = seg_text.rfind("\n", 0, m.start()) + 1
            line_end_off = seg_text.find("\n", m.end())
            if line_end_off == -1:
                line_end_off = len(seg_text)
            raw_prefix = seg_text[line_start_off : m.start()]
            raw_suffix = seg_text[m.end() : line_end_off]

            _, prefix_content = _split_blockquote_prefix(raw_prefix)
            suffix_clean = re.sub(r"--.*$", "", raw_suffix).strip().lstrip(";").strip()
            is_inline = bool(prefix_content.strip()) or bool(suffix_clean)

            if is_inline:
                raw_match_text = seg_text[m.start() : m.end()]
                _, m_comments = _scan_lua_code(raw_match_text)
                bad_m_comments = [c.strip() for c in m_comments if _GLASSY_FORBIDDEN_FILE_RE.search(c)]
                if bad_m_comments:
                    raise AssertionError(
                        f"{doc_name} inline Glassy rule (line {m_start_line + 1}) contains "
                        f"looknfeel.lua comment(s): {bad_m_comments}"
                    )

                prefix_label = prefix_content.strip().rstrip("`").strip()
                if prefix_label and _is_looknfeel_code_label([prefix_label], 0):
                    raise AssertionError(
                        f"{doc_name} inline Glassy rule (line {m_start_line + 1}) is preceded by "
                        f"a looknfeel.lua label: {prefix_label!r}"
                    )

                para_start = m_start_line
                while (
                    para_start > seg_start
                    and lines[para_start - 1].strip()
                    and not _MD_ATX_HEADING_RE.match(lines[para_start - 1])
                    and not _MD_HR_RE.match(lines[para_start - 1])
                    and not _is_setext_underline(lines, para_start - 1)
                ):
                    para_start -= 1
                para_end = m_end_line
                while (
                    para_end < seg_end
                    and lines[para_end + 1].strip()
                    and not _MD_ATX_HEADING_RE.match(lines[para_end + 1])
                    and not _MD_HR_RE.match(lines[para_end + 1])
                    and not _is_setext_underline(lines, para_end + 1)
                ):
                    para_end += 1

                preceding_lines = _preceding_section_lines(lines, para_start, fenced_lines)
                para_lines = lines[para_start : para_end + 1]
                ctx = "\n".join(preceding_lines + para_lines)
                if not _HYPRLAND_LUA_RE.search(ctx):
                    raise AssertionError(
                        f"{doc_name} inline Glassy rule (line {m_start_line + 1}) is not "
                        f"associated with hyprland.lua"
                    )
                if not _TOGGLES_REF_RE.search(ctx):
                    raise AssertionError(
                        f"{doc_name} inline Glassy rule (line {m_start_line + 1}) is missing "
                        f'require("default.hypr.toggles") / default.hypr.toggles context'
                    )
                label_idx = _last_nonblank_before(lines, para_start, fenced_lines)
                if label_idx is not None and _is_looknfeel_code_label(lines, label_idx):
                    raise AssertionError(
                        f"{doc_name} inline Glassy rule (line {m_start_line + 1}) is under "
                        f"a looknfeel.lua heading/label: {lines[label_idx].strip()!r}"
                    )
            else:
                code_start = m_start_line
                while code_start > seg_start:
                    prev_ln = lines[code_start - 1]
                    if _is_unfenced_code_line(prev_ln):
                        code_start -= 1
                    elif (
                        not prev_ln.strip()
                        and code_start - 2 >= seg_start
                        and _is_unfenced_code_line(lines[code_start - 2])
                    ):
                        code_start -= 1
                    else:
                        break

                code_end = m_end_line
                while code_end < seg_end:
                    if _is_unfenced_code_line(lines[code_end + 1]):
                        code_end += 1
                    else:
                        break

                snippet_lines = [
                    _split_blockquote_prefix(lines[k])[1]
                    for k in range(code_start, code_end + 1)
                ]
                snippet_code = "\n".join(snippet_lines)
                stripped_snip, comments = _scan_lua_code(snippet_code)

                bad_comments = [c.strip() for c in comments if _GLASSY_FORBIDDEN_FILE_RE.search(c)]
                if bad_comments:
                    raise AssertionError(
                        f"{doc_name} unfenced Glassy snippet (line {code_start + 1}) contains "
                        f"looknfeel.lua comment(s): {bad_comments}"
                    )

                snip_win = GLASSY_WINDOW_RE.search(stripped_snip)
                win_off = snip_win.start() if snip_win else 0
                for req_m in _LUA_TOGGLES_REQUIRE_RE.finditer(stripped_snip):
                    if req_m.start() > win_off:
                        raise AssertionError(
                            f'{doc_name} unfenced Glassy snippet (line {code_start + 1}) calls '
                            f'require("default.hypr.toggles") AFTER o.window("^omastudio$", ...)'
                        )

                preceding_md = "\n".join(_preceding_section_lines(lines, code_start, fenced_lines))
                following_md = "\n".join(_following_note_lines(lines, code_end, fenced_lines))
                before_ctx = preceding_md + "\n" + snippet_code[:win_off]
                toggles_ctx = before_ctx + "\n" + following_md
                if not _HYPRLAND_LUA_RE.search(before_ctx):
                    raise AssertionError(
                        f"{doc_name} unfenced Glassy snippet (line {code_start + 1}) is not "
                        f"introduced with target file hyprland.lua"
                    )
                if not _TOGGLES_REF_RE.search(toggles_ctx):
                    raise AssertionError(
                        f"{doc_name} unfenced Glassy snippet (line {code_start + 1}) is missing "
                        f'require("default.hypr.toggles") / default.hypr.toggles load-order context'
                    )

                label_idx = _last_nonblank_before(lines, code_start, fenced_lines)
                if label_idx is not None and _is_looknfeel_code_label(lines, label_idx):
                    raise AssertionError(
                        f"{doc_name} unfenced Glassy snippet (line {code_start + 1}) is preceded by "
                        f"a looknfeel.lua heading/label: {lines[label_idx].strip()!r}"
                    )

    if require_rule and total_matches == 0:
        raise AssertionError(
            f'{doc_name} must document the Glassy o.window("^omastudio$", {{ ... }}) '
            f"override rule (prevents vacuous pass)"
        )


def _unwrap_yaml_quoted_scalar(val: str) -> str:
    """If val is a single YAML double- or single-quoted scalar, unwrap and unescape it."""
    if len(val) >= 2 and val[0] == '"':
        out: list[str] = []
        i = 1
        n = len(val)
        while i < n:
            ch = val[i]
            if ch == "\\" and i + 1 < n:
                nxt = val[i + 1]
                out.append("\n" if nxt == "n" else "\t" if nxt == "t" else nxt)
                i += 2
                continue
            if ch == '"':
                return "".join(out) if i == n - 1 else val
            out.append(ch)
            i += 1
        return val
    if len(val) >= 2 and val[0] == "'":
        out = []
        i = 1
        n = len(val)
        while i < n:
            ch = val[i]
            if ch == "'":
                if i + 1 < n and val[i + 1] == "'":
                    out.append("'")
                    i += 2
                    continue
                return "".join(out) if i == n - 1 else val
            out.append(ch)
            i += 1
        return val
    return val


def _extract_yaml_run_scripts(job_yaml: str) -> list[str]:
    """Extract ONLY `run:` command bodies (single-line, folded `>`, literal `|`) from job YAML."""
    lines = strip_hash_comments(job_yaml).splitlines()
    scripts: list[str] = []
    i = 0
    n = len(lines)

    while i < n:
        line = lines[i]
        m_run = re.match(r"^([ \t]*(?:-[ \t]+)?)run:[ \t]*(.*)$", line)
        if not m_run:
            # Skip non-`run:` block scalars (`name: |`, `NOTES: >`, etc.) and non-step nested
            # mappings (`env:`, `with:`, etc.) so metadata resembling `run: ...` is never scanned.
            m_skip = re.match(
                r"^([ \t]*(?:-[ \t]+)?)(?:[^:\n]+:[ \t]*[|>](?:[+-]?\d*|\d*[+-]?)|"
                r"(?:env|with|outputs|permissions|strategy|container|services):)[ \t]*$",
                line,
            )
            if m_skip:
                skip_indent = len(m_skip.group(1))
                i += 1
                while i < n:
                    nxt = lines[i]
                    if not nxt.strip():
                        i += 1
                        continue
                    if len(nxt) - len(nxt.lstrip(" \t")) <= skip_indent:
                        break
                    i += 1
                continue
            i += 1
            continue

        key_indent = len(m_run.group(1))
        rhs = m_run.group(2).strip()
        i += 1

        m_blk = re.match(r"^([|>])(?:[+-]?\d*|\d*[+-]?)$", rhs)
        if m_blk:
            style = m_blk.group(1)
            if style == ">":
                folded: list[str] = []
                para: list[str] = []
                while i < n:
                    nxt = lines[i]
                    if not nxt.strip():
                        if para:
                            folded.append(" ".join(para))
                            para = []
                        i += 1
                        continue
                    if len(nxt) - len(nxt.lstrip(" \t")) <= key_indent:
                        break
                    para.append(nxt.strip())
                    i += 1
                if para:
                    folded.append(" ".join(para))
                scripts.append("\n".join(folded))
            else:
                literal: list[str] = []
                while i < n:
                    nxt = lines[i]
                    if not nxt.strip():
                        literal.append("")
                        i += 1
                        continue
                    if len(nxt) - len(nxt.lstrip(" \t")) <= key_indent:
                        break
                    literal.append(nxt)
                    i += 1
                scripts.append("\n".join(literal))
            continue

        # Single-line or multi-line plain/quoted YAML scalar value for `run:`.
        parts: list[str] = [rhs] if rhs else []
        while i < n:
            nxt = lines[i]
            if not nxt.strip():
                i += 1
                continue
            if len(nxt) - len(nxt.lstrip(" \t")) <= key_indent:
                break
            parts.append(nxt.strip())
            i += 1
        if parts:
            scripts.append(_unwrap_yaml_quoted_scalar(" ".join(parts)))

    return scripts


def has_strict_cargo_clippy(job_yaml: str) -> bool:
    """Check a job `run:` step executes `cargo clippy` with --locked, --workspace, --all-targets and -D warnings (any order)."""
    for script in _extract_yaml_run_scripts(job_yaml):
        active = strip_hash_comments(script)
        joined = re.sub(r"\\\n[ \t]*", " ", active)
        for line in joined.splitlines():
            for seg in re.split(r"&&|\|\||[;|]", line):
                m_clippy = re.search(r"\bcargo\s+clippy\b", seg)
                if not m_clippy:
                    continue
                clippy_cmd = seg[m_clippy.end() :]
                parts = re.split(r"\s+--\s+", clippy_cmd, maxsplit=1)
                if len(parts) != 2:
                    continue
                before, after = parts
                if (
                    re.search(r"(?:^|\s)--locked(?:\s|$)", before)
                    and re.search(r"(?:^|\s)--workspace(?:\s|$)", before)
                    and re.search(r"(?:^|\s)--all-targets(?:\s|$)", before)
                    and re.search(
                        r"""(?:^|\s)(?:-D\s*warnings|--deny(?:=|\s+)warnings)(?:\s|["')]|$)""",
                        after,
                    )
                ):
                    return True
    return False


def job_invokes_engine_subcommand(job_yaml: str, subcmd: str) -> bool:
    """Check job invokes `omastudio-engine <subcmd>` directly, via a shell variable, or via a DRY `for` loop."""
    active = strip_hash_comments(job_yaml)
    joined = re.sub(r"\\\n[ \t]*", " ", active)
    if re.search(rf'omastudio-engine["\']?\s+{re.escape(subcmd)}\b', joined):
        return True
    engine_vars = re.findall(r'\b([A-Za-z_][A-Za-z0-9_]*)=[^\n]*omastudio-engine', joined)
    for var in engine_vars:
        if re.search(rf'["\']?\$\{{?{re.escape(var)}\}}?["\']?\s+{re.escape(subcmd)}\b', joined):
            return True
    for m in re.finditer(
        r'\bfor\s+([A-Za-z_][A-Za-z0-9_]*)\s+in\s+([^;\n]+)(.*?)\bdone\b',
        joined,
        re.DOTALL,
    ):
        lvar, items, body = m.group(1), m.group(2), m.group(3)
        if not re.search(rf'\b{re.escape(subcmd)}\b', items):
            continue
        var_ref = rf'["\']?\$\{{?{re.escape(lvar)}\}}?["\']?'
        if re.search(rf'omastudio-engine["\']?\s+{var_ref}', body):
            return True
        for evar in engine_vars:
            if re.search(rf'["\']?\$\{{?{re.escape(evar)}\}}?["\']?\s+{var_ref}', body):
                return True
    return False
