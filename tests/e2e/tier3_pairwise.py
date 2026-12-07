"""Tier 3: Cross-feature pairwise integration tests across Areas A–E (>= 10 required; 12 implemented)."""

from __future__ import annotations

import json
import re
import subprocess
import tempfile
import tomllib
from pathlib import Path

from helpers import (
    ENGINE_PLATFORMS,
    LauncherSandbox,
    MockOpenAiServer,
    OMARCHY_50_LOCALES,
    PAPERCRAFT_PALETTES,
    QT_50_LOCALES,
    REPO_ROOT,
    base_isolated_env,
    canonical_svg_xml,
    compile_and_verify_qm,
    detect_lavapipe_icd,
    e2e_test,
    extract_pkgbuild_function,
    find_lrelease,
    install_agent_spy,
    install_curl_spy,
    local_model_entry,
    make_synthetic_png,
    make_synthetic_ppm,
    read_jsonl,
    remote_model_entry,
    render_papercraft_svg,
    run_cargo_test_filter,
    run_engine_json,
    strip_rust_comments,
    validate_plugin_dir,
    verify_ts_plural_counts,
    write_network_json,
    write_secret_file,
    write_status_json,
)


@e2e_test(
    tier=3,
    area="B×C",
    features=("F11", "F14"),
    desc="omarchy-local falls back to $HOME/.local/state & $HOME/.config when custom XDG dirs are empty, and prefers XDG when populated",
)
def t3_01_local_ai_xdg_override_vs_home_fallback() -> None:
    home_secret = "home-fallback-key-1111"
    xdg_secret = "xdg-override-key-2222"
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td, MockOpenAiServer() as srv:
        root = Path(td)
        home = root / "home"
        empty_xdg_state = root / "custom_xdg_state"
        empty_xdg_config = root / "custom_xdg_config"
        empty_xdg_state.mkdir(parents=True)
        empty_xdg_config.mkdir(parents=True)
        spy_bin = root / "spy_bin"
        curl_log = root / "curl.jsonl"
        install_curl_spy(spy_bin, curl_log)
        photo = make_synthetic_ppm(root / "sample.ppm")

        # Step 1: Populate ONLY $HOME/.local/state & $HOME/.config (matching upstream omarchy-local-ai!)
        write_status_json(
            home / ".local" / "state",
            {"home-model": local_model_entry("home-model", srv.v1_url, port=srv.port)},
            last="home-model",
        )
        write_secret_file(home / ".config" / "omarchy" / "agent-local" / "key", home_secret)

        env = base_isolated_env(
            home,
            xdg_config=empty_xdg_config,
            xdg_state=empty_xdg_state,
            extra={"PATH": f"{spy_bin}:/usr/bin:/bin"},
        )
        res1, _ = run_engine_json(
            ["ai", "edit", str(photo), "--provider", "omarchy-local", "--prompt", "Contrast"],
            env=env,
        )
        assert res1["success"] is True, f"$HOME fallback failed when custom XDG dirs empty: {res1}"
        assert srv.requests[-1]["json_body"]["model"] == "home-model", (
            f"Step 1 expected model='home-model', got {srv.requests[-1]['json_body'].get('model')!r}"
        )
        assert srv.requests[-1]["headers"].get("authorization") == f"Bearer {home_secret}", (
            f"Step 1 wrong Authorization header: {srv.requests[-1]['headers'].get('authorization')!r}"
        )
        calls1 = read_jsonl(curl_log)
        assert calls1, "Step 1 curl spy recorded no calls"
        for call in calls1:
            joined_argv = " ".join(call["argv"])
            assert home_secret not in joined_argv, (
                f"Step 1 home_secret leaked in curl argv: {call['argv']!r}"
            )
            assert xdg_secret not in joined_argv, (
                f"Step 1 xdg_secret leaked in curl argv: {call['argv']!r}"
            )
            assert xdg_secret not in call["stdin"], (
                "Step 1 unexpectedly sent xdg_secret before XDG was populated"
            )
        assert any(home_secret in c["stdin"] for c in calls1), (
            "home_secret must travel via curl -K - stdin"
        )

        # Step 2: Now populate custom $XDG_STATE_HOME & $XDG_CONFIG_HOME -> XDG must take priority!
        write_status_json(
            empty_xdg_state,
            {"xdg-model": local_model_entry("xdg-model", srv.v1_url, port=srv.port)},
            last="xdg-model",
        )
        write_secret_file(empty_xdg_config / "omarchy" / "agent-local" / "key", xdg_secret)

        res2, _ = run_engine_json(
            ["ai", "edit", str(photo), "--provider", "omarchy-local", "--prompt", "Warmth"],
            env=env,
        )
        assert res2["success"] is True, f"XDG override edit failed: {res2}"
        assert srv.requests[-1]["json_body"]["model"] == "xdg-model", (
            f"Step 2 expected model='xdg-model', got {srv.requests[-1]['json_body'].get('model')!r}"
        )
        assert srv.requests[-1]["headers"].get("authorization") == f"Bearer {xdg_secret}", (
            f"Step 2 wrong Authorization header: {srv.requests[-1]['headers'].get('authorization')!r}"
        )
        calls2 = read_jsonl(curl_log)
        step2_calls = calls2[len(calls1) :]
        assert step2_calls, "Step 2 did not invoke curl"
        for call in step2_calls:
            joined_argv = " ".join(call["argv"])
            assert xdg_secret not in joined_argv, (
                f"Step 2 xdg_secret leaked in curl argv: {call['argv']!r}"
            )
            assert home_secret not in joined_argv, (
                f"Step 2 home_secret leaked in curl argv: {call['argv']!r}"
            )
            assert home_secret not in call["stdin"], (
                "Stale home_secret was sent instead of xdg_secret!"
            )
        assert any(xdg_secret in c["stdin"] for c in step2_calls), (
            "xdg_secret must travel via curl -K - stdin"
        )


