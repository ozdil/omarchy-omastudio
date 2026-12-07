"""Tier 1: Isolated happy-path feature coverage across Areas A–E (F2–F18)."""

from __future__ import annotations

import json
import re
import subprocess
import tempfile
import tomllib
import xml.etree.ElementTree as ET
from pathlib import Path

from helpers import (
    ENGINE_PLATFORMS,
    EXPECTED_CHECK_PY_SCRIPTS,
    LauncherSandbox,
    MockOpenAiServer,
    OMARCHY_50_LOCALES,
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
    extract_js_function,
    extract_pkgbuild_function,
    extract_pkgbuild_optdepends,
    extract_python_class_qt_members,
    extract_qml_property_expr,
    find_lrelease,
    has_strict_cargo_clippy,
    install_agent_spy,
    install_curl_spy,
    job_invokes_engine_subcommand,
    local_model_entry,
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
    strip_hash_comments,
    strip_qml_comments,
    strip_rust_comments,
    validate_notification_argv,
    validate_plugin_dir,
    verify_ts_plural_counts,
    write_network_json,
    write_secret_file,
    write_status_json,
)

# ===========================================================================
# AREA A — Hardware Platform, Memory, Vulkan/DMA-BUF, GPU & ML/NPU (F2–F6)
# ===========================================================================


@e2e_test(
    tier=1,
    area="A",
    features=("F2", "F6"),
    desc="status JSON exposes platform, omarchy_platform, arch, memory, and backwards-compatible fields",
)
def t1_a01_status_platform_arch_memory_schema() -> None:
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td:
        env = base_isolated_env(Path(td), extra={"OMASTUDIO_GPU": "off"})
        payload, _ = run_engine_json(["status"], env=env)
        assert payload["success"] is True, f"status failed: {payload}"
        data = payload["data"]
        assert isinstance(data, dict), f"status.data must be a JSON object: {data!r}"

        # Backwards-compatible baseline fields
        assert data.get("app") == "OmaStudio", f"Expected status.data.app=='OmaStudio', got {data.get('app')!r}"
        assert isinstance(data.get("version"), str) and data["version"], (
            f"status.data.version must be a non-empty string: {data.get('version')!r}"
        )
        assert isinstance(data.get("gpu"), dict), f"status.data.gpu must be an object: {data.get('gpu')!r}"
        assert isinstance(data.get("features"), list) and len(data["features"]) > 0, (
            f"status.data.features must be a non-empty list: {data.get('features')!r}"
        )

        # F6 additive hardware fields
        assert data.get("platform") in ENGINE_PLATFORMS, (
            f"status.data.platform missing or invalid: {data.get('platform')!r}"
        )
        assert data.get("omarchy_platform") in UPSTREAM_OMARCHY_PLATFORMS, (
            f"status.data.omarchy_platform missing or not in exact 6 upstream IDs: "
            f"{data.get('omarchy_platform')!r}"
        )
        assert data.get("arch") in {"x86_64", "aarch64"}, f"Unexpected arch: {data.get('arch')!r}"

        mem = data.get("memory")
        assert isinstance(mem, dict), f"status.data.memory missing or not object: {mem!r}"
        for key in ("total_mib", "available_mib", "gpu_reclaim_mib"):
            assert isinstance(mem.get(key), int) and not isinstance(mem.get(key), bool), (
                f"memory.{key} must be integer MiB, got {mem.get(key)!r}"
            )
        assert mem["total_mib"] > 0, f"memory.total_mib must be > 0, got {mem['total_mib']}"
        assert isinstance(mem.get("low_memory"), bool), f"memory.low_memory must be bool: {mem!r}"
        assert isinstance(mem.get("unified_memory"), bool), (
            f"memory.unified_memory must be bool: {mem!r}"
        )


@e2e_test(
    tier=1,
    area="A",
    features=("F4",),
    desc="gpu under OMASTUDIO_GPU=off reports disabled status with platform, unified_memory, and vram_cap_mib",
)
def t1_a02_gpu_off_and_additive_fields() -> None:
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td:
        env = base_isolated_env(Path(td), extra={"OMASTUDIO_GPU": "off"})
        payload, _ = run_engine_json(["gpu"], env=env)
        assert payload["success"] is True, f"gpu failed: {payload}"
        data = payload["data"]
        assert data.get("enabled") is False, f"Expected enabled=False with OMASTUDIO_GPU=off: {data}"
        assert isinstance(data.get("reason"), str) and data["reason"], (
            f"gpu.data.reason must be a non-empty string when disabled: {data!r}"
        )
        assert data.get("platform") in ENGINE_PLATFORMS, f"gpu.data.platform missing: {data}"
        assert isinstance(data.get("unified_memory"), bool), (
            f"gpu.data.unified_memory missing/non-bool: {data}"
        )
        assert data.get("vram_cap_mib") in {96, 160}, (
            f"gpu.data.vram_cap_mib expected 96 or 160, got {data.get('vram_cap_mib')!r}"
        )


@e2e_test(
    tier=1,
    area="A",
    features=("F4",),
    desc="gpu under Mesa Lavapipe Vulkan enables Vulkan Cpu backend and honors OMASTUDIO_GPU_STAGES=on",
)
def t1_a03_gpu_lavapipe_vulkan_and_stages() -> None:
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
        payload, _ = run_engine_json(["gpu"], env=env)
        assert payload["success"] is True, f"gpu lavapipe failed: {payload}"
        data = payload["data"]
        assert data.get("enabled") is True, f"Lavapipe GPU should be enabled: {data}"
        assert data.get("backend") == "Vulkan", f"Expected Vulkan backend with {lvp}: {data}"
        assert data.get("device_type") == "Cpu", f"Expected Cpu device_type: {data}"
        assert data.get("stages_enabled") is True, f"Expected stages_enabled=True: {data}"
        assert data.get("platform") in ENGINE_PLATFORMS, f"Missing platform in gpu output: {data}"
        assert isinstance(data.get("unified_memory"), bool), (
            f"gpu.data.unified_memory must be bool under Lavapipe: {data!r}"
        )
        assert data.get("vram_cap_mib") in {96, 160}, (
            f"gpu.data.vram_cap_mib expected 96 or 160 under Lavapipe, got {data.get('vram_cap_mib')!r}"
        )


@e2e_test(
    tier=1,
    area="A",
    features=("F5",),
    desc="npu reports platform, hints, XDG_DATA_HOME models discovery, and honors OMASTUDIO_NPU=off",
)
def t1_a04_npu_schema_platform_hints_and_models_dir() -> None:
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td:
        root = Path(td)
        xdg_data = root / "xdg_data"
        models_dir = xdg_data / "omastudio" / "models"
        models_dir.mkdir(parents=True)
        (models_dir / "sample_subject.onnx").write_bytes(b"ONNX_DUMMY")

        env = base_isolated_env(root / "home", xdg_data=xdg_data)
        payload, _ = run_engine_json(["npu"], env=env)
        assert payload["success"] is True, f"npu failed: {payload}"
        data = payload["data"]
        assert data.get("platform") in ENGINE_PLATFORMS, f"npu.data.platform missing: {data}"
        assert isinstance(data.get("hints"), list) and all(
            isinstance(h, str) for h in data["hints"]
        ), f"npu.data.hints must be list[str]: {data}"
        assert data.get("models_dir") == str(models_dir), (
            f"Unexpected models_dir: {data.get('models_dir')!r} != {str(models_dir)!r}"
        )
        assert "sample_subject.onnx" in (data.get("models") or []), (
            f"Expected sample_subject.onnx in models list: {data.get('models')!r}"
        )

        # OMASTUDIO_NPU=off cleanly disables local models
        env_off = base_isolated_env(root / "home", xdg_data=xdg_data, extra={"OMASTUDIO_NPU": "off"})
        payload_off, _ = run_engine_json(["npu"], env=env_off)
        assert payload_off["success"] is True, f"npu with OMASTUDIO_NPU=off failed: {payload_off}"
        assert payload_off["data"].get("available") is False, (
            f"npu with OMASTUDIO_NPU=off unexpectedly available: {payload_off['data']}"
        )
        assert "OMASTUDIO_NPU=off" in (payload_off["data"].get("reason") or ""), (
            f"npu reason missing OMASTUDIO_NPU=off: {payload_off['data']}"
        )


@e2e_test(
    tier=1,
    area="A",
    features=("F2",),
    desc="src/hw.rs implements all 6 Omarchy hardware platforms, GPUReclaim/low_memory, and passes hw:: suite",
)
def t1_a05_hw_platform_detection_matrix() -> None:
    hw_rs = REPO_ROOT / "src" / "hw.rs"
    assert hw_rs.is_file(), "src/hw.rs not yet implemented"
    src = hw_rs.read_text(encoding="utf-8")
    for token in (
        "NVDA0200",
        "2e06",
        "2e12",
        "qcom,x1e80100",
        "qcom,x1p42100",
        "qcom,glymur",
        "GPUReclaim",
        "9_437_184",
        "omarchy_id",
        "detect_in",
    ):
        assert token in src, f"src/hw.rs missing expected hardware contract token: {token!r}"
    run_cargo_test_filter("hw::", min_passed=5)


@e2e_test(
    tier=1,
    area="A",
    features=("F3",),
    desc="Vulkan pre-flight dlopen probe checks 5 DMA-BUF/SYNC_FD extensions and passes viewport_rhi/preview_shm suites",
)
def t1_a06_vulkan_preflight_and_dmabuf_env_gate() -> None:
    cpp = (REPO_ROOT / "app" / "cpp" / "viewport_rhi_common.cpp").read_text(encoding="utf-8")
    rs = (REPO_ROOT / "app" / "src" / "viewport_rhi.rs").read_text(encoding="utf-8")
    combined = cpp + "\n" + rs

    assert "libvulkan.so.1" in combined, "Pre-flight probe must dynamically load libvulkan.so.1"
    for ext in (
        "VK_KHR_external_memory",
        "VK_KHR_external_memory_fd",
        "VK_EXT_external_memory_dma_buf",
        "VK_EXT_image_drm_format_modifier",
        "VK_KHR_external_semaphore_fd",
    ):
        assert ext in combined, f"Vulkan pre-flight missing required extension check: {ext}"

    # Verify zero ash dependency added to app/Cargo.toml
    app_toml = tomllib.loads((REPO_ROOT / "app" / "Cargo.toml").read_text(encoding="utf-8"))
    deps = set((app_toml.get("dependencies") or {}).keys())
    assert "ash" not in deps, "app/Cargo.toml must not add ash crate (use dlopen libvulkan.so.1)"

    run_cargo_test_filter("viewport_rhi::", min_passed=1)
    run_cargo_test_filter("preview_shm::", min_passed=1)


