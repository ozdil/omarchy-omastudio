"""Comprehensive Milestone M5 audit verification tests.

Covers all 13 M5 findings (O-10, O-11, O-12, O-21, D-22, D-24, D-25, D-26,
D-27, D-28, D-29, D-30, D-31) plus CHANGELOG.md using Python stdlib only.
"""

from __future__ import annotations

import html
import importlib.util
import json
import os
import re
import stat
import subprocess
import sys
import tempfile
import tomllib
import unittest
from html.parser import HTMLParser
from pathlib import Path
from typing import Any
from urllib.parse import urlparse

REPO_ROOT = Path(__file__).resolve().parents[2]
PINNED_ARCH_IMAGE = (
    "archlinux:base-devel@sha256:"
    "25f10772416c8021a1a6bbdc2598c76b71645cc405335b52c02d13bdf37059a3"
)

ALL_18_PROHIBITED_VARS = (
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
    "LD_AUDIT",
    "LD_DYNAMIC_WEAK",
    "GCONV_PATH",
    "RUSTC_WRAPPER",
    "CARGO_BUILD_RUSTC_WRAPPER",
    "RUSTFLAGS",
    "CARGO_ENCODED_RUSTFLAGS",
    "CARGO_HOME",
    "RUSTC",
    "CC",
    "CXX",
    "BASH_ENV",
    "ENV",
    "QT_PLUGIN_PATH",
    "QML_IMPORT_PATH",
    "QML2_IMPORT_PATH",
)

ESLINT_GLOBALS = (
    "window,document,localStorage,HTMLElement,HTMLDialogElement,"
    "ResizeObserver,IntersectionObserver,CSS,URLSearchParams,"
    "navigator,requestAnimationFrame,WeakMap,setTimeout,clearTimeout"
)
ESLINT_RULES = (
    '{"no-undef":"error","no-unused-vars":"error","no-eval":"error",'
    '"no-implied-eval":"error","no-script-url":"error"}'
)


def _load_module(name: str, path: Path) -> Any:
    """Load a Python module from an explicit path without writing .pyc caches."""
    if name in sys.modules:
        return sys.modules[name]
    prev_flag = sys.dont_write_bytecode
    sys.dont_write_bytecode = True
    try:
        spec = importlib.util.spec_from_file_location(name, path)
        if spec is None or spec.loader is None:
            raise RuntimeError(f"Unable to load module spec from {path}")
        mod = importlib.util.module_from_spec(spec)
        sys.modules[name] = mod
        spec.loader.exec_module(mod)
        return mod
    except BaseException:
        sys.modules.pop(name, None)
        raise
    finally:
        sys.dont_write_bytecode = prev_flag


def _launcher_sandbox_cls() -> Any:
    helpers_mod = _load_module("_m5_e2e_helpers", REPO_ROOT / "tests" / "e2e" / "helpers.py")
    return helpers_mod.LauncherSandbox


def _load_yaml(path: Path) -> Any:
    """Parse YAML in-process when PyYAML is available, else via /usr/bin/python3."""
    try:
        import yaml  # type: ignore[import-untyped]

        return yaml.safe_load(path.read_text(encoding="utf-8"))
    except ImportError:
        py = "/usr/bin/python3" if Path("/usr/bin/python3").is_file() else sys.executable
        proc = subprocess.run(
            [
                py,
                "-B",
                "-c",
                (
                    "import json, sys, yaml; "
                    "data = yaml.safe_load(open(sys.argv[1], encoding='utf-8')); "
                    "print(json.dumps(data))"
                ),
                str(path),
            ],
            capture_output=True,
            text=True,
            check=True,
            timeout=15,
        )
        return json.loads(proc.stdout)


def _write_exec(path: Path, content: str) -> None:
    path.write_text(content, encoding="utf-8")
    path.chmod(0o755)


class _SiteHtmlInspector(HTMLParser):
    """Parse site/index.html for CSP/script/link checks, archive panel, and [data-i18n]."""

    def __init__(self) -> None:
        super().__init__(convert_charrefs=False)
        self.head_order: list[str] = []
        self.metas: list[dict[str, str | None]] = []
        self.links: list[dict[str, str | None]] = []
        self.scripts: list[tuple[dict[str, str | None], str]] = []
        self.inline_event_attrs: list[tuple[str, str]] = []
        self.inline_style_tags: list[str] = []
        self.copy_buttons: list[str] = []

        self._in_head = False
        self._cur_script_attrs: dict[str, str | None] | None = None
        self._cur_script_body: list[str] = []

        # Archive tab panel tracking
        self._in_archive_panel = False
        self._archive_panel_depth = 0
        self.archive_data_copy: str | None = None
        self._in_archive_pre_code = False
        self._archive_pre_code_parts: list[str] = []
        self._in_archive_pre = False

        # [data-i18n] element tracking (elements are non-nested in index.html)
        self._i18n_key: str | None = None
        self._i18n_depth = 0
        self._i18n_chunks: list[str] = []
        self.i18n_elements: list[tuple[str, str]] = []

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        attr_map = dict(attrs)
        for k, _ in attrs:
            if k.lower().startswith("on"):
                self.inline_event_attrs.append((tag, k))
            if k.lower() == "style":
                self.inline_style_tags.append(tag)

        if tag == "head":
            self._in_head = True
        elif tag == "meta":
            self.metas.append(attr_map)
            if self._in_head:
                http_eq = (attr_map.get("http-equiv") or "").lower()
                name = (attr_map.get("name") or "").lower()
                if http_eq == "content-security-policy":
                    self.head_order.append("meta:csp")
                elif name == "referrer":
                    self.head_order.append("meta:referrer")
                elif name == "color-scheme":
                    self.head_order.append("meta:color-scheme")
        elif tag == "link":
            self.links.append(attr_map)
        elif tag == "script":
            self._cur_script_attrs = attr_map
            self._cur_script_body = []
            if self._in_head:
                self.head_order.append(f"script:{attr_map.get('src') or '<inline>'}")

        if "data-copy" in attr_map and attr_map["data-copy"] is not None:
            decoded_copy = html.unescape(attr_map["data-copy"])
            self.copy_buttons.append(decoded_copy)
            if self._in_archive_panel:
                self.archive_data_copy = decoded_copy

        if tag == "div" and attr_map.get("aria-labelledby") == "tab-archive":
            self._in_archive_panel = True
            self._archive_panel_depth = 1
        elif self._in_archive_panel:
            if tag == "div":
                self._archive_panel_depth += 1
            elif tag == "pre":
                self._in_archive_pre = True
            elif tag == "code" and self._in_archive_pre:
                self._in_archive_pre_code = True

        if self._i18n_key is not None:
            self._i18n_depth += 1
            self._i18n_chunks.append(f"<{tag}>")
        elif (i18n_val := attr_map.get("data-i18n")):
            self._i18n_key = i18n_val
            self._i18n_depth = 1
            self._i18n_chunks = []

    def handle_endtag(self, tag: str) -> None:
        if tag == "head":
            self._in_head = False
        elif tag == "script" and self._cur_script_attrs is not None:
            self.scripts.append((self._cur_script_attrs, "".join(self._cur_script_body)))
            self._cur_script_attrs = None
            self._cur_script_body = []

        if self._in_archive_panel:
            if tag == "code" and self._in_archive_pre_code:
                self._in_archive_pre_code = False
            elif tag == "pre" and self._in_archive_pre:
                self._in_archive_pre = False
            elif tag == "div":
                self._archive_panel_depth -= 1
                if self._archive_panel_depth == 0:
                    self._in_archive_panel = False

        if self._i18n_key is not None:
            self._i18n_depth -= 1
            if self._i18n_depth == 0:
                raw_inner = "".join(self._i18n_chunks)
                self.i18n_elements.append((self._i18n_key, raw_inner))
                self._i18n_key = None
                self._i18n_chunks = []
            else:
                self._i18n_chunks.append(f"</{tag}>")

    def handle_data(self, data: str) -> None:
        if self._cur_script_attrs is not None:
            self._cur_script_body.append(data)
        if self._in_archive_pre_code:
            self._archive_pre_code_parts.append(data)
        if self._i18n_key is not None:
            self._i18n_chunks.append(data)

    def handle_entityref(self, name: str) -> None:
        raw = f"&{name};"
        if self._in_archive_pre_code:
            self._archive_pre_code_parts.append(html.unescape(raw))
        if self._i18n_key is not None:
            self._i18n_chunks.append(raw)

    def handle_charref(self, name: str) -> None:
        raw = f"&#{name};"
        if self._in_archive_pre_code:
            self._archive_pre_code_parts.append(html.unescape(raw))
        if self._i18n_key is not None:
            self._i18n_chunks.append(raw)

    @property
    def archive_pre_code(self) -> str:
        return "".join(self._archive_pre_code_parts)


def _normalize_html_ws(snippet: str) -> str:
    return re.sub(r"\s+", " ", snippet).strip()