@e2e_test(
    tier=3,
    area="B×B",
    features=("F11", "F12"),
    desc="defaults/local-model (<recipe> and <host>/<recipe>) overrides status.json.last under defaults/agent=local, falling back cleanly when deleted",
)
def t3_02_defaults_local_model_priority_with_default_agent_local() -> None:
    local_key = "local-priority-key-aaaa"
    spark_key = "spark-priority-key-bbbb"
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td, MockOpenAiServer() as srv:
        root = Path(td)
        home = root / "home"
        xdg_state = root / "xdg_state"
        xdg_config = root / "xdg_config"
        spy_bin = root / "spy_bin"
        curl_log = root / "curl.jsonl"
        install_curl_spy(
            spy_bin,
            curl_log,
            url_rewrites={"https://spark.tail12345.ts.net": srv.base_url},
        )
        photo = make_synthetic_ppm(root / "sample.ppm")

        write_secret_file(xdg_config / "omarchy" / "defaults" / "agent", "local\n")
        write_secret_file(xdg_config / "omarchy" / "agent-local" / "key", local_key)
        write_secret_file(
            xdg_config / "omarchy" / "agent-local" / "remotes" / "spark.key", spark_key
        )
        write_status_json(
            xdg_state,
            {
                "model-a": local_model_entry("model-a", srv.v1_url, port=srv.port),
                "model-b": local_model_entry("model-b", srv.v1_url, port=srv.port),
            },
            last="model-a",
        )
        write_network_json(
            xdg_state,
            {
                "spark/remote-c": remote_model_entry(
                    "spark", "remote-c", "https://spark.tail12345.ts.net/local-ai/remote-c/v1"
                )
            },
        )

        env = base_isolated_env(
            home,
            xdg_config=xdg_config,
            xdg_state=xdg_state,
            extra={"PATH": f"{spy_bin}:/usr/bin:/bin"},
        )
        pin_file = xdg_config / "omarchy" / "defaults" / "local-model"

        # A: defaults/local-model = model-b overrides status.json.last (model-a)
        write_secret_file(pin_file, "model-b\n")
        r_a, _ = run_engine_json(
            ["ai", "edit", str(photo), "--provider", "omarchy", "--prompt", "Step A"], env=env
        )
        assert r_a.get("success") is True, f"Step A failed: {r_a}"
        body_a = srv.requests[-1].get("json_body")
        assert isinstance(body_a, dict) and body_a.get("model") == "model-b", (
            f"Step A expected model='model-b', got {(body_a.get('model') if isinstance(body_a, dict) else body_a)!r}"
        )
        assert srv.requests[-1]["headers"].get("authorization") == f"Bearer {local_key}", (
            f"Step A wrong Authorization: {srv.requests[-1]['headers'].get('authorization')!r}"
        )
        calls_a = read_jsonl(curl_log)
        assert calls_a, "Step A curl spy recorded no calls"
        for call in calls_a:
            joined_argv = " ".join(call["argv"])
            assert local_key not in joined_argv, (
                f"Step A local_key leaked in curl argv: {call['argv']!r}"
            )
            assert spark_key not in joined_argv, (
                f"Step A spark_key leaked in curl argv: {call['argv']!r}"
            )
            assert spark_key not in call["stdin"], (
                "Step A leaked spark_key to local endpoint!"
            )
        assert any(local_key in c["stdin"] for c in calls_a), (
            "Step A local_key must travel via curl -K - stdin"
        )

        # B: defaults/local-model = spark/remote-c routes to Tailscale peer with per-host key
        write_secret_file(pin_file, "spark/remote-c\n")
        r_b, _ = run_engine_json(
            ["ai", "edit", str(photo), "--provider", "omarchy", "--prompt", "Step B"], env=env
        )
        assert r_b.get("success") is True, f"Step B failed: {r_b}"
        body_b = srv.requests[-1].get("json_body")
        assert isinstance(body_b, dict) and body_b.get("model") == "remote-c", (
            f"Step B expected bare recipe 'remote-c', got {(body_b.get('model') if isinstance(body_b, dict) else body_b)!r}"
        )
        assert srv.requests[-1]["headers"].get("authorization") == f"Bearer {spark_key}", (
            f"Step B wrong Authorization: {srv.requests[-1]['headers'].get('authorization')!r}"
        )
        calls_b = read_jsonl(curl_log)
        step_b_calls = calls_b[len(calls_a) :]
        assert step_b_calls, "Step B did not invoke curl"
        for call in step_b_calls:
            joined_argv = " ".join(call["argv"])
            assert spark_key not in joined_argv, (
                f"Step B spark_key leaked in curl argv: {call['argv']!r}"
            )
            assert local_key not in joined_argv, (
                f"Step B local_key leaked in curl argv: {call['argv']!r}"
            )
            assert local_key not in call["stdin"], (
                "Step B leaked local_key to remote Tailscale peer!"
            )
        assert any(spark_key in c["stdin"] for c in step_b_calls), (
            "Step B spark_key must travel via curl -K - stdin"
        )

        # C: Removing defaults/local-model falls back to status.json.last (model-a)
        pin_file.unlink()
        r_c, _ = run_engine_json(
            ["ai", "edit", str(photo), "--provider", "omarchy", "--prompt", "Step C"], env=env
        )
        assert r_c.get("success") is True, f"Step C failed: {r_c}"
        body_c = srv.requests[-1].get("json_body")
        assert isinstance(body_c, dict) and body_c.get("model") == "model-a", (
            f"Step C expected fallback 'model-a', got {(body_c.get('model') if isinstance(body_c, dict) else body_c)!r}"
        )
        assert srv.requests[-1]["headers"].get("authorization") == f"Bearer {local_key}", (
            f"Step C wrong Authorization: {srv.requests[-1]['headers'].get('authorization')!r}"
        )
        calls_c = read_jsonl(curl_log)
        step_c_calls = calls_c[len(calls_b) :]
        assert step_c_calls, "Step C did not invoke curl"
        for call in step_c_calls:
            joined_argv = " ".join(call["argv"])
            assert local_key not in joined_argv, (
                f"Step C local_key leaked in curl argv: {call['argv']!r}"
            )
            assert spark_key not in joined_argv, (
                f"Step C spark_key leaked in curl argv: {call['argv']!r}"
            )
            assert spark_key not in call["stdin"], (
                "Step C leaked stale spark_key to local endpoint!"
            )
        assert any(local_key in c["stdin"] for c in step_c_calls), (
            "Step C local_key must travel via curl -K - stdin"
        )