@e2e_test(
    tier=1,
    area="A",
    features=("F5", "F6"),
    desc="src/ml.rs adds ARM64/CUDA/QNN library dirs + passes ml:: suite; AboutDialog.qml reports platform",
)
def t1_a07_ml_arm64_qnn_lib_dirs_and_about_dialog() -> None:
    ml_src = (REPO_ROOT / "src" / "ml.rs").read_text(encoding="utf-8")
    for lib_dir in (
        "/opt/cuda/lib64",
        "/usr/lib/qnn",
        "/opt/qcom/aistack/qairt/lib/aarch64-linux-gnu",
        "/usr/local/lib64",
    ):
        assert lib_dir in ml_src, f"src/ml.rs SYSTEM_LIB_DIRS missing {lib_dir!r}"
    assert "libQnnHtp.so" in ml_src, "src/ml.rs must verify libQnnHtp.so for QNN EP"

    run_cargo_test_filter("ml::", min_passed=4)

    about_qml = strip_qml_comments((REPO_ROOT / "app" / "qml" / "AboutDialog.qml").read_text(encoding="utf-8"))
    assert re.search(r"\bd\.platform\b", about_qml), (
        "AboutDialog.qml must read d.platform from gpuProc response"
    )
    assert re.search(r"platformInfo|hardwarePlatform|platformName|platform", about_qml), (
        "AboutDialog.qml missing platform display property/binding"
    )
    # Must show platform in systemInfo (Copy System Info) as well as Details
    sysinfo_m = re.search(r"property\s+string\s+systemInfo\s*:\s*\[(.*?)\]", about_qml, re.DOTALL)
    assert sysinfo_m and "platform" in sysinfo_m.group(1).lower(), (
        "AboutDialog.qml systemInfo must include detected platform"
    )


# ===========================================================================
# AREA B — Local AI (omarchy-local + Tailscale), Default Agent, Multi-Account
# ===========================================================================


@e2e_test(
    tier=1,
    area="B",
    features=("F11",),
    desc="ai providers discovers running text models from status.json under omarchy-local",
)
def t1_b01_ai_providers_discovers_omarchy_local_status() -> None:
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td:
        root = Path(td)
        home = root / "home"
        xdg_state = root / "xdg_state"
        xdg_config = root / "xdg_config"
        spy_bin = root / "spy_bin"
        install_curl_spy(spy_bin, root / "curl.jsonl")

        write_status_json(
            xdg_state,
            {
                "qwen3.8-27b-gufo": local_model_entry(
                    "qwen3.8-27b-gufo", "http://127.0.0.1:11435/v1", kind="text"
                )
            },
            last="qwen3.8-27b-gufo",
        )
        write_secret_file(xdg_config / "omarchy" / "agent-local" / "key", "local-secret-123\n")

        env = base_isolated_env(
            home,
            xdg_config=xdg_config,
            xdg_state=xdg_state,
            extra={"PATH": f"{spy_bin}:/usr/bin:/bin"},
        )
        payload, _ = run_engine_json(["ai", "providers"], env=env)
        assert payload["success"] is True, f"ai providers failed: {payload}"
        providers = {p["id"]: p for p in payload["data"]["providers"]}
        assert "omarchy-local" in providers, f"omarchy-local missing from providers: {list(providers)}"
        ol = providers["omarchy-local"]
        assert ol["name"] == "Omarchy Local", f"Unexpected display name: {ol['name']!r}"
        assert ol["local"] is True, f"Expected omarchy-local.local==True: {ol}"
        assert ol["ready"] is True, f"Expected omarchy-local ready=True: {ol}"
        assert "qwen3.8-27b-gufo" in (ol.get("models") or []), f"Model not listed: {ol}"


@e2e_test(
    tier=1,
    area="B",
    features=("F11",),
    desc="ai local auto-connects to omarchy-local and persists ai-provider.json",
)
def t1_b02_ai_local_connects_and_persists_choice() -> None:
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td:
        root = Path(td)
        home = root / "home"
        xdg_state = root / "xdg_state"
        xdg_config = root / "xdg_config"
        spy_bin = root / "spy_bin"
        install_curl_spy(spy_bin, root / "curl.jsonl")

        write_status_json(
            xdg_state,
            {
                "qwen3.8-27b-gufo": local_model_entry(
                    "qwen3.8-27b-gufo", "http://127.0.0.1:11435/v1", kind="text"
                )
            },
            last="qwen3.8-27b-gufo",
        )
        write_secret_file(xdg_config / "omarchy" / "agent-local" / "key", "local-secret-456")

        env = base_isolated_env(
            home,
            xdg_config=xdg_config,
            xdg_state=xdg_state,
            extra={"PATH": f"{spy_bin}:/usr/bin:/bin"},
        )
        payload, _ = run_engine_json(["ai", "local"], env=env)
        assert payload["success"] is True, f"ai local failed: {payload}"
        data = payload["data"]
        assert data.get("provider") == "omarchy-local", f"Expected omarchy-local, got {data}"
        assert data.get("model") == "qwen3.8-27b-gufo", f"Unexpected model: {data}"

        choice_file = xdg_config / "omastudio" / "ai-provider.json"
        assert choice_file.is_file(), f"Choice file not persisted at {choice_file}"
        saved = json.loads(choice_file.read_text(encoding="utf-8"))
        assert saved.get("provider") == "omarchy-local", (
            f"Persisted ai-provider.json expected provider='omarchy-local', got {saved!r}"
        )


@e2e_test(
    tier=1,
    area="B",
    features=("F11",),
    desc="ai edit --provider omarchy-local sends POST /v1/chat/completions with Bearer token in curl stdin ONLY",
)
def t1_b03_omarchy_local_edit_roundtrip_and_stdin_key_isolation() -> None:
    secret = "omarchy-local-canary-key-9911"
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td, MockOpenAiServer() as srv:
        root = Path(td)
        home = root / "home"
        xdg_state = root / "xdg_state"
        xdg_config = root / "xdg_config"
        spy_bin = root / "spy_bin"
        curl_log = root / "curl.jsonl"
        install_curl_spy(spy_bin, curl_log)
        photo = make_synthetic_ppm(root / "sample.ppm")

        write_status_json(
            xdg_state,
            {
                "qwen3.8-27b-gufo": local_model_entry(
                    "qwen3.8-27b-gufo", srv.v1_url, port=srv.port, kind="text"
                )
            },
            last="qwen3.8-27b-gufo",
        )
        write_secret_file(xdg_config / "omarchy" / "agent-local" / "key", f"{secret}\n")

        env = base_isolated_env(
            home,
            xdg_config=xdg_config,
            xdg_state=xdg_state,
            extra={"PATH": f"{spy_bin}:/usr/bin:/bin"},
        )
        payload, _ = run_engine_json(
            ["ai", "edit", str(photo), "--provider", "omarchy-local", "--prompt", "Lift shadows"],
            env=env,
        )
        assert payload.get("success") is True, f"ai edit failed: {payload}"
        data = payload.get("data")
        assert isinstance(data, dict), f"Expected dict data in ai edit response: {payload!r}"
        assert data.get("provider") == "omarchy-local", (
            f"Expected provider='omarchy-local', got {data.get('provider')!r}"
        )
        assert data.get("model") == "qwen3.8-27b-gufo", (
            f"Expected model='qwen3.8-27b-gufo', got {data.get('model')!r}"
        )
        assert isinstance(data.get("recipe"), dict), (
            f"Expected dict recipe in ai edit response: {data!r}"
        )

        assert len(srv.requests) >= 1, "MockOpenAiServer received no requests"
        req = srv.requests[-1]
        assert req["method"] == "POST", f"Expected POST request, got {req['method']!r}"
        assert req["path"] == "/v1/chat/completions", (
            f"Expected exact /v1/chat/completions (no double /v1/v1!), got {req['path']!r}"
        )
        assert req["headers"].get("authorization") == f"Bearer {secret}", (
            f"Missing/wrong Authorization header: {req['headers'].get('authorization')!r}"
        )
        req_body = req.get("json_body")
        assert isinstance(req_body, dict) and req_body.get("model") == "qwen3.8-27b-gufo", (
            f"Expected JSON body model='qwen3.8-27b-gufo', "
            f"got {(req_body.get('model') if isinstance(req_body, dict) else req_body)!r}"
        )

        calls = read_jsonl(curl_log)
        assert calls, "curl spy recorded no invocations"
        for call in calls:
            joined_argv = " ".join(call["argv"])
            assert secret not in joined_argv, f"SECRET LEAKED IN CURL ARGV: {call['argv']!r}"
        assert any(secret in c["stdin"] for c in calls), "Bearer secret must travel via curl -K - stdin"


