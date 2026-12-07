"""Tier 4: Real-world multi-step E2E application scenarios (all 8 complete user workflows)."""

from __future__ import annotations

import glob
import json
import re
import shutil
import subprocess
import tempfile
import tomllib
from pathlib import Path

from helpers import (
    ENGINE_PLATFORMS,
    EXPECTED_CHECK_PY_SCRIPTS,
    LauncherSandbox,
    MockOpenAiServer,
    OMARCHY_50_LOCALES,
    OMARCHY_TO_QT_MAP,
    PAPERCRAFT_PALETTES,
    QT_50_LOCALES,
    REPO_ROOT,
    UPSTREAM_OMARCHY_PLATFORMS,
    assert_notify_desktop_contract,
    assert_valid_glassy_rule,
    base_isolated_env,
    canonical_svg_xml,
    compile_and_verify_qm,
    detect_lavapipe_icd,
    e2e_test,
    extract_pkgbuild_function,
    extract_pkgbuild_optdepends,
    extract_workflow_uses,
    find_lrelease,
    has_strict_cargo_clippy,
    install_agent_spy,
    install_curl_spy,
    job_invokes_engine_subcommand,
    local_model_entry,
    make_openai_chat_response,
    make_synthetic_png,
    make_synthetic_ppm,
    parse_i18n_native_names,
    parse_python_dict_literal,
    parse_workflow_jobs,
    read_jsonl,
    remote_model_entry,
    render_papercraft_svg,
    run_cargo_test_filter,
    run_engine_json,
    strip_qml_comments,
    validate_notification_argv,
    validate_plugin_dir,
    verify_ts_plural_counts,
    write_network_json,
    write_secret_file,
    write_status_json,
)


@e2e_test(
    tier=4,
    area="Scenario-1",
    features=("F2", "F3", "F4", "F5", "F6", "F17"),
    desc="Workflow 1: Snapdragon X1/X2 (aarch64-qualcomm) laptop onboarding — HW detect, Vulkan 5-ext pre-flight, QNN libQnnHtp, status/gpu/npu, AboutDialog & PKGBUILD",
)
def t4_01_snapdragon_x2_user_onboarding_workflow() -> None:
    # Step 1: Hardware platform detector covers Snapdragon X1 (Hamoa/Purwa) & X2 (Glymur/Mahua/Kalambo) + UEFI gate
    hw_rs = REPO_ROOT / "src" / "hw.rs"
    assert hw_rs.is_file(), "src/hw.rs missing"
    hw_src = hw_rs.read_text(encoding="utf-8")
    for token in ("qcom,x1e80100", "qcom,x1p42100", "qcom,glymur", "qcom,mahua", "qcom,kalambo", "firmware/efi"):
        assert token in hw_src, f"Snapdragon X1/X2 contract missing {token!r} in src/hw.rs"
    run_cargo_test_filter("hw::", min_passed=5)

    # Step 2: Vulkan pre-flight + DMA-BUF fallback prevents crash on missing Turnip zap shaders / extensions
    run_cargo_test_filter("viewport_rhi::", min_passed=1)
    run_cargo_test_filter("preview_shm::", min_passed=1)

    # Step 3: QNN EP checks libQnnHtp.so and populates Snapdragon hints
    ml_src = (REPO_ROOT / "src" / "ml.rs").read_text(encoding="utf-8")
    assert "libQnnHtp.so" in ml_src and "/opt/qcom/aistack/qairt/lib/aarch64-linux-gnu" in ml_src, (
        "src/ml.rs missing libQnnHtp.so or QAIRT aarch64 search path"
    )
    run_cargo_test_filter("ml::", min_passed=4)

    # Step 4: Live CLI status + Lavapipe gpu + npu JSON inspection
    lvp = detect_lavapipe_icd()
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td:
        env = base_isolated_env(
            Path(td),
            extra={"OMASTUDIO_GPU": "software", "OMASTUDIO_GPU_STAGES": "on", "VK_DRIVER_FILES": str(lvp)},
        )
        st, _ = run_engine_json(["status"], env=env)
        gp, _ = run_engine_json(["gpu"], env=env)
        npu, _ = run_engine_json(["npu"], env=env)
        assert st["data"].get("platform") in ENGINE_PLATFORMS, (
            f"status.data.platform missing/invalid: {st['data'].get('platform')!r}"
        )
        assert st["data"].get("omarchy_platform") in UPSTREAM_OMARCHY_PLATFORMS, (
            f"status.data.omarchy_platform invalid: {st['data'].get('omarchy_platform')!r}"
        )
        assert gp["data"].get("enabled") is True and gp["data"].get("backend") == "Vulkan", (
            f"Expected Lavapipe Vulkan GPU enabled=True, got {gp['data']}"
        )
        assert isinstance(npu["data"].get("hints"), list), (
            f"npu.data.hints must be a list: {npu['data']}"
        )

    # Step 5: AboutDialog.qml displays platform & PKGBUILD/README guide Snapdragon users to qcom-firmware-extract
    about = (REPO_ROOT / "app" / "qml" / "AboutDialog.qml").read_text(encoding="utf-8")
    assert re.search(r"\bd\.platform\b", about), "AboutDialog.qml missing d.platform binding"
    opt_text = "\n".join(extract_pkgbuild_optdepends((REPO_ROOT / "PKGBUILD").read_text(encoding="utf-8")))
    assert "vulkan-freedreno" in opt_text and "qcom-firmware-extract" in opt_text, (
        f"PKGBUILD optdepends missing vulkan-freedreno/qcom-firmware-extract: {opt_text!r}"
    )