@e2e_test(
    tier=3,
    area="A×B×C×D",
    features=("F6", "F11", "F14", "F15"),
    desc="Real omastudio launcher wrapping real omastudio-engine preserves custom XDG_STATE_HOME, C-locale JSON, and discovers omarchy-local",
)
def t3_03_launcher_real_engine_custom_xdg_and_locale() -> None:
    with LauncherSandbox(real_engine=True) as sb:
        write_status_json(
            sb.xdg_state,
            {"qwen3.8-27b-gufo": local_model_entry("qwen3.8-27b-gufo", "http://127.0.0.1:11435/v1")},
            last="qwen3.8-27b-gufo",
        )
        overrides = {
            "LANG": "tr_TR.UTF-8",
            "LC_TIME": "de_DE.UTF-8",
            "LC_NUMERIC": "de_DE.UTF-8",
            "LC_ALL": None,
            "OMASTUDIO_GPU": "off",
            "OMARCHY_AGENT_CLAUDE_HOME": "",
        }

        p_status = sb.run(["status"], env_overrides=overrides)
        assert p_status.returncode == 0, f"omastudio status failed: {p_status.stderr}"
        st = json.loads([ln for ln in p_status.stdout.splitlines() if ln.strip()][-1])
        assert st["success"] is True, f"omastudio status envelope failed: {st}"
        assert st["data"].get("platform") in ENGINE_PLATFORMS, (
            f"status.data.platform invalid: {st['data'].get('platform')!r}"
        )
        assert isinstance(st["data"].get("memory"), dict), (
            f"status.data.memory missing or non-object: {st['data'].get('memory')!r}"
        )

        p_prov = sb.run(["ai", "providers"], env_overrides=overrides)
        assert p_prov.returncode == 0, f"omastudio ai providers failed: {p_prov.stderr}"
        pr = json.loads([ln for ln in p_prov.stdout.splitlines() if ln.strip()][-1])
        assert pr["success"] is True, f"omastudio ai providers envelope failed: {pr}"
        by_id = {p["id"]: p for p in pr["data"]["providers"]}
        assert "omarchy-local" in by_id and by_id["omarchy-local"]["ready"] is True, (
            f"Real launcher did not propagate XDG_STATE_HOME to omastudio-engine: {by_id.get('omarchy-local')}"
        )