class TestM5LaunchersAndCapture(unittest.TestCase):
    """Behavioral and static tests for O-10, O-21, D-22, D-24, and D-26."""

    def test_o10_loader_rejection_all_3_scripts(self) -> None:
        launcher_sandbox = _launcher_sandbox_cls()
        with launcher_sandbox() as sb:
            for script in ("omastudio", "omastudio-status", "omastudio-dashboard"):
                args = [] if script == "omastudio-status" else ["--version"]
                for var in (
                    "LD_PRELOAD",
                    "LD_LIBRARY_PATH",
                    "LD_AUDIT",
                    "LD_DYNAMIC_WEAK",
                    "GCONV_PATH",
                ):
                    proc = sb.run(args, env_overrides={var: "/tmp/evil.so"}, script=script)
                    self.assertEqual(
                        proc.returncode,
                        1,
                        f"{script} failed to reject {var}: rc={proc.returncode} stderr={proc.stderr!r}",
                    )
                    self.assertIn("Security Error", proc.stderr, f"{script} missing Security Error for {var}")

                # LD_DYNAMIC_WEAK activates even when set to the empty string in glibc ld.so
                proc_empty = sb.run(args, env_overrides={"LD_DYNAMIC_WEAK": ""}, script=script)
                self.assertEqual(
                    proc_empty.returncode,
                    1,
                    f"{script} failed to reject empty LD_DYNAMIC_WEAK: stderr={proc_empty.stderr!r}",
                )
                self.assertIn("Security Error", proc_empty.stderr)

    def test_o10_secure_env_never_bypasses_and_never_leaks(self) -> None:
        launcher_sandbox = _launcher_sandbox_cls()
        with launcher_sandbox() as sb:
            # 1. OMASTUDIO_SECURE_ENV=1 without prohibited vars MUST still sanitize PATH,
            #    strip untrusted vars, and omit OMASTUDIO_SECURE_ENV from child env.
            checks: list[tuple[str, list[str]]] = [
                ("omastudio", ["--version"]),
                ("omastudio-status", []),
                ("omastudio-dashboard", ["--version"]),
            ]
            for script, args in checks:
                res = sb.run_stub_json(
                    args,
                    env_overrides={
                        "OMASTUDIO_SECURE_ENV": "1",
                        "PATH": "/tmp/evil_bin:/usr/bin",
                        "UNTRUSTED_LEAK": "secret_value",
                        "QT_QUICK_CONTROLS_STYLE": "Fusion",
                    },
                    script=script,
                )
                cenv = res["env"]
                self.assertTrue(
                    cenv["PATH"].startswith(f"{sb.home}/.local/share/omarchy/agent-accounts/bin:"),
                    f"{script} did not reset PATH: {cenv['PATH']!r}",
                )
                self.assertNotIn("/tmp/evil_bin", cenv["PATH"])
                self.assertNotIn("UNTRUSTED_LEAK", cenv)
                self.assertNotIn("QT_QUICK_CONTROLS_STYLE", cenv)
                self.assertNotIn("OMASTUDIO_SECURE_ENV", cenv)

            # 2. All 18 prohibited vars under OMASTUDIO_SECURE_ENV=1 (both non-empty and "")
            #    MUST exit 1 with "Security Error" across all 3 launcher scripts.
            for script in ("omastudio", "omastudio-status", "omastudio-dashboard"):
                args = [] if script == "omastudio-status" else ["--version"]
                for var in ALL_18_PROHIBITED_VARS:
                    for val in ("/tmp/x", ""):
                        proc = sb.run(
                            args,
                            env_overrides={"OMASTUDIO_SECURE_ENV": "1", var: val},
                            script=script,
                        )
                        self.assertEqual(
                            proc.returncode,
                            1,
                            f"{script} accepted OMASTUDIO_SECURE_ENV=1 {var}={val!r}",
                        )
                        self.assertIn("Security Error", proc.stderr)

            # 3. Standalone omastudio-status (without sibling omastudio) also enforces env -i
            (sb.bin_dir / "omastudio").unlink()
            res_standalone = sb.run_stub_json(
                [],
                env_overrides={
                    "OMASTUDIO_SECURE_ENV": "1",
                    "PATH": "/tmp/evil_bin:/usr/bin",
                    "UNTRUSTED_LEAK": "secret_value",
                    "QT_QUICK_CONTROLS_STYLE": "Fusion",
                },
                script="omastudio-status",
            )
            senv = res_standalone["env"]
            self.assertNotIn("/tmp/evil_bin", senv["PATH"])
            self.assertNotIn("UNTRUSTED_LEAK", senv)
            self.assertNotIn("QT_QUICK_CONTROLS_STYLE", senv)
            self.assertNotIn("OMASTUDIO_SECURE_ENV", senv)

        # 4. Poisoned PATH + OMASTUDIO_SECURE_ENV=1 cannot hijack omarchy-plugin-validate
        with launcher_sandbox() as sb:
            evil_dir = sb.root / "evil_bin"
            evil_dir.mkdir(mode=0o700)
            pwn_marker = sb.root / "hijacked_validator"
            _write_exec(
                evil_dir / "omarchy-plugin-validate",
                f"#!/bin/sh\ntouch {json.dumps(str(pwn_marker))}\nexit 0\n",
            )
            proc = sb.run(
                ["omarchy-plugin", "install"],
                env_overrides={
                    "OMASTUDIO_SECURE_ENV": "1",
                    "PATH": f"{evil_dir}:/usr/bin:/bin",
                },
            )
            self.assertEqual(proc.returncode, 0, proc.stderr)
            self.assertFalse(pwn_marker.exists(), "Poisoned PATH hijacked omarchy-plugin-validate!")
            self.assertGreaterEqual(len(sb.shim_calls("omarchy-plugin-validate")), 3)

    def test_o21_omastudio_status_env_parity_and_offline_json(self) -> None:
        launcher_sandbox = _launcher_sandbox_cls()
        with launcher_sandbox() as sb:
            overrides: dict[str, str | None] = {
                "XDG_STATE_HOME": str(sb.xdg_state),
                "XDG_DATA_HOME": str(sb.xdg_data),
                "XDG_DATA_DIRS": "/custom/share:/usr/share",
                "OMASTUDIO_GPU": "software",
                "OMASTUDIO_GPU_STAGES": "on",
                "VK_DRIVER_FILES": "/tmp/lvp.json",
                "VK_ICD_FILENAMES": "/tmp/icd.json",
                "DRI_PRIME": "1",
                "UNTRUSTED_DROP": "nope",
            }
            ref = sb.run_stub_json(["status"], env_overrides=overrides, script="omastudio")
            delegated = sb.run_stub_json([], env_overrides=overrides, script="omastudio-status")

            self.assertEqual(delegated["argv"][1:], ["status"])
            for key in (
                "XDG_STATE_HOME",
                "XDG_DATA_HOME",
                "XDG_DATA_DIRS",
                "OMASTUDIO_GPU",
                "OMASTUDIO_GPU_STAGES",
                "VK_DRIVER_FILES",
                "VK_ICD_FILENAMES",
                "DRI_PRIME",
                "OMASTUDIO_ENGINE",
            ):
                self.assertEqual(delegated["env"].get(key), ref["env"].get(key), f"Mismatch on {key}")
            self.assertNotIn("UNTRUSTED_DROP", delegated["env"])
            self.assertNotIn("OMASTUDIO_SECURE_ENV", delegated["env"])

            # Standalone omastudio-status (without sibling omastudio) preserves exact env parity
            (sb.bin_dir / "omastudio").unlink()
            standalone = sb.run_stub_json([], env_overrides=overrides, script="omastudio-status")
            self.assertEqual(standalone["argv"][1:], ["status"])
            for key in (
                "XDG_STATE_HOME",
                "XDG_DATA_HOME",
                "XDG_DATA_DIRS",
                "OMASTUDIO_GPU",
                "OMASTUDIO_GPU_STAGES",
                "VK_DRIVER_FILES",
                "VK_ICD_FILENAMES",
                "DRI_PRIME",
                "OMASTUDIO_ENGINE",
            ):
                self.assertEqual(standalone["env"].get(key), ref["env"].get(key), f"Standalone mismatch on {key}")
            self.assertNotIn("UNTRUSTED_DROP", standalone["env"])
            self.assertNotIn("OMASTUDIO_SECURE_ENV", standalone["env"])

        # Offline fallback with sibling omastudio present AND without sibling omastudio
        for remove_omastudio in (False, True):
            with launcher_sandbox() as sb:
                (sb.bin_dir / "omastudio-engine").unlink()
                if remove_omastudio:
                    (sb.bin_dir / "omastudio").unlink()
                proc = sb.run([], script="omastudio-status")
                self.assertEqual(proc.returncode, 1, f"Expected exit 1 offline (remove={remove_omastudio})")
                self.assertNotIn("OMASTUDIO: OFFLINE", proc.stdout)
                parsed = json.loads(proc.stdout)
                self.assertEqual(
                    parsed,
                    {
                        "success": False,
                        "error": "Engine binary not found (run cargo build --release)",
                    },
                )

    def test_d24_omastudio_dashboard_arg_forwarding(self) -> None:
        launcher_sandbox = _launcher_sandbox_cls()
        with launcher_sandbox() as sb:
            # 0 args -> ipc toggle
            proc_toggle = sb.run([], script="omastudio-dashboard")
            self.assertEqual(proc_toggle.returncode, 0, proc_toggle.stderr)
            self.assertEqual(sb.app_calls()[-1]["argv"][1:], ["ipc", "toggle"])

            # Photo argument -> forwarded directly to omastudio-app, never ipc toggle
            prev_calls = len(sb.app_calls())
            res_photo = sb.run_stub_json(["photo.raf"], script="omastudio-dashboard")
            self.assertEqual(res_photo["stub"], "app")
            self.assertEqual(res_photo["argv"][1:], ["photo.raf"])
            self.assertEqual(len(sb.app_calls()), prev_calls + 1)

            # Flag argument -> forwarded to engine version, never ipc toggle
            res_ver = sb.run_stub_json(["--version"], script="omastudio-dashboard")
            self.assertEqual(res_ver["stub"], "engine")
            self.assertEqual(res_ver["argv"][1:], ["version"])
            self.assertEqual(len(sb.app_calls()), prev_calls + 1)

            # --cli status -> forwarded to engine status
            res_cli = sb.run_stub_json(["--cli", "status"], script="omastudio-dashboard")
            self.assertEqual(res_cli["stub"], "engine")
            self.assertEqual(res_cli["argv"][1:], ["status"])

            # When app is not running (ipc toggle fails rc=1), 0 args launches app
            app_log_lit = json.dumps(str(sb.app_log))
            _write_exec(
                sb.bin_dir / "omastudio-app",
                f"""#!{sys.executable}
import json, os, sys
with open({app_log_lit}, "a", encoding="utf-8") as fh:
    fh.write(json.dumps({{"stub": "app", "argv": sys.argv}}) + "\\n")
if sys.argv[1:] == ["ipc", "toggle"]:
    sys.exit(1)
print(json.dumps({{"stub": "app", "argv": sys.argv, "env": dict(os.environ)}}))
""",
            )
            before_launch = len(sb.app_calls())
            res_launch = sb.run_stub_json([], script="omastudio-dashboard")
            self.assertEqual(res_launch["argv"][1:], [])
            new_calls = sb.app_calls()[before_launch:]
            self.assertEqual([c["argv"][1:] for c in new_calls], [["ipc", "toggle"], []])

    def test_d26_theme_missing_app_and_plugin_backup_rollback(self) -> None:
        launcher_sandbox = _launcher_sandbox_cls()

        # 1. Missing omastudio-app gives clean exit 1 on theme reload/get, keeps theme list working
        with launcher_sandbox(install_app_stub=False) as sb:
            for subcmd in ("reload", "get"):
                proc = sb.run(["theme", subcmd])
                self.assertEqual(proc.returncode, 1)
                self.assertIn("omastudio-app is not installed", proc.stderr)
            res_list = sb.run_stub_json(["theme", "list"])
            self.assertEqual(res_list["stub"], "engine")
            self.assertEqual(res_list["argv"][1:], ["theme", "list"])

        # 2. Plugin install rollback on post-install validation failure AND on SIGTERM
        for mode in ("fail", "sigterm"):
            with launcher_sandbox() as sb:
                proc_init = sb.run(["omarchy-plugin", "install"])
                self.assertEqual(proc_init.returncode, 0, proc_init.stderr)
                plugins_dir = sb.xdg_config / "omarchy" / "plugins"
                plugin_dir = plugins_dir / "ozdil.omastudio"
                sentinel = plugin_dir / "prev-sentinel.txt"
                sentinel.write_text("original-working-plugin\n", encoding="utf-8")

                counter_file = sb.root / f"val_count_{mode}.txt"
                action = (
                    "sys.exit(1)"
                    if mode == "fail"
                    else "os.kill(os.getppid(), signal.SIGTERM); time.sleep(0.5); sys.exit(1)"
                )
                _write_exec(
                    sb.omarchy_bin / "omarchy-plugin-validate",
                    f"""#!{sys.executable}
import os, signal, sys, time
from pathlib import Path
p = Path({json.dumps(str(counter_file))})
n = int(p.read_text().strip()) if p.exists() else 0
n += 1
p.write_text(str(n))
if n >= 3:
    {action}
sys.exit(0)
""",
                )
                proc_reinstall = sb.run(["omarchy-plugin", "install"])
                expected_rc = 143 if mode == "sigterm" else 1
                self.assertEqual(
                    proc_reinstall.returncode,
                    expected_rc,
                    f"Unexpected exit code in mode={mode}: rc={proc_reinstall.returncode} stderr={proc_reinstall.stderr!r}",
                )
                self.assertNotIn("Traceback", proc_reinstall.stderr)
                self.assertEqual(
                    int(counter_file.read_text(encoding="utf-8").strip()),
                    3,
                    f"Expected post-install 3rd validation call in mode={mode}",
                )
                self.assertTrue(sentinel.is_file(), f"Previous plugin lost on rollback ({mode})!")
                self.assertEqual(sentinel.read_text(encoding="utf-8"), "original-working-plugin\n")
                leftovers = [
                    p.name
                    for p in plugins_dir.iterdir()
                    if p.name.startswith(".ozdil.omastudio.")
                ]
                self.assertEqual(leftovers, [], f"Leftover staging/backup dirs ({mode}): {leftovers}")

        # 3. Direct microsecond-window cleanup_plugin_staging rollback test (both missing target
        #    and unvalidated target when PLUGIN_STAGE_DIR was moved before PLUGIN_STAGE_DIR="")
        omastudio_src = (REPO_ROOT / "omastudio").read_text(encoding="utf-8")
        fn_match = re.search(
            r"(run_sanitized\(\) \{.*?\n\}\n\n.*?cleanup_plugin_staging\(\) \{.*?\n\})",
            omastudio_src,
            re.DOTALL,
        )
        self.assertIsNotNone(fn_match, "Could not locate cleanup_plugin_staging in omastudio")
        assert fn_match is not None
        cleanup_defs = fn_match.group(1)

        with tempfile.TemporaryDirectory(prefix="m5_d26_cleanup_") as td:
            base = Path(td)
            # Case A: target absent between mv PLUGIN_DIR->BACKUP and mv STAGE->PLUGIN_DIR
            case_a = base / "case_a"
            case_a.mkdir()
            (case_a / "stage").mkdir()
            (case_a / "backup" / "prev").mkdir(parents=True)
            (case_a / "backup" / "prev" / "ok").write_text("good-a", encoding="utf-8")

            # Case B: target holds new unvalidated copy, stage dir moved away before PLUGIN_STAGE_DIR=""
            case_b = base / "case_b"
            case_b.mkdir()
            (case_b / "target").mkdir()
            (case_b / "target" / "bad").write_text("unvalidated", encoding="utf-8")
            (case_b / "backup" / "prev").mkdir(parents=True)
            (case_b / "backup" / "prev" / "ok").write_text("good-b", encoding="utf-8")

            driver = f"""#!/bin/bash -p
set -euo pipefail
SAN_ENV=("PATH=/usr/bin:/bin")
{cleanup_defs}

PLUGIN_TARGET_DIR={json.dumps(str(case_a / "target"))}
PLUGIN_STAGE_DIR={json.dumps(str(case_a / "stage"))}
PLUGIN_BACKUP_DIR={json.dumps(str(case_a / "backup"))}
PLUGIN_BACKUP_PATH={json.dumps(str(case_a / "backup" / "prev"))}
PLUGIN_COMMITTED=0
cleanup_plugin_staging

PLUGIN_TARGET_DIR={json.dumps(str(case_b / "target"))}
PLUGIN_STAGE_DIR={json.dumps(str(case_b / "stage_already_moved"))}
PLUGIN_BACKUP_DIR={json.dumps(str(case_b / "backup"))}
PLUGIN_BACKUP_PATH={json.dumps(str(case_b / "backup" / "prev"))}
PLUGIN_COMMITTED=0
cleanup_plugin_staging
"""
            proc_clean = subprocess.run(
                ["/bin/bash", "-p", "-c", driver],
                capture_output=True,
                text=True,
                check=False,
                timeout=15,
            )
            self.assertEqual(proc_clean.returncode, 0, proc_clean.stderr)
            self.assertEqual((case_a / "target" / "ok").read_text(encoding="utf-8"), "good-a")
            self.assertFalse((case_a / "stage").exists())
            self.assertFalse((case_a / "backup").exists())
            self.assertEqual((case_b / "target" / "ok").read_text(encoding="utf-8"), "good-b")
            self.assertFalse((case_b / "target" / "bad").exists())
            self.assertFalse((case_b / "backup").exists())

    def test_d22_capture_sh_hardening(self) -> None:
        capture_sh = REPO_ROOT / "tools" / "fuji-usb" / "capture.sh"
        with tempfile.TemporaryDirectory(prefix="m5_d22_capture_") as td:
            root = Path(td)
            mock_bin = root / "mock_bin"
            mock_bin.mkdir(mode=0o700)
            sudo_log = root / "sudo_calls.jsonl"

            _write_exec(
                mock_bin / "lsusb",
                "#!/bin/sh\necho 'Bus 001 Device 005: ID 04cb:02e0 Fuji Photo Film Co., Ltd'\n",
            )
            _write_exec(mock_bin / "tshark", "#!/bin/sh\nexit 0\n")
            _write_exec(
                mock_bin / "sudo",
                f"""#!{sys.executable}
import json, os, signal, sys, time
from pathlib import Path

args = sys.argv[1:]
with open({json.dumps(str(sudo_log))}, "a", encoding="utf-8") as fh:
    fh.write(json.dumps(args) + "\\n")

if not args or args[0] == "-v" or args[0] == "modprobe":
    sys.exit(0)
if args[0] == "tshark":
    if os.environ.get("MOCK_TSHARK_FAIL") == "1":
        sys.stderr.write("mock tshark immediate failure\\n")
        sys.exit(1)
    if "-w" in args:
        wpath = Path(args[args.index("-w") + 1])
        wpath.write_bytes(b"mock-pcapng")
    stop = False
    def _on_int(_signum, _frame):
        global stop
        stop = True
    signal.signal(signal.SIGINT, _on_int)
    signal.signal(signal.SIGTERM, _on_int)
    for _ in range(200):
        if stop:
            break
        time.sleep(0.05)
    sys.exit(0)
if args[0] == "kill":
    sig = signal.SIGINT
    idx = 1
    if idx < len(args) and args[idx].startswith("-"):
        tok = args[idx]
        if tok == "-0":
            sig = 0
        elif tok == "-INT":
            sig = signal.SIGINT
        idx += 1
    if idx < len(args) and args[idx] == "--":
        idx += 1
    pid = int(args[idx])
    try:
        os.kill(pid, sig)
        sys.exit(0)
    except ProcessLookupError:
        sys.exit(1)
if args[0] == "chown":
    sys.exit(0)
sys.exit(0)
""",
            )

            def run_capture(
                out_arg: str,
                *,
                cwd: Path | None = None,
                extra_env: dict[str, str] | None = None,
                stdin_text: str = "\n",
            ) -> tuple[subprocess.CompletedProcess[str], list[list[str]]]:
                if sudo_log.exists():
                    sudo_log.unlink()
                env = {
                    "PATH": f"{mock_bin}:/usr/bin:/bin",
                    "HOME": str(root / "home"),
                }
                if extra_env:
                    env.update(extra_env)
                proc = subprocess.run(
                    ["/bin/bash", str(capture_sh), out_arg],
                    cwd=str(cwd or root),
                    env=env,
                    input=stdin_text,
                    capture_output=True,
                    text=True,
                    check=False,
                    timeout=20,
                )
                calls: list[list[str]] = []
                if sudo_log.exists():
                    calls = [
                        json.loads(line)
                        for line in sudo_log.read_text(encoding="utf-8").splitlines()
                        if line.strip()
                    ]
                return proc, calls

            # 1. Negative security checks: all MUST exit 1 with ZERO sudo invocations
            proc_dash, calls_dash = run_capture("-badopt")
            self.assertEqual(proc_dash.returncode, 1)
            self.assertEqual(calls_dash, [])

            real_dir = root / "real_target"
            real_dir.mkdir(mode=0o700)
            link_out = root / "symlink_out"
            link_out.symlink_to(real_dir)
            for arg in (str(link_out), f"{link_out}/"):
                proc_sym, calls_sym = run_capture(arg)
                self.assertEqual(proc_sym.returncode, 1, f"Accepted symlink output dir {arg}")
                self.assertEqual(calls_sym, [], f"Invoked sudo on symlink output dir {arg}")

            file_out = root / "regular_file_out"
            file_out.write_text("not a dir", encoding="utf-8")
            proc_file, calls_file = run_capture(str(file_out))
            self.assertEqual(proc_file.returncode, 1)
            self.assertEqual(calls_file, [])

            for fname in ("capture.pcapng", "tshark.log", "markers.tsv", "device", "transcript.txt", "data"):
                d = root / f"pre_sym_{fname.replace('.', '_')}"
                d.mkdir(mode=0o700)
                (d / fname).symlink_to(root / "nonexistent_target")
                proc_t, calls_t = run_capture(str(d))
                self.assertEqual(proc_t.returncode, 1, f"Accepted pre-existing symlink {fname}")
                self.assertEqual(calls_t, [], f"Invoked sudo with pre-existing symlink {fname}")

            # 2. Early tshark exit -> exit 1 and ZERO sudo kill calls (no stale PID signal)
            early_out = root / "early_exit_out"
            proc_early, calls_early = run_capture(
                str(early_out), extra_env={"MOCK_TSHARK_FAIL": "1"}
            )
            self.assertEqual(proc_early.returncode, 1)
            self.assertIn("tshark exited early", proc_early.stderr)
            kill_calls = [c for c in calls_early if c and c[0] == "kill"]
            self.assertEqual(kill_calls, [], f"Sent sudo kill after early tshark exit: {kill_calls}")

            # 3. Happy path (normal dir + relative ./-dashdir)
            for idx, (label, arg) in enumerate(
                [("normal", str(root / "happy_out")), ("dash", "./-dashdir")]
            ):
                proc_ok, calls_ok = run_capture(arg, cwd=root)
                self.assertEqual(proc_ok.returncode, 0, f"Happy path ({label}) failed: {proc_ok.stderr}")
                out_dir = (root / arg) if arg.startswith("./") else Path(arg)
                self.assertEqual(stat.S_IMODE(out_dir.stat().st_mode), 0o700)
                chown_calls = [c for c in calls_ok if c and c[0] == "chown"]
                self.assertEqual(
                    chown_calls,
                    [["chown", "-h", "--", f"{os.getuid()}:{os.getgid()}", f"{arg}/capture.pcapng"]],
                    f"Unexpected chown args ({idx}/{label}): {chown_calls}",
                )
                self.assertEqual((out_dir / "device").read_text(encoding="utf-8"), "device=5\n")
                self.assertTrue((out_dir / "transcript.txt").is_file())

        # 4. ShellCheck passes cleanly on all 4 scripts
        sc = subprocess.run(
            [
                "shellcheck",
                "-x",
                "omastudio",
                "omastudio-status",
                "omastudio-dashboard",
                "tools/fuji-usb/capture.sh",
            ],
            cwd=str(REPO_ROOT),
            capture_output=True,
            text=True,
            check=False,
            timeout=15,
        )
        self.assertEqual(sc.returncode, 0, f"shellcheck failed:\n{sc.stdout}\n{sc.stderr}")