@e2e_test(
    tier=4,
    area="Scenario-2",
    features=("F2", "F3", "F4", "F5", "F6", "F17"),
    desc="Workflow 2: NVIDIA N1X (BIOS 0.x simpledrm & release BIOS) + GB10 DGX Spark — ACPI/PCI detect, GPUReclaim, unified VRAM cap, CUDA/TRT & docs",
)
def t4_02_nvidia_n1x_bios_0x_and_gb10_workflow() -> None:
    # Step 1: N1X ACPI NVDA0200:* / PCI 10de:2e06, BIOS ^0\. guard, GB10 10de:2e12, GPUReclaim + 8 GiB threshold
    hw_rs = REPO_ROOT / "src" / "hw.rs"
    assert hw_rs.is_file(), "src/hw.rs missing"
    hw_src = hw_rs.read_text(encoding="utf-8")
    for token in ("NVDA0200", "2e06", "2e12", "bios_version", "n1x_legacy_bios", "GPUReclaim", "9_437_184"):
        assert token in hw_src, f"N1X/GB10 contract missing {token!r} in src/hw.rs"
    run_cargo_test_filter("hw::", min_passed=5)

    # Step 2: Safe software / GLES / memfd fallback when BIOS 0.x blacklists nvidia (no hardware Vulkan)
    run_cargo_test_filter("viewport_rhi::", min_passed=1)
    run_cargo_test_filter("preview_shm::", min_passed=1)

    # Step 3: GPU unified memory + 96 MiB cap under low memory + Lavapipe GPU parity
    lvp = detect_lavapipe_icd()
    run_cargo_test_filter(
        "gpu::",
        extra_env={"OMASTUDIO_GPU": "software", "OMASTUDIO_GPU_STAGES": "on", "VK_DRIVER_FILES": str(lvp)},
        min_passed=5,
    )

    # Step 4: ML CUDA/TensorRT ARM64 paths & N1X/GB10 hints
    ml_src = (REPO_ROOT / "src" / "ml.rs").read_text(encoding="utf-8")
    assert "/opt/cuda/lib64" in ml_src, "src/ml.rs missing /opt/cuda/lib64 search path"
    run_cargo_test_filter("ml::", min_passed=4)

    # Step 5: Live OMASTUDIO_GPU=off (simulating BIOS 0.x simpledrm fallback) reports clean status & gpu
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td:
        env = base_isolated_env(Path(td), extra={"OMASTUDIO_GPU": "off"})
        st, _ = run_engine_json(["status"], env=env)
        assert st["success"] is True, f"status failed under OMASTUDIO_GPU=off: {st}"
        assert st["data"]["gpu"]["enabled"] is False, (
            f"Expected gpu.enabled=False under OMASTUDIO_GPU=off: {st['data']['gpu']}"
        )
        assert st["data"]["gpu"]["vram_cap_mib"] in {96, 160}, (
            f"Unexpected gpu.vram_cap_mib: {st['data']['gpu'].get('vram_cap_mib')!r}"
        )
        reclaim = st["data"]["memory"]["gpu_reclaim_mib"]
        assert isinstance(reclaim, int) and not isinstance(reclaim, bool) and reclaim >= 0, (
            f"Invalid memory.gpu_reclaim_mib: {reclaim!r}"
        )

    # Step 6: Packaging & README cover NVIDIA N1/N1X & GB10
    opt_text = "\n".join(extract_pkgbuild_optdepends((REPO_ROOT / "PKGBUILD").read_text(encoding="utf-8")))
    assert "N1X" in opt_text and "GB10" in opt_text and (
        "linux-omarchy-nvidia-open" in opt_text or "nvidia-open" in opt_text
    ), f"PKGBUILD optdepends missing N1X / GB10 / nvidia-open guidance: {opt_text!r}"