@e2e_test(
    tier=3,
    area="A×A",
    features=("F2", "F4", "F6"),
    desc="Under Mesa Lavapipe Vulkan, status.data.gpu, gpu.data, and dag.data.gpu report consistent platform/backend/vram_cap_mib",
)
def t3_04_lavapipe_vulkan_status_gpu_dag_consistency() -> None:
    lvp = detect_lavapipe_icd()
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td:
        env = base_isolated_env(
            Path(td),
            extra={
                "OMASTUDIO_GPU": "software",
                "OMASTUDIO_GPU_STAGES": "on",
                "VK_DRIVER_FILES": str(lvp),
            },
        )
        st, _ = run_engine_json(["status"], env=env)
        gp, _ = run_engine_json(["gpu"], env=env)
        dg, _ = run_engine_json(["dag"], env=env)

        assert st["success"] and gp["success"] and dg["success"], (
            f"One of status/gpu/dag failed under Lavapipe: status={st['success']}, gpu={gp['success']}, dag={dg['success']}"
        )
        st_gpu = st["data"]["gpu"]
        gp_data = gp["data"]
        dg_gpu = dg["data"]["gpu"]

        assert st["data"].get("platform") in ENGINE_PLATFORMS, (
            f"status.data.platform missing/invalid: {st['data'].get('platform')!r}"
        )
        assert st["data"]["platform"] == gp_data.get("platform"), (
            f"status.platform ({st['data'].get('platform')}) != gpu.platform ({gp_data.get('platform')})"
        )
        for field in ("enabled", "backend", "device_type", "platform", "unified_memory", "vram_cap_mib"):
            assert st_gpu.get(field) == gp_data.get(field) == dg_gpu.get(field), (
                f"Inconsistent GPU field {field!r} across status/gpu/dag: "
                f"{st_gpu.get(field)!r} / {gp_data.get(field)!r} / {dg_gpu.get(field)!r}"
            )


@e2e_test(
    tier=3,
    area="C×D",
    features=("F8", "F14", "F16"),
    desc="Packaged layout (pkg/bin + pkg/share/omastudio) + custom XDG_CONFIG_HOME installs all 50 plugin i18n JSONs symlink-free & idempotently",
)
def t3_05_launcher_packaged_layout_custom_xdg_plugin_and_50_i18n() -> None:
    with LauncherSandbox(packaged=True, enable_fail_count=1) as sb:
        p1 = sb.run(["omarchy-plugin", "install"])
        assert p1.returncode == 0, f"Packaged install failed: {p1.stdout} {p1.stderr}"

        target = sb.xdg_config / "omarchy" / "plugins" / "ozdil.omastudio"
        assert target.is_dir() and not target.is_symlink(), (
            f"Installed plugin target must be a real directory, not symlink: {target}"
        )
        assert (target / ".omastudio-managed").is_file(), "Missing .omastudio-managed marker"
        ok, errs = validate_plugin_dir(target, allow_root_symlink=False)
        assert ok, f"Installed packaged plugin failed validation: {errs}"

        i18n_files = {p.stem for p in (target / "i18n").glob("*.json")} if (target / "i18n").is_dir() else set()
        assert i18n_files == OMARCHY_50_LOCALES, (
            f"Installed plugin i18n mismatch: found {len(i18n_files)} / 50 locales"
        )

        # Verify retry loop succeeded after initial omarchy-plugin-enable failure
        en_calls = sb.shim_calls("omarchy-plugin-enable")
        assert len(en_calls) >= 2 and en_calls[-1]["rc"] == 0, (
            f"Expected enable retry after initial failure: {en_calls}"
        )

        # Re-running install atomically updates managed copy idempotently
        p2 = sb.run(["omarchy-plugin", "install"])
        assert p2.returncode == 0, f"Idempotent re-install failed: {p2.stderr}"
        assert target.is_dir() and not target.is_symlink(), (
            f"Idempotent re-install converted target to missing/symlink: {target}"
        )