@e2e_test(
    tier=1,
    area="B",
    features=("F11",),
    desc="omarchy-local Tailscale network.json uses per-host remotes/<host>.key, no sub_state, and recipe model ID",
)
def t1_b04_omarchy_local_tailscale_network_json_per_host_key() -> None:
    local_secret = "local-key-must-NOT-be-sent"
    remote_secret = "tailscale-spark-per-host-key-7744"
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

        # Local status.json has no running text models
        write_status_json(xdg_state, {}, last=None)
        # Tailscale network.json has paired active text model (NO sub_state field!)
        remote_ep = "https://spark.tail12345.ts.net/local-ai/qwen3.8-27b-tensorfold/v1"
        write_network_json(
            xdg_state,
            {
                "spark/qwen3.8-27b-tensorfold": remote_model_entry(
                    "spark", "qwen3.8-27b-tensorfold", remote_ep
                )
            },
        )
        write_secret_file(xdg_config / "omarchy" / "agent-local" / "key", local_secret)
        write_secret_file(
            xdg_config / "omarchy" / "agent-local" / "remotes" / "spark.key", remote_secret
        )

        env = base_isolated_env(
            home,
            xdg_config=xdg_config,
            xdg_state=xdg_state,
            extra={"PATH": f"{spy_bin}:/usr/bin:/bin"},
        )
        payload, _ = run_engine_json(
            ["ai", "edit", str(photo), "--provider", "omarchy-local", "--prompt", "Warm tone"],
            env=env,
        )
        assert payload.get("success") is True, f"Tailscale omarchy-local ai edit failed: {payload}"

        calls = read_jsonl(curl_log)
        assert calls, "curl spy recorded no calls"
        last_call = calls[-1]
        assert (
            "https://spark.tail12345.ts.net/local-ai/qwen3.8-27b-tensorfold/v1/chat/completions"
            in last_call["argv"]
        ), f"Expected exact untouched Tailscale URL in curl argv, got {last_call['argv']!r}"
        for call in calls:
            joined_argv = " ".join(call["argv"])
            assert remote_secret not in joined_argv, (
                f"Remote key leaked in curl argv: {call['argv']!r}"
            )
            assert local_secret not in joined_argv, (
                f"Local key leaked in curl argv: {call['argv']!r}"
            )
            assert local_secret not in call["stdin"], (
                "Local key must NOT be sent to remote Tailscale peer"
            )
        assert any(remote_secret in c["stdin"] for c in calls), (
            "Per-host remotes/spark.key not sent in curl stdin"
        )

        assert len(srv.requests) >= 1, "MockOpenAiServer received no Tailscale requests"
        req = srv.requests[-1]
        assert req["path"] == "/local-ai/qwen3.8-27b-tensorfold/v1/chat/completions", (
            f"Unexpected Tailscale request path: {req['path']!r}"
        )
        assert req["headers"].get("authorization") == f"Bearer {remote_secret}", (
            f"Expected Bearer remote_secret, got {req['headers'].get('authorization')!r}"
        )
        req_body = req.get("json_body")
        assert isinstance(req_body, dict) and req_body.get("model") == "qwen3.8-27b-tensorfold", (
            f"OpenAI JSON 'model' must be bare recipe ID (not host/recipe), "
            f"got {(req_body.get('model') if isinstance(req_body, dict) else req_body)!r}"
        )


@e2e_test(
    tier=1,
    area="B",
    features=("F12",),
    desc="defaults/agent=local routes omarchy provider directly to omarchy-local HTTP endpoint",
)
def t1_b05_default_agent_local_routes_omarchy_to_omarchy_local() -> None:
    secret = "agent-local-route-key-3322"
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td, MockOpenAiServer() as srv:
        root = Path(td)
        home = root / "home"
        xdg_state = root / "xdg_state"
        xdg_config = root / "xdg_config"
        spy_bin = root / "spy_bin"
        curl_log = root / "curl.jsonl"
        install_curl_spy(spy_bin, curl_log)
        photo = make_synthetic_ppm(root / "sample.ppm")

        write_secret_file(xdg_config / "omarchy" / "defaults" / "agent", "local\n")
        write_secret_file(xdg_config / "omarchy" / "agent-local" / "key", secret)
        write_status_json(
            xdg_state,
            {
                "qwen3.8-27b-gufo": local_model_entry(
                    "qwen3.8-27b-gufo", srv.v1_url, port=srv.port, kind="text"
                )
            },
            last="qwen3.8-27b-gufo",
        )

        env = base_isolated_env(
            home,
            xdg_config=xdg_config,
            xdg_state=xdg_state,
            extra={"PATH": f"{spy_bin}:/usr/bin:/bin"},
        )
        prov_payload, _ = run_engine_json(["ai", "providers"], env=env)
        assert prov_payload.get("success") is True, f"ai providers failed: {prov_payload}"
        prov_data = prov_payload.get("data")
        assert isinstance(prov_data, dict) and isinstance(prov_data.get("providers"), list), (
            f"Malformed ai providers response: {prov_payload!r}"
        )
        providers = {
            p["id"]: p for p in prov_data["providers"] if isinstance(p, dict) and "id" in p
        }
        assert "omarchy" in providers, (
            f"Missing 'omarchy' provider in ai providers output: {sorted(providers)}"
        )
        assert providers["omarchy"].get("ready") is True, (
            f"omarchy provider must be ready when defaults/agent=local and local model runs: {providers['omarchy']}"
        )

        edit_payload, _ = run_engine_json(
            ["ai", "edit", str(photo), "--provider", "omarchy", "--prompt", "Boost contrast"],
            env=env,
        )
        assert edit_payload.get("success") is True, f"ai edit --provider omarchy failed: {edit_payload}"
        assert len(srv.requests) >= 1, "Expected direct HTTP request to omarchy-local server"
        assert srv.requests[-1]["headers"].get("authorization") == f"Bearer {secret}", (
            f"Missing/wrong Authorization header: {srv.requests[-1]['headers'].get('authorization')!r}"
        )

        calls = read_jsonl(curl_log)
        assert calls, "curl spy recorded no calls during defaults/agent=local edit"
        for call in calls:
            assert secret not in " ".join(call["argv"]), (
                f"SECRET LEAKED IN CURL ARGV: {call['argv']!r}"
            )
        assert any(secret in c["stdin"] for c in calls), (
            "Bearer secret must travel via curl -K - stdin"
        )


@e2e_test(
    tier=1,
    area="B",
    features=("F12",),
    desc="agent-accounts/bin wrapper takes precedence over PATH decoy and isolates env/flags per active agent (claude vs codex)",
)
def t1_b06_multi_account_agent_accounts_bin_precedence_and_env() -> None:
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td:
        root = Path(td)
        home = root / "home"
        xdg_config = root / "xdg_config"
        xdg_state = root / "xdg_state"
        accounts_bin = home / ".local" / "share" / "omarchy" / "agent-accounts" / "bin"
        decoy_bin = root / "decoy_bin"
        accounts_claude_log = root / "accounts_claude.jsonl"
        decoy_claude_log = root / "decoy_claude.jsonl"
        accounts_codex_log = root / "accounts_codex.jsonl"
        decoy_codex_log = root / "decoy_codex.jsonl"

        install_agent_spy(accounts_bin, "claude", accounts_claude_log, mode="claude")
        install_agent_spy(decoy_bin, "claude", decoy_claude_log, mode="claude")
        install_agent_spy(accounts_bin, "codex", accounts_codex_log, mode="codex")
        install_agent_spy(decoy_bin, "codex", decoy_codex_log, mode="codex")
        photo = make_synthetic_png(root / "sample.png")

        env = base_isolated_env(
            home,
            xdg_config=xdg_config,
            xdg_state=xdg_state,
            extra={
                # Intentionally put decoy_bin FIRST in PATH — find_program() must still prefer agent-accounts/bin!
                "PATH": f"{decoy_bin}:/usr/bin:/bin",
                "CLAUDE_CONFIG_DIR": "/tmp/claude-work",
                "CODEX_HOME": "/tmp/codex-work",
                "GROK_HOME": "/tmp/grok-work",
                "OMARCHY_AGENT_CLAUDE_HOME": "/tmp/pin-claude",
                "OMARCHY_AGENT_CODEX_HOME": "/tmp/pin-codex",
                "OMARCHY_AGENT_GROK_HOME": "/tmp/pin-grok",
                "ANTHROPIC_API_KEY": "sk-ant-isolated",
                "OPENAI_API_KEY": "sk-oai-isolated",
                "OPENROUTER_API_KEY": "sk-or-isolated",
                "GEMINI_API_KEY": "sk-gem-isolated",
                "DBUS_SESSION_BUS_ADDRESS": "unix:path=/tmp/fake-dbus",
            },
        )

        # 1. Active agent = claude
        write_secret_file(xdg_config / "omarchy" / "defaults" / "agent", "claude\n")
        payload, _ = run_engine_json(
            ["ai", "edit", str(photo), "--provider", "omarchy", "--prompt", "Warm it up"],
            env=env,
        )
        assert payload["success"] is True, f"ai edit with multi-account claude failed: {payload}"

        assert not decoy_claude_log.exists(), "Decoy PATH claude was invoked instead of agent-accounts/bin/claude!"
        calls = read_jsonl(accounts_claude_log)
        assert len(calls) == 1, f"Expected 1 agent-accounts/bin/claude call, got {len(calls)}"
        cenv = calls[0]["env"]
        assert calls[0]["has_photo"] is True, "photo.jpg missing in claude working directory"
        assert "--no-session-persistence" in calls[0]["argv"], (
            f"claude missing --no-session-persistence: {calls[0]['argv']!r}"
        )
        for k, expected in (
            ("CLAUDE_CONFIG_DIR", "/tmp/claude-work"),
            ("OMARCHY_AGENT_CLAUDE_HOME", "/tmp/pin-claude"),
            ("ANTHROPIC_API_KEY", "sk-ant-isolated"),
            ("XDG_STATE_HOME", str(xdg_state)),
        ):
            assert cenv.get(k) == expected, f"Claude child env missing/wrong {k}: got {cenv.get(k)!r}"
        for forbidden in (
            "CODEX_HOME",
            "GROK_HOME",
            "OMARCHY_AGENT_CODEX_HOME",
            "OMARCHY_AGENT_GROK_HOME",
            "OPENAI_API_KEY",
            "OPENROUTER_API_KEY",
            "GEMINI_API_KEY",
            "DBUS_SESSION_BUS_ADDRESS",
        ):
            assert forbidden not in cenv, f"Cross-agent/disallowed env {forbidden} leaked into claude child!"

        # 2. Active agent = codex
        write_secret_file(xdg_config / "omarchy" / "defaults" / "agent", "codex\n")
        payload_codex, _ = run_engine_json(
            ["ai", "edit", str(photo), "--provider", "omarchy", "--prompt", "Cooler shadows"],
            env=env,
        )
        assert payload_codex["success"] is True, f"ai edit with multi-account codex failed: {payload_codex}"

        assert not decoy_codex_log.exists(), "Decoy PATH codex was invoked instead of agent-accounts/bin/codex!"
        codex_calls = read_jsonl(accounts_codex_log)
        assert len(codex_calls) == 1, f"Expected 1 agent-accounts/bin/codex call, got {len(codex_calls)}"
        codex_argv = codex_calls[0]["argv"]
        codex_env = codex_calls[0]["env"]
        assert codex_calls[0]["has_photo"] is True, "photo.jpg missing in codex working directory"
        assert any(
            codex_argv[i : i + 2] == ["-c", "mcp_servers={}"] for i in range(len(codex_argv) - 1)
        ), f"codex missing -c mcp_servers={{}}: {codex_argv!r}"
        for k, expected in (
            ("CODEX_HOME", "/tmp/codex-work"),
            ("OMARCHY_AGENT_CODEX_HOME", "/tmp/pin-codex"),
            ("OPENAI_API_KEY", "sk-oai-isolated"),
            ("XDG_STATE_HOME", str(xdg_state)),
        ):
            assert codex_env.get(k) == expected, f"Codex child env missing/wrong {k}: got {codex_env.get(k)!r}"
        for forbidden in (
            "CLAUDE_CONFIG_DIR",
            "GROK_HOME",
            "OMARCHY_AGENT_CLAUDE_HOME",
            "OMARCHY_AGENT_GROK_HOME",
            "ANTHROPIC_API_KEY",
            "OPENROUTER_API_KEY",
            "GEMINI_API_KEY",
            "DBUS_SESSION_BUS_ADDRESS",
        ):
            assert forbidden not in codex_env, f"Cross-agent/disallowed env {forbidden} leaked into codex child!"