@e2e_test(
    tier=4,
    area="Scenario-3",
    features=("F11", "F12", "F13", "F14"),
    desc="Workflow 3: Complete Omarchy 4.6 Local AI editing session via omastudio -> real engine -> status.json + key + HTTP 400 retry + recipe merge",
)
def t4_03_omarchy_local_ai_photo_editing_workflow() -> None:
    secret = "workflow3-local-ai-secret-token-8822"
    # Return HTTP 400 on first request (strict json_schema), then HTTP 200 (json_object retry)
    responses = [
        (400, {"error": {"message": "strict json_schema unsupported"}}),
        (
            200,
            make_openai_chat_response({
                "exposure": 99.0,  # Intentionally out of range to verify assistant::merge() clamps to [-5, 5]!
                "contrast": 14.0,
                "shadows": 25.0,
                "wb_temperature": 6100.0,
                "film_simulation": "fuji_classic_chrome",
                "explanation": "Golden hour warmth applied with lifted shadows.",
            }),
        ),
    ]
    with LauncherSandbox(real_engine=True) as sb, MockOpenAiServer(responses=responses) as srv:
        # Install curl spy in agent-accounts/bin (prepended to PATH by omastudio launcher and preserved by secure_command)
        accounts_bin = sb.home / ".local" / "share" / "omarchy" / "agent-accounts" / "bin"
        curl_log = sb.root / "curl_spy.jsonl"
        install_curl_spy(accounts_bin, curl_log)
        photo = make_synthetic_ppm(sb.root / "sunset.ppm")

        # Mix of running text model, running image model (ignored), and inactive text model (ignored)
        write_status_json(
            sb.xdg_state,
            {
                "qwen3.8-27b-gufo": local_model_entry(
                    "qwen3.8-27b-gufo", srv.v1_url, port=srv.port, kind="text"
                ),
                "flux2-klein-4b": local_model_entry(
                    "flux2-klein-4b", srv.v1_url, port=srv.port, kind="image"
                ),
                "stopped-qwen": local_model_entry(
                    "stopped-qwen", srv.v1_url, port=srv.port, kind="text", unit="inactive", sub_state="dead"
                ),
            },
            last="qwen3.8-27b-gufo",
        )
        write_secret_file(sb.xdg_config / "omarchy" / "defaults" / "agent", "local\n")
        write_secret_file(sb.xdg_config / "omarchy" / "defaults" / "local-model", "qwen3.8-27b-gufo\n")
        write_secret_file(sb.xdg_config / "omarchy" / "agent-local" / "key", f"{secret}\n")

        def _sb_json(args: list[str], *, stdin_text: str | None = None) -> dict:
            proc = sb.run(args, stdin_text=stdin_text)
            assert proc.returncode == 0, (
                f"omastudio {args} exited {proc.returncode}\n"
                f"stdout: {proc.stdout[:500]}\nstderr: {proc.stderr[:500]}"
            )
            lines = [ln for ln in proc.stdout.splitlines() if ln.strip()]
            assert lines, f"omastudio {args} emitted empty stdout (stderr={proc.stderr[:300]!r})"
            try:
                payload = json.loads(lines[-1])
            except json.JSONDecodeError as exc:
                raise AssertionError(
                    f"omastudio {args} emitted invalid JSON: {exc}\nraw={lines[-1][:500]!r}"
                ) from exc
            assert isinstance(payload, dict) and isinstance(payload.get("success"), bool), (
                f"Malformed JSON envelope from omastudio {args}: {payload!r}"
            )
            return payload

        # Step 1: omastudio ai providers sees omarchy-local + omarchy ready, excluding flux2-klein-4b & stopped-qwen
        p1 = _sb_json(["ai", "providers"])
        assert p1["success"] is True, f"omastudio ai providers failed: {p1}"
        by_id = {p["id"]: p for p in p1["data"]["providers"]}
        assert "omarchy-local" in by_id and by_id["omarchy-local"]["ready"] is True, (
            f"omarchy-local missing or not ready through omastudio launcher: {by_id.get('omarchy-local')}"
        )
        assert by_id["omarchy-local"]["models"] == ["qwen3.8-27b-gufo"], (
            f"Image/stopped models leaked into omarchy-local models: {by_id['omarchy-local']['models']}"
        )
        assert "omarchy" in by_id, f"Missing 'omarchy' provider in ai providers output: {sorted(by_id)}"
        assert by_id["omarchy"]["ready"] is True, (
            f"omarchy provider not ready with defaults/agent=local: {by_id['omarchy']}"
        )

        # Step 2: omastudio ai local auto-connects and persists choice
        p2 = _sb_json(["ai", "local"])
        assert p2["success"] is True, f"omastudio ai local failed: {p2}"
        assert p2["data"]["provider"] in {"omarchy", "omarchy-local"}, (
            f"Unexpected ai local provider: {p2['data']}"
        )
        choice_path = sb.xdg_config / "omastudio" / "ai-provider.json"
        assert choice_path.is_file(), f"Persisted ai-provider.json missing at {choice_path}"

        # Step 3: omastudio ai edit sends recipe on stdin, retries 400 -> 200, keeps key in stdin ONLY, clamps exposure
        p3 = _sb_json(
            ["ai", "edit", str(photo), "--prompt", "Warm golden hour", "--recipe", "-"],
            stdin_text='{"exposure": 0.0, "contrast": 0.0}\n',
        )
        assert p3["success"] is True, f"Workflow 3 ai edit failed: {p3}"
        recipe = p3["data"]["recipe"]
        assert recipe["exposure"] <= 5.0, f"Exposure not clamped by assistant::merge: {recipe['exposure']}"
        assert recipe["film_simulation"] == "fuji_classic_chrome", (
            f"Unexpected film_simulation in merged recipe: {recipe.get('film_simulation')!r}"
        )

        assert len(srv.requests) == 2, f"Expected 2 HTTP requests (400 retry -> 200), got {len(srv.requests)}"
        assert srv.requests[0]["path"] == "/v1/chat/completions", (
            f"Unexpected first request path: {srv.requests[0]['path']!r}"
        )
        assert srv.requests[0]["json_body"]["response_format"]["type"] == "json_schema", (
            f"First request expected json_schema: {srv.requests[0]['json_body'].get('response_format')!r}"
        )
        assert srv.requests[1]["json_body"]["response_format"]["type"] == "json_object", (
            f"Retry request expected json_object: {srv.requests[1]['json_body'].get('response_format')!r}"
        )
        assert srv.requests[1]["json_body"]["model"] == "qwen3.8-27b-gufo", (
            f"Unexpected model in OpenAI body: {srv.requests[1]['json_body'].get('model')!r}"
        )
        assert srv.requests[1]["headers"].get("authorization") == f"Bearer {secret}", (
            f"Wrong Authorization header on retry: {srv.requests[1]['headers'].get('authorization')!r}"
        )

        calls = read_jsonl(curl_log)
        assert len(calls) >= 2, f"Expected >= 2 curl spy calls through launcher PATH, got {len(calls)}"
        for c in calls:
            assert secret not in " ".join(c["argv"]), "SECRET LEAKED IN CURL ARGV!"
        assert any(secret in c["stdin"] for c in calls), "Bearer secret missing from curl -K - stdin!"

    # Step 4 (F13): QML live watching & Omarchy Local labeling across AiAssistPanel & TopBar
    ai_qml = strip_qml_comments((REPO_ROOT / "app" / "qml" / "AiAssistPanel.qml").read_text(encoding="utf-8"))
    top_qml = strip_qml_comments((REPO_ROOT / "app" / "qml" / "TopBar.qml").read_text(encoding="utf-8"))
    for needle in (
        "Host.xdgConfigDir",
        "Host.xdgStateDir",
        "/omarchy/defaults/agent",
        "/omarchy/defaults/local-model",
        "/omarchy/agent-local/status.json",
        "Omarchy Local",
    ):
        assert needle in ai_qml, f"AiAssistPanel.qml missing {needle!r}"
    assert "Omarchy Local" in top_qml, "TopBar.qml missing 'Omarchy Local' label"