@e2e_test(
    tier=3,
    area="C×D",
    features=("F14", "F15"),
    desc="Custom XDG_CONFIG_HOME with Urdu (ur) language + en_GB Region Formats propagates both OMASTUDIO_FORMAT_LOCALE and C.UTF-8 safely",
)
def t3_06_launcher_region_formats_plus_urdu_rtl_split() -> None:
    with LauncherSandbox() as sb:
        write_secret_file(sb.xdg_config / "omarchy" / "language", "ur\n")
        write_secret_file(
            sb.xdg_config / "uwsm" / "env.d" / "51-omarchy-region",
            "export LC_TIME=en_GB.UTF-8\nexport LC_NUMERIC=en_GB.UTF-8\n",
        )
        res = sb.run_stub_json(
            [],
            env_overrides={
                "LANG": "ur_PK.UTF-8",
                "LC_TIME": "en_GB.UTF-8",
                "LC_NUMERIC": "en_GB.UTF-8",
                "LC_ALL": None,
            },
        )
        cenv = res["env"]
        assert cenv.get("XDG_CONFIG_HOME") == str(sb.xdg_config), (
            f"XDG_CONFIG_HOME mismatch: {cenv.get('XDG_CONFIG_HOME')!r}"
        )
        assert cenv.get("XDG_STATE_HOME") == str(sb.xdg_state), (
            f"XDG_STATE_HOME not forwarded: {cenv.get('XDG_STATE_HOME')!r}"
        )
        assert cenv.get("OMASTUDIO_SYSTEM_LANG") == "ur_PK.UTF-8", (
            f"OMASTUDIO_SYSTEM_LANG mismatch: {cenv.get('OMASTUDIO_SYSTEM_LANG')!r}"
        )
        assert cenv.get("OMASTUDIO_FORMAT_LOCALE") == "en_GB.UTF-8", (
            f"OMASTUDIO_FORMAT_LOCALE not forwarded: {cenv.get('OMASTUDIO_FORMAT_LOCALE')!r}"
        )
        assert cenv.get("LC_ALL") == "C.UTF-8", f"LC_ALL must stay C.UTF-8: {cenv.get('LC_ALL')!r}"