@e2e_test(
    tier=1,
    area="B",
    features=("F13",),
    desc="AiAssistPanel.qml & TopBar.qml watch XDG config/state files, accept local agent, and label Omarchy Local",
)
def t1_b07_qml_ai_assist_panel_and_topbar_live_watching() -> None:
    ai_raw = (REPO_ROOT / "app" / "qml" / "AiAssistPanel.qml").read_text(encoding="utf-8")
    ai_qml = strip_qml_comments(ai_raw)
    top_qml = strip_qml_comments((REPO_ROOT / "app" / "qml" / "TopBar.qml").read_text(encoding="utf-8"))

    assert "Host.xdgConfigDir" in ai_qml, "AiAssistPanel.qml must use Host.xdgConfigDir (not Host.homeDir)"
    assert "Host.xdgStateDir" in ai_qml, "AiAssistPanel.qml must use Host.xdgStateDir"
    assert "/omarchy/defaults/agent" in ai_qml, "AiAssistPanel.qml must watch /omarchy/defaults/agent"
    assert "/omarchy/defaults/local-model" in ai_qml, (
        "AiAssistPanel.qml must watch defaults/local-model"
    )
    assert "/omarchy/agent-local/status.json" in ai_qml, (
        "AiAssistPanel.qml must watch agent-local/status.json"
    )

    usable_expr = extract_qml_property_expr(ai_raw, "omarchyAgentUsable")
    usable_has_local = bool(re.search(r"""["']local["']""", usable_expr))
    if not usable_has_local:
        for fn_name in re.findall(r"\b([A-Za-z_]\w*)\s*\(", usable_expr):
            if fn_name in ("indexOf", "includes"):
                continue
            if re.search(rf"\bfunction\s+{re.escape(fn_name)}\b", ai_qml):
                fn_body = extract_js_function(ai_raw, fn_name)
                if re.search(r"""["']local["']""", fn_body):
                    usable_has_local = True
                    break
    assert usable_has_local, (
        f"AiAssistPanel.qml omarchyAgentUsable must accept 'local' (got: {usable_expr!r})"
    )
    assert "Omarchy Local" in ai_qml, "AiAssistPanel.qml must label local agent as 'Omarchy Local'"
    assert "Omarchy Local" in top_qml, "TopBar.qml must label omarchy+local / omarchy-local as 'Omarchy Local'"


# ===========================================================================
# AREA C — Launcher, Bar Plugin, Host XDG/qtengine, Notifications, Papercraft
# ===========================================================================


@e2e_test(
    tier=1,
    area="C",
    features=("F14",),
    desc="omastudio launcher forwards Omarchy 4.6 env whitelist, OMASTUDIO_FORMAT_LOCALE, and agent-accounts PATH",
)
def t1_c01_launcher_env_whitelist_and_agent_accounts_path() -> None:
    with LauncherSandbox() as sb:
        overrides = {
            "MESA_SHADER_CACHE_MAX_SIZE": "4G",
            "__GL_SHADER_DISK_CACHE_SIZE": "4294967296",
            "CLAUDE_CONFIG_DIR": "/tmp/cl",
            "CODEX_HOME": "/tmp/cx",
            "GROK_HOME": "/tmp/gk",
            "OMARCHY_AGENT_CLAUDE_HOME": "/tmp/pin-cl",
            "OMARCHY_AGENT_CODEX_HOME": "/tmp/pin-cx",
            "OMARCHY_AGENT_GROK_HOME": "/tmp/pin-gk",
            "HYPRCURSOR_THEME": "Bibata-Modern-Classic",
            "HYPRCURSOR_SIZE": "24",
            "GSK_RENDERER": "vulkan",
            "GBM_BACKEND": "nvidia-drm",
            "QT_WAYLAND_DISABLE_WINDOWDECORATION": "1",
            "QT_QPA_PLATFORMTHEME": "qtengine",
            "LANG": "tr_TR.UTF-8",
            "LC_TIME": "de_DE.UTF-8",
            "LC_ALL": None,  # Realistic Omarchy 50-omarchy-language + 51-omarchy-region session
        }
        res = sb.run_stub_json([], env_overrides=overrides)
        assert res["stub"] == "app", f"Expected omastudio default launch to invoke app stub, got {res!r}"
        cenv = res["env"]

        expected_prefix = f"{sb.home}/.local/share/omarchy/agent-accounts/bin:"
        assert cenv.get("PATH", "").startswith(expected_prefix), (
            f"PATH must start with {expected_prefix!r}, got {cenv.get('PATH')!r}"
        )
        assert cenv.get("XDG_STATE_HOME") == str(sb.xdg_state), (
            f"XDG_STATE_HOME not forwarded: {cenv.get('XDG_STATE_HOME')!r}"
        )
        assert cenv.get("XDG_CONFIG_HOME") == str(sb.xdg_config), (
            f"XDG_CONFIG_HOME mismatch: got {cenv.get('XDG_CONFIG_HOME')!r}, expected {str(sb.xdg_config)!r}"
        )
        assert cenv.get("OMASTUDIO_FORMAT_LOCALE") == "de_DE.UTF-8", (
            f"OMASTUDIO_FORMAT_LOCALE missing/wrong: {cenv.get('OMASTUDIO_FORMAT_LOCALE')!r}"
        )
        assert cenv.get("OMASTUDIO_SYSTEM_LANG") == "tr_TR.UTF-8", (
            f"OMASTUDIO_SYSTEM_LANG mismatch: got {cenv.get('OMASTUDIO_SYSTEM_LANG')!r}"
        )
        assert cenv.get("LC_ALL") == "C.UTF-8", f"LC_ALL must stay C.UTF-8: {cenv.get('LC_ALL')!r}"
        assert cenv.get("OMASTUDIO_ENGINE") == str(sb.bin_dir / "omastudio-engine"), (
            f"OMASTUDIO_ENGINE mismatch: got {cenv.get('OMASTUDIO_ENGINE')!r}"
        )

        for k in (
            "MESA_SHADER_CACHE_MAX_SIZE",
            "__GL_SHADER_DISK_CACHE_SIZE",
            "CLAUDE_CONFIG_DIR",
            "CODEX_HOME",
            "GROK_HOME",
            "OMARCHY_AGENT_CLAUDE_HOME",
            "OMARCHY_AGENT_CODEX_HOME",
            "OMARCHY_AGENT_GROK_HOME",
            "HYPRCURSOR_THEME",
            "HYPRCURSOR_SIZE",
            "GSK_RENDERER",
            "GBM_BACKEND",
            "QT_WAYLAND_DISABLE_WINDOWDECORATION",
            "QT_QPA_PLATFORMTHEME",
        ):
            assert cenv.get(k) == overrides[k], f"Launcher failed to forward {k}: got {cenv.get(k)!r}"


@e2e_test(
    tier=1,
    area="C",
    features=("F14",),
    desc="omastudio launcher dispatches GUI, IPC, theme, and engine CLI subcommands accurately",
)
def t1_c02_launcher_subcommand_dispatch() -> None:
    with LauncherSandbox() as sb:
        r_def = sb.run_stub_json([])
        assert r_def["stub"] == "app", f"Default dispatch expected app stub, got {r_def!r}"

        r_ipc = sb.run_stub_json(["ipc", "getStatus"])
        assert r_ipc["stub"] == "app" and r_ipc["argv"][1:] == ["ipc", "getStatus"], (
            f"Unexpected ipc dispatch: {r_ipc!r}"
        )

        r_tr = sb.run_stub_json(["theme", "reload"])
        assert r_tr["stub"] == "app" and r_tr["argv"][1:] == ["ipc", "reloadTheme"], (
            f"Unexpected theme reload dispatch: {r_tr!r}"
        )

        r_tg = sb.run_stub_json(["theme", "get"])
        assert r_tg["stub"] == "app" and r_tg["argv"][1:] == ["ipc", "getTheme"], (
            f"Unexpected theme get dispatch: {r_tg!r}"
        )

        r_tl = sb.run_stub_json(["theme", "list"])
        assert r_tl["stub"] == "engine" and r_tl["argv"][1:] == ["theme", "list"], (
            f"Unexpected theme list dispatch: {r_tl!r}"
        )

        for args, expected in (
            (["status"], ["status"]),
            (["gpu"], ["gpu"]),
            (["npu"], ["npu"]),
            (["ai", "providers"], ["ai", "providers"]),
            (["--cli", "help"], ["help"]),
            (["--version"], ["version"]),
            (["--help"], ["help"]),
        ):
            r = sb.run_stub_json(args)
            assert r["stub"] == "engine" and r["argv"][1:] == expected, (
                f"Subcommand {args} routed to {r['stub']} {r['argv'][1:]}"
            )