@e2e_test(
    tier=4,
    area="Scenario-4",
    features=("F11", "F12", "F14"),
    desc="Workflow 4: Tailscale shared local model via network.json — filters offline peers, uses per-host remotes/<host>.key, sends recipe ID",
)
def t4_04_tailscale_shared_local_model_workflow() -> None:
    local_key = "local-unused-secret-0000"
    spark_key = "tailscale-spark-real-secret-5599"
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td, MockOpenAiServer() as srv:
        root = Path(td)
        home = root / "home"
        xdg_state = root / "xdg_state"
        xdg_config = root / "xdg_config"
        spy_bin = root / "spy_bin"
        curl_log = root / "curl_ts.jsonl"
        install_curl_spy(
            spy_bin,
            curl_log,
            url_rewrites={"https://spark.tail12345.ts.net": srv.base_url},
        )
        photo = make_synthetic_ppm(root / "portrait.ppm")

        # Local status.json has ONLY an inactive model & a music model -> no ready local text models
        write_status_json(
            xdg_state,
            {
                "inactive-local": local_model_entry(
                    "inactive-local", "http://127.0.0.1:11435/v1", unit="inactive", sub_state="dead"
                ),
                "ace-step": local_model_entry(
                    "ace-step", "http://127.0.0.1:11436/v1", kind="music"
                ),
            },
            last=None,
        )
        # Tailscale network.json has offline peer + active paired peer (NO sub_state field)
        write_network_json(
            xdg_state,
            {
                "nas/llama3": remote_model_entry(
                    "nas", "llama3", "https://nas.tail12345.ts.net/local-ai/llama3/v1", offline="offline"
                ),
                "spark/qwen3.8-27b-tensorfold": remote_model_entry(
                    "spark",
                    "qwen3.8-27b-tensorfold",
                    "https://spark.tail12345.ts.net/local-ai/qwen3.8-27b-tensorfold/v1",
                ),
            },
        )
        write_secret_file(xdg_config / "omarchy" / "agent-local" / "key", local_key)
        write_secret_file(
            xdg_config / "omarchy" / "agent-local" / "remotes" / "spark.key", spark_key
        )

        env = base_isolated_env(
            home,
            xdg_config=xdg_config,
            xdg_state=xdg_state,
            extra={"PATH": f"{spy_bin}:/usr/bin:/bin"},
        )

        # Step 1: ai providers discovers ONLY spark/qwen3.8-27b-tensorfold (not offline nas/llama3)
        p1, _ = run_engine_json(["ai", "providers"], env=env)
        by_id = {p["id"]: p for p in p1["data"]["providers"]}
        assert "omarchy-local" in by_id and by_id["omarchy-local"]["ready"] is True, (
            f"omarchy-local missing or not ready for Tailscale peer: {by_id.get('omarchy-local')}"
        )
        models = by_id["omarchy-local"]["models"]
        assert "spark/qwen3.8-27b-tensorfold" in models, f"Tailscale model missing: {models}"
        assert "nas/llama3" not in models, f"Offline Tailscale model leaked: {models}"

        # Step 2: Select remote model explicitly via ai use
        p2, _ = run_engine_json(
            ["ai", "use", "omarchy-local", "spark/qwen3.8-27b-tensorfold"], env=env
        )
        assert p2["success"] is True, f"ai use omarchy-local spark/qwen3.8-27b-tensorfold failed: {p2}"

        # Step 3: Run ai edit -> verify exact HTTPS URL, per-host key in stdin, bare recipe in JSON body
        p3, _ = run_engine_json(
            ["ai", "edit", str(photo), "--prompt", "Soft studio portrait"], env=env
        )
        assert p3["success"] is True, f"Tailscale edit failed: {p3}"

        calls = read_jsonl(curl_log)
        assert calls, "Tailscale curl spy recorded no calls"
        assert (
            "https://spark.tail12345.ts.net/local-ai/qwen3.8-27b-tensorfold/v1/chat/completions"
            in calls[-1]["argv"]
        ), f"Unexpected Tailscale URL in curl argv: {calls[-1]['argv']!r}"
        for call in calls:
            joined_argv = " ".join(call["argv"])
            assert spark_key not in joined_argv, (
                f"spark_key leaked in curl argv: {call['argv']!r}"
            )
            assert local_key not in joined_argv, (
                f"local_key leaked in curl argv: {call['argv']!r}"
            )
            assert local_key not in call["stdin"], (
                "local_key must NOT be sent in Tailscale curl stdin"
            )
        assert any(spark_key in c["stdin"] for c in calls), (
            "Tailscale curl stdin must contain spark_key"
        )
        assert srv.requests[-1]["json_body"]["model"] == "qwen3.8-27b-tensorfold", (
            f"Expected bare recipe ID in Tailscale JSON body, got {srv.requests[-1]['json_body'].get('model')!r}"
        )
        assert srv.requests[-1]["headers"].get("authorization") == f"Bearer {spark_key}", (
            f"Unexpected Tailscale Authorization header: {srv.requests[-1]['headers'].get('authorization')!r}"
        )