class TestM5StaticSiteSecurityAndI18n(unittest.TestCase):
    """Static and live Node behavioral tests for O-11, D-29, and D-30."""

    def _parse_site(self) -> _SiteHtmlInspector:
        inspector = _SiteHtmlInspector()
        inspector.feed((REPO_ROOT / "site" / "index.html").read_text(encoding="utf-8"))
        return inspector

    def test_o11_archive_install_safe_and_behavioral_abort(self) -> None:
        inspector = self._parse_site()
        self.assertIsNotNone(inspector.archive_data_copy)
        assert inspector.archive_data_copy is not None
        data_copy = inspector.archive_data_copy
        pre_code = inspector.archive_pre_code

        # Exact byte-for-byte parity between copied command and rendered <pre><code>
        self.assertEqual(data_copy, pre_code)

        # Subshell + set -euo pipefail + curl -fsSLO + sha256sum before tar/install/cp
        self.assertTrue(data_copy.startswith("(") and data_copy.endswith(")"))
        self.assertIn("set -euo pipefail", data_copy)
        self.assertIn("curl -fsSLO ", data_copy)
        self.assertNotIn("curl -LO ", data_copy)

        cargo_ver = tomllib.loads(
            (REPO_ROOT / "Cargo.toml").read_text(encoding="utf-8")
        )["package"]["version"]
        self.assertIn(f"VER={cargo_ver}", data_copy)
        self.assertLess(data_copy.index("sha256sum --ignore-missing -c checksums.txt"), data_copy.index("tar -xzf"))
        self.assertLess(data_copy.index("tar -xzf"), data_copy.index("install -Dm755"))
        self.assertLess(data_copy.index("install -Dm755"), data_copy.index("cp -r"))

        # Valid bash syntax
        syn = subprocess.run(
            ["/bin/bash", "-n"],
            input=data_copy,
            capture_output=True,
            text=True,
            check=False,
            timeout=10,
        )
        self.assertEqual(syn.returncode, 0, syn.stderr)

        # Behavioral test: HTTP 404 and corrupt checksum must abort BEFORE tar/install/cp
        # while keeping the caller's interactive shell alive; a valid checksum must pass
        # real sha256sum verification and proceed through tar/install/cp.
        for mode in ("curl_404", "bad_checksum", "valid_checksum"):
            with tempfile.TemporaryDirectory(prefix=f"m5_o11_{mode}_") as td:
                root = Path(td)
                fake_bin = root / "bin"
                work = root / "work"
                fake_home = root / "fake_home"
                fake_bin.mkdir(mode=0o700)
                work.mkdir(mode=0o700)
                fake_home.mkdir(mode=0o700)
                ran_marker = root / "post_checksum_tools.txt"

                for tool in ("tar", "install", "cp"):
                    _write_exec(
                        fake_bin / tool,
                        f"#!/bin/sh\necho {tool} >> {json.dumps(str(ran_marker))}\nexit 0\n",
                    )

                if mode == "curl_404":
                    _write_exec(fake_bin / "curl", "#!/bin/sh\nexit 22\n")
                else:
                    ver_lit = json.dumps(cargo_ver)
                    valid_flag = "True" if mode == "valid_checksum" else "False"
                    _write_exec(
                        fake_bin / "curl",
                        f"""#!{sys.executable}
import hashlib, os, pathlib, sys

ver = {ver_lit}
is_valid = {valid_flag}
url = sys.argv[-1]
name = url.rsplit("/", 1)[-1]
if name == "checksums.txt":
    arch = os.uname().machine if hasattr(os, "uname") else "x86_64"
    other_arch = "aarch64" if arch == "x86_64" else "x86_64"
    tarball = f"omastudio-{{ver}}-{{arch}}-linux.tar.gz"
    other_tarball = f"omastudio-{{ver}}-{{other_arch}}-linux.tar.gz"
    if is_valid:
        digest = hashlib.sha256(pathlib.Path(tarball).read_bytes()).hexdigest()
    else:
        # Valid-looking SHA-256 that does NOT match the tampered archive bytes
        digest = "0" * 64
    content = f"{{digest}}  {{tarball}}\\n" + ("f" * 64) + f"  {{other_tarball}}\\n"
    pathlib.Path(name).write_text(content, encoding="utf-8")
else:
    payload = b"VALID-ARCHIVE-BYTES" if is_valid else b"TAMPERED-ARCHIVE-BYTES"
    pathlib.Path(name).write_bytes(payload)
""",
                    )

                script = f"{data_copy}\nrc=$?\necho SUBSHELL_RC=$rc\necho CALLER_ALIVE\n"
                proc = subprocess.run(
                    ["/bin/bash", "-c", script],
                    cwd=str(work),
                    env={
                        "PATH": f"{fake_bin}:/usr/bin:/bin",
                        "HOME": str(fake_home),
                        "LC_ALL": "C",
                    },
                    capture_output=True,
                    text=True,
                    check=False,
                    timeout=15,
                )
                self.assertNotIn("NameError", proc.stderr, f"NameError in mode={mode}: {proc.stderr!r}")
                self.assertNotIn("Traceback", proc.stderr, f"Traceback in mode={mode}: {proc.stderr!r}")
                self.assertIn("CALLER_ALIVE", proc.stdout, f"Caller shell died in mode={mode}")

                if mode == "curl_404":
                    self.assertIn("SUBSHELL_RC=22", proc.stdout, f"Expected curl exit 22: {proc.stdout!r}")
                    self.assertFalse((work / "checksums.txt").exists())
                    self.assertFalse(
                        ran_marker.exists(),
                        f"tar/install/cp ran despite curl_404: {ran_marker.read_text() if ran_marker.exists() else ''}",
                    )
                elif mode == "bad_checksum":
                    self.assertTrue(
                        (work / "checksums.txt").is_file(),
                        f"checksums.txt was not downloaded in bad_checksum: stderr={proc.stderr!r}",
                    )
                    self.assertIn("SUBSHELL_RC=1", proc.stdout, f"Expected sha256sum exit 1: {proc.stdout!r}")
                    self.assertIn("FAILED", proc.stdout, f"Expected sha256sum FAILED output: {proc.stdout!r}")
                    self.assertFalse(
                        ran_marker.exists(),
                        f"tar/install/cp ran despite bad_checksum: {ran_marker.read_text() if ran_marker.exists() else ''}",
                    )
                else:
                    self.assertTrue(
                        (work / "checksums.txt").is_file(),
                        f"checksums.txt was not downloaded in valid_checksum: stderr={proc.stderr!r}",
                    )
                    self.assertIn("SUBSHELL_RC=0", proc.stdout, f"Expected exit 0: {proc.stdout!r} {proc.stderr!r}")
                    self.assertIn("OK", proc.stdout, f"Expected sha256sum OK output: {proc.stdout!r}")
                    self.assertTrue(
                        ran_marker.exists(),
                        f"tar/install/cp did not run in valid_checksum: out={proc.stdout!r} err={proc.stderr!r}",
                    )
                    self.assertEqual(
                        ran_marker.read_text(encoding="utf-8").splitlines(),
                        ["tar", "install", "cp"],
                    )
                    self.assertTrue((fake_home / ".local" / "share" / "omastudio").is_dir())

    def test_d29_csp_referrer_and_theme_init_behavior(self) -> None:
        inspector = self._parse_site()

        # Zero inline <script>, zero on*= attributes, zero inline style= attributes
        self.assertEqual(inspector.inline_event_attrs, [])
        self.assertEqual(inspector.inline_style_tags, [])
        self.assertGreaterEqual(len(inspector.scripts), 2)
        for attrs, body in inspector.scripts:
            self.assertTrue(attrs.get("src"), f"Found inline <script> without src: {body!r}")
            self.assertEqual(body.strip(), "", f"Non-empty body in external <script>: {attrs}")

        # Synchronous theme-init.js placed after CSP, referrer, and color-scheme metas
        theme_scripts = [a for a, _ in inspector.scripts if a.get("src") == "theme-init.js"]
        self.assertEqual(len(theme_scripts), 1)
        ts = theme_scripts[0]
        self.assertNotIn("defer", ts)
        self.assertNotIn("async", ts)
        self.assertNotEqual(ts.get("type"), "module")
        self.assertLess(inspector.head_order.index("meta:csp"), inspector.head_order.index("script:theme-init.js"))
        self.assertLess(inspector.head_order.index("meta:referrer"), inspector.head_order.index("script:theme-init.js"))
        self.assertLess(
            inspector.head_order.index("meta:color-scheme"),
            inspector.head_order.index("script:theme-init.js"),
        )

        # Strict CSP meta tag (with img-src 'self' data: for styles.css:1651 mask)
        csp_metas = [
            m.get("content") or ""
            for m in inspector.metas
            if (m.get("http-equiv") or "").lower() == "content-security-policy"
        ]
        self.assertEqual(len(csp_metas), 1)
        csp = csp_metas[0]
        for directive in (
            "default-src 'none'",
            "script-src 'self'",
            "style-src 'self' https://fonts.googleapis.com",
            "font-src 'self' https://fonts.gstatic.com",
            "img-src 'self' data:",
            "connect-src 'none'",
            "base-uri 'none'",
            "form-action 'self'",
            "object-src 'none'",
            "require-trusted-types-for 'script'",
        ):
            self.assertIn(directive, csp)
        for forbidden in ("'unsafe-inline'", "'unsafe-eval'", "frame-ancestors"):
            self.assertNotIn(forbidden, csp)

        # Referrer-Policy meta + per-link referrerpolicy="no-referrer" on Google Fonts
        ref_metas = [
            m.get("content")
            for m in inspector.metas
            if (m.get("name") or "").lower() == "referrer"
        ]
        self.assertEqual(ref_metas, ["strict-origin-when-cross-origin"])

        font_hosts = {"fonts.googleapis.com", "fonts.gstatic.com"}
        font_links = [
            lnk
            for lnk in inspector.links
            if urlparse(lnk.get("href") or "").hostname in font_hosts
        ]
        self.assertEqual(len(font_links), 3)
        for lnk in font_links:
            self.assertEqual(lnk.get("referrerpolicy"), "no-referrer")
            self.assertNotIn("integrity", lnk)

        # site/theme-init.js is a regular file (not symlink), passes node --check and strict ESLint
        theme_init = REPO_ROOT / "site" / "theme-init.js"
        self.assertTrue(theme_init.is_file() and not theme_init.is_symlink())
        subprocess.run(["node", "--check", str(theme_init)], check=True, capture_output=True, text=True)
        subprocess.run(
            [
                "eslint",
                "--no-config-lookup",
                "--global",
                ESLINT_GLOBALS,
                "--rule",
                ESLINT_RULES,
                str(theme_init),
            ],
            check=True,
            capture_output=True,
            text=True,
        )

        # Live Node vm.runInNewContext execution of site/theme-init.js
        node_test = r"""
const fs = require("fs");
const vm = require("vm");
const assert = require("assert");
const code = fs.readFileSync(process.argv[1], "utf8");

function runCase(storageImpl) {
  const meta = { content: "light dark" };
  const ctx = {
    localStorage: storageImpl,
    document: {
      querySelector(sel) {
        return sel === 'meta[name="color-scheme"]' ? meta : null;
      }
    }
  };
  const beforeKeys = new Set(Object.keys(ctx));
  vm.runInNewContext(code, ctx);
  const leaked = Object.keys(ctx).filter((k) => !beforeKeys.has(k));
  assert.deepStrictEqual(leaked, [], "Leaked globals: " + leaked.join(","));
  return meta.content;
}

assert.strictEqual(runCase({ getItem: () => "dark" }), "dark");
assert.strictEqual(runCase({ getItem: () => "light" }), "light");
assert.strictEqual(runCase({ getItem: () => "invalid" }), "light dark");
assert.strictEqual(runCase({ getItem: () => { throw new Error("SecurityError"); } }), "light dark");
console.log("THEME_INIT_OK");
"""
        proc = subprocess.run(
            ["node", "-e", node_test, str(theme_init)],
            capture_output=True,
            text=True,
            check=False,
            timeout=15,
        )
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertIn("THEME_INIT_OK", proc.stdout)

    def test_d30_live_app_js_i18n_dom_parity_and_copy_races(self) -> None:
        app_js = REPO_ROOT / "site" / "app.js"
        theme_init_js = REPO_ROOT / "site" / "theme-init.js"

        # 1. Syntax, ESLint, zero dangerous sinks, and zero curl|wget|sudo|pacman guardrail
        subprocess.run(["node", "--check", str(app_js), str(theme_init_js)], check=True, capture_output=True)
        subprocess.run(
            [
                "eslint",
                "--no-config-lookup",
                "--global",
                ESLINT_GLOBALS,
                "--rule",
                ESLINT_RULES,
                str(app_js),
                str(theme_init_js),
            ],
            check=True,
            capture_output=True,
            text=True,
        )
        for js_file in (app_js, theme_init_js):
            src = js_file.read_text(encoding="utf-8")
            for sink in ("innerHTML", "outerHTML", "insertAdjacentHTML", "document.write", "eval(", "new Function"):
                self.assertNotIn(sink, src, f"Dangerous sink {sink!r} found in {js_file.name}")

        guardrail_files: list[Path] = [app_js, theme_init_js]
        guardrail_files.extend(
            p for p in (REPO_ROOT / "omarchy-plugin").rglob("*") if p.is_file()
        )
        banned_re = re.compile(r"curl|wget|sudo|pacman", re.IGNORECASE)
        for gf in guardrail_files:
            text = gf.read_text(encoding="utf-8")
            self.assertIsNone(
                banned_re.search(text),
                f"Guardrail violation (curl|wget|sudo|pacman) in {gf.relative_to(REPO_ROOT)}",
            )

        # 2. Extract all 123 [data-i18n] elements and 7 [data-copy] buttons from real site/index.html
        inspector = self._parse_site()
        self.assertEqual(len(inspector.i18n_elements), 123)
        self.assertEqual(len(inspector.copy_buttons), 7)

        html_i18n_payload: list[dict[str, Any]] = [
            {
                "key": key,
                "html": _normalize_html_ws(raw_inner),
                "codeCount": raw_inner.count("<code>"),
                "strongCount": raw_inner.count("<strong>"),
            }
            for key, raw_inner in inspector.i18n_elements
        ]
        rich_keys = [
            item["key"]
            for item in html_i18n_payload
            if item["codeCount"] > 0 or item["strongCount"] > 0
        ]
        self.assertEqual(len(rich_keys), 15, f"Expected 15 rich [data-i18n] keys, got {rich_keys}")

        # 3. Live Node vm.runInNewContext execution of real site/app.js
        node_harness = r"""
const fs = require("fs");
const vm = require("vm");
const assert = require("assert");

const appCode = fs.readFileSync(process.argv[1], "utf8");
const i18nFixture = JSON.parse(process.argv[2]);
const copyFixture = JSON.parse(process.argv[3]);

function escapeHtml(s) {
  return String(s)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");
}

class TextNode {
  constructor(text) {
    this.nodeType = 3;
    this.data = String(text);
  }
  get textContent() { return this.data; }
  toHtml() { return escapeHtml(this.data); }
}

class MockElement {
  constructor(tag, attrs = {}) {
    this.nodeType = 1;
    this.tagName = tag.toUpperCase();
    this.attrs = Object.assign({}, attrs);
    this.children = [];
    this.listeners = new Map();
    this.dataset = {};
    this._classes = new Set();
    this.styleMap = new Map();
    this.style = {
      setProperty: (k, v) => this.styleMap.set(k, v),
    };
    this.classList = {
      add: (c) => this._classes.add(c),
      remove: (c) => this._classes.delete(c),
      contains: (c) => this._classes.has(c),
      toggle: (c, force) => {
        if (force === undefined) {
          if (this._classes.has(c)) this._classes.delete(c);
          else this._classes.add(c);
        } else if (force) {
          this._classes.add(c);
        } else {
          this._classes.delete(c);
        }
      },
    };
    this.clientWidth = 1200;
    this.scrollWidth = 900;
    this.offsetHeight = 60;
    this.open = false;
  }
  get textContent() {
    return this.children.map((c) => c.textContent).join("");
  }
  set textContent(val) {
    this.children = val === "" ? [] : [new TextNode(val)];
  }
  replaceChildren(...nodes) {
    this.children = nodes.map((n) => (typeof n === "string" ? new TextNode(n) : n));
  }
  getAttribute(k) {
    return Object.prototype.hasOwnProperty.call(this.attrs, k) ? this.attrs[k] : null;
  }
  setAttribute(k, v) { this.attrs[k] = String(v); }
  removeAttribute(k) { delete this.attrs[k]; }
  hasAttribute(k) { return Object.prototype.hasOwnProperty.call(this.attrs, k); }
  toggleAttribute(k, force) {
    if (force) this.attrs[k] = "";
    else delete this.attrs[k];
  }
  addEventListener(type, fn) {
    if (!this.listeners.has(type)) this.listeners.set(type, []);
    this.listeners.get(type).push(fn);
  }
  click() {
    const fns = this.listeners.get("click") || [];
    return Promise.all(fns.map((fn) => fn({ target: this, preventDefault() {} })));
  }
  matches() { return false; }
  querySelector() { return null; }
  querySelectorAll() { return []; }
  toInnerHtml() {
    return this.children
      .map((c) =>
        c.nodeType === 3
          ? c.toHtml()
          : `<${c.tagName.toLowerCase()}>${c.toInnerHtml()}</${c.tagName.toLowerCase()}>`
      )
      .join("");
  }
}

const i18nEls = i18nFixture.map((item) => new MockElement("p", { "data-i18n": item.key }));
const copyBtns = copyFixture.map((text) => {
  const b = new MockElement("button", { "data-copy": text });
  b.textContent = "Copy";
  return b;
});
const langToggle = new MockElement("button", { id: "lang-toggle" });
langToggle.textContent = "TR";
const hwTable = new MockElement("table", { id: "hw-table" });
const metaScheme = { content: "light dark" };

let nextTimerId = 1;
const activeTimers = new Map();
const clearedTimers = [];

let writeImpl = () => Promise.resolve();
const clipboardObj = {
  writeText(txt) {
    return writeImpl(txt);
  },
};

const navObj = { clipboard: clipboardObj };
const winObj = {
  location: { search: "" },
  matchMedia: () => ({ matches: false }),
  addEventListener() {},
  setTimeout(fn, ms) {
    const id = nextTimerId++;
    activeTimers.set(id, { fn, ms });
    return id;
  },
  clearTimeout(id) {
    clearedTimers.push(id);
    activeTimers.delete(id);
  },
};

const docObj = {
  documentElement: { lang: "en" },
  createTextNode: (t) => new TextNode(t),
  createElement: (tag) => new MockElement(tag),
  getElementById(id) {
    if (id === "lang-toggle") return langToggle;
    if (id === "hw-table") return hwTable;
    return null;
  },
  querySelector(sel) {
    if (sel === 'meta[name="color-scheme"]') return metaScheme;
    return null;
  },
  querySelectorAll(sel) {
    if (sel === "[data-i18n]") return i18nEls;
    if (sel === "[data-copy]") return copyBtns;
    return [];
  },
  addEventListener() {},
};

const ctx = {
  window: winObj,
  document: docObj,
  navigator: navObj,
  localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  HTMLElement: function HTMLElement() {},
  HTMLDialogElement: function HTMLDialogElement() {},
  ResizeObserver: class { observe() {} },
  IntersectionObserver: class { observe() {} },
  CSS: { supports: () => true },
  URLSearchParams,
  WeakMap,
  requestAnimationFrame: (cb) => cb(),
  setTimeout: winObj.setTimeout,
  clearTimeout: winObj.clearTimeout,
};

vm.runInNewContext(appCode, ctx);

async function main() {
  // --- A. EN -> TR -> EN bilingual rich DOM parity ---
  await langToggle.click();
  assert.strictEqual(docObj.documentElement.lang, "tr");

  const trByKey = new Map();
  for (let idx = 0; idx < i18nFixture.length; idx++) {
    const item = i18nFixture[idx];
    const el = i18nEls[idx];
    trByKey.set(item.key, el);
    const codeNodes = el.children.filter((c) => c.nodeType === 1 && c.tagName === "CODE");
    const strongNodes = el.children.filter((c) => c.nodeType === 1 && c.tagName === "STRONG");
    assert.strictEqual(codeNodes.length, item.codeCount, `TR <code> count mismatch on ${item.key}`);
    assert.strictEqual(strongNodes.length, item.strongCount, `TR <strong> count mismatch on ${item.key}`);
    for (const child of el.children) {
      if (child.nodeType === 3) {
        assert.ok(!child.data.includes("`"), `Leftover backtick in TR text node on ${item.key}`);
        assert.ok(!child.data.includes("**"), `Leftover ** in TR text node on ${item.key}`);
      }
    }
  }
  assert.ok(
    trByKey.get("faq_1_a").children.some((c) => c.tagName === "CODE" && c.textContent === "<fotoğraf>.omastudio"),
    "TR faq_1_a missing literal <fotoğraf>.omastudio inside <code>"
  );
  assert.ok(
    trByKey.get("oma_4_p").children.some((c) => c.tagName === "STRONG" && c.textContent === "SONRA"),
    "TR oma_4_p missing <strong>SONRA</strong>"
  );
  assert.ok(
    trByKey.get("hw_caption").textContent.includes("(gerekirse yatay veya dikey kaydırın)"),
    "TR hw_caption missing scroll hint"
  );

  // Switch back TR -> EN and verify 100% character-for-character HTML parity with site/index.html
  await langToggle.click();
  assert.strictEqual(docObj.documentElement.lang, "en");
  for (let idx = 0; idx < i18nFixture.length; idx++) {
    const item = i18nFixture[idx];
    const actualHtml = i18nEls[idx].toInnerHtml();
    assert.strictEqual(actualHtml, item.html, `EN round-trip HTML mismatch on ${item.key}`);
  }

  // --- B. Copy-button race, timeout, error & language-switch scenarios ---
  const btn = copyBtns[0];
  const flushMicrotasks = () => new Promise((r) => setImmediate(r));
  const fireAllTimers = () => {
    for (const [id, entry] of Array.from(activeTimers.entries())) {
      activeTimers.delete(id);
      entry.fn();
    }
  };

  // Scenario 1: Normal click (EN) -> Copied -> 1600ms timer -> Copy
  writeImpl = () => Promise.resolve();
  await btn.click();
  assert.strictEqual(btn.textContent, "Copied");
  assert.strictEqual(btn.hasAttribute("data-copied"), true);
  assert.strictEqual(activeTimers.size, 1);
  fireAllTimers();
  assert.strictEqual(btn.textContent, "Copy");
  assert.strictEqual(btn.hasAttribute("data-copied"), false);

  // Scenario 2: Rapid double-click (1 succeeds -> Copied, 2 rejects -> Failed, timer 1 cleared, NOT stuck)
  clearedTimers.length = 0;
  writeImpl = () => Promise.resolve();
  await btn.click();
  assert.strictEqual(btn.textContent, "Copied");
  const timer1 = Array.from(activeTimers.keys())[0];
  writeImpl = () => Promise.reject(new Error("denied"));
  await btn.click();
  assert.ok(clearedTimers.includes(timer1), "Timer 1 was not cancelled on second click");
  assert.strictEqual(btn.textContent, "Failed");
  assert.strictEqual(btn.hasAttribute("data-failed"), true);
  assert.strictEqual(btn.hasAttribute("data-copied"), false);
  fireAllTimers();
  assert.strictEqual(btn.textContent, "Copy");
  assert.strictEqual(btn.hasAttribute("data-failed"), false);

  // Scenario 3: Out-of-order async settlement (click 1 pending, click 2 succeeds, click 1 rejects late)
  let rejectFirst;
  let callNum = 0;
  writeImpl = () => {
    callNum += 1;
    if (callNum === 1) {
      return new Promise((_, rej) => { rejectFirst = rej; });
    }
    return Promise.resolve();
  };
  const p1 = btn.click();
  const p2 = btn.click();
  await p2;
  assert.strictEqual(btn.textContent, "Copied");
  rejectFirst(new Error("late failure"));
  await p1;
  await flushMicrotasks();
  assert.strictEqual(btn.textContent, "Copied", "Stale click 1 overwrote newer click 2!");
  assert.strictEqual(btn.hasAttribute("data-copied"), true);

  // Scenario 4: Language switch during active Copied feedback cancels timer & resets to Kopyala
  clearedTimers.length = 0;
  const activeBeforeSwitch = Array.from(activeTimers.keys())[0];
  assert.ok(activeBeforeSwitch !== undefined);
  await langToggle.click(); // EN -> TR
  assert.ok(clearedTimers.includes(activeBeforeSwitch), "Pending copy timer not cancelled on applyLang()");
  assert.strictEqual(btn.textContent, "Kopyala");
  assert.strictEqual(btn.hasAttribute("data-copied"), false);

  // Scenario 5: Missing navigator.clipboard in TR mode -> Hata + data-failed -> timer -> Kopyala
  navObj.clipboard = undefined;
  await btn.click();
  assert.strictEqual(btn.textContent, "Hata");
  assert.strictEqual(btn.hasAttribute("data-failed"), true);
  fireAllTimers();
  assert.strictEqual(btn.textContent, "Kopyala");
  assert.strictEqual(btn.hasAttribute("data-failed"), false);

  console.log("APP_JS_DOM_OK");
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
"""
        proc = subprocess.run(
            [
                "node",
                "-e",
                node_harness,
                str(app_js),
                json.dumps(html_i18n_payload),
                json.dumps(inspector.copy_buttons),
            ],
            capture_output=True,
            text=True,
            check=False,
            timeout=20,
        )
        self.assertEqual(proc.returncode, 0, f"Node DOM harness failed:\n{proc.stdout}\n{proc.stderr}")
        self.assertIn("APP_JS_DOM_OK", proc.stdout)