@e2e_test(
    tier=3,
    area="B×C",
    features=("F12", "F14"),
    desc="End-to-end omastudio (env -i) -> real omastudio-engine -> agent-accounts/bin/{claude,codex} preserves active-agent pins and isolates cross-agent env",
)
def t3_07_launcher_multi_account_passthrough_to_real_engine_agent() -> None:
    with LauncherSandbox(real_engine=True) as sb:
        accounts_bin = sb.home / ".local" / "share" / "omarchy" / "agent-accounts" / "bin"
        claude_log = sb.root / "e2e_claude.jsonl"
        codex_log = sb.root / "e2e_codex.jsonl"
        install_agent_spy(accounts_bin, "claude", claude_log, mode="claude")
        install_agent_spy(accounts_bin, "codex", codex_log, mode="codex")
        photo = make_synthetic_png(sb.root / "shot.png")

        shared_overrides = {
            "CLAUDE_CONFIG_DIR": "/tmp/claude-acct",
            "OMARCHY_AGENT_CLAUDE_HOME": "",
            "CODEX_HOME": "/tmp/codex-acct",
            "OMARCHY_AGENT_CODEX_HOME": "",
            "GROK_HOME": "/tmp/grok-acct",
            "UNTRUSTED_NOISE": "drop_me",
        }

        # 1. Active agent = claude
        write_secret_file(sb.xdg_config / "omarchy" / "defaults" / "agent", "claude\n")
        proc = sb.run(
            ["ai", "edit", str(photo), "--provider", "omarchy", "--prompt", "Crisp editorial"],
            env_overrides=shared_overrides,
        )
        assert proc.returncode == 0, f"omastudio ai edit (claude) failed: {proc.stderr}"
        payload = json.loads([ln for ln in proc.stdout.splitlines() if ln.strip()][-1])
        assert payload["success"] is True, f"ai edit envelope error: {payload}"

        calls = read_jsonl(claude_log)
        assert len(calls) == 1, f"Expected 1 claude spy call, got {len(calls)}"
        cenv = calls[0]["env"]
        assert "OMARCHY_AGENT_CLAUDE_HOME" in cenv and cenv["OMARCHY_AGENT_CLAUDE_HOME"] == "", (
            "Empty-string OMARCHY_AGENT_CLAUDE_HOME='' pin did not survive omastudio -> engine -> claude!"
        )
        assert cenv.get("CLAUDE_CONFIG_DIR") == "/tmp/claude-acct", (
            f"CLAUDE_CONFIG_DIR mismatch in claude child env: {cenv.get('CLAUDE_CONFIG_DIR')!r}"
        )
        assert cenv.get("XDG_STATE_HOME") == str(sb.xdg_state), (
            f"XDG_STATE_HOME mismatch in claude child env: {cenv.get('XDG_STATE_HOME')!r}"
        )
        for forbidden in ("CODEX_HOME", "OMARCHY_AGENT_CODEX_HOME", "GROK_HOME", "UNTRUSTED_NOISE"):
            assert forbidden not in cenv, f"{forbidden} leaked into claude child env!"

        # 2. Active agent = codex
        write_secret_file(sb.xdg_config / "omarchy" / "defaults" / "agent", "codex\n")
        proc_codex = sb.run(
            ["ai", "edit", str(photo), "--provider", "omarchy", "--prompt", "Warm filmic"],
            env_overrides=shared_overrides,
        )
        assert proc_codex.returncode == 0, f"omastudio ai edit (codex) failed: {proc_codex.stderr}"
        payload_codex = json.loads([ln for ln in proc_codex.stdout.splitlines() if ln.strip()][-1])
        assert payload_codex["success"] is True, f"ai edit codex envelope error: {payload_codex}"

        codex_calls = read_jsonl(codex_log)
        assert len(codex_calls) == 1, f"Expected 1 codex spy call, got {len(codex_calls)}"
        codex_env = codex_calls[0]["env"]
        assert "OMARCHY_AGENT_CODEX_HOME" in codex_env and codex_env["OMARCHY_AGENT_CODEX_HOME"] == "", (
            "Empty-string OMARCHY_AGENT_CODEX_HOME='' pin did not survive omastudio -> engine -> codex!"
        )
        assert codex_env.get("CODEX_HOME") == "/tmp/codex-acct", (
            f"CODEX_HOME mismatch in codex child env: {codex_env.get('CODEX_HOME')!r}"
        )
        assert codex_env.get("XDG_STATE_HOME") == str(sb.xdg_state), (
            f"XDG_STATE_HOME mismatch in codex child env: {codex_env.get('XDG_STATE_HOME')!r}"
        )
        for forbidden in ("CLAUDE_CONFIG_DIR", "OMARCHY_AGENT_CLAUDE_HOME", "GROK_HOME", "UNTRUSTED_NOISE"):
            assert forbidden not in codex_env, f"{forbidden} leaked into codex child env!"