@e2e_test(
    tier=4,
    area="Scenario-5",
    features=("F12", "F14", "F18"),
    desc="Workflow 5: Multi-account Claude/Codex/Grok workspace + skills onboarding (user-wins protection, empty-string pin, real engine edit)",
)
def t4_05_multi_account_agent_and_skills_onboarding_workflow() -> None:
    with LauncherSandbox(real_engine=True) as sb:
        # Prepare user-owned Claude skill, foreign Codex symlink, and 4 clean harness dirs
        claude_user_skill = sb.home / ".claude" / "skills" / "omastudio" / "SKILL.md"
        claude_user_skill.parent.mkdir(parents=True)
        claude_user_skill.write_text("USER_CUSTOM_CLAUDE_SKILL\n", encoding="utf-8")

        foreign = sb.root / "foreign_codex_skill"
        foreign.mkdir()
        (sb.home / ".codex" / "skills").mkdir(parents=True)
        (sb.home / ".codex" / "skills" / "omastudio").symlink_to(foreign)

        managed_harnesses = [
            sb.home / ".pi" / "agent" / "skills",
            sb.home / ".gemini" / "config" / "skills",
            sb.home / ".hermes" / "skills",
            sb.home / ".hermes" / "profiles" / "clientA" / "skills",
        ]
        for hd in managed_harnesses:
            hd.mkdir(parents=True)

        # Step 1: Run omastudio skill
        p_skill = sb.run(["skill"])
        assert p_skill.returncode == 0, f"omastudio skill failed: {p_skill.stderr}"
        canonical = sb.home / ".agents" / "skills" / "omastudio" / "SKILL.md"
        assert canonical.is_file(), f"Canonical ~/.agents/skills/omastudio/SKILL.md missing: {canonical}"
        assert claude_user_skill.read_text(encoding="utf-8") == "USER_CUSTOM_CLAUDE_SKILL\n", (
            "User-owned ~/.claude/skills/omastudio/SKILL.md was overwritten!"
        )
        assert (sb.home / ".codex" / "skills" / "omastudio").resolve() == foreign.resolve(), (
            "Foreign ~/.codex/skills/omastudio symlink was overwritten!"
        )
        for hd in managed_harnesses:
            assert (hd / "omastudio").is_symlink(), f"Expected symlink in managed harness dir: {hd / 'omastudio'}"
            assert (hd / "omastudio").resolve() == canonical.parent.resolve(), (
                f"Harness symlink {hd / 'omastudio'} points to wrong target"
            )

        # Step 2: Install agent-accounts/bin/claude spy + decoy claude + defaults/agent=claude
        accounts_bin = sb.home / ".local" / "share" / "omarchy" / "agent-accounts" / "bin"
        decoy_bin = sb.root / "decoy_bin"
        acct_log = sb.root / "acct_claude.jsonl"
        decoy_log = sb.root / "decoy_claude.jsonl"
        install_agent_spy(accounts_bin, "claude", acct_log, mode="claude")
        install_agent_spy(decoy_bin, "claude", decoy_log, mode="claude")
        write_secret_file(sb.xdg_config / "omarchy" / "defaults" / "agent", "claude\n")
        photo = make_synthetic_png(sb.root / "studio.png")

        # Step 3: Run real engine through omastudio launcher with Main-account empty-string pin & cross-agent vars
        p_edit = sb.run(
            ["ai", "edit", str(photo), "--provider", "omarchy", "--prompt", "Editorial B&W"],
            env_overrides={
                "CLAUDE_CONFIG_DIR": "/tmp/claude-studio",
                "OMARCHY_AGENT_CLAUDE_HOME": "",
                "CODEX_HOME": "/tmp/codex-studio",
                "GROK_HOME": "/tmp/grok-studio",
                "UNTRUSTED_TOKEN": "must_be_stripped",
            },
        )
        assert p_edit.returncode == 0, f"omastudio ai edit failed: {p_edit.stderr}"
        resp = json.loads([ln for ln in p_edit.stdout.splitlines() if ln.strip()][-1])
        assert resp["success"] is True, f"ai edit error: {resp}"
        assert not decoy_log.exists(), "Decoy claude binary was invoked instead of agent-accounts/bin/claude!"

        calls = read_jsonl(acct_log)
        assert len(calls) == 1 and calls[0]["has_photo"] is True, (
            f"Expected 1 claude spy call with photo.jpg present, got {calls}"
        )
        cenv = calls[0]["env"]
        assert "OMARCHY_AGENT_CLAUDE_HOME" in cenv and cenv["OMARCHY_AGENT_CLAUDE_HOME"] == "", (
            f"Empty-string OMARCHY_AGENT_CLAUDE_HOME='' pin lost: {cenv.get('OMARCHY_AGENT_CLAUDE_HOME')!r}"
        )
        assert cenv.get("CLAUDE_CONFIG_DIR") == "/tmp/claude-studio", (
            f"CLAUDE_CONFIG_DIR mismatch in agent child env: {cenv.get('CLAUDE_CONFIG_DIR')!r}"
        )
        assert cenv.get("XDG_STATE_HOME") == str(sb.xdg_state), (
            f"XDG_STATE_HOME mismatch in agent child env: {cenv.get('XDG_STATE_HOME')!r}"
        )
        for forbidden in ("CODEX_HOME", "GROK_HOME", "UNTRUSTED_TOKEN"):
            assert forbidden not in cenv, f"{forbidden} leaked into claude child env!"