@e2e_test(
    tier=1,
    area="C",
    features=("F8", "F14"),
    desc="omastudio omarchy-plugin install creates symlink-free managed directory copy, validates, enables, and removes",
)
def t1_c03_plugin_managed_copy_install_status_remove() -> None:
    with LauncherSandbox() as sb:
        p_install = sb.run(["omarchy-plugin", "install"])
        assert p_install.returncode == 0, (
            f"omarchy-plugin install failed (rc={p_install.returncode}): "
            f"stdout={p_install.stdout} stderr={p_install.stderr}"
        )

        target = sb.xdg_config / "omarchy" / "plugins" / "ozdil.omastudio"
        assert target.exists() and target.is_dir(), f"Installed plugin dir missing: {target}"
        assert not target.is_symlink(), (
            f"Omarchy 4.6 forbids symlinked plugin roots; {target} is a symlink!"
        )
        assert (target / ".omastudio-managed").is_file(), "Missing .omastudio-managed marker"

        ok, errs = validate_plugin_dir(target, allow_root_symlink=False)
        assert ok, f"Installed plugin failed 10-rule validation: {errs}"

        val_calls = sb.shim_calls("omarchy-plugin-validate")
        assert val_calls and all(c["ok"] for c in val_calls), (
            f"omarchy-plugin-validate was not invoked cleanly: {val_calls}"
        )
        shell_calls = sb.shim_calls("omarchy-shell")
        assert any("rescanPlugins" in c["argv"] for c in shell_calls), (
            f"omarchy-shell rescanPlugins not invoked: {shell_calls}"
        )
        enable_calls = sb.shim_calls("omarchy-plugin-enable")
        assert any("ozdil.omastudio" in c["argv"] for c in enable_calls), (
            f"omarchy-plugin-enable not invoked: {enable_calls}"
        )

        p_status = sb.run(["omarchy-plugin", "status"])
        assert p_status.returncode == 0, (
            f"omarchy-plugin status exited {p_status.returncode}: {p_status.stderr}"
        )
        assert "installed" in p_status.stdout.lower() and "not installed" not in p_status.stdout.lower(), (
            f"Unexpected plugin status output: {p_status.stdout!r}"
        )

        p_remove = sb.run(["omarchy-plugin", "remove"])
        assert p_remove.returncode == 0, f"remove failed: {p_remove.stderr}"
        assert not target.exists() and not target.is_symlink(), "Plugin directory was not removed"
        disable_calls = sb.shim_calls("omarchy-plugin-disable")
        assert any("ozdil.omastudio" in c["argv"] for c in disable_calls), (
            f"omarchy-plugin-disable was not invoked for ozdil.omastudio: {disable_calls}"
        )


@e2e_test(
    tier=1,
    area="C",
    features=("F8",),
    desc="omarchy-plugin passes 10-rule validation, uses Commons.Translations, and ships all 50 Omarchy locale JSONs",
)
def t1_c04_plugin_manifest_panel_translations_and_50_json() -> None:
    plugin_dir = REPO_ROOT / "omarchy-plugin"
    ok, errs = validate_plugin_dir(plugin_dir, allow_root_symlink=False)
    assert ok, f"Repo omarchy-plugin failed 10-rule validation: {errs}"

    panel_raw = (plugin_dir / "Panel.qml").read_text(encoding="utf-8")
    panel = strip_qml_comments(panel_raw)
    assert re.search(r"\bimport\s+qs\.Commons\b", panel), "Panel.qml must import qs.Commons"
    assert re.search(r"\b(?:Commons\.)?Translations\s*\{", panel), (
        "Panel.qml must declare Commons.Translations component"
    )
    assert 'Qt.resolvedUrl("i18n")' in panel or "Qt.resolvedUrl('i18n')" in panel, (
        "Panel.qml Translations must set directory: Qt.resolvedUrl(\"i18n\")"
    )
    assert "Commons.I18n.t(" not in panel, "Plugin must never call internal Commons.I18n.t()"
    for reserved in ("state", "visible", "enabled", "width", "opacity"):
        assert not re.search(rf"\bproperty\s+\w+\s+{reserved}\b", panel), (
            f"Panel.qml declares colliding BarWidget property {reserved!r}"
        )

    referenced_keys = set(re.findall(r'\b\w+\.tn?\(\s*"([^"]+)"', panel))
    assert referenced_keys, "Panel.qml must reference at least one translation key via .t()"

    i18n_dir = plugin_dir / "i18n"
    assert i18n_dir.is_dir(), "omarchy-plugin/i18n/ directory does not exist"
    json_files = {p.stem: p for p in i18n_dir.glob("*.json")}
    missing = sorted(OMARCHY_50_LOCALES - set(json_files.keys()))
    extra = sorted(set(json_files.keys()) - OMARCHY_50_LOCALES)
    assert not missing and not extra, (
        f"omarchy-plugin/i18n/ locale mismatch — missing={missing}, extra={extra}"
    )

    for code, path in sorted(json_files.items()):
        assert not path.is_symlink(), f"Symlink forbidden: {path}"
        data = json.loads(path.read_text(encoding="utf-8"))
        assert isinstance(data, dict), f"omarchy-plugin/i18n/{code}.json root must be a JSON object"
        for key in referenced_keys:
            val = data.get(key)
            assert isinstance(val, str) and val.strip(), (
                f"omarchy-plugin/i18n/{code}.json missing/empty key {key!r}"
            )

    sr_vals = " ".join(
        v for v in json.loads((i18n_dir / "sr.json").read_text(encoding="utf-8")).values() if isinstance(v, str)
    )
    assert re.search(r"[\u0400-\u04FF]", sr_vals), (
        f"omarchy-plugin/i18n/sr.json must use Serbian Cyrillic, got {sr_vals!r}"
    )
    ur_vals = " ".join(
        v for v in json.loads((i18n_dir / "ur.json").read_text(encoding="utf-8")).values() if isinstance(v, str)
    )
    assert re.search(r"[\u0600-\u06FF]", ur_vals), (
        f"omarchy-plugin/i18n/ur.json must use Urdu Arabic script, got {ur_vals!r}"
    )


@e2e_test(
    tier=1,
    area="C",
    features=("F10",),
    desc="Papercraft SVG template renders cleanly on dark & light 11-token palettes and aligns with omastudio.desktop",
)
def t1_c05_papercraft_svg_render_and_desktop_alignment() -> None:
    tpl = REPO_ROOT / "assets" / "icons" / "papercraft" / "omastudio.svg.tpl"
    dark_svg = render_papercraft_svg(tpl, PAPERCRAFT_PALETTES["tokyo_night_dark"])
    light_svg = render_papercraft_svg(tpl, PAPERCRAFT_PALETTES["catppuccin_latte_light"])
    assert canonical_svg_xml(dark_svg) != canonical_svg_xml(light_svg), (
        "Rendered Papercraft SVG elements did not vary between dark and light palettes"
    )

    desktop = (REPO_ROOT / "omastudio.desktop").read_text(encoding="utf-8")
    assert re.search(r"^Icon=omastudio\s*$", desktop, re.MULTILINE), (
        "omastudio.desktop Icon= must be 'omastudio' to align with assets/icons/papercraft/omastudio.svg.tpl"
    )
    assert re.search(r"^StartupWMClass=omastudio\s*$", desktop, re.MULTILINE), (
        "omastudio.desktop missing StartupWMClass=omastudio"
    )
    assert re.search(r"^Exec=omastudio %f\s*$", desktop, re.MULTILINE), (
        "omastudio.desktop missing Exec=omastudio %f"
    )


@e2e_test(
    tier=1,
    area="C",
    features=("F7",),
    desc="app/src/main.rs enforces Basic Controls style preserving qtengine; Host exposes xdgStateDir/xdgConfigDir; Theme.qml uses them",
)
def t1_c06_host_xdg_qtengine_and_theme_paths() -> None:
    main_rs = strip_rust_comments((REPO_ROOT / "app" / "src" / "main.rs").read_text(encoding="utf-8"))
    m_set = re.search(r'std::env::set_var\(\s*"QT_QUICK_CONTROLS_STYLE"\s*,\s*"Basic"\s*\)', main_rs)
    m_app = re.search(r"QGuiApplication::new\(\)", main_rs)
    m_enforce = re.search(r"(?<!fn\s)\b(?:enforce_basic_quick_style|set_quick_controls_style)\s*\(", main_rs)
    m_qml = re.search(r"QQmlApplicationEngine::new\(\)", main_rs)
    assert m_set, "app/src/main.rs must unconditionally set QT_QUICK_CONTROLS_STYLE=Basic via std::env::set_var"
    assert m_app and m_set.start() < m_app.start(), (
        "QT_QUICK_CONTROLS_STYLE=Basic must be set BEFORE QGuiApplication::new()"
    )
    assert m_enforce and m_qml and m_app.end() < m_enforce.start() < m_qml.start(), (
        "app/src/main.rs must re-enforce Basic quick style AFTER QGuiApplication::new() and BEFORE QQmlApplicationEngine::new()"
    )
    assert re.search(r'set_default_env\(\s*"QT_QPA_PLATFORMTHEME"\s*,\s*"xdgdesktopportal"\s*\)', main_rs), (
        "QT_QPA_PLATFORMTHEME must stay set_default_env so qtengine -> Folio portal is preserved"
    )

    host_rs = strip_rust_comments((REPO_ROOT / "app" / "src" / "host.rs").read_text(encoding="utf-8"))
    assert re.search(r"#\[qproperty\(QString,\s*xdg_state_dir,\s*READ,\s*CONSTANT\)\]", host_rs), (
        "app/src/host.rs missing xdg_state_dir Q_PROPERTY"
    )
    assert re.search(r"#\[qproperty\(QString,\s*xdg_config_dir,\s*READ,\s*CONSTANT\)\]", host_rs), (
        "app/src/host.rs missing xdg_config_dir Q_PROPERTY"
    )

    theme_qml = strip_qml_comments((REPO_ROOT / "app" / "qml" / "Theme.qml").read_text(encoding="utf-8"))
    assert "Host.xdgStateDir" in theme_qml, "Theme.qml must use Host.xdgStateDir"
    assert "Host.xdgConfigDir" in theme_qml, "Theme.qml must use Host.xdgConfigDir"
    assert not re.search(r"""homeDir\s*\+\s*["']/\.local/state""", theme_qml), (
        "Theme.qml still hardcodes homeDir/.local/state"
    )
    assert not re.search(r"""homeDir\s*\+\s*["']/\.config""", theme_qml), (
        "Theme.qml still hardcodes homeDir/.config"
    )
    assert not re.search(r"""joinPath\([^,]*homeDir\s*,\s*["']/\.(?:config|local/state)""", theme_qml), (
        "Theme.qml joinPath must not hardcode homeDir/.config or homeDir/.local/state"
    )