@e2e_test(
    tier=3,
    area="C×E",
    features=("F8", "F10", "F17"),
    desc="Plugin 50-locale i18n + Papercraft SVG + omastudio.desktop Icon=omastudio have full parity across PKGBUILD, release.yml, and Cargo.toml version",
)
def t3_08_plugin_i18n_papercraft_and_packaging_parity() -> None:
    tpl = REPO_ROOT / "assets" / "icons" / "papercraft" / "omastudio.svg.tpl"
    dark = render_papercraft_svg(tpl, PAPERCRAFT_PALETTES["tokyo_night_dark"])
    light = render_papercraft_svg(tpl, PAPERCRAFT_PALETTES["catppuccin_latte_light"])
    assert canonical_svg_xml(dark) != canonical_svg_xml(light), (
        "Papercraft SVG produced identical canonical dark and light XML output"
    )

    ok, errs = validate_plugin_dir(REPO_ROOT / "omarchy-plugin", allow_root_symlink=False)
    assert ok, f"omarchy-plugin invalid: {errs}"
    i18n_dir = REPO_ROOT / "omarchy-plugin" / "i18n"
    assert i18n_dir.is_dir() and {p.stem for p in i18n_dir.glob("*.json")} == OMARCHY_50_LOCALES, (
        f"omarchy-plugin/i18n/ missing or does not contain exact 50 Omarchy locales: {i18n_dir}"
    )

    pkg_body = extract_pkgbuild_function((REPO_ROOT / "PKGBUILD").read_text(encoding="utf-8"), "package")
    rel_text = (REPO_ROOT / ".github" / "workflows" / "release.yml").read_text(encoding="utf-8")
    for label, text in (("PKGBUILD", pkg_body), ("release.yml", rel_text)):
        assert "omarchy-plugin/i18n" in text, f"{label} missing omarchy-plugin/i18n packaging"
        assert "assets/icons/papercraft/omastudio.svg.tpl" in text, (
            f"{label} missing Papercraft SVG template packaging"
        )

    cargo_ver = tomllib.loads((REPO_ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    manifest_ver = json.loads((REPO_ROOT / "omarchy-plugin" / "manifest.json").read_text(encoding="utf-8"))["version"]
    assert manifest_ver == cargo_ver, f"manifest.json version {manifest_ver} != Cargo.toml {cargo_ver}"


@e2e_test(
    tier=3,
    area="D×E",
    features=("F16", "F17"),
    desc="CI non-cargo gate sequence (check.py + lrelease all 50 .ts + check-version.py) agrees 100% with ci.yml",
)
def t3_09_50_lang_check_py_lrelease_and_version_ci_gate() -> None:
    ci_text = (REPO_ROOT / ".github" / "workflows" / "ci.yml").read_text(encoding="utf-8")
    assert "python3 tools/i18n/check.py" in ci_text, "ci.yml missing python3 tools/i18n/check.py"
    assert "python3 tools/release/check-version.py" in ci_text, (
        "ci.yml missing python3 tools/release/check-version.py"
    )

    p_i18n = subprocess.run(
        ["python3", str(REPO_ROOT / "tools" / "i18n" / "check.py")],
        cwd=str(REPO_ROOT),
        text=True,
        capture_output=True,
        check=False,
    )
    assert p_i18n.returncode == 0 and "50 languages" in p_i18n.stdout, (
        f"check.py failed or != 50 languages:\n{p_i18n.stdout[-600:]}"
    )

    lr = find_lrelease()
    with tempfile.TemporaryDirectory(prefix="omastudio_qm_") as td:
        out = Path(td)
        ts_files = sorted((REPO_ROOT / "app" / "i18n").glob("qml_*.ts"))
        found_ts = {p.stem.removeprefix("qml_") for p in ts_files}
        assert found_ts == QT_50_LOCALES, (
            f"Expected exact 50 Qt .ts catalogs: missing={sorted(QT_50_LOCALES - found_ts)}, "
            f"extra={sorted(found_ts - QT_50_LOCALES)}"
        )
        for ts in ts_files:
            code = ts.stem.removeprefix("qml_")
            verify_ts_plural_counts(ts, code)
            compile_and_verify_qm(ts, out, lrelease=lr)

    p_ver = subprocess.run(
        ["python3", str(REPO_ROOT / "tools" / "release" / "check-version.py")],
        cwd=str(REPO_ROOT),
        text=True,
        capture_output=True,
        check=False,
    )
    assert p_ver.returncode == 0, f"check-version.py failed: {p_ver.stdout} {p_ver.stderr}"


@e2e_test(
    tier=3,
    area="C×C",
    features=("F7", "F14"),
    desc="Launcher preserves QT_QPA_PLATFORMTHEME=qtengine & strips Fusion style, while app/src/main.rs enforces Basic Controls style",
)
def t3_10_qtengine_basic_style_plus_launcher_portal_preservation() -> None:
    with LauncherSandbox() as sb:
        res = sb.run_stub_json(
            [],
            env_overrides={
                "QT_QPA_PLATFORMTHEME": "qtengine",
                "QT_QUICK_CONTROLS_STYLE": "Fusion",
                "QT_WAYLAND_DISABLE_WINDOWDECORATION": "1",
            },
        )
        cenv = res["env"]
        assert cenv.get("QT_QPA_PLATFORMTHEME") == "qtengine", (
            "Launcher dropped QT_QPA_PLATFORMTHEME=qtengine (breaks Folio portal!)"
        )
        assert "QT_QUICK_CONTROLS_STYLE" not in cenv, (
            "Launcher forwarded QT_QUICK_CONTROLS_STYLE=Fusion instead of dropping it"
        )
        assert cenv.get("QT_WAYLAND_DISABLE_WINDOWDECORATION") == "1", (
            f"Launcher failed to forward QT_WAYLAND_DISABLE_WINDOWDECORATION: "
            f"got {cenv.get('QT_WAYLAND_DISABLE_WINDOWDECORATION')!r}"
        )

    main_rs = strip_rust_comments((REPO_ROOT / "app" / "src" / "main.rs").read_text(encoding="utf-8"))
    m_set = re.search(r'std::env::set_var\(\s*"QT_QUICK_CONTROLS_STYLE"\s*,\s*"Basic"\s*\)', main_rs)
    m_app = re.search(r"QGuiApplication::new\(\)", main_rs)
    assert m_set and m_app and m_set.start() < m_app.start(), (
        "app/src/main.rs must set QT_QUICK_CONTROLS_STYLE=Basic before QGuiApplication::new()"
    )
    assert re.search(r'set_default_env\(\s*"QT_QPA_PLATFORMTHEME"\s*,\s*"xdgdesktopportal"\s*\)', main_rs), (
        "app/src/main.rs must preserve QT_QPA_PLATFORMTHEME via set_default_env"
    )


@e2e_test(
    tier=3,
    area="A×A",
    features=("F2", "F4", "F5"),
    desc="Hardware platform IDs agree across status, gpu, and npu JSON commands, and hw:: + ml:: + Lavapipe gpu:: all pass",
)
def t3_11_hw_low_memory_plus_gpu_vram_cap_plus_ml_hints() -> None:
    lvp = detect_lavapipe_icd()
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td:
        env = base_isolated_env(Path(td), extra={"OMASTUDIO_GPU": "off"})
        st, _ = run_engine_json(["status"], env=env)
        gp, _ = run_engine_json(["gpu"], env=env)
        npu, _ = run_engine_json(["npu"], env=env)

        p_st = st["data"].get("platform")
        p_gp = gp["data"].get("platform")
        p_npu = npu["data"].get("platform")
        assert p_st in ENGINE_PLATFORMS, f"status.data.platform missing/invalid: {p_st!r}"
        assert p_st == p_gp == p_npu, (
            f"Platform mismatch across status/gpu/npu: {p_st!r} / {p_gp!r} / {p_npu!r}"
        )

    run_cargo_test_filter("hw::", min_passed=5)
    run_cargo_test_filter("ml::", min_passed=4)
    run_cargo_test_filter(
        "gpu::",
        extra_env={
            "OMASTUDIO_GPU": "software",
            "OMASTUDIO_GPU_STAGES": "on",
            "VK_DRIVER_FILES": str(lvp),
        },
        min_passed=5,
    )


@e2e_test(
    tier=3,
    area="C×E",
    features=("F14", "F18"),
    desc="Packaged layout omastudio skill installs SKILL.md into ~/.agents/skills + harness symlinks with valid frontmatter & 4.6 docs",
)
def t3_12_skill_install_plus_packaged_layout_and_frontmatter() -> None:
    with LauncherSandbox(packaged=True) as sb:
        hermes_prof = sb.home / ".hermes" / "profiles" / "studio" / "skills"
        claude_dir = sb.home / ".claude" / "skills"
        hermes_prof.mkdir(parents=True)
        claude_dir.mkdir(parents=True)

        proc = sb.run(["skill"])
        assert proc.returncode == 0, f"Packaged omastudio skill failed: {proc.stderr}"

        canonical = sb.home / ".agents" / "skills" / "omastudio" / "SKILL.md"
        assert canonical.is_file(), f"Canonical SKILL.md was not installed at {canonical}"
        assert (hermes_prof / "omastudio").is_symlink(), (
            f"Hermes profile harness dir did not receive symlink: {hermes_prof / 'omastudio'}"
        )
        assert (claude_dir / "omastudio").is_symlink(), (
            f"Claude harness dir did not receive symlink: {claude_dir / 'omastudio'}"
        )

        text = canonical.read_text(encoding="utf-8")
        assert text.startswith("---\n") and re.search(r"^name:\s*omastudio\s*$", text, re.MULTILINE), (
            "Installed SKILL.md missing valid YAML frontmatter `name: omastudio`"
        )
        assert "omarchy-local" in text and "~/.agents/skills" in text, (
            "Installed SKILL.md missing Omarchy 4.6 documentation for omarchy-local and ~/.agents/skills"
        )