@e2e_test(
    tier=4,
    area="Scenario-6",
    features=("F7", "F8", "F9", "F10", "F14"),
    desc="Workflow 6: Omarchy 4.6 desktop integration — legacy symlink plugin upgrade -> 50-locale copy, Papercraft dark/light theme switch, Folio/Omaview toast, dashboard IPC & uninstall",
)
def t4_06_bar_plugin_upgrade_papercraft_and_folio_omaview_workflow() -> None:
    with LauncherSandbox(packaged=True) as sb:
        # Step 1: Start from v3.3.0 legacy symlink install
        plugins_dir = sb.xdg_config / "omarchy" / "plugins"
        plugins_dir.mkdir(parents=True)
        target = plugins_dir / "ozdil.omastudio"
        legacy_src = sb.root / "legacy_v330"
        legacy_src.mkdir()
        target.symlink_to(legacy_src)

        # Upgrade via omastudio omarchy-plugin install
        p_up = sb.run(["omarchy-plugin", "install"])
        assert p_up.returncode == 0, f"Plugin upgrade failed: {p_up.stdout} {p_up.stderr}"
        assert target.is_dir() and not target.is_symlink(), (
            f"Upgraded plugin target must be a real directory, not symlink: {target}"
        )
        assert (target / ".omastudio-managed").is_file(), "Upgraded plugin missing .omastudio-managed marker"
        ok, errs = validate_plugin_dir(target, allow_root_symlink=False)
        assert ok, f"Upgraded plugin invalid: {errs}"
        assert (target / "i18n").is_dir() and {
            p.stem for p in (target / "i18n").glob("*.json")
        } == OMARCHY_50_LOCALES, "Upgraded plugin missing complete 50-locale i18n/*.json catalog"

        # Step 2: Check status
        p_st = sb.run(["omarchy-plugin", "status"])
        assert (
            p_st.returncode == 0
            and "installed" in p_st.stdout.lower()
            and "not installed" not in p_st.stdout.lower()
        ), f"Unexpected plugin status output: rc={p_st.returncode}, stdout={p_st.stdout!r}, stderr={p_st.stderr!r}"

        # Step 3: Render Papercraft SVG template across dark -> light theme switch & verify .desktop icon match
        tpl = REPO_ROOT / "assets" / "icons" / "papercraft" / "omastudio.svg.tpl"
        icons_out = sb.xdg_state / "omarchy" / "current" / "icons"
        icons_out.mkdir(parents=True)
        dark_svg = render_papercraft_svg(tpl, PAPERCRAFT_PALETTES["tokyo_night_dark"])
        (icons_out / "omastudio.svg").write_text(dark_svg, encoding="utf-8")
        light_svg = render_papercraft_svg(tpl, PAPERCRAFT_PALETTES["catppuccin_latte_light"])
        (icons_out / "omastudio.svg").write_text(light_svg, encoding="utf-8")
        assert canonical_svg_xml(dark_svg) != canonical_svg_xml(light_svg), (
            "Papercraft SVG canonical XML did not vary between dark and light palettes"
        )
        desktop = (REPO_ROOT / "omastudio.desktop").read_text(encoding="utf-8")
        assert re.search(r"^Icon=omastudio\s*$", desktop, re.MULTILINE), (
            "omastudio.desktop missing Icon=omastudio"
        )

        # Step 4: Verify MainWindow.qml Folio + Omaview dual notification via sandbox shim
        mw_raw = (REPO_ROOT / "app" / "qml" / "MainWindow.qml").read_text(encoding="utf-8")
        assert_notify_desktop_contract(mw_raw)
        toast_argv = [
            "--app-name", "OmaStudio", "-g", "\U000f0104",
            "Export finished", "IMG_0042.jpg",
            "--action", "Open photo", "xdg-open", "/home/user/Exports/IMG_0042.jpg",
            "--action", "Open folder", "xdg-open", "/home/user/Exports",
        ]
        ok_n, reason_n = validate_notification_argv(toast_argv)
        assert ok_n, f"Export toast invalid: {reason_n}"
        p_toast = subprocess.run(
            [str(sb.omarchy_bin / "omarchy-notification-send"), *toast_argv],
            text=True,
            capture_output=True,
            check=False,
        )
        assert p_toast.returncode == 0, f"Notification shim rejected export toast: {p_toast.stderr}"

        # Step 5: omastudio-dashboard toggles window via `omastudio ipc toggle` (stdout/stderr -> /dev/null)
        # Also verify F7 qtengine preservation + Fusion style stripping + XDG_STATE_HOME forwarding end-to-end
        before_calls = len(sb.app_calls())
        p_dash = sb.run(
            [],
            script="omastudio-dashboard",
            env_overrides={
                "QT_QPA_PLATFORMTHEME": "qtengine",
                "QT_QUICK_CONTROLS_STYLE": "Fusion",
            },
        )
        assert p_dash.returncode == 0, f"omastudio-dashboard failed: {p_dash.stderr}"
        after_calls = sb.app_calls()
        assert len(after_calls) == before_calls + 1, (
            f"Expected 1 omastudio-app invocation from omastudio-dashboard, got {after_calls[before_calls:]}"
        )
        dash_call = after_calls[-1]
        assert dash_call["stub"] == "app" and dash_call["argv"][1:] == ["ipc", "toggle"], (
            f"Unexpected omastudio-dashboard IPC call: {dash_call}"
        )
        dash_env = dash_call["env"]
        assert dash_env.get("QT_QPA_PLATFORMTHEME") == "qtengine", (
            f"omastudio-dashboard -> omastudio dropped QT_QPA_PLATFORMTHEME=qtengine: {dash_env.get('QT_QPA_PLATFORMTHEME')!r}"
        )
        assert "QT_QUICK_CONTROLS_STYLE" not in dash_env, (
            f"omastudio-dashboard -> omastudio leaked QT_QUICK_CONTROLS_STYLE={dash_env.get('QT_QUICK_CONTROLS_STYLE')!r}"
        )
        assert dash_env.get("XDG_STATE_HOME") == str(sb.xdg_state), (
            f"omastudio-dashboard -> omastudio failed to forward XDG_STATE_HOME: {dash_env.get('XDG_STATE_HOME')!r}"
        )

        # Step 6: Clean uninstall
        p_rm = sb.run(["omarchy-plugin", "remove"])
        assert p_rm.returncode == 0, f"omarchy-plugin remove failed: {p_rm.stderr}"
        assert not target.exists() and not target.is_symlink(), (
            f"Plugin directory was not removed cleanly: {target}"
        )