@e2e_test(
    tier=1,
    area="C",
    features=("F9",),
    desc="MainWindow.qml notifyDesktop emits Folio & Omaview dual --action args (no --exec/--with) passing upstream validator",
)
def t1_c07_folio_omaview_dual_notification_actions() -> None:
    mw_raw = (REPO_ROOT / "app" / "qml" / "MainWindow.qml").read_text(encoding="utf-8")
    assert_notify_desktop_contract(mw_raw)

    # Validate representative single-export & batch-export argv invocations through strict upstream shim
    single_argv = [
        "--app-name", "OmaStudio", "-g", "\U000f0104",
        "Export finished", "DSC0001.jpg",
        "--action", "Open photo", "xdg-open", "/home/user/Pictures/DSC0001.jpg",
        "--action", "Open folder", "xdg-open", "/home/user/Pictures",
    ]
    batch_argv = [
        "--app-name", "OmaStudio", "-g", "\U000f0104",
        "Export finished", "5 photos",
        "--action", "Open folder", "xdg-open", "/home/user/Pictures",
    ]
    for argv in (single_argv, batch_argv):
        ok, reason = validate_notification_argv(argv)
        assert ok, f"Notification argv failed upstream spec: {reason}"

    with LauncherSandbox() as sb:
        shim = sb.omarchy_bin / "omarchy-notification-send"
        for argv in (single_argv, batch_argv):
            proc = subprocess.run([str(shim), *argv], text=True, capture_output=True, check=False)
            assert proc.returncode == 0, f"Notification shim rejected {argv}: {proc.stderr}"


@e2e_test(
    tier=1,
    area="C",
    features=("F14",),
    desc="omastudio skill installs canonical ~/.agents/skills/omastudio/SKILL.md and links all 6 harness dirs + supports custom [dir]",
)
def t1_c08_skill_canonical_install_and_harness_symlinks() -> None:
    repo_skill = (REPO_ROOT / "skill" / "omastudio" / "SKILL.md").read_bytes()
    with LauncherSandbox() as sb:
        harness_dirs = [
            sb.home / ".claude" / "skills",
            sb.home / ".codex" / "skills",
            sb.home / ".pi" / "agent" / "skills",
            sb.home / ".gemini" / "config" / "skills",
            sb.home / ".hermes" / "skills",
            sb.home / ".hermes" / "profiles" / "work" / "skills",
        ]
        for hd in harness_dirs:
            hd.mkdir(parents=True, exist_ok=True)

        proc = sb.run(["skill"])
        assert proc.returncode == 0, f"omastudio skill failed: {proc.stderr}"

        canonical_dir = sb.home / ".agents" / "skills" / "omastudio"
        canonical_file = canonical_dir / "SKILL.md"
        assert canonical_file.is_file() and not canonical_file.is_symlink(), (
            f"Canonical skill missing: {canonical_file}"
        )
        assert canonical_file.read_bytes() == repo_skill, (
            "Installed canonical SKILL.md content does not match repo skill/omastudio/SKILL.md"
        )

        for hd in harness_dirs:
            link = hd / "omastudio"
            assert link.is_symlink(), f"Expected symlink in harness dir: {link}"
            assert link.resolve() == canonical_dir.resolve(), (
                f"Harness symlink {link} points to {link.resolve()} instead of {canonical_dir.resolve()}"
            )
            assert (link / "SKILL.md").is_file(), f"SKILL.md not readable through harness symlink {link}"

        # Backwards-compatible explicit [dir] argument
        custom_dir = sb.root / "custom_skills"
        proc_custom = sb.run(["skill", str(custom_dir)])
        assert proc_custom.returncode == 0, f"omastudio skill <dir> failed: {proc_custom.stderr}"
        assert (custom_dir / "omastudio" / "SKILL.md").read_bytes() == repo_skill, (
            "Custom-dir installed SKILL.md content does not match repo skill/omastudio/SKILL.md"
        )


# ===========================================================================
# AREA D — 50-Language Parity, Urdu RTL, Serbian Cyrillic & Region Formats
# ===========================================================================


@e2e_test(
    tier=1,
    area="D",
    features=("F16",),
    desc="app/i18n has all 50 Qt .ts catalogs, I18n.qml has all 50 nativeNames, and tools/i18n/check.py passes",
)
def t1_d01_50_qt_ts_catalogs_and_check_py() -> None:
    ts_dir = REPO_ROOT / "app" / "i18n"
    found = {p.stem.removeprefix("qml_") for p in ts_dir.glob("qml_*.ts")}
    missing = sorted(QT_50_LOCALES - found)
    extra = sorted(found - QT_50_LOCALES)
    assert not missing and not extra, (
        f"app/i18n/ Qt locale mismatch — missing={missing}, extra={extra}"
    )

    native_names = parse_i18n_native_names((REPO_ROOT / "app" / "qml" / "I18n.qml").read_text(encoding="utf-8"))
    missing_names = sorted(QT_50_LOCALES - set(native_names.keys()))
    assert not missing_names, f"I18n.qml nativeNames missing codes: {missing_names}"
    assert native_names.get("pt") != native_names.get("pt_BR"), (
        "I18n.qml must distinguish pt from pt_BR"
    )

    proc = subprocess.run(
        ["python3", str(REPO_ROOT / "tools" / "i18n" / "check.py")],
        cwd=str(REPO_ROOT),
        text=True,
        capture_output=True,
        timeout=60,
        check=False,
    )
    assert proc.returncode == 0, f"tools/i18n/check.py failed:\n{proc.stdout[-1000:]}\n{proc.stderr[-500:]}"
    assert "50 languages" in proc.stdout, f"Expected '50 languages' in check.py output: {proc.stdout!r}"


@e2e_test(
    tier=1,
    area="D",
    features=("F16",),
    desc="lrelease compiles all 50 .ts files into valid .qm binaries with exact Qt6 plural <numerusform> counts",
)
def t1_d02_lrelease_compiles_all_50_qm_and_plurals() -> None:
    lr = find_lrelease()
    ts_dir = REPO_ROOT / "app" / "i18n"
    found = sorted(ts_dir.glob("qml_*.ts"))
    assert len(found) == 50, f"Expected 50 qml_*.ts files, found {len(found)}"

    with tempfile.TemporaryDirectory(prefix="omastudio_qm_") as td:
        out_dir = Path(td)
        for ts_path in found:
            code = ts_path.stem.removeprefix("qml_")
            assert code in QT_50_LOCALES, f"Unexpected .ts code: {code}"
            verify_ts_plural_counts(ts_path, code)
            qm_bytes = compile_and_verify_qm(ts_path, out_dir, lrelease=lr)
            min_size = 1024 if code == "en" else 40000
            assert len(qm_bytes) >= min_size, (
                f"{ts_path.name} compiled .qm suspiciously small ({len(qm_bytes)} B < {min_size} B)"
            )


@e2e_test(
    tier=1,
    area="D",
    features=("F15", "F16"),
    desc="Urdu (ur) RTL contract: qml_ur.ts, I18n.qml nativeNames + rightToLeft, Main.qml mirroring, and check.py SCRIPT",
)
def t1_d03_urdu_rtl_end_to_end_contract() -> None:
    ts_ur = REPO_ROOT / "app" / "i18n" / "qml_ur.ts"
    assert ts_ur.is_file(), "app/i18n/qml_ur.ts missing"
    root = ET.parse(ts_ur).getroot()
    assert root.attrib.get("language", "").startswith("ur"), (
        f"qml_ur.ts root language attribute expected 'ur*', got {root.attrib.get('language')!r}"
    )
    ur_text = " ".join(
        (tr.text or "") + " " + " ".join(f.text or "" for f in tr.iter("numerusform"))
        for tr in root.iter("translation")
    )
    assert re.search(r"[\u0600-\u06FF]", ur_text), "qml_ur.ts contains no Arabic/Urdu script characters"

    i18n_raw = (REPO_ROOT / "app" / "qml" / "I18n.qml").read_text(encoding="utf-8")
    native = parse_i18n_native_names(i18n_raw)
    assert native.get("ur") == "اردو", f"Expected I18n.qml nativeNames['ur'] == 'اردو', got {native.get('ur')!r}"

    rtl_expr = extract_qml_property_expr(i18n_raw, "rightToLeft")
    active_loc = r"(?:Qt\.uiLanguage|(?:root\.)?current|Host\.uiLanguage)"
    active_loc_ref = rf"(?<![\w.]){active_loc}\b"
    uses_qt_rtl = bool(
        re.search(
            rf"Qt\.locale\(\s*(?:{active_loc}|(?:[A-Za-z_]\w*\.)?[A-Za-z_]\w*\(\s*{active_loc}\s*\))\s*\)\.textDirection\s*===?\s*Qt\.RightToLeft",
            rtl_expr,
        )
    )
    uses_quoted_rtl = bool(
        re.search(active_loc_ref, rtl_expr)
        and all(re.search(rf"""(['"]){c}\1""", rtl_expr) for c in ("ar", "fa", "he", "ur"))
    )
    uses_regex_rtl = bool(
        re.search(active_loc_ref, rtl_expr)
        and any(
            all(re.search(rf"\b{c}\b", m.group(1)) for c in ("ar", "fa", "he", "ur"))
            for m in re.finditer(r"/((?:\\.|[^/\\\n])+)/[a-zA-Z]*\s*\.\s*test\(", rtl_expr)
        )
    )
    uses_explicit_rtl = uses_quoted_rtl or uses_regex_rtl
    assert uses_qt_rtl or uses_explicit_rtl, (
        f"I18n.qml rightToLeft binding must use Qt.locale(...).textDirection === Qt.RightToLeft "
        f"or explicitly match ar/fa/he/ur against the active locale; got: {rtl_expr!r}"
    )

    main_qml = strip_qml_comments((REPO_ROOT / "app" / "qml" / "Main.qml").read_text(encoding="utf-8"))
    assert "LayoutMirroring.enabled: I18n.rightToLeft" in main_qml, (
        "Main.qml missing LayoutMirroring.enabled: I18n.rightToLeft"
    )
    assert "LayoutMirroring.childrenInherit: true" in main_qml, (
        "Main.qml missing LayoutMirroring.childrenInherit: true"
    )

    scripts = parse_python_dict_literal(REPO_ROOT / "tools" / "i18n" / "check.py", "SCRIPT")
    assert "ur" in scripts and isinstance(scripts["ur"], str), (
        "tools/i18n/check.py SCRIPT must define a regex for 'ur'"
    )
    assert re.search(scripts["ur"], "اردو"), (
        f"tools/i18n/check.py SCRIPT['ur'] ({scripts['ur']!r}) failed to match 'اردو'"
    )
    assert not re.search(scripts["ur"], "Urdu"), (
        f"tools/i18n/check.py SCRIPT['ur'] ({scripts['ur']!r}) must NOT match Latin 'Urdu'"
    )