class TestM5CiPackagingAndReleaseHygiene(unittest.TestCase):
    """Tests for O-12, D-25, D-27, D-28, D-31, and CHANGELOG.md."""

    def test_o12_all_workflow_containers_digest_pinned(self) -> None:
        workflow_files = sorted((REPO_ROOT / ".github" / "workflows").glob("*.yml"))
        self.assertGreaterEqual(len(workflow_files), 5)

        digest_re = re.compile(r"^[^@\s]+@sha256:[0-9a-f]{64}$")
        checked_containers: dict[str, str] = {}

        for wf in [*workflow_files, REPO_ROOT / ".github" / "dependabot.yml"]:
            raw = wf.read_text(encoding="utf-8")
            self.assertNotIn("\t", raw, f"Tab indentation in {wf.name}")
            data = _load_yaml(wf)
            self.assertIsInstance(data, dict)
            if wf.parent.name != "workflows":
                continue

            for job_id, job in (data.get("jobs") or {}).items():
                container = job.get("container")
                if isinstance(container, str) and not container.startswith("${{"):
                    self.assertRegex(
                        container,
                        digest_re,
                        f"Unpinned container in {wf.name}:{job_id}: {container!r}",
                    )
                    checked_containers[f"{wf.name}:{job_id}"] = container
                matrix = (job.get("strategy") or {}).get("matrix") or {}
                for idx, inc in enumerate(matrix.get("include") or []):
                    mc = inc.get("container")
                    if isinstance(mc, str) and not mc.startswith("${{"):
                        self.assertRegex(
                            mc,
                            digest_re,
                            f"Unpinned matrix container in {wf.name}:{job_id}[{idx}]: {mc!r}",
                        )
                        checked_containers[f"{wf.name}:{job_id}[{idx}]"] = mc

        self.assertEqual(checked_containers.get("ci.yml:test"), PINNED_ARCH_IMAGE)
        self.assertEqual(checked_containers.get("ci.yml:lint"), PINNED_ARCH_IMAGE)
        self.assertEqual(checked_containers.get("release.yml:build[0]"), PINNED_ARCH_IMAGE)
        self.assertEqual(checked_containers.get("codeql.yml:analyze-c"), PINNED_ARCH_IMAGE)

    def test_d25_release_yml_safe_version_derivation(self) -> None:
        release_wf = _load_yaml(REPO_ROOT / ".github" / "workflows" / "release.yml")
        steps = release_wf["jobs"]["build"]["steps"]

        build_step = next(s for s in steps if s.get("name") == "Build and package")
        run_script: str = build_step["run"]
        self.assertIn('test -f "dist/$package.tar.gz"', run_script)

        upload_step = next(
            s for s in steps if str(s.get("uses", "")).startswith("actions/upload-artifact@")
        )
        self.assertEqual(upload_step["with"].get("if-no-files-found"), "error")

        # Extract the exact version derivation + validation lines from release.yml and execute them
        lines = run_script.splitlines()
        start_idx = next(i for i, ln in enumerate(lines) if ln.startswith('if [ "${GITHUB_REF_TYPE'))
        end_idx = next(i for i, ln in enumerate(lines) if ln.startswith('package="omastudio-$version-$ARCH-linux"'))
        snippet = "\n".join(lines[start_idx : end_idx + 1]) + '\necho "$version|$package"\n'

        def eval_snippet(ref_type: str, version_env: str) -> subprocess.CompletedProcess[str]:
            return subprocess.run(
                ["/bin/bash", "-euo", "pipefail", "-c", snippet],
                cwd=str(REPO_ROOT),
                env={
                    "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
                    "GITHUB_REF_TYPE": ref_type,
                    "VERSION": version_env,
                    "ARCH": "x86_64",
                },
                capture_output=True,
                text=True,
                check=False,
                timeout=15,
            )

        cargo_ver = tomllib.loads(
            (REPO_ROOT / "Cargo.toml").read_text(encoding="utf-8")
        )["package"]["version"]

        # 1. Slash-containing branch on workflow_dispatch -> resolves cleanly from Cargo.toml
        p_branch = eval_snippet("branch", "fix/full-security-quality-audit")
        self.assertEqual(p_branch.returncode, 0, p_branch.stderr)
        ver_b, pkg_b = p_branch.stdout.strip().split("|", 1)
        self.assertEqual(ver_b, cargo_ver)
        self.assertEqual(pkg_b, f"omastudio-{cargo_ver}-x86_64-linux")
        self.assertNotIn("/", pkg_b)

        # 2. Normal tag -> strips leading v
        p_tag = eval_snippet("tag", f"v{cargo_ver}")
        self.assertEqual(p_tag.returncode, 0, p_tag.stderr)
        self.assertEqual(p_tag.stdout.strip(), f"{cargo_ver}|omastudio-{cargo_ver}-x86_64-linux")

        # 3. Invalid tag containing '/' -> rejected
        p_slash = eval_snippet("tag", f"v{cargo_ver}/evil")
        self.assertNotEqual(p_slash.returncode, 0)
        self.assertIn("Invalid release version", p_slash.stderr)

        # 4. Invalid tag containing '..' -> rejected
        p_dotdot = eval_snippet("tag", "v..")
        self.assertNotEqual(p_dotdot.returncode, 0)
        self.assertIn("Invalid release version", p_dotdot.stderr)

    def test_d27_codeql_yml_js_and_all_cpp_units_with_hygiene(self) -> None:
        codeql_path = REPO_ROOT / ".github" / "workflows" / "codeql.yml"
        raw = codeql_path.read_text(encoding="utf-8")
        self.assertNotIn("\t", raw)
        wf = _load_yaml(codeql_path)

        self.assertEqual(wf.get("permissions"), {})
        sha_uses_re = re.compile(r"^[^@\s]+@[0-9a-f]{40}$")

        for job_id, job in wf["jobs"].items():
            self.assertIn("timeout-minutes", job, f"Missing timeout-minutes on {job_id}")
            self.assertEqual(
                job.get("permissions"),
                {"actions": "read", "contents": "read", "security-events": "write"},
                f"Unexpected permissions on {job_id}",
            )
            for step in job["steps"]:
                uses = step.get("uses")
                if uses:
                    self.assertRegex(uses, sha_uses_re, f"Unpinned uses in {job_id}: {uses}")
                    if uses.startswith("actions/checkout@"):
                        self.assertIs(step.get("with", {}).get("persist-credentials"), False)

        # analyze job includes javascript-typescript
        analyze_init = next(
            s
            for s in wf["jobs"]["analyze"]["steps"]
            if str(s.get("uses", "")).startswith("github/codeql-action/init@")
        )
        langs = {tok.strip() for tok in analyze_init["with"]["languages"].split(",")}
        self.assertEqual(langs, {"actions", "rust", "python", "javascript-typescript"})
        self.assertEqual(analyze_init["with"]["build-mode"], "none")

        # No workflow may use the `runner` context inside job-level `env:` (disallowed by GitHub Actions)
        for wf_file in sorted((REPO_ROOT / ".github" / "workflows").glob("*.yml")):
            other_wf = _load_yaml(wf_file)
            for other_job_id, other_job in (other_wf.get("jobs") or {}).items():
                for env_key, env_val in (other_job.get("env") or {}).items():
                    self.assertNotIn(
                        "runner.",
                        str(env_val),
                        f"{wf_file.name}:{other_job_id}.env.{env_key} must not reference runner context",
                    )

        # analyze-c job scans all 6 C/C++ units inside pinned Arch container
        analyze_c = wf["jobs"]["analyze-c"]
        self.assertEqual(analyze_c.get("container"), PINNED_ARCH_IMAGE)

        c_steps = analyze_c["steps"]
        init_idx = next(
            i for i, s in enumerate(c_steps) if str(s.get("uses", "")).startswith("github/codeql-action/init@")
        )
        prewarm_steps = [s.get("run", "") for s in c_steps[:init_idx] if "run" in s]
        traced_steps = [s.get("run", "") for s in c_steps[init_idx + 1 :] if "run" in s]
        prewarm_blob = "\n".join(prewarm_steps)
        traced_blob = "\n".join(traced_steps)

        self.assertIn('CARGO_TARGET_DIR=%s/cargo-target', prewarm_blob)
        self.assertIn('GITHUB_ENV', prewarm_blob)
        self.assertIn('RUNNER_TEMP', prewarm_blob)
        self.assertIn("cargo build --locked --workspace", prewarm_blob)
        self.assertIn("cargo clean -p omastudio-engine -p omastudio-app", prewarm_blob)
        self.assertIn('"$CARGO_TARGET_DIR"/debug/build/omastudio-{engine,app} ', prewarm_blob)
        self.assertIn('"$CARGO_TARGET_DIR"/debug/build/omastudio-{engine,app}-*', prewarm_blob)
        self.assertEqual(c_steps[init_idx]["with"]["languages"], "c-cpp")
        self.assertEqual(c_steps[init_idx]["with"]["build-mode"], "manual")
        self.assertIn("cargo build --locked --workspace", traced_blob)
        self.assertIn("*/omastudio-engine/*/out/libomaraw_shim.a", traced_blob)
        self.assertIn("*/omastudio-engine-*/out/libomaraw_shim.a", traced_blob)
        self.assertIn("*/omastudio-app/*/out/shaders/viewport_rhi.vert.qsb", traced_blob)
        self.assertIn("*/omastudio-app-*/out/shaders/viewport_rhi.vert.qsb", traced_blob)
        self.assertIn("app/cpp/viewport_rhi_stub.cpp", traced_blob)
        self.assertIn("-std=c++17", traced_blob)
        self.assertIn("-fPIC", traced_blob)
        self.assertIn("$RUNNER_TEMP/viewport_rhi_stub.o", traced_blob)

        # Live-verify the engine find expression against the local Cargo build tree when present
        build_dir = REPO_ROOT / "target" / "debug" / "build"
        if build_dir.is_dir():
            p_find = subprocess.run(
                [
                    "find",
                    str(build_dir),
                    "(",
                    "-path",
                    "*/omastudio-engine/*/out/libomaraw_shim.a",
                    "-o",
                    "-path",
                    "*/omastudio-engine-*/out/libomaraw_shim.a",
                    ")",
                    "-print",
                    "-quit",
                ],
                capture_output=True,
                text=True,
                check=False,
                timeout=15,
            )
            self.assertEqual(p_find.returncode, 0, p_find.stderr)
            self.assertTrue(
                p_find.stdout.strip().endswith("/out/libomaraw_shim.a"),
                f"codeql.yml engine find expression matched nothing under {build_dir}: {p_find.stdout!r}",
            )

    def test_d28_pkgbuild_shellcheck_target_dir_and_no_duplicate_desktop(self) -> None:
        pkgbuild_path = REPO_ROOT / "PKGBUILD"
        text = pkgbuild_path.read_text(encoding="utf-8")

        p_bash = subprocess.run(
            ["/bin/bash", "-n", str(pkgbuild_path)],
            capture_output=True,
            text=True,
            check=False,
            timeout=10,
        )
        self.assertEqual(p_bash.returncode, 0, p_bash.stderr)

        p_sc = subprocess.run(
            ["shellcheck", "-s", "bash", "-e", "SC2034,SC2154", str(pkgbuild_path)],
            capture_output=True,
            text=True,
            check=False,
            timeout=15,
        )
        self.assertEqual(p_sc.returncode, 0, f"shellcheck PKGBUILD:\n{p_sc.stdout}\n{p_sc.stderr}")
        self.assertEqual(p_sc.stdout.strip(), "")
        self.assertEqual(p_sc.stderr.strip(), "")

        self.assertNotIn("omaraw.desktop", text)
        self.assertIn('ln -sf "omastudio-engine" "$pkgdir/usr/bin/omaraw-engine"', text)
        self.assertIn('ln -sf "omastudio" "$pkgdir/usr/bin/omaraw"', text)
        self.assertIn("'libraw>=0.22'", text)
        self.assertIn("CVE-2026-135177", text)
        self.assertIn("0.22.4", text)

        target_export = 'export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$srcdir/target}"'
        self.assertEqual(text.count(target_export), 3)
        self.assertIn('install -Dm755 "$CARGO_TARGET_DIR/release/omastudio-engine"', text)
        self.assertIn('install -Dm755 "$CARGO_TARGET_DIR/release/omastudio-app"', text)

    def test_d31_check_version_all_12_site_mutations_and_hygiene(self) -> None:
        check_ver_path = REPO_ROOT / "tools" / "release" / "check-version.py"
        cargo_ver = tomllib.loads(
            (REPO_ROOT / "Cargo.toml").read_text(encoding="utf-8")
        )["package"]["version"]
        major_minor = ".".join(cargo_ver.split(".")[:2])

        # 1. CLI invocations
        for args, expect_rc in [
            ([], 0),
            ([f"v{cargo_ver}"], 0),
            ([f"refs/tags/v{cargo_ver}"], 0),
            (["v9.9.9"], 1),
        ]:
            proc = subprocess.run(
                [sys.executable, "-B", str(check_ver_path), *args],
                cwd=str(REPO_ROOT),
                capture_output=True,
                text=True,
                check=False,
                timeout=15,
            )
            self.assertEqual(
                proc.returncode,
                expect_rc,
                f"check-version.py {args}: rc={proc.returncode} out={proc.stdout!r} err={proc.stderr!r}",
            )

        # 2. mypy & ruff pass with zero errors/warnings
        p_mypy = subprocess.run(
            ["mypy", "--cache-dir=/dev/null", str(check_ver_path)],
            cwd=str(REPO_ROOT),
            capture_output=True,
            text=True,
            check=False,
            timeout=20,
        )
        self.assertEqual(p_mypy.returncode, 0, f"mypy failed:\n{p_mypy.stdout}\n{p_mypy.stderr}")

        p_ruff = subprocess.run(
            ["ruff", "check", "--no-cache", str(check_ver_path)],
            cwd=str(REPO_ROOT),
            capture_output=True,
            text=True,
            check=False,
            timeout=20,
        )
        self.assertEqual(p_ruff.returncode, 0, f"ruff failed:\n{p_ruff.stdout}\n{p_ruff.stderr}")

        # 3. Mutate EVERY ONE of the 12 site/ version occurrences individually and assert detection
        mod = _load_module("_m5_check_version", check_ver_path)
        orig_index = (REPO_ROOT / "site" / "index.html").read_text(encoding="utf-8")
        orig_app_js = (REPO_ROOT / "site" / "app.js").read_text(encoding="utf-8")

        with tempfile.TemporaryDirectory(prefix="m5_d31_site_") as td:
            tmp_root = Path(td)
            site_dir = tmp_root / "site"
            site_dir.mkdir()
            idx_file = site_dir / "index.html"
            js_file = site_dir / "app.js"
            idx_file.write_text(orig_index, encoding="utf-8")
            js_file.write_text(orig_app_js, encoding="utf-8")

            # Clean baseline (including popover="auto" non-false-positive)
            self.assertIn('popover="auto"', orig_index)
            self.assertEqual(mod.check_site_versions(tmp_root, cargo_ver, major_minor), [])

            # Quoted and semicolon-delimited VER= assignments also pass
            idx_file.write_text(
                orig_index.replace(f"VER={cargo_ver}", f'VER="{cargo_ver}";', 1),
                encoding="utf-8",
            )
            self.assertEqual(mod.check_site_versions(tmp_root, cargo_ver, major_minor), [])
            idx_file.write_text(orig_index, encoding="utf-8")

            def mutate_nth(text: str, pattern: str, nth: int, repl: str, flags: int = 0) -> str:
                matches = list(re.finditer(pattern, text, flags))
                self.assertGreater(len(matches), nth, f"Missing match #{nth} for {pattern}")
                m = matches[nth]
                return text[: m.start()] + repl + text[m.end() :]

            # 1 brand-version + 2 VER= + 3 index.html OmaStudio X.Y = 6 mutations in index.html
            index_mutations = [
                (r'<span\s+class="brand-version">v[^<]+</span>', 0, '<span class="brand-version">v9.9.9</span>', 0),
                (r"""\bVER=(?:["'])?([^\s;'"<>]+)(?:["'])?""", 0, "VER=9.9.9", 0),
                (r"""\bVER=(?:["'])?([^\s;'"<>]+)(?:["'])?""", 1, "VER=9.9.9", 0),
                (r"\bOmaStudio\s+\d+\.\d+(?:\.\d+)?\b", 0, "OmaStudio 9.9", re.IGNORECASE),
                (r"\bOmaStudio\s+\d+\.\d+(?:\.\d+)?\b", 1, "OmaStudio 9.9", re.IGNORECASE),
                (r"\bOmaStudio\s+\d+\.\d+(?:\.\d+)?\b", 2, "OmaStudio 9.9", re.IGNORECASE),
            ]
            for pat, nth, repl, flags in index_mutations:
                idx_file.write_text(mutate_nth(orig_index, pat, nth, repl, flags), encoding="utf-8")
                errs = mod.check_site_versions(tmp_root, cargo_ver, major_minor)
                self.assertTrue(errs, f"Failed to detect index.html drift on {pat} #{nth}")
            idx_file.write_text(orig_index, encoding="utf-8")

            # 6 OmaStudio X.Y / OMASTUDIO X.Y mutations in site/app.js
            js_matches = list(re.finditer(r"\bOmaStudio\s+\d+\.\d+(?:\.\d+)?\b", orig_app_js, re.IGNORECASE))
            self.assertEqual(len(js_matches), 6)
            for nth in range(6):
                js_file.write_text(
                    mutate_nth(orig_app_js, r"\bOmaStudio\s+\d+\.\d+(?:\.\d+)?\b", nth, "OmaStudio 9.9", re.IGNORECASE),
                    encoding="utf-8",
                )
                errs = mod.check_site_versions(tmp_root, cargo_ver, major_minor)
                self.assertTrue(errs, f"Failed to detect app.js drift on occurrence #{nth}")

    def test_d31_cargo_audit_toml_and_dependabot_fuzz(self) -> None:
        audit_path = REPO_ROOT / ".cargo" / "audit.toml"
        audit_text = audit_path.read_text(encoding="utf-8")
        self.assertNotIn("RUSTSEC-2024-0436", audit_text)
        parsed_audit = tomllib.loads(audit_text)
        self.assertEqual(parsed_audit["advisories"]["ignore"], [])

        dep = _load_yaml(REPO_ROOT / ".github" / "dependabot.yml")
        updates = dep.get("updates") or []
        ecosystems = {(u.get("package-ecosystem"), u.get("directory")): u for u in updates}
        self.assertIn(("github-actions", "/"), ecosystems)
        self.assertIn(("cargo", "/"), ecosystems)
        self.assertIn(("cargo", "/fuzz"), ecosystems)
        self.assertEqual(ecosystems[("cargo", "/fuzz")]["schedule"]["interval"], "weekly")

    def test_changelog_unreleased_security_and_fixed(self) -> None:
        cl = (REPO_ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
        m_unrel = re.search(r"^## \[Unreleased\]\n(.*?)(?=^## \[)", cl, re.MULTILINE | re.DOTALL)
        self.assertIsNotNone(m_unrel)
        m_341 = re.search(r"^## \[3\.4\.1\] - \d{4}-\d{2}-\d{2}\n(.*?)(?=^## \[)", cl, re.MULTILINE | re.DOTALL)
        self.assertIsNotNone(m_341)
        assert m_unrel is not None and m_341 is not None
        recent = m_unrel.group(1) + "\n" + m_341.group(1)

        self.assertIn("### Changed", recent)
        self.assertIn("### Fixed", recent)
        self.assertIn("### Security", recent)
        self.assertIn("mobile responsiveness", recent)
        self.assertIn("ExportableSlot", recent)
        self.assertIn("omastudio-status", recent)
        self.assertIn("site/theme-init.js", recent)
        self.assertIn("src/cloud/github.rs", recent)
        self.assertIn("## [3.4.0] - 2026-12-02", cl)

    def test_aur_omastudio_bin_packaging_and_release_workflow(self) -> None:
        aur_dir = REPO_ROOT / "packaging" / "aur" / "omastudio-bin"
        pkgbuild_path = aur_dir / "PKGBUILD"
        srcinfo_path = aur_dir / ".SRCINFO"
        self.assertTrue(pkgbuild_path.is_file())
        self.assertTrue(srcinfo_path.is_file())

        pkgbuild_text = pkgbuild_path.read_text(encoding="utf-8")
        srcinfo_text = srcinfo_path.read_text(encoding="utf-8")
        m_ver = re.search(r"^pkgver=(\S+)$", pkgbuild_text, re.MULTILINE)
        m_x86 = re.search(r"^sha256sums_x86_64=\('([0-9a-f]{64})'\)$", pkgbuild_text, re.MULTILINE)
        m_arm = re.search(r"^sha256sums_aarch64=\('([0-9a-f]{64})'\)$", pkgbuild_text, re.MULTILINE)
        self.assertIsNotNone(m_ver)
        self.assertIsNotNone(m_x86)
        self.assertIsNotNone(m_arm)
        assert m_ver is not None and m_x86 is not None and m_arm is not None

        root_pkgbuild = (REPO_ROOT / "PKGBUILD").read_text(encoding="utf-8")
        m_root_ver = re.search(r"^pkgver=(\S+)$", root_pkgbuild, re.MULTILINE)
        self.assertIsNotNone(m_root_ver)
        assert m_root_ver is not None
        self.assertEqual(m_ver.group(1), m_root_ver.group(1))
        self.assertEqual(len(re.findall(r"^\s+optdepends = ", srcinfo_text, re.MULTILINE)), 22)

        # 1. render-aur-bin.py --check verifies exact PKGBUILD & .SRCINFO parity with root PKGBUILD depends/optdepends
        p_check = subprocess.run(
            [
                sys.executable,
                "-B",
                str(REPO_ROOT / "tools" / "release" / "render-aur-bin.py"),
                "--check",
                "--version",
                m_ver.group(1),
                "--sha256-x86-64",
                m_x86.group(1),
                "--sha256-aarch64",
                m_arm.group(1),
                "--out-dir",
                str(aur_dir),
            ],
            capture_output=True,
            text=True,
            check=False,
            timeout=15,
        )
        self.assertEqual(p_check.returncode, 0, f"{p_check.stdout}\n{p_check.stderr}")

        # 2. Checksums-file rendering works end-to-end into a fresh temp dir and passes bash -n + shellcheck
        with tempfile.TemporaryDirectory() as td:
            td_path = Path(td)
            cs_file = td_path / "checksums.txt"
            cs_file.write_text(
                f"{'a' * 64}  ./omastudio-9.8.7-x86_64-linux.tar.gz\n"
                f"{'b' * 64}  ./omastudio-9.8.7-aarch64-linux.tar.gz\n",
                encoding="utf-8",
            )
            out_dir = td_path / "aur"
            p_gen = subprocess.run(
                [
                    sys.executable,
                    "-B",
                    str(REPO_ROOT / "tools" / "release" / "render-aur-bin.py"),
                    "--version",
                    "v9.8.7",
                    "--checksums",
                    str(cs_file),
                    "--out-dir",
                    str(out_dir),
                ],
                capture_output=True,
                text=True,
                check=False,
                timeout=15,
            )
            self.assertEqual(p_gen.returncode, 0, p_gen.stderr)
            self.assertIn("pkgver=9.8.7", (out_dir / "PKGBUILD").read_text(encoding="utf-8"))
            self.assertIn("\tpkgver = 9.8.7", (out_dir / ".SRCINFO").read_text(encoding="utf-8"))
            self.assertIn("provides = omastudio", srcinfo_text)
            self.assertIn("conflicts = omastudio", srcinfo_text)

        p_bash = subprocess.run(["bash", "-n", str(pkgbuild_path)], capture_output=True, text=True, check=False)
        self.assertEqual(p_bash.returncode, 0, p_bash.stderr)
        p_sc = subprocess.run(
            ["shellcheck", "-s", "bash", "-e", "SC2034,SC2154", str(pkgbuild_path)],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(p_sc.returncode, 0, p_sc.stdout + p_sc.stderr)

        # 3. release.yml publish-aur job is SHA-pinned, least-privilege, pins AUR Ed25519 host key, and skips cleanly without secret
        release_wf = _load_yaml(REPO_ROOT / ".github" / "workflows" / "release.yml")
        pub_aur = release_wf["jobs"]["publish-aur"]
        self.assertEqual(pub_aur.get("permissions"), {"contents": "read"})
        self.assertIn("timeout-minutes", pub_aur)
        self.assertEqual(pub_aur.get("needs"), ["build", "publish"])
        sha_uses_re = re.compile(r"^[^@\s]+@[0-9a-f]{40}$")
        for step in pub_aur["steps"]:
            uses = step.get("uses")
            if uses:
                self.assertRegex(uses, sha_uses_re)
                if uses.startswith("actions/checkout@"):
                    self.assertIs(step.get("with", {}).get("persist-credentials"), False)
        aur_step = next(s for s in pub_aur["steps"] if s.get("name") == "Update AUR omastudio-bin package")
        aur_run = aur_step["run"]
        self.assertIn("AAAAC3NzaC1lZDI1NTE5AAAAIEuBKrPzbawxA/k2g6NcyV5jmqwJ2s+zpgZGZ7tpLIcN", aur_run)
        self.assertIn("StrictHostKeyChecking=yes", aur_run)
        self.assertIn("AUR_SSH_PRIVATE_KEY", aur_run)
        self.assertIn("render-aur-bin.py", aur_run)

    def test_omastudio_auto_syncs_managed_plugin_on_upgrade(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            td_path = Path(td)
            fake_root = td_path / "prefix"
            bin_dir = fake_root / "bin"
            plugin_src = fake_root / "share" / "omastudio" / "omarchy-plugin"
            (plugin_src / "i18n").mkdir(parents=True)
            bin_dir.mkdir(parents=True)

            # Copy real launcher + minimal stub app + upgraded packaged plugin files
            launcher = bin_dir / "omastudio"
            launcher.write_text((REPO_ROOT / "omastudio").read_text(encoding="utf-8"), encoding="utf-8")
            launcher.chmod(0o755)
            stub_app = bin_dir / "omastudio-app"
            stub_app.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
            stub_app.chmod(0o755)
            stub_eng = bin_dir / "omastudio-engine"
            stub_eng.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
            stub_eng.chmod(0o755)

            (plugin_src / "manifest.json").write_text('{"id":"ozdil.omastudio","version":"9.9.9"}\n', encoding="utf-8")
            (plugin_src / "Panel.qml").write_text("// updated panel 9.9.9\n", encoding="utf-8")
            (plugin_src / "i18n" / "en.json").write_text('{"tooltip":"OmaStudio"}\n', encoding="utf-8")

            home = td_path / "home"
            xdg_cfg = home / ".config"
            managed_dir = xdg_cfg / "omarchy" / "plugins" / "ozdil.omastudio"
            managed_dir.mkdir(parents=True)
            (managed_dir / ".omastudio-managed").write_text("managed-by=omastudio\n", encoding="utf-8")
            (managed_dir / "manifest.json").write_text('{"id":"ozdil.omastudio","version":"3.4.0"}\n', encoding="utf-8")
            (managed_dir / "Panel.qml").write_text("// old panel 3.4.0\n", encoding="utf-8")

            env = {
                "PATH": "/usr/bin:/bin",
                "HOME": str(home),
                "USER": "tester",
                "XDG_CONFIG_HOME": str(xdg_cfg),
                "XDG_CACHE_HOME": str(home / ".cache"),
                "XDG_STATE_HOME": str(home / ".local" / "state"),
                "XDG_RUNTIME_DIR": str(td_path / "run"),
            }
            (td_path / "run").mkdir(mode=0o700)

            p = subprocess.run([str(launcher)], env=env, capture_output=True, text=True, check=False, timeout=20)
            self.assertEqual(p.returncode, 0, p.stderr)
            self.assertIn("9.9.9", (managed_dir / "manifest.json").read_text(encoding="utf-8"))
            self.assertIn("updated panel 9.9.9", (managed_dir / "Panel.qml").read_text(encoding="utf-8"))

            # Unmanaged directory (no .omastudio-managed) must never be modified on launch
            (managed_dir / ".omastudio-managed").unlink()
            (managed_dir / "manifest.json").write_text('{"id":"ozdil.omastudio","version":"custom"}\n', encoding="utf-8")
            p2 = subprocess.run([str(launcher)], env=env, capture_output=True, text=True, check=False, timeout=20)
            self.assertEqual(p2.returncode, 0, p2.stderr)
            self.assertIn("custom", (managed_dir / "manifest.json").read_text(encoding="utf-8"))

    def test_github_pacman_repo_workflow_and_pkgname_omastudio(self) -> None:
        wf_path = REPO_ROOT / ".github" / "workflows" / "pacman-repo.yml"
        self.assertTrue(wf_path.is_file())
        wf = _load_yaml(wf_path)
        self.assertEqual(wf.get("permissions"), {})

        sha_uses_re = re.compile(r"^[^@\s]+@[0-9a-f]{40}$")
        for job_id, job in wf["jobs"].items():
            self.assertIn("timeout-minutes", job, f"Missing timeout-minutes on {job_id}")
            for step in job["steps"]:
                uses = step.get("uses")
                if uses:
                    self.assertRegex(uses, sha_uses_re, f"Unpinned uses in {job_id}: {uses}")
                    if uses.startswith("actions/checkout@"):
                        self.assertIs(step.get("with", {}).get("persist-credentials"), False)

        pub_run = next(
            s["run"]
            for s in wf["jobs"]["publish"]["steps"]
            if "gh release" in str(s.get("run", ""))
        )
        self.assertIn("--latest=false", pub_run)
        self.assertIn("pacman-repo-${ARCH}", pub_run)

        verify_run = wf["jobs"]["verify"]["steps"][0]["run"]
        self.assertIn("pacman -Syyu --noconfirm omastudio", verify_run)
        self.assertIn("/usr/bin/omastudio-engine --version", verify_run)

        release_wf = _load_yaml(REPO_ROOT / ".github" / "workflows" / "release.yml")
        pub_pacman = release_wf["jobs"]["publish-pacman-repo"]
        self.assertEqual(pub_pacman.get("uses"), "./.github/workflows/pacman-repo.yml")
        self.assertEqual(pub_pacman.get("needs"), ["build", "publish"])

        with tempfile.TemporaryDirectory() as td:
            out_dir = Path(td)
            p = subprocess.run(
                [
                    sys.executable,
                    "-B",
                    str(REPO_ROOT / "tools" / "release" / "render-aur-bin.py"),
                    "--pkgname",
                    "omastudio",
                    "--version",
                    "3.4.1",
                    "--sha256-x86-64",
                    "a" * 64,
                    "--sha256-aarch64",
                    "b" * 64,
                    "--out-dir",
                    str(out_dir),
                ],
                capture_output=True,
                text=True,
                check=False,
                timeout=15,
            )
            self.assertEqual(p.returncode, 0, p.stderr)
            pb = (out_dir / "PKGBUILD").read_text(encoding="utf-8")
            self.assertIn("pkgname=omastudio\n", pb)
            self.assertIn("replaces=('omastudio-bin')\n", pb)
            p_sc = subprocess.run(
                ["shellcheck", "-s", "bash", "-e", "SC2034,SC2154", str(out_dir / "PKGBUILD")],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(p_sc.returncode, 0, p_sc.stdout + p_sc.stderr)

    def test_omarchy_icons_cli_auto_sync_and_arcade_packaging(self) -> None:
        # 1. Both papercraft & arcade SVG templates exist and are packaged across every target
        paper_tpl = REPO_ROOT / "assets" / "icons" / "papercraft" / "omastudio.svg.tpl"
        arcade_tpl = REPO_ROOT / "assets" / "icons" / "arcade" / "omastudio.svg.tpl"
        self.assertTrue(paper_tpl.is_file() and not paper_tpl.is_symlink())
        self.assertTrue(arcade_tpl.is_file() and not arcade_tpl.is_symlink())
        for rel in (
            "PKGBUILD",
            ".github/workflows/release.yml",
            "tools/release/render-aur-bin.py",
            "packaging/aur/omastudio-bin/PKGBUILD",
            ".github/workflows/pacman-repo.yml",
        ):
            txt = (REPO_ROOT / rel).read_text(encoding="utf-8")
            self.assertIn("icons/arcade/omastudio.svg.tpl", txt, f"{rel} missing arcade icon template")

        # Validate arcade SVG template renders cleanly on dark & light Omarchy palettes
        e2e_dir = str(REPO_ROOT / "tests" / "e2e")
        if e2e_dir not in sys.path:
            sys.path.insert(0, e2e_dir)
        from helpers import PAPERCRAFT_PALETTES, canonical_svg_xml, render_papercraft_svg

        dark_arcade = render_papercraft_svg(arcade_tpl, PAPERCRAFT_PALETTES["tokyo_night_dark"])
        light_arcade = render_papercraft_svg(arcade_tpl, PAPERCRAFT_PALETTES["catppuccin_latte_light"])
        self.assertNotEqual(canonical_svg_xml(dark_arcade), canonical_svg_xml(light_arcade))

        # 2. Live sandbox tests of `omastudio omarchy-icons` + auto-sync + safety boundaries
        with tempfile.TemporaryDirectory() as td:
            td_path = Path(td)
            fake_root = td_path / "prefix"
            bin_dir = fake_root / "bin"
            icons_src = fake_root / "share" / "omastudio" / "icons"
            (icons_src / "papercraft").mkdir(parents=True)
            (icons_src / "arcade").mkdir(parents=True)
            bin_dir.mkdir(parents=True)

            launcher = bin_dir / "omastudio"
            launcher.write_text((REPO_ROOT / "omastudio").read_text(encoding="utf-8"), encoding="utf-8")
            launcher.chmod(0o755)
            stub_app = bin_dir / "omastudio-app"
            stub_app.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
            stub_app.chmod(0o755)
            stub_eng = bin_dir / "omastudio-engine"
            stub_eng.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
            stub_eng.chmod(0o755)

            (icons_src / "papercraft" / "omastudio.svg.tpl").write_text(paper_tpl.read_text(encoding="utf-8"), encoding="utf-8")
            (icons_src / "arcade" / "omastudio.svg.tpl").write_text(arcade_tpl.read_text(encoding="utf-8"), encoding="utf-8")

            home = td_path / "home"
            xdg_cfg = home / ".config"
            xdg_state = home / ".local" / "state"
            omarchy_root = home / ".local" / "share" / "omarchy"
            omarchy_bin = omarchy_root / "bin"
            omarchy_bin.mkdir(parents=True)
            (omarchy_root / "icons" / "papercraft").mkdir(parents=True)
            (xdg_state / "omarchy" / "current" / "theme").mkdir(parents=True)
            (xdg_state / "omarchy" / "current" / "theme" / "colors.toml").write_text(
                'background = "#1a1b26"\nforeground = "#c0caf5"\n', encoding="utf-8"
            )
            shim_log = td_path / "set-icons.log"
            shim = omarchy_bin / "omarchy-theme-set-icons"
            shim.write_text(
                f"#!/bin/sh\n"
                f"if [ \"$OMARCHY_PATH\" != \"{omarchy_root}\" ] || [ ! -d \"$OMARCHY_PATH/icons\" ]; then\n"
                f"  echo \"BAD_OMARCHY_PATH=$OMARCHY_PATH\" >> '{shim_log}'\n"
                f"  exit 1\n"
                f"fi\n"
                f"echo invoked >> '{shim_log}'\n"
                f"mkdir -p \"$XDG_STATE_HOME/omarchy/current/icons\"\n"
                f"if [ -f \"$XDG_CONFIG_HOME/omarchy/icons/papercraft/omastudio.svg.tpl\" ]; then\n"
                f"  cp \"$XDG_CONFIG_HOME/omarchy/icons/papercraft/omastudio.svg.tpl\" \"$XDG_STATE_HOME/omarchy/current/icons/omastudio.svg\"\n"
                f"else\n"
                f"  rm -f \"$XDG_STATE_HOME/omarchy/current/icons/omastudio.svg\"\n"
                f"fi\n",
                encoding="utf-8",
            )
            shim.chmod(0o755)
            run_dir = td_path / "run"
            run_dir.mkdir(mode=0o700)

            env = {
                "PATH": "/usr/bin:/bin",
                "HOME": str(home),
                "USER": "tester",
                "XDG_CONFIG_HOME": str(xdg_cfg),
                "XDG_CACHE_HOME": str(home / ".cache"),
                "XDG_STATE_HOME": str(xdg_state),
                "XDG_RUNTIME_DIR": str(run_dir),
            }

            def run_omastudio(*args: str, extra_env: dict[str, str] | None = None) -> subprocess.CompletedProcess[str]:
                run_env = dict(env)
                if extra_env:
                    run_env.update(extra_env)
                return subprocess.run(
                    [str(launcher), *args],
                    env=run_env,
                    capture_output=True,
                    text=True,
                    check=False,
                    timeout=20,
                )

            def shim_count() -> int:
                if not shim_log.is_file():
                    return 0
                lines = shim_log.read_text(encoding="utf-8").splitlines()
                self.assertTrue(all(line == "invoked" for line in lines), f"Unexpected shim log: {lines}")
                return len(lines)

            # First GUI launch auto-syncs both papercraft & arcade and refreshes icons once
            # even when caller did not pre-set OMARCHY_PATH
            p1 = run_omastudio()
            self.assertEqual(p1.returncode, 0, p1.stderr)
            dst_paper = xdg_cfg / "omarchy" / "icons" / "papercraft" / "omastudio.svg.tpl"
            dst_arcade = xdg_cfg / "omarchy" / "icons" / "arcade" / "omastudio.svg.tpl"
            self.assertTrue(dst_paper.is_file() and not dst_paper.is_symlink())
            self.assertTrue(dst_arcade.is_file() and not dst_arcade.is_symlink())
            self.assertEqual(shim_count(), 1)

            # Second GUI launch hits fast path and does not re-invoke omarchy-theme-set-icons
            p2 = run_omastudio()
            self.assertEqual(p2.returncode, 0, p2.stderr)
            self.assertEqual(shim_count(), 1)

            # `status` reports managed installation + rendered icon
            p_st = run_omastudio("omarchy-icons", "status")
            self.assertEqual(p_st.returncode, 0, p_st.stderr)
            self.assertIn("papercraft: installed (managed):", p_st.stdout)
            self.assertIn("arcade: installed (managed):", p_st.stdout)
            self.assertIn("rendered:", p_st.stdout)

            # Package upgrade auto-updates managed template and refreshes icons
            updated_svg = paper_tpl.read_text(encoding="utf-8") + "<!-- v2 -->\n"
            (icons_src / "papercraft" / "omastudio.svg.tpl").write_text(updated_svg, encoding="utf-8")
            p3 = run_omastudio()
            self.assertEqual(p3.returncode, 0, p3.stderr)
            self.assertIn("<!-- v2 -->", dst_paper.read_text(encoding="utf-8"))
            self.assertEqual(shim_count(), 2)

            # Missing `$OMARCHY_PATH/icons` must safely skip omarchy-theme-set-icons
            # so built-in Omarchy icons can never be cleared.
            bogus_omarchy = td_path / "empty-omarchy"
            bogus_omarchy.mkdir()
            calls_before_bogus = shim_count()
            p_bogus = run_omastudio("omarchy-icons", "install", extra_env={"OMARCHY_PATH": str(bogus_omarchy)})
            self.assertEqual(p_bogus.returncode, 0, p_bogus.stderr)
            self.assertEqual(shim_count(), calls_before_bogus)

            # Custom user edit to papercraft template is preserved across install & remove
            dst_paper.write_text("<svg><!-- user custom --></svg>\n", encoding="utf-8")
            p_inst = run_omastudio("omarchy-icons", "install")
            self.assertEqual(p_inst.returncode, 0, p_inst.stderr)
            self.assertIn("user custom", dst_paper.read_text(encoding="utf-8"))

            p_rm = run_omastudio("omarchy-icons", "remove")
            self.assertEqual(p_rm.returncode, 0, p_rm.stderr)
            self.assertIn("user custom", dst_paper.read_text(encoding="utf-8"))
            self.assertFalse(dst_arcade.exists(), "Managed arcade template should be removed")
            self.assertIn("disabled=1", (xdg_state / "omastudio" / "omarchy-icons.state").read_text(encoding="utf-8"))

            # After `remove`, GUI launch must not reinstall templates
            calls_after_rm = shim_count()
            p4 = run_omastudio()
            self.assertEqual(p4.returncode, 0, p4.stderr)
            self.assertFalse(dst_arcade.exists())
            self.assertEqual(shim_count(), calls_after_rm)

            # `.git` icon set & custom static `omastudio.svg` are never touched on explicit install
            dst_paper.unlink()
            (xdg_cfg / "omarchy" / "icons" / "papercraft" / ".git").mkdir()
            (xdg_cfg / "omarchy" / "icons" / "arcade" / "omastudio.svg").write_text("<svg/>\n", encoding="utf-8")
            p_guard = run_omastudio("omarchy-icons", "install")
            self.assertEqual(p_guard.returncode, 0, p_guard.stderr)
            self.assertFalse(dst_paper.exists(), "Must skip .git icon set")
            self.assertFalse(dst_arcade.exists(), "Must skip set with custom omastudio.svg")

            # Invalid subcommand exits 2
            p_bad = run_omastudio("omarchy-icons", "bogus")
            self.assertEqual(p_bad.returncode, 2)


if __name__ == "__main__":
    unittest.main()