@e2e_test(
    tier=4,
    area="Scenario-7",
    features=("F14", "F15", "F16"),
    desc="Workflow 7: 50-language parity, Urdu RTL, Serbian Cyrillic, Region Formats split & lrelease/check.py release-readiness workflow",
)
def t4_07_50_language_urdu_rtl_serbian_cyrillic_and_region_formats_workflow() -> None:
    # Step 1: Full 50-locale bijection across app/i18n/qml_<qt>.ts, I18n.qml, and omarchy-plugin/i18n/<omarchy>.json
    ts_codes = {p.stem.removeprefix("qml_") for p in (REPO_ROOT / "app" / "i18n").glob("qml_*.ts")}
    assert ts_codes == QT_50_LOCALES, f"Expected 50 Qt .ts codes, got {len(ts_codes)}"

    i18n_raw = (REPO_ROOT / "app" / "qml" / "I18n.qml").read_text(encoding="utf-8")
    native_names = parse_i18n_native_names(i18n_raw)
    assert set(native_names.keys()) == QT_50_LOCALES, (
        f"I18n.qml nativeNames mismatch: missing={sorted(QT_50_LOCALES - set(native_names))}, "
        f"extra={sorted(set(native_names) - QT_50_LOCALES)}"
    )

    plugin_i18n = REPO_ROOT / "omarchy-plugin" / "i18n"
    assert plugin_i18n.is_dir(), f"omarchy-plugin/i18n/ directory missing: {plugin_i18n}"
    plugin_codes = {p.stem for p in plugin_i18n.glob("*.json")}
    assert plugin_codes == OMARCHY_50_LOCALES, (
        f"omarchy-plugin/i18n/ locale mismatch: found {len(plugin_codes)} / 50 locales"
    )
    for om_code, qt_code in OMARCHY_TO_QT_MAP.items():
        assert om_code in plugin_codes and qt_code in ts_codes, (
            f"Locale bijection broken for Omarchy {om_code!r} <-> Qt {qt_code!r}"
        )

    # Step 2: Run tools/i18n/check.py & compile all 50 .ts files via lrelease + validate exact Qt6 plurals
    p_chk = subprocess.run(
        ["python3", str(REPO_ROOT / "tools" / "i18n" / "check.py")],
        cwd=str(REPO_ROOT),
        text=True,
        capture_output=True,
        check=False,
    )
    assert p_chk.returncode == 0 and "50 languages" in p_chk.stdout, (
        f"check.py failed:\n{p_chk.stdout[-800:]}"
    )

    lr = find_lrelease()
    with tempfile.TemporaryDirectory(prefix="omastudio_qm_") as td:
        out = Path(td)
        for qt_code in sorted(QT_50_LOCALES):
            ts_path = REPO_ROOT / "app" / "i18n" / f"qml_{qt_code}.ts"
            verify_ts_plural_counts(ts_path, qt_code)
            compile_and_verify_qm(ts_path, out, lrelease=lr)

    # Step 3: Verify Urdu RTL + Serbian Cyrillic + all 18 check.py scripts
    assert native_names.get("ur") == "اردو", (
        f"Expected nativeNames['ur'] == 'اردو', got {native_names.get('ur')!r}"
    )
    assert native_names.get("sr") == "Српски", (
        f"Expected nativeNames['sr'] == 'Српски', got {native_names.get('sr')!r}"
    )
    scripts = parse_python_dict_literal(REPO_ROOT / "tools" / "i18n" / "check.py", "SCRIPT")
    missing_scripts = sorted(set(EXPECTED_CHECK_PY_SCRIPTS.keys()) - set(scripts.keys()))
    assert not missing_scripts, f"tools/i18n/check.py SCRIPT missing codes: {missing_scripts}"
    assert re.search(scripts["sr"], "Српски") and not re.search(scripts["sr"], "Srpski"), (
        f"SCRIPT['sr'] ({scripts['sr']!r}) must match Serbian Cyrillic 'Српски' and reject Latin 'Srpski'"
    )
    assert re.search(scripts["ur"], "اردو") and not re.search(scripts["ur"], "Urdu"), (
        f"SCRIPT['ur'] ({scripts['ur']!r}) must match Urdu 'اردو' and reject Latin 'Urdu'"
    )

    # Step 4: Simulate Urdu UI + en-GB Region Formats session through real omastudio launcher + language:: tests
    with LauncherSandbox() as sb:
        write_secret_file(sb.xdg_config / "omarchy" / "language", "ur\n")
        write_secret_file(
            sb.xdg_config / "uwsm" / "env.d" / "51-omarchy-region",
            "export LC_TIME=en_GB.UTF-8\nexport LC_NUMERIC=en_GB.UTF-8\n",
        )
        res = sb.run_stub_json(
            [],
            env_overrides={"LANG": "ur_PK.UTF-8", "LC_TIME": "en_GB.UTF-8", "LC_ALL": None},
        )
        assert res["env"].get("OMASTUDIO_FORMAT_LOCALE") == "en_GB.UTF-8", (
            f"OMASTUDIO_FORMAT_LOCALE mismatch: {res['env'].get('OMASTUDIO_FORMAT_LOCALE')!r}"
        )
        assert res["env"].get("OMASTUDIO_SYSTEM_LANG") == "ur_PK.UTF-8", (
            f"OMASTUDIO_SYSTEM_LANG mismatch: {res['env'].get('OMASTUDIO_SYSTEM_LANG')!r}"
        )
        assert res["env"].get("LC_ALL") == "C.UTF-8", (
            f"Expected LC_ALL=C.UTF-8, got {res['env'].get('LC_ALL')!r}"
        )

    run_cargo_test_filter("language::", min_passed=5)