@e2e_test(
    tier=1,
    area="D",
    features=("F16",),
    desc="Serbian (sr) is Cyrillic (Српски) and tools/i18n/check.py validates all 18 non-Latin scripts",
)
def t1_d04_serbian_cyrillic_and_6_new_script_validators() -> None:
    i18n_raw = (REPO_ROOT / "app" / "qml" / "I18n.qml").read_text(encoding="utf-8")
    native = parse_i18n_native_names(i18n_raw)
    assert native.get("sr") == "Српски", (
        f"Authoritative Omarchy 4.6 contract requires Serbian Cyrillic 'Српски', got {native.get('sr')!r}"
    )

    ts_sr = REPO_ROOT / "app" / "i18n" / "qml_sr.ts"
    assert ts_sr.is_file(), "app/i18n/qml_sr.ts missing"
    root = ET.parse(ts_sr).getroot()
    sr_text = " ".join(
        (tr.text or "") + " " + " ".join(f.text or "" for f in tr.iter("numerusform"))
        for tr in root.iter("translation")
    )
    assert re.search(r"[\u0400-\u04FF]", sr_text), "qml_sr.ts must contain Serbian Cyrillic translations"

    scripts = parse_python_dict_literal(REPO_ROOT / "tools" / "i18n" / "check.py", "SCRIPT")
    missing_scripts = sorted(set(EXPECTED_CHECK_PY_SCRIPTS.keys()) - set(scripts.keys()))
    assert not missing_scripts, (
        f"tools/i18n/check.py SCRIPT missing non-Latin codes: {missing_scripts}"
    )
    for code in EXPECTED_CHECK_PY_SCRIPTS:
        assert isinstance(scripts[code], str), f"SCRIPT[{code!r}] must be a regex string"
        try:
            re.compile(scripts[code])
        except re.error as exc:
            raise AssertionError(f"Invalid regex in SCRIPT[{code!r}]: {exc}") from exc

    assert re.search(scripts["sr"], "Српски"), (
        f"SCRIPT['sr'] ({scripts['sr']!r}) must match Serbian Cyrillic 'Српски'"
    )
    assert not re.search(scripts["sr"], "Srpski"), (
        f"SCRIPT['sr'] ({scripts['sr']!r}) must NOT match Latin 'Srpski'"
    )
    assert re.search(scripts["ur"], "اردو"), (
        f"SCRIPT['ur'] ({scripts['ur']!r}) must match Urdu 'اردو'"
    )
    assert not re.search(scripts["ur"], "Urdu"), (
        f"SCRIPT['ur'] ({scripts['ur']!r}) must NOT match Latin 'Urdu'"
    )
    for code, sample in (("bg", "Български"), ("bn", "বাংলা"), ("si", "සිංහල"), ("ta", "தமிழ்")):
        assert re.search(scripts[code], sample), (
            f"SCRIPT[{code!r}] ({scripts[code]!r}) failed to match native sample {sample!r}"
        )
        assert not re.search(scripts[code], "English"), (
            f"SCRIPT[{code!r}] ({scripts[code]!r}) unexpectedly matched Latin 'English'"
        )


@e2e_test(
    tier=1,
    area="D",
    features=("F15",),
    desc="Setup > Region > Formats wired across Host, I18n.qml, HistoryPanel.qml, and tools/i18n/preview.py",
)
def t1_d05_region_formats_host_qml_and_preview_wiring() -> None:
    host_rs = strip_rust_comments((REPO_ROOT / "app" / "src" / "host.rs").read_text(encoding="utf-8"))
    assert re.search(r"#\[qproperty\(QString,\s*format_locale,\s*READ,\s*NOTIFY\)\]", host_rs), (
        "app/src/host.rs missing format_locale Q_PROPERTY"
    )
    assert re.search(r"#\[qproperty\(QString,\s*omarchy_region_file,\s*READ,\s*CONSTANT\)\]", host_rs), (
        "app/src/host.rs missing omarchy_region_file Q_PROPERTY"
    )
    assert re.search(r"fn\s+refresh_format_locale\b", host_rs), (
        "app/src/host.rs missing refresh_format_locale qinvokable"
    )

    i18n_qml = strip_qml_comments((REPO_ROOT / "app" / "qml" / "I18n.qml").read_text(encoding="utf-8"))
    assert "Host.omarchyRegionFile" in i18n_qml, "I18n.qml must watch Host.omarchyRegionFile"
    assert "Host.refreshFormatLocale" in i18n_qml, "I18n.qml must call Host.refreshFormatLocale()"
    assert "function formatDateTime" in i18n_qml or "function formatDate" in i18n_qml, (
        "I18n.qml must expose formatDateTime / formatDate"
    )

    hist_qml = strip_qml_comments((REPO_ROOT / "app" / "qml" / "HistoryPanel.qml").read_text(encoding="utf-8"))
    assert "I18n.formatDateTime" in hist_qml or "I18n.formatDate" in hist_qml, (
        "HistoryPanel.qml must format snapshot dates using I18n.formatDateTime/formatDate"
    )

    host_members = extract_python_class_qt_members(REPO_ROOT / "tools" / "i18n" / "preview.py", "Host")
    for prop in ("xdgStateDir", "xdgConfigDir", "formatLocale", "omarchyRegionFile"):
        assert host_members.get(prop) in ("def", "Property"), (
            f"tools/i18n/preview.py class Host missing property {prop!r} "
            f"(expected `def {prop}` or `{prop} = Property(...)`; found {sorted(host_members)})"
        )
    assert host_members.get("refreshFormatLocale") == "def", (
        "tools/i18n/preview.py class Host missing slot method 'refreshFormatLocale'"
    )


@e2e_test(
    tier=1,
    area="D",
    features=("F14", "F15"),
    desc="omastudio launcher preserves OMASTUDIO_FORMAT_LOCALE from LC_TIME while keeping LC_ALL=C.UTF-8",
)
def t1_d06_region_formats_launcher_propagation() -> None:
    with LauncherSandbox() as sb:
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
        assert cenv.get("OMASTUDIO_FORMAT_LOCALE") == "en_GB.UTF-8", (
            f"Expected OMASTUDIO_FORMAT_LOCALE=en_GB.UTF-8, got {cenv.get('OMASTUDIO_FORMAT_LOCALE')!r}"
        )
        assert cenv.get("OMASTUDIO_SYSTEM_LANG") == "ur_PK.UTF-8", (
            f"Expected OMASTUDIO_SYSTEM_LANG=ur_PK.UTF-8, got {cenv.get('OMASTUDIO_SYSTEM_LANG')!r}"
        )
        assert cenv.get("LC_ALL") == "C.UTF-8", (
            f"Expected LC_ALL=C.UTF-8, got {cenv.get('LC_ALL')!r}"
        )


@e2e_test(
    tier=1,
    area="D",
    features=("F15",),
    desc="app/src/language.rs handles 50 locales, 51-omarchy-region, and passes language:: cargo unit tests",
)
def t1_d07_language_rs_50_locale_and_region_unit_suite() -> None:
    lang_rs = (REPO_ROOT / "app" / "src" / "language.rs").read_text(encoding="utf-8")
    for token in ("51-omarchy-region", "OMASTUDIO_FORMAT_LOCALE", "fil", "format_locale"):
        assert token in lang_rs, f"app/src/language.rs missing {token!r}"
    run_cargo_test_filter("language::", min_passed=5)


# ===========================================================================
# AREA E — Packaging (PKGBUILD, release.yml), ARM64 CI, Version & Docs
# ===========================================================================


@e2e_test(
    tier=1,
    area="E",
    features=("F17",),
    desc="PKGBUILD passes bash -n, declares ARM64/N1X/Snapdragon/omarchy-local-ai optdepends, and packages plugin i18n + Papercraft SVG",
)
def t1_e01_pkgbuild_syntax_optdepends_and_assets() -> None:
    pkgbuild_path = REPO_ROOT / "PKGBUILD"
    proc = subprocess.run(["bash", "-n", str(pkgbuild_path)], text=True, capture_output=True, check=False)
    assert proc.returncode == 0, f"bash -n PKGBUILD failed: {proc.stderr}"

    text = pkgbuild_path.read_text(encoding="utf-8")
    assert "arch=('x86_64' 'aarch64')" in text, "PKGBUILD must declare arch=('x86_64' 'aarch64')"
    assert "--locked --workspace" in text, "PKGBUILD build() must use --locked --workspace"

    opt_text = "\n".join(extract_pkgbuild_optdepends(text))
    for needle in ("N1X", "GB10", "qcom-firmware-extract", "omarchy-local-ai"):
        assert needle in opt_text, f"PKGBUILD optdepends missing {needle!r}"
    assert "linux-omarchy-nvidia-open" in opt_text or "nvidia-open" in opt_text, (
        "PKGBUILD optdepends must mention linux-omarchy-nvidia-open or nvidia-open alongside N1X & GB10"
    )

    pkg_body = extract_pkgbuild_function(text, "package")
    assert "omarchy-plugin/i18n" in pkg_body, "PKGBUILD package() must install omarchy-plugin/i18n/*.json"
    assert "assets/icons/papercraft/omastudio.svg.tpl" in pkg_body, (
        "PKGBUILD package() must install assets/icons/papercraft/omastudio.svg.tpl"
    )