@e2e_test(
    tier=4,
    area="Scenario-8",
    features=("F17", "F18"),
    desc="Workflow 8: Arch x86_64 + aarch64 release engineering — check-version, PKGBUILD & release.yml staging simulation, portable aarch64 CI, Glassy docs & links",
)
def t4_08_arch_arm64_packaging_ci_version_and_glassy_release_workflow() -> None:
    # Step 1: Version lockstep checks (positive + negative)
    ver = tomllib.loads((REPO_ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    for args, expect_ok in (([], True), ([f"v{ver}"], True), ([f"refs/tags/v{ver}"], True), (["v9.9.9"], False)):
        proc = subprocess.run(
            ["python3", str(REPO_ROOT / "tools" / "release" / "check-version.py"), *args],
            cwd=str(REPO_ROOT),
            text=True,
            capture_output=True,
            check=False,
        )
        if expect_ok:
            assert proc.returncode == 0, f"check-version.py {args} failed: {proc.stdout} {proc.stderr}"
        else:
            assert proc.returncode != 0, f"check-version.py {args} should have failed"

    # Step 2: PKGBUILD syntax + optdepends + simulated asset staging in isolated temp pkgdir
    pkgbuild = (REPO_ROOT / "PKGBUILD").read_text(encoding="utf-8")
    p_bash = subprocess.run(
        ["bash", "-n", str(REPO_ROOT / "PKGBUILD")],
        text=True,
        capture_output=True,
        check=False,
    )
    assert p_bash.returncode == 0, f"bash -n PKGBUILD failed: {p_bash.stderr}"
    opt_text = "\n".join(extract_pkgbuild_optdepends(pkgbuild))
    for tok in ("N1X", "GB10", "qcom-firmware-extract", "omarchy-local-ai"):
        assert tok in opt_text, f"PKGBUILD optdepends missing {tok!r}"
    assert "linux-omarchy-nvidia-open" in opt_text or "nvidia-open" in opt_text, (
        "PKGBUILD optdepends missing linux-omarchy-nvidia-open / nvidia-open"
    )

    pkg_fn = extract_pkgbuild_function(pkgbuild, "package")
    rel_yml = (REPO_ROOT / ".github" / "workflows" / "release.yml").read_text(encoding="utf-8")
    for label, text in (("PKGBUILD", pkg_fn), ("release.yml", rel_yml)):
        assert "omarchy-plugin/i18n" in text, f"{label} missing omarchy-plugin/i18n"
        assert "assets/icons/papercraft/omastudio.svg.tpl" in text, f"{label} missing Papercraft SVG"

    with tempfile.TemporaryDirectory(prefix="omastudio_stage_") as td:
        stage = Path(td)
        staged_plugin = stage / "share" / "omastudio" / "omarchy-plugin"
        shutil.copytree(REPO_ROOT / "omarchy-plugin", staged_plugin, symlinks=False)
        ok, errs = validate_plugin_dir(staged_plugin, allow_root_symlink=False)
        assert ok, f"Staged plugin invalid: {errs}"
        assert {p.stem for p in (staged_plugin / "i18n").glob("*.json")} == OMARCHY_50_LOCALES, (
            "Staged omarchy-plugin/i18n/ missing exact 50 Omarchy locales"
        )

        staged_tpl = stage / "share" / "omastudio" / "icons" / "papercraft" / "omastudio.svg.tpl"
        staged_tpl.parent.mkdir(parents=True)
        shutil.copy2(REPO_ROOT / "assets" / "icons" / "papercraft" / "omastudio.svg.tpl", staged_tpl)
        dark_svg = render_papercraft_svg(staged_tpl, PAPERCRAFT_PALETTES["tokyo_night_dark"])
        light_svg = render_papercraft_svg(staged_tpl, PAPERCRAFT_PALETTES["catppuccin_latte_light"])
        assert canonical_svg_xml(dark_svg) != canonical_svg_xml(light_svg), (
            "Staged Papercraft SVG produced identical canonical dark and light XML output"
        )

        for req_file in (
            "omastudio",
            "omastudio-dashboard",
            "omastudio-status",
            "omastudio.desktop",
            "assets/icon.svg",
            "assets/icon-mono.svg",
            "skill/omastudio/SKILL.md",
            "packaging/udev/70-omastudio-cameras.rules",
            "LICENSE",
            "README.md",
            "README.tr.md",
            "CHANGELOG.md",
        ):
            assert (REPO_ROOT / req_file).is_file(), f"Missing release asset: {req_file}"
        assert glob.glob(str(REPO_ROOT / "assets" / "icc" / "*.icc")), (
            "Missing ICC profiles in assets/icc/*.icc"
        )

    # Step 3: Portable aarch64 baseline + ci.yml build-aarch64 gates + supply-chain SHA pinning
    ci_yml = (REPO_ROOT / ".github" / "workflows" / "ci.yml").read_text(encoding="utf-8")
    arm_job = parse_workflow_jobs(ci_yml)["build-aarch64"]
    assert has_strict_cargo_clippy(arm_job), (
        "ci.yml build-aarch64 missing strict cargo clippy (--locked --workspace --all-targets -- -D warnings)"
    )
    assert job_invokes_engine_subcommand(arm_job, "status"), (
        "ci.yml build-aarch64 missing omastudio-engine status check"
    )
    assert job_invokes_engine_subcommand(arm_job, "npu"), (
        "ci.yml build-aarch64 missing omastudio-engine npu check"
    )
    pacman_yml = (REPO_ROOT / ".github" / "workflows" / "pacman-repo.yml").read_text(encoding="utf-8")
    for wf in (ci_yml, rel_yml, pacman_yml):
        for ref in extract_workflow_uses(wf):
            if ref.startswith("./.github/workflows/"):
                assert (REPO_ROOT / ref.removeprefix("./")).is_file(), f"Missing local workflow: {ref}"
            else:
                assert re.match(r"^[^@\s]+@[0-9a-f]{40}$", ref), f"Unpinned action: {ref}"

    # Step 4: Glassy override, ARM64 hardware tables, Local AI, ~/.agents/skills, and Unreleased changelog
    for doc_name in ("README.md", "README.tr.md"):
        doc = (REPO_ROOT / doc_name).read_text(encoding="utf-8")
        assert_valid_glassy_rule(doc, doc_name)
        assert 'require("default.hypr.toggles")' in doc and "hyprland.lua" in doc, (
            f'{doc_name} must document placing Glassy rule after require("default.hypr.toggles") in hyprland.lua'
        )
        assert "N1X" in doc and "GB10" in doc and "qcom-firmware-extract" in doc, (
            f"{doc_name} missing N1X / GB10 / qcom-firmware-extract hardware documentation"
        )
        assert "~/.agents/skills" in doc, f"{doc_name} missing ~/.agents/skills documentation"

    changelog = (REPO_ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
    m_unrel = re.search(r"^## \[Unreleased\]\s*\n(.*?)(?=^## \[|\Z)", changelog, re.MULTILINE | re.DOTALL)
    assert m_unrel, "CHANGELOG.md missing ## [Unreleased] section"
    m_340 = re.search(r"^## \[3\.4\.0\][^\n]*\n(.*?)(?=^## \[|\Z)", changelog, re.MULTILINE | re.DOTALL)
    section_text = m_unrel.group(1) + ("\n" + m_340.group(1) if m_340 else "")
    assert "N1X" in section_text and "omarchy-local" in section_text, (
        "CHANGELOG.md ## [Unreleased]/[3.4.0] missing N1X and omarchy-local entries"
    )