@e2e_test(
    tier=1,
    area="E",
    features=("F17",),
    desc="release.yml packages x86_64 & aarch64 with plugin i18n + Papercraft SVG in parity with PKGBUILD & omastore.toml",
)
def t1_e02_release_yml_multiarch_and_asset_parity() -> None:
    rel_text = (REPO_ROOT / ".github" / "workflows" / "release.yml").read_text(encoding="utf-8")
    jobs = parse_workflow_jobs(rel_text)
    assert "build" in jobs and "publish" in jobs, f"release.yml missing build/publish jobs: {sorted(jobs)}"
    build_job = jobs["build"]

    assert "arch: x86_64" in build_job and "arch: aarch64" in build_job, (
        "release.yml build matrix must include both x86_64 and aarch64"
    )
    assert "ubuntu-24.04-arm" in build_job, "release.yml aarch64 build must use ubuntu-24.04-arm runner"
    assert re.search(r"lfdevs/archlinuxarm:base-devel@sha256:[0-9a-f]{64}", build_job), (
        "release.yml must pin lfdevs/archlinuxarm:base-devel by sha256 digest"
    )
    assert "tools/release/check-version.py" in build_job, (
        "release.yml must invoke tools/release/check-version.py"
    )
    assert "omarchy-plugin/i18n" in build_job, "release.yml must package omarchy-plugin/i18n/*.json"
    assert "assets/icons/papercraft/omastudio.svg.tpl" in build_job, (
        "release.yml must package assets/icons/papercraft/omastudio.svg.tpl"
    )

    omastore = tomllib.loads((REPO_ROOT / "omastore.toml").read_text(encoding="utf-8"))
    for arch in ("x86_64", "aarch64"):
        entry = omastore["linux"][arch]
        assert entry["asset"] == f"omastudio-{{version}}-{arch}-linux.tar.gz", (
            f"omastore.toml linux.{arch}.asset mismatch: {entry.get('asset')!r}"
        )


@e2e_test(
    tier=1,
    area="E",
    features=("F17",),
    desc="ci.yml build-aarch64 runs clippy -D warnings, cargo test, Lavapipe gpu::, and validates status & npu JSON",
)
def t1_e03_ci_yml_aarch64_clippy_and_json_gates() -> None:
    ci_text = (REPO_ROOT / ".github" / "workflows" / "ci.yml").read_text(encoding="utf-8")
    jobs = parse_workflow_jobs(ci_text)
    assert "build-aarch64" in jobs, "ci.yml missing build-aarch64 job"
    arm_job = jobs["build-aarch64"]

    assert "ubuntu-24.04-arm" in arm_job, "ci.yml build-aarch64 must run on ubuntu-24.04-arm"
    assert re.search(r"lfdevs/archlinuxarm:base-devel@sha256:[0-9a-f]{64}", arm_job), (
        "ci.yml build-aarch64 must pin lfdevs/archlinuxarm:base-devel by sha256 digest"
    )
    assert has_strict_cargo_clippy(arm_job), (
        "ci.yml build-aarch64 must run cargo clippy with --locked, --workspace, --all-targets, and -D warnings"
    )
    arm_active = strip_hash_comments(arm_job)
    assert "cargo test --locked --workspace" in arm_active, (
        "ci.yml build-aarch64 must run cargo test --locked --workspace"
    )
    assert "gpu::" in arm_active, "ci.yml build-aarch64 must run Lavapipe gpu:: tests"
    assert job_invokes_engine_subcommand(arm_job, "status"), (
        "ci.yml build-aarch64 must verify omastudio-engine status JSON"
    )
    assert job_invokes_engine_subcommand(arm_job, "npu"), (
        "ci.yml build-aarch64 must verify omastudio-engine npu JSON"
    )


@e2e_test(
    tier=1,
    area="E",
    features=("F17",),
    desc="Portable aarch64 baseline uses clang + mold with zero non-portable target-cpu/target-feature flags",
)
def t1_e04_portable_aarch64_baseline() -> None:
    cargo_cfg = tomllib.loads((REPO_ROOT / ".cargo" / "config.toml").read_text(encoding="utf-8"))
    arm_target = cargo_cfg.get("target", {}).get("aarch64-unknown-linux-gnu", {})
    assert arm_target.get("linker") == "clang", f"Expected clang linker for aarch64: {arm_target}"
    rflags = arm_target.get("rustflags") or []
    assert "-fuse-ld=mold" in " ".join(rflags), f"Expected mold linker flag for aarch64: {rflags}"

    for rel in (
        ".cargo/config.toml",
        "Cargo.toml",
        "app/Cargo.toml",
        "PKGBUILD",
        ".github/workflows/ci.yml",
        ".github/workflows/release.yml",
    ):
        active = strip_hash_comments((REPO_ROOT / rel).read_text(encoding="utf-8"))
        assert not re.search(r"(?:-C\s*|\b)target-cpu=", active), f"Non-portable target-cpu flag in {rel}"
        assert not re.search(r"(?:-C\s*|\b)target-feature=", active), f"Non-portable target-feature flag in {rel}"


@e2e_test(
    tier=1,
    area="E",
    features=("F17", "F18"),
    desc="check-version.py passes (default & current tag) and CHANGELOG.md records Omarchy 4.6 adaptation items",
)
def t1_e05_version_consistency_and_unreleased_changelog() -> None:
    cargo_ver = tomllib.loads((REPO_ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    for args in ([], [f"v{cargo_ver}"]):
        proc = subprocess.run(
            ["python3", str(REPO_ROOT / "tools" / "release" / "check-version.py"), *args],
            cwd=str(REPO_ROOT),
            text=True,
            capture_output=True,
            check=False,
        )
        assert proc.returncode == 0, f"check-version.py {args} failed: {proc.stdout} {proc.stderr}"

    changelog = (REPO_ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
    m_unrel = re.search(r"^## \[Unreleased\]\s*\n(.*?)(?=^## \[|\Z)", changelog, re.MULTILINE | re.DOTALL)
    assert m_unrel, "CHANGELOG.md missing ## [Unreleased] section"
    m_340 = re.search(r"^## \[3\.4\.0\][^\n]*\n(.*?)(?=^## \[|\Z)", changelog, re.MULTILINE | re.DOTALL)
    section_text = m_unrel.group(1) + ("\n" + m_340.group(1) if m_340 else "")
    for topic, pattern in (
        ("N1X/GB10", r"N1X|GB10"),
        ("Snapdragon X1/X2", r"Snapdragon|Qualcomm"),
        ("Omarchy Local AI", r"omarchy-local|Local Models|local-ai"),
        ("Bar plugin managed copy", r"omarchy-plugin|symlink|Commons\.Translations"),
        ("Folio/Omaview", r"Folio|Omaview"),
        ("Papercraft icon", r"[Pp]apercraft|omastudio\.svg\.tpl"),
        ("50 languages / Region Formats", r"50(?:[\s-]+UI)?[\s-]+lang|Region|51-omarchy-region"),
        ("Glassy override", r"[Gg]lassy|hyprland\.lua"),
    ):
        assert re.search(pattern, section_text, re.IGNORECASE), (
            f"CHANGELOG.md ## [Unreleased]/[3.4.0] missing Omarchy 4.6 topic: {topic}"
        )


@e2e_test(
    tier=1,
    area="E",
    features=("F18",),
    desc="README.md, README.tr.md, and SKILL.md document Glassy override after toggles, ARM64 hardware, Local AI, ~/.agents/skills, and 50 UI languages",
)
def t1_e06_glassy_override_and_docs_parity() -> None:
    for doc_name in ("README.md", "README.tr.md"):
        doc = (REPO_ROOT / doc_name).read_text(encoding="utf-8")
        assert_valid_glassy_rule(doc, doc_name)
        assert 'require("default.hypr.toggles")' in doc, (
            f"{doc_name} must explain placing Glassy rule AFTER require(\"default.hypr.toggles\") in hyprland.lua"
        )
        assert "hyprland.lua" in doc, f"{doc_name} must name ~/.config/hypr/hyprland.lua for Glassy override"

        for label, pat in (
            ("NVIDIA N1/N1X & GB10", r"N1X.*GB10|GB10.*N1X|N1/N1X"),
            ("Snapdragon X1/X2", r"Snapdragon.*X2|X1.*X2"),
            ("qcom-firmware-extract", r"qcom-firmware-extract"),
            ("Apple Silicon", r"Apple\s+Silicon"),
            ("Omarchy Local Models / Tailscale", r"Tailscale|omarchy-local"),
            ("~/.agents/skills", r"~/\.agents/skills"),
            ("50 UI languages", r"\b50\b[^\n]{0,35}(?:lang|dil|DİL|UI|interface|arayüz)"),
            ("Papercraft", r"[Pp]apercraft"),
        ):
            assert re.search(pat, doc, re.IGNORECASE | re.DOTALL), (
                f"{doc_name} missing documentation for {label}"
            )

    skill_md = (REPO_ROOT / "skill" / "omastudio" / "SKILL.md").read_text(encoding="utf-8")
    assert skill_md.startswith("---\n") and re.search(r"^name:\s*omastudio\s*$", skill_md, re.MULTILINE), (
        "skill/omastudio/SKILL.md missing YAML frontmatter `name: omastudio`"
    )
    assert re.search(r"^description:\s*.+$", skill_md, re.MULTILINE), (
        "skill/omastudio/SKILL.md missing YAML frontmatter `description:`"
    )
    for needle in ("omarchy-local", "~/.agents/skills"):
        assert needle in skill_md, f"skill/omastudio/SKILL.md missing {needle!r}"
